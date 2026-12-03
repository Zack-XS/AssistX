//! Kiro CLI chosen but not installed: the page and the turn say so in plain words. Its own file, because it changes AGENT_KIRO_BIN.

use agent_core::config::Config;
use agent_core::models;
use serde_json::json;

#[test]
fn a_missing_kiro_is_reported_honestly() {
    unsafe { std::env::set_var("AGENT_KIRO_BIN", "/nonexistent/kiro-cli") };
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("kiro-missing-{}", agent_core::util::random_hex(4)));
    std::fs::create_dir_all(dir.join("files")).unwrap();
    let mut c = Config::from_env();
    c.model.kind = "openai".into();
    c.data_dir = dir.clone();
    c.server_dir = dir.clone();
    c.files_root = dir.join("files");
    c.term_cwd = dir.clone();
    c.plugins_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins");
    c.prompts_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("prompts");
    let app = agent_core::build(c).unwrap().0;
    models::update(&app, &json!({ "source": "kiro" })).unwrap();
    let d = models::describe(&app);
    assert_eq!(d["sources"][4]["ready"], false);
    assert!(d["sources"][4]["note"].as_str().unwrap().contains("AGENT_KIRO_BIN"));
    let p = d["profiles"].as_array().unwrap().iter().find(|p| p["id"] == "kiro").unwrap();
    assert_eq!(p["ready"], false);
    // The model list fails with words, and the default path still saves.
    let e = agent_core::kiro::list_models().unwrap_err();
    assert!(e.contains("not found"), "{e}");
    models::update(&app, &json!({ "kiro": { "default": "auto" } })).unwrap();
    // A reply fails with the adapter's own message.
    let a = app.models.adapter_for(&app, "kiro", &["chat".into()]).unwrap();
    let r = a.chat(&agent_core::model::Request { system: "s".into(), messages: vec![json!({"role":"user","content":"hi"})], ..Default::default() });
    assert!(r.unwrap_err().contains("not found"));
}
