//! Scheduler (docs/00 Scheduler, docs/05 #7): the core timer, jobs, the `scheduler` plugin tools,
//! and unasked messages (`assistant.notice`) with quiet hours and a daily cap.
//!
//! Times are stored as local wall time + zone, so daylight saving does not move them. A job missed
//! while the computer slept runs once on wake, marked late.

use crate::tz::{self, Zone};
use crate::{App, dreaming, util};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::Arc;

pub const SYSTEM_THREAD: &str = "system:scheduler";
const LATE_AFTER_SECS: i64 = 120;
/// An alarm nobody stops is marked missed after this long (seconds).
pub const RING_SECS: i64 = 10 * 60;
pub const DEFAULT_SNOOZE_MINS: i64 = 9;
/// An alarm this late (the server was off) does not ring; one notice says it was missed.
const STALE_ALARM_SECS: i64 = 30 * 60;
/// A phone's clock may run a little ahead of the server's: a Stop for an alarm due this soon still counts.
const EARLY_STOP_SECS: i64 = 120;

/// Columns and tables added after the first release. Safe to run on every start.
pub fn migrate(db: &crate::db::Db) {
    crate::ambient::ensure_noticed_column(db);
    let c = db.lock();
    for col in ["ring INTEGER NOT NULL DEFAULT 0", "sound TEXT", "event_id TEXT", "name TEXT", "last_result TEXT", "last_thread TEXT", "runs INTEGER NOT NULL DEFAULT 0", "fired_at INTEGER", "description TEXT"] {
        let (name, def) = col.split_once(' ').unwrap_or((col, ""));
        let _ = crate::db::add_column(&c, "jobs", name, def);
    }
    for col in ["title TEXT", "silent INTEGER NOT NULL DEFAULT 0", "thread_id TEXT", "job_id TEXT", "rating TEXT", "rating_note TEXT",
        // Reminders that wait for Done: when it was tapped, the repeats left, when the next one is due, how far apart
        // they are, and the first notice of the chain (every repeat points at it).
        "done_at INTEGER", "nag_left INTEGER NOT NULL DEFAULT 0", "nag_next INTEGER", "nag_every INTEGER", "first_n INTEGER"] {
        let (name, def) = col.split_once(' ').unwrap_or((col, ""));
        let _ = crate::db::add_column(&c, "notices", name, def);
    }
    let _ = c.execute_batch(
        "CREATE TABLE IF NOT EXISTS alarm_rings (id TEXT PRIMARY KEY, job_id TEXT NOT NULL, text TEXT NOT NULL, sound TEXT, started INTEGER NOT NULL, status TEXT NOT NULL, ended INTEGER);
         CREATE INDEX IF NOT EXISTS notices_nag ON notices (nag_next) WHERE nag_left > 0;",
    );
    // The ready-made Nightly report asked for "reminders done or missed" before the core knew either; point it at the log.
    let _ = c.execute("UPDATE jobs SET text = ?1 WHERE kind = 'task' AND name = 'Nightly report' AND text = ?2", params![NIGHTLY_TEXT, NIGHTLY_TEXT_OLD]);
}

/// The ready-made Nightly report (see `ensure_reports`), and the words it had before `reminder_log` existed.
const NIGHTLY_TEXT: &str = "Nightly report. Look back on today: calendar events, steps and sleep from health, where I went, and which reminders I marked done or did not (scheduler reminder_log). Then call notify (title Tonight): 2-3 short lines of highlights, anything unfinished, and what tomorrow starts with. Keep it brief.";
const NIGHTLY_TEXT_OLD: &str = "Nightly report. Look back on today: calendar events, steps and sleep from health, where I went, reminders done or missed. Then call notify (title Tonight): 2-3 short lines of highlights, anything unfinished, and what tomorrow starts with. Keep it brief.";

/// Repeats of a reminder that waits for Done: every this many minutes by default, this many times.
pub const NAG_MINUTES: i64 = 10;
pub const NAG_TIMES: i64 = 3;

/// `until_done` on a reminder: `true` (every `NAG_MINUTES`) or the minutes between repeats (5 to 120), with
/// `until_done_times` repeats (1 to 12, default `NAG_TIMES`). None when it is not asked for.
fn until_done_of(a: &Value) -> Result<Option<(i64, i64)>, String> {
    let every = match &a["until_done"] {
        Value::Null | Value::Bool(false) => return Ok(None),
        Value::Bool(true) => NAG_MINUTES,
        Value::Number(n) => n.as_f64().map(|m| m.round() as i64).filter(|m| (5..=120).contains(m)).ok_or("until_done is true, or the minutes between repeats (5 to 120)")?,
        _ => return Err("until_done is true, or the minutes between repeats (5 to 120)".into()),
    };
    let times = match &a["until_done_times"] {
        Value::Null => NAG_TIMES,
        v => v.as_f64().map(|t| t.round() as i64).filter(|t| (1..=12).contains(t)).ok_or("until_done_times is 1 to 12")?,
    };
    Ok(Some((every, times)))
}

/// Put `until_done` into a reminder's schedule (kept with the job, so every time it fires it waits for Done).
fn add_until_done(sched: &mut Value, ud: Option<(i64, i64)>) {
    if let Some((every, times)) = ud {
        sched["until_done"] = json!(every);
        sched["until_done_times"] = json!(times);
    }
}

/// Local wall time for a UTC instant, e.g. `2026-11-14 07:00`.
/// Skip one day of a repeating alarm, reminder or task, or bring it back (`undo`). Every other day stays as it was.
pub fn skip_job_day(app: &App, id: &str, date: &str, undo: bool) -> Result<Value, String> {
    let date = date.trim();
    let ok = date.len() == 10 && date.split('-').count() == 3 && parse_local(&format!("{date} 00:00")).is_some();
    if !ok {
        return Err("date looks like 2026-11-20".into());
    }
    let job = get_job(app, id).filter(|j| j["status"] == "active").ok_or("no such active job")?;
    if job["event_id"].is_string() || !(job["schedule"]["every"].is_string()) {
        return Err("only a job that repeats every day, on chosen days or every week can skip one day".into());
    }
    let mut sched = job["schedule"].clone();
    let mut skip: Vec<String> = sched["skip"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    skip.retain(|d| d != date);
    if !undo {
        skip.push(date.to_string());
        skip.sort();
        skip.dedup();
        let (y, m, d, _) = tz::civil(util::unix_now() - 400 * 86_400);
        let keep_from = format!("{y:04}-{m:02}-{d:02}");
        skip.retain(|d| *d >= keep_from);
    }
    sched["skip"] = json!(skip);
    let tz_name = job["timezone"].as_str().unwrap_or("UTC");
    let next = next_run(&sched, tz_name, util::unix_now());
    app.db.lock().execute("UPDATE jobs SET schedule = ?1, next_run = ?2 WHERE id = ?3", params![sched.to_string(), next, id]).map_err(|e| e.to_string())?;
    let mut v = get_job(app, id).ok_or("job vanished")?;
    v["date"] = json!(date);
    v["skipped"] = json!(!undo);
    Ok(v)
}

/// Jobs that never named a zone of their own follow the account's zone. Run when an account starts, so a change of
/// zone (for example the server moving from Los Angeles to Vancouver, which stopped changing its clocks) takes effect
/// for the reports and reminders already made: their zone is updated and their next time recomputed.
pub fn follow_zone(app: &App) -> usize {
    let now = util::unix_now();
    let rows: Vec<(String, String, String, String, bool)> = {
        let c = app.db.lock();
        let Ok(mut st) = c.prepare("SELECT id, schedule, timezone, kind, next_run IS NULL FROM jobs WHERE status = 'active' AND kind != 'event' AND timezone != ?1") else { return 0 };
        st.query_map([&app.cfg.timezone], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0))).map(|x| x.flatten().collect()).unwrap_or_default()
    };
    let mut n = 0;
    for (id, sched, _old, _kind, waits_for_event) in rows {
        let s: Value = serde_json::from_str(&sched).unwrap_or(Value::Null);
        if s["timezone"].is_string() {
            continue; // this one was set for a zone on purpose
        }
        let next = if waits_for_event || !(s["every"].is_string() || s["every_minutes"].is_number()) { None } else { next_run(&s, &app.cfg.timezone, now) };
        let c = app.db.lock();
        let _ = match next {
            Some(t) => c.execute("UPDATE jobs SET timezone = ?1, next_run = ?2 WHERE id = ?3", params![app.cfg.timezone, t, id]),
            None => c.execute("UPDATE jobs SET timezone = ?1 WHERE id = ?2", params![app.cfg.timezone, id]),
        };
        n += 1;
    }
    n
}

/// The clock for the prompt. A model has no clock of its own and guesses (it said 3:31 PM at 11:32 AM), so every
/// prompt starts with the real local time, the day and the zone.
pub fn now_line(app: &App) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let now = util::unix_now();
    let off = zone(&app.cfg.timezone).offset_at(now);
    let local = now + off;
    let (y, mo, d, secs) = tz::civil(local);
    let (h, m) = ((secs / 3600) as i64, ((secs % 3600) / 60) as i64);
    let (h12, ampm) = (if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" });
    let sign = if off < 0 { '-' } else { '+' };
    // The next days with their dates: small models put "Wednesday" on the wrong date when they
    // count weekdays themselves (a Wednesday meeting landed on Thursday Dec 3).
    let today = local.div_euclid(86_400);
    let week: Vec<String> = (0..8).map(|i| {
        let day = today + i;
        let label = match i { 0 => "today".to_string(), 1 => "tomorrow".to_string(), _ => DAYS[(day + 4).rem_euclid(7) as usize].to_string() };
        format!("{label} = {}", crate::recall::iso_day(day))
    }).collect();
    format!("Now: {} {} {} {}, {}:{:02} {} ({}), UTC{}{:02}:{:02}. Use this for today, tonight and any time you say; never guess the time.\nDays: {}. A day name means the next one in this list; use its date as written.",
        DAYS[(today + 4).rem_euclid(7) as usize], d, MONTHS[(mo as usize).saturating_sub(1).min(11)], y, h12, m, ampm, app.cfg.timezone, sign, off.abs() / 3600, (off.abs() % 3600) / 60, week.join(", "))
}

/// Reminder text as the user should read it. Small models write "Remind the user to take my
/// vitamins."; this gives "Take your vitamins". Drops a leading "remind me/the user to", turns
/// "my/me/I" into "your/you", starts with a capital and drops the end full stop.
pub fn reminder_words(text: &str) -> String {
    let mut t = text.trim().to_string();
    for lead in ["remind the user to ", "remind user to ", "remind me to ", "remind the user that ", "remind me that ", "remind the user about ", "remind me about ", "reminder to ", "reminder: ", "the user should ", "user should "] {
        if t.to_lowercase().starts_with(lead) {
            t = t[lead.len()..].to_string();
            break;
        }
    }
    let swapped: Vec<String> = t.split(' ').map(|w| {
        let core = w.trim_end_matches(['.', ',', '!', '?', ';', ':']);
        let tail = &w[core.len()..];
        let new = match core {
            "my" => "your", "My" => "Your", "me" => "you", "I" => "you", "I'm" => "you're", "mine" => "yours", "myself" => "yourself",
            "the user's" => "your", _ => core,
        };
        format!("{new}{tail}")
    }).collect();
    let mut t = swapped.join(" ").trim().trim_end_matches('.').trim().to_string();
    if let Some(c) = t.chars().next() {
        t = c.to_uppercase().collect::<String>() + &t[c.len_utf8()..];
    }
    if t.is_empty() { text.trim().to_string() } else { t }
}

pub fn local_str(app: &App, utc: i64) -> String {
    let z = zone(&app.cfg.timezone);
    let (y, mo, d, s) = tz::civil(utc + z.offset_at(utc));
    format!("{y:04}-{mo:02}-{d:02} {:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// `days` may be a list of weekday numbers (0 = Sunday) or a word.
fn parse_days(v: &Value) -> Result<Option<Vec<i64>>, String> {
    let list = match v {
        Value::Null => return Ok(None),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "weekdays" => vec![1, 2, 3, 4, 5],
            "weekends" => vec![0, 6],
            "every day" | "daily" | "everyday" => (0..7).collect(),
            "" | "once" => return Ok(None),
            other => {
                // "[2,4,5]", "2,4,5", "tue thu fri", "Tuesday, Thursday and Friday": a small model often sends the list as text.
                let names = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
                let mut found: Vec<i64> = Vec::new();
                for tok in other.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty() && *t != "and") {
                    let d = tok.parse::<i64>().ok().filter(|d| (0..7).contains(d)).or_else(|| names.iter().position(|n| tok.starts_with(n)).map(|p| p as i64));
                    match d {
                        Some(d) => if !found.contains(&d) { found.push(d) },
                        None => return Err(format!("days '{other}' not understood; use a list of 0-6 (0 = Sunday), weekdays, weekends or every day")),
                    }
                }
                if found.is_empty() {
                    return Err(format!("days '{other}' not understood; use a list of 0-6 (0 = Sunday), weekdays, weekends or every day"));
                }
                found
            }
        },
        Value::Array(a) => a.iter().map(|d| d.as_i64().filter(|d| (0..7).contains(d))).collect::<Option<Vec<_>>>().ok_or("days are numbers 0-6, 0 = Sunday")?,
        _ => return Err("days are numbers 0-6, 0 = Sunday".into()),
    };
    if list.is_empty() { Ok(None) } else { Ok(Some(list)) }
}

/// The offset in seconds a zone has at a moment (for tests and displays).
pub fn zone_offset(name: &str, at: i64) -> i64 {
    zone(name).offset_at(at)
}

pub(crate) fn zone(name: &str) -> Zone {
    Zone::load(name).unwrap_or_else(Zone::utc)
}

pub(crate) fn parse_hm(s: &str) -> Option<i64> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    (0..24).contains(&h).then_some(())?;
    (0..60).contains(&m).then_some(h * 3600 + m * 60)
}

/// "2026-11-12 08:30" -> local seconds (as if UTC).
pub(crate) fn parse_local(s: &str) -> Option<i64> {
    let (d, t) = s.trim().split_once([' ', 'T'])?;
    let mut it = d.split('-');
    let (y, mo, da): (i64, u32, u32) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) {
        return None;
    }
    Some(tz::local_midnight(y, mo, da) + parse_hm(&t[..t.len().min(5)])?)
}

/// Next run strictly after `after` (UTC). Schedules:
/// `{"at": "YYYY-MM-DD HH:MM"}` once, `{"every": "day", "at": "HH:MM"}`,
/// `{"every": "week", "weekday": 0-6 (0 = Sunday), "at": "HH:MM"}`, `{"every_minutes": n}`.
pub fn next_run(schedule: &Value, zone_name: &str, after: i64) -> Option<i64> {
    let z = zone(zone_name);
    if let Some(n) = schedule["every_minutes"].as_i64() {
        let n = n.clamp(5, 7 * 24 * 60);
        return Some(after + n * 60);
    }
    match schedule["every"].as_str() {
        None => {
            let local = parse_local(schedule["at"].as_str()?)?;
            let utc = z.local_to_utc(local);
            (utc > after).then_some(utc)
        }
        Some(every) => {
            let at = parse_hm(schedule["at"].as_str().unwrap_or("09:00"))?;
            let local_now = after + z.offset_at(after);
            let (y, m, d, _) = tz::civil(local_now);
            let today = tz::local_midnight(y, m, d);
            let skipped = |day: i64| -> bool {
                let (sy, sm, sd, _) = tz::civil(day);
                schedule["skip"].as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(&format!("{sy:04}-{sm:02}-{sd:02}"))))
            };
            for k in 0..60 {
                let day = today + k * 86_400;
                if skipped(day) {
                    continue;
                }
                if every == "week" {
                    let wd = ((day / 86_400) + 4).rem_euclid(7);
                    if wd != schedule["weekday"].as_i64().unwrap_or(1) {
                        continue;
                    }
                } else if every == "days" {
                    let wd = ((day / 86_400) + 4).rem_euclid(7);
                    if !schedule["days"].as_array().is_some_and(|a| a.iter().any(|d| d.as_i64() == Some(wd))) {
                        continue;
                    }
                } else if every != "day" {
                    return None;
                }
                let utc = z.local_to_utc(day + at);
                if utc > after {
                    return Some(utc);
                }
            }
            None
        }
    }
}

pub fn create_job(app: &App, kind: &str, text: &str, schedule: &Value, outside: bool, created_by: &str, origin: Option<&str>) -> Result<Value, String> {
    create_job_with(app, kind, text, schedule, outside, created_by, origin, &JobExtra::default())
}

/// Ringing and links a job may carry.
#[derive(Default, Clone)]
pub struct JobExtra {
    pub ring: bool,
    pub sound: Option<String>,
    pub event_id: Option<String>,
    /// Fixed first run (calendar jobs compute their own).
    pub next_run: Option<i64>,
    /// A short name for a task ("Morning brief"), shown in the Automation list.
    pub name: Option<String>,
    /// One short line saying what the task does, shown in Upcoming instead of its prompt.
    pub description: Option<String>,
}

/// A plain one-line description from a task prompt: its first sentence, markup stripped, at most 90 characters.
/// The stored prompt is never changed. shortcut: sentence ends are found by punctuation plus a space, so "e.g. " ends early.
pub fn derive_description(text: &str) -> String {
    let line = util::clean_line(text, 400);
    let mut end = line.len();
    for (i, c) in line.char_indices() {
        if matches!(c, '.' | '!' | '?') && line[i + c.len_utf8()..].starts_with(' ') {
            end = i + c.len_utf8();
            break;
        }
    }
    let first = line[..end].trim_end_matches(['.', '!', '?']).trim();
    if first.chars().count() <= 90 {
        return first.to_string();
    }
    let cut: String = first.chars().take(89).collect();
    let cut = cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut).trim_end_matches([',', ';', ':']);
    format!("{cut}\u{2026}")
}

/// An explicit description wins; a task without one gets a derived line; other kinds get none.
fn job_description(kind: &str, explicit: Option<&str>, text: &str) -> Option<String> {
    explicit.map(|d| util::clean_line(d, 90)).filter(|d| !d.is_empty())
        .or_else(|| if kind == "task" { Some(derive_description(text)).filter(|d| !d.is_empty()) } else { None })
}

#[allow(clippy::too_many_arguments)]
pub fn create_job_with(app: &App, kind: &str, text: &str, schedule: &Value, outside: bool, created_by: &str, origin: Option<&str>, x: &JobExtra) -> Result<Value, String> {
    let tzname = schedule["timezone"].as_str().map(String::from).unwrap_or_else(|| app.cfg.timezone.clone());
    if Zone::load(&tzname).is_none() {
        return Err(format!("unknown timezone '{tzname}'"));
    }
    let mut schedule = schedule.clone();
    if let Some(o) = schedule.as_object_mut() {
        o.retain(|_, v| !v.is_null());
    }
    // A task started by a phone notification has no time; it waits for the notification.
    let on_event = schedule["on"].is_string();
    let next: Option<i64> = match x.next_run {
        Some(n) => Some(n),
        None if on_event => None,
        None => Some(next_run(&schedule, &tzname, util::unix_now()).ok_or("could not work out when this runs (is the time in the past?)")?),
    };
    if let Some(s) = &x.sound {
        crate::sounds::check(app, s)?;
    }
    let id = util::new_id("job");
    // A task with no description gets a short one made from its prompt, so lists never show the prompt itself.
    let desc = job_description(kind, x.description.as_deref(), text);
    // Reminders are read by the user: "Remind the user to take my vitamins" becomes "Take your vitamins".
    let tidy = if kind == "task" { text.to_string() } else { reminder_words(text) };
    let text = tidy.as_str();
    // Something from outside content may remind, but never ring (no 3 a.m. alarms from a web page).
    let ring = x.ring && !outside;
    app.db.lock().execute(
        "INSERT INTO jobs (id, kind, text, schedule, timezone, next_run, outside, created, created_by, origin_thread, ring, sound, event_id, name, description) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
        params![id, kind, util::clean_line(text, if kind == "task" { 300 } else { 80 }), schedule.to_string(), tzname, next, outside as i64, util::now_iso(), created_by, origin, ring as i64, x.sound, x.event_id, x.name, desc],
    ).map_err(|e| e.to_string())?;
    if on_event && schedule["on"] == "place" {
        fences_changed(app);
    }
    // `when_text` says plainly whether it repeats, so the reply to the user does too.
    let when_text = next.map(|n| when_words(&local_str(app, n), &repeat_words(&schedule)));
    Ok(json!({ "id": id, "kind": kind, "name": x.name, "next_run": next.map(util::iso), "next_run_local": next.map(|n| local_str(app, n)), "when_text": when_text,
        "note": if when_text.as_deref().is_some_and(|w| w.contains("repeats")) { Some("Tell the user it repeats (see when_text). If they meant one day only, cancel it and use dates instead of days.") } else { None },
        "timezone": tzname, "outside": outside, "ring": ring, "sound": x.sound, "schedule": schedule }))
}

fn job_row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let sched: String = r.get(3)?;
    let sched: Value = serde_json::from_str(&sched).unwrap_or(Value::Null);
    let on = sched["on"].as_str().unwrap_or("time");
    Ok(json!({ "id": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "text": r.get::<_, String>(2)?,
        "schedule": sched.clone(), "timezone": r.get::<_, String>(4)?,
        "next_run": r.get::<_, Option<i64>>(5)?.map(util::iso), "last_run": r.get::<_, Option<i64>>(6)?.map(util::iso),
        "outside": r.get::<_, i64>(7)? != 0, "status": r.get::<_, String>(8)?, "created": r.get::<_, String>(9)?,
        "created_by": r.get::<_, String>(10)?, "ring": r.get::<_, i64>(11)? != 0, "sound": r.get::<_, Option<String>>(12)?,
        "event_id": r.get::<_, Option<String>>(13)?, "next_run_ts": r.get::<_, Option<i64>>(5)?,
        "name": r.get::<_, Option<String>>(14)?, "last_result": r.get::<_, Option<String>>(15)?, "last_thread": r.get::<_, Option<String>>(16)?,
        "runs": r.get::<_, i64>(17)?, "description": r.get::<_, Option<String>>(18)?,
        "trigger": if ["notification", "place", "alarm"].contains(&on) { json!(on) } else { json!("time") },
        "action": sched.get("action").cloned().unwrap_or(Value::Null) }))
}

const JOB_COLS: &str = "id, kind, text, schedule, timezone, next_run, last_run, outside, status, created, created_by, ring, sound, event_id, name, last_result, last_thread, runs, description";

pub fn get_job(app: &App, id: &str) -> Option<Value> {
    app.db.lock().query_row(&format!("SELECT {JOB_COLS} FROM jobs WHERE id = ?1"), [id], job_row).ok()
}

pub fn list_jobs(app: &App, include_system: bool) -> Vec<Value> {
    let c = app.db.lock();
    let mut st = c.prepare(&format!("SELECT {JOB_COLS} FROM jobs WHERE status IN ('active', 'paused') ORDER BY status, next_run")).expect("prepare");
    let mut out: Vec<Value> = st.query_map([], job_row).map(|x| x.flatten().filter(|j| include_system || j["kind"] != "system").collect()).unwrap_or_default();
    drop(st);
    drop(c);
    for j in &mut out {
        if let Some(n) = j["next_run_ts"].as_i64() {
            let local = local_str(app, n);
            j["next_run_local"] = json!(local);
            // Words a small model can repeat without misreading a date ("Sat Nov 28, 06:30, once").
            let repeat = repeat_words(&j["schedule"]);
            j["when_text"] = json!(when_words(&local, &repeat));
        }
        j.as_object_mut().map(|o| o.remove("next_run_ts"));
        // Place jobs carry only a place id; give the name and a plain line, so a small model does
        // not make up a street ("when you arrive at Save-On-Foods, after 17:00").
        if j["schedule"]["on"] == "place" {
            let s = j["schedule"].clone();
            let name = s["place"].as_str().and_then(|p| crate::location::get_place(app, p)).and_then(|p| p["name"].as_str().map(String::from)).unwrap_or_else(|| "a place".into());
            let mut line = format!("when you {} {name}", if s["when"] == "leave" { "leave" } else { "arrive at" });
            if let Some(a) = s["after"].as_str() { line.push_str(&format!(", after {a}")); }
            if let Some(b) = s["before"].as_str() { line.push_str(&format!(", before {b}")); }
            if s["days"].is_array() { line.push_str(&format!(", on {}", days_words(&s["days"]))); }
            if s["once"] == false { line.push_str(", every time"); }
            if let (Some(m), Some(t)) = (s["until_done"].as_i64(), s["until_done_times"].as_i64()) {
                line.push_str(&format!("; {}", until_done_words(m, t)));
            }
            j["place_name"] = json!(name);
            j["when_text"] = json!(line);
        }
        if j["schedule"]["on"] == "alarm" {
            let s = &j["schedule"];
            let label = s["alarm_label"].as_str().unwrap_or("the alarm");
            j["when_text"] = json!(format!("when {label} {}", if s["when"] == "dismiss" { "is dismissed" } else { "rings" }));
        }
        if j["kind"] == "ha_action" {
            let a = &j["action"];
            let what = a["action"].as_str().unwrap_or("control");
            let device = a["device"].as_str().or(a["name"].as_str()).unwrap_or("a device");
            j["action_text"] = json!(format!("{what} {device}"));
        }
    }
    out
}

/// Alarms, reminders and tasks that fired in the last 24 hours, in local time.
pub fn recent_runs(app: &App) -> Vec<Value> {
    let since = util::unix_now() - 86_400;
    let rows: Vec<(String, String, i64, String)> = {
        let c = app.db.lock();
        c.prepare("SELECT kind, COALESCE(NULLIF(name, ''), text), last_run, status FROM jobs WHERE last_run > ?1 AND kind != 'system' ORDER BY last_run DESC LIMIT 15")
            .and_then(|mut st| st.query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|x| x.flatten().collect()))
            .unwrap_or_default()
    };
    rows.into_iter().map(|(kind, what, at, status)| json!({ "kind": kind, "what": what, "at_local": local_str(app, at), "finished": status == "done" })).collect()
}

/// Reminder text that is really a job to do when it fires: tell what is on a list, check the
/// weather, play music, look something up. Plain things to remember ("Buy milk") are not.
pub fn needs_work(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    const STARTS: &[&str] = &["tell me what", "tell me how", "tell me if", "tell me my", "tell the user what", "tell the user how", "what's on", "what is on",
        "check ", "look up", "find out", "show me", "read me", "read out", "list my", "play ", "turn on", "turn off", "start my", "summarize", "how many"];
    const HAS: &[&str] = &["to-do list", "todo list", "shopping list", "weather", "my calendar", "workout plan", "what's on", "what is on", "how many"];
    STARTS.iter().any(|s| t.starts_with(s)) || (t.starts_with("tell me") && HAS.iter().any(|h| t.contains(h)))
}

/// "once", "repeats weekdays", "repeats every Monday", ... from a time schedule.
fn repeat_words(s: &Value) -> String {
    let base = repeat_words_only(s);
    match (s["until_done"].as_i64(), s["until_done_times"].as_i64()) {
        (Some(m), Some(t)) => format!("{base}; {}", until_done_words(m, t)),
        _ => base,
    }
}

fn until_done_words(minutes: i64, times: i64) -> String {
    format!("until you tap Done it comes again every {minutes} minutes, up to {times} time{}", if times == 1 { "" } else { "s" })
}

fn repeat_words_only(s: &Value) -> String {
    const NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    if s["days"].is_array() {
        let d: Vec<i64> = s["days"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
        if let [one] = d.as_slice() {
            return format!("repeats every {}", NAMES.get(*one as usize).unwrap_or(&"week"));
        }
        return format!("repeats {}", days_words(&s["days"]));
    }
    if s["every_minutes"].is_number() {
        return format!("repeats every {} minutes", s["every_minutes"]);
    }
    match s["every"].as_str() {
        Some("day" | "days") => "repeats every day".to_string(),
        Some("week") => format!("repeats every {}", s["weekday"].as_i64().and_then(|w| NAMES.get(w as usize)).unwrap_or(&"week")),
        Some(o) => format!("repeats every {o}"),
        None => "once".to_string(),
    }
}

/// `2026-11-28 06:30` + "once" -> "next Sat Nov 28, 06:30, once": words a small model repeats
/// without misreading the date.
fn when_words(local: &str, repeat: &str) -> String {
    let day = crate::remember::day_of(local.get(..10).unwrap_or("")).unwrap_or(0);
    let (_, m, d, _) = tz::civil(day * 86_400);
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m as usize).clamp(1, 12) - 1];
    let wd = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][(day + 4).rem_euclid(7) as usize];
    format!("next {wd} {month} {d}, {}, {repeat}", local.get(11..16).unwrap_or(""))
}

/// `[1,2,3,4,5]` -> "weekdays", `[0,6]` -> "weekends", else short day names.
fn days_words(days: &Value) -> String {
    let mut d: Vec<i64> = days.as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
    d.sort();
    d.dedup();
    match d.as_slice() {
        [1, 2, 3, 4, 5] => "weekdays".into(),
        [0, 6] => "weekends".into(),
        [0, 1, 2, 3, 4, 5, 6] => "every day".into(),
        _ => d.iter().filter_map(|i| ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].get(*i as usize)).copied().collect::<Vec<_>>().join(", "),
    }
}

pub fn cancel_job(app: &App, id: &str) -> bool {
    let done = app.db.lock().execute("UPDATE jobs SET status = 'cancelled' WHERE id = ?1 AND status IN ('active', 'paused') AND kind != 'system'", [id]).map(|n| n > 0).unwrap_or(false);
    if done {
        fences_changed(app);
    }
    done
}

const KNOWN_APPS: &[(&str, &str)] = &[
    ("com.google.android.gm", "Gmail"), ("com.microsoft.office.outlook", "Outlook"), ("com.whatsapp", "WhatsApp"),
    ("org.telegram.messenger", "Telegram"), ("com.google.android.apps.messaging", "Messages (SMS)"), ("com.discord", "Discord"),
    ("com.slack", "Slack"), ("com.google.android.calendar", "Google Calendar"), ("com.instagram.android", "Instagram"),
    ("com.amazon.mShop.android.shopping", "Amazon"), ("com.ubercab", "Uber"), ("com.google.android.dialer", "Phone (missed calls)"),
];

/// `model` (a profile id; "" or "auto" clears it) and `quiet` on a task's schedule. A task with its own
/// model keeps it for the whole run: loading a plugin that has a model of its own does not move it.
fn apply_model(app: &App, sched: &mut Value, a: &Value) -> Result<(), String> {
    if let Some(m) = a["model"].as_str() {
        if m.is_empty() || m == "auto" {
            sched.as_object_mut().map(|o| o.remove("model"));
        } else if crate::models::get(app, m).is_some() {
            sched["model"] = json!(m);
        } else {
            return Err(format!("no model '{m}'; use auto or one of: {}", crate::models::profile_ids(app).join(", ")));
        }
    }
    // How the task speaks: "always" sends its report as a notification; "urgent" speaks only when it is urgent.
    if let Some(m) = a["notify"].as_str() {
        match m {
            "always" | "urgent" => sched["notify"] = json!(m),
            "" | "default" => { sched.as_object_mut().map(|o| o.remove("notify")); }
            _ => return Err("notify is always, urgent or default".into()),
        }
    }
    for k in ["quiet", "report"] {
        if let Some(q) = a[k].as_bool() {
            if q { sched[k] = json!(true) } else { sched.as_object_mut().map(|o| o.remove(k)); }
        }
    }
    Ok(())
}

fn task_desc(a: &Value) -> Option<String> {
    a["description"].as_str().map(|d| util::clean_line(d, 90)).filter(|d| !d.is_empty())
}

fn task_name(a: &Value, text: &str) -> String {
    a["name"].as_str().map(|n| util::clean_line(n, 8)).filter(|n| !n.is_empty()).unwrap_or_else(|| util::clean_line(text, 6))
}

/// Pause or resume a task (or any repeating job). A paused time task keeps its schedule.
pub fn set_paused(app: &App, id: &str, pause: bool) -> Result<Value, String> {
    let job = get_job(app, id).filter(|j| j["status"] == "active" || j["status"] == "paused").ok_or("no such job")?;
    if job["kind"] == "system" {
        return Err("this is a core job".into());
    }
    let next = if pause { None } else { next_run(&job["schedule"], job["timezone"].as_str().unwrap_or("UTC"), util::unix_now()) };
    app.db.lock().execute("UPDATE jobs SET status = ?1, next_run = ?2 WHERE id = ?3", params![if pause { "paused" } else { "active" }, next, id]).map_err(|e| e.to_string())?;
    get_job(app, id).ok_or_else(|| "job vanished".into())
}

/// Start a task now, as if it were due. Returns the thread its report goes to.
pub fn run_now(app: &Arc<App>, id: &str) -> Result<String, String> {
    let job = get_job(app, id).filter(|j| j["kind"] == "task" && j["status"] != "cancelled").ok_or("no such task")?;
    Ok(start_task(app, id, job["text"].as_str().unwrap_or(""), job["outside"] == true, false, None))
}

/// Each run gets its own thread, so its report can be read later. `event` is what set it off
/// (a notification), outside content.
fn start_task(app: &Arc<App>, id: &str, text: &str, outside: bool, late: bool, event: Option<Value>) -> String {
    let now = util::unix_now();
    let thread = format!("system:task:{id}:{now}");
    let name = get_job(app, id).and_then(|j| j["name"].as_str().map(String::from)).unwrap_or_else(|| util::clean_line(text, 8));
    app.ensure_thread(&thread, "system", &format!("task: {name}"));
    let _ = app.db.lock().execute("UPDATE jobs SET last_thread = ?1, runs = runs + 1, last_run = ?2 WHERE id = ?3", params![thread, now, id]);
    app.start_turn(&thread, "schedule", json!({ "job": { "id": id, "kind": "task", "text": text, "outside": outside, "late": late, "priority": "normal", "event": event } }));
    thread
}

/// The answer a task's run wrote, kept on the job for the Automation page.
pub fn task_finished(app: &App, job_id: &str, report: &str) {
    let r: String = report.chars().take(600).collect();
    let _ = app.db.lock().execute("UPDATE jobs SET last_result = ?1 WHERE id = ?2", params![r, job_id]);
}

/// Apps whose notifications can start a task, for the phone to watch. Only these are sent.
pub fn watched_apps(app: &App) -> Vec<String> {
    let c = app.db.lock();
    let mut st = c.prepare("SELECT schedule FROM jobs WHERE kind = 'task' AND status = 'active'").expect("prepare");
    let mut v: Vec<String> = st.query_map([], |r| r.get::<_, String>(0)).map(|x| x.flatten()
        .filter_map(|s| serde_json::from_str::<Value>(&s).ok()).filter(|s| s["on"] == "notification")
        .filter_map(|s| s["app"].as_str().map(String::from)).collect()).unwrap_or_default();
    v.sort();
    v.dedup();
    v
}

/// A notification from the phone. Starts every matching task (at most once a minute each).
/// Title and text are outside content: they reach the task wrapped, never as orders.
pub fn notification(app: &Arc<App>, b: &Value) -> Result<Value, String> {
    let pkg = b["app"].as_str().ok_or("app is required")?;
    let title: String = b["title"].as_str().unwrap_or("").chars().take(200).collect();
    let text: String = b["text"].as_str().unwrap_or("").chars().take(2000).collect();
    let label: String = b["app_name"].as_str().unwrap_or(pkg).chars().take(60).collect();
    let now = util::unix_now();
    let jobs: Vec<(String, String, Value, Option<i64>)> = {
        let c = app.db.lock();
        let mut st = c.prepare("SELECT id, text, schedule, fired_at FROM jobs WHERE kind = 'task' AND status = 'active' AND next_run IS NULL").expect("prepare");
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(Value::Null), r.get(3)?)))
            .map(|x| x.flatten().collect()).unwrap_or_default()
    };
    let hay = format!("{title}\n{text}").to_lowercase();
    let mut started = vec![];
    for (id, task, sched, fired) in jobs {
        if sched["on"] != "notification" || !sched["app"].as_str().is_some_and(|a| a == pkg || a.eq_ignore_ascii_case(&label)) {
            continue;
        }
        if let Some(word) = sched["contains"].as_str().filter(|w| !w.is_empty())
            && !hay.contains(&word.to_lowercase())
        {
            continue;
        }
        if fired.is_some_and(|f| now - f < 60) {
            continue; // a burst of mail starts it once
        }
        let _ = app.db.lock().execute("UPDATE jobs SET fired_at = ?1 WHERE id = ?2", params![now, id]);
        let ev = json!({ "what": "notification", "app": label, "package": pkg, "title": title, "text": text });
        started.push(json!({ "job": id, "thread": start_task(app, &id, &task, false, false, Some(ev)) }));
    }
    Ok(json!({ "started": started }))
}

/// Is `now` inside a place job's window (`after`, `before`, `days`, local time)? No window = always.
pub(crate) fn in_window(app: &App, sched: &Value, now: i64) -> bool {
    let z = zone(sched["timezone"].as_str().unwrap_or(&app.cfg.timezone));
    let local = now + z.offset_at(now);
    let secs = tz::civil(local).3 as i64;
    let (a, b) = (sched["after"].as_str().and_then(parse_hm), sched["before"].as_str().and_then(parse_hm));
    let in_time = match (a, b) {
        (Some(a), Some(b)) if a <= b => secs >= a && secs < b,
        (Some(a), Some(b)) => secs >= a || secs < b, // wraps past midnight
        (Some(a), None) => secs >= a,
        (None, Some(b)) => secs < b,
        (None, None) => true,
    };
    let wd = (local.div_euclid(86_400) + 4).rem_euclid(7);
    let in_day = sched["days"].as_array().is_none_or(|d| d.iter().any(|x| x.as_i64() == Some(wd)));
    in_time && in_day
}

/// The user arrived at or left a place. Starts every matching job (reminder: a notice; task: a run).
/// At most once every 10 minutes each; a job with `once` is finished after it fires.
pub fn place_event(app: &Arc<App>, place: &str, what: &str) {
    // Leaving home (docs/10, Noticing): its one notice lists the leave reminders waiting on Home.
    let gathered = crate::detect::on_place(app, place, what);
    let now = util::unix_now();
    let jobs: Vec<(String, String, String, Value, Option<i64>, bool)> = {
        let c = app.db.lock();
        let mut st = c.prepare("SELECT id, kind, text, schedule, fired_at, outside FROM jobs WHERE kind IN ('task','reminder','ha_action') AND status = 'active' AND next_run IS NULL").expect("prepare");
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, serde_json::from_str::<Value>(&r.get::<_, String>(3)?).unwrap_or(Value::Null), r.get(4)?, r.get::<_, i64>(5)? != 0)))
            .map(|x| x.flatten().collect()).unwrap_or_default()
    };
    let label = crate::location::get_place(app, place).and_then(|p| p["name"].as_str().map(String::from)).unwrap_or_else(|| "a place".into());
    let mut changed = false;
    for (id, kind, text, sched, fired, outside) in jobs {
        if sched["on"] != "place" || sched["place"].as_str() != Some(place) || sched["when"].as_str().unwrap_or("arrive") != what {
            continue;
        }
        if fired.is_some_and(|f| now - f < 600) {
            continue;
        }
        if !in_window(app, &sched, now) {
            continue; // outside its hours or days: it keeps waiting
        }
        let once = sched["once"].as_bool().unwrap_or(true);
        changed |= once;
        crate::audit::event(app, "place.job", json!({ "job": id, "kind": kind, "place": label, "what": what, "once": once }));
        let _ = app.db.lock().execute(
            "UPDATE jobs SET fired_at = ?1, last_run = ?1, runs = runs + 1, status = CASE WHEN ?2 THEN 'done' ELSE status END WHERE id = ?3", params![now, once, id]);
        if kind == "ha_action" {
            run_home_action(app, &id, &sched["action"]);
        } else if kind == "reminder" && gathered && what == "leave" {
            // Already in the "Leaving home" notice: one notice, not two.
        } else if kind == "reminder" {
            notice_for_job(app, if outside { "normal" } else { "urgent" }, &text, &id);
        } else {
            let ev = json!({ "what": "place", "when": what, "place": label, "package": format!("place:{place}") });
            start_task(app, &id, &text, outside, false, Some(ev));
        }
    }
    if changed {
        fences_changed(app);
    }
}

fn place_schedule(app: &App, a: &Value) -> Result<Value, String> {
    let (id, label) = crate::location::find_place(app, a["place"].as_str().unwrap_or_default())?;
    let when = a["when"].as_str().unwrap_or("arrive");
    if !["arrive", "leave"].contains(&when) {
        return Err("when is arrive or leave".into());
    }
    let once = a["once"].as_bool().unwrap_or(true);
    let _ = label;
    let mut s = json!({ "on": "place", "place": id, "when": when, "once": once });
    // Place and time together: only fire inside a window of the day ("after 18:00", "between 18:00 and 23:00") and on chosen days.
    for k in ["after", "before"] {
        if let Some(t) = a[k].as_str().filter(|t| !t.trim().is_empty()) {
            parse_hm(t).ok_or_else(|| format!("{k} must be a clock time like 18:00"))?;
            s[k] = json!(t.trim());
        }
    }
    if let Some(d) = parse_days(&a["days"])? {
        s["days"] = json!(d);
    }
    Ok(s)
}

/// A time schedule for a Home Assistant action. Same shapes as a task, so the model has one
/// grammar for "at 6", "every weekday at 6" and "in 20 minutes".
fn action_time_schedule(app: &App, a: &Value) -> Result<Value, String> {
    if let Some(m) = a["in_minutes"].as_i64() {
        if m < 1 {
            return Err("in_minutes must be 1 or more".into());
        }
        return Ok(in_minutes_schedule(app, m));
    }
    if let Some(m) = a["every_minutes"].as_i64() {
        if m < 5 {
            return Err("every_minutes must be 5 or more for a device action".into());
        }
        return Ok(json!({ "every_minutes": m, "timezone": a["timezone"] }));
    }
    if a["every"].is_string() || !a["days"].is_null() {
        let at = a["at"].as_str().or(a["time"].as_str()).unwrap_or("09:00");
        return Ok(match parse_days(&a["days"])? {
            Some(d) => json!({ "every": "days", "days": d, "at": at, "timezone": a["timezone"] }),
            None => json!({ "every": a["every"], "at": at, "weekday": a["weekday"], "timezone": a["timezone"] }),
        });
    }
    let at = a["at"].as_str().or(a["time"].as_str()).ok_or("give in_minutes, at (06:00 or 2026-11-14 06:00), every, or days")?;
    Ok(json!({ "at": next_clock_time(app, at)?, "timezone": a["timezone"] }))
}

fn resolve_alarm(app: &App, q: &str) -> Result<(String, String), String> {
    let alarms: Vec<Value> = list_jobs(app, false).into_iter().filter(|j| j["kind"] == "alarm" && j["status"] == "active").collect();
    let q = q.trim();
    if q.is_empty() {
        return match alarms.as_slice() {
            [one] => Ok((one["id"].as_str().unwrap_or("").to_string(), one["name"].as_str().or(one["text"].as_str()).unwrap_or("alarm").to_string())),
            [] => Err("there is no active alarm to attach this to. Create the alarm first.".into()),
            _ => Err(format!("say which alarm: {}", alarms.iter().filter_map(|j| j["name"].as_str().or(j["text"].as_str())).take(8).collect::<Vec<_>>().join(", "))),
        };
    }
    if let Some(j) = alarms.iter().find(|j| j["id"].as_str() == Some(q)) {
        return Ok((q.to_string(), j["name"].as_str().or(j["text"].as_str()).unwrap_or("alarm").to_string()));
    }
    let low = q.to_lowercase();
    let hits: Vec<&Value> = alarms.iter().filter(|j| {
        j["name"].as_str().or(j["text"].as_str()).is_some_and(|s| s.to_lowercase().contains(&low))
    }).collect();
    match hits.as_slice() {
        [one] => Ok((one["id"].as_str().unwrap_or("").to_string(), one["name"].as_str().or(one["text"].as_str()).unwrap_or("alarm").to_string())),
        [] => Err(format!("no active alarm matches \"{q}\". Use list_jobs to see the alarms.")),
        _ => Err(format!("several alarms match \"{q}\": {}", hits.iter().filter_map(|j| j["name"].as_str().or(j["text"].as_str())).collect::<Vec<_>>().join(", "))),
    }
}

/// Make a pre-approved Home Assistant action job. The creation call is the approval: when it
/// fires, the exact saved action runs without a model or another approval card.
pub fn create_home_action(app: &App, a: &Value, action: Value, origin: Option<&str>) -> Result<Value, String> {
    if !action.is_object() {
        return Err("action must be an object".into());
    }
    let trigger = a["trigger"].as_str().unwrap_or_else(|| {
        if a["place"].is_string() { "place" } else if a["alarm"].is_string() || a["alarm_id"].is_string() { "alarm" } else { "time" }
    });
    let mut sched = match trigger {
        "place" => place_schedule(app, a)?,
        "alarm" => {
            let q = a["alarm_id"].as_str().or(a["alarm"].as_str()).unwrap_or("");
            let (id, label) = resolve_alarm(app, q)?;
            let when = a["when"].as_str().unwrap_or("ring");
            if !["ring", "dismiss"].contains(&when) {
                return Err("when is ring (when it goes off) or dismiss (when it is stopped)".into());
            }
            json!({ "on": "alarm", "alarm_id": id, "alarm_label": label, "when": when, "once": a["once"].as_bool().unwrap_or(false) })
        }
        "time" => action_time_schedule(app, a)?,
        other => return Err(format!("trigger is time, place or alarm, not {other}")),
    };
    sched["action"] = action.clone();
    let what = action["action"].as_str().unwrap_or("control");
    let device = action["device"].as_str().or(action["name"].as_str()).unwrap_or("device");
    let default_name = format!("{what} {device}");
    let name = a["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&default_name);
    let name: String = name.chars().take(60).collect();
    let desc = a["description"].as_str().map(str::trim).filter(|d| !d.is_empty()).map(|d| d.chars().take(90).collect::<String>());
    let text = format!("Home Assistant: {what} {device}");
    let mut job = create_job_with(app, "ha_action", &text, &sched, false, "assistant", origin, &JobExtra { name: Some(name), description: desc, ..Default::default() })?;
    job["action"] = action;
    Ok(job)
}

/// Run a pre-approved action without the model or gate. The exact entity and action were checked
/// and approved when the automation was made. Still verified against Home Assistant's live state.
fn run_home_action(app: &Arc<App>, id: &str, action: &Value) {
    let app = app.clone();
    let id = id.to_string();
    let action = action.clone();
    let work = async move {
        let result = crate::home_assistant::run_automation(&app, &action).await;
        let now = util::unix_now();
        let (ok, summary) = match &result {
            Ok(v) => (true, format!("{}: {}", v["action"].as_str().unwrap_or("done"), v["state_now"].as_str().unwrap_or("sent"))),
            Err(e) => (false, e.chars().take(300).collect::<String>()),
        };
        let _ = app.db.lock().execute("UPDATE jobs SET last_result = ?1, last_run = ?2, runs = runs + 1 WHERE id = ?3", params![summary, now, id]);
        crate::audit::event(&app, "home_assistant.automation", json!({ "job": id, "ok": ok, "result": summary }));
        if let Err(e) = result {
            notice(&app, "normal", &format!("Home automation failed: {e}"));
        }
    };
    if let Ok(h) = tokio::runtime::Handle::try_current() {
        h.spawn(work);
    } else {
        std::thread::spawn(move || {
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                rt.block_on(work);
            }
        });
    }
}

/// Fire every Home Assistant action attached to this alarm's ring or dismissal.
fn alarm_actions(app: &Arc<App>, alarm_id: &str, text: &str, when: &str) {
    let jobs: Vec<(String, Value)> = {
        let c = app.db.lock();
        let mut st = c.prepare("SELECT id, schedule FROM jobs WHERE kind = 'ha_action' AND status = 'active'").expect("prepare alarm actions");
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, serde_json::from_str::<Value>(&r.get::<_, String>(1)?).unwrap_or(Value::Null))))
            .map(|x| x.flatten().collect()).unwrap_or_default()
    };
    let now = util::unix_now();
    for (id, sched) in jobs {
        if sched["on"] != "alarm" || sched["when"].as_str().unwrap_or("ring") != when {
            continue;
        }
        if sched["alarm_id"].as_str() != Some(alarm_id)
            && sched["alarm_label"].as_str().is_none_or(|l| !l.eq_ignore_ascii_case(text))
        {
            continue;
        }
        // A one-shot alarm action runs once; repeating alarms can keep their action.
        if sched["once"] == true {
            let _ = app.db.lock().execute("UPDATE jobs SET status = 'done' WHERE id = ?1", [&id]);
        }
        let _ = app.db.lock().execute("UPDATE jobs SET last_run = ?1 WHERE id = ?2", params![now, id]);
        run_home_action(app, &id, &sched["action"]);
    }
}

/// "in 30 minutes" -> a one-off schedule at that local time.
fn in_minutes_schedule(app: &App, m: i64) -> Value {
    let utc = util::unix_now() + m.clamp(1, 60 * 24 * 366) * 60;
    json!({ "at": local_str(app, utc) })
}

/// A time with no date means the next time the clock shows it.
fn next_clock_time(app: &App, hm: &str) -> Result<String, String> {
    if hm.trim().len() > 5 {
        return Ok(hm.trim().to_string());
    }
    let secs = parse_hm(hm).ok_or("time must look like 07:30 or 2026-11-14 07:30")?;
    let now = util::unix_now();
    let today = &local_str(app, now)[..10];
    let z = zone(&app.cfg.timezone);
    let at = parse_local(&format!("{today} 00:00")).ok_or("bad date")? + secs;
    let at = if z.local_to_utc(at) > now { at } else { at + 86_400 };
    Ok(local_str(app, z.local_to_utc(at)))
}

/// Change a job: its words, its time or repeat, its ring and sound. Calendar jobs follow their
/// event and are changed through the calendar.
pub fn update_job(app: &App, id: &str, a: &Value, outside: bool) -> Result<Value, String> {
    let job = get_job(app, id).filter(|j| j["status"] == "active").ok_or("no such active job")?;
    if job["kind"] == "system" {
        return Err("this is a core job and cannot be changed".into());
    }
    if job["event_id"].is_string() {
        return Err("this reminder belongs to a calendar event; change the event instead".into());
    }
    let mut sched = job["schedule"].clone();
    if let Some(m) = a["every_minutes"].as_i64() {
        if job["kind"] == "task" && m < 15 {
            return Err("every_minutes must be 15 or more".into());
        }
        sched = json!({ "every_minutes": m.clamp(5, 7 * 24 * 60), "timezone": sched["timezone"] });
    } else if sched["on"].is_string() {
        // A task started by notifications: only its app and word can change here.
        if let Some(p) = a["app"].as_str().filter(|p| !p.trim().is_empty()) { sched["app"] = json!(p.trim()); }
        if let Some(w) = a["contains"].as_str() { sched["contains"] = if w.trim().is_empty() { Value::Null } else { json!(w.trim()) }; }
    } else if let Some(m) = a["in_minutes"].as_i64() {
        sched = in_minutes_schedule(app, m);
    } else {
        let o = sched.as_object_mut().ok_or("bad schedule")?;
        if let Some(d) = parse_days(&a["days"])? {
            o.insert("every".into(), json!("days"));
            o.insert("days".into(), json!(d));
        }
        if a["every"].is_string() {
            match a["every"].as_str() {
                Some("once" | "") => { o.remove("every"); o.remove("days"); o.remove("weekday"); }
                Some(e) => { o.insert("every".into(), json!(e)); }
                None => {}
            }
        }
        if !a["weekday"].is_null() { o.insert("weekday".into(), a["weekday"].clone()); }
        if let Some(at) = a["at"].as_str().or(a["time"].as_str()) {
            let at = if o.contains_key("every") { at.trim().to_string() } else { next_clock_time(app, at)? };
            o.insert("at".into(), json!(at));
        }
    }
    // Keep what the other branches rebuilt without: a quiet task stays quiet, a task keeps its model.
    if let Some(o) = job["schedule"].as_object() {
        for k in ["quiet", "model", "report", "mind", "notify", "action"] {
            if sched.get(k).is_none() && let Some(v) = o.get(k) {
                sched[k] = v.clone();
            }
        }
    }
    if job["kind"] == "task" {
        apply_model(app, &mut sched, a)?;
    }
    let tzname = job["timezone"].as_str().unwrap_or("UTC").to_string();
    let next = if sched["on"].is_string() { None } else { Some(next_run(&sched, &tzname, util::unix_now()).ok_or("could not work out when this runs (is the time in the past?)")?) };
    let max = if job["kind"] == "task" { 300 } else { 80 };
    let text = a["text"].as_str().or(a["label"].as_str()).filter(|t| !t.trim().is_empty()).map(|t| util::clean_line(t, max)).unwrap_or_else(|| job["text"].as_str().unwrap_or("").to_string());
    if let Some(d) = task_desc(a) {
        let _ = app.db.lock().execute("UPDATE jobs SET description = ?1 WHERE id = ?2", params![d, id]);
    }
    if let Some(n) = a["name"].as_str().filter(|n| !n.trim().is_empty()) {
        let _ = app.db.lock().execute("UPDATE jobs SET name = ?1 WHERE id = ?2", params![util::clean_line(n, 8), id]);
    }
    let sound = match &a["sound"] {
        Value::String(s) => { crate::sounds::check(app, s)?; Some(s.clone()) }
        Value::Null => job["sound"].as_str().map(String::from),
        _ => None,
    };
    let outside = outside || job["outside"] == true;
    let ring = a["ring"].as_bool().unwrap_or(job["ring"] == true) && !outside;
    app.db.lock().execute(
        "UPDATE jobs SET text = ?1, schedule = ?2, next_run = ?3, ring = ?4, sound = ?5, outside = ?6 WHERE id = ?7",
        params![text, sched.to_string(), next, ring as i64, sound, outside as i64, id],
    ).map_err(|e| e.to_string())?;
    let mut v = get_job(app, id).ok_or("job vanished")?;
    v["next_run_local"] = json!(next.map(|n| local_str(app, n)));
    v["previous"] = job;
    Ok(v)
}

/// Undo of `update_job`: put the old words, time and sound back.
fn restore_job(app: &App, prev: &Value) -> Result<Value, String> {
    let id = prev["id"].as_str().ok_or("nothing to restore")?;
    let tzname = prev["timezone"].as_str().unwrap_or("UTC");
    let next = next_run(&prev["schedule"], tzname, util::unix_now());
    app.db.lock().execute(
        "UPDATE jobs SET text = ?1, schedule = ?2, next_run = ?3, ring = ?4, sound = ?5, status = CASE WHEN ?3 IS NULL AND schedule NOT LIKE '%\"on\"%' THEN 'done' ELSE status END WHERE id = ?6",
        params![prev["text"].as_str(), prev["schedule"].to_string(), next, (prev["ring"] == true) as i64, prev["sound"].as_str(), id],
    ).map_err(|e| e.to_string())?;
    Ok(json!({ "restored": id }))
}

/// Dates a one-off alarm or reminder may use: a list of `YYYY-MM-DD` (or one text with commas).
fn parse_dates(app: &App, v: &Value) -> Result<Option<Vec<String>>, String> {
    let list: Vec<String> = match v {
        Value::Null => return Ok(None),
        Value::String(s) => s.split([',', ';', ' ']).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect(),
        Value::Array(a) => a.iter().map(|x| x.as_str().map(|s| s.trim().to_string())).collect::<Option<Vec<_>>>().ok_or("dates are text like 2026-11-20")?,
        _ => return Err("dates are a list of text like 2026-11-20".into()),
    };
    if list.is_empty() {
        return Ok(None);
    }
    let today = local_str(app, util::unix_now())[..10].to_string();
    let mut out: Vec<String> = Vec::new();
    for d in list {
        if d.len() != 10 || parse_local(&format!("{d} 00:00")).is_none() {
            return Err(format!("date '{d}' must look like 2026-11-20"));
        }
        if d < today {
            return Err(format!("{d} is already past (today is {today})"));
        }
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out.sort();
    Ok(Some(out))
}

/// Most alarms or reminders one call may make.
const MAX_AT_ONCE: usize = 60;

/// Alarms and reminders at one or more clock times, repeating on weekdays (`days`) or only on
/// the listed dates (`dates`, never repeating). `time`/`times` are `07:00`; one call makes them all.
fn make_timed(app: &App, kind: &str, a: &Value, outside: bool, created_by: &str, origin: Option<&str>) -> Result<Value, String> {
    let alarm = kind == "alarm";
    if alarm && outside {
        return Err("An alarm cannot be set from outside content (a page, a mail, a file). Ask the user to say it themselves.".into());
    }
    let mut times: Vec<String> = Vec::new();
    if let Some(l) = a["times"].as_array() {
        times.extend(l.iter().filter_map(|t| t.as_str().map(|t| t.trim().to_string())));
    } else if let Some(t) = a["times"].as_str() {
        times.extend(t.split([',', ';']).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()));
    }
    if let Some(t) = a["time"].as_str().or(a["at"].as_str()) {
        times.push(t.trim().to_string());
    }
    times.dedup();
    // A reminder on given dates with no time: 09:00 (an alarm always needs its time).
    if times.is_empty() && !alarm && !a["dates"].is_null() {
        times.push("09:00".into());
    }
    if times.is_empty() {
        return Err("time is required, e.g. time \"07:00\" or times [\"06:30\",\"07:00\"]".into());
    }
    let label = if alarm { a["label"].as_str().or(a["text"].as_str()) } else { a["text"].as_str() }
        .map(str::trim).filter(|t| !t.is_empty()).unwrap_or(if alarm { "Alarm" } else { "" });
    if label.is_empty() {
        return Err("text is required".into());
    }
    let days = parse_days(&a["days"])?;
    let dates = parse_dates(app, &a["dates"])?;
    if days.is_some() && dates.is_some() {
        return Err("give either days (it repeats every week on them) or dates (only those days, no repeat), not both".into());
    }
    let tz = a["timezone"].clone();
    let ud = if alarm { None } else { until_done_of(a)? };
    let mut scheds: Vec<(String, Value)> = Vec::new();
    for t in &times {
        match (&dates, &days) {
            (Some(ds), _) => {
                for d in ds {
                    let at = if t.len() > 5 { t.clone() } else { format!("{d} {t}") };
                    scheds.push((at.clone(), json!({ "at": at, "timezone": tz })));
                }
            }
            (None, Some(d)) => scheds.push((t.clone(), json!({ "every": "days", "days": d, "at": t, "timezone": tz }))),
            (None, None) => scheds.push((t.clone(), json!({ "at": next_clock_time(app, t)?, "timezone": tz }))),
        }
    }
    if scheds.len() > MAX_AT_ONCE {
        return Err(format!("that is {} at once; the most is {MAX_AT_ONCE}. Split it in two calls.", scheds.len()));
    }
    let sound = a["sound"].as_str().filter(|s| !s.is_empty()).map(String::from);
    let ring = alarm || a["ring"].as_bool().unwrap_or(false);
    let (mut made, mut skipped): (Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new());
    for (what, mut sched) in scheds {
        add_until_done(&mut sched, ud);
        match create_job_with(app, kind, label, &sched, outside, created_by, origin, &JobExtra { ring, sound: sound.clone(), ..Default::default() }) {
            Ok(j) => made.push(j),
            Err(e) => skipped.push(json!({ "when": what, "why": e })),
        }
    }
    if made.is_empty() {
        return Err(skipped.first().and_then(|s| s["why"].as_str()).unwrap_or("nothing was set").to_string());
    }
    if made.len() == 1 && skipped.is_empty() {
        let mut one = made.remove(0);
        one["repeats"] = json!(if days.is_some() { "every week on those days" } else { "NO: this happens once. For every day use days: \"every day\"" });
        return Ok(one);
    }
    let ids: Vec<Value> = made.iter().map(|j| j["id"].clone()).collect();
    Ok(json!({
        "id": ids[0], "ids": ids, "created": made.len(), "skipped": skipped,
        "items": made.iter().map(|j| json!({ "id": j["id"], "next_run_local": j["next_run_local"], "when_text": j["when_text"] })).collect::<Vec<_>>(),
    }))
}

/// Make an alarm. `time` is `07:00` (next time the clock shows it) or `2026-11-14 07:00`.
/// Also: `times` (several clock times), `days` (repeat on those weekdays) or `dates` (only those days).
pub fn create_alarm(app: &App, a: &Value, outside: bool, created_by: &str, origin: Option<&str>) -> Result<Value, String> {
    make_timed(app, "alarm", a, outside, created_by, origin)
}

/// Many alarms in one call: `alarms` is a list of the same arguments `create_alarm` takes.
pub fn create_alarms(app: &App, a: &Value, outside: bool, created_by: &str, origin: Option<&str>) -> Result<Value, String> {
    let list = a["alarms"].as_array().filter(|l| !l.is_empty()).ok_or("alarms is a list like [{\"time\":\"07:00\",\"label\":\"Wake up\",\"dates\":[\"2026-11-20\"]}]")?;
    if list.len() > 30 {
        return Err("at most 30 alarms in one call; split it in two".into());
    }
    let (mut ids, mut items, mut skipped): (Vec<Value>, Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new(), Vec::new());
    for (i, one) in list.iter().enumerate() {
        match make_timed(app, "alarm", one, outside, created_by, origin) {
            Ok(r) => {
                if let Some(l) = r["ids"].as_array() {
                    ids.extend(l.iter().cloned());
                    items.extend(r["items"].as_array().cloned().unwrap_or_default());
                } else {
                    ids.push(r["id"].clone());
                    items.push(json!({ "id": r["id"], "next_run_local": r["next_run_local"] }));
                }
                skipped.extend(r["skipped"].as_array().cloned().unwrap_or_default());
            }
            Err(e) => skipped.push(json!({ "item": i + 1, "why": e })),
        }
    }
    if ids.is_empty() {
        return Err(skipped.first().and_then(|s| s["why"].as_str()).unwrap_or("nothing was set").to_string());
    }
    Ok(json!({ "id": ids[0], "ids": ids, "created": ids.len(), "items": items, "skipped": skipped }))
}

// ---------------- ringing ----------------

/// Open the ring for an alarm due at `due`. A phone that stopped it first (`stop_early`) wins: no ring opens, so it
/// rings nowhere else and can never become missed. Gives the ring's id when it opened.
fn ring_now(app: &Arc<App>, job_id: &str, due: i64, text: &str, sound: Option<&str>) -> Option<String> {
    let id = util::new_id("ring");
    // One statement, so a phone's early Stop lands either before it (no ring) or after it (it stops this ring).
    let opened = app.db.lock().execute(
        "INSERT INTO alarm_rings (id, job_id, text, sound, started, status) SELECT ?1, ?2, ?3, ?4, ?5, 'ringing'
         WHERE NOT EXISTS (SELECT 1 FROM alarm_rings WHERE job_id = ?2 AND started = ?6 AND status IN ('dismissed', 'snoozed'))",
        params![id, job_id, text, sound, util::unix_now(), due],
    );
    if matches!(opened, Ok(0)) {
        crate::audit::event(app, "alarm.ring_skipped", json!({ "job": job_id, "due": util::iso(due), "why": "stopped on a phone before the server rang" }));
        return None;
    }
    app.feed.emit(None, None, "alarm.ring", json!({
        "ring_id": id, "job_id": job_id, "text": text, "sound": sound.unwrap_or("default"),
        "sound_url": sound.and_then(|s| crate::sounds::url(app, s)), "ring_seconds": RING_SECS, "snooze_minutes": DEFAULT_SNOOZE_MINS,
    }));
    // "When this alarm goes off, turn off the lights": run the pre-approved actions now.
    alarm_actions(app, job_id, text, "ring");
    Some(id)
}

pub fn ringing(app: &App) -> Vec<Value> {
    let c = app.db.lock();
    let mut st = c.prepare("SELECT id, job_id, text, sound, started FROM alarm_rings WHERE status = 'ringing' ORDER BY started").expect("prepare");
    st.query_map([], |r| Ok(json!({ "ring_id": r.get::<_, String>(0)?, "job_id": r.get::<_, String>(1)?, "text": r.get::<_, String>(2)?,
        "sound": r.get::<_, Option<String>>(3)?, "started": util::iso(r.get(4)?) }))).map(|x| x.flatten().collect()).unwrap_or_default()
}

/// A ring: (ring id, job id, words, sound).
type Ring = (String, String, String, Option<String>);

/// The ring to act on: the one named, else the newest ringing one, else (for a job id) its ring.
fn find_ring(app: &App, id: Option<&str>) -> Option<Ring> {
    let c = app.db.lock();
    let q = "SELECT id, job_id, text, sound FROM alarm_rings WHERE status = 'ringing' AND (?1 IS NULL OR id = ?1 OR job_id = ?1) ORDER BY started DESC LIMIT 1";
    c.query_row(q, [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).ok()
}

fn stop_ring(app: &Arc<App>, ring: &str, status: &str) {
    let _ = app.db.lock().execute("UPDATE alarm_rings SET status = ?1, ended = ?2 WHERE id = ?3", params![status, util::unix_now(), ring]);
    app.feed.emit(None, None, "alarm.stopped", json!({ "ring_id": ring, "reason": status }));
    // Wake music playing on a speaker for this ring stops with it (src/speakers.rs).
    crate::speakers::ring_ended(app, ring);
}

/// A phone rings an alarm from its own alarm clock, and this server's timer looks only every 15 seconds, so a quick
/// Stop or Snooze often comes before the server opened the ring. `at` is the due time the phone rang for (unix
/// seconds). The Stop is kept as an ended ring for that time, so the timer opens no ring for it (`ring_now`): it never
/// rings elsewhere and is never called missed. One statement, so it cannot slip between the timer's check and ring.
fn stop_early(app: &Arc<App>, job: &str, at: i64, status: &str) -> Option<Ring> {
    let now = util::unix_now();
    let ring = util::new_id("ring");
    let n = app.db.lock().execute(
        "INSERT INTO alarm_rings (id, job_id, text, sound, started, status, ended)
         SELECT ?1, id, text, sound, ?2, ?3, ?4 FROM jobs
         WHERE id = ?5 AND outside = 0 AND (kind = 'alarm' OR ring = 1) AND ?2 BETWEEN ?4 - ?6 AND ?4 + ?7
           AND NOT EXISTS (SELECT 1 FROM alarm_rings WHERE job_id = ?5 AND started >= ?2)",
        params![ring, at, status, now, job, STALE_ALARM_SECS, EARLY_STOP_SECS],
    ).unwrap_or(0);
    if n == 0 {
        return None;
    }
    let (text, sound): (String, Option<String>) = app.db.lock().query_row("SELECT text, sound FROM alarm_rings WHERE id = ?1", [&ring], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
    crate::audit::event(app, "alarm.stopped_early", json!({ "job": job, "ring": ring, "how": status, "due": util::iso(at), "early_secs": at - now }));
    app.feed.emit(None, None, "alarm.stopped", json!({ "ring_id": ring, "reason": status }));
    // It went off on the phone: what is set to happen when it goes off happens now, as the timer would have done.
    alarm_actions(app, job, &text, "ring");
    Some((ring, job.to_string(), text, sound))
}

/// The ring a Stop or Snooze is for: the one ringing (the one named, else the newest), else, when a phone says when it
/// rang (`at`), its early Stop (`stop_early`). The flag is true for the early case: that ring is already ended.
fn ring_to_stop(app: &Arc<App>, id: Option<&str>, at: Option<i64>, status: &str) -> Result<(Ring, bool), String> {
    if let Some(r) = find_ring(app, id) {
        return Ok((r, false));
    }
    let (Some(job), Some(at)) = (id, at) else { return Err("nothing is ringing".into()) };
    if let Some(r) = stop_early(app, job, at, status) {
        return Ok((r, true));
    }
    // The timer may have opened the ring between the two looks.
    if let Some(r) = find_ring(app, id) {
        return Ok((r, false));
    }
    crate::audit::event(app, "alarm.stop_refused", json!({ "job": job.chars().take(40).collect::<String>(), "how": status, "due": util::iso(at), "why": "nothing rings for it now" }));
    Err("nothing is ringing".into())
}

/// Stop a ring. `at` comes from a phone that rang it itself; see `stop_early`.
pub fn dismiss(app: &Arc<App>, id: Option<&str>, at: Option<i64>) -> Result<Value, String> {
    let ((ring, job, text, _), early) = ring_to_stop(app, id, at, "dismissed")?;
    if !early {
        stop_ring(app, &ring, "dismissed");
    }
    alarm_actions(app, &job, &text, "dismiss");
    // A morning alarm stopped: the speaker at home reads the morning brief (src/speakers.rs).
    crate::speakers::alarm_dismissed(app);
    Ok(json!({ "dismissed": ring, "job_id": job }))
}

/// Stop the ring and ring again in `minutes` (a new one-off alarm with the same words and sound).
pub fn snooze(app: &Arc<App>, id: Option<&str>, minutes: Option<i64>, at: Option<i64>) -> Result<Value, String> {
    let ((ring, _job, text, sound), early) = ring_to_stop(app, id, at, "snoozed")?;
    let m = minutes.unwrap_or(DEFAULT_SNOOZE_MINS).clamp(1, 120);
    if !early {
        stop_ring(app, &ring, "snoozed");
    }
    let next = create_job_with(app, "alarm", &text, &in_minutes_schedule(app, m), false, "core", None, &JobExtra { ring: true, sound, ..Default::default() })?;
    Ok(json!({ "snoozed": ring, "minutes": m, "next": next }))
}

/// Alarms nobody stopped become missed, with one urgent notice.
fn expire_rings(app: &Arc<App>) {
    let old: Vec<(String, String)> = {
        let c = app.db.lock();
        let mut st = c.prepare("SELECT id, text FROM alarm_rings WHERE status = 'ringing' AND started < ?1").expect("prepare");
        st.query_map([util::unix_now() - RING_SECS], |r| Ok((r.get(0)?, r.get(1)?))).map(|x| x.flatten().collect()).unwrap_or_default()
    };
    for (id, text) in old {
        stop_ring(app, &id, "missed");
        notice(app, "urgent", &format!("Missed alarm: {text}"));
    }
}

/// Nightly dreaming is a core job.
pub fn ensure_system_jobs(app: &App) {
    let exists: bool = app.db.lock().query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE id = 'job_dreaming')", [], |r| r.get(0)).unwrap_or(false);
    if !exists {
        let sched = json!({ "every": "day", "at": format!("{:02}:00", app.cfg.dreaming_hour) });
        if let Some(next) = next_run(&sched, &app.cfg.timezone, util::unix_now()) {
            let _ = app.db.lock().execute(
                "INSERT INTO jobs (id, kind, text, schedule, timezone, next_run, created, created_by) VALUES ('job_dreaming', 'system', 'dreaming', ?1, ?2, ?3, ?4, 'core')",
                params![sched.to_string(), app.cfg.timezone, next, util::now_iso()],
            );
        }
    }
}

/// The ready-made reports, made once: a daily one at 09:00 and a nightly one at 21:00 (the
/// server's time zone). They are ordinary tasks: pause, change or cancel them in Automation, and
/// they stay gone (`reports.seeded`). Each ends with a phone notification of the key points.
pub fn ensure_reports(app: &App) {
    let seeded: bool = app.db.lock().query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE key = 'reports.seeded')", [], |r| r.get(0)).unwrap_or(true);
    if seeded {
        return;
    }
    let reports = [
        ("Daily report", "09:00", "Today's calendar, reminders and weather", "Daily report. Check today's calendar, reminders due today and the weather where I am. Then call notify (title Today): 2-3 short lines on what is on, anything late or clashing, and one thing to remember. If the day is empty, say so in one line."),
        ("Nightly report", "21:00", "A look back at your day and what's next", NIGHTLY_TEXT),
    ];
    for (name, at, desc, text) in reports {
        let sched = json!({ "every": "day", "at": at, "report": true });
        let _ = create_job_with(app, "task", text, &sched, false, "core", None, &JobExtra { name: Some(name.into()), description: Some(desc.into()), ..Default::default() });
    }
    let _ = app.db.lock().execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('reports.seeded', '1')", []);
}

/// `scheduler` plugin tools. Jobs made in a turn that held outside content are marked `outside`.
pub fn tool(app: &Arc<App>, thread: &str, outside: bool, tool: &str, a: &Value) -> Result<Value, String> {
    let text = a["text"].as_str().unwrap_or_default();
    let sound = a["sound"].as_str().filter(|s| !s.is_empty()).map(String::from);
    match tool {
        "create_reminder" if !a["dates"].is_null() || !a["times"].is_null() => make_timed(app, "reminder", a, outside, "assistant", Some(thread)),
        "create_reminder" => {
            if text.trim().is_empty() {
                return Err("text is required".into());
            }
            // Small models "remind" in 0 minutes to tell the user something now; that is notify.
            if a["in_minutes"].as_f64().is_some_and(|m| m < 1.0) {
                return Err("A reminder is for later (in_minutes 1 or more). To tell the user something now, call the built-in tool notify {text} instead.".into());
            }
            let ud = until_done_of(a)?;
            let mut sched = if let Some(m) = a["in_minutes"].as_i64() {
                in_minutes_schedule(app, m)
            } else {
                // Small models give a day without a time ("2 days before the bill": dates
                // ["2026-12-03"]). A day alone means 09:00 that day.
                let day = a["date"].as_str().or_else(|| a["dates"].as_array().and_then(|d| d.first()).and_then(|d| d.as_str())).or(a["dates"].as_str()).map(str::trim);
                let clock = a["time"].as_str().or(a["at"].as_str().filter(|t| t.trim().len() <= 5)).unwrap_or("09:00").trim();
                let joined;
                let at = match (a["at"].as_str().filter(|t| t.trim().len() > 5), day) {
                    (Some(full), _) => full,
                    (None, Some(d)) if d.len() == 10 => { joined = format!("{d} {clock}"); joined.as_str() }
                    _ => a["at"].as_str().or(a["time"].as_str()).ok_or("give at (2026-11-14 15:00 or 15:00), a date (2026-11-14, 09:00 is used), or in_minutes")?,
                };
                json!({ "at": next_clock_time(app, at)?, "timezone": a["timezone"] })
            };
            add_until_done(&mut sched, ud);
            let ring = a["ring"].as_bool().unwrap_or(false);
            create_job_with(app, "reminder", text, &sched, outside, "assistant", Some(thread), &JobExtra { ring, sound, ..Default::default() })
        }
        "create_recurring" => {
            if text.trim().is_empty() {
                return Err("text is required".into());
            }
            let a = &{ let mut b = a.clone(); if b["at"].is_null() { b["at"] = b["ats"].clone(); } b };
            let mut sched = match parse_days(&a["days"])? {
                Some(d) => json!({ "every": "days", "days": d, "at": a["at"], "timezone": a["timezone"] }),
                None => json!({ "every": a["every"], "at": a["at"], "weekday": a["weekday"], "timezone": a["timezone"] }),
            };
            add_until_done(&mut sched, until_done_of(a)?);
            let ring = a["ring"].as_bool().unwrap_or(false);
            create_job_with(app, "recurring", text, &sched, outside, "assistant", Some(thread), &JobExtra { ring, sound, ..Default::default() })
        }
        "schedule_task" | "schedule_recurring_task" => {
            let repeats = a["every_minutes"].is_number() || a["every"].is_string() || !a["days"].is_null();
            if repeats != (tool == "schedule_recurring_task") {
                return Err(if repeats { "that repeats: use schedule_recurring_task".into() } else { "give a repeat (every_minutes, every or days)".to_string() });
            }
            if text.trim().is_empty() {
                return Err("text is required: say what to do when it starts".into());
            }
            let sched = if let Some(m) = a["every_minutes"].as_i64() {
                if m < 15 {
                    return Err("every_minutes must be 15 or more".into());
                }
                json!({ "every_minutes": m, "timezone": a["timezone"], "quiet": a["quiet"].as_bool().filter(|q| *q), "report": a["report"].as_bool().filter(|q| *q) })
            } else if a["every"].is_string() || !a["days"].is_null() {
                match parse_days(&a["days"])? {
                    Some(d) => json!({ "every": "days", "days": d, "at": a["at"], "timezone": a["timezone"] }),
                    None => json!({ "every": a["every"], "at": a["at"], "weekday": a["weekday"], "timezone": a["timezone"] }),
                }
            } else if let Some(m) = a["in_minutes"].as_i64() {
                in_minutes_schedule(app, m)
            } else {
                let at = a["at"].as_str().ok_or("give in_minutes, or at (2026-11-14 15:00 or 15:00), or a repeat")?;
                json!({ "at": next_clock_time(app, at)?, "timezone": a["timezone"] })
            };
            let mut sched = sched;
            apply_model(app, &mut sched, a)?;
            let name = task_name(a, text);
            create_job_with(app, "task", text, &sched, outside, "assistant", Some(thread), &JobExtra { name: Some(name), description: task_desc(a), ..Default::default() })
        }
        "run_task_on_notification" => {
            if outside {
                return Err("A task that runs on notifications cannot be set up from outside content. Ask the user to say it themselves.".into());
            }
            if text.trim().is_empty() {
                return Err("text is required: say what to do each time the notification comes".into());
            }
            let given = a["app"].as_str().map(str::trim).filter(|x| !x.is_empty()).ok_or("app is required: the app's package name, e.g. com.google.android.gm for Gmail (see known_apps)")?;
            // Small models give the app's name ("WhatsApp"); the phone sends package names.
            let app_id = if given.contains('.') {
                given
            } else {
                let g = given.to_lowercase();
                KNOWN_APPS.iter().find(|(_, n)| n.to_lowercase() == g || n.to_lowercase().split(' ').next() == Some(g.as_str())).map(|(p, _)| *p)
                    .ok_or_else(|| format!("'{given}' is not a package name. Call known_apps and use its `app` value (WhatsApp is com.whatsapp)."))?
            };
            if !app_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
                return Err("app must be a package name like com.google.android.gm".into());
            }
            let contains = a["contains"].as_str().map(str::trim).filter(|x| !x.is_empty()).map(|x| x.chars().take(80).collect::<String>());
            let mut sched = json!({ "on": "notification", "app": app_id, "contains": contains });
            apply_model(app, &mut sched, a)?;
            let name = task_name(a, text);
            create_job_with(app, "task", text, &sched, false, "assistant", Some(thread), &JobExtra { name: Some(name), description: task_desc(a), ..Default::default() })
        }
        "remind_at_place" | "run_task_at_place" => {
            if outside {
                return Err("This cannot be set up from outside content. Ask the user to say it themselves.".into());
            }
            if text.trim().is_empty() {
                return Err("text is required".into());
            }
            // A reminder only shows its words. "Tell me what's on my to-do list" needs a look-up when
            // it fires, so it is a task (which asks the user first): say so instead of saving words
            // that would only read "Tell me what's on my to-do list" at the door.
            if tool == "remind_at_place" && needs_work(text) {
                return Err(format!("\"{}\" needs something looked up or done when it fires, so a reminder cannot do it. Call run_task_at_place with the same place and text instead.", util::clean_line(text, 12)));
            }
            let mut sched = place_schedule(app, a)?;
            if tool == "run_task_at_place" {
                apply_model(app, &mut sched, a)?;
            } else {
                add_until_done(&mut sched, until_done_of(a)?);
            }
            let (kind, name) = if tool == "remind_at_place" { ("reminder", None) } else { ("task", Some(task_name(a, text))) };
            create_job_with(app, kind, text, &sched, false, "assistant", Some(thread), &JobExtra { name, ..Default::default() })
        }
        "known_apps" => Ok(json!({ "apps": KNOWN_APPS.iter().map(|(p, n)| json!({ "app": p, "name": n })).collect::<Vec<_>>(),
            "note": "Common package names. The phone's Automation page lists every app that has sent a notification." })),
        "pause_task" => set_paused(app, a["id"].as_str().unwrap_or_default(), true),
        "resume_task" => set_paused(app, a["id"].as_str().unwrap_or_default(), false),
        "run_task_now" => run_now(app, a["id"].as_str().unwrap_or_default()).map(|t| json!({ "started": t })),
        "create_alarm" => create_alarm(app, a, outside, "assistant", Some(thread)),
        "create_alarms" => create_alarms(app, a, outside, "assistant", Some(thread)),
        "skip_day" => skip_job_day(app, a["id"].as_str().unwrap_or_default(), a["date"].as_str().unwrap_or_default(), false),
        "unskip_day" => skip_job_day(app, a["result"]["id"].as_str().or(a["id"].as_str()).unwrap_or_default(), a["result"]["date"].as_str().or(a["date"].as_str()).unwrap_or_default(), true),
        "update_job" => update_job(app, a["id"].as_str().unwrap_or_default(), a, outside),
        "restore_job" => restore_job(app, &a["result"]["previous"]),
        "list_jobs" => Ok(json!({ "jobs": list_jobs(app, false), "ringing": ringing(app), "already_happened": recent_runs(app),
            "note": "already_happened lists what rang, was sent or ran in the last 24 hours: it is done, not missing. Never set it again or remind about it." })),
        "list_sounds" => Ok(json!({ "sounds": crate::sounds::list(app) })),
        "reminder_log" => {
            let days = a["days"].as_f64().unwrap_or(1.0).clamp(1.0, 14.0) as i64;
            Ok(json!({ "reminders": reminder_log(app, util::unix_now() - days * 86_400),
                "note": "status: done = the user tapped Done; missed = it asked for Done, came again each time and was never marked done; waiting = it comes again soon; sent = it did not ask for Done and none was tapped (the user may still have done it)." }))
        }
        "snooze_alarm" => snooze(app, a["id"].as_str(), a["minutes"].as_i64(), None),
        "dismiss_alarm" => dismiss(app, a["id"].as_str(), None),
        "cancel_job" => {
            let id = a["id"].as_str().unwrap_or_default();
            if cancel_job(app, id) { Ok(json!({ "cancelled": id })) } else { Err("no such active job".into()) }
        }
        "cancel_job_undo" => {
            let mut ids: Vec<String> = a["result"]["ids"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            if ids.is_empty() {
                ids.push(a["result"]["id"].as_str().unwrap_or_default().to_string());
            }
            let done = ids.iter().filter(|id| cancel_job(app, id)).count();
            if done > 0 { Ok(json!({ "cancelled": ids, "count": done })) } else { Err("that job already ran or is gone".into()) }
        }
        "uncancel_job" => {
            let id = a["args"]["id"].as_str().unwrap_or_default();
            let n = app.db.lock().execute("UPDATE jobs SET status = 'active' WHERE id = ?1 AND status = 'cancelled' AND next_run > ?2", params![id, util::unix_now()]).unwrap_or(0);
            if n > 0 { Ok(json!({ "restored": id })) } else { Err("that job's time has passed; make a new one".into()) }
        }
        _ => Err("no such tool".into()),
    }
}

/// A new app version was published (its `version.json` changed): tell every connected phone at
/// once (`app.updated`), so it shows the update banner without waiting for its next check.
fn app_update_watch(app: &App) {
    let m = std::fs::metadata(app.cfg.server_dir.join("app").join("version.json")).and_then(|m| m.modified()).ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let prev = app.set_mark("appver", m); // -1 the first time: starting up says nothing
    if prev >= 0 && m != prev && m > 0 {
        app.feed.emit(None, None, "app.updated", json!({}));
    }
}

/// Called every few seconds by the core timer.
pub fn tick(app: &Arc<App>) {
    if !crate::power::is_on(app) {
        return; // AssistX is switched off: nothing fires, nothing thinks
    }
    app.sync_memory_files();
    crate::ambient::maybe_purge(&app.db);
    crate::dreaming::stop_stuck(app);
    crate::ambient::maybe_notice(app);
    crate::dreaming::maybe_auto(app);
    crate::embed::maybe_work(app);
    crate::models::keep_light_warm(app);
    crate::status::maybe_watch(app);
    crate::usage::maybe_sample(app);
    expire_rings(app);
    app_update_watch(app);
    crate::audit::maybe_prune(app);
    crate::location::maybe_suggest(app);
    crate::signals::maybe_fallback(app);
    crate::travel::maybe_check(app);
    crate::detect::maybe_gym(app);
    crate::spotify::maybe_poll(app);
    let now = util::unix_now();
    #[allow(clippy::type_complexity)]
    let due: Vec<(String, String, String, String, String, i64, i64, i64, Option<String>, Option<String>)> = {
        let c = app.db.lock();
        let mut st = c.prepare("SELECT id, kind, text, schedule, timezone, next_run, outside, ring, sound, event_id FROM jobs WHERE status = 'active' AND next_run <= ?1").expect("prepare");
        st.query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)))
            .map(|x| x.flatten().collect()).unwrap_or_default()
    };
    for (id, kind, text, sched, tzname, due_at, outside, ring, sound, event_id) in due {
        let schedule: Value = serde_json::from_str(&sched).unwrap_or(Value::Null);
        let late = now - due_at > LATE_AFTER_SECS;
        // Missed slots collapse into one run (docs/00).
        let next = if kind == "event" {
            crate::calendar::next_reminder_run(app, &schedule, now)
        } else if schedule["every"].is_string() || schedule["every_minutes"].is_number() {
            next_run(&schedule, &tzname, now)
        } else {
            None
        };
        let status = if next.is_some() { "active" } else { "done" };
        let _ = app.db.lock().execute("UPDATE jobs SET last_run = ?1, next_run = ?2, status = ?3 WHERE id = ?4", params![now, next, status, id]);
        if kind == "system" && text == "dreaming" {
            let _ = dreaming::start_run(app, false);
            continue;
        }
        crate::audit::event(app, "job.fired", json!({ "job": id, "kind": kind, "text": util::clean_line(&text, 12), "late": late, "due": util::iso(due_at) }));
        // Every alarm rings, as it does on the phone; one saved before jobs had the ring flag has 0 there.
        let ring = (ring != 0 || kind == "alarm") && outside == 0;
        // An alarm that is hours late (the server was off) is a notice, not a ring.
        let stale = now - due_at > STALE_ALARM_SECS;
        if kind == "alarm" {
            if !ring || stale {
                notice(app, "urgent", &format!("Missed alarm: {text}"));
            } else if let Some(r) = ring_now(app, &id, due_at, &text, sound.as_deref()) {
                // A morning alarm also plays the wake music on the speaker at home (src/speakers.rs).
                crate::speakers::alarm_rang(app, &r, due_at, &text);
            }
            continue;
        }
        // Reminders and calendar reminders reach the phone at once, without waiting for the model.
        if matches!(kind.as_str(), "reminder" | "event" | "recurring") {
            let text = if kind == "event" { crate::calendar::reminder_text(app, &schedule).unwrap_or(text.clone()) } else { text.clone() };
            app.feed.emit(None, None, "reminder.due", json!({
                "job_id": id, "text": text, "event_id": event_id, "late": late, "outside": outside != 0,
                "ring": ring && !stale, "sound": sound.as_deref().unwrap_or("default"), "sound_url": sound.as_deref().and_then(|s| crate::sounds::url(app, s)),
            }));
            if ring && !stale {
                ring_now(app, &id, due_at, &text, sound.as_deref());
            }
            if kind == "event" {
                continue;
            }
            // A reminder is the user's own words, sent as they are. No model turn: a small model
            // read "Check the oven" as an order to itself and sent confused notices. The notice
            // carries the job, so the phone offers Snooze and Done.
            let shown = if late { format!("{text} (late)") } else { text.clone() };
            notice_for_job(app, if kind == "reminder" && outside == 0 { "urgent" } else { "normal" }, &shown, &id);
            continue;
        }
        if kind == "task" {
            start_task(app, &id, &text, outside != 0, late, None);
            continue;
        }
        if kind == "ha_action" {
            run_home_action(app, &id, &schedule["action"]);
            continue;
        }
        app.ensure_thread(SYSTEM_THREAD, "system", "scheduler");
        app.start_turn(SYSTEM_THREAD, "schedule", json!({ "job": { "id": id, "text": text, "outside": outside != 0, "late": late, "priority": if kind == "reminder" { "urgent" } else { "normal" } } }));
    }
    nag_due(app);
    deliver_held(app);
}

fn local_minutes(app: &App, utc: i64) -> u32 {
    let z = zone(&app.cfg.timezone);
    (tz::civil(utc + z.offset_at(utc)).3 / 60) as u32
}

fn in_quiet(app: &App, utc: i64) -> bool {
    let Some((a, b)) = app.cfg.quiet_hours else { return false };
    let m = local_minutes(app, utc);
    if a <= b { m >= a && m < b } else { m >= a || m < b }
}

fn sent_today(app: &App) -> u32 {
    app.db.lock().query_row("SELECT COUNT(*) FROM notices WHERE delivered = 1 AND silent = 0 AND ts > ?1", [util::unix_now() - 86_400], |r| r.get::<_, i64>(0)).unwrap_or(0) as u32
}

/// An unasked message (docs/05 #7). `urgent` any time (still capped); `normal` outside quiet
/// hours; `digest` waits for the next brief after quiet hours.
pub fn notice(app: &App, priority: &str, text: &str) {
    notice_full(app, &Notice { priority, title: None, text, silent: false, thread: None });
}

/// A notice a reminder made. It carries the job id, so the phone can offer Snooze and Done on it. A reminder made with
/// `until_done` (and not from outside content) comes again as "Still to do: ..." until Done is tapped.
pub fn notice_for_job(app: &App, priority: &str, text: &str, job_id: &str) -> Option<i64> {
    let n = notice_row(app, &Notice { priority, title: None, text, silent: false, thread: None }, Some(job_id), None);
    let job: Option<(String, i64)> = app.db.lock().query_row("SELECT schedule, outside FROM jobs WHERE id = ?1", [job_id], |r| Ok((r.get(0)?, r.get(1)?))).ok();
    if let (Some(n), Some((sched, 0))) = (n, job) {
        let s: Value = serde_json::from_str(&sched).unwrap_or(Value::Null);
        if let (Some(every), Some(times)) = (s["until_done"].as_i64(), s["until_done_times"].as_i64()) {
            let _ = app.db.lock().execute("UPDATE notices SET nag_left = ?1, nag_every = ?2, nag_next = ?3 WHERE n = ?4", params![times, every * 60, util::unix_now() + every * 60, n]);
        }
    }
    n
}

/// "Still to do": reminders waiting for Done whose next repeat is due. Each repeat is a new notice (the phone reads by
/// cursor), pointing at the first one of its chain; a tap on Done or Snooze on any of them ends the chain.
fn nag_due(app: &App) {
    let now = util::unix_now();
    #[allow(clippy::type_complexity)]
    let due: Vec<(i64, String, String, String, i64, i64, i64)> = {
        let c = app.db.lock();
        let Ok(mut st) = c.prepare("SELECT n, priority, text, job_id, nag_left, COALESCE(nag_every, 600), COALESCE(first_n, n) FROM notices WHERE nag_left > 0 AND done_at IS NULL AND job_id IS NOT NULL AND nag_next IS NOT NULL AND nag_next <= ?1 ORDER BY n LIMIT 20") else { return };
        st.query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))).map(|x| x.flatten().collect()).unwrap_or_default()
    };
    for (n, priority, text, job, left, every, first) in due {
        let _ = app.db.lock().execute("UPDATE notices SET nag_left = 0, nag_next = NULL WHERE n = ?1", [n]);
        let base = text.strip_prefix("Still to do: ").unwrap_or(&text).trim_end_matches(" (late)").to_string();
        let words = format!("Still to do: {base}");
        let Some(m) = notice_row(app, &Notice { priority: &priority, title: None, text: &words, silent: false, thread: None }, Some(&job), Some(first)) else { continue };
        if left > 1 {
            let _ = app.db.lock().execute("UPDATE notices SET nag_left = ?1, nag_every = ?2, nag_next = ?3 WHERE n = ?4", params![left - 1, every, now + every, m]);
        }
        crate::audit::event(app, "reminder.nag", json!({ "job": job, "notice": m, "first": first, "left": left - 1 }));
        eprintln!("scheduler: reminder {job} not marked done yet: sent it again ({} more to go)", left - 1);
    }
}

/// Done on a reminder's notice (the phone's Done button): this notice and every repeat of it count as done, and no more
/// repeats come. Tapping it twice is fine.
pub fn notice_done(app: &App, n: i64) -> Result<Value, String> {
    let row: Option<(Option<String>, i64)> = app.db.lock().query_row("SELECT job_id, COALESCE(first_n, n) FROM notices WHERE n = ?1", [n], |r| Ok((r.get(0)?, r.get(1)?))).ok();
    let (job, first) = row.ok_or("no such notice")?;
    let job = job.ok_or("that notice is not a reminder")?;
    let now = util::unix_now();
    let changed = app.db.lock().execute("UPDATE notices SET done_at = COALESCE(done_at, ?1), nag_left = 0, nag_next = NULL WHERE n = ?2 OR first_n = ?2", params![now, first]).unwrap_or(0);
    crate::audit::event(app, "reminder.done", json!({ "job": job, "notice": n, "first": first }));
    eprintln!("scheduler: reminder {job} marked done (notice {n}, {changed} notice(s) in its chain)");
    app.feed.emit(None, None, "notice.done", json!({ "n": n, "first": first, "job_id": job }));
    Ok(json!({ "ok": true, "done": n, "job_id": job }))
}

/// What happened to the reminders sent since `since`: one line per reminder (a reminder and its repeats are one), with
/// `status` `done` (Done was tapped), `waiting` (it still comes again), `missed` (it asked for Done, came every time
/// and was never marked done) or `sent` (it did not ask for Done and none was tapped).
pub fn reminder_log(app: &App, since: i64) -> Vec<Value> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(i64, i64, String, String, Option<i64>, i64, Option<i64>, i64)> = {
        let c = app.db.lock();
        // Reminders that came from outside content (a mail, a page) never wait for Done and are left out: their words are not the user's.
        let Ok(mut st) = c.prepare("SELECT COALESCE(first_n, n), n, text, job_id, done_at, nag_left, nag_every, ts FROM notices WHERE job_id IS NOT NULL AND ts > ?1 AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.id = notices.job_id AND j.outside = 1) ORDER BY n") else { return vec![] };
        st.query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))).map(|x| x.flatten().collect()).unwrap_or_default()
    };
    let mut chains: Vec<(i64, Value)> = Vec::new();
    for (first, _n, text, job, done, left, every, ts) in rows {
        let i = match chains.iter().position(|(f, _)| *f == first) {
            Some(i) => i,
            None => {
                let words = text.strip_prefix("Still to do: ").unwrap_or(&text).trim_end_matches(" (late)").to_string();
                chains.push((first, json!({ "text": words, "job_id": job, "sent": local_str(app, ts), "times_sent": 0, "asked_for_done": false, "done": null, "status": "sent" })));
                chains.len() - 1
            }
        };
        let c = &mut chains[i].1;
        c["times_sent"] = json!(c["times_sent"].as_i64().unwrap_or(0) + 1);
        if every.is_some() {
            c["asked_for_done"] = json!(true);
        }
        if let Some(d) = done {
            c["done"] = json!(local_str(app, d));
            c["status"] = json!("done");
        } else if c["status"] != "done" {
            // The newest notice of the chain says where it stands.
            c["status"] = json!(if left > 0 { "waiting" } else if c["asked_for_done"] == true { "missed" } else { "sent" });
        }
    }
    chains.into_iter().map(|(_, v)| v).collect()
}

/// The phone's list of places to watch changed (a place job came, went or was used up).
fn fences_changed(app: &App) {
    app.feed.emit(None, None, "fences.changed", json!({}));
}

/// Snooze a notice that came from a reminder: the same words again after `minutes`.
/// A reminder that waited for Done keeps waiting for it after a snooze; its repeats stop until then.
pub fn snooze_notice(app: &App, n: i64, minutes: i64) -> Result<Value, String> {
    let row: Option<(String, String, i64)> = app.db.lock().query_row("SELECT text, job_id, COALESCE(first_n, n) FROM notices WHERE n = ?1 AND job_id IS NOT NULL", [n], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok();
    let (text, job, first) = row.ok_or("that notice has nothing to snooze")?;
    let text = text.strip_prefix("Still to do: ").unwrap_or(&text).to_string();
    let m = minutes.clamp(1, 24 * 60);
    let _ = app.db.lock().execute("UPDATE notices SET nag_left = 0, nag_next = NULL WHERE n = ?1 OR first_n = ?1", [first]);
    let mut sched = in_minutes_schedule(app, m);
    let old: Option<String> = app.db.lock().query_row("SELECT schedule FROM jobs WHERE id = ?1", [&job], |r| r.get(0)).ok();
    if let Some(old) = old.and_then(|o| serde_json::from_str::<Value>(&o).ok()) && old["until_done"].is_number() {
        sched["until_done"] = old["until_done"].clone();
        sched["until_done_times"] = old["until_done_times"].clone();
    }
    create_job_with(app, "reminder", &text, &sched, false, "user", None, &JobExtra::default())
}

/// A notice with all its parts. `silent` ones carry no sound or buzz (the client shows them quietly), skip
/// quiet hours and the daily cap. Returns what happened, in words the model can use.
pub struct Notice<'a> {
    pub priority: &'a str,
    pub title: Option<&'a str>,
    pub text: &'a str,
    pub silent: bool,
    pub thread: Option<&'a str>,
}

pub fn notice_full(app: &App, n: &Notice) -> &'static str {
    notice_send(app, n, None, None).0
}

/// `notice_full` for a reminder: the notice carries `job`, and `first` (the first notice of its chain, else itself).
/// Returns the new notice's number.
fn notice_row(app: &App, n: &Notice, job: Option<&str>, first: Option<i64>) -> Option<i64> {
    notice_send(app, n, job, first).1
}

fn notice_send(app: &App, n: &Notice, job: Option<&str>, first: Option<i64>) -> (&'static str, Option<i64>) {
    let priority = if ["urgent", "normal", "digest"].contains(&n.priority) { n.priority } else { "normal" };
    let now = util::unix_now();
    let capped = !n.silent && priority != "urgent" && sent_today(app) >= app.cfg.notices_per_day;
    let can_send = n.silent || (!capped && match priority {
        "urgent" => true,
        "normal" => !in_quiet(app, now),
        _ => false,
    });
    let text = util::clean_line(n.text, 80);
    let title = n.title.map(|t| util::clean_line(t, 10)).filter(|t| !t.is_empty());
    let row = {
        let c = app.db.lock();
        match c.execute(
            "INSERT INTO notices (priority, text, ts, delivered, title, silent, thread_id, job_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![priority, text, now, can_send as i64, title, n.silent as i64, n.thread, job],
        ) {
            Ok(_) => {
                let row = c.last_insert_rowid();
                if job.is_some() {
                    let _ = c.execute("UPDATE notices SET first_n = ?1 WHERE n = ?2", params![first.unwrap_or(row), row]);
                }
                Some(row)
            }
            Err(e) => {
                eprintln!("scheduler: could not save a notice: {e}");
                None
            }
        }
    };
    if can_send {
        app.feed.emit(None, None, "assistant.notice", json!({ "priority": priority, "title": title, "text": text, "silent": n.silent, "thread_id": n.thread }));
        ("sent", row)
    } else if capped {
        ("not sent: the daily limit of notifications is used up (it is saved and will go out later)", row)
    } else {
        ("held: it is quiet hours, so it goes out when they end", row)
    }
}

/// After quiet hours: send held normal notices, and digests as one brief.
fn deliver_held(app: &App) {
    let now = util::unix_now();
    if in_quiet(app, now) {
        return;
    }
    let held: Vec<(i64, String, String, Option<String>, Option<String>, Option<String>)> = {
        let c = app.db.lock();
        let mut st = c.prepare("SELECT n, priority, text, title, thread_id, job_id FROM notices WHERE delivered = 0 ORDER BY n LIMIT 50").expect("prepare");
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).map(|x| x.flatten().collect()).unwrap_or_default()
    };
    if held.is_empty() || sent_today(app) >= app.cfg.notices_per_day {
        return;
    }
    // A phone remembers how far it has read (a cursor on `n`). A held notice sits BEHIND that
    // cursor, so flipping its flag would never reach any phone. Instead the held row is replaced
    // by a new, delivered row at the end of the list, and only then is the phone told.
    let digest: Vec<&str> = held.iter().filter(|h| h.1 == "digest").map(|h| h.2.as_str()).collect();
    {
        let c = app.db.lock();
        for (n, p, t, title, th, job) in &held {
            let _ = c.execute("DELETE FROM notices WHERE n = ?1", [n]);
            if p != "digest" {
                let _ = c.execute("INSERT INTO notices (priority, text, ts, delivered, title, silent, thread_id, job_id) VALUES (?1, ?2, ?3, 1, ?4, 0, ?5, ?6)", params![p, t, now, title, th, job]);
            }
        }
        if !digest.is_empty() {
            let _ = c.execute("INSERT INTO notices (priority, text, ts, delivered, title, silent) VALUES ('digest', ?1, ?2, 1, 'Digest', 0)", params![digest.join("\n"), now]);
        }
    }
    for (_, p, t, title, th, _) in held.iter().filter(|h| h.1 != "digest") {
        app.feed.emit(None, None, "assistant.notice", json!({ "priority": p, "title": title, "text": t, "silent": false, "thread_id": th, "held": true }));
    }
    if !digest.is_empty() {
        app.feed.emit(None, None, "assistant.notice", json!({ "priority": "digest", "text": digest.join("\n"), "items": digest.len() }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_prompt_gets_a_short_first_sentence() {
        let p = "Check my inbox for anything from the school and tell me what needs a reply today. Then look at the calendar and list the three most important things for tomorrow, including travel time and weather.";
        assert_eq!(derive_description(p), "Check my inbox for anything from the school and tell me what needs a reply today");
        let long = "word ".repeat(80);
        let d = derive_description(&long);
        assert!(d.chars().count() <= 90 && d.ends_with('\u{2026}'), "{d}");
    }

    #[test]
    fn explicit_description_wins_and_missing_or_empty_is_derived() {
        assert_eq!(job_description("task", Some("Daily school mail check"), "Long prompt. More."), Some("Daily school mail check".into()));
        assert_eq!(job_description("task", Some("  "), "Check the weather. Then tell me."), Some("Check the weather".into()));
        assert_eq!(job_description("task", None, "Check the weather."), Some("Check the weather".into()));
        assert_eq!(job_description("task", None, ""), None);
        assert_eq!(job_description("reminder", None, "Buy milk"), None);
    }

    #[test]
    fn empty_prompt_gives_empty_description_and_special_characters_are_stripped() {
        assert_eq!(derive_description("   "), "");
        assert_eq!(derive_description(""), "");
        let d = derive_description("<script>alert(1)</script> check `rm -rf` {now}");
        assert!(!d.contains('<') && !d.contains('>') && !d.contains('`') && !d.contains('{'), "{d}");
    }

    #[test]
    fn reminders_that_need_work_are_told_apart() {
        assert!(needs_work("Tell me what's on my to-do list"));
        assert!(needs_work("check the weather"));
        assert!(needs_work("play my workout playlist"));
        assert!(!needs_work("Buy milk"));
        assert!(!needs_work("Take out the recycling"));
        assert!(!needs_work("Tell Jordan happy birthday"));
    }

    #[test]
    fn reminder_text_reads_as_said_to_the_user() {
        assert_eq!(reminder_words("Remind the user to take my vitamins."), "Take your vitamins");
        assert_eq!(reminder_words("Grab my badge"), "Grab your badge");
        assert_eq!(reminder_words("remind me to call Mia"), "Call Mia");
        assert_eq!(reminder_words("get eggs"), "Get eggs");
        assert_eq!(reminder_words("Call mom, I promised"), "Call mom, you promised");
        assert_eq!(reminder_words("  "), "");
    }

    #[test]
    fn daily_job_keeps_local_time_across_dst() {
        // Berlin: 08:00 local is 07:00Z in winter and 06:00Z in summer.
        if Zone::load("Europe/Berlin").is_none() {
            return;
        }
        let s = json!({ "every": "day", "at": "08:00" });
        let jan = tz::local_midnight(2026, 1, 10);
        let jul = tz::local_midnight(2026, 7, 10);
        assert_eq!(next_run(&s, "Europe/Berlin", jan), Some(jan + 7 * 3600));
        assert_eq!(next_run(&s, "Europe/Berlin", jul), Some(jul + 6 * 3600));
    }

    #[test]
    fn weekly_and_once() {
        let now = tz::local_midnight(2026, 11, 11); // a Wednesday
        let w = json!({ "every": "week", "weekday": 5, "at": "10:00" });
        assert_eq!(next_run(&w, "UTC", now), Some(tz::local_midnight(2026, 11, 13) + 36_000));
        assert_eq!(next_run(&json!({ "at": "2026-11-12 09:30" }), "UTC", now), Some(tz::local_midnight(2026, 11, 12) + 9 * 3600 + 1800));
        assert_eq!(next_run(&json!({ "at": "2020-01-01 09:30" }), "UTC", now), None);
    }
}

#[cfg(test)]
mod pacific_tests {
    use super::*;

    #[test]
    fn pacific_clock_times_become_the_right_utc_before_and_after_the_november_change() {
        // 2026-11-16 07:00 in Los Angeles is PST (UTC-8): 15:00 UTC. The change back from daylight time was on 2026-11-01.
        let after = 1_794_787_200; // 2026-11-15 ~17:20 PST
        let day = next_run(&json!({ "every": "day", "at": "07:00" }), "America/Los_Angeles", after).unwrap();
        assert_eq!(util::iso(day), "2026-11-16T15:00:00Z", "a 7am alarm in November is 15:00 UTC");
        let once = next_run(&json!({ "at": "2026-11-16 19:30" }), "America/Vancouver", after).unwrap();
        // Vancouver no longer changes its clock: it stays at UTC-7 all year in the zone data.
        assert_eq!(util::iso(once), "2026-11-17T02:30:00Z");
        // A summer date is one hour different (PDT, UTC-7): the zone data really knows the change.
        let summer = next_run(&json!({ "at": "2027-07-01 07:00" }), "America/Los_Angeles", after).unwrap();
        assert_eq!(util::iso(summer), "2027-07-01T14:00:00Z");
    }
}

#[cfg(test)]
mod days_text_tests {
    use super::*;

    #[test]
    fn days_sent_as_text_are_understood() {
        let want = Some(vec![2, 4, 5]);
        assert_eq!(parse_days(&json!("[2,4,5]")).unwrap(), want);
        assert_eq!(parse_days(&json!("2, 4, 5")).unwrap(), want);
        assert_eq!(parse_days(&json!("Tuesday, Thursday and Friday")).unwrap(), want);
        assert_eq!(parse_days(&json!("tue thu fri")).unwrap(), want);
        assert_eq!(parse_days(&json!([2, 4, 5])).unwrap(), want);
        assert!(parse_days(&json!("sometimes")).is_err());
    }
}
