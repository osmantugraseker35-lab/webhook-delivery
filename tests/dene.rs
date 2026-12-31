//! `kanca --dene` hiçbir ayar istemeden dolu bir panelle açılır.

mod common;

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use common::wait_until;
use serde_json::Value;

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn deneme_modu_ornek_teslimlerle_acilir() {
    let child = Command::new(env!("CARGO_BIN_EXE_kanca"))
        .args(["--dene", "--tarayici-acma", "--addr", "127.0.0.1:0"])
        .env_remove("KANCA_TOKEN")
        .env_remove("KANCA_DB")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut process = Process(child);
    let mut line = String::new();
    BufReader::new(process.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let (server, token) = line.trim().strip_prefix("Panel: ").unwrap().split_once("/#anahtar=").unwrap();

    let client = reqwest::Client::new();
    let statuses = async || {
        let answer = client.get(format!("{server}/v1/deliveries")).bearer_auth(token).send().await.unwrap();
        let body: Value = answer.json().await.unwrap();
        body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["status"].clone(), d["last_result"].clone()))
            .collect::<Vec<_>>()
    };
    // muhasebe 3, kargo 2, rapor 4, eski sistem 1
    assert_eq!(statuses().await.len(), 10);
    wait_until("teslim edilen ve hata alan var", async || {
        let all = statuses().await;
        all.iter().any(|(status, _)| status == "delivered") && all.iter().any(|(_, result)| result == "500")
    })
    .await;
}

#[test]
fn anahtarsiz_baslamaz() {
    let folder = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kanca"))
        .current_dir(folder.path())
        .env_remove("KANCA_TOKEN")
        .env("KANCA_DB_KEY", common::DB_KEY)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("KANCA_TOKEN"));
}

#[test]
fn disariya_tls_olmadan_acilmaz() {
    let folder = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kanca"))
        .current_dir(folder.path())
        .args(["--addr", "0.0.0.0:0", "--token", common::TOKEN])
        .env_remove("KANCA_PLAIN_HTTP")
        .env_remove("KANCA_TLS_CERT")
        .env_remove("KANCA_TLS_KEY")
        .env("KANCA_DB_KEY", common::DB_KEY)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--tls-cert"));
    assert!(!folder.path().join("kanca.db").exists());
}
