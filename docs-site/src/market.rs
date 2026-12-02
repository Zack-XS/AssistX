//! The static skill browser: `out/market/index.html`, `market.css`, `market.js`
//! and `catalog.json`. It reads one sample catalog (format 1) that is checked
//! here before the build writes anything. The page makes no request, keeps no
//! state and cannot install anything: the visitor copies a link into their own
//! assistant, which previews it and asks for approval.

use serde_json::Value;

pub const CATALOG: &str = include_str!("../market/catalog.json");
const CSS: &str = include_str!("../market/market.css");
const JS: &str = include_str!("../market/market.js");

fn is_slug(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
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
            if !text(c, "url").map_or(false, |u| u.starts_with("https://")) {
                bad.push("catalog.url must be https".into());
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
        let label = text(s, "label").unwrap_or("");
        let at = format!("skill {label:?}");
        let parts = label.strip_prefix('@').and_then(|r| r.split_once('/'));
        match parts {
            Some((user, name)) if is_slug(user, 39) && is_slug(name, 64) => {
                if text(s, "name") != Some(name) {
                    bad.push(format!("{at}: name must equal the part after the slash"));
                }
                if text(s, "publisher_claim") != Some(user) {
                    bad.push(format!("{at}: publisher_claim must equal the username"));
                }
            }
            _ => bad.push(format!("{at}: label must look like @user/skill-name")),
        }
        if seen.contains(&label) {
            bad.push(format!("{at}: duplicate label"));
        }
        seen.push(label);
        if !text(s, "description").map_or(false, |d| d.chars().count() <= 1024) {
            bad.push(format!("{at}: description missing or too long"));
        }
        if s.get("sample").and_then(Value::as_bool) != Some(true) || !text(s, "description").map_or(false, |d| d.starts_with("SAMPLE")) {
            bad.push(format!("{at}: sample entries must set sample=true and start the description with SAMPLE"));
        }
        if !strings(s, "tags") {
            bad.push(format!("{at}: tags must be a list of text"));
        }
        let Some(versions) = s.get("versions").and_then(Value::as_array).filter(|v| !v.is_empty()) else {
            bad.push(format!("{at}: needs at least one version"));
            continue;
        };
        for v in versions {
            let ver = text(v, "version").unwrap_or("");
            let at = format!("{at} {ver:?}");
            if ver.is_empty() {
                bad.push(format!("{at}: version missing"));
            }
            if !text(v, "url").map_or(false, |u| u.starts_with("https://")) {
                bad.push(format!("{at}: url must be https"));
            }
            if !text(v, "sha256").map_or(false, is_hex64) {
                bad.push(format!("{at}: sha256 must be 64 lowercase hex characters"));
            }
            if v.get("size").and_then(Value::as_u64).is_none() || v.get("files").and_then(Value::as_u64).is_none() {
                bad.push(format!("{at}: size and files must be numbers"));
            }
            if v.get("has_scripts").and_then(Value::as_bool).is_none() {
                bad.push(format!("{at}: has_scripts must be true or false"));
            }
            match v.get("requests") {
                Some(r) if ["tools", "hosts", "paths"].iter().all(|k| strings(r, k)) => {}
                _ => bad.push(format!("{at}: requests needs tools, hosts and paths lists")),
            }
        }
    }
    if let Some(deny) = root.get("deny").and_then(Value::as_array) {
        for d in deny {
            if !matches!(text(d, "kind"), Some("sha256" | "label" | "host")) || text(d, "value").is_none() {
                bad.push("deny entry needs kind (sha256, label or host) and value".into());
            }
        }
    }
    bad
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The catalog as JSON that is safe inside a `<script>` block.
fn inline_json() -> String {
    let v: Value = serde_json::from_str(CATALOG).unwrap_or(Value::Null);
    serde_json::to_string(&v).unwrap_or_default().replace('<', "\\u003c")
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
    <p class="mk-lead">Browse skills other people made. This is a sample catalog.</p>
  </header>
  <section class="mk-notice" aria-label="Read this first">
    <p><strong>This is sample data.</strong> The three skills below are made up.</p>
    <p>A username here is a <strong>claim, not verified</strong>. Anyone can type any name.</p>
    <p>This website <strong>cannot install anything</strong>. Install is an owner-token call to your own assistant\u2019s server: import the SKILL.md address with its bundle hash, read the preview, then approve.</p>
    <p>This page sends nothing and loads nothing from other sites.</p>
  </section>
  <div id="mk-app">
    <noscript><p>This page needs JavaScript to search the list. The catalog is also at <a href="catalog.json">catalog.json</a>.</p></noscript>
  </div>
</main>
<script type="application/json" id="mk-data">{data}</script>
<script src="{root}assets/app.js" defer></script>
<script src="market.js" defer></script>
</body>
</html>
"##,
        desc = esc("Browse a sample skill catalog. Copy a skill address and bundle hash for your own assistant."),
        boot = crate::template::THEME_BOOT,
        nav = crate::template::site_nav(root, "market", sun_svg, moon_svg, None),
        data = inline_json(),
    )
}

/// Writes the market files into `out_dir/market/`.
pub fn write(out_dir: &std::path::Path, sun_svg: &str, moon_svg: &str) -> Result<(), String> {
    let bad = validate(CATALOG);
    if !bad.is_empty() {
        return Err(format!("market catalog invalid:\n  {}", bad.join("\n  ")));
    }
    let dir = out_dir.join("market");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, body) in [
        ("index.html", page(sun_svg, moon_svg)),
        ("market.css", CSS.to_string()),
        ("market.js", JS.to_string()),
        ("catalog.json", CATALOG.to_string()),
    ] {
        std::fs::write(dir.join(name), body).map_err(|e| format!("write market/{name}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(edit: impl Fn(&mut Value)) -> String {
        let mut v: Value = serde_json::from_str(CATALOG).unwrap();
        edit(&mut v);
        v.to_string()
    }

    fn has(bad: &[String], needle: &str) -> bool {
        bad.iter().any(|b| b.contains(needle))
    }

    #[test]
    fn shipped_catalog_is_valid_with_three_samples() {
        assert_eq!(validate(CATALOG), Vec::<String>::new());
        let v: Value = serde_json::from_str(CATALOG).unwrap();
        assert_eq!(v["skills"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn unknown_format_is_refused() {
        assert!(has(&validate(&with(|v| v["format"] = 2.into())), "format must be 1"));
    }

    #[test]
    fn bad_label_and_name_mismatch_fail() {
        assert!(has(&validate(&with(|v| v["skills"][0]["label"] = "alice/meal".into())), "label must look like"));
        assert!(has(&validate(&with(|v| v["skills"][0]["name"] = "other".into())), "name must equal"));
        assert!(has(&validate(&with(|v| v["skills"][0]["label"] = "@Alice/meal-planner".into())), "label must look like"));
    }

    #[test]
    fn duplicate_label_fails() {
        let s = with(|v| v["skills"][1] = v["skills"][0].clone());
        assert!(has(&validate(&s), "duplicate"));
    }

    #[test]
    fn missing_or_short_hash_fails() {
        assert!(has(&validate(&with(|v| v["skills"][0]["versions"][0]["sha256"] = "abc".into())), "sha256"));
        assert!(has(&validate(&with(|v| v["skills"][0]["versions"][0]["sha256"] = "G".repeat(64).into())), "sha256"));
    }

    #[test]
    fn http_url_fails() {
        assert!(has(&validate(&with(|v| v["skills"][0]["versions"][0]["url"] = "http://example.com/a.zip".into())), "https"));
    }

    #[test]
    fn note_must_say_not_verified_and_samples_must_be_marked() {
        assert!(has(&validate(&with(|v| v["catalog"]["note"] = "ok".into())), "not verified"));
        assert!(has(&validate(&with(|v| v["skills"][2]["sample"] = false.into())), "SAMPLE"));
    }

    #[test]
    fn page_has_the_required_statements_and_no_outside_requests() {
        let p = page("", "");
        assert!(p.contains("claim, not verified"));
        assert!(p.contains("cannot install anything"));
        assert!(p.contains("sample data"));
        for bad in ["http://", "<form", "type=\"password\"", "<iframe"] {
            assert!(!p.contains(bad), "{bad}");
        }
        let srcs: Vec<&str> = p.split("src=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
        assert!(srcs.iter().all(|s| !s.starts_with("http")), "{srcs:?}");
        let hrefs: Vec<&str> = p.split("href=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
        assert!(hrefs.iter().all(|h| !h.starts_with("http") || h.contains("github.com")), "{hrefs:?}");
    }

    #[test]
    fn page_and_script_make_no_requests_and_keep_no_state() {
        for banned in ["fetch(", "XMLHttpRequest", "sendBeacon", "WebSocket", "localStorage", "sessionStorage", "document.cookie", "innerHTML", "eval("] {
            assert!(!JS.contains(banned), "market.js uses {banned}");
        }
    }

    #[test]
    fn market_files_never_name_the_product() {
        for (what, s) in [("js", JS), ("css", CSS), ("catalog", CATALOG)] {
            assert!(!s.to_lowercase().contains("assistx") && !s.to_lowercase().contains("assistant-x"), "{what}");
        }
    }

    #[test]
    fn inline_json_cannot_close_the_script_block() {
        let s = with(|v| v["skills"][0]["description"] = "SAMPLE </script><b>".into());
        assert!(!s.replace('<', "\\u003c").contains("</script>"));
        assert!(!inline_json().contains("</"));
    }
}
