//! Install by URL: one HTTPS GET of one `SKILL.md`, as a core action (never the model).
//!
//! Same network path as `store::build_fetch`: the per-run allowlist proxy (own DNS, refuses
//! private addresses, GET only, port 443 only). Redirects are refused, the body is capped,
//! and the wait is capped. The bytes go to quarantine like any import (src/skills.rs).

use crate::{App, skill_pack};
use std::sync::Arc;

const MAX_URL: usize = 500;

/// HTTPS only, no user info, no whitespace or control characters, a real host.
pub fn check_url(url: &str) -> Result<(), String> {
    if url.len() > MAX_URL || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("the URL is too long or has odd characters".into());
    }
    let rest = url.strip_prefix("https://").ok_or("only https:// URLs are accepted")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.starts_with('.') {
        return Err("the URL needs a plain host".into());
    }
    Ok(())
}

/// Fetch `url` and return its bytes (at most 1 MiB). `expect_sha256` pins the bundle hash:
/// a single file is a bundle of one, `SKILL.md`. A mismatch fails closed, nothing is kept.
pub async fn fetch(app: &Arc<App>, url: &str, expect_sha256: Option<&str>) -> Result<Vec<u8>, String> {
    check_url(url)?;
    if let Some(p) = expect_sha256
        && (p.len() != 64 || !p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("sha256 must be 64 hex characters".into());
    }
    if !app.rate_ok("skill:fetch", 6) {
        return Err("rate_limited: too many fetches, wait a minute".into());
    }
    let px = crate::proxy::start(crate::proxy::Allow { hosts: vec!["*public*".into()], get_only: true }).await.map_err(|e| e.to_string())?;
    let (u, port) = (url.to_string(), px.port);
    let res = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(15)))
            .proxy(ureq::Proxy::new(&format!("http://127.0.0.1:{port}")).ok())
            .build()
            .into();
        let mut r = agent.get(&u).header("User-Agent", "agent-core-skill/0.1").call().map_err(|e| format!("fetch failed: {e}"))?;
        let status = r.status().as_u16();
        if (300..400).contains(&status) {
            return Err("the address redirects; redirects are refused. Use the final address".into());
        }
        if status != 200 {
            return Err(format!("the server answered HTTP {status}"));
        }
        let cap = skill_pack::MAX_FILE as u64;
        let body = r.body_mut().with_config().limit(cap + 1).read_to_vec().map_err(|e| format!("read failed: {e}"))?;
        if body.len() as u64 > cap {
            return Err("the file is over 1 MiB".into());
        }
        Ok(body)
    })
    .await
    .map_err(|e| e.to_string())?;
    drop(px);
    let body = res?;
    if let Some(p) = expect_sha256 {
        let got = skill_pack::bundle_hash(&[("SKILL.md".to_string(), body.clone())]);
        if !got.eq_ignore_ascii_case(p) {
            return Err("sha256 does not match the pin; nothing was kept".into());
        }
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert!(check_url("https://example.com/a/SKILL.md").is_ok());
        for bad in ["http://example.com/x", "ftp://x/y", "https://", "https://u:p@example.com/x", "https://a.com/x y", "https:///x", "file:///etc/passwd", &format!("https://a.com/{}", "x".repeat(600))] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }
}
