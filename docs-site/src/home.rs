//! The AssistX home page (`out/index.html`): top nav (Home, Docs, GitHub),
//! a short intro with the download button, real app screenshots, what it does,
//! how to run it, and contributors, releases, pull requests and commits.
//!
//! Screenshots live in `docs-site/assets/screens/light/` and `dark/`, with the
//! same file names. See the README for how to retake them.

use crate::github::{Data, REPO_URL};

pub const GH_MARK: &str = r#"<svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true" fill="currentColor"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg>"#;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn icon(icons: &std::collections::HashMap<String, String>, name: &str) -> String {
    icons.get(name).cloned().unwrap_or_default()
}

/// `screens`: file names found in assets/screens (already copied to out/assets/screens).
pub fn page(gh: &Data, screens: &[String], icons: &std::collections::HashMap<String, String>) -> String {
    let latest = gh.releases.first();
    let download_url = latest
        .and_then(|r| r.apk.clone())
        .unwrap_or_else(|| format!("{REPO_URL}/releases"));
    let download_note = match latest {
        Some(r) if r.apk.is_some() => format!("Android · {}", esc(&r.tag)),
        Some(r) => format!("Latest: {}", esc(&r.tag)),
        None => "Android · from GitHub".to_string(),
    };

    let mut s = String::new();
    s.push_str(&format!(
        r##"<!doctype html>
<html lang="en" data-root="">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="AssistX: a personal assistant that runs on your own server.">
<title>AssistX</title>
<meta name="theme-color" content="#FAFAFA" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#000000" media="(prefers-color-scheme: dark)">
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Ccircle cx='16' cy='16' r='12' fill='%23888'/%3E%3C/svg%3E">
<meta name="color-scheme" content="light dark">
<link rel="stylesheet" href="assets/tokens.css">
<link rel="stylesheet" href="assets/main.css">
{boot}
</head>
<body class="hm">
<a class="skip" href="#top">Skip to content</a>
{nav}
<main id="top" tabindex="-1">
"##,
        boot = crate::template::THEME_BOOT,
        nav = crate::template::site_nav("", "home", &icon(icons, "sun"), &icon(icons, "moon"), None),
    ));

    // Hero: a plain line, two buttons, and two real screens.
    let duo: String = ["home.png", "chat.png"]
        .iter()
        .filter(|f| has(screens, f))
        .map(|f| {
            let alt = if *f == "home.png" {
                "The Today screen with what is coming up"
            } else {
                "The Assistant screen answering a question about the day"
            };
            shot(f, alt, "eager")
        })
        .collect();
    s.push_str(&format!(
        r##"<section class="hm-hero">
  <div class="hm-hero-text">
    <h1>A personal assistant that runs on your own server.</h1>
    <p class="hm-lede">AssistX keeps your calendar, alarms, lists and notes. You can ask it to change them, and it remembers what you tell it. You pick the model and keep the data.</p>
    <div class="hm-ctas">
      <a class="hm-btn hm-primary" href="{dl}" target="_blank" rel="noopener noreferrer">Download for Android</a>
      <a class="hm-btn hm-secondary" href="docs.html">Read the docs</a>
    </div>
    <p class="hm-kicker">{note} · Open source</p>
  </div>
  {art}
</section>
"##,
        dl = esc(&download_url),
        note = download_note,
        art = if duo.is_empty() { String::new() } else { format!(r#"<div class="hm-duo">{duo}</div>"#) },
    ));

    // Screens: real screenshots of the app page, in a fixed order.
    let shown: Vec<&(&str, &str, &str)> = SCREENS.iter().filter(|(f, _, _)| has(screens, f)).collect();
    if !shown.is_empty() {
        s.push_str(r#"<section class="hm-sec"><h2>The app</h2><div class="hm-screens">"#);
        for (f, cap, alt) in shown {
            s.push_str(&format!(r#"<figure>{}<figcaption>{cap}</figcaption></figure>"#, shot(f, alt, "lazy")));
        }
        s.push_str(r#"</div><p class="hm-note">Screenshots of the app with sample data.</p></section>"#);
    }

    // One account, every device. Every claim here is in docs/architecture/accounts.md,
    // computers.md or the Settings, Devices and tokens page of the app.
    s.push_str(&format!(
        r##"<section class="hm-sec hm-devices" id="devices">
  <div class="dv-copy">
    <h2>One account on every device.</h2>
    <p class="hm-lede">You sign in to your account on your server from a phone, a desktop or a browser. Your computers connect to the same server, so the assistant can work with their files. Nothing lives with a company.</p>
    <ol class="dv-steps">
      <li><div><b>Enter your server address.</b>It is the machine that runs the server.</div></li>
      <li><div><b>Sign in or create an account.</b>Use your username and password, or an invite code to make a new account. A new account shows a recovery key once. Keep it.</div></li>
      <li><div><b>See where you are signed in.</b>Your account lists each device with its name and when it was last active. Sign one out and it has to sign in again.</div></li>
    </ol>
  </div>
  <div class="dv-stage">
    <ul class="dv-map">
      <li class="dv-node"><span class="icon" aria-hidden="true">{phone}</span><b>Phone</b><span class="s">The Android app</span></li>
      <li class="dv-join" aria-hidden="true"></li>
      <li class="dv-node dv-core"><span class="icon" aria-hidden="true">{server}</span><b>Your server</b><span class="s">One account: memory, plan, lists</span></li>
      <li class="dv-join" aria-hidden="true"></li>
      <li class="dv-node"><span class="icon" aria-hidden="true">{monitor}</span><b>Computer</b><span class="s">Files you allow, through agent-node</span></li>
    </ul>
    <figure class="dv-panel">
      <figcaption class="dv-cap">Your devices. Sample data.</figcaption>
      <ul class="dv-list">
        <li><span class="dv-chip on" aria-hidden="true">{phone}</span><div><div class="dv-t">pixel <span class="dv-here">This device</span></div><div class="dv-s">Active now</div></div></li>
        <li><span class="dv-chip" aria-hidden="true">{monitor}</span><div><div class="dv-t">laptop</div><div class="dv-s">Last active 2 h ago</div></div><span class="dv-revoke">Sign out</span></li>
        <li><span class="dv-chip" aria-hidden="true">{globe}</span><div><div class="dv-t">Work browser</div><div class="dv-s">Last active yesterday</div></div><span class="dv-revoke">Sign out</span></li>
      </ul>
    </figure>
  </div>
</section>
"##,
        phone = icon(icons, "smartphone"),
        server = icon(icons, "server"),
        monitor = icon(icons, "monitor"),
        globe = icon(icons, "globe"),
    ));

    // What it does: six plain rows with a small icon.
    s.push_str(r#"<section class="hm-sec"><h2>What it does</h2><ul class="hm-does">"#);
    for (ic, head, line) in [
        ("brain", "Remembers", "Remembers what you tell it. You can read, edit or delete anything it keeps."),
        ("calendar-check", "Does the daily things", "Handles your calendar, alarms, lists, mail, music and files."),
        ("bell", "Starts on its own", "Sends a daily report and reminds you by time or by place."),
        ("puzzle", "Learns new skills", "Can write new plugins for itself, after you say yes."),
        ("shield-check", "Asks first", "Asks before doing anything risky, and logs every action."),
        ("server", "Stays yours", "Runs on your server with any model. The database is encrypted."),
    ] {
        s.push_str(&format!(
            r#"<li><span class="icon" aria-hidden="true">{}</span><div><b>{head}</b><p>{line}</p></div></li>"#,
            icon(icons, ic)
        ));
    }
    s.push_str("</ul></section>");

    // Run it yourself: a plain code block.
    s.push_str(&format!(
        r##"<section class="hm-sec hm-split">
  <div><h2>Run it yourself</h2><p class="hm-lede">The server is one Rust program and one encrypted database file. It works with a local model through Ollama or with a cloud model. The tests need no API key.</p>
  <p class="hm-lede hm-then">Then open the app, enter your server address, and sign in or create an account.</p>
  <p class="hm-links"><a href="getting-started/run-server.html">Run the server {arrow}</a><a href="getting-started/run-android.html">Run the Android app {arrow}</a></p></div>
  <div class="codewrap"><pre class="hm-code"><code>git clone {REPO_URL}.git
cd AssistX/server
cargo test -j1

AGENT_MODEL_BASE_URL=http://127.0.0.1:11434/v1 \
  AGENT_MODEL_NAME=llama3.1 cargo run -j1</code></pre></div>
</section>
"##,
        arrow = format!(r#"<span class="icon" aria-hidden="true">{}</span>"#, icon(icons, "arrow-right")),
    ));

    // Community: leaderboard + logs
    s.push_str(r#"<section class="hm-sec"><h2>Development</h2><div class="hm-community">"#);

    // Leaderboard
    s.push_str(r#"<div class="hm-panel hm-board"><h3>Contributors</h3>"#);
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
    s.push_str(r#"<div class="hm-panel"><h3>Releases</h3>"#);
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
    s.push_str(r#"<div class="hm-panel"><h3>Pull requests</h3>"#);
    if gh.pulls.is_empty() {
        s.push_str(r#"<p class="hm-empty">No pull requests yet.</p>"#);
    } else {
        s.push_str(r#"<ul class="hm-log">"#);
        for p in gh.pulls.iter().take(8) {
            let st = match p.state.as_str() { "merged" | "open" | "closed" => p.state.as_str(), _ => "open" };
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

    // Recent pushes
    s.push_str(r#"<div class="hm-panel"><h3>Recent commits</h3>"#);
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
    s.push_str("</section>");

    // Footer
    s.push_str(&format!(
        r##"</main>
<footer class="hm-foot"><span>AssistX</span><a href="docs.html">Docs</a><a href="roadmap/index.html">Roadmap</a><a href="security/reporting.html">Report a security problem</a><a href="{REPO_URL}" target="_blank" rel="noopener noreferrer">{GH_MARK} GitHub</a></footer>
<script src="assets/app.js" defer></script>
</body>
</html>
"##
    ));
    s
}

/// The screens shown under "The app": file, caption, alt text.
const SCREENS: &[(&str, &str, &str)] = &[
    ("server.png", "Choose your server", "Choose your server: recent servers and servers found on the network"),
    ("home.png", "Today", "Today screen with the day's events and a reminder"),
    ("devices.png", "Your devices", "Your devices card on Today, with this phone and two other devices you can sign out"),
    ("calendar.png", "Plan", "Plan screen with the month calendar and today's events"),
    ("alarms.png", "Alarms", "Alarms screen with the next alarm and the weekly alarms"),
    ("list.png", "Lists", "A shopping list with two items done"),
    ("chat.png", "Assistant", "Assistant screen answering a question about the day"),
    ("settings.png", "Settings", "Settings screen with the assistant switch and the list of settings"),
];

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

fn has(screens: &[String], f: &str) -> bool {
    screens.iter().any(|s| s == f)
}

/// One screenshot in a plain rounded frame. Both the light and the dark file
/// are in the page; CSS shows the one that matches the site theme.
fn shot(f: &str, alt: &str, loading: &str) -> String {
    format!(
        r#"<div class="hm-shot"><img class="for-light" src="assets/screens/light/{f}" alt="{alt}" width="390" height="844" loading="{loading}"><img class="for-dark" src="assets/screens/dark/{f}" alt="{alt}" width="390" height="844" loading="lazy"></div>"#,
        f = esc(f),
        alt = esc(alt),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{parse, Data};
    use std::collections::HashMap;

    #[test]
    fn empty_data_shows_empty_states_and_nav() {
        let p = page(&Data::default(), &[], &HashMap::new());
        assert!(p.contains(">Home</a>") && p.contains(">Docs</a>") && p.contains("<span>GitHub</span>"));
        assert!(p.contains("No releases yet") && p.contains("No pull requests yet"));
        assert!(p.contains("https://github.com/Zack-XS/AssistX/releases"), "download falls back to releases");
        assert!(p.contains("hm-code") && !p.contains("hm-shot"), "no screens, no frames");
    }

    #[test]
    fn filled_data_shows_leaderboard_logs_and_apk() {
        let d = parse(r#"{"contributors":[{"login":"a","avatar":"https://avatars.githubusercontent.com/u/1?v=4","url":"https://github.com/a","commits":4},{"login":"b<x>","avatar":"","url":"https://github.com/b","commits":1}],
          "releases":[{"tag":"v2","name":"","date":"2026-11-20","url":"https://github.com/r/v2","body":"- One","apk":"https://github.com/r/app.apk"}],
          "pulls":[{"number":7,"title":"fix: y","state":"merged","user":"a","date":"2026-11-21","url":"https://github.com/p/7"}],
          "commits":[]}"#);
        let p = page(&d, &["chat.png".into(), "home.png".into()], &HashMap::new());
        assert!(p.contains("4 commits") && p.contains("1 commit<"));
        assert!(p.contains("b&lt;x&gt;"), "escaped");
        assert!(p.contains("https://github.com/r/app.apk") && p.contains("Android · v2"));
        assert!(p.contains("hm-merged") && p.contains("#7"));
        assert!(p.contains("assets/screens/light/chat.png") && p.contains("assets/screens/dark/home.png"));
        assert!(!p.contains("calendar.png"), "missing screens are skipped");
    }

    #[test]
    fn app_strip_shows_today_devices_plan_assistant_settings_and_the_server_choice() {
        let all: Vec<String> = ["server", "home", "devices", "calendar", "alarms", "list", "chat", "settings"].iter().map(|n| format!("{n}.png")).collect();
        let p = page(&Data::default(), &all, &HashMap::new());
        for cap in ["Choose your server", "Today", "Your devices", "Plan", "Alarms", "Lists", "Assistant", "Settings"] {
            assert!(p.contains(&format!("<figcaption>{cap}</figcaption>")), "{cap}");
        }
        assert!(!p.contains("<figcaption>Home</figcaption>"), "the app calls it Today");
    }

    #[test]
    fn page_loads_nothing_from_another_host() {
        // Even when the data carries avatar URLs, a contributor is a letter, not a request.
        let d = parse(r#"{"contributors":[{"login":"a","avatar":"https://avatars.githubusercontent.com/u/1?v=4","url":"https://github.com/a","commits":4}]}"#);
        let p = page(&d, &["home.png".into(), "chat.png".into(), "server.png".into()], &HashMap::new());
        assert!(p.contains("hm-av") && !p.contains("avatars.githubusercontent.com"));
        assert_eq!(crate::util::external_loads(&p), Vec::<String>::new());
        assert!(p.contains("https://github.com/a"), "links to GitHub stay");
    }

    #[test]
    fn tells_the_cross_device_story_without_an_access_code() {
        let p = page(&Data::default(), &[], &HashMap::new());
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
    fn release_notes_show_plain_text() {
        assert_eq!(plain_note("See [Run the server](https://x.y/z.md) now"), "See Run the server now");
        assert_eq!(plain_note("Use `cargo test` [not a link"), "Use cargo test [not a link");
        assert_eq!(plain_note("plain"), "plain");
    }
}
