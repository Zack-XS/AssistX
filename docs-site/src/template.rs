//! The one HTML template that wraps every page, plus the sidebar renderer.

use crate::model::{PageRef, Section};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Runs in `<head>` before the CSS paints, so a saved light/dark choice shows
/// at once with no flash. Shared by the home page and every docs page.
/// For `file://`, where each page has its own storage, the choice also rides
/// along in `?theme=` on links and in `window.name`.
pub const THEME_BOOT: &str = r#"<script>(function(){var v,m=/[?&]theme=(light|dark)/.exec(location.search)||/ax-theme=(light|dark)/.exec(window.name||'');try{v=localStorage.getItem('assistx-theme')||localStorage.getItem('assistx-docs-theme');}catch(e){}if((location.protocol==='file:'&&m)||(v!=='light'&&v!=='dark'))v=m&&m[1];var r=document.documentElement;if(v==='light'||v==='dark')r.setAttribute('data-theme',v);r.classList.add('js');if(!(window.matchMedia&&matchMedia('(prefers-reduced-motion: reduce)').matches))r.classList.add('motion');})();</script>"#;

/// The one top bar used by the home page and every docs page, so the two feel
/// like one site. `current` is "home" or "docs". `menu_svg` adds the phone
/// menu button that opens the docs sidebar.
pub fn site_nav(root: &str, current: &str, sun_svg: &str, moon_svg: &str, menu_svg: Option<&str>) -> String {
    let home_cur = if current == "home" { r#" aria-current="page""# } else { "" };
    let docs_cur = if current == "docs" { r#" aria-current="page""# } else { "" };
    let market_cur = if current == "market" { r#" aria-current="page""# } else { "" };
    let menu = match menu_svg {
        Some(svg) => format!(r#"<button class="iconbtn menu-btn" type="button" aria-label="Open navigation"><span class="icon">{svg}</span></button>"#),
        None => String::new(),
    };
    format!(
        r#"<header class="hm-nav">
  {menu}<a class="hm-logo" href="{root}index.html"><span class="hm-mark" aria-hidden="true"></span>AssistX</a>
  <nav aria-label="Main">
    <a href="{root}index.html"{home_cur}>Home</a>
    <a href="{root}docs.html"{docs_cur}>Docs</a>
    <a href="{root}market/index.html"{market_cur}>Skills</a>
    <a class="gh" href="{repo}" target="_blank" rel="noopener noreferrer" aria-label="GitHub">{gh}<span>GitHub</span></a>
  </nav>
  <button class="iconbtn theme-btn" type="button" aria-label="Dark theme" aria-pressed="false"><span class="icon sun">{sun_svg}</span><span class="icon moon">{moon_svg}</span></button>{cta}
</header>"#,
        repo = crate::github::REPO_URL,
        gh = crate::home::gh_mark("nav"),
        // The home page adds a button to the last section, where the download is.
        cta = if current == "home" { r##"<a class="hm-navcta" href="#get">Get the app</a>"## } else { "" },
    )
}

/// What a docs page shows around its body: where it sits, what is on it, and
/// what comes before and after it.
#[derive(Default)]
pub struct Extra {
    /// `(title, href)` of the section this page is in, for the breadcrumb.
    pub crumb: Option<(String, String)>,
    /// `(level, id, text)` of the page's h2 and h3 headings.
    pub toc: Vec<(u8, String, String)>,
    /// Neighbouring pages in the section: `(title, href)`.
    pub prev: Option<(String, String)>,
    pub next: Option<(String, String)>,
    /// Page is `docs.html`: no breadcrumb.
    pub is_docs_home: bool,
}

fn crumb(root: &str, e: &Extra) -> String {
    if e.is_docs_home {
        return String::new();
    }
    let mut s = format!(r#"<nav class="crumb" aria-label="Breadcrumb"><a href="{root}docs.html">Docs</a>"#);
    if let Some((t, h)) = &e.crumb {
        s.push_str(&format!(r#"<span aria-hidden="true">/</span><a href="{root}{h}">{}</a>"#, esc(t)));
    }
    s.push_str("</nav>");
    s
}

fn toc(e: &Extra) -> String {
    if e.toc.len() < 3 {
        return String::new();
    }
    let mut s = String::from(r#"<aside class="toc" aria-label="On this page"><p class="toc-title">On this page</p><ul>"#);
    for (lvl, id, text) in &e.toc {
        s.push_str(&format!(r##"<li class="l{lvl}"><a href="#{id}">{}</a></li>"##, esc(text)));
    }
    s.push_str("</ul></aside>");
    s
}

fn pager(root: &str, e: &Extra) -> String {
    if e.prev.is_none() && e.next.is_none() {
        return String::new();
    }
    let mut s = String::from(r#"<nav class="pager" aria-label="Previous and next page">"#);
    match &e.prev {
        Some((t, h)) => s.push_str(&format!(r#"<a class="prev" href="{root}{h}"><span class="dir">Previous</span><span class="ttl">{}</span></a>"#, esc(t))),
        None => s.push_str(r#"<span></span>"#),
    }
    if let Some((t, h)) = &e.next {
        s.push_str(&format!(r#"<a class="next" href="{root}{h}"><span class="dir">Next</span><span class="ttl">{}</span></a>"#, esc(t)));
    }
    s.push_str("</nav>");
    s
}

/// A full HTML page. `root` is the path from this page to the site root
/// (e.g. "" for index.html, "../" for a page one folder deep).
pub fn page(
    title: &str,
    description: &str,
    root: &str,
    sidebar: &str,
    body: &str,
    menu_svg: &str,
    sun_svg: &str,
    moon_svg: &str,
    extra: &Extra,
) -> String {
    let t = esc(title);
    let d = esc(description);
    let has_toc = extra.toc.len() >= 3;
    let main_cls = if has_toc { "main has-toc" } else { "main" };
    format!(
        r##"<!doctype html>
<html lang="en" data-root="{root}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="{d}">
<title>{t} · AssistX docs</title>
<meta name="color-scheme" content="light dark">
<meta name="theme-color" content="#FAFAFA" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#000000" media="(prefers-color-scheme: dark)">
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Ccircle cx='16' cy='16' r='12' fill='%23888'/%3E%3C/svg%3E">
<link rel="stylesheet" href="{root}assets/tokens.css">
<link rel="stylesheet" href="{root}assets/main.css">
{boot}
</head>
<body class="docs">
<a class="skip" href="#main">Skip to content</a>
{nav}
<aside class="sidebar" id="sidebar">
  <div class="search">
    <label class="sr-only" for="q">Search docs</label>
    <span class="sicon" aria-hidden="true"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg></span>
    <input id="q" type="search" placeholder="Search docs" autocomplete="off" aria-keyshortcuts="/">
    <kbd class="skey" aria-hidden="true">/</kbd>
    <div id="qstat" class="sr-only" role="status"></div>
    <ul id="results" hidden></ul>
  </div>
  <nav class="nav" aria-label="Docs">{sidebar}</nav>
</aside>
<div class="scrim" id="scrim"></div>
<main class="{main_cls}" id="main" tabindex="-1">
  <article class="prose">
{crumb}
{body}
{pager}
  </article>
{toc}
</main>
<script src="{root}assets/app.js" defer></script>
</body>
</html>
"##,
        t = t,
        d = d,
        root = root,
        boot = THEME_BOOT,
        nav = site_nav(root, "docs", sun_svg, moon_svg, Some(menu_svg)),
        sidebar = sidebar,
        body = body,
        main_cls = main_cls,
        crumb = crumb(root, extra),
        pager = pager(root, extra),
        toc = toc(extra),
    )
}

/// Render the sidebar. `active` is the output-rel of the current page (so its
/// link is marked active). `home_active` marks the home link. `chev` is the
/// chevron icon that opens and closes a section. The section holding the
/// current page starts open; the others start closed once the script runs.
pub fn render_sidebar(
    sections: &[Section],
    about: &[PageRef],
    active: &str,
    root: &str,
    home_active: bool,
    chev: &str,
) -> String {
    let mut out = String::new();
    let cur = |on: bool| if on { r#" aria-current="page""# } else { "" };
    out.push_str(&format!(
        r#"<div class="section top"><a class="pl mobile-only" href="{root}index.html">Home</a><a class="pl{a}" href="{root}docs.html"{c}>Docs home</a></div>"#,
        a = if home_active { " active" } else { "" },
        c = cur(home_active),
    ));
    for (n, s) in sections.iter().enumerate() {
        let here = active == s.index_rel || s.pages.iter().any(|p| p.output_rel == active);
        let title_cls = if active == s.index_rel { "stitle active" } else { "stitle" };
        if s.pages.is_empty() {
            out.push_str(&format!(
                r#"<div class="section"><div class="shead"><a class="{title_cls}" id="st{n}" href="{root}{idx}"{c}>{title}</a></div></div>"#,
                idx = s.index_rel,
                c = cur(active == s.index_rel),
                title = esc(&s.title),
            ));
            continue;
        }
        out.push_str(&format!(
            r#"<div class="section{open}" role="group" aria-labelledby="st{n}"><div class="shead"><a class="{title_cls}" id="st{n}" href="{root}{idx}"{c}>{title}</a><button class="schev" type="button" aria-expanded="{exp}" aria-controls="sl{n}" aria-label="Pages in {title}"><span class="icon" aria-hidden="true">{chev}</span></button></div><div class="plist" id="sl{n}">"#,
            open = if here { " open" } else { "" },
            exp = if here { "true" } else { "false" },
            idx = s.index_rel,
            c = cur(active == s.index_rel),
            title = esc(&s.title),
        ));
        for p in &s.pages {
            out.push_str(&format!(
                r#"<a class="pl{a}" href="{root}{href}"{c}>{name}</a>"#,
                a = if active == p.output_rel { " active" } else { "" },
                href = p.output_rel,
                c = cur(active == p.output_rel),
                name = esc(&p.title)
            ));
        }
        out.push_str("</div></div>");
    }
    if !about.is_empty() {
        let here = about.iter().any(|p| p.output_rel == active);
        out.push_str(&format!(
            r#"<div class="section{open}" role="group" aria-labelledby="st-about"><div class="shead"><span class="stitle" id="st-about">About these docs</span><button class="schev" type="button" aria-expanded="{exp}" aria-controls="sl-about" aria-label="Pages in About these docs"><span class="icon" aria-hidden="true">{chev}</span></button></div><div class="plist" id="sl-about">"#,
            open = if here { " open" } else { "" },
            exp = if here { "true" } else { "false" },
        ));
        for p in about {
            out.push_str(&format!(
                r#"<a class="pl{a}" href="{root}{href}"{c}>{name}</a>"#,
                a = if active == p.output_rel { " active" } else { "" },
                href = p.output_rel,
                c = cur(active == p.output_rel),
                name = esc(&p.title)
            ));
        }
        out.push_str("</div></div>");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(t: &str, h: &str) -> PageRef {
        PageRef { title: t.into(), order: 0, output_rel: h.into() }
    }

    #[test]
    fn only_the_section_with_the_current_page_starts_open() {
        let secs = vec![
            Section { title: "A".into(), order: 1, index_rel: "a/index.html".into(), pages: vec![pr("A1", "a/one.html")] },
            Section { title: "B".into(), order: 2, index_rel: "b/index.html".into(), pages: vec![pr("B1", "b/one.html")] },
        ];
        let html = render_sidebar(&secs, &[], "b/one.html", "../", false, "<svg></svg>");
        assert!(html.contains(r#"class="section open" role="group" aria-labelledby="st1""#));
        assert!(html.contains(r#"class="section" role="group" aria-labelledby="st0""#));
        assert!(html.contains(r#"aria-expanded="true""#) && html.contains(r#"aria-expanded="false""#));
        assert!(html.contains(r#"aria-current="page""#));
        assert!(html.contains("mobile-only"), "Home link for the phone menu");
    }

    #[test]
    fn page_furniture_is_built_from_extra() {
        let e = Extra {
            crumb: Some(("Overview".into(), "overview/index.html".into())),
            toc: vec![(2, "a".into(), "A".into()), (2, "b".into(), "B".into()), (3, "c".into(), "C".into())],
            prev: Some(("Before".into(), "x/before.html".into())),
            next: Some(("After".into(), "x/after.html".into())),
            is_docs_home: false,
        };
        let html = page("T", "d", "../", "", "<h1>T</h1>", "", "", "", &e);
        assert!(html.contains(r#"class="main has-toc""#) && html.contains("On this page"));
        assert!(html.contains("Breadcrumb") && html.contains("Overview"));
        assert!(html.contains(r#"class="prev" href="../x/before.html""#) && html.contains(r#"class="next" href="../x/after.html""#));
        let bare = page("T", "d", "", "", "", "", "", "", &Extra::default());
        assert!(!bare.contains("On this page") && !bare.contains("pager"));
    }
}
