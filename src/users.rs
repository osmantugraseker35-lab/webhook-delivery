//! Kullanıcılar, yetkileri ve kimin ne yaptığının kaydı.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, Row, named_params, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use unicode_security::confusable_detection::skeleton;

use crate::db::Db;
use crate::error::{Error, Result};
use crate::util::{date, maybe_date};

const SELECT_USER: &str = "SELECT id, unseal(name, 'users.name:' || id) AS name, role, events, enabled, digest,
    ending, created_at, last_used_at FROM users";
const USER: Error = Error::NotFound("Kullanıcı");
/// Başka bir sunucuda silinen anahtar burada en çok bu kadar daha çalışır.
const FRESH: Duration = Duration::from_secs(1);
/// Son kullanım zamanı her istekte değil, bu aralıkla yazılır.
const TOUCH_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Her şey, kullanıcılar dahil.
    Admin,
    /// Uç noktaları yönetir, yeniden gönderir, olay yayınlar.
    Editor,
    /// Yalnızca olay yayınlar. Uygulamalar için.
    Publisher,
    /// Yalnızca bakar, imza anahtarlarını göremez.
    Viewer,
}

/// Bir isteğin gerektirdiği yetki.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Nothing,
    Read,
    Publish,
    Edit,
    Manage,
}

impl Role {
    pub fn may(self, need: Need) -> bool {
        match need {
            Need::Nothing => true,
            Need::Read => self != Role::Publisher,
            Need::Publish => self != Role::Viewer,
            Need::Edit => matches!(self, Role::Admin | Role::Editor),
            Need::Manage => self == Role::Admin,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Editor => "editor",
            Role::Publisher => "publisher",
            Role::Viewer => "viewer",
        }
    }

    fn parse(text: &str) -> Role {
        match text {
            "admin" => Role::Admin,
            "editor" => Role::Editor,
            "publisher" => Role::Publisher,
            _ => Role::Viewer,
        }
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct User {
    pub id: String,
    pub name: String,
    pub role: Role,
    /// Yayınlayabileceği olay türleri. Boşsa hepsi.
    pub events: Vec<String>,
    pub enabled: bool,
    /// Anahtarın son dört harfi, hangisi olduğu anlaşılsın diye.
    pub token_ending: String,
    #[serde(serialize_with = "date")]
    pub created_at: i64,
    #[serde(serialize_with = "maybe_date")]
    pub last_used_at: Option<i64>,
}

impl User {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<User> {
        Ok(User {
            id: row.get("id")?,
            name: row.get("name")?,
            role: Role::parse(&row.get::<_, String>("role")?),
            events: serde_json::from_str(&row.get::<_, String>("events")?).unwrap_or_default(),
            enabled: row.get("enabled")?,
            token_ending: row.get("ending")?,
            created_at: row.get("created_at")?,
            last_used_at: row.get("last_used_at")?,
        })
    }

    /// `KANCA_TOKEN` ile gelen.
    pub fn root() -> User {
        User {
            id: "root".into(),
            name: "KANCA_TOKEN".into(),
            role: Role::Admin,
            events: Vec::new(),
            enabled: true,
            token_ending: String::new(),
            created_at: 0,
            last_used_at: None,
        }
    }
}

/// Büyük/küçük harf, ayraç ve benzer görünen harflerle `KANCA_TOKEN` taklidi.
pub fn looks_like_root(name: &str) -> bool {
    let plain = |text: &str| -> String {
        skeleton(text).flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric()).collect()
    };
    let root = plain("kanca_token");
    [name, &name.to_lowercase(), &name.to_uppercase()]
        .iter()
        .any(|form| plain(form) == root || plain(form) == plain("KANCA_TOKEN"))
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token).into()
}

fn ending(token: &str) -> String {
    token.chars().skip(token.chars().count().saturating_sub(4)).collect()
}

pub fn users(db: &Connection) -> Result<Vec<User>> {
    let mut statement = db.prepare_cached(&format!("{SELECT_USER} ORDER BY 2 COLLATE NOCASE"))?;
    Ok(statement.query_map([], User::from_row)?.collect::<Result<_, _>>()?)
}

pub fn user(db: &Connection, id: &str) -> Result<User> {
    db.query_row(&format!("{SELECT_USER} WHERE id = ?1"), [id], User::from_row).optional()?.ok_or(USER)
}

pub struct NewUser {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub events: Vec<String>,
    pub token: String,
}

/// Anahtarın kendisi saklanmaz, yalnızca özeti yazılır.
pub fn add(db: &Connection, new: &NewUser, now: i64) -> Result<User> {
    free_name(db, &new.name, "")?;
    db.execute(
        "INSERT INTO users (id, name, role, events, digest, ending, created_at)
         VALUES (?1, seal(?2, 'users.name:' || ?1), ?3, ?4, ?5, ?6, ?7)",
        params![new.id, new.name, new.role.name(), json(&new.events), digest(&new.token), ending(&new.token), now],
    )?;
    user(db, &new.id)
}

#[derive(Default)]
pub struct UserChange {
    pub name: Option<String>,
    pub role: Option<Role>,
    pub events: Option<Vec<String>>,
    pub enabled: Option<bool>,
}

pub fn change(db: &Connection, id: &str, change: &UserChange) -> Result<User> {
    if let Some(name) = &change.name {
        free_name(db, name, id)?;
    }
    db.execute(
        "UPDATE users SET
            name = COALESCE(seal(:name, 'users.name:' || :id), name),
            role = COALESCE(:role, role),
            events = COALESCE(:events, events),
            enabled = COALESCE(:enabled, enabled)
         WHERE id = :id",
        named_params! {
            ":id": id,
            ":name": change.name,
            ":role": change.role.map(Role::name),
            ":events": change.events.as_deref().map(json),
            ":enabled": change.enabled,
        },
    )?;
    user(db, id)
}

pub fn rotate(db: &Connection, id: &str, token: &str) -> Result<User> {
    db.execute("UPDATE users SET digest = ?2, ending = ?3 WHERE id = ?1", params![id, digest(token), ending(token)])?;
    user(db, id)
}

pub fn delete(db: &Connection, id: &str) -> Result<User> {
    let user = user(db, id)?;
    db.execute("DELETE FROM users WHERE id = ?1", [id])?;
    Ok(user)
}

pub fn has_admin(db: &Connection) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM users WHERE role = 'admin' AND enabled = 1)";
    Ok(db.query_row(sql, [], |row| row.get(0))?)
}

fn free_name(db: &Connection, name: &str, except: &str) -> Result<()> {
    let sql = "SELECT EXISTS (SELECT 1 FROM users WHERE unseal(name, 'users.name:' || id) = ?1 AND id <> ?2)";
    if db.query_row(sql, [name, except], |row| row.get(0))? {
        return Err(Error::Conflict("Bu adda bir kullanıcı var.".into()));
    }
    Ok(())
}

fn json(events: &[String]) -> String {
    serde_json::to_string(events).expect("metin dizisi her zaman JSON'a çevrilir")
}

fn touch(db: &Connection, id: &str, now: i64) -> Result<()> {
    db.execute("UPDATE users SET last_used_at = ?2 WHERE id = ?1", params![id, now])?;
    Ok(())
}

type Known = HashMap<[u8; 32], User>;

/// Anahtardan kullanıcıyı bulur. Her istekte veritabanına gitmemek için listeyi kısa süre bellekte tutar.
pub struct Door {
    root: Option<[u8; 32]>,
    known: RwLock<Option<(Instant, Known)>>,
}

impl Door {
    pub fn new(root: Option<&str>) -> Door {
        Door { root: root.map(digest), known: RwLock::new(None) }
    }

    /// Bu sunucuda yapılan değişiklik beklemeden geçerli olsun.
    pub async fn refresh(&self) {
        *self.known.write().await = None;
    }

    pub async fn open(&self, db: &Db, token: &str, now: i64) -> Result<Option<User>> {
        let given = digest(token);
        if self.root == Some(given) {
            return Ok(Some(User::root()));
        }
        let fresh = |known: &Option<(Instant, Known)>| known.as_ref().is_some_and(|(at, _)| at.elapsed() < FRESH);
        let mut known = self.known.read().await;
        if !fresh(&known) {
            drop(known);
            let mut stale = self.known.write().await;
            if !fresh(&stale) {
                *stale = Some((Instant::now(), db.read(load).await?));
            }
            known = stale.downgrade();
        }
        let user = known.as_ref().and_then(|(_, known)| known.get(&given)).cloned();
        drop(known);
        if let Some(user) = &user
            && user.last_used_at.is_none_or(|last| now - last > TOUCH_MS)
        {
            let id = user.id.clone();
            db.write(move |db| touch(db, &id, now)).await?;
            self.refresh().await;
        }
        Ok(user)
    }
}

fn load(db: &Connection) -> Result<Known> {
    let mut statement = db.prepare_cached(&format!("{SELECT_USER} WHERE enabled = 1"))?;
    let rows = statement.query_map([], |row| Ok((row.get("digest")?, User::from_row(row)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// Kayıt

/// Değişikliği yapanı ve ne yaptığını, değişiklikle aynı işlemde yazar.
pub struct Note {
    user: String,
    user_id: String,
    action: &'static str,
}

impl Note {
    pub fn new(user: &User, action: &'static str) -> Note {
        Note { user: user.name.clone(), user_id: user.id.clone(), action }
    }

    pub fn save(&self, db: &Connection, target: &str, now: i64) -> Result<()> {
        db.prepare_cached(
            "INSERT INTO log (id, happened_at, user, action, target, user_id)
             SELECT n, ?1, seal(?2, 'log.user:' || n), ?3, seal(?4, 'log.target:' || n), ?5
             FROM (SELECT COALESCE(MAX(id), 0) + 1 AS n FROM log)",
        )?
        .execute(params![now, self.user, self.action, target, self.user_id])?;
        Ok(())
    }
}

#[derive(Serialize, Debug)]
pub struct Entry {
    pub id: i64,
    #[serde(serialize_with = "date")]
    pub at: i64,
    pub user: String,
    /// `root` kurulum anahtarıdır. 0.3 ve öncesinin kayıtlarında boş.
    pub user_id: String,
    pub action: String,
    pub target: String,
}

pub fn log(db: &Connection, before: Option<i64>, limit: usize) -> Result<Vec<Entry>> {
    let mut statement = db.prepare_cached(
        "SELECT id, happened_at, unseal(user, 'log.user:' || id), action, unseal(target, 'log.target:' || id), user_id
         FROM log WHERE id < COALESCE(?1, id + 1) ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![before, limit as i64], |row| {
        Ok(Entry {
            id: row.get(0)?,
            at: row.get(1)?,
            user: row.get(2)?,
            action: row.get(3)?,
            target: row.get(4)?,
            user_id: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn delete_old_log(db: &Connection, before: i64) -> Result<usize> {
    Ok(db.execute("DELETE FROM log WHERE happened_at < ?1", [before])?)
}
