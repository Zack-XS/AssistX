//! The tools of one turn, served as an MCP server (Model Context Protocol, streamable HTTP) to Kiro over ACP
//! (src/acp.rs), so the model calls them natively instead of writing calls as text.
//!
//! Each Kiro session gets its own random 256-bit secret, sent by Kiro as `Authorization: Bearer <secret>` on
//! `POST /v1/mcp`. The secret names one live turn and dies with it. A call does not run here: it goes to the turn
//! (`acp::Event::Call`), which hands it to the engine like any model's tool call, so the Safety Gate, approvals, the
//! action log and the `[core] RESULT` lines all stay where they are. The answer comes back on a oneshot channel.
//! Only `initialize`, `tools/list`, `tools/call` and `ping` are served; there is no event stream (GET is 405).

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;
use tokio::sync::oneshot;

/// A tool call the model made, waiting for the engine's answer.
pub struct Call {
    pub name: String,
    pub args: Value,
    pub reply: oneshot::Sender<Answer>,
}

/// What goes back to the model for one call: text, and images as `(mime, base64)`.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub text: String,
    pub images: Vec<(String, String)>,
    pub error: bool,
}

/// The longest a call may wait for its answer (a tap on a card can take a while).
const CALL_WAIT: Duration = Duration::from_secs(20 * 60);
/// Most tools one session lists.
pub const MAX_TOOLS: usize = 400;

struct Link {
    tools: Vec<Value>,
    to_turn: mpsc::Sender<crate::acp::Event>,
}

fn links() -> &'static Mutex<HashMap<String, Link>> {
    static L: OnceLock<Mutex<HashMap<String, Link>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Serve `tools` (MCP form: `{name, description, inputSchema}`) for one session; calls go to `to_turn`.
/// Returns the secret Kiro must send.
pub fn open(tools: Vec<Value>, to_turn: mpsc::Sender<crate::acp::Event>) -> String {
    let secret = crate::util::random_hex(32);
    links().lock().unwrap().insert(secret.clone(), Link { tools: tools.into_iter().take(MAX_TOOLS).collect(), to_turn });
    secret
}

/// The session is over: its secret stops working and waiting calls are dropped.
pub fn close(secret: &str) {
    links().lock().unwrap().remove(secret);
}

/// How many sessions are open (for tests and the log).
pub fn open_count() -> usize {
    links().lock().unwrap().len()
}

/// OpenAI function definitions (`{type: function, function: {name, description, parameters}}`) as MCP tools.
pub fn from_openai(tools: &[Value]) -> Vec<Value> {
    tools.iter().filter_map(|t| {
        let f = if t["function"].is_object() { &t["function"] } else { t };
        let name = f["name"].as_str()?;
        let mut schema = f["parameters"].clone();
        if !schema.is_object() || schema["type"].is_null() {
            schema = json!({ "type": "object", "properties": {} });
        }
        Some(json!({ "name": name, "description": f["description"].as_str().unwrap_or(""), "inputSchema": schema }))
    }).collect()
}

/// `POST /v1/mcp` (and GET/DELETE, which streamable HTTP clients may try). No account token: the bearer is the
/// session's own secret, and nothing else works here.
pub fn routes() -> Router {
    Router::new().route("/v1/mcp", post(handle).get(no_stream).delete(bye))
}

async fn no_stream() -> Response {
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

async fn bye() -> Response {
    StatusCode::OK.into_response()
}

fn bearer(h: &HeaderMap) -> Option<String> {
    h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(|s| s.trim().to_string()).filter(|s| s.len() == 64)
}

fn rpc(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_err(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn json_response(v: Value, session: Option<&str>) -> Response {
    let mut r = (StatusCode::OK, [(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response();
    if let Some(s) = session.and_then(|s| HeaderValue::from_str(s).ok()) {
        r.headers_mut().insert("mcp-session-id", s);
    }
    r
}

async fn handle(headers: HeaderMap, body: Bytes) -> Response {
    let Some(secret) = bearer(&headers) else {
        return (StatusCode::UNAUTHORIZED, "no session").into_response();
    };
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
        return (StatusCode::BAD_REQUEST, "not JSON").into_response();
    };
    // A notification (no id) or a response from the client: nothing to answer.
    let Some(id) = msg.get("id").cloned() else {
        return StatusCode::ACCEPTED.into_response();
    };
    let link = {
        let l = links().lock().unwrap();
        l.get(&secret).map(|k| (k.tools.clone(), k.to_turn.clone()))
    };
    let Some((tools, to_turn)) = link else {
        eprintln!("mcp: a request with an unknown or ended session was refused");
        return (StatusCode::NOT_FOUND, "no such session").into_response();
    };
    let params = &msg["params"];
    match msg["method"].as_str().unwrap_or("") {
        "initialize" => {
            let version = params["protocolVersion"].as_str().unwrap_or("2025-06-18");
            let session = crate::util::sha256_hex(secret.as_bytes())[..24].to_string();
            json_response(rpc(&id, json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "assistx", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "These are the assistant's own tools. Results start with a [core] RESULT line written from what really happened.",
            })), Some(&session))
        }
        "ping" => json_response(rpc(&id, json!({})), None),
        "tools/list" => json_response(rpc(&id, json!({ "tools": tools })), None),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("").to_string();
            if !tools.iter().any(|t| t["name"] == name.as_str()) {
                return json_response(rpc(&id, json!({ "content": [{ "type": "text", "text": format!("[core] RESULT: FAILED. There is no tool named {name}.") }], "isError": true })), None);
            }
            let args = if params["arguments"].is_object() { params["arguments"].clone() } else { json!({}) };
            let (tx, rx) = oneshot::channel();
            if to_turn.send(crate::acp::Event::Call(Call { name: name.clone(), args, reply: tx })).is_err() {
                return json_response(rpc(&id, json!({ "content": [{ "type": "text", "text": "[core] RESULT: FAILED. This turn is over." }], "isError": true })), None);
            }
            let answer = match tokio::time::timeout(CALL_WAIT, rx).await {
                Ok(Ok(a)) => a,
                _ => Answer { text: "[core] RESULT: FAILED. The call did not finish: the turn ended or was stopped.".into(), images: vec![], error: true },
            };
            let mut content = vec![json!({ "type": "text", "text": answer.text })];
            for (mime, data) in answer.images {
                content.push(json!({ "type": "image", "mimeType": mime, "data": data }));
            }
            json_response(rpc(&id, json!({ "content": content, "isError": answer.error })), None)
        }
        "server/discover" => json_response(rpc_err(&id, -32601, "use initialize"), None),
        other => json_response(rpc_err(&id, -32601, &format!("no such method: {}", other.chars().take(60).collect::<String>())), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_tools_become_mcp_tools() {
        let t = from_openai(&[
            json!({ "type": "function", "function": { "name": "notify", "description": "Tell the user", "parameters": { "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] } } }),
            json!({ "type": "function", "function": { "name": "list_recipes", "description": "List", "parameters": {} } }),
            json!({ "nonsense": true }),
        ]);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0]["name"], "notify");
        assert_eq!(t[0]["inputSchema"]["required"][0], "text");
        assert_eq!(t[1]["inputSchema"]["type"], "object", "an empty schema is still an object schema");
    }

    #[test]
    fn a_secret_is_only_good_while_its_session_is_open() {
        let (tx, _rx) = mpsc::channel();
        let s = open(vec![json!({ "name": "x" })], tx);
        assert_eq!(s.len(), 64);
        assert!(links().lock().unwrap().contains_key(&s));
        close(&s);
        assert!(!links().lock().unwrap().contains_key(&s));
    }
}
