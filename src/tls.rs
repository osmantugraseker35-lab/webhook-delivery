//! HTTPS. Sertifika dosyaları değişince sunucu yeniden başlatılmadan yenisi kullanılır.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs::default_provider;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::server::{ClientHello, ResolvesServerCert};
use tokio_rustls::rustls::sign::CertifiedKey;
use tokio_rustls::server::TlsStream;

use crate::error::{Error, Result};

const WATCH_EVERY: Duration = Duration::from_secs(2);
/// El sıkışmayı bitirmeyen bağlantı bu süre sonunda bırakılır.
const HANDSHAKE: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct Tls {
    pub cert: PathBuf,
    pub key: PathBuf,
}

impl Tls {
    fn load(&self) -> Result<CertifiedKey> {
        let bad = |what: &str, error: String| Error::Invalid(format!("TLS {what} okunamadı: {error}"));
        let chain = CertificateDer::pem_file_iter(&self.cert)
            .and_then(Iterator::collect::<std::result::Result<Vec<_>, _>>)
            .map_err(|error| bad("sertifikası", error.to_string()))?;
        let key = PrivateKeyDer::from_pem_file(&self.key).map_err(|error| bad("anahtarı", error.to_string()))?;
        // Sertifikayla anahtarın eşleştiği de burada denetlenir.
        CertifiedKey::from_der(chain, key, &default_provider()).map_err(|error| bad("sertifikası", error.to_string()))
    }

    fn changed(&self) -> [Option<SystemTime>; 2] {
        [&self.cert, &self.key].map(|path| std::fs::metadata(path).and_then(|data| data.modified()).ok())
    }
}

#[derive(Debug)]
struct Current(RwLock<Arc<CertifiedKey>>);

impl ResolvesServerCert for Current {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.read().unwrap().clone())
    }
}

/// El sıkışmaları ayrı görevlerde biten dinleyici: yavaş bir istemci ötekileri bekletmez.
pub struct Listener {
    ready: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    address: SocketAddr,
}

impl Listener {
    pub fn new(listener: TcpListener, tls: &Tls) -> Result<Listener> {
        let current = Arc::new(Current(RwLock::new(Arc::new(tls.load()?))));
        let mut config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|error| Error::Internal(error.to_string()))?
            .with_no_client_auth()
            .with_cert_resolver(current.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let address = listener.local_addr()?;
        let (sender, ready) = mpsc::channel(64);
        tokio::spawn(accept(listener, acceptor, sender));
        tokio::spawn(watch(tls.clone(), Arc::downgrade(&current)));
        Ok(Listener { ready, address })
    }
}

impl axum::serve::Listener for Listener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(connection) => connection,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        Ok(self.address)
    }
}

async fn accept(listener: TcpListener, acceptor: TlsAcceptor, ready: mpsc::Sender<(TlsStream<TcpStream>, SocketAddr)>) {
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = ready.closed() => return,
        };
        let Ok((stream, address)) = accepted else {
            sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (acceptor, ready) = (acceptor.clone(), ready.clone());
        tokio::spawn(async move {
            if let Ok(Ok(stream)) = timeout(HANDSHAKE, acceptor.accept(stream)).await {
                let _ = ready.send((stream, address)).await;
            }
        });
    }
}

async fn watch(tls: Tls, current: std::sync::Weak<Current>) {
    let mut seen = tls.changed();
    loop {
        sleep(WATCH_EVERY).await;
        let Some(current) = current.upgrade() else { return };
        let now = tls.changed();
        if now == seen {
            continue;
        }
        // Yarım yazılmış ya da eşleşmeyen dosyada eskisi kalır, sonraki turda yeniden denenir.
        match tls.load() {
            Ok(key) => {
                *current.0.write().unwrap() = Arc::new(key);
                seen = now;
                tracing::info!("TLS sertifikası yenilendi");
            }
            Err(error) => tracing::warn!(%error, "yeni TLS sertifikası alınamadı"),
        }
    }
}
