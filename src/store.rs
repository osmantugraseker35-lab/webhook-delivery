//! Tablolar üzerindeki işlemler. Hepsi hazır bir bağlantıyla çalışır, işlem sınırını çağıran belirler.

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, named_params, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::share;
use crate::util::{date, iso8601, maybe_date};

pub const SCHEMA: &str = include_str!("schema.sql");

const ENDPOINT: Error = Error::NotFound("Uç nokta");
const DELIVERY: Error = Error::NotFound("Teslim");

#[derive(Serialize, Debug)]
pub struct Endpoint {
    pub id: String,
    pub url: String,
    pub description: String,
    pub events: Vec<String>,
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    #[serde(serialize_with = "maybe_date")]
    pub failing_since: Option<i64>,
    #[serde(serialize_with = "date")]
    pub created_at: i64,
    pub pending: i64,
}

impl Endpoint {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Endpoint> {
        let events: String = row.get("events")?;
        Ok(Endpoint {
            id: row.get("id")?,
            url: row.get("url")?,
            description: row.get("description")?,
            events: serde_json::from_str(&events).unwrap_or_default(),
            enabled: row.get("enabled")?,
            disabled_reason: row.get("disabled_reason")?,
            failing_since: row.get("failing_since")?,
            created_at: row.get("created_at")?,
            pending: row.get("pending")?,
        })
    }
}

const SELECT_ENDPOINT: &str = "SELECT id, unseal(url, 'endpoints.url:' || id) AS url,
    unseal(description, 'endpoints.description:' || id) AS description,
    events, enabled, disabled_reason, failing_since, created_at,
    (SELECT COUNT(*) FROM deliveries d WHERE d.endpoint = endpoints.id AND d.status = 'pending') AS pending
    FROM endpoints";

pub fn endpoints(db: &Connection) -> Result<Vec<Endpoint>> {
    let mut statement = db.prepare_cached(&format!("{SELECT_ENDPOINT} ORDER BY id"))?;
    Ok(statement.query_map([], Endpoint::from_row)?.collect::<Result<_, _>>()?)
}

pub fn endpoint(db: &Connection, id: &str) -> Result<Endpoint> {
    db.prepare_cached(&format!("{SELECT_ENDPOINT} WHERE id = ?1"))?
        .query_row([id], Endpoint::from_row)
        .optional()?
        .ok_or(ENDPOINT)
}

pub struct NewEndpoint {
    pub id: String,
    pub url: String,
    pub description: String,
    pub events: Vec<String>,
    pub secret: Vec<u8>,
}

pub fn add_endpoint(db: &Connection, new: &NewEndpoint, now: i64) -> Result<Endpoint> {
    db.execute(
        "INSERT INTO endpoints (id, url, description, events, secret, created_at) VALUES (?1,
         seal(?2, 'endpoints.url:' || ?1), seal(?3, 'endpoints.description:' || ?1), ?4,
         seal(?5, 'endpoints.secret:' || ?1), ?6)",
        params![new.id, new.url, new.description, json(&new.events), new.secret, now],
    )?;
    endpoint(db, &new.id)
}

#[derive(Default)]
pub struct EndpointChange {
    pub url: Option<String>,
    pub description: Option<String>,
    pub events: Option<Vec<String>>,
    pub enabled: Option<bool>,
}

pub fn change_endpoint(db: &Connection, id: &str, change: &EndpointChange) -> Result<Endpoint> {
    db.execute(
        "UPDATE endpoints SET
            url = COALESCE(seal(:url, 'endpoints.url:' || :id), url),
            description = COALESCE(seal(:description, 'endpoints.description:' || :id), description),
            events = COALESCE(:events, events),
            enabled = COALESCE(:enabled, enabled)
         WHERE id = :id",
        named_params! {
            ":id": id,
            ":url": change.url,
            ":description": change.description,
            ":events": change.events.as_ref().map(json),
            ":enabled": change.enabled,
        },
    )?;
    if let Some(enabled) = change.enabled {
        // Yeniden açılan uç nokta temiz sayfayla başlar, yoksa ilk hatada tekrar kapanırdı.
        let reason = (!enabled).then_some("elle kapatıldı");
        db.execute(
            "UPDATE endpoints SET disabled_reason = ?2, failing_since = NULL WHERE id = ?1",
            params![id, reason],
        )?;
    }
    endpoint(db, id)
}

/// Silinen uç noktanın adresini döndürür.
pub fn delete_endpoint(db: &Connection, id: &str) -> Result<String> {
    let sql = "DELETE FROM endpoints WHERE id = ?1 RETURNING unseal(url, 'endpoints.url:' || id)";
    db.query_row(sql, [id], |row| row.get(0)).optional()?.ok_or(ENDPOINT)
}

pub fn secret(db: &Connection, id: &str) -> Result<Vec<u8>> {
    let sql = "SELECT unseal(secret, 'endpoints.secret:' || id) FROM endpoints WHERE id = ?1";
    db.query_row(sql, [id], |row| row.get(0)).optional()?.ok_or(ENDPOINT)
}

/// Yeni anahtara geçer. Eskisi `old_until` zamanına kadar imza atmayı sürdürür ki alıcı acele etmeden güncellesin.
pub fn rotate_secret(db: &Connection, id: &str, new: &[u8], old_until: i64) -> Result<()> {
    let changed = db.execute(
        "UPDATE endpoints SET
            old_secret = seal(unseal(secret, 'endpoints.secret:' || id), 'endpoints.old_secret:' || id),
            old_secret_until = ?3,
            secret = seal(?2, 'endpoints.secret:' || id)
         WHERE id = ?1",
        params![id, new, old_until],
    )?;
    if changed == 0 { Err(ENDPOINT) } else { Ok(()) }
}

fn json(value: &Vec<String>) -> String {
    serde_json::to_string(value).expect("metin dizisi her zaman JSON'a çevrilir")
}

// Olaylar

pub struct NewEvent {
    pub id: String,
    pub kind: String,
    /// Kullanıcının verdiği JSON, olduğu gibi.
    pub data: String,
    /// Yayınlayanın kimliği ve `Idempotency-Key`, aralarında satır sonu (başlıkta geçemez).
    pub key: Option<String>,
}

#[derive(Debug)]
pub struct Published {
    pub id: String,
    pub endpoints: Vec<String>,
    pub duplicate: bool,
}

/// Olayı ve ilgili her uç nokta için bir teslim kaydını birlikte yazar.
pub fn publish(db: &Connection, event: &NewEvent, now: i64) -> Result<Published> {
    let digest = Sha256::new().chain_update(&event.kind).chain_update([0]).chain_update(&event.data).finalize();
    if let Some(key) = &event.key {
        // 0.3 anahtarları sahipsiz yazdı: aynı içerikle yinelenirse yine tanınır.
        let bare = key.split_once('\n').map_or(key.as_str(), |(_, bare)| bare);
        let known: Option<(String, bool)> = db
            .prepare_cached(
                "SELECT id, digest = mac(?2) FROM events WHERE key = ?1 OR (key = ?3 AND digest = mac(?2))
                 ORDER BY key = ?1 DESC LIMIT 1",
            )?
            .query_row(params![key, &digest[..], bare], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        if let Some((id, same)) = known {
            if !same {
                return Err(Error::Conflict("Bu anahtar başka bir olay için kullanılmış.".into()));
            }
            return Ok(Published { id, endpoints: Vec::new(), duplicate: true });
        }
    }
    let mut statement = db.prepare_cached("SELECT id, events FROM endpoints WHERE enabled = 1")?;
    let subscribers = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    let mut endpoints = Vec::new();
    for subscriber in subscribers {
        let (id, filters) = subscriber?;
        let filters: Vec<String> = serde_json::from_str(&filters).unwrap_or_default();
        if filters.is_empty() || filters.iter().any(|filter| matches(filter, &event.kind)) {
            endpoints.push(id);
        }
    }
    insert_event(db, event, &digest, &endpoints, now)?;
    Ok(Published { id: event.id.clone(), endpoints, duplicate: false })
}

/// Süzgeçlere bakmadan tek uç noktaya gönderilecek olay.
pub fn publish_to(db: &Connection, event: &NewEvent, endpoint_id: &str, now: i64) -> Result<()> {
    if !endpoint(db, endpoint_id)?.enabled {
        return Err(Error::Conflict("Uç nokta kapalı.".into()));
    }
    insert_event(db, event, &[], &[endpoint_id.to_string()], now)
}

fn insert_event(db: &Connection, event: &NewEvent, digest: &[u8], endpoints: &[String], now: i64) -> Result<()> {
    let body = format!(r#"{{"type":"{}","timestamp":"{}","data":{}}}"#, event.kind, iso8601(now), event.data);
    db.prepare_cached(
        "INSERT INTO events (id, type, body, key, digest, created_at)
         VALUES (?1, ?2, seal(?3, 'events.body:' || ?1), ?4, mac(?5), ?6)",
    )?
    .execute(params![event.id, event.kind, body, event.key, digest, now])?;
    let seq = db.last_insert_rowid();
    let mut statement =
        db.prepare_cached("INSERT INTO deliveries (event, endpoint, next_at, created_at) VALUES (?1, ?2, ?3, ?3)")?;
    for endpoint in endpoints {
        statement.execute(params![seq, endpoint, now])?;
    }
    Ok(())
}

/// "siparis.*" hem "siparis.yeni" hem "siparis.iade.onay" ile eşleşir.
pub fn matches(filter: &str, kind: &str) -> bool {
    match filter.strip_suffix(".*") {
        Some(prefix) => kind.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('.')),
        None => filter == kind,
    }
}

// Gönderim

#[derive(Debug, Clone)]
pub struct Due {
    pub delivery: i64,
    pub event: String,
    pub body: String,
    pub url: String,
    pub secrets: Vec<Vec<u8>>,
}

/// Uç noktanın zamanı gelmiş teslimleri ve ondan sonraki en yakın zaman. Uç nokta başka sunucununsa boş döner.
pub fn due(db: &Connection, me: &str, endpoint: &str, now: i64, limit: usize) -> Result<(Vec<Due>, Option<i64>)> {
    if !share::owns(db, me, endpoint)? {
        return Ok((Vec::new(), None));
    }
    let rows = db
        .prepare_cached(
            "SELECT d.id, e.id, unseal(e.body, 'events.body:' || e.id), unseal(p.url, 'endpoints.url:' || p.id),
                 unseal(p.secret, 'endpoints.secret:' || p.id),
                 IIF(p.old_secret_until > ?2, unseal(p.old_secret, 'endpoints.old_secret:' || p.id), NULL)
             FROM deliveries d JOIN events e ON e.seq = d.event JOIN endpoints p ON p.id = d.endpoint
             WHERE d.endpoint = ?1 AND d.status = 'pending' AND d.next_at <= ?2 AND p.enabled = 1
             ORDER BY d.next_at, d.id LIMIT ?3",
        )?
        .query_map(params![endpoint, now, limit as i64], |row| {
            let secrets = [row.get::<_, Option<Vec<u8>>>(4)?, row.get(5)?].into_iter().flatten().collect();
            Ok(Due { delivery: row.get(0)?, event: row.get(1)?, body: row.get(2)?, url: row.get(3)?, secrets })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let later = db
        .prepare_cached(
            "SELECT MIN(next_at) FROM deliveries WHERE endpoint = ?1 AND status = 'pending' AND next_at > ?2",
        )?
        .query_row(params![endpoint, now], |row| row.get(0))?;
    Ok((rows, later))
}

/// Bir denemenin sonucu.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub at: i64,
    pub duration: Duration,
    pub status: Option<u16>,
    pub error: Option<String>,
    pub response: Option<String>,
    pub retry_after: Option<Duration>,
}

impl Outcome {
    pub fn delivered(&self) -> bool {
        self.status.is_some_and(|status| (200..300).contains(&status))
    }
}

pub struct Policy {
    /// n. başarısız denemeden sonra ne kadar beklenecek. Bitince vazgeçilir.
    pub retries: Vec<Duration>,
    /// Bu kadar süre hiç başarılı teslim olmazsa uç nokta kapatılır.
    pub disable_after: Duration,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Verdict {
    Delivered,
    Failed,
    Again(i64),
}

pub fn record(db: &Connection, delivery: i64, outcome: &Outcome, policy: &Policy, jitter: f64) -> Result<Verdict> {
    let found: Option<(String, usize, String)> = db
        .prepare_cached(
            "UPDATE deliveries SET attempts = attempts + 1 WHERE id = ?1 RETURNING endpoint, attempts, status",
        )?
        .query_row([delivery], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as usize, row.get(2)?)))
        .optional()?;
    // Gönderilirken uç nokta silinmiş.
    let Some((endpoint, attempts, status)) = found else { return Ok(Verdict::Failed) };
    db.prepare_cached(
        "INSERT INTO attempts (id, delivery, at, duration, status, error, response)
         SELECT n, ?1, ?2, ?3, ?4, seal(?5, 'attempts.error:' || n), seal(?6, 'attempts.response:' || n)
         FROM (SELECT COALESCE(MAX(id), 0) + 1 AS n FROM attempts)",
    )?
    .execute(params![
        delivery,
        outcome.at,
        outcome.duration.as_millis() as i64,
        outcome.status,
        outcome.error,
        outcome.response
    ])?;

    // Donup kalan sunucunun isteği dönene kadar teslimi devralan sunucu bitirmiş olabilir. Biten iş yeniden açılmaz.
    match status.as_str() {
        "delivered" => return Ok(Verdict::Delivered),
        "failed" if !outcome.delivered() => return Ok(Verdict::Failed),
        _ => {}
    }

    let finished = outcome.at + outcome.duration.as_millis() as i64;
    let verdict = if outcome.delivered() {
        db.prepare_cached("UPDATE endpoints SET failing_since = NULL WHERE id = ?1 AND failing_since IS NOT NULL")?
            .execute([&endpoint])?;
        Verdict::Delivered
    } else {
        note_failure(db, &endpoint, outcome, policy)?;
        match policy.retries.get(attempts - 1) {
            Some(wait) if outcome.status != Some(410) => {
                let wait = wait.mul_f64(jitter).max(outcome.retry_after.unwrap_or_default());
                Verdict::Again(finished + wait.as_millis() as i64)
            }
            _ => Verdict::Failed,
        }
    };
    let (status, next_at, finished_at) = match verdict {
        Verdict::Delivered => ("delivered", finished, Some(finished)),
        Verdict::Failed => ("failed", finished, Some(finished)),
        Verdict::Again(next_at) => ("pending", next_at, None),
    };
    db.prepare_cached("UPDATE deliveries SET status = ?2, next_at = ?3, finished_at = ?4 WHERE id = ?1")?
        .execute(params![delivery, status, next_at, finished_at])?;
    Ok(verdict)
}

fn note_failure(db: &Connection, endpoint: &str, outcome: &Outcome, policy: &Policy) -> Result<()> {
    let since: i64 = db
        .prepare_cached(
            "UPDATE endpoints SET failing_since = COALESCE(failing_since, ?2) WHERE id = ?1 RETURNING failing_since",
        )?
        .query_row(params![endpoint, outcome.at], |row| row.get(0))?;
    let reason = if outcome.status == Some(410) {
        "alıcı 410 Gone döndürdü"
    } else if outcome.at - since >= policy.disable_after.as_millis() as i64 {
        "uzun süredir hiçbir teslim başarılı olmadı"
    } else {
        return Ok(());
    };
    tracing::warn!(endpoint, reason, "uç nokta kapatıldı");
    db.execute("UPDATE endpoints SET enabled = 0, disabled_reason = ?2 WHERE id = ?1", params![endpoint, reason])?;
    Ok(())
}

// Teslim kayıtları

#[derive(Serialize, Debug)]
pub struct Delivery {
    pub id: i64,
    pub event_id: String,
    pub event_type: String,
    pub endpoint_id: String,
    pub status: String,
    pub attempts: i64,
    #[serde(serialize_with = "maybe_date")]
    pub next_attempt_at: Option<i64>,
    #[serde(serialize_with = "date")]
    pub created_at: i64,
    #[serde(serialize_with = "maybe_date")]
    pub finished_at: Option<i64>,
    /// Son denemenin HTTP kodu ya da hatası.
    pub last_result: Option<String>,
}

impl Delivery {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Delivery> {
        Ok(Delivery {
            id: row.get(0)?,
            event_id: row.get(1)?,
            event_type: row.get(2)?,
            endpoint_id: row.get(3)?,
            status: row.get(4)?,
            attempts: row.get(5)?,
            next_attempt_at: row.get(6)?,
            created_at: row.get(7)?,
            finished_at: row.get(8)?,
            last_result: row.get(9)?,
        })
    }
}

const SELECT_DELIVERY: &str = "SELECT d.id, e.id, e.type, d.endpoint, d.status, d.attempts,
    IIF(d.status = 'pending', d.next_at, NULL), d.created_at, d.finished_at,
    (SELECT COALESCE(CAST(a.status AS TEXT), unseal(a.error, 'attempts.error:' || a.id)) FROM attempts a WHERE a.delivery = d.id ORDER BY a.id DESC LIMIT 1)
    FROM deliveries d JOIN events e ON e.seq = d.event";

#[derive(Default)]
pub struct DeliveryFilter {
    pub endpoint: Option<String>,
    pub status: Option<String>,
    pub event: Option<String>,
    /// Bu kimlikten eskiler. Sayfalama için.
    pub before: Option<i64>,
    pub limit: usize,
}

pub fn deliveries(db: &Connection, filter: &DeliveryFilter) -> Result<Vec<Delivery>> {
    // Koşullar tek tek eklenir ki SQLite hangisi verildiyse onun indeksini kullanabilsin.
    let mut sql = format!("{SELECT_DELIVERY} WHERE 1 = 1");
    let mut values: Vec<&dyn rusqlite::ToSql> = Vec::new();
    let mut add = |condition: &str, value| {
        values.push(value);
        sql.push_str(&format!(" AND {condition} ?{}", values.len()));
    };
    if let Some(endpoint) = &filter.endpoint {
        add("d.endpoint =", endpoint);
    }
    if let Some(status) = &filter.status {
        add("d.status =", status);
    }
    if let Some(event) = &filter.event {
        add("e.id =", event);
    }
    if let Some(before) = &filter.before {
        add("d.id <", before);
    }
    sql.push_str(&format!(" ORDER BY d.id DESC LIMIT {}", filter.limit));
    let mut statement = db.prepare_cached(&sql)?;
    Ok(statement.query_map(&values[..], Delivery::from_row)?.collect::<Result<_, _>>()?)
}

#[derive(Serialize, Debug)]
pub struct Attempt {
    #[serde(serialize_with = "date")]
    pub at: i64,
    pub duration_ms: i64,
    pub status: Option<u16>,
    pub error: Option<String>,
    pub response: Option<String>,
}

#[derive(Serialize, Debug)]
pub struct DeliveryDetail {
    #[serde(flatten)]
    pub delivery: Delivery,
    pub url: String,
    pub body: String,
    pub history: Vec<Attempt>,
}

pub fn delivery(db: &Connection, id: i64) -> Result<DeliveryDetail> {
    let delivery = db
        .prepare_cached(&format!("{SELECT_DELIVERY} WHERE d.id = ?1"))?
        .query_row([id], Delivery::from_row)
        .optional()?
        .ok_or(DELIVERY)?;
    let (body, url) = db.query_row(
        "SELECT unseal(e.body, 'events.body:' || e.id), unseal(p.url, 'endpoints.url:' || p.id) FROM deliveries d JOIN events e ON e.seq = d.event JOIN endpoints p ON p.id = d.endpoint
         WHERE d.id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let history = db
        .prepare_cached(
            "SELECT at, duration, status, unseal(error, 'attempts.error:' || id),
             unseal(response, 'attempts.response:' || id) FROM attempts WHERE delivery = ?1 ORDER BY id",
        )?
        .query_map([id], |row| {
            Ok(Attempt {
                at: row.get(0)?,
                duration_ms: row.get(1)?,
                status: row.get(2)?,
                error: row.get(3)?,
                response: row.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(DeliveryDetail { delivery, url, body, history })
}

const RETRY: &str = "UPDATE deliveries SET status = 'pending', attempts = 0, next_at = ?2, finished_at = NULL";

/// Teslimi baştan sıraya koyar. Uç noktasını döndürür.
pub fn retry(db: &Connection, id: i64, now: i64) -> Result<String> {
    db.query_row(&format!("{RETRY} WHERE id = ?1 RETURNING endpoint"), params![id, now], |row| row.get(0))
        .optional()?
        .ok_or(DELIVERY)
}

pub fn retry_failed(db: &Connection, endpoint_id: &str, now: i64) -> Result<usize> {
    endpoint(db, endpoint_id)?;
    Ok(db.execute(&format!("{RETRY} WHERE endpoint = ?1 AND status = 'failed'"), params![endpoint_id, now])?)
}

/// Süresi dolmuş, bekleyen teslimi kalmamış olayları siler. Yazma sırasını uzun tutmamak için azar azar çağrılır.
pub fn delete_old(db: &Connection, before: i64, limit: usize) -> Result<usize> {
    Ok(db.execute(
        "DELETE FROM events WHERE seq IN (
            SELECT seq FROM events e WHERE created_at < ?1
            -- Kapalı uç noktanın bekleyenleri gönderilmeyecek, olayı saklama süresinden fazla tutmaz.
            AND NOT EXISTS (SELECT 1 FROM deliveries d JOIN endpoints p ON p.id = d.endpoint
                WHERE d.event = e.seq AND d.status = 'pending' AND p.enabled = 1)
            ORDER BY created_at LIMIT ?2)",
        params![before, limit as i64],
    )?)
}

pub fn count_pending(db: &Connection) -> Result<i64> {
    Ok(db.query_row("SELECT COUNT(*) FROM deliveries WHERE status = 'pending'", [], |row| row.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;

    fn setup() -> (Connection, i64) {
        let db = Connection::open_in_memory().unwrap();
        crate::vault::Vault::new([7; 32]).register(&db).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        add(&db, "a", &[]);
        let event = NewEvent { id: "evt_1".into(), kind: "x".into(), data: "1".into(), key: None };
        publish(&db, &event, 0).unwrap();
        (db, 1)
    }

    fn add(db: &Connection, id: &str, events: &[&str]) {
        let events = events.iter().map(|e| e.to_string()).collect();
        let new = NewEndpoint { id: id.into(), url: "u".into(), description: "".into(), events, secret: vec![1] };
        add_endpoint(db, &new, 0).unwrap();
        db.execute_batch("INSERT OR IGNORE INTO servers VALUES ('s', 's', 0, 0)").unwrap();
        share::keep(db, id, "s").unwrap();
    }

    fn policy() -> Policy {
        Policy {
            retries: vec![Duration::from_secs(5), Duration::from_secs(60)],
            disable_after: Duration::from_secs(7200),
        }
    }

    fn answer(at: i64, status: u16) -> Outcome {
        Outcome { at, status: Some(status), ..Outcome::default() }
    }

    #[test]
    fn suzgec_eslesmesi() {
        assert!(matches("siparis.yeni", "siparis.yeni"));
        assert!(matches("siparis.*", "siparis.iade.onay"));
        assert!(!matches("siparis.*", "siparis"));
        assert!(!matches("siparis.*", "siparisler.yeni"));
        assert!(!matches("siparis", "siparis.yeni"));
    }

    #[test]
    fn takvim_bitince_vazgecilir() {
        let (db, id) = setup();
        assert_eq!(record(&db, id, &answer(0, 500), &policy(), 1.0).unwrap(), Verdict::Again(5_000));
        assert_eq!(record(&db, id, &answer(5_000, 302), &policy(), 1.1).unwrap(), Verdict::Again(71_000));
        assert_eq!(record(&db, id, &answer(71_000, 500), &policy(), 1.0).unwrap(), Verdict::Failed);
        assert_eq!(delivery(&db, id).unwrap().history.len(), 3);
        assert!(due(&db, "s", "a", HOUR, 10).unwrap().0.is_empty());

        assert_eq!(retry_failed(&db, "a", 80_000).unwrap(), 1);
        assert_eq!(record(&db, id, &answer(80_000, 204), &policy(), 1.0).unwrap(), Verdict::Delivered);
    }

    #[test]
    fn gec_gelen_sonuc_biten_teslimi_yeniden_acmaz() {
        let (db, id) = setup();
        assert_eq!(record(&db, id, &answer(0, 200), &policy(), 1.0).unwrap(), Verdict::Delivered);
        assert_eq!(record(&db, id, &answer(1, 500), &policy(), 1.0).unwrap(), Verdict::Delivered);
        let detail = delivery(&db, id).unwrap();
        assert_eq!((detail.delivery.status.as_str(), detail.history.len()), ("delivered", 2));
        assert!(due(&db, "baska", "a", HOUR, 10).unwrap().0.is_empty());
    }

    #[test]
    fn alicinin_istedigi_sure_beklenir() {
        let (db, id) = setup();
        let mut busy = answer(0, 429);
        busy.retry_after = Some(Duration::from_secs(30));
        assert_eq!(record(&db, id, &busy, &policy(), 1.0).unwrap(), Verdict::Again(30_000));
    }

    #[test]
    fn gone_uc_noktayi_kapatir() {
        let (db, id) = setup();
        assert_eq!(record(&db, id, &answer(0, 410), &policy(), 1.0).unwrap(), Verdict::Failed);
        assert!(!endpoint(&db, "a").unwrap().enabled);
    }

    #[test]
    fn uzun_sure_basarisizlik_kapatir_basari_sayaci_sifirlar() {
        let (db, id) = setup();
        record(&db, id, &answer(0, 500), &policy(), 1.0).unwrap();
        record(&db, id, &answer(HOUR, 200), &policy(), 1.0).unwrap();
        assert_eq!(endpoint(&db, "a").unwrap().failing_since, None);
        retry(&db, id, HOUR).unwrap();
        record(&db, id, &answer(HOUR, 500), &policy(), 1.0).unwrap();
        record(&db, id, &answer(3 * HOUR - 1, 500), &policy(), 1.0).unwrap();
        assert!(endpoint(&db, "a").unwrap().enabled);
        record(&db, id, &answer(3 * HOUR, 500), &policy(), 1.0).unwrap();
        assert!(!endpoint(&db, "a").unwrap().enabled);
        assert_eq!(endpoint(&db, "a").unwrap().disabled_reason.unwrap(), "uzun süredir hiçbir teslim başarılı olmadı");
    }

    #[test]
    fn ayni_anahtar_ikinci_kez_olay_yaratmaz() {
        let (db, _) = setup();
        let mut event = NewEvent { id: "evt_2".into(), kind: "x".into(), data: "1".into(), key: Some("k".into()) };
        assert_eq!(publish(&db, &event, 0).unwrap().endpoints, ["a"]);
        event.id = "evt_3".into();
        let again = publish(&db, &event, 0).unwrap();
        assert!(again.duplicate && again.id == "evt_2" && again.endpoints.is_empty());
        event.data = "2".into();
        assert!(matches!(publish(&db, &event, 0), Err(Error::Conflict(_))));
    }

    #[test]
    fn eski_anahtar_suresi_dolunca_kullanilmaz() {
        let (db, _) = setup();
        rotate_secret(&db, "a", &[2], 100).unwrap();
        assert_eq!(due(&db, "s", "a", 99, 1).unwrap().0[0].secrets, [vec![2], vec![1]]);
        assert_eq!(due(&db, "s", "a", 100, 1).unwrap().0[0].secrets, [vec![2]]);
    }

    #[test]
    fn kapali_uc_noktanin_bekleyeni_olayi_tutmaz() {
        let (db, _) = setup();
        let change = EndpointChange { enabled: Some(false), ..EndpointChange::default() };
        change_endpoint(&db, "a", &change).unwrap();
        assert_eq!(delete_old(&db, HOUR, 10).unwrap(), 1);
        assert_eq!(count_pending(&db).unwrap(), 0);
    }

    #[test]
    fn bekleyen_teslimi_olan_eski_olay_silinmez() {
        let (db, id) = setup();
        assert_eq!(delete_old(&db, HOUR, 10).unwrap(), 0);
        record(&db, id, &answer(0, 200), &policy(), 1.0).unwrap();
        assert_eq!(delete_old(&db, HOUR, 10).unwrap(), 1);
        let left: i64 = db.query_row("SELECT COUNT(*) FROM attempts", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 0);
    }
}
