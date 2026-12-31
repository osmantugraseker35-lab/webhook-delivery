mod common;

use std::time::Duration;

use common::{Receiver, serve, wait_until};
use reqwest::Method;
use serde_json::json;

#[tokio::test]
async fn imzali_istek_gider() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    let (_, secret) = server.api.endpoint(&receiver.at("ok"), &[]).await;
    let id = server.api.publish("siparis.yeni", json!({ "tutar": 12.50, "not": "çay" })).await;

    let request = &receiver.wait_for("ok", 1).await[0];
    let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
    assert_eq!(body["type"], "siparis.yeni");
    assert_eq!(body["data"], json!({ "tutar": 12.50, "not": "çay" }));
    assert_eq!(request.header("webhook-id"), id);
    let seconds: i64 = request.header("webhook-timestamp").parse().unwrap();
    let key = kanca::signature::decode_secret(&secret).unwrap();
    let expected = kanca::signature::header([key.as_slice()].into_iter(), &id, seconds, request.body.as_bytes());
    assert_eq!(request.header("webhook-signature"), expected);
}

#[tokio::test]
async fn basarisiz_teslim_ayni_govdeyle_yeniden_denenir() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    server.api.endpoint(&receiver.at("sonra/2"), &[]).await;
    let id = server.api.publish("a", json!(1)).await;

    let requests = receiver.wait_for("sonra/2", 3).await;
    assert!(requests.iter().all(|r| r.body == requests[0].body && r.header("webhook-id") == id));
    wait_until("teslim edildi", async || server.api.get("/v1/deliveries").await["data"][0]["status"] == "delivered")
        .await;
    let list = server.api.get(&format!("/v1/deliveries?event={id}")).await;
    let detail = server.api.get(&format!("/v1/deliveries/{}", list["data"][0]["id"])).await;
    let codes: Vec<_> = detail["history"].as_array().unwrap().iter().map(|a| a["status"].clone()).collect();
    assert_eq!(codes, [500, 500, 200]);
}

#[tokio::test]
async fn denemeler_bitince_birakir_elle_yeniden_baslar() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    let (endpoint, _) = server.api.endpoint(&receiver.at("durum/503"), &[]).await;
    server.api.publish("a", json!(1)).await;
    let failed = async || {
        let list = server.api.get("/v1/deliveries?status=failed").await;
        list["data"].as_array().unwrap().len() == 1
    };
    wait_until("vazgeçildi", failed).await;
    assert_eq!(receiver.requests("durum/503").len(), 4);

    let (_, body) = server.api.send(Method::POST, &format!("/v1/endpoints/{endpoint}/retry"), json!(null)).await;
    assert_eq!(body["retried"], 1);
    receiver.wait_for("durum/503", 8).await;
}

#[tokio::test]
async fn cevap_vermeyen_alici_otekileri_bekletmez() {
    let server = serve(|config| {
        // Yavaş CI makinesinde elli yayın sürerken ilk denemeler zaman aşımına uğramasın.
        config.timeout = Duration::from_secs(120);
        config.in_flight = 20;
    })
    .await;
    let receiver = Receiver::start().await;
    server.api.endpoint(&receiver.at("yavas"), &[]).await;
    server.api.endpoint(&receiver.at("ok"), &[]).await;
    for i in 0..50 {
        server.api.publish("a", json!(i)).await;
    }
    receiver.wait_for("ok", 50).await;
    assert_eq!(receiver.requests("yavas").len(), 4, "uç nokta başına sınır 4");
}

#[tokio::test]
async fn zaman_asimi_denemeye_yazilir() {
    let server = serve(|config| {
        config.timeout = Duration::from_millis(100);
        config.retries.clear();
    })
    .await;
    let receiver = Receiver::start().await;
    server.api.endpoint(&receiver.at("yavas"), &[]).await;
    server.api.publish("a", json!(1)).await;
    wait_until("vazgeçildi", async || {
        server.api.get("/v1/deliveries").await["data"][0]["last_result"] == "100 ms içinde cevap gelmedi"
    })
    .await;
}

#[tokio::test]
async fn suzgec_ve_kapali_uc_nokta() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    server.api.endpoint(&receiver.at("ok/hepsi"), &[]).await;
    server.api.endpoint(&receiver.at("ok/siparis"), &["siparis.*"]).await;
    let (closed, _) = server.api.endpoint(&receiver.at("ok/kapali"), &[]).await;
    server.api.send(Method::PATCH, &format!("/v1/endpoints/{closed}"), json!({ "enabled": false })).await;

    server.api.publish("siparis.yeni", json!(1)).await;
    server.api.publish("fatura.yeni", json!(2)).await;
    receiver.wait_for("ok/hepsi", 2).await;
    receiver.wait_for("ok/siparis", 1).await;
    server.server.stop().await.unwrap();
    assert_eq!(receiver.requests("ok/siparis").len(), 1);
    assert!(receiver.requests("ok/kapali").is_empty());
}

#[tokio::test]
async fn kapatilinca_bekleyenler_acilinca_gider() {
    let server = serve(|config| config.retries = vec![Duration::from_millis(300); 5]).await;
    let receiver = Receiver::start().await;
    let (id, _) = server.api.endpoint(&receiver.at("durum/500"), &[]).await;
    let path = format!("/v1/endpoints/{id}");
    server.api.publish("a", json!(1)).await;
    receiver.wait_for("durum/500", 1).await;
    server.api.send(Method::PATCH, &path, json!({ "enabled": false, "url": receiver.at("ok") })).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(receiver.requests("ok").is_empty());
    server.api.send(Method::PATCH, &path, json!({ "enabled": true })).await;
    receiver.wait_for("ok", 1).await;
}

#[tokio::test]
async fn anahtar_degisirken_iki_imza_birden_gider() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    let (id, old) = server.api.endpoint(&receiver.at("ok"), &[]).await;
    let (_, body) = server.api.send(Method::POST, &format!("/v1/endpoints/{id}/secret/rotate"), json!(null)).await;
    let new = body["secret"].as_str().unwrap();
    assert_ne!(new, old);
    server.api.publish("a", json!(1)).await;

    let request = &receiver.wait_for("ok", 1).await[0];
    let keys = [new, old.as_str()].map(|s| kanca::signature::decode_secret(s).unwrap());
    let expected = kanca::signature::header(
        keys.iter().map(Vec::as_slice),
        request.header("webhook-id"),
        request.header("webhook-timestamp").parse().unwrap(),
        request.body.as_bytes(),
    );
    assert_eq!(request.header("webhook-signature"), expected);
}

#[tokio::test]
async fn kapanirken_yoldaki_istek_beklenir() {
    let server = serve(|config| config.timeout = Duration::from_secs(5)).await;
    let folder = server.folder;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new().fallback(async || tokio::time::sleep(Duration::from_millis(300)).await);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    server.api.endpoint(&url, &[]).await;
    server.api.publish("a", json!(1)).await;
    wait_until("istek yolda", async || {
        let text = server.api.request(Method::GET, "/metrics").send().await.unwrap().text().await.unwrap();
        text.contains("kanca_requests_in_flight 1")
    })
    .await;
    server.server.stop().await.unwrap();

    let db = rusqlite::Connection::open(folder.path().join("kanca.db")).unwrap();
    let status: String = db.query_row("SELECT status FROM deliveries", [], |row| row.get(0)).unwrap();
    assert_eq!(status, "delivered");
}

/// İstemci cevabı beklemeden koparsa işleyici yarıda kalır. Olay yazıldıysa yine de gönderilmeli.
#[tokio::test]
async fn istemci_koparsa_yazilan_olay_yine_gider() {
    use tokio::io::AsyncWriteExt;

    const REQUESTS: u64 = 60;
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    // Her olayın alıcısı ayrı, yoksa bir sonraki olay unutulanı da uyandırır ve hatayı gizler.
    for i in 0..REQUESTS {
        server.api.endpoint(&receiver.at("ok"), &[&format!("a{i}")]).await;
    }
    let address = server.api.base.strip_prefix("http://").unwrap();
    for i in 0..REQUESTS {
        let body = format!(r#"{{"type":"a{i}","data":1}}"#);
        let request = format!(
            "POST /v1/events HTTP/1.1\r\nhost: {address}\r\nauthorization: Bearer {}\r\ncontent-length: {}\r\n\r\n{body}",
            common::TOKEN,
            body.len()
        );
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_micros(i * 50)).await;
    }
    wait_until("sıra boşaldı", async || {
        server.api.get("/v1/deliveries?status=pending").await["data"].as_array().unwrap().is_empty()
    })
    .await;
    assert!(!receiver.requests("ok").is_empty());
}
