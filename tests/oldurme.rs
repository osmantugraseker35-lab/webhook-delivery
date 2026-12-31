//! Sunucu süreci yük altındayken defalarca zorla öldürülür. "Kabul edildi" cevabı
//! verilmiş her olayın alıcıya en az bir kez ulaşması gerekir.

mod common;

use std::collections::HashSet;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Api, Receiver, TOKEN, wait_until};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::sleep;

const ROUNDS: usize = 12;
const PUBLISHERS: usize = 8;

/// Test yarıda düşerse sunucu arkada çalışır kalmasın.
struct Process(Child);

impl Process {
    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
    }
}

fn launch(db: &Path, address: &str) -> Process {
    let child = Command::new(env!("CARGO_BIN_EXE_kanca"))
        .args(["--addr", address, "--token", TOKEN, "--allow-private", "--retries", "50ms,50ms,50ms,50ms,50ms,50ms"])
        .arg("--db")
        .arg(db)
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    Process(child)
}

fn free_address() -> String {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string()
}

async fn wait_ready(api: &Api) {
    wait_until("sunucu açıldı", async || api.request(Method::GET, "/healthz").send().await.is_ok()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn kabul_edilen_hicbir_olay_kaybolmaz() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let receiver = Receiver::start().await;
    let address = free_address();
    let api = Arc::new(Api::new(format!("http://{address}")));

    let mut process = launch(&db, &address);
    wait_ready(&api).await;
    api.endpoint(&receiver.at("ok"), &[]).await;

    let accepted = Arc::new(Mutex::new(HashSet::new()));
    let counter = Arc::new(AtomicU64::new(0));
    let publishers: Vec<_> = (0..PUBLISHERS)
        .map(|_| {
            let (api, accepted, counter) = (api.clone(), accepted.clone(), counter.clone());
            tokio::spawn(async move {
                loop {
                    let body = json!({ "type": "yuk", "data": counter.fetch_add(1, Ordering::Relaxed) }).to_string();
                    // Süreç ölüyken hata almak beklenen durum, o olay kabul edilmiş sayılmaz.
                    let Ok(response) = api.request(Method::POST, "/v1/events").body(body).send().await else {
                        sleep(Duration::from_millis(5)).await;
                        continue;
                    };
                    if let Ok(answer) = response.json::<Value>().await {
                        accepted.lock().unwrap().insert(answer["id"].as_str().unwrap().to_string());
                    }
                }
            })
        })
        .collect();

    for round in 0..ROUNDS {
        sleep(Duration::from_millis(40 + 37 * (round as u64 * 7 % 11))).await;
        process.kill();
        process = launch(&db, &address);
        wait_ready(&api).await;
    }
    publishers.iter().for_each(|task| task.abort());

    wait_until("sıra boşaldı", async || {
        api.get("/v1/deliveries?status=pending&limit=1").await["data"].as_array().unwrap().is_empty()
    })
    .await;
    process.kill();

    let received = receiver.requests("ok");
    let unique: HashSet<&str> = received.iter().map(|r| r.header("webhook-id")).collect();
    let accepted = accepted.lock().unwrap();
    let lost: Vec<_> = accepted.iter().filter(|id| !unique.contains(id.as_str())).collect();
    println!(
        "{ROUNDS} öldürme, {} kabul edilen olay, {} kayıp, {} yinelenen istek",
        accepted.len(),
        lost.len(),
        received.len() - unique.len()
    );
    assert!(accepted.len() > 100, "yük oluşmadı");
    assert!(lost.is_empty(), "kaybolanlar: {lost:?}");

    let check: String =
        rusqlite::Connection::open(&db).unwrap().query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
    assert_eq!(check, "ok");
}
