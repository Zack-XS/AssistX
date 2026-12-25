//! Regression tests for the five audited memory bugs (reviews/memory-bug-audit-2026-12-02.md).

use agent_core::config::{Config, Limits, ModelConfig};
use agent_core::memory::{self, Entry, Trust};
use agent_core::model::Mock;
use agent_core::{App, db::Db, engine};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

fn app_in(zone: &str) -> Arc<App> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("memfix-{}", agent_core::util::random_hex(4)));
    std::fs::create_dir_all(dir.join("files")).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cfg = Config {
        port: 0, bind: "127.0.0.1".into(), allowed_hosts: vec![], data_dir: dir.clone(), server_dir: dir.clone(),
        plugins_dir: root.join("plugins"), prompts_dir: root.join("prompts"), allowed_origins: vec![],
        model: ModelConfig { kind: "mock".into(), base_url: String::new(), name: "mock".into(), api_key: None },
        limits: Limits::default(), files_root: dir.join("files"), term_allow: vec![], term_cwd: dir.clone(),
        runner_exe: PathBuf::from(env!("CARGO_BIN_EXE_agent-core")), sandbox: "off".into(), timezone: zone.into(),
        quiet_hours: None, notices_per_day: 10, dreaming_hour: 3, sensitive_to_cloud: "ask".into(), dream_every_mins: 0,
        memory_recent: true, memory_core: true, spotify_base: String::new(), oauth_base: String::new(),
        geocode_base: "http://127.0.0.1:9".into(), google_auth_url: String::new(), google_token_url: String::new(),
        google_health_base: String::new(), gmail_base: String::new(), microsoft_auth_url: String::new(), microsoft_token_url: String::new(), outlook_base: String::new(), hevy_base: String::new(), spotify_tracking: false, spotify_poll_secs: 30, tts_url: String::new(), speaker_tts_base: "http://127.0.0.1:9".into(),
    };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let app = rt.block_on(async { App::new(cfg, Db::open_memory().unwrap(), Arc::new(Mock::new(&[]))) });
    std::mem::forget(rt);
    app
}

fn app() -> Arc<App> {
    app_in("UTC")
}

/// A message with the given trust label ("user" or "outside"); returns its id.
fn msg(app: &App, role: &str, trust: &str) -> String {
    app.db.lock().execute("INSERT OR IGNORE INTO threads (id, title, created, model) VALUES ('th', 't', '2026-01-01T00:00:00Z', 'm')", []).unwrap();
    engine::insert_message(app, "th", None, role, trust, &json!({ "text": "hello" }))
}

fn dream(app: &Arc<App>, name: &str, a: Value) -> Value {
    serde_json::from_str(&agent_core::dreaming::tool(app, "run", false, "th", "tu", name, &a)).unwrap()
}

#[test]
fn dream_update_needs_a_source_and_a_lower_trust_source_changes_nothing() {
    let app = app();
    let user = msg(&app, "user", "user");
    let outside = msg(&app, "tool", "outside");
    let e = memory::create(&app.db, Entry { title: "Dentist".into(), summary: "Dentist is Dr Lee".into(), topic_path: "Things".into(), sources: vec![user], ..Default::default() }, Trust::User, "test");

    for args in [
        json!({ "id": e.id, "detail": "Dr Wu" }),
        json!({ "id": e.id, "detail": "Dr Wu", "sources": [] }),
        json!({ "id": e.id, "status": "outdated", "sources": [outside.clone()] }),
        json!({ "id": e.id, "tags": ["x"], "sources": [outside.clone()] }),
        json!({ "id": e.id, "detail": "Dr Wu", "sources": [outside.clone()] }),
    ] {
        let r = dream(&app, "dream_update", args.clone());
        assert!(r["error"].is_string(), "{args} -> {r}");
    }
    let now = memory::get(&app.db, &e.id).unwrap();
    assert_eq!((now.version, now.detail.as_str(), now.status.as_str(), now.source_trust.as_str()), (1, "", "current", "user"));
}

fn profile(app: &App, folder: &str, title: &str) -> Entry {
    memory::find_by_title(&app.db, title, folder).unwrap_or_else(|| panic!("no {title} in {folder}"))
}

#[test]
fn remember_keeps_people_links_on_a_later_call() {
    let app = app();
    let user = msg(&app, "user", "user");
    let src = [user];
    let first = json!({ "name": "Mia", "facts": [{ "text": "solo with Nathan", "date": "2026-12-04", "with": ["Nathan"] }] });
    agent_core::remember::remember(&app, &first, &src, Trust::User, "assistant").unwrap();
    assert!(profile(&app, "People/mia", "Mia profile").people.iter().any(|p| p == "Nathan"));
    agent_core::remember::remember(&app, &json!({ "name": "Mia", "likes": ["tap"] }), &src, Trust::User, "assistant").unwrap();
    let after = profile(&app, "People/mia", "Mia profile");
    assert!(after.people.iter().any(|p| p == "Nathan"), "people were wiped: {:?}", after.people);
    assert!(after.detail.contains("tap"));
    // Same name in other case is not added twice.
    let again = json!({ "name": "Mia", "facts": [{ "text": "lunch with nathan", "date": "2026-12-05", "with": ["nathan"] }] });
    agent_core::remember::remember(&app, &again, &src, Trust::User, "assistant").unwrap();
    assert_eq!(profile(&app, "People/mia", "Mia profile").people.iter().filter(|p| p.eq_ignore_ascii_case("nathan")).count(), 1);
}

#[test]
fn remember_from_an_outside_source_cannot_demote_a_user_profile() {
    let app = app();
    let (user, outside) = (msg(&app, "user", "user"), msg(&app, "tool", "outside"));
    let first = json!({ "name": "Mia", "relation": "friend", "birthday": "2011-03-14" });
    agent_core::remember::remember(&app, &first, &[user], Trust::User, "assistant").unwrap();
    let before = profile(&app, "People/mia", "Mia profile");
    assert_eq!(before.source_trust, "user");

    let claim = json!({ "name": "Mia", "birthday": "2011-04-01", "facts": [{ "text": "dinner", "date": "2026-12-04", "with": ["Sam"] }] });
    let r = agent_core::remember::remember(&app, &claim, &[outside], Trust::Outside, "assistant");
    assert!(r.is_err(), "{r:?}");
    let after = profile(&app, "People/mia", "Mia profile");
    assert_eq!((after.version, &after.detail, &after.source_trust, after.confidence), (before.version, &before.detail, &before.source_trust, before.confidence));
    assert!(after.detail.contains("2011-03-14") && !after.detail.contains("2011-04-01"));
}

#[test]
fn since_and_until_are_days_in_the_users_zone() {
    use agent_core::memory_query::{from_args, run};
    let zone = "America/Los_Angeles";
    let app = app_in(zone);
    let e = memory::create(&app.db, Entry { title: "Evening note".into(), summary: "saved at 6 pm local".into(), topic_path: "Things".into(), ..Default::default() }, Trust::User, "test");
    // 2026-12-02 02:00 UTC is 2026-12-01 18:00 in Los Angeles (UTC-8).
    let at = agent_core::detect::parse_iso("2026-12-02T02:00:00Z").unwrap();
    app.db.lock().execute("UPDATE memory SET updated = ?1 WHERE id = ?2", rusqlite::params![at, e.id]).unwrap();
    let found = |a: Value| run(&app, &from_args(&a, zone).unwrap()).items.len();
    assert_eq!(found(json!({ "until": "2026-12-01" })), 1, "6 pm on Dec 1 local is on Dec 1");
    assert_eq!(found(json!({ "since": "2026-12-01", "until": "2026-12-01" })), 1);
    assert_eq!(found(json!({ "since": "2026-12-02" })), 0, "and not on Dec 2");
    assert_eq!(found(json!({ "until": "2026-11-30" })), 0);
    let q = from_args(&json!({ "since": "2026-12-02" }), zone).unwrap();
    assert_eq!(q.since, agent_core::detect::parse_iso("2026-12-02T08:00:00Z"), "local midnight is 08:00 UTC");
}

#[test]
fn a_filtered_word_search_finds_entries_outside_the_top_candidates() {
    use agent_core::memory_query::{answer, from_args, run};
    let app = app();
    // The filler repeats the word, so it outranks the one real match.
    for i in 0..70 {
        memory::create(&app.db, Entry { title: format!("Filler {i}"), summary: "birthday birthday birthday cake".into(), topic_path: "Things".into(), ..Default::default() }, Trust::User, "test");
    }
    memory::create(&app.db, Entry { title: "Mia profile".into(), summary: "Mia has a birthday in March.".into(), topic_path: "People/mia".into(), ..Default::default() }, Trust::User, "test");
    app.force_index();
    let ask = |a: Value| { let q = from_args(&a, "UTC").unwrap(); let p = run(&app, &q); (p.items.len(), answer(&q, &p)) };
    let (n, ans) = ask(json!({ "query": "birthday", "folder": "People/mia" }));
    assert_eq!((n, ans["total"].as_i64()), (1, Some(1)), "{ans}");
    // Unfiltered it still answers with a page.
    let (n, _) = ask(json!({ "query": "birthday", "limit": 50 }));
    assert_eq!(n, 50);
    // A filter that matches many pages through all of them.
    let (n, ans) = ask(json!({ "query": "birthday", "folder": "Things", "limit": 50, "offset": 50 }));
    assert_eq!((n, ans["total"].as_i64()), (20, Some(70)), "{ans}");
}
