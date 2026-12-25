//! A speaker at home for mornings (docs/architecture/speakers.md). When a morning alarm rings, the wake music the
//! owner chose plays on a Google Cast speaker, soft at first and louder over 30 seconds, like the phone. When the alarm
//! is stopped, the music stops and the morning brief is read out on the same speaker in Google's voice.
//!
//! All speaker work of one account runs on one worker thread, one job at a time: a Stop never overtakes the music it
//! stops, and the brief never starts under the music. Settings: `GET,PATCH /v1/speakers`; `GET /v1/speakers/find`
//! looks for speakers on the home network; `POST /v1/speakers/test` tries the music, the voice, or stops.

use crate::cast;
use crate::{App, util};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

const SETTINGS: &str = "speakers.settings";
const LAST: &str = "speakers.last";
/// The wake music playing now: which rings it is for, and the speaker's session, so a Stop after a restart still works.
const PLAYING: &str = "speakers.playing";
const READ_DAY: &str = "speakers.read_day";
const BRIEF_WAIT: &str = "speakers.brief_wait";
/// The brief is read only if it is ready this soon after the alarm was stopped; later, nobody may be listening.
const BRIEF_WAIT_SECS: i64 = 15 * 60;
/// Wake music gets louder in this many steps, one every few seconds, from a third of the chosen volume.
const RAMP_STEPS: u32 = 10;
const RAMP_STEP: Duration = Duration::from_secs(3);
/// Google's speech service takes at most 200 characters a request; the whole text is kept short too.
const SPEECH_PART: usize = 180;
const SPEECH_MAX: usize = 1500;
/// How long a shared sound may be fetched: the wake music as long as an alarm rings, the brief for ten minutes.
const MUSIC_SHARE_SECS: u64 = crate::scheduler::RING_SECS as u64 + 300;
const SPEECH_SHARE_SECS: u64 = 600;
/// A test sound stops by itself after this long.
const TEST_SECS: u64 = 120;
const TEST_LINE: &str = "Good morning. This is how your morning brief will sound on this speaker.";
const IDLE: Duration = Duration::from_secs(60);

// ---------------- settings ----------------

fn get(app: &App, key: &str) -> Option<String> {
    app.db.lock().query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).ok()
}

fn put(app: &App, key: &str, v: &str) {
    let _ = app.db.lock().execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", params![key, v]);
}

fn forget(app: &App, key: &str) {
    let _ = app.db.lock().execute("DELETE FROM settings WHERE key = ?1", [key]);
}

/// `{enabled, speaker: {host, port, name, model, id} | null, music: {sound} | {url} | null, volume, read_brief}`, plus
/// what the last try did (`last`). Off by default; the brief is read and the volume is 40% unless changed.
pub fn settings(app: &App) -> Value {
    let s: Value = get(app, SETTINGS).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
    let obj = |v: &Value| if v.is_object() { v.clone() } else { Value::Null };
    json!({
        "enabled": s["enabled"].as_bool().unwrap_or(false),
        "speaker": obj(&s["speaker"]),
        "music": obj(&s["music"]),
        "volume": s["volume"].as_u64().unwrap_or(40),
        "read_brief": s["read_brief"].as_bool().unwrap_or(true),
        "voice": "google",
        "morning": "03:00-12:00",
        "last": get(app, LAST).and_then(|t| serde_json::from_str::<Value>(&t).ok()),
    })
}

pub fn patch_settings(app: &App, b: &Value) -> Result<Value, String> {
    let mut s = settings(app);
    for k in ["enabled", "read_brief"] {
        if let Some(v) = b.get(k) {
            s[k] = json!(v.as_bool().ok_or_else(|| format!("{k} is true or false"))?);
        }
    }
    if let Some(v) = b.get("volume") {
        s["volume"] = json!(v.as_u64().filter(|v| (5..=100).contains(v)).ok_or("volume is 5 to 100 (percent)")?);
    }
    if let Some(v) = b.get("speaker") {
        s["speaker"] = if v.is_null() { Value::Null } else { speaker_arg(v)? };
    }
    if let Some(v) = b.get("music") {
        s["music"] = if v.is_null() { Value::Null } else { music_arg(app, v)? };
    }
    if s["enabled"] == true && s["speaker"].is_null() {
        return Err("choose a speaker first (GET /v1/speakers/find lists them)".into());
    }
    let keep = json!({ "enabled": s["enabled"], "speaker": s["speaker"], "music": s["music"], "volume": s["volume"], "read_brief": s["read_brief"] });
    put(app, SETTINGS, &keep.to_string());
    crate::audit::event(app, "speaker.settings", json!({ "enabled": keep["enabled"], "speaker": !keep["speaker"].is_null(), "music": music_kind(&keep["music"]), "read_brief": keep["read_brief"], "volume": keep["volume"] }));
    Ok(settings(app))
}

fn music_kind(m: &Value) -> &'static str {
    if m["sound"].is_string() { "sound" } else if m["url"].is_string() { "link" } else { "none" }
}

fn speaker_arg(v: &Value) -> Result<Value, String> {
    let host: IpAddr = v["host"].as_str().and_then(|h| h.trim().parse().ok()).ok_or("speaker.host is the speaker's address on the home network, like 192.168.1.30")?;
    if !cast::local_address(host) {
        return Err(format!("{host} is not on the home network: the speaker must be at home"));
    }
    let port = match &v["port"] {
        Value::Null => cast::DEFAULT_PORT,
        p => p.as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0).ok_or("speaker.port is 1 to 65535")?,
    };
    let text = |k: &str, max: usize| v[k].as_str().map(|t| t.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()).unwrap_or_default();
    let name = text("name", 60);
    Ok(json!({ "host": host.to_string(), "port": port, "name": if name.is_empty() { host.to_string() } else { name }, "model": text("model", 60), "id": text("id", 64) }))
}

fn music_arg(app: &App, v: &Value) -> Result<Value, String> {
    match (v["sound"].as_str(), v["url"].as_str()) {
        (Some(n), None) => {
            if crate::sounds::BUILTIN.contains(&n) {
                return Err(format!("'{n}' is built into the phone, so the speaker cannot play it. Upload a song in Sounds, or give a link."));
            }
            crate::sounds::file(app, n).ok_or_else(|| format!("no sound called '{n}'; upload it first (PUT /v1/sounds/{{name}})"))?;
            Ok(json!({ "sound": n }))
        }
        (None, Some(u)) => {
            let u = u.trim();
            check_link(u)?;
            Ok(json!({ "url": u }))
        }
        _ => Err("music is {\"sound\": \"<one of your sounds>\"} or {\"url\": \"https://...\"}".into()),
    }
}

/// A link the speaker can fetch by itself: http or https, one line, a host.
fn check_link(u: &str) -> Result<(), String> {
    let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://"));
    if rest.is_none_or(|r| r.is_empty() || r.starts_with('/')) || u.len() > 2000 || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the link is the http or https address of a sound or a radio stream, like https://example.com/song.mp3".into());
    }
    Ok(())
}

/// The sound type from the end of a link; plain mp3 when it says nothing (most radio streams are).
fn link_type(u: &str) -> &'static str {
    let path = u.split(['?', '#']).next().unwrap_or(u).to_ascii_lowercase();
    match path.rsplit_once('.').map(|(_, e)| e).unwrap_or("") {
        "m4a" | "mp4" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "webm" => "audio/webm",
        "m3u8" => "application/x-mpegURL",
        _ => "audio/mpeg",
    }
}

/// The chosen speaker.
struct Speaker {
    host: IpAddr,
    port: u16,
    name: String,
}

fn speaker_of(s: &Value) -> Option<Speaker> {
    let sp = &s["speaker"];
    Some(Speaker { host: sp["host"].as_str()?.parse().ok()?, port: sp["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(cast::DEFAULT_PORT), name: sp["name"].as_str().unwrap_or("the speaker").to_string() })
}

fn volume(s: &Value) -> f64 {
    s["volume"].as_u64().unwrap_or(40).clamp(5, 100) as f64 / 100.0
}

/// What happened last, for the settings page: `{at, what, ok, error?}`.
fn last(app: &App, what: &str, r: &Result<Value, String>) {
    let mut v = json!({ "at": util::now_iso(), "what": what, "ok": r.is_ok() });
    if let Err(e) = r {
        v["error"] = json!(util::clean_line(e, 40));
    }
    put(app, LAST, &v.to_string());
}

/// Where the speaker can fetch a sound this server shares: this computer's address toward it.
fn media_base(app: &App, speaker: IpAddr) -> Result<String, String> {
    let bind: Option<IpAddr> = app.cfg.bind.parse().ok();
    let here_only = bind.is_some_and(|ip| ip.is_loopback()) || app.cfg.bind.eq_ignore_ascii_case("localhost");
    if here_only && !speaker.is_loopback() {
        return Err(format!("This server listens only on this computer (AGENT_BIND={}), so the speaker cannot fetch the sound. Set AGENT_BIND to the server's home address or 0.0.0.0.", app.cfg.bind));
    }
    let ip = match bind {
        Some(ip) if !ip.is_unspecified() => ip,
        _ => cast::own_address_toward(speaker).ok_or("Could not tell which address the speaker can reach this server on.")?,
    };
    let host = match ip {
        IpAddr::V4(_) => format!("{ip}:{}", app.cfg.port),
        IpAddr::V6(_) => format!("[{ip}]:{}", app.cfg.port),
    };
    // With accounts on, the front door checks the Host of every request, the speaker's too.
    if app.hub_account.load(Ordering::Relaxed) && !app.cfg.host_ok(&host) {
        return Err(format!("The speaker would fetch from {host}, which this server does not answer to. Add {ip} to AGENT_ALLOWED_HOSTS."));
    }
    Ok(format!("http://{host}"))
}

/// The wake music as something the speaker can fetch. None = none is chosen.
fn wake_media(app: &App, s: &Value, sp: &Speaker, title: &str) -> Result<Option<cast::Media>, String> {
    let m = &s["music"];
    if let Some(u) = m["url"].as_str() {
        return Ok(Some(cast::Media { url: u.to_string(), mime: link_type(u).to_string(), title: title.to_string(), repeat: true }));
    }
    let Some(name) = m["sound"].as_str() else { return Ok(None) };
    let (path, mime) = crate::sounds::file(app, name).ok_or_else(|| format!("The wake music '{name}' is gone from Sounds."))?;
    let base = media_base(app, sp.host)?;
    let key = cast::share_file(path, mime, MUSIC_SHARE_SECS);
    Ok(Some(cast::Media { url: format!("{base}{}", cast::media_path(&key)), mime: mime.to_string(), title: title.to_string(), repeat: true }))
}

// ---------------- the morning brief, spoken ----------------

/// The brief as one spoken text: list marks and markdown out, every line its own sentence.
fn speech_text(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let l: String = line.trim().trim_start_matches(['-', '*', '#', '>', '\u{2022}']).chars().map(|c| if "*_`#|<>[]{}".contains(c) || c.is_control() { ' ' } else { c }).collect();
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&l);
        if !l.ends_with(['.', '!', '?', ':', ';', ',']) {
            out.push('.');
        }
        if out.chars().count() >= SPEECH_MAX {
            break;
        }
    }
    out.chars().take(SPEECH_MAX).collect()
}

/// Cut the text into parts of at most `max` characters, at the end of a sentence when one comes, else between words.
fn speech_parts(text: &str, max: usize) -> Vec<String> {
    let (mut out, mut cur) = (Vec::new(), String::new());
    for word in text.split_whitespace() {
        let w: String = word.chars().take(max).collect();
        if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > max {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&w);
        if w.ends_with(['.', '!', '?']) && cur.chars().count() >= max / 2 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The parts spoken by Google's speech service (the voice of Google Translate), as one mp3.
fn google_speech(base: &str, parts: &[String]) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).http_status_as_error(false).build().into();
    let mut out = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let url = format!("{}/translate_tts?ie=UTF-8&client=tw-ob&tl=en&total={}&idx={i}&textlen={}&q={}", base.trim_end_matches('/'), parts.len(), p.chars().count(), crate::oauth::enc(p));
        let mut r = agent.get(&url).call().map_err(|e| format!("Google's speech service could not be reached ({e})."))?;
        if r.status().as_u16() != 200 {
            return Err(format!("Google's speech service answered {}.", r.status().as_u16()));
        }
        let audio = r.body_mut().with_config().limit(2 * 1024 * 1024).read_to_vec().map_err(|e| format!("Google's speech service broke off ({e})."))?;
        if crate::sounds::sniff(&audio).map(|s| s.0) != Some("mp3") {
            return Err("Google's speech service did not send a sound.".into());
        }
        out.extend(audio);
    }
    Ok(out)
}

/// Read `text` out on the speaker. The words go to Google to be spoken; the sound comes back here and the speaker
/// fetches it from this server.
fn speak(app: &App, text: &str, title: &str) -> Result<Value, String> {
    let s = settings(app);
    let sp = speaker_of(&s).ok_or("No speaker is chosen.")?;
    let words = speech_text(text);
    if words.is_empty() {
        return Err("There is nothing to say.".into());
    }
    let base = media_base(app, sp.host)?;
    let parts = speech_parts(&words, SPEECH_PART);
    let audio = google_speech(&app.cfg.speaker_tts_base, &parts)?;
    let key = cast::share_bytes(audio, "audio/mpeg", SPEECH_SHARE_SECS);
    let mut c = cast::connect(sp.host, sp.port)?;
    c.set_volume(volume(&s))?;
    cast::play(&mut c, &cast::Media { url: format!("{base}{}", cast::media_path(&key)), mime: "audio/mpeg".into(), title: title.into(), repeat: false })?;
    c.close();
    Ok(json!({ "speaker": sp.name, "parts": parts.len(), "chars": words.chars().count() }))
}

// ---------------- the worker ----------------

enum Job {
    Music { ring: String, title: String },
    Stop { ring: String },
    Speak { text: String },
    Test { what: String, reply: mpsc::Sender<Result<Value, String>> },
}

/// Wake music playing now. `link` stays open while the volume goes up, then closes; the music plays on.
struct Music {
    rings: Vec<String>,
    session: String,
    host: IpAddr,
    port: u16,
    link: Option<cast::Conn>,
    step: u32,
    from: f64,
    to: f64,
    next: Instant,
    ends: Instant,
}

struct Worker {
    id: u64,
    tx: mpsc::Sender<Job>,
}

fn workers() -> &'static Mutex<HashMap<PathBuf, Worker>> {
    static W: OnceLock<Mutex<HashMap<PathBuf, Worker>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

/// Hand a job to this account's worker, starting it when needed.
fn send(app: &Arc<App>, job: Job) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut w = workers().lock().unwrap_or_else(|e| e.into_inner());
    let key = app.cfg.data_dir.clone();
    let job = match w.get(&key) {
        Some(x) => match x.tx.send(job) {
            Ok(()) => return,
            Err(mpsc::SendError(j)) => j,
        },
        None => job,
    };
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(job);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let a = app.clone();
    match std::thread::Builder::new().name("speaker".into()).spawn(move || run(a, rx, id)) {
        Ok(_) => {
            w.insert(key, Worker { id, tx });
        }
        Err(e) => eprintln!("warn: the speaker worker did not start: {e}"),
    }
}

fn run(app: Arc<App>, rx: mpsc::Receiver<Job>, id: u64) {
    let mut music: Option<Music> = None;
    loop {
        if app.shutdown.load(Ordering::Relaxed) {
            break;
        }
        let wait = match &music {
            Some(m) if m.link.is_some() => Duration::from_millis(500),
            Some(m) => m.ends.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(50), IDLE),
            None => IDLE,
        };
        match rx.recv_timeout(wait) {
            Ok(job) => handle(&app, &mut music, job),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        tick(&app, &mut music);
    }
    let mut w = workers().lock().unwrap_or_else(|e| e.into_inner());
    if w.get(&app.cfg.data_dir).is_some_and(|x| x.id == id) {
        w.remove(&app.cfg.data_dir);
    }
}

fn handle(app: &Arc<App>, music: &mut Option<Music>, job: Job) {
    match job {
        Job::Music { ring, title } => start_music(app, music, ring, &title),
        Job::Stop { ring } => stop_for(app, music, &ring),
        Job::Speak { text } => {
            if let Some(m) = music.take() {
                end_music(app, m, "the brief starts");
            }
            let t = Instant::now();
            let r = speak(app, &text, "Morning brief");
            last(app, "brief", &r);
            let mut ev = json!({ "ok": r.is_ok(), "ms": t.elapsed().as_millis() as u64 });
            match &r {
                Ok(v) => {
                    ev["parts"] = v["parts"].clone();
                    ev["chars"] = v["chars"].clone();
                }
                Err(e) => ev["error"] = json!(util::clean_line(e, 30)),
            }
            crate::audit::event(app, "speaker.brief", ev);
        }
        Job::Test { what, reply } => {
            let r = test(app, music, &what);
            last(app, &format!("test {what}"), &r);
            crate::audit::event(app, "speaker.test", json!({ "what": what, "ok": r.is_ok(), "error": r.as_ref().err().map(|e| util::clean_line(e, 30)) }));
            let _ = reply.send(r);
        }
    }
}

/// Answer the speaker's heartbeats and turn the volume up a step at a time. A safety stop when an alarm's ring time is
/// long over.
fn tick(app: &App, music: &mut Option<Music>) {
    if music.as_ref().is_some_and(|m| Instant::now() >= m.ends) {
        if let Some(m) = music.take() {
            end_music(app, m, "it played as long as an alarm rings");
        }
        return;
    }
    let Some(m) = music.as_mut() else { return };
    let Some(link) = m.link.as_mut() else { return };
    let mut ok = link.pump(50).is_ok();
    if ok && m.step < RAMP_STEPS && Instant::now() >= m.next {
        m.step += 1;
        ok = link.set_volume(m.from + (m.to - m.from) * f64::from(m.step) / f64::from(RAMP_STEPS)).is_ok();
        m.next = Instant::now() + RAMP_STEP;
    }
    if (!ok || m.step >= RAMP_STEPS)
        && let Some(l) = m.link.take()
    {
        l.close();
    }
}

fn ringing(app: &App, ring: &str) -> bool {
    app.db.lock().query_row("SELECT status FROM alarm_rings WHERE id = ?1", [ring], |r| r.get::<_, String>(0)).is_ok_and(|s| s == "ringing")
}

fn save_playing(app: &App, m: &Music) {
    put(app, PLAYING, &json!({ "rings": m.rings, "session": m.session, "host": m.host.to_string(), "port": m.port }).to_string());
}

fn start_music(app: &Arc<App>, music: &mut Option<Music>, ring: String, title: &str) {
    if !ringing(app, &ring) {
        crate::audit::event(app, "speaker.music", json!({ "ring": ring, "skipped": "the alarm was stopped first" }));
        return;
    }
    // Two alarms at once: the music already playing is for both. A test sound gives way to the alarm.
    if let Some(m) = music.as_mut()
        && !m.rings.is_empty()
    {
        if !m.rings.contains(&ring) {
            m.rings.push(ring);
            save_playing(app, m);
        }
        return;
    }
    if let Some(m) = music.take() {
        end_music(app, m, "an alarm rang during a test");
    }
    let s = settings(app);
    let Some(sp) = speaker_of(&s) else { return };
    let t = Instant::now();
    let started = (|| -> Result<Music, String> {
        let media = wake_media(app, &s, &sp, title)?.ok_or("No wake music is chosen.")?;
        let to = volume(&s);
        let from = (to / 3.0).max(0.05);
        let mut c = cast::connect(sp.host, sp.port)?;
        c.set_volume(from)?;
        let session = cast::play(&mut c, &media)?;
        let now = Instant::now();
        Ok(Music { rings: vec![ring.clone()], session, host: sp.host, port: sp.port, link: Some(c), step: 0, from, to, next: now + RAMP_STEP, ends: now + Duration::from_secs(crate::scheduler::RING_SECS as u64 + 60) })
    })();
    let ms = t.elapsed().as_millis() as u64;
    match started {
        Ok(m) => {
            save_playing(app, &m);
            last(app, "music", &Ok(json!({ "speaker": sp.name })));
            crate::audit::event(app, "speaker.music", json!({ "ring": ring, "ok": true, "music": music_kind(&s["music"]), "ms": ms }));
            *music = Some(m);
        }
        Err(e) => {
            last(app, "music", &Err(e.clone()));
            crate::audit::event(app, "speaker.music", json!({ "ring": ring, "ok": false, "error": util::clean_line(&e, 30), "ms": ms }));
        }
    }
    // A Stop that came while the speaker was starting found no music yet (`ring_ended`): look once more.
    if music.as_ref().is_some_and(|m| !m.rings.iter().any(|r| ringing(app, r)))
        && let Some(m) = music.take()
    {
        end_music(app, m, "the alarm was stopped while the music started");
    }
}

/// Stop the music's session on the speaker, over the open link when there is one.
fn stop_session(link: Option<cast::Conn>, host: IpAddr, port: u16, session: &str) -> Result<bool, String> {
    let mut c = match link {
        Some(c) => c,
        None => cast::connect(host, port)?,
    };
    let r = cast::stop(&mut c, session);
    c.close();
    r
}

fn end_music(app: &App, m: Music, why: &str) {
    let r = stop_session(m.link, m.host, m.port, &m.session);
    forget(app, PLAYING);
    crate::audit::event(app, "speaker.stop", json!({ "why": why, "stopped": r.as_ref().ok(), "error": r.as_ref().err().map(|e| util::clean_line(e, 30)) }));
}

/// A ring ended: the music stops once every ring it plays for has ended. After a restart, from what was saved.
fn stop_for(app: &App, music: &mut Option<Music>, ring: &str) {
    if let Some(m) = music.as_mut() {
        if !m.rings.iter().any(|r| r == ring) {
            return;
        }
        m.rings.retain(|r| r != ring);
        if !m.rings.is_empty() {
            save_playing(app, m);
        } else if let Some(m) = music.take() {
            end_music(app, m, "the alarm was stopped");
        }
        return;
    }
    let Some(p) = get(app, PLAYING).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
    let rings: Vec<String> = p["rings"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(String::from)).collect();
    if !rings.iter().any(|r| r == ring) {
        return;
    }
    let rest: Vec<&String> = rings.iter().filter(|r| *r != ring).collect();
    if !rest.is_empty() {
        let mut p = p.clone();
        p["rings"] = json!(rest);
        put(app, PLAYING, &p.to_string());
        return;
    }
    let (Some(host), Some(session)) = (p["host"].as_str().and_then(|h| h.parse().ok()), p["session"].as_str()) else { return forget(app, PLAYING) };
    let port = p["port"].as_u64().and_then(|x| u16::try_from(x).ok()).unwrap_or(cast::DEFAULT_PORT);
    let r = stop_session(None, host, port, session);
    forget(app, PLAYING);
    crate::audit::event(app, "speaker.stop", json!({ "why": "the alarm was stopped (after a restart)", "stopped": r.as_ref().ok(), "error": r.as_ref().err().map(|e| util::clean_line(e, 30)) }));
}

fn test(app: &Arc<App>, music: &mut Option<Music>, what: &str) -> Result<Value, String> {
    if !matches!(what, "music" | "voice" | "stop") {
        return Err("what is music, voice or stop".into());
    }
    let was = music.take();
    let stopped = was.is_some();
    if let Some(m) = was {
        end_music(app, m, "a test");
    }
    match what {
        "voice" => speak(app, TEST_LINE, "Test"),
        "music" => {
            let s = settings(app);
            let sp = speaker_of(&s).ok_or("No speaker is chosen.")?;
            let media = wake_media(app, &s, &sp, "Wake music (test)")?.ok_or("No wake music is chosen.")?;
            let mut c = cast::connect(sp.host, sp.port)?;
            c.set_volume(volume(&s))?;
            let session = cast::play(&mut c, &media)?;
            c.close();
            let m = Music { rings: vec![], session, host: sp.host, port: sp.port, link: None, step: RAMP_STEPS, from: 0.0, to: 0.0, next: Instant::now(), ends: Instant::now() + Duration::from_secs(TEST_SECS) };
            save_playing(app, &m);
            *music = Some(m);
            Ok(json!({ "speaker": sp.name, "seconds": TEST_SECS }))
        }
        _ => {
            if stopped {
                return Ok(json!({ "stopped": true }));
            }
            // After a restart, the music saved before it.
            let p = get(app, PLAYING).and_then(|t| serde_json::from_str::<Value>(&t).ok());
            forget(app, PLAYING);
            match p.as_ref().and_then(|p| Some((p["host"].as_str()?.parse::<IpAddr>().ok()?, p["session"].as_str()?.to_string(), p["port"].as_u64().unwrap_or(8009) as u16))) {
                Some((host, session, port)) => stop_session(None, host, port, &session).map(|s| json!({ "stopped": s })),
                None => Ok(json!({ "stopped": false })),
            }
        }
    }
}

// ---------------- hooks: alarms and the brief ----------------

/// An alarm rang on this server (`scheduler::tick`). A morning alarm (03:00 to 12:00, the wake rule of the brief)
/// starts the wake music.
pub fn alarm_rang(app: &Arc<App>, ring: &str, due: i64, title: &str) {
    let s = settings(app);
    if s["enabled"] != true || s["music"].is_null() || s["speaker"].is_null() {
        return;
    }
    let (_, minute) = crate::signals::local_day_minute(app, due);
    if !crate::signals::is_wake("alarm", minute, None) {
        crate::audit::event(app, "speaker.music", json!({ "ring": ring, "skipped": "not a morning alarm (03:00 to 12:00)" }));
        return;
    }
    let title = util::clean_line(title, 12);
    send(app, Job::Music { ring: ring.into(), title: if title.is_empty() { "Alarm".into() } else { title } });
}

/// A ring ended: dismissed, snoozed or missed (`scheduler::stop_ring`). The worker stops the music if it was for it.
pub fn ring_ended(app: &Arc<App>, ring: &str) {
    if settings(app)["enabled"] != true && get(app, PLAYING).is_none() {
        return;
    }
    send(app, Job::Stop { ring: ring.into() });
}

/// An alarm was stopped (`scheduler::dismiss`, also when the phone stopped it before this server rang). The first
/// stop of a morning reads the morning brief out: the one sent today, or the one it starts now.
pub fn alarm_dismissed(app: &Arc<App>) {
    let s = settings(app);
    if s["enabled"] != true || s["read_brief"] != true || s["speaker"].is_null() {
        return;
    }
    let now = util::unix_now();
    let (day, minute) = crate::signals::local_day_minute(app, now);
    let skip = |why: &str| crate::audit::event(app, "speaker.brief", json!({ "skipped": why }));
    if !crate::signals::is_wake("alarm", minute, None) {
        return skip("not morning (03:00 to 12:00)");
    }
    if get(app, READ_DAY).as_deref() == Some(day.as_str()) {
        return skip("it was read already today");
    }
    put(app, READ_DAY, &day);
    match crate::signals::sent_today(app) {
        Some(text) => send(app, Job::Speak { text }),
        None => {
            put(app, BRIEF_WAIT, &json!({ "day": day, "at": now }).to_string());
            if crate::signals::start_now(app) == "brief_off" {
                forget(app, BRIEF_WAIT);
                skip("the morning brief is off (PATCH /v1/brief)");
            }
        }
    }
}

/// The brief went out (`signals::send`). If the speaker is waiting for it, it is read out now.
pub fn brief_sent(app: &Arc<App>, text: &str) {
    let Some(w) = get(app, BRIEF_WAIT).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
    forget(app, BRIEF_WAIT);
    let now = util::unix_now();
    let (day, _) = crate::signals::local_day_minute(app, now);
    if w["day"].as_str() != Some(day.as_str()) || now - w["at"].as_i64().unwrap_or(0) > BRIEF_WAIT_SECS {
        crate::audit::event(app, "speaker.brief", json!({ "skipped": "the brief came too late to read" }));
        return;
    }
    send(app, Job::Speak { text: text.to_string() });
}

// ---------------- HTTP (merged into the /v1 router; the guard runs first) ----------------

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get as get_route, post};
use axum::{Json, Router};

fn answer(r: Result<Value, String>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": { "code": "invalid_input", "message": e } }))).into_response(),
    }
}

/// `GET,PATCH /v1/speakers`, `GET /v1/speakers/find`, `POST /v1/speakers/test {what: music | voice | stop}`.
pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/v1/speakers", get_route(get_speakers).patch(patch_speakers))
        .route("/v1/speakers/find", get_route(find_speakers))
        .route("/v1/speakers/test", post(test_speaker))
}

async fn get_speakers(State(app): State<Arc<App>>) -> Response {
    Json(settings(&app)).into_response()
}

async fn patch_speakers(State(app): State<Arc<App>>, Json(b): Json<Value>) -> Response {
    answer(patch_settings(&app, &b))
}

/// Looks for about 2.5 seconds.
async fn find_speakers(State(app): State<Arc<App>>) -> Response {
    let t = Instant::now();
    let found = tokio::task::spawn_blocking(|| cast::find(Duration::from_millis(2500))).await.unwrap_or_else(|e| Err(e.to_string()));
    crate::audit::event(&app, "speaker.find", json!({ "found": found.as_ref().map(|f| f.len()).ok(), "error": found.as_ref().err(), "ms": t.elapsed().as_millis() as u64 }));
    answer(found.map(|f| json!({ "items": f.iter().map(|x| x.json()).collect::<Vec<_>>() })))
}

async fn test_speaker(State(app): State<Arc<App>>, Json(b): Json<Value>) -> Response {
    let what = b["what"].as_str().unwrap_or("").to_string();
    let (tx, rx) = mpsc::channel();
    send(&app, Job::Test { what, reply: tx });
    let r = tokio::task::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| Err("The speaker took too long.".into()))).await.unwrap_or_else(|e| Err(e.to_string()));
    answer(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brief_becomes_short_spoken_parts() {
        let t = speech_text("Good morning!\n- **Rain** today, 3 to 11°C\n- 09:00 Dentist\n\n# Open: 2 on shopping");
        assert_eq!(t, "Good morning! Rain today, 3 to 11°C. 09:00 Dentist. Open: 2 on shopping.");
        let long = "Word ".repeat(120) + "end.";
        let parts = speech_parts(&speech_text(&long), SPEECH_PART);
        assert!(parts.len() >= 3 && parts.iter().all(|p| !p.is_empty() && p.chars().count() <= SPEECH_PART), "{parts:?}");
        assert_eq!(parts.join(" "), speech_text(&long), "nothing lost or added");
        // A sentence ends a part once the part is long enough; a short one goes on.
        assert_eq!(speech_parts("Hi. How are you.", SPEECH_PART), vec!["Hi. How are you."]);
        let p = speech_parts(&format!("{}. Two.", "abc ".repeat(30).trim()), SPEECH_PART);
        assert_eq!(p.len(), 2, "{p:?}");
        // A word longer than a part (a link) is cut, never sent too long.
        assert!(speech_parts(&"x".repeat(500), SPEECH_PART).iter().all(|p| p.chars().count() <= SPEECH_PART));
        assert!(speech_text(&"Long line ".repeat(400)).chars().count() <= SPEECH_MAX);
        assert_eq!(speech_text("\n  \n"), "");
    }

    #[test]
    fn a_link_must_be_a_web_address_and_its_type_comes_from_its_end() {
        for ok in ["https://example.com/song.mp3", "http://radio.example:8000/live", "https://x.example/a.m3u8?k=1"] {
            assert!(check_link(ok).is_ok(), "{ok}");
        }
        for no in ["file:///etc/passwd", "javascript:alert(1)", "https://", "https:///x", "https://a b", "ftp://x/y.mp3"] {
            assert!(check_link(no).is_err(), "{no}");
        }
        assert_eq!(link_type("https://x.example/a.M4A"), "audio/mp4");
        assert_eq!(link_type("https://x.example/live.m3u8?token=1"), "application/x-mpegURL");
        assert_eq!(link_type("http://radio.example/stream"), "audio/mpeg");
    }

    #[test]
    fn a_speaker_is_an_address_at_home() {
        assert_eq!(speaker_arg(&json!({ "host": "192.168.1.30", "name": "Bedroom\u{7} speaker" })).unwrap(), json!({ "host": "192.168.1.30", "port": 8009, "name": "Bedroom speaker", "model": "", "id": "" }));
        assert!(speaker_arg(&json!({ "host": "8.8.8.8" })).unwrap_err().contains("not on the home network"));
        assert!(speaker_arg(&json!({ "host": "bedroom.local" })).is_err(), "an address, not a name");
        assert!(speaker_arg(&json!({ "host": "10.0.0.2", "port": 70000 })).is_err());
        assert_eq!(speaker_arg(&json!({ "host": "10.0.0.2", "port": 32123 })).unwrap()["port"], 32123);
    }
}
