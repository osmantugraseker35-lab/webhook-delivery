//! Yük ölçümü: aynı makinede bir alıcı açar, artan sayıda eşzamanlı istemciyle olay yayınlar.
//!
//!     cargo run --release --example yuk

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::routing::post;
use tokio::net::TcpListener;

const TOKEN: &str = "yuk-olcumu-anahtari";
const SECONDS: u64 = 5;

#[tokio::main]
async fn main() {
    println!("{:>8} {:>12} {:>10} {:>10} {:>14}", "istemci", "olay/sn", "p50 ms", "p99 ms", "teslim/sn");
    for clients in [1, 8, 64, 256] {
        measure(clients).await;
    }
}

async fn measure(clients: usize) {
    let received = Arc::new(AtomicUsize::new(0));
    let receiver = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = format!("http://{}/", receiver.local_addr().unwrap());
    let app = Router::new().route("/", post(receive)).with_state(received.clone());
    tokio::spawn(async move { axum::serve(receiver, app).await.unwrap() });

    let folder = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let config = kanca::Config {
        db: folder.path().join("yuk.db"),
        token: Some(TOKEN.into()),
        retries: vec![Duration::from_secs(1); 5],
        timeout: Duration::from_secs(10),
        per_endpoint: 64,
        in_flight: 512,
        allow_private: true,
        disable_after: Duration::from_secs(86_400),
        retention: Duration::from_secs(86_400),
        secret_overlap: Duration::from_secs(86_400),
        takeover: Duration::from_secs(10),
        key: kanca::KeySource { given: Some("a2FuY2EtZGVuZW1lLWFuYWh0YXJpLTMyLWJheXQuLi4=".into()), file: None },
        tls: None,
        local_only: false,
    };
    let server = kanca::start(config, listener).await.unwrap();
    let client = reqwest::Client::new();
    let create = serde_json::json!({ "url": target }).to_string();
    let created = client.post(format!("{base}/v1/endpoints")).bearer_auth(TOKEN).body(create).send().await.unwrap();
    assert_eq!(created.status(), 201);

    let begin = Instant::now();
    let tasks: Vec<_> = (0..clients)
        .map(|_| {
            let (client, url) = (client.clone(), format!("{base}/v1/events"));
            tokio::spawn(async move {
                let mut times = Vec::new();
                while begin.elapsed() < Duration::from_secs(SECONDS) {
                    let start = Instant::now();
                    let body = r#"{"type":"siparis.odendi","data":{"siparis":4821,"tutar":249.90,"para":"TRY"}}"#;
                    let response = client.post(&url).bearer_auth(TOKEN).body(body).send().await.unwrap();
                    assert_eq!(response.status(), 202);
                    response.bytes().await.unwrap();
                    times.push(start.elapsed());
                }
                times
            })
        })
        .collect();
    let mut times = Vec::new();
    for task in tasks {
        times.extend(task.await.unwrap());
    }
    let publishing = begin.elapsed().as_secs_f64();
    while received.load(Relaxed) < times.len() {
        assert!(begin.elapsed() < Duration::from_secs(90), "{} / {}", received.load(Relaxed), times.len());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let delivering = begin.elapsed().as_secs_f64();
    server.stop().await.unwrap();

    times.sort_unstable();
    let ms = |share: f64| times[((times.len() - 1) as f64 * share) as usize].as_secs_f64() * 1000.0;
    println!(
        "{clients:>8} {:>12.0} {:>10.1} {:>10.1} {:>14.0}",
        times.len() as f64 / publishing,
        ms(0.5),
        ms(0.99),
        times.len() as f64 / delivering
    );
}

async fn receive(State(count): State<Arc<AtomicUsize>>) {
    count.fetch_add(1, Relaxed);
}
