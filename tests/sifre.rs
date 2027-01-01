//! Diskte düz metin kalmaz, 0.3 veritabanı kayıpsız yükselir, yanlış anahtar hiçbir şeyi bozmaz.

mod common;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use common::{Api, DB_KEY, TOKEN, config};
use kanca::KeySource;
use reqwest::Method;
use rusqlite::{Connection, params};
use serde_json::json;
use tokio::net::TcpListener;

const SECRETS: [&str; 7] = [
    "Gizli Kişi Adı",
    "gizli-alici.example",
    "gizli uç nokta açıklaması",
    "gizli gövde metni",
    "gizli alıcı cevabı",
    "gizli bağlantı hatası",
    "gizli-imza-anahtari-0123456789",
];

/// Klasördeki veritabanı, WAL ve öbür dosyaların hiçbirinde geçmemeli.
fn assert_no_plaintext(folder: &Path) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        // Açık sunucunun kilit dosyası Windows'ta okunamaz, içi zaten boştur.
        let Ok(bytes) = fs::read(&path) else { continue };
        for secret in SECRETS {
            let found = bytes.windows(secret.len()).any(|part| part == secret.as_bytes());
            assert!(!found, "{secret:?} düz metin olarak {} içinde", path.display());
        }
    }
}

/// 0.3'ün yazdığı gibi: şifresiz, `events` sayısı kadar olay.
fn old_database(path: &Path, events: usize) {
    let mut db = Connection::open(path).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.execute_batch(include_str!("schema-0.3.sql")).unwrap();
    let transaction = db.transaction().unwrap();
    let [name, host, description, body, response, error, secret] = SECRETS;
    let url = format!("https://{host}/kanca");
    transaction
        .execute(
            "INSERT INTO endpoints (id, url, description, events, secret, enabled, created_at)
             VALUES ('ep_1', ?1, ?2, '[]', ?3, 0, 0)",
            params![url, description, secret.as_bytes()],
        )
        .unwrap();
    for i in 1..=events {
        let body = format!(r#"{{"type":"a","data":"{body} {i} {}"}}"#, "x".repeat(500));
        transaction
            .execute(
                "INSERT INTO events (seq, id, type, body, digest, created_at) VALUES (?1, ?2, 'a', ?3, x'00', ?4)",
                params![i as i64, format!("evt_{i}"), body, i64::MAX / 2],
            )
            .unwrap();
        transaction
            .execute(
                "INSERT INTO deliveries (id, event, endpoint, status, next_at, created_at)
                 VALUES (?1, ?1, 'ep_1', 'failed', 0, 0)",
                [i as i64],
            )
            .unwrap();
        transaction
            .execute(
                "INSERT INTO attempts (delivery, at, duration, error, response) VALUES (?1, 0, 1, ?2, ?3)",
                params![i as i64, error, response],
            )
            .unwrap();
    }
    transaction
        .execute(
            "INSERT INTO users (id, name, role, events, digest, ending, created_at)
             VALUES ('usr_1', ?1, 'viewer', '[]', x'01', 'abcd', 0)",
            [name],
        )
        .unwrap();
    transaction
        .execute(
            "INSERT INTO log (at, user, action, target) VALUES (?1, ?2, 'endpoint.add', ?3)",
            params![i64::MAX / 2, name, url],
        )
        .unwrap();
    transaction.commit().unwrap();
}

/// Sunucuyu açar ve eski kayıtların API'den eksiksiz okunduğunu denetler.
async fn everything_is_there(path: &Path, events: usize) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Api::new(format!("http://{}", listener.local_addr().unwrap()));
    let server = kanca::start(config(path.into()), listener).await.unwrap();
    let [name, host, description, body, response, error, _] = SECRETS;
    let endpoint = &api.get("/v1/endpoints").await["data"][0];
    assert_eq!(endpoint["url"], format!("https://{host}/kanca"));
    assert_eq!(endpoint["description"], description);
    assert_eq!(api.get("/v1/users").await["data"][0]["name"], name);
    let log = api.get("/v1/log?limit=200").await;
    assert!(log["data"].as_array().unwrap().iter().any(|entry| entry["user"] == name), "{log}");
    let secret = api.get("/v1/endpoints/ep_1/secret").await;
    assert!(secret["secret"].as_str().unwrap().starts_with("whsec_"));
    for i in [1, events] {
        let delivery = api.get(&format!("/v1/deliveries/{i}")).await;
        assert!(delivery["body"].as_str().unwrap().contains(&format!("{body} {i} ")), "{delivery}");
        assert_eq!(delivery["history"][0]["response"], response);
        assert_eq!(delivery["last_result"], error);
    }
    // Şifreli kayıtlar açıkken yazılanlar da düz durmaz.
    let (status, added) =
        api.send(Method::POST, "/v1/users", json!({ "name": format!("{name} 2"), "role": "viewer" })).await;
    assert_eq!(status, 201, "{added}");
    let (status, _) = api.send(Method::POST, "/v1/users", json!({ "name": name, "role": "viewer" })).await;
    assert_eq!(status, 409);
    api.publish("a", json!(body)).await;
    assert_no_plaintext(path.parent().unwrap());
    api.send(Method::DELETE, &format!("/v1/users/{}", added["id"].as_str().unwrap()), json!({})).await;
    server.stop().await.unwrap();
    assert_no_plaintext(path.parent().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn eski_veritabani_kayipsiz_sifrelenir() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanca.db");
    old_database(&path, 200);
    everything_is_there(&path, 200).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn okuyucu_acikken_temiz_sayilmaz() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanca.db");
    old_database(&path, 200);
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN; SELECT COUNT(*) FROM events;").unwrap();
    let version = || -> i64 { reader.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap() };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = kanca::start(config(path.clone()), listener).await.unwrap();
    server.run(async {}).await.unwrap();
    reader.execute_batch("COMMIT").unwrap();
    assert_eq!(version(), 1, "WAL boşaltılamadan temiz sayıldı");
    drop(reader);

    everything_is_there(&path, 200).await;
    let after: i64 = Connection::open(&path).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(after, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn ortusen_yeniden_baslatmalarda_temizlik_okuyucu_kapaninca_biter() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanca.db");
    old_database(&path, 200);
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN; SELECT COUNT(*) FROM events;").unwrap();

    let start = async || {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        kanca::start(config(path.clone()), listener).await.unwrap()
    };
    // Yeni süreç hep eskisi kapanmadan açılır, dosyayı tek başına tutan olmaz.
    let first = start().await;
    let second = start().await;
    first.run(async {}).await.unwrap();
    let third = start().await;
    second.run(async {}).await.unwrap();
    reader.execute_batch("COMMIT").unwrap();

    let clean = || reader.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap() == 2;
    let begin = std::time::Instant::now();
    while !clean() && begin.elapsed() < Duration::from_secs(30) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(clean(), "sunucu açıkken temizlik yeniden denenmedi");
    assert_no_plaintext(folder.path());
    third.run(async {}).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn yukseltme_yarida_oldurulse_de_kayit_kaybolmaz() {
    const EVENTS: usize = 20_000;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanca.db");
    old_database(&path, EVENTS);
    let version =
        || -> i64 { Connection::open(&path).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap() };
    let mut interrupted = 0;
    let mut wait = 10;
    while version() < 2 {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kanca"))
            .args(["--addr", "127.0.0.1:0", "--token", TOKEN, "--db"])
            .arg(&path)
            .env("KANCA_DB_KEY", DB_KEY)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(wait));
        child.kill().unwrap();
        child.wait().unwrap();
        interrupted += usize::from(version() < 2);
        wait = wait * 5 / 4 + 5;
    }
    assert!(interrupted > 0, "hiç yarıda kesilemedi");
    println!("{interrupted} kez yarıda kesildi");
    let count: i64 =
        Connection::open(&path).unwrap().query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0)).unwrap();
    assert_eq!(count, EVENTS as i64);
    everything_is_there(&path, EVENTS).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn yanlis_ya_da_kayip_anahtar_hicbir_seyi_degistirmez() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanca.db");
    old_database(&path, 5);
    everything_is_there(&path, 5).await;
    // Sunucunun iş parçacıkları kapansın, WAL dosyaya işlensin ki sonradan oynamasın.
    tokio::time::sleep(Duration::from_millis(500)).await;
    Connection::open(&path).unwrap().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    let before = fs::read(&path).unwrap();
    let wrong = KeySource { given: Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into()), file: None };
    let lost = KeySource { given: None, file: Some(folder.path().join("yok")) };
    for (key, message) in [(wrong, "anahtar yanlış"), (lost, "anahtarı bulunamadı")] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = config(path.clone());
        config.key = key;
        let error = kanca::start(config, listener).await.err().unwrap();
        assert!(error.to_string().contains(message), "{error}");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    assert!(!folder.path().join("yok").exists());
    everything_is_there(&path, 5).await;
}
