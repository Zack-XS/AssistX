//! The static skill browser: `out/market/index.html`, `market.css`, `market.js`
//! and `out/market/data/` (a copy of the repo-root `market/` folder).
//! The source of truth is `market/catalog.json` plus `market/skills/<id>/SKILL.md`.
//! The build checks every entry against its file. The page tries the GitHub raw
//! catalog first, then the local copy. It cannot install anything: the visitor
//! copies an address and hash into their own assistant, which previews it and
//! asks for approval.

use serde_json::Value;
use std::path::Path;

const CSS: &str = include_str!("../market/market.css");
const JS: &str = include_str!("../market/market.js");

fn is_slug(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

fn strings(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_array).map_or(false, |a| a.iter().all(Value::is_string))
}

/// SHA-256 as lowercase hex. shortcut: small local copy so the site needs no new crate; swap for `sha2` if one is ever added.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
        0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
        0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// The bundle hash of a one-file bundle: SHA-256 of `SKILL.md \0 <file hash> \n`.
pub fn bundle_hash(skill_md: &[u8]) -> String {
    let mut buf = b"SKILL.md\0".to_vec();
    buf.extend_from_slice(sha256_hex(skill_md).as_bytes());
    buf.push(b'\n');
    sha256_hex(&buf)
}

/// Checks a catalog against format 1. Returns one line per problem.
pub fn validate(src: &str) -> Vec<String> {
    let mut bad: Vec<String> = Vec::new();
    let Ok(root) = serde_json::from_str::<Value>(src) else {
        return vec!["catalog is not valid JSON".into()];
    };
    if root.get("format").and_then(Value::as_u64) != Some(1) {
        bad.push("format must be 1".into());
        return bad;
    }
    match root.get("catalog") {
        Some(c) => {
            if text(c, "name").is_none() {
                bad.push("catalog.name missing".into());
            }
            if !text(c, "note").map_or(false, |n| n.contains("not verified")) {
                bad.push("catalog.note must say usernames are not verified".into());
            }
        }
        None => bad.push("catalog missing".into()),
    }
    let Some(skills) = root.get("skills").and_then(Value::as_array) else {
        bad.push("skills must be a list".into());
        return bad;
    };
    if skills.is_empty() {
        bad.push("skills is empty".into());
    }
    let mut seen: Vec<&str> = Vec::new();
    for s in skills {
        let id = text(s, "id").unwrap_or("");
        let at = format!("skill {id:?}");
        if !is_slug(id, 64) {
            bad.push(format!("{at}: id must use a-z, 0-9 and single hyphens"));
        }
        if text(s, "name") != Some(id) {
            bad.push(format!("{at}: name must equal id"));
        }
        if seen.contains(&id) {
            bad.push(format!("{at}: duplicate id"));
        }
        seen.push(id);
        if !text(s, "author").map_or(false, |a| is_slug(a, 39)) {
            bad.push(format!("{at}: author must be a username (a-z, 0-9, hyphen)"));
        }
        if !text(s, "description").map_or(false, |d| d.chars().count() <= 1024) {
            bad.push(format!("{at}: description missing or too long"));
        }
        match s.get("sample").and_then(Value::as_bool) {
            Some(true) if !text(s, "description").map_or(false, |d| d.starts_with("SAMPLE")) => {
                bad.push(format!("{at}: sample entries must start the description with SAMPLE"))
            }
            Some(_) => {}
            None => bad.push(format!("{at}: sample must be true or false")),
        }
        if !strings(s, "tags") {
            bad.push(format!("{at}: tags must be a list of text"));
        }
        if text(s, "version").is_none() {
            bad.push(format!("{at}: version missing"));
        }
        if !text(s, "released").map_or(false, |d| d.len() == 10 && d.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })) {
            bad.push(format!("{at}: released must look like 2026-12-02"));
        }
        if text(s, "path") != Some(format!("skills/{id}/SKILL.md").as_str()) {
            bad.push(format!("{at}: path must be skills/{id}/SKILL.md"));
        }
        if !text(s, "sha256").map_or(false, is_hex64) {
            bad.push(format!("{at}: sha256 must be 64 lowercase hex characters"));
        }
        if s.get("size").and_then(Value::as_u64).is_none() {
            bad.push(format!("{at}: size must be a number"));
        }
        if s.get("has_scripts").and_then(Value::as_bool) != Some(false) {
            bad.push(format!("{at}: has_scripts must be false (only a single SKILL.md is supported)"));
        }
        match s.get("requests") {
            Some(r) if ["tools", "hosts", "paths"].iter().all(|k| strings(r, k)) => {}
            _ => bad.push(format!("{at}: requests needs tools, hosts and paths lists")),
        }
    }
    bad
}

/// The value of one front matter key (`name`, `description`) of a SKILL.md.
fn front(md: &str, key: &str) -> Option<String> {
    let body = md.strip_prefix("---\n")?;
    let head = &body[..body.find("\n---")?];
    head.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':').map(|v| v.trim().to_string()))
}

/// Checks `market_dir`: the catalog, and each entry against its SKILL.md.
pub fn check_dir(market_dir: &Path) -> Vec<String> {
    let src = match std::fs::read_to_string(market_dir.join("catalog.json")) {
        Ok(s) => s,
        Err(e) => return vec![format!("cannot read market/catalog.json: {e}")],
    };
    let mut bad = validate(&src);
    let Ok(root) = serde_json::from_str::<Value>(&src) else { return bad };
    let mut listed: Vec<String> = Vec::new();
    for s in root.get("skills").and_then(Value::as_array).into_iter().flatten() {
        let id = text(s, "id").unwrap_or("");
        let at = format!("skill {id:?}");
        listed.push(id.to_string());
        if !is_slug(id, 64) {
            continue;
        }
        let Ok(bytes) = std::fs::read(market_dir.join("skills").join(id).join("SKILL.md")) else {
            bad.push(format!("{at}: market/skills/{id}/SKILL.md is missing"));
            continue;
        };
        let md = String::from_utf8_lossy(&bytes).to_string();
        if front(&md, "name").as_deref() != Some(id) {
            bad.push(format!("{at}: SKILL.md name must equal the folder name"));
        }
        if front(&md, "description").as_deref() != text(s, "description") {
            bad.push(format!("{at}: description differs from SKILL.md"));
        }
        if s.get("size").and_then(Value::as_u64) != Some(bytes.len() as u64) {
            bad.push(format!("{at}: size differs from SKILL.md ({} bytes)", bytes.len()));
        }
        if text(s, "sha256") != Some(bundle_hash(&bytes).as_str()) {
            bad.push(format!("{at}: sha256 is not the bundle hash of SKILL.md (expected {})", bundle_hash(&bytes)));
        }
        let extra = std::fs::read_dir(market_dir.join("skills").join(id))
            .map(|d| d.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count())
            .unwrap_or(0);
        if extra != 1 {
            bad.push(format!("{at}: the folder must hold only SKILL.md"));
        }
    }
    for e in std::fs::read_dir(market_dir.join("skills")).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.starts_with('.') && !listed.contains(&n) {
            bad.push(format!("market/skills/{n} is not in catalog.json"));
        }
    }
    bad
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The market page. `root` is the path to the site root ("../").
pub fn page(sun_svg: &str, moon_svg: &str) -> String {
    let root = "../";
    format!(
        r##"<!doctype html>
<html lang="en" data-root="{root}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="{desc}">
<title>Skills</title>
<link rel="stylesheet" href="{root}assets/tokens.css">
<link rel="stylesheet" href="{root}assets/main.css">
<link rel="stylesheet" href="market.css">
{boot}
</head>
<body class="hm mk">
<a class="skip" href="#main">Skip to content</a>
{nav}
<main class="mk-wrap" id="main">
  <header class="mk-head">
    <h1>Skills</h1>
    <p class="mk-lead">Small instruction files that teach your assistant one job.</p>
  </header>
  <section class="mk-notice" aria-label="Read this first">
    <p>A username here is a <strong>claim, not verified</strong>. Anyone can type any name.</p>
    <p>This website <strong>cannot install anything</strong>. You copy an address and a hash, then your own assistant shows a preview and waits for your approval.</p>
    <p>Skills marked Sample are <strong>sample data</strong>.</p>
  </section>
  <p id="mk-source" class="mk-source" role="status" aria-live="polite">Loading the list.</p>
  <div id="mk-app">
    <noscript><p>This page needs JavaScript. The list is in <a href="data/catalog.json">data/catalog.json</a>.</p></noscript>
  </div>
</main>
<script src="{root}assets/app.js" defer></script>
<script src="market.js" defer></script>
</body>
</html>
"##,
        desc = esc("Browse skills for your assistant. Copy a skill address and bundle hash."),
        boot = crate::template::THEME_BOOT,
        nav = crate::template::site_nav(root, "market", sun_svg, moon_svg, None),
    )
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("create {}: {e}", to.display()))?;
    for e in std::fs::read_dir(from).map_err(|e| format!("read {}: {e}", from.display()))?.flatten() {
        let name = e.file_name();
        // Hidden files (including macOS `._` copies) never ship.
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = e.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            copy_tree(&e.path(), &to.join(&name))?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), to.join(&name)).map_err(|e| format!("copy {}: {e}", name.to_string_lossy()))?;
        }
    }
    Ok(())
}

/// Checks `repo_root/market/`, then writes the page and a copy of that folder into `out_dir/market/data/`.
pub fn write(out_dir: &Path, repo_root: &Path, sun_svg: &str, moon_svg: &str) -> Result<(), String> {
    let src = repo_root.join("market");
    let bad = check_dir(&src);
    if !bad.is_empty() {
        return Err(format!("market catalog invalid:\n  {}", bad.join("\n  ")));
    }
    let dir = out_dir.join("market");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, body) in [("index.html", page(sun_svg, moon_svg)), ("market.css", CSS.to_string()), ("market.js", JS.to_string())] {
        std::fs::write(dir.join(name), body).map_err(|e| format!("write market/{name}: {e}"))?;
    }
    copy_tree(&src, &dir.join("data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../market")
    }

    fn catalog() -> String {
        std::fs::read_to_string(dir().join("catalog.json")).unwrap()
    }

    fn with(edit: impl Fn(&mut Value)) -> String {
        let mut v: Value = serde_json::from_str(&catalog()).unwrap();
        edit(&mut v);
        v.to_string()
    }

    fn has(bad: &[String], needle: &str) -> bool {
        bad.iter().any(|b| b.contains(needle))
    }

    #[test]
    fn sha256_known_answers() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn shipped_market_is_valid_and_every_hash_matches() {
        assert_eq!(check_dir(&dir()), Vec::<String>::new());
        let v: Value = serde_json::from_str(&catalog()).unwrap();
        assert_eq!(v["skills"].as_array().unwrap().len(), 3);
        assert!(v["skills"].as_array().unwrap().iter().all(|s| s["sample"] == true));
    }

    #[test]
    fn bundle_hash_is_not_the_file_hash() {
        let b = b"hello";
        assert_ne!(bundle_hash(b), sha256_hex(b));
        let mut buf = b"SKILL.md\0".to_vec();
        buf.extend_from_slice(sha256_hex(b).as_bytes());
        buf.push(b'\n');
        assert_eq!(bundle_hash(b), sha256_hex(&buf));
    }

    #[test]
    fn unknown_format_is_refused() {
        assert!(has(&validate(&with(|v| v["format"] = 2.into())), "format must be 1"));
    }

    #[test]
    fn bad_id_and_name_mismatch_fail() {
        assert!(has(&validate(&with(|v| v["skills"][0]["id"] = "Meal".into())), "id must use"));
        assert!(has(&validate(&with(|v| v["skills"][0]["name"] = "other".into())), "name must equal"));
    }

    #[test]
    fn duplicate_id_fails() {
        let s = with(|v| v["skills"][1] = v["skills"][0].clone());
        assert!(has(&validate(&s), "duplicate"));
    }

    #[test]
    fn bad_hash_path_and_scripts_fail() {
        assert!(has(&validate(&with(|v| v["skills"][0]["sha256"] = "abc".into())), "sha256"));
        assert!(has(&validate(&with(|v| v["skills"][0]["path"] = "../x".into())), "path must be"));
        assert!(has(&validate(&with(|v| v["skills"][0]["has_scripts"] = true.into())), "has_scripts"));
    }

    #[test]
    fn note_must_say_not_verified_and_samples_must_be_marked() {
        assert!(has(&validate(&with(|v| v["catalog"]["note"] = "ok".into())), "not verified"));
        assert!(has(&validate(&with(|v| v["skills"][2]["description"] = "plain".into())), "SAMPLE"));
    }

    #[test]
    fn a_wrong_hash_against_the_file_is_caught() {
        let tmp = std::env::temp_dir().join(format!("market-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        copy_tree(&dir(), &tmp).unwrap();
        let p = tmp.join("skills/meal-planner/SKILL.md");
        let mut md = std::fs::read_to_string(&p).unwrap();
        md.push_str("extra\n");
        std::fs::write(&p, md).unwrap();
        let bad = check_dir(&tmp);
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(has(&bad, "sha256 is not the bundle hash"), "{bad:?}");
        assert!(has(&bad, "size differs"), "{bad:?}");
    }

    #[test]
    fn page_has_the_required_statements_and_no_form() {
        let p = page("", "");
        assert!(p.contains("claim, not verified"));
        assert!(p.contains("cannot install anything"));
        assert!(p.contains("sample data"));
        for bad in ["http://", "<form", "type=\"password\"", "<iframe"] {
            assert!(!p.contains(bad), "{bad}");
        }
        let srcs: Vec<&str> = p.split("src=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
        assert!(srcs.iter().all(|s| !s.starts_with("http")), "{srcs:?}");
    }

    #[test]
    fn script_uses_only_the_two_catalog_sources_and_keeps_no_state() {
        assert_eq!(JS.matches("fetch(").count(), 1, "one fetch helper");
        assert!(JS.contains("https://raw.githubusercontent.com/Zack-XS/AssistX/production/market/"));
        assert!(JS.contains("'data/catalog.json'"));
        for banned in ["XMLHttpRequest", "sendBeacon", "WebSocket", "localStorage", "sessionStorage", "document.cookie", "innerHTML", "outerHTML", "insertAdjacentHTML", "eval(", "<form"] {
            assert!(!JS.contains(banned), "market.js uses {banned}");
        }
    }
}
