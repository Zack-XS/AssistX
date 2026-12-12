//! The AssistX home page (`out/index.html`).
//!
//! The story, top to bottom: a hero with a sample chat on a phone beside the
//! server's event stream, a sample day the assistant runs on its own (a
//! 24-hour dial that follows the scroll), memory, approvals, the plugins
//! (tool names read from `server/plugins/*/plugin.yaml` at build time), one
//! account on every device, the app screens, how to run it, and GitHub
//! activity.
//!
//! Every claim is in the docs, and sample data says so. The page works
//! without scripts and under reduced motion: the chat shows the end of its
//! first conversation, the day is a plain list, and nothing moves.
//!
//! Styles and script live in `docs-site/home/` and are written to
//! `out/assets/home.css` and `home.js`. Screenshots live in
//! `docs-site/assets/screens/light/` and `dark/` with the same file names;
//! the README says how to retake them.

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::path::Path;

use crate::github::{Data, REPO_URL};

/// Home page styles, written to `out/assets/home.css`.
pub const CSS: &str = include_str!("../home/home.css");
/// Home page script, written to `out/assets/home.js`.
pub const JS: &str = include_str!("../home/home.js");

/// The GitHub mark (a circle with the cat cut out), built so the tail can
/// move. A mask holds three of the mark's own shapes: the circle (its outer
/// edge; the straight line along the bottom hides under the body, which opens
/// out of the circle there), the cat without its tail (a straight edge where
/// the tail was, closed below the circle), and the tail (closed a little inside
/// the body, so the join never shows a seam). `.gh-tail` in theme.rs turns the
/// tail about (6.03, 13.16), the middle of its base, when the link around it is
/// hovered or focused.
const GH_SVG: &str = r##"<svg class="gh-mark" viewBox="0 0 16 16" width="18" height="18" aria-hidden="true" focusable="false"><mask id="ax-gh-{id}"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59H10.55A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z" fill="#fff"/><path d="M5.47 15.59c.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49l.04-1.12c.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38V17H5.47z" fill="#000"/><path class="gh-tail" d="M6.01 13.72c-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66H7v1.12z" fill="#000"/></mask><rect width="16" height="16" fill="currentColor" mask="url(#ax-gh-{id})"/></svg>"##;

/// The GitHub mark with its own mask. `id` names the mask and must be unique in the page.
pub fn gh_mark(id: &str) -> String {
    GH_SVG.replace("{id}", id)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn icon(icons: &HashMap<String, String>, name: &str) -> String {
    icons.get(name).cloned().unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Plugins, read from their manifests so the page lists what really ships.

/// One plugin as the home page shows it.
pub struct Plugin {
    pub id: String,
    pub summary: String,
    pub tools: Vec<Tool>,
}

/// One tool. `asks` is true when it needs your yes (`autonomy: ask`).
pub struct Tool {
    pub name: String,
    pub asks: bool,
}

/// Reads every `<dir>/<id>/plugin.yaml`, sorted by id. A folder without a
/// readable manifest is skipped, so a half-made plugin never breaks the build.
pub fn read_plugins(dir: &Path) -> Vec<Plugin> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for e in entries.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path().join("plugin.yaml")) else { continue };
        if let Some(p) = parse_plugin(&text) {
            out.push(p);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// A small reader for the three things the page needs from a manifest: the
/// top-level `id` and `summary`, and each tool's `name` and `autonomy`.
/// Undo tools (`undo_*`, `restore_*`, `*_undo`) are left out.
fn parse_plugin(text: &str) -> Option<Plugin> {
    let value = |line: &str, key: &str| -> Option<String> {
        let rest = line.strip_prefix(key)?;
        let v = rest.split(" #").next().unwrap_or("").trim();
        Some(v.trim_matches(|c| c == '"' || c == '\'').to_string())
    };
    let (mut id, mut summary) = (String::new(), String::new());
    let mut tools: Vec<Tool> = Vec::new();
    let mut in_tools = false;
    for line in text.lines() {
        if !line.starts_with(' ') && !line.starts_with('-') && !line.trim().is_empty() {
            in_tools = line.trim_end() == "tools:";
        }
        if let Some(v) = value(line, "id:") {
            id = v;
        } else if let Some(v) = value(line, "summary:") {
            summary = v;
        } else if in_tools {
            let t = line.trim_start();
            if let Some(v) = value(t, "- name:") {
                tools.push(Tool { name: v, asks: false });
            } else if let (Some(v), Some(last)) = (value(t, "autonomy:"), tools.last_mut()) {
                last.asks = v == "ask";
            }
        }
    }
    if id.is_empty() {
        return None;
    }
    tools.retain(|t| !(t.name.starts_with("undo_") || t.name.starts_with("restore_") || t.name.ends_with("_undo") || t.name.is_empty()));
    Some(Plugin { id, summary, tools })
}

/// Up to `n` tools of one plugin for the moving rows. If the plugin has a
/// tool that asks first, one of them is always shown.
fn pick_tools(p: &Plugin, n: usize) -> Vec<&Tool> {
    let mut v: Vec<&Tool> = p.tools.iter().take(n).collect();
    if !v.iter().any(|t| t.asks) {
        if let Some(a) = p.tools.iter().find(|t| t.asks) {
            if v.len() == n {
                v.pop();
            }
            v.push(a);
        }
    }
    v
}

// ---------------------------------------------------------------------------
// The sample chats in the hero.

/// One step of a sample chat. `home.js` plays them in order; without scripts
/// the page shows where the first chat ends.
enum Say {
    /// You type this and send it.
    You(&'static str),
    /// A server event: its type and a short detail.
    Ev(&'static str, &'static str),
    /// A tool the assistant runs: `plugin.tool`, then its tags and autonomy.
    Tool(&'static str, &'static str),
    /// A tool that needs a yes: the card the app shows, then what the log says.
    Ask { tool: &'static str, risk: &'static str, title: &'static str, rows: &'static [(&'static str, &'static str)], body: &'static str, log: &'static str },
    /// The assistant's answer, as HTML.
    Bot(&'static str),
}

struct Scene {
    name: &'static str,
    says: &'static [Say],
}

const SCENES: &[Scene] = &[
    Scene {
        name: "Plan my day",
        says: &[
            Say::You("What does my day look like?"),
            Say::Ev("turn.started", "source: message"),
            Say::Ev("plugin.loaded", "calendar"),
            Say::Tool("calendar.list_events", "reads · auto"),
            Say::Bot("<p>Good morning. Here is your Sunday:</p><ul><li>12:00 Brunch with Mia at Cafe Lune</li><li>15:30 Call Dad</li><li>19:00 Dinner with Sam</li></ul><p>Want me to add a reminder to leave for brunch?</p>"),
            Say::Ev("turn.done", ""),
        ],
    },
    Scene {
        name: "Shopping list",
        says: &[
            Say::You("Add eggs and coffee beans to my shopping list"),
            Say::Ev("turn.started", "source: message"),
            Say::Ev("plugin.loaded", "lists"),
            Say::Tool("lists.add_items", "writes · auto"),
            Say::Ev("action.logged", "Added 2 items · undoable"),
            Say::Bot("<p>Added eggs and coffee beans to Shopping. That makes 5 things on it.</p>"),
            Say::Ev("turn.done", ""),
        ],
    },
    Scene {
        name: "Reminder by place",
        says: &[
            Say::You("Remind me to buy milk when I leave work"),
            Say::Ev("turn.started", "source: message"),
            Say::Ev("plugin.loaded", "scheduler"),
            Say::Tool("scheduler.remind_at_place", "writes · auto"),
            Say::Ev("action.logged", "Reminder on leaving Work · undoable"),
            Say::Bot("<p>Done. When you leave Work, I'll remind you to buy milk.</p>"),
            Say::Ev("turn.done", ""),
        ],
    },
    Scene {
        name: "Email Sam",
        says: &[
            Say::You("Email Sam that I'm running 10 minutes late"),
            Say::Ev("turn.started", "source: message"),
            Say::Ev("plugin.loaded", "email"),
            Say::Ask {
                tool: "email.send",
                risk: "medium",
                title: "Send this email?",
                rows: &[("To", "sam@example.com"), ("Subject", "Running late")],
                body: "Hi Sam, I'm running about 10 minutes late. See you soon.",
                log: "Sent to Sam",
            },
            Say::Bot("<p>Sent. It's in your action log.</p>"),
            Say::Ev("turn.done", ""),
        ],
    },
];

fn approval_card(tool: &str, risk: &str, title: &str, rows: &[(&str, &str)], body: &str) -> String {
    let rows: String = rows
        .iter()
        .map(|(k, v)| format!("<div><dt>{}</dt><dd>{}</dd></div>", esc(k), esc(v)))
        .collect();
    format!(
        r#"<div class="hm-c-apr"><b>{title}</b><span class="hm-c-meta">{tool} · {risk} risk</span><dl>{rows}</dl><p>{body}</p><div class="hm-c-btns"><span class="hm-c-pill solid">Send</span><span class="hm-c-pill">Edit</span><span class="hm-c-pill">No</span></div><span class="hm-c-sent">Sent</span></div>"#,
        title = esc(title),
        tool = esc(tool),
        risk = esc(risk),
        body = esc(body),
    )
}

/// The scenes as data for `home.js`, inside a `<template>` so nothing shows.
fn scene_templates() -> String {
    let mut s = String::from(r#"<template id="hm-scenes">"#);
    for sc in SCENES {
        s.push_str(&format!(r#"<div class="hm-scene" data-name="{}">"#, esc(sc.name)));
        for say in sc.says {
            match say {
                Say::You(t) => s.push_str(&format!(r#"<p data-say="you">{}</p>"#, esc(t))),
                Say::Ev(k, d) => s.push_str(&format!(r#"<p data-say="ev" data-k="{}">{}</p>"#, esc(k), esc(d))),
                Say::Tool(t, tags) => s.push_str(&format!(r#"<p data-say="tool" data-tool="{}" data-tags="{}"></p>"#, esc(t), esc(tags))),
                Say::Ask { tool, risk, title, rows, body, log } => s.push_str(&format!(
                    r#"<div data-say="ask" data-tool="{}" data-risk="{}" data-log="{}">{}</div>"#,
                    esc(tool),
                    esc(risk),
                    esc(log),
                    approval_card(tool, risk, title, rows, body)
                )),
                Say::Bot(html) => s.push_str(&format!(r#"<div data-say="bot">{html}</div>"#)),
            }
        }
        s.push_str("</div>");
    }
    s.push_str("</template>");
    s
}

/// Where the first scene ends: the chat bubbles and the server's event lines.
/// The page shows this before the script plays, and instead of it without one.
fn first_scene_static() -> (String, String) {
    let (mut chat, mut lines) = (String::new(), String::new());
    let mut seq = 1040;
    let mut line = |k: &str, d: &str| {
        seq += 1;
        format!(r#"<li><span class="hm-s-seq">{seq}</span><span class="hm-s-k">{}</span><span class="hm-s-d">{}</span></li>"#, esc(k), esc(d))
    };
    for say in SCENES[0].says {
        match say {
            Say::You(t) => chat.push_str(&format!(r#"<div class="hm-c-me">{}</div>"#, esc(t))),
            Say::Ev(k, d) => lines.push_str(&line(k, d)),
            Say::Tool(t, tags) => {
                chat.push_str(&format!(r#"<div class="hm-c-turn is-done"><span class="hm-c-st">Done</span><span class="hm-c-steps"><code>{}</code></span></div>"#, esc(t)));
                lines.push_str(&line("tool.started", t));
                lines.push_str(&line("tool.done", &format!("ok · {tags}")));
            }
            Say::Ask { .. } => {}
            Say::Bot(html) => {
                chat.push_str(&format!(r#"<div class="hm-c-bot">{html}</div>"#));
                lines.push_str(&line("message.done", ""));
            }
        }
    }
    (chat, lines)
}

// ---------------------------------------------------------------------------
// The sample day.

/// One moment of the sample day. `at` is minutes from Sunday 00:00.
struct Moment {
    at: u32,
    time: &'static str,
    title: &'static str,
    text: &'static str,
    /// A notice on the phone: its title (if any) and text.
    notice: Option<(Option<&'static str>, &'static str)>,
    /// Or a quiet status line: a label and its text.
    status: Option<(&'static str, &'static str)>,
}

const MOMENTS: &[Moment] = &[
    Moment {
        at: 420,
        time: "07:00",
        title: "Morning brief",
        text: "The first time you wake up, it sends a short brief: the weather, today's plans and what is still due.",
        notice: Some((Some("Good morning"), "Sunny, 14°. Brunch with Mia at 12:00, then Call Dad at 15:30.")),
        status: None,
    },
    Moment {
        at: 695,
        time: "11:35",
        title: "Time to leave",
        text: "For events with a place, it works out the trip and tells you when to go.",
        notice: Some((None, "Leave in 10 min for Brunch with Mia (25 min drive)")),
        status: None,
    },
    Moment {
        at: 840,
        time: "14:00",
        title: "A quiet check",
        text: "Every 30 minutes a quiet task looks at what changed. Most of the time nothing needs you, so it says nothing.",
        notice: None,
        status: Some(("Mind", "Nothing needs you. Staying quiet.")),
    },
    Moment {
        at: 1090,
        time: "18:10",
        title: "Leaving work",
        text: "Ask once, and it reminds you when you arrive at a place or leave it.",
        notice: Some((Some("Reminder"), "Buy milk")),
        status: None,
    },
    Moment {
        at: 1320,
        time: "22:00",
        title: "Quiet hours",
        text: "Until 07:00 it holds anything that can wait. Alarms you set still ring.",
        notice: None,
        status: Some(("Quiet hours", "2 notices held until 07:00")),
    },
    Moment {
        at: 1620,
        time: "03:00",
        title: "Dreaming",
        text: "While you sleep, it sorts the day's notes into its memory. It merges what matches and never invents a fact.",
        notice: None,
        status: Some(("Dreaming", "Sorted 14 notes · 3 entries updated · 1 question for you")),
    },
];

/// When the scroll-driven day starts and ends, in minutes from Sunday 00:00.
const DAY_FROM: u32 = 390; // 06:30
const DAY_TO: u32 = 1650; // 03:30 on Monday

fn moment_card(m: &Moment, mark: &str) -> String {
    if let Some((title, text)) = m.notice {
        let title = title.map(|t| format!("<b>{}</b>", esc(t))).unwrap_or_default();
        format!(
            r#"<div class="hm-notice"><span class="hm-n-app"><span class="hm-n-ico">{mark}</span>Assistant · now</span>{title}<span class="hm-n-text">{}</span></div>"#,
            esc(text)
        )
    } else if let Some((label, text)) = m.status {
        format!(r#"<div class="hm-status-line"><span class="hm-breath" aria-hidden="true"></span><span><b>{}</b> {}</span></div>"#, esc(label), esc(text))
    } else {
        String::new()
    }
}

fn polar(minutes: f64, r: f64) -> (f64, f64) {
    let a = minutes / 1440.0 * TAU - FRAC_PI_2;
    (300.0 + r * a.cos(), 300.0 + r * a.sin())
}

/// The 24-hour dial: midnight at the top, quiet hours as a band, a tick every
/// 15 minutes, a marker for each moment, and the hand (moved by `home.js`).
fn dial() -> String {
    let mut s = String::from(r#"<svg class="hm-dial" viewBox="0 0 600 600" aria-hidden="true" focusable="false">"#);
    // Quiet hours, 22:00 to 07:00: 540 of 1440 minutes, starting at 22:00 (240 degrees from 3 o'clock).
    s.push_str(r#"<circle class="hm-d-quiet" cx="300" cy="300" r="221" pathLength="1440" stroke-dasharray="540 900" transform="rotate(240 300 300)"/>"#);
    s.push_str(r#"<circle class="hm-d-track" cx="300" cy="300" r="276"/>"#);
    let start_deg = DAY_FROM as f64 / 1440.0 * 360.0 - 90.0;
    s.push_str(&format!(r#"<circle class="hm-d-done" cx="300" cy="300" r="276" pathLength="1440" stroke-dasharray="0 1440" transform="rotate({start_deg:.2} 300 300)"/>"#));
    for i in 0..96 {
        let m = i as f64 * 15.0;
        let hour = i % 4 == 0;
        let (r1, r2) = if hour { (236.0, 254.0) } else { (246.0, 254.0) };
        let (x1, y1) = polar(m, r1);
        let (x2, y2) = polar(m, r2);
        let cls = if hour { "hm-d-tick hm-d-hour" } else { "hm-d-tick" };
        s.push_str(&format!(r#"<line class="{cls}" x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}"/>"#));
    }
    for (h, label) in [(0.0, "00"), (360.0, "06"), (720.0, "12"), (1080.0, "18")] {
        let (x, y) = polar(h, 186.0);
        s.push_str(&format!(r#"<text class="hm-d-num" x="{x:.1}" y="{y:.1}" text-anchor="middle" dominant-baseline="central">{label}</text>"#));
    }
    for m in MOMENTS {
        let (x, y) = polar(m.at as f64, 276.0);
        s.push_str(&format!(r#"<circle class="hm-d-mk" data-at="{}" cx="{x:.1}" cy="{y:.1}" r="7"/>"#, m.at));
    }
    s.push_str(r#"<g class="hm-d-hand"><line x1="300" y1="96" x2="300" y2="40"/><circle cx="300" cy="24" r="9"/></g>"#);
    s.push_str("</svg>");
    s
}

// ---------------------------------------------------------------------------
// Small shared parts.

/// A phone in a frame. `screen` is what shows under the status bar.
fn phone(screen: &str, class: &str) -> String {
    format!(
        r#"<div class="hm-phone {class}"><div class="hm-ph-body"><div class="hm-ph-screen"><div class="hm-ph-status" aria-hidden="true"><span>8:12</span><i class="hm-ph-cam"></i><span class="hm-ph-icons"><svg viewBox="0 0 18 12"><path d="M1 11h2V8H1zM5 11h2V6H5zM9 11h2V3H9zM13 11h2V1h-2z" fill="currentColor"/></svg><svg viewBox="0 0 16 12"><path d="M8 11.2 1 4.1a10 10 0 0 1 14 0z" fill="currentColor"/></svg><svg viewBox="0 0 26 12"><rect x=".75" y=".75" width="21.5" height="10.5" rx="3" fill="none" stroke="currentColor" stroke-width="1.5" opacity=".5"/><rect x="3" y="3" width="14" height="6" rx="1.5" fill="currentColor"/><path d="M24 4v4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" opacity=".5"/></svg></span></div>{screen}</div></div></div>"#
    )
}

fn has(screens: &[String], f: &str) -> bool {
    screens.iter().any(|s| s == f)
}

/// One screenshot. Both the light and the dark file are in the page; CSS
/// shows the one that matches the site theme.
fn shot(f: &str, alt: &str, loading: &str) -> String {
    format!(
        r#"<div class="hm-shot"><img class="for-light" src="assets/screens/light/{f}" alt="{alt}" width="390" height="844" loading="{loading}"><img class="for-dark" src="assets/screens/dark/{f}" alt="{alt}" width="390" height="844" loading="lazy"></div>"#,
        f = esc(f),
        alt = esc(alt),
    )
}

/// The screens in the gallery: file, caption, alt text.
const SCREENS: &[(&str, &str, &str)] = &[
    ("home.png", "Today", "Today screen with the day's events and a reminder"),
    ("chat.png", "Assistant", "Assistant screen answering a question about the day"),
    ("calendar.png", "Plan", "Plan screen with the month calendar and today's events"),
    ("alarms.png", "Alarms", "Alarms screen with the next alarm and the weekly alarms"),
    ("list.png", "Lists", "A shopping list with two items done"),
    ("devices.png", "Your devices", "Your devices card on Today, with this phone and two other devices you can sign out"),
    ("settings.png", "Settings", "Settings screen with the assistant switch and the list of settings"),
    ("server.png", "Choose your server", "Choose your server: recent servers and servers found on the network"),
];

/// Wraps each word in a span with its index, for the scroll-lit paragraph.
fn lit_words(text: &str) -> (String, usize) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let html = words
        .iter()
        .enumerate()
        .map(|(i, w)| format!(r#"<span class="w" style="--i:{i}">{}</span>"#, esc(w)))
        .collect::<Vec<_>>()
        .join(" ");
    (html, words.len())
}

/// A release note as plain text: `[text](url)` becomes `text`, backticks go.
fn plain_note(n: &str) -> String {
    let mut out = String::new();
    let mut rest = n;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match (after.find("]("), after.find(')')) {
            (Some(mid), Some(end)) if mid < end => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..mid]);
                rest = &after[end + 1..];
            }
            _ => {
                out.push_str(&rest[..open + 1]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace('`', "")
}

// ---------------------------------------------------------------------------
// The page.

/// `screens`: file names found in assets/screens (already copied to
/// out/assets/screens). `plugins`: from [`read_plugins`].
pub fn page(gh: &Data, screens: &[String], icons: &HashMap<String, String>, plugins: &[Plugin]) -> String {
    let latest = gh.releases.first();
    let download_url = latest
        .and_then(|r| r.apk.clone())
        .unwrap_or_else(|| format!("{REPO_URL}/releases"));
    let download_note = match latest {
        Some(r) if r.apk.is_some() => format!("Android · {}", esc(&r.tag)),
        Some(r) => format!("Latest: {}", esc(&r.tag)),
        None => "Android · from GitHub".to_string(),
    };
    let dl = esc(&download_url);
    let arrow = format!(r#"<span class="icon" aria-hidden="true">{}</span>"#, icon(icons, "arrow-right"));
    let mark = r#"<span class="hm-mark" aria-hidden="true"></span>"#;

    let mut s = String::new();
    s.push_str(&format!(
        r##"<!doctype html>
<html lang="en" data-root="">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="description" content="AssistX: an open-source personal assistant that runs on your own server. It remembers you, starts work on its own and asks before anything risky.">
<title>AssistX · An assistant you own</title>
<meta name="theme-color" content="#FAFAFA" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#000000" media="(prefers-color-scheme: dark)">
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Ccircle cx='16' cy='16' r='12' fill='%23888'/%3E%3C/svg%3E">
<meta name="color-scheme" content="light dark">
<link rel="stylesheet" href="assets/tokens.css">
<link rel="stylesheet" href="assets/main.css">
<link rel="stylesheet" href="assets/home.css">
{boot}
</head>
<body class="hm home">
<a class="skip" href="#top">Skip to content</a>
{nav}
<main id="top" tabindex="-1">
"##,
        boot = crate::template::THEME_BOOT,
        nav = crate::template::site_nav("", "home", &icon(icons, "sun"), &icon(icons, "moon"), None),
    ));

    // ---- Hero: the promise, then a sample chat beside the server's events.
    let (chat, lines) = first_scene_static();
    let picks: String = SCENES
        .iter()
        .enumerate()
        .map(|(i, sc)| {
            format!(
                r#"<button class="hm-pick" type="button" data-pick="{i}" aria-pressed="{}"><span class="hm-pick-n">0{}</span><span class="hm-pick-t">{}</span><span class="hm-pick-bar" aria-hidden="true"><i></i></span></button>"#,
                if i == 0 { "true" } else { "false" },
                i + 1,
                esc(sc.name)
            )
        })
        .collect();
    let app = format!(
        r#"<div class="hm-app" aria-hidden="true"><div class="hm-app-top">Assistant</div><div class="hm-msgs">{chat}</div><div class="hm-composer"><div class="hm-field"><span class="hm-input"><span class="hm-ph">Ask me anything...</span><span class="hm-typed"></span></span><span class="hm-mic"><span class="hm-i-mic">{mic}</span><span class="hm-i-send">{send}</span></span></div></div><div class="hm-tabs"><span>{home}Today</span><span>{cal}Plan</span><span class="on">{msg}Assistant</span><span>{gear}Settings</span></div></div>"#,
        mic = icon(icons, "mic"),
        send = icon(icons, "send"),
        home = icon(icons, "home"),
        cal = icon(icons, "calendar"),
        msg = icon(icons, "message-circle"),
        gear = icon(icons, "settings"),
    );
    s.push_str(&format!(
        r##"<section class="hm-hero" aria-labelledby="hm-title">
  <div class="hm-wrap hm-hero-copy">
    <h1 class="hm-display" id="hm-title"><span class="hm-line"><span>An assistant</span></span> <span class="hm-line"><span>you own.</span></span></h1>
    <p class="hm-lede">AssistX runs your calendar, lists, mail and music from a server you control. It remembers you, starts work on its own, and asks before anything risky.</p>
    <div class="hm-ctas">
      <a class="hm-btn hm-primary" href="{dl}" target="_blank" rel="noopener noreferrer">Download for Android</a>
      <a class="hm-btn hm-ghost" href="docs.html">Read the docs {arrow}</a>
    </div>
    <p class="hm-meta">{note} · Open source, Apache 2.0</p>
  </div>
  <div class="hm-stage" data-demo>
    <div class="hm-rings-clip" aria-hidden="true"><svg class="hm-rings" viewBox="0 0 1000 1000" focusable="false"><circle cx="500" cy="500" r="190"/><circle cx="500" cy="500" r="262"/><circle cx="500" cy="500" r="340"/><circle cx="500" cy="500" r="424"/><circle cx="500" cy="500" r="496"/><circle class="hm-ring-pulse" cx="500" cy="500" r="190"/></svg></div>
    <div class="hm-stage-grid">
      <div class="hm-side hm-side-l">
        <p class="hm-side-cap">Try a request</p>
        <div class="hm-picks" role="group" aria-label="Sample requests">{picks}</div>
        <p class="hm-side-note">A sample chat. The names and plans are made up.</p>
      </div>
      <figure class="hm-phone-fig">
        {phone}
        <figcaption class="sr-only">A sample chat. You ask what your day looks like; the assistant reads your calendar and lists brunch at 12:00, a call at 15:30 and dinner at 19:00.</figcaption>
        <p class="sr-only" role="status" data-chat-status></p>
      </figure>
      <div class="hm-side hm-side-r">
        <div class="hm-stream" aria-hidden="true">
          <div class="hm-stream-head"><span><span class="hm-breath"></span>Your server</span><span>event stream</span></div>
          <ol class="hm-stream-lines">{lines}</ol>
        </div>
        <p class="hm-side-note">What the server sends the app while it works. These are its real event names.</p>
      </div>
    </div>
  </div>
  {templates}
</section>
"##,
        arrow = arrow,
        note = download_note,
        phone = phone(&app, "hm-phone-hero"),
        templates = scene_templates(),
    ));

    // ---- The sample day.
    let moments: String = MOMENTS
        .iter()
        .map(|m| {
            format!(
                r#"<li class="hm-moment" data-at="{}"><span class="hm-m-time">{}</span><div class="hm-m-body"><b>{}</b><div class="hm-m-more"><div><p>{}</p>{}</div></div></div></li>"#,
                m.at,
                m.time,
                esc(m.title),
                esc(m.text),
                moment_card(m, mark)
            )
        })
        .collect();
    let dots: String = MOMENTS.iter().map(|m| format!(r#"<i data-at="{}"></i>"#, m.at)).collect();
    s.push_str(&format!(
        r##"<section class="hm-day" id="day" aria-labelledby="hm-day-title" data-day data-from="{from}" data-to="{to}">
  <div class="hm-wrap hm-head" data-r>
    <p class="hm-kicker">Your day</p>
    <h2 class="hm-h2" id="hm-day-title">It runs your day, even when you don't ask.</h2>
    <p class="hm-sub">Most assistants wait to be asked. AssistX keeps an eye on the clock, your calendar and where you are, and speaks up when it matters. Then it goes quiet.</p>
  </div>
  <div class="hm-day-track">
    <div class="hm-day-stage">
      <div class="hm-wrap hm-day-grid">
        <ol class="hm-moments">{moments}</ol>
        <div class="hm-dial-wrap">
          {dial}
          <div class="hm-dial-face" aria-hidden="true"><span class="hm-dial-time">24 h</span><span class="hm-dial-day">A sample day</span></div>
        </div>
      </div>
      <div class="hm-wrap hm-day-foot"><span class="hm-day-dots" aria-hidden="true">{dots}</span><p class="hm-cap">A sample day. Quiet hours (22:00 to 07:00) and the 30-minute check are the defaults.</p></div>
    </div>
  </div>
</section>
"##,
        from = DAY_FROM,
        to = DAY_TO,
        dial = dial(),
    ));

    // ---- Memory.
    let (lit, n) = lit_words("Each night it sorts what you told it into its memory. It merges what matches, marks what changed, and never invents a fact. You can read, edit or delete any of it.");
    s.push_str(&format!(
        r##"<section class="hm-sec hm-memory" id="memory" aria-labelledby="hm-mem-title">
  <div class="hm-wrap">
    <p class="hm-kicker" data-r>Memory</p>
    <h2 class="hm-h2" id="hm-mem-title" data-r>It remembers you.</h2>
    <p class="hm-lit" data-lit style="--n:{n}">{lit}</p>
    <div class="hm-layers" data-r>
      <div class="hm-layer" style="--w:100%"><div><b>Raw log</b><span>Everything you said, as you said it. Never deleted.</span></div><span class="hm-bar"><i></i></span><em>Millions of words</em></div>
      <div class="hm-layer" style="--w:62%"><div><b>Entries</b><span>Searchable notes, each with its sources.</span></div><span class="hm-bar"><i></i></span><em>Thousands</em></div>
      <div class="hm-layer" style="--w:28%"><div><b>Index</b><span>What the model reads first.</span></div><span class="hm-bar"><i></i></span><em>Up to 80 lines</em></div>
      <div class="hm-layer" style="--w:9%"><div><b>Core</b><span>The few things always true about you.</span></div><span class="hm-bar"><i></i></span><em>Tens of facts</em></div>
    </div>
    <p class="hm-cap" data-r>Each layer sums up the one below, so the prompt stays small. When two facts disagree, what you said beats what it guessed, and both beat what came from outside, like an email or a web page.</p>
  </div>
</section>
"##
    ));

    // ---- Approvals.
    s.push_str(&format!(
        r##"<section class="hm-sec hm-safety" id="safety" aria-labelledby="hm-safe-title">
  <div class="hm-wrap hm-split">
    <div class="hm-split-copy">
      <p class="hm-kicker" data-r>Safety</p>
      <h2 class="hm-h2" id="hm-safe-title" data-r>Safety lives in code, not in a prompt.</h2>
      <p class="hm-sub" data-r>Every tool call passes the Safety Gate before it runs. The risk comes from what the tool does, not from what the model says.</p>
      <ul class="hm-risks" data-r>
        <li><span class="hm-risk">Low</span><div><b>Runs on its own</b><p>Reading and changing your own things. Logged, and most of it can be undone.</p><span class="hm-tags"><code>reads</code><code>writes</code></span></div></li>
        <li><span class="hm-risk hm-mid">Medium</span><div><b>Asks first</b><p>Anything that sends. The card shows the exact message.</p><span class="hm-tags"><code>sends</code></span></div></li>
        <li><span class="hm-risk hm-high">High</span><div><b>Asks the owner</b><p>Spending, deleting and sharing. Only the owner can say yes.</p><span class="hm-tags"><code>spends</code><code>deletes</code><code>shares</code></span></div></li>
      </ul>
    </div>
    <div class="hm-apr-stage" data-r>
      <div class="hm-apr" data-apr>
        <div class="hm-apr-head"><span class="hm-apr-ico" aria-hidden="true">{send}</span><div><b>Send this email?</b><span>email.send · medium risk</span></div></div>
        <dl class="hm-apr-mail"><div><dt>To</dt><dd>sam@example.com</dd></div><div><dt>Subject</dt><dd data-apr-subject>Running late</dd></div></dl>
        <p class="hm-apr-body" data-apr-body>Hi Sam, I'm running about 10 minutes late. See you soon.</p>
        <div class="hm-apr-btns"><button class="hm-pill solid" type="button" data-apr-act="yes">Send</button><button class="hm-pill" type="button" data-apr-act="edit">Edit</button><button class="hm-pill" type="button" data-apr-act="no">No</button><button class="hm-pill" type="button" data-apr-act="reset" hidden>Start again</button></div>
        <p class="hm-apr-status" data-apr-status role="status"></p>
      </div>
      <p class="hm-apr-note">Your yes is tied to this exact mail. If one word changes, it asks again.</p>
      <div class="hm-log-card">
        <p class="hm-log-title">Action log</p>
        <ol class="hm-actlog" data-actlog>
          <li><time>09:12</time><code>lists.add_items</code><span>Added eggs and coffee beans</span><em>Undo</em></li>
          <li><time>09:40</time><code>calendar.update_event</code><span>Moved Call Dad to 16:00</span><em>Undo</em></li>
        </ol>
      </div>
      <p class="hm-cap">A sample card and log. Try the buttons; nothing is sent.</p>
    </div>
  </div>
</section>
"##,
        send = icon(icons, "send"),
    ));

    // ---- Plugins: real tool names in three moving rows.
    let mut rows: [String; 3] = Default::default();
    for (i, p) in plugins.iter().enumerate() {
        for t in pick_tools(p, 6) {
            rows[i % 3].push_str(&format!(
                r#"<li class="hm-chip{}"><b>{}</b><span>.{}</span>{}</li>"#,
                if t.asks { " asks" } else { "" },
                esc(&p.id),
                esc(&t.name),
                if t.asks { r#"<em>asks</em>"# } else { "" }
            ));
        }
    }
    let mq: String = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.is_empty())
        .map(|(i, r)| format!(r#"<div class="hm-mq-row" style="--dur:{}s"><ul class="hm-mq-track">{r}</ul><ul class="hm-mq-track">{r}</ul></div>"#, [90, 110, 100][i]))
        .collect();
    let plugin_list: String = plugins
        .iter()
        .map(|p| format!("<li><b>{}</b>: {}</li>", esc(&p.id), esc(&p.summary)))
        .collect();
    let count = plugins.len();
    let head = if count > 0 {
        format!("{count} plugins today. It can write the next one.")
    } else {
        "Plugins today. It can write the next one.".to_string()
    };
    s.push_str(&format!(
        r##"<section class="hm-sec hm-skills" id="skills" aria-labelledby="hm-skills-title">
  <div class="hm-wrap hm-head">
    <p class="hm-kicker" data-r>Plugins</p>
    <h2 class="hm-h2" id="hm-skills-title" data-r>{head}</h2>
    <p class="hm-sub" data-r>Calendar, lists, mail, music, your smart home, your phone and your computers. When nothing fits, it drafts a new plugin, tests it in a sandbox, and installs it only after you say yes.</p>
  </div>
  <div class="hm-mq" data-mq aria-hidden="true">{mq}</div>
  <ul class="sr-only">{plugin_list}</ul>
  <div class="hm-wrap hm-skills-foot">
    <p class="hm-cap">Tool names from each plugin's manifest. <span class="hm-ask-key"><em>asks</em> needs your yes</span></p>
    <div class="hm-links">
      <button class="hm-mq-toggle" type="button" data-mq-toggle aria-pressed="false">Pause</button>
      <a href="plugins/index.html">All plugins {arrow}</a>
      <a href="market/index.html">Browse skills {arrow}</a>
    </div>
  </div>
</section>
"##
    ));

    // ---- One account on every device. Every claim here is in docs/architecture/accounts.md,
    // computers.md or the Settings, Devices and tokens page of the app.
    s.push_str(&format!(
        r##"<section class="hm-sec hm-devices" id="devices" aria-labelledby="hm-dev-title">
  <div class="hm-wrap hm-split">
    <div class="hm-split-copy">
      <p class="hm-kicker" data-r>Accounts and devices</p>
      <h2 class="hm-h2" id="hm-dev-title" data-r>One account on every device.</h2>
      <p class="hm-sub" data-r>You sign in to your account on your server from a phone, a desktop or a browser. Your computers connect to the same server, so the assistant can work with their files. Nothing lives with a company.</p>
      <ol class="dv-steps" data-r>
        <li><div><b>Enter your server address.</b>It is the machine that runs the server.</div></li>
        <li><div><b>Sign in or create an account.</b>Use your username and password, or an invite code to make a new account. A new account shows a recovery key once. Keep it.</div></li>
        <li><div><b>See where you are signed in.</b>Your account lists each device with its name and when it was last active. Sign one out and it has to sign in again.</div></li>
      </ol>
    </div>
    <div class="dv-stage" data-r>
      <ul class="dv-map">
        <li class="dv-node"><span class="icon" aria-hidden="true">{phone}</span><b>Phone</b><span class="s">The Android app</span></li>
        <li class="dv-join" aria-hidden="true"><i></i><i></i></li>
        <li class="dv-node dv-core"><span class="icon" aria-hidden="true">{server}</span><b>Your server</b><span class="s">One account: memory, plan, lists</span></li>
        <li class="dv-join" aria-hidden="true"><i></i><i></i></li>
        <li class="dv-node"><span class="icon" aria-hidden="true">{monitor}</span><b>Computer</b><span class="s">Files you allow, through agent-node</span></li>
      </ul>
      <figure class="dv-panel">
        <figcaption class="dv-cap">Your devices. Sample data.</figcaption>
        <ul class="dv-list">
          <li><span class="dv-chip on" aria-hidden="true">{phone}</span><div><div class="dv-t">pixel <span class="dv-here">This device</span></div><div class="dv-s"><span class="dv-on">Active now</span></div></div></li>
          <li><span class="dv-chip" aria-hidden="true">{monitor}</span><div><div class="dv-t">laptop</div><div class="dv-s">Last active 2 h ago</div></div><span class="dv-revoke">Sign out</span></li>
          <li><span class="dv-chip" aria-hidden="true">{globe}</span><div><div class="dv-t">Work browser</div><div class="dv-s">Last active yesterday</div></div><span class="dv-revoke">Sign out</span></li>
        </ul>
      </figure>
    </div>
  </div>
</section>
"##,
        phone = icon(icons, "smartphone"),
        server = icon(icons, "server"),
        monitor = icon(icons, "monitor"),
        globe = icon(icons, "globe"),
    ));

    // ---- The app: real screenshots in phone frames.
    let shown: Vec<&(&str, &str, &str)> = SCREENS.iter().filter(|(f, _, _)| has(screens, f)).collect();
    if !shown.is_empty() {
        let items: String = shown
            .iter()
            .map(|(f, cap, alt)| format!(r#"<figure class="hm-gal-item">{}<figcaption>{cap}</figcaption></figure>"#, phone(&shot(f, alt, "lazy"), "")))
            .collect();
        s.push_str(&format!(
            r##"<section class="hm-sec hm-app-sec" id="app" aria-labelledby="hm-app-title">
  <div class="hm-wrap hm-gal-head">
    <div>
      <p class="hm-kicker" data-r>The app</p>
      <h2 class="hm-h2" id="hm-app-title" data-r>Calm, quick and personal.</h2>
      <p class="hm-sub" data-r>Four tabs: Today, Plan, Assistant and Settings. Light or dark, it follows your phone. Screenshots of the app with sample data.</p>
    </div>
    <div class="hm-gal-btns"><button class="hm-round" type="button" data-gal="-1" aria-label="Previous screens">{left}</button><button class="hm-round" type="button" data-gal="1" aria-label="Next screens">{right}</button></div>
  </div>
  <div class="hm-gallery" tabindex="0" role="region" aria-label="App screens">{items}</div>
</section>
"##,
            left = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m15 18-6-6 6-6"/></svg>"#,
            right = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m9 18 6-6-6-6"/></svg>"#,
        ));
    }

    // ---- Run it yourself. The commands type themselves in (CSS), and stay plain text for copying.
    let cmds = [
        format!("git clone {REPO_URL}.git"),
        "cd AssistX/server".to_string(),
        "cargo test -j1".to_string(),
        "AGENT_MODEL_BASE_URL=http://127.0.0.1:11434/v1 \\".to_string(),
        "  AGENT_MODEL_NAME=llama3.1 cargo run -j1".to_string(),
    ];
    // Each line types in after the one before: `--t` is when it starts, `--d` how long it takes.
    let mut t = 300;
    let code: String = cmds
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let n = c.chars().count().max(1);
            let d = n as u32 * 12;
            let line = format!(
                r#"<span class="hm-tl{}" style="--n:{n};--t:{t}ms;--d:{d}ms">{}</span>"#,
                if i == 4 { " cont" } else if i == 3 { " gap" } else { "" },
                esc(c)
            );
            t += d + 160;
            line
        })
        .collect::<Vec<_>>()
        .join("\n");
    s.push_str(&format!(
        r##"<section class="hm-sec hm-run" id="run" aria-labelledby="hm-run-title">
  <div class="hm-wrap hm-split">
    <div class="hm-split-copy">
      <p class="hm-kicker" data-r>Self-hosting</p>
      <h2 class="hm-h2" id="hm-run-title" data-r>Run it yourself.</h2>
      <p class="hm-sub" data-r>The server is one Rust program and one encrypted database file, so a small home server is enough. It works with a local model through Ollama or with a cloud model. Any model works if it can call tools and read 32k tokens.</p>
      <p class="hm-sub" data-r>The tests need no API key: they run whole conversations against a mock model. Then open the app, enter your server address, and sign in or create an account.</p>
      <p class="hm-links hm-links-col" data-r><a href="getting-started/run-server.html">Run the server {arrow}</a><a href="getting-started/run-android.html">Run the Android app {arrow}</a></p>
    </div>
    <div class="hm-term" data-term data-r>
      <div class="hm-term-bar" aria-hidden="true"><span>~/AssistX</span></div>
      <div class="codewrap"><pre class="hm-code" tabindex="0" role="region" aria-label="Commands to run the server"><code>{code}</code></pre></div>
    </div>
  </div>
</section>
"##
    ));

    // ---- Built in the open: GitHub activity.
    s.push_str(r##"<section class="hm-sec hm-oss" id="dev" aria-labelledby="hm-open-title"><div class="hm-wrap">"##);
    s.push_str(r#"<p class="hm-kicker" data-r>Open source</p><h2 class="hm-h2" id="hm-open-title" data-r>Built in the open.</h2><p class="hm-sub" data-r>Every change goes in by pull request, and merged changes ship to everyone from the production branch. The code, the docs and the design rules are all in one repository.</p>"#);
    let tools: usize = plugins.iter().map(|p| p.tools.len()).sum();
    s.push_str(&format!(
        r#"<dl class="hm-stats" data-r><div><dt>Latest release</dt><dd>{}</dd></div><div><dt>Plugin tools</dt><dd>{}</dd></div><div><dt>Licence</dt><dd>Apache 2.0</dd></div><div><dt>Written in</dt><dd>Rust, Kotlin</dd></div></dl>"#,
        latest.map(|r| esc(&r.tag)).unwrap_or_else(|| "Soon".to_string()),
        if tools == 0 { "None yet".to_string() } else { tools.to_string() },
    ));
    s.push_str(r#"<div class="hm-community">"#);

    // Contributors
    s.push_str(r#"<div class="hm-panel hm-board" data-r><h3>Contributors</h3>"#);
    if gh.contributors.is_empty() {
        s.push_str(r#"<p class="hm-empty">No contributors loaded yet.</p>"#);
    } else {
        s.push_str(r#"<ol class="hm-leader">"#);
        for c in gh.contributors.iter().take(10) {
            // A letter, not the GitHub avatar: no request leaves the page.
            let avatar = format!(r#"<span class="hm-av" aria-hidden="true">{}</span>"#, esc(&c.login.chars().next().unwrap_or('?').to_uppercase().to_string()));
            s.push_str(&format!(
                r#"<li class="hm-lrow">{avatar}<a href="{}" target="_blank" rel="noopener noreferrer">{}</a><span class="hm-cnt">{} {}</span></li>"#,
                esc(&c.url),
                esc(&c.login),
                c.commits,
                if c.commits == 1 { "commit" } else { "commits" }
            ));
        }
        s.push_str("</ol>");
    }
    s.push_str(&format!(
        r#"<a class="hm-more" href="{REPO_URL}/blob/production/docs/contributing/README.md" target="_blank" rel="noopener noreferrer">How to contribute</a></div>"#
    ));

    // Releases
    s.push_str(r#"<div class="hm-panel" data-r><h3>Releases</h3>"#);
    if gh.releases.is_empty() {
        s.push_str(r#"<p class="hm-empty">No releases yet. The first one ships from the <code>production</code> branch.</p>"#);
    } else {
        s.push_str(r#"<ul class="hm-log">"#);
        for r in gh.releases.iter().take(5) {
            let notes: String = r.notes.iter().take(1).map(|n| format!("<li>{}</li>", esc(&plain_note(n)))).collect();
            let title = if r.name.is_empty() { &r.tag } else { &r.name };
            s.push_str(&format!(
                r#"<li><a class="hm-lt" href="{}" target="_blank" rel="noopener noreferrer"><span class="hm-tag">{}</span>{}</a><span class="hm-date">{}</span>{}</li>"#,
                esc(&r.url),
                esc(&r.tag),
                esc(title),
                esc(&r.date),
                if notes.is_empty() { String::new() } else { format!(r#"<ul class="hm-notes">{notes}</ul>"#) }
            ));
        }
        s.push_str("</ul>");
    }
    s.push_str(&format!(r#"<a class="hm-more" href="{REPO_URL}/releases" target="_blank" rel="noopener noreferrer">All releases</a></div>"#));

    // Pull requests
    s.push_str(r#"<div class="hm-panel" data-r><h3>Pull requests</h3>"#);
    if gh.pulls.is_empty() {
        s.push_str(r#"<p class="hm-empty">No pull requests yet.</p>"#);
    } else {
        s.push_str(r#"<ul class="hm-log">"#);
        for p in gh.pulls.iter().take(8) {
            let st = match p.state.as_str() {
                "merged" | "open" | "closed" => p.state.as_str(),
                _ => "open",
            };
            s.push_str(&format!(
                r#"<li><a class="hm-lt" href="{}" target="_blank" rel="noopener noreferrer"><span class="hm-state hm-{st}">{st}</span>{}</a><span class="hm-date">#{} · {} · {}</span></li>"#,
                esc(&p.url),
                esc(&p.title),
                p.number,
                esc(&p.user),
                esc(&p.date)
            ));
        }
        s.push_str("</ul>");
    }
    s.push_str(&format!(r#"<a class="hm-more" href="{REPO_URL}/pulls" target="_blank" rel="noopener noreferrer">All pull requests</a></div>"#));

    // Recent commits
    s.push_str(r#"<div class="hm-panel" data-r><h3>Recent commits</h3>"#);
    if gh.commits.is_empty() {
        s.push_str(r#"<p class="hm-empty">No commits loaded yet.</p>"#);
    } else {
        s.push_str(r#"<ul class="hm-log">"#);
        for c in gh.commits.iter().take(6) {
            s.push_str(&format!(
                r#"<li><a class="hm-lt" href="{}" target="_blank" rel="noopener noreferrer"><code class="hm-sha">{}</code>{}</a><span class="hm-date">{} · {}</span></li>"#,
                esc(&c.url),
                esc(&c.sha),
                esc(&c.message),
                esc(&c.author),
                esc(&c.date)
            ));
        }
        s.push_str("</ul>");
    }
    s.push_str(&format!(r#"<a class="hm-more" href="{REPO_URL}/commits" target="_blank" rel="noopener noreferrer">All commits</a></div>"#));

    s.push_str("</div>");
    if !gh.fetched_at.is_empty() {
        s.push_str(&format!(r#"<p class="hm-fetched">GitHub data from {}.</p>"#, esc(&gh.fetched_at)));
    }
    s.push_str("</div></section>");

    // ---- The last word.
    s.push_str(&format!(
        r##"<section class="hm-close" id="get" aria-labelledby="hm-close-title">
  <svg class="hm-rings" viewBox="0 0 1000 1000" aria-hidden="true" focusable="false"><circle cx="500" cy="500" r="150"/><circle cx="500" cy="500" r="236"/><circle cx="500" cy="500" r="330"/><circle cx="500" cy="500" r="430"/></svg>
  <div class="hm-wrap">
    <h2 class="hm-display hm-close-title" id="hm-close-title" data-r>Bring your assistant home.</h2>
    <p class="hm-lede" data-r>Download the app, enter your server address, and sign in. Your memory, your plans and your model stay on a machine you own.</p>
    <div class="hm-ctas" data-r>
      <a class="hm-btn hm-primary" href="{dl}" target="_blank" rel="noopener noreferrer">Download for Android</a>
      <a class="hm-btn hm-ghost" href="{REPO_URL}" target="_blank" rel="noopener noreferrer">{gh_cta} View on GitHub</a>
    </div>
    <p class="hm-meta" data-r>{note}</p>
  </div>
</section>
"##,
        note = download_note,
        gh_cta = gh_mark("cta"),
    ));

    // ---- Footer
    s.push_str(&format!(
        r##"</main>
<footer class="hm-foot"><div class="hm-wrap hm-foot-in"><span class="hm-foot-brand">{mark}AssistX</span><nav aria-label="Footer"><a href="docs.html">Docs</a><a href="roadmap/index.html">Roadmap</a><a href="market/index.html">Skills</a><a href="security/reporting.html">Report a security problem</a><a href="{REPO_URL}" target="_blank" rel="noopener noreferrer">{gh_foot} GitHub</a></nav><p class="hm-foot-note">Open source under Apache 2.0. Your data stays on your server.</p></div></footer>
<script src="assets/app.js" defer></script>
<script src="assets/home.js" defer></script>
</body>
</html>
"##,
        gh_foot = gh_mark("foot"),
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{parse, Data};

    fn all_screens() -> Vec<String> {
        ["server", "home", "devices", "calendar", "alarms", "list", "chat", "settings"].iter().map(|n| format!("{n}.png")).collect()
    }

    fn sample_plugins() -> Vec<Plugin> {
        vec![
            parse_plugin("id: lists\nsummary: The user's lists.\ntools:\n  - name: add_items\n    tags: [writes]\n    autonomy: auto\n  - name: undo_add_items\n    autonomy: auto\n  - name: delete_list\n    tags: [writes, deletes]\n    autonomy: ask\n").unwrap(),
            parse_plugin("id: email\nsummary: Your <mail>.\ntools:\n  - name: send\n    autonomy: ask   # always a card\n").unwrap(),
        ]
    }

    #[test]
    fn empty_data_shows_empty_states_and_nav() {
        let p = page(&Data::default(), &[], &HashMap::new(), &[]);
        assert!(p.contains(">Home</a>") && p.contains(">Docs</a>") && p.contains("<span>GitHub</span>"));
        assert!(p.contains("No releases yet") && p.contains("No pull requests yet"));
        assert!(p.contains("https://github.com/Zack-XS/AssistX/releases"), "download falls back to releases");
        assert!(p.contains("hm-code") && !p.contains("hm-shot"), "no screens, no frames");
        assert!(!p.contains("hm-gallery"), "no screens, no gallery");
        assert!(p.contains("Plugins today."), "no plugins, no count");
    }

    #[test]
    fn filled_data_shows_leaderboard_logs_and_apk() {
        let d = parse(r#"{"contributors":[{"login":"a","avatar":"https://avatars.githubusercontent.com/u/1?v=4","url":"https://github.com/a","commits":4},{"login":"b<x>","avatar":"","url":"https://github.com/b","commits":1}],
          "releases":[{"tag":"v2","name":"","date":"2026-11-20","url":"https://github.com/r/v2","body":"- One","apk":"https://github.com/r/app.apk"}],
          "pulls":[{"number":7,"title":"fix: y","state":"merged","user":"a","date":"2026-11-21","url":"https://github.com/p/7"}],
          "commits":[]}"#);
        let p = page(&d, &["chat.png".into(), "home.png".into()], &HashMap::new(), &[]);
        assert!(p.contains("4 commits") && p.contains("1 commit<"));
        assert!(p.contains("b&lt;x&gt;"), "escaped");
        assert!(p.contains("https://github.com/r/app.apk") && p.contains("Android · v2"));
        assert!(p.contains("hm-merged") && p.contains("#7"));
        assert!(p.contains("<dt>Latest release</dt><dd>v2</dd>") && p.contains("<dt>Plugin tools</dt><dd>None yet</dd>"));
        assert!(p.contains("assets/screens/light/chat.png") && p.contains("assets/screens/dark/home.png"));
        assert!(!p.contains("calendar.png"), "missing screens are skipped");
    }

    #[test]
    fn app_gallery_shows_today_devices_plan_assistant_settings_and_the_server_choice() {
        let p = page(&Data::default(), &all_screens(), &HashMap::new(), &[]);
        for cap in ["Choose your server", "Today", "Your devices", "Plan", "Alarms", "Lists", "Assistant", "Settings"] {
            assert!(p.contains(&format!("<figcaption>{cap}</figcaption>")), "{cap}");
        }
        assert!(!p.contains("<figcaption>Home</figcaption>"), "the app calls it Today");
        assert_eq!(p.matches(r#"class="hm-gal-item""#).count(), 8);
    }

    #[test]
    fn page_loads_nothing_from_another_host() {
        // Even when the data carries avatar URLs, a contributor is a letter, not a request.
        let d = parse(r#"{"contributors":[{"login":"a","avatar":"https://avatars.githubusercontent.com/u/1?v=4","url":"https://github.com/a","commits":4}]}"#);
        let p = page(&d, &all_screens(), &HashMap::new(), &sample_plugins());
        assert!(p.contains("hm-av") && !p.contains("avatars.githubusercontent.com"));
        assert_eq!(crate::util::external_loads(&p), Vec::<String>::new());
        assert_eq!(crate::util::external_loads(CSS), Vec::<String>::new());
        assert!(p.contains("https://github.com/a"), "links to GitHub stay");
        assert!(p.contains(r#"href="assets/home.css""#) && p.contains(r#"src="assets/home.js""#));
    }

    #[test]
    fn tells_the_cross_device_story_without_an_access_code() {
        let p = page(&Data::default(), &[], &HashMap::new(), &[]);
        assert!(p.contains("One account on every device"));
        assert!(p.contains("Phone") && p.contains("Your server") && p.contains("Computer"));
        assert!(p.contains("Your devices") && p.contains("Sign out"), "the real devices list");
        assert!(p.contains("invite code"));
        assert!(p.contains("Enter your server address") && p.contains("username and password"));
        let low = p.to_lowercase();
        assert!(!low.contains("access code"), "the sign-in flow has no access code step");
        assert!(!low.contains("token create client phone"), "the old phone token command is gone");
    }

    #[test]
    fn hero_chat_works_without_scripts_and_carries_every_scene() {
        let p = page(&Data::default(), &[], &HashMap::new(), &[]);
        // Without a script the phone shows where the first chat ends, with its server events.
        assert!(p.contains(r#"<div class="hm-c-me">What does my day look like?</div>"#));
        assert!(p.contains("12:00 Brunch with Mia at Cafe Lune"));
        assert!(p.contains(r#"<span class="hm-s-k">tool.started</span><span class="hm-s-d">calendar.list_events</span>"#));
        // The script gets every scene from the template, one pick per scene.
        assert_eq!(p.matches(r#"class="hm-scene""#).count(), SCENES.len());
        assert_eq!(p.matches(r#"class="hm-pick""#).count(), SCENES.len());
        assert!(p.contains(r#"data-say="ask" data-tool="email.send" data-risk="medium""#), "the approval scene");
    }

    #[test]
    fn the_day_lists_every_moment_in_order_with_a_marker_each() {
        let p = page(&Data::default(), &[], &HashMap::new(), &[]);
        let mut last = 0;
        for m in MOMENTS {
            let at = p.find(&format!(r#"<li class="hm-moment" data-at="{}">"#, m.at)).expect("moment in the list");
            assert!(at > last, "{} in order", m.title);
            last = at;
            assert!(p.contains(&format!(r#"class="hm-d-mk" data-at="{}""#, m.at)), "marker for {}", m.title);
            assert!(m.at > DAY_FROM && m.at < DAY_TO, "{} inside the day", m.title);
        }
        assert!(p.contains("Leave in 10 min for Brunch with Mia (25 min drive)"), "the real leave-now wording");
        assert!(p.contains("A sample day"), "sample data says so");
    }

    #[test]
    fn plugins_come_from_their_manifests() {
        let pl = sample_plugins();
        assert_eq!(pl[0].id, "lists");
        let names: Vec<&str> = pl[0].tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["add_items", "delete_list"], "undo tools are left out");
        assert!(!pl[0].tools[0].asks && pl[0].tools[1].asks);
        assert!(pl[1].tools[0].asks, "a comment after the value is ignored");
        let p = page(&Data::default(), &[], &HashMap::new(), &pl);
        assert!(p.contains("2 plugins today."));
        assert!(p.contains("<dt>Plugin tools</dt><dd>3</dd>"), "undo tools are not counted");
        assert!(p.contains(r#"<li class="hm-chip asks"><b>email</b><span>.send</span><em>asks</em></li>"#));
        assert!(p.contains("<li><b>email</b>: Your &lt;mail&gt;.</li>"), "summaries are escaped");
        // Each row is there twice so it can loop without a gap.
        assert_eq!(p.matches(r#"<b>lists</b><span>.add_items</span>"#).count(), 2);
    }

    #[test]
    fn a_plugin_that_asks_always_shows_one_asking_tool() {
        let mut text = String::from("id: big\ntools:\n");
        for i in 0..8 {
            text.push_str(&format!("  - name: t{i}\n    autonomy: auto\n"));
        }
        text.push_str("  - name: risky\n    autonomy: ask\n");
        let p = parse_plugin(&text).unwrap();
        let picked: Vec<&str> = pick_tools(&p, 6).iter().map(|t| t.name.as_str()).collect();
        assert_eq!(picked.len(), 6);
        assert_eq!(picked.last(), Some(&"risky"));
        assert!(parse_plugin("summary: no id\n").is_none());
    }

    #[test]
    fn reads_the_real_plugin_folder() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/plugins");
        let pl = read_plugins(&dir);
        assert!(pl.len() >= 10, "found {}", pl.len());
        let email = pl.iter().find(|p| p.id == "email").expect("email plugin");
        assert!(email.tools.iter().any(|t| t.name == "send" && t.asks), "sending mail asks first");
        assert!(pl.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
    }

    #[test]
    fn the_github_mark_is_cut_from_the_real_mark() {
        // GitHub's own mark: one path, a circle with the cat cut out.
        const MARK: &str = r#"<path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/>"#;
        let mark = MARK.trim_start_matches(r#"<path d=""#).trim_end_matches(r#""/>"#);
        let d: Vec<&str> = GH_SVG.split(r#" d=""#).skip(1).map(|s| s.split('"').next().unwrap()).collect();
        let [disc, body, tail] = d[..] else { panic!("the mark has a circle, a body and a tail") };
        let (left, right) = disc.split_once("H10.55").unwrap();
        assert!(mark.starts_with(left) && mark.ends_with(right), "the circle is the mark's own edge");
        // Put the leg, the tail and the rest of the body back together: it must be the mark's cat, unchanged.
        let (leg, rest) = body.strip_prefix("M5.47 15.59c").unwrap().strip_suffix("V17H5.47z").unwrap().split_once("l.04-1.12c").unwrap();
        let tail = tail.strip_prefix("M6.01 13.72c").unwrap().strip_suffix("H7v1.12z").unwrap();
        assert!(mark.contains(&format!("5.47 7.59{leg}{tail}{rest}A8.013")), "body and tail are the mark's own curves");
    }

    #[test]
    fn every_github_mark_has_its_own_mask_and_tail() {
        let p = page(&Data::default(), &[], &HashMap::new(), &[]);
        for id in ["nav", "cta", "foot"] {
            assert_eq!(p.matches(&format!(r#"<mask id="ax-gh-{id}">"#)).count(), 1, "{id} mask made once");
            assert_eq!(p.matches(&format!("url(#ax-gh-{id})")).count(), 1, "{id} mask used once");
        }
        assert_eq!(p.matches(r#"class="gh-tail""#).count(), 3);
        assert!(crate::theme::MAIN_CSS.contains("a:hover .gh-tail"), "the docs pages get the wag too");
    }

    #[test]
    fn release_notes_show_plain_text() {
        assert_eq!(plain_note("See [Run the server](https://x.y/z.md) now"), "See Run the server now");
        assert_eq!(plain_note("Use `cargo test` [not a link"), "Use cargo test [not a link");
        assert_eq!(plain_note("plain"), "plain");
    }
}
