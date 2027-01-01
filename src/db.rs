//! SQLite'a erişim. Bütün yazmalar tek bir iş parçacığından geçer.
//!
//! Diske işlemek (fsync) pahalıdır. Yazan iş parçacığı kuyrukta bekleyen bütün
//! işleri tek işlemde toplar, bir kez fsync yapar ve hepsine birden cevap verir.
//! Çağıran cevabı aldığında verisi diskte demektir.
//!
//! Dosyayı aynı makinedeki birkaç süreç birlikte açabilir, yazma sırasını SQLite'ın
//! kilidi belirler. Ağ diskinde olmaz, WAL ortak bellek ister.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};

use crate::error::{Error, Result};
use crate::vault::{KeySource, Vault, WRONG_KEY};

const SEAL: &str = include_str!("seal.sql");
/// `user_version`: 0 düz metin, 1 şifrelendi ama eski sayfalar silinmedi, 2 tamam.
const SEALED: i64 = 1;
const CLEAN: i64 = 2;
const OLD_SERVER: &str = "Veritabanını eski sürüm bir kanca kullanıyor, önce onu kapat.";

const MAX_BATCH: usize = 512;
const QUEUE: usize = 4096;
const READERS: usize = 4;
/// Başka bir süreç yazarken en çok bu kadar beklenir.
const PATIENCE_MS: i32 = 10_000;
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// Başka süreçlerin yazıp yazmadığına bu aralıkla bakılır.
const WATCH_EVERY: Duration = Duration::from_millis(25);
/// Yarım kalan temizlik bu aralıkla yinelenir.
const CLEAN_EVERY: Duration = Duration::from_secs(5);
/// Yinelerken okuyucu en çok bu kadar beklenir; beklerken yazmalar durur.
const CLEAN_PATIENCE_MS: i32 = 100;

/// Commit sonucunu öğrenince çağırana cevabı yollar.
type Reply = Box<dyn FnOnce(Result<()>) + Send>;
type Job = Box<dyn FnOnce(&mut Transaction<'_>) -> Reply + Send>;

#[derive(Clone)]
pub struct Db {
    writer: mpsc::Sender<Job>,
    readers: Arc<Readers>,
}

struct Readers {
    idle: Mutex<Vec<Connection>>,
    permits: Arc<Semaphore>,
    /// Dosyayı kullanan her sunucu bunu ortak kilitler. 0.2 ve öncesi tek başına kilitler, ikisi birlikte çalışmaz.
    _lock: File,
}

impl Db {
    /// Şifreleme geçişinden kalan düz metni, engel kalkana kadar arka planda silmeyi dener.
    fn clean_later(&self, path: PathBuf, vault: Vault) -> Result<()> {
        let open = Arc::downgrade(&self.readers);
        thread::Builder::new().name("temizlik".into()).spawn(move || {
            let mut vacuumed = false;
            loop {
                thread::sleep(CLEAN_EVERY);
                // Deneme sürerken dosyanın ortak kilidi bırakılmaz.
                let Some(_open) = open.upgrade() else { return };
                match clean(&path, &vault, &mut vacuumed) {
                    Ok(true) => return tracing::info!("eski düz metin silindi"),
                    Ok(false) => {}
                    Err(error) => tracing::debug!(%error, "temizlik sonra yeniden denenecek"),
                }
            }
        })?;
        Ok(())
    }

    /// `first`, dosyayı o sırada başka hiçbir süreç kullanmıyorsa çalışır.
    pub fn open(path: &Path, schema: &str, first: &str, keys: &KeySource) -> Result<Db> {
        // Şifreli bir veritabanı için yeni anahtar üretilmez.
        let vault = Vault::open(keys, path, version_of(path)? == 0)?;
        let lock = lock(path, || {
            let mut connection = prepare(path, &vault)?;
            upgrade(&mut connection, schema)?;
            connection.execute_batch(first).map_err(Error::from)
        })?;
        let connection = prepare(path, &vault)?;
        if version(&connection)? < SEALED {
            return Err(Error::Conflict(OLD_SERVER.into()));
        }
        check(&connection)?;
        let unclean = version(&connection)? < CLEAN;
        let idle = (0..READERS)
            .map(|_| {
                let connection = reader(path)?;
                vault.register(&connection)?;
                Ok(connection)
            })
            .collect::<Result<_>>()?;
        let (writer, jobs) = mpsc::channel(QUEUE);
        thread::Builder::new().name("yazar".into()).spawn(move || write_loop(connection, jobs))?;
        let db = Db {
            writer,
            readers: Arc::new(Readers {
                idle: Mutex::new(idle),
                permits: Arc::new(Semaphore::new(READERS)),
                _lock: lock,
            }),
        };
        if unclean {
            db.clean_later(path.to_path_buf(), vault)?;
        }
        Ok(db)
    }

    /// İşi sıraya koyar, diske işlenince sonucunu döndürür. Hata dönen iş geri alınır, aynı gruptakiler etkilenmez.
    pub async fn write<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
    {
        self.write_then(work, |_| ()).await
    }

    /// `after`, iş diske işlenince yazan iş parçacığında çalışır.
    ///
    /// Çağıranın devamı buna güvenemez: HTTP istemcisi koparsa işleyici `await` noktasında
    /// bırakılır ama sıraya giren iş yine de yazılır.
    pub async fn write_then<T, F, A>(&self, work: F, after: A) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
        A: FnOnce(&T) + Send + 'static,
    {
        let (sender, receiver) = oneshot::channel();
        let job: Job = Box::new(move |transaction| {
            let result = in_savepoint(transaction, work);
            Box::new(move |committed| {
                let result = committed.and(result);
                if let Ok(value) = &result {
                    after(value);
                }
                let _ = sender.send(result);
            })
        });
        self.writer.send(job).await.map_err(|_| closed())?;
        receiver.await.map_err(|_| closed())?
    }

    /// Dosyaya her yazıldığında değişir, yazan başka bir süreç olsa da.
    pub fn watch(path: &Path) -> Result<watch::Receiver<i64>> {
        let connection = reader(path)?;
        let (sender, receiver) = watch::channel(0);
        thread::Builder::new().name("gözcü".into()).spawn(move || {
            while !sender.is_closed() {
                match connection.query_row("PRAGMA data_version", [], |row| row.get(0)) {
                    Ok(version) => {
                        sender.send_if_modified(|old| std::mem::replace(old, version) != version);
                    }
                    Err(error) => tracing::error!(%error, "veritabanı izlenemedi"),
                }
                thread::sleep(WATCH_EVERY);
            }
        })?;
        Ok(receiver)
    }

    pub async fn read<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
    {
        let readers = self.readers.clone();
        let permit = self.readers.permits.clone().acquire_owned().await.map_err(|_| closed())?;
        // Çağıran vazgeçse de iş parçacığı çalışmayı sürdürür: izin, bağlantı geri konana kadar onda kalmalı.
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let connection = readers.idle().pop().expect("izin sayısı kadar bağlantı var");
            let borrowed = Borrowed { readers: &readers, connection: Some(connection) };
            work(borrowed.connection.as_ref().expect("bırakılana kadar dolu"))
        })
        .await
        .map_err(|error| Error::Internal(error.to_string()))?
    }
}

impl Readers {
    fn idle(&self) -> std::sync::MutexGuard<'_, Vec<Connection>> {
        // Liste her an tutarlı, bir iş parçacığının çökmesi onu kullanılmaz yapmasın.
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// İş çökse de bağlantı havuza döner.
struct Borrowed<'a> {
    readers: &'a Readers,
    connection: Option<Connection>,
}

impl Drop for Borrowed<'_> {
    fn drop(&mut self) {
        self.readers.idle().extend(self.connection.take());
    }
}

fn closed() -> Error {
    Error::Internal("veritabanı kapandı".into())
}

fn version(connection: &Connection) -> Result<i64> {
    Ok(connection.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

fn version_of(path: &Path) -> Result<i64> {
    if !path.exists() {
        return Ok(0);
    }
    let mut connection = Connection::open(path)?;
    connection.busy_handler(Some(wait_turn))?;
    version(&connection)
}

fn check(connection: &Connection) -> Result<()> {
    let sql = r#"SELECT unseal("check", 'vault.check') FROM vault"#;
    connection.query_row(sql, [], |row| row.get::<_, String>(0)).map_err(|_| Error::Invalid(WRONG_KEY.into()))?;
    Ok(())
}

/// Dosyayı başka kimse kullanmazken çalışır. Şifreleme tek işlemdedir, yarıda kesilirse hiçbir şey değişmez.
fn upgrade(connection: &mut Connection, schema: &str) -> Result<()> {
    let found = version(connection)?;
    if found >= SEALED {
        // Yanlış anahtarla hiçbir şey yazılmasın.
        check(connection)?;
    }
    if found == CLEAN {
        connection.execute_batch(schema)?;
        add_log_owner(connection)?;
        return keep_ids(connection, schema);
    }
    if found == 0 {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old_log = "SELECT EXISTS (SELECT 1 FROM pragma_table_info('log') WHERE name = 'at')";
        if transaction.query_row(old_log, [], |row| row.get(0))? {
            transaction
                .execute_batch("DROP INDEX IF EXISTS log_at; ALTER TABLE log RENAME COLUMN at TO happened_at;")?;
        }
        transaction.execute_batch(schema)?;
        transaction.execute_batch(SEAL)?;
        transaction.execute(r#"INSERT INTO vault ("check") VALUES (seal('kanca', 'vault.check'))"#, [])?;
        transaction.pragma_update(None, "user_version", SEALED)?;
        transaction.commit()?;
    }
    add_log_owner(connection)?;
    keep_ids(connection, schema)?;
    // VACUUM'un ara dosyası diske yazılmasın.
    connection.pragma_update(None, "temp_store", "MEMORY")?;
    connection.execute_batch("VACUUM")?;
    if !truncate(connection)? {
        tracing::warn!(
            "veritabanı başkasınca okunduğu için eski düz metin henüz silinemedi; okuyan kapanana kadar yeniden \
             denenecek (old plain text is not erased yet because the database is being read; retrying until the \
             reader closes)"
        );
    }
    Ok(())
}

/// WAL boşaltılabildiyse sürümü `CLEAN` yapar. Başka bir okuyucu açıkken boşaltılamaz, düz metin orada kalır.
fn truncate(connection: &Connection) -> Result<bool> {
    let busy: i64 = connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    if busy == 0 {
        connection.pragma_update(None, "user_version", CLEAN)?;
    }
    Ok(busy == 0)
}

/// `VACUUM` bütün dosyayı yeniden yazdığı için bir kez yapılır, sonra yalnızca WAL boşaltması yinelenir.
fn clean(path: &Path, vault: &Vault, vacuumed: &mut bool) -> Result<bool> {
    let mut connection = prepare(path, vault)?;
    if version(&connection)? == CLEAN {
        return Ok(true);
    }
    if !*vacuumed {
        connection.pragma_update(None, "temp_store", "MEMORY")?;
        connection.execute_batch("VACUUM")?;
        *vacuumed = true;
    }
    connection.busy_handler(Some(|tries| {
        thread::sleep(Duration::from_millis(1));
        tries < CLEAN_PATIENCE_MS
    }))?;
    truncate(&connection)
}

fn add_log_owner(connection: &Connection) -> Result<()> {
    let missing = "SELECT NOT EXISTS (SELECT 1 FROM pragma_table_info('log') WHERE name = 'user_id')";
    if connection.query_row(missing, [], |row| row.get(0))? {
        connection.execute_batch("ALTER TABLE log ADD COLUMN user_id TEXT NOT NULL DEFAULT ''")?;
    }
    Ok(())
}

fn prepare(path: &Path, vault: &Vault) -> Result<Connection> {
    let mut connection = Connection::open(path)?;
    connection.busy_handler(Some(wait_turn))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    // Silinen satırın baytları dosyada kalmasın.
    connection.pragma_update(None, "secure_delete", "ON")?;
    vault.register(&connection)?;
    connection.set_prepared_statement_cache_capacity(64);
    Ok(connection)
}

/// 0.3.0 ve öncesinde silinen teslimin kimliği yenisine verilebiliyordu; yolda kalan istek de sonucunu
/// ona yazıyordu. Tablo bir kez `AUTOINCREMENT` ile yeniden kurulur.
fn keep_ids(connection: &mut Connection, schema: &str) -> Result<()> {
    const OLD: &str = "SELECT EXISTS (SELECT 1 FROM sqlite_master
        WHERE name = 'deliveries' AND sql NOT LIKE '%AUTOINCREMENT%')";
    let old = |connection: &Connection| connection.query_row(OLD, [], |row| row.get::<_, bool>(0));
    if !old(connection)? {
        return Ok(());
    }
    // Açık kalsaydı eski tabloyu silmek deneme kayıtlarını da silerdi.
    connection.pragma_update(None, "foreign_keys", "OFF")?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Beklerken başka bir süreç yapmış olabilir.
    if old(&transaction)? {
        let sql: String =
            transaction.query_row("SELECT sql FROM sqlite_master WHERE name = 'deliveries'", [], |row| row.get(0))?;
        let create = sql.replacen("deliveries", "deliveries_new", 1).replacen(
            "id INTEGER PRIMARY KEY",
            "id INTEGER PRIMARY KEY AUTOINCREMENT",
            1,
        );
        transaction.execute_batch(&create)?;
        transaction.execute_batch(
            "INSERT INTO deliveries_new SELECT * FROM deliveries;
             DROP TABLE deliveries;
             ALTER TABLE deliveries_new RENAME TO deliveries;",
        )?;
        // İndeksler eski tabloyla gitti.
        transaction.execute_batch(schema)?;
    }
    transaction.commit()?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

fn reader(path: &Path) -> Result<Connection> {
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_handler(Some(wait_turn))?;
    Ok(connection)
}

/// SQLite'ın kendi bekleyişi 100 ms'ye kadar uzar, sık yazan bir komşunun arasına giremez.
fn wait_turn(tries: i32) -> bool {
    thread::sleep(Duration::from_millis(1));
    tries < PATIENCE_MS
}

/// Kilidi ortak alır. Dosyayı kullanan başka kimse yoksa önce `first` çalışır.
fn lock(path: &Path, first: impl Fn() -> Result<()>) -> Result<File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(name)?;
    let begin = Instant::now();
    let mut done = false;
    loop {
        if !done && taken(file.try_lock())? {
            first()?;
            file.unlock()?;
            done = true;
        }
        if taken(file.try_lock_shared())? {
            return Ok(file);
        }
        if begin.elapsed() > LOCK_WAIT {
            return Err(Error::Conflict(OLD_SERVER.into()));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn taken(result: Result<(), TryLockError>) -> Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn in_savepoint<T>(transaction: &mut Transaction<'_>, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let savepoint = transaction.savepoint()?;
    let value = work(&savepoint)?;
    savepoint.commit()?;
    Ok(value)
}

fn write_loop(mut connection: Connection, mut jobs: mpsc::Receiver<Job>) {
    while let Some(first) = jobs.blocking_recv() {
        let mut replies = Vec::new();
        let committed = write_batch(&mut connection, first, &mut jobs, &mut replies);
        if let Err(error) = &committed {
            tracing::error!(%error, "yazma işlenemedi");
        }
        for reply in replies {
            reply(committed.clone());
        }
    }
}

fn write_batch(
    connection: &mut Connection,
    first: Job,
    jobs: &mut mpsc::Receiver<Job>,
    replies: &mut Vec<Reply>,
) -> Result<()> {
    let mut transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    replies.push(first(&mut transaction));
    while replies.len() < MAX_BATCH {
        let Ok(job) = jobs.try_recv() else { break };
        replies.push(job(&mut transaction));
    }
    Ok(transaction.commit()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(path: &Path) -> Db {
        let keys = KeySource { given: Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into()), file: None };
        Db::open(path, crate::store::SCHEMA, crate::share::CLEAR, &keys).unwrap()
    }

    async fn count(db: &Db) -> Result<i64> {
        db.read(|db| Ok(db.query_row("SELECT COUNT(*) FROM deliveries", [], |row| row.get(0))?)).await
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn yarida_birakilan_ya_da_coken_okuma_havuzu_bozmaz() {
        let folder = tempfile::tempdir().unwrap();
        let db = open(&folder.path().join("kanca.db"));
        for _ in 0..3 * READERS {
            let slow = db.read(|_| {
                thread::sleep(Duration::from_millis(30));
                Ok(())
            });
            assert!(tokio::time::timeout(Duration::from_millis(1), slow).await.is_err());
        }
        assert_eq!(count(&db).await.unwrap(), 0);
        for _ in 0..READERS + 1 {
            assert!(db.read(|_| -> Result<()> { panic!("deneme") }).await.is_err());
        }
        assert_eq!(count(&db).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn eski_tablo_kayipsiz_tasinir_ve_kimlik_yeniden_verilmez() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanca.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(&crate::store::SCHEMA.replace(" AUTOINCREMENT", "")).unwrap();
        old.execute_batch(
            "INSERT INTO endpoints (id, url, description, events, secret, created_at) VALUES ('a', 'u', '', '[]', x'01', 0);
             INSERT INTO events (seq, id, type, body, digest, created_at) VALUES (1, 'e', 'x', '1', x'00', 0);
             INSERT INTO deliveries (id, event, endpoint, next_at, created_at) VALUES (7, 1, 'a', 0, 0);
             INSERT INTO attempts (delivery, at, duration) VALUES (7, 0, 1);",
        )
        .unwrap();
        drop(old);
        let db = open(&path);
        let next = db.write(|db| {
            let kept: i64 = db.query_row("SELECT COUNT(*) FROM attempts WHERE delivery = 7", [], |row| row.get(0))?;
            assert_eq!(kept, 1);
            db.execute("DELETE FROM deliveries", [])?;
            db.execute("INSERT INTO deliveries (event, endpoint, next_at, created_at) VALUES (1, 'a', 0, 0)", [])?;
            Ok(db.last_insert_rowid())
        });
        assert_eq!(next.await.unwrap(), 8);
        let indexes = db.read(|db| {
            let sql = "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name LIKE 'deliveries_%'";
            Ok(db.query_row(sql, [], |row| row.get::<_, i64>(0))?)
        });
        assert_eq!(indexes.await.unwrap(), 4);
    }
}
