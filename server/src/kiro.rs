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
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let secs = get("AGENT_KIRO_TIMEOUT_SECS").and_then(|v| v.parse().ok()).unwrap_or(180);
        Kiro::new(&get("AGENT_KIRO_BIN").unwrap_or_else(|| "kiro-cli".into()), get("AGENT_KIRO_MODEL"), Duration::from_secs(secs))
    }

    /// The one prompt sent on stdin: instructions, tool protocol, then the chat so far.
    pub fn render_prompt(req: &Request) -> String {
        let mut p = String::new();
        p.push_str("You are the model behind a personal assistant app. Do not use any built-in tools, files or shell. Follow the instructions below and answer the last message.\n\n");
        p.push_str("=== INSTRUCTIONS ===\n");
        p.push_str(&req.system);
        if !req.tools.is_empty() {
            p.push_str("\n\n=== TOOLS ===\nTo use a tool, reply with one or more blocks and nothing after them:\n<tool_call>{\"name\":\"TOOL\",\"args\":{...}}</tool_call>\nYou will get the results in the next message. Available tools (JSON):\n");
            for t in &req.tools {
                p.push_str(&t["function"].to_string());
                p.push('\n');
            }
        }
        p.push_str("\n=== CONVERSATION ===\n");
        for m in &req.messages {
            let content = m["content"].as_str().unwrap_or("");
            match m["role"].as_str().unwrap_or("user") {
                "assistant" => {
                    p.push_str(&format!("[assistant]\n{content}\n"));
                    for c in m["tool_calls"].as_array().into_iter().flatten() {
                        let args: Value = serde_json::from_str(c["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or(json!({}));
                        p.push_str(&format!("<tool_call>{}</tool_call>\n", json!({ "name": c["function"]["name"], "args": args })));
                    }
                }
                "tool" => p.push_str(&format!("[tool result]\n{content}\n")),
                r => p.push_str(&format!("[{r}]\n{content}\n")),
            }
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
            match serde_json::from_str::<Value>(body.trim()) {
                Ok(v) if v["name"].as_str().is_some() => calls.push(ToolCall {
                    id: format!("kiro_{}", calls.len()),
                    name: v["name"].as_str().unwrap().into(),
                    args: v.get("args").cloned().unwrap_or(json!({})),
                    extra: None,
                }),
                _ => plain.push_str(body), // not valid: keep it as text rather than lose it
            }
            rest = next;
        }
        plain.push_str(rest);
        (plain.trim().to_string(), calls)
    }

    fn run(&self, req: &Request, on_text: &mut dyn FnMut(&str) -> bool) -> Result<String, String> {
        std::fs::create_dir_all(&self.scratch).map_err(|e| format!("kiro scratch folder: {e}"))?;
        let mut cmd = Command::new(&self.bin);
        cmd.args(["chat", "--v3", "--no-interactive", "--trust-tools=", "--output-format", "stream-json"]);
        if let Some(m) = &self.model {
            cmd.args(["--model", m]);
        }
        cmd.current_dir(&self.scratch).env_clear();
        for (k, v) in std::env::vars() {
            if matches!(k.as_str(), "PATH" | "HOME" | "USER" | "LANG" | "TMPDIR" | "XDG_CONFIG_HOME" | "XDG_DATA_HOME") || k.starts_with("KIRO_") {
                cmd.env(k, v);
            }
        }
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
        let prompt = Kiro::render_prompt(req);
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
        let mut stopped = false;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) => {
                    let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                    match v["type"].as_str() {
                        Some("sessionUpdate") if v["data"]["update"]["sessionUpdate"] == "agent_message_chunk" => {
                            if let Some(t) = v["data"]["update"]["content"]["text"].as_str() {
                                chunks.push_str(t);
                                if !on_text(t) {
                                    stopped = true;
                                    break;
                                }
                            }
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
        match fin.filter(|t| !t.is_empty()).or(Some(chunks).filter(|t| !t.is_empty())) {
            Some(t) => Ok(t),
            None if stopped => Ok(String::new()),
            None => {
                let code = status.and_then(|s| s.code()).map(|c| format!(" (exit {c})")).unwrap_or_default();
                Err(Kiro::explain(&format!("kiro-cli gave no reply{code}. {}", err.trim())))
            }
        }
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
        // With tools on offer a piece may be half a <tool_call> block, so hold the text back.
        let live = req.tools.is_empty();
        let text = self.run(req, &mut |t| if live { on_text(t) } else { true })?;
        let (plain, tool_calls) = Kiro::parse_reply(&text);
        if !live && !plain.is_empty() {
            on_text(&plain);
        }
        Ok(Reply { text: Some(plain).filter(|t| !t.is_empty()), tool_calls, tokens: (text.len() / 4) as u64, thinking: None })
    }
}
