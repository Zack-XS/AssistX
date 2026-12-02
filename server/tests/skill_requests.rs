//! Skill requests: a normal account asks, the admin approves (src/skill_requests.rs). Real router, fake download.

#![allow(dead_code)]
use agent_core::auth::{self, Scope};
use agent_core::config::Config;
use agent_core::model::Mock;
use agent_core::{App, api, db::Db};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

struct T {
    app: Arc<App>,
    mock: Arc<Mock>,
    router: Router,
    owner: String,
    client: String,
    dir: PathBuf,
}

fn start(name: &str) -> T {
    let dir: PathBuf = std::env::temp_dir().join(format!("skreq-{name}-{}", agent_core::util::random_hex(4)));
    std::fs::create_dir_all(dir.join("files")).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut cfg = Config::from_env();
    cfg.port = 9999;
    cfg.bind = "127.0.0.1".into();
    cfg.allowed_hosts = vec![];
    cfg.allowed_origins = vec![];
    cfg.data_dir = dir.clone();
    cfg.server_dir = dir.clone();
    cfg.plugins_dir = root.join("plugins");
    cfg.prompts_dir = root.join("prompts");
    cfg.model.kind = "mock".into();
    cfg.sandbox = "off".into();
    cfg.timezone = "UTC".into();
    cfg.dream_every_mins = 0;
    cfg.files_root = dir.join("files");
    cfg.runner_exe = PathBuf::from(env!("CARGO_BIN_EXE_agent-core"));
    let mock = Arc::new(Mock::new(&[]));
    let app = App::new(cfg, Db::open_memory().unwrap(), mock.clone());
    let (_, owner) = auth::create_token(&app.db, Scope::Owner, "test");
    let (_, client) = auth::create_token(&app.db, Scope::Client, "app");
    T { router: api::router(app.clone()), app, mock, owner, client, dir }
}

fn skill(name: &str, desc: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {desc}\n---\n{body}\n")
}


const URL: &str = "https://raw.githubusercontent.com/Zack-XS/AssistX/production/market/skills/meal-planner/SKILL.md";

impl T {
    async fn as_(&self, token: Option<&str>, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut b = Request::builder().method(method).uri(path).header("host", "127.0.0.1:9999").header("content-type", "application/json");
        if let Some(t) = token {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let req = b.body(Body::from(body.map(|b| b.to_string()).unwrap_or_default())).unwrap();
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let code = resp.status().as_u16();
        let bytes = to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
    /// Serve `md` for URL instead of the network; returns its bundle hash.
    fn serve(&self, md: &str) -> String {
        self.app.skill_fake.lock().unwrap().insert(URL.into(), md.as_bytes().to_vec());
        agent_core::skill_pack::bundle_hash(&[("SKILL.md".to_string(), md.as_bytes().to_vec())])
    }
    async fn ask(&self, sha: &str) -> (u16, Value) {
        self.as_(Some(&self.client), "POST", "/v1/skills/requests", Some(json!({ "url": URL, "sha256": sha, "name": "meal-planner", "note": "please" }))).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_normal_account_asks_and_cannot_decide_or_install() {
    let t = start("ask");
    let sha = t.serve(&skill("meal-planner", "Plans meals.", "Use lists."));
    let (c, v) = t.ask(&sha).await;
    assert_eq!(c, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!(v["status"], "pending");
    // Only one open request per url.
    assert_eq!(t.ask(&sha).await.0, 400);
    // Bad url and bad hash.
    for body in [json!({ "url": "http://x.com/SKILL.md", "sha256": sha }), json!({ "url": URL, "sha256": "abc" })] {
        assert_eq!(t.as_(Some(&t.client), "POST", "/v1/skills/requests", Some(body)).await.0, 400);
    }
    // A normal account cannot approve, reject, or install, and nobody without a token gets in.
    for p in [format!("/v1/skills/requests/{id}/approve"), format!("/v1/skills/requests/{id}/reject"), "/v1/skills/import".to_string(), "/v1/skills/import-url".to_string()] {
        assert_eq!(t.as_(Some(&t.client), "POST", &p, Some(json!({ "reason": "x", "skill_md": "x" }))).await.0, 403, "{p}");
        assert_eq!(t.as_(None, "POST", &p, Some(json!({}))).await.0, 401, "{p}");
    }
    let (_, v) = t.as_(Some(&t.client), "GET", "/v1/skills/requests", None).await;
    assert_eq!(v["admin"], false);
    assert_eq!(v["requests"][0]["status"], "pending");
    assert!(t.as_(Some(&t.owner), "GET", "/v1/skills", None).await.1["skills"].as_array().unwrap().is_empty(), "nothing installed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_admin_approves_and_the_skill_is_installed_and_on() {
    let t = start("approve");
    let sha = t.serve(&skill("meal-planner", "Plans meals.", "Use lists."));
    let id = t.ask(&sha).await.1["id"].as_str().unwrap().to_string();
    let (_, v) = t.as_(Some(&t.owner), "GET", "/v1/skills/requests", None).await;
    assert_eq!(v["admin"], true);
    assert_eq!(v["requests"].as_array().unwrap().len(), 1);
    let (c, v) = t.as_(Some(&t.owner), "POST", &format!("/v1/skills/requests/{id}/approve"), Some(json!({}))).await;
    assert_eq!(c, 200, "{v}");
    assert_eq!(v["status"], "approved");
    assert!(!v["decided_by"].as_str().unwrap().is_empty() && v["decided"].is_number(), "who and when are recorded");
    let (_, list) = t.as_(Some(&t.owner), "GET", "/v1/skills", None).await;
    assert_eq!(list["skills"][0]["name"], "meal-planner");
    assert_eq!(list["skills"][0]["status"], "enabled");
    assert_eq!(list["skills"][0]["bundle_sha256"], sha.as_str());
    // Deciding twice is refused.
    assert_eq!(t.as_(Some(&t.owner), "POST", &format!("/v1/skills/requests/{id}/approve"), Some(json!({}))).await.0, 400);
    assert_eq!(t.as_(Some(&t.owner), "POST", &format!("/v1/skills/requests/{id}/reject"), Some(json!({ "reason": "late" }))).await.0, 400);
    // The person sees it as approved.
    assert_eq!(t.as_(Some(&t.client), "GET", "/v1/skills/requests", None).await.1["requests"][0]["status"], "approved");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hash_mismatch_or_failed_download_marks_the_request_failed() {
    let t = start("fail");
    // The file served is not the one the person pinned.
    t.serve(&skill("meal-planner", "Plans meals.", "Use lists."));
    let id = t.ask(&"0".repeat(64)).await.1["id"].as_str().unwrap().to_string();
    let (c, v) = t.as_(Some(&t.owner), "POST", &format!("/v1/skills/requests/{id}/approve"), Some(json!({}))).await;
    assert_eq!(c, 200, "{v}");
    assert_eq!(v["status"], "failed");
    assert!(v["reason"].as_str().unwrap().contains("sha256"), "{v}");
    assert!(t.as_(Some(&t.owner), "GET", "/v1/skills", None).await.1["skills"].as_array().unwrap().is_empty(), "nothing was installed");
    // A download that cannot happen (a private address is refused by the guarded fetch) also fails, and the person may ask again.
    t.app.skill_fake.lock().unwrap().clear();
    let (_, v) = t.as_(Some(&t.client), "POST", "/v1/skills/requests", Some(json!({ "url": "https://127.0.0.1/SKILL.md", "sha256": "1".repeat(64) }))).await;
    let id2 = v["id"].as_str().unwrap().to_string();
    let (_, v) = t.as_(Some(&t.owner), "POST", &format!("/v1/skills/requests/{id2}/approve"), Some(json!({}))).await;
    assert_eq!(v["status"], "failed");
    assert_eq!(t.ask(&"2".repeat(64)).await.0, 201, "a failed request does not block a new one");
}

#[tokio::test(flavor = "multi_thread")]
async fn reject_needs_a_reason_and_is_recorded() {
    let t = start("reject");
    let sha = t.serve(&skill("meal-planner", "Plans meals.", "x"));
    let id = t.ask(&sha).await.1["id"].as_str().unwrap().to_string();
    let p = format!("/v1/skills/requests/{id}/reject");
    assert_eq!(t.as_(Some(&t.owner), "POST", &p, Some(json!({}))).await.0, 400, "no reason");
    let (c, v) = t.as_(Some(&t.owner), "POST", &p, Some(json!({ "reason": "not needed here" }))).await;
    assert_eq!(c, 200, "{v}");
    assert_eq!((v["status"].as_str().unwrap(), v["reason"].as_str().unwrap()), ("rejected", "not needed here"));
    assert_eq!(t.as_(Some(&t.client), "GET", "/v1/skills/requests", None).await.1["requests"][0]["reason"], "not needed here");
    assert!(t.as_(Some(&t.owner), "GET", "/v1/skills", None).await.1["skills"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_on_a_multi_account_server_is_never_the_admin() {
    let t = start("hubacct");
    t.app.hub_account.store(true, std::sync::atomic::Ordering::Relaxed);
    // Even with its own owner-scope token, it can neither install nor decide.
    for p in ["/v1/skills/import", "/v1/skills/import-url"] {
        assert_eq!(t.as_(Some(&t.owner), "POST", p, Some(json!({ "skill_md": "x", "url": URL }))).await.0, 403, "{p}");
    }
    let sha = t.serve(&skill("meal-planner", "Plans meals.", "x"));
    let (c, v) = t.as_(Some(&t.owner), "POST", "/v1/skills/requests", Some(json!({ "url": URL, "sha256": sha }))).await;
    assert_eq!(c, 201, "{v}");
    let id = v["id"].as_str().unwrap();
    assert_eq!(t.as_(Some(&t.owner), "POST", &format!("/v1/skills/requests/{id}/approve"), Some(json!({}))).await.0, 403);
    assert_eq!(t.as_(Some(&t.owner), "GET", "/v1/skills/requests", None).await.1["admin"], false);
}
