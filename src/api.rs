use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::Connection;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc::UnboundedSender;

use crate::db::Db;
use crate::dispatcher::Signal;
use crate::error::{Error, Result};
use crate::guard;
use crate::metrics::Metrics;
use crate::signature;
use crate::store::{self, DeliveryFilter, EndpointChange, NewEndpoint, NewEvent, Published};
use crate::util::{iso8601, new_id, now};

const BODY_LIMIT: usize = 256 * 1024;
const PAGE: usize = 50;

pub struct Shared {
    pub db: Db,
    pub token: String,
    pub allow_private: bool,
    pub secret_overlap: Duration,
    pub metrics: Arc<Metrics>,
    pub signals: UnboundedSender<Signal>,
}

type App = State<Arc<Shared>>;

pub fn router(shared: Arc<Shared>) -> Router {
    let private = Router::new()
        .route("/v1/endpoints", get(list_endpoints).post(add_endpoint))
        .route("/v1/endpoints/{id}", get(show_endpoint).patch(change_endpoint).delete(delete_endpoint))
        .route("/v1/endpoints/{id}/secret", get(show_secret))
        .route("/v1/endpoints/{id}/secret/rotate", post(rotate_secret))
        .route("/v1/endpoints/{id}/test", post(send_test))
        .route("/v1/endpoints/{id}/retry", post(retry_failed))
        .route("/v1/events", post(publish))
        .route("/v1/deliveries", get(list_deliveries))
        .route("/v1/deliveries/{id}", get(show_delivery))
        .route("/v1/deliveries/{id}/retry", post(retry))
        .route("/metrics", get(metrics))
        .route_layer(middleware::from_fn_with_state(shared.clone(), authorize));
    Router::new()
        .route("/", get(panel))
        .route("/panel.js", get(async || asset("text/javascript; charset=utf-8", include_str!("panel/panel.js"))))
        .route("/panel.css", get(async || asset("text/css; charset=utf-8", include_str!("panel/panel.css"))))
        .route("/healthz", get(async || "ok"))
        .merge(private)
        .fallback(async || Error::NotFound("Adres"))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(shared)
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            Error::Invalid(_) => (StatusCode::BAD_REQUEST, self.to_string()),
            Error::NotFound(_) => (StatusCode::NOT_FOUND, self.to_string()),
            Error::Conflict(_) => (StatusCode::CONFLICT, self.to_string()),
            Error::Internal(detail) => {
                tracing::error!(detail, "istek karşılanamadı");
                (StatusCode::INTERNAL_SERVER_ERROR, "Sunucuda bir sorun oluştu.".into())
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

async fn authorize(State(app): App, request: Request, next: Next) -> Response {
    let given = request.headers().get(AUTHORIZATION).and_then(|v| v.to_str().ok()?.strip_prefix("Bearer "));
    // Özetler karşılaştırılır, böylece karşılaştırma süresi doğru harf sayısını ele vermez.
    if given.is_some_and(|given| Sha256::digest(given) == Sha256::digest(&app.token)) {
        return next.run(request).await;
    }
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": "Erişim anahtarı eksik ya da yanlış." }))).into_response()
}

/// JSON gövdesi. Hatası da JSON döner.
struct Input<T>(T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Input<T> {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Response> {
        let bytes = Bytes::from_request(request, state).await.map_err(|error| {
            let message = if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
                format!("Gövde en çok {} KB olabilir.", BODY_LIMIT / 1024)
            } else {
                "Gövde okunamadı.".into()
            };
            (error.status(), Json(json!({ "error": message }))).into_response()
        })?;
        serde_json::from_slice(&bytes)
            .map(Input)
            .map_err(|error| Error::Invalid(format!("Gövde hatalı: {error}")).into_response())
    }
}

/// Yoldaki kimlik ve adres parametreleri de aynı biçimde hata versin.
#[derive(FromRequestParts)]
#[from_request(via(Path), rejection(Error))]
struct Id<T>(T);

#[derive(FromRequestParts)]
#[from_request(via(Query), rejection(Error))]
struct Params<T>(T);

impl From<PathRejection> for Error {
    fn from(_: PathRejection) -> Self {
        Error::NotFound("Kayıt")
    }
}

impl From<QueryRejection> for Error {
    fn from(error: QueryRejection) -> Self {
        Error::Invalid(format!("Parametre hatalı: {}", error.body_text()))
    }
}

// Uç noktalar

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EndpointInput {
    url: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    events: Vec<String>,
    /// Verilmezse üretilir. Başka bir sistemden taşınırken eski anahtar korunabilsin diye var.
    secret: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EndpointPatch {
    url: Option<String>,
    description: Option<String>,
    events: Option<Vec<String>>,
    enabled: Option<bool>,
}

async fn list_endpoints(State(app): App) -> Result<Json<Value>> {
    let endpoints = app.db.read(store::endpoints).await?;
    Ok(Json(json!({ "data": endpoints })))
}

async fn add_endpoint(State(app): App, Input(input): Input<EndpointInput>) -> Result<Response> {
    guard::check_url(&input.url, app.allow_private)?;
    check_description(&input.description)?;
    check_filters(&input.events)?;
    let secret = match &input.secret {
        None => signature::new_secret(),
        Some(text) => signature::decode_secret(text)
            .ok_or_else(|| Error::Invalid("secret, whsec_ ile başlayan 24-64 baytlık base64 olmalı.".into()))?,
    };
    let shown = signature::encode_secret(&secret);
    let new =
        NewEndpoint { id: new_id("ep"), url: input.url, description: input.description, events: input.events, secret };
    let endpoint = app.db.write(move |db| store::add_endpoint(db, &new, now())).await?;
    let mut body = serde_json::to_value(endpoint).map_err(|error| Error::Internal(error.to_string()))?;
    body["secret"] = shown.into();
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

async fn show_endpoint(State(app): App, Id(id): Id<String>) -> Result<Response> {
    Ok(Json(app.db.read(move |db| store::endpoint(db, &id)).await?).into_response())
}

async fn change_endpoint(State(app): App, Id(id): Id<String>, Input(patch): Input<EndpointPatch>) -> Result<Response> {
    if let Some(url) = &patch.url {
        guard::check_url(url, app.allow_private)?;
    }
    check_description(patch.description.as_deref().unwrap_or_default())?;
    check_filters(patch.events.as_deref().unwrap_or_default())?;
    let enabled = patch.enabled == Some(true);
    let change =
        EndpointChange { url: patch.url, description: patch.description, events: patch.events, enabled: patch.enabled };
    let signals = app.signals.clone();
    let work = move |db: &Connection| store::change_endpoint(db, &id, &change);
    let endpoint = app.db.write_then(work, move |endpoint| {
        if enabled {
            wake(&signals, &endpoint.id);
        }
    });
    let endpoint = endpoint.await?;
    Ok(Json(endpoint).into_response())
}

async fn delete_endpoint(State(app): App, Id(id): Id<String>) -> Result<StatusCode> {
    app.db.write(move |db| store::delete_endpoint(db, &id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn show_secret(State(app): App, Id(id): Id<String>) -> Result<Json<Value>> {
    let secret = app.db.read(move |db| store::secret(db, &id)).await?;
    Ok(Json(json!({ "secret": signature::encode_secret(&secret) })))
}

async fn rotate_secret(State(app): App, Id(id): Id<String>) -> Result<Json<Value>> {
    let secret = signature::new_secret();
    let shown = signature::encode_secret(&secret);
    let old_until = now() + app.secret_overlap.as_millis() as i64;
    app.db.write(move |db| store::rotate_secret(db, &id, &secret, old_until)).await?;
    Ok(Json(json!({ "secret": shown, "old_secret_valid_until": iso8601(old_until) })))
}

async fn send_test(State(app): App, Id(id): Id<String>) -> Result<Response> {
    let event = NewEvent {
        id: new_id("evt"),
        kind: "kanca.test".into(),
        data: r#"{"message":"Bu bir deneme olayı."}"#.into(),
        key: None,
    };
    let (event_id, endpoint, signals) = (event.id.clone(), id.clone(), app.signals.clone());
    let work = move |db: &Connection| store::publish_to(db, &event, &id, now());
    app.db.write_then(work, move |()| wake(&signals, &endpoint)).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "id": event_id }))).into_response())
}

async fn retry_failed(State(app): App, Id(id): Id<String>) -> Result<Json<Value>> {
    let (endpoint, signals) = (id.clone(), app.signals.clone());
    let work = move |db: &Connection| store::retry_failed(db, &id, now());
    let count = app.db.write_then(work, move |_| wake(&signals, &endpoint)).await?;
    Ok(Json(json!({ "retried": count })))
}

// Olaylar ve teslimler

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventInput {
    r#type: String,
    data: Box<RawValue>,
}

async fn publish(State(app): App, headers: HeaderMap, Input(input): Input<EventInput>) -> Result<Response> {
    if !is_event_type(&input.r#type) {
        return Err(Error::Invalid(TYPE_RULE.into()));
    }
    let key = match headers.get("idempotency-key") {
        None => None,
        Some(value) => match value.to_str() {
            Ok(key) if (1..=255).contains(&key.len()) => Some(key.to_string()),
            _ => return Err(Error::Invalid("Idempotency-Key 1-255 ASCII karakter olmalı.".into())),
        },
    };
    let event = NewEvent { id: new_id("evt"), kind: input.r#type, data: input.data.get().into(), key };
    let (signals, metrics) = (app.signals.clone(), app.metrics.clone());
    let after = move |published: &Published| {
        if !published.duplicate {
            metrics.events.fetch_add(1, Relaxed);
        }
        for endpoint in &published.endpoints {
            wake(&signals, endpoint);
        }
    };
    let published = app.db.write_then(move |db| store::publish(db, &event, now()), after).await?;
    let body = json!({
        "id": published.id,
        "deliveries": published.endpoints.len(),
        "duplicate": published.duplicate,
    });
    Ok((StatusCode::ACCEPTED, Json(body)).into_response())
}

#[derive(Deserialize)]
struct DeliveryQuery {
    endpoint: Option<String>,
    status: Option<String>,
    event: Option<String>,
    before: Option<i64>,
    limit: Option<usize>,
}

async fn list_deliveries(State(app): App, Params(query): Params<DeliveryQuery>) -> Result<Json<Value>> {
    let limit = query.limit.unwrap_or(PAGE).clamp(1, 200);
    let present = |value: Option<String>| value.filter(|v| !v.is_empty());
    let filter = DeliveryFilter {
        endpoint: present(query.endpoint),
        status: present(query.status),
        event: present(query.event),
        before: query.before,
        limit: limit + 1,
    };
    let mut found = app.db.read(move |db| store::deliveries(db, &filter)).await?;
    let more = found.len() > limit;
    found.truncate(limit);
    let next = found.last().filter(|_| more).map(|delivery| delivery.id);
    Ok(Json(json!({ "data": found, "next_before": next })))
}

async fn show_delivery(State(app): App, Id(id): Id<i64>) -> Result<Response> {
    Ok(Json(app.db.read(move |db| store::delivery(db, id)).await?).into_response())
}

async fn retry(State(app): App, Id(id): Id<i64>) -> Result<StatusCode> {
    let signals = app.signals.clone();
    app.db.write_then(move |db| store::retry(db, id, now()), move |endpoint| wake(&signals, endpoint)).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn metrics(State(app): App) -> Result<Response> {
    let pending = app.db.read(store::count_pending).await?;
    Ok(([(CONTENT_TYPE, "text/plain; version=0.0.4")], app.metrics.render(pending)).into_response())
}

async fn panel() -> Response {
    let policy = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src data:; \
                  base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    ([(CONTENT_SECURITY_POLICY, policy)], asset("text/html; charset=utf-8", include_str!("panel/index.html")))
        .into_response()
}

fn asset(kind: &'static str, text: &'static str) -> Response {
    ([(CONTENT_TYPE, kind), (X_CONTENT_TYPE_OPTIONS, "nosniff"), (CACHE_CONTROL, "no-cache")], text).into_response()
}

fn wake(signals: &UnboundedSender<Signal>, endpoint: &str) {
    // Dağıtıcı kapanıyorsa sorun değil, teslim veritabanında bekliyor.
    let _ = signals.send(Signal::Due { endpoint: endpoint.into(), at: now() });
}

// Denetimler

const TYPE_RULE: &str = "type, noktayla ayrılmış harf, rakam, _ ve - parçalarından oluşmalı: siparis.yeni";

fn is_event_type(text: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    text.len() <= 128 && text.split('.').all(part)
}

fn check_filters(filters: &[String]) -> Result<()> {
    if filters.len() > 100 {
        return Err(Error::Invalid("En çok 100 olay türü yazılabilir.".into()));
    }
    for filter in filters {
        if !is_event_type(filter.strip_suffix(".*").unwrap_or(filter)) {
            return Err(Error::Invalid(format!("{filter:?} olay türü değil. siparis.yeni ya da siparis.* gibi yaz.")));
        }
    }
    Ok(())
}

fn check_description(text: &str) -> Result<()> {
    if text.chars().count() > 200 { Err(Error::Invalid("Açıklama en çok 200 karakter.".into())) } else { Ok(()) }
}
