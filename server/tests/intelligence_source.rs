//! Settings, Intelligence: the source picker (Claude and Gemini not built, Proton Bridge, Local (Smart), Kiro CLI)
//! and the Kiro model per job. Kiro is a fake shell script that logs its arguments; no live account is used.

use agent_core::config::Config;
use agent_core::{App, models};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

static INIT: Once = Once::new();

/// One fake `kiro-cli` for the whole file. It appends its arguments to `<dir>/log` and answers a list or a reply.
fn fake_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fake-kiro-source-{}", std::process::id()));
    INIT.call_once(|| {
        std::fs::create_dir_all(&dir).unwrap();
        let list = json!({"models":[
            {"model_name":"auto","description":"Chosen by task","model_id":"auto"},
            {"model_name":"claude-haiku-5.5","description":"Claude","model_id":"claude-haiku-5.5"},
            {"model_name":"gpt-5.6-luna","description":"OpenAI","model_id":"gpt-5.6-luna"}]});
        let reply = json!({"type":"runFinished","data":{"status":"success","finalText":"Hi from fake kiro"}});
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{d}/log'\ncase \"$*\" in *--list-models*) echo '{list}'; exit 0;; esac\ncat > /dev/null\necho '{reply}'\n", d = dir.display());
        let bin = dir.join("kiro-cli");
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        unsafe { std::env::set_var("AGENT_KIRO_BIN", &bin) };
        unsafe { std::env::remove_var("AGENT_KIRO_MODEL") };
    });
    dir
}

fn log_lines(dir: &PathBuf) -> Vec<String> {
    std::fs::read_to_string(dir.join("log")).unwrap_or_default().lines().map(String::from).collect()
}

fn cfg(kind: &str, data: &PathBuf) -> Config {
    let mut c = Config::from_env();
    c.model.kind = kind.into();
    c.allowed_hosts = vec![];
    c.bind = "127.0.0.1".into();
    c.data_dir = data.clone();
    c.server_dir = data.clone();
    c.files_root = data.join("files");
    c.term_cwd = data.clone();
    c.plugins_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins");
    c.prompts_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("prompts");
    c
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", agent_core::util::random_hex(4)));
    std::fs::create_dir_all(d.join("files")).unwrap();
    d
}

fn boot(kind: &str, data: &PathBuf) -> Arc<App> {
    boot_on(kind, data, 0)
}

fn boot_on(kind: &str, data: &PathBuf, port: u16) -> Arc<App> {
    fake_dir();
    let mut c = cfg(kind, data);
    c.port = port; // the Host check wants the port the test server listens on
    agent_core::build(c).unwrap().0
}

fn ids(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_five_sources_and_not_built_states() {
    let app = boot("openai", &scratch("src-list"));
    let d = models::describe(&app);
    assert_eq!(ids(&d, "sources"), ["claude", "gemini", "proton", "local-smart", "kiro"]);
    let labels: Vec<_> = d["sources"].as_array().unwrap().iter().map(|x| x["label"].as_str().unwrap().to_string()).collect();
    assert_eq!(labels, ["Claude (Not Built)", "Gemini (Not Built)", "Proton Bridge", "Local (Smart)", "Kiro CLI"]);
    assert_eq!(d["sources"][0]["built"], false);
    assert_eq!(d["sources"][1]["built"], false);
    assert_eq!(d["source"], Value::Null, "nothing picked yet on an openai server");
    for bad in ["claude", "gemini"] {
        let e = models::update(&app, &json!({ "source": bad })).unwrap_err();
        assert!(e.contains("not built"), "{e}");
    }
    assert!(models::update(&app, &json!({ "source": "gpt" })).is_err());
    assert_eq!(models::describe(&app)["source"], Value::Null, "a refused choice is not saved");
}

#[test]
fn source_is_saved_and_restored_after_restart() {
    let dir = scratch("src-persist");
    let app = boot("openai", &dir);
    models::update(&app, &json!({ "source": "local-smart" })).unwrap();
    drop(app);
    let app = boot("openai", &dir);
    let d = models::describe(&app);
    assert_eq!(d["source"], "local-smart");
    assert_eq!(d["sources"][3]["ready"], true);
    // Local (Smart) is the local-smart profile: a new chat starts on it, and so does every job.
    assert_eq!(models::pick(&app, &models::mode_for(&app, "no-thread"), Some("hi"), false), "local-smart");
    assert_eq!(models::pick(&app, &models::mode_for(&app, "no-thread"), None, true), "local-smart");
    assert_eq!(models::task_profile(&app, "dreaming").as_deref(), Some("local-smart"));
    models::update(&app, &json!({ "source": "" })).unwrap();
    assert_eq!(models::describe(&app)["source"], Value::Null);
}

#[test]
fn proton_bridge_is_the_lumo_bridge_and_says_so_when_missing() {
    // No AGENT_LUMO_URL in this process: the bridge is not set up.
    let app = boot("openai", &scratch("src-proton"));
    models::update(&app, &json!({ "source": "proton" })).unwrap();
    let d = models::describe(&app);
    assert_eq!(d["source"], "proton");
    assert_eq!(d["sources"][2]["ready"], false);
    assert!(d["sources"][2]["note"].as_str().unwrap().contains("AGENT_LUMO_URL"));
    // The chat does not slip onto another model: it asks for the Lumo profile and gets a plain error.
    assert_eq!(models::pick(&app, &models::mode_for(&app, "t"), Some("hi"), false), "lumo");
    let e = app.models.adapter(&app, "lumo").err().unwrap();
    assert!(e.contains("Proton Bridge is not set up"), "{e}");
}

#[test]
fn kiro_settings_are_validated_and_saved() {
    let dir = scratch("src-kiro-set");
    let app = boot("openai", &dir);
    assert!(models::get(&app, "kiro").is_none(), "no Kiro profile until it is the source");
    models::update(&app, &json!({ "source": "kiro", "kiro": { "default": "claude-haiku-5.5", "tasks": { "dreaming": "gpt-5.6-luna", "build": "auto" } } })).unwrap();
    let d = models::describe(&app);
    assert_eq!(d["kiro"]["default"], "claude-haiku-5.5");
    let dream = d["kiro"]["tasks"].as_array().unwrap().iter().find(|t| t["id"] == "dreaming").unwrap();
    assert_eq!(dream["model"], "gpt-5.6-luna");
    assert_eq!(ids(&d["kiro"], "tasks"), ["chat", "dreaming", "background", "build"]);
    for bad in [json!({ "kiro": { "default": "has space" } }), json!({ "kiro": { "tasks": { "chat": "a b" } } }),
                json!({ "kiro": { "tasks": { "nonsense": "auto" } } }), json!({ "kiro": { "tasks": { "plugin:nope": "auto" } } }),
                json!({ "kiro": { "default": "x".repeat(121) } })] {
        assert!(models::update(&app, &bad).is_err(), "{bad}");
    }
    // A plugin job, then "Use default" clears an override.
    models::update(&app, &json!({ "kiro": { "tasks": { "plugin:spotify": "gpt-5.6-luna", "dreaming": null } } })).unwrap();
    let d = models::describe(&app);
    assert_eq!(d["kiro"]["plugin_models"]["spotify"], "gpt-5.6-luna");
    assert_eq!(d["kiro"]["tasks"].as_array().unwrap().iter().find(|t| t["id"] == "dreaming").unwrap()["model"], Value::Null);
    drop(app);
    let app = boot("openai", &dir);
    assert_eq!(models::describe(&app)["kiro"]["default"], "claude-haiku-5.5", "restored after restart");
    assert_eq!(models::kiro_model(&app, &["build".into()]), "auto");
}

#[test]
fn the_task_override_beats_the_default_and_no_override_uses_it() {
    let app = boot("openai", &scratch("src-kiro-pick"));
    assert_eq!(models::kiro_model(&app, &["chat".into()]), "auto", "the default default is auto");
    models::update(&app, &json!({ "source": "kiro", "kiro": { "default": "claude-haiku-5.5", "tasks": { "dreaming": "gpt-5.6-luna", "plugin:spotify": "amazon-ergo" } } })).unwrap();
    let t = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(models::kiro_model(&app, &t(&["dreaming"])), "gpt-5.6-luna");
    assert_eq!(models::kiro_model(&app, &t(&["chat"])), "claude-haiku-5.5", "no override: the default");
    assert_eq!(models::kiro_model(&app, &t(&["background"])), "claude-haiku-5.5");
    assert_eq!(models::kiro_model(&app, &t(&["plugin:spotify", "chat"])), "amazon-ergo", "an active plugin is the most specific");
    assert_eq!(models::kiro_model(&app, &t(&["plugin:weather", "chat"])), "claude-haiku-5.5");
    assert_eq!(models::kiro_model(&app, &[]), "claude-haiku-5.5");
}

#[test]
fn existing_modes_and_openai_stay_as_they_were() {
    let app = boot("openai", &scratch("src-old"));
    let d = models::describe(&app);
    assert_eq!(d["mode"], "auto-mix");
    assert_eq!(ids(&d, "modes"), ["auto-local", "auto-mix", "auto-smart"]);
    assert!(!ids(&d, "profiles").contains(&"kiro".to_string()));
    assert_eq!(models::pick(&app, "auto-mix", Some("thanks"), false), "local-light");
    assert_eq!(models::pick(&app, "auto-mix", Some("help me plan my week"), false), "local");
    assert_eq!(models::mode_for(&app, "t"), "auto-mix");
    models::update(&app, &json!({ "mode": "local-smart" })).unwrap();
    assert_eq!(models::pick(&app, &models::mode_for(&app, "t"), Some("hi"), false), "local-smart");
}

#[test]
fn kiro_works_when_the_server_boots_with_kind_kiro_and_reaches_the_cli() {
    let fake = fake_dir();
    let dir = scratch("src-kiro-boot");
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let _g = rt.enter();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = boot_on("kiro", &dir, port);
    assert!(app.is_routed(), "kind kiro is routed");
    let d = models::describe(&app);
    assert_eq!(d["source"], "kiro", "a kiro server answers through Kiro until another source is chosen");
    assert!(ids(&d, "profiles").contains(&"kiro".to_string()));
    assert_eq!(d["sources"][4]["ready"], true);
    assert_eq!(models::pick(&app, &models::mode_for(&app, "t"), Some("thanks"), false), "kiro", "even a light chat does not go to Ollama");
    // The model list comes from the CLI; a bad list leaves the page a way to type an id.
    let list = agent_core::kiro::list_models().unwrap();
    assert_eq!(list.iter().map(|m| m["id"].as_str().unwrap()).collect::<Vec<_>>(), ["auto", "claude-haiku-5.5", "gpt-5.6-luna"]);
    assert!(agent_core::kiro::parse_models("not json").is_err());
    assert!(agent_core::kiro::parse_models("{\"models\":[]}").is_err());

    // The router builds a Kiro adapter per job; the model reaches `--model`.
    models::update(&app, &json!({ "kiro": { "default": "auto", "tasks": { "dreaming": "gpt-5.6-luna", "build": "claude-haiku-5.5", "plugin:spotify": "amazon-ergo" } } })).unwrap();
    let req = agent_core::model::Request { system: "s".into(), messages: vec![json!({"role":"user","content":"hi"})], ..Default::default() };
    let model_of = |tasks: &[&str]| {
        let before = log_lines(&fake).len();
        let a = app.models.adapter_for(&app, "kiro", &tasks.iter().map(|x| x.to_string()).collect::<Vec<_>>()).unwrap();
        assert_eq!(a.chat(&req).unwrap().text.as_deref(), Some("Hi from fake kiro"));
        let line = log_lines(&fake).split_off(before).pop().expect("the fake was called");
        assert!(line.contains("--trust-tools=") && line.contains("--no-interactive"), "denied tools stay denied: {line}");
        line.split("--model ").nth(1).unwrap().split_whitespace().next().unwrap().to_string()
    };
    assert_eq!(model_of(&["dreaming"]), "gpt-5.6-luna");
    assert_eq!(model_of(&["build"]), "claude-haiku-5.5");
    assert_eq!(model_of(&["plugin:spotify", "chat"]), "amazon-ergo");
    assert_eq!(model_of(&["chat"]), "auto", "no override: the default");
    assert_eq!(model_of(&["background"]), "auto");
    models::update(&app, &json!({ "kiro": { "default": "gpt-5.6-luna" } })).unwrap();
    assert_eq!(model_of(&["background"]), "gpt-5.6-luna");
    assert_eq!(model_of(&["dreaming"]), "gpt-5.6-luna");

    // A whole chat turn over HTTP goes through the router to the fake CLI, with the job's model.
    let (_, owner) = agent_core::auth::create_token(&app.db, agent_core::auth::Scope::Owner, "test");
    let router = agent_core::api::router(app.clone());
    rt.spawn(async move { axum::serve(listener, router).await.unwrap() });
    let call = |method: &str, path: &str, body: Option<Value>| -> Value {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).build().into();
        let url = format!("http://127.0.0.1:{port}{path}");
        let b = body.map(|b| b.to_string()).unwrap_or_default();
        let mut r = match method {
            "GET" => agent.get(&url).header("Authorization", format!("Bearer {owner}")).call(),
            "PATCH" => agent.patch(&url).header("Authorization", format!("Bearer {owner}")).header("Content-Type", "application/json").send(b),
            _ => agent.post(&url).header("Authorization", format!("Bearer {owner}")).header("Content-Type", "application/json").send(b),
        }.unwrap();
        serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap_or(Value::Null)
    };
    let kl = call("GET", "/v1/models/kiro", None);
    assert_eq!(kl["models"].as_array().unwrap_or_else(|| panic!("{kl}")).len(), 3);
    assert_eq!(call("PATCH", "/v1/models", Some(json!({ "kiro": { "tasks": { "chat": "claude-haiku-5.5" } } })))["kiro"]["tasks"][0]["model"], "claude-haiku-5.5");
    let thread = call("POST", "/v1/threads", Some(json!({ "title": "t" })))["id"].as_str().unwrap().to_string();
    let before = log_lines(&fake).len();
    let turn = call("POST", &format!("/v1/threads/{thread}/messages"), Some(json!({ "text": "what is on my list today" })))["turn_id"].as_str().unwrap().to_string();
    let t0 = Instant::now();
    let done = loop {
        let v = call("GET", &format!("/v1/turns/{turn}"), None);
        if ["done", "error"].contains(&v["status"].as_str().unwrap_or("")) { break v; }
        assert!(t0.elapsed() < Duration::from_secs(30), "turn stuck: {v}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(done["status"], "done", "{done}");
    let line = log_lines(&fake).split_off(before).pop().expect("the chat reached the fake CLI");
    assert!(line.contains("--model claude-haiku-5.5"), "the chat override reached --model: {line}");
}

#[test]
fn local_only_never_spawns_kiro_or_reaches_proton_and_a_local_model_answers() {
    let fake = fake_dir();
    let app = boot("openai", &scratch("src-local-only"));
    models::update(&app, &json!({ "source": "kiro", "local_only": true })).unwrap();
    let d = models::describe(&app);
    assert_eq!(d["source"], "kiro");
    assert_eq!(d["local_only"], true, "the page shows its note from these two");
    let before = log_lines(&fake).len();
    // The router asks for Kiro; local-only swaps in the local model before any adapter is built.
    assert_eq!(models::allowed_profile(&app, "kiro"), "local");
    let a = app.models.adapter_for(&app, "kiro", &["chat".to_string()]).unwrap();
    assert!(!a.name().starts_with("kiro-cli"), "not Kiro: {}", a.name());
    assert_eq!(log_lines(&fake).len(), before, "the fake Kiro CLI was never run");
    // Proton Bridge is a cloud source too (not local). The bridge URL is a process-wide env var other tests
    // rely on being unset, so only the page's inputs are checked: source proton, local-only on, not local.
    models::update(&app, &json!({ "source": "proton" })).unwrap();
    let d = models::describe(&app);
    assert_eq!((d["source"].as_str(), d["local_only"].as_bool()), (Some("proton"), Some(true)));
    assert_eq!(log_lines(&fake).len(), before);
    // Local-only off again: Kiro is back.
    models::update(&app, &json!({ "source": "kiro", "local_only": false })).unwrap();
    assert_eq!(models::allowed_profile(&app, "kiro"), "kiro");
}

#[test]
fn a_rejected_combined_update_changes_nothing() {
    let app = boot("openai", &scratch("src-atomic"));
    models::update(&app, &json!({ "source": "local-smart", "mode": "auto-local", "kiro": { "default": "auto" } })).unwrap();
    let snap = || { let d = models::describe(&app); (d["source"].clone(), d["mode"].clone(), d["kiro"].clone(), d["local_only"].clone(), models::settings(&app)) };
    let was = snap();
    for bad in [
        json!({ "source": "kiro", "kiro": { "default": "has space" } }),
        json!({ "source": "kiro", "kiro": { "tasks": { "chat": "ok-id", "nonsense": "auto" } } }),
        json!({ "source": "kiro", "local_only": true, "mode": "no-such-mode" }),
        json!({ "source": "proton", "add": "nim", "cloud": "not-a-profile" }),
        json!({ "add": "nim", "kiro": { "default": "a b" } }),
        json!({ "source": "kiro", "tasks": { "nonsense": "local" } }),
    ] {
        assert!(models::update(&app, &bad).is_err(), "{bad}");
        assert_eq!(snap(), was, "left unchanged by {bad}");
    }
    // A valid combined request still applies every part.
    models::update(&app, &json!({ "source": "kiro", "add": "nim", "mode": "auto-smart", "cloud": "nim", "kiro": { "default": "gpt-5.6-luna", "tasks": { "build": "auto" } } })).unwrap();
    let d = models::describe(&app);
    assert_eq!((d["source"].as_str(), d["mode"].as_str(), d["cloud"].as_str()), (Some("kiro"), Some("auto-smart"), Some("nim")));
    assert_eq!(d["kiro"]["default"], "gpt-5.6-luna");
    assert!(ids(&d, "profiles").contains(&"nim".to_string()));
    models::update(&app, &json!({ "remove": "nim" })).unwrap();
    assert!(!ids(&models::describe(&app), "profiles").contains(&"nim".to_string()));
}

#[test]
fn a_kiro_boot_server_says_its_source_is_the_server_default() {
    let app = boot("kiro", &scratch("src-default-flag"));
    assert_eq!(models::describe(&app)["source_is_server_default"], true);
    models::update(&app, &json!({ "source": "local-smart" })).unwrap();
    assert_eq!(models::describe(&app)["source_is_server_default"], false);
    let app = boot("openai", &scratch("src-default-flag2"));
    assert_eq!(models::describe(&app)["source_is_server_default"], false);
}
