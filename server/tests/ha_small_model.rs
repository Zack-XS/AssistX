//! Home Assistant tools as a small model uses them: plain names, status first, ambiguity,
//! missing and unavailable devices. Only a loopback fake Home Assistant is ever called.

use agent_core::config::Config;
use agent_core::db::Db;
use agent_core::model::Mock;
use agent_core::{App, home_assistant};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// (entity_id, friendly name, state)
const DEVICES: &[(&str, &str, &str)] = &[
    ("light.kitchen", "Kitchen Light", "on"),
    ("switch.kitchen_fan", "Kitchen Fan", "off"),
    ("sensor.kitchen_temp", "Kitchen Temperature", "21"),
    ("light.bedroom_lamp", "Bedroom Lamp", "off"),
    ("light.hall_lamp", "Hall Lamp", "off"),
    ("media_player.tv", "Living Room TV", "off"),
    ("light.den_a", "Den Light", "off"),
    ("light.den_b", "Den Light", "off"),
    ("light.porch", "Porch Light", "unavailable"),
    ("lock.front_door", "Front Door", "locked"),
    ("scene.movie_time", "Movie Time", "unknown"),
    ("scene.dead_scene", "Dead Scene", "unavailable"),
];

/// A fake Home Assistant on 127.0.0.1. Logs every request line; `POST` lines are device actions.
fn fake_ha() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = vec![0u8; 65536];
            let mut got = 0;
            loop {
                let n = s.read(&mut buf[got..]).unwrap_or(0);
                got += n;
                let text = String::from_utf8_lossy(&buf[..got]).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let len = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                    if got >= i + 4 + len || n == 0 { break; }
                } else if n == 0 { break; }
            }
            let req = String::from_utf8_lossy(&buf[..got]).to_string();
            let first = req.lines().next().unwrap_or("").to_string();
            let mut parts = first.split_whitespace();
            let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
            log.lock().unwrap().push(format!("{method} {path}"));
            let one = |id: &str, name: &str, st: &str| json!({ "entity_id": id, "state": st, "attributes": { "friendly_name": name } });
            let (status, body) = if method == "GET" && path == "/api/states" {
                (200, Value::Array(DEVICES.iter().map(|d| one(d.0, d.1, d.2)).collect()))
            } else if let (true, Some(id)) = (method == "GET", path.strip_prefix("/api/states/")) {
                match DEVICES.iter().find(|d| d.0 == id) {
                    Some(d) => (200, one(d.0, d.1, d.2)),
                    None => (404, json!({})),
                }
            } else if method == "POST" && path.starts_with("/api/services/") {
                (200, json!([]))
            } else {
                (404, json!({}))
            };
            let text = body.to_string();
            let head = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(text.as_bytes());
        }
    });
    (base, seen)
}

fn start(connect: Option<&str>) -> (Arc<App>, tokio::runtime::Runtime) {
    let dir: PathBuf = std::env::temp_dir().join(format!("ha-small-{}", agent_core::util::random_hex(4)));
    std::fs::create_dir_all(dir.join("files")).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut cfg = Config::from_env();
    cfg.port = 9999;
    cfg.bind = "127.0.0.1".into();
    cfg.data_dir = dir.clone();
    cfg.server_dir = dir.clone();
    cfg.plugins_dir = root.join("plugins");
    cfg.prompts_dir = root.join("prompts");
    cfg.model.kind = "mock".into();
    cfg.sandbox = "off".into();
    cfg.dream_every_mins = 0;
    cfg.files_root = dir.join("files");
    cfg.runner_exe = PathBuf::from(env!("CARGO_BIN_EXE_agent-core"));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let app = rt.block_on(async { App::new(cfg, Db::open_memory().unwrap(), Arc::new(Mock::new(&[]))) });
    if let Some(base) = connect {
        assert!(base.starts_with("http://127.0.0.1:"), "tests may only talk to loopback");
        agent_core::store::secret_set(&app, "HA_URL", base);
        agent_core::store::secret_set(&app, "HA_TOKEN", "tok-test");
    }
    (app, rt)
}

fn posts(seen: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    seen.lock().unwrap().iter().filter(|l| l.starts_with("POST")).cloned().collect()
}

#[test]
fn plain_names_find_one_device_and_skip_sensors() {
    let (base, seen) = fake_ha();
    let (app, rt) = start(Some(&base));
    let call = |t: &str, a: Value| rt.block_on(home_assistant::call(&app, t, &a));
    let r = call("control", json!({ "name": "kitchen lights", "action": "off" })).unwrap();
    assert_eq!(r["entity_id"], "light.kitchen", "{r}");
    assert_eq!(posts(&seen), ["POST /api/services/light/turn_off"]);
    // Sensors are never a target for a control action.
    let r = call("control", json!({ "name": "kitchen temp", "action": "off" }));
    assert!(r.is_err(), "{r:?}");
    assert_eq!(posts(&seen).len(), 1, "no second action");
    // A brightness value goes through as a percent.
    let r = call("control", json!({ "name": "bedroom lamp", "action": "set", "value": "30%" })).unwrap();
    assert_eq!(r["did"], "light.turn_on");
    assert!(posts(&seen).len() == 2);
}

#[test]
fn ambiguous_names_never_pick_a_device_silently() {
    let (base, seen) = fake_ha();
    let (app, rt) = start(Some(&base));
    let call = |t: &str, a: Value| rt.block_on(home_assistant::call(&app, t, &a));
    // Two lamps.
    let e = call("control", json!({ "name": "lamp", "action": "on" })).unwrap_err();
    assert!(e.contains("Several devices match") && e.contains("light.bedroom_lamp") && e.contains("light.hall_lamp"), "{e}");
    // Two devices with the very same name.
    let e = call("control", json!({ "name": "den light", "action": "on" })).unwrap_err();
    assert!(e.contains("light.den_a") && e.contains("light.den_b"), "{e}");
    // Words that point at different devices ("bedroom" and "tv") ask instead of keeping one.
    let e = call("control", json!({ "name": "bedroom tv", "action": "on" })).unwrap_err();
    assert!(e.contains("Several devices match"), "{e}");
    assert!(posts(&seen).is_empty(), "nothing was sent to any device: {:?}", seen.lock().unwrap());
    // Status is ambiguous the same way, and still read-only.
    assert!(call("status", json!({ "name": "lamp" })).unwrap_err().contains("Several"));
    // Recovery: the exact entity id from the message works, once.
    let r = call("control", json!({ "name": "light.hall_lamp", "action": "on" })).unwrap();
    assert_eq!(r["entity_id"], "light.hall_lamp");
    assert_eq!(posts(&seen), ["POST /api/services/light/turn_on"]);
}

#[test]
fn missing_and_unavailable_devices_change_nothing_and_say_what_to_do() {
    let (base, seen) = fake_ha();
    let (app, rt) = start(Some(&base));
    let call = |t: &str, a: Value| rt.block_on(home_assistant::call(&app, t, &a));
    let e = call("control", json!({ "name": "garage", "action": "open" })).unwrap_err();
    assert!(e.contains("No device matches") && e.contains("entities"), "{e}");
    let e = call("control", json!({ "name": "light.nope", "action": "on" })).unwrap_err();
    assert!(e.contains("no such device"), "{e}");
    let e = call("control", json!({ "name": "porch light", "action": "on" })).unwrap_err();
    assert!(e.contains("unavailable") && e.contains("nothing was changed"), "{e}");
    // Status still reports it, so the model can tell the user.
    let r = call("status", json!({ "name": "porch light" })).unwrap();
    assert_eq!(r["state"], "unavailable");
    // A lock is only reachable with lock/unlock/open/close, never on/off.
    assert!(call("control", json!({ "name": "front door", "action": "on" })).unwrap_err().contains("No device matches"));
    // Missing value for set, unknown action.
    assert!(call("control", json!({ "name": "bedroom lamp", "action": "set" })).unwrap_err().contains("value"));
    assert!(call("control", json!({ "name": "bedroom lamp", "action": "dance" })).is_err());
    assert!(posts(&seen).is_empty(), "{:?}", seen.lock().unwrap());
}

#[test]
fn status_reads_only_and_refused_services_never_leave_the_core() {
    let (base, seen) = fake_ha();
    let (app, rt) = start(Some(&base));
    let call = |t: &str, a: Value| rt.block_on(home_assistant::call(&app, t, &a));
    let r = call("status", json!({ "name": "front door" })).unwrap();
    assert_eq!((r["entity_id"].as_str(), r["state"].as_str()), (Some("lock.front_door"), Some("locked")));
    assert!(seen.lock().unwrap().iter().all(|l| l.starts_with("GET")), "status only reads");
    let n = seen.lock().unwrap().len();
    assert!(call("call", json!({ "domain": "homeassistant", "service": "restart" })).is_err());
    assert!(call("call", json!({ "domain": "shell_command", "service": "x" })).is_err());
    assert_eq!(seen.lock().unwrap().len(), n);
}

#[test]
fn without_secrets_nothing_is_sent_anywhere() {
    let (_, seen) = fake_ha();
    let (app, rt) = start(None);
    let e = rt.block_on(home_assistant::call(&app, "control", &json!({ "name": "kitchen light", "action": "off" }))).unwrap_err();
    assert!(e.contains("not connected"), "{e}");
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn unknown_scene_runs_but_unavailable_scene_is_refused() {
    let (base, seen) = fake_ha();
    let (app, rt) = start(Some(&base));
    let call = |t: &str, a: Value| rt.block_on(home_assistant::call(&app, t, &a));
    let e = call("control", json!({ "name": "dead scene", "action": "activate" })).unwrap_err();
    assert!(e.contains("unavailable") && e.contains("nothing was changed"), "{e}");
    assert!(posts(&seen).is_empty());
    let r = call("control", json!({ "name": "movie time", "action": "activate" })).unwrap();
    assert_eq!(r["entity_id"], "scene.movie_time");
    assert_eq!(posts(&seen), ["POST /api/services/scene/turn_on"]);
}
