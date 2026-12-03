//! The app's web page (examples/dummy-client/index.html) is copied into Android assets.
//!
//! There is no browser unit-test runner in this repo. These tests cover the parts that must never
//! drift: the page parses, its script and Android copy stay identical, tokens never go to
//! localStorage, model text cannot inject HTML or non-https links, and every native bridge call
//! stays in the frozen contract.

use std::collections::BTreeSet;

fn page() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/dummy-client/index.html")).unwrap()
}

fn script(page: &str) -> &str {
    page.split_once("<script>").and_then(|(_, rest)| rest.split_once("</script>")).map(|(s, _)| s).expect("one inline script")
}

fn names_after(text: &str, prefix: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find(prefix) {
        let tail = &rest[i + prefix.len()..];
        let name: String = tail.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if !name.is_empty() { out.insert(name); }
        rest = tail;
    }
    out
}

#[test]
fn android_assets_are_the_same_page() {
    let src = page();
    let app = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../android/app/src/main/assets/index.html")).unwrap();
    assert_eq!(src, app, "copy server/examples/dummy-client/index.html into Android assets");
}

#[test]
fn page_has_one_inline_script_and_a_csp() {
    let p = page();
    assert_eq!(p.matches("<script>").count(), 1);
    // One more inline script is allowed: the tiny theme-boot snippet that sets the saved theme before first paint.
    assert_eq!(p.matches("<script").count() - p.matches("<script id=\"theme-boot\">").count(), 1, "no outside scripts");
    assert!(p.contains("http-equiv=\"Content-Security-Policy\""));
    assert!(p.contains("default-src 'none'"));
    assert!(p.contains("object-src 'none'") && p.contains("base-uri 'none'") && p.contains("form-action 'none'"));
    assert!(script(&p).contains("NA.pageReady"), "the app needs the ready call");
}

#[test]
fn page_script_has_no_dynamic_code_or_unsafe_navigation() {
    let p = page();
    let s = script(&p);
    for bad in ["eval(", "new Function", "javascript:", "<iframe", "<object", "<embed", "<script src", "import("] {
        assert!(!s.contains(bad), "found {bad}");
    }
    // innerHTML is only used on fixed strings in this file: icons, the two SVG drawings, and the
    // structural comparison. Never assign model or API data to it. Comments do not count.
    for line in s.lines().filter(|l| l.contains("innerHTML") && !l.trim_start().starts_with("//") && !l.trim_start().starts_with("/*")) {
        let t = line.trim();
        let fixed = t.starts_with("if (box.innerHTML")
            || t.starts_with("s.innerHTML = ICONS[name]")
            || t.starts_with("ring.innerHTML = '<svg")
            || t.starts_with("s.innerHTML = '<svg")
            || t.starts_with("+ '<path")
            || t.starts_with("+ '<circle")
            || t.starts_with("tick.innerHTML = '<svg");
        assert!(fixed, "innerHTML with data: {t}");
    }
    // The only links from model text are complete https URLs, checked by httpsUrl.
    assert!(s.contains("function httpsUrl(raw)"));
    assert!(s.contains("u.protocol !== \"https:\""));
    let inline = s.split("function inline(parent, text)").nth(1).unwrap_or("");
    let re_line = inline.lines().find(|l| l.contains("const re =")).unwrap_or("");
    assert!(re_line.contains("https:"));
    assert!(!re_line.contains("https?:"));
    assert!(s.contains("rel: \"noopener noreferrer\""), "links open in a new context safely");
}

#[test]
fn token_is_not_in_local_storage_and_outbox_is_the_only_message_copy() {
    let p = page();
    let s = script(&p);
    assert!(s.contains("nat.tok || sessionStorage.getItem(\"tok\")"));
    assert!(s.contains("sessionStorage.setItem(\"tok\", cfg.tok)"));
    assert!(!s.contains("localStorage.setItem(\"tok"));
    assert!(!s.contains("localStorage.setItem(\"token"));
    assert!(!s.contains("localStorage.setItem(\"srvTok"));
    assert!(s.contains("localStorage.getItem(\"outbox\")"), "offline messages keep their own id");
}

#[test]
fn page_bridge_calls_stay_inside_the_frozen_contract() {
    let p = page();
    let s = script(&p);
    let calls = names_after(s, "NA.");
    let native = names_after(s, "NativeApp.");
    let all: BTreeSet<String> = calls.union(&native).cloned().collect();
    let allowed: BTreeSet<String> = [
        "alarmStatus", "captureState", "checkUpdate", "clearConfig", "forgetDevice", "getConfig", "haptic",
        "hasDictation", "healthState", "holdEnd", "holdStart", "installUpdate", "locationState", "notifyApps",
        "notifyState", "openAlarmSettings", "openAssistantSettings", "openNotifySettings", "openOverlaySettings",
        "openUrl", "pageReady", "phoneActions", "postNotice", "readPhoto", "saveConfig", "saveDevice", "scanLan",
        "setAutoUpdate", "setCapture", "setHaptics", "setHealth", "setLocation", "setSfx", "setTheme", "setWake", "setupFix",
        "setupState", "sfx", "sfxEnabled", "shareText", "syncAlarms", "syncHealth", "syncNotify", "takeOauth", "talk", "unlockNow",
        "updateInfo", "voiceState",
    ].into_iter().map(String::from).collect();
    let extra: Vec<_> = all.difference(&allowed).collect();
    assert!(extra.is_empty(), "new bridge calls need the Android side and docs: {extra:?}");
    assert!(all.contains("pageReady"), "the app needs the ready call");
    // The documented list and the implementation both include the same methods.
    let doc_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/android/app-structure.md");
    let doc = std::fs::read_to_string(doc_path).unwrap_or_else(|_| std::fs::read_to_string("/home/main/docs/android/app-structure.md").unwrap_or_default());
    let doc_section = doc.split("**Page to app**").nth(1).and_then(|s| s.split("The page must also work").next()).unwrap_or("");
    let documented: BTreeSet<String> = doc_section.match_indices('`').filter_map(|(i, _)| {
        let rest = &doc_section[i + 1..];
        let end = rest.find('`')?;
        Some(rest[..end].to_string())
    }).collect();
    let missing: Vec<_> = allowed.difference(&documented).collect();
    assert!(missing.is_empty(), "bridge methods missing from docs: {missing:?}");
}

#[test]
fn page_uses_safe_markdown_and_https_only_links() {
    let p = page();
    let s = script(&p);
    let start = s.find("function httpsUrl(raw)").unwrap();
    let end = s[start..].find("function inline(").unwrap();
    let helper = &s[start..start + end];
    assert!(helper.contains("u.protocol !== \"https:\""));
    assert!(helper.contains("u.username || u.password"));
    // The markdown regex must not accept http:// links.
    let inline = &s[s.find("function inline(parent, text)").unwrap()..];
    let line = inline.lines().find(|l| l.contains("const re =")).unwrap_or("");
    assert!(line.contains("https:\\/\\/"));
    assert!(!line.contains("https?:"));
}

#[test]
fn page_escapes_model_text_with_text_content_only() {
    let p = page();
    let s = script(&p);
    // The h() helper builds text with textContent, never HTML. Every dynamic string goes through it.
    assert!(s.contains("e.textContent = v"));
    assert!(s.contains("document.createTextNode(t)"));
    // No auto-loading images from model text.
    assert!(!s.contains("new Image("));
    assert!(!s.contains("img.src"));
    // The page only ever uses a data: image source; there is no remote <img> tag.
    assert!(!s.contains("<img "));
}

#[test]
fn task_lists_use_a_short_title_not_the_raw_prompt() {
    let p = page();
    assert!(p.contains("function taskTitle(j)") && p.contains("function taskNote(j)"));
    assert!(!p.contains("u.j.name || u.j.text") && !p.contains("(j.name || j.text)"), "a list still shows the raw prompt");
    // The edit form still holds the full prompt.
    assert!(p.contains("text.value = j ? j.text : \"\";"));
}

#[test]
fn skill_market_screen_and_admin_list_are_in_the_page() {
    let p = page();
    let s = script(&p);
    // Settings has a Skill market page; it reads the catalog from the production branch and keeps a copy for offline.
    assert!(s.contains("\"Skill market\"") && s.contains("subMarket"));
    assert!(s.contains("Zack-XS/AssistX/production/market/") && s.contains("market.cache"));
    // A normal account asks with url + hash; the admin sees a Waiting for you list with Approve and Reject.
    assert!(s.contains("\"/v1/skills/requests\"") && s.contains("Request download") && s.contains("sha256: s.sha256"));
    assert!(s.contains("Waiting for you") && s.contains("/approve") && s.contains("/reject"));
    assert!(s.contains("\"Approve\"") && s.contains("\"Reject\""));
    // Text from the catalog and requests is shown with textContent only, never innerHTML.
    let m = s.split("async function subMarket").nth(1).and_then(|t| t.split("async function subRecipes").next()).unwrap_or("");
    assert!(!m.contains("innerHTML") && !m.contains("insertAdjacentHTML"));
    // The phone page holds no secret.
    assert!(!m.contains("Bearer ") && !m.contains("srv_"));
}

#[test]
fn page_ready_is_the_last_call_so_a_script_error_leaves_it_unsent() {
    // The app offers an update when the page never says it is ready. That only works if the call comes
    // after init and is not inside a try that wraps the whole start-up.
    let p = page();
    let s = script(&p);
    let init = s.find("(function init()").expect("init");
    let ready = s.rfind("NA.pageReady").expect("ready call");
    assert!(ready > init, "pageReady must come after init");
    assert!(s[ready..].lines().count() <= 2, "nothing runs after the ready call");
}

#[test]
fn first_run_setup_screen_is_in_the_page() {
    let p = page();
    let s = script(&p);
    assert!(s.contains("async function firstRun()") && s.contains("firstRun().finally(tourWelcome)"));
    assert!(s.contains("first-10-minutes.md") && s.contains("\"/v1/tokens\"") && s.contains("setupAsked"));
    assert!(!s.contains("localStorage.setItem(\"tok"), "the setup token is never stored");
}

#[test]
fn intelligence_page_has_the_source_picker_and_kiro_models() {
    let p = page();
    assert!(p.contains("\"/v1/models/kiro\"") && p.contains("save({ source: x.id })") && p.contains("Use default"), "source picker and Kiro model pickers");
    assert!(!p.contains("claude-opus") && !p.contains("claude-sonnet"), "Kiro model ids come from the CLI, not the page");
    assert!(p.contains("source_is_server_default") && p.contains("This is the server default"), "Kiro-boot copy");
    assert!(p.contains("is not used. A local model answers instead."), "local-only note");
}

/// The custom properties written in the first `{...}` after `marker`.
fn props_after(page: &str, marker: &str) -> std::collections::BTreeMap<String, String> {
    let rest = &page[page.find(marker).unwrap_or_else(|| panic!("missing block {marker}")) + marker.len()..];
    let body = &rest[..rest.find('}').unwrap()];
    format!("{}{}", marker.rsplit('{').next().unwrap(), body)
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .filter(|(k, _)| k.trim().starts_with("--"))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

#[test]
fn dark_colours_match_in_the_theme_block_and_the_no_script_copy() {
    let p = page();
    let mut dark = props_after(&p, "html[data-resolved=dark]{--page");
    dark.extend(props_after(&p, "html[data-resolved=dark]{color-scheme:dark;--on-bad"));
    let nojs = props_after(&p, "html:not([data-resolved]){color-scheme:dark;--page");
    assert_eq!(dark, nojs, "the no-script dark set drifted from the dark set");
    assert_eq!(
        props_after(&p, "html[data-resolved=dark]{--line:#8f8f8f"),
        props_after(&p, "html:not([data-resolved]){--line:#8f8f8f"),
        "the high-contrast dark sets drifted"
    );
}

#[test]
fn chat_model_picker_is_hidden_for_a_fixed_model() {
    let p = page();
    let f = &p[p.find("async function fillChatModel()").expect("fillChatModel")..];
    let f = &f[..f.find("async function newThread()").unwrap()];
    assert!(f.contains(r#"!String(m.mode).startsWith("auto")"#) && f.contains(r#"["kiro"].includes(m.mode)"#), "fixed = not auto, not a connection");
    assert!(f.contains("|| fixed) { sel.hidden = true;"), "a fixed model hides the picker");
}
