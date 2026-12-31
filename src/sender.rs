//! Tek bir isteği gönderir ve sonucunu anlatır.

use std::error::Error as _;
use std::time::{Duration, Instant};

use reqwest::header::{CONTENT_TYPE, RETRY_AFTER};
use reqwest::{Client, Response, redirect};

use crate::error::{Error, Result};
use crate::guard::{self, PublicOnly};
use crate::signature;
use crate::store::{Due, Outcome};
use crate::util::now;

/// Kayda geçecek cevabın en çok bu kadarı okunur.
const RESPONSE_LIMIT: usize = 1024;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone)]
pub struct Sender {
    client: Client,
    timeout: Duration,
    allow_private: bool,
}

impl Sender {
    pub fn new(timeout: Duration, allow_private: bool) -> Result<Sender> {
        let mut builder = Client::builder()
            .user_agent(concat!("kanca/", env!("CARGO_PKG_VERSION")))
            .timeout(timeout)
            // Yönlendirme izlenseydi denetimden geçen adres, istekleri iç ağa sektirebilirdi.
            .redirect(redirect::Policy::none())
            // Vekil sunucu adı kendisi çözer, bizim IP denetimimiz devre dışı kalırdı.
            .no_proxy();
        if !allow_private {
            builder = builder.dns_resolver(PublicOnly);
        }
        let client = builder.build().map_err(|error| Error::Internal(error.to_string()))?;
        Ok(Sender { client, timeout, allow_private })
    }

    pub async fn send(&self, due: &Due) -> Outcome {
        let (at, started) = (now(), Instant::now());
        let mut outcome = self.request(due, at).await;
        outcome.at = at;
        outcome.duration = started.elapsed();
        outcome
    }

    async fn request(&self, due: &Due, at: i64) -> Outcome {
        let failure = |error: String| Outcome { error: Some(error), ..Outcome::default() };
        let url = match guard::check_url(&due.url, self.allow_private) {
            Ok(url) => url,
            Err(error) => return failure(error.to_string()),
        };
        let seconds = at / 1000;
        let secrets = due.secrets.iter().map(Vec::as_slice);
        let request = self
            .client
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .header("webhook-id", &due.event)
            .header("webhook-timestamp", seconds)
            .header("webhook-signature", signature::header(secrets, &due.event, seconds, due.body.as_bytes()))
            .body(due.body.clone());
        match request.send().await {
            Ok(response) => self.describe(response).await,
            Err(error) => failure(self.explain(&error)),
        }
    }

    async fn describe(&self, mut response: Response) -> Outcome {
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.trim().parse().ok())
            .map(|seconds| Duration::from_secs(seconds).min(MAX_RETRY_AFTER));
        let mut body = Vec::new();
        while body.len() < RESPONSE_LIMIT {
            // Durum kodu geldiyse sonuç bellidir, gövdenin yarıda kesilmesi onu değiştirmez.
            let Ok(Some(chunk)) = response.chunk().await else { break };
            body.extend_from_slice(&chunk);
        }
        body.truncate(RESPONSE_LIMIT);
        let response = (!body.is_empty()).then(|| String::from_utf8_lossy(&body).into_owned());
        Outcome { status: Some(status), response, retry_after, ..Outcome::default() }
    }

    fn explain(&self, error: &reqwest::Error) -> String {
        if error.is_timeout() {
            return format!("{} ms içinde cevap gelmedi", self.timeout.as_millis());
        }
        // En içteki sebep en açıklayıcı olan, dıştakiler "error sending request" diyor.
        let mut cause = error.source();
        while let Some(inner) = cause.and_then(|c| c.source()) {
            cause = Some(inner);
        }
        let cause = cause.map_or_else(|| error.to_string(), |c| c.to_string());
        if error.is_connect() { format!("bağlanılamadı: {cause}") } else { cause }
    }
}
