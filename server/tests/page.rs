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
    assert_eq!(p.matches("<script").count(), 2, "only the theme boot and the main block");
    assert!(p.contains("<script id=\"theme-boot\">"));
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
        "setAutoUpdate", "setCapture", "setDevMode", "setHaptics", "setHealth", "setLocation", "setSfx", "setSpeech", "setTheme", "setWake", "setupFix",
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
fn chat_page_is_clean_and_chats_lives_in_settings() {
    let p = page();
    assert!(!p.contains("id=\"chatMenuBtn\""), "chat options button removed");
    assert!(!p.contains("id=\"hist\""), "chat history button removed");
    assert!(!p.contains("class=\"starts\""), "suggestion buttons removed");
    assert!(!p.contains("id=\"plus\""), "attach button removed");
    assert!(p.contains("[\"chat\", \"Chats\", \"Your conversations\", subHistory]"), "chats moved to Settings");
    assert!(p.contains("function sendLog()"), "send log kept in Developer settings");
}
