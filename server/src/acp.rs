//! Kiro over ACP (the Agent Client Protocol): one long-lived `kiro-cli acp` process for the whole server, one Kiro
//! session per turn, and the turn's tools given to Kiro as a native MCP server (src/mcp.rs).
//!
//! Why: the older adapter (src/kiro.rs) starts a new `kiro-cli chat` for every model step and has the model write
//! tool calls as `<tool_call>` text, which models get wrong (wrong argument names, calls as plain lines, narration)
//! and which costs seconds per step. Here the model calls tools the way it was trained to, the session keeps its
//! context between steps, and images can be sent (ACP prompt images, MCP image results).
//!
//! How a turn maps: the engine's first step starts a session and its prompt (the system prompt and the chat as one
//! text, images as image blocks). When Kiro calls a tool, the call comes in over MCP and this step returns it to the
//! engine as an ordinary tool call; Kiro waits. The engine runs it through the Safety Gate as always and asks for the
//! next step; that step answers the waiting call with the tool result (and anything newly loaded), and waits again.
//! The step that ends with Kiro's prompt finished, and no call waiting, is the reply. `end_turn` closes the session
//! (Kiro keeps no copy: it is deleted) and its MCP secret.
//!
//! Kiro's own tools are not offered: the `assistx` agent lists only `@assistx`, and any permission Kiro asks for a
//! tool that is not ours is refused. `AGENT_KIRO_TRANSPORT=cli` keeps the older adapter; when `kiro-cli acp` cannot
//! start, or cannot take an MCP server over HTTP, the older adapter is used and the log says why.

use crate::mcp;
use crate::model::{Adapter, Reply, Request, ToolCall};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// What a turn's session hears: Kiro's updates, tool calls coming in over MCP, the end of a prompt, or the end of all.
pub enum Event {
    /// A `session/update` notification from Kiro.
    Update(Value),
    /// The model called one of the turn's tools.
    Call(mcp::Call),
    /// Kiro's answer to `session/prompt` (`{result: {stopReason}}` or `{error}`).
    Done(Value),
    /// The process stopped or the turn ended.
    Gone(String),
}

/// The line between AssistX and Kiro: requests, one running prompt per session, and its updates.
pub trait Wire: Send + Sync {
    fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String>;
    /// Start `session/prompt`; its answer arrives later on `tx` as `Event::Done`.
    fn prompt(&self, params: Value, tx: mpsc::Sender<Event>) -> Result<(), String>;
    /// Updates for `session` go to `tx` from now on.
    fn subscribe(&self, session: &str, tx: mpsc::Sender<Event>);
    fn unsubscribe(&self, session: &str);
    /// Can prompts carry images?
    fn images(&self) -> bool;
    /// The address Kiro uses to reach this server's `/v1/mcp`.
    fn mcp_url(&self) -> String;
}

// ---------------- the kiro-cli acp process ----------------

struct Proc {
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    pending: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    sessions: Mutex<HashMap<String, mpsc::Sender<Event>>>,
    next: AtomicU64,
    dead: AtomicBool,
    image: AtomicBool,
}

impl Proc {
    fn write(&self, v: &Value) -> Result<(), String> {
        let mut s = self.stdin.lock().unwrap();
        let mut line = v.to_string();
        line.push('\n');
        s.write_all(line.as_bytes()).and_then(|_| s.flush()).map_err(|e| {
            self.dead.store(true, Ordering::SeqCst);
            format!("kiro-cli acp stopped taking requests: {e}")
        })
    }

    fn send(&self, method: &str, params: Value) -> Result<(u64, mpsc::Receiver<Value>), String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, tx);
        if let Err(e) = self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })) {
            self.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        Ok((id, rx))
    }

    fn respond(&self, id: &Value, result: Value) {
        let _ = self.write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn refuse(&self, id: &Value, message: &str) {
        let _ = self.write(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": message } }));
    }

    /// One line from Kiro: an answer to one of our requests, an update for a session, or a request to us.
    fn route(&self, line: &str) {
        let Ok(m) = serde_json::from_str::<Value>(line.trim()) else { return }; // not JSON: ignored
        let method = m["method"].as_str();
        match (method, m.get("id")) {
            (None, Some(id)) => {
                if let Some(tx) = id.as_u64().and_then(|i| self.pending.lock().unwrap().remove(&i)) {
                    let _ = tx.send(m);
                }
            }
            (Some("session/update"), _) => {
                let sid = m["params"]["sessionId"].as_str().unwrap_or("");
                if let Some(tx) = self.sessions.lock().unwrap().get(sid) {
                    let _ = tx.send(Event::Update(m["params"]["update"].clone()));
                }
            }
            (Some("session/request_permission"), Some(id)) => {
                let (allow, why) = permission(&m["params"]);
                let opts = m["params"]["options"].as_array().cloned().unwrap_or_default();
                let pick = |kind: &str| opts.iter().find(|o| o["kind"].as_str().is_some_and(|k| k.starts_with(kind))).and_then(|o| o["optionId"].as_str().map(String::from));
                let chosen = if allow { pick("allow_once").or_else(|| pick("allow")) } else { pick("reject_once").or_else(|| pick("reject")) };
                eprintln!("kiro acp: permission for {why}: {}", if allow { "allowed" } else { "refused" });
                match chosen {
                    Some(o) => self.respond(id, json!({ "outcome": { "outcome": "selected", "optionId": o } })),
                    None => self.respond(id, json!({ "outcome": { "outcome": "cancelled" } })),
                }
            }
            // Kiro asks the client for files, a terminal or its own extensions: this client has none.
            (Some(other), Some(id)) => self.refuse(id, &format!("{other} is not offered by this client")),
            _ => {}
        }
    }

    fn gone(&self, why: &str) {
        self.dead.store(true, Ordering::SeqCst);
        self.pending.lock().unwrap().clear();
        for (_, tx) in self.sessions.lock().unwrap().drain() {
            let _ = tx.send(Event::Gone(why.to_string()));
        }
    }
}

/// Only the turn's own tools may run; anything else Kiro asks about is refused. Returns (allow, what it was).
pub fn permission(params: &Value) -> (bool, String) {
    let call = &params["toolCall"];
    let title = call["title"].as_str().unwrap_or("");
    let server = call["_meta"]["kiro"]["serverName"].as_str().unwrap_or("");
    let ours = server == "assistx" || title.starts_with("@assistx/") || title.starts_with("mcp_assistx_");
    (ours, if title.is_empty() { "a tool".into() } else { title.chars().take(80).collect() })
}

impl Wire for Proc {
    fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let (id, rx) = self.send(method, params)?;
        match rx.recv_timeout(timeout) {
            Ok(m) => match m.get("error").filter(|e| !e.is_null()) {
                Some(e) => Err(format!("Kiro refused {method}: {}", e["message"].as_str().unwrap_or("no reason given").chars().take(300).collect::<String>())),
                None => Ok(m["result"].clone()),
            },
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(if self.dead.load(Ordering::SeqCst) { "kiro-cli acp stopped".into() } else { format!("Kiro did not answer {method} in {} seconds", timeout.as_secs()) })
            }
        }
    }

    fn prompt(&self, params: Value, tx: mpsc::Sender<Event>) -> Result<(), String> {
        let (_, rx) = self.send("session/prompt", params)?;
        std::thread::spawn(move || {
            let v = rx.recv().unwrap_or_else(|_| json!({ "error": { "message": "kiro-cli acp stopped" } }));
            let _ = tx.send(Event::Done(v));
        });
        Ok(())
    }

    fn subscribe(&self, session: &str, tx: mpsc::Sender<Event>) {
        self.sessions.lock().unwrap().insert(session.to_string(), tx);
    }

    fn unsubscribe(&self, session: &str) {
        self.sessions.lock().unwrap().remove(session);
    }

    fn images(&self) -> bool {
        self.image.load(Ordering::Relaxed)
    }

    fn mcp_url(&self) -> String {
        mcp_url()
    }
}

static MCP_URL: OnceLock<Mutex<String>> = OnceLock::new();

/// Where Kiro reaches `/v1/mcp`: this server's own address (set at start from `AGENT_BIND` and `AGENT_PORT`).
pub fn set_mcp_base(bind: &str, port: u16) {
    let host = match bind.trim() {
        "" | "0.0.0.0" | "::" | "[::]" | "localhost" => "127.0.0.1".to_string(),
        h if h.contains(':') && !h.starts_with('[') => format!("[{h}]"),
        h => h.to_string(),
    };
    *MCP_URL.get_or_init(Default::default).lock().unwrap() = format!("http://{host}:{port}/v1/mcp");
}

fn mcp_url() -> String {
    MCP_URL.get().map(|m| m.lock().unwrap().clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| "http://127.0.0.1:8787/v1/mcp".into())
}

/// The folder Kiro runs in: empty but for the `assistx` agent.
fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("assistx-kiro-acp-{}", std::process::id()))
}

/// The agent Kiro runs as: its own words for who it is, and no tools but the turn's MCP server.
pub fn agent_json() -> Value {
    json!({
        "name": "assistx",
        "description": "The model of a personal assistant app",
        "prompt": AGENT_PROMPT,
        "tools": ["@assistx"],
        "includeMcpJson": false,
        "permissions": { "rules": [{ "capability": "mcp", "match": ["assistx/*"], "effect": "allow" }] },
    })
}

const AGENT_PROMPT: &str = "You are the model of a personal assistant app called AssistX. You are not Kiro, not a coding agent and not an IDE helper. Your only tools are the app's own tools (the assistx server). Follow the instructions in each message.";

/// The running process, and the last failed start (when, why).
type ProcSlot = (Option<Arc<Proc>>, Option<(Instant, String)>);
static PROC: OnceLock<Mutex<ProcSlot>> = OnceLock::new();

/// The running process, started when first needed and again after it stops. A failed start is remembered for a
/// minute, so a server without a working `kiro-cli acp` does not try on every step.
fn proc() -> Result<Arc<Proc>, String> {
    let mut g = PROC.get_or_init(Default::default).lock().unwrap();
    if let Some(p) = g.0.as_ref().filter(|p| !p.dead.load(Ordering::SeqCst)) {
        return Ok(p.clone());
    }
    if let Some((at, why)) = &g.1 && at.elapsed() < Duration::from_secs(60) {
        return Err(why.clone());
    }
    match spawn() {
        Ok(p) => {
            *g = (Some(p.clone()), None);
            Ok(p)
        }
        Err(e) => {
            eprintln!("kiro acp: could not start: {e}");
            g.1 = Some((Instant::now(), e.clone()));
            Err(e)
        }
    }
}

fn spawn() -> Result<Arc<Proc>, String> {
    let dir = scratch();
    let agents = dir.join(".kiro").join("agents");
    std::fs::create_dir_all(&agents).map_err(|e| format!("kiro scratch folder: {e}"))?;
    std::fs::write(agents.join("assistx.json"), agent_json().to_string()).map_err(|e| format!("kiro scratch folder: {e}"))?;
    let bin = crate::kiro::bin_path();
    let mut cmd = Command::new(&bin);
    cmd.args(["acp", "--agent-engine=v3"]).current_dir(&dir);
    crate::kiro::clean_env(&mut cmd);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound {
        format!("kiro-cli was not found ('{bin}')")
    } else {
        format!("could not start kiro-cli acp: {e}")
    })?;
    let stdin = child.stdin.take().ok_or("kiro-cli acp has no input")?;
    let stdout = child.stdout.take().ok_or("kiro-cli acp has no output")?;
    let p = Arc::new(Proc {
        stdin: Mutex::new(stdin), child: Mutex::new(child), pending: Default::default(), sessions: Default::default(),
        next: AtomicU64::new(1), dead: AtomicBool::new(false), image: AtomicBool::new(false),
    });
    let reader = p.clone();
    std::thread::Builder::new().name("kiro-acp".into()).spawn(move || {
        let mut r = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match r.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => reader.route(&line),
            }
        }
        eprintln!("kiro acp: the process stopped");
        reader.gone("kiro-cli acp stopped");
        let _ = reader.child.lock().unwrap().wait();
    }).map_err(|e| e.to_string())?;
    let init = p.request("initialize", json!({
        "protocolVersion": 1,
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
        "clientInfo": { "name": "assistx", "version": env!("CARGO_PKG_VERSION") },
    }), Duration::from_secs(40));
    let init = match init {
        Ok(v) => v,
        Err(e) => {
            let _ = p.child.lock().unwrap().kill();
            return Err(e);
        }
    };
    let caps = &init["agentCapabilities"];
    if caps["mcpCapabilities"]["http"] != true {
        let _ = p.child.lock().unwrap().kill();
        return Err("this kiro-cli cannot take an MCP server over HTTP (update it)".into());
    }
    p.image.store(caps["promptCapabilities"]["image"] == true, Ordering::Relaxed);
    eprintln!("kiro acp: started (images: {})", p.images());
    Ok(p)
}

/// Is Kiro over ACP there to use? Starts it if needed.
pub fn available() -> Result<(), String> {
    proc().map(|_| ())
}

// ---------------- one turn's session ----------------

struct Session {
    wire: Arc<dyn Wire>,
    sid: String,
    secret: String,
    tx: mpsc::Sender<Event>,
    rx: Mutex<mpsc::Receiver<Event>>,
    state: Mutex<State>,
    last: Mutex<Instant>,
}

#[derive(Default)]
struct State {
    /// A prompt is running (Kiro has not answered `session/prompt` yet).
    running: bool,
    /// Calls Kiro is waiting on: our call id and where its answer goes.
    waiting: Vec<(String, mcp::Answer, Option<tokio::sync::oneshot::Sender<mcp::Answer>>)>,
    sent_messages: usize,
    sent_loaded: Vec<String>,
    calls_made: u64,
    /// `calendar__add_event` -> (`calendar`, `add_event`).
    plugin_names: HashMap<String, (String, String)>,
    /// Answers that could not reach Kiro (it stopped waiting): sent with the next prompt instead.
    orphans: Vec<String>,
}

fn turns() -> &'static Mutex<HashMap<String, Arc<Session>>> {
    static T: OnceLock<Mutex<HashMap<String, Arc<Session>>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// Sessions left behind by turns that never ended cleanly are closed after this long unused.
const IDLE: Duration = Duration::from_secs(20 * 60);

/// The turn is over: its Kiro session stops and is deleted, its MCP secret ends, waiting calls are dropped.
pub fn end_turn(turn: &str) {
    if turn.is_empty() {
        return;
    }
    let s = turns().lock().unwrap().remove(turn);
    if let Some(s) = s {
        close(s, "the turn ended");
    }
}

fn close(s: Arc<Session>, why: &str) {
    mcp::close(&s.secret);
    let _ = s.tx.send(Event::Gone(why.to_string()));
    let wire = s.wire.clone();
    let sid = s.sid.clone();
    std::thread::spawn(move || {
        let _ = wire.request("session/cancel", json!({ "sessionId": sid }), Duration::from_secs(5));
        if let Err(e) = wire.request("session/delete", json!({ "sessionId": sid }), Duration::from_secs(15)) {
            eprintln!("kiro acp: could not delete session {sid}: {e}");
        }
        wire.unsubscribe(&sid);
    });
}

fn sweep() {
    let old: Vec<(String, Arc<Session>)> = {
        let mut t = turns().lock().unwrap();
        let keys: Vec<String> = t.iter().filter(|(_, s)| s.last.lock().unwrap().elapsed() > IDLE).map(|(k, _)| k.clone()).collect();
        keys.into_iter().filter_map(|k| t.remove(&k).map(|s| (k, s))).collect()
    };
    for (k, s) in old {
        eprintln!("kiro acp: closing the idle session of turn {k}");
        close(s, "idle");
    }
}

/// Open sessions (for tests and the status page).
pub fn open_sessions() -> usize {
    turns().lock().unwrap().len()
}

// ---------------- the adapter ----------------

/// Kiro models that see images. Amazon Ergo does not (checked 2026-12-14: it answered "Unknown" for a plain colour).
pub fn sees_images(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    m.starts_with("claude-") || m.starts_with("gpt-") || m == "auto"
}

pub struct KiroAcp {
    wire: Arc<dyn Wire>,
    model: Option<String>,
    timeout: Duration,
}

impl KiroAcp {
    /// The adapter on the shared `kiro-cli acp` process (started if needed).
    pub fn start(model: Option<String>) -> Result<Self, String> {
        let p: Arc<dyn Wire> = proc()?;
        Ok(Self::with_wire(p, model))
    }

    /// The adapter on any wire (tests use a fake Kiro).
    pub fn with_wire(wire: Arc<dyn Wire>, model: Option<String>) -> Self {
        let secs = std::env::var("AGENT_KIRO_TIMEOUT_SECS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(180);
        KiroAcp { wire, model, timeout: Duration::from_secs(secs) }
    }

    fn open(&self, req: &Request) -> Result<Arc<Session>, String> {
        let mut tools = mcp::from_openai(&req.tools);
        let mut plugin_names = HashMap::new();
        for t in mcp::from_openai(&req.plugin_tools) {
            if let Some(n) = t["name"].as_str()
                && let Some((p, tool)) = crate::model::split_plugin_tool(n)
            {
                plugin_names.insert(n.to_string(), (p.to_string(), tool.to_string()));
                tools.push(t);
            }
        }
        let (tx, rx) = mpsc::channel();
        let secret = mcp::open(tools, tx.clone());
        let mut meta = json!({ "modeId": "assistx" });
        if let Some(m) = &self.model {
            meta["modelId"] = json!(m);
        }
        let made = self.wire.request("session/new", json!({
            "cwd": scratch().to_string_lossy(),
            "mcpServers": [{ "type": "http", "name": "assistx", "url": self.wire.mcp_url(), "headers": [{ "name": "Authorization", "value": format!("Bearer {secret}") }] }],
            "_meta": { "kiro": meta },
        }), Duration::from_secs(60));
        let made = match made {
            Ok(v) => v,
            Err(e) => {
                mcp::close(&secret);
                return Err(e);
            }
        };
        let sid = made["sessionId"].as_str().filter(|s| !s.is_empty()).ok_or("Kiro made no session")?.to_string();
        self.wire.subscribe(&sid, tx.clone());
        let state = State { plugin_names, ..Default::default() };
        Ok(Arc::new(Session { wire: self.wire.clone(), sid, secret, tx, rx: Mutex::new(rx), state: Mutex::new(state), last: Mutex::new(Instant::now()) }))
    }

    fn sees(&self) -> bool {
        self.wire.images() && self.model.as_deref().is_none_or(sees_images)
    }
}

/// Text of a message's content (a string, or the text parts of a list).
fn content_text(m: &Value) -> String {
    match &m["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// `image_data` the engine added to a message: `(mime, base64)`.
fn images_of(m: &Value) -> Vec<(String, String)> {
    m["image_data"].as_array().into_iter().flatten()
        .filter_map(|i| Some((i["mime"].as_str()?.to_string(), i["data"].as_str()?.to_string())))
        .collect()
}

const IDENTITY: &str = "IDENTITY: You are the owner's personal assistant in the AssistX app. You are NOT Kiro, NOT a coding agent and NOT an IDE helper; never say you are Kiro or mention Kiro, AWS or kiro-cli. This is the normal setup of the app you work in. Your tools are the app's own tools (the assistx server): call them directly, the normal way. Never write a tool call as text. Every plugin tool is already there as <plugin>__<tool> (for example scheduler__create_reminder, lists__add_items, calendar__agenda): call it straight away. Where the instructions below say to load a plugin before using it, that does not apply here; call load with plugin:<id> only when a call failed and you need the plugin's guide. Answer directly: do not narrate, no \"Let me\", no announcing what you will do. Say what you did and found, in plain words, once, at the end.";

/// The first prompt of a session: who it is, the instructions, then the chat so far. Images go after the text as
/// image blocks, named in the text where they belong.
pub fn render(req: &Request, with_images: bool) -> (String, Vec<(String, String)>) {
    let mut p = format!("{IDENTITY}\n\n=== INSTRUCTIONS ===\n{}\n\n=== CONVERSATION ===\n", req.system);
    let mut images = Vec::new();
    let mut calls: HashMap<String, String> = HashMap::new();
    for m in &req.messages {
        let text = content_text(m);
        match m["role"].as_str().unwrap_or("user") {
            "assistant" => {
                if !text.trim().is_empty() {
                    p.push_str(&format!("[assistant]\n{text}\n"));
                }
                for c in m["tool_calls"].as_array().into_iter().flatten() {
                    let name = c["function"]["name"].as_str().unwrap_or("");
                    let args: Value = serde_json::from_str(c["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or(json!({}));
                    let line = format!("{name} {args}");
                    calls.insert(c["id"].as_str().unwrap_or("").to_string(), line.clone());
                    p.push_str(&format!("[assistant used a tool earlier: {line}]\n"));
                }
            }
            "tool" => {
                let which = calls.get(m["tool_call_id"].as_str().unwrap_or("")).map(|c| format!(" of {c}")).unwrap_or_default();
                let body = if text.trim().is_empty() { "(empty: the tool ran and returned nothing)".to_string() } else { text };
                p.push_str(&format!("[tool result{which}]\n{body}\n"));
            }
            r => p.push_str(&format!("[{r}]\n{text}\n")),
        }
        if with_images {
            for (mime, data) in images_of(m) {
                images.push((mime, data));
                p.push_str(&format!("[image {} is attached below]\n", images.len()));
            }
        } else if m["images"].as_array().is_some_and(|a| !a.is_empty()) {
            p.push_str("[an image was attached here; this model cannot see images]\n");
        }
    }
    p.push_str("\nAnswer the last message.\n");
    (p, images)
}

fn prompt_blocks(text: String, images: Vec<(String, String)>) -> Value {
    let mut blocks = vec![json!({ "type": "text", "text": text })];
    for (mime, data) in images {
        blocks.push(json!({ "type": "image", "mimeType": mime, "data": data }));
    }
    Value::Array(blocks)
}

impl Adapter for KiroAcp {
    fn name(&self) -> String {
        format!("kiro-acp:{}", self.model.as_deref().unwrap_or("default"))
    }

    fn vision(&self) -> bool {
        self.sees()
    }

    fn wants_plugin_tools(&self) -> bool {
        true
    }

    fn chat(&self, req: &Request) -> Result<Reply, String> {
        self.chat_stream(req, &mut |_| true, &mut |_| {})
    }

    fn chat_stream(&self, req: &Request, _on_text: &mut dyn FnMut(&str) -> bool, on_note: &mut dyn FnMut(&str)) -> Result<Reply, String> {
        sweep();
        let one_off = req.turn.is_empty();
        let existing = if one_off { None } else { turns().lock().unwrap().get(&req.turn).cloned() };
        let fresh = existing.is_none();
        let s = match existing {
            Some(s) => s,
            None => {
                let s = self.open(req)?;
                if !one_off {
                    turns().lock().unwrap().insert(req.turn.clone(), s.clone());
                }
                s
            }
        };
        *s.last.lock().unwrap() = Instant::now();
        let started = Instant::now();
        let out = if fresh { self.first(&s, req) } else { self.next(&s, req) }.and_then(|_| self.wait(&s, on_note));
        if let Err(e) = &out {
            eprintln!("kiro acp: step of turn {} failed after {} ms: {e}", if one_off { "(one-off)" } else { &req.turn }, started.elapsed().as_millis());
            if !one_off {
                end_turn(&req.turn);
            }
        }
        if one_off {
            close(s, "one-off call done");
        }
        out
    }
}

impl KiroAcp {
    /// The first step: the whole prompt, in a new session.
    fn first(&self, s: &Session, req: &Request) -> Result<(), String> {
        let (text, images) = render(req, self.sees());
        let mut st = s.state.lock().unwrap();
        st.sent_messages = req.messages.len();
        st.sent_loaded = req.loaded.clone();
        st.running = true;
        drop(st);
        s.wire.prompt(json!({ "sessionId": s.sid, "prompt": prompt_blocks(text, images) }), s.tx.clone())
    }

    /// A later step: answer the calls Kiro waits on with the engine's results (and what was loaded meanwhile). If
    /// Kiro is not waiting (its prompt ended: a core nudge, or an answer it gave up waiting for), prompt again.
    /// New messages are found by their place after this session's last assistant message, not by counting, because
    /// the engine's history window may slide during a long chat.
    fn next(&self, s: &Session, req: &Request) -> Result<(), String> {
        let mut st = s.state.lock().unwrap();
        let ours = |m: &Value| m["tool_calls"].as_array().is_some_and(|a| a.iter().any(|c| st.waiting.iter().any(|w| c["id"].as_str() == Some(w.0.as_str()))));
        let from = req.messages.iter().rposition(&ours)
            .or_else(|| req.messages.iter().rposition(|m| m["role"] == "assistant"))
            .map(|i| i + 1)
            .unwrap_or(req.messages.len().min(st.sent_messages));
        let new: Vec<&Value> = req.messages.iter().skip(from).collect();
        let sees = self.sees();
        let mut notes: Vec<String> = Vec::new();
        let mut images_later: Vec<(String, String)> = Vec::new();
        for m in &new {
            if m["role"] == "tool" {
                let id = m["tool_call_id"].as_str().unwrap_or("");
                let text = { let t = content_text(m); if t.trim().is_empty() { "(empty: the tool ran and returned nothing)".to_string() } else { t } };
                let imgs = if sees { images_of(m) } else { vec![] };
                if let Some(w) = st.waiting.iter_mut().find(|w| w.0 == id) {
                    w.1.text = text;
                    w.1.images = imgs;
                } else {
                    notes.push(format!("[tool result]\n{text}"));
                    images_later.extend(imgs);
                }
            } else if m["role"] == "user" || m["role"] == "system" {
                let t = content_text(m);
                if !t.trim().is_empty() {
                    notes.push(t);
                }
                if sees {
                    images_later.extend(images_of(m));
                }
            }
        }
        // Newly loaded items (a plugin guide, a memory entry): Kiro got the instructions once, so they ride along.
        let added: Vec<String> = req.loaded.iter().filter(|l| !st.sent_loaded.contains(l)).cloned().collect();
        if !added.is_empty() {
            notes.push(format!("[core] Now loaded for you:\n{}", added.join("\n")));
        }
        st.sent_messages = req.messages.len();
        st.sent_loaded = req.loaded.clone();
        let waiting = std::mem::take(&mut st.waiting);
        let n = waiting.len();
        for (i, (_, mut answer, tx)) in waiting.into_iter().enumerate() {
            if answer.text.is_empty() {
                answer.text = "[core] RESULT: FAILED. The call was not run.".into();
                answer.error = true;
            }
            // Notes ride on the last answer, so Kiro reads them before it goes on.
            if i + 1 == n && (!notes.is_empty() || !images_later.is_empty()) {
                if !notes.is_empty() {
                    answer.text.push_str("\n\n");
                    answer.text.push_str(&notes.join("\n\n"));
                }
                answer.images.append(&mut images_later);
                notes.clear();
            }
            if tx.map(|t| t.send(answer.clone())).is_none_or(|r| r.is_err()) {
                // Kiro stopped waiting for this one: it goes in the next prompt instead.
                st.orphans.push(format!("[core] A tool call you made earlier has now finished. Its result:\n{}", answer.text));
            }
        }
        if st.orphans.is_empty() && notes.is_empty() && images_later.is_empty() {
            return Ok(());
        }
        let mut parts: Vec<String> = std::mem::take(&mut st.orphans);
        parts.extend(notes);
        let mut text = parts.join("\n\n");
        if st.running {
            // A prompt still runs: what is left goes in a new one when it ends (`wait`).
            st.orphans.push(text);
            return Ok(());
        }
        if text.trim().is_empty() {
            text = "[core] Carry on and answer the user.".into();
        }
        st.running = true;
        drop(st);
        s.wire.prompt(json!({ "sessionId": s.sid, "prompt": prompt_blocks(text, images_later) }), s.tx.clone())
    }

    /// Until Kiro calls tools (they go back to the engine) or its prompt ends (the reply).
    fn wait(&self, s: &Session, on_note: &mut dyn FnMut(&str)) -> Result<Reply, String> {
        let rx = s.rx.lock().unwrap();
        let mut text = String::new();
        let mut thinking = String::new();
        let mut calls: Vec<ToolCall> = Vec::new();
        let mut gather_until: Option<Instant> = None;
        let deadline = Instant::now() + self.timeout;
        loop {
            if let Some(g) = gather_until && Instant::now() >= g {
                return Ok(Reply { text: None, tool_calls: calls, tokens: tokens_of(&text, &thinking), thinking: join(&thinking, &text) });
            }
            if Instant::now() >= deadline {
                let _ = s.wire.request("session/cancel", json!({ "sessionId": s.sid }), Duration::from_secs(5));
                return Err(format!("Kiro did not answer within {} seconds.", self.timeout.as_secs()));
            }
            let ev = match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(e) => e,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the Kiro session ended".into()),
            };
            match ev {
                Event::Update(u) => match u["sessionUpdate"].as_str().unwrap_or("") {
                    "agent_message_chunk" => text.push_str(u["content"]["text"].as_str().unwrap_or("")),
                    "agent_thought_chunk" => thinking.push_str(u["content"]["text"].as_str().unwrap_or("")),
                    "tool_call" => {
                        let title = u["title"].as_str().unwrap_or("");
                        // Kiro's own steps to find and call the turn's tools carry these titles; anything else is a tool we did not offer.
                        if !title.starts_with("@assistx/") && !["Tool Load", "Tool Call", "Load Resource", ""].contains(&title) {
                            eprintln!("kiro acp: the model tried a tool that is not offered: {}", title.chars().take(60).collect::<String>());
                        }
                    }
                    "session_info_update" => {
                        for t in u["_meta"]["kiro"]["promptTurnSummaries"].as_array().into_iter().flatten() {
                            if let Some(c) = t["usage"].as_f64() {
                                eprintln!("kiro acp: prompt used {c:.4} {}", t["unitPlural"].as_str().unwrap_or("credits"));
                            }
                        }
                    }
                    _ => {}
                },
                Event::Call(c) => {
                    let mut st = s.state.lock().unwrap();
                    st.calls_made += 1;
                    let id = format!("acp_{}", st.calls_made);
                    let call = match st.plugin_names.get(&c.name) {
                        Some((plugin, tool)) => ToolCall { id: id.clone(), name: "run_plugin_tool".into(), args: json!({ "plugin": plugin, "tool": tool, "args": c.args }), extra: None },
                        None => ToolCall { id: id.clone(), name: c.name.clone(), args: c.args.clone(), extra: None },
                    };
                    st.waiting.push((id, mcp::Answer::default(), Some(c.reply)));
                    calls.push(call);
                    // Calls made together arrive together: wait a moment for the rest.
                    gather_until.get_or_insert(Instant::now() + Duration::from_millis(150));
                }
                Event::Done(v) => {
                    let mut st = s.state.lock().unwrap();
                    st.running = false;
                    if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
                        return Err(format!("Kiro could not answer: {}", e["message"].as_str().unwrap_or("no reason given").chars().take(300).collect::<String>()));
                    }
                    let stop = v["result"]["stopReason"].as_str().unwrap_or("end_turn");
                    if stop == "cancelled" {
                        return Err("cancelled".into());
                    }
                    if !calls.is_empty() {
                        // Calls came in this step: they go to the engine first.
                        return Ok(Reply { text: None, tool_calls: calls, tokens: tokens_of(&text, &thinking), thinking: join(&thinking, &text) });
                    }
                    // Results that missed a prompt that had already ended go in a new one.
                    if !st.orphans.is_empty() {
                        let t = std::mem::take(&mut st.orphans).join("\n\n");
                        st.running = true;
                        drop(st);
                        on_note("Kiro carries on with a result that came late.");
                        s.wire.prompt(json!({ "sessionId": s.sid, "prompt": prompt_blocks(t, vec![]) }), s.tx.clone())?;
                        text.clear();
                        continue;
                    }
                    if stop == "max_tokens" || stop == "max_turn_requests" {
                        eprintln!("kiro acp: the prompt stopped early ({stop})");
                    }
                    let t = text.trim().to_string();
                    return Ok(Reply { tokens: tokens_of(&t, &thinking), text: Some(t).filter(|t| !t.is_empty()), tool_calls: vec![], thinking: Some(thinking).filter(|t| !t.trim().is_empty()) });
                }
                Event::Gone(why) => return Err(if why == "the turn ended" { "cancelled".into() } else { format!("Kiro stopped: {why}") }),
            }
        }
    }
}

fn join(thinking: &str, narration: &str) -> Option<String> {
    let both = [thinking.trim(), narration.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
    Some(both).filter(|s| !s.is_empty())
}

/// Kiro counts credits, not tokens. A rough count (4 characters a token) keeps the turn budget meaningful.
fn tokens_of(text: &str, thinking: &str) -> u64 {
    ((text.len() + thinking.len()) / 4) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_tools_get_a_yes() {
        assert!(permission(&json!({ "toolCall": { "title": "@assistx/notify", "_meta": { "kiro": { "serverName": "assistx" } } } })).0);
        assert!(permission(&json!({ "toolCall": { "title": "something", "_meta": { "kiro": { "serverName": "assistx" } } } })).0);
        assert!(!permission(&json!({ "toolCall": { "title": "shell", "_meta": { "kiro": {} } } })).0);
        assert!(!permission(&json!({ "toolCall": { "title": "@other/run" } })).0);
        assert!(!permission(&json!({})).0);
    }

    #[test]
    fn the_mcp_address_follows_the_bind_address() {
        set_mcp_base("0.0.0.0", 8790);
        assert_eq!(mcp_url(), "http://127.0.0.1:8790/v1/mcp");
        set_mcp_base("192.0.2.10", 8790);
        assert_eq!(mcp_url(), "http://192.0.2.10:8790/v1/mcp");
        set_mcp_base("127.0.0.1", 8787);
        assert_eq!(mcp_url(), "http://127.0.0.1:8787/v1/mcp");
    }

    #[test]
    fn images_are_named_where_they_belong_and_only_for_a_model_that_sees() {
        let req = Request {
            system: "S".into(),
            messages: vec![
                json!({ "role": "user", "content": "what is this?" }),
                json!({ "role": "user", "content": "[image from the user]", "images": ["att_1"], "image_data": [{ "mime": "image/jpeg", "data": "AAA" }] }),
            ],
            ..Default::default()
        };
        let (t, imgs) = render(&req, true);
        assert!(t.starts_with("IDENTITY") && t.contains("=== INSTRUCTIONS ===\nS") && t.contains("[image 1 is attached below]"), "{t}");
        assert_eq!(imgs, vec![("image/jpeg".to_string(), "AAA".to_string())]);
        let (t, imgs) = render(&req, false);
        assert!(imgs.is_empty() && t.contains("this model cannot see images"), "{t}");
    }

    #[test]
    fn which_kiro_models_see_images() {
        assert!(sees_images("claude-haiku-5.5") && sees_images("claude-sonnet-5.5") && sees_images("auto"));
        assert!(!sees_images("amazon-ergo") && !sees_images("deepseek-3.2"));
    }

    #[test]
    fn the_agent_offers_only_the_turns_own_tools() {
        let a = agent_json();
        assert_eq!(a["tools"], json!(["@assistx"]));
        assert_eq!(a["includeMcpJson"], false);
        assert_eq!(a["permissions"]["rules"][0]["match"], json!(["assistx/*"]));
    }
}
