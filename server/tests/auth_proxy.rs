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

async fn hit(t: &T, peer: &str, xff: Option<&str>) -> (u16, Option<String>) {
    let mut b = Request::builder().method("GET").uri("/v1/threads").header("host", "127.0.0.1:9999").header("authorization", "Bearer wrong");
    if let Some(x) = xff {
        b = b.header("x-forwarded-for", x);
    }
    let mut req = b.body(Body::empty()).unwrap();
    req.extensions_mut().insert(axum::extract::ConnectInfo(format!("{peer}:5555").parse::<std::net::SocketAddr>().unwrap()));
    let resp = t.router.clone().oneshot(req).await.unwrap();
    (resp.status().as_u16(), resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).map(String::from))
}

/// One test: the proxy setting is a process-wide env var.
#[tokio::test(flavor = "multi_thread")]
async fn wrong_token_limit_follows_the_proxy_setting() {
    // Off: forwarded headers are ignored, so every caller behind the proxy shares 127.0.0.1.
    unsafe { std::env::remove_var("AGENT_TRUST_PROXY") };
    let t = start("proxy-off");
    for i in 0..10 {
        assert_eq!(hit(&t, "127.0.0.1", Some(&format!("9.9.9.{i}"))).await.0, 401);
    }
    let (code, retry) = hit(&t, "127.0.0.1", Some("8.8.8.8")).await;
    assert_eq!(code, 429);
    assert!(retry.is_some_and(|r| r.parse::<u64>().is_ok_and(|n| (1..=60).contains(&n))), "429 needs Retry-After");

    // On: each forwarded address has its own count, so the attacker's bucket does not lock out the owner.
    unsafe { std::env::set_var("AGENT_TRUST_PROXY", "1") };
    let t = start("proxy-on");
    for _ in 0..10 {
        assert_eq!(hit(&t, "127.0.0.1", Some("203.0.113.9")).await.0, 401);
    }
    assert_eq!(hit(&t, "127.0.0.1", Some("203.0.113.9")).await.0, 429);
    assert_eq!(hit(&t, "127.0.0.1", Some("203.0.113.4")).await.0, 401);
    // A non-loopback peer cannot pick its own bucket with a forged header.
    for i in 0..10 {
        assert_eq!(hit(&t, "10.0.0.5", Some(&format!("7.7.7.{i}"))).await.0, 401);
    }
    assert_eq!(hit(&t, "10.0.0.5", Some("203.0.113.6")).await.0, 429);
    unsafe { std::env::remove_var("AGENT_TRUST_PROXY") };
}
