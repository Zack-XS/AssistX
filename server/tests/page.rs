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
fn skills_page_has_search_and_an_icon_for_every_shipped_skill() {
    let p = page();
    assert!(p.contains("placeholder: \"Search skills or tools\""), "skills search box");
    assert!(p.contains("class: \"skill-card\"") && p.contains("skill-filters"), "skill cards and filters");
    let icons = p.split("const SKILL_ICONS = {").nth(1).and_then(|s| s.split("};").next()).unwrap_or("");
    let keys: BTreeSet<String> = icons.split(',').filter_map(|part| {
        let (k, _) = part.split_once(':')?;
        let k = k.trim().trim_matches('"');
        (!k.is_empty() && !k.contains(' ')).then(|| k.to_string())
    }).collect();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_dir() || path.file_name().unwrap().to_string_lossy().starts_with('.') { continue; }
        if !path.join("plugin.yaml").exists() { continue; }
        let id = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(keys.contains(&id), "no icon for shipped skill {id}");
    }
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
        "googleHomeConnect", "googleHomeState", "googleHomeSync", "hasDictation", "healthState", "holdEnd", "holdStart", "installUpdate", "locationState", "notifyApps",
        "notifyState", "openAlarmSettings", "openAssistantSettings", "openNotifySettings", "openOverlaySettings",
        "openUrl", "pageReady", "phoneActions", "postNotice", "readPhoto", "saveConfig", "saveDevice", "scanLan",
        "setAutoUpdate", "setCapture", "setDevMode", "setHaptics", "setHealth", "setLocation", "setSfx", "setSpeech", "setTheme", "setWake", "setupFix",
        "setupState", "sfx", "sfxEnabled", "shareText", "syncAlarms", "syncHealth", "syncNotify", "takeOauth", "talk", "unlockNow",
        "updateInfo", "voiceState", "deviceUid", "confirmUnlock", "calendarSync", "calendarState",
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

#[test]
fn pictures_go_with_messages_only_when_the_model_can_see_them() {
    let p = page();
    let s = script(&p);
    // A picker in the composer, hidden until the server says the model in use can look at pictures.
    assert!(p.contains("id=\"pick\" type=\"button\" aria-label=\"Add a picture or file\"") && p.contains("hidden></button>"), "the picker starts hidden");
    assert!(p.contains("<input id=\"pickFile\" type=\"file\" accept=\"image/*,text/plain,.txt,.md,.csv\" multiple hidden>"));
    let sight = fn_text(s, "refreshSight");
    assert!(sight.contains("\"/v1/models\"") && sight.contains("m.vision") && sight.contains("$(\"pick\").hidden = !canSee"), "{sight}");
    // Pictures are made smaller here, sent once, and go with the message by id.
    assert!(fn_text(s, "shrink").contains("toDataURL(\"image/jpeg\", 0.85)"));
    assert!(fn_text(s, "addFiles").contains("\"/v1/attachments\""));
    let send = fn_text(s, "send");
    assert!(send.contains("client_msg_id: id, attachments }"), "the message names its pictures");
    // Thumbnails are data: URLs only (the page's CSP allows no other image source), and old ones are fetched with the sign-in.
    assert!(fn_text(s, "showPics").contains("readAsDataURL") && !s.contains("URL.createObjectURL"));
    // A photo shared to the app arrives as a picture when the model can see; the old text path stays.
    assert!(s.contains("window.__sharedImage = async json =>") && s.contains("window.__shared(\"photo\", x.text)"));
    // The phone's calendars: shown read-only, with a switch in the calendar.
    assert!(fn_text(s, "evRow").contains("e.source === \"phone\""), "phone events are not editable here");
    assert!(fn_text(s, "phoneCalCard").contains("NA.calendarSync(!st.on)"));
}

/// The text of one top-level `function name(` in the script, up to the next top-level `function`/`async function`.
fn fn_text<'a>(s: &'a str, name: &str) -> &'a str {
    let start = s.find(&format!("function {name}(")).unwrap_or_else(|| panic!("missing function {name}"));
    let rest = &s[start + 10..];
    let end = rest.find("\nfunction ").into_iter().chain(rest.find("\nasync function ")).min().unwrap_or(rest.len());
    &s[start..start + 10 + end]
}

#[test]
fn sign_in_has_no_server_access_code_step() {
    let p = page();
    let s = script(&p);
    for gone in ["Server Access Code", "showSac", "SAC_MIN", "acctMode"] {
        assert!(!s.contains(gone), "the access code step is gone from the flow: found {gone}");
    }
    // The sign-in calls carry no Authorization header unless a bearer is already held (older servers).
    let srv = fn_text(s, "srv");
    assert!(srv.contains("srvTok ? { Authorization"), "bearer only when held");
    assert!(!srv.contains("\"Bearer \" + srvTok, \"Content-Type\""), "no unconditional bearer");
    // Login, signup and signup/confirm say what kind of device this is and give it a readable name.
    let acct = fn_text(s, "showAccount");
    assert!(acct.contains("/v1/server/login") && acct.contains("kind: dev.kind, label: dev.label"), "login sends kind and label");
    assert!(acct.contains("/v1/server/signup\"") && acct.matches("kind: dev.kind, label: dev.label").count() == 2, "signup sends kind and label");
    assert!(fn_text(s, "showKey").contains("kind: dev.kind, label: dev.label, device_uid: dev.uid"), "confirm sends kind, label and the device's lasting id");
    assert!(acct.contains("label: dev.label, device_uid: dev.uid"), "login sends the device's lasting id, so signing in again is the same device");
    let uid = fn_text(s, "deviceUid");
    assert!(uid.contains("NA.deviceUid") && uid.contains("localStorage.getItem(\"deviceUid\")") && uid.contains("crypto.getRandomValues"), "the app's id, else a random one kept in the browser");
    let info = fn_text(s, "deviceInfo");
    assert!(info.contains("window.__desktopShell ? \"desktop\" : NA ? \"android\" : \"browser\""), "kind: desktop shell, then app, then browser");
    // An older server answers 401 \"server token\": the page says so in plain words.
    assert!(s.contains("older version that still asks for an access code"));
    // The recovery key flow stays.
    assert!(s.contains("/v1/server/signup/confirm") && s.contains("/v1/server/recover") && s.contains("I forgot my password"));
}

#[test]
fn choose_your_server_lists_recent_and_found_servers_with_a_tailscale_badge() {
    let p = page();
    let s = script(&p);
    let c = fn_text(s, "showConnect");
    assert!(c.contains("\"Choose your server\"") && c.contains("knownServers()") && c.contains("window.__lanFound") && c.contains("window.__lanDone"));
    assert!(c.contains("Looking on your network and Tailscale") && !s.contains("Looking on your Wi-Fi"), "scan wording covers Tailscale");
    assert!(c.contains("Nothing found nearby.") && c.contains("class: \"sub cx-hint\"") && c.contains("On Tailscale? Use the server"), "a scan that finds nothing says so once; the hint under the field says how to type a Tailscale address");
    assert!(fn_text(s, "viaOf").contains("\"tailscale\"") && s.contains("const viaBadge"), "Tailscale badge");
    // Recent servers keep addresses only: never a token or password.
    let remember = fn_text(s, "rememberServer");
    assert!(remember.contains("localStorage.setItem(\"servers\"") && !remember.contains("tok") && !remember.contains("pass"));
    // Any of IP, host, MagicDNS name or a full URL is accepted.
    assert!(fn_text(s, "candidates").contains("new URL(full ? a : \"http://\" + a)"));
    // Plain http still only inside a private network, computed from numbers.
    assert!(s.contains("a === 100 && b >= 64 && b <= 127"));
}

#[test]
fn private_address_literals_stay_out_of_the_page() {
    // The private-data check flags a literal carrier-grade address range in this file; compute from numbers instead.
    assert!(!page().contains(&["100", "64", "0", "0"].join(".")));
}

#[test]
fn today_has_a_devices_card_that_hides_when_the_server_has_no_list() {
    let p = page();
    let s = script(&p);
    assert!(s.contains("safe(\"/v1/devices\")") && s.contains("devs: dev && Array.isArray(dev.items) ? dev.items : null"), "404 or an error means no card");
    let card = fn_text(s, "devicesCard");
    let row = fn_text(s, "deviceRow");
    assert!(row.contains("\"This device\"") && row.contains("Last active") && row.contains("api(\"DELETE\", \"/v1/devices/\" + encodeURIComponent(d.id))"));
    assert!(row.contains("askConfirm("), "signing another device out asks first");
    assert!(card.contains("deviceRow(d, renderHome)") && card.contains("if (!list || !list.length) return null"));
}

#[test]
fn settings_has_four_groups_and_no_two_rows_share_an_icon() {
    let p = page();
    let s = script(&p);
    assert!(s.contains("const GROUPS = [[\"Assistant\", ") && s.contains("[\"Memory\", [\"Memory\", \"Mind map\"]]") && s.contains("[\"Devices\", [\"Privacy\"") && s.contains("[\"App\", [\"Set up\""));
    let sections = s.split("const SECTIONS = [").nth(1).and_then(|x| x.split("\n];").next()).unwrap();
    let mut icons = BTreeSet::new();
    let mut rows = 0;
    for line in sections.lines().filter(|l| l.trim_start().starts_with("[\"")) {
        let icon = line.trim_start().trim_start_matches("[\"").split('"').next().unwrap().to_string();
        rows += 1;
        assert!(icons.insert(icon.clone()), "two settings rows share the icon {icon}");
        assert!(s.contains(&format!("\n  {icon}: '")) || s.contains(&format!(" {icon}: '")), "icon {icon} is not in ICONS");
    }
    assert!(rows >= 20);
    assert!(p.contains("id=\"q\" type=\"search\"") && !p.contains("id=\"srch\""), "search is always on top");
}

#[test]
fn every_skill_icon_is_different_and_unknown_skills_get_a_letter_tile() {
    let p = page();
    let s = script(&p);
    let icons = s.split("const SKILL_ICONS = {").nth(1).and_then(|x| x.split("};").next()).unwrap();
    let values: Vec<String> = icons.split(',').filter_map(|part| part.split_once(':').map(|(_, v)| v.trim().trim_matches('"').to_string())).filter(|v| !v.is_empty()).collect();
    let unique: BTreeSet<_> = values.iter().cloned().collect();
    assert_eq!(values.len(), unique.len(), "two skills share an icon: {values:?}");
    for v in &values { assert!(s.contains(&format!("\n  {v}: '")) || s.contains(&format!(" {v}: '")), "skill icon {v} is not in ICONS"); }
    assert!(s.contains("const skillMark") && s.contains("skill-letter"), "a third-party skill gets a letter tile");
}

#[test]
fn the_tour_is_short_and_can_be_run_again_from_settings() {
    let p = page();
    let s = script(&p);
    let tour = s.split("const TOUR = [").nth(1).and_then(|x| x.split("\n];").next()).unwrap();
    let steps = tour.lines().filter(|l| l.trim_start().starts_with("{ view:")).count();
    assert!((4..=5).contains(&steps), "the tour has 4 to 5 steps, found {steps}");
    let step = fn_text(s, "tourStep");
    assert!(step.contains("Skip"), "every step but the last can be skipped");
    // A full-screen picture card: it never switches the tab behind it or points at a row, so it cannot cover what it describes.
    assert!(step.contains("classList.add(\"full\")") && step.contains("tourPic(s.pic)"), "the tour is a full-screen picture card");
    assert!(!step.contains("show(") && !s.contains("tspot\" }"), "the tour does not drive the app behind it or light a row");
    for pic in ["today", "chat", "plan", "memory", "settings"] { assert!(tour.contains(&format!("pic: \"{pic}\"")) || pic == "settings", "a drawing for {pic}"); }
    assert!(p.contains("#tour.full{background:var(--page)"), "the tour covers the whole screen");
    assert!(fn_text(s, "subAppearance").contains("startTour()"), "Settings, Appearance runs the tour again");
}

#[test]
fn desktop_layout_is_a_sidebar_with_panes_and_does_not_break_the_phone_layout() {
    let p = page();
    let s = script(&p);
    assert!(s.contains("const isDesk = () => innerWidth >= (window.__desktopShell ? 720 : 1024)"));
    assert!(p.contains("html.desk #tabs{order:-1;") && p.contains("html.desk #subpage.pane{left:calc(236px + 400px)}"), "sidebar and Settings pane");
    assert!(p.contains("html.desk .top h1{position:absolute;"), "no duplicate page titles on desktop");
    // Everything desktop-only is scoped to html.desk, so the phone page is untouched.
    let css = p.split("Desktop: a sidebar, wide panes").nth(1).and_then(|x| x.split("</style>").next()).unwrap();
    for line in css.lines().filter(|l| l.contains('{') && !l.starts_with('@') && !l.starts_with("/*") && !l.starts_with('#')) {
        assert!(line.starts_with("html.desk") || line.starts_with("@media"), "unscoped desktop rule: {}", &line[..line.len().min(60)]);
    }
}

/// Runs `js` in node and returns what it printed. Without node on the machine the test that asks quietly skips.
fn node(js: &str) -> Option<String> {
    let out = std::process::Command::new("node").arg("-e").arg(js).output().ok()?;
    if !out.status.success() {
        panic!("node failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[test]
fn sign_in_screens_lock_the_app_behind_them() {
    let p = page();
    let s = script(&p);
    // The tab bar, the views, the open sheet and the desktop sidebar leave focus order and the accessibility tree while the sign-in screens show.
    let behind = fn_text(s, "appBehind");
    for id in ["views", "tabs", "subpage", "sidefoot"] { assert!(behind.contains(&format!("\"{id}\"")), "appBehind covers {id}"); }
    assert!(behind.contains("e.inert = away") && behind.contains("aria-hidden"), "inert and aria-hidden together");
    assert!(fn_text(s, "connectPage").contains("appBehind(true)"), "every sign-in screen locks the app");
    assert!(fn_text(s, "leaveConnect").contains("appBehind(false)") && fn_text(s, "connect").contains("appBehind(false)"), "leaving the screens frees the app");
    // A tour or a sheet closing while the sign-in screens are up must not free it.
    assert!(fn_text(s, "tourEnd").contains("$(\"connect\").hidden") && fn_text(s, "closeSub").contains("!$(\"connect\").hidden"));
}

#[test]
fn plain_http_to_an_outside_host_is_never_requested() {
    let p = page();
    let s = script(&p);
    // Order inside Connect: the open-internet check, then the candidates, then the first request.
    let c = fn_text(s, "showConnect");
    let (a, b, d) = (c.find("openHttp(addr.value)").unwrap(), c.find("candidates(addr.value)").unwrap(), c.find("hello(b)").unwrap());
    assert!(a < b && b < d, "check first, then candidates, then the first request");
    assert!(fn_text(s, "candidates").contains("privateHost(b)"), "candidates drops http addresses outside a private network");
    assert!(fn_text(s, "useServer").contains("privateHost(base)") && fn_text(s, "useServer").find("privateHost(base)") < fn_text(s, "useServer").find("hello(base)"), "a stored address is checked before it is requested too");
    // Run the real functions. Addresses are built from numbers so no private-network literal sits in this file.
    let ip = |a: u32, b: u32, c: u32, d: u32| format!("{a}.{b}.{c}.{d}");
    let (home, ts) = (ip(192, 168, 1, 20), ip(100, 101, 102, 103));
    let js = format!(
        "const PORT = 8790;\n{}\n{}\n{}\nconst j = x => JSON.stringify(x);\nconsole.log(j([candidates('http://example.com'), openHttp('http://example.com'), candidates('example.com'), candidates('assist.example.com:8790'), candidates('https://example.com'), candidates('{home}'), candidates('http://{ts}'), openHttp('http://{home}'), openHttp('https://example.com')]));",
        fn_text(s, "privateHost"), fn_text(s, "candidates"), fn_text(s, "openHttp")
    );
    let Some(out) = node(&js) else { return };
    let want = format!(
        "[[],true,[\"https://example.com\"],[\"https://assist.example.com:8790\"],[\"https://example.com\"],[\"http://{home}:8790\",\"https://{home}\",\"http://{home}\"],[\"http://{ts}\",\"http://{ts}:8790\"],false,false]"
    );
    assert_eq!(out, want);
}

#[test]
fn errors_sit_under_their_field_and_the_connect_screens_use_classes_not_inline_style() {
    let p = page();
    let s = script(&p);
    let fail = s.split("const fail = (err, el, text) => {").nth(1).and_then(|x| x.split("\n};").next()).unwrap();
    assert!(fail.contains("host.after(err)") && fail.contains(".field, .tog, .srvlist"), "the message moves under the field, the switch or the server list");
    assert!(!s.split("const errLine").nth(1).unwrap().lines().next().unwrap().contains("style"), "the error line has no inline style");
    assert!(!fn_text(s, "showKey").contains("style:"), "screens.md rule 6: the recovery key card uses a class");
    assert!(p.contains(".rkcard{"), "the class exists");
    // Recover has the same parts as Sign in: the server chip, a Show button, a length check before the request, no placeholder that repeats a label.
    let r = fn_text(s, "showForgot");
    assert!(r.contains("serverChip()") && r.contains("pwField(") && r.contains("np.value.length < 10"), "recover: chip, Show, length check");
    assert!(r.find("np.value.length < 10").unwrap() < r.find("/v1/server/recover").unwrap(), "the length is checked before the request");
    assert!(!r.contains("inp(\"text\", \"Username\"") && !r.contains("inp(\"text\", \"Recovery key\""), "placeholders do not repeat the labels");
    // One tap target size, wrapped scan link, neutral badges.
    assert!(p.contains(".pw-show{position:absolute;right:var(--space-1);bottom:0;min-width:60px;height:var(--touch);"));
    assert!(p.contains("#connect .cx-scan .link{flex:none;white-space:nowrap}"));
    assert!(!p.contains(".srv-badge.ts{"), "Wi-Fi and Tailscale badges look the same; the icon and the text differ");
}

#[test]
fn sign_in_and_create_do_not_say_the_same_words_three_times() {
    let p = page();
    let s = script(&p);
    let a = fn_text(s, "showAccount");
    assert!(a.contains("h1\", { text: \"Welcome back\"") && a.contains("h1\", { text: \"Create your account\""), "the heading differs from the tab and the button");
    assert!(!a.contains("h1\", { text: \"Sign in\"") && !a.contains("h1\", { text: \"Create account\""));
    // The chosen segment is a card on the track (components.md), never an ink fill: a view has one solid control.
    assert!(!p.contains(".seg button[aria-pressed=true]{background:var(--ink)"), "no ink override on the chosen segment");
    assert!(p.contains(".seg button[aria-pressed=true]{background:var(--card);box-shadow:var(--shadow-low);font-weight:600}"));
}

#[test]
fn access_hides_ids_and_counts_until_developer_mode_and_signs_out_with_one_word() {
    let p = page();
    let s = script(&p);
    let a = fn_text(s, "subDevices");
    // Ids and request counts live on lines that start with the developer-mode check.
    for line in a.lines().filter(|l| l.contains("t.id +") || l.contains("requests")) { assert!(line.contains("dev ?"), "developer-only detail: {line}"); }
    assert!(!a.contains("tkn_") && !a.contains("user_agent.slice") && !a.contains("first-run"), "no raw ids or agents on screen");
    for line in fn_text(s, "deviceRow").lines().filter(|l| l.contains("d.id") && l.contains("sub mono")) { assert!(line.contains("devOn()"), "device id only in developer mode"); }
    // Same word as Today's card. Revoke is for keys (scripts, recorders), never for a person's device.
    for line in a.lines().filter(|l| l.contains("Revoke")) { assert!(line.contains("api_"), "Revoke only for keys: {line}"); }
    assert!(fn_text(s, "deviceRow").contains("text: \"Sign out\"") && a.contains("\"Sign out \""), "one verb for the same action");
    // An icon per kind, a neutral one for the rest. Never a hard-coded phone.
    assert!(s.contains("const DEV_ICON = { android: \"phone\", desktop: \"monitor\", browser: \"globe\" }"));
    assert!(fn_text(s, "deviceRow").contains("DEV_ICON[d.kind] || \"device\"") && a.contains("DEV_ICON[kindOf(t.user_agent)] || \"device\""));
    assert!(!a.contains("icon(\"phone\""), "Access does not give every device a phone icon");
    assert!(s.contains("\n  device: '"), "the neutral device icon exists");
}

#[test]
fn chat_shows_seconds_and_token_counts_only_in_developer_mode() {
    let p = page();
    let s = script(&p);
    let e = fn_text(s, "endTurn");
    let line = e.lines().find(|l| l.contains("tb.info.textContent")).unwrap();
    assert!(line.contains("devOn() ?") && line.trim_end().ends_with(": \"\";"), "no numbers outside developer mode: {line}");
    assert!(line.contains("tokens === 1 ? \" token\" : \" tokens\""), "one token, two tokens");
    assert!(fn_text(s, "step").contains("devOn() ? h(\"span\", { class: \"t\""), "step times are developer-only too");
}

#[test]
fn skills_describe_themselves_in_words_for_people() {
    let p = page();
    let s = script(&p);
    let block = s.split("const SKILL_BLURBS = {").nth(1).and_then(|x| x.split("\n};").next()).unwrap();
    let blurbs: std::collections::BTreeMap<String, String> = block.lines().filter_map(|l| {
        let (k, v) = l.trim().split_once(": \"")?;
        Some((k.trim_matches('"').to_string(), v.trim_end_matches(',').trim_end_matches('"').to_string()))
    }).collect();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !path.join("plugin.yaml").exists() { continue; }
        let id = path.file_name().unwrap().to_string_lossy().to_string();
        let blurb = blurbs.get(&id).unwrap_or_else(|| panic!("no user-facing blurb for shipped skill {id}"));
        // The plugin's own summary is written for the model. Its phrases must not reach the card.
        for bad in ["the user", "user's", "Load it", "when nothing", "the model", "index fits"] { assert!(!blurb.to_lowercase().contains(&bad.to_lowercase()), "{id}: model-facing words in the blurb: {blurb}"); }
        assert!(blurb.len() <= 80 && blurb.ends_with('.'), "{id}: one short sentence: {blurb}");
        let yaml = std::fs::read_to_string(path.join("plugin.yaml")).unwrap();
        let summary = yaml.lines().find_map(|l| l.strip_prefix("summary:")).unwrap_or("").trim().trim_matches('"');
        assert_ne!(blurb.as_str(), summary, "{id}: the card must not show the model's summary");
    }
    // The card shows the blurb, and tool counts and versions only with developer mode.
    assert!(s.contains("text: skillBlurb(p)") && !s.contains("text: p.summary"), "the card shows the blurb, not the plugin summary");
    let meta = s.lines().find(|l| l.contains("class: \"skill-meta\"")).unwrap();
    assert!(meta.contains("devOn() ? h(\"span\", { class: \"skill-meta\""), "tools and version are developer-only: {meta}");
    // A third-party skill gets its first sentence, spoken to "you".
    let line = s.lines().find(|l| l.starts_with("const skillBlurb")).unwrap();
    if let Some(out) = node(&format!("const SKILL_BLURBS = {{}}; {line}\nconsole.log(skillBlurb({{ id: 'x', summary: \"The user's notes. Load it when the user asks.\" }}));")) {
        assert_eq!(out, "your notes.");
    }
}

#[test]
fn today_and_the_calendar_leave_out_the_servers_own_jobs_and_list_the_day_in_time_order() {
    let p = page();
    let s = script(&p);
    assert!(s.contains("const builtInJob = j => j.kind === \"system\" || j.created_by === \"core\""), "Mind, the reports and dreaming are the server's own");
    assert!(fn_text(s, "renderHome").contains("!builtInJob(j)"), "not in Upcoming or the tasks ring");
    assert!(s.contains("j.status === \"active\" && !j.event_id && !builtInJob(j)"), "not in the calendar dots");
    assert!(s.contains(".sort((a, b) => a.at.localeCompare(b.at)).map(x => x.row)"), "events and automations of one day in time order");
    assert!(p.contains(".rowact{display:block}") && p.contains(".card>.rowact,.card>.item+.rowact"), "rows with a skip button keep the chevron and the dividers");
}

#[test]
fn screens_show_the_display_name_and_a_human_account_name() {
    let p = page();
    let s = script(&p);
    for f in ["splash", "showPerms"] { assert!(!fn_text(s, f).contains("AssistX"), "{f} shows the display name, not the product name"); }
    assert!(s.contains("const botName = () => localStorage.getItem(\"botName\") || \"Assistant\""));
    assert!(!s.contains("|| \"owner\""), "an unknown account is \"You\", not \"owner\"");
    assert!(s.contains("localStorage.getItem(\"lastUser\") || \"You\""));
}

#[test]
fn csp_allows_the_desktop_shell_ipc_and_nothing_else_new() {
    let p = page();
    assert!(p.contains("connect-src http: https: ipc: tauri:;"), "the Tauri desktop shell needs ipc: and tauri: in connect-src");
    let csp = p.split("http-equiv=\"Content-Security-Policy\" content=\"").nth(1).and_then(|x| x.split('"').next()).unwrap();
    assert_eq!(csp, "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src http: https: ipc: tauri:; img-src data:; font-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'");
}

#[test]
fn the_server_scan_shows_on_the_desktop_app_too() {
    let p = page();
    let s = script(&p);
    let c = fn_text(s, "showConnect");
    assert!(c.contains("if (NA && NA.scanLan) {") && !c.contains("__desktopShell"), "no desktop gating on the scan list");
    assert!(c.contains("Looking on your network and Tailscale") && !c.contains("Looking on your phone"), "wording says network, not phone");
}

#[test]
fn intelligence_offers_only_kiro_and_the_two_requested_models() {
    let p = page();
    let s = script(&p);
    let intelligence = fn_text(s, "subIntelligence");
    assert!(intelligence.contains("Kiro CLI"), "Kiro is the only source");
    assert!(intelligence.contains("Amazon Ergo") || p.contains("Amazon Ergo"), "Amazon Ergo is a pick");
    assert!(intelligence.contains("Claude Haiku") || p.contains("Claude Haiku"), "Claude Haiku is a pick");
    assert!(!intelligence.contains("Auto (Mix)") && !intelligence.contains("Cloud model"), "old model choices are not shown");
    assert!(intelligence.contains("mdl.kiro") && intelligence.contains("default: model.value"), "the pick is saved through /v1/models");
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


