//! Testlerin ortak parçaları: geçici bir sunucu ve davranışı ayarlanabilen bir alıcı.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as Route, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use reqwest::Method;
use serde_json::Value;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::time::{Instant, sleep};

pub const TOKEN: &str = "deneme-anahtari-1234";
pub const DB_KEY: &str = "a2FuY2EtZGVuZW1lLWFuYWh0YXJpLTMyLWJheXQuLi4=";

pub fn config(db: PathBuf) -> kanca::Config {
    kanca::Config {
        db,
        token: Some(TOKEN.into()),
        retries: [30, 30, 30].map(Duration::from_millis).to_vec(),
        timeout: Duration::from_millis(400),
        per_endpoint: 4,
        in_flight: 100,
        allow_private: true,
        disable_after: Duration::from_secs(3600),
        retention: Duration::from_secs(3600),
        secret_overlap: Duration::from_secs(3600),
        takeover: Duration::from_secs(10),
        key: kanca::KeySource { given: Some(DB_KEY.into()), file: None },
        tls: None,
        local_only: false,
    }
}

#[derive(Clone)]
pub struct Api {
    pub base: String,
    pub token: String,
    client: reqwest::Client,
}

impl Api {
    pub fn new(base: String) -> Api {
        Api { base, token: TOKEN.into(), client: reqwest::Client::new() }
    }

    /// Aynı sunucuya başka bir anahtarla bağlanır.
    pub fn with_token(&self, token: &str) -> Api {
        Api { token: token.into(), ..self.clone() }
    }

    pub fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.client.request(method, format!("{}{path}", self.base)).bearer_auth(&self.token)
    }

    pub async fn get(&self, path: &str) -> Value {
        self.request(Method::GET, path).send().await.unwrap().json().await.unwrap()
    }

    pub async fn send(&self, method: Method, path: &str, body: Value) -> (u16, Value) {
        let response = self.request(method, path).body(body.to_string()).send().await.unwrap();
        (response.status().as_u16(), response.json().await.unwrap_or_default())
    }

    /// Uç nokta açar, kimliğini ve imza anahtarını döndürür.
    pub async fn endpoint(&self, url: &str, events: &[&str]) -> (String, String) {
        let (status, body) =
            self.send(Method::POST, "/v1/endpoints", serde_json::json!({ "url": url, "events": events })).await;
        assert_eq!(status, 201, "{body}");
        (body["id"].as_str().unwrap().into(), body["secret"].as_str().unwrap().into())
    }

    pub async fn publish(&self, kind: &str, data: Value) -> String {
        let (status, body) =
            self.send(Method::POST, "/v1/events", serde_json::json!({ "type": kind, "data": data })).await;
        assert_eq!(status, 202, "{body}");
        body["id"].as_str().unwrap().into()
    }
}

pub struct TestServer {
    pub api: Api,
    pub server: kanca::Server,
    pub folder: TempDir,
}

pub async fn serve(change: impl FnOnce(&mut kanca::Config)) -> TestServer {
    let folder = tempfile::tempdir().unwrap();
    let (api, server) = open(&folder.path().join("kanca.db"), change).await.unwrap();
    TestServer { api, server, folder }
}

/// Var olan bir veritabanını açar. Birkaç kez çağrılırsa sunucular aynı dosyayı paylaşır.
pub async fn open(db: &Path, change: impl FnOnce(&mut kanca::Config)) -> kanca::Result<(Api, kanca::Server)> {
    let mut config = config(db.into());
    change(&mut config);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    Ok((Api::new(base), kanca::start(config, listener).await?))
}

#[derive(Clone, Debug)]
pub struct Received {
    pub path: String,
    pub headers: HeaderMap,
    pub body: String,
    pub at: Instant,
}

impl Received {
    pub fn header(&self, name: &str) -> &str {
        self.headers[name].to_str().unwrap()
    }
}

/// Yola göre davranır: /ok, /yavas, /durum/503, /sonra/2 (iki hatadan sonra kabul eder).
#[derive(Clone, Default)]
pub struct Receiver {
    seen: Arc<Mutex<Vec<Received>>>,
    pub url: String,
}

impl Receiver {
    pub async fn start() -> Receiver {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let receiver = Receiver { url, ..Receiver::default() };
        let app = Router::new().route("/{*path}", post(receive)).with_state(receiver.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        receiver
    }

    pub fn at(&self, path: &str) -> String {
        format!("{}/{path}", self.url)
    }

    pub fn requests(&self, path: &str) -> Vec<Received> {
        self.seen.lock().unwrap().iter().filter(|r| r.path == path).cloned().collect()
    }

    pub async fn wait_for(&self, path: &str, count: usize) -> Vec<Received> {
        wait_until(&format!("{path} için {count} istek"), async || self.requests(path).len() >= count).await;
        self.requests(path)
    }
}

async fn receive(
    State(receiver): State<Receiver>,
    Route(path): Route<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body = String::from_utf8(body.to_vec()).unwrap();
    let count = {
        let mut seen = receiver.seen.lock().unwrap();
        seen.push(Received { path: path.clone(), headers, body, at: Instant::now() });
        seen.iter().filter(|r| r.path == path).count()
    };
    match path.split_once('/') {
        Some(("durum", code)) => (StatusCode::from_u16(code.parse().unwrap()).unwrap(), "olmadı").into_response(),
        Some(("sonra", failures)) if count <= failures.parse().unwrap() => {
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        _ if path == "yavas" => {
            sleep(Duration::from_secs(30)).await;
            StatusCode::OK.into_response()
        }
        _ => StatusCode::OK.into_response(),
    }
}

pub async fn wait_until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done().await {
        assert!(Instant::now() < limit, "beklenen olmadı: {what}");
        sleep(Duration::from_millis(10)).await;
    }
}
