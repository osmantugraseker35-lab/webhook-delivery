//! SQLite'a erişim. Bütün yazmalar tek bir iş parçacığından geçer.
//!
//! Diske işlemek (fsync) pahalıdır. Yazan iş parçacığı kuyrukta bekleyen bütün
//! işleri tek işlemde toplar, bir kez fsync yapar ve hepsine birden cevap verir.
//! Çağıran cevabı aldığında verisi diskte demektir.
//!
//! Dosyayı aynı makinedeki birkaç süreç birlikte açabilir, yazma sırasını SQLite'ın
//! kilidi belirler. Ağ diskinde olmaz, WAL ortak bellek ister.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};

use crate::error::{Error, Result};

const MAX_BATCH: usize = 512;
const QUEUE: usize = 4096;
const READERS: usize = 4;
/// Başka bir süreç yazarken en çok bu kadar beklenir.
const PATIENCE_MS: i32 = 10_000;
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// Başka süreçlerin yazıp yazmadığına bu aralıkla bakılır.
const WATCH_EVERY: Duration = Duration::from_millis(25);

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
    permits: Semaphore,
    /// Dosyayı kullanan her sunucu bunu ortak kilitler. 0.2 ve öncesi tek başına kilitler, ikisi birlikte çalışmaz.
    _lock: File,
}

impl Db {
    /// `first`, dosyayı o sırada başka hiçbir süreç kullanmıyorsa çalışır.
    pub fn open(path: &Path, schema: &str, first: &str) -> Result<Db> {
        let lock = lock(path, || prepare(path, schema)?.execute_batch(first).map_err(Error::from))?;
        let connection = prepare(path, schema)?;
        let idle = (0..READERS).map(|_| reader(path)).collect::<Result<_, _>>()?;
        let (writer, jobs) = mpsc::channel(QUEUE);
        thread::Builder::new().name("yazar".into()).spawn(move || write_loop(connection, jobs))?;
        Ok(Db {
            writer,
            readers: Arc::new(Readers { idle: Mutex::new(idle), permits: Semaphore::new(READERS), _lock: lock }),
        })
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
        let _permit = self.readers.permits.acquire().await.map_err(|_| closed())?;
        tokio::task::spawn_blocking(move || {
            let connection = readers.idle.lock().unwrap().pop().expect("izin sayısı kadar bağlantı var");
            let result = work(&connection);
            readers.idle.lock().unwrap().push(connection);
            result
        })
        .await
        .map_err(|error| Error::Internal(error.to_string()))?
    }
}

fn closed() -> Error {
    Error::Internal("veritabanı kapandı".into())
}

fn prepare(path: &Path, schema: &str) -> Result<Connection> {
    let mut connection = Connection::open(path)?;
    connection.busy_handler(Some(wait_turn))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.execute_batch(schema)?;
    connection.set_prepared_statement_cache_capacity(64);
    Ok(connection)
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
            return Err(Error::Conflict("Veritabanını eski sürüm bir kanca kullanıyor, önce onu kapat.".into()));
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
