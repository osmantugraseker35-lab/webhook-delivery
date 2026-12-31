mod common;

use common::{Api, Receiver, open, serve, wait_until};
use reqwest::Method;
use serde_json::{Value, json};

async fn user(admin: &Api, name: &str, role: &str, events: &[&str]) -> (String, Api) {
    let (status, body) =
        admin.send(Method::POST, "/v1/users", json!({ "name": name, "role": role, "events": events })).await;
    assert_eq!(status, 201, "{body}");
    (body["id"].as_str().unwrap().into(), admin.with_token(body["token"].as_str().unwrap()))
}

/// Her rol, her yolda beklenen cevabı alır. Yetkisi olan 403 dışında bir şey görür.
#[tokio::test]
async fn her_rol_yalnizca_kendi_isini_yapar() {
    let server = serve(|_| {}).await;
    let (endpoint, _) = server.api.endpoint("http://127.0.0.1:9/", &[]).await;
    let path = |rest: &str| format!("/v1/endpoints/{endpoint}{rest}");
    let (look, edit, publish, manage) = ("AEV", "AE", "AEP", "A");
    let routes = [
        (Method::GET, "/v1/me".into(), "AEPV"),
        (Method::GET, "/v1/endpoints".into(), look),
        (Method::GET, path(""), look),
        (Method::GET, "/v1/deliveries".into(), look),
        (Method::GET, "/v1/deliveries/1".into(), look),
        (Method::GET, "/metrics".into(), look),
        (Method::POST, "/v1/events".into(), publish),
        (Method::POST, "/v1/endpoints".into(), edit),
        (Method::PATCH, path(""), edit),
        (Method::GET, path("/secret"), edit),
        (Method::POST, path("/secret/rotate"), edit),
        (Method::POST, path("/test"), edit),
        (Method::POST, path("/retry"), edit),
        (Method::POST, "/v1/deliveries/1/retry".into(), edit),
        (Method::GET, "/v1/users".into(), manage),
        (Method::POST, "/v1/users".into(), manage),
        (Method::GET, "/v1/users/usr_yok".into(), manage),
        (Method::PATCH, "/v1/users/usr_yok".into(), manage),
        (Method::POST, "/v1/users/usr_yok/token/rotate".into(), manage),
        (Method::DELETE, "/v1/users/usr_yok".into(), manage),
        (Method::GET, "/v1/servers".into(), manage),
        (Method::GET, "/v1/log".into(), manage),
        (Method::DELETE, path(""), edit),
    ];
    let mut keys = Vec::new();
    for (letter, role) in [('V', "viewer"), ('P', "publisher"), ('E', "editor"), ('A', "admin")] {
        keys.push((letter, user(&server.api, role, role, &[]).await.1));
    }
    for (method, path, allowed) in routes {
        for (letter, api) in &keys {
            let status = api.request(method.clone(), &path).body("{}").send().await.unwrap().status().as_u16();
            assert_eq!(status != 403, allowed.contains(*letter), "{letter} {method} {path}: {status}");
            assert_ne!(status, 401);
        }
    }
}

#[tokio::test]
async fn yayin_anahtari_olay_turuyle_sinirlanir() {
    let server = serve(|_| {}).await;
    let (_, shop) = user(&server.api, "mağaza", "publisher", &["siparis.*"]).await;
    assert_eq!(shop.send(Method::POST, "/v1/events", json!({ "type": "siparis.yeni", "data": 1 })).await.0, 202);
    let (status, body) = shop.send(Method::POST, "/v1/events", json!({ "type": "fatura.yeni", "data": 1 })).await;
    assert_eq!(status, 403);
    assert!(body["error"].as_str().unwrap().contains("siparis.*"), "{body}");
    assert_eq!(shop.get("/v1/me").await, json!({ "name": "mağaza", "role": "publisher", "events": ["siparis.*"] }));
}

#[tokio::test]
async fn yenilenen_kapatilan_silinen_anahtar_hemen_gecersiz_olur() {
    let server = serve(|_| {}).await;
    let (id, old) = user(&server.api, "destek", "viewer", &[]).await;
    let path = format!("/v1/users/{id}");
    let status = async |api: &Api| api.request(Method::GET, "/v1/me").send().await.unwrap().status().as_u16();
    assert_eq!(status(&old).await, 200);

    let (_, body) = server.api.send(Method::POST, &format!("{path}/token/rotate"), json!(null)).await;
    let new = server.api.with_token(body["token"].as_str().unwrap());
    assert_eq!((status(&old).await, status(&new).await), (401, 200));

    server.api.send(Method::PATCH, &path, json!({ "enabled": false })).await;
    assert_eq!(status(&new).await, 401);
    server.api.send(Method::PATCH, &path, json!({ "enabled": true })).await;
    assert_eq!(status(&new).await, 200);
    assert_eq!(server.api.send(Method::DELETE, &path, json!(null)).await.0, 204);
    assert_eq!(status(&new).await, 401);
}

#[tokio::test]
async fn anahtar_saklanmaz_adlar_benzersizdir() {
    let server = serve(|_| {}).await;
    let (status, added) =
        server.api.send(Method::POST, "/v1/users", json!({ "name": " Ayşe ", "role": "admin" })).await;
    assert_eq!((status, &added["name"]), (201, &json!("Ayşe")));
    let token = added["token"].as_str().unwrap();
    assert!(token.starts_with("kanca_") && token.len() == 38, "{token}");
    let listed = server.api.get("/v1/users").await.to_string();
    assert!(!listed.contains(token) && listed.contains(&token[34..]));
    server.server.stop().await.unwrap();
    let file = std::fs::read(server.folder.path().join("kanca.db")).unwrap();
    assert!(!file.windows(token.len()).any(|part| part == token.as_bytes()));
}

#[tokio::test]
async fn hatali_kullanici_istekleri_aciklanir() {
    let server = serve(|_| {}).await;
    user(&server.api, "a", "viewer", &[]).await;
    for (body, status, message) in [
        (json!({ "name": "a", "role": "viewer" }), 409, "Bu adda"),
        (json!({ "name": " ", "role": "viewer" }), 400, "1-60"),
        (json!({ "name": "b", "role": "patron" }), 400, "patron"),
        (json!({ "name": "b", "role": "publisher", "events": ["a..b"] }), 400, "olay türü değil"),
    ] {
        let (got, answer) = server.api.send(Method::POST, "/v1/users", body).await;
        assert_eq!(got, status, "{answer}");
        assert!(answer["error"].as_str().unwrap().contains(message), "{answer}");
    }
}

/// Kurulum anahtarı olmadan açılan sunucuda son yönetici gidemez.
#[tokio::test]
async fn yonetici_varsa_kurulum_anahtari_gerekmez() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("kanca.db");
    let refused = open(&db, |config| config.token = None).await.err().unwrap();
    assert!(refused.to_string().contains("KANCA_TOKEN"), "{refused}");

    let (api, server) = open(&db, |_| {}).await.unwrap();
    let (id, admin) = user(&api, "yönetici", "admin", &[]).await;
    server.stop().await.unwrap();

    let (api, _server) = open(&db, |config| config.token = None).await.unwrap();
    assert_eq!(api.request(Method::GET, "/v1/me").send().await.unwrap().status(), 401);
    let admin = api.with_token(&admin.token);
    let path = format!("/v1/users/{id}");
    for (method, body) in [
        (Method::DELETE, json!(null)),
        (Method::PATCH, json!({ "role": "viewer" })),
        (Method::PATCH, json!({ "enabled": false })),
    ] {
        let (status, answer) = admin.send(method, &path, body).await;
        assert_eq!(status, 409, "{answer}");
    }
    user(&admin, "ikinci", "admin", &[]).await;
    assert_eq!(admin.send(Method::DELETE, &path, json!(null)).await.0, 204);
}

#[tokio::test]
async fn kimin_ne_yaptigi_yazilir() {
    let (server, receiver) = (serve(|_| {}).await, Receiver::start().await);
    let (_, editor) = user(&server.api, "Ayşe", "editor", &[]).await;
    let url = receiver.at("ok");
    let (id, _) = editor.endpoint(&url, &[]).await;
    editor.publish("a", json!(1)).await;
    editor.get(&format!("/v1/endpoints/{id}/secret")).await;
    editor.send(Method::PATCH, &format!("/v1/endpoints/{id}"), json!({ "enabled": false })).await;
    // Başarısız olan yazılmaz.
    editor.send(Method::DELETE, "/v1/endpoints/ep_yok", json!(null)).await;
    editor.send(Method::DELETE, &format!("/v1/endpoints/{id}"), json!(null)).await;

    let page = server.api.get("/v1/log?limit=3").await;
    let mut all = page["data"].as_array().unwrap().clone();
    let next = page["next_before"].as_i64().unwrap();
    all.extend(server.api.get(&format!("/v1/log?before={next}")).await["data"].as_array().unwrap().clone());
    let seen: Vec<_> =
        all.iter().map(|e| [&e["user"], &e["action"], &e["target"]].map(|v| v.as_str().unwrap())).collect();
    assert_eq!(
        seen,
        [
            ["Ayşe", "endpoint.delete", &url],
            ["Ayşe", "endpoint.disable", &url],
            ["Ayşe", "endpoint.secret", &url],
            ["Ayşe", "endpoint.add", &url],
            ["KANCA_TOKEN", "user.add", "Ayşe"],
        ]
    );
}

#[tokio::test]
async fn son_kullanim_zamani_yazilir() {
    let server = serve(|_| {}).await;
    let (id, api) = user(&server.api, "a", "viewer", &[]).await;
    let used = async || server.api.get(&format!("/v1/users/{id}")).await["last_used_at"].clone();
    assert_eq!(used().await, Value::Null);
    api.get("/v1/me").await;
    wait_until("son kullanım yazıldı", async || used().await.is_string()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn taklit_adi_ortak_idempotency_ve_roller() {
    let server = common::serve(|_| {}).await;
    let api = &server.api;
    let post = async |path: &str, body: serde_json::Value| api.send(reqwest::Method::POST, path, body).await;
    // Latin dışı benzer harfler: Kiril К, а, Т, О, Е.
    for name in ["KANCA_TOKEN", "kanca token", "\u{41a}\u{430}nca_\u{422}\u{41e}k\u{415}n", "ＫＡＮＣＡ＿ＴＯＫＥＮ"]
    {
        let (status, body) = post("/v1/users", json!({ "name": name, "role": "admin" })).await;
        assert_eq!(status, 400, "{name}: {body}");
    }
    let user = async |name: &str, role: &str| {
        let (status, body) = post("/v1/users", json!({ "name": name, "role": role })).await;
        assert_eq!(status, 201, "{body}");
        api.with_token(body["token"].as_str().unwrap())
    };
    let publisher = user("gizli-magaza", "publisher").await;
    let other = user("oteki", "publisher").await;
    let viewer = user("izleyen", "viewer").await;
    assert_eq!(api.get("/v1/log").await["data"][0]["user_id"], "root");

    let publish = async |who: &common::Api, kind: &str| {
        let request = who.request(reqwest::Method::POST, "/v1/events").header("idempotency-key", "ayni");
        request.body(json!({ "type": kind, "data": 1 }).to_string()).send().await.unwrap().status().as_u16()
    };
    assert_eq!(publish(&publisher, "a").await, 202);
    assert_eq!(publish(&other, "b").await, 202);
    assert_eq!(publish(&publisher, "b").await, 409);

    let status = async |who: &common::Api, path: &str| {
        who.request(reqwest::Method::GET, path).send().await.unwrap().status().as_u16()
    };
    for path in ["/v1/endpoints", "/v1/deliveries", "/v1/users", "/v1/log", "/v1/servers", "/metrics"] {
        assert_eq!(status(&publisher, path).await, 403, "{path}");
    }
    for path in ["/v1/users", "/v1/log", "/v1/servers"] {
        assert_eq!(status(&viewer, path).await, 403, "{path}");
    }
    let nobody = api.with_token("yanlis");
    for path in ["/", "/healthz", "/panel.js", "/yok", "/metrics", "/v1/users", "/v1/log"] {
        let body = nobody.request(reqwest::Method::GET, path).send().await.unwrap().text().await.unwrap();
        assert!(!body.contains("gizli-magaza"), "{path}");
    }
}
