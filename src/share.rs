//! Aynı veritabanını kullanan sunucular arasında uç nokta paylaşımı.
//!
//! Her uç noktanın tek sahibi vardır ve teslimlerini yalnızca o gönderir. Böylece aynı
//! istek iki sunucudan birden çıkmaz, uç nokta başına istek sınırı da toplamda geçerli
//! kalır. Sunucular düzenli olarak "buradayım" yazar. Yazmayı bırakanın uç noktaları
//! ötekilere dağıtılır, yeni katılana yükü fazla olanlar kendi uç noktalarını devreder.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::Result;
use crate::util::date;

/// Veritabanını başka hiçbir sunucu kullanmıyorken çalışır. Kalan kayıtlar düzgün kapanmamış sunuculardandır.
pub const CLEAR: &str = "DELETE FROM servers";

#[derive(Clone)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub started: i64,
    /// Bu kadar süre haber vermeyen sunucu ölmüş sayılır.
    pub takeover: Duration,
    pub others: Arc<Mutex<Others>>,
}

/// Ötekilerin yazdığı zamanın en son ne zaman değiştiği, bu sürecin monoton saatiyle. Yazılan zamanlar
/// birbiriyle ya da duvar saatiyle karşılaştırılmaz: saat geri alınsa da ileri atlasa da sonuç değişmez.
#[derive(Default)]
pub struct Others {
    looked: Option<Instant>,
    seen: HashMap<String, (i64, Instant)>,
}

impl Others {
    /// `takeover` boyunca yazdığı zaman değişmeyen sunucuları döndürür.
    fn silent(&mut self, rows: Vec<(String, i64)>, takeover: Duration, now: Instant) -> Vec<String> {
        // Bu süreç uyumuşsa ötekiler de uyumuş olabilir, saymaya baştan başlanır.
        if self.looked.is_some_and(|looked| now - looked > takeover) {
            self.seen.clear();
        }
        self.looked = Some(now);
        let mut before = std::mem::take(&mut self.seen);
        let mut silent = Vec::new();
        for (id, seen_at) in rows {
            let entry = before.remove(&id).filter(|(known, _)| *known == seen_at).unwrap_or((seen_at, now));
            if now - entry.1 > takeover {
                silent.push(id);
            } else {
                self.seen.insert(id, entry);
            }
        }
        silent
    }
}

pub struct Share {
    /// Bu sunucuya düşen ve bekleyen işi olan uç noktalar, en yakın zamanlarıyla.
    pub waiting: Vec<(String, i64)>,
    /// Devredilecek ama yolda isteği olanlar. Yeni istek başlamazsa sonraki paylaşımda devredilirler.
    pub drain: HashSet<String>,
    pub alone: bool,
}

/// Sunucunun yaşadığını yazar, sahipsizleri dağıtır, fazlasını devreder.
///
/// `busy` içindekilerin yolda isteği var, devredilirse yeni sahibi aynı teslimi bir daha gönderirdi.
/// `leaving` doluysa sunucu kapanıyordur ve elindekilerin hepsini vermeye çalışır.
pub fn share(db: &Connection, me: &Member, busy: &HashSet<String>, leaving: bool, now: i64) -> Result<Share> {
    share_at(db, me, busy, leaving, now, Instant::now())
}

fn share_at(
    db: &Connection,
    me: &Member,
    busy: &HashSet<String>,
    leaving: bool,
    now: i64,
    clock: Instant,
) -> Result<Share> {
    db.prepare_cached(
        "INSERT INTO servers (id, name, started_at, seen_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET seen_at = ?4",
    )?
    .execute(params![me.id, me.name, me.started, now])?;
    let rows = db
        .prepare_cached("SELECT id, seen_at FROM servers WHERE id <> ?1")?
        .query_map([&me.id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let silent = me.others.lock().unwrap_or_else(PoisonError::into_inner).silent(rows, me.takeover, clock);
    for id in silent {
        let name: String = db.query_row("DELETE FROM servers WHERE id = ?1 RETURNING name", [&id], |row| row.get(0))?;
        tracing::warn!(server = name, "sunucudan haber yok, uç noktaları devralınıyor");
    }

    let mut loads = loads(db)?;
    let alone = loads.len() == 1;
    let leaving = leaving && !alone;
    if leaving {
        loads.remove(&me.id);
    }
    give_orphans(db, &mut loads)?;

    let mut mine = owned(db, &me.id)?;
    // Boşta olanlar önce verilir, yetmezse yoldakilerden gerektiği kadarı boşaltılır.
    mine.sort_by_key(|endpoint| busy.contains(endpoint));
    let mut left = mine.len();
    let mut drain = HashSet::new();
    for endpoint in mine {
        let target = lightest(&loads);
        if !leaving && left <= loads[&target] + 1 {
            break;
        }
        left -= 1;
        *loads.get_mut(&target).expect("listeden seçildi") += 1;
        loads.entry(me.id.clone()).and_modify(|load| *load = left);
        if busy.contains(&endpoint) {
            drain.insert(endpoint);
        } else {
            db.prepare_cached("UPDATE leases SET server = ?2 WHERE endpoint = ?1")?.execute([&endpoint, &target])?;
        }
    }
    Ok(Share { waiting: waiting(db, &me.id)?, drain, alone })
}

/// Sunucunun en son ne zaman "buradayım" yazdığı.
pub fn seen(db: &Connection, me: &str) -> Result<Option<i64>> {
    let sql = "SELECT seen_at FROM servers WHERE id = ?1";
    Ok(db.query_row(sql, [me], |row| row.get(0)).optional()?)
}

/// Sunucuyu listeden siler, elinde kalanları ötekilere bırakır.
pub fn leave(db: &Connection, me: &str) -> Result<()> {
    db.execute("DELETE FROM servers WHERE id = ?1", [me])?;
    let mut loads = loads(db)?;
    if loads.is_empty() { Ok(()) } else { give_orphans(db, &mut loads) }
}

/// Yeni uç nokta, eklendiği sunucunun olur. Sunucu listeden çıkmışsa sahipsiz kalır ve sıradaki paylaşımda dağıtılır.
pub fn keep(db: &Connection, endpoint: &str, me: &str) -> Result<()> {
    db.execute("INSERT INTO leases (endpoint, server) SELECT ?1, id FROM servers WHERE id = ?2", [endpoint, me])?;
    Ok(())
}

pub fn owns(db: &Connection, me: &str, endpoint: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM leases WHERE endpoint = ?1 AND server = ?2)")?
        .query_row([endpoint, me], |row| row.get(0))?)
}

/// Sunucunun bekleyen işi olan açık uç noktaları.
pub fn waiting(db: &Connection, me: &str) -> Result<Vec<(String, i64)>> {
    let mut statement = db.prepare_cached(
        "SELECT p.id, (SELECT MIN(next_at) FROM deliveries d WHERE d.endpoint = p.id AND d.status = 'pending') AS next
         FROM leases l JOIN endpoints p ON p.id = l.endpoint WHERE l.server = ?1 AND p.enabled = 1 AND next IS NOT NULL",
    )?;
    Ok(statement.query_map([me], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?)
}

fn loads(db: &Connection) -> Result<BTreeMap<String, usize>> {
    let mut statement = db.prepare_cached(
        "SELECT s.id, COUNT(l.endpoint) FROM servers s LEFT JOIN leases l ON l.server = s.id GROUP BY s.id",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as usize)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn owned(db: &Connection, me: &str) -> Result<Vec<String>> {
    let mut statement = db.prepare_cached("SELECT endpoint FROM leases WHERE server = ?1")?;
    Ok(statement.query_map([me], |row| row.get(0))?.collect::<Result<_, _>>()?)
}

fn give_orphans(db: &Connection, loads: &mut BTreeMap<String, usize>) -> Result<()> {
    let orphans = db
        .prepare_cached("SELECT id FROM endpoints WHERE id NOT IN (SELECT endpoint FROM leases)")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    for endpoint in orphans {
        let target = lightest(loads);
        db.prepare_cached("INSERT INTO leases (endpoint, server) VALUES (?1, ?2)")?.execute([&endpoint, &target])?;
        *loads.get_mut(&target).expect("listeden seçildi") += 1;
    }
    Ok(())
}

fn lightest(loads: &BTreeMap<String, usize>) -> String {
    loads.iter().min_by_key(|(_, load)| **load).expect("en az bir sunucu var").0.clone()
}

#[derive(Serialize, Debug)]
pub struct ServerInfo {
    pub id: String,
    pub name: String,
    pub endpoints: i64,
    #[serde(serialize_with = "date")]
    pub started_at: i64,
    #[serde(serialize_with = "date")]
    pub seen_at: i64,
}

pub fn servers(db: &Connection) -> Result<Vec<ServerInfo>> {
    let mut statement = db.prepare_cached(
        "SELECT id, name, (SELECT COUNT(*) FROM leases WHERE server = servers.id), started_at, seen_at
         FROM servers ORDER BY started_at, id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(ServerInfo {
            id: row.get(0)?,
            name: row.get(1)?,
            endpoints: row.get(2)?,
            started_at: row.get(3)?,
            seen_at: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(endpoints: usize) -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        db.execute_batch(crate::store::SCHEMA).unwrap();
        for i in 0..endpoints {
            db.execute(
                "INSERT INTO endpoints (id, url, description, events, secret, created_at) VALUES (?1, '', '', '[]', x'', 0)",
                [format!("ep{i:02}")],
            )
            .unwrap();
        }
        db
    }

    fn member(id: &str) -> Member {
        thread_local! {
            static MEMBERS: std::cell::RefCell<HashMap<String, Member>> = Default::default();
        }
        // Gördükleri saklansın diye her sunucu bir kez kurulur.
        let new = || Member {
            id: id.into(),
            name: id.into(),
            started: 0,
            takeover: Duration::from_secs(10),
            others: Default::default(),
        };
        MEMBERS.with_borrow_mut(|all| all.entry(id.into()).or_insert_with(new).clone())
    }

    fn tick(db: &Connection, id: &str, busy: &[&str], leaving: bool, now: i64) -> Share {
        thread_local! {
            static START: Instant = Instant::now();
        }
        let clock = START.with(|start| *start) + Duration::from_millis(now as u64);
        let busy = busy.iter().map(|b| b.to_string()).collect();
        share_at(db, &member(id), &busy, leaving, now, clock).unwrap()
    }

    fn counts(db: &Connection) -> Vec<(String, i64)> {
        servers(db).unwrap().into_iter().map(|s| (s.id, s.endpoints)).collect()
    }

    fn expect(db: &Connection, wanted: &[(&str, i64)]) {
        assert_eq!(counts(db), wanted.iter().map(|(id, n)| (id.to_string(), *n)).collect::<Vec<_>>());
        let orphans: i64 = db
            .query_row("SELECT COUNT(*) FROM endpoints WHERE id NOT IN (SELECT endpoint FROM leases)", [], |r| r.get(0))
            .unwrap();
        assert_eq!(orphans, 0);
    }

    #[test]
    fn yeni_gelene_yarisi_devredilir_ve_yer_degistirme_durur() {
        let db = setup(7);
        assert!(tick(&db, "a", &[], false, 0).alone);
        expect(&db, &[("a", 7)]);
        assert!(!tick(&db, "b", &[], false, 1).alone);
        tick(&db, "a", &[], false, 2);
        expect(&db, &[("a", 4), ("b", 3)]);
        for now in 3..9 {
            tick(&db, if now % 2 == 0 { "a" } else { "b" }, &[], false, now);
            expect(&db, &[("a", 4), ("b", 3)]);
        }
    }

    #[test]
    fn yoldaki_istegi_olan_devredilmez() {
        let db = setup(4);
        tick(&db, "a", &[], false, 0);
        tick(&db, "b", &[], false, 1);
        let share = tick(&db, "a", &["ep00", "ep01", "ep02"], false, 2);
        expect(&db, &[("a", 3), ("b", 1)]);
        assert_eq!(share.drain.len(), 1, "yarısı için bir tane daha boşalmalı");
        let drained = share.drain.iter().next().unwrap();
        let busy: Vec<_> = ["ep00", "ep01", "ep02"].into_iter().filter(|e| e != drained).collect();
        assert!(tick(&db, "a", &busy, false, 3).drain.is_empty());
        expect(&db, &[("a", 2), ("b", 2)]);
        assert!(busy.iter().all(|e| owns(&db, "a", e).unwrap()));
    }

    #[test]
    fn haber_vermeyenin_yuku_dagitilir_geri_gelince_elinde_bir_sey_yoktur() {
        let db = setup(6);
        tick(&db, "a", &[], false, 0);
        tick(&db, "b", &[], false, 0);
        tick(&db, "c", &[], false, 0);
        tick(&db, "a", &[], false, 1);
        expect(&db, &[("a", 2), ("b", 2), ("c", 2)]);
        // Susma süresi, son yazılanın görüldüğü andan sayılır.
        tick(&db, "b", &[], false, 2);
        tick(&db, "c", &[], false, 2);
        tick(&db, "b", &[], false, 9_000);
        tick(&db, "c", &[], false, 9_000);
        expect(&db, &[("a", 2), ("b", 2), ("c", 2)]);
        tick(&db, "b", &[], false, 10_003);
        expect(&db, &[("b", 3), ("c", 3)]);
        assert!(!owns(&db, "a", "ep00").unwrap() && !owns(&db, "a", "ep05").unwrap());
        tick(&db, "a", &[], false, 10_004);
        assert_eq!(counts(&db)[0], ("a".into(), 0));
    }

    #[test]
    fn kapanan_sunucu_bosta_olanlari_hemen_kalanini_cikarken_verir() {
        let db = setup(4);
        tick(&db, "a", &[], false, 0);
        tick(&db, "b", &[], false, 0);
        tick(&db, "a", &[], false, 1);
        let kept = owned(&db, "a").unwrap()[0].clone();
        tick(&db, "a", &[&kept], true, 2);
        expect(&db, &[("a", 1), ("b", 3)]);
        leave(&db, "a").unwrap();
        expect(&db, &[("b", 4)]);
        tick(&db, "b", &[], true, 3);
        expect(&db, &[("b", 4)]);
    }

    #[test]
    fn saat_oynasa_da_yalnizca_susan_olu_sayilir() {
        let (mut others, start) = (Others::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        let takeover = Duration::from_secs(10);
        let rows = |a, b| vec![("olu".to_string(), a), ("canli".to_string(), b)];
        // Ölenin yazdığı zaman gelecekte, canlınınki saat geri alındığı için küçülüyor.
        assert!(others.silent(rows(9_000_000, 500), takeover, at(0)).is_empty());
        assert!(others.silent(rows(9_000_000, 400), takeover, at(8)).is_empty());
        assert_eq!(others.silent(rows(9_000_000, 300), takeover, at(16)), ["olu"]);
        // Uzun uykudan sonra kimse hemen ölü sayılmaz.
        assert!(others.silent(rows(1, 300), takeover, at(100)).is_empty());
    }
}
