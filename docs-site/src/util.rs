//! Small path helpers: normalise `.`/`..` segments and decide whether a
//! resolved relative link stays inside `docs/`.

/// Normalise a path with `.` and `..` segments into a slash-joined list.
/// `base` is the source file's directory (slash-separated, e.g. "docs/plugins").
/// `rel` is the link destination (e.g. "../security/safety-rules.md").
pub fn resolve(base: &str, rel: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for seg in base.split('/') {
        if !seg.is_empty() {
            out.push(seg.to_string());
        }
    }
    // Leading slash = absolute from repo root; drop the base.
    if rel.starts_with('/') {
        out.clear();
    }
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s.to_string()),
        }
    }
    out
}

/// Things a page would load from another host when it is opened: `src`, `srcset`, `poster`,
/// `<link href>`, `<form action>`, CSS `url()` and `@import`. Plain `<a href>` links are not
/// loads and are fine. Returns each offending reference. The site promises no web requests
/// when it is read, so the build fails if this finds anything.
pub fn external_loads(text: &str) -> Vec<String> {
    fn remote(v: &str) -> bool {
        let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
        let l = v.to_ascii_lowercase();
        l.starts_with("http://") || l.starts_with("https://") || l.starts_with("//") || l.starts_with("ftp://")
    }
    let mut out = Vec::new();
    let lower = text.to_ascii_lowercase();
    // Attributes that load something.
    for attr in ["src=", "srcset=", "poster=", "action=", "data="] {
        let mut from = 0;
        while let Some(i) = lower[from..].find(attr) {
            let at = from + i;
            from = at + attr.len();
            // Whole attribute names only (not `data-x=` or `xsrc=`).
            if at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace() {
                continue;
            }
            let rest = &text[from..];
            let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'');
            let val: String = match q {
                Some(q) => rest[1..].chars().take_while(|c| *c != q).collect(),
                None => rest.chars().take_while(|c| !c.is_whitespace() && *c != '>').collect(),
            };
            if val.split(',').any(|part| remote(part.trim().split_whitespace().next().unwrap_or(""))) {
                out.push(format!("{attr}{val}"));
            }
        }
    }
    // <link ... href="http..."> (stylesheets, icons, preloads). Anchors are left alone.
    let mut from = 0;
    while let Some(i) = lower[from..].find("<link") {
        let start = from + i;
        let end = lower[start..].find('>').map(|e| start + e).unwrap_or(lower.len());
        let tag = &text[start..end];
        if let Some(h) = tag.to_ascii_lowercase().find("href=") {
            let v: String = tag[h + 5..].trim_start_matches(|c| c == '"' || c == '\'').chars().take_while(|c| *c != '"' && *c != '\'').collect();
            if remote(&v) {
                out.push(format!("<link href={v}"));
            }
        }
        from = end.max(start + 5);
    }
    // CSS.
    for key in ["url(", "@import"] {
        let mut from = 0;
        while let Some(i) = lower[from..].find(key) {
            let at = from + i + key.len();
            from = at;
            let v: String = text[at..].trim_start().chars().take_while(|c| *c != ')' && *c != ';').collect();
            if remote(&v) {
                out.push(format!("{key}{v}"));
            }
        }
    }
    out
}

/// True if a resolved path stays inside `docs/`.
pub fn inside_docs(segs: &[String]) -> bool {
    segs.first().map(|s| s == "docs").unwrap_or(false)
}

/// Join normalised segments into a slash path.
pub fn join(segs: &[String]) -> String {
    segs.join("/")
}

/// Split a URL into `(path, anchor)`. Anchor-only ("#x") -> ("", "#x").
pub fn split_anchor(url: &str) -> (&str, &str) {
    match url.find('#') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    }
}

/// True if a URL is absolute (not a relative link we touch).
pub fn is_absolute(url: &str) -> bool {
    url.starts_with("http://")
        || url.starts_with("https://")
        || url.starts_with("mailto:")
        || url.starts_with("tel:")
        || url.starts_with("data:")
        || url.starts_with("//")
}

/// Rewrite a relative `.md` link to `.html` for the built site.
/// Keeps the relative path string (input and output trees are isomorphic),
/// turns `README.md` into `index.html`, and keeps any `#anchor`.
/// Returns None if the link should not be rewritten (absolute, anchor-only,
/// non-`.md`, or a source-file link that escapes `docs/`).
pub fn rewrite_md_link(base: &str, url: &str) -> Option<String> {
    if is_absolute(url) {
        return None;
    }
    let (path, anchor) = split_anchor(url);
    if path.is_empty() {
        return None; // anchor-only
    }
    if !path.ends_with(".md") {
        return None; // e.g. runtime .yaml / source files: leave as-is
    }
    let target = resolve(base, path);
    if !inside_docs(&target) {
        return None; // points outside docs/ (a runtime/source file): leave as-is
    }
    let new_path = if target.join("/") == "docs/README.md" {
        // The docs index is docs.html at the site root.
        match path.strip_suffix("README.md") {
            Some(prefix) => format!("{prefix}docs.html"),
            None => "docs.html".to_string(),
        }
    } else if path == "README.md" {
        "index.html".to_string()
    } else if let Some(stripped) = path.strip_suffix("/README.md") {
        format!("{stripped}/index.html")
    } else if let Some(stripped) = path.strip_suffix(".md") {
        format!("{stripped}.html")
    } else {
        path.to_string()
    };
    Some(format!("{new_path}{anchor}"))
}

/// GitHub-style slug for a heading: lowercase, runs of non-[a-z0-9] -> '-'.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true; // suppress leading dashes
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_loads_finds_remote_loads_and_ignores_links() {
        assert!(external_loads(r#"<a href="https://github.com/x">x</a><img src="assets/a.png"><link rel="stylesheet" href="assets/main.css">"#).is_empty());
        assert!(external_loads("a{background:url(data:image/png;base64,AAA)}.b{background:url(../x.png)}").is_empty());
        assert_eq!(external_loads(r#"<img src="https://avatars.githubusercontent.com/u/1">"#).len(), 1);
        assert_eq!(external_loads(r#"<script src='//cdn.example.com/x.js'></script>"#).len(), 1);
        assert_eq!(external_loads(r#"<link rel="stylesheet" href="https://fonts.googleapis.com/css">"#).len(), 1);
        assert_eq!(external_loads(r#"<img srcset="a.png 1x, https://x.example/b.png 2x">"#).len(), 1);
        assert_eq!(external_loads("@import url(https://x.example/a.css);").len(), 1);
        assert_eq!(external_loads("@import \"https://x.example/a.css\";").len(), 1);
        assert_eq!(external_loads(r#"<div data-src="https://x.example/a.png">"#).len(), 0, "data attributes load nothing");
    }
}
