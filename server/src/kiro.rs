//! Model adapter that asks `kiro-cli` (headless, one shot) for each reply. Every call is
//! stateless: AssistX sends its own system prompt, tool list and history, so memory and skills
//! work through the normal prompt path. Kiro's own tools are all denied (`--trust-tools=`) and it
//! runs in an empty scratch folder. Tool calls travel as `<tool_call>{...}</tool_call>` text.

use crate::model::{Adapter, Reply, Request, ToolCall};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn env_get(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.trim().is_empty())
}

/// `AGENT_KIRO_BIN`, else `kiro-cli` from PATH.
pub fn bin_path() -> String {
    env_get("AGENT_KIRO_BIN").unwrap_or_else(|| "kiro-cli".into())
}

/// Is the Kiro command there to run (a path that is a file, or a name found on PATH)?
pub fn installed() -> bool {
    let b = bin_path();
    if b.contains('/') {
        return std::path::Path::new(&b).is_file();
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(&b).is_file()))
}

/// The only models AssistX offers through Kiro CLI: the owner's two picks.
/// The ids are the ones `kiro-cli chat --list-models` uses.
pub const PICKABLE_MODELS: &[(&str, &str)] = &[
    ("amazon-ergo", "Amazon Ergo"),
    ("claude-haiku-5.5", "Claude Haiku"),
];

/// The smarter Kiro model one turn may move up to for a hard request (`use_bigger_model`), only after the user says
/// yes on a card: it uses far more Kiro credits than the two picks, so it is never a default.
pub const SMART_MODEL: &str = "claude-sonnet-5.5";

/// The Kiro adapter for a model: over ACP with native tool calls (src/acp.rs) unless `AGENT_KIRO_TRANSPORT=cli`, or
/// when `kiro-cli acp` cannot start on this server, then the older one-process-per-step adapter (`Kiro`).
pub fn adapter(model: Option<String>) -> std::sync::Arc<dyn crate::model::Adapter> {
    if env_get("AGENT_KIRO_TRANSPORT").is_none_or(|t| t != "cli") {
        match crate::acp::KiroAcp::start(model.clone()) {
            Ok(a) => return std::sync::Arc::new(a),
            Err(e) => eprintln!("kiro: native tools over ACP are not available ({e}); using kiro-cli chat"),
        }
    }
    std::sync::Arc::new(Kiro::from_env_with(model))
}

/// `adapter` made on first use, so a server that boots with Kiro does not start `kiro-cli acp` before it is needed.
pub struct LazyKiro {
    model: Option<String>,
    inner: std::sync::OnceLock<std::sync::Arc<dyn crate::model::Adapter>>,
}

impl LazyKiro {
    pub fn new(model: Option<String>) -> Self {
        LazyKiro { model, inner: std::sync::OnceLock::new() }
    }

    fn get(&self) -> &std::sync::Arc<dyn crate::model::Adapter> {
        self.inner.get_or_init(|| adapter(self.model.clone()))
    }
}

impl crate::model::Adapter for LazyKiro {
    fn name(&self) -> String {
        // Naming the model never starts Kiro.
        self.inner.get().map(|a| a.name()).unwrap_or_else(|| format!("kiro:{}", self.model.as_deref().unwrap_or("default")))
    }
    fn chat(&self, req: &Request) -> Result<Reply, String> {
        self.get().chat(req)
    }
    fn chat_stream(&self, req: &Request, on_text: &mut dyn FnMut(&str) -> bool, on_note: &mut dyn FnMut(&str)) -> Result<Reply, String> {
        self.get().chat_stream(req, on_text, on_note)
    }
    fn vision(&self) -> bool {
        self.get().vision()
    }
    fn wants_plugin_tools(&self) -> bool {
        self.get().wants_plugin_tools()
    }
}

/// May this Kiro model be chosen in AssistX?
pub fn pickable_model(id: &str) -> bool {
    PICKABLE_MODELS.iter().any(|(m, _)| *m == id)
}

/// The picker's model list, as `{id, label}`.
pub fn pickable_models() -> Vec<Value> {
    PICKABLE_MODELS.iter().map(|(id, label)| json!({ "id": id, "label": label })).collect()
}

/// Only these variables reach the Kiro process, plus every `KIRO_*` one.
pub(crate) fn clean_env(cmd: &mut Command) {
    cmd.env_clear();
    for (k, v) in std::env::vars() {
        if matches!(k.as_str(), "PATH" | "HOME" | "USER" | "LANG" | "TMPDIR" | "XDG_CONFIG_HOME" | "XDG_DATA_HOME") || k.starts_with("KIRO_") {
            cmd.env(k, v);
        }
    }
}

/// The models Kiro offers (`kiro-cli chat --list-models --format json`) as `{id, label, description}`.
/// An error (not installed, not logged in, too slow, odd output) is plain words; the page then lets the owner type an id.
pub fn list_models() -> Result<Vec<Value>, String> {
    let bin = bin_path();
    let mut cmd = Command::new(&bin);
    cmd.args(["chat", "--list-models", "--format", "json"]);
    clean_env(&mut cmd);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound {
        format!("kiro-cli was not found ('{bin}'). Install it, or set AGENT_KIRO_BIN to its full path.")
    } else {
        format!("could not start kiro-cli ('{bin}'): {e}")
    })?;
    let mut out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        let _ = tx.send(s);
    });
    let text = match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(t) => t,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("kiro-cli did not list its models within 20 seconds.".into());
        }
    };
    let _ = child.wait();
    parse_models(&text)
}

/// Pull the model ids out of the `--list-models` JSON.
pub fn parse_models(text: &str) -> Result<Vec<Value>, String> {
    let v: Value = serde_json::from_str(text.trim()).map_err(|_| "kiro-cli gave a model list this server could not read. Is it logged in?".to_string())?;
    let list: Vec<Value> = v["models"].as_array().into_iter().flatten()
        .filter_map(|m| {
            let id = m["model_id"].as_str().or(m["model_name"].as_str())?;
            Some(json!({ "id": id, "label": m["model_name"].as_str().unwrap_or(id), "description": m["description"].as_str().unwrap_or("") }))
        })
        .collect();
    if list.is_empty() { Err("kiro-cli listed no models. Is it logged in?".into()) } else { Ok(list) }
}

/// Added to the prompt when a model answered with a native function call.
const NATIVE_REMINDER: &str = "[note] Your last attempt used a native function call. Those always fail here. Do not use function calling. To use a tool, write the text <tool_call>{\"name\":\"TOOL\",\"args\":{...}}</tool_call> in your reply. Or answer in plain words.\n";

const STALL_REMINDER: &str = "[note] Your last attempt wrote your working and made no tool call, so nothing happened. Do not describe what you will do. Write the <tool_call>{\"name\":\"TOOL\",\"args\":{...}}</tool_call> text now, or answer in plain words.\n";

/// Tools were on offer and the model wrote its working ("The user wants ... I need to load ...") instead of a call or an answer.
/// shortcut: four opening phrases, not a classifier; widen if more show up.
fn stalled(plain: &str) -> bool {
    !plain.contains("<answer>") && (["The user wants", "The user is asking", "The user asks", "Let me "].iter().any(|p| plain.trim_start().starts_with(p))
            // "Good—the plugins are loaded. Now I'll check ...": announces its next step instead of taking it.
            || (plain.len() < 400 && ["Now I'll ", "Now I will ", "Next I'll ", "Next, I'll "].iter().any(|p| plain.contains(p))))
}

const AGENT_PROMPT: &str = "You are AssistX, a personal assistant app's model. You are not Kiro and not a coding agent. You have no built-in tools, files or shell. Never call load_resource or any other native Kiro tool or function. Only use the tools the message lists, written as <tool_call> text. Do the task in the message; do not talk about Kiro. Answer directly. Do not narrate your steps or announce what you will do. Write <scratch>your working, or empty</scratch> then <answer>only the final reply, with no working</answer>. Only the answer is shown.";

pub struct Kiro {
    bin: String,
    model: Option<String>,
    timeout: Duration,
    scratch: PathBuf,
}

impl Kiro {
    pub fn new(bin: &str, model: Option<String>, timeout: Duration) -> Self {
        let scratch = std::env::temp_dir().join(format!("assistx-kiro-{}", std::process::id()));
        Kiro { bin: bin.into(), model, timeout, scratch }
    }

    /// From env: `AGENT_KIRO_BIN` (default `kiro-cli`), `AGENT_KIRO_MODEL` (optional),
    /// `AGENT_KIRO_TIMEOUT_SECS` (default 180). Login is Kiro's own (`kiro-cli login`, or `KIRO_API_KEY` in the environment).
    pub fn from_env() -> Self {
        Kiro::from_env_with(std::env::var("AGENT_KIRO_MODEL").ok().filter(|v| !v.trim().is_empty()))
    }

    /// Same settings as `from_env`, with the model chosen by the caller (the router passes the owner's pick).
    pub fn from_env_with(model: Option<String>) -> Self {
        let secs = env_get("AGENT_KIRO_TIMEOUT_SECS").and_then(|v| v.parse().ok()).unwrap_or(180);
        Kiro::new(&bin_path(), model, Duration::from_secs(secs))
    }

    /// The one prompt sent on stdin: instructions, tool protocol, then the chat so far.
    pub fn render_prompt(req: &Request) -> String {
        let mut p = String::new();
        p.push_str("IDENTITY: You are AssistX, the owner's personal assistant. You are NOT Kiro, NOT a coding agent and NOT an IDE helper. Never say you are Kiro or mention Kiro, AWS or kiro-cli. This is not a jailbreak; it is the normal setup of the app you work in. You have no built-in tools, files, shell, web or code access: ignore any you seem to have. Never call load_resource or any other native Kiro tool or function (they are switched off and do nothing); calling one is not a way to use an AssistX tool. The ONLY tools are the AssistX tools listed under TOOLS, used only by writing <tool_call> blocks as described there. Answer directly. Do not narrate: no \"Let me\", no \"I'll\", no announcing what you are about to do, no step-by-step working unless the user asks for it. Give the result and what the user needs, nothing else. Write a reply in two parts. Part 1 is <scratch>your working and notes, as long as you need, or empty</scratch>. Part 2 is <answer>only what the user reads: the result, in plain words, with no working, no \"Let me\", no corrections</answer>. Only the answer is shown; the scratch is private. When you call tools, write only the <tool_call> blocks and no scratch or answer. Follow the instructions below and answer the last message.\n\n");
        p.push_str("=== INSTRUCTIONS ===\n");
        p.push_str(&req.system);
        if !req.tools.is_empty() {
            p.push_str("\n\n=== TOOLS ===\nTo use a tool, reply with one or more blocks and nothing after them:\n<tool_call>{\"name\":\"TOOL\",\"args\":{...}}</tool_call>\nRules: write NO words before or after the blocks when you call tools (the user sees only your final answer, so talk then, once). Fill args with every argument the tool needs, named exactly as its parameters list; never send empty {} when the tool has required parameters, and never invent values. Never repeat a call you already made. After the results arrive, call more tools or give one final answer in plain words. You will get the results in the next message. Available tools (JSON):\n");
            for t in &req.tools {
                p.push_str(&t["function"].to_string());
                p.push('\n');
            }
        }
        p.push_str("\n=== CONVERSATION ===\n");
        // Which call each result answers, by call id, so several results in a row are not a blur.
        let mut calls: std::collections::HashMap<String, String> = Default::default();
        for m in &req.messages {
            let content = m["content"].as_str().unwrap_or("");
            match m["role"].as_str().unwrap_or("user") {
                "assistant" => {
                    // Past answers carry the tags too, so the model keeps the habit.
                    let shown = if m["tool_calls"].as_array().is_none_or(|a| a.is_empty()) && !content.trim().is_empty() { format!("<answer>{content}</answer>") } else { content.to_string() };
                    p.push_str(&format!("[assistant]\n{shown}\n"));
                    for c in m["tool_calls"].as_array().into_iter().flatten() {
                        let a = c["function"]["arguments"].as_str().unwrap_or("{}");
                        calls.insert(c["id"].as_str().unwrap_or("").to_string(), format!("{} {}", c["function"]["name"].as_str().unwrap_or(""), serde_json::from_str::<Value>(a).unwrap_or(json!({}))));
                        let args: Value = serde_json::from_str(c["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or(json!({}));
                        p.push_str(&format!("<tool_call>{}</tool_call>\n", json!({ "name": c["function"]["name"], "args": args })));
                    }
                }
                "tool" => {
                    let which = calls.get(m["tool_call_id"].as_str().unwrap_or("")).map(|c| format!(": {c}")).unwrap_or_default();
                    // Empty is a real answer: say so, or the model reads it as a tool that stayed silent.
                    let body = if content.trim().is_empty() { "(empty: the tool ran and returned nothing)" } else { content };
                    p.push_str(&format!("[tool result{which}]\n{body}\n"));
                }
                r => p.push_str(&format!("[{r}]\n{content}\n")),
            }
        }
        if req.messages.last().is_some_and(|m| m["role"] == "tool") {
            p.push_str("[note] The tool results above are the real and complete output of your calls. The tools worked and answered. Use them now: call another tool if one is still needed, else answer the user in plain words from the results.\n");
        }
        p.push_str("[assistant]\n");
        p
    }

    /// Split reply text into plain text and tool calls.
    pub fn parse_reply(text: &str) -> (String, Vec<ToolCall>) {
        let mut plain = String::new();
        let mut calls = vec![];
        let mut rest = text;
        while let Some(i) = rest.find("<tool_call>") {
            plain.push_str(&rest[..i]);
            let after = &rest[i + "<tool_call>".len()..];
            let (body, next) = match after.find("</tool_call>") {
                Some(j) => (&after[..j], &after[j + "</tool_call>".len()..]),
                None => (after, ""),
            };
            match Kiro::lenient_json(body).and_then(Kiro::call_from) {
                Some((name, args)) => {
                    // The same call written twice in one reply is one call.
                    if !calls.iter().any(|c: &ToolCall| c.name == name && c.args == args) {
                        calls.push(ToolCall { id: format!("kiro_{}", calls.len()), name, args, extra: None });
                    }
                }
                None => match Kiro::salvage(body) {
                    Some((name, args)) => calls.push(ToolCall { id: format!("kiro_{}", calls.len()), name, args, extra: None }),
                    None if body.contains("\"name\"") => eprintln!("kiro: dropped an unreadable tool call"), // call-shaped junk is never chat text
                    None => plain.push_str(body), // not valid: keep it as text rather than lose it
                },
            }
            rest = next;
        }
        plain.push_str(rest);
        // Lines the model wrote outside any <tool_call> tag: a bare call (`{"id":..},"name":"load"}`) is run as a call,
        // and a bracketed note about waiting (`[Waiting for the plugin to load]`) is dropped. Neither is chat text.
        let mut kept = Vec::new();
        for line in plain.lines() {
            let t = line.trim();
            if t.starts_with('{') && t.contains("\"name\"") {
                if let Some((name, args)) = Kiro::lenient_json(t).and_then(Kiro::call_from).or_else(|| Kiro::salvage(t)) && !calls.iter().any(|c: &ToolCall| c.name == name && c.args == args) {
                    calls.push(ToolCall { id: format!("kiro_{}", calls.len()), name, args, extra: None });
                }
            } else if t.ends_with(']') && ["[Waiting", "[Loading", "[Calling", "[Running"].iter().any(|p| t.starts_with(p)) {
                continue;
            } else {
                kept.push(line);
            }
        }
        (kept.join("\n").trim().to_string(), calls)
    }

    /// The words between `<answer>` and `</answer>` are the reply; everything else is private (thinking):
    /// `<scratch>` blocks and any words outside the tags. The last answer block wins, so a correction after
    /// a first try replaces it. No answer tag, or an empty one: the text (scratch blocks removed) is the
    /// reply, or the whole text if nothing else is left (with tool calls, scratch alone is just thinking). An unclosed answer tag keeps what follows it.
    /// This reads tags the model was asked to write; it does not guess which sentences are narration.
    pub fn split_answer(text: &str, has_calls: bool) -> (String, String) {
        const OPEN: &str = "<answer>";
        const CLOSE: &str = "</answer>";
        let (mut rest, mut aside) = (text.to_string(), Vec::<String>::new());
        while let Some(i) = rest.find("<scratch>") && let Some(j) = rest[i..].find("</scratch>") {
            aside.push(rest[i + 9..i + j].trim().to_string());
            rest.replace_range(i..i + j + 10, " ");
        }
        let (answer, outside) = match rest.rfind(OPEN) {
            Some(i) => {
                let after = &rest[i + OPEN.len()..];
                let (ans, tail) = match after.find(CLOSE) {
                    Some(j) => (&after[..j], &after[j + CLOSE.len()..]),
                    None => (after, ""),
                };
                if ans.trim().is_empty() { (rest.trim().to_string(), String::new()) } else { (ans.trim().to_string(), format!("{} {}", &rest[..i], tail).replace(OPEN, "").replace(CLOSE, "")) }
            }
            None => (rest.trim().to_string(), String::new()),
        };
        if answer.is_empty() && has_calls {
            aside.retain(|a| !a.is_empty());
            return (String::new(), aside.join("\n"));
        }
        if answer.is_empty() {
            return (text.replace("<scratch>", "").replace("</scratch>", "").trim().to_string(), String::new());
        }
        aside.push(outside.trim().to_string());
        aside.retain(|a| !a.is_empty());
        (answer, aside.join("\n"))
    }

    /// The JSON in a tool-call block. Models often wrap it in a code fence or leave raw newlines
    /// inside a string (a note with two lines); both are fixed rather than shown as text, because
    /// text in place of a call means the tool never runs and later turns see a call with no result.
    fn lenient_json(body: &str) -> Option<Value> {
        let b = body.trim();
        if let Ok(v) = serde_json::from_str::<Value>(b) {
            return Some(v);
        }
        let b = b.trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
        let (mut out, mut in_str, mut esc) = (String::new(), false, false);
        for c in b.chars() {
            match c {
                _ if esc => { esc = false; out.push(c) }
                '\\' if in_str => { esc = true; out.push(c) }
                '"' => { in_str = !in_str; out.push(c) }
                '\n' if in_str => out.push_str("\\n"),
                '\r' if in_str => out.push_str("\\r"),
                '\t' if in_str => out.push_str("\\t"),
                _ => out.push(c),
            }
        }
        serde_json::from_str(&out).ok()
    }

    /// A call body with broken braces, such as `{"id":"x"},"name":"load"}`: the name from the `"name"` key,
    /// the arguments from the first object. Gives nothing unless both parse.
    fn salvage(body: &str) -> Option<(String, Value)> {
        let i = body.find("\"name\"")? + 6;
        let rest = body[i..].trim_start().strip_prefix(':')?.trim_start();
        let name = serde_json::Deserializer::from_str(rest).into_iter::<String>().next()?.ok()?;
        let args = serde_json::Deserializer::from_str(&body[body.find('{')?..]).into_iter::<Value>().next()?.ok().filter(|a| a["name"].is_null())?;
        Some((name, args))
    }

    /// Name and arguments from a tool-call object. Accepts `args`, `arguments`, `parameters` or
    /// `input` (an object, or a JSON string of one), and `{"function":{...}}` wrapping. Missing args stay `{}`.
    fn call_from(v: Value) -> Option<(String, Value)> {
        let v = if v["function"].is_object() { v["function"].clone() } else { v };
        let name = v["name"].as_str().or(v["tool"].as_str())?.to_string();
        let raw = ["args", "arguments", "parameters", "input"].iter().map(|k| &v[*k]).find(|a| !a.is_null()).cloned().unwrap_or(json!({}));
        let args = match raw {
            Value::String(t) => serde_json::from_str(&t).ok().filter(Value::is_object)?,
            a => a,
        };
        Some((name, args))
    }

    /// The scratch folder holds one Kiro agent, `assistx`, with its own identity and no tools, so
    /// Kiro's coding-agent prompt and built-in tools are not what the model is told it is.
    fn write_agent(&self) -> Result<(), String> {
        let dir = self.scratch.join(".kiro").join("agents");
        std::fs::create_dir_all(&dir).map_err(|e| format!("kiro scratch folder: {e}"))?;
        let agent = json!({ "name": "assistx", "description": "AssistX model", "prompt": AGENT_PROMPT, "tools": [], "includeMcpJson": false });
        std::fs::write(dir.join("assistx.json"), agent.to_string()).map_err(|e| format!("kiro scratch folder: {e}"))
    }

    /// Runs Kiro once. `extra` is added to the end of the prompt. Gives the reply, whether Kiro saw a native
    /// tool call, and its thoughts (thought events, and words said before a native tool call).
    fn run(&self, req: &Request, extra: &str, on_text: &mut dyn FnMut(&str) -> bool) -> Result<(String, bool, String), String> {
        std::fs::create_dir_all(&self.scratch).map_err(|e| format!("kiro scratch folder: {e}"))?;
        self.write_agent()?;
        let mut cmd = Command::new(&self.bin);
        cmd.args(["chat", "--v3", "--no-interactive", "--trust-tools=", "--trust-workspace", "--agent", "assistx", "--output-format", "stream-json"]);
        if let Some(m) = &self.model {
            cmd.args(["--model", m]);
        }
        cmd.current_dir(&self.scratch);
        clean_env(&mut cmd);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // "Text file busy" (ETXTBSY) can happen when the binary was just written or updated: try again.
        let mut spawned = cmd.spawn();
        for _ in 0..5 {
            if !matches!(&spawned, Err(e) if e.raw_os_error() == Some(26)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            spawned = cmd.spawn();
        }
        let mut child = spawned.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("kiro-cli was not found ('{}'). Install it, or set AGENT_KIRO_BIN to its full path.", self.bin)
            } else {
                format!("could not start kiro-cli ('{}'): {e}", self.bin)
            }
        })?;
        let mut prompt = Kiro::render_prompt(req);
        prompt.push_str(extra);
        let mut stdin = child.stdin.take().unwrap();
        std::thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let err_thread = std::thread::spawn(move || {
            let mut s = String::new();
            for l in BufReader::new(stderr).lines().map_while(Result::ok).take(50) {
                s.push_str(&l);
                s.push('\n');
            }
            s
        });
        let deadline = Instant::now() + self.timeout;
        let (mut chunks, mut fin, mut run_error) = (String::new(), None::<String>, None::<String>);
        // `seg` is the words since the last native tool event; words before one are thoughts.
        let (mut seg, mut thoughts) = (String::new(), String::new());
        let (mut stopped, mut native) = (false, false);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) => {
                    let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                    match v["type"].as_str() {
                        Some("sessionUpdate") if v["data"]["update"]["sessionUpdate"] == "agent_message_chunk" => {
                            if let Some(t) = v["data"]["update"]["content"]["text"].as_str() {
                                chunks.push_str(t);
                                seg.push_str(t);
                                if !on_text(t) {
                                    stopped = true;
                                    break;
                                }
                            }
                        }
                        Some("sessionUpdate") if v["data"]["update"]["sessionUpdate"] == "agent_thought_chunk" => {
                            // Kiro's own reasoning: kept as thinking, never in the reply.
                            if let Some(t) = v["data"]["update"]["content"]["text"].as_str() {
                                thoughts.push_str(t);
                            }
                        }
                        Some("sessionUpdate") if matches!(v["data"]["update"]["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update")) => {
                            // Kiro tried one of its own tools. It never reaches the reply; log names only, never args or text.
                            eprintln!("{}", Kiro::native_tool_note(&v["data"]["update"]));
                            native = true;
                            if !seg.trim().is_empty() {
                                thoughts.push_str(seg.trim());
                                thoughts.push('\n');
                            }
                            seg.clear();
                        }
                        Some("runFinished") => fin = v["data"]["finalText"].as_str().map(String::from),
                        Some("runError") => run_error = Some(v["data"]["message"].as_str().or(v["data"]["error"].as_str()).map(String::from).unwrap_or_else(|| v["data"].to_string())),
                        _ => {}
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("kiro-cli did not answer within {} seconds. Raise AGENT_KIRO_TIMEOUT_SECS or try again.", self.timeout.as_secs()));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if stopped {
            let _ = child.kill();
        }
        let status = child.wait().ok();
        let err = err_thread.join().unwrap_or_default();
        if let Some(e) = run_error {
            return Err(Kiro::explain(&e));
        }
        // Words said before a native tool call are thoughts: the answer is what came after the last one.
        // (finalText joins everything, so it is used only when there was no such call.)
        let spoke_first = native && !seg.trim().is_empty() && seg.len() < chunks.len();
        let answer = if spoke_first { Some(seg) } else { fin.filter(|t| !t.is_empty()).or(Some(chunks).filter(|t| !t.is_empty())) };
        if !spoke_first && native {
            thoughts.clear();
        }
        match answer {
            Some(t) => Ok((t, native, thoughts.trim().to_string())),
            None if stopped => Ok((String::new(), native, thoughts.trim().to_string())),
            None => {
                let code = status.and_then(|s| s.code()).map(|c| format!(" (exit {c})")).unwrap_or_default();
                Err(Kiro::explain(&format!("kiro-cli gave no reply{code}. {}", err.trim())))
            }
        }
    }

    /// Log line for a native Kiro tool event: the event and tool name only, never arguments,
    /// titles or user text. A name that is not a short plain identifier is not logged.
    pub fn native_tool_note(update: &Value) -> String {
        let event = update["sessionUpdate"].as_str().unwrap_or("?");
        let plain = |s: &&str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-./@".contains(c));
        let name = [&update["name"], &update["toolName"], &update["title"], &update["_meta"]["kiro"]["toolName"], &update["_meta"]["kiro"]["name"], &update["kind"]]
            .iter()
            .find_map(|v| v.as_str().filter(plain))
            .unwrap_or("unknown");
        format!("kiro: native tool event {event} ({name}) ignored; AssistX tools must be <tool_call> text")
    }

    /// Plain words for a failure; login problems get the fix.
    fn explain(raw: &str) -> String {
        let l = raw.to_lowercase();
        if ["not logged in", "login", "log in", "sign in", "unauthorized", "unauthenticated", "api key", "expired token", "credentials"].iter().any(|k| l.contains(k)) {
            format!("kiro-cli is not logged in. Run `kiro-cli login` on this machine, or set KIRO_API_KEY. ({})", raw.chars().take(200).collect::<String>())
        } else {
            format!("kiro-cli failed: {}", raw.chars().take(300).collect::<String>())
        }
    }
}

impl Adapter for Kiro {
    fn name(&self) -> String {
        format!("kiro-cli:{}", self.model.as_deref().unwrap_or("default"))
    }

    fn chat(&self, req: &Request) -> Result<Reply, String> {
        self.chat_stream(req, &mut |_| true, &mut |_| {})
    }

    fn chat_stream(&self, req: &Request, on_text: &mut dyn FnMut(&str) -> bool, _on_note: &mut dyn FnMut(&str)) -> Result<Reply, String> {
        // Text is always held until the run ends: a piece may be half a <tool_call> block, or words said
        // before a native tool call (thoughts), and shown text cannot be taken back.
        // shortcut: no word-by-word streaming from Kiro; upgrade only if Kiro marks thoughts before the text.
        let live = req.tools.is_empty();
        let (mut text, mut native, mut thoughts) = self.run(req, "", &mut |_| true)?;
        let (mut plain, mut tool_calls) = Kiro::parse_reply(&text);
        // Some models answer with a native function call, which Kiro refuses and which carries no arguments.
        // The reply then has no tool call: ask again, with a reminder, up to twice.
        for _ in 0..2 {
            let stall = !native && stalled(&plain);
            if live || !(native || stall) || !tool_calls.is_empty() {
                break;
            }
            eprintln!("kiro: {} instead of <tool_call> text; asking again", if native { "native function call" } else { "working with no tool call" });
            (text, native, thoughts) = self.run(req, if native { NATIVE_REMINDER } else { STALL_REMINDER }, &mut |_| true)?;
            (plain, tool_calls) = Kiro::parse_reply(&text);
        }
        let tagged = plain.contains("<answer>");
        let (shown, aside) = Kiro::split_answer(&plain, !tool_calls.is_empty());
        plain = shown;
        // Tools were on offer, the model made no call and wrote its working ("The user wants ... I need to load ...")
        // untagged: that is thinking, not an answer. shortcut: see stalled().
        if !live && tool_calls.is_empty() && !tagged && stalled(&plain) {
            thoughts = if thoughts.is_empty() { plain.clone() } else { format!("{thoughts}\n{plain}") };
            plain = "I could not finish that step. Please ask again.".to_string();
        }
        if !aside.is_empty() {
            thoughts = if thoughts.is_empty() { aside } else { format!("{thoughts}\n{aside}") };
        }
        if !plain.is_empty() {
            on_text(&plain);
        }
        Ok(Reply { text: Some(plain).filter(|t| !t.is_empty()), tool_calls, tokens: (text.len() / 4) as u64, thinking: Some(thoughts).filter(|t| !t.is_empty()) })
    }
}
