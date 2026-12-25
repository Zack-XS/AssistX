//! Accounts (docs/15): sign-up with a recovery key, sign-in, one assistant per account, locking,
//! recovery, and nothing readable on disk. Uses the real router, called directly.

use agent_core::config::Config;
use agent_core::hub::Hub;
use agent_core::hub_http;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

fn template(name: &str) -> Config {
    let dir: PathBuf = std::env::temp_dir().join(format!("acct-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // The same shape the other tests use; only paths matter here.
    let mut cfg = Config::from_env();
    cfg.port = 9999;
    cfg.bind = "127.0.0.1".into();
    cfg.allowed_hosts = vec![];
    cfg.allowed_origins = vec!["https://appassets.androidplatform.net".into()];
    cfg.data_dir = dir.clone();
    cfg.server_dir = dir.clone();
    cfg.plugins_dir = root.join("plugins");
    cfg.prompts_dir = root.join("prompts");
    cfg.model.kind = "mock".into();
    cfg.sandbox = "off".into();
    cfg.runner_exe = PathBuf::from(env!("CARGO_BIN_EXE_agent-core"));
    cfg
}

struct T {
    router: Router,
    hub: Arc<Hub>,
    dir: PathBuf,
    server: String,
    /// An admin session, sent with every server-token call (the admin routes need it, the others ignore it).
    session: String,
}

impl T {
    fn new(name: &str) -> T {
        let cfg = template(name);
        let dir = cfg.data_dir.clone();
        let hub = Hub::open(cfg, Box::new(|_| Ok(Arc::new(agent_core::model::Mock::new(&[]))))).unwrap();
        let server = format!("srv_{}", "a".repeat(40));
        std::fs::write(dir.join("owner.token"), &server).unwrap(); // the old owner token becomes the server token
        assert!(hub.ensure_server_token().unwrap().is_none());
        Hub::set_admin_password(&dir, "boss", "the boss password").unwrap();
        let session = hub.admin_login("boss", "the boss password").unwrap()["session"].as_str().unwrap().to_string();
        T { router: hub_http::router(hub.clone()), hub, dir, server, session }
    }

    /// One call, with the caller's address (the real server adds it; without one every caller is `local`) and the
    /// answer's headers.
    async fn send(&self, from: Option<&str>, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, axum::http::HeaderMap, Value) {
        let mut r = Request::builder().method(method).uri(path).header("host", "127.0.0.1:9999");
        if let Some(t) = token {
            r = r.header("authorization", format!("Bearer {t}"));
            if t == self.server {
                r = r.header("x-admin-session", &self.session);
            }
        }
        let mut req = r.header("content-type", "application/json").body(Body::from(body.map(|b| b.to_string()).unwrap_or_default())).unwrap();
        if let Some(ip) = from {
            req.extensions_mut().insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(ip.parse().unwrap(), 40000)));
        }
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let (status, headers) = (resp.status(), resp.headers().clone());
        let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        (status, headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn call(&self, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
        let (c, _, v) = self.send(None, method, path, token, body).await;
        (c, v)
    }

    /// A person's call to a server route: no Authorization header at all, from the given address.
    async fn anon(&self, from: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let (c, _, v) = self.send(Some(from), "POST", path, None, Some(body)).await;
        (c, v)
    }

    async fn srv(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call("POST", path, Some(&self.server), Some(body)).await
    }

    /// Invite, sign up and confirm. Returns (token, recovery key).
    async fn make(&self, user: &str, pass: &str) -> (String, String) {
        let (c, v) = self.srv("/v1/server/accounts", json!({ "username": user })).await;
        assert_eq!(c, StatusCode::OK, "{v}");
        let code = v["invite_code"].as_str().unwrap().to_string();
        let (c, v) = self.srv("/v1/server/signup", json!({ "username": user, "passphrase": pass, "invite_code": code })).await;
        assert_eq!(c, StatusCode::OK, "{v}");
        let key = v["recovery_key"].as_str().unwrap().to_string();
        let tail: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        let (c, v) = self.srv("/v1/server/signup/confirm", json!({ "username": user, "passphrase": pass, "tail": tail })).await;
        assert_eq!(c, StatusCode::OK, "{v}");
        (v["token"].as_str().unwrap().to_string(), key)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn accounts_are_separate_encrypted_and_recoverable() {
    let t = T::new("main");

    // The server token still guards managing accounts: those routes need it, and an account token is not it.
    assert_eq!(t.call("GET", "/v1/server/accounts", None, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("GET", "/v1/server/accounts", Some("nope"), None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("GET", "/v1/health", None, None).await.0, StatusCode::OK);

    // Sign-up needs an invite, a long passphrase, and the recovery key typed back.
    assert_eq!(t.srv("/v1/server/signup", json!({ "username": "ghost", "passphrase": "a long enough phrase" })).await.0, StatusCode::BAD_REQUEST);
    let (_, inv) = t.srv("/v1/server/accounts", json!({ "username": "alice" })).await;
    let code = inv["invite_code"].as_str().unwrap().to_string();
    assert_eq!(t.srv("/v1/server/accounts", json!({ "username": "alice" })).await.0, StatusCode::BAD_REQUEST, "taken");
    assert_eq!(t.srv("/v1/server/signup", json!({ "username": "alice", "passphrase": "short", "invite_code": code })).await.0, StatusCode::BAD_REQUEST);
    let (_, v) = t.srv("/v1/server/signup", json!({ "username": "alice", "passphrase": "alice has a long passphrase", "invite_code": code.to_lowercase().replace('-', " ") })).await;
    assert!(v["recovery_key"].as_str().is_some_and(|k| k.len() == 64) && v["warning"].as_str().unwrap().contains("gone for good"), "{v}");
    let (c, _) = t.srv("/v1/server/signup/confirm", json!({ "username": "alice", "passphrase": "alice has a long passphrase", "tail": "WRONG123" })).await;
    assert_eq!(c, StatusCode::BAD_REQUEST, "a wrong tail does not activate the account");
    drop(v);

    let (bob_tok, _) = t.make("bob", "bob has a long passphrase too").await; // an account made the whole way
    let (c, _) = t.call("POST", "/v1/threads", Some(&bob_tok), Some(json!({}))).await;
    assert_eq!(c, StatusCode::CREATED);

    // A second account in full: its own world.
    let (carol, _) = t.make("carol", "carol keeps her own phrase").await;
    let (_, list) = t.call("GET", "/v1/threads", Some(&carol), None).await;
    assert_eq!(list["items"].as_array().map(|a| a.len()), Some(0), "carol sees none of bob's chats: {list}");
    let (_, list) = t.call("GET", "/v1/threads", Some(&bob_tok), None).await;
    assert_eq!(list["items"].as_array().map(|a| a.len()), Some(1));
    // Bob's id with carol's secret, or the reverse, gets nowhere.
    let (bid, _) = bob_tok.split_once('.').unwrap();
    let (_, csec) = carol.split_once('.').unwrap();
    assert_eq!(t.call("GET", "/v1/threads", Some(&format!("{bid}.{csec}")), None).await.0, StatusCode::UNAUTHORIZED);
    // An account token does not open the server routes.
    assert_eq!(t.call("GET", "/v1/server/accounts", Some(&carol), None).await.0, StatusCode::UNAUTHORIZED);

    // Wrong passphrase: the same plain answer, and five misses lock the name (and that address) for a while: 429.
    let guesser = "203.0.113.5";
    for _ in 0..5 {
        let (c, v) = t.anon(guesser, "/v1/server/login", json!({ "username": "carol", "passphrase": "not the phrase at all" })).await;
        assert_eq!((c, v["error"]["message"].as_str()), (StatusCode::UNAUTHORIZED, Some("wrong username or passphrase")));
    }
    let (c, v) = t.anon(guesser, "/v1/server/login", json!({ "username": "carol", "passphrase": "carol keeps her own phrase" })).await;
    assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited")), "{v}");
    assert!(v["error"]["message"].as_str().unwrap().to_lowercase().contains("too many wrong tries"), "{v}");
    // Somebody else, from another address, is not locked out of the same name.
    assert_eq!(t.anon("198.51.100.20", "/v1/server/login", json!({ "username": "carol", "passphrase": "carol keeps her own phrase" })).await.0, StatusCode::OK);

    // Locking forgets the key: the token answers 423 until the person signs in again, and the data is still there.
    let bid = bid.to_string();
    assert_eq!(t.call("POST", &format!("/v1/server/accounts/{bid}/lock"), Some(&t.server), Some(json!({}))).await.0, StatusCode::OK);
    assert_eq!(t.call("GET", "/v1/threads", Some(&bob_tok), None).await.0, StatusCode::LOCKED);
    let (c, v) = t.srv("/v1/server/login", json!({ "username": "bob", "passphrase": "bob has a long passphrase too" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let again = v["token"].as_str().unwrap().to_string();
    let (_, list) = t.call("GET", "/v1/threads", Some(&again), None).await;
    assert_eq!(list["items"].as_array().map(|a| a.len()), Some(1), "bob's chat survived the lock");

    // The app's update files belong to the server: the server token (also an old phone's saved token) can fetch them.
    std::fs::create_dir_all(t.dir.join("app")).unwrap();
    std::fs::write(t.dir.join("app").join("version.json"), r#"{"versionCode": 7, "versionName": "0.1.7", "notes": "n"}"#).unwrap();
    std::fs::write(t.dir.join("app").join("assistant.apk"), b"apk bytes").unwrap();
    let (c, v) = t.call("GET", "/v1/app/version", Some(&t.server), None).await;
    assert_eq!((c, v["versionCode"].as_i64(), v["size"].as_i64()), (StatusCode::OK, Some(7), Some(9)), "{v}");
    assert_eq!(t.call("GET", "/v1/app/version", Some("nope"), None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("GET", "/v1/app/version", Some(&again), None).await.0, StatusCode::OK, "an account token works too");

    // On disk: the account database is not a plain SQLite file, and the server database holds no secrets.
    let acct_db = t.dir.join("accounts").join(&bid).join("core.db");
    let head = std::fs::read(&acct_db).unwrap();
    assert!(!head.starts_with(b"SQLite format 3"), "the account database must be encrypted");
    let server_db = std::fs::read(t.dir.join("server.db")).unwrap();
    let text = String::from_utf8_lossy(&server_db);
    assert!(!text.contains("long passphrase") && !text.contains(&t.server), "no passphrase and no server token in server.db");
    // Each account has its own folders and plugin copies.
    assert!(t.dir.join("accounts").join(&bid).join("plugins").join("scheduler").join("plugin.yaml").exists());
    assert!(t.hub.list().iter().any(|a| a["username"] == "bob" && a["unlocked"] == true));
}

#[tokio::test(flavor = "multi_thread")]
async fn recovery_key_replaces_a_lost_passphrase() {
    let t = T::new("recover");
    let (tok, key) = t.make("dana", "dana remembers this phrase").await;
    let (id, _) = tok.split_once('.').unwrap();
    t.hub.lock(id);
    // The recovery key, in any case and spacing, opens the account and sets a new passphrase.
    let loose = key.to_lowercase().replace('-', " ");
    let (c, v) = t.srv("/v1/server/recover", json!({ "username": "dana", "recovery_key": loose, "new_passphrase": "dana picked a new phrase" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    assert_eq!(t.srv("/v1/server/login", json!({ "username": "dana", "passphrase": "dana remembers this phrase" })).await.0, StatusCode::UNAUTHORIZED, "the old passphrase is gone");
    assert_eq!(t.srv("/v1/server/login", json!({ "username": "dana", "passphrase": "dana picked a new phrase" })).await.0, StatusCode::OK);
    // A wrong recovery key does not.
    let (c, _) = t.srv("/v1/server/recover", json!({ "username": "dana", "recovery_key": "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA", "new_passphrase": "another new long phrase" })).await;
    assert_eq!(c, StatusCode::BAD_REQUEST);
    // Changing the passphrase needs the old one.
    assert_eq!(t.srv("/v1/server/passphrase", json!({ "username": "dana", "old": "wrong old phrase here", "new": "dana picked again later" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.srv("/v1/server/passphrase", json!({ "username": "dana", "old": "dana picked a new phrase", "new": "dana picked again later" })).await.0, StatusCode::OK);
    // Removing an account removes its folder for good.
    assert_eq!(t.call("DELETE", &format!("/v1/server/accounts/{id}"), Some(&t.server), None).await.0, StatusCode::OK);
    assert!(!t.dir.join("accounts").join(id).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_password_can_be_changed_from_the_command_line() {
    let t = T::new("pw");
    assert_eq!(t.call("GET", "/v1/server/info", Some(&t.server), None).await.0, StatusCode::OK);
    assert!(Hub::set_server_password(&t.dir, "short").is_err(), "25 characters at least");
    assert!(Hub::set_server_password(&t.dir, "twenty-four characters!!").is_err(), "25 characters at least");
    Hub::set_server_password(&t.dir, "a new password of mine, long").unwrap();
    // The server reads the hash on every call, so the change is live at once and the old one is dead.
    assert_eq!(t.call("GET", "/v1/server/info", Some(&t.server), None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("GET", "/v1/server/info", Some("a new password of mine, long"), None).await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_wrong_tokens_are_slowed_down_and_a_right_one_is_not_punished_early() {
    let t = T::new("limit");
    // A few misses are fine, and a right token in between clears the count.
    for _ in 0..4 {
        assert_eq!(t.call("GET", "/v1/server/accounts", Some("wrong"), None).await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(t.call("GET", "/v1/server/accounts", Some(&t.server), None).await.0, StatusCode::OK);
    for _ in 0..4 {
        assert_eq!(t.call("GET", "/v1/server/accounts", Some("wrong"), None).await.0, StatusCode::UNAUTHORIZED);
    }
    // No token at all is not a guess and does not count.
    assert_eq!(t.call("GET", "/v1/server/accounts", None, None).await.0, StatusCode::UNAUTHORIZED);
    // The fifth miss in a row locks the caller out: even the right token waits, and the answer says how long.
    assert_eq!(t.call("GET", "/v1/server/accounts", Some("wrong"), None).await.0, StatusCode::UNAUTHORIZED);
    let (c, v) = t.call("GET", "/v1/server/accounts", Some(&t.server), None).await;
    assert_eq!(c, StatusCode::TOO_MANY_REQUESTS, "{v}");
    assert_eq!(v["error"]["code"], "rate_limited");
    // Guessing account tokens counts too, and the account routes are shut for that caller as well.
    assert_eq!(t.call("GET", "/v1/threads", Some("abc.def"), None).await.0, StatusCode::TOO_MANY_REQUESTS);
    // Each lock is longer than the last (30 s, then 60 s, ...): check the numbers, not the clock.
    assert!(t.hub.blocked_for("local").is_some_and(|s| (1..=30).contains(&s)));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_apps_page_may_read_every_answer_and_its_pre_check_works() {
    let t = T::new("cors");
    let origin = "https://appassets.androidplatform.net";
    let send = |method: &str, path: &str, extra: &[(&str, &str)]| {
        let mut r = Request::builder().method(method).uri(path).header("host", "127.0.0.1:9999").header("origin", origin);
        for (k, v) in extra {
            r = r.header(*k, *v);
        }
        t.router.clone().oneshot(r.body(Body::empty()).unwrap())
    };
    // The health answer carries the headers (the first thing the page asks), and so do refusals.
    let r = send("GET", "/v1/health", &[]).await.unwrap();
    assert_eq!((r.status(), r.headers().get("access-control-allow-origin").and_then(|h| h.to_str().ok())), (StatusCode::OK, Some(origin)));
    let r = send("GET", "/v1/server/info", &[]).await.unwrap();
    assert_eq!((r.status(), r.headers().get("access-control-allow-origin").is_some()), (StatusCode::UNAUTHORIZED, true));
    // The browser's pre-check for a request with an Authorization header, on a server route and on an account route.
    for path in ["/v1/server/login", "/v1/server/info", "/v1/threads"] {
        let r = send("OPTIONS", path, &[("access-control-request-method", "POST"), ("access-control-request-headers", "authorization")]).await.unwrap();
        assert_eq!(r.status(), StatusCode::NO_CONTENT, "{path}");
        assert!(r.headers().get("access-control-allow-headers").and_then(|h| h.to_str().ok()).is_some_and(|h| h.contains("authorization")), "{path}");
    }
    // A page from anywhere else is refused.
    let r = t.router.clone().oneshot(Request::builder().uri("/v1/health").header("host", "127.0.0.1:9999").header("origin", "https://evil.example").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remembered_phone_unlocks_its_account_after_a_restart_without_a_passphrase() {
    let t = T::new("remember");
    let pass = "erin keeps this long phrase";
    let (_, inv) = t.srv("/v1/server/accounts", json!({ "username": "erin" })).await;
    let (_, v) = t.srv("/v1/server/signup", json!({ "username": "erin", "passphrase": pass, "invite_code": inv["invite_code"] })).await;
    let key = v["recovery_key"].as_str().unwrap().to_string();
    let tail: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
    // Signing in asks to remember this phone and is handed its device key, once.
    let (c, v) = t.srv("/v1/server/signup/confirm", json!({ "username": "erin", "passphrase": pass, "tail": tail, "label": "Pixel", "enroll": true })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let (tok, dev_id, dev_key) = (v["token"].as_str().unwrap().to_string(), v["device"]["id"].as_str().unwrap().to_string(), v["device"]["key"].as_str().unwrap().to_string());
    assert_eq!(dev_key.len(), 64);
    let (_, made) = t.call("POST", "/v1/threads", Some(&tok), Some(json!({}))).await;
    assert!(made["id"].is_string());

    // The server's database holds the data key only wrapped: the device key itself is nowhere on the server.
    let server_db = String::from_utf8_lossy(&std::fs::read(t.dir.join("server.db")).unwrap()).to_string();
    assert!(!server_db.contains(&dev_key), "the device key must stay on the phone");

    // A restart: a new Hub on the same folder. The account is locked until something unlocks it.
    let t2 = {
        let cfg = t.hub.cfg.clone(); // the same settings and folder, a fresh process (nothing unlocked)
        let hub = Hub::open(cfg, Box::new(|_| Ok(Arc::new(agent_core::model::Mock::new(&[]))))).unwrap();
        let session = hub.admin_login("boss", "the boss password").unwrap()["session"].as_str().unwrap().to_string(); // sessions end with a restart
        T { router: hub_http::router(hub.clone()), hub, dir: t.dir.clone(), server: t.server.clone(), session }
    };
    assert_eq!(t2.call("GET", "/v1/threads", Some(&tok), None).await.0, StatusCode::LOCKED);
    // A wrong device key does nothing; the right one unlocks, and the same token works again with the data intact.
    let post = |body: Value| t2.call("POST", "/v1/server/unlock", None, Some(body));
    assert_eq!(post(json!({ "device_id": dev_id, "key": "0".repeat(64) })).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(post(json!({ "device_id": "nope", "key": dev_key })).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(post(json!({ "device_id": dev_id, "key": dev_key })).await.0, StatusCode::OK);
    let (c, list) = t2.call("GET", "/v1/threads", Some(&tok), None).await;
    assert_eq!((c, list["items"].as_array().map(|a| a.len())), (StatusCode::OK, Some(1)), "{list}");

    // Signing out for good on the phone makes that key useless; so does a recovery.
    t2.hub.lock(tok.split_once('.').unwrap().0);
    assert_eq!(t2.call("POST", "/v1/server/unlock/forget", None, Some(json!({ "device_id": dev_id, "key": dev_key }))).await.0, StatusCode::OK);
    assert_eq!(post(json!({ "device_id": dev_id, "key": dev_key })).await.0, StatusCode::UNAUTHORIZED, "forgotten");
    let (_, v) = t2.srv("/v1/server/login", json!({ "username": "erin", "passphrase": pass, "enroll": true })).await;
    let (id2, key2) = (v["device"]["id"].as_str().unwrap().to_string(), v["device"]["key"].as_str().unwrap().to_string());
    t2.hub.lock(tok.split_once('.').unwrap().0);
    t2.srv("/v1/server/recover", json!({ "username": "erin", "recovery_key": key, "new_passphrase": "erin picked a new phrase" })).await;
    assert_eq!(post(json!({ "device_id": id2, "key": key2 })).await.0, StatusCode::UNAUTHORIZED, "a recovery forgets every remembered phone");
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_codes_switch_off_phones_and_the_admin_dashboard() {
    let t = T::new("admin");
    let get = |p: &'static str| t.call("GET", p, Some(&t.server), None);

    // Sign-up needs the invite code: the server password and the name are not enough.
    let (_, inv) = t.srv("/v1/server/accounts", json!({ "username": "dana" })).await;
    let (id, code) = (inv["id"].as_str().unwrap().to_string(), inv["invite_code"].as_str().unwrap().to_string());
    assert_eq!(code.len(), 14, "three groups of four: {code}");
    for bad in [json!({ "username": "dana", "passphrase": "dana has a long phrase" }), json!({ "username": "dana", "passphrase": "dana has a long phrase", "invite_code": "AAAA-BBBB-CCCC" })] {
        let (c, v) = t.srv("/v1/server/signup", bad).await;
        assert_eq!(c, StatusCode::BAD_REQUEST);
        assert!(v["error"]["message"].as_str().unwrap().contains("invite code"), "{v}");
    }
    // A new code makes the old one useless.
    let (c, v) = t.srv(&format!("/v1/server/accounts/{id}/invite-code"), json!({})).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let code2 = v["invite_code"].as_str().unwrap().to_string();
    assert_ne!(code, code2);
    assert_eq!(t.srv("/v1/server/signup", json!({ "username": "dana", "passphrase": "dana has a long phrase", "invite_code": code })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.srv("/v1/server/signup", json!({ "username": "dana", "passphrase": "dana has a long phrase", "invite_code": code2 })).await.0, StatusCode::OK);

    // A full account, signed in on a remembered phone.
    let (tok, _) = t.make("eve", "eve has a long phrase").await;
    let eid = tok.split_once('.').unwrap().0.to_string();
    assert_eq!(t.srv(&format!("/v1/server/accounts/{eid}/invite-code"), json!({})).await.0, StatusCode::BAD_REQUEST, "only before set-up");
    let (_, v) = t.srv("/v1/server/login", json!({ "username": "eve", "passphrase": "eve has a long phrase", "enroll": true, "label": "Pixel" })).await;
    let dev = v["device"]["id"].as_str().unwrap().to_string();
    let (_, d) = t.call("GET", &format!("/v1/server/accounts/{eid}/devices"), Some(&t.server), None).await;
    assert_eq!(d["items"][0]["id"], dev.as_str());
    assert_eq!(d["items"][0]["label"], "Pixel");
    assert_eq!(t.call("DELETE", &format!("/v1/server/accounts/{eid}/devices/{dev}"), Some(&t.server), None).await.0, StatusCode::OK);
    assert_eq!(t.call("DELETE", &format!("/v1/server/accounts/{eid}/devices/{dev}"), Some(&t.server), None).await.0, StatusCode::BAD_REQUEST, "already gone");

    // Switched off: the token gets 403, sign-in is refused, the data stays; switched on, sign-in works again.
    assert_eq!(t.srv(&format!("/v1/server/accounts/{eid}/disable"), json!({})).await.0, StatusCode::OK);
    let (c, v) = t.call("GET", "/v1/threads", Some(&tok), None).await;
    assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::FORBIDDEN, Some("account_disabled")));
    assert_eq!(t.srv("/v1/server/login", json!({ "username": "eve", "passphrase": "eve has a long phrase" })).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.srv(&format!("/v1/server/accounts/{eid}/disable"), json!({})).await.0, StatusCode::BAD_REQUEST, "already off");
    assert_eq!(t.srv(&format!("/v1/server/accounts/{eid}/enable"), json!({})).await.0, StatusCode::OK);
    assert_eq!(t.srv("/v1/server/login", json!({ "username": "eve", "passphrase": "eve has a long phrase" })).await.0, StatusCode::OK);

    // The dashboard numbers and the admin log.
    let (c, o) = get("/v1/server/overview").await;
    assert_eq!(c, StatusCode::OK);
    assert_eq!(o["accounts"]["total"], 2);
    assert_eq!(o["accounts"]["active"], 1);
    assert_eq!(o["accounts"]["pending"], 1);
    assert!(o["disk_bytes"].as_u64().unwrap() > 0, "{o}");
    let (_, list) = get("/v1/server/accounts").await;
    let eve = list["items"].as_array().unwrap().iter().find(|a| a["username"] == "eve").unwrap().clone();
    assert!(eve["disk_bytes"].as_u64().unwrap() > 0 && eve["invite_expires"].is_null(), "{eve}");
    let (_, log) = get("/v1/server/log").await;
    let actions: Vec<&str> = log["items"].as_array().unwrap().iter().map(|l| l["action"].as_str().unwrap()).collect();
    for a in ["invite", "invite_code", "signup", "revoke_device", "disable", "enable"] {
        assert!(actions.contains(&a), "{a} missing from {actions:?}");
    }
    assert_eq!(log["items"][0]["action"], "enable", "newest first");
    assert_eq!(log["items"][0]["username"], "eve");
    let db = String::from_utf8_lossy(&std::fs::read(t.dir.join("server.db")).unwrap()).to_string();
    assert!(!db.contains(&code2), "invite codes are kept only as a hash");

    // None of it without the server password.
    for p in ["/v1/server/overview", "/v1/server/log"] {
        assert_eq!(t.call("GET", p, Some(&tok), None).await.0, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_admin_dashboard_is_a_page_on_the_server_and_may_call_its_own_routes() {
    let t = T::new("adminpage");
    let get = |uri: &str, extra: &[(&str, &str)]| {
        let mut r = Request::builder().uri(uri).header("host", "127.0.0.1:9999");
        for (k, v) in extra {
            r = r.header(*k, *v);
        }
        t.router.clone().oneshot(r.body(Body::empty()).unwrap())
    };
    // The page: HTML, never cached, never framed, and it holds no data.
    let r = get("/admin", &[]).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let hv = |n: &str| r.headers().get(n).and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    assert!(hv("content-type").starts_with("text/html"));
    assert_eq!((hv("cache-control"), hv("x-frame-options")), ("no-store".into(), "DENY".into()));
    assert!(hv("content-security-policy").contains("connect-src 'self'") && hv("content-security-policy").contains("frame-ancestors 'none'"));
    assert!(hv("content-security-policy").contains("script-src 'sha256-") && !hv("content-security-policy").contains("script-src 'unsafe-inline'"), "#27: only the page's own script runs");
    let body = String::from_utf8(to_bytes(r.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
    assert!(body.contains("Server admin") && body.contains("/v1/server/overview"));
    // Its own calls carry this server's origin: let through, with no cross-origin headers. The password is still needed.
    let own = [("origin", "http://127.0.0.1:9999")];
    let r = get("/v1/server/accounts", &own).await.unwrap();
    assert_eq!((r.status(), r.headers().get("access-control-allow-origin").is_some()), (StatusCode::UNAUTHORIZED, false));
    let auth = format!("Bearer {}", t.server);
    let r = get("/v1/server/overview", &[own[0], ("authorization", auth.as_str()), ("x-admin-session", t.session.as_str())]).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    // Another host's page, or this port on another name, is still refused.
    for o in ["http://127.0.0.1:9998", "https://evil.example", "http://127.0.0.1:9999.evil.example"] {
        assert_eq!(get("/v1/server/accounts", &[("origin", o)]).await.unwrap().status(), StatusCode::FORBIDDEN, "{o}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn managing_accounts_needs_the_admin_login_as_well_as_the_server_access_code() {
    let t = T::new("adminlogin");
    let (router, server) = (t.router.clone(), t.server.clone());
    let send = |method: &str, path: &str, session: Option<&str>, body: Value| {
        let router = router.clone();
        let mut r = Request::builder().method(method).uri(path).header("host", "127.0.0.1:9999").header("authorization", format!("Bearer {server}")).header("content-type", "application/json");
        if let Some(s) = session {
            r = r.header("x-admin-session", s);
        }
        let req = r.body(Body::from(body.to_string())).unwrap();
        async move {
            let resp = router.oneshot(req).await.unwrap();
            let st = resp.status();
            (st, serde_json::from_slice::<Value>(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap_or(Value::Null))
        }
    };
    // The code alone: people can still sign up and sign in, but cannot see or change accounts.
    for (m, p) in [("GET", "/v1/server/accounts"), ("GET", "/v1/server/overview"), ("GET", "/v1/server/log"), ("POST", "/v1/server/accounts")] {
        let (c, v) = send(m, p, None, json!({ "username": "eve" })).await;
        assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("admin_login")), "{p}");
    }
    assert_eq!(send("GET", "/v1/server/info", None, json!({})).await.0, StatusCode::OK);
    assert_eq!(send("GET", "/v1/server/admin/status", None, json!({})).await.1["admin"], true);
    // A made-up session does not work; a wrong password does not give one.
    assert_eq!(send("GET", "/v1/server/accounts", Some("adm_nope"), json!({})).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(send("POST", "/v1/server/admin/login", None, json!({ "username": "boss", "password": "wrong password!!" })).await.0, StatusCode::UNAUTHORIZED);
    // The right login gives a session that works, until sign-out.
    let (c, v) = send("POST", "/v1/server/admin/login", None, json!({ "username": "boss", "password": "the boss password" })).await;
    assert_eq!(c, StatusCode::OK);
    let s = v["session"].as_str().unwrap().to_string();
    assert_eq!(send("GET", "/v1/server/accounts", Some(&s), json!({})).await.0, StatusCode::OK);
    // The session alone, without the code, is not enough.
    let r = t.router.clone().oneshot(Request::builder().uri("/v1/server/accounts").header("host", "127.0.0.1:9999").header("x-admin-session", &s).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(send("POST", "/v1/server/admin/logout", Some(&s), json!({})).await.0, StatusCode::OK);
    assert_eq!(send("GET", "/v1/server/accounts", Some(&s), json!({})).await.0, StatusCode::UNAUTHORIZED);
    // Changing the admin password ends the other sessions and needs the current one.
    let (_, v) = send("POST", "/v1/server/admin/login", None, json!({ "username": "boss", "password": "the boss password" })).await;
    let s = v["session"].as_str().unwrap().to_string();
    assert_eq!(send("POST", "/v1/server/admin/password", Some(&s), json!({ "old": "not it at all", "new": "a brand new password" })).await.0, StatusCode::BAD_REQUEST);
    let (c, v) = send("POST", "/v1/server/admin/password", Some(&s), json!({ "old": "the boss password", "new": "a brand new password" })).await;
    assert_eq!(c, StatusCode::OK);
    assert_eq!(send("GET", "/v1/server/accounts", Some(&t.session), json!({})).await.0, StatusCode::UNAUTHORIZED, "old sessions end");
    assert_eq!(send("GET", "/v1/server/accounts", Some(v["session"].as_str().unwrap()), json!({})).await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_admin_login_is_made_with_the_one_time_setup_code() {
    let cfg = template("adminsetup");
    let dir = cfg.data_dir.clone();
    let hub = Hub::open(cfg, Box::new(|_| Ok(Arc::new(agent_core::model::Mock::new(&[]))))).unwrap();
    assert!(!hub.admin_exists());
    let (code, path) = hub.ensure_admin_setup().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), code);
    assert!(hub.admin_setup("AAAA-BBBB-CCCC", "boss", "the boss password").is_err(), "wrong code");
    assert!(hub.admin_setup(&code, "boss", "short").is_err(), "short password");
    let v = hub.admin_setup(&code.to_lowercase(), "boss", "the boss password").unwrap();
    assert!(v["session"].as_str().unwrap().starts_with("adm_"));
    assert!(!path.exists(), "the code file is removed once used");
    assert!(hub.admin_setup(&code, "eve", "eve's own password").is_err(), "only once");
    assert!(hub.ensure_admin_setup().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn security_review_fixes_hold() {
    let t = T::new("secfix");
    // #16: the server token is kept as Argon2id, never as a fast SHA-256.
    assert!(!String::from_utf8_lossy(&std::fs::read(t.dir.join("server.db")).unwrap()).starts_with("SQLite format 3"), "#10: server.db is encrypted");
    let c = agent_core::db::open_server(&t.dir.join("server.db")).unwrap();
    let stored: Vec<String> = c.prepare("SELECT key FROM meta WHERE key LIKE 'token_%'").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
    assert_eq!(stored, vec!["token_argon".to_string()], "only the slow hash is stored");
    drop(c);

    // #12: a new passphrase ends every sign-in token at once.
    let (tok, _) = t.make("dana", "dana's first passphrase").await;
    assert_eq!(t.call("GET", "/v1/threads", Some(&tok), None).await.0, StatusCode::OK);
    let (c, v) = t.srv("/v1/server/passphrase", json!({ "username": "dana", "old": "dana's first passphrase", "new": "dana's second passphrase" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    assert_eq!(t.call("GET", "/v1/threads", Some(&tok), None).await.0, StatusCode::UNAUTHORIZED, "the old sign-in is over");

    // #3, #4: plain copies left by older versions are moved into the database and deleted on unlock.
    let id = tok.split_once('.').unwrap().0.to_string();
    let acct = t.dir.join("accounts").join(&id);
    std::fs::create_dir_all(acct.join("memory/People")).unwrap();
    std::fs::write(acct.join("memory/core.md"), "Dana likes tea.\n").unwrap();
    std::fs::write(acct.join("memory/People/x.md"), "secret").unwrap();
    std::fs::create_dir_all(acct.join("reports")).unwrap();
    std::fs::write(acct.join("reports/rep_old.json"), json!({ "id": "rep_old", "created": "2026-01-01T00:00:00Z", "auto": false, "thread": {} }).to_string()).unwrap();
    std::fs::create_dir_all(acct.join("evals")).unwrap();
    std::fs::write(acct.join("evals/2026-01-01-0000.json"), json!({ "id": "2026-01-01-0000", "started": "x" }).to_string()).unwrap();
    assert!(t.hub.lock(&id));
    let (c, v) = t.srv("/v1/server/login", json!({ "username": "dana", "passphrase": "dana's second passphrase" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let tok = v["token"].as_str().unwrap().to_string();
    assert!(!acct.join("memory").exists(), "no plain memory folder");
    assert!(!acct.join("reports").exists(), "no plain reports folder");
    assert!(!acct.join("evals").exists(), "no plain model-test folder");
    // #1: an account used just now is not idle; one past the limit is locked and its key leaves memory.
    assert!(t.hub.lock_idle(3600).is_empty(), "just used");
    assert_eq!(t.hub.lock_idle(-1), vec![id.clone()]);
    assert_eq!(t.call("GET", "/v1/threads", Some(&tok), None).await.0, StatusCode::LOCKED);
    let (_, v) = t.srv("/v1/server/login", json!({ "username": "dana", "passphrase": "dana's second passphrase" })).await;
    let tok = v["token"].as_str().unwrap().to_string();
    let (_, runs) = t.call("GET", "/v1/evals", Some(&tok), None).await;
    assert_eq!(runs["items"][0]["id"], "2026-01-01-0000", "the old run moved into the database");
    let (_, reps) = t.call("GET", "/v1/reports", Some(&tok), None).await;
    assert_eq!(reps["items"][0]["id"], "rep_old", "the old report moved into the database");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_admin_login_can_ask_for_an_authenticator_code() {
    // Security review #20.
    let t = T::new("totp");
    let (c, v) = t.srv("/v1/server/admin/totp", json!({ "action": "start" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let secret = v["secret"].as_str().unwrap().to_string();
    assert!(v["uri"].as_str().unwrap().starts_with("otpauth://totp/"));
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let code = |step: i64| agent_core::totp::code_at(&agent_core::totp::decode(&secret).unwrap(), step);
    let (c, _) = t.srv("/v1/server/admin/totp", json!({ "action": "confirm", "code": "000000" })).await;
    assert_ne!(c, StatusCode::OK, "a wrong code does not turn it on");
    let s0 = now() / 30;
    let (c, v) = t.srv("/v1/server/admin/totp", json!({ "action": "confirm", "code": code(s0) })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let (_, st) = t.call("GET", "/v1/server/admin/status", Some(&t.server), None).await;
    assert_eq!(st["code"], true);
    let login = |code: String| t.call("POST", "/v1/server/admin/login", Some(&t.server), Some(json!({ "username": "boss", "password": "the boss password", "code": code })));
    assert_eq!(login(String::new()).await.0, StatusCode::UNAUTHORIZED, "the password alone is not enough");
    assert_eq!(login(code(s0)).await.0, StatusCode::UNAUTHORIZED, "the code used to switch it on is spent");
    assert_eq!(login(code(s0 + 1)).await.0, StatusCode::OK, "the next code works");
    assert_eq!(login(code(s0 + 1)).await.0, StatusCode::UNAUTHORIZED, "a code works once");
    // The server's own shell can always reset the login, codes included.
    Hub::set_admin_password(&t.dir, "boss", "the boss password").unwrap();
    assert_eq!(login(String::new()).await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_made_inside_an_account_names_that_account_and_works() {
    let t = T::new("newtoken");
    let (owner, _) = t.make("tia", "a long enough passphrase 1").await;
    let (c, v) = t.call("POST", "/v1/tokens", Some(&owner), Some(json!({ "scope": "owner", "label": "eval" }))).await;
    assert_eq!(c, StatusCode::CREATED, "{v}");
    let made = v["token"].as_str().unwrap().to_string();
    assert_eq!(made.split_once('.').map(|x| x.0), owner.split_once('.').map(|x| x.0), "the new token starts with the account id");
    let (c, v) = t.call("GET", "/v1/jobs", Some(&made), None).await;
    assert_eq!(c, StatusCode::OK, "the new token reaches its account: {v}");
}

#[tokio::test(flavor = "multi_thread")]
async fn test_routes_are_shut_unless_test_mode_is_on() {
    // Test mode (src/testkit.rs) lets anyone with the server token make accounts and move the clock; it is off by default.
    let t = T::new("testmode");
    for (m, p) in [("GET", "/v1/server/test/clock"), ("POST", "/v1/server/test/clock"), ("POST", "/v1/server/test/account"), ("DELETE", "/v1/server/test/account")] {
        let (c, v) = t.call(m, p, Some(&t.server), Some(json!({ "username": "t-alice", "advance": "1d" }))).await;
        assert_eq!(c, StatusCode::BAD_REQUEST, "{m} {p}: {v}");
        assert!(v["error"]["message"].as_str().unwrap().contains("test mode is off"), "{v}");
        assert_eq!(t.call(m, p, None, None).await.0, StatusCode::UNAUTHORIZED, "{m} {p} needs the server token");
    }
    let (_, who) = t.srv("/v1/server/accounts", json!({ "username": "someone" })).await;
    assert!(who["id"].is_string());
    let (_, h) = t.call("GET", "/v1/server/accounts", Some(&t.server), None).await;
    assert!(!h.to_string().contains("t-alice"), "no test account is made while test mode is off");
}

// ---------------- no server access code for people (docs/architecture/accounts.md) ----------------

/// The last 8 letters and digits of a recovery key, as the person types them back.
fn tail_of(key: &str) -> String {
    key.chars().filter(|c| c.is_ascii_alphanumeric()).rev().take(8).collect::<Vec<_>>().into_iter().rev().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn people_sign_up_in_and_recover_without_the_server_access_code() {
    let t = T::new("nosac");
    let me = "198.51.100.1";
    let (_, inv) = t.srv("/v1/server/accounts", json!({ "username": "frank" })).await;
    let code = inv["invite_code"].as_str().unwrap().to_string();

    // Sign-up needs a real invite code, not a server code.
    let (c, v) = t.anon(me, "/v1/server/signup", json!({ "username": "frank", "passphrase": "frank has a long phrase", "invite_code": "AAAA-BBBB-CCCC" })).await;
    assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid")), "{v}");
    let (c, v) = t.anon(me, "/v1/server/signup", json!({ "username": "frank", "passphrase": "frank has a long phrase", "invite_code": code })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let key = v["recovery_key"].as_str().unwrap().to_string();
    let (c, v) = t.anon(me, "/v1/server/signup/confirm", json!({ "username": "frank", "passphrase": "frank has a long phrase", "tail": tail_of(&key), "label": "Laptop", "kind": "desktop" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let tok = v["token"].as_str().unwrap().to_string();
    assert_eq!(t.call("GET", "/v1/threads", Some(&tok), None).await.0, StatusCode::OK, "the token from a code-free sign-up works");

    // Sign-in, passphrase change and recovery: no Authorization header either.
    let (c, v) = t.anon(me, "/v1/server/login", json!({ "username": "frank", "passphrase": "frank has a long phrase" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let (c, v) = t.anon(me, "/v1/server/passphrase", json!({ "username": "frank", "old": "frank has a long phrase", "new": "frank has another phrase" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    let (c, v) = t.anon(me, "/v1/server/recover", json!({ "username": "frank", "recovery_key": key, "new_passphrase": "frank recovered this phrase" })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    assert_eq!(t.anon(me, "/v1/server/login", json!({ "username": "frank", "passphrase": "frank recovered this phrase" })).await.0, StatusCode::OK);

    // An older app still sends the server code: it works, and a stale one does not get in the way.
    for bearer in [t.server.as_str(), "an old code that no longer exists"] {
        let (c, v) = t.call("POST", "/v1/server/login", Some(bearer), Some(json!({ "username": "frank", "passphrase": "frank recovered this phrase" }))).await;
        assert_eq!(c, StatusCode::OK, "{bearer}: {v}");
    }

    // The server's own and the admin routes still need the code (and the admin session).
    let admin: [(&str, &str); 8] = [
        ("GET", "/v1/server/info"), ("GET", "/v1/server/accounts"), ("POST", "/v1/server/accounts"), ("GET", "/v1/server/overview"), ("GET", "/v1/server/log"),
        ("GET", "/v1/server/admin/status"), ("POST", "/v1/server/admin/login"), ("GET", "/v1/server/test/clock"),
    ];
    for (m, p) in admin {
        let (c, v) = t.call(m, p, None, Some(json!({ "username": "x" }))).await;
        assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("unauthorized")), "{m} {p} without the code");
    }
    let id = tok.split_once('.').unwrap().0;
    let mut n = 0;
    for (m, p) in [("DELETE", format!("/v1/server/accounts/{id}")), ("POST", format!("/v1/server/accounts/{id}/lock")), ("POST", format!("/v1/server/accounts/{id}/disable")),
        ("GET", format!("/v1/server/accounts/{id}/devices")), ("POST", format!("/v1/server/accounts/{id}/revoke-devices")), ("POST", "/v1/server/admin/password".into())] {
        n += 1; // a wrong token counts against its address, so each probe comes from its own
        assert_eq!(t.call(m, &p, None, Some(json!({}))).await.0, StatusCode::UNAUTHORIZED, "{m} {p} without the code");
        assert_eq!(t.send(Some(&format!("198.51.100.{}", 100 + n)), m, &p, Some(&tok), Some(json!({}))).await.0, StatusCode::UNAUTHORIZED, "{m} {p} with an account token");
    }
    // The code alone is still not enough for an admin route.
    let r = t.router.clone().oneshot(Request::builder().uri("/v1/server/accounts").header("host", "127.0.0.1:9999").header("authorization", format!("Bearer {}", t.server)).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("GET", "/v1/health", None, None).await.0, StatusCode::OK, "health is unchanged");

    // The Host and Origin gate is still on the code-free routes.
    let body = json!({ "username": "frank", "passphrase": "frank recovered this phrase" }).to_string();
    for (host, origin) in [("evil.example", None), ("127.0.0.1:9999", Some("https://evil.example"))] {
        let mut r = Request::builder().method("POST").uri("/v1/server/login").header("host", host).header("content-type", "application/json");
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        let resp = t.router.clone().oneshot(r.body(Body::from(body.clone())).unwrap()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{host} {origin:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_tries_without_the_server_code_are_slowed_down_and_never_say_which_names_exist() {
    let t = T::new("guess");
    t.make("gina", "gina has a long phrase").await;
    let (_, inv) = t.srv("/v1/server/accounts", json!({ "username": "hank" })).await; // invited, not set up
    let hank_code = inv["invite_code"].as_str().unwrap().to_string();
    let (ivy, _) = t.make("ivy", "ivy has a long phrase").await;
    assert_eq!(t.srv(&format!("/v1/server/accounts/{}/disable", ivy.split_once('.').unwrap().0), json!({})).await.0, StatusCode::OK);

    // An unknown name, a wrong passphrase, an account not set up and a switched-off one: one answer, one status.
    let mut answers = vec![];
    for (n, user) in ["nobody", "gina", "hank", "ivy"].into_iter().enumerate() {
        let (c, v) = t.anon(&format!("198.51.100.{}", 10 + n), "/v1/server/login", json!({ "username": user, "passphrase": "some other long phrase" })).await;
        answers.push((c, v["error"]["code"].clone(), v["error"]["message"].clone()));
    }
    assert!(answers.iter().all(|a| *a == answers[0]), "login must not tell names apart: {answers:?}");
    assert_eq!((answers[0].0, answers[0].2.as_str()), (StatusCode::UNAUTHORIZED, Some("wrong username or passphrase")));
    // Only the right passphrase learns that the account is off.
    let (c, v) = t.anon("198.51.100.14", "/v1/server/login", json!({ "username": "ivy", "passphrase": "ivy has a long phrase" })).await;
    assert_eq!((c, v["error"]["message"].as_str()), (StatusCode::UNAUTHORIZED, Some("this account is switched off")));

    // Sign-up, confirm, recover and passphrase change say the same for a name that exists and one that does not.
    let probes: [(&str, Value, Value); 4] = [
        ("/v1/server/signup", json!({ "username": "nobody", "passphrase": "a long enough phrase", "invite_code": "AAAA-BBBB-CCCC" }), json!({ "username": "gina", "passphrase": "a long enough phrase", "invite_code": "AAAA-BBBB-CCCC" })),
        ("/v1/server/signup/confirm", json!({ "username": "nobody", "passphrase": "a long enough phrase", "tail": "AAAAAAAA" }), json!({ "username": "hank", "passphrase": "a long enough phrase", "tail": "AAAAAAAA" })),
        ("/v1/server/recover", json!({ "username": "nobody", "recovery_key": "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA", "new_passphrase": "a long enough phrase" }), json!({ "username": "gina", "recovery_key": "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA", "new_passphrase": "a long enough phrase" })),
        ("/v1/server/passphrase", json!({ "username": "nobody", "old": "a wrong old phrase", "new": "a long enough phrase" }), json!({ "username": "gina", "old": "a wrong old phrase", "new": "a long enough phrase" })),
    ];
    for (n, (path, unknown, known)) in probes.into_iter().enumerate() {
        let a = t.anon(&format!("198.51.100.{}", 20 + n * 2), path, unknown).await;
        let b = t.anon(&format!("198.51.100.{}", 21 + n * 2), path, known).await;
        assert_eq!(a.0, b.0, "{path}: {} vs {}", a.1, b.1);
        assert_eq!(a.1["error"]["message"], b.1["error"]["message"], "{path} must not tell names apart");
    }
    // A switched-off or not-yet-set-up name gets the same sign-up answer as one that never existed.
    let (c, v) = t.anon("198.51.100.40", "/v1/server/signup", json!({ "username": "ivy", "passphrase": "a long enough phrase", "invite_code": "AAAA-BBBB-CCCC" })).await;
    let (c2, v2) = t.anon("198.51.100.41", "/v1/server/signup", json!({ "username": "nobody", "passphrase": "a long enough phrase", "invite_code": "AAAA-BBBB-CCCC" })).await;
    assert_eq!((c, &v["error"]["message"]), (c2, &v2["error"]["message"]));

    // Guessing an invite code is a wrong try: five from one address lock it, even for the right code.
    let guesser = "203.0.113.50";
    for n in 0..5 {
        let (c, _) = t.anon(guesser, "/v1/server/signup", json!({ "username": "hank", "passphrase": "hank has a long phrase", "invite_code": format!("AAAA-BBBB-CC{n}D") })).await;
        assert_eq!(c, StatusCode::BAD_REQUEST);
    }
    let (c, v) = t.anon(guesser, "/v1/server/signup", json!({ "username": "hank", "passphrase": "hank has a long phrase", "invite_code": hank_code })).await;
    assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited")), "{v}");
    assert!(t.hub.blocked_for(guesser).is_some());
    // Somebody else with the right code is not held up by that.
    assert_eq!(t.anon("198.51.100.51", "/v1/server/signup", json!({ "username": "hank", "passphrase": "hank has a long phrase", "invite_code": hank_code })).await.0, StatusCode::OK);

    // Trying many different names does not get round the limit: it counts the address, not just the name. Wrong recovery
    // keys are the cheap way to do it (no slow key work).
    let spray = "203.0.113.60";
    for n in 0..5 {
        let (c, _) = t.anon(spray, "/v1/server/recover", json!({ "username": format!("name{n}"), "recovery_key": "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA", "new_passphrase": "a long enough phrase" })).await;
        assert_eq!(c, StatusCode::BAD_REQUEST);
    }
    let (c, h, v) = t.send(Some(spray), "POST", "/v1/server/login", None, Some(json!({ "username": "gina", "passphrase": "gina has a long phrase" }))).await;
    assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited")), "{v}");
    assert!(h.get("retry-after").and_then(|x| x.to_str().ok()).and_then(|x| x.parse::<i64>().ok()).is_some_and(|s| (1..=30).contains(&s)), "{h:?}");
    // The admin routes are shut to that address too, and the right person on another address still signs in.
    assert_eq!(t.send(Some(spray), "GET", "/v1/server/accounts", Some(&t.server), None).await.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(t.anon("198.51.100.61", "/v1/server/login", json!({ "username": "gina", "passphrase": "gina has a long phrase" })).await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn devices_list_kinds_and_signing_one_out() {
    let t = T::new("devices");
    let (first, _) = t.make("joe", "joe has a long phrase").await; // confirmed with no kind: a browser
    let login = |kind: Option<&str>, label: &str, enroll: bool| {
        let mut b = json!({ "username": "joe", "passphrase": "joe has a long phrase", "label": label, "enroll": enroll });
        if let Some(k) = kind {
            b["kind"] = k.into();
        }
        t.srv("/v1/server/login", b)
    };

    // The kind is checked: only the three names, a missing one means browser, case does not matter.
    for bad in ["toaster", "phone", "android; drop"] {
        let (c, v) = login(Some(bad), "x", false).await;
        assert_eq!(c, StatusCode::BAD_REQUEST, "{bad}");
        assert!(v["error"]["message"].as_str().unwrap().contains("android, desktop, browser"), "{v}");
    }
    assert_eq!(t.srv("/v1/server/login", json!({ "username": "joe", "passphrase": "joe has a long phrase", "kind": 7 })).await.0, StatusCode::BAD_REQUEST);
    let (c, v) = login(Some("Android"), "Pixel", true).await;
    assert_eq!((c, v["kind"].as_str()), (StatusCode::OK, Some("android")), "{v}");
    let (pixel, pixel_id, pixel_key) = (v["token"].as_str().unwrap().to_string(), v["device_id"].as_str().unwrap().to_string(), v["device"]["key"].as_str().unwrap().to_string());
    assert_eq!(v["device"]["id"], pixel_id.as_str());
    let (c, v) = login(Some("desktop"), "Laptop", false).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    assert!(v["device"].is_null() && v["device_id"].is_string(), "a session that is not remembered has no device key: {v}");
    let (laptop, laptop_id) = (v["token"].as_str().unwrap().to_string(), v["device_id"].as_str().unwrap().to_string());
    let (c, v) = login(None, "", false).await;
    assert_eq!((c, v["kind"].as_str()), (StatusCode::OK, Some("browser")), "{v}");
    // The sign-up confirmation takes a kind too, and refuses a bad one before anything else.
    let (_, inv) = t.srv("/v1/server/accounts", json!({ "username": "kay" })).await;
    let (_, v) = t.anon("198.51.100.2", "/v1/server/signup", json!({ "username": "kay", "passphrase": "kay has a long phrase", "invite_code": inv["invite_code"] })).await;
    let tail = tail_of(v["recovery_key"].as_str().unwrap());
    let confirm = |kind: &str| t.anon("198.51.100.2", "/v1/server/signup/confirm", json!({ "username": "kay", "passphrase": "kay has a long phrase", "tail": tail, "kind": kind }));
    assert_eq!(confirm("toaster").await.0, StatusCode::BAD_REQUEST);
    let (c, v) = confirm("android").await;
    assert_eq!((c, v["kind"].as_str()), (StatusCode::OK, Some("android")), "{v}");
    let kay = v["token"].as_str().unwrap().to_string();

    // GET /v1/devices: this account's devices, each with id, label, kind, last_seen, current.
    assert_eq!(t.call("GET", "/v1/devices", None, None).await.0, StatusCode::UNAUTHORIZED);
    let (c, list) = t.call("GET", "/v1/devices", Some(&pixel), None).await;
    assert_eq!(c, StatusCode::OK, "{list}");
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 4, "the confirmation, Pixel, Laptop and the unnamed sign-in: {list}");
    for d in items {
        let mut keys: Vec<&str> = d.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        keys.sort();
        assert_eq!(keys, ["current", "id", "kind", "label", "last_seen"], "{d}");
        assert!(d["last_seen"].as_str().is_some_and(|s| s.starts_with("20")), "{d}");
    }
    let current: Vec<&Value> = items.iter().filter(|d| d["current"] == true).collect();
    assert_eq!((current.len(), current[0]["id"].as_str(), current[0]["label"].as_str(), current[0]["kind"].as_str()), (1, Some(pixel_id.as_str()), Some("Pixel"), Some("android")));
    let kind_of = |id: &str| items.iter().find(|d| d["id"] == id).map(|d| d["kind"].as_str().unwrap().to_string());
    assert_eq!(kind_of(&laptop_id).as_deref(), Some("desktop"));
    assert_eq!(items.iter().filter(|d| d["kind"] == "browser").count(), 2);
    // The same list from the Laptop: now the Laptop is the current one.
    let (_, from_laptop) = t.call("GET", "/v1/devices", Some(&laptop), None).await;
    assert_eq!(from_laptop["items"].as_array().unwrap().iter().filter(|d| d["current"] == true).map(|d| d["id"].as_str().unwrap()).collect::<Vec<_>>(), [laptop_id.as_str()]);
    // The first sign-in (made before any device was named) is still there as a browser.
    assert_eq!(t.call("GET", "/v1/devices", Some(&first), None).await.0, StatusCode::OK);

    // One account never sees, or signs out, another account's devices.
    let (_, kays) = t.call("GET", "/v1/devices", Some(&kay), None).await;
    let kay_ids: Vec<&str> = kays["items"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap()).collect();
    assert_eq!(kay_ids.len(), 1, "{kays}");
    assert!(!kay_ids.contains(&pixel_id.as_str()) && !items.iter().any(|d| kay_ids.contains(&d["id"].as_str().unwrap())));
    let (c, v) = t.call("DELETE", &format!("/v1/devices/{pixel_id}"), Some(&kay), None).await;
    assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{v}");
    assert_eq!(t.call("GET", "/v1/threads", Some(&pixel), None).await.0, StatusCode::OK, "joe's Pixel was not touched");
    assert_eq!(t.call("DELETE", "/v1/devices/nope", Some(&kay), None).await.0, StatusCode::NOT_FOUND);

    // Signing out: not the device making the call; any other of your own.
    let (c, v) = t.call("DELETE", &format!("/v1/devices/{pixel_id}"), Some(&pixel), None).await;
    assert_eq!((c, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("current_device")), "{v}");
    assert_eq!(t.call("GET", "/v1/threads", Some(&pixel), None).await.0, StatusCode::OK);
    let (c, v) = t.call("DELETE", &format!("/v1/devices/{laptop_id}"), Some(&pixel), None).await;
    assert_eq!((c, v["revoked"].as_str(), v["signed_out"].as_bool()), (StatusCode::OK, Some(laptop_id.as_str()), Some(true)), "{v}");
    assert_eq!(t.call("GET", "/v1/devices", Some(&laptop), None).await.0, StatusCode::UNAUTHORIZED, "the Laptop's sign-in ended");
    let (_, after) = t.call("GET", "/v1/devices", Some(&pixel), None).await;
    assert!(!after["items"].as_array().unwrap().iter().any(|d| d["id"] == laptop_id.as_str()) && after["items"].as_array().unwrap().len() == 3, "{after}");
    assert_eq!(t.call("DELETE", &format!("/v1/devices/{laptop_id}"), Some(&pixel), None).await.0, StatusCode::NOT_FOUND, "already gone");
    // A remembered phone signed out from another device can no longer unlock the account.
    let (_, v) = login(Some("android"), "Tablet", true).await;
    let (tablet_id, tablet_key) = (v["device_id"].as_str().unwrap().to_string(), v["device"]["key"].as_str().unwrap().to_string());
    assert_eq!(t.call("DELETE", &format!("/v1/devices/{tablet_id}"), Some(&pixel), None).await.0, StatusCode::OK);
    assert_eq!(t.anon("198.51.100.3", "/v1/server/unlock", json!({ "device_id": tablet_id, "key": tablet_key })).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.anon("198.51.100.3", "/v1/server/unlock", json!({ "device_id": pixel_id, "key": pixel_key })).await.0, StatusCode::OK, "the Pixel still unlocks");

    // Odd calls: wrong method, a deeper path, and a token that is not an owner or client token.
    assert_eq!(t.call("POST", "/v1/devices", Some(&pixel), Some(json!({}))).await.0, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(t.call("GET", "/v1/devices/a/b", Some(&pixel), None).await.0, StatusCode::NOT_FOUND);
    let (_, made) = t.call("POST", "/v1/tokens", Some(&pixel), Some(json!({ "scope": "device", "label": "recorder" }))).await;
    let rec = made["token"].as_str().unwrap().to_string();
    assert_eq!(t.call("GET", "/v1/devices", Some(&rec), None).await.0, StatusCode::FORBIDDEN, "a recorder token may not list devices");
    // The admin's list still works and carries the new fields.
    let id = pixel.split_once('.').unwrap().0;
    let (_, adm) = t.call("GET", &format!("/v1/server/accounts/{id}/devices"), Some(&t.server), None).await;
    assert!(adm["items"].as_array().unwrap().iter().any(|d| d["id"] == pixel_id.as_str() && d["kind"] == "android" && d["remembered"] == true), "{adm}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_devices_last_seen_moves_with_requests_but_is_written_at_most_once_a_minute() {
    let t = T::new("presence");
    t.make("lee", "lee has a long phrase").await;
    let (_, v) = t.srv("/v1/server/login", json!({ "username": "lee", "passphrase": "lee has a long phrase", "label": "Pixel", "kind": "android" })).await;
    let (tok, did) = (v["token"].as_str().unwrap().to_string(), v["device_id"].as_str().unwrap().to_string());
    let long_ago = "2000-01-01T00:00:00Z";
    let set_seen = || {
        let c = agent_core::db::open_server(&t.dir.join("server.db")).unwrap();
        c.execute("UPDATE devices SET last_seen = ?1 WHERE id = ?2", [long_ago, did.as_str()]).unwrap();
    };
    let seen = |list: &Value| list["items"].as_array().unwrap().iter().find(|d| d["id"] == did.as_str()).unwrap()["last_seen"].as_str().unwrap().to_string();
    set_seen();
    // The first request after sign-in writes it (and the list already shows the new time).
    let (_, list) = t.call("GET", "/v1/devices", Some(&tok), None).await;
    assert_ne!(seen(&list), long_ago, "{list}");
    // The next ones, inside the minute, do not write again: put the old time back and it stays.
    set_seen();
    for _ in 0..3 {
        t.call("GET", "/v1/threads", Some(&tok), None).await;
    }
    let (_, list) = t.call("GET", "/v1/devices", Some(&tok), None).await;
    assert_eq!(seen(&list), long_ago, "throttled: no database write inside a minute");
    // A wrong secret writes nothing and never counts as the device.
    let id = tok.split_once('.').unwrap().0;
    assert_eq!(t.call("GET", "/v1/threads", Some(&format!("{id}.nope")), None).await.0, StatusCode::UNAUTHORIZED);
    let (_, list) = t.call("GET", "/v1/devices", Some(&tok), None).await;
    assert_eq!(seen(&list), long_ago);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_signs_in_again_with_its_id_stays_one_device() {
    let t = T::new("deviceuid");
    t.make("ola", "ola has a long phrase").await;
    let login = |uid: Value| t.srv("/v1/server/login", json!({ "username": "ola", "passphrase": "ola has a long phrase", "label": "Pixel 8 (app)", "kind": "android", "enroll": true, "device_uid": uid }));
    // A bad id is refused before the passphrase is checked, so it says nothing about the account.
    for bad in [json!("short"), json!("not ok because of spaces"), json!(7)] {
        let (c, v) = login(bad.clone()).await;
        assert_eq!(c, StatusCode::BAD_REQUEST, "{bad}");
        assert!(v["error"]["message"].as_str().unwrap().contains("device_uid"), "{v}");
    }
    let uid = json!("0123456789abcdef0123456789abcdef");
    let (c, first) = login(uid.clone()).await;
    assert_eq!(c, StatusCode::OK, "{first}");
    assert_eq!(first["same_device"], false);
    let (tok1, did) = (first["token"].as_str().unwrap().to_string(), first["device_id"].as_str().unwrap().to_string());
    // Signed in again on the same phone (the old sign-in was lost): the same device, and the old sign-in ends.
    let (c, again) = login(uid).await;
    assert_eq!(c, StatusCode::OK, "{again}");
    assert_eq!((again["device_id"].as_str(), again["same_device"].as_bool()), (Some(did.as_str()), Some(true)), "{again}");
    let tok2 = again["token"].as_str().unwrap().to_string();
    assert_eq!(t.call("GET", "/v1/threads", Some(&tok1), None).await.0, StatusCode::UNAUTHORIZED, "the old sign-in ended");
    let (_, list) = t.call("GET", "/v1/devices", Some(&tok2), None).await;
    let phones: Vec<&Value> = list["items"].as_array().unwrap().iter().filter(|d| d["kind"] == "android").collect();
    assert_eq!(phones.len(), 1, "one phone shows once: {list}");
    assert_eq!((phones[0]["id"].as_str(), phones[0]["current"].as_bool()), (Some(did.as_str()), Some(true)));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_kiro_tool_door_is_on_the_front_door_and_wants_a_session_secret() {
    let t = T::new("mcpdoor");
    let (tok, _) = t.make("vic", "vic has a long phrase").await;
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    assert_eq!(t.call("POST", "/v1/mcp", None, Some(body.clone())).await.0, StatusCode::UNAUTHORIZED, "no secret");
    assert_eq!(t.call("POST", "/v1/mcp", Some(&tok), Some(body.clone())).await.0, StatusCode::UNAUTHORIZED, "an account token is not a Kiro session secret");
    assert_eq!(t.call("POST", "/v1/mcp", Some(&"b".repeat(64)), Some(body.clone())).await.0, StatusCode::NOT_FOUND, "no such session");
    // A live session's secret works here, before any account routing, and lists that session's tools only.
    let (tx, _rx) = std::sync::mpsc::channel();
    let secret = agent_core::mcp::open(vec![json!({ "name": "notify", "description": "d", "inputSchema": { "type": "object" } })], tx);
    let (c, v) = t.call("POST", "/v1/mcp", Some(&secret), Some(body)).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    assert_eq!(v["result"]["tools"][0]["name"], "notify");
    agent_core::mcp::close(&secret);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_request_from_an_account_is_decided_in_the_admin_dashboard() {
    let t = T::new("skillreq");
    let (tok, _) = t.make("ann", "a long enough passphrase").await;
    let acct = tok.split('.').next().unwrap().to_string();
    let url = "https://raw.githubusercontent.com/Zack-XS/AssistX/production/market/skills/packing-list/SKILL.md";
    let md = "---\nname: packing-list\ndescription: Packs bags.\n---\nMake a list.\n";
    let sha = agent_core::skill_pack::bundle_hash(&[("SKILL.md".to_string(), md.as_bytes().to_vec())]);
    t.hub.app_of(&acct).unwrap().skill_fake.lock().unwrap().insert(url.into(), md.as_bytes().to_vec());
    // The account asks; it cannot install or approve, whatever its token scope.
    let (c, v) = t.call("POST", "/v1/skills/requests", Some(&tok), Some(json!({ "url": url, "sha256": sha, "name": "packing-list" }))).await;
    assert_eq!(c, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert_eq!(t.call("POST", "/v1/skills/import", Some(&tok), Some(json!({ "skill_md": md }))).await.0, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &format!("/v1/skills/requests/{id}/approve"), Some(&tok), Some(json!({}))).await.0, StatusCode::FORBIDDEN);
    // The admin dashboard lists it and approves it; no admin session, no access.
    let (c, v) = t.call("GET", "/v1/server/admin/skill-requests", Some(&t.server), None).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    assert_eq!((v["items"][0]["username"].as_str().unwrap(), v["items"][0]["account"].as_str().unwrap()), ("ann", acct.as_str()));
    let (c, v) = t.srv("/v1/server/admin/skill-requests/approve", json!({ "account": acct, "id": id })).await;
    assert_eq!(c, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "approved");
    let app = t.hub.app_of(&acct).unwrap();
    assert!(agent_core::skills::loaded_text(&app, "packing-list").is_ok(), "installed in that account");
    let (_, v) = t.call("GET", "/v1/skills/requests", Some(&tok), None).await;
    assert_eq!(v["requests"][0]["status"], "approved");
    assert!(t.call("GET", "/v1/server/admin/skill-requests", Some(&t.server), None).await.1["items"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_speaker_fetches_a_shared_sound_through_the_front_door_without_a_token() {
    // With accounts on, the front door hands /v1/cast/media/{key} on itself. It answered 500 once; now:
    let t = T::new("castmedia");
    let key = agent_core::cast::share_bytes(b"ID3 a sound".to_vec(), "audio/mpeg", 60);
    let req = |path: String, host: &str| Request::builder().uri(path).header("host", host).header("range", "bytes=0-2").body(Body::empty()).unwrap();
    let r = t.router.clone().oneshot(req(agent_core::cast::media_path(&key), "127.0.0.1:9999")).await.unwrap();
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT, "no token needed: the key is the permission");
    assert_eq!(to_bytes(r.into_body(), 1024).await.unwrap().as_ref(), b"ID3");
    for (path, host, want) in [
        (agent_core::cast::media_path(&"0".repeat(32)), "127.0.0.1:9999", StatusCode::NOT_FOUND),
        ("/v1/cast/media/short".to_string(), "127.0.0.1:9999", StatusCode::NOT_FOUND),
        (agent_core::cast::media_path(&key), "evil.example:9999", StatusCode::FORBIDDEN),
    ] {
        assert_eq!(t.router.clone().oneshot(req(path.clone(), host)).await.unwrap().status(), want, "{path} {host}");
    }
    // The rest of the speaker routes still need an account token.
    assert_eq!(t.call("GET", "/v1/speakers", None, None).await.0, StatusCode::UNAUTHORIZED);
}
