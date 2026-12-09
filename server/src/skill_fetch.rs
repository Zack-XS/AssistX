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
    let res = tokio::task::spawn_blocking(move || get_body(&u, Some(port))).await.map_err(|e| e.to_string())?;
    drop(px);
    let body = res?;
    check_pin(&body, expect_sha256)?;
    Ok(body)
}

pub(crate) fn check_pin(body: &[u8], expect_sha256: Option<&str>) -> Result<(), String> {
    if let Some(p) = expect_sha256 {
        let got = skill_pack::bundle_hash(&[("SKILL.md".to_string(), body.to_vec())]);
        if !got.eq_ignore_ascii_case(p) {
            return Err("sha256 does not match the pin; nothing was kept".into());
        }
    }
    Ok(())
}

/// A configured proxy that cannot be built is an error: never fall back to a direct fetch.
fn build_proxy(url: Option<String>) -> Result<Option<ureq::Proxy>, String> {
    url.map(|u| ureq::Proxy::new(&u).map_err(|e| format!("proxy unavailable, nothing fetched: {e}"))).transpose()
}

/// One GET. `proxy_port` is always `Some` in production (the private-address-refusing proxy);
/// tests pass `None` to reach a loopback stub server. No route or caller outside this file can.
fn get_body(u: &str, proxy_port: Option<u16>) -> Result<Vec<u8>, String> {
    let proxy = build_proxy(proxy_port.map(|p| format!("http://127.0.0.1:{p}")))?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .proxy(proxy)
        .build()
        .into();
    let mut r = agent.get(u).header("User-Agent", "agent-core-skill/0.1").call().map_err(|e| format!("fetch failed: {e}"))?;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxy_that_cannot_be_built_is_an_error_not_a_direct_fetch() {
        assert!(build_proxy(Some("http://".into())).unwrap_err().contains("proxy unavailable"));
        assert!(build_proxy(Some("http://127.0.0.1:8".into())).unwrap().is_some());
        assert!(build_proxy(None).unwrap().is_none());
    }

    #[test]
    fn urls() {
        assert!(check_url("https://example.com/a/SKILL.md").is_ok());
        for bad in ["http://example.com/x", "ftp://x/y", "https://", "https://u:p@example.com/x", "https://a.com/x y", "https:///x", "file:///etc/passwd", &format!("https://a.com/{}", "x".repeat(600))] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }

    /// Serve one canned response on loopback, return its URL.
    fn stub(resp: Vec<u8>) -> String {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = l.accept() {
                let mut buf = [0u8; 2048];
                let _ = c.read(&mut buf);
                let _ = c.write_all(&resp);
            }
        });
        format!("http://127.0.0.1:{port}/SKILL.md")
    }
    fn ok(body: &[u8]) -> Vec<u8> {
        let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
        r.extend_from_slice(body);
        r
    }
    const MD: &str = "---\nname: stubbed\ndescription: from a stub\n---\nHello\n";

    #[test]
    fn success_reaches_quarantine_and_pin_match() {
        let body = get_body(&stub(ok(MD.as_bytes())), None).unwrap();
        assert_eq!(body, MD.as_bytes());
        let pin = skill_pack::bundle_hash(&[("SKILL.md".to_string(), body.clone())]);
        assert!(check_pin(&body, Some(&pin)).is_ok());
        assert!(check_pin(&body, Some(&pin.to_uppercase())).is_ok());
        assert!(check_pin(&body, None).is_ok());
        // the bytes then go through the same import as a pasted file
        let app = App::new(
            {
                let mut c = crate::config::Config::from_env();
                c.data_dir = std::env::temp_dir().join(format!("skfetch-{}", crate::util::random_hex(4)));
                c.server_dir = c.data_dir.clone();
                std::fs::create_dir_all(&c.data_dir).unwrap();
                c.model.kind = "mock".into();
                c
            },
            crate::db::Db::open_memory().unwrap(),
            Arc::new(crate::model::Mock::new(&[])),
        );
        let v = crate::skills::import_files(&app, vec![("SKILL.md".to_string(), body)], "https://example.com/SKILL.md").unwrap();
        assert_eq!(v["bundle_sha256"].as_str().unwrap(), pin);
        assert_eq!(crate::skills::by_id(&app, v["id"].as_str().unwrap()).unwrap().status, "quarantined");
    }

    #[test]
    fn pin_mismatch_fails_closed() {
        let wrong = "0".repeat(64);
        assert!(check_pin(MD.as_bytes(), Some(&wrong)).unwrap_err().contains("does not match"));
    }

    #[test]
    fn redirect_is_refused() {
        let e = get_body(&stub(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()), None).unwrap_err();
        assert!(e.contains("redirects"), "{e}");
    }

    #[test]
    fn non_200_is_refused() {
        let e = get_body(&stub(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()), None).unwrap_err();
        assert!(e.contains("404"), "{e}");
    }

    #[test]
    fn oversize_is_refused() {
        let big = vec![b'a'; skill_pack::MAX_FILE + 10];
        let e = get_body(&stub(ok(&big)), None).unwrap_err();
        assert!(e.contains("1 MiB") || e.contains("read failed"), "{e}");
    }
}
