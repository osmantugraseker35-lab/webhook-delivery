use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use kanca::util::parse_duration;
use tokio::net::TcpListener;

/// Webhook teslim sunucusu.
#[derive(Parser)]
#[command(version)]
struct Options {
    /// Dinlenecek adres
    #[arg(long, env = "KANCA_ADDR", default_value = "127.0.0.1:8080")]
    addr: SocketAddr,
    /// Veritabanı dosyası, yoksa oluşturulur
    #[arg(long, env = "KANCA_DB", default_value = "kanca.db")]
    db: PathBuf,
    /// Her yetkiye sahip kurulum anahtarı, en az 16 karakter. Yönetici ekledikten sonra verilmeyebilir
    #[arg(long, env = "KANCA_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// Veritabanı anahtarının dosyası. KANCA_DB_KEY verilmişse kullanılmaz
    #[arg(long, env = "KANCA_KEY_FILE")]
    key_file: Option<PathBuf>,
    /// HTTPS sertifikası (PEM, zinciriyle). Dosya yenilenince yeniden başlatmadan alınır
    #[arg(long, env = "KANCA_TLS_CERT", requires = "tls_key")]
    tls_cert: Option<PathBuf>,
    /// HTTPS sertifikasının özel anahtarı (PEM)
    #[arg(long, env = "KANCA_TLS_KEY", requires = "tls_cert")]
    tls_key: Option<PathBuf>,
    /// TLS olmadan dışarıya açılmayı kabul et. Yalnızca önünde TLS'li ters vekil ya da kapalı bir ağ varsa
    #[arg(long, env = "KANCA_PLAIN_HTTP")]
    plain_http: bool,
    /// Kurmadan dene: geçici veritabanı, hazır alıcılar ve örnek olaylarla açılır, kapanınca silinir
    #[arg(long, conflicts_with_all = ["db", "token", "tls_cert"])]
    dene: bool,
    /// Denerken paneli tarayıcıda açma
    #[arg(long, requires = "dene")]
    tarayici_acma: bool,
    /// Başarısız denemelerden sonra sırayla beklenecek süreler
    #[arg(long, env = "KANCA_RETRIES", value_delimiter = ',', value_parser = parse_duration,
          default_value = "5s,5m,30m,2h,5h,10h,14h")]
    retries: Vec<Duration>,
    /// Alıcının cevap vermesi için tanınan süre
    #[arg(long, env = "KANCA_TIMEOUT", value_parser = parse_duration, default_value = "15s")]
    timeout: Duration,
    /// Bir uç noktaya aynı anda en çok bu kadar istek
    #[arg(long, env = "KANCA_PER_ENDPOINT", default_value_t = 10, value_parser = clap::value_parser!(u16).range(1..))]
    per_endpoint: u16,
    /// Toplamda aynı anda en çok bu kadar istek
    #[arg(long, env = "KANCA_IN_FLIGHT", default_value_t = 500, value_parser = clap::value_parser!(u16).range(1..))]
    in_flight: u16,
    /// http ve iç ağ adreslerine izin ver. Yalnızca geliştirme için
    #[arg(long, env = "KANCA_ALLOW_PRIVATE")]
    allow_private: bool,
    /// Uç nokta bu süre boyunca hep hata verirse kapatılır
    #[arg(long, env = "KANCA_DISABLE_AFTER", value_parser = parse_duration, default_value = "5d")]
    disable_after: Duration,
    /// Biten olaylar bu süre saklanır
    #[arg(long, env = "KANCA_RETENTION", value_parser = parse_duration, default_value = "30d")]
    retention: Duration,
    /// İmza anahtarı değişince eskisi bu süre daha geçerli kalır
    #[arg(long, env = "KANCA_SECRET_OVERLAP", value_parser = parse_duration, default_value = "24h")]
    secret_overlap: Duration,
    /// Aynı veritabanındaki sunuculardan biri bu kadar süre ses vermezse işlerini ötekiler alır
    #[arg(long, env = "KANCA_TAKEOVER", value_parser = parse_duration, default_value = "10s")]
    takeover: Duration,
}

#[tokio::main]
async fn main() -> ExitCode {
    let options = Options::parse();
    tracing_subscriber::fmt().with_target(false).with_writer(std::io::stderr).init();
    match run(options).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "kanca durdu");
            ExitCode::FAILURE
        }
    }
}

async fn run(mut options: Options) -> kanca::Result<()> {
    let folder = options.dene.then(kanca::demo::Folder::new).transpose()?;
    if let Some(folder) = &folder {
        options.db = folder.db();
        options.token = Some(kanca::demo::token());
        options.retries = [3, 5, 10, 20].map(Duration::from_secs).into();
        options.allow_private = true;
    }
    let token = options.token.filter(|token| !token.is_empty());
    if token.as_ref().is_some_and(|token| token.len() < 16) {
        return Err(kanca::Error::Invalid("Erişim anahtarı en az 16 karakter olmalı.".into()));
    }
    if options.takeover < Duration::from_secs(1) {
        return Err(kanca::Error::Invalid("--takeover en az 1s olmalı.".into()));
    }
    if options.allow_private && !options.dene {
        tracing::warn!("iç ağ adreslerine gönderim açık, bunu canlı ortamda kullanma");
    }
    let tls = options.tls_cert.zip(options.tls_key).map(|(cert, key)| kanca::Tls { cert, key });
    if tls.is_none() && !options.addr.ip().is_loopback() {
        if !options.plain_http {
            return Err(kanca::Error::Invalid(
                "Dışarıya TLS'siz açılmıyor: --tls-cert ve --tls-key ver. Önünde TLS'li bir ters vekil varsa \
                 --plain-http (ya da KANCA_PLAIN_HTTP=true) ile bunu kabul et."
                    .into(),
            ));
        }
        tracing::warn!("sunucu ağa açık ve TLS yok, anahtarlar düz metin gider");
    }
    let listener = TcpListener::bind(options.addr).await?;
    let address = listener.local_addr()?;
    // Deneme verisi kapanınca silinir, anahtarı da bellekte kalır.
    let given = if options.dene { Some(kanca::demo::key()) } else { std::env::var("KANCA_DB_KEY").ok() };
    let config = kanca::Config {
        db: options.db,
        token: token.clone(),
        retries: options.retries,
        timeout: options.timeout,
        per_endpoint: options.per_endpoint.into(),
        in_flight: options.in_flight.into(),
        allow_private: options.allow_private,
        disable_after: options.disable_after,
        retention: options.retention,
        secret_overlap: options.secret_overlap,
        takeover: options.takeover,
        key: kanca::KeySource { given: given.filter(|key| !key.is_empty()), file: options.key_file },
        tls,
        local_only: false,
    };
    let scheme = if config.tls.is_some() { "https" } else { "http" };
    let server = kanca::start(config, listener).await?;
    tracing::info!("{scheme}://{address} dinleniyor");
    if let Some(token) = token.filter(|_| options.dene) {
        let server = format!("http://{address}");
        kanca::demo::fill(&server, &token).await?;
        let panel = format!("{server}/#anahtar={token}");
        println!("Panel: {panel}\nKapatmak için Ctrl+C. Deneme verileri kapanınca silinir.");
        if !options.tarayici_acma {
            kanca::demo::browse(&panel);
        }
    }
    wait_for_signal().await?;
    tracing::info!("kapanıyor, yoldaki istekler bekleniyor");
    server.stop().await
}

async fn wait_for_signal() -> kanca::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result?,
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    Ok(())
}
