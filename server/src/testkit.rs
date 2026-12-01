//! Test mode: what a coding agent needs to test memory end to end on a throwaway server
//! (`docs/agents/memory-test.md`). Off unless the server starts with `AGENT_TEST_MODE=1`;
//! when off, every route here answers 404 and the clock never moves.
//!
//! - A fake clock: `util::unix_now()` is the one clock, so shifting it moves reminders, dreaming,
//!   memory dates, "upcoming" turning into "done", quiet hours, idle locking and the rest.
//! - One-call test accounts (the real invite, sign-up and confirm steps, run for you).
//! - `tick`: run the core timer now, instead of waiting 15 seconds, so due jobs and dreaming fire.
//!
//! Never turn this on for a server that holds real data: anyone with the server token can make
//! and delete accounts and set the clock.

use crate::hub::Hub;
use crate::util;
use serde_json::{Value, json};

pub fn enabled() -> bool {
    std::env::var("AGENT_TEST_MODE").is_ok_and(|v| v == "1")
}

/// `90s`, `30m`, `2h`, `3d`, `1w` (a leading `-` goes back in time) to seconds.
pub fn span(text: &str) -> Option<i64> {
    let t = text.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let unit = t.chars().last()?;
    let n: i64 = t[..t.len() - unit.len_utf8()].trim().parse().ok()?;
    let secs = match unit {
        's' => n,
        'm' => n * 60,
        'h' => n * 3600,
        'd' => n * 86_400,
        'w' => n * 604_800,
        _ => return None,
    };
    Some(if neg { -secs } else { secs })
}

pub fn clock_state() -> Value {
    json!({ "enabled": enabled(), "now": util::unix_now(), "iso": util::now_iso(), "real_iso": util::iso(util::real_now()), "shift_secs": util::clock_shift() })
}

/// Body: `{}` reads the clock. `{"set": "2026-03-01T09:00:00Z"}` jumps to a moment. `{"advance": "3d"}` or
/// `{"advance_secs": 600}` moves forward (negative goes back). `{"reset": true}` goes back to the real time.
pub fn clock(body: &Value) -> Result<Value, String> {
    if !enabled() {
        return Err("test mode is off (start the server with AGENT_TEST_MODE=1)".into());
    }
    if body["reset"] == true {
        util::set_clock_shift(0);
    } else if let Some(at) = body["set"].as_str() {
        let ts = crate::detect::parse_iso(at).ok_or("set: use a time like 2026-03-01T09:00:00Z")?;
        util::set_clock_shift(ts - util::real_now());
    } else if let Some(by) = body["advance"].as_str() {
        let secs = span(by).ok_or("advance: use a span like 90s, 30m, 2h, 3d or 1w")?;
        util::set_clock_shift(util::clock_shift() + secs);
    } else if let Some(secs) = body["advance_secs"].as_i64() {
        util::set_clock_shift(util::clock_shift() + secs);
    }
    eprintln!("testkit: clock now {} (shift {}s)", util::now_iso(), util::clock_shift());
    Ok(clock_state())
}

const MIN_PASSPHRASE: &str = "memory test passphrase for ";

/// Make a test account in one call, or sign in to it when the name is taken. Body: `{"username": "alice"}`.
/// Gives `{id, username, token, created}`; the token is `<id>.<secret>`, ready as a Bearer token.
pub fn account(hub: &Hub, body: &Value) -> Result<Value, String> {
    if !enabled() {
        return Err("test mode is off (start the server with AGENT_TEST_MODE=1)".into());
    }
    let name = body["username"].as_str().unwrap_or("").trim().to_lowercase();
    if !name.starts_with("t-") && !name.starts_with("test") {
        return Err("test account names start with t- or test, so a real account is never touched".into());
    }
    let pass = format!("{MIN_PASSPHRASE}{name}");
    if hub.list().iter().any(|a| a["username"] == name.as_str()) {
        let v = hub.login(&name, &pass, "memtest", false)?;
        return Ok(json!({ "id": v["account"], "username": name, "token": v["token"], "created": false }));
    }
    let inv = hub.invite(&name)?;
    let code = inv["invite_code"].as_str().unwrap_or("").to_string();
    let su = hub.signup(&name, &pass, &code)?;
    let key = su["recovery_key"].as_str().unwrap_or("");
    let alnum: Vec<char> = key.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let tail: String = alnum[alnum.len().saturating_sub(8)..].iter().collect();
    let v = hub.confirm(&name, &pass, &tail, "memtest", false)?;
    Ok(json!({ "id": inv["id"], "username": name, "token": v["token"], "created": true }))
}

/// Delete a test account and everything in it (the account's leaving). Only names made by `account`.
pub fn drop_account(hub: &Hub, body: &Value) -> Result<Value, String> {
    if !enabled() {
        return Err("test mode is off (start the server with AGENT_TEST_MODE=1)".into());
    }
    let name = body["username"].as_str().unwrap_or("").trim().to_lowercase();
    if !name.starts_with("t-") && !name.starts_with("test") {
        return Err("only test accounts (t-... or test...) can be dropped here".into());
    }
    let id = hub.list().iter().find(|a| a["username"] == name.as_str()).and_then(|a| a["id"].as_str().map(String::from)).ok_or("no such account")?;
    hub.delete(&id)?;
    Ok(json!({ "deleted": name }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_is_refused_while_test_mode_is_off() {
        // The test run never sets AGENT_TEST_MODE.
        assert!(!enabled());
        assert!(clock(&json!({ "advance": "1d" })).is_err());
        assert_eq!(util::clock_shift(), 0);
    }

    #[test]
    fn spans_read_units_and_signs() {
        assert_eq!(span("90s"), Some(90));
        assert_eq!(span("2h"), Some(7200));
        assert_eq!(span("3d"), Some(259_200));
        assert_eq!(span("1w"), Some(604_800));
        assert_eq!(span("-1d"), Some(-86_400));
        assert_eq!(span("soon"), None);
        assert_eq!(span("d"), None);
    }
}
