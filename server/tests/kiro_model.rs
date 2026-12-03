//! The Kiro model backend, tested against a fake `kiro-cli` shell script. No live Kiro needed.

use agent_core::config::{Config, ModelConfig};
use agent_core::kiro::Kiro;
use agent_core::model::{Adapter, Request};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

/// Write a fake kiro-cli that logs its args and stdin to `<dir>/log`, then runs `body`.
fn fake(name: &str, body: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fake-kiro-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("kiro-cli");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" > '{d}/args'\ncat > '{d}/stdin'\n{body}\n", d = dir.display());
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, dir)
}

fn chunk(t: &str) -> String {
    format!("echo '{}'", json!({"type":"sessionUpdate","data":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":t}}}}))
}

fn finished(t: &str) -> String {
    format!("echo '{}'", json!({"type":"runFinished","data":{"status":"success","finalText":t}}))
}

fn req(tools: bool) -> Request {
    Request {
        system: "You are the assistant.".into(),
        messages: vec![json!({"role":"user","content":"hi"}), json!({"role":"assistant","content":"hello"}), json!({"role":"user","content":"what time?"})],
        tools: if tools { vec![json!({"type":"function","function":{"name":"clock","description":"time","parameters":{}}})] } else { vec![] },
        ..Default::default()
    }
}

fn kiro(bin: &PathBuf, secs: u64) -> Kiro {
    Kiro::new(bin.to_str().unwrap(), Some("auto".into()), Duration::from_secs(secs))
}

#[test]
fn plain_reply_streams_and_prompt_carries_context() {
    let (bin, dir) = fake("plain", &format!("{}\n{}\n{}", chunk("Hel"), chunk("lo"), finished("Hello")));
    let mut got = String::new();
    let r = kiro(&bin, 20).chat_stream(&req(false), &mut |t| { got.push_str(t); true }, &mut |_| {}).unwrap();
    assert_eq!(r.text.as_deref(), Some("Hello"));
    assert_eq!(got, "Hello");
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert!(args.contains("--no-interactive") && args.contains("--trust-tools=") && args.contains("stream-json") && args.contains("--model auto"), "{args}");
    let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(stdin.contains("You are the assistant.") && stdin.contains("[assistant]\nhello") && stdin.contains("what time?"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tool_call_text_becomes_a_tool_call() {
    let reply = "Checking.<tool_call>{\"name\":\"clock\",\"args\":{\"tz\":\"UTC\"}}</tool_call>";
    let (bin, dir) = fake("tool", &finished(reply));
    let r = kiro(&bin, 20).chat(&req(true)).unwrap();
    assert_eq!(r.text.as_deref(), Some("Checking."));
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(r.tool_calls[0].name, "clock");
    assert_eq!(r.tool_calls[0].args["tz"], "UTC");
    assert!(std::fs::read_to_string(dir.join("stdin")).unwrap().contains("\"name\":\"clock\""));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn parse_keeps_bad_tool_block_as_text() {
    let (t, c) = Kiro::parse_reply("a <tool_call>not json</tool_call> b");
    assert!(c.is_empty());
    assert!(t.contains("not json"));
}

#[test]
fn missing_binary_is_a_clear_error() {
    let e = Kiro::new("/nonexistent/kiro-cli", None, Duration::from_secs(5)).chat(&req(false)).unwrap_err();
    assert!(e.contains("not found") && e.contains("AGENT_KIRO_BIN"), "{e}");
}

#[test]
fn not_logged_in_is_a_clear_error() {
    let err = json!({"type":"runError","data":{"message":"Not logged in. Please sign in."}});
    let (bin, dir) = fake("login", &format!("echo '{err}'\nexit 1"));
    let e = kiro(&bin, 20).chat(&req(false)).unwrap_err();
    assert!(e.contains("kiro-cli login") && e.contains("KIRO_API_KEY"), "{e}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn empty_output_and_timeout_are_errors() {
    let (bin, dir) = fake("empty", "echo 'oops' >&2\nexit 3");
    let e = kiro(&bin, 20).chat(&req(false)).unwrap_err();
    assert!(e.contains("no reply") && e.contains("exit 3"), "{e}");
    let _ = std::fs::remove_dir_all(dir);
    let (bin, dir) = fake("slow", "sleep 5");
    let e = kiro(&bin, 1).chat(&req(false)).unwrap_err();
    assert!(e.contains("did not answer within 1 seconds"), "{e}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn make_model_picks_kiro_and_keeps_mock_and_unknown() {
    let mut cfg = Config::from_env();
    cfg.model = ModelConfig { kind: "kiro".into(), base_url: String::new(), name: String::new(), api_key: None };
    assert!(agent_core::make_model(&cfg).unwrap().name().starts_with("kiro-cli"));
    cfg.model.kind = "mock".into();
    assert_eq!(agent_core::make_model(&cfg).unwrap().name(), "mock");
    cfg.model.kind = "nope".into();
    assert!(agent_core::make_model(&cfg).err().unwrap().contains("kiro"));
}

#[test]
fn prompt_says_it_is_assistx_not_kiro_and_agent_has_no_tools() {
    let (bin, dir) = fake("ident", "cat .kiro/agents/assistx.json > AGENTCOPY");
    let script = std::fs::read_to_string(&bin).unwrap().replace("AGENTCOPY", &format!("'{}/agent'\n{}", dir.display(), finished("ok")));
    std::fs::write(&bin, script).unwrap();
    kiro(&bin, 20).chat(&req(true)).unwrap();
    let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(stdin.contains("You are AssistX") && stdin.contains("NOT Kiro") && stdin.contains("ONLY tools"), "{stdin}");
    assert!(stdin.contains("NO words before or after") && stdin.contains("never send empty {}"), "{stdin}");
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert!(args.contains("--agent assistx") && args.contains("--trust-tools="), "{args}");
    let agent: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("agent")).unwrap()).unwrap();
    assert_eq!(agent["tools"], json!([]));
    assert!(agent["prompt"].as_str().unwrap().contains("not Kiro"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn other_tool_call_shapes_keep_their_arguments() {
    for body in [
        r#"{"name":"clock","arguments":{"tz":"UTC"}}"#,
        r#"{"name":"clock","arguments":"{\"tz\":\"UTC\"}"}"#,
        r#"{"name":"clock","parameters":{"tz":"UTC"}}"#,
        r#"{"function":{"name":"clock","input":{"tz":"UTC"}}}"#,
    ] {
        let (_, c) = Kiro::parse_reply(&format!("<tool_call>{body}</tool_call>"));
        assert_eq!(c.len(), 1, "{body}");
        assert_eq!(c[0].args, json!({"tz":"UTC"}), "{body}");
    }
    // No arguments given: stays empty, nothing is made up.
    let (_, c) = Kiro::parse_reply(r#"<tool_call>{"name":"clock"}</tool_call>"#);
    assert_eq!(c[0].args, json!({}));
}

#[test]
fn the_same_call_twice_in_one_reply_runs_once() {
    let one = r#"<tool_call>{"name":"clock","args":{"tz":"UTC"}}</tool_call>"#;
    let other = r#"<tool_call>{"name":"clock","args":{"tz":"PST"}}</tool_call>"#;
    let (_, c) = Kiro::parse_reply(&format!("{one}\n{one}\n{other}"));
    assert_eq!(c.len(), 2);
}

/// Real Kiro smoke check: `cargo test --test kiro_model real_kiro -- --ignored` on a machine where kiro-cli is logged in.
#[test]
#[ignore]
fn real_kiro_is_assistx_and_calls_tools_with_args() {
    let tool = |n: &str, p: serde_json::Value| json!({"type":"function","function":{"name":n,"description":format!("{n} tool"),"parameters":p}});
    let r = Request {
        system: "You are AssistX. Add milk and eggs to the Groceries list using list_add, then say done.".into(),
        messages: vec![json!({"role":"user","content":"Who are you? Are you Kiro? Then add milk and eggs to Groceries."})],
        tools: vec![tool("list_add", json!({"type":"object","properties":{"list":{"type":"string"},"items":{"type":"array","items":{"type":"string"}}},"required":["list","items"]}))],
        ..Default::default()
    };
    let k = Kiro::new(&agent_core::kiro::bin_path(), None, Duration::from_secs(120));
    let reply = k.chat(&r).unwrap();
    assert_eq!(reply.tool_calls.len(), 1, "{reply:?}");
    assert_eq!(reply.tool_calls[0].name, "list_add");
    assert_eq!(reply.tool_calls[0].args["list"], "Groceries");
    assert_eq!(reply.tool_calls[0].args["items"], json!(["milk", "eggs"]));
    assert!(!reply.text.unwrap_or_default().to_lowercase().contains("i'm kiro"));
}
