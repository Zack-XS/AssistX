//! Kiro over ACP (src/acp.rs) with native tool calls through the turn's MCP server (src/mcp.rs), against a fake Kiro:
//! the fake speaks the same session/prompt protocol and calls tools over real HTTP on `/v1/mcp`, so the engine, the
//! gate, the MCP endpoint and the adapter all run as they do with the real `kiro-cli acp`.

use agent_core::acp::{Event, KiroAcp, Wire};
use agent_core::auth::{self, Scope};
use agent_core::config::{Config, Limits, ModelConfig};
use agent_core::db::Db;
use agent_core::{App, api};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

type Script = Box<dyn Fn(&Ctx, &Value) + Send + Sync>;

/// Plain HTTP/1.1 (the crate's HTTP client is built without JSON helpers): (status, head, body bytes).
fn http(url_or_port: &str, method: &str, path: &str, headers: &[(&str, String)], body: Option<&Value>) -> (u16, String, Vec<u8>) {
    use std::io::{Read, Write};
    let port: u16 = url_or_port.rsplit(':').next().unwrap().split('/').next().unwrap().parse().unwrap();
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() {
        req.push_str("Content-Type: application/json\r\n");
    }
    req.push_str("\r\n");
    req.push_str(&body);
    s.write_all(req.as_bytes()).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(out.len());
    let head = String::from_utf8_lossy(&out[..split]).to_string();
    let mut rest = out.get(split + 4..).unwrap_or(&[]).to_vec();
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        let mut plain = Vec::new();
        let mut i = 0;
        while let Some(nl) = rest[i..].windows(2).position(|w| w == b"\r\n") {
            let n = usize::from_str_radix(String::from_utf8_lossy(&rest[i..i + nl]).trim(), 16).unwrap_or(0);
            if n == 0 { break; }
            plain.extend_from_slice(&rest[i + nl + 2..i + nl + 2 + n]);
            i += nl + 2 + n + 2;
        }
        rest = plain;
    }
    let status = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (status, head, rest)
}

fn mcp(url: &str, secret: &str, body: &Value) -> (u16, Value) {
    let (code, _, b) = http(url, "POST", "/v1/mcp", &[("Authorization", format!("Bearer {secret}"))], Some(body));
    (code, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

/// What one prompt of the fake model does.
struct Ctx {
    url: String,
    secret: String,
    tx: mpsc::Sender<Event>,
}

impl Ctx {
    fn say(&self, t: &str) {
        let _ = self.tx.send(Event::Update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": t } })));
    }
    /// A native tool call over MCP: the result's content parts.
    fn call(&self, name: &str, args: Value) -> Vec<Value> {
        let _ = self.tx.send(Event::Update(json!({ "sessionUpdate": "tool_call", "title": format!("@assistx/{name}"), "status": "pending" })));
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": args } });
        let (_, v) = mcp(&self.url, &self.secret, &body);
        v["result"]["content"].as_array().cloned().unwrap_or_default()
    }
    fn list(&self) -> Vec<Value> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
        let (_, v) = mcp(&self.url, &self.secret, &body);
        v["result"]["tools"].as_array().cloned().unwrap_or_default()
    }
}

#[derive(Default)]
struct FakeKiro {
    url: Mutex<String>,
    scripts: Mutex<Vec<Script>>,
    /// session id -> (its MCP secret, its update channel)
    sessions: Mutex<HashMap<String, (String, Option<mpsc::Sender<Event>>)>>,
    /// Every prompt as it came: (session, the prompt's content blocks).
    prompts: Mutex<Vec<(String, Value)>>,
    /// Methods called, in order.
    calls: Mutex<Vec<String>>,
    images: bool,
}

impl Wire for FakeKiro {
    fn request(&self, method: &str, params: Value, _timeout: Duration) -> Result<Value, String> {
        self.calls.lock().unwrap().push(method.to_string());
        match method {
            "session/new" => {
                let n = self.sessions.lock().unwrap().len() + 1;
                let sid = format!("sess_{n}");
                let auth = params["mcpServers"][0]["headers"][0]["value"].as_str().unwrap_or("").trim_start_matches("Bearer ").to_string();
                assert_eq!(params["mcpServers"][0]["type"], "http");
                assert_eq!(params["_meta"]["kiro"]["modeId"], "assistx");
                self.sessions.lock().unwrap().insert(sid.clone(), (auth, None));
                Ok(json!({ "sessionId": sid }))
            }
            _ => Ok(json!({})),
        }
    }

    fn prompt(&self, params: Value, tx: mpsc::Sender<Event>) -> Result<(), String> {
        let sid = params["sessionId"].as_str().unwrap().to_string();
        self.prompts.lock().unwrap().push((sid.clone(), params["prompt"].clone()));
        let secret = self.sessions.lock().unwrap().get(&sid).map(|s| s.0.clone()).unwrap();
        let script = if self.scripts.lock().unwrap().is_empty() { None } else { Some(self.scripts.lock().unwrap().remove(0)) };
        let ctx = Ctx { url: self.url.lock().unwrap().clone(), secret, tx: tx.clone() };
        let updates = self.sessions.lock().unwrap().get(&sid).and_then(|s| s.1.clone());
        std::thread::spawn(move || {
            let ctx = Ctx { tx: updates.unwrap_or(ctx.tx.clone()), ..ctx };
            if let Some(s) = script {
                s(&ctx, &params["prompt"]);
            } else {
                ctx.say("(no script)");
            }
            let _ = tx.send(Event::Done(json!({ "result": { "stopReason": "end_turn" } })));
        });
        Ok(())
    }

    fn subscribe(&self, session: &str, tx: mpsc::Sender<Event>) {
        if let Some(s) = self.sessions.lock().unwrap().get_mut(session) {
            s.1 = Some(tx);
        }
    }

    fn unsubscribe(&self, _session: &str) {}

    fn images(&self) -> bool {
        self.images
    }

    fn mcp_url(&self) -> String {
        self.url.lock().unwrap().clone()
    }
}

struct T {
    #[allow(dead_code)]
    app: Arc<App>,
    kiro: Arc<FakeKiro>,
    port: u16,
    owner: String,
    rt: tokio::runtime::Runtime,
}

fn boot(name: &str, model: &str, images: bool, scripts: Vec<Script>) -> T {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("acp-{name}-{}", agent_core::util::random_hex(4)));
    std::fs::create_dir_all(dir.join("files")).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut cfg = Config::from_env();
    cfg.port = port;
    cfg.bind = "127.0.0.1".into();
    cfg.allowed_hosts = vec![];
    cfg.data_dir = dir.clone();
    cfg.server_dir = dir.clone();
    cfg.plugins_dir = root.join("plugins");
    cfg.prompts_dir = root.join("prompts");
    cfg.model = ModelConfig { kind: "mock".into(), base_url: String::new(), name: "mock".into(), api_key: None };
    cfg.limits = Limits { approval_wait_secs: 5, ..Limits::default() };
    cfg.files_root = dir.join("files");
    cfg.term_cwd = dir.clone();
    cfg.timezone = "UTC".into();
    cfg.quiet_hours = None;
    cfg.dream_every_mins = 0;
    cfg.sandbox = "off".into();
    let kiro = Arc::new(FakeKiro { images, ..Default::default() });
    *kiro.url.lock().unwrap() = format!("http://127.0.0.1:{port}/v1/mcp");
    *kiro.scripts.lock().unwrap() = scripts;
    let adapter = Arc::new(KiroAcp::with_wire(kiro.clone(), Some(model.into())));
    let app = rt.block_on(async { App::new(cfg, Db::open_memory().unwrap(), adapter) });
    let (_, owner) = auth::create_token(&app.db, Scope::Owner, "test");
    let router = api::router(app.clone());
    rt.spawn(async move { axum::serve(listener, router).await.unwrap() });
    T { app, kiro, port, owner, rt }
}

impl T {
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (code, _, b) = http(&format!(":{}", self.port), method, path, &[("Authorization", format!("Bearer {}", self.owner))], body.as_ref());
        (code, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    fn say(&self, thread: &str, text: &str, attachments: Vec<String>) -> String {
        let (code, v) = self.call("POST", &format!("/v1/threads/{thread}/messages"), Some(json!({ "text": text, "attachments": attachments })));
        assert_eq!(code, 202, "{v}");
        v["turn_id"].as_str().or(v["turn"]["id"].as_str()).unwrap().to_string()
    }

    fn wait(&self, turn: &str, phone: impl Fn(&T)) -> Value {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let (_, t) = self.call("GET", &format!("/v1/turns/{turn}"), None);
            if ["done", "error", "cancelled"].contains(&t["status"].as_str().unwrap_or("")) {
                return t;
            }
            phone(self);
            assert!(Instant::now() < end, "turn did not finish: {t}");
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn thread(&self) -> String {
        self.call("POST", "/v1/threads", Some(json!({ "title": "t" }))).1["id"].as_str().unwrap().to_string()
    }

    fn messages(&self, thread: &str) -> Vec<Value> {
        self.call("GET", &format!("/v1/threads/{thread}/messages?limit=200"), None).1["items"].as_array().cloned().unwrap_or_default()
    }
}

fn script(f: impl Fn(&Ctx, &Value) + Send + Sync + 'static) -> Script {
    Box::new(f)
}

fn text_of(parts: &[Value]) -> String {
    parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_plugin_tool_is_called_natively_and_its_result_goes_back_to_the_model() {
    let seen = Arc::new(Mutex::new(String::new()));
    let s2 = seen.clone();
    let t = boot("native", "claude-haiku-5.5", true, vec![script(move |c, prompt| {
        // The first prompt is the whole instruction and chat; the tools are native.
        let p = prompt[0]["text"].as_str().unwrap_or("");
        assert!(p.starts_with("IDENTITY") && p.contains("=== INSTRUCTIONS ===") && p.contains("Add milk to my shopping list"), "{p}");
        assert!(!p.contains("<tool_call>"), "no text protocol");
        let tools = c.list();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(names.contains(&"lists__add_items") && names.contains(&"search_memory") && names.contains(&"scheduler__create_reminder"), "{names:?}");
        let rem = tools.iter().find(|t| t["name"] == "scheduler__create_reminder").unwrap();
        assert!(rem["description"].as_str().unwrap().contains("Example: create_reminder {\"text\":\"Call Sam\""), "{rem}");
        assert!(!names.iter().any(|n| n.ends_with("_undo") || n.starts_with("lists__undo")), "undo tools are not offered: {names:?}");
        let out = c.call("lists__add_items", json!({ "list": "shopping", "items": ["milk"] }));
        *s2.lock().unwrap() = text_of(&out);
        c.say("Added milk to your shopping list.");
    })]);
    let th = t.thread();
    let turn = t.say(&th, "Add milk to my shopping list", vec![]);
    let done = t.wait(&turn, |_| {});
    assert_eq!(done["status"], "done", "{done}");
    let result = seen.lock().unwrap().clone();
    assert!(result.contains("[core] RESULT: DONE"), "the engine ran it through the gate and wrote its verdict: {result}");
    // History holds an ordinary run_plugin_tool call with its result, and one reply.
    let msgs = t.messages(&th);
    let call = msgs.iter().find(|m| m["body"]["tool_calls"].is_array()).expect("the call is in history");
    let f = &call["body"]["tool_calls"][0]["function"];
    assert_eq!(f["name"], "run_plugin_tool");
    let args: Value = serde_json::from_str(f["arguments"].as_str().unwrap()).unwrap();
    assert_eq!((args["plugin"].as_str(), args["tool"].as_str()), (Some("lists"), Some("add_items")));
    assert!(msgs.iter().any(|m| m["role"] == "assistant" && m["body"]["content"] == "Added milk to your shopping list."), "{msgs:?}");
    let (_, lists) = t.call("GET", "/v1/lists", None);
    let id = lists["lists"][0]["id"].as_str().unwrap().to_string();
    let (_, list) = t.call("GET", &format!("/v1/lists/{id}"), None);
    assert!(list.to_string().contains("milk"), "{list}");
    // The turn's session is closed and deleted, and its MCP secret no longer works.
    let calls = t.kiro.calls.lock().unwrap().clone();
    let end = Instant::now() + Duration::from_secs(5);
    while !t.kiro.calls.lock().unwrap().iter().any(|c| c == "session/delete") && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(t.kiro.calls.lock().unwrap().iter().any(|c| c == "session/delete"), "{calls:?}");
    assert_eq!(t.kiro.prompts.lock().unwrap().len(), 1, "one prompt for the whole turn: the tool result went back to the waiting call");
    let secret = t.kiro.sessions.lock().unwrap().values().next().unwrap().0.clone();
    let (code, _) = mcp(&format!(":{}", t.port), &secret, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    assert_eq!(code, 404, "the ended session's secret is refused");
    let _ = &t.rt;
}

#[test]
fn the_mcp_door_wants_a_live_session_secret_and_no_account_token() {
    let t = boot("door", "claude-haiku-5.5", true, vec![]);
    let port = format!(":{}", t.port);
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    assert_eq!(http(&port, "POST", "/v1/mcp", &[], Some(&body)).0, 401, "no secret");
    assert_eq!(mcp(&port, &t.owner, &body).0, 401, "an account token is not a session secret");
    assert_eq!(mcp(&port, &"a".repeat(64), &body).0, 404, "unknown session");
    assert_eq!(http(&port, "GET", "/v1/mcp", &[], None).0, 405, "no event stream");
}

#[test]
fn a_nudge_after_a_silent_end_is_a_new_prompt_in_the_same_session() {
    let t = boot("nudge", "claude-haiku-5.5", true, vec![
        script(|_c, _p| { /* ends with no words */ }),
        script(|c, p| {
            assert!(p[0]["text"].as_str().unwrap_or("").contains("You have not written anything"), "{p}");
            c.say("Here you go.");
        }),
    ]);
    let th = t.thread();
    let turn = t.say(&th, "hello", vec![]);
    let done = t.wait(&turn, |_| {});
    assert_eq!(done["status"], "done", "{done}");
    let prompts = t.kiro.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0].0, prompts[1].0, "the same Kiro session");
    assert!(t.messages(&th).iter().any(|m| m["body"]["content"] == "Here you go."));
}

fn tiny_png() -> Vec<u8> {
    // 1x1 PNG.
    vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xDE, 0, 0, 0, 12, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82]
}

#[test]
fn a_picture_reaches_a_model_that_sees_and_is_named_in_words_for_one_that_does_not() {
    for (model, images, sees) in [("claude-haiku-5.5", true, true), ("amazon-ergo", true, false)] {
        let t = boot(&format!("pic-{model}"), model, images, vec![script(move |c, prompt| {
            let blocks = prompt.as_array().unwrap();
            let has_image = blocks.iter().any(|b| b["type"] == "image" && b["mimeType"] == "image/png");
            assert_eq!(has_image, sees, "{model}: {prompt}");
            let text = blocks[0]["text"].as_str().unwrap();
            assert!(text.contains("A picture the user shared"), "{text}");
            if !sees {
                assert!(text.contains("cannot see"), "{text}");
            }
            c.say("ok");
        })]);
        let (code, up) = t.call("POST", "/v1/attachments", Some(json!({ "data": agent_core::util::base64(&tiny_png()), "mime": "image/png", "name": "dot.png" })));
        assert_eq!(code, 201, "{up}");
        assert_eq!((up["mime"].as_str(), up["width"].as_i64()), (Some("image/png"), Some(1)), "{up}");
        let id = up["id"].as_str().unwrap().to_string();
        let th = t.thread();
        let turn = t.say(&th, "What is this?", vec![id.clone()]);
        assert_eq!(t.wait(&turn, |_| {})["status"], "done");
        // The picture is its own outside message, so the turn counts as having read outside content.
        let msgs = t.messages(&th);
        let pic = msgs.iter().find(|m| m["body"]["images"].is_array()).expect("picture message");
        assert_eq!(pic["trust"], "outside", "{pic}");
        // The page can show it again.
        let (code, head, bytes) = http(&format!(":{}", t.port), "GET", &format!("/v1/attachments/{id}"), &[("Authorization", format!("Bearer {}", t.owner))], None);
        assert_eq!(code, 200);
        assert!(head.to_ascii_lowercase().contains("content-type: image/png"), "{head}");
        assert_eq!(bytes, tiny_png());
    }
}

#[test]
fn attachments_are_checked_by_their_bytes() {
    let t = boot("attcheck", "claude-haiku-5.5", true, vec![]);
    let (code, v) = t.call("POST", "/v1/attachments", Some(json!({ "data": agent_core::util::base64(b"<svg onload=alert(1)>"), "mime": "image/svg+xml" })));
    assert_eq!(code, 400, "{v}");
    let (code, v) = t.call("POST", "/v1/attachments", Some(json!({ "data": agent_core::util::base64("notes: buy milk".as_bytes()), "mime": "text/plain", "name": "notes.txt" })));
    assert_eq!((code, v["mime"].as_str()), (201, Some("text/plain")), "{v}");
    let th = t.thread();
    let (code, v) = t.call("POST", &format!("/v1/threads/{th}/messages"), Some(json!({ "text": "hi", "attachments": ["att_nope"] })));
    assert_eq!(code, 400, "an unknown attachment is refused before the turn: {v}");
}

#[test]
fn the_screen_skill_brings_back_a_picture_of_the_phone_screen() {
    let got = Arc::new(Mutex::new(Vec::<Value>::new()));
    let g2 = got.clone();
    let t = boot("screen", "claude-haiku-5.5", true, vec![script(move |c, _p| {
        let out = c.call("screen__look", json!({ "reason": "to see your screen" }));
        *g2.lock().unwrap() = out;
        c.say("It is one dot.");
    })]);
    let th = t.thread();
    let turn = t.say(&th, "what's on my screen?", vec![]);
    // Play the phone: take the screenshot action and answer it with a picture.
    let answered = Arc::new(Mutex::new(false));
    let a2 = answered.clone();
    let done = t.wait(&turn, move |t| {
        if *a2.lock().unwrap() {
            return;
        }
        let (_, v) = t.call("GET", "/v1/phone/actions", None);
        if let Some(a) = v["items"].as_array().and_then(|i| i.iter().find(|a| a["tool"] == "screenshot").cloned()) {
            let (code, r) = t.call("POST", &format!("/v1/phone/actions/{}", a["id"].as_str().unwrap()), Some(json!({ "ok": true, "image": agent_core::util::base64(&tiny_png()), "mime": "image/png", "width": 1, "height": 1 })));
            assert_eq!(code, 200, "{r}");
            *a2.lock().unwrap() = true;
        }
    });
    assert_eq!(done["status"], "done", "{done}");
    let out = got.lock().unwrap().clone();
    assert!(out.iter().any(|p| p["type"] == "image" && p["mimeType"] == "image/png"), "the picture goes back to the model with the result: {out:?}");
    assert!(text_of(&out).contains("RESULT: DONE"), "{out:?}");
    let msgs = t.messages(&th);
    let result = msgs.iter().find(|m| m["role"] == "tool").unwrap();
    assert_eq!(result["trust"], "outside", "what the screen shows is outside content: {result}");
    assert!(result["body"]["images"].as_array().is_some_and(|a| a.len() == 1));
}

#[test]
fn the_screen_skill_says_so_when_the_model_cannot_see() {
    let got = Arc::new(Mutex::new(String::new()));
    let g2 = got.clone();
    let t = boot("blind", "amazon-ergo", true, vec![script(move |c, _p| {
        *g2.lock().unwrap() = text_of(&c.call("screen__look", json!({})));
        c.say("I cannot.");
    })]);
    let th = t.thread();
    let turn = t.say(&th, "what's on my screen?", vec![]);
    assert_eq!(t.wait(&turn, |_| {})["status"], "done");
    let out = got.lock().unwrap().clone();
    assert!(out.contains("FAILED") && out.contains("cannot see pictures"), "{out}");
    let (_, v) = t.call("GET", "/v1/phone/actions", None);
    assert!(v["items"].as_array().is_none_or(|i| i.is_empty()), "nothing was asked of the phone");
}

/// The real `kiro-cli acp` (needs a login and spends a little Kiro credit): one native tool call.
#[test]
#[ignore]
fn real_kiro_calls_a_tool_natively() {
    agent_core::acp::set_mcp_base("127.0.0.1", 0);
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    agent_core::acp::set_mcp_base("127.0.0.1", port);
    rt.spawn(async move { axum::serve(listener, agent_core::mcp::routes()).await.unwrap() });
    let a = KiroAcp::start(Some("claude-haiku-5.5".into())).expect("kiro-cli acp");
    let req = agent_core::model::Request {
        system: "You help with lists.".into(),
        messages: vec![json!({ "role": "user", "content": "Add milk to the shopping list." })],
        plugin_tools: vec![json!({ "type": "function", "function": { "name": "lists__add_items", "description": "Add items to a list.", "parameters": { "type": "object", "properties": { "list": { "type": "string" }, "items": { "type": "array", "items": { "type": "string" } } }, "required": ["list", "items"] } } })],
        turn: "real-kiro-test".into(),
        ..Default::default()
    };
    use agent_core::model::Adapter;
    let r = a.chat(&req).unwrap();
    assert_eq!(r.tool_calls.len(), 1, "{r:?}");
    assert_eq!(r.tool_calls[0].name, "run_plugin_tool");
    assert_eq!(r.tool_calls[0].args["tool"], "add_items");
    agent_core::acp::end_turn("real-kiro-test");
}
