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
    assert!(stdin.contains("You are the assistant.") && stdin.contains("[assistant]\n<answer>hello</answer>") && stdin.contains("what time?"));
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
    // Made on first use (native tools over ACP, else kiro-cli chat); naming it never starts Kiro.
    assert!(agent_core::make_model(&cfg).unwrap().name().starts_with("kiro"));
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

/// A chat that already made one tool call and got `result` back, shaped as the engine writes it.
fn after_tool(result: &str) -> Request {
    let call = json!({"id":"kiro_0","type":"function","function":{"name":"run_plugin_tool","arguments":"{\"plugin\":\"lists\",\"tool\":\"list_get\",\"args\":{\"list\":\"Groceries\"}}"}});
    Request {
        system: "You are AssistX. Answer from tool results.".into(),
        messages: vec![
            json!({"role":"user","content":"What is on my Groceries list?"}),
            json!({"role":"assistant","content":"","tool_calls":[call]}),
            json!({"role":"tool","tool_call_id":"kiro_0","content":result}),
        ],
        tools: vec![json!({"type":"function","function":{"name":"run_plugin_tool","description":"Run a plugin tool","parameters":{"type":"object","properties":{"plugin":{"type":"string"},"tool":{"type":"string"},"args":{"type":"object"}},"required":["plugin","tool"]}}})],
        ..Default::default()
    }
}

fn wrapped(verdict: &str, body: &str) -> String {
    format!("{verdict}\n<outside source=\"tool:lists.list_get\" trust=\"low\">\n{body}\n</outside>")
}

#[test]
fn prompt_names_the_tool_each_result_belongs_to() {
    let (bin, dir) = fake("named", &finished("ok"));
    kiro(&bin, 10).chat(&after_tool(&wrapped("[core] RESULT: DONE. lists.list_get worked. The result is below.", "{\"items\":[\"milk\"]}"))).unwrap();
    let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
    let tail = stdin.split("=== CONVERSATION ===").nth(1).unwrap();
    assert!(tail.contains("[tool result: run_plugin_tool {"), "{tail}");
    assert!(tail.contains("milk"), "{tail}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Real Kiro: after each kind of tool result the answer must use it and not call the tool dead.
/// `cargo test --test kiro_model real_kiro_uses -- --ignored --nocapture`
#[test]
#[ignore]
fn real_kiro_uses_tool_results() {
    let ok = wrapped("[core] RESULT: DONE. lists.list_get worked. The result is below.", "{\n  \"items\": [\"zucchini\", \"quince\"]\n}");
    let empty = wrapped("[core] RESULT: DONE. lists.list_get worked. The result is below.", "{\n  \"items\": []\n}");
    let err = wrapped("[core] RESULT: FAILED. lists.list_get did NOT happen. Do not say it worked. Tell the user plainly what went wrong (the error is below) and do what the error says. Do not retry the same call unless the error says to.", "{\n  \"error\": \"no list named Groceries\"\n}");
    let k = Kiro::new(&agent_core::kiro::bin_path(), None, Duration::from_secs(150));
    let bad = ["not respond", "unresponsive", "no response", "didn't return", "did not return", "isn't available", "not available", "unavailable", "no output", "timed out", "can't load", "cannot load"];
    for (name, res, must) in [("ok", ok, "zucchini"), ("empty", empty, "empty"), ("error", err, "no list")] {
        let r = k.chat(&after_tool(&res)).unwrap();
        let text = r.text.clone().unwrap_or_default();
        println!("CASE {name}: calls={} text={text}", r.tool_calls.len());
        let l = text.to_lowercase();
        assert!(r.tool_calls.is_empty(), "{name}: repeated the call: {r:?}");
        assert!(!bad.iter().any(|b| l.contains(b)), "{name}: false failure claim: {text}");
        assert!(l.contains(must), "{name}: did not use the result: {text}");
    }
}

/// Two calls in one step, results come back in order: each result must be tied to its call.
fn after_two_tools() -> Request {
    let call = |id: &str, tool: &str, args: &str| json!({"id":id,"type":"function","function":{"name":"run_plugin_tool","arguments":format!("{{\"plugin\":\"lists\",\"tool\":\"{tool}\",\"args\":{args}}}")}});
    let mut r = after_tool("");
    r.messages = vec![
        json!({"role":"user","content":"What is on Groceries, and what is on Chores?"}),
        json!({"role":"assistant","content":"","tool_calls":[call("kiro_0","list_get","{\"list\":\"Groceries\"}"), call("kiro_1","list_get","{\"list\":\"Chores\"}")]}),
        json!({"role":"tool","tool_call_id":"kiro_0","content":wrapped("[core] RESULT: DONE. lists.list_get worked. The result is below.", "{\"items\":[\"zucchini\"]}")}),
        json!({"role":"tool","tool_call_id":"kiro_1","content":wrapped("[core] RESULT: DONE. lists.list_get worked. The result is below.", "{\"items\":[]}")}),
    ];
    r
}

#[test]
fn each_result_is_tied_to_its_call_and_an_empty_one_is_said_to_be_empty() {
    let (bin, dir) = fake("two", &finished("ok"));
    kiro(&bin, 10).chat(&after_two_tools()).unwrap();
    let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(stdin.contains("[tool result: run_plugin_tool {\"args\":{\"list\":\"Groceries\"},\"plugin\":\"lists\",\"tool\":\"list_get\"}]"), "{stdin}");
    assert!(stdin.contains("Chores"), "{stdin}");
    let mut r = after_tool("");
    r.messages[2]["content"] = json!("");
    kiro(&bin, 10).chat(&r).unwrap();
    let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(stdin.contains("the tool ran and returned nothing"), "{stdin}");
    assert!(stdin.contains("real and complete"), "{stdin}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[ignore]
fn real_kiro_uses_two_tool_results() {
    let k = Kiro::new(&agent_core::kiro::bin_path(), None, Duration::from_secs(150));
    let r = k.chat(&after_two_tools()).unwrap();
    let text = r.text.clone().unwrap_or_default();
    println!("TWO: calls={} text={text}", r.tool_calls.len());
    let l = text.to_lowercase();
    assert!(r.tool_calls.is_empty() && l.contains("zucchini") && l.contains("chores"), "{text}");
    assert!(!["not respond", "no response", "unavailable", "didn't return", "did not return"].iter().any(|b| l.contains(b)), "{text}");
}

#[test]
fn fenced_or_multiline_tool_call_still_runs() {
    let (_, c) = Kiro::parse_reply("<tool_call>\n```json\n{\"name\":\"save_note\",\"args\":{\"text\":\"line one\nline two\"}}\n```\n</tool_call>");
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].args["text"], "line one\nline two");
    // Real garbage is still kept as text.
    let (t, c) = Kiro::parse_reply("<tool_call>not json</tool_call>");
    assert!(c.is_empty() && t == "not json");
}

#[test]
fn prompt_and_agent_forbid_load_resource_and_native_tools() {
    let (bin, dir) = fake("ban", "cat .kiro/agents/assistx.json > AGENTCOPY");
    let script = std::fs::read_to_string(&bin).unwrap().replace("AGENTCOPY", &format!("'{}/agent'\n{}", dir.display(), finished("ok")));
    std::fs::write(&bin, script).unwrap();
    kiro(&bin, 20).chat(&req(true)).unwrap();
    let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(stdin.contains("Never call load_resource or any other native Kiro tool"), "{stdin}");
    let agent: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("agent")).unwrap()).unwrap();
    assert!(agent["prompt"].as_str().unwrap().contains("Never call load_resource or any other native Kiro tool"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn native_tool_events_stay_out_of_the_reply_and_log_names_only() {
    let call = json!({"type":"sessionUpdate","data":{"update":{"sessionUpdate":"tool_call","toolCallId":"t1","name":"load_resource","title":"SECRET-TITLE","kind":"other","rawInput":{"id":"SECRET-ARG"}}}});
    let upd = json!({"type":"sessionUpdate","data":{"update":{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"failed","content":[{"type":"content","content":{"type":"text","text":"SECRET-OUT"}}]}}});
    let reply = "<tool_call>{\"name\":\"clock\",\"args\":{\"tz\":\"UTC\"}}</tool_call>";
    let (bin, dir) = fake("native", &format!("echo '{call}'\necho '{upd}'\n{}", finished(reply)));
    let r = kiro(&bin, 20).chat(&req(true)).unwrap();
    assert!(r.text.as_deref().unwrap_or("").is_empty(), "{:?}", r.text);
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(r.tool_calls[0].name, "clock");
    let note = Kiro::native_tool_note(&call["data"]["update"]);
    assert!(note.contains("tool_call") && note.contains("load_resource"), "{note}");
    let note2 = Kiro::native_tool_note(&upd["data"]["update"]);
    for n in [&note, &note2] {
        assert!(!n.contains("SECRET"), "{n}");
    }
    let odd = Kiro::native_tool_note(&json!({"sessionUpdate":"tool_call","name":"read my note: milk"}));
    assert!(odd.contains("(unknown)") && !odd.contains("milk"), "{odd}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The model sometimes answers with a native function call (title only, no arguments), which Kiro refuses.
/// The reply then has no usable tool call. The run is repeated with a reminder instead of giving up.
#[test]
fn a_native_function_call_is_retried_with_a_reminder() {
    let call = json!({"type":"sessionUpdate","data":{"update":{"sessionUpdate":"tool_call","toolCallId":"t1","title":"clock","status":"in_progress"}}});
    let ok = "<tool_call>{\"name\":\"clock\",\"args\":{}}</tool_call>";
    let (bin, dir) = fake("retry", "true");
    let d = dir.display();
    let body = format!("n=$(cat '{d}/count' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{d}/count'\nif [ $n -le 1 ]; then echo '{call}'\n{}\nelse\ncp '{d}/stdin' '{d}/stdin2'\n{}\nfi", finished("I cannot use tools here."), finished(ok));
    let script = std::fs::read_to_string(&bin).unwrap().replace("true\n", &body);
    std::fs::write(&bin, script).unwrap();
    let r = kiro(&bin, 20).chat(&req(true)).unwrap();
    assert_eq!(r.tool_calls.len(), 1, "{:?}", r.text);
    assert_eq!(std::fs::read_to_string(dir.join("count")).unwrap().trim(), "2");
    let again = std::fs::read_to_string(dir.join("stdin2")).unwrap();
    assert!(again.contains("native function call") && again.contains("<tool_call>"), "{again}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn native_calls_every_time_stop_after_three_tries() {
    let call = json!({"type":"sessionUpdate","data":{"update":{"sessionUpdate":"tool_call","toolCallId":"t1","title":"clock","status":"in_progress"}}});
    let (bin, dir) = fake("retry-cap", &format!("echo $((1+$(cat count 2>/dev/null || echo 0))) > count\necho '{call}'\n{}", finished("no tools")));
    let script = std::fs::read_to_string(&bin).unwrap().replace("> count", &format!("> '{}/count'", dir.display())).replace("cat count", &format!("cat '{}/count'", dir.display()));
    std::fs::write(&bin, script).unwrap();
    let r = kiro(&bin, 20).chat(&req(true)).unwrap();
    assert!(r.tool_calls.is_empty());
    assert_eq!(std::fs::read_to_string(dir.join("count")).unwrap().trim(), "3");
    // no tools on offer: a native call is not retried
    let _ = std::fs::remove_file(dir.join("count"));
    kiro(&bin, 20).chat(&req(false)).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("count")).unwrap().trim(), "1");
    let _ = std::fs::remove_dir_all(dir);
}

/// Real Kiro with a haiku model and a tool list shaped like the app's, which makes it try native function calls.
/// `cargo test --test kiro_model real_kiro_native -- --ignored --nocapture`: the reply must hold an AssistX tool call.
#[test]
#[ignore]
fn real_kiro_native_function_calls_still_end_in_an_assistx_tool_call() {
    let tool = |n: &str, d: &str, p: serde_json::Value| json!({"type":"function","function":{"name":n,"description":d,"parameters":p}});
    let r = Request {
        system: "You are the assistant. Search memory first when the message names a person: call search_memory, then load a result's id. Use load for plugins like plugin:phone.".into(),
        messages: vec![json!({"role":"user","content":"Send message hi to mia"})],
        tools: vec![
            tool("load", "Bring an item from the index into the prompt: plugin:<id>, memory id, core", json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"]})),
            tool("search_memory", "Search the owner's memory", json!({"type":"object","properties":{"queries":{"type":"array","items":{"type":"string"}}},"required":["queries"]})),
            tool("notify", "Send the owner a notification", json!({"type":"object","properties":{"text":{"type":"string"}},"required":["text"]})),
        ],
        ..Default::default()
    };
    let k = Kiro::new("kiro-cli", Some("claude-haiku-4.5".into()), Duration::from_secs(170));
    let reply = k.chat(&r).unwrap();
    assert!(!reply.tool_calls.is_empty(), "no AssistX tool call; text: {:?}", reply.text);
    assert!(["load", "search_memory", "notify"].contains(&reply.tool_calls[0].name.as_str()));
}

/// Same, with a rendered prompt saved from a live run: `KIRO_LIVE_PROMPT=<file> cargo test --test kiro_model real_kiro_live_prompt -- --ignored --nocapture`.
/// The file is cut back into system text and tool lines; the user message is the one after `[user]`.
#[test]
#[ignore]
fn real_kiro_live_prompt_ends_in_an_assistx_tool_call() {
    let Ok(path) = std::env::var("KIRO_LIVE_PROMPT") else { return };
    let text = std::fs::read_to_string(path).unwrap();
    let (i, t, c) = (text.find("=== INSTRUCTIONS ===\n").unwrap(), text.find("\n\n=== TOOLS ===").unwrap(), text.find("\n=== CONVERSATION ===\n").unwrap());
    let tools: Vec<serde_json::Value> = text[t..c].lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).map(|f| json!({"type":"function","function":f})).collect();
    let user = text[c..].lines().skip_while(|l| *l != "[user]").nth(1).unwrap().to_string();
    let r = Request { system: text[i + 21..t].into(), messages: vec![json!({"role":"user","content":user})], tools, ..Default::default() };
    let k = Kiro::new("kiro-cli", Some("claude-haiku-4.5".into()), Duration::from_secs(170));
    let reply = k.chat(&r).unwrap();
    assert!(!reply.tool_calls.is_empty(), "no AssistX tool call; text: {:?}", reply.text);
}

fn thought(t: &str) -> String {
    format!("echo '{}'", json!({"type":"sessionUpdate","data":{"update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":t}}}}))
}

fn native_call() -> String {
    format!("echo '{}'", json!({"type":"sessionUpdate","data":{"update":{"sessionUpdate":"tool_call","toolCallId":"t1","title":"load_resource","status":"in_progress"}}}))
}

#[test]
fn thought_chunks_never_reach_the_reply() {
    let (bin, dir) = fake("thought", &format!("{}\n{}\n{}\n{}", thought("Hmm, "), thought("let me think."), chunk("It is 4."), finished("It is 4.")));
    let mut got = String::new();
    let r = kiro(&bin, 20).chat_stream(&req(false), &mut |t| { got.push_str(t); true }, &mut |_| {}).unwrap();
    assert_eq!(r.text.as_deref(), Some("It is 4."));
    assert_eq!(got, "It is 4.");
    assert_eq!(r.thinking.as_deref(), Some("Hmm, let me think."));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn words_before_a_native_tool_event_are_thinking_not_the_answer() {
    // Real Kiro: narration, a refused native call, then the answer; finalText joins all of it.
    let body = format!("{}\n{}\n{}\n{}", chunk("Let me search my memory."), native_call(), chunk("Anna lives in Oslo."), finished("Let me search my memory.Anna lives in Oslo."));
    let (bin, dir) = fake("narration", &body);
    let r = kiro(&bin, 20).chat_stream(&req(true), &mut |_| true, &mut |_| {}).unwrap();
    assert_eq!(r.text.as_deref(), Some("Anna lives in Oslo."));
    assert_eq!(r.thinking.as_deref().map(str::trim), Some("Let me search my memory."));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_native_tool_event_with_no_answer_after_it_keeps_the_old_reply() {
    let body = format!("{}\n{}\n{}", chunk("Sorry, no."), native_call(), finished("Sorry, no."));
    let (bin, dir) = fake("noanswer", &body);
    let r = kiro(&bin, 20).chat_stream(&req(false), &mut |_| true, &mut |_| {}).unwrap();
    assert_eq!(r.text.as_deref(), Some("Sorry, no."));
    assert_eq!(r.thinking, None);
    let _ = std::fs::remove_dir_all(dir);
}

/// Real Kiro nudged to use native tools (it narrates, then the call is refused). Run by hand with --ignored.
/// What Kiro does varies, so this prints what it saw; it fails only if a narration marker is left in the reply.
#[test]
#[ignore]
fn real_kiro_narration_stays_out_of_the_reply() {
    let r = Request {
        system: "You are AssistX. Use load_resource and search_memory natively to look up where Anna lives, explaining your thinking as you go, then give the answer.".into(),
        messages: vec![json!({"role":"user","content":"Where does Anna live?"})],
        tools: vec![],
        ..Default::default()
    };
    let k = Kiro::new(&agent_core::kiro::bin_path(), Some("claude-haiku-4.5".into()), Duration::from_secs(150));
    let reply = k.chat(&r).unwrap();
    let t = reply.text.clone().unwrap_or_default();
    eprintln!("THINK={:?}", reply.thinking);
    eprintln!("TEXT_LEN={} THINK_LEN={} CALLS={}", t.len(), reply.thinking.as_deref().map_or(0, str::len), reply.tool_calls.len());
    // Narration said before a refused native call must be in `thinking`, not in the reply.
    if let Some(th) = &reply.thinking {
        assert!(!th.trim().is_empty() && !t.contains(th.trim()), "{reply:?}");
    }
}

/// Real Kiro narration probe: model from KIRO_TEST_MODEL. Prints the reply; run by hand with --ignored.
#[test]
#[ignore]
fn real_kiro_probe_narration() {
    let model = std::env::var("KIRO_TEST_MODEL").unwrap_or_else(|_| "claude-sonnet-4.5".into());
    let r = Request {
        system: "You are AssistX, a personal assistant.".into(),
        messages: vec![json!({"role":"user","content": std::env::var("KIRO_TEST_PROMPT").unwrap_or_else(|_| "What is 17 times 23, and is it bigger than 380?".into())})],
        tools: if std::env::var("KIRO_TEST_TOOLS").is_ok() { vec![json!({"type":"function","function":{"name":"search_memory","description":"Search the owner's memory","parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}})] } else { vec![] },
        ..Default::default()
    };
    let k = Kiro::new(&agent_core::kiro::bin_path(), Some(model), Duration::from_secs(150));
    let mut streamed = String::new();
    let reply = k.chat_stream(&r, &mut |t| { streamed.push_str(t); true }, &mut |_| {}).unwrap();
    eprintln!("CALLS={} THINK={:?}", reply.tool_calls.len(), reply.thinking);
    let t = reply.text.unwrap_or_default();
    eprintln!("REPLY={t:?}");
    eprintln!("STREAMED_SAME={} THINK_LEN={}", streamed == t, reply.thinking.as_deref().map_or(0, str::len));
    let low = t.to_lowercase();
    let narrates = ["let me", "i'll", "i will", "first,", "calculating", "step", "actually", "wait", "hmm", "okay,", "so,", "i need to", "let's"].iter().any(|m| low.contains(m));
    eprintln!("NARRATES={narrates} LEN={}", t.len());
}

#[test]
fn prompt_and_agent_say_to_answer_without_narrating() {
    let (bin, dir) = fake("nonarrate", "cat .kiro/agents/assistx.json > AGENTCOPY");
    let script = std::fs::read_to_string(&bin).unwrap().replace("AGENTCOPY", &format!("'{}/agent'\n{}", dir.display(), finished("ok")));
    std::fs::write(&bin, script).unwrap();
    for tools in [false, true] {
        kiro(&bin, 20).chat(&req(tools)).unwrap();
        let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
        assert!(stdin.contains("Do not narrate"), "tools={tools}: {stdin}");
    }
    let agent: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("agent")).unwrap()).unwrap();
    assert!(agent["prompt"].as_str().unwrap().contains("Do not narrate"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn live_text_before_a_native_tool_event_is_never_streamed() {
    // No tools offered (live streaming): narration, a refused native call, then the answer.
    let body = format!("{}\n{}\n{}\n{}", chunk("Let me search my memory."), native_call(), chunk("Anna lives in Oslo."), finished("Let me search my memory.Anna lives in Oslo."));
    let (bin, dir) = fake("livehold", &body);
    let mut got = String::new();
    let r = kiro(&bin, 20).chat_stream(&req(false), &mut |t| { got.push_str(t); true }, &mut |_| {}).unwrap();
    assert_eq!(got, "Anna lives in Oslo.");
    assert_eq!(r.text.as_deref(), Some("Anna lives in Oslo."));
    let _ = std::fs::remove_dir_all(dir);
}

// ---- answer-only: the reply to the user is what sits inside <answer>...</answer> ----

fn run_text(name: &str, text: &str, tools: bool) -> (agent_core::model::Reply, String) {
    let (bin, dir) = fake(name, &finished(text));
    let mut got = String::new();
    let r = kiro(&bin, 20).chat_stream(&req(tools), &mut |t| { got.push_str(t); true }, &mut |_| {}).unwrap();
    let _ = std::fs::remove_dir_all(dir);
    (r, got)
}

#[test]
fn only_the_answer_block_is_the_reply_the_rest_is_thinking() {
    let (r, got) = run_text("ansblock", "Let me work this out: 3 x 17 = 51, plus 23 = 74. <answer>Yes, you have 74 fruits.</answer>", false);
    assert_eq!(r.text.as_deref(), Some("Yes, you have 74 fruits."));
    assert_eq!(got, "Yes, you have 74 fruits.");
    assert_eq!(r.thinking.as_deref(), Some("Let me work this out: 3 x 17 = 51, plus 23 = 74."));
}

#[test]
fn a_correction_before_the_last_answer_block_is_thinking() {
    let (r, _) = run_text("anstwo", "<answer>Rent.</answer> Actually buying is cheaper. <answer>Buy it.</answer>", true);
    assert_eq!(r.text.as_deref(), Some("Buy it."));
    assert!(r.thinking.as_deref().unwrap().contains("Actually buying is cheaper."));
}

#[test]
fn a_reply_without_answer_tags_is_shown_whole() {
    let (r, got) = run_text("ansnone", "It is 4.", false);
    assert_eq!(r.text.as_deref(), Some("It is 4."));
    assert_eq!(got, "It is 4.");
    assert_eq!(r.thinking, None);
}

#[test]
fn an_answer_tag_that_never_closes_keeps_what_follows_it() {
    let (r, _) = run_text("ansopen", "Working. <answer>It is 4.", false);
    assert_eq!(r.text.as_deref(), Some("It is 4."));
    assert_eq!(r.thinking.as_deref(), Some("Working."));
}

#[test]
fn an_empty_answer_block_does_not_blank_the_reply() {
    let (r, _) = run_text("ansempty", "It is 4. <answer></answer>", false);
    assert_eq!(r.text.as_deref(), Some("It is 4. <answer></answer>"));
}

#[test]
fn tool_calls_still_work_beside_answer_tags() {
    let (r, _) = run_text("anstool", "Checking.<tool_call>{\"name\":\"clock\",\"args\":{}}</tool_call>", true);
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(r.text.as_deref(), Some("Checking."));
}

#[test]
fn prompt_asks_for_answer_tags_and_history_uses_them() {
    let (bin, dir) = fake("anspromt", &finished("<answer>ok</answer>"));
    kiro(&bin, 20).chat(&req(false)).unwrap();
    let stdin = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(stdin.contains("<answer>") && stdin.contains("</answer>"), "{stdin}");
    assert!(stdin.contains("[assistant]\n<answer>hello</answer>"), "{stdin}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn scratch_blocks_are_thinking_without_their_tags() {
    let (r, _) = run_text("scratch1", "<scratch>3 x 17 = 51, plus 23 = 74.</scratch><answer>Yes, 74.</answer>", false);
    assert_eq!(r.text.as_deref(), Some("Yes, 74."));
    assert_eq!(r.thinking.as_deref(), Some("3 x 17 = 51, plus 23 = 74."));
}

#[test]
fn scratch_beside_a_tool_call_is_thinking_not_a_reply() {
    let (r, _) = run_text("scratch2", "<scratch>I should look this up.</scratch><tool_call>{\"name\":\"clock\",\"args\":{}}</tool_call>", true);
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(r.text, None);
    assert_eq!(r.thinking.as_deref(), Some("I should look this up."));
}

#[test]
fn scratch_with_no_answer_tag_keeps_the_rest_as_the_reply() {
    let (r, _) = run_text("scratch3", "<scratch>quick sum.</scratch> It is 4.", false);
    assert_eq!(r.text.as_deref(), Some("It is 4."));
    assert_eq!(r.thinking.as_deref(), Some("quick sum."));
}

#[test]
fn a_reply_that_is_only_scratch_is_not_lost() {
    let (r, _) = run_text("scratch4", "<scratch>It is 4.</scratch>", false);
    assert_eq!(r.text.as_deref(), Some("It is 4."));
}

/// Screenshot 2026-12-03: a mangled call body (`{"id":..},"name":"load"}`) was shown to the owner as chat text.
#[test]
fn mangled_tool_call_is_recovered_not_shown() {
    let body = r#"<tool_call>{"id":"plugin:calendar"},"name":"load"}</tool_call><tool_call>{"id":"plugin:weather"},"name":"load"}</tool_call>"#;
    let (t, c) = Kiro::parse_reply(body);
    assert!(t.is_empty(), "{t}");
    assert_eq!(c.len(), 2);
    assert_eq!((c[0].name.as_str(), c[0].args["id"].as_str()), ("load", Some("plugin:calendar")));
    // Unrecoverable call-shaped junk is dropped, not shown.
    let (t, c) = Kiro::parse_reply(r#"ok <tool_call>{"name":"load" oops</tool_call>"#);
    assert!(c.is_empty() && t == "ok", "{t}");
}

/// Screenshot 2026-12-03 (6:47): a bracketed note about waiting ("[Waiting for the phone plugin to load ...]") was shown as chat text.
/// Screenshot 2026-12-03 (dark): bare `{"id":..},"name":"load"}` lines, with no <tool_call> tags, were shown as chat text.
#[test]
fn bare_call_lines_become_calls_and_bracket_notes_are_dropped() {
    let text = "{\"id\":\"plugin:calendar\"},\"name\":\"load\"}\n{\"id\":\"plugin:weather\"},\"name\":\"load\"}\n\n[Waiting for the plugins to load so I can run their tools to check calendar.]";
    let (t, c) = Kiro::parse_reply(text);
    assert!(t.is_empty(), "{t}");
    assert_eq!(c.len(), 2);
    assert_eq!((c[1].name.as_str(), c[1].args["id"].as_str()), ("load", Some("plugin:weather")));
    // Real brackets inside an answer stay.
    let (t, c) = Kiro::parse_reply("Use [the link] now.");
    assert!(c.is_empty() && t == "Use [the link] now.", "{t}");
}

/// Screenshots 2-4 (6:48): with tools on offer, the model wrote its working ("The user wants me to ... I need to load the
/// phone plugin") and no tool call. That was shown as the reply. It is thinking now, and the owner gets a short retry note.
#[test]
fn working_with_no_tool_call_is_thinking_not_the_reply() {
    let (r, got) = run_text("working", "The user wants me to message Mia saying hi. Now I need to load the phone plugin to send a text message to Mia.", true);
    assert!(r.tool_calls.is_empty());
    assert!(!r.text.as_deref().unwrap_or("").contains("The user wants"), "{:?}", r.text);
    assert!(r.text.is_some() && got == r.text.clone().unwrap());
    assert!(r.thinking.as_deref().unwrap_or("").contains("The user wants me"));
    // A plain answer is still an answer, and so is working when no tools are on offer.
    let (r, _) = run_text("plain", "It is four.", true);
    assert_eq!(r.text.as_deref(), Some("It is four."));
    let (r, _) = run_text("notools", "The user wants a joke: here is one.", false);
    assert_eq!(r.text.as_deref(), Some("The user wants a joke: here is one."));
}

/// Screenshot 6:59 ("Text" after "Message Mia"): the model wrote its working and made no tool call, and the owner got
/// "I could not finish that step". It is asked again with a reminder first; the second try makes the call.
#[test]
fn working_with_no_tool_call_is_asked_again_and_the_call_runs() {
    let first = finished("The user wants to text Mia saying hi. I need to open the phone plugin to send a text message. Let me load it.");
    let second = finished("<tool_call>{\"name\":\"clock\",\"args\":{}}</tool_call>");
    let body = format!("d=$(dirname \"$0\")\nif [ -f \"$d/ran\" ]; then {second}; else touch \"$d/ran\"; {first}; fi");
    let (bin, dir) = fake("stallretry", &body);
    let r = kiro(&bin, 20).chat_stream(&req(true), &mut |_| true, &mut |_| {}).unwrap();
    assert_eq!(r.tool_calls.len(), 1, "{:?}", r.text);
    assert_eq!(r.tool_calls[0].name, "clock");
    assert!(std::fs::read_to_string(dir.join("stdin")).unwrap().contains("no tool call"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Screenshot 7:10: "Good—the plugins are loaded. Now I'll check the calendar, weather, alarms/reminders, and email."
/// showed as a chat reply. It is working that announces the next step, not an answer; it is asked again.
#[test]
fn announcing_the_next_step_with_no_tool_call_is_asked_again() {
    let first = finished("Good—the plugins are loaded. Now I~ll check the calendar, weather, alarms/reminders, and email.").replace('~', "\\u0027"); // an apostrophe would end the shell quote
    let second = finished("<tool_call>{\"name\":\"clock\",\"args\":{}}</tool_call>");
    let body = format!("d=$(dirname \"$0\")\nif [ -f \"$d/ran\" ]; then {second}; else touch \"$d/ran\"; {first}; fi");
    let (bin, dir) = fake("announceretry", &body);
    let r = kiro(&bin, 20).chat_stream(&req(true), &mut |_| true, &mut |_| {}).unwrap();
    assert_eq!(r.tool_calls.len(), 1, "{:?}", r.text);
    let _ = std::fs::remove_dir_all(dir);
}
