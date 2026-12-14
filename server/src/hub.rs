//! Accounts (docs/15). One server, many people, each with their own assistant.
//!
//! The server token (the "server password") only lets a phone talk to this server. To get in, a
//! person signs in to an account with a username and passphrase. Each account is a complete,
//! separate `App`: its own encrypted database (keyed with its own data key), memory, mind,
//! jobs, settings, models, tokens, logs and folders. Nothing is shared between accounts.
//!
//! An account's data key exists only wrapped: once by the passphrase (Argon2id), once by the
//! recovery key shown at sign-up. Signing in unwraps it into memory; it is never written to disk
//! unwrapped. It stays there until the server restarts or the account is locked, so the mind,
//! reminders and reports keep working while the person is away. After a restart nothing of an
//! account runs until its owner signs in once. The routes are in `hub_http.rs`.

use crate::{App, config::Config, model, util, vault};
use axum::Router;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

pub type Models = dyn Fn(&Config) -> Result<Arc<dyn model::Adapter>, String> + Send + Sync;

pub struct Hub {
    pub cfg: Config,
    pub(crate) sdb: Mutex<Connection>,
    pub(crate) apps: RwLock<HashMap<String, Arc<App>>>,
    pub(crate) routers: RwLock<HashMap<String, Router>>,
    /// username -> (failures in a row, locked until)
    fails: Mutex<HashMap<String, (u32, i64)>>,
    models: Box<Models>,
    /// Wrong tokens per caller address: (misses in a row, last miss, locked until, how many times locked).
    guesses: Mutex<HashMap<String, (u32, i64, i64, u32)>>,
    /// When this server started (unix seconds), for the admin dashboard.
    started: i64,
    /// Admin sessions (`hub_admin.rs`): token hash -> (made, last used).
    pub(crate) admin_sessions: Mutex<HashMap<String, (i64, i64)>>,
    /// The hash of the one-time admin setup code, while no admin login exists.
    pub(crate) admin_setup: Mutex<Option<String>>,
    /// (stored Argon2id value, SHA-256 of the token) once the token has passed the slow check, so later requests stay
    /// fast. Tied to the stored value: a new server password set from the CLI ends it at once.
    sac_ok: Mutex<Option<(String, String)>>,
    /// account id -> when a request last reached it (unix seconds), for the idle lock.
    seen: Mutex<HashMap<String, i64>>,
    /// `<account>:<SHA-256 of the token secret>` -> when that device's `last_seen` was last written (unix seconds),
    /// so a busy device costs one database write a minute, not one per request.
    presence: Mutex<HashMap<String, i64>>,
}

/// The device kinds a client may name when it signs in. Anything else is refused; none given means `browser`.
pub const DEVICE_KINDS: [&str; 3] = ["android", "desktop", "browser"];
/// A device's `last_seen` is written at most this often (seconds).
pub const PRESENCE_SECS: i64 = 60;
/// Sessions kept per account that were not remembered (no device key): the newest ones, none older than the sign-in lifetime.
const SESSIONS_KEPT: i64 = 20;
/// Start of the message a locked-out caller gets. The HTTP layer turns it into 429.
pub(crate) const THROTTLED: &str = "too many wrong tries";
/// One answer for an unknown name and a wrong passphrase, so the answer never says which names exist.
const WRONG_LOGIN: &str = "wrong username or passphrase";

/// The `kind` field of a sign-in body: absent or empty is `browser`; a name outside `DEVICE_KINDS` is an error.
pub fn device_kind(body: &Value) -> Result<String, String> {
    match body.get("kind") {
        None | Some(Value::Null) => Ok("browser".into()),
        Some(Value::String(s)) if s.trim().is_empty() => Ok("browser".into()),
        Some(Value::String(s)) if DEVICE_KINDS.contains(&s.trim().to_ascii_lowercase().as_str()) => Ok(s.trim().to_ascii_lowercase()),
        _ => Err(format!("kind must be one of: {}", DEVICE_KINDS.join(", "))),
    }
}

/// The `device_uid` field of a sign-in body: the client's own lasting id for itself (the Android app derives it from the
/// phone; a browser keeps a random one). Absent or empty is none (an older app). It is a claim, not a proof: it only
/// lets the same device sign in again into its old row instead of a new one, after the passphrase was checked.
pub fn device_uid(body: &Value) -> Result<Option<String>, String> {
    const BAD: &str = "device_uid must be 16 to 64 letters, digits, - or _";
    match body.get("device_uid") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => {
            let s = s.trim();
            if (16..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { Ok(Some(s.to_string())) } else { Err(BAD.into()) }
        }
        _ => Err(BAD.into()),
    }
}

/// What a client says about itself when it signs in.
#[derive(Clone, Debug, Default)]
pub struct SignIn<'a> {
    /// Up to 4 words naming the device ("Pixel 8 (app)").
    pub label: &'a str,
    /// Remember this phone: the server wraps the data key with a device key only the phone keeps.
    pub enroll: bool,
    /// One of `DEVICE_KINDS`.
    pub kind: &'a str,
    /// The client's lasting id (`device_uid`), if it sent one.
    pub uid: Option<&'a str>,
}

/// The stored form of a device's lasting id: tied to the account, so two accounts on one phone are not linked by it.
fn uid_hash(account: &str, uid: &str) -> String {
    util::sha256_hex(format!("device-uid:{account}:{uid}").as_bytes())
}

/// A device row after a sign-in.
struct Registered {
    id: String,
    /// `{id, key}` once, when the device is remembered.
    key: Option<Value>,
    /// It was this device's row from before (same lasting id), not a new one.
    same: bool,
    /// The sign-in token that row held before, when it was reused.
    old_token: Option<String>,
}

/// Why a signed-in person could not sign a device out.
#[derive(Debug, PartialEq, Eq)]
pub enum DeviceError {
    /// No such device on this account (another account's device looks the same).
    NotFound,
    /// It is the device making the call.
    Current,
}

/// The seconds in a lock-out answer (`too many wrong tries; wait 30 seconds`), or none when `msg` is some other error.
pub(crate) fn throttled_wait(msg: &str) -> Option<i64> {
    msg.starts_with(THROTTLED).then(|| msg.rsplit_once("wait ").and_then(|(_, r)| r.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap_or(30))
}

/// The server token kept as Argon2id (`salt:hash`, hex), never as a fast hash (security review #16).
/// Lighter settings than an account passphrase (19 MiB, 2 passes): it is checked on server routes.
pub(crate) fn sac_hash(token: &str, salt: &str) -> String {
    use argon2::{Algorithm, Argon2, Params, Version};
    let mut out = [0u8; 32];
    let ok = Params::new(19 * 1024, 2, 1, Some(32))
        .ok()
        .and_then(|p| Argon2::new(Algorithm::Argon2id, Version::V0x13, p).hash_password_into(token.as_bytes(), salt.as_bytes(), &mut out).ok());
    if ok.is_none() {
        return String::new();
    }
    format!("{salt}:{}", vault::to_hex(&out))
}

fn sac_store(c: &Connection, token: &str) -> Result<(), String> {
    let h = sac_hash(token, &util::random_hex(16));
    if h.is_empty() {
        return Err("could not hash the server token".into());
    }
    c.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('token_argon', ?1)", [h]).map_err(|e| e.to_string())?;
    c.execute("DELETE FROM meta WHERE key = 'token_hash'", []).map_err(|e| e.to_string())?;
    Ok(())
}

/// Misses for one name from all addresses together before that name is locked everywhere.
const NAME_WIDE: u32 = 50;

thread_local! {
    /// Who is calling, set by `hub_http` around each server route (the address, or `local`).
    pub(crate) static CALLER: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The name as kept in the failure counters: capped, so a caller who has no account cannot fill memory with long names.
fn short(username: &str) -> String {
    username.chars().take(64).collect()
}

fn fail_key(username: &str) -> String {
    format!("{}@{}", short(username), CALLER.with(|c| c.borrow().clone()))
}

/// How long an invite code works.
const INVITE_DAYS: i64 = 7;
/// The Server Access Code (SAC, the server password) needs at least this many characters.
pub const SAC_MIN: usize = 25;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS accounts (
  id TEXT PRIMARY KEY, username TEXT NOT NULL UNIQUE, status TEXT NOT NULL, created TEXT NOT NULL, last_login TEXT,
  salt TEXT, wrapped_pass TEXT, wrapped_recovery TEXT, tail_hash TEXT
);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS devices (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL, label TEXT, wrapped TEXT NOT NULL, created TEXT NOT NULL, last_seen TEXT, revoked INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS admin_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, action TEXT NOT NULL, account TEXT, detail TEXT
);
"#;

/// Columns added after the first release. `ALTER TABLE` fails when the column is there already; that is fine.
/// `devices.kind` is `android`, `desktop` or `browser` (older rows have none: only the Android app remembered phones then).
/// `devices.token_id` is the account sign-in token this device uses, so a request can be tied to its device.
/// A device row with an empty `wrapped` is a signed-in session that was not remembered: it has no device key.
/// `devices.uid` is the hash of the account and the client's lasting `device_uid`, so the same phone signing in again
/// (after a sign-out, a lost token or a server restart it could not unlock) gets its old row back instead of a new one.
const COLUMNS: [(&str, &str, &str); 6] = [
    ("accounts", "invite_hash", "TEXT"),
    ("accounts", "invite_expires", "INTEGER"),
    ("admin_log", "name", "TEXT"),
    ("devices", "kind", "TEXT"),
    ("devices", "token_id", "TEXT"),
    ("devices", "uid", "TEXT"),
];

pub(crate) fn open_schema(c: &Connection) -> Result<(), String> {
    c.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    for (table, column, def) in COLUMNS {
        crate::db::add_column(c, table, column, def).map_err(|e| format!("{table}.{column}: {e}"))?;
    }
    c.execute_batch("CREATE INDEX IF NOT EXISTS devices_uid ON devices (account_id, uid);").map_err(|e| format!("devices_uid: {e}"))?;
    Ok(())
}

/// An invite code people can read out and type: 12 letters and digits in groups of 4, without 0/O and 1/I/L.
pub(crate) fn invite_code() -> String {
    const ABC: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    // Only bytes below 31 * 8 = 248 are used, so every letter is equally likely (security review #29).
    let mut chars: Vec<char> = Vec::with_capacity(12);
    while chars.len() < 12 {
        for b in vault::random_key() {
            if (b as usize) < ABC.len() * 8 && chars.len() < 12 {
                chars.push(ABC[b as usize % ABC.len()] as char);
            }
        }
    }
    chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// Compare codes the way people type them: case, spaces and dashes do not matter.
pub(crate) fn code_hash(code: &str) -> String {
    let clean: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
    util::sha256_hex(clean.as_bytes())
}

/// Bytes used by a folder and everything in it.
fn dir_size(p: &FsPath) -> u64 {
    std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| match e.file_type() {
        Ok(t) if t.is_dir() => dir_size(&e.path()),
        Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
        _ => 0,
    }).sum()).unwrap_or(0)
}

type Row = (String, String, Option<String>, Option<String>, Option<String>, Option<String>);

fn valid_username(u: &str) -> bool {
    (3..=32).contains(&u.len()) && u.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

impl Hub {
    pub fn open(cfg: Config, models: Box<Models>) -> Result<Arc<Hub>, String> {
        std::fs::create_dir_all(cfg.data_dir.join("accounts")).map_err(|e| format!("data dir: {e}"))?;
        let path = cfg.data_dir.join("server.db");
        let c = crate::db::open_server(&path)?;
        open_schema(&c)?;
        let mut cfg = cfg;
        cfg.server_dir = cfg.data_dir.clone();
        Ok(Arc::new(Hub { cfg, sdb: Mutex::new(c), apps: Default::default(), routers: Default::default(), fails: Default::default(), models, guesses: Default::default(), started: util::unix_now(), admin_sessions: Default::default(), admin_setup: Default::default(), sac_ok: Default::default(), seen: Default::default(), presence: Default::default() }))
    }

    /// The server token: made once. It keeps the old owner token's text when there was one (so a phone that
    /// knew it can still connect); otherwise a new one is written to `server.token` (mode 0600). Returns where, when new.
    pub fn ensure_server_token(&self) -> Result<Option<PathBuf>, String> {
        let have: Option<String> = self.sdb.lock().unwrap().query_row("SELECT value FROM meta WHERE key IN ('token_hash', 'token_argon') LIMIT 1", [], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        if have.is_some() {
            return Ok(None);
        }
        let (token, path) = match std::fs::read_to_string(self.cfg.data_dir.join("owner.token")) {
            Ok(t) if t.trim().len() >= 32 => (t.trim().to_string(), None),
            _ => {
                let t = format!("srv_{}", util::random_hex(24));
                let p = self.cfg.data_dir.join("server.token");
                std::fs::write(&p, &t).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
                }
                (t, Some(p))
            }
        };
        sac_store(&self.sdb.lock().unwrap(), &token)?;
        Ok(path)
    }

    /// Change the server password (the server token) in `<data dir>/server.db`. The old one stops working at once;
    /// the plain `server.token` file, if any, is removed. Used by `agent-core server-password`, which reads it from stdin.
    pub fn set_server_password(data_dir: &FsPath, new: &str) -> Result<(), String> {
        let new = new.trim();
        if new.chars().count() < SAC_MIN {
            return Err(format!("the Server Access Code needs at least {SAC_MIN} characters"));
        }
        let c = crate::db::open_server(&data_dir.join("server.db"))?;
        open_schema(&c)?;
        sac_store(&c, new)?;
        let _ = std::fs::remove_file(data_dir.join("server.token"));
        Ok(())
    }

    /// Seconds a caller must wait, if too many wrong tokens came from it. Five misses in a row lock that address for
    /// 30 seconds, then 1, 2, 4 minutes, up to 15. A right token clears it; a quiet quarter hour clears it too.
    pub fn blocked_for(&self, who: &str) -> Option<i64> {
        let now = util::unix_now();
        self.guesses.lock().unwrap().get(who).filter(|g| g.2 > now).map(|g| g.2 - now)
    }

    pub(crate) fn token_missed(&self, who: &str) {
        let now = util::unix_now();
        let mut g = self.guesses.lock().unwrap();
        if g.len() > 5000 {
            g.retain(|_, v| v.2 > now || now - v.1 < 900); // forget old callers
        }
        let e = g.entry(who.to_string()).or_insert((0, now, 0, 0));
        if now - e.1 > 900 && e.2 <= now {
            *e = (0, now, 0, 0);
        }
        e.0 += 1;
        e.1 = now;
        if e.0 >= 5 {
            e.2 = now + (30i64 << e.3.min(5)).min(900);
            e.3 += 1;
            e.0 = 0;
        }
    }

    pub(crate) fn token_ok_from(&self, who: &str) {
        self.guesses.lock().unwrap().remove(who);
    }

    /// Check the server token. The first right answer after a start pays for Argon2id; later ones compare a cached
    /// SHA-256. An old fast hash (`token_hash`) is checked once and then replaced by the slow one.
    pub(crate) fn server_token_ok(&self, token: &str) -> bool {
        let quick = util::sha256_hex(token.as_bytes());
        let (argon, old): (Option<String>, Option<String>) = {
            let c = self.sdb.lock().unwrap();
            let get = |k: &str| c.query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| r.get::<_, String>(0)).ok();
            (get("token_argon"), get("token_hash"))
        };
        if let (Some(a), Some((ca, cq))) = (&argon, self.sac_ok.lock().unwrap().as_ref())
            && a == ca
        {
            return crate::hub_admin::same(cq, &quick);
        }
        let ok = match (argon, old) {
            (Some(a), _) => a.split_once(':').is_some_and(|(salt, _)| crate::hub_admin::same(&sac_hash(token, salt), &a)),
            (None, Some(h)) if crate::hub_admin::same(&h, &quick) => {
                if sac_store(&self.sdb.lock().unwrap(), token).is_ok() {
                    eprintln!("security: the server token is now kept as Argon2id instead of SHA-256");
                }
                true
            }
            _ => false,
        };
        if ok && let Ok(a) = self.sdb.lock().unwrap().query_row("SELECT value FROM meta WHERE key = 'token_argon'", [], |r| r.get::<_, String>(0)) {
            *self.sac_ok.lock().unwrap() = Some((a, quick));
        }
        ok
    }

    fn row(&self, username: &str) -> Option<Row> {
        self.sdb.lock().unwrap().query_row("SELECT id, status, salt, wrapped_pass, wrapped_recovery, tail_hash FROM accounts WHERE username = ?1", [username],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).ok()
    }

    pub(crate) fn is_active(&self, id: &str) -> bool {
        self.sdb.lock().unwrap().query_row("SELECT 1 FROM accounts WHERE id = ?1 AND status = 'active'", [id], |_| Ok(())).is_ok()
    }

    /// The admin makes a place for a person and gets a one-time invite code to pass on. Sign-up needs that code, so
    /// knowing the server password and the name is not enough to take the place. The person then sets their own
    /// passphrase; the admin never learns it.
    pub fn invite(&self, username: &str) -> Result<Value, String> {
        let username = username.trim().to_lowercase();
        if !valid_username(&username) {
            return Err("a username is 3 to 32 letters, digits, dash or underscore".into());
        }
        if self.row(&username).is_some() {
            return Err("that username is taken".into());
        }
        let id = util::random_hex(5);
        let (code, expires) = (invite_code(), util::unix_now() + INVITE_DAYS * 86400);
        self.sdb.lock().unwrap().execute("INSERT INTO accounts (id, username, status, created, invite_hash, invite_expires) VALUES (?1, ?2, 'invited', ?3, ?4, ?5)",
            params![id, username, util::now_iso(), code_hash(&code), expires]).map_err(|e| e.to_string())?;
        self.log_admin("invite", &id, &username);
        Ok(json!({ "id": id, "username": username, "status": "invited", "invite_code": code, "invite_days": INVITE_DAYS }))
    }

    /// A fresh invite code for an account that is not set up yet (the old code stops working). A half-done sign-up
    /// goes back to the start, so whoever started it cannot finish it.
    pub fn new_invite_code(&self, id: &str) -> Result<Value, String> {
        let (code, expires) = (invite_code(), util::unix_now() + INVITE_DAYS * 86400);
        let n = self.sdb.lock().unwrap().execute(
            "UPDATE accounts SET status = 'invited', salt = NULL, wrapped_pass = NULL, wrapped_recovery = NULL, tail_hash = NULL, invite_hash = ?1, invite_expires = ?2 WHERE id = ?3 AND status IN ('invited', 'pending')",
            params![code_hash(&code), expires, id]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("only an account that is not set up yet gets a new invite code".into());
        }
        self.log_admin("invite_code", id, "");
        Ok(json!({ "id": id, "invite_code": code, "invite_days": INVITE_DAYS }))
    }

    fn invite_ok(&self, id: &str, code: &str) -> bool {
        let row: Option<(Option<String>, Option<i64>)> = self.sdb.lock().unwrap()
            .query_row("SELECT invite_hash, invite_expires FROM accounts WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
        matches!(row, Some((Some(h), Some(exp))) if exp > util::unix_now() && h == code_hash(code))
    }

    // ---------------- admin ----------------

    /// Write one line to the admin log (server.db). Only ids, usernames and the action; never a secret.
    pub(crate) fn log_admin(&self, action: &str, account: &str, detail: &str) {
        let c = self.sdb.lock().unwrap();
        // The username as it was then, so the line still reads right after the account is removed.
        let name: Option<String> = c.query_row("SELECT username FROM accounts WHERE id = ?1", [account], |r| r.get(0)).optional().ok().flatten();
        let _ = c.execute("INSERT INTO admin_log (at, action, account, detail, name) VALUES (?1, ?2, ?3, ?4, ?5)", params![util::now_iso(), action, account, util::clean_line(detail, 2), name]);
        let _ = c.execute("DELETE FROM admin_log WHERE id <= (SELECT MAX(id) FROM admin_log) - 1000", []);
        eprintln!("admin: {action} {account}");
    }

    /// The newest admin log lines, newest first.
    pub fn admin_log(&self, limit: usize) -> Vec<Value> {
        let c = self.sdb.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT at, action, account, detail, COALESCE((SELECT username FROM accounts a WHERE a.id = l.account), l.name) FROM admin_log l ORDER BY id DESC LIMIT ?1") else { return vec![] };
        st.query_map([limit.clamp(1, 500) as i64], |r| Ok(json!({ "at": r.get::<_, String>(0)?, "action": r.get::<_, String>(1)?, "account": r.get::<_, Option<String>>(2)?,
            "detail": r.get::<_, Option<String>>(3)?, "username": r.get::<_, Option<String>>(4)? })))
            .map(|x| x.flatten().collect()).unwrap_or_default()
    }

    /// One screen of numbers for the admin dashboard.
    pub fn overview(&self) -> Value {
        let list = self.list();
        let count = |s: &str| list.iter().filter(|a| a["status"] == s).count();
        let disk: u64 = list.iter().filter_map(|a| a["disk_bytes"].as_u64()).sum();
        let phones: i64 = list.iter().filter_map(|a| a["phones"].as_i64()).sum();
        let blocked = { let now = util::unix_now(); self.guesses.lock().unwrap().values().filter(|g| g.2 > now).count() };
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_secs": util::unix_now() - self.started,
            "accounts": { "total": list.len(), "active": count("active"), "invited": count("invited"), "pending": count("pending"), "disabled": count("disabled"),
                "unlocked": list.iter().filter(|a| a["unlocked"] == true).count() },
            "phones": phones,
            "disk_bytes": disk,
            "blocked_addresses": blocked,
        })
    }

    /// Switch an account off: its key is forgotten, it cannot sign in or unlock, and its data stays. `enable` undoes it.
    pub fn set_enabled(&self, id: &str, on: bool) -> Result<Value, String> {
        let (from, to) = if on { ("disabled", "active") } else { ("active", "disabled") };
        let n = self.sdb.lock().unwrap().execute("UPDATE accounts SET status = ?1 WHERE id = ?2 AND status = ?3", params![to, id, from]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(if on { "only a switched-off account can be switched on".into() } else { "only an active account can be switched off".into() });
        }
        if !on {
            self.lock(id);
        }
        self.log_admin(if on { "enable" } else { "disable" }, id, "");
        Ok(json!({ "id": id, "status": to }))
    }

    /// The signed-in devices of one account (remembered phones and plain sessions), newest first. For the admin.
    pub fn devices(&self, account: &str) -> Vec<Value> {
        let c = self.sdb.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT id, label, created, last_seen, revoked, COALESCE(kind, 'android'), wrapped != '' FROM devices WHERE account_id = ?1 ORDER BY created DESC, rowid DESC") else { return vec![] };
        st.query_map([account], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "label": r.get::<_, Option<String>>(1)?, "created": r.get::<_, String>(2)?,
            "last_seen": r.get::<_, Option<String>>(3)?, "revoked": r.get::<_, i64>(4)? != 0, "kind": r.get::<_, String>(5)?, "remembered": r.get::<_, i64>(6)? != 0 })))
            .map(|x| x.flatten().collect()).unwrap_or_default()
    }

    /// The devices an account is signed in on, for the person who owns it (`GET /v1/devices`). Only this account's rows,
    /// never a revoked one. `current` is the device whose token is `current_token`. A plain session whose sign-in token
    /// has ended is left out; a remembered phone stays (it can still unlock the account).
    pub fn account_devices(&self, app: &App, account: &str, current_token: &str) -> Vec<Value> {
        let live: std::collections::HashSet<String> = {
            let db = app.db.lock();
            let Ok(mut st) = db.prepare("SELECT id FROM tokens WHERE revoked = 0 AND (expires IS NULL OR expires > ?1)") else { return vec![] };
            st.query_map([util::unix_now()], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect()).unwrap_or_default()
        };
        let c = self.sdb.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT id, COALESCE(label, ''), COALESCE(kind, 'android'), COALESCE(last_seen, created), token_id, wrapped != '' FROM devices WHERE account_id = ?1 AND revoked = 0 ORDER BY COALESCE(last_seen, created) DESC, rowid DESC") else { return vec![] };
        st.query_map([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, i64>(5)? != 0)))
            .map(|rows| rows.flatten().filter(|(.., tok, remembered)| *remembered || tok.as_ref().is_none_or(|t| live.contains(t)))
                .map(|(id, label, kind, seen, tok, _)| json!({ "id": id, "label": label, "kind": kind, "last_seen": seen, "current": !current_token.is_empty() && tok.as_deref() == Some(current_token) }))
                .collect()).unwrap_or_default()
    }

    /// Forget one remembered phone of an account.
    pub fn revoke_device(&self, account: &str, device: &str) -> Result<Value, String> {
        let n = self.sdb.lock().unwrap().execute("UPDATE devices SET revoked = 1 WHERE id = ?1 AND account_id = ?2 AND revoked = 0", params![device, account]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("no such remembered phone".into());
        }
        self.log_admin("revoke_device", account, device);
        Ok(json!({ "revoked": device }))
    }

    /// A person signs one of their own devices out (`DELETE /v1/devices/{id}`): its remembered key stops working and its
    /// sign-in token ends. Not the device making the call, and never another account's device.
    pub fn sign_out_device(&self, app: &App, account: &str, device: &str, current_token: &str) -> Result<Value, DeviceError> {
        let token: Option<Option<String>> = self.sdb.lock().unwrap()
            .query_row("SELECT token_id FROM devices WHERE id = ?1 AND account_id = ?2 AND revoked = 0", params![device, account], |r| r.get(0)).optional().ok().flatten();
        let Some(token) = token else {
            eprintln!("devices: sign-out of {device} refused for account {account}: no such device");
            return Err(DeviceError::NotFound);
        };
        if !current_token.is_empty() && token.as_deref() == Some(current_token) {
            eprintln!("devices: sign-out of {device} refused for account {account}: it is the calling device");
            return Err(DeviceError::Current);
        }
        self.revoke_device(account, device).map_err(|_| DeviceError::NotFound)?;
        let ended = token.as_deref().is_some_and(|t| crate::auth::revoke_token(&app.db, t));
        eprintln!("devices: account {account} signed out device {device} (token ended: {ended})");
        Ok(json!({ "revoked": device, "signed_out": ended }))
    }

    /// A request with this sign-in token reached the account: write its device's `last_seen`, at most once a minute
    /// per device. A token that is not valid writes nothing.
    pub(crate) fn note_seen(&self, app: &App, account: &str, secret: &str) {
        self.note_seen_at(app, account, secret, util::unix_now());
    }

    fn note_seen_at(&self, app: &App, account: &str, secret: &str, now: i64) {
        let key = format!("{account}:{}", util::sha256_hex(secret.as_bytes()));
        if self.presence.lock().unwrap().get(&key).is_some_and(|t| now - *t < PRESENCE_SECS) {
            return; // written lately
        }
        let Some(caller) = crate::auth::check_token(&app.db, secret) else { return };
        match self.sdb.lock().unwrap().execute("UPDATE devices SET last_seen = ?1 WHERE account_id = ?2 AND token_id = ?3 AND revoked = 0", params![util::iso(now), account, caller.token_id]) {
            Ok(_) => {}
            Err(e) => eprintln!("devices: could not write last_seen for account {account}: {e}"),
        }
        let mut seen = self.presence.lock().unwrap();
        if seen.len() > 5000 {
            seen.retain(|_, t| now - *t < PRESENCE_SECS); // forget the ones that are due anyway
        }
        seen.insert(key, now);
    }

    /// `active`, `invited`, `pending`, `disabled`, or none for an unknown id.
    pub(crate) fn status_of(&self, id: &str) -> Option<String> {
        self.sdb.lock().unwrap().query_row("SELECT status FROM accounts WHERE id = ?1", [id], |r| r.get(0)).ok()
    }

    pub fn list(&self) -> Vec<Value> {
        let unlocked: Vec<String> = self.apps.read().unwrap().keys().cloned().collect();
        let c = self.sdb.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT id, username, status, created, last_login, invite_expires FROM accounts ORDER BY created") else { return vec![] };
        let now = util::unix_now();
        st.query_map([], |r| {
            let id: String = r.get(0)?;
            let status: String = r.get(2)?;
            let expires: Option<i64> = r.get(5)?;
            let waiting = status == "invited" || status == "pending";
            Ok(json!({ "id": id, "username": r.get::<_, String>(1)?, "status": status, "created": r.get::<_, String>(3)?,
                "last_login": r.get::<_, Option<String>>(4)?, "unlocked": unlocked.contains(&id),
                "invite_expires": if waiting { expires } else { None }, "invite_expired": waiting && expires.is_none_or(|e| e <= now),
                "phones": c.query_row("SELECT COUNT(*) FROM devices WHERE account_id = ?1 AND revoked = 0 AND wrapped != ''", [&id], |x| x.get::<_, i64>(0)).unwrap_or(0),
                "last_seen": c.query_row("SELECT MAX(last_seen) FROM devices WHERE account_id = ?1", [&id], |x| x.get::<_, Option<String>>(0)).ok().flatten(),
                "disk_bytes": if id.chars().all(|c| c.is_ascii_hexdigit()) { dir_size(&self.cfg.data_dir.join("accounts").join(&id)) } else { 0 } }))
        }).map(|x| x.flatten().collect()).unwrap_or_default()
    }

/// Wrong tries are counted per name *and address* (security review #19): five misses lock that name from that
    /// address only, so a stranger cannot lock a person out. A name is locked from everywhere only after
    /// `NAME_WIDE` misses (guessing spread over many addresses).
    pub(crate) fn throttle(&self, username: &str) -> Result<(), String> {
        let now = util::unix_now();
        let f = self.fails.lock().unwrap();
        for (k, limit) in [(fail_key(username), 5), (short(username), NAME_WIDE)] {
            if let Some((n, until)) = f.get(&k)
                && *n >= limit
                && *until > now
            {
                eprintln!("security: sign-in for '{}' refused for {} more seconds", short(username).escape_debug(), until - now);
                return Err(format!("{THROTTLED}; wait {} seconds", until - now));
            }
        }
        Ok(())
    }

    /// A wrong sign-in, sign-up code, confirmation or recovery key. Counted against the name from this address, the name
    /// from everywhere, and this address on its own (`token_missed`), so guessing many different names does not help either.
    pub(crate) fn failed(&self, username: &str) {
        let now = util::unix_now();
        let mut f = self.fails.lock().unwrap();
        if f.len() > 5000 {
            f.retain(|_, v| v.1 > now - 3600); // forget names that have been quiet for an hour (wrong names never get removed otherwise)
        }
        for (k, limit) in [(fail_key(username), 5u32), (short(username), NAME_WIDE)] {
            let e = f.entry(k).or_insert((0, 0));
            e.0 += 1;
            e.1 = now + 60 * (e.0 as i64 - (limit as i64 - 1)).clamp(1, 30); // the limit-th miss: a minute, then longer
        }
        drop(f);
        let who = CALLER.with(|c| c.borrow().clone());
        eprintln!("security: wrong sign-in for '{}' from {who}", short(username).escape_debug());
        self.token_missed(&who);
    }

    /// A right answer clears this address's count for the name (the name-wide count runs down by itself).
    pub(crate) fn cleared(&self, username: &str) {
        self.fails.lock().unwrap().remove(&fail_key(username));
    }

    /// Step 1 of sign-up. Makes the keys and returns the recovery key, once. Nothing is active until `confirm`.
    /// No server password is needed, so every wrong answer is the same: an unknown name, a name that is already set up
    /// and a wrong or old code all say `NO`, and each counts as a wrong try.
    pub fn signup(&self, username: &str, passphrase: &str, code: &str) -> Result<Value, String> {
        const NO: &str = "wrong username or invite code, or the code has expired; ask the server's admin";
        let username = username.trim().to_lowercase();
        self.throttle(&username)?;
        let Some((id, status, ..)) = self.row(&username) else {
            self.failed(&username);
            return Err(NO.into());
        };
        if status == "active" || status == "disabled" || !self.invite_ok(&id, code) {
            self.failed(&username);
            return Err(NO.into());
        }
        if passphrase.chars().count() < 10 {
            return Err("use a passphrase of at least 10 characters; a few random words is best".into());
        }
        let (data_key, recovery) = (vault::random_key(), vault::random_key());
        let salt = util::random_hex(16);
        let pass_key = vault::kdf(passphrase, salt.as_bytes())?;
        let text = vault::recovery_text(&recovery);
        self.sdb.lock().unwrap().execute(
            "UPDATE accounts SET status = 'pending', salt = ?1, wrapped_pass = ?2, wrapped_recovery = ?3, tail_hash = ?4 WHERE id = ?5",
            params![salt, vault::wrap(&pass_key, &data_key, &id)?, vault::wrap(&recovery, &data_key, &id)?, util::sha256_hex(vault::recovery_tail(&text).as_bytes()), id],
        ).map_err(|e| e.to_string())?;
        eprintln!("accounts: sign-up started for account {id}");
        Ok(json!({ "recovery_key": text, "warning": "Copy this key and keep it safe. If you forget your passphrase and lose this key, your data is gone for good: nobody, not even the server's admin, can recover it." }))
    }

    /// Step 2: the person types the last 8 characters of the recovery key back. Then the account is real.
    pub fn confirm(&self, username: &str, passphrase: &str, tail: &str, label: &str, enroll: bool) -> Result<Value, String> {
        self.confirm_kind(username, passphrase, tail, label, enroll, "browser")
    }

    /// `confirm` that also says what kind of device is signing in (`DEVICE_KINDS`).
    pub fn confirm_kind(&self, username: &str, passphrase: &str, tail: &str, label: &str, enroll: bool, kind: &str) -> Result<Value, String> {
        self.confirm_with(username, passphrase, tail, &SignIn { label, enroll, kind, uid: None })
    }

    /// `confirm` with everything the device says about itself, including its lasting id.
    pub fn confirm_with(&self, username: &str, passphrase: &str, tail: &str, dev: &SignIn) -> Result<Value, String> {
        let username = username.trim().to_lowercase();
        self.throttle(&username)?;
        let Some((id, status, salt, wp, _, th)) = self.row(&username) else {
            self.failed(&username);
            let _ = vault::kdf(passphrase, b"0123456789abcdef"); // takes as long whether or not the name exists
            return Err(WRONG_LOGIN.into());
        };
        // The passphrase first: only a person who knows it learns what state the account is in.
        let key = self.open_with_passphrase(&id, passphrase, salt.as_deref(), wp.as_deref()).inspect_err(|_| self.failed(&username))?;
        if status != "pending" {
            return Err("this account is not waiting for confirmation".into());
        }
        if th.as_deref() != Some(util::sha256_hex(vault::recovery_tail(tail).as_bytes()).as_str()) {
            self.failed(&username);
            return Err("those are not the last 8 characters of the recovery key; check you copied it".into());
        }
        self.sdb.lock().unwrap().execute("UPDATE accounts SET status = 'active', invite_hash = NULL, invite_expires = NULL WHERE id = ?1", [&id]).map_err(|e| e.to_string())?;
        self.log_admin("signup", &id, &username);
        self.finish_login(&id, &username, &key, dev)
    }

    fn open_with_passphrase(&self, id: &str, passphrase: &str, salt: Option<&str>, wrapped: Option<&str>) -> Result<[u8; 32], String> {
        let (Some(salt), Some(wrapped)) = (salt, wrapped) else {
            let _ = vault::kdf(passphrase, b"0123456789abcdef"); // an account not set up yet costs the same time as one that is
            return Err(WRONG_LOGIN.into());
        };
        let pk = vault::kdf(passphrase, salt.as_bytes())?;
        vault::unwrap(&pk, wrapped, id).map_err(|_| WRONG_LOGIN.to_string())?.try_into().map_err(|_| WRONG_LOGIN.to_string())
    }

    pub fn login(&self, username: &str, passphrase: &str, label: &str, enroll: bool) -> Result<Value, String> {
        self.login_kind(username, passphrase, label, enroll, "browser")
    }

    /// Sign in. No server password is needed. An unknown name, a wrong passphrase and an account that is not set up all
    /// give the same answer; a switched-off or half-made account is named only to someone who knows its passphrase.
    pub fn login_kind(&self, username: &str, passphrase: &str, label: &str, enroll: bool, kind: &str) -> Result<Value, String> {
        self.login_with(username, passphrase, &SignIn { label, enroll, kind, uid: None })
    }

    /// `login` with everything the device says about itself, including its lasting id.
    pub fn login_with(&self, username: &str, passphrase: &str, dev: &SignIn) -> Result<Value, String> {
        let username = username.trim().to_lowercase();
        self.throttle(&username)?;
        let Some((id, status, salt, wp, ..)) = self.row(&username) else {
            self.failed(&username);
            let _ = vault::kdf(passphrase, b"0123456789abcdef"); // takes as long whether or not the name exists
            return Err(WRONG_LOGIN.into());
        };
        let key = self.open_with_passphrase(&id, passphrase, salt.as_deref(), wp.as_deref()).inspect_err(|_| self.failed(&username))?;
        if status != "active" {
            return Err(if status == "disabled" { "this account is switched off".into() } else { "this account is not set up yet; finish sign-up first".to_string() });
        }
        self.cleared(&username);
        self.finish_login(&id, &username, &key, dev)
    }

    fn finish_login(&self, id: &str, username: &str, key: &[u8; 32], dev: &SignIn) -> Result<Value, String> {
        let app = self.unlock(id, key)?;
        let label = dev.label;
        let (tid, secret) = crate::auth::create_token_ttl(&app.db, crate::auth::Scope::Owner, if label.is_empty() { "app" } else { label }, Some(crate::auth::SIGN_IN_TTL_SECS));
        let reg = self.register_device(id, key, dev, &tid)?;
        // The same device signing in again: the sign-in it held before is lost to it, so it ends here.
        if let Some(old) = reg.old_token.as_deref().filter(|t| *t != tid) {
            let ended = crate::auth::revoke_token(&app.db, old);
            eprintln!("devices: account {id}: device {} signed in again; its old sign-in ended: {ended}", reg.id);
        }
        if dev.uid.is_some() && !reg.same {
            self.retire_ghosts(&app, id, &reg.id, dev);
        }
        let _ = self.sdb.lock().unwrap().execute("UPDATE accounts SET last_login = ?1 WHERE id = ?2", params![util::now_iso(), id]);
        eprintln!("accounts: account {id} signed in on device {} ({}, remembered: {}, same device: {})", reg.id, dev.kind, dev.enroll, reg.same);
        Ok(json!({ "account": id, "username": username, "token": format!("{id}.{secret}"), "token_id": tid, "device": reg.key, "device_id": reg.id, "kind": dev.kind, "same_device": reg.same }))
    }

    // ---------------- signed-in devices and remembered phones ----------------
    // Every sign-in is written down as a device (id, label, kind, last seen) so the person can see where they are signed in.
    // A signed-in phone can also be remembered: the data key is wrapped once more, by a random device key that only the
    // phone keeps (never stored here). After a server restart the phone sends that key and the account unlocks by
    // itself, so nobody types a passphrase again. A copy of the server's disk is still useless without the phone's key.

    /// Write the device row for a sign-in. With `enroll`, also make its device key (returned once, never stored).
    /// A device that sends the lasting id of a row it signed in on before gets that row back (same id, new key and
    /// token), so one phone stays one device however often it signs in.
    fn register_device(&self, account: &str, key: &[u8; 32], dev: &SignIn, token_id: &str) -> Result<Registered, String> {
        let uid = dev.uid.map(|u| uid_hash(account, u));
        let c = self.sdb.lock().unwrap();
        let before: Option<(String, Option<String>)> = match &uid {
            Some(h) => c.query_row("SELECT id, token_id FROM devices WHERE account_id = ?1 AND uid = ?2 ORDER BY rowid DESC LIMIT 1", params![account, h], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional().map_err(|e| e.to_string())?,
            None => None,
        };
        let did = before.as_ref().map(|(id, _)| id.clone()).unwrap_or_else(|| util::random_hex(8));
        let dkey = dev.enroll.then(vault::random_key);
        let wrapped = match &dkey {
            Some(k) => vault::wrap(k, key, &format!("{did}:{account}"))?,
            None => String::new(), // a session only: no key, it cannot unlock anything after a restart
        };
        let label: String = util::clean_line(dev.label, 4).chars().take(60).collect();
        let now = util::now_iso();
        let old_token = match &before {
            Some((_, old)) => {
                // Its old key (if any) stops working: the phone keeps only the new one.
                c.execute("UPDATE devices SET label = ?1, wrapped = ?2, last_seen = ?3, kind = ?4, token_id = ?5, revoked = 0 WHERE id = ?6 AND account_id = ?7",
                    params![label, wrapped, now, dev.kind, token_id, did, account]).map_err(|e| e.to_string())?;
                let extra = c.execute("DELETE FROM devices WHERE account_id = ?1 AND uid = ?2 AND id != ?3", params![account, uid, did]).unwrap_or(0);
                if extra > 0 {
                    eprintln!("devices: account {account}: dropped {extra} other row(s) of device {did}");
                }
                old.clone()
            }
            None => {
                c.execute("INSERT INTO devices (id, account_id, label, wrapped, created, last_seen, kind, token_id, uid) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8)",
                    params![did, account, label, wrapped, now, dev.kind, token_id, uid]).map_err(|e| e.to_string())?;
                None
            }
        };
        // Sessions that were not remembered pile up with every sign-in: keep the newest few, none older than a sign-in lasts.
        let old = c.execute("DELETE FROM devices WHERE account_id = ?1 AND wrapped = '' AND (revoked = 1 OR COALESCE(last_seen, created) < ?2 OR id NOT IN (SELECT id FROM devices WHERE account_id = ?1 AND wrapped = '' ORDER BY COALESCE(last_seen, created) DESC, rowid DESC LIMIT ?3))",
            params![account, util::iso(util::unix_now() - crate::auth::SIGN_IN_TTL_SECS), SESSIONS_KEPT]).unwrap_or(0);
        if old > 0 {
            eprintln!("devices: account {account}: dropped {old} old session(s)");
        }
        Ok(Registered { same: before.is_some(), key: dkey.map(|k| json!({ "id": did, "key": vault::to_hex(&k) })), id: did, old_token })
    }

    /// The first sign-in that brings a lasting id: rows this same device left behind before there were ids (same kind and
    /// label, no id, and a sign-in that has ended, so nothing uses them) are signed out, so they stop showing up as other
    /// phones. A row whose sign-in still works is kept: it may be a second phone of the same model.
    fn retire_ghosts(&self, app: &App, account: &str, keep: &str, dev: &SignIn) {
        let label: String = util::clean_line(dev.label, 4).chars().take(60).collect();
        let rows: Vec<(String, Option<String>)> = {
            let c = self.sdb.lock().unwrap();
            let Ok(mut st) = c.prepare("SELECT id, token_id FROM devices WHERE account_id = ?1 AND id != ?2 AND uid IS NULL AND revoked = 0 AND COALESCE(kind, 'android') = ?3 AND COALESCE(label, '') = ?4") else { return };
            st.query_map(params![account, keep, dev.kind, label], |r| Ok((r.get(0)?, r.get(1)?))).map(|x| x.flatten().collect()).unwrap_or_default()
        };
        let now = util::unix_now();
        let live = |t: &str| -> bool {
            app.db.lock().query_row("SELECT 1 FROM tokens WHERE id = ?1 AND revoked = 0 AND (expires IS NULL OR expires > ?2)", params![t, now], |_| Ok(())).is_ok()
        };
        let dead: Vec<String> = rows.into_iter().filter(|(_, t)| t.as_deref().is_none_or(|t| !live(t))).map(|(id, _)| id).collect();
        if dead.is_empty() {
            return;
        }
        let c = self.sdb.lock().unwrap();
        for id in &dead {
            let _ = c.execute("UPDATE devices SET revoked = 1 WHERE id = ?1 AND account_id = ?2", params![id, account]);
        }
        eprintln!("devices: account {account}: signed out {} row(s) the same device left before it had an id", dead.len());
    }

    fn device_key(&self, device_id: &str, key_hex: &str) -> Result<(String, [u8; 32]), String> {
        const NO: &str = "this phone is not remembered; sign in again";
        let (account, wrapped): (String, String) = self.sdb.lock().unwrap().query_row("SELECT account_id, wrapped FROM devices WHERE id = ?1 AND revoked = 0 AND wrapped != ''", [device_id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|_| NO.to_string())?;
        let dkey: [u8; 32] = vault::from_hex(key_hex).and_then(|v| v.try_into().ok()).ok_or(NO)?;
        let raw = vault::unwrap(&dkey, &wrapped, &format!("{device_id}:{account}")).map_err(|_| NO.to_string())?;
        Ok((account, raw.try_into().map_err(|_| NO.to_string())?))
    }

    /// A remembered phone unlocks its account after a restart. No passphrase, no server password.
    pub fn unlock_device(&self, device_id: &str, key_hex: &str) -> Result<Value, String> {
        let (account, key) = self.device_key(device_id, key_hex)?;
        if !self.is_active(&account) {
            return Err("this account is switched off".into());
        }
        self.unlock(&account, &key)?;
        let _ = self.sdb.lock().unwrap().execute("UPDATE devices SET last_seen = ?1 WHERE id = ?2", params![util::now_iso(), device_id]);
        Ok(json!({ "ok": true, "account": account }))
    }

    /// Sign out for good on this phone: the remembered key stops working.
    pub fn forget_device(&self, device_id: &str, key_hex: &str) -> Result<Value, String> {
        self.device_key(device_id, key_hex)?;
        self.sdb.lock().unwrap().execute("UPDATE devices SET revoked = 1 WHERE id = ?1", [device_id]).map_err(|e| e.to_string())?;
        Ok(json!({ "ok": true }))
    }

    /// Admin or recovery: no remembered phone of this account can unlock it any more.
    pub fn revoke_devices(&self, account: &str) -> usize {
        self.sdb.lock().unwrap().execute("UPDATE devices SET revoked = 1 WHERE account_id = ?1 AND revoked = 0", [account]).unwrap_or(0)
    }

    /// Lost passphrase: the recovery key opens the data key, and a new passphrase wraps it again. No server password is
    /// needed, so an unknown name, a name that is not set up and a wrong key all give the same answer and count as wrong tries.
    pub fn recover(&self, username: &str, recovery_key: &str, new_passphrase: &str) -> Result<Value, String> {
        const NO: &str = "wrong username or recovery key";
        let username = username.trim().to_lowercase();
        self.throttle(&username)?;
        // What does not depend on the name is checked first, so it says nothing about which names exist.
        if new_passphrase.chars().count() < 10 {
            return Err("use a passphrase of at least 10 characters".into());
        }
        let rk = vault::recovery_parse(recovery_key).ok_or("that is not a recovery key")?;
        let Some((id, _, _, _, wr, _)) = self.row(&username).filter(|r| r.1 == "active") else {
            self.failed(&username);
            return Err(NO.into());
        };
        let data = vault::unwrap(&rk, wr.as_deref().unwrap_or(""), &id).map_err(|_| {
            self.failed(&username);
            NO.to_string()
        })?;
        let key: [u8; 32] = data.try_into().map_err(|_| "damaged key".to_string())?;
        self.rewrap(&id, &key, new_passphrase)?;
        self.end_sign_ins(&id);
        self.log_admin("recover", &id, &username);
        self.revoke_devices(&id); // a lost passphrase may mean a lost phone: remembered phones must sign in again
        self.cleared(&username);
        Ok(json!({ "ok": true }))
    }

    pub fn change_passphrase(&self, username: &str, old: &str, new: &str) -> Result<Value, String> {
        let username = username.trim().to_lowercase();
        self.throttle(&username)?;
        if new.chars().count() < 10 {
            return Err("use a new passphrase of at least 10 characters".into());
        }
        let Some((id, status, salt, wp, ..)) = self.row(&username) else {
            self.failed(&username);
            let _ = vault::kdf(old, b"0123456789abcdef"); // takes as long whether or not the name exists
            return Err(WRONG_LOGIN.into());
        };
        let key = self.open_with_passphrase(&id, old, salt.as_deref(), wp.as_deref()).inspect_err(|_| self.failed(&username))?;
        if status != "active" {
            return Err("this account is not set up".into());
        }
        self.rewrap(&id, &key, new)?;
        let ended = self.end_sign_ins(&id);
        Ok(json!({ "ok": true, "signed_out": ended }))
    }

    /// A new passphrase ends every sign-in token of the account (security review #12): a thief who had one is out.
    /// The account must be unlocked to reach its tokens; when locked, nothing is running and the old tokens only
    /// work again after an unlock, so they are ended on that unlock instead (`pending_sign_out`).
    fn end_sign_ins(&self, id: &str) -> usize {
        match self.app_of(id) {
            Some(app) => {
                let n = crate::auth::revoke_sign_in_tokens(&app.db);
                eprintln!("security: passphrase changed for account {id}: ended {n} sign-in token(s)");
                n
            }
            None => {
                let _ = self.sdb.lock().unwrap().execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')", [format!("pending_sign_out:{id}")]);
                0
            }
        }
    }

    fn rewrap(&self, id: &str, key: &[u8; 32], passphrase: &str) -> Result<(), String> {
        let salt = util::random_hex(16);
        let pk = vault::kdf(passphrase, salt.as_bytes())?;
        self.sdb.lock().unwrap().execute("UPDATE accounts SET salt = ?1, wrapped_pass = ?2 WHERE id = ?3", params![salt, vault::wrap(&pk, key, id)?, id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn unlock(&self, id: &str, key: &[u8; 32]) -> Result<Arc<App>, String> {
        if let Some(a) = self.apps.read().unwrap().get(id) {
            return Ok(a.clone());
        }
        let model = (self.models)(&self.cfg)?;
        let app = build_account(&self.cfg, id, key, model)?;
        let pending = format!("pending_sign_out:{id}");
        if self.sdb.lock().unwrap().execute("DELETE FROM meta WHERE key = ?1", [&pending]).unwrap_or(0) > 0 {
            let n = crate::auth::revoke_sign_in_tokens(&app.db);
            eprintln!("security: account {id} unlocked after a passphrase change: ended {n} old sign-in token(s)");
        }
        app.spawn_housekeeping();
        self.routers.write().unwrap().insert(id.to_string(), crate::api::router(app.clone()));
        self.apps.write().unwrap().insert(id.to_string(), app.clone());
        Ok(app)
    }

    /// Forget the key and stop the account's background work. Its data stays encrypted on disk.
    /// A request reached this account (the phone's quarter-hourly check counts too).
    pub(crate) fn touch(&self, id: &str) {
        self.seen.lock().unwrap().insert(id.to_string(), util::unix_now());
    }

    /// Lock every unlocked account that nothing has reached for `max_idle` seconds (security review #1): its key
    /// leaves memory. A remembered phone unlocks it again on its next request (within 15 minutes of the phone being
    /// unlocked). Returns the ids locked.
    pub fn lock_idle(&self, max_idle: i64) -> Vec<String> {
        let now = util::unix_now();
        let open: Vec<String> = self.apps.read().unwrap().keys().cloned().collect();
        let idle: Vec<String> = {
            let mut seen = self.seen.lock().unwrap();
            open.into_iter().filter(|id| *seen.entry(id.clone()).or_insert(now) < now - max_idle).collect()
        };
        for id in &idle {
            self.lock(id);
            self.log_admin("idle_lock", id, "");
            eprintln!("security: account {id} locked after {} hours with no requests; its key left memory", max_idle / 3600);
        }
        idle
    }

    pub fn lock(&self, id: &str) -> bool {
        self.routers.write().unwrap().remove(id);
        match self.apps.write().unwrap().remove(id) {
            Some(a) => {
                a.shutdown.store(true, std::sync::atomic::Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.lock(id);
        let exists = self.sdb.lock().unwrap().query_row("SELECT 1 FROM accounts WHERE id = ?1", [id], |_| Ok(())).optional().ok().flatten().is_some();
        if exists {
            self.log_admin("delete", id, ""); // before the row goes, so the log keeps the name
        }
        let _ = self.sdb.lock().unwrap().execute("DELETE FROM devices WHERE account_id = ?1", [id]);
        let n = self.sdb.lock().unwrap().execute("DELETE FROM accounts WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("no such account".into());
        }
        if id.chars().all(|c| c.is_ascii_hexdigit()) {
            let _ = std::fs::remove_dir_all(self.cfg.data_dir.join("accounts").join(id));
        }
        Ok(())
    }

    /// Skill requests waiting for the admin, from every unlocked account (a locked account's wait until it signs in).
    pub fn skill_requests(&self) -> Vec<Value> {
        let open: Vec<(String, Arc<App>)> = self.apps.read().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let names: std::collections::HashMap<String, String> = self.list().iter().filter_map(|a| Some((a["id"].as_str()?.to_string(), a["username"].as_str()?.to_string()))).collect();
        let mut out = vec![];
        for (id, app) in open {
            for mut r in crate::skill_requests::pending(&app) {
                r["account"] = json!(id);
                r["username"] = json!(names.get(&id).cloned().unwrap_or_default());
                out.push(r);
            }
        }
        out.sort_by_key(|r| r["created"].as_i64().unwrap_or(0));
        out
    }

    /// The admin decides one request on one account. Approve fetches and installs into that account.
    pub fn skill_decide(&self, account: &str, id: &str, approve: bool, reason: &str) -> Result<Value, String> {
        let app = self.app_of(account).ok_or("That account is locked. It must sign in before its request can be decided.")?;
        let by = self.admin_name();
        let r = if approve {
            tokio::runtime::Handle::current().block_on(crate::skill_requests::approve(&app, id, &by))?
        } else {
            crate::skill_requests::reject(&app, id, reason, &by)?
        };
        self.log_admin(if approve { "skill_approve" } else { "skill_reject" }, account, r["name"].as_str().unwrap_or(""));
        Ok(r)
    }

    pub fn app_of(&self, id: &str) -> Option<Arc<App>> {
        self.apps.read().unwrap().get(id).cloned()
    }
}

/// Make one account's assistant: its own folder, plugin copies, encrypted database and settings.
pub fn build_account(base: &Config, id: &str, key: &[u8; 32], model: Arc<dyn model::Adapter>) -> Result<Arc<App>, String> {
    if !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("bad account id".into());
    }
    let dir = base.data_dir.join("accounts").join(id);
    for sub in ["files", "work", "plugins"] {
        std::fs::create_dir_all(dir.join(sub)).map_err(|e| format!("account folder: {e}"))?;
    }
    sync_plugins(&base.plugins_dir, &dir.join("plugins")).map_err(|e| format!("plugins: {e}"))?;
    let mut cfg = base.clone();
    cfg.server_dir = base.data_dir.clone();
    cfg.data_dir = dir.clone();
    cfg.files_root = dir.join("files");
    cfg.term_cwd = dir.join("work");
    cfg.plugins_dir = dir.join("plugins");
    let db = crate::db::Db::open_keyed(&dir.join("core.db"), &vault::to_hex(key)).map_err(|e| format!("account database: {e}"))?;
    let routed = matches!(cfg.model.kind.as_str(), "openai" | "kiro");
    let app = App::new(cfg, db, model);
    app.routed.store(routed, std::sync::atomic::Ordering::Relaxed);
    app.hub_account.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::scheduler::ensure_system_jobs(&app);
    crate::scheduler::ensure_reports(&app);
    crate::mind::ensure(&app);
    crate::scheduler::follow_zone(&app);
    Ok(app)
}

fn copy_dir(from: &FsPath, to: &FsPath) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (p, name) = (e.path(), e.file_name());
        if name == "state" {
            continue; // a plugin's state is never copied between accounts
        }
        if p.is_dir() { copy_dir(&p, &to.join(&name))? } else { std::fs::copy(&p, to.join(&name)).map(|_| ())? }
    }
    Ok(())
}

/// Give each account its own copy of the shipped plugins (a plugin keeps its `state/` beside its code, which
/// must never be shared). The shipped ones are copied again when the program is updated; plugins the account
/// built itself are left alone. `.shipped.json` lists which are shipped.
pub fn sync_plugins(src: &FsPath, dst: &FsPath) -> std::io::Result<()> {
    let marker = dst.join(".shipped.json");
    let mut shipped: Vec<String> = std::fs::read_to_string(&marker).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || !e.path().is_dir() {
            continue;
        }
        let target = dst.join(&name);
        if !target.exists() || shipped.contains(&name) {
            // Keep the account's own state folder through an update.
            let keep = target.join("state");
            let saved = keep.exists().then(|| dst.join(format!(".state-keep-{name}")));
            if let Some(s) = &saved {
                let _ = std::fs::rename(&keep, s);
            }
            let _ = std::fs::remove_dir_all(&target);
            copy_dir(&e.path(), &target)?;
            if let Some(s) = &saved {
                let _ = std::fs::rename(s, target.join("state"));
            }
            if !shipped.contains(&name) {
                shipped.push(name);
            }
        }
    }
    std::fs::write(marker, serde_json::to_string(&shipped).unwrap_or_default())
}

#[cfg(test)]
mod lockout_tests {
    use super::*;

    #[test]
    fn wrong_tries_lock_a_name_only_from_that_address() {
        let mut cfg = Config::from_env();
        cfg.data_dir = std::env::temp_dir().join(format!("lock{}", util::random_hex(4)));
        let hub = Hub::open(cfg, Box::new(|_| Err("no model".into()))).unwrap();
        let from = |who: &str| CALLER.with(|c| *c.borrow_mut() = who.to_string());
        assert!(hub.lock_idle(0).is_empty(), "nothing unlocked, nothing to lock");
        from("203.0.113.9");
        for _ in 0..5 {
            hub.failed("dana");
        }
        assert!(hub.throttle("dana").is_err(), "the guessing address is slowed down");
        from("198.51.100.7");
        assert!(hub.throttle("dana").is_ok(), "the real person, from another address, is not locked out");
        for _ in 0..NAME_WIDE {
            hub.failed("dana");
        }
        from("192.0.2.1");
        assert!(hub.throttle("dana").is_err(), "guessing spread over many addresses still locks the name");
        let _ = std::fs::remove_dir_all(&hub.cfg.data_dir);
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;

    fn hub(name: &str) -> Arc<Hub> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut cfg = Config::from_env();
        cfg.data_dir = std::env::temp_dir().join(format!("dev-{name}-{}", util::random_hex(4)));
        cfg.plugins_dir = root.join("plugins");
        cfg.prompts_dir = root.join("prompts");
        cfg.model.kind = "mock".into();
        cfg.sandbox = "off".into();
        Hub::open(cfg, Box::new(|_| Ok(Arc::new(model::Mock::new(&[]))))).unwrap()
    }

    #[test]
    fn the_kind_of_a_device_is_one_of_three_and_defaults_to_browser() {
        assert_eq!(device_kind(&json!({})).unwrap(), "browser");
        assert_eq!(device_kind(&json!({ "kind": null })).unwrap(), "browser");
        assert_eq!(device_kind(&json!({ "kind": "  " })).unwrap(), "browser");
        assert_eq!(device_kind(&json!({ "kind": "Android" })).unwrap(), "android");
        assert_eq!(device_kind(&json!({ "kind": "desktop" })).unwrap(), "desktop");
        for bad in [json!("tablet"), json!(3), json!(["android"]), json!(true)] {
            assert!(device_kind(&json!({ "kind": bad })).unwrap_err().contains("android, desktop, browser"), "{bad}");
        }
    }

    #[test]
    fn a_lock_out_message_carries_its_wait() {
        assert_eq!(throttled_wait("too many wrong tries; wait 42 seconds"), Some(42));
        assert_eq!(throttled_wait("wrong username or passphrase"), None);
    }

    #[test]
    fn a_device_uid_is_optional_and_checked() {
        assert_eq!(device_uid(&json!({})).unwrap(), None);
        assert_eq!(device_uid(&json!({ "device_uid": null })).unwrap(), None);
        assert_eq!(device_uid(&json!({ "device_uid": "  " })).unwrap(), None);
        assert_eq!(device_uid(&json!({ "device_uid": " 0123456789abcdef0123456789abcdef " })).unwrap().as_deref(), Some("0123456789abcdef0123456789abcdef"));
        for bad in [json!("short"), json!("x".repeat(65)), json!("has spaces in it ok"), json!("semi;colon-0123456789"), json!(42), json!(["a"])] {
            assert!(device_uid(&json!({ "device_uid": bad })).unwrap_err().contains("16 to 64"), "{bad}");
        }
    }

    /// A made account: (hub, account id, passphrase).
    fn account(name: &str) -> (Arc<Hub>, String, String) {
        let hub = hub(name);
        let inv = hub.invite(name).unwrap();
        let pass = format!("{name} has a long phrase");
        let key = hub.signup(name, &pass, inv["invite_code"].as_str().unwrap()).unwrap()["recovery_key"].as_str().unwrap().to_string();
        let tail: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        let v = hub.confirm_kind(name, &pass, &tail, "", false, "browser").unwrap();
        let id = v["account"].as_str().unwrap().to_string();
        (hub, id, pass)
    }

    fn phone<'a>(uid: Option<&'a str>) -> SignIn<'a> {
        SignIn { label: "Pixel 8 (app)", enroll: true, kind: "android", uid }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_same_phone_signing_in_again_keeps_its_device() {
        let (hub, id, pass) = account("rae");
        let uid = "0123456789abcdef0123456789abcdef";
        let first = hub.login_with("rae", &pass, &phone(Some(uid))).unwrap();
        assert_eq!(first["same_device"], false, "the first sign-in makes the device");
        let did = first["device_id"].as_str().unwrap().to_string();
        let first_key = first["device"]["key"].as_str().unwrap().to_string();
        let app = hub.app_of(&id).unwrap();
        let first_tok = first["token_id"].as_str().unwrap().to_string();

        // Signed out on the phone (the key is forgotten), then signed in again.
        hub.forget_device(&did, &first_key).unwrap();
        let again = hub.login_with("rae", &pass, &phone(Some(uid))).unwrap();
        assert_eq!(again["device_id"].as_str(), Some(did.as_str()), "same phone, same device");
        assert_eq!(again["same_device"], true);
        let new_key = again["device"]["key"].as_str().unwrap().to_string();
        assert_ne!(new_key, first_key, "a new remembered key each sign-in");
        assert!(hub.unlock_device(&did, &first_key).is_err(), "the old key no longer unlocks");
        assert!(hub.unlock_device(&did, &new_key).is_ok(), "the new one does");

        // Logged out without signing out (the token was lost), then signed in again: still one device, old sign-in ended.
        let third = hub.login_with("rae", &pass, &phone(Some(uid))).unwrap();
        assert_eq!(third["device_id"].as_str(), Some(did.as_str()));
        let ended: i64 = app.db.lock().query_row("SELECT revoked FROM tokens WHERE id = ?1", [again["token_id"].as_str().unwrap()], |r| r.get(0)).unwrap();
        assert_eq!(ended, 1, "the sign-in the phone held before ends");
        let rows = hub.devices(&id).into_iter().filter(|d| d["kind"] == "android").count();
        assert_eq!(rows, 1, "one phone is one device row");
        let listed = hub.account_devices(&app, &id, third["token_id"].as_str().unwrap());
        assert_eq!(listed.iter().filter(|d| d["kind"] == "android").count(), 1);
        assert!(listed.iter().any(|d| d["current"] == true && d["id"] == did.as_str()));
        let _ = first_tok;

        // Another phone, or an old app with no id, is another device.
        let other = hub.login_with("rae", &pass, &phone(Some("fedcba9876543210fedcba9876543210"))).unwrap();
        assert_ne!(other["device_id"].as_str(), Some(did.as_str()));
        let old_app = hub.login_with("rae", &pass, &phone(None)).unwrap();
        assert_ne!(old_app["device_id"].as_str(), Some(did.as_str()));
        assert_eq!(old_app["same_device"], false);
        let _ = std::fs::remove_dir_all(&hub.cfg.data_dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_phone_on_two_accounts_is_two_unlinked_devices() {
        let (hub, a, pass_a) = account("sol");
        let inv = hub.invite("tam").unwrap();
        let pass_b = "tam has a long phrase";
        let key = hub.signup("tam", pass_b, inv["invite_code"].as_str().unwrap()).unwrap()["recovery_key"].as_str().unwrap().to_string();
        let tail: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        let uid = "0123456789abcdef0123456789abcdef";
        let b = hub.confirm_with("tam", pass_b, &tail, &phone(Some(uid))).unwrap()["account"].as_str().unwrap().to_string();
        hub.login_with("sol", &pass_a, &phone(Some(uid))).unwrap();
        let hashes: Vec<String> = {
            let c = hub.sdb.lock().unwrap();
            let mut st = c.prepare("SELECT uid FROM devices WHERE uid IS NOT NULL AND account_id IN (?1, ?2)").unwrap();
            st.query_map(params![a, b], |r| r.get(0)).unwrap().flatten().collect()
        };
        assert_eq!(hashes.len(), 2);
        assert_ne!(hashes[0], hashes[1], "the stored id is tied to the account");
        assert!(hashes.iter().all(|h| !h.contains(uid)), "the phone's own id is never stored");
        let _ = std::fs::remove_dir_all(&hub.cfg.data_dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rows_the_phone_left_before_it_had_an_id_are_signed_out_once() {
        let (hub, id, pass) = account("uma");
        // Two sign-ins from the old app (no id): the first one's token ended, the second is still in use.
        let dead = hub.login_with("uma", &pass, &phone(None)).unwrap();
        let live = hub.login_with("uma", &pass, &phone(None)).unwrap();
        let app = hub.app_of(&id).unwrap();
        assert!(crate::auth::revoke_token(&app.db, dead["token_id"].as_str().unwrap()));
        // A browser row with the same token state is another kind: untouched.
        let browser = hub.login_with("uma", &pass, &SignIn { label: "Chrome on Mac", enroll: false, kind: "browser", uid: None }).unwrap();
        crate::auth::revoke_token(&app.db, browser["token_id"].as_str().unwrap());

        let new = hub.login_with("uma", &pass, &phone(Some("0123456789abcdef0123456789abcdef"))).unwrap();
        let state = |d: &Value| -> i64 { hub.sdb.lock().unwrap().query_row("SELECT revoked FROM devices WHERE id = ?1", [d["device_id"].as_str().unwrap()], |r| r.get(0)).unwrap() };
        assert_eq!(state(&dead), 1, "the phone's old row with an ended sign-in is signed out");
        assert_eq!(state(&live), 0, "a row whose sign-in still works may be a second phone: kept");
        assert_eq!(state(&browser), 0, "other kinds are never touched");
        assert_eq!(state(&new), 0);
        let _ = std::fs::remove_dir_all(&hub.cfg.data_dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn last_seen_is_written_at_most_once_a_minute_per_device() {
        let hub = hub("seen");
        let inv = hub.invite("pat").unwrap();
        let pass = "pat has a long phrase";
        let key = hub.signup("pat", pass, inv["invite_code"].as_str().unwrap()).unwrap()["recovery_key"].as_str().unwrap().to_string();
        let tail: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        let v = hub.confirm_kind("pat", pass, &tail, "Pixel", false, "android").unwrap();
        let (id, secret) = v["token"].as_str().unwrap().split_once('.').map(|(a, b)| (a.to_string(), b.to_string())).unwrap();
        let app = hub.app_of(&id).unwrap();
        let seen = || -> String { hub.sdb.lock().unwrap().query_row("SELECT last_seen FROM devices WHERE account_id = ?1", [&id], |r| r.get(0)).unwrap() };
        let old = |hub: &Hub| hub.sdb.lock().unwrap().execute("UPDATE devices SET last_seen = '2000-01-01T00:00:00Z'", []).unwrap();
        let now = util::unix_now();

        old(&hub);
        hub.note_seen_at(&app, &id, &secret, now);
        assert_eq!(seen(), util::iso(now), "the first request writes it");
        old(&hub);
        hub.note_seen_at(&app, &id, &secret, now + PRESENCE_SECS - 1);
        assert_eq!(seen(), "2000-01-01T00:00:00Z", "inside the minute nothing is written");
        hub.note_seen_at(&app, &id, &secret, now + PRESENCE_SECS);
        assert_eq!(seen(), util::iso(now + PRESENCE_SECS), "a minute later it is written again");
        // A token that is not valid writes nothing.
        old(&hub);
        hub.note_seen_at(&app, &id, "tok_wrong", now + 10 * PRESENCE_SECS);
        assert_eq!(seen(), "2000-01-01T00:00:00Z");
        let _ = std::fs::remove_dir_all(&hub.cfg.data_dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plain_sessions_do_not_pile_up() {
        let hub = hub("prune");
        let inv = hub.invite("quin").unwrap();
        let pass = "quin has a long phrase";
        let key = hub.signup("quin", pass, inv["invite_code"].as_str().unwrap()).unwrap()["recovery_key"].as_str().unwrap().to_string();
        let tail: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        let v = hub.confirm_kind("quin", pass, &tail, "", false, "browser").unwrap();
        let id = v["account"].as_str().unwrap().to_string();
        let remembered = hub.login_kind("quin", pass, "Pixel", true, "android").unwrap()["device_id"].as_str().unwrap().to_string();
        for n in 0..(SESSIONS_KEPT + 4) {
            let when = util::iso(util::unix_now() - 100 - n); // older sessions, made without the slow sign-in
            hub.sdb.lock().unwrap().execute("INSERT INTO devices (id, account_id, label, wrapped, created, last_seen, kind) VALUES (?1, ?2, '', '', ?3, ?3, 'browser')", params![format!("old{n}"), id, when]).unwrap();
        }
        hub.login_kind("quin", pass, "", false, "browser").unwrap();
        let rows: Vec<Value> = hub.devices(&id);
        let plain = rows.iter().filter(|d| d["remembered"] == false).count() as i64;
        assert_eq!(plain, SESSIONS_KEPT, "only the newest plain sessions are kept");
        assert!(rows.iter().any(|d| d["id"] == remembered.as_str()), "a remembered phone is never pruned");
        let _ = std::fs::remove_dir_all(&hub.cfg.data_dir);
    }
}
