//! Webhook teslim sunucusu. Başlangıç noktası [`start`].

mod api;
mod db;
pub mod demo;
mod dispatcher;
mod error;
mod guard;
mod metrics;
mod sender;
mod share;
pub mod signature;
mod store;
mod users;
pub mod util;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::sleep;

pub use error::{Error, Result};

const CLEANUP_EVERY: Duration = Duration::from_secs(60);
const CLEANUP_BATCH: usize = 500;

pub struct Config {
    pub db: PathBuf,
    /// Her yetkiye sahip kurulum anahtarı. En az bir yönetici varsa boş bırakılabilir.
    pub token: Option<String>,
    pub retries: Vec<Duration>,
    pub timeout: Duration,
    pub per_endpoint: usize,
    pub in_flight: usize,
    pub allow_private: bool,
    pub disable_after: Duration,
    pub retention: Duration,
    pub secret_overlap: Duration,
    /// Aynı veritabanındaki bir sunucu bu kadar süre haber vermezse işleri ötekilere geçer.
    pub takeover: Duration,
}

pub struct Server {
    stop: watch::Sender<bool>,
    http: JoinHandle<std::io::Result<()>>,
    dispatcher: JoinHandle<Result<()>>,
    cleaner: JoinHandle<()>,
}

impl Server {
    /// Yeni istek almayı bırakır, yoldaki gönderimlerin bitmesini bekler.
    pub async fn stop(self) -> Result<()> {
        let _ = self.stop.send(true);
        self.cleaner.abort();
        let internal = |error: tokio::task::JoinError| Error::Internal(error.to_string());
        self.http.await.map_err(internal)??;
        self.dispatcher.await.map_err(internal)?
    }
}

pub async fn start(config: Config, listener: TcpListener) -> Result<Server> {
    let db = db::Db::open(&config.db, store::SCHEMA, share::CLEAR)?;
    if config.token.is_none() && !db.read(users::has_admin).await? {
        return Err(Error::Invalid("Yönetici yok. İlk açılışta KANCA_TOKEN ver, sonra panelden yönetici ekle.".into()));
    }
    let metrics = Arc::new(metrics::Metrics::default());
    let (signals, inbox) = mpsc::unbounded_channel();
    let (stop, stopped) = watch::channel(false);

    let dispatcher = dispatcher::Dispatcher {
        db: db.clone(),
        sender: sender::Sender::new(config.timeout, config.allow_private)?,
        policy: Arc::new(store::Policy { retries: config.retries, disable_after: config.disable_after }),
        metrics: metrics.clone(),
        limits: dispatcher::Limits { per_endpoint: config.per_endpoint, total: config.in_flight },
        signals: signals.clone(),
        me: share::Member {
            id: util::new_id("srv"),
            name: server_name(&listener)?,
            started: util::now(),
            takeover: config.takeover,
        },
        writes: db::Db::watch(&config.db)?,
    };
    let shared = api::Shared {
        db: db.clone(),
        door: users::Door::new(config.token.as_deref()),
        server: dispatcher.me.id.clone(),
        allow_private: config.allow_private,
        secret_overlap: config.secret_overlap,
        takeover: config.takeover,
        metrics,
        signals,
    };
    // İlk sağlık sorusu dağıtıcının ilk turundan önce gelebilir.
    let me = dispatcher.me.clone();
    db.write(move |db| share::share(db, &me, &HashSet::new(), false, util::now())).await?;

    let mut http_stop = stopped.clone();
    let http = axum::serve(listener, api::router(Arc::new(shared))).with_graceful_shutdown(async move {
        let _ = http_stop.wait_for(|stop| *stop).await;
    });
    Ok(Server {
        stop,
        http: tokio::spawn(http.into_future()),
        dispatcher: tokio::spawn(dispatcher.run(inbox, stopped)),
        cleaner: tokio::spawn(clean(db, config.retention)),
    })
}

fn server_name(listener: &TcpListener) -> Result<String> {
    let host = ["HOSTNAME", "COMPUTERNAME"].into_iter().find_map(|name| std::env::var(name).ok());
    let address = listener.local_addr()?;
    Ok(host.map_or_else(|| address.to_string(), |host| format!("{host}, {address}")))
}

async fn clean(db: db::Db, retention: Duration) {
    loop {
        let before = util::now() - retention.as_millis() as i64;
        let cleaned = db.write(move |db| {
            users::delete_old_log(db, before)?;
            store::delete_old(db, before, CLEANUP_BATCH)
        });
        match cleaned.await {
            // Daha çok olabilir, beklemeden devam.
            Ok(CLEANUP_BATCH) => continue,
            Ok(_) => {}
            Err(error) => tracing::error!(%error, "eski olaylar silinemedi"),
        }
        sleep(CLEANUP_EVERY).await;
    }
}
