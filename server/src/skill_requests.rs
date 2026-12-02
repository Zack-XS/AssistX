//! Skill requests: a normal account asks, the admin decides (docs/skills/marketplace.md).
//!
//! An account on a multi-account server can never install a skill itself (`skills::gate`). It sends
//! `{url, sha256}` (the catalog's hash of one `SKILL.md`). The admin approves in the admin dashboard
//! (`/admin`) or, on a single-user server, with the owner token. Approve fetches the URL through
//! the guarded fetch, checks the pinned hash, quarantines, and installs; any failure marks the
//! request `failed` with a reason. Requests are rows in the account's own database.

use crate::auth::{Caller, Scope};
use crate::skills::{self, err};
use crate::{App, skill_fetch, util};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS skill_requests (
  id TEXT PRIMARY KEY, url TEXT NOT NULL, sha256 TEXT NOT NULL, name TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '',
  requester TEXT NOT NULL, status TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', decided_by TEXT NOT NULL DEFAULT '',
  created INTEGER NOT NULL, decided INTEGER, skill_id TEXT NOT NULL DEFAULT ''
);
"#;

/// A request left 'working' by a crash or restart can never finish: mark it failed so it stops using the request cap.
pub fn settle_stuck(c: &rusqlite::Connection) {
    let _ = c.execute(
        "UPDATE skill_requests SET status = 'failed', reason = 'interrupted by a restart', decided = ?1 WHERE status = 'working'",
        [util::unix_now()],
    );
}

/// Longest an approve may run (download + install) before the request is marked failed.
const APPROVE_SECS: u64 = 120;

const MAX_PENDING: i64 = 20;
const COLS: &str = "id, url, sha256, name, note, requester, status, reason, decided_by, created, decided, skill_id";

fn valid_id(id: &str) -> bool {
    id.strip_prefix("rq_").is_some_and(|h| h.len() == 20 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({ "id": r.get::<_, String>(0)?, "url": r.get::<_, String>(1)?, "sha256": r.get::<_, String>(2)?, "name": r.get::<_, String>(3)?,
        "note": r.get::<_, String>(4)?, "requester": r.get::<_, String>(5)?, "status": r.get::<_, String>(6)?, "reason": r.get::<_, String>(7)?,
        "decided_by": r.get::<_, String>(8)?, "created": r.get::<_, i64>(9)?, "decided": r.get::<_, Option<i64>>(10)?, "skill_id": r.get::<_, String>(11)? }))
}

fn list_where(app: &App, cond: &str, arg: &str) -> Vec<Value> {
    let c = app.db.lock();
    let sql = format!("SELECT {COLS} FROM skill_requests WHERE {cond} ORDER BY created DESC LIMIT 200");
    let Ok(mut st) = c.prepare(&sql) else { return vec![] };
    let rows = if arg.is_empty() { st.query_map([], row) } else { st.query_map([arg], row) };
    rows.map(|x| x.flatten().collect()).unwrap_or_default()
}

/// Requests waiting for a decision (the admin dashboard reads this per account).
pub fn pending(app: &App) -> Vec<Value> {
    list_where(app, "status IN ('pending','working')", "")
}

/// Add a request. One open request per url.
pub fn create(app: &App, by: &str, url: &str, sha256: &str, name: &str, note: &str) -> Result<Value, String> {
    skill_fetch::check_url(url)?;
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("sha256 must be 64 hex characters".into());
    }
    let sha = sha256.to_ascii_lowercase();
    let (name, note) = (util::clean_line(name, 8), util::clean_line(note, 40));
    let c = app.db.lock();
    let open: i64 = c.query_row("SELECT COUNT(*) FROM skill_requests WHERE status IN ('pending','working')", [], |r| r.get(0)).unwrap_or(0);
    if open >= MAX_PENDING {
        return Err("too many requests are waiting; wait for the admin".into());
    }
    let same: i64 = c.query_row("SELECT COUNT(*) FROM skill_requests WHERE url = ?1 AND status IN ('pending','working')", [url], |r| r.get(0)).unwrap_or(0);
    if same > 0 {
        return Err("this skill is already requested and waiting for the admin".into());
    }
    let id = format!("rq_{}", util::random_hex(10));
    c.execute(
        "INSERT INTO skill_requests (id, url, sha256, name, note, requester, status, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
        params![id, url, sha, name, note, by, util::unix_now()],
    )
    .map_err(|e| e.to_string())?;
    drop(c);
    audit(app, &id, "request", &name);
    one(app, &id).ok_or_else(|| "request failed".into())
}

fn audit(app: &App, id: &str, kind: &str, detail: &str) {
    crate::audit::event(app, &format!("skill_request.{kind}"), json!({ "id": id, "detail": detail }));
}

fn one(app: &App, id: &str) -> Option<Value> {
    app.db.lock().query_row(&format!("SELECT {COLS} FROM skill_requests WHERE id = ?1"), [id], row).optional().ok().flatten()
}

fn finish(app: &App, id: &str, status: &str, reason: &str, by: &str, skill_id: &str) {
    let _ = app.db.lock().execute(
        "UPDATE skill_requests SET status = ?2, reason = ?3, decided_by = ?4, decided = ?5, skill_id = ?6 WHERE id = ?1",
        params![id, status, util::clean_line(reason, 40), by, util::unix_now(), skill_id],
    );
    audit(app, id, status, reason);
}

/// Admin approves: fetch (pinned), quarantine, check the pin, install and enable. Any failure marks the request failed.
pub async fn approve(app: &Arc<App>, id: &str, by: &str) -> Result<Value, String> {
    if !valid_id(id) {
        return Err("No such request.".into());
    }
    // Take the request: only one approve runs, and only a pending one.
    let took = app.db.lock().execute("UPDATE skill_requests SET status = 'working' WHERE id = ?1 AND status = 'pending'", [id]).unwrap_or(0);
    if took == 0 {
        return Err(if one(app, id).is_some() { "this request was already decided".into() } else { "No such request.".to_string() });
    }
    // Whatever happens next (error, timeout), the request must leave 'working'.
    let run = tokio::time::timeout(std::time::Duration::from_secs(APPROVE_SECS), run_approve(app, id, by));
    let out = match run.await {
        Ok(r) => r,
        Err(_) => return fail(app, id, by, "timed out"),
    };
    if let Err(e) = &out
        && one(app, id).is_some_and(|r| r["status"] == "working")
    {
        return fail(app, id, by, e);
    }
    out
}

async fn run_approve(app: &Arc<App>, id: &str, by: &str) -> Result<Value, String> {
    let r = one(app, id).ok_or("No such request.")?;
    let (url, sha) = (r["url"].as_str().unwrap_or("").to_string(), r["sha256"].as_str().unwrap_or("").to_string());
    let fake = app.skill_fake.lock().unwrap().get(&url).cloned();
    let fetched = match fake {
        Some(b) => skill_fetch::check_pin(&b, Some(&sha)).map(|_| b),
        None => skill_fetch::fetch(app, &url, Some(&sha)).await,
    };
    let bytes = match fetched {
        Ok(b) => b,
        Err(e) => return fail(app, id, by, &format!("download failed: {e}")),
    };
    let a = app.clone();
    let u = url.clone();
    let imported = tokio::task::spawn_blocking(move || skills::import_files(&a, vec![("SKILL.md".into(), bytes)], &u)).await.map_err(|e| e.to_string())?;
    let preview = match imported {
        Ok(p) => p,
        Err(e) => return fail(app, id, by, &format!("not a usable skill: {e}")),
    };
    let sid = preview["id"].as_str().unwrap_or("").to_string();
    let got = preview["bundle_sha256"].as_str().unwrap_or("").to_string();
    if !got.eq_ignore_ascii_case(&sha) {
        let _ = skills::reject(app, &sid);
        return fail(app, id, by, "the hash of the download is not the requested hash");
    }
    match skills::approve(app, &sid, &sha, by) {
        Ok(_) => {
            finish(app, id, "approved", "", by, &sid);
            one(app, id).ok_or_else(|| "gone".into())
        }
        Err(e) => {
            let _ = skills::reject(app, &sid);
            fail(app, id, by, &e)
        }
    }
}

fn fail(app: &App, id: &str, by: &str, reason: &str) -> Result<Value, String> {
    finish(app, id, "failed", reason, by, "");
    one(app, id).ok_or_else(|| "gone".into())
}

pub fn reject(app: &App, id: &str, reason: &str, by: &str) -> Result<Value, String> {
    if !valid_id(id) {
        return Err("No such request.".into());
    }
    if reason.trim().is_empty() {
        return Err("give a reason".into());
    }
    let n = app.db.lock().execute("UPDATE skill_requests SET status = 'rejected' WHERE id = ?1 AND status = 'pending'", [id]).unwrap_or(0);
    if n == 0 {
        return Err(if one(app, id).is_some() { "this request was already decided".into() } else { "No such request.".to_string() });
    }
    finish(app, id, "rejected", reason, by, "");
    one(app, id).ok_or_else(|| "gone".into())
}

// ---------------- routes ----------------

type St = State<Arc<App>>;

fn is_admin(app: &App, c: &Caller) -> bool {
    c.scope == Scope::Owner && !app.hub_account.load(Ordering::Relaxed)
}

fn asker(c: &Caller) -> bool {
    matches!(c.scope, Scope::Owner | Scope::Client)
}

async fn r_create(State(app): St, Extension(c): Extension<Caller>, Json(b): Json<Value>) -> Response {
    if !asker(&c) {
        return err(StatusCode::FORBIDDEN, "This token cannot ask for skills.");
    }
    if is_admin(&app, &c) {
        return err(StatusCode::BAD_REQUEST, "You are the admin: import the skill directly.");
    }
    if !app.rate_ok("skill:request", 10) {
        return err(StatusCode::TOO_MANY_REQUESTS, "rate_limited: wait a minute");
    }
    let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
    match create(&app, &c.token_id, &s("url"), &s("sha256"), &s("name"), &s("note")) {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

/// The admin sees every request, an account sees its own.
async fn r_list(State(app): St, Extension(c): Extension<Caller>) -> Response {
    if !asker(&c) {
        return err(StatusCode::FORBIDDEN, "This token cannot see skill requests.");
    }
    let admin = is_admin(&app, &c);
    let own = app.hub_account.load(Ordering::Relaxed);
    let list = if admin || own { list_where(&app, "1=1", "") } else { list_where(&app, "requester = ?1", &c.token_id) };
    Json(json!({ "requests": list, "admin": admin })).into_response()
}

async fn r_approve(State(app): St, Extension(c): Extension<Caller>, Path(id): Path<String>) -> Response {
    if !is_admin(&app, &c) {
        return err(StatusCode::FORBIDDEN, "Only the admin can approve a skill.");
    }
    skills::done(approve(&app, &id, &c.token_id).await)
}

async fn r_reject(State(app): St, Extension(c): Extension<Caller>, Path(id): Path<String>, Json(b): Json<Value>) -> Response {
    if !is_admin(&app, &c) {
        return err(StatusCode::FORBIDDEN, "Only the admin can reject a skill request.");
    }
    skills::done(reject(&app, &id, b["reason"].as_str().unwrap_or(""), &c.token_id))
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/v1/skills/requests", get(r_list).post(r_create))
        .route("/v1/skills/requests/{id}/approve", post(r_approve))
        .route("/v1/skills/requests/{id}/reject", post(r_reject))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_working_request_is_settled_on_open() {
        let db = crate::db::Db::open_memory().unwrap();
        let c = db.lock();
        c.execute("INSERT INTO skill_requests (id, url, sha256, requester, status, created) VALUES ('rq_a', 'u', 's', 'r', 'working', 1), ('rq_b', 'u2', 's', 'r', 'pending', 1)", []).unwrap();
        super::settle_stuck(&c);
        let st = |id: &str| c.query_row("SELECT status FROM skill_requests WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(st("rq_a"), "failed");
        assert_eq!(st("rq_b"), "pending");
    }
}
