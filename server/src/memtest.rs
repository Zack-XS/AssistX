//! Memory scenario runner: `agent-core memtest <scenario.json | folder> --url URL --server-token-file F`.
//! It drives a running test-mode server (`src/testkit.rs`, `AGENT_TEST_MODE=1`) over HTTP the way a
//! person's phone would: makes throwaway accounts, chats, adds and searches memory, moves the clock,
//! runs the timer and dreaming, crosses places, forgets and erases, deletes accounts, and checks what
//! came back. Prints one line per step and exits 1 if any step failed. How to write scenarios and what
//! to test: `docs/agents/memory-test.md`. Examples: `evals/memory/*.json`.
//!
//! A scenario is `{"name", "about", "steps": [ {"do": "...", ...} ]}`. Steps are listed in `STEPS`.
//! Strings may hold `${var}`; steps save values with `save: {"var": "/json/pointer"}`.

use crate::util;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const STEPS: &str = "account, drop_account, clock, tick, say, memory_add, memory, dream, place, http, wait";

struct Client {
    base: String,
    agent: ureq::Agent,
}

impl Client {
    fn call(&self, method: &str, path: &str, token: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        let u = format!("{}{path}", self.base);
        let auth = format!("Bearer {token}");
        let text = body.map(|b| b.to_string()).unwrap_or_else(|| "{}".into());
        let resp = match method {
            "GET" => self.agent.get(&u).header("Authorization", &auth).call(),
            "DELETE" if body.is_some() => self.agent.delete(&u).header("Authorization", &auth).header("Content-Type", "application/json").force_send_body().send(text),
            "DELETE" => self.agent.delete(&u).header("Authorization", &auth).call(),
            "POST" => self.agent.post(&u).header("Authorization", &auth).header("Content-Type", "application/json").send(text),
            "PUT" => self.agent.put(&u).header("Authorization", &auth).header("Content-Type", "application/json").send(text),
            "PATCH" => self.agent.patch(&u).header("Authorization", &auth).header("Content-Type", "application/json").send(text),
            other => return Err(format!("unknown method {other}")),
        };
        let mut r = resp.map_err(|e| format!("cannot reach {}: {e}", self.base))?;
        let code = r.status().as_u16();
        let raw = r.body_mut().with_config().limit(50_000_000).read_to_string().unwrap_or_default();
        Ok((code, serde_json::from_str(&raw).unwrap_or(Value::String(raw))))
    }
}

struct Run {
    c: Client,
    server_token: String,
    /// Test account name -> (username, token).
    accounts: HashMap<String, (String, String)>,
    /// (account, thread name) -> thread id.
    threads: HashMap<(String, String), String>,
    vars: HashMap<String, String>,
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl Run {
    fn sub(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => {
                let mut out = s.clone();
                for (k, val) in &self.vars {
                    out = out.replace(&format!("${{{k}}}"), val);
                }
                Value::String(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(|x| self.sub(x)).collect()),
            Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), self.sub(x))).collect()),
            other => other.clone(),
        }
    }

    fn token(&self, step: &Value) -> Result<String, String> {
        let who = step["as"].as_str().ok_or("this step needs \"as\": an account name from an earlier account step")?;
        self.accounts.get(who).map(|a| a.1.clone()).ok_or_else(|| format!("no account '{who}' yet; add an account step first"))
    }

    fn save(&mut self, step: &Value, answer: &Value) {
        if let Some(m) = step["save"].as_object() {
            for (var, ptr) in m {
                let got = answer.pointer(ptr.as_str().unwrap_or("")).map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).unwrap_or_default();
                self.vars.insert(var.clone(), got);
            }
        }
    }

    /// `has`, `lacks` (words, any case), `json` (`path` plus `eq`, `contains`, `exists`, `gte`, `lte`) and `status`.
    fn judge(&self, what: &Value, status: Option<u16>, expect: &Value, fails: &mut Vec<String>) {
        let text = match what {
            Value::String(s) => s.to_lowercase(),
            other => other.to_string().to_lowercase(),
        };
        for w in expect["has"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
            if !text.contains(&w.to_lowercase()) {
                fails.push(format!("expected it to mention \"{w}\""));
            }
        }
        for w in expect["lacks"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
            if text.contains(&w.to_lowercase()) {
                fails.push(format!("expected it NOT to mention \"{w}\""));
            }
        }
        if let (Some(want), Some(got)) = (expect["status"].as_u64(), status)
            && want != got as u64
        {
            fails.push(format!("expected HTTP {want}, got {got}"));
        }
        for c in expect["json"].as_array().into_iter().flatten() {
            let path = c["path"].as_str().unwrap_or("");
            let got = what.pointer(path);
            if let Some(e) = c["exists"].as_bool()
                && got.is_some() != e
            {
                fails.push(format!("{path}: expected exists={e}, got {}", got.map(|g| g.to_string()).unwrap_or("nothing".into())));
            }
            if let Some(eq) = c.get("eq")
                && got != Some(eq)
            {
                fails.push(format!("{path}: expected {eq}, got {}", got.map(|g| g.to_string()).unwrap_or("nothing".into())));
            }
            if let Some(w) = c["contains"].as_str()
                && !got.map(|g| g.to_string().to_lowercase()).unwrap_or_default().contains(&w.to_lowercase())
            {
                fails.push(format!("{path}: expected it to contain \"{w}\""));
            }
            if let Some(n) = c["gte"].as_f64()
                && got.and_then(|g| g.as_f64()).is_none_or(|g| g < n)
            {
                fails.push(format!("{path}: expected at least {n}, got {}", got.map(|g| g.to_string()).unwrap_or("nothing".into())));
            }
            if let Some(n) = c["lte"].as_f64()
                && got.and_then(|g| g.as_f64()).is_none_or(|g| g > n)
            {
                fails.push(format!("{path}: expected at most {n}, got {}", got.map(|g| g.to_string()).unwrap_or("nothing".into())));
            }
        }
    }

    fn server(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (code, v) = self.c.call(method, path, &self.server_token, body)?;
        if code >= 400 {
            return Err(format!("{path} answered {code}: {}", v["error"]["message"].as_str().map(String::from).unwrap_or_else(|| v.to_string())));
        }
        Ok(v)
    }

    fn account_call(&self, step: &Value, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        self.c.call(method, path, &self.token(step)?, body)
    }

    /// Run one step. Ok(note) when it passed, Err(why) when it did not.
    fn step(&mut self, step: &Value) -> Result<String, String> {
        let step = &self.sub(step);
        let kind = step["do"].as_str().unwrap_or("");
        let mut fails: Vec<String> = vec![];
        let note = match kind {
            "account" => {
                let name = step["name"].as_str().ok_or("account needs \"name\"")?;
                let username = format!("t-{name}");
                let _ = self.server("DELETE", "/v1/server/test/account", Some(&json!({ "username": username }))); // a clean start
                let v = self.server("POST", "/v1/server/test/account", Some(&json!({ "username": username })))?;
                let token = v["token"].as_str().ok_or("no token came back")?.to_string();
                self.accounts.insert(name.to_string(), (username.clone(), token));
                self.threads.retain(|k, _| k.0 != name);
                format!("account {username} ready")
            }
            "drop_account" => {
                let name = step["name"].as_str().ok_or("drop_account needs \"name\"")?;
                let (user, _) = self.accounts.remove(name).ok_or("no such account in this run")?;
                self.server("DELETE", "/v1/server/test/account", Some(&json!({ "username": user })))?;
                self.threads.retain(|k, _| k.0 != name);
                format!("account {user} deleted")
            }
            "clock" => {
                let mut b = json!({});
                for k in ["set", "advance", "advance_secs", "reset"] {
                    if !step[k].is_null() {
                        b[k] = step[k].clone();
                    }
                }
                let v = self.server("POST", "/v1/server/test/clock", Some(&b))?;
                format!("clock is {}", v["iso"].as_str().unwrap_or("?"))
            }
            "tick" => {
                let times = step["times"].as_u64().unwrap_or(1).clamp(1, 20);
                for _ in 0..times {
                    let (code, v) = self.account_call(step, "POST", "/v1/test/tick", Some(&json!({})))?;
                    if code != 200 {
                        return Err(format!("tick answered {code}: {v}"));
                    }
                }
                format!("timer ran {times}x")
            }
            "say" => {
                let who = step["as"].as_str().unwrap_or("").to_string();
                let tname = step["thread"].as_str().unwrap_or("main").to_string();
                let key = (who.clone(), tname.clone());
                let tid = match self.threads.get(&key) {
                    Some(t) => t.clone(),
                    None => {
                        let (code, v) = self.account_call(step, "POST", "/v1/threads", Some(&json!({ "title": format!("memtest {tname}") })))?;
                        if code != 201 {
                            return Err(format!("could not start a chat: {code} {v}"));
                        }
                        let t = v["id"].as_str().ok_or("no thread id")?.to_string();
                        self.threads.insert(key, t.clone());
                        t
                    }
                };
                let (_, before) = self.account_call(step, "GET", &format!("/v1/threads/{tid}/messages?limit=200"), None)?;
                let seen = before["items"].as_array().map(|a| a.len()).unwrap_or(0);
                let text = step["text"].as_str().ok_or("say needs \"text\"")?;
                let (code, v) = self.account_call(step, "POST", &format!("/v1/threads/{tid}/messages"), Some(&json!({ "text": text })))?;
                if code != 202 {
                    return Err(format!("the message was refused: {code} {v}"));
                }
                let turn = v["turn_id"].as_str().ok_or("no turn id")?.to_string();
                let limit = Duration::from_secs(step["wait_secs"].as_u64().unwrap_or(240));
                let t0 = Instant::now();
                let mut approvals = 0;
                loop {
                    let (_, t) = self.account_call(step, "GET", &format!("/v1/turns/{turn}"), None)?;
                    let st = t["status"].as_str().unwrap_or("");
                    if !["queued", "running", "waiting"].contains(&st) {
                        if st != "done" && st != "completed" && step["allow_error"] != true {
                            fails.push(format!("the turn ended as {st}: {}", t["error"]));
                        }
                        break;
                    }
                    if st == "waiting" && step["approve"] == true {
                        let (_, a) = self.account_call(step, "GET", "/v1/approvals?status=pending", None)?;
                        for ap in a["items"].as_array().into_iter().flatten() {
                            let id = ap["id"].as_str().unwrap_or("");
                            let body = if ap["kind"] == "question" { json!({ "answer": "reply", "text": step["answer_text"].as_str().unwrap_or("yes, go ahead") }) } else { json!({ "answer": "yes" }) };
                            let _ = self.account_call(step, "POST", &format!("/v1/approvals/{id}"), Some(&body));
                            approvals += 1;
                        }
                    }
                    if t0.elapsed() > limit {
                        return Err(format!("the turn was still {st} after {}s", limit.as_secs()));
                    }
                    std::thread::sleep(Duration::from_millis(700));
                }
                let (_, after) = self.account_call(step, "GET", &format!("/v1/threads/{tid}/messages?limit=200"), None)?;
                let mut reply = String::new();
                for m in after["items"].as_array().into_iter().flatten().skip(seen) {
                    if m["role"] == "assistant" {
                        let b = &m["body"];
                        let t = b["content"].as_str().map(String::from).or_else(|| b["text"].as_str().map(String::from)).unwrap_or_else(|| b.to_string());
                        reply = format!("{reply}{t}\n");
                    }
                }
                self.vars.insert("reply".into(), reply.clone());
                self.judge(&Value::String(reply.clone()), None, &step["expect_reply"], &mut fails);
                format!("{}s{}; reply: {}", t0.elapsed().as_secs(), if approvals > 0 { format!(", {approvals} approval(s) answered") } else { String::new() }, reply.trim().chars().take(140).collect::<String>().replace('\n', " "))
            }
            "memory_add" => {
                // `entry` is sent as is; else title, summary, folder (topic_path) and tags, leaving out what is not given.
                let mut body = json!({});
                if step["entry"].is_object() {
                    body = step["entry"].clone();
                } else {
                    for (from, to) in [("title", "title"), ("summary", "summary"), ("folder", "topic_path"), ("tags", "tags")] {
                        if !step[from].is_null() {
                            body[to] = step[from].clone();
                        }
                    }
                }
                let (code, v) = self.account_call(step, "POST", "/v1/memory", Some(&body))?;
                if code != 201 {
                    return Err(format!("memory add answered {code}: {v}"));
                }
                self.save(step, &v);
                self.vars.insert("id".into(), v["id"].as_str().unwrap_or("").to_string());
                format!("saved entry {}", v["id"].as_str().unwrap_or("?"))
            }
            "memory" => {
                let mut qs: Vec<String> = vec![];
                for k in ["q", "folder", "direct", "person", "kind", "status", "source", "since", "until", "min_confidence", "sort", "limit", "offset"] {
                    if let Some(v) = step.get(k).filter(|v| !v.is_null()) {
                        qs.push(format!("{k}={}", enc(&v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))));
                    }
                }
                let (code, v) = self.account_call(step, "GET", &format!("/v1/memory?{}", qs.join("&")), None)?;
                if code != 200 {
                    return Err(format!("memory search answered {code}: {v}"));
                }
                let items = v["items"].as_array().cloned().unwrap_or_default();
                if let Some(n) = step["count"].as_u64()
                    && items.len() as u64 != n
                {
                    fails.push(format!("expected {n} entries, got {}", items.len()));
                }
                if let Some(n) = step["min"].as_u64()
                    && (items.len() as u64) < n
                {
                    fails.push(format!("expected at least {n} entries, got {}", items.len()));
                }
                if let Some(n) = step["max"].as_u64()
                    && items.len() as u64 > n
                {
                    fails.push(format!("expected at most {n} entries, got {}", items.len()));
                }
                self.judge(&Value::Array(items.clone()), Some(code), &step["expect"], &mut fails);
                if let Some(first) = items.first() {
                    self.vars.insert("id".into(), first["id"].as_str().unwrap_or("").to_string());
                }
                self.save(step, &v);
                let titles: Vec<String> = items.iter().take(5).map(|e| e["title"].as_str().unwrap_or("?").to_string()).collect();
                format!("{} entr{}: {}", items.len(), if items.len() == 1 { "y" } else { "ies" }, titles.join(" | "))
            }
            "dream" => {
                let (code, v) = self.account_call(step, "POST", "/v1/dreaming/run", Some(&json!({})))?;
                if code != 202 {
                    return Err(format!("dreaming did not start: {code} {v}"));
                }
                let id = v["id"].as_str().or(v["run_id"].as_str()).unwrap_or("").to_string();
                let limit = Duration::from_secs(step["wait_secs"].as_u64().unwrap_or(300));
                let t0 = Instant::now();
                loop {
                    let (_, r) = self.account_call(step, "GET", &format!("/v1/dreaming/runs/{id}"), None)?;
                    let st = r["status"].as_str().unwrap_or("");
                    if !st.is_empty() && st != "running" {
                        if st != "done" && st != "finished" && st != "completed" {
                            fails.push(format!("dreaming ended as {st}"));
                        }
                        self.judge(&r, None, &step["expect"], &mut fails);
                        break format!("dreaming {st} in {}s", t0.elapsed().as_secs());
                    }
                    if t0.elapsed() > limit {
                        return Err(format!("dreaming still running after {}s", limit.as_secs()));
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
            "place" => {
                // `what`: "arrive" or "leave" (the phone's geofence words). `at`: an ISO time (default: the clock now).
                let mut b = json!({ "place": step["place"], "what": step["what"] });
                if let Some(ts) = step["at"].as_str().and_then(crate::detect::parse_iso) {
                    b["ts"] = json!(ts);
                }
                let (code, v) = self.account_call(step, "POST", "/v1/location/transitions", Some(&b))?;
                self.judge(&v, Some(code), &step["expect"], &mut fails);
                format!("{} {} -> {code}", step["what"].as_str().unwrap_or("?"), step["place"].as_str().unwrap_or("?"))
            }
            "http" => {
                let method = step["method"].as_str().unwrap_or("GET").to_uppercase();
                let path = step["path"].as_str().ok_or("http needs \"path\"")?;
                let body = if step["body"].is_null() { None } else { Some(&step["body"]) };
                let (code, v) = if step["server"] == true { (200, self.server(&method, path, body)?) } else { self.account_call(step, &method, path, body)? };
                let mut e = step["expect"].clone();
                if e["status"].is_null() && step["server"] != true {
                    e["status"] = json!(200);
                }
                self.judge(&v, Some(code), &e, &mut fails);
                self.save(step, &v);
                format!("{method} {path} -> {code}")
            }
            "wait" => {
                let secs = step["secs"].as_u64().unwrap_or(1).min(600);
                std::thread::sleep(Duration::from_secs(secs));
                format!("waited {secs}s")
            }
            other => return Err(format!("unknown step \"{other}\". Steps: {STEPS}")),
        };
        if fails.is_empty() { Ok(note) } else { Err(format!("{note}\n      {}", fails.join("\n      "))) }
    }
}

/// Run one scenario; true when every step passed. The clock goes back to real time at the start and the end.
fn scenario(r: &mut Run, file: &str, keep: bool, keep_going: bool) -> bool {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => { eprintln!("{file}: {e}"); return false; }
    };
    let sc: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => { eprintln!("{file}: not valid JSON: {e}"); return false; }
    };
    let steps = sc["steps"].as_array().cloned().unwrap_or_default();
    println!("\n== {} ({} steps)", sc["name"].as_str().unwrap_or(file), steps.len());
    if let Some(a) = sc["about"].as_str() {
        println!("   {a}");
    }
    r.accounts.clear();
    r.threads.clear();
    r.vars.clear();
    let _ = r.server("POST", "/v1/server/test/clock", Some(&json!({ "reset": true })));
    let mut all = true;
    for (i, st) in steps.iter().enumerate() {
        let label = st["note"].as_str().map(String::from).unwrap_or_else(|| st["do"].as_str().unwrap_or("?").to_string());
        match r.step(st) {
            Ok(n) => println!("  PASS {:>2} {label}: {n}", i + 1),
            Err(e) => {
                println!("  FAIL {:>2} {label}: {e}", i + 1);
                all = false;
                if !keep_going {
                    println!("  (stopped; the later steps depend on this one. --keep-going runs them anyway)");
                    break;
                }
            }
        }
    }
    let _ = r.server("POST", "/v1/server/test/clock", Some(&json!({ "reset": true })));
    if !keep {
        let names: Vec<String> = r.accounts.values().map(|a| a.0.clone()).collect();
        for u in names {
            let _ = r.server("DELETE", "/v1/server/test/account", Some(&json!({ "username": u })));
        }
    }
    println!("== {}", if all { "PASS" } else { "FAIL" });
    all
}

pub fn cli(args: &[String]) -> i32 {
    let (mut url, mut token_file, mut keep, mut keep_going) = (std::env::var("AGENT_TEST_URL").unwrap_or_else(|_| "http://127.0.0.1:8790".into()), None::<String>, false, false);
    let mut targets: Vec<String> = vec![];
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--url" => { url = args.get(i + 1).cloned().unwrap_or_default(); i += 1; }
            "--server-token-file" => { token_file = args.get(i + 1).cloned(); i += 1; }
            "--keep" => keep = true,
            "--keep-going" => keep_going = true,
            f if f.starts_with("--") => {
                eprintln!("unknown option {f}. Use: agent-core memtest <scenario.json|folder>... [--url URL] [--server-token-file F] [--keep] [--keep-going]");
                return 2;
            }
            p => targets.push(p.to_string()),
        }
        i += 1;
    }
    let token = match token_file {
        Some(f) => std::fs::read_to_string(&f).map(|t| t.trim().to_string()).unwrap_or_default(),
        None => std::env::var("AGENT_TEST_SERVER_TOKEN").unwrap_or_default(),
    };
    if token.is_empty() || targets.is_empty() {
        eprintln!("Use: agent-core memtest <scenario.json|folder>... --server-token-file F [--url URL]\n(or set AGENT_TEST_SERVER_TOKEN). The server must run with AGENT_TEST_MODE=1.");
        return 2;
    }
    let mut files: Vec<String> = vec![];
    for t in &targets {
        if std::path::Path::new(t).is_dir() {
            let mut v: Vec<String> = std::fs::read_dir(t).map(|d| d.flatten().map(|e| e.path().to_string_lossy().to_string()).filter(|p| p.ends_with(".json")).collect()).unwrap_or_default();
            v.sort();
            files.extend(v);
        } else {
            files.push(t.clone());
        }
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into();
    let mut r = Run { c: Client { base: url.trim_end_matches('/').to_string(), agent }, server_token: token, accounts: HashMap::new(), threads: HashMap::new(), vars: HashMap::new() };
    // Stop early, and clearly, when test mode is off.
    if let Err(e) = r.server("GET", "/v1/server/test/clock", None) {
        eprintln!("test mode is not available: {e}");
        return 2;
    }
    let mut failed = 0;
    for f in &files {
        if !scenario(&mut r, f, keep, keep_going) {
            failed += 1;
        }
    }
    println!("\n{} scenario(s), {} failed. Server time was {}.", files.len(), failed, util::now_iso());
    i32::from(failed > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Run {
        let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
        Run { c: Client { base: "http://127.0.0.1:1".into(), agent }, server_token: String::new(), accounts: HashMap::new(), threads: HashMap::new(), vars: HashMap::new() }
    }

    #[test]
    fn variables_fill_in_everywhere() {
        let mut r = run();
        r.vars.insert("id".into(), "mem_1".into());
        assert_eq!(r.sub(&json!({ "path": "/v1/memory/${id}", "list": ["${id}", 3] })), json!({ "path": "/v1/memory/mem_1", "list": ["mem_1", 3] }));
    }

    #[test]
    fn judge_checks_words_and_json() {
        let r = run();
        let mut f = vec![];
        r.judge(&json!({ "items": [{ "title": "Mia likes Tea" }] }), Some(200), &json!({ "has": ["tea"], "lacks": ["coffee"], "status": 200, "json": [{ "path": "/items/0/title", "contains": "mia" }] }), &mut f);
        assert!(f.is_empty(), "{f:?}");
        r.judge(&json!({ "items": [] }), Some(404), &json!({ "has": ["tea"], "status": 200, "json": [{ "path": "/items/0", "exists": true }] }), &mut f);
        assert_eq!(f.len(), 3, "{f:?}");
    }

    #[test]
    fn query_text_is_escaped() {
        assert_eq!(enc("mia's tea"), "mia%27s%20tea");
    }
}
