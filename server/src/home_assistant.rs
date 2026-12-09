//! Home Assistant (smart home) through its REST API, for your own server (docs/03, plugin `home-assistant`).
//!
//! The user stores two secrets: `HA_URL` (their Home Assistant address) and `HA_TOKEN` (a
//! long-lived access token). The core makes the calls and holds the token, so the model and the
//! plugin folder never see it. The one write tool, `call`, always asks first. Ids cannot change
//! the path, and a few dangerous services are refused.

use crate::store;
use crate::App;
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const URL_KEY: &str = "HA_URL";
const TOKEN_KEY: &str = "HA_TOKEN";
const ACCESS_KEY: &str = "home_assistant.access";
/// Delay between state checks after a service call (tests lower it).
pub static STATE_GAP_MS: AtomicU64 = AtomicU64::new(400);

pub const COMMAND_SUGGESTIONS: &[&str] = &[
    "light.turn_on", "light.turn_off", "light.toggle", "switch.turn_on", "switch.turn_off",
    "fan.turn_on", "fan.turn_off", "climate.set_temperature", "media_player.media_play",
    "media_player.media_pause", "media_player.volume_set", "cover.open_cover", "cover.close_cover",
    "scene.turn_on", "script.turn_on", "lock.lock", "lock.unlock", "vacuum.start", "vacuum.return_to_base",
];

/// Owner-set access rules for devices and service commands. `off` keeps the old behaviour.
/// `allow` means only listed entries may be used; `block` means listed entries are refused.
pub fn access_settings(app: &App) -> Value {
    let stored: Value = app.db.lock().query_row("SELECT value FROM settings WHERE key = ?1", [ACCESS_KEY], |r| r.get::<_, String>(0))
        .ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({}));
    json!({
        "command_mode": stored["command_mode"].as_str().unwrap_or("off"),
        "commands": stored["commands"].as_array().cloned().unwrap_or_default(),
        "device_mode": stored["device_mode"].as_str().unwrap_or("off"),
        "devices": stored["devices"].as_array().cloned().unwrap_or_default(),
    })
}

pub fn save_access_settings(app: &App, body: &Value) -> Result<Value, String> {
    let old = access_settings(app);
    let mode = |v: &Value, key: &str| -> Result<String, String> {
        let m = v[key].as_str().unwrap_or_else(|| old[key].as_str().unwrap_or("off"));
        if !["off", "allow", "block"].contains(&m) {
            return Err(format!("{key} must be off, allow or block"));
        }
        Ok(m.to_string())
    };
    let list = |v: &Value, key: &str, devices: bool| -> Result<Vec<String>, String> {
        let Some(a) = v[key].as_array() else { return Ok(old[key].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).collect()) };
        if a.len() > 500 {
            return Err(format!("{key} may hold at most 500 entries"));
        }
        let mut out = vec![];
        for x in a {
            let s = x.as_str().unwrap_or("").trim().to_ascii_lowercase();
            let ok = if devices { entity_ok(&s) } else { !s.is_empty() && s.len() <= 80 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._*".contains(c)) };
            if !ok {
                return Err(format!("{key} has an invalid entry: {}", x.as_str().unwrap_or("")));
            }
            if !out.contains(&s) { out.push(s); }
        }
        Ok(out)
    };
    let settings = json!({
        "command_mode": mode(body, "command_mode")?,
        "commands": list(body, "commands", false)?,
        "device_mode": mode(body, "device_mode")?,
        "devices": list(body, "devices", true)?,
    });
    app.db.lock().execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", params![ACCESS_KEY, settings.to_string()]).map_err(|e| e.to_string())?;
    crate::audit::event(app, "home_assistant.access", json!({
        "command_mode": settings["command_mode"], "commands": settings["commands"].as_array().map_or(0, Vec::len),
        "device_mode": settings["device_mode"], "devices": settings["devices"].as_array().map_or(0, Vec::len),
    }));
    Ok(settings)
}

fn rule_hit(rule: &str, domain: &str, service: &str) -> bool {
    rule == "*" || rule == service || rule == domain || rule == format!("{domain}.{service}") || rule == format!("{domain}.*")
}

fn command_allowed(app: &App, domain: &str, service: &str) -> bool {
    let s = access_settings(app);
    let mode = s["command_mode"].as_str().unwrap_or("off");
    if mode == "off" { return true; }
    let hit = s["commands"].as_array().into_iter().flatten().filter_map(|r| r.as_str()).any(|r| rule_hit(r, domain, service));
    mode == "block" && !hit || mode == "allow" && hit
}

fn device_allowed(app: &App, entity_id: &str) -> bool {
    let s = access_settings(app);
    let mode = s["device_mode"].as_str().unwrap_or("off");
    if mode == "off" { return true; }
    let hit = s["devices"].as_array().into_iter().flatten().any(|d| d.as_str() == Some(entity_id));
    mode == "block" && !hit || mode == "allow" && hit
}

fn access_error(what: &str) -> String {
    format!("{what} is not allowed by your Home Assistant access settings. The owner can change them in Settings, Skills, Home Assistant.")
}

fn check_access(app: &App, domain: &str, service: &str, entity: Option<&str>) -> Result<(), String> {
    if !command_allowed(app, domain, service) {
        return Err(access_error(&format!("{domain}.{service}")));
    }
    if let Some(e) = entity
        && !device_allowed(app, e)
    {
        return Err(access_error(e));
    }
    Ok(())
}

fn filter_entities(app: &App, mut r: Value) -> Value {
    if let Some(list) = r["entities"].as_array() {
        let keep: Vec<Value> = list.iter().filter(|e| e["entity_id"].as_str().is_some_and(|id| device_allowed(app, id))).cloned().collect();
        r["matched"] = json!(keep.len());
        r["truncated"] = json!(false);
        r["entities"] = json!(keep);
    }
    r
}

/// Every device Home Assistant reports, for the settings picker. Deliberately unfiltered:
/// the owner must be able to see what they are allowing or blocking.
pub async fn devices(app: &Arc<App>) -> Result<Value, String> {
    let r = call_raw(app, "entities", &json!({ "all": true })).await?;
    Ok(json!({ "devices": r["entities"], "commands": COMMAND_SUGGESTIONS }))
}

/// Services the model may never run, even when the user asks (docs/security/safety-rules.md).
const REFUSED: &[(&str, &str)] = &[("homeassistant", "restart"), ("homeassistant", "stop")];
const REFUSED_DOMAINS: &[&str] = &["shell_command", "python_script", "hassio", "rest_command"];

pub async fn call(app: &Arc<App>, tool: &str, args: &Value) -> Result<Value, String> {
    call_with_context(app, tool, args, false).await
}

/// Same, with whether the turn has read outside content. Automations created from such a turn are
/// refused: a web page or mail must not be able to schedule a device action.
pub async fn call_with_context(app: &Arc<App>, tool: &str, args: &Value, outside: bool) -> Result<Value, String> {
    match tool {
        "control" => return control(app, args).await,
        "status" => return status(app, args).await,
        "automate" => return automate(app, args, outside).await,
        "automations" => return automations(app),
        "cancel_automation" => return cancel_automation(app, args),
        _ => {}
    }
    let r = call_raw(app, tool, args).await?;
    Ok(if tool == "entities" { filter_entities(app, r) } else { r })
}

async fn call_raw(app: &Arc<App>, tool: &str, args: &Value) -> Result<Value, String> {
    // Enforce the owner's device/command rules before either the integration or direct address path.
    if tool == "call" {
        let (domain, service) = check_call(args)?;
        // When device rules are on, a call must name its entities directly. Area, label and
        // device targets could otherwise reach devices the owner did not select.
        let access = access_settings(app);
        if access["device_mode"].as_str().unwrap_or("off") != "off" {
            let data = &args["data"];
            for k in ["area_id", "device_id", "floor_id", "label_id"] {
                if !data[k].is_null() {
                    return Err(access_error("an area, label or device target"));
                }
            }
            let ids: Vec<&str> = match &args["entity_id"] {
                Value::String(s) => vec![s.as_str()],
                Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
                _ => match &data["entity_id"] {
                    Value::String(s) => vec![s.as_str()],
                    Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
                    _ => vec![],
                },
            };
            if ids.is_empty() || ids.iter().any(|e| !entity_ok(e) || !device_allowed(app, e)) {
                return Err(access_error("a call without a directly named, allowed entity_id"));
            }
        }
        let target = args["entity_id"].as_str().or_else(|| args["data"]["entity_id"].as_str());
        check_access(app, domain, service, target)?;
    } else if tool == "state" {
        let id = s(args, "entity_id").ok_or("entity_id is required (from entities)")?;
        if !device_allowed(app, id) {
            return Err(access_error(id));
        }
    }
    // Two ways in. The Home Assistant integration dials out to this server (works behind any router);
    // otherwise the core calls the saved HA_URL itself. The integration wins when it is online.
    if crate::nodes::ha_online(app) {
        if matches!(tool, "entities" | "state" | "call" | "check") {
            if tool == "call" {
                check_call(args)?; // the same refusals here as on Home Assistant's side
            }
            let mut r = crate::nodes::call_ha(app, tool, args).await?;
            if tool == "check" {
                r["via"] = json!("integration");
            }
            return Ok(r);
        }
        return Err(format!("home-assistant has no tool {tool}"));
    }
    let (app, tool, args) = (app.clone(), tool.to_string(), args.clone());
    tokio::task::spawn_blocking(move || {
        let url = store::secret_get(&app, URL_KEY).filter(|k| !k.trim().is_empty());
        let token = store::secret_get(&app, TOKEN_KEY).filter(|k| !k.trim().is_empty());
        let (Some(url), Some(token)) = (url, token) else {
            return Err("Home Assistant is not connected. Install the AssistX integration in Home Assistant (Settings, Skills, home-assistant), or save its address as the secret HA_URL (like http://homeassistant.local:8123) and a long-lived access token as the secret HA_TOKEN.".to_string());
        };
        let base = base_url(&url)?;
        // The engine already logs every tool call and its result (docs/quality/logging.md).
        let mut r = run(&base, token.trim(), &tool, &args)?;
        if tool == "check" {
            r["via"] = json!("address");
        }
        Ok(r)
    })
    .await
    .map_err(|e| e.to_string())?
}

const WORD_STOP: &[&str] = &["the", "my", "a", "an", "in", "of", "to", "please", "turn", "switch", "set", "is", "are", "on", "off"];

/// Domains each action may touch, so a sensor with a similar name is never picked.
fn action_domains(action: &str) -> &'static [&'static str] {
    match action {
        "lock" | "unlock" => &["lock"],
        "open" | "close" => &["cover", "lock"],
        "set" => &["light", "climate", "cover", "fan", "media_player", "input_number", "number"],
        "activate" | "run" => &["scene", "script"],
        "status" => &["light", "switch", "fan", "cover", "lock", "climate", "sensor", "binary_sensor", "media_player", "scene", "script", "input_boolean", "automation", "weather", "humidifier", "vacuum", "alarm_control_panel"],
        _ => &["light", "switch", "fan", "cover", "scene", "script", "input_boolean", "media_player", "climate", "automation", "humidifier"],
    }
}

/// Find one device from plain words ("kitchen light"). Works the same through the integration or the saved address.
async fn resolve(app: &Arc<App>, name: &str, action: &str) -> Result<(String, String), String> {
    let name = name.trim();
    if entity_ok(name) {
        if !device_allowed(app, name) {
            return Err(access_error(name));
        }
        let st = call_raw(app, "state", &json!({ "entity_id": name })).await?;
        let fr = st["attributes"]["friendly_name"].as_str().unwrap_or(name).to_string();
        return Ok((name.to_string(), fr));
    }
    let lower = name.to_lowercase();
    let words: Vec<String> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1 && !WORD_STOP.contains(w)).map(String::from).collect();
    if words.is_empty() {
        return Err("name is required, like kitchen light".into());
    }
    let allowed = action_domains(action);
    let mut keep: Option<Vec<(String, String)>> = None;
    for w in &words {
        let mut hits = Vec::new();
        for q in [w.clone(), w.trim_end_matches('s').to_string()] {
            let r = call_raw(app, "entities", &json!({ "search": q })).await?;
            for e in r["entities"].as_array().into_iter().flatten() {
                let id = e["entity_id"].as_str().unwrap_or_default();
                if allowed.contains(&id.split('.').next().unwrap_or_default()) {
                    hits.push((id.to_string(), e["name"].as_str().unwrap_or(id).to_string()));
                }
            }
            if !hits.is_empty() {
                break;
            }
        }
        if hits.is_empty() {
            continue; // a word that matches nothing ("lights" for light) is skipped, not fatal
        }
        keep = Some(match keep {
            None => hits,
            Some(prev) => {
                let both: Vec<_> = prev.iter().filter(|p| hits.iter().any(|h| h.0 == p.0)).cloned().collect();
                if both.is_empty() {
                    // Words point at different devices: never keep one silently, let the caller ask.
                    let new: Vec<_> = hits.into_iter().filter(|h| !prev.iter().any(|p| p.0 == h.0)).collect();
                    [prev, new].concat()
                } else {
                    both
                }
            }
        });
    }
    let found = keep.unwrap_or_default();
    match found.len() {
        0 => Err(format!("No device matches \"{name}\". Try status or entities with one short word to see the names.")),
        1 => Ok(found[0].clone()),
        _ => {
            let exact: Vec<_> = found.iter().filter(|f| f.1.to_lowercase() == lower).collect();
            if exact.len() == 1 {
                return Ok(exact[0].clone());
            }
            let list: Vec<String> = found.iter().take(8).map(|f| format!("{} ({})", f.1, f.0)).collect();
            Err(format!("Several devices match: {}. Call again with the exact name or the entity_id.", list.join(", ")))
        }
    }
}

fn normalize_action(action: &str) -> String {
    match action.trim().to_lowercase().as_str() {
        "turn_on" | "turn on" | "start" => "on".into(),
        "turn_off" | "turn off" | "stop" => "off".into(),
        "run" | "trigger" => "activate".into(),
        a => a.into(),
    }
}

fn state_available(state: &str) -> bool {
    !matches!(state, "" | "unknown" | "unavailable")
}

/// What the device should report after this action, when it has such a state.
fn expected_state(action: &str, domain: &str, before: &str) -> Option<&'static str> {
    match action {
        "on" => Some("on"),
        "off" => Some("off"),
        "lock" => Some("locked"),
        "unlock" => Some("unlocked"),
        "open" => Some("open"),
        "close" => Some("closed"),
        "set" if domain == "light" => Some("on"),
        "toggle" => match before {
            "on" => Some("off"),
            "off" => Some("on"),
            "locked" => Some("unlocked"),
            "unlocked" => Some("locked"),
            "open" => Some("closed"),
            "closed" => Some("open"),
            _ => None,
        },
        _ => None,
    }
}

/// Read the current Home Assistant state. Control verifies by polling this rather than
/// assuming the service call's first response is the device's final state.
async fn fresh_state(app: &Arc<App>, id: &str) -> Result<Value, String> {
    call_raw(app, "state", &json!({ "entity_id": id })).await
}

/// `control {name, action, value?}`: the one-step way to run a device.
async fn control(app: &Arc<App>, args: &Value) -> Result<Value, String> {
    let name = s(args, "name").or_else(|| s(args, "entity_id")).ok_or("name is required, like kitchen light")?;
    let action = normalize_action(s(args, "action").ok_or("action is required: on, off, toggle, open, close, lock, unlock, set or activate")?);
    if !["on", "off", "toggle", "open", "close", "lock", "unlock", "set", "activate"].contains(&action.as_str()) {
        return Err("action must be one of: on, off, toggle, open, close, lock, unlock, set, activate".into());
    }
    let value = args["value"].as_f64().or_else(|| args["value"].as_str().and_then(|v| v.trim().trim_end_matches('%').parse().ok()));
    if action == "set" && value.is_none() {
        return Err("value is required with set, like 30 for 30% brightness or 21 for 21 degrees".into());
    }
    let (id, friendly) = resolve(app, name, &action).await?;
    let domain = id.split('.').next().unwrap_or_default().to_string();
    let (service, data): (&str, Value) = match (action.as_str(), domain.as_str()) {
        ("on" | "activate", "cover") => ("open_cover", json!({})),
        ("off", "cover") | ("close", "cover") => ("close_cover", json!({})),
        ("open", "cover") => ("open_cover", json!({})),
        ("lock", "lock") | ("close", "lock") => ("lock", json!({})),
        ("unlock", "lock") | ("open", "lock") => ("unlock", json!({})),
        ("on" | "off", "lock") => return Err("For a lock say lock or unlock, not on or off.".into()),
        ("on" | "activate", _) => ("turn_on", json!({})),
        ("off", _) => ("turn_off", json!({})),
        ("toggle", _) => ("toggle", json!({})),
        ("set", "light") => ("turn_on", json!({ "brightness_pct": value.unwrap_or(0.0).clamp(0.0, 100.0) })),
        ("set", "climate") => ("set_temperature", json!({ "temperature": value })),
        ("set", "cover") => ("set_cover_position", json!({ "position": value.unwrap_or(0.0).clamp(0.0, 100.0) })),
        ("set", "fan") => ("set_percentage", json!({ "percentage": value.unwrap_or(0.0).clamp(0.0, 100.0) })),
        ("set", "media_player") => ("volume_set", json!({ "volume_level": (value.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) })),
        ("set", "input_number" | "number") => ("set_value", json!({ "value": value })),
        _ => return Err(format!("Cannot {action} {friendly} ({id}).")),
    };
    // "unknown" is normal for scenes, scripts and buttons until first used, so only "unavailable" blocks.
    let before = call_raw(app, "state", &json!({ "entity_id": id })).await?;
    if matches!(before["state"].as_str(), Some("unavailable")) {
        return Err(format!("{friendly} ({id}) is unavailable right now, so nothing was changed. Tell the user it looks offline; do not retry."));
    }
    let before_state = before["state"].as_str().unwrap_or("").to_string();
    call_raw(app, "call", &json!({ "domain": domain, "service": service, "entity_id": id, "data": data })).await?;
    let want = expected_state(&action, &domain, &before_state);
    let mut st = fresh_state(app, &id).await?;
    let mut now = st["state"].as_str().unwrap_or("").to_string();
    if want.is_some_and(|w| w != now) {
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(STATE_GAP_MS.load(Ordering::Relaxed))).await;
            st = fresh_state(app, &id).await?;
            now = st["state"].as_str().unwrap_or("").to_string();
            if want == Some(now.as_str()) {
                break;
            }
        }
    }
    let confirmed = want.map(|w| w == now);
    let mut note = String::new();
    if !state_available(&now) {
        note = "Home Assistant accepted the command, but the device is unavailable or has no state. That is not the same as off. Check the device and Home Assistant before saying it changed.".into();
    } else if confirmed == Some(false) {
        note = format!("Home Assistant accepted the command, but the device still reports \"{now}\" rather than \"{}\". Do not say it definitely changed; check status again.", want.unwrap_or(""));
    } else if confirmed.is_none() {
        note = "Home Assistant accepted the command. This device has no simple on/off state to confirm it.".into();
    }
    Ok(json!({
        "ok": true,
        "command_accepted": true,
        "device": friendly,
        "entity_id": id,
        "did": format!("{domain}.{service}"),
        "state_now": now,
        "state_verified": confirmed,
        "state_available": state_available(&now),
        "last_changed": st["last_changed"],
        "last_updated": st["last_updated"],
        "note": note,
    }))
}

/// `status {name}`: what a device is doing right now, by plain name.
async fn status(app: &Arc<App>, args: &Value) -> Result<Value, String> {
    let name = s(args, "name").or_else(|| s(args, "entity_id")).ok_or("name is required, like porch light")?;
    let (id, friendly) = resolve(app, name, "status").await?;
    let st = fresh_state(app, &id).await?;
    let now = st["state"].as_str().unwrap_or("");
    let available = state_available(now);
    Ok(json!({
        "device": friendly,
        "entity_id": id,
        "state": st["state"],
        "available": available,
        "last_changed": st["last_changed"],
        "last_updated": st["last_updated"],
        "attributes": st["attributes"],
        "note": if available { "" } else { "Home Assistant says this entity is unavailable or unknown. That is not proof that it is off; the device or its integration may be down." },
    }))
}

/// "Test connection" in Settings: reads Home Assistant's config and says who answered. Never changes anything.
pub async fn check(app: &Arc<App>) -> Result<Value, String> {
    let r = call(app, "check", &Value::Null).await?;
    Ok(r)
}

// ---------------- scheduled device actions ----------------

/// Actions that can run unattended. Locks, alarms and garage doors stay manual: an automation
/// may only be approved for the safe domains and actions below.
fn automatable(domain: &str, action: &str) -> bool {
    let domain_ok = matches!(domain, "light" | "switch" | "fan" | "climate" | "media_player" | "scene" | "script" | "input_boolean" | "humidifier" | "vacuum");
    let action_ok = matches!(action, "on" | "off" | "toggle" | "set" | "activate");
    domain_ok && action_ok
}

fn service_for(action: &str, domain: &str) -> Option<&'static str> {
    match action {
        "on" | "activate" => Some("turn_on"),
        "off" => Some("turn_off"),
        "toggle" => Some("toggle"),
        "set" => match domain {
            "light" => Some("turn_on"),
            "climate" => Some("set_temperature"),
            "fan" => Some("set_percentage"),
            "media_player" => Some("volume_set"),
            _ => None,
        },
        _ => None,
    }
}

/// Create an automation. The user sees the exact action and trigger on the approval card; that
/// one approval is what lets the action run later without another card.
async fn automate(app: &Arc<App>, args: &Value, outside: bool) -> Result<Value, String> {
    if outside {
        return Err("An automation cannot be created from a turn that read outside content (mail, web, files). Ask the user to say it themselves.".into());
    }
    let name = s(args, "name").or_else(|| s(args, "device")).or_else(|| s(args, "entity_id"))
        .ok_or("device is required: the plain name of a light, switch, fan, scene or other device")?;
    let action = normalize_action(s(args, "action").ok_or("action is required: on, off, toggle, set or activate")?);
    if !matches!(action.as_str(), "on" | "off" | "toggle" | "set" | "activate") {
        return Err("scheduled action must be on, off, toggle, set or activate".into());
    }
    let value = args["value"].as_f64().or_else(|| args["value"].as_str().and_then(|v| v.trim().trim_end_matches('%').parse().ok()));
    if action == "set" && value.is_none() {
        return Err("value is required with set (brightness %, temperature, volume %)".into());
    }
    let (id, friendly) = resolve(app, name, &action).await?;
    let domain = id.split('.').next().unwrap_or("");
    if !automatable(domain, &action) {
        return Err(format!("{friendly} ({id}) cannot be automated with {action}. Locks, alarms and garage doors stay manual; use a light, switch, fan, climate, media player, scene, script or vacuum."));
    }
    let service = service_for(&action, domain).ok_or_else(|| format!("cannot automate {action} for {friendly}"))?;
    check_access(app, domain, service, Some(&id))?;
    let action = json!({ "device": friendly, "entity_id": id, "action": action, "value": value });
    let job = crate::scheduler::create_home_action(app, args, action.clone(), None)?;
    Ok(json!({
        "automation": job,
        "action": action,
        "note": "Automation created. The exact device action you approved runs at the trigger, without another card. Cancel it with scheduler cancel_job or home-assistant cancel_automation.",
    }))
}

fn automations(app: &App) -> Result<Value, String> {
    let jobs: Vec<Value> = crate::scheduler::list_jobs(app, false).into_iter()
        .filter(|j| j["kind"] == "ha_action")
        .map(|j| json!({
            "id": j["id"], "name": j["name"], "status": j["status"], "action": j["action"],
            "next_run": j["next_run"], "next_run_local": j["next_run_local"], "when_text": j["when_text"],
            "last_run": j["last_run"], "last_result": j["last_result"], "runs": j["runs"],
            "trigger": j["trigger"],
        })).collect();
    Ok(json!({ "automations": jobs }))
}

fn cancel_automation(app: &App, args: &Value) -> Result<Value, String> {
    let id = s(args, "id").ok_or("id is required (from automations)")?;
    let job = crate::scheduler::get_job(app, id).ok_or("no such automation")?;
    if job["kind"] != "ha_action" {
        return Err("that job is not a Home Assistant automation".into());
    }
    if crate::scheduler::cancel_job(app, id) {
        crate::audit::event(app, "home_assistant.automation", json!({ "job": id, "cancelled": true }));
        Ok(json!({ "cancelled": id }))
    } else {
        Err("that automation is not active".into())
    }
}

/// Called by the scheduler for a pre-approved job. Only a small action shape is accepted, so a
/// tampered job cannot smuggle a raw service call into the home.
pub async fn run_automation(app: &Arc<App>, action: &Value) -> Result<Value, String> {
    let id = action["entity_id"].as_str().filter(|i| entity_ok(i)).ok_or("the saved automation has no valid device")?;
    let what = action["action"].as_str().unwrap_or("");
    if !matches!(what, "on" | "off" | "toggle" | "set" | "activate") {
        return Err("the saved automation has an invalid action".into());
    }
    let domain = id.split('.').next().unwrap_or("");
    if !automatable(domain, what) {
        return Err("the saved automation targets a device that cannot run unattended".into());
    }
    let service = service_for(what, domain).ok_or("the saved automation has no service")?;
    check_access(app, domain, service, Some(id))?;
    let mut args = json!({ "entity_id": id, "action": what });
    if let Some(v) = action["value"].as_f64() {
        args["value"] = json!(v);
    }
    control(app, &args).await
}

/// A clean base like `http://host:8123`: http or https only, no path, query or login in it.
fn base_url(raw: &str) -> Result<String, String> {
    let t = raw.trim().trim_end_matches('/');
    let rest = t.strip_prefix("http://").or_else(|| t.strip_prefix("https://"));
    let bad = "HA_URL must look like http://homeassistant.local:8123";
    let rest = rest.ok_or(bad)?;
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ']) {
        return Err(bad.into());
    }
    Ok(t.to_string())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).http_status_as_error(false).build().into()
}

fn api(base: &str, token: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let url = format!("{base}{path}");
    let bearer = format!("Bearer {token}");
    let a = agent();
    let mut resp = match body {
        Some(b) => a.post(&url).header("Authorization", &bearer).header("Content-Type", "application/json").send(b.to_string()),
        None => a.get(&url).header("Authorization", &bearer).call(),
    }
    .map_err(|e| format!("Could not reach Home Assistant: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(v);
    }
    Err(match status {
        401 | 403 => "Home Assistant rejected the token. Check HA_TOKEN.".into(),
        404 => "Home Assistant has no such device or service.".into(),
        400 => format!("Home Assistant refused the request: {}", v["message"].as_str().unwrap_or(&text).chars().take(200).collect::<String>()),
        _ => format!("Home Assistant answered {status}"),
    })
}

fn part_ok(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn entity_ok(s: &str) -> bool {
    s.len() <= 128 && s.split_once('.').is_some_and(|(d, n)| part_ok(d) && part_ok(n))
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str().filter(|x| !x.is_empty())
}

/// Check a service call before sending it.
fn check_call(args: &Value) -> Result<(&str, &str), String> {
    let domain = s(args, "domain").filter(|d| part_ok(d)).ok_or("domain is required, like light")?;
    let service = s(args, "service").filter(|d| part_ok(d)).ok_or("service is required, like turn_on")?;
    if REFUSED_DOMAINS.contains(&domain) || REFUSED.contains(&(domain, service)) {
        return Err(format!("{domain}.{service} is not allowed from here."));
    }
    if let Some(e) = args["entity_id"].as_str() {
        if !entity_ok(e) {
            return Err("entity_id looks like light.kitchen; take it from entities".into());
        }
    }
    if !args["data"].is_null() && !args["data"].is_object() {
        return Err("data must be an object".into());
    }
    Ok((domain, service))
}

fn run(base: &str, token: &str, tool: &str, args: &Value) -> Result<Value, String> {
    match tool {
        "entities" => {
            let all = api(base, token, "/api/states", None)?;
            let domain = s(args, "domain").map(str::to_lowercase);
            let search = s(args, "search").map(str::to_lowercase);
            let cap = if args["all"].as_bool() == Some(true) { 2000 } else { 100 };
            let mut out = Vec::new();
            let mut total = 0;
            for e in all.as_array().into_iter().flatten() {
                let id = e["entity_id"].as_str().unwrap_or_default();
                let name = e["attributes"]["friendly_name"].as_str().unwrap_or_default();
                if domain.as_deref().is_some_and(|d| id.split('.').next() != Some(d)) {
                    continue;
                }
                if search.as_deref().is_some_and(|q| !id.to_lowercase().contains(q) && !name.to_lowercase().contains(q)) {
                    continue;
                }
                total += 1;
                if out.len() < cap {
                    out.push(json!({ "entity_id": id, "name": name, "state": e["state"] }));
                }
            }
            Ok(json!({ "entities": out, "matched": total, "truncated": total > out.len() }))
        }
        "state" => {
            let id = s(args, "entity_id").filter(|i| entity_ok(i)).ok_or("entity_id is required (from entities)")?;
            api(base, token, &format!("/api/states/{id}"), None)
        }
        "call" => {
            let (domain, service) = check_call(args)?;
            let mut body = args["data"].as_object().cloned().unwrap_or_default();
            if let Some(e) = args["entity_id"].as_str() {
                body.insert("entity_id".into(), json!(e));
            }
            let changed = api(base, token, &format!("/api/services/{domain}/{service}"), Some(&Value::Object(body)))?;
            Ok(json!({ "ok": true, "changed": changed }))
        }
        "check" => {
            let c = api(base, token, "/api/config", None)?;
            let n = api(base, token, "/api/states", None).map(|v| v.as_array().map_or(0, Vec::len)).unwrap_or(0);
            Ok(json!({ "ok": true, "name": c["location_name"], "version": c["version"], "entities": n }))
        }
        _ => Err(format!("home-assistant has no tool {tool}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_must_be_a_plain_host() {
        assert_eq!(base_url(" http://ha.local:8123/ ").unwrap(), "http://ha.local:8123");
        assert!(base_url("ftp://x").is_err() && base_url("http://u@x").is_err() && base_url("http://x/api").is_err());
    }

    #[test]
    fn ids_cannot_change_the_path() {
        assert!(entity_ok("light.kitchen") && !entity_ok("../x") && !entity_ok("light/x") && !entity_ok("light"));
    }

    #[test]
    fn dangerous_services_are_refused() {
        assert!(check_call(&json!({ "domain": "light", "service": "turn_on", "entity_id": "light.a" })).is_ok());
        assert!(check_call(&json!({ "domain": "homeassistant", "service": "restart" })).is_err());
        assert!(check_call(&json!({ "domain": "shell_command", "service": "x" })).is_err());
        assert!(check_call(&json!({ "domain": "light", "service": "../x" })).is_err());
    }
}
