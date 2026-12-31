//! `kanca --dene`: hiçbir şey kurmadan bakmak için geçici veritabanı, hazır alıcılar ve örnek olaylar.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::time::sleep;

use crate::util::new_id;
use crate::{Error, Result};

const SLOW: Duration = Duration::from_secs(3);

/// Çıkınca silinen klasör.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(new_id("kanca"));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub fn db(&self) -> PathBuf {
        self.0.join("kanca.db")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn token() -> String {
    new_id("dene")
}

pub fn key() -> String {
    STANDARD.encode(rand::random::<[u8; 32]>())
}

/// Farklı huylu alıcıları açar, adreslerini döndürür.
async fn receivers() -> Result<String> {
    let calls = Arc::new(AtomicU32::new(0));
    let router = Router::new()
        .route("/muhasebe", post(async || "Alındı, fatura kesilecek."))
        .route(
            "/kargo",
            post(async move || match calls.fetch_add(1, Relaxed) % 3 {
                2 => (StatusCode::OK, "Alındı."),
                _ => (StatusCode::SERVICE_UNAVAILABLE, "Bakımdayız, sonra gel."),
            }),
        )
        .route(
            "/rapor",
            post(async || {
                sleep(SLOW).await;
                "Alındı ama yavaş."
            }),
        )
        .route("/eski-sistem", post(async || (StatusCode::INTERNAL_SERVER_ERROR, "Beklenmeyen hata.")));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    tokio::spawn(axum::serve(listener, router).into_future());
    Ok(format!("http://{address}"))
}

/// Uç noktaları ve olayları, dışarıdan biri gibi API üzerinden ekler.
pub async fn fill(server: &str, token: &str) -> Result<()> {
    let client = reqwest::Client::new();
    let send = async |path: &str, body: Value| -> Result<()> {
        let request = client.post(format!("{server}/v1/{path}")).header(AUTHORIZATION, format!("Bearer {token}"));
        let answer = request.header(CONTENT_TYPE, "application/json").body(body.to_string()).send().await;
        let failed = |error: reqwest::Error| Error::Internal(error.to_string());
        answer.map_err(failed)?.error_for_status().map_err(failed)?;
        Ok(())
    };
    let to = receivers().await?;
    for (name, description, events) in [
        ("muhasebe", "Hep çalışan alıcı", vec!["siparis.*"]),
        ("kargo", "Üç istekten ikisinde bakımda", vec!["siparis.odendi"]),
        ("rapor", "3 saniyede cevap veriyor", vec![]),
        ("eski-sistem", "Her seferinde hata veriyor", vec!["siparis.iptal"]),
    ] {
        send("endpoints", json!({ "url": format!("{to}/{name}"), "description": description, "events": events }))
            .await?;
    }
    for (name, role, events) in
        [("Mağaza uygulaması", "publisher", vec!["siparis.*", "uye.*"]), ("Destek ekibi", "viewer", vec![])]
    {
        send("users", json!({ "name": name, "role": role, "events": events })).await?;
    }
    for (kind, data) in [
        ("siparis.odendi", json!({ "siparis": 4821, "tutar": 249.90 })),
        ("siparis.odendi", json!({ "siparis": 4822, "tutar": 89.50 })),
        ("siparis.iptal", json!({ "siparis": 4819, "neden": "müşteri vazgeçti" })),
        ("uye.katildi", json!({ "uye": 117 })),
    ] {
        send("events", json!({ "type": kind, "data": data })).await?;
    }
    Ok(())
}

/// Paneli varsayılan tarayıcıda açar. Açılamazsa adres zaten uçbirimde yazıyor.
pub fn browse(address: &str) {
    let (program, before): (&str, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    let _ = std::process::Command::new(program).args(before).arg(address).spawn();
}
