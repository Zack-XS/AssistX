//! Tokens, scopes and request checks (docs/01 Auth, docs/06 T6/T7).

use crate::db::Db;
use crate::util;
use rusqlite::params;
use serde::Serialize;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Client,
    Owner,
    Trigger,
    /// A phone or watch that may only upload captured text and read capture status.
    Device,
    /// A computer running the node program: it may only fetch work and send results.
    Node,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Scope> {
        match s {
            "client" => Some(Scope::Client),
            "owner" => Some(Scope::Owner),
            "trigger" => Some(Scope::Trigger),
            "device" => Some(Scope::Device),
            "node" => Some(Scope::Node),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Client => "client",
            Scope::Owner => "owner",
            Scope::Trigger => "trigger",
            Scope::Device => "device",
            Scope::Node => "node",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Caller {
    pub token_id: String,
    pub scope: Scope,
    /// For trigger tokens: the one source this token may post to.
    pub label: String,
}

/// Older databases get the "last seen" columns (an existing column is not an error).
pub fn upgrade_tokens(c: &rusqlite::Connection) {
    // `expires` (unix seconds, NULL = never) and `ttl` (seconds a sign-in token stays good after its last use).
    for col in ["last_seen TEXT", "user_agent TEXT NOT NULL DEFAULT ''", "uses INTEGER NOT NULL DEFAULT 0", "expires INTEGER", "ttl INTEGER"] {
        let (name, def) = col.split_once(' ').unwrap_or((col, ""));
        let _ = crate::db::add_column(c, "tokens", name, def);
    }
}

/// Note that a token was just used: when, by what, how many requests. At most one write
/// every 20 seconds per token, so busy polling stays cheap.
/// A sign-in token that has a `ttl` slides: each use pushes its end out to `ttl` seconds from now.
pub fn touch_token(db: &Db, id: &str, user_agent: &str) {
    let now = util::now_iso();
    let cutoff = util::iso(util::unix_now() - 20);
    let ua: String = user_agent.chars().take(160).collect();
    let _ = db.lock().execute(
        "UPDATE tokens SET last_seen = ?1, user_agent = ?2, uses = uses + 1, expires = CASE WHEN ttl IS NULL THEN expires ELSE ?5 + ttl END WHERE id = ?3 AND (last_seen IS NULL OR last_seen < ?4)",
        params![now, ua, id, cutoff, util::unix_now()],
    );
}

/// How long a token made by signing in stays good without being used (security review #12).
pub const SIGN_IN_TTL_SECS: i64 = 30 * 24 * 3600;

/// Only the hash is stored. Plain text is shown once. The token never ends by itself (CLI and owner-made tokens).
pub fn create_token(db: &Db, scope: Scope, label: &str) -> (String, String) {
    create_token_ttl(db, scope, label, None)
}

/// The same, with a sliding lifetime: unused for `ttl` seconds, the token stops working.
pub fn create_token_ttl(db: &Db, scope: Scope, label: &str, ttl: Option<i64>) -> (String, String) {
    let plain = format!("tok_{}", util::random_hex(32));
    let id = util::new_id("tkn");
    db.lock()
        .execute(
            "INSERT INTO tokens (id, hash, scope, label, created, ttl, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, util::sha256_hex(plain.as_bytes()), scope.as_str(), label, util::now_iso(), ttl, ttl.map(|t| util::unix_now() + t)],
        )
        .expect("insert token");
    (id, plain)
}

/// End every sign-in token (those with a lifetime) at once, for example after a passphrase change. Returns how many.
pub fn revoke_sign_in_tokens(db: &Db) -> usize {
    db.lock().execute("UPDATE tokens SET revoked = 1 WHERE ttl IS NOT NULL AND revoked = 0", []).unwrap_or(0)
}

/// Byte compare that looks at every byte whatever the first difference is.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut d = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        d |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    std::hint::black_box(d) == 0
}

pub fn check_token(db: &Db, plain: &str) -> Option<Caller> {
    // Every live token's hash is compared in constant time, with no early exit.
    // shortcut: scans all live tokens per request; fine for a handful, move to an indexed lookup if tokens reach thousands.
    let hash = util::sha256_hex(plain.as_bytes());
    let rows: Vec<(String, String, String, String)> = {
        let c = db.lock();
        let mut st = c.prepare("SELECT id, scope, label, hash FROM tokens WHERE revoked = 0 AND (expires IS NULL OR expires > ?1)").ok()?;
        st.query_map(params![util::unix_now()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).ok()?.filter_map(Result::ok).collect()
    };
    let mut found = None;
    for (id, s, label, h) in rows {
        if ct_eq(h.as_bytes(), hash.as_bytes()) {
            found = Some((id, s, label));
        }
    }
    found.and_then(|(id, s, label)| Scope::parse(&s).map(|scope| Caller { token_id: id, scope, label }))
}

/// First run: make an owner token and write it to a 0600 file.
/// Later runs: the file is left alone; the DB holds only the hash.
pub fn ensure_owner_token(db: &Db, path: &Path) -> std::io::Result<Option<String>> {
    let has_owner: bool = db
        .lock()
        .query_row("SELECT EXISTS(SELECT 1 FROM tokens WHERE scope = 'owner' AND revoked = 0)", [], |r| r.get(0))
        .unwrap_or(false);
    if has_owner {
        return Ok(None);
    }
    let (_, plain) = create_token(db, Scope::Owner, "first-run owner");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(plain.as_bytes())?;
    Ok(Some(plain))
}

#[derive(Serialize)]
pub struct TokenInfo {
    pub id: String,
    pub scope: String,
    pub label: String,
    pub created: String,
    pub revoked: bool,
    pub last_seen: Option<String>,
    pub user_agent: String,
    pub uses: i64,
}

pub fn list_tokens(db: &Db) -> Vec<TokenInfo> {
    let c = db.lock();
    let mut st = c.prepare("SELECT id, scope, label, created, revoked, last_seen, user_agent, uses FROM tokens ORDER BY created").expect("prepare");
    st.query_map([], |r| {
        Ok(TokenInfo { id: r.get(0)?, scope: r.get(1)?, label: r.get(2)?, created: r.get(3)?, revoked: r.get::<_, i64>(4)? != 0, last_seen: r.get(5)?, user_agent: r.get(6)?, uses: r.get(7)? })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

pub fn revoke_token(db: &Db, id: &str) -> bool {
    db.lock().execute("UPDATE tokens SET revoked = 1 WHERE id = ?1", [id]).map(|n| n > 0).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_compare_is_used() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"abcd"));
        assert!(!ct_eq(b"", b"a"));
        let db = Db::open_memory().unwrap();
        let (_, t) = create_token(&db, Scope::Owner, "x");
        assert!(check_token(&db, &t).is_some());
        assert!(check_token(&db, &format!("{t}0")).is_none());
        assert!(check_token(&db, "").is_none());
    }

    #[test]
    fn wrong_tokens_are_limited_and_success_resets() {
        let mut c = crate::config::Config::from_env();
        c.model.kind = "mock".into();
        c.limits.auth_fails_per_minute = 3;
        let app = crate::App::new(c, Db::open_memory().unwrap(), std::sync::Arc::new(crate::model::Mock::new(&[])));
        for _ in 0..2 {
            app.auth_failed("a");
        }
        assert!(!app.auth_blocked("a"), "under the cap");
        app.auth_ok("a");
        for _ in 0..3 {
            app.auth_failed("a");
        }
        assert!(app.auth_blocked("a"), "blocked after N failures");
        assert!(!app.auth_blocked("b"), "other sources are unaffected");
        app.auth_ok("a");
        assert!(!app.auth_blocked("a"), "success resets");
    }

    #[test]
    fn sign_in_tokens_end_and_slide() {
        let db = Db::open_memory().unwrap();
        let (_, forever) = create_token(&db, Scope::Owner, "cli");
        let (id, signed_in) = create_token_ttl(&db, Scope::Owner, "phone", Some(SIGN_IN_TTL_SECS));
        assert!(check_token(&db, &forever).is_some());
        assert!(check_token(&db, &signed_in).is_some());
        // Pretend the token went unused past its lifetime.
        db.lock().execute("UPDATE tokens SET expires = ?1 WHERE id = ?2", params![util::unix_now() - 1, id]).unwrap();
        assert!(check_token(&db, &signed_in).is_none(), "an expired sign-in token is refused");
        // A use slides the end out again (touch is what the API calls on every request).
        db.lock().execute("UPDATE tokens SET expires = ?1, last_seen = NULL WHERE id = ?2", params![util::unix_now() + 5, id]).unwrap();
        touch_token(&db, &id, "test");
        let exp: i64 = db.lock().query_row("SELECT expires FROM tokens WHERE id = ?1", [&id], |r| r.get(0)).unwrap();
        assert!(exp > util::unix_now() + SIGN_IN_TTL_SECS - 60, "touch slides the lifetime");
        // A passphrase change ends sign-in tokens but keeps tokens made on purpose.
        assert_eq!(revoke_sign_in_tokens(&db), 1);
        assert!(check_token(&db, &signed_in).is_none());
        assert!(check_token(&db, &forever).is_some());
    }
}
