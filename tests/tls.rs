//! `--tls-cert` ile gerçek HTTPS isteği ve sertifikanın yeniden başlatmadan yenilenmesi.

mod common;

use std::path::Path;
use std::time::Duration;

use common::{TOKEN, config, wait_until};
use reqwest::{Certificate, Client};
use tokio::net::TcpListener;

/// Yeni bir sertifika yazar ve döndürür.
fn issue(folder: &Path) -> String {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    std::fs::write(folder.join("cert.pem"), made.cert.pem()).unwrap();
    std::fs::write(folder.join("key.pem"), made.signing_key.serialize_pem()).unwrap();
    made.cert.pem()
}

/// Her seferinde yeni istemci: eskisi TLS oturumunu sürdürüp sertifikaya yeniden bakmazdı.
fn trusting(cert: &str) -> Client {
    Client::builder().tls_certs_only([Certificate::from_pem(cert.as_bytes()).unwrap()]).build().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn https_sunulur_ve_sertifika_yenilenir() {
    let folder = tempfile::tempdir().unwrap();
    let first = issue(folder.path());
    let mut config = config(folder.path().join("kanca.db"));
    config.tls = Some(kanca::Tls { cert: folder.path().join("cert.pem"), key: folder.path().join("key.pem") });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = kanca::start(config, listener).await.unwrap();

    let url = format!("https://localhost:{port}/v1/me");
    assert_eq!(trusting(&first).get(&url).bearer_auth(TOKEN).send().await.unwrap().status(), 200);
    assert!(Client::new().get(format!("http://localhost:{port}/healthz")).send().await.is_err());

    // Yarım yazılmış dosyada eski sertifika kalır.
    std::fs::write(folder.path().join("cert.pem"), "-----BEGIN CERTIFICATE-----\n").unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(trusting(&first).get(&url).send().await.is_ok());

    let second = issue(folder.path());
    wait_until("yeni sertifika sunuluyor", async || trusting(&second).get(&url).send().await.is_ok()).await;
    assert!(trusting(&first).get(&url).send().await.is_err());
    server.stop().await.unwrap();
}
