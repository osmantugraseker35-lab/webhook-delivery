mod common;

use common::{Receiver, TOKEN, serve, wait_until};
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test]
async fn anahtarsiz_girilemez() {
    let server = serve(|_| {}).await;
    let client = reqwest::Client::new();
    let url = format!("{}/v1/endpoints", server.api.base);
    for request in
        [client.get(&url), client.get(&url).bearer_auth("yanlis"), client.get(&url).basic_auth("a", Some(TOKEN))]
    {
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), 401);
        assert!(response.json::<Value>().await.unwrap()["error"].is_string());
    }
    for open in ["/", "/healthz"] {
        assert_eq!(client.get(format!("{}{open}", server.api.base)).send().await.unwrap().status(), 200);
    }
}

#[tokio::test]
async fn hatali_istekler_aciklanir() {
    let server = serve(|config| config.allow_private = false).await;
    let cases = [
        ("/v1/endpoints", json!({ "url": "http://example.com" }), 400, "https"),
        ("/v1/endpoints", json!({ "url": "https://192.168.1.1/" }), 400, "iç ağ"),
        ("/v1/endpoints", json!({ "url": "https://example.com", "events": ["a..b"] }), 400, "olay türü değil"),
        ("/v1/endpoints", json!({ "url": "https://example.com", "secret": "kisa" }), 400, "whsec_"),
        ("/v1/endpoints", json!({ "adres": "https://example.com" }), 400, "adres"),
        ("/v1/events", json!({ "type": "boşluk var", "data": 1 }), 400, "type"),
        ("/v1/events", json!({ "type": "a" }), 400, "data"),
        ("/v1/events", json!({ "type": "a", "data": "x".repeat(300_000) }), 413, "256 KB"),
        ("/v1/endpoints/ep_yok/test", json!(null), 404, "Uç nokta bulunamadı"),
        ("/v1/deliveries/999/retry", json!(null), 404, "Teslim bulunamadı"),
        ("/v1/yok", json!(null), 404, "Adres bulunamadı"),
    ];
    for (path, body, expected, message) in cases {
        let (status, answer) = server.api.send(Method::POST, path, body).await;
        assert_eq!(status, expected, "{path}: {answer}");
        assert!(answer["error"].as_str().unwrap().contains(message), "{path}: {answer}");
    }
    let bad_id = server.api.request(Method::GET, "/v1/deliveries/abc").send().await.unwrap();
    assert_eq!(bad_id.status(), 404);
    let bad_query = server.api.request(Method::GET, "/v1/deliveries?limit=abc").send().await.unwrap();
    assert_eq!(bad_query.status(), 400);
}

#[tokio::test]
async fn ayni_anahtarla_gelen_istekler_tek_olay_olur() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    server.api.endpoint(&receiver.at("ok"), &[]).await;
    let send = |data: i32| {
        let body = json!({ "type": "a", "data": data }).to_string();
        server.api.request(Method::POST, "/v1/events").header("idempotency-key", "siparis-42").body(body).send()
    };
    let same = futures_join(vec![send(1), send(1), send(1), send(1)]).await;
    assert!(same.iter().all(|(status, body)| *status == 202 && body["id"] == same[0].1["id"]));
    assert_eq!(same.iter().filter(|(_, body)| body["duplicate"] == false).count(), 1);
    let other = send(2).await.unwrap();
    assert_eq!(other.status(), 409);
    server.server.stop().await.unwrap();
    assert_eq!(receiver.requests("ok").len(), 1);
}

async fn futures_join(
    requests: Vec<impl Future<Output = reqwest::Result<reqwest::Response>> + Send + 'static>,
) -> Vec<(u16, Value)> {
    let tasks: Vec<_> = requests.into_iter().map(tokio::spawn).collect();
    let mut answers = Vec::new();
    for task in tasks {
        let response = task.await.unwrap().unwrap();
        answers.push((response.status().as_u16(), response.json().await.unwrap()));
    }
    answers
}

#[tokio::test]
async fn sayfalama_hic_kayit_atlamaz() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    server.api.endpoint(&receiver.at("ok"), &[]).await;
    for i in 0..23 {
        server.api.publish("a", json!(i)).await;
    }
    let (mut ids, mut before) = (Vec::new(), String::new());
    loop {
        let page = server.api.get(&format!("/v1/deliveries?limit=10{before}")).await;
        ids.extend(page["data"].as_array().unwrap().iter().map(|d| d["id"].as_i64().unwrap()));
        match page["next_before"].as_i64() {
            Some(next) => before = format!("&before={next}"),
            None => break,
        }
    }
    assert_eq!(ids, (1..=23).rev().collect::<Vec<_>>());
}

#[tokio::test]
async fn silinen_uc_noktanin_teslimleri_de_gider() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    let (id, _) = server.api.endpoint(&receiver.at("durum/500"), &[]).await;
    server.api.publish("a", json!(1)).await;
    let (status, _) = server.api.send(Method::DELETE, &format!("/v1/endpoints/{id}"), json!(null)).await;
    assert_eq!(status, 204);
    assert_eq!(server.api.get("/v1/deliveries").await["data"], json!([]));
    assert_eq!(server.api.get("/v1/endpoints").await["data"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn dagitici_susunca_saglik_bozuk_der() {
    let server = serve(|_| {}).await;
    let health = async || server.api.request(Method::GET, "/healthz").send().await.unwrap().status().as_u16();
    assert_eq!(health().await, 200);
    let db = rusqlite::Connection::open(server.folder.path().join("kanca.db")).unwrap();
    db.execute("UPDATE servers SET seen_at = 0", []).unwrap();
    assert_eq!(health().await, 503);
    wait_until("dağıtıcı yeniden ses verdi", async || health().await == 200).await;
}
