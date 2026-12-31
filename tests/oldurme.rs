//! Sunucu süreci yük altındayken defalarca zorla öldürülür. "Kabul edildi" cevabı
//! verilmiş her olayın alıcıya en az bir kez ulaşması gerekir.
//!
//! İkinci testte aynı veritabanını iki süreç paylaşır ve sırayla ikisinden biri ölür.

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
    launch_with(db, address, &[])
}

fn launch_with(db: &Path, address: &str, more: &[&str]) -> Process {
    let child = Command::new(env!("CARGO_BIN_EXE_kanca"))
        .env("KANCA_DB_KEY", common::DB_KEY)
        .args(["--addr", address, "--token", TOKEN, "--allow-private", "--retries", "50ms,50ms,50ms,50ms,50ms,50ms"])
        .args(more)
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

/// Biri ölüyken öteki kabul etmeyi sürdürür, ölenin uç noktalarını da devralır.
#[tokio::test(flavor = "multi_thread")]
async fn iki_surecten_biri_olunce_oteki_surdurur() {
    const ENDPOINTS: usize = 6;
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let receiver = Receiver::start().await;
    let addresses = [free_address(), free_address()];
    let apis = addresses.each_ref().map(|address| Api::new(format!("http://{address}")));
    let open = |i: usize| launch_with(&db, &addresses[i], &["--takeover", "1s"]);
    let mut processes = [open(0), open(1)];
    for api in &apis {
        wait_ready(api).await;
    }
    for i in 0..ENDPOINTS {
        apis[0].endpoint(&receiver.at(&format!("ok/{i}")), &[]).await;
    }

    let accepted = Arc::new(Mutex::new(HashSet::new()));
    let publishers: Vec<_> = (0..4)
        .map(|n| {
            let (apis, accepted) = (apis.clone(), accepted.clone());
            tokio::spawn(async move {
                let mut turn: usize = n;
                loop {
                    let body = json!({ "type": "yuk", "data": turn }).to_string();
                    // Ölü sunucuya denk gelen, yük dengeleyicinin yapacağı gibi ötekine geçer.
                    match apis[turn % 2].request(Method::POST, "/v1/events").body(body).send().await {
                        Ok(response) => {
                            if let Ok(answer) = response.json::<Value>().await {
                                accepted.lock().unwrap().insert(answer["id"].as_str().unwrap().to_string());
                            }
                            sleep(Duration::from_millis(2)).await;
                        }
                        Err(_) => turn += 1,
                    }
                    turn += 2 * usize::from(turn.is_multiple_of(7)) + usize::from(turn.is_multiple_of(5));
                }
            })
        })
        .collect();

    for round in 0..4 {
        sleep(Duration::from_millis(500)).await;
        processes[round % 2].kill();
        let before = accepted.lock().unwrap().len();
        // Ölü sayılması 1 sn sürer, uç noktaların hepsi kalan sunucuya geçmeli.
        let left = &apis[(round + 1) % 2];
        wait_until("kalan sunucu hepsini aldı", async || {
            let servers = left.get("/v1/servers").await;
            let servers = servers["data"].as_array().unwrap();
            servers.len() == 1 && servers[0]["endpoints"] == ENDPOINTS
        })
        .await;
        wait_until("tek sunucu kalınca kabul sürüyor", async || accepted.lock().unwrap().len() > before).await;
        processes[round % 2] = open(round % 2);
        wait_ready(&apis[round % 2]).await;
    }
    publishers.iter().for_each(|task| task.abort());
    let accepted = accepted.lock().unwrap().clone();
    let missing = |i: usize| {
        let requests = receiver.requests(&format!("ok/{i}"));
        let seen: HashSet<&str> = requests.iter().map(|r| r.header("webhook-id")).collect();
        accepted.iter().filter(|id| !seen.contains(id.as_str())).count()
    };
    wait_until("hepsi ulaştı", async || (0..ENDPOINTS).all(|i| missing(i) == 0)).await;
    let total: usize = (0..ENDPOINTS).map(|i| receiver.requests(&format!("ok/{i}")).len()).sum();
    println!("4 öldürme, {} kabul edilen olay, {} fazladan istek", accepted.len(), total - accepted.len() * ENDPOINTS);
    assert!(accepted.len() > 100, "yük oluşmadı");
}
