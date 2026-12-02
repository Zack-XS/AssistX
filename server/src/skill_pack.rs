//! Imported skills, the pure part: checks on names and paths, the inert `SKILL.md` frontmatter
//! reader, the bundle hash and the preview scan. No file or network access, no model call,
//! nothing here runs or expands imported text (docs/skills/marketplace.md).

use crate::util;
use serde_json::{Value, json};

pub const MAX_FILE: usize = 1 << 20;
pub const MAX_BUNDLE: usize = 5 << 20;
pub const MAX_FILES: usize = 200;
const MAX_PATH: usize = 200;
const MAX_FRONT: usize = 8 * 1024;
pub const MAX_DESC: usize = 1024;

/// Skill names follow the Agent Skills spec: 1 to 64 of `a-z 0-9 -`, no edge or double hyphen.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !n.starts_with('-')
        && !n.ends_with('-')
        && !n.contains("--")
}

/// Bidi controls, zero-width characters and the like: never allowed in a name or description.
fn sneaky(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}')
}

/// A path inside a bundle: relative, plain, no `..`, no hidden parts, no odd characters.
pub fn check_path(p: &str) -> Result<(), String> {
    if p.is_empty() || p.len() > MAX_PATH {
        return Err("path is empty or too long".into());
    }
    if p.starts_with('/') || p.contains('\\') || p.contains(':') || p.chars().any(|c| c.is_control() || sneaky(c)) {
        return Err(format!("path '{}' is not allowed", p.chars().take(60).collect::<String>()));
    }
    for part in p.split('/') {
        if part.is_empty() || part.starts_with('.') {
            return Err(format!("path '{}' is not allowed", p.chars().take(60).collect::<String>()));
        }
    }
    Ok(())
}

/// Hash of a whole bundle: for each file sorted by path, `path \0 sha256(file) \n`.
pub fn bundle_hash(files: &[(String, Vec<u8>)]) -> String {
    let mut v: Vec<(&str, String)> = files.iter().map(|(p, d)| (p.as_str(), util::sha256_hex(d))).collect();
    v.sort();
    let mut buf = vec![];
    for (p, h) in v {
        buf.extend_from_slice(p.as_bytes());
        buf.push(0);
        buf.extend_from_slice(h.as_bytes());
        buf.push(b'\n');
    }
    util::sha256_hex(&buf)
}

/// Checks the whole file set: count, sizes, paths, case-folded duplicates, a root `SKILL.md`.
pub fn check_files(files: &[(String, Vec<u8>)]) -> Result<(), String> {
    if files.is_empty() || files.len() > MAX_FILES {
        return Err(format!("a skill has 1 to {MAX_FILES} files"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut total = 0usize;
    for (p, d) in files {
        check_path(p)?;
        if d.len() > MAX_FILE {
            return Err(format!("a file is over {} KiB", MAX_FILE / 1024));
        }
        if d.contains(&0) {
            return Err("binary files are not accepted (text only)".into());
        }
        total += d.len();
        if !seen.insert(p.to_lowercase()) {
            return Err("two files have the same name (case ignored)".into());
        }
    }
    if total > MAX_BUNDLE {
        return Err(format!("the bundle is over {} MiB", MAX_BUNDLE / (1 << 20)));
    }
    if !files.iter().any(|(p, _)| p == "SKILL.md") {
        return Err("SKILL.md is missing at the top of the skill".into());
    }
    Ok(())
}

/// Scripts are kept as inert files. This only labels them for the preview.
pub fn is_script(path: &str, data: &[u8]) -> bool {
    let lower = path.to_lowercase();
    path.starts_with("scripts/")
        || data.starts_with(b"#!")
        || [".sh", ".bash", ".zsh", ".py", ".js", ".mjs", ".ts", ".rb", ".pl", ".ps1", ".bat", ".cmd"].iter().any(|e| lower.ends_with(e))
}

#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub name: String,
    pub description: String,
    pub license: String,
    pub compatibility: String,
    /// A request only. It is shown on the card and never grants anything.
    pub allowed_tools: String,
    /// Other top-level keys, names only. Never acted on.
    pub other_keys: Vec<String>,
    pub body: String,
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            return v[1..v.len() - 1].to_string();
        }
    }
    v.to_string()
}

/// Reads `name`, `description` and a few text keys from the frontmatter. A small flat reader on
/// purpose: no YAML library, so no anchors, tags or expansion. Block text (`|`, `>`) is joined.
pub fn parse_skill_md(text: &str) -> Result<Parsed, String> {
    let text = text.replace("\r\n", "\n");
    let rest = text.strip_prefix("---\n").ok_or("SKILL.md must start with a --- frontmatter block")?;
    let end = rest.find("\n---").ok_or("the frontmatter block is not closed with ---")?;
    let (front, after) = (&rest[..end], &rest[end + 4..]);
    if front.len() > MAX_FRONT {
        return Err("the frontmatter is too long".into());
    }
    if !after.is_empty() && !after.starts_with('\n') {
        return Err("the closing --- must be on its own line".into());
    }
    let body = after.strip_prefix('\n').unwrap_or(after);
    let mut p = Parsed { body: body.to_string(), ..Default::default() };
    let lines: Vec<&str> = front.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            continue; // belongs to a key we did not collect
        }
        let Some((key, val)) = line.split_once(':') else { return Err("a frontmatter line has no key".into()) };
        let key = key.trim().to_string();
        let mut val = val.trim().to_string();
        let block = matches!(val.as_str(), "|" | ">" | "|-" | ">-" | "|+" | ">+");
        if block || val.is_empty() {
            let mut parts = vec![];
            while i < lines.len() && (lines[i].starts_with(' ') || lines[i].starts_with('\t') || lines[i].trim().is_empty()) {
                parts.push(lines[i].trim());
                i += 1;
            }
            val = parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        } else {
            val = unquote(&val);
        }
        match key.as_str() {
            "name" => p.name = val,
            "description" => p.description = val,
            "license" => p.license = val,
            "compatibility" => p.compatibility = val,
            "allowed-tools" => p.allowed_tools = val,
            _ => p.other_keys.push(key.chars().take(40).collect()),
        }
    }
    if !valid_name(&p.name) {
        return Err("name must be 1 to 64 characters: a-z, 0-9 and single hyphens, not at the ends".into());
    }
    let d = p.description.trim();
    if d.is_empty() {
        return Err("description is missing".into());
    }
    if d.chars().count() > MAX_DESC {
        return Err(format!("description is over {MAX_DESC} characters"));
    }
    if d.chars().any(|c| c.is_control() || sneaky(c)) {
        return Err("description has control or hidden characters".into());
    }
    p.description = d.to_string();
    p.license = p.license.chars().take(100).collect();
    p.compatibility = p.compatibility.chars().take(500).collect();
    p.allowed_tools = p.allowed_tools.chars().take(500).collect();
    Ok(p)
}

/// Hints for the preview card, from the text alone. Never a decision.
pub fn scan(files: &[(String, Vec<u8>)], parsed: &Parsed) -> Value {
    let mut warnings = vec![];
    let scripts: Vec<&str> = files.iter().filter(|(p, d)| is_script(p, d)).map(|(p, _)| p.as_str()).collect();
    if !scripts.is_empty() {
        warnings.push(format!("{} script file(s) are stored but never run", scripts.len()));
    }
    let mut hosts = std::collections::BTreeSet::new();
    let mut hidden = false;
    for (_, d) in files {
        let t = String::from_utf8_lossy(d);
        hidden |= t.chars().any(sneaky);
        for w in t.split_whitespace() {
            if let Some(r) = w.trim_matches(|c: char| "()<>[]\"'`,;".contains(c)).strip_prefix("https://").or_else(|| w.strip_prefix("http://")) {
                hosts.insert(r.split(['/', ':', '?', '#']).next().unwrap_or("").chars().take(80).collect::<String>());
            }
        }
    }
    if !hosts.is_empty() {
        warnings.push("the text mentions web addresses; pages it points to are outside content".into());
    }
    if hidden {
        warnings.push("hidden or direction-changing characters found".into());
    }
    if parsed.body.lines().count() > 500 {
        warnings.push("SKILL.md body is over 500 lines".into());
    }
    if !parsed.allowed_tools.is_empty() {
        warnings.push("allowed-tools is a request only; it grants nothing".into());
    }
    json!({ "warnings": warnings, "scripts": scripts,
        "requests": { "allowed_tools_text": parsed.allowed_tools, "hosts_in_text": hosts.into_iter().collect::<Vec<_>>() },
        "other_keys": parsed.other_keys })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(name: &str, desc: &str) -> String {
        format!("---\nname: {name}\ndescription: {desc}\n---\n# Body\nDo the thing.\n")
    }

    #[test]
    fn names() {
        for ok in ["a", "meal-planner", "x1-2"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", "-a", "a-", "a--b", "A", "a_b", "a b", "../x", "a/b", &"a".repeat(65), "é"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(parse_skill_md(&md("Bad Name", "d")).is_err());
        assert!(parse_skill_md(&md("good-name", "d")).is_ok());
    }

    #[test]
    fn descriptions() {
        assert!(parse_skill_md(&md("a", &"x".repeat(1024))).is_ok());
        assert!(parse_skill_md(&md("a", &"x".repeat(1025))).is_err());
        assert!(parse_skill_md("---\nname: a\n---\nbody").is_err());
        assert!(parse_skill_md(&md("a", "hi\u{202E}there")).is_err());
        let p = parse_skill_md("---\nname: a\ndescription: >\n  one\n  two\nallowed-tools: shell\nx: &y [1]\n---\nB").unwrap();
        assert_eq!(p.description, "one two");
        assert_eq!(p.allowed_tools, "shell");
        assert_eq!(p.other_keys, vec!["x"]);
        assert!(parse_skill_md("no frontmatter").is_err());
        assert!(parse_skill_md("---\nname: a\ndescription: d\n").is_err());
    }

    #[test]
    fn paths() {
        for ok in ["SKILL.md", "scripts/run.sh", "references/a-b.md"] {
            assert!(check_path(ok).is_ok(), "{ok}");
        }
        for bad in ["", "/etc/passwd", "../x", "a/../b", "a//b", ".hidden", "a/.git/x", "a\\b", "C:x", "a\0b", "a/", "./a", &"p/".repeat(120)] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn file_set_limits() {
        let f = |p: &str, d: &str| (p.to_string(), d.as_bytes().to_vec());
        assert!(check_files(&[f("SKILL.md", "x")]).is_ok());
        assert!(check_files(&[f("a.md", "x")]).is_err(), "no SKILL.md");
        assert!(check_files(&[f("SKILL.md", "x"), f("a.md", "1"), f("A.md", "2")]).is_err(), "case duplicate");
        assert!(check_files(&[f("SKILL.md", "x\0")]).is_err());
        assert!(check_files(&[(String::from("SKILL.md"), vec![b'a'; MAX_FILE + 1])]).is_err());
        let many: Vec<_> = (0..201).map(|i| f(&format!("f{i}.md"), "x")).collect();
        assert!(check_files(&many).is_err());
    }

    #[test]
    fn hash_ignores_order_and_sees_changes() {
        let a = vec![("SKILL.md".to_string(), b"x".to_vec()), ("b.md".to_string(), b"y".to_vec())];
        let b = vec![a[1].clone(), a[0].clone()];
        assert_eq!(bundle_hash(&a), bundle_hash(&b));
        let c = vec![("SKILL.md".to_string(), b"x2".to_vec()), a[1].clone()];
        assert_ne!(bundle_hash(&a), bundle_hash(&c));
    }
}
