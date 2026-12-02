//! Home Assistant (smart home) through its REST API, for your own server (docs/03, plugin `home-assistant`).
//!
//! The user stores two secrets: `HA_URL` (their Home Assistant address) and `HA_TOKEN` (a
//! long-lived access token). The core makes the calls and holds the token, so the model and the
//! plugin folder never see it. The one write tool, `call`, always asks first. Ids cannot change
//! the path, and a few dangerous services are refused.

use crate::store;
use crate::App;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const URL_KEY: &str = "HA_URL";
const TOKEN_KEY: &str = "HA_TOKEN";

/// Services the model may never run, even when the user asks (docs/security/safety-rules.md).
const REFUSED: &[(&str, &str)] = &[("homeassistant", "restart"), ("homeassistant", "stop")];
const REFUSED_DOMAINS: &[&str] = &["shell_command", "python_script", "hassio", "rest_command"];

pub async fn call(app: &Arc<App>, tool: &str, args: &Value) -> Result<Value, String> {
    // The easy tools for small models: one call by plain name, no entity ids to look up first.
    match tool {
        "control" => return control(app, args).await,
        "status" => return status(app, args).await,
        _ => {}
    }
    call_raw(app, tool, args).await
}

async fn call_raw(app: &Arc<App>, tool: &str, args: &Value) -> Result<Value, String> {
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
            return Err("Home Assistant is not connected. Install the AssistX integration in Home Assistant (Settings, Integrations, home-assistant), or save its address as the secret HA_URL (like http://homeassistant.local:8123) and a long-lived access token as the secret HA_TOKEN.".to_string());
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

/// `control {name, action, value?}`: the one-step way to run a device.
async fn control(app: &Arc<App>, args: &Value) -> Result<Value, String> {
    let name = s(args, "name").or_else(|| s(args, "entity_id")).ok_or("name is required, like kitchen light")?;
    let action = s(args, "action").ok_or("action is required: on, off, toggle, open, close, lock, unlock, set or activate")?.to_lowercase();
    let action = match action.as_str() {
        "turn_on" | "turn on" | "start" => "on",
        "turn_off" | "turn off" | "stop" => "off",
        "run" | "trigger" => "activate",
        a => a,
    }
    .to_string();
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
    call_raw(app, "call", &json!({ "domain": domain, "service": service, "entity_id": id, "data": data })).await?;
    let now = call_raw(app, "state", &json!({ "entity_id": id })).await.ok().and_then(|v| v["state"].as_str().map(String::from));
    Ok(json!({ "ok": true, "device": friendly, "entity_id": id, "did": format!("{domain}.{service}"), "state_now": now }))
}

/// `status {name}`: what a device is doing right now, by plain name.
async fn status(app: &Arc<App>, args: &Value) -> Result<Value, String> {
    let name = s(args, "name").or_else(|| s(args, "entity_id")).ok_or("name is required, like porch light")?;
    let (id, friendly) = resolve(app, name, "status").await?;
    let st = call_raw(app, "state", &json!({ "entity_id": id })).await?;
    Ok(json!({ "device": friendly, "entity_id": id, "state": st["state"], "attributes": st["attributes"] }))
}

/// "Test connection" in Settings: reads Home Assistant's config and says who answered. Never changes anything.
pub async fn check(app: &Arc<App>) -> Result<Value, String> {
    let r = call(app, "check", &Value::Null).await?;
    Ok(r)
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
                if out.len() < 100 {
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
