//! Veritabanındaki ad, adres, gövde ve imza anahtarlarının şifrelenmesi.
//!
//! XChaCha20-Poly1305, her değerde rastgele 24 baytlık nonce. Tablo, sütun ve kayıt kimliği ek veri
//! olarak bağlanır, şifreli bir değer başka bir satıra taşınırsa açılmaz. SQL içinden `seal`,
//! `unseal` ve `mac` adlarıyla kullanılır.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use rusqlite::Connection;
use rusqlite::functions::{Context, FunctionFlags};
use rusqlite::types::{Value, ValueRef};
use sha2::Sha256;

use crate::error::{Error, Result};

const NONCE: usize = 24;
pub const WRONG_KEY: &str = "Kayıtlar bu anahtarla açılamıyor: anahtar yanlış ya da veri bozulmuş.";

/// Ana anahtarın nereden geleceği.
pub struct KeySource {
    /// Base64 yazılmış 32 bayt. Verilirse dosyaya bakılmaz.
    pub given: Option<String>,
    /// Anahtar dosyası. Verilmezse kullanıcının kendi ayar klasöründe durur.
    pub file: Option<PathBuf>,
}

#[derive(Clone)]
pub struct Vault(Arc<Keys>);

struct Keys {
    cipher: XChaCha20Poly1305,
    mac: [u8; 32],
}

impl Vault {
    pub fn new(key: [u8; 32]) -> Vault {
        let cipher = XChaCha20Poly1305::new(&Key::from(key));
        Vault(Arc::new(Keys { cipher, mac: mac(&key, b"kanca mac") }))
    }

    /// `create` yanlışsa anahtar bulunamayınca yenisi üretilmez: eldeki kayıtlar onunla açılmazdı.
    pub fn open(source: &KeySource, db: &Path, create: bool) -> Result<Vault> {
        if let Some(text) = &source.given {
            let key = STANDARD.decode(text.trim()).ok().and_then(|bytes| bytes.try_into().ok());
            let bad = || Error::Invalid("KANCA_DB_KEY, base64 yazılmış 32 bayt olmalı: openssl rand -base64 32".into());
            return Ok(Vault::new(key.ok_or_else(bad)?));
        }
        let mut beside = db.as_os_str().to_owned();
        beside.push(".key");
        let beside = PathBuf::from(beside);
        let preferred = source.file.clone().or_else(default_file);
        let found = preferred.iter().chain(source.file.is_none().then_some(&beside)).find(|path| path.exists());
        if let Some(path) = found {
            return Ok(Vault::new(read_key(path)?));
        }
        if !create {
            return Err(Error::Invalid(
                "Veritabanı şifreli ama anahtarı bulunamadı. KANCA_DB_KEY ya da --key-file ile ver; \
                 anahtar kaybolduysa kayıtlar açılamaz."
                    .into(),
            ));
        }
        let key: [u8; 32] = rand::random();
        if let Some(path) = &preferred {
            match write_key(path, &key) {
                Ok(()) => return Ok(Vault::new(read_key(path)?)),
                Err(error) if source.file.is_some() => return Err(error.into()),
                Err(error) => tracing::warn!(%error, "anahtar dosyası ayar klasörüne yazılamadı"),
            }
        }
        write_key(&beside, &key)?;
        tracing::warn!(
            dosya = %beside.display(),
            "anahtar veritabanının yanında duruyor, klasörü kopyalayan kayıtları okur: KANCA_DB_KEY kullan"
        );
        Ok(Vault::new(read_key(&beside)?))
    }

    pub fn register(&self, db: &Connection) -> rusqlite::Result<()> {
        let flags = FunctionFlags::SQLITE_UTF8;
        let vault = self.clone();
        db.create_scalar_function("seal", 2, flags, move |context| vault.seal(context))?;
        let vault = self.clone();
        db.create_scalar_function("unseal", 2, flags, move |context| vault.unseal(context))?;
        let vault = self.clone();
        db.create_scalar_function("mac", 1, flags, move |context| {
            Ok(mac(&vault.0.mac, context.get_raw(0).as_blob()?).to_vec())
        })
    }

    /// Metin metin olarak, ikili veri ikili olarak döner, sütun türleri değişmez.
    fn seal(&self, context: &Context<'_>) -> rusqlite::Result<Value> {
        let (plain, text) = match context.get_raw(0) {
            ValueRef::Null => return Ok(Value::Null),
            ValueRef::Text(bytes) => (bytes, true),
            value => (value.as_blob()?, false),
        };
        let nonce: [u8; NONCE] = rand::random();
        let payload = Payload { msg: plain, aad: context.get_raw(1).as_str()?.as_bytes() };
        let sealed = self.0.cipher.encrypt(&XNonce::from(nonce), payload).map_err(|_| failed("şifrelenemedi"))?;
        let out = [&nonce[..], &sealed].concat();
        Ok(if text { Value::Text(STANDARD.encode(out)) } else { Value::Blob(out) })
    }

    fn unseal(&self, context: &Context<'_>) -> rusqlite::Result<Value> {
        let decoded;
        let (sealed, text) = match context.get_raw(0) {
            ValueRef::Null => return Ok(Value::Null),
            ValueRef::Text(bytes) => {
                decoded = STANDARD.decode(bytes).map_err(|_| failed(WRONG_KEY))?;
                (&decoded[..], true)
            }
            value => (value.as_blob()?, false),
        };
        let (nonce, sealed) = sealed.split_first_chunk::<NONCE>().ok_or_else(|| failed(WRONG_KEY))?;
        let payload = Payload { msg: sealed, aad: context.get_raw(1).as_str()?.as_bytes() };
        let plain = self.0.cipher.decrypt(&XNonce::from(*nonce), payload).map_err(|_| failed(WRONG_KEY))?;
        if !text {
            return Ok(Value::Blob(plain));
        }
        String::from_utf8(plain).map(Value::Text).map_err(|_| failed(WRONG_KEY))
    }
}

fn failed(message: &str) -> rusqlite::Error {
    rusqlite::Error::UserFunctionError(message.into())
}

fn mac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("HMAC her uzunlukta anahtar alır");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// Windows'ta `%LOCALAPPDATA%`, ötekilerde `~/.config` altında.
pub fn default_file() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        Some(var("LOCALAPPDATA")?.join("osmantugraseker35-lab").join("kanca").join("anahtar.bin"))
    } else {
        let config = var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?;
        Some(config.join("kanca").join("anahtar"))
    }
}

/// Yarım dosya görünmesin, aynı anda açılan iki süreçten ilkinin anahtarı kalsın diye önce yana yazılır.
fn write_key(path: &Path, key: &[u8; 32]) -> io::Result<()> {
    if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        fs::create_dir_all(folder)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{:016x}", rand::random::<u64>()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temporary)?;
    file.write_all(&protect(key)?)?;
    file.sync_all()?;
    drop(file);
    let linked = fs::hard_link(&temporary, path);
    fs::remove_file(&temporary)?;
    match linked {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

fn read_key(path: &Path) -> Result<[u8; 32]> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(path)?.permissions().mode() & 0o077 != 0 {
            return Err(Error::Invalid(format!("{} başkalarınca okunabiliyor: chmod 600 yap.", path.display())));
        }
    }
    let bytes = unprotect(&fs::read(path)?)?;
    bytes.try_into().map_err(|_| Error::Invalid(format!("{} bir kanca anahtarı değil.", path.display())))
}

#[cfg(not(windows))]
fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    Ok(data.to_vec())
}

#[cfg(not(windows))]
fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    Ok(data.to_vec())
}

/// DPAPI: dosya yalnızca bu bilgisayarda, bu Windows kullanıcısıyla açılır.
#[cfg(windows)]
fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    dpapi(data, true)
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    dpapi(data, false)
}

#[cfg(windows)]
fn dpapi(data: &[u8], seal: bool) -> io::Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    unsafe {
        let ok = if seal {
            CryptProtectData(&input, null(), null(), null(), null(), flags, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), flags, &mut output)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(key: u8) -> Connection {
        let db = Connection::open_in_memory().unwrap();
        Vault::new([key; 32]).register(&db).unwrap();
        db
    }

    fn sealed(db: &Connection, text: &str, context: &str) -> String {
        db.query_row("SELECT seal(?1, ?2)", [text, context], |row| row.get(0)).unwrap()
    }

    fn open(db: &Connection, value: &str, context: &str) -> rusqlite::Result<String> {
        db.query_row("SELECT unseal(?1, ?2)", [value, context], |row| row.get(0))
    }

    #[test]
    fn yalniz_ayni_anahtar_ve_ayni_yerde_acilir() {
        let db = connection(1);
        let first = sealed(&db, "Ayşe", "users.name:a");
        assert_ne!(first, sealed(&db, "Ayşe", "users.name:a"), "nonce yinelenmemeli");
        assert_eq!(open(&db, &first, "users.name:a").unwrap(), "Ayşe");
        assert!(open(&db, &first, "users.name:b").is_err());
        assert!(open(&connection(2), &first, "users.name:a").is_err());
    }

    #[test]
    fn anahtar_dosyasi_bir_kez_yazilir_ve_kaybolunca_yenisi_uretilmez() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("anahtar");
        let source = KeySource { given: None, file: Some(file.clone()) };
        let db = folder.path().join("kanca.db");
        assert!(Vault::open(&source, &db, false).is_err());
        assert!(!file.exists());
        Vault::open(&source, &db, true).unwrap();
        let first = read_key(&file).unwrap();
        write_key(&file, &[0; 32]).unwrap();
        assert_eq!(read_key(&file).unwrap(), first);
        if cfg!(windows) {
            assert!(!fs::read(&file).unwrap().windows(32).any(|part| part == first));
        }
    }
}
