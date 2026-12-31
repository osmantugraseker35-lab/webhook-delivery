//! Sunucu pencereyle aynı süreçte, kendi iş parçacığında ve çalışma zamanında döner.

use std::fs;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot};

use crate::private;

const FIRST_PORT: u16 = 8080;

/// Panik kancası buraya haber verir, sunucu yarım çalışmaz.
static CRASHED: Notify = Notify::const_new();

pub fn watch_panics() {
    std::panic::set_hook(Box::new(|info| {
        tracing::error!(%info, "panik");
        CRASHED.notify_one();
    }));
}

/// `stop` gelene ya da sunucu durana kadar döner. Dinlemeye başlayınca `ready` portu alır.
pub fn serve(data: &Path, token: &str, stop: oneshot::Receiver<()>, ready: impl FnOnce(u16)) -> Result<(), String> {
    let runtime = tokio::runtime::Runtime::new().map_err(text)?;
    let result = runtime.block_on(async {
        fs::create_dir_all(data).map_err(text)?;
        private::lock(data).map_err(text)?;
        let listener = bind(data).await.map_err(text)?;
        let port = listener.local_addr().map_err(text)?.port();
        let server = kanca::start(config(data, token), listener).await.map_err(text)?;
        ready(port);
        tokio::select! {
            result = server.run(async {
                let _ = stop.await;
            }) => result.map_err(text),
            () = CRASHED.notified() => Err(crate::lang::t(crate::lang::CRASH).into()),
        }
    });
    runtime.shutdown_timeout(Duration::from_secs(2));
    result
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Komut satırındaki `kanca` ile aynı varsayılanlar.
fn config(data: &Path, token: &str) -> kanca::Config {
    let seconds = Duration::from_secs;
    kanca::Config {
        db: data.join("kanca.db"),
        token: Some(token.into()),
        retries: [5, 300, 1800, 7200, 18_000, 36_000, 50_400].map(seconds).into(),
        timeout: seconds(15),
        per_endpoint: 10,
        in_flight: 500,
        allow_private: std::env::var("KANCA_ALLOW_PRIVATE").is_ok_and(|value| value == "true"),
        disable_after: seconds(5 * 86_400),
        retention: seconds(30 * 86_400),
        secret_overlap: seconds(86_400),
        takeover: seconds(10),
        key: kanca::KeySource { given: None, file: Some(data.join("anahtar.bin")) },
        tls: None,
        local_only: true,
    }
}

/// Önce geçen açılıştaki port, sonra 8080, ikisi de doluysa boş herhangi biri.
async fn bind(data: &Path) -> std::io::Result<TcpListener> {
    let file = data.join("port.txt");
    let saved = fs::read_to_string(&file).ok().and_then(|text| text.trim().parse::<u16>().ok());
    for port in saved.into_iter().chain([FIRST_PORT]) {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        // Windows, başka program 0.0.0.0'da dinlerken de 127.0.0.1'e bağlanmaya izin verir.
        if TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok() {
            continue;
        }
        if let Ok(listener) = TcpListener::bind(address).await {
            let _ = fs::write(&file, port.to_string());
            return Ok(listener);
        }
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let _ = fs::write(&file, listener.local_addr()?.port().to_string());
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Mutex, PoisonError, mpsc};
    use std::thread;

    use super::*;

    /// Testlerin hepsi 8080'i dener, aynı anda çalışırlarsa birbirinin portunu görür.
    static PORTS: Mutex<()> = Mutex::new(());

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("kanca-masaustu-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn dolu_port_atlanir_ve_secilen_hatirlanir() {
        let _ports = PORTS.lock().unwrap_or_else(PoisonError::into_inner);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let data = folder("port");
        let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy_port = busy.local_addr().unwrap().port();
        fs::write(data.join("port.txt"), busy_port.to_string()).unwrap();
        let first = runtime.block_on(bind(&data)).unwrap().local_addr().unwrap().port();
        assert_ne!(first, busy_port);
        let second = runtime.block_on(bind(&data)).unwrap().local_addr().unwrap();
        assert_eq!(second.port(), first);
        assert!(second.ip().is_loopback());
    }

    #[test]
    fn durdurulunca_ve_cokunce_port_bosalir() {
        let _ports = PORTS.lock().unwrap_or_else(PoisonError::into_inner);
        let data = folder("durma");
        for crash in [false, true] {
            let (stop, stopped) = oneshot::channel();
            let (ready, port) = mpsc::channel();
            let folder = data.clone();
            let server = thread::spawn(move || serve(&folder, "0123456789abcdef", stopped, |port| ready.send(port).unwrap()));
            let port = port.recv().unwrap();
            if crash {
                CRASHED.notify_one();
            } else {
                stop.send(()).unwrap();
            }
            assert_eq!(server.join().unwrap().is_err(), crash);
            assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
        }
    }

    #[test]
    fn bozuk_veritabani_hata_dondurur() {
        let _ports = PORTS.lock().unwrap_or_else(PoisonError::into_inner);
        let data = folder("bozuk");
        fs::write(data.join("kanca.db"), "bu bir veritabanı değil".repeat(100)).unwrap();
        let (_stop, stopped) = oneshot::channel();
        assert!(serve(&data, "0123456789abcdef", stopped, |_| panic!("açılmamalıydı")).is_err());
    }
}
