//! The assistant's own calendar (plugin `calendar`, docs/03).
//!
//! Events live in the database, in local wall time plus a zone, so daylight saving never moves
//! them. An event can repeat (day, week, weekdays, month, year, until a date) and can carry
//! reminders: each one is a scheduler job of kind `event` that follows the event. Change or delete
//! the event and its reminders move or go with it. A reminder may ring with a chosen sound.

use crate::scheduler::{self, JobExtra};
use crate::{App, tz, util};
use rusqlite::params;
use serde_json::{Value, json};

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS calendar_events (
  id TEXT PRIMARY KEY, title TEXT NOT NULL, start TEXT NOT NULL, end TEXT, all_day INTEGER NOT NULL DEFAULT 0,
  timezone TEXT NOT NULL, location TEXT, notes TEXT, repeat TEXT NOT NULL DEFAULT 'none', until TEXT,
  remind TEXT NOT NULL DEFAULT '[]', outside INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'active',
  created TEXT NOT NULL, updated TEXT NOT NULL, skip TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE IF NOT EXISTS phone_events (
  uid TEXT PRIMARY KEY, title TEXT NOT NULL, begin INTEGER NOT NULL, end INTEGER NOT NULL, all_day INTEGER NOT NULL DEFAULT 0,
  location TEXT, calendar TEXT
);
CREATE INDEX IF NOT EXISTS phone_events_begin ON phone_events (begin);
"#;

/// At most this many events from the phone's calendars are kept (the phone sends about two weeks).
pub const PHONE_MAX: usize = 600;

const REPEATS: &[&str] = &["none", "day", "week", "weekdays", "month", "year"];
/// Upcoming events shown in the index.
const INDEX_HOURS: i64 = 24;

#[derive(Clone, Debug)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub start: String,
    pub end: Option<String>,
    pub all_day: bool,
    pub timezone: String,
    pub location: Option<String>,
    pub notes: Option<String>,
    pub repeat: String,
    pub until: Option<String>,
    pub remind: Value,
    pub outside: bool,
    pub status: String,
    /// Days (`YYYY-MM-DD`) a repeating event does not happen on. The other days are untouched.
    pub skip: Vec<String>,
}

impl Event {
    fn json(&self) -> Value {
        json!({ "id": self.id, "title": self.title, "start": self.start, "end": self.end, "all_day": self.all_day,
            "timezone": self.timezone, "location": self.location, "notes": self.notes, "repeat": self.repeat,
            "until": self.until, "remind": self.remind, "outside": self.outside, "status": self.status, "skip": self.skip })
    }
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Event> {
    Ok(Event {
        id: r.get(0)?, title: r.get(1)?, start: r.get(2)?, end: r.get(3)?, all_day: r.get::<_, i64>(4)? != 0, timezone: r.get(5)?,
        location: r.get(6)?, notes: r.get(7)?, repeat: r.get(8)?, until: r.get(9)?,
        remind: serde_json::from_str(&r.get::<_, String>(10)?).unwrap_or(json!([])), outside: r.get::<_, i64>(11)? != 0, status: r.get(12)?,
        skip: serde_json::from_str(&r.get::<_, String>(13)?).unwrap_or_default(),
    })
}

const COLS: &str = "id, title, start, end, all_day, timezone, location, notes, repeat, until, remind, outside, status, skip";

pub fn get(app: &App, id: &str) -> Option<Event> {
    app.db.lock().query_row(&format!("SELECT {COLS} FROM calendar_events WHERE id = ?1"), [id], row).ok()
}

fn active(app: &App) -> Vec<Event> {
    let c = app.db.lock();
    let mut st = c.prepare(&format!("SELECT {COLS} FROM calendar_events WHERE status = 'active'")).expect("prepare");
    st.query_map([], row).map(|x| x.flatten().collect()).unwrap_or_default()
}

// ---------------- time ----------------

/// Local seconds (as if UTC) for `YYYY-MM-DD HH:MM`, or midnight for a bare date.
fn local_secs(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() == 10 { scheduler::parse_local(&format!("{s} 00:00")) } else { scheduler::parse_local(s) }
}

/// "Thu Dec 3, 2:00 PM to 3:00 PM" (or "Thu Dec 3, all day"): words a small model can copy
/// without getting the weekday or the hour wrong.
pub fn when_words(l: i64, len: i64, all_day: bool) -> String {
    let (_, m, d, s) = tz::civil(l);
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m as usize).clamp(1, 12) - 1];
    let wd = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][(l.div_euclid(86_400) + 4).rem_euclid(7) as usize];
    if all_day {
        return format!("{wd} {month} {d}, all day");
    }
    let clock = |s: i64| { let (h, mi) = (s / 3600 % 24, s % 3600 / 60); format!("{}:{mi:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" }) };
    if len > 0 { format!("{wd} {month} {d}, {} to {}", clock(s), clock((s + len).rem_euclid(86_400))) } else { format!("{wd} {month} {d}, {}", clock(s)) }
}

fn fmt_local(l: i64, all_day: bool) -> String {
    let (y, m, d, s) = tz::civil(l);
    if all_day { format!("{y:04}-{m:02}-{d:02}") } else { format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", s / 3600, s % 3600 / 60) }
}

fn add_months(l: i64, months: i64) -> Option<i64> {
    let (y, m, d, s) = tz::civil(l);
    let total = y * 12 + (m as i64 - 1) + months;
    let (ny, nm) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
    let mid = tz::local_midnight(ny, nm, d);
    // The 31st does not exist in every month: skip that one.
    (tz::civil(mid).2 == d).then_some(mid + s)
}

/// Local start times of an event's occurrences that begin in [from, to) (local seconds).
fn occurrences_local(ev: &Event, from: i64, to: i64, max: usize) -> Vec<i64> {
    let Some(first) = local_secs(&ev.start) else { return vec![] };
    let until = ev.until.as_deref().and_then(local_secs).map(|u| u + 86_399).unwrap_or(i64::MAX);
    let to = to.min(until.saturating_add(1));
    let mut out = vec![];
    let push = |l: i64, out: &mut Vec<i64>| -> bool {
        if l >= to || out.len() >= max { return false; }
        if l >= from { out.push(l); }
        true
    };
    match ev.repeat.as_str() {
        "day" | "week" | "weekdays" => {
            let step = if ev.repeat == "week" { 7 * 86_400 } else { 86_400 };
            let mut k = ((from - first) / step - 1).max(0);
            loop {
                let l = first + k * step;
                k += 1;
                if ev.repeat == "weekdays" && matches!(((l.div_euclid(86_400)) + 4).rem_euclid(7), 0 | 6) {
                    if l >= to { break; }
                    continue;
                }
                if !push(l, &mut out) { break; }
            }
        }
        "month" | "year" => {
            let step = if ev.repeat == "year" { 12 } else { 1 };
            for k in 0..2400 {
                let Some(l) = add_months(first, k * step) else { continue };
                if !push(l, &mut out) { break; }
            }
        }
        _ => { push(first, &mut out); }
    }
    out
}

fn length_secs(ev: &Event) -> i64 {
    match (local_secs(&ev.start), ev.end.as_deref().and_then(local_secs)) {
        (Some(a), Some(b)) if b > a => b - a,
        _ if ev.all_day => 86_400,
        _ => 3600,
    }
}

fn is_skipped(ev: &Event, local: i64) -> bool {
    !ev.skip.is_empty() && ev.skip.contains(&fmt_local(local, true))
}

/// Occurrences as JSON between two UTC instants. Skipped days are left out, or kept and marked when `with_skipped`
/// (the calendar page shows them dimmed, with a way back).
fn occurrences(ev: &Event, from_utc: i64, to_utc: i64, max: usize, with_skipped: bool) -> Vec<Value> {
    let z = scheduler::zone(&ev.timezone);
    let len = length_secs(ev);
    // Widen by a day for the zone offset, then filter exactly in UTC.
    occurrences_local(ev, from_utc - 86_400 - len, to_utc + 86_400, max + 4).into_iter()
        .map(|l| (l, z.local_to_utc(l)))
        .filter(|(l, u)| *u + len > from_utc && *u < to_utc && (with_skipped || !is_skipped(ev, *l)))
        .take(max)
        .map(|(l, _)| json!({ "event_id": ev.id, "title": ev.title, "day": crate::recall::day_label(l.div_euclid(86_400)), "when": when_words(l, len, ev.all_day), "start": fmt_local(l, ev.all_day), "end": fmt_local(l + len, ev.all_day && len % 86_400 == 0),
            "all_day": ev.all_day, "location": ev.location, "repeat": ev.repeat, "outside": ev.outside, "skipped": is_skipped(ev, l) }))
        .collect()
}

fn next_start_utc(ev: &Event, after_utc: i64) -> Option<i64> {
    let z = scheduler::zone(&ev.timezone);
    let from = after_utc + z.offset_at(after_utc) - 86_400;
    occurrences_local(ev, from, i64::MAX / 4, 40).into_iter().filter(|l| !is_skipped(ev, *l)).map(|l| z.local_to_utc(l)).find(|u| *u > after_utc)
}

// ---------------- reminders ----------------

/// `remind` may be `[10, 60]` or `[{"minutes": 10, "ring": true, "sound": "bell"}]`.
fn parse_remind(app: &App, v: &Value) -> Result<Value, String> {
    let list = match v {
        Value::Null => return Ok(json!([])),
        Value::Number(_) | Value::Object(_) => vec![v.clone()],
        Value::Array(a) => a.clone(),
        _ => return Err("remind is a list of minutes before, e.g. [10] or [{\"minutes\": 10, \"ring\": true}]".into()),
    };
    let mut out = vec![];
    for r in list.iter().take(5) {
        let (minutes, ring, sound) = match r {
            Value::Number(n) => (n.as_i64(), false, None),
            Value::Object(_) => (r["minutes"].as_i64(), r["ring"].as_bool().unwrap_or(false), r["sound"].as_str().filter(|s| !s.is_empty()).map(String::from)),
            _ => (None, false, None),
        };
        let minutes = minutes.filter(|m| (0..=60 * 24 * 14).contains(m)).ok_or("each reminder is 0 to 20160 minutes before")?;
        if let Some(s) = &sound {
            crate::sounds::check(app, s)?;
        }
        out.push(json!({ "minutes": minutes, "ring": ring, "sound": sound }));
    }
    Ok(Value::Array(out))
}

/// When an event reminder runs next (after `now`), or None when the event is gone or over.
pub fn next_reminder_run(app: &App, schedule: &Value, now: i64) -> Option<i64> {
    let ev = get(app, schedule["event"].as_str()?).filter(|e| e.status == "active")?;
    let before = schedule["before"].as_i64().unwrap_or(0) * 60;
    next_start_utc(&ev, now + before).map(|s| s - before)
}

/// Words for a due event reminder: `Dentist in 30 min (15:00, Main St)`.
pub fn reminder_text(app: &App, schedule: &Value) -> Option<String> {
    let ev = get(app, schedule["event"].as_str()?)?;
    let before = schedule["before"].as_i64().unwrap_or(0);
    let now = util::unix_now();
    let start = next_start_utc(&ev, now - 120)?;
    let when = if ev.all_day { "today".to_string() } else { scheduler::local_str(app, start)[11..].to_string() };
    let soon = match before { 0 => "now".to_string(), m if m < 60 => format!("in {m} min"), m if m % 60 == 0 && m < 1440 => format!("in {} h", m / 60), m => format!("in {} days", (m + 720) / 1440) };
    let place = ev.location.as_deref().map(|l| format!(", {l}")).unwrap_or_default();
    Some(format!("{} {soon} ({when}{place})", ev.title))
}

/// Replace an event's reminder jobs with fresh ones from its `remind` list.
fn sync_jobs(app: &App, ev: &Event) -> Vec<Value> {
    let _ = app.db.lock().execute("UPDATE jobs SET status = 'cancelled' WHERE event_id = ?1 AND status = 'active'", [&ev.id]);
    if ev.status != "active" {
        return vec![];
    }
    let mut made = vec![];
    for r in ev.remind.as_array().into_iter().flatten() {
        let sched = json!({ "event": ev.id, "before": r["minutes"], "timezone": ev.timezone });
        let Some(next) = next_reminder_run(app, &sched, util::unix_now()) else { continue };
        let x = JobExtra { ring: r["ring"] == true, sound: r["sound"].as_str().map(String::from), event_id: Some(ev.id.clone()), next_run: Some(next), name: None, description: None };
        if let Ok(j) = scheduler::create_job_with(app, "event", &ev.title, &sched, ev.outside, "calendar", None, &x) {
            made.push(j);
        }
    }
    made
}

// ---------------- writes ----------------

fn check_time(s: &str, all_day: bool) -> Result<String, String> {
    let s = s.trim().replace('T', " ");
    let s = if all_day && s.len() > 10 { s[..10].to_string() } else { s };
    local_secs(&s).ok_or_else(|| format!("'{s}' is not a time; use 2026-11-14 15:00 (or 2026-11-14 for all day)"))?;
    Ok(if s.len() == 10 || all_day { s } else { fmt_local(local_secs(&s).unwrap(), false) })
}

fn text_field(a: &Value, key: &str, max: usize) -> Option<String> {
    a[key].as_str().map(|s| s.trim().chars().take(max).collect::<String>()).filter(|s| !s.is_empty())
}

fn save(app: &App, ev: &Event) -> Result<(), String> {
    app.db.lock().execute(
        "INSERT INTO calendar_events (id, title, start, end, all_day, timezone, location, notes, repeat, until, remind, outside, status, created, updated)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14)
         ON CONFLICT(id) DO UPDATE SET title=?2, start=?3, end=?4, all_day=?5, timezone=?6, location=?7, notes=?8, repeat=?9, until=?10, remind=?11, outside=?12, status=?13, updated=?14",
        params![ev.id, ev.title, ev.start, ev.end, ev.all_day as i64, ev.timezone, ev.location, ev.notes, ev.repeat, ev.until, ev.remind.to_string(), ev.outside as i64, ev.status, util::now_iso()],
    ).map(|_| ()).map_err(|e| e.to_string())
}

/// Fill or change an event from tool or API fields. `base` is the event being changed.
fn apply(app: &App, base: Option<&Event>, a: &Value, outside: bool) -> Result<Event, String> {
    let all_day = a["all_day"].as_bool().unwrap_or(base.is_some_and(|b| b.all_day) || a["start"].as_str().is_some_and(|s| s.trim().len() == 10));
    let title = text_field(a, "title", 120).or(base.map(|b| b.title.clone())).ok_or("title is required")?;
    let start = match a["start"].as_str() { Some(s) => check_time(s, all_day)?, None => base.map(|b| b.start.clone()).ok_or("start is required, e.g. 2026-11-14 15:00")? };
    let end = match &a["end"] {
        Value::String(s) if !s.trim().is_empty() => Some(check_time(s, all_day)?),
        Value::Null if a.get("end").is_none() => base.and_then(|b| b.end.clone()),
        _ => None,
    };
    if let (Some(s), Some(e)) = (local_secs(&start), end.as_deref().and_then(local_secs))
        && e < s
    {
        return Err("end is before start".into());
    }
    let repeat = a["repeat"].as_str().map(|r| r.trim().to_ascii_lowercase()).or(base.map(|b| b.repeat.clone())).unwrap_or_else(|| "none".into());
    let repeat = if repeat.is_empty() || repeat == "once" { "none".into() } else { repeat };
    if !REPEATS.contains(&repeat.as_str()) {
        return Err(format!("repeat is one of {}", REPEATS.join(", ")));
    }
    let until = match a["until"].as_str() { Some(u) if !u.trim().is_empty() => Some(check_time(u, true)?), Some(_) => None, None => base.and_then(|b| b.until.clone()) };
    let remind = if a.get("remind").is_some() { parse_remind(app, &a["remind"])? } else { base.map(|b| b.remind.clone()).unwrap_or(json!([])) };
    let tzname = a["timezone"].as_str().map(String::from).or(base.map(|b| b.timezone.clone())).unwrap_or_else(|| app.cfg.timezone.clone());
    if tz::Zone::load(&tzname).is_none() {
        return Err(format!("unknown timezone '{tzname}'"));
    }
    let keep = |k: &str, max: usize, old: Option<&Option<String>>| -> Option<String> {
        if a.get(k).is_some() { text_field(a, k, max) } else { old.cloned().flatten() }
    };
    Ok(Event {
        id: base.map(|b| b.id.clone()).unwrap_or_else(|| util::new_id("evt")),
        title, start, end, all_day, timezone: tzname,
        location: keep("location", 200, base.map(|b| &b.location)),
        notes: keep("notes", 2000, base.map(|b| &b.notes)),
        repeat, until, remind,
        outside: outside || base.is_some_and(|b| b.outside),
        status: "active".into(),
        skip: base.map(|b| b.skip.clone()).unwrap_or_default(), // changing an event keeps the days already skipped (the database keeps them too)
    })
}

pub fn add(app: &App, a: &Value, outside: bool) -> Result<Value, String> {
    let ev = apply(app, None, a, outside)?;
    // The same event twice (a small model repeated the call) is kept once.
    if let Some(same) = active(app).into_iter().find(|e| e.start == ev.start && e.title.trim().eq_ignore_ascii_case(ev.title.trim())) {
        return Ok(json!({ "event": same.json(), "already": true, "note": "This event was already on the calendar; nothing new was added. Do not add it again." }));
    }
    save(app, &ev)?;
    let jobs = sync_jobs(app, &ev);
    app.force_index();
    Ok(json!({ "event": ev.json(), "reminders": jobs, "next": next_start_utc(&ev, util::unix_now() - 1).map(|u| scheduler::local_str(app, u)) }))
}

pub fn update(app: &App, id: &str, a: &Value, outside: bool) -> Result<Value, String> {
    let old = get(app, id).filter(|e| e.status == "active").ok_or("no such event")?;
    let ev = apply(app, Some(&old), a, outside)?;
    save(app, &ev)?;
    let jobs = sync_jobs(app, &ev);
    app.force_index();
    Ok(json!({ "event": ev.json(), "reminders": jobs, "previous": old.json() }))
}

pub fn delete(app: &App, id: &str) -> Result<Value, String> {
    let mut ev = get(app, id).filter(|e| e.status == "active").ok_or("no such event")?;
    let before = ev.json();
    ev.status = "deleted".into();
    save(app, &ev)?;
    sync_jobs(app, &ev);
    app.force_index();
    Ok(json!({ "deleted": id, "previous": before }))
}

/// Undo of update and delete: put the earlier event back, with its reminders.
fn restore(app: &App, prev: &Value) -> Result<Value, String> {
    let id = prev["id"].as_str().ok_or("nothing to restore")?;
    let mut ev = get(app, id).ok_or("no such event")?;
    ev = apply(app, Some(&ev), prev, prev["outside"] == true)?;
    save(app, &ev)?;
    sync_jobs(app, &ev);
    app.force_index();
    Ok(json!({ "restored": id }))
}

fn undo_add(app: &App, result: &Value) -> Result<Value, String> {
    delete(app, result["event"]["id"].as_str().ok_or("nothing to undo")?)
}

/// Occurrences between two local times (default: now to 7 days), soonest first.
pub fn list(app: &App, from: Option<&str>, to: Option<&str>, query: Option<&str>) -> Result<Value, String> {
    list_with(app, from, to, query, false)
}

/// Skip one day of a repeating event, or bring it back (`undo`). The other days, and the reminders for them, stay.
pub fn skip_day(app: &App, id: &str, date: &str, undo: bool) -> Result<Value, String> {
    let date = date.trim();
    if date.len() != 10 || local_secs(date).is_none() {
        return Err("date looks like 2026-11-20".into());
    }
    let ev = get(app, id).filter(|e| e.status == "active").ok_or("no such event")?;
    if ev.repeat == "none" {
        return Err("this event does not repeat; delete it instead".into());
    }
    let mut skip = ev.skip.clone();
    skip.retain(|d| d != date);
    if !undo {
        skip.push(date.to_string());
        skip.sort();
        skip.dedup();
        let keep_from = fmt_local(util::unix_now() - 400 * 86_400, true);
        skip.retain(|d| *d >= keep_from);
    }
    app.db.lock().execute("UPDATE calendar_events SET skip = ?1, updated = ?2 WHERE id = ?3", params![json!(skip).to_string(), util::now_iso(), id]).map_err(|e| e.to_string())?;
    if let Some(fresh) = get(app, id) {
        sync_jobs(app, &fresh); // the reminder for the next time follows
    }
    Ok(json!({ "event_id": id, "date": date, "skipped": !undo, "skip": skip }))
}

pub fn list_with(app: &App, from: Option<&str>, to: Option<&str>, query: Option<&str>, with_skipped: bool) -> Result<Value, String> {
    let z = scheduler::zone(&app.cfg.timezone);
    let now = util::unix_now();
    let parse = |s: Option<&str>| -> Result<Option<i64>, String> {
        s.map(|s| local_secs(&s.replace('T', " ")).map(|l| z.local_to_utc(l)).ok_or_else(|| format!("'{s}' is not a date"))).transpose()
    };
    let from_utc = parse(from)?.unwrap_or(now);
    let to_utc = match (parse(to)?, to.map(|t| t.trim().len() == 10)) {
        (Some(t), Some(true)) => t + 86_400, // a bare end date includes that whole day
        (Some(t), _) => t,
        (None, _) => from_utc + 7 * 86_400,
    };
    if to_utc - from_utc > 400 * 86_400 {
        return Err("ask for at most about a year at a time".into());
    }
    let q = query.map(|q| q.to_lowercase());
    let mut items: Vec<Value> = active(app).iter()
        .filter(|e| q.as_ref().is_none_or(|q| e.title.to_lowercase().contains(q) || e.location.as_deref().unwrap_or("").to_lowercase().contains(q) || e.notes.as_deref().unwrap_or("").to_lowercase().contains(q)))
        .flat_map(|e| occurrences(e, from_utc, to_utc, 200, with_skipped))
        .collect();
    // The phone's own calendars, read only, beside the assistant's events.
    items.extend(phone_items(app, from_utc, to_utc, q.as_deref()));
    items.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str()));
    items.truncate(200);
    Ok(json!({ "from": scheduler::local_str(app, from_utc), "to": scheduler::local_str(app, to_utc), "timezone": app.cfg.timezone, "events": items }))
}

/// The next day's events for the index, wrapped as outside content (titles may come from mail).
pub fn upcoming_line(app: &App) -> Option<String> {
    let now = util::unix_now();
    let list = list(app, None, None, None).ok()?;
    let soon: Vec<String> = list["events"].as_array()?.iter()
        .filter(|e| e["start"].as_str().and_then(local_secs).map(|l| scheduler::zone(&app.cfg.timezone).local_to_utc(l) < now + INDEX_HOURS * 3600).unwrap_or(false))
        .take(6)
        .map(|e| format!("- {} {}{}", e["start"].as_str().unwrap_or(""), e["title"].as_str().unwrap_or(""), e["location"].as_str().map(|l| format!(" ({l})")).unwrap_or_default()))
        .collect();
    if soon.is_empty() {
        return None;
    }
    Some(util::wrap_outside("calendar:upcoming", &format!("Now: {}\n{}", scheduler::local_str(app, now), soon.join("\n"))))
}

/// The one active event a few words name ("dentist", "Dentist appointment with Dr Patel").
fn find_one(app: &App, words: Option<&str>) -> Result<String, String> {
    let w = words.map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).ok_or("give the event's id (from list_events or find_events), or its title")?;
    let all = active(app);
    let exact: Vec<&Event> = all.iter().filter(|e| e.title.to_lowercase() == w).collect();
    let hits: Vec<&Event> = if exact.is_empty() {
        let keys: Vec<&str> = w.split(|c: char| !c.is_alphanumeric()).filter(|k| k.chars().count() >= 3).collect();
        all.iter().filter(|e| { let t = e.title.to_lowercase(); !keys.is_empty() && keys.iter().all(|k| t.contains(k)) }).collect()
    } else {
        exact
    };
    match hits.as_slice() {
        [one] => Ok(one.id.clone()),
        // Only in a calendar on the phone: say it can be read, not changed, here.
        [] => match phone_matches(app, &w).as_slice() {
            [] => Err(format!("no event matches '{w}'. Use find_events to look it up.")),
            [one, ..] => Err(phone_read_only(one)),
        },
        many => Err(format!("more than one event matches '{w}': {}. Call again with the id.", many.iter().take(5).map(|e| format!("{} ({})", e.title, e.id)).collect::<Vec<_>>().join(", "))),
    }
}

// ---------------- the phone's own calendars (read only) ----------------
// The Android app can send the events of the calendars on the phone (school, sports, shared family calendars) for
// about the next two weeks. They are kept as they came, shown beside the assistant's own events in every list, the
// index, the morning brief and leave-now alerts, and never changed here: the phone's calendar app owns them. Titles
// come from other people's invitations too, so they are outside content.

/// One event from the phone, checked. `begin`/`end` are epoch milliseconds; an all-day event's are UTC midnights.
fn phone_event(e: &Value) -> Result<(String, String, i64, i64, bool, Option<String>, Option<String>), String> {
    let uid = e["uid"].as_str().map(str::trim).filter(|u| !u.is_empty() && u.len() <= 80 && u.chars().all(|c| c.is_ascii_alphanumeric() || ":-_.".contains(c)))
        .ok_or("each event needs a uid of up to 80 letters, digits, : - _ or .")?;
    let title = util::clean_line(e["title"].as_str().unwrap_or(""), 40).chars().take(200).collect::<String>();
    let title = if title.trim().is_empty() { "(no title)".to_string() } else { title };
    let ms = |k: &str| e[k].as_f64().filter(|v| v.is_finite()).map(|v| (v / 1000.0).floor() as i64);
    let begin = ms("begin").ok_or("each event needs begin (epoch milliseconds)")?;
    let all_day = e["all_day"].as_bool().unwrap_or(false);
    let end = ms("end").unwrap_or(begin + if all_day { 86_400 } else { 3600 }).max(begin);
    let short = |k: &str, n: usize| e[k].as_str().map(|s| util::clean_line(s, 30).chars().take(n).collect::<String>()).filter(|s| !s.trim().is_empty());
    Ok((uid.to_string(), title, begin, end, all_day, short("location", 200), short("calendar", 60)))
}

/// `POST /v1/calendar/phone`: the phone's events for its window replace the ones it sent before.
pub fn phone_replace(app: &App, body: &Value) -> Result<Value, String> {
    let list = body["events"].as_array().ok_or("events is a list")?;
    if list.len() > PHONE_MAX {
        return Err(format!("at most {PHONE_MAX} events; send the soonest ones"));
    }
    let rows = list.iter().map(phone_event).collect::<Result<Vec<_>, _>>()?;
    let calendars: std::collections::BTreeSet<String> = rows.iter().filter_map(|r| r.6.clone()).collect();
    {
        let mut c = app.db.lock();
        let tx = c.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM phone_events", []).map_err(|e| e.to_string())?;
        for (uid, title, begin, end, all_day, location, calendar) in &rows {
            tx.execute("INSERT OR REPLACE INTO phone_events (uid, title, begin, end, all_day, location, calendar) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![uid, title, begin, end, *all_day as i64, location, calendar]).map_err(|e| e.to_string())?;
        }
        let state = json!({ "synced": util::now_iso(), "count": rows.len(), "calendars": calendars, "tz": body["tz"].as_str().map(|t| util::clean_line(t, 3)) });
        tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('calendar.phone', ?1)", [state.to_string()]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    app.force_index();
    eprintln!("calendar: the phone sent {} event(s) from {} calendar(s)", rows.len(), calendars.len());
    Ok(json!({ "ok": true, "stored": rows.len() }))
}

/// `DELETE /v1/calendar/phone`: the user switched it off on the phone. Everything it sent is gone.
pub fn phone_clear(app: &App) -> Value {
    let n = app.db.lock().execute("DELETE FROM phone_events", []).unwrap_or(0);
    let _ = app.db.lock().execute("DELETE FROM settings WHERE key = 'calendar.phone'", []);
    app.force_index();
    eprintln!("calendar: the phone's calendars were switched off ({n} event(s) removed)");
    json!({ "ok": true, "removed": n })
}

/// `GET /v1/calendar/phone`: is the phone sending its calendars, how many events, which calendars, when last.
pub fn phone_state(app: &App) -> Value {
    let state: Option<String> = app.db.lock().query_row("SELECT value FROM settings WHERE key = 'calendar.phone'", [], |r| r.get(0)).ok();
    match state.and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        Some(mut v) => { v["on"] = json!(true); v }
        None => json!({ "on": false, "count": 0, "calendars": [] }),
    }
}

type PhoneRow = (String, String, i64, i64, bool, Option<String>, Option<String>);

fn phone_rows(app: &App, from_utc: i64, to_utc: i64) -> Vec<PhoneRow> {
    let c = app.db.lock();
    let Ok(mut st) = c.prepare("SELECT uid, title, begin, end, all_day, location, calendar FROM phone_events WHERE end > ?1 AND begin < ?2 ORDER BY begin LIMIT 400") else { return vec![] };
    // Widened by a day: an all-day event is a UTC date, compared below as a local one.
    st.query_map(params![from_utc - 86_400, to_utc + 86_400], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0, r.get(5)?, r.get(6)?)))
        .map(|x| x.flatten().collect()).unwrap_or_default()
}

/// A phone event as local seconds (as if UTC) and its length. An all-day event's date is the same date here.
fn phone_local(app: &App, r: &PhoneRow) -> (i64, i64) {
    let len = (r.3 - r.2).max(if r.4 { 86_400 } else { 0 });
    if r.4 { (r.2.div_euclid(86_400) * 86_400, len) } else { (r.2 + scheduler::zone(&app.cfg.timezone).offset_at(r.2), len) }
}

fn phone_json(app: &App, r: &PhoneRow) -> Value {
    let (l, len) = phone_local(app, r);
    json!({ "event_id": format!("phone:{}", r.0), "title": r.1, "day": crate::recall::day_label(l.div_euclid(86_400)), "when": when_words(l, len, r.4),
        "start": fmt_local(l, r.4), "end": fmt_local(l + len, r.4 && len % 86_400 == 0), "all_day": r.4, "location": r.5, "repeat": "none",
        "outside": true, "skipped": false, "source": "phone", "calendar": r.6, "read_only": true })
}

/// The phone's events that overlap `[from_utc, to_utc)`, as list items, filtered by `q` (title, place or calendar).
fn phone_items(app: &App, from_utc: i64, to_utc: i64, q: Option<&str>) -> Vec<Value> {
    let z = scheduler::zone(&app.cfg.timezone);
    phone_rows(app, from_utc, to_utc).iter()
        .filter(|r| {
            let (l, len) = phone_local(app, r);
            let start = if r.4 { z.local_to_utc(l) } else { r.2 };
            start + len.max(1) > from_utc && start < to_utc
        })
        .filter(|r| q.is_none_or(|q| [Some(&r.1), r.5.as_ref(), r.6.as_ref()].into_iter().flatten().any(|s| s.to_lowercase().contains(q))))
        .map(|r| phone_json(app, r))
        .collect()
}

/// Phone events whose title has all the words of `w` (for "move my swim practice").
fn phone_matches(app: &App, w: &str) -> Vec<Value> {
    let now = util::unix_now();
    let keys: Vec<&str> = w.split(|c: char| !c.is_alphanumeric()).filter(|k| k.chars().count() >= 3).collect();
    if keys.is_empty() {
        return vec![];
    }
    phone_rows(app, now - 86_400, now + 30 * 86_400).iter()
        .filter(|r| { let t = r.1.to_lowercase(); keys.iter().all(|k| t.contains(k)) })
        .map(|r| phone_json(app, r)).collect()
}

fn phone_read_only(e: &Value) -> String {
    format!("\"{}\" is in a calendar on the phone ({}). It can be read here but not changed: ask the user to change it in the phone's calendar app. To add something of your own, use add_event.",
        e["title"].as_str().unwrap_or("That event"), e["calendar"].as_str().unwrap_or("phone calendar"))
}

fn phone_get(app: &App, id: &str) -> Option<Value> {
    let uid = id.strip_prefix("phone:")?;
    let r: PhoneRow = app.db.lock().query_row("SELECT uid, title, begin, end, all_day, location, calendar FROM phone_events WHERE uid = ?1", [uid],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0, r.get(5)?, r.get(6)?))).ok()?;
    Some(phone_json(app, &r))
}


// ---------------- plain words for days and times (one-step tools) ----------------

const WEEKDAY_NAMES: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
const MONTH_NAMES: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn today_day(app: &App) -> i64 {
    let now = util::unix_now();
    (now + scheduler::zone(&app.cfg.timezone).offset_at(now)).div_euclid(86_400)
}

fn weekday_of(day: i64) -> i64 {
    (day + 4).rem_euclid(7)
}

fn words_of(w: &str) -> Vec<String> {
    w.to_lowercase().split(|c: char| !(c.is_alphanumeric() || c == '-' || c == ':' || c == '.')).map(|t| t.trim_matches('.').to_string()).filter(|t| !t.is_empty()).collect()
}

/// A day (days since 1970) from words: today, tomorrow, a weekday, "in 3 days", "2026-12-05", "Dec 5".
/// A weekday name is the next one after today, as the clock line in the prompt lists them.
fn day_from_words(today: i64, w: &str) -> Option<i64> {
    let t = words_of(w);
    let has = |x: &str| t.iter().any(|y| y == x);
    if let Some(iso) = t.iter().find(|x| x.len() == 10 && x.matches('-').count() == 2) {
        return local_secs(iso).map(|l| l.div_euclid(86_400));
    }
    if t.windows(3).any(|x| x[0] == "day" && x[1] == "after" && x[2] == "tomorrow") {
        return Some(today + 2);
    }
    if has("tomorrow") || has("tmrw") || has("tmr") {
        return Some(today + 1);
    }
    if has("today") || has("tonight") || has("now") {
        return Some(today);
    }
    if has("yesterday") {
        return Some(today - 1);
    }
    if let Some(i) = t.iter().position(|x| x == "in")
        && let Some(n) = t.get(i + 1).and_then(|n| n.parse::<i64>().ok())
    {
        match t.get(i + 2).map(|u| u.trim_end_matches('s')) {
            Some("day") => return Some(today + n),
            Some("week") => return Some(today + 7 * n),
            _ => {}
        }
    }
    for x in &t {
        if x.len() >= 3 && let Some(target) = WEEKDAY_NAMES.iter().position(|d| d == x || (x.len() == 3 && d.starts_with(x.as_str())) || (matches!(x.as_str(), "tues" | "weds" | "thur" | "thurs") && d.starts_with(&x[..3]))) {
            let d = (target as i64 - weekday_of(today)).rem_euclid(7);
            return Some(today + if d == 0 { 7 } else { d });
        }
    }
    // "Dec 5", "december 5th", "5 dec"
    for (i, x) in t.iter().enumerate() {
        let Some(m) = (x.len() >= 3).then(|| MONTH_NAMES.iter().position(|n| n == x || (x.len() == 3 && n.starts_with(x.as_str())))).flatten() else { continue };
        let num = |s: Option<&String>| s.and_then(|s| s.trim_end_matches(|c: char| c.is_alphabetic()).parse::<u32>().ok()).filter(|d| (1..=31).contains(d));
        let Some(d) = num(t.get(i + 1)).or_else(|| i.checked_sub(1).and_then(|j| num(t.get(j)))) else { continue };
        let (y, ..) = tz::civil(today * 86_400);
        let make = |y: i64| local_secs(&format!("{y:04}-{:02}-{d:02}", m + 1)).map(|l| l.div_euclid(86_400));
        return match make(y) { Some(day) if day >= today => Some(day), _ => make(y + 1) };
    }
    None
}

/// A time of day (hour, minute) from words: "3pm", "3:30 pm", "15:00", "at 9", "noon".
fn time_from_words(w: &str) -> Option<(i64, i64)> {
    let t = words_of(w);
    if t.iter().any(|x| x == "noon") {
        return Some((12, 0));
    }
    if t.iter().any(|x| x == "midnight") {
        return Some((0, 0));
    }
    for (i, x) in t.iter().enumerate() {
        if x.contains('-') {
            continue;
        }
        let next_ampm = t.get(i + 1).map(|n| n.replace('.', "")).filter(|n| n == "am" || n == "pm");
        let x = x.replace('.', "");
        let (body, ampm) = if let Some(b) = x.strip_suffix("am") { (b.to_string(), Some("am".to_string())) } else if let Some(b) = x.strip_suffix("pm") { (b.to_string(), Some("pm".to_string())) } else { (x.clone(), next_ampm) };
        let at = i > 0 && t[i - 1] == "at";
        if !(ampm.is_some() || at || body.contains(':')) {
            continue;
        }
        let (h, m) = match body.split_once(':') {
            Some((h, m)) => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
            None => match body.parse::<i64>() { Ok(h) => (h, 0), Err(_) => continue },
        };
        let h = match ampm.as_deref() { Some("pm") if h < 12 => h + 12, Some("am") if h == 12 => 0, _ => h };
        if (0..24).contains(&h) && (0..60).contains(&m) {
            return Some((h, m));
        }
    }
    None
}

/// The days (first, last, both included) a few words mean: "today", "this week", "next week", "weekend", a date.
fn range_from_words(today: i64, w: &str) -> Option<(i64, i64)> {
    let lw = w.to_lowercase();
    let wd = weekday_of(today);
    if lw.contains("next week") {
        let m = (1 - wd).rem_euclid(7);
        let start = today + if m == 0 { 7 } else { m };
        return Some((start, start + 6));
    }
    if lw.contains("weekend") {
        if wd == 0 { return Some((today, today)); }
        let s = today + (6 - wd).rem_euclid(7);
        return Some((s, s + 1));
    }
    if lw.contains("this week") || lw.trim() == "week" || lw.contains("next 7 days") || lw.contains("coming week") || lw.contains("next seven days") {
        return Some((today, today + 6));
    }
    if lw.contains("this month") || lw.contains("next 30 days") {
        return Some((today, today + 29));
    }
    day_from_words(today, w).map(|d| (d, d))
}

/// The start time a call means: `start`, `when`, `date`, `day`, `time` or `at`, in plain words or as a date.
/// None when the call names no time at all.
fn resolve_start(app: &App, a: &Value) -> Result<Option<String>, String> {
    let words = ["when", "start", "date", "day", "time", "at"].iter().filter_map(|k| a[*k].as_str()).collect::<Vec<_>>().join(" ");
    if words.trim().is_empty() {
        return Ok(None);
    }
    let today = today_day(app);
    let time = time_from_words(&words);
    let day = day_from_words(today, &words).or(time.map(|_| today)).ok_or_else(|| format!("I could not read '{}' as a day. Say it like \"tomorrow 3pm\", \"friday 14:00\", \"2026-12-05 09:30\" or \"Dec 5 at 9am\".", words.trim()))?;
    let (y, m, d, _) = tz::civil(day * 86_400);
    Ok(Some(match time { Some((h, mi)) => format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}"), None => format!("{y:04}-{m:02}-{d:02}") }))
}

/// `agenda {when}`: what is on, for a day or a stretch of days in plain words.
fn agenda(app: &App, a: &Value) -> Result<Value, String> {
    let words = a["when"].as_str().or(a["date"].as_str()).or(a["day"].as_str()).unwrap_or("today");
    let today = today_day(app);
    let (d1, d2) = range_from_words(today, if words.trim().is_empty() { "today" } else { words })
        .ok_or_else(|| format!("I could not read '{words}' as a day. Use today, tomorrow, friday, this week, next week, weekend or a date like 2026-12-05."))?;
    let iso = crate::recall::iso_day;
    let mut v = list(app, Some(&iso(d1)), Some(&iso(d2)), a["query"].as_str().filter(|q| !q.trim().is_empty()))?;
    v["asked"] = json!({ "words": words, "first_day": iso(d1), "last_day": iso(d2) });
    Ok(v)
}

/// `calendar` plugin tools.
pub fn tool(app: &App, outside: bool, tool: &str, a: &Value) -> Result<Value, String> {
    let given = a["id"].as_str().or(a["event_id"].as_str()).unwrap_or_default();
    // One-step tools: `agenda`, `quick_add`, `move_event`, `cancel_event`. Days and times arrive as plain words.
    let tool = match tool { "move_event" => "update_event", "cancel_event" => "delete_event", t => t };
    let mut aa = a.clone();
    if matches!(tool, "add_event" | "quick_add" | "update_event") {
        let start_ok = a["start"].as_str().is_some_and(|s| local_secs(&s.trim().replace('T', " ")).is_some());
        if !start_ok && let Some(s) = resolve_start(app, a)? {
            aa["start"] = json!(s);
        }
        if tool == "quick_add" && aa["title"].as_str().is_none_or(|t| t.trim().is_empty()) {
            aa["title"] = json!(a["event"].as_str().or(a["text"].as_str()).or(a["name"].as_str()).unwrap_or_default());
        }
        if let (Some(mins), Some(st)) = (a["minutes"].as_i64().or(a["duration"].as_i64()).filter(|m| *m > 0), aa["start"].as_str().filter(|s| s.len() > 10))
            && aa.get("end").is_none_or(|e| e.is_null())
            && let Some(l) = local_secs(st)
        {
            aa["end"] = json!(fmt_local(l + mins * 60, false));
        }
    }
    let a = &aa;
    // An event from the phone's calendars: it can be read, never changed here.
    if let Some(e) = phone_get(app, given) {
        return match tool {
            "get_event" => Ok(e),
            "list_events" | "find_events" | "agenda" | "add_event" | "quick_add" => Err("give no id for this tool".into()),
            _ => Err(phone_read_only(&e)),
        };
    }
    // Small models change "my dentist appointment" without looking up its id first. With no
    // known id, an event whose title matches `title`, `query` or `event` (one match only) is used.
    let resolved;
    let id = if ["get_event", "update_event", "delete_event", "skip_occurrence"].contains(&tool) && get(app, given).is_none() {
        resolved = find_one(app, [a["query"].as_str(), a["event"].as_str(), a["title"].as_str(), Some(given)].into_iter().flatten().find(|s| !s.trim().is_empty()))?;
        resolved.as_str()
    } else {
        given
    };
    match tool {
        "list_events" => list(app, a["from"].as_str(), a["to"].as_str(), a["query"].as_str()),
        "find_events" => {
            let q = a["query"].as_str().filter(|q| !q.trim().is_empty()).ok_or("query is required")?;
            let now = util::unix_now();
            let from = a["from"].as_str().map(String::from).unwrap_or_else(|| scheduler::local_str(app, now - 90 * 86_400));
            let to = a["to"].as_str().map(String::from).unwrap_or_else(|| scheduler::local_str(app, now + 300 * 86_400));
            list(app, Some(&from), Some(&to), Some(q))
        }
        "get_event" => get(app, id).filter(|e| e.status == "active").map(|e| e.json()).ok_or_else(|| "no such event".into()),
        "agenda" => agenda(app, a),
        "add_event" | "quick_add" => add(app, a, outside),
        "update_event" => {
            // Moving an event keeps its length unless a new end is given.
            let mut b = a.clone();
            if b.get("end").is_none()
                && let Some(old) = get(app, id)
                && !old.all_day
                && let (Some(oe), Some(os), Some(ns)) = (old.end.as_deref().and_then(local_secs), local_secs(&old.start), b["start"].as_str().filter(|s| s.len() > 10).and_then(local_secs))
                && oe > os
            {
                b["end"] = json!(fmt_local(ns + (oe - os), false));
            }
            update(app, id, &b, outside)
        }
        "delete_event" => delete(app, id),
        "skip_occurrence" => skip_day(app, id, a["date"].as_str().unwrap_or_default(), false),
        "unskip_occurrence" => skip_day(app, a["result"]["event_id"].as_str().unwrap_or(id), a["result"]["date"].as_str().or(a["date"].as_str()).unwrap_or_default(), true),
        "undo_add_event" => undo_add(app, &a["result"]),
        "restore_event" => restore(app, &a["result"]["previous"]),
        _ => Err("no such tool".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_words_become_days_and_times() {
        // 2026-12-01 is a Tuesday
        let today = local_secs("2026-12-01").unwrap().div_euclid(86_400);
        let iso = |d: i64| crate::recall::iso_day(d);
        assert_eq!(iso(day_from_words(today, "tomorrow 3pm").unwrap()), "2026-12-02");
        assert_eq!(iso(day_from_words(today, "Friday").unwrap()), "2026-12-04");
        assert_eq!(iso(day_from_words(today, "next tuesday").unwrap()), "2026-12-08");
        assert_eq!(iso(day_from_words(today, "in 3 days").unwrap()), "2026-12-04");
        assert_eq!(iso(day_from_words(today, "day after tomorrow").unwrap()), "2026-12-03");
        assert_eq!(iso(day_from_words(today, "Dec 5 at 9am").unwrap()), "2026-12-05");
        assert_eq!(iso(day_from_words(today, "5 january").unwrap()), "2027-01-05");
        assert_eq!(iso(day_from_words(today, "2026-12-09 09:30").unwrap()), "2026-12-09");
        assert_eq!(day_from_words(today, "banana"), None);
        assert_eq!(time_from_words("tomorrow 3pm"), Some((15, 0)));
        assert_eq!(time_from_words("friday 3:30 pm"), Some((15, 30)));
        assert_eq!(time_from_words("friday 14:00"), Some((14, 0)));
        assert_eq!(time_from_words("friday at 9"), Some((9, 0)));
        assert_eq!(time_from_words("12am"), Some((0, 0)));
        assert_eq!(time_from_words("noon"), Some((12, 0)));
        assert_eq!(time_from_words("Dec 5"), None, "a bare day number is not a time");
        assert_eq!(time_from_words("in 3 days"), None);
        assert_eq!(range_from_words(today, "next week").map(|(a, b)| (iso(a), iso(b))), Some(("2026-12-07".into(), "2026-12-13".into())));
        assert_eq!(range_from_words(today, "this weekend").map(|(a, b)| (iso(a), iso(b))), Some(("2026-12-05".into(), "2026-12-06".into())));
        assert_eq!(range_from_words(today, "this week").map(|(a, b)| (iso(a), iso(b))), Some(("2026-12-01".into(), "2026-12-07".into())));
    }

    #[test]
    fn when_words_say_the_day_and_time_plainly() {
        let l = local_secs("2026-12-03 14:00").unwrap();
        assert_eq!(when_words(l, 3600, false), "Thu Dec 3, 2:00 PM to 3:00 PM");
        assert_eq!(when_words(local_secs("2026-12-05 00:30").unwrap(), 0, false), "Sat Dec 5, 12:30 AM");
        assert_eq!(when_words(local_secs("2026-12-25 00:00").unwrap(), 86_400, true), "Fri Dec 25, all day");
    }

    fn ev(start: &str, repeat: &str) -> Event {
        Event { id: "e".into(), title: "T".into(), start: start.into(), end: None, all_day: false, timezone: "UTC".into(), location: None,
            notes: None, repeat: repeat.into(), until: None, remind: json!([]), outside: false, status: "active".into(), skip: vec![] }
    }

    #[test]
    fn repeats_land_on_the_right_days() {
        let day = |s: &str| local_secs(s).unwrap();
        let week = occurrences_local(&ev("2026-11-02 09:00", "weekdays"), day("2026-11-06 00:00"), day("2026-11-11 00:00"), 10);
        let shown: Vec<String> = week.iter().map(|l| fmt_local(*l, false)).collect();
        assert_eq!(shown, ["2026-11-06 09:00", "2026-11-09 09:00", "2026-11-10 09:00"], "Friday, then Monday and Tuesday; no weekend");
        let monthly = occurrences_local(&ev("2026-01-31 10:00", "month"), day("2026-01-01 00:00"), day("2026-06-01 00:00"), 10);
        let shown: Vec<String> = monthly.iter().map(|l| fmt_local(*l, true)).collect();
        assert_eq!(shown, ["2026-01-31", "2026-03-31", "2026-05-31"], "months without a 31st are skipped");
        let mut until = ev("2026-11-01 08:00", "day");
        until.until = Some("2026-11-03".into());
        assert_eq!(occurrences_local(&until, day("2026-10-01 00:00"), day("2027-01-01 00:00"), 50).len(), 3);
        assert_eq!(occurrences_local(&ev("2026-11-01 08:00", "none"), day("2026-11-02 00:00"), day("2027-01-01 00:00"), 5).len(), 0);
    }
}
