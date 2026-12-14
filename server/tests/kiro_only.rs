//! AssistX exposes one intelligence source (Kiro CLI) and two Kiro models; Claude Sonnet is only the step up for a hard request, with a yes.

use agent_core::config::Config;
use agent_core::{App, models};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", agent_core::util::random_hex(4)));
    std::fs::create_dir_all(d.join("files")).unwrap();
    d
}

fn boot(kind: &str, name: &str) -> Arc<App> {
    let dir = scratch(name);
    let mut c = Config::from_env();
    c.model.kind = kind.into();
    c.allowed_hosts = vec![];
    c.bind = "127.0.0.1".into();
    c.data_dir = dir.clone();
    c.server_dir = dir.clone();
    c.files_root = dir.join("files");
    c.term_cwd = dir.clone();
    c.plugins_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins");
    c.prompts_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("prompts");
    agent_core::build(c).unwrap().0
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn only_kiro_and_its_model_choices_are_offered() {
    let app = boot("openai", "kiro-only-list");
    let d = models::describe(&app);
    assert_eq!(ids(&d["sources"]), ["kiro"]);
    assert_eq!(d["sources"][0]["label"], "Kiro CLI");
    assert_eq!(d["source"], Value::Null, "an openai server has no source until one is picked");
    assert_eq!(ids(&d["kiro"]["models"]), ["amazon-ergo", "claude-haiku-5.5"]);
    assert_eq!(d["kiro"]["models"][0]["label"], "Amazon Ergo");
    assert_eq!(d["kiro"]["models"][1]["label"], "Claude Haiku");
}

#[test]
fn a_hard_request_may_move_up_to_sonnet_only_with_a_yes() {
    let app = boot("openai", "kiro-step-up");
    models::update(&app, &json!({ "source": "kiro", "kiro": { "default": "claude-haiku-5.5" } })).unwrap();
    let (next, needs_yes) = models::next_up(&app, "kiro", "kiro").expect("Sonnet is one step up");
    assert_eq!((next.id.as_str(), next.model.as_str(), needs_yes), ("kiro-smart", "claude-sonnet-5.5", true), "more credits: the user says yes first");
    assert!(models::next_up(&app, "kiro-smart", "kiro").is_none(), "nothing above Sonnet");
    assert!(models::ready(&app, &next) == agent_core::kiro::installed());
    // Sonnet is only the step up, never a pick: the picker keeps the owner's two.
    assert!(models::update(&app, &json!({ "kiro": { "default": "claude-sonnet-5.5" } })).is_err());
}

#[test]
fn kiro_answers_chats_and_jobs_with_the_picked_model() {
    let app = boot("openai", "kiro-only-pick");
    let d = models::update(&app, &json!({ "source": "kiro", "kiro": { "default": "claude-haiku-5.5" } })).unwrap();
    assert_eq!(d["source"], "kiro");
    assert_eq!(d["kiro"]["default"], "claude-haiku-5.5");
    assert_eq!(models::get(&app, "kiro").unwrap().model, "claude-haiku-5.5");
    assert_eq!(models::mode_for(&app, "t"), "kiro");
    assert_eq!(models::pick(&app, "auto-mix", Some("thanks"), false), "kiro", "light chat does not go to a local model");
    assert_eq!(models::pick(&app, "auto-mix", None, true), "kiro", "background work uses Kiro too");
    assert_eq!(models::task_profile(&app, "dreaming").as_deref(), Some("kiro"));
}

#[test]
fn a_kiro_boot_server_uses_kiro_and_amazon_ergo_by_default() {
    let app = boot("kiro", "kiro-only-boot");
    let d = models::describe(&app);
    assert_eq!(d["source"], "kiro");
    assert_eq!(d["source_is_server_default"], true);
    assert_eq!(d["kiro"]["default"], "amazon-ergo");
    assert_eq!(models::pick(&app, &models::mode_for(&app, "t"), Some("hi"), false), "kiro");
}

#[test]
fn other_sources_and_models_are_rejected_and_change_nothing() {
    let app = boot("openai", "kiro-only-validation");
    models::update(&app, &json!({ "source": "kiro", "kiro": { "default": "amazon-ergo" } })).unwrap();
    let before = models::settings(&app);
    for bad in [
        json!({ "source": "local-smart" }),
        json!({ "source": "gemini" }),
        json!({ "kiro": { "default": "auto" } }),
        json!({ "kiro": { "default": "claude-sonnet-5.5" } }),
    ] {
        assert!(models::update(&app, &bad).is_err(), "{bad}");
        assert_eq!(models::settings(&app), before, "rejected request changed settings: {bad}");
    }
    // An empty default means the built-in Amazon Ergo default.
    let d = models::update(&app, &json!({ "kiro": { "default": "" } })).unwrap();
    assert_eq!(d["kiro"]["default"], "amazon-ergo");
}
