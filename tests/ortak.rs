//! Birkaç sunucu aynı veritabanını paylaşırken.

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use common::{Api, Receiver, open, wait_until};
use reqwest::Method;
use serde_json::json;
use tokio::time::{Instant, sleep};

async fn loads(api: &Api) -> Vec<i64> {
    let mut loads: Vec<_> = api.get("/v1/servers").await["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|server| server["endpoints"].as_i64().unwrap())
        .collect();
    loads.sort_unstable();
    loads
}

/// Yük sürerken sunucular katılır ve ayrılır. Hiçbiri çökmediği için her olay her alıcıya tam bir kez gitmeli.
#[tokio::test(flavor = "multi_thread")]
async fn sunucular_girip_cikarken_hicbir_istek_iki_kez_gitmez() {
    const ENDPOINTS: usize = 9;
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let receiver = Receiver::start().await;
    let quick = |config: &mut kanca::Config| config.takeover = Duration::from_secs(4);

    let (first, first_server) = open(&db, quick).await.unwrap();
    for i in 0..ENDPOINTS {
        first.endpoint(&receiver.at(&format!("ok/{i}")), &[]).await;
    }
    let (second, second_server) = open(&db, quick).await.unwrap();
    wait_until("iki sunucu paylaştı", async || loads(&second).await == [4, 5]).await;

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Birinci sunucu ortada kapanacağı için olaylar yalnızca ikinciden giriyor.
    let publishers: Vec<_> = (0..6)
        .map(|_| {
            let (api, stop) = (second.clone(), stop.clone());
            tokio::spawn(async move {
                let mut ids = Vec::new();
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    ids.push(api.publish("a", json!(1)).await);
                }
                ids
            })
        })
        .collect();
    sleep(Duration::from_millis(300)).await;
    let (third, third_server) = open(&db, quick).await.unwrap();
    wait_until("üç sunucu paylaştı", async || loads(&third).await == [3, 3, 3]).await;
    sleep(Duration::from_millis(300)).await;
    first_server.stop().await.unwrap();
    assert_eq!(loads(&third).await.iter().sum::<i64>(), ENDPOINTS as i64, "çıkan sunucu elindekileri bıraktı");
    sleep(Duration::from_millis(300)).await;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut ids = Vec::new();
    for publisher in publishers {
        ids.extend(publisher.await.unwrap());
    }
    wait_until("sıra boşaldı", async || {
        second.get("/v1/deliveries?status=pending&limit=1").await["data"].as_array().unwrap().is_empty()
    })
    .await;
    third_server.stop().await.unwrap();
    second_server.stop().await.unwrap();

    assert!(ids.len() > 100, "yük oluşmadı: {}", ids.len());
    for i in 0..ENDPOINTS {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for request in receiver.requests(&format!("ok/{i}")) {
            *counts.entry(request.header("webhook-id").into()).or_default() += 1;
        }
        assert_eq!(counts.len(), ids.len(), "uç nokta {i}: eksik ya da fazla olay");
        assert!(counts.values().all(|count| *count == 1), "uç nokta {i}: yinelenen istek var");
    }
}

#[tokio::test]
async fn uc_nokta_siniri_sunucularin_toplaminda_gecerlidir() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let receiver = Receiver::start().await;
    let slow = |config: &mut kanca::Config| config.timeout = Duration::from_secs(10);
    let (first, _first) = open(&db, slow).await.unwrap();
    let (second, _second) = open(&db, slow).await.unwrap();
    first.endpoint(&receiver.at("yavas"), &[]).await;
    for i in 0..20 {
        if i % 2 == 0 { &first } else { &second }.publish("a", json!(i)).await;
    }
    sleep(Duration::from_millis(1500)).await;
    assert_eq!(receiver.requests("yavas").len(), 4);
}

/// Uç nokta öteki sunucudayken yapılan yayın, açma ve yeniden gönderme de beklemeden işlenir.
#[tokio::test]
async fn oteki_sunucuya_gelen_is_hemen_gider() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let receiver = Receiver::start().await;
    let (first, _first) = open(&db, |_| {}).await.unwrap();
    let (id, _) = first.endpoint(&receiver.at("ok"), &[]).await;
    let (second, _second) = open(&db, |_| {}).await.unwrap();
    // İlk sunucu ikinciyi bir sonraki paylaşımda fark eder.
    second.publish("a", json!(0)).await;
    receiver.wait_for("ok", 1).await;

    let begin = Instant::now();
    second.publish("a", json!(1)).await;
    receiver.wait_for("ok", 2).await;
    assert!(begin.elapsed() < Duration::from_secs(1), "{:?}", begin.elapsed());

    let path = format!("/v1/endpoints/{id}");
    second.send(Method::PATCH, &path, json!({ "enabled": false })).await;
    second.send(Method::POST, "/v1/deliveries/1/retry", json!(null)).await;
    sleep(Duration::from_millis(200)).await;
    assert_eq!(receiver.requests("ok").len(), 2);
    let begin = Instant::now();
    second.send(Method::PATCH, &path, json!({ "enabled": true })).await;
    receiver.wait_for("ok", 3).await;
    assert!(begin.elapsed() < Duration::from_secs(1), "{:?}", begin.elapsed());
}

/// Silinen kullanıcı öteki sunucuda da kısa sürede giremez olur.
#[tokio::test]
async fn silinen_anahtar_her_sunucuda_gecersiz_olur() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let (first, _first) = open(&db, |_| {}).await.unwrap();
    let (second, _second) = open(&db, |_| {}).await.unwrap();
    let (_, body) = first.send(Method::POST, "/v1/users", json!({ "name": "a", "role": "viewer" })).await;
    let guest = second.with_token(body["token"].as_str().unwrap());
    let status = async || guest.request(Method::GET, "/v1/me").send().await.unwrap().status().as_u16();
    assert_eq!(status().await, 200);
    first.send(Method::DELETE, &format!("/v1/users/{}", body["id"].as_str().unwrap()), json!(null)).await;
    sleep(Duration::from_millis(1100)).await;
    assert_eq!(status().await, 401);
}

/// 0.2 ve öncesi uç noktaları paylaşmayı bilmez, dosyayı tek başına kilitler.
#[tokio::test]
async fn eski_surumle_birlikte_acilmaz() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let old = std::fs::File::create(folder.path().join("kanca.db.lock")).unwrap();
    old.try_lock().unwrap();
    let refused = open(&db, |_| {}).await.err().unwrap();
    assert!(refused.to_string().contains("eski sürüm"), "{refused}");
    old.unlock().unwrap();
    let (_api, _server) = open(&db, |_| {}).await.unwrap();
    assert!(old.try_lock().is_err());
}
