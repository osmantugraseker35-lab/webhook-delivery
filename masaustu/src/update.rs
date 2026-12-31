//! Kendini güncelleme. Yeni sürüm exe'nin yanına indirilir; boyutu ve özeti tutar ve açılabilirse
//! çalışan exe'nin adı değiştirilip yerine konur. Bir adım tutmazsa eski exe olduğu gibi kalır.
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

use crate::net::wide;

const OWNER_URL: &str = "https://github.com/osmantugraseker35-lab";
/// Depo adı program adından ayrı.
const REPO: &str = "webhook-delivery";
/// Sürümdeki pencereli exe'nin adı; ikincisi 0.4.0'ınki.
const FILES: [&str; 2] = ["webhook-delivery.exe", "kanca-masaustu.exe"];

pub type Fetch<'a> = dyn FnMut(&str, &mut dyn Write) -> io::Result<()> + 'a;

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Updated(String),
    Current,
    /// Aynı projeyi başka bir süreç güncelliyor.
    Busy,
}

fn base() -> String {
    match std::env::var("GUNCELLE_TABAN") {
        Ok(url) if cfg!(debug_assertions) => url,
        _ => OWNER_URL.into(),
    }
}

pub fn parse(json: &[u8]) -> io::Result<Release> {
    let bad = || io::Error::other("surum.json okunamadı");
    let value: serde_json::Value = serde_json::from_slice(json).map_err(|_| bad())?;
    let text = |key: &str| value[key].as_str().map(str::to_owned).ok_or_else(bad);
    let size = value["boyut"].as_u64().ok_or_else(bad)?;
    let release = Release { version: text("surum")?, file: text("dosya")?, size, sha256: text("sha256")? };
    let hex = release.sha256.len() == 64 && release.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    if !FILES.contains(&release.file.as_str()) || numbers(&release.version).is_none() || !hex {
        return Err(bad());
    }
    Ok(release)
}

fn numbers(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

/// Eski sürüme dönülmesin diye yalnızca büyük sürüm kabul edilir.
pub fn newer(candidate: &str, current: &str) -> bool {
    match (numbers(candidate), numbers(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

pub fn file_hash(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(hex(hash))
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn with_suffix(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Aynı projeyi exe'nin kendisi ve başlatıcı aynı anda güncellemesin.
pub struct Lock(HANDLE);

impl Lock {
    pub fn take(name: &str) -> Option<Lock> {
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, wide(&format!("osmantugraseker35-lab-guncelle-{name}")).as_ptr());
            if handle.is_null() {
                return None;
            }
            match WaitForSingleObject(handle, 0) {
                WAIT_OBJECT_0 | WAIT_ABANDONED => Some(Lock(handle)),
                _ => {
                    CloseHandle(handle);
                    None
                }
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

struct Hashing<'a> {
    file: File,
    hash: Sha256,
    written: u64,
    limit: u64,
    progress: &'a mut dyn FnMut(u64),
}

impl Write for Hashing<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.written += data.len() as u64;
        if self.written > self.limit {
            return Err(io::Error::other("dosya beklenenden büyük"));
        }
        self.file.write_all(data)?;
        self.hash.update(data);
        (self.progress)(self.written);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// `url` içeriğini `target` yoluna indirir; boyut ya da özet tutmazsa dosya bırakılmaz.
pub fn download(url: &str, target: &Path, release: &Release, fetch: &mut Fetch, progress: &mut dyn FnMut(u64)) -> io::Result<()> {
    let result = (|| {
        let mut sink = Hashing { file: File::create(target)?, hash: Sha256::new(), written: 0, limit: release.size, progress };
        fetch(url, &mut sink)?;
        sink.file.sync_all()?;
        if sink.written != release.size || !hex(sink.hash).eq_ignore_ascii_case(&release.sha256) {
            return Err(io::Error::other("indirilen dosya bozuk (boyut ya da özet tutmuyor)"));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(target);
    }
    result
}

/// Sürümü indirip `exe` yoluna koyar. `starts` yeni dosyanın açılabildiğini denetler.
pub fn install(
    repo: &str,
    exe: &Path,
    release: &Release,
    fetch: &mut Fetch,
    starts: &dyn Fn(&Path) -> bool,
    progress: &mut dyn FnMut(u64),
) -> io::Result<()> {
    // Uzantı .exe kalsın ki yerine konmadan çalıştırılıp denenebilsin.
    let new = with_suffix(exe, ".yeni.exe");
    let url = format!("{}/{repo}/releases/download/v{}/{}", base(), release.version, release.file);
    download(&url, &new, release, fetch, progress)?;
    if !starts(&new) {
        let _ = fs::remove_file(&new);
        return Err(io::Error::other("yeni sürüm açılamadı"));
    }
    let old = with_suffix(exe, ".eski");
    let existed = exe.exists();
    if existed {
        let _ = fs::remove_file(&old);
        if let Err(error) = fs::rename(exe, &old) {
            let _ = fs::remove_file(&new);
            return Err(error);
        }
    }
    if let Err(error) = fs::rename(&new, exe) {
        if existed {
            let _ = fs::rename(&old, exe);
        }
        return Err(error);
    }
    Ok(())
}

/// Deponun son sürümü `current`ten büyükse kurar.
pub fn update(name: &str, exe: &Path, current: &str, fetch: &mut Fetch, starts: &dyn Fn(&Path) -> bool) -> io::Result<Outcome> {
    let Some(_lock) = Lock::take(name) else { return Ok(Outcome::Busy) };
    let mut json = Vec::new();
    fetch(&format!("{}/{REPO}/releases/latest/download/surum.json", base()), &mut json)?;
    let release = parse(&json)?;
    // Öteki açık pencere dosyayı zaten değiştirmiş olabilir.
    if !newer(&release.version, current) || file_hash(exe).is_ok_and(|hash| hash.eq_ignore_ascii_case(&release.sha256)) {
        return Ok(Outcome::Current);
    }
    install(REPO, exe, &release, fetch, starts, &mut |_| {})?;
    Ok(Outcome::Updated(release.version))
}

/// Yeni sürüm penceresini açabildikten sonra eskisi silinir.
pub fn cleanup(name: &str, exe: &Path) {
    let Some(_lock) = Lock::take(name) else { return };
    for suffix in [".eski", ".bozuk", ".yeni.exe"] {
        let _ = fs::remove_file(with_suffix(exe, suffix));
    }
}

/// Yeni sürüm penceresini açamazsa eskisi geri konur.
pub fn rollback(exe: &Path) -> bool {
    let old = with_suffix(exe, ".eski");
    let broken = with_suffix(exe, ".bozuk");
    if !old.exists() || fs::rename(exe, &broken).is_err() {
        return false;
    }
    if fs::rename(&old, exe).is_err() {
        let _ = fs::rename(&broken, exe);
        return false;
    }
    true
}

/// İndirilen exe `--denetle` ile çalıştırılır; 30 saniyede 0 ile çıkmalıdır.
pub fn starts(exe: &Path) -> bool {
    let Ok(mut child) = std::process::Command::new(exe).arg("--denetle").spawn() else { return false };
    for _ in 0..300 {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: &[u8] = b"yeni surum";

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("guncelle-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(format!("{name}.exe")), b"eski surum").unwrap();
        path
    }

    fn manifest(version: &str, body: &[u8]) -> Vec<u8> {
        let mut hash = Sha256::new();
        hash.update(body);
        format!(r#"{{"surum":"{version}","dosya":"webhook-delivery.exe","boyut":{},"sha256":"{}"}}"#, body.len(), hex(hash)).into_bytes()
    }

    fn run(name: &str, version: &str, sent: &[u8], starts: bool) -> (io::Result<Outcome>, PathBuf) {
        let exe = folder(name).join(format!("{name}.exe"));
        let json = manifest(version, NEW);
        let mut fetch = |url: &str, sink: &mut dyn Write| sink.write_all(if url.ends_with("surum.json") { &json } else { sent });
        let result = update(name, &exe, "0.1.0", &mut fetch, &|_| starts);
        (result, exe)
    }

    fn untouched(exe: &Path) {
        assert_eq!(fs::read(exe).unwrap(), b"eski surum");
        assert!(!with_suffix(exe, ".yeni.exe").is_file());
    }

    #[test]
    fn replaces_exe_and_keeps_old_one_until_cleanup() {
        let (result, exe) = run("yeni", "0.2.0", NEW, true);
        assert_eq!(result.unwrap(), Outcome::Updated("0.2.0".into()));
        assert_eq!(fs::read(&exe).unwrap(), NEW);
        assert_eq!(fs::read(with_suffix(&exe, ".eski")).unwrap(), b"eski surum");
        cleanup("yeni", &exe);
        assert!(!with_suffix(&exe, ".eski").exists());
    }

    #[test]
    fn wrong_hash_or_half_download_leaves_old_exe() {
        for (name, sent) in [("ozet", &b"bozuk bayt"[..]), ("yarim", &NEW[..4])] {
            let (result, exe) = run(name, "0.2.0", sent, true);
            assert!(result.is_err());
            untouched(&exe);
        }
    }

    #[test]
    fn new_exe_that_does_not_start_is_dropped() {
        let (result, exe) = run("acilmaz", "0.2.0", NEW, false);
        assert!(result.is_err());
        untouched(&exe);
    }

    #[test]
    fn never_downgrades() {
        for (name, version) in [("ayni", "0.1.0"), ("geri", "0.0.9")] {
            let (result, exe) = run(name, version, NEW, true);
            assert_eq!(result.unwrap(), Outcome::Current);
            untouched(&exe);
        }
        assert!(newer("0.10.0", "0.9.0"));
    }

    #[test]
    fn offline_leaves_old_exe() {
        let exe = folder("agsiz").join("agsiz.exe");
        let mut fetch = |_: &str, _: &mut dyn Write| Err(io::Error::other("ağ yok"));
        assert!(update("agsiz", &exe, "0.1.0", &mut fetch, &|_| true).is_err());
        untouched(&exe);
    }

    #[test]
    fn unwritable_target_leaves_old_exe() {
        let exe = folder("yazilmaz").join("yazilmaz.exe");
        // İndirme yolunda klasör olunca dosya oluşturulamaz.
        fs::create_dir(with_suffix(&exe, ".yeni.exe")).unwrap();
        let json = manifest("0.2.0", NEW);
        let mut fetch = |_: &str, sink: &mut dyn Write| sink.write_all(&json);
        assert!(update("yazilmaz", &exe, "0.1.0", &mut fetch, &|_| true).is_err());
        untouched(&exe);
    }

    #[test]
    fn second_window_does_not_download_again() {
        let exe = folder("iki").join("iki.exe");
        fs::write(&exe, NEW).unwrap();
        let json = manifest("0.2.0", NEW);
        let mut fetch = |url: &str, sink: &mut dyn Write| {
            assert!(url.ends_with("surum.json"), "dosya yeniden indirilmemeli");
            sink.write_all(&json)
        };
        assert_eq!(update("iki", &exe, "0.1.0", &mut fetch, &|_| true).unwrap(), Outcome::Current);
    }

    #[test]
    fn rollback_restores_old_exe() {
        let (_, exe) = run("don", "0.2.0", NEW, true);
        assert!(rollback(&exe));
        assert_eq!(fs::read(&exe).unwrap(), b"eski surum");
    }

    #[test]
    fn manifest_cannot_name_another_file() {
        let named = |file: &str| {
            let hash = "0".repeat(64);
            parse(format!(r#"{{"surum":"1.0.0","dosya":"{file}","boyut":1,"sha256":"{hash}"}}"#).as_bytes())
        };
        for file in FILES {
            assert_eq!(named(file).unwrap().file, file);
        }
        for file in ["kanca.exe", "kanca-kanca-masaustu.exe", "webhook-delivery-masaustu.exe", "../webhook-delivery.exe", ""] {
            assert!(named(file).is_err(), "{file}");
        }
        assert!(parse(br#"{"surum":"../x","dosya":"webhook-delivery.exe","boyut":1,"sha256":"00"}"#).is_err());
    }
}
