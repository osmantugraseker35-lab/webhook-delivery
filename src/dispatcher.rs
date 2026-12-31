//! Zamanı gelen teslimleri göndericilere dağıtır.
//!
//! Her uç noktanın kendi kulvarı vardır ve aynı anda en çok `per_endpoint` istek
//! taşır. Cevap vermeyen bir alıcı yalnızca kendi kulvarını doldurur, ötekiler
//! beklemez. Kulvarlar bellektedir; asıl kayıt veritabanında durduğu için süreç
//! ölürse yarım kalan her teslim açılışta yeniden denenir.
//!
//! Veritabanını birkaç sunucu paylaşıyorsa her biri yalnızca kendine düşen uç
//! noktalara gönderir, kimin neye baktığını `share` belirler.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until};

use crate::db::Db;
use crate::error::Result;
use crate::metrics::Metrics;
use crate::sender::Sender;
use crate::share::{self, Member};
use crate::store::{self, Due, Policy, Verdict};
use crate::util::now;

const GRACE: Duration = Duration::from_secs(20);
const DATABASE_PAUSE_MS: i64 = 1000;

pub enum Signal {
    /// Uç noktanın bu zamanda işi var.
    Due { endpoint: String, at: i64 },
    /// Gönderim bitti. `next` doluysa yeniden denenecek.
    Done { endpoint: String, delivery: i64, next: Option<i64> },
}

#[derive(Default)]
struct Lane {
    next: Option<i64>,
    in_flight: HashSet<i64>,
    served: u64,
    /// Başka bir sunucuya geçecek, yoldakiler bitene kadar yenisi başlamaz.
    draining: bool,
}

impl Lane {
    fn wake_at(&mut self, at: i64) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }

    fn has_room(&self, limit: usize) -> bool {
        !self.draining && self.in_flight.len() < limit
    }

    /// Okunan teslimlerden yola çıkacakları seçer ve kulvarın bir daha ne zaman bakılacağını belirler.
    fn take(&mut self, found: Vec<Due>, later: Option<i64>, room: usize, limit: usize, time: i64) -> Vec<Due> {
        let mut left_over = found.len() == limit;
        let mut taken = Vec::new();
        for due in found {
            if self.in_flight.contains(&due.delivery) {
                continue;
            }
            if taken.len() == room {
                left_over = true;
                break;
            }
            self.in_flight.insert(due.delivery);
            taken.push(due);
        }
        self.next = if left_over { Some(time) } else { later };
        taken
    }
}

pub struct Limits {
    pub per_endpoint: usize,
    pub total: usize,
}

pub struct Dispatcher {
    pub db: Db,
    pub sender: Sender,
    pub policy: Arc<Policy>,
    pub metrics: Arc<Metrics>,
    pub limits: Limits,
    pub signals: mpsc::UnboundedSender<Signal>,
    pub me: Member,
    /// Veritabanına her yazıldığında değişir.
    pub writes: watch::Receiver<i64>,
}

impl Dispatcher {
    pub async fn run(
        mut self,
        mut inbox: mpsc::UnboundedReceiver<Signal>,
        mut stop: watch::Receiver<bool>,
    ) -> Result<()> {
        let mut lanes: HashMap<String, Lane> = HashMap::new();
        let mut beat = interval(self.me.takeover / 5);
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut alone = true;
        let mut turn = 0;
        while !*stop.borrow() {
            self.start_due(&mut lanes, &mut turn).await;
            let wake = self.wake_time(&lanes);
            tokio::select! {
                _ = beat.tick() => alone = self.share(&mut lanes, false).await.unwrap_or(alone),
                // Olayı başka bir sunucu almış olabilir, onun haberi buraya yalnızca veritabanından gelir.
                Ok(()) = self.writes.changed(), if !alone => self.look(&mut lanes).await,
                Some(signal) = inbox.recv() => {
                    apply(&mut lanes, signal);
                    while let Ok(signal) = inbox.try_recv() {
                        apply(&mut lanes, signal);
                    }
                }
                () = sleep_until(wake) => {}
                _ = stop.changed() => {}
            }
            // Boşalan uç nokta yeni sahibini bir sonraki tura kadar beklemesin.
            if lanes.values().any(|lane| lane.draining && lane.in_flight.is_empty()) {
                alone = self.share(&mut lanes, false).await.unwrap_or(alone);
            }
        }
        // Yoldakiler bitsin. Bitmeyen olursa kaydı "bekliyor" durduğu için açılışta yeniden gider.
        let limit = Instant::now() + GRACE;
        beat.reset_immediately();
        while lanes.values().any(|lane| !lane.in_flight.is_empty()) {
            tokio::select! {
                // Boştakiler beklemeden öteki sunuculara geçsin.
                _ = beat.tick() => { self.share(&mut lanes, true).await; }
                Some(signal) = inbox.recv() => apply(&mut lanes, signal),
                () = sleep_until(limit) => {
                    tracing::warn!("süre doldu, yarım kalan istekler yeniden denenecek");
                    break;
                }
            }
        }
        let me = self.me.id;
        self.db.write(move |db| share::leave(db, &me)).await
    }

    /// Yaşadığını bildirir ve uç nokta paylaşımını yeniler. Tek sunucu olup olmadığını döndürür.
    ///
    /// Bitene kadar yeni gönderim başlamaz, yoksa o arada devredilen bir uç noktaya iki sunucu birden gönderirdi.
    async fn share(&self, lanes: &mut HashMap<String, Lane>, leaving: bool) -> Option<bool> {
        let busy = lanes.iter().filter(|(_, lane)| !lane.in_flight.is_empty()).map(|(id, _)| id.clone()).collect();
        let me = self.me.clone();
        match self.db.write(move |db| share::share(db, &me, &busy, leaving, now())).await {
            Ok(share) => {
                wake(lanes, share.waiting);
                for (endpoint, lane) in lanes.iter_mut() {
                    lane.draining = share.drain.contains(endpoint);
                }
                Some(share.alone)
            }
            Err(error) => {
                tracing::error!(%error, "sunucular arası paylaşım yenilenemedi");
                None
            }
        }
    }

    async fn look(&self, lanes: &mut HashMap<String, Lane>) {
        let me = self.me.id.clone();
        match self.db.read(move |db| share::waiting(db, &me)).await {
            Ok(waiting) => wake(lanes, waiting),
            Err(error) => tracing::error!(%error, "bekleyen teslimler okunamadı"),
        }
    }

    async fn start_due(&self, lanes: &mut HashMap<String, Lane>, turn: &mut u64) {
        let time = now();
        let mut free = self.limits.total - lanes.values().map(|lane| lane.in_flight.len()).sum::<usize>();
        let mut ready: Vec<(&String, &mut Lane)> = lanes
            .iter_mut()
            .filter(|(_, lane)| lane.next.is_some_and(|next| next <= time) && lane.has_room(self.limits.per_endpoint))
            .collect();
        // Toplam sınır dolunca hep aynı kulvarlar beslenmesin, en uzun süredir bakılmayan öne geçer.
        ready.sort_by_key(|(_, lane)| lane.served);
        for (endpoint, lane) in ready {
            let room = free.min(self.limits.per_endpoint - lane.in_flight.len());
            if room == 0 {
                break;
            }
            // Yoldakiler de veritabanında bekliyor görünür, onları eleyince elde `room` kadar yeni kalsın.
            let limit = room + lane.in_flight.len();
            let (me, key) = (self.me.id.clone(), endpoint.clone());
            let (found, later) = match self.db.read(move |db| store::due(db, &me, &key, time, limit)).await {
                Ok(found) => found,
                Err(error) => {
                    tracing::error!(%error, endpoint, "bekleyen teslimler okunamadı");
                    lane.next = Some(time + DATABASE_PAUSE_MS);
                    continue;
                }
            };
            *turn += 1;
            lane.served = *turn;
            for due in lane.take(found, later, room, limit, time) {
                free -= 1;
                self.start(endpoint.clone(), due);
            }
        }
    }

    fn start(&self, endpoint: String, due: Due) {
        let (db, sender) = (self.db.clone(), self.sender.clone());
        let (policy, metrics) = (self.policy.clone(), self.metrics.clone());
        let signals = self.signals.clone();
        tokio::spawn(async move {
            metrics.in_flight.fetch_add(1, Relaxed);
            let outcome = sender.send(&due).await;
            metrics.in_flight.fetch_sub(1, Relaxed);
            metrics.attempt(outcome.delivered(), outcome.duration);

            // Aynı anda düşen teslimler aynı anda geri gelmesin.
            let jitter = rand::random_range(0.8..1.2);
            let delivery = due.delivery;
            let next = match db.write(move |db| store::record(db, delivery, &outcome, &policy, jitter)).await {
                Ok(Verdict::Again(at)) => Some(at),
                Ok(Verdict::Delivered) => {
                    metrics.delivered.fetch_add(1, Relaxed);
                    None
                }
                Ok(Verdict::Failed) => {
                    metrics.failed.fetch_add(1, Relaxed);
                    None
                }
                Err(error) => {
                    // Sonuç yazılamadı. Alıcı isteği ikinci kez alabilir ama teslim kaybolmaz.
                    tracing::error!(%error, delivery, "teslim sonucu yazılamadı");
                    sleep(Duration::from_millis(DATABASE_PAUSE_MS as u64)).await;
                    Some(now())
                }
            };
            let _ = signals.send(Signal::Done { endpoint, delivery, next });
        });
    }

    fn wake_time(&self, lanes: &HashMap<String, Lane>) -> Instant {
        let busy = lanes.values().map(|lane| lane.in_flight.len()).sum::<usize>() >= self.limits.total;
        let next = lanes
            .values()
            .filter(|lane| !busy && lane.has_room(self.limits.per_endpoint))
            .filter_map(|lane| lane.next)
            .min();
        let wait = next.map_or(3_600_000, |next| (next - now()).clamp(0, 3_600_000));
        Instant::now() + Duration::from_millis(wait as u64)
    }
}

fn wake(lanes: &mut HashMap<String, Lane>, waiting: Vec<(String, i64)>) {
    for (endpoint, at) in waiting {
        lanes.entry(endpoint).or_default().wake_at(at);
    }
}

fn apply(lanes: &mut HashMap<String, Lane>, signal: Signal) {
    match signal {
        Signal::Due { endpoint, at } => lanes.entry(endpoint).or_default().wake_at(at),
        Signal::Done { endpoint, delivery, next } => {
            let lane = lanes.entry(endpoint).or_default();
            lane.in_flight.remove(&delivery);
            if let Some(next) = next {
                lane.wake_at(next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn due(delivery: i64) -> Due {
        Due { delivery, event: String::new(), body: String::new(), url: String::new(), secrets: Vec::new() }
    }

    fn lane(in_flight: &[i64]) -> Lane {
        Lane { in_flight: in_flight.iter().copied().collect(), ..Lane::default() }
    }

    #[test]
    fn yoldakiler_ikinci_kez_gonderilmez() {
        let mut lane = lane(&[1, 2]);
        let taken = lane.take(vec![due(1), due(2), due(3)], Some(900), 2, 4, 100);
        assert_eq!(taken.iter().map(|d| d.delivery).collect::<Vec<_>>(), [3]);
        assert_eq!(lane.next, Some(900));
    }

    /// 1, 2 ve 3 bitip veritabanına yazılmış ama haberleri gelmemişse sorgu onların yerine yenilerini getirir.
    /// Yer olmadığı için alınamayan 5 unutulmamalı.
    #[test]
    fn yer_kalmayinca_atlanan_teslim_icin_yeniden_bakilir() {
        let mut lane = lane(&[1, 2, 3]);
        let taken = lane.take(vec![due(4), due(5)], None, 1, 4, 100);
        assert_eq!(taken.len(), 1);
        assert_eq!(lane.next, Some(100));
    }

    #[test]
    fn sinir_kadar_kayit_geldiyse_arkasi_vardir() {
        let mut lane = lane(&[]);
        assert_eq!(lane.take(vec![due(1), due(2)], None, 2, 2, 100).len(), 2);
        assert_eq!(lane.next, Some(100));
    }
}
