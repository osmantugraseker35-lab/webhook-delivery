//! Prometheus metin biçiminde sayaçlar.

use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

const BUCKETS_MS: [u64; 7] = [50, 100, 250, 500, 1000, 5000, 15_000];

#[derive(Default)]
pub struct Metrics {
    pub events: AtomicU64,
    pub delivered: AtomicU64,
    pub failed: AtomicU64,
    pub attempts_ok: AtomicU64,
    pub attempts_error: AtomicU64,
    pub in_flight: AtomicU64,
    buckets: [AtomicU64; BUCKETS_MS.len()],
    total_ms: AtomicU64,
}

impl Metrics {
    pub fn attempt(&self, delivered: bool, duration: Duration) {
        let ms = duration.as_millis() as u64;
        if delivered { &self.attempts_ok } else { &self.attempts_error }.fetch_add(1, Relaxed);
        self.total_ms.fetch_add(ms, Relaxed);
        for (limit, bucket) in BUCKETS_MS.iter().zip(&self.buckets) {
            if ms <= *limit {
                bucket.fetch_add(1, Relaxed);
            }
        }
    }

    pub fn render(&self, pending: i64) -> String {
        let get = |counter: &AtomicU64| counter.load(Relaxed);
        let mut out = String::new();
        let mut metric = |name: &str, kind: &str, lines: &[(&str, u64)]| {
            let _ = writeln!(out, "# TYPE kanca_{name} {kind}");
            for (labels, value) in lines {
                let _ = writeln!(out, "kanca_{name}{labels} {value}");
            }
        };
        metric("events_total", "counter", &[("", get(&self.events))]);
        metric(
            "deliveries_total",
            "counter",
            &[("{status=\"delivered\"}", get(&self.delivered)), ("{status=\"failed\"}", get(&self.failed))],
        );
        metric("deliveries_pending", "gauge", &[("", pending as u64)]);
        metric("requests_in_flight", "gauge", &[("", get(&self.in_flight))]);
        let (ok, error) = (get(&self.attempts_ok), get(&self.attempts_error));
        metric("attempts_total", "counter", &[("{result=\"ok\"}", ok), ("{result=\"error\"}", error)]);

        let _ = writeln!(out, "# TYPE kanca_attempt_seconds histogram");
        for (limit, bucket) in BUCKETS_MS.iter().zip(&self.buckets) {
            let _ = writeln!(out, "kanca_attempt_seconds_bucket{{le=\"{}\"}} {}", *limit as f64 / 1000.0, get(bucket));
        }
        let _ = writeln!(out, "kanca_attempt_seconds_bucket{{le=\"+Inf\"}} {}", ok + error);
        let _ = writeln!(out, "kanca_attempt_seconds_sum {}", get(&self.total_ms) as f64 / 1000.0);
        let _ = writeln!(out, "kanca_attempt_seconds_count {}", ok + error);
        out
    }
}
