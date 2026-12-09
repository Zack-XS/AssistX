//! agent-node: connects this computer to your assistant server (docs/11).
//!
//! It dials out to the server and keeps asking for work (a long poll), so it works behind any
//! router and the server never reaches in. Each job is one file tool: list, read, search, write,
//! copy, move, delete. Every path is checked here, on this computer, against the folders you
//! allowed (`roots`), and key folders such as `.ssh` are always refused. The server asks you
//! before anything that changes files; `--read-only` refuses those here as well.
//!
//!   agent-node setup --server http://192.168.1.10:8790 --token tok_... [--root ~/Documents]... [--read-only]
//!   agent-node install      start now and at every login (launchd, systemd --user, or a Windows task)
//!   agent-node run          run in this window (what the service runs)
//!   agent-node status       show the settings and test the connection
//!   agent-node uninstall    stop starting at login

use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const READ_DEFAULT: u64 = 200 * 1024;
const READ_MAX: u64 = 1024 * 1024;
const WRITE_MAX: usize = 5 * 1024 * 1024;
const SEARCH_TEXT_MAX: u64 = 2 * 1024 * 1024;

/// Folder names that are never opened, wherever they are: keys, tokens, browser and system secrets.
const DENY: &[&str] = &[
    ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".password-store", ".netrc", ".git-credentials", ".npmrc", ".pypirc",
    "Keychains", "Cookies", "Credentials", "Protect", "agent-node",
];
/// Skipped when searching (huge and never what you want), but still readable on purpose.
const SKIP_SEARCH: &[&str] = &["node_modules", ".git", "target", "Library", "AppData", ".cache", ".Trash", "$Recycle.Bin"];

// ---------------- settings ----------------

#[derive(Clone)]
struct Config {
    server: String,
    token: String,
    roots: Vec<PathBuf>,
    read_only: bool,
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

fn config_dir() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home).join("agent-node")
    } else {
        home().join(".config").join("agent-node")
    }
}

fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

fn load_config() -> Result<Config, String> {
    let text = fs::read_to_string(config_path()).map_err(|_| format!("No settings yet. Run: agent-node setup --server URL --token TOKEN\n(looked for {})", config_path().display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("settings file is broken: {e}"))?;
    let roots = v["roots"].as_array().map(|a| a.iter().filter_map(|r| r.as_str()).map(expand).collect()).unwrap_or_else(|| vec![home()]);
    Ok(Config {
        server: v["server"].as_str().unwrap_or("").trim_end_matches('/').to_string(),
        token: v["token"].as_str().unwrap_or("").to_string(),
        roots,
        read_only: v["read_only"].as_bool().unwrap_or(false),
    })
}

fn save_config(c: &Config) -> Result<(), String> {
    fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    let v = json!({ "server": c.server, "token": c.token, "read_only": c.read_only,
        "roots": c.roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>() });
    let p = config_path();
    fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600)); // the token is in here
    }
    Ok(())
}

fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if p == "~" {
        return home();
    }
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        return home().join(rest);
    }
    PathBuf::from(p)
}

// ---------------- paths: the one gate ----------------

fn denied(p: &Path) -> bool {
    p.components().any(|c| matches!(c, Component::Normal(n) if DENY.iter().any(|d| n.to_string_lossy().eq_ignore_ascii_case(d))))
}

fn real_roots(c: &Config) -> Vec<PathBuf> {
    c.roots.iter().filter_map(|r| fs::canonicalize(r).ok()).collect()
}

/// Turn a path from the server into a real path inside an allowed folder, or refuse.
/// `must_exist = false` is for something about to be made: then its parent must exist.
fn resolve(c: &Config, raw: &str, must_exist: bool) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("path is required".into());
    }
    let roots = real_roots(c);
    let first = roots.first().cloned().ok_or("no allowed folder exists on this computer")?;
    let p = expand(raw);
    let p = if p.is_absolute() { p } else { first.join(p) };
    // Links and `..` are settled by the system before the check, so they cannot lead outside.
    let real = if must_exist || p.exists() {
        fs::canonicalize(&p).map_err(|_| format!("not found: {raw}"))?
    } else {
        let name = p.file_name().ok_or("bad path")?;
        if name == ".." || name == "." {
            return Err("bad path".into());
        }
        let parent = p.parent().ok_or("bad path")?;
        fs::canonicalize(parent).map_err(|_| format!("folder not found: {}", parent.display()))?.join(name)
    };
    if !roots.iter().any(|r| real.starts_with(r)) {
        return Err(format!("{raw} is outside the folders this computer allows ({})", roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(", ")));
    }
    if denied(&real) {
        return Err(format!("{raw} is in a protected folder (keys and secrets are never opened)"));
    }
    Ok(real)
}

fn is_root(c: &Config, p: &Path) -> bool {
    real_roots(c).iter().any(|r| r == p)
}

// ---------------- tools ----------------

fn secs(t: std::io::Result<std::time::SystemTime>) -> Value {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| json!(d.as_secs())).unwrap_or(Value::Null)
}

fn entry(name: String, p: &Path) -> Value {
    let lm = fs::symlink_metadata(p);
    let kind = match &lm { Ok(m) if m.file_type().is_symlink() => "link", Ok(m) if m.is_dir() => "folder", Ok(_) => "file", Err(_) => "unknown" };
    let m = fs::metadata(p).ok();
    json!({ "name": name, "kind": kind, "size": m.as_ref().filter(|m| m.is_file()).map(|m| m.len()), "modified": m.map(|m| secs(m.modified())).unwrap_or(Value::Null) })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for ch in b.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= ch.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn str_arg<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> {
    a[k].as_str().ok_or_else(|| format!("missing '{k}'"))
}

fn copy_tree(from: &Path, to: &Path, count: &mut usize) -> Result<(), String> {
    if *count > 20_000 {
        return Err("more than 20000 files; copy smaller parts".into());
    }
    let m = fs::symlink_metadata(from).map_err(|e| e.to_string())?;
    if m.file_type().is_symlink() {
        return Ok(()); // links are not followed when copying folders
    }
    if m.is_dir() {
        if denied(from) {
            return Ok(());
        }
        fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for e in fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            copy_tree(&e.path(), &to.join(e.file_name()), count)?;
        }
    } else {
        fs::copy(from, to).map_err(|e| format!("{}: {e}", from.display()))?;
        *count += 1;
    }
    Ok(())
}

fn search(c: &Config, a: &Value) -> Result<Value, String> {
    let root = resolve(c, a["path"].as_str().unwrap_or("~"), true)?;
    let name = a["name"].as_str().map(|s| s.to_lowercase()).filter(|s| !s.is_empty());
    let text = a["text"].as_str().map(|s| s.to_lowercase()).filter(|s| !s.is_empty());
    if name.is_none() && text.is_none() {
        return Err("give name and/or text to look for".into());
    }
    let max = a["max"].as_u64().unwrap_or(50).clamp(1, 200) as usize;
    let (start, mut seen, mut found, mut stack) = (Instant::now(), 0usize, vec![], vec![root]);
    let mut stopped = None;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if found.len() >= max { stopped = Some("enough results"); break; }
            if seen > 100_000 || start.elapsed() > Duration::from_secs(25) { stopped = Some("searched for too long; narrow the folder"); break; }
            let p = e.path();
            let fname = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() || denied(&p) { continue; }
            if ft.is_dir() {
                if !fname.starts_with('.') && !SKIP_SEARCH.contains(&fname.as_str()) { stack.push(p); }
                continue;
            }
            if name.as_ref().is_some_and(|n| !fname.to_lowercase().contains(n.as_str())) { continue; }
            let mut line = None;
            if let Some(t) = &text {
                let Ok(m) = e.metadata() else { continue };
                if m.len() > SEARCH_TEXT_MAX { continue; }
                let Ok(bytes) = fs::read(&p) else { continue };
                if bytes.iter().take(4096).any(|b| *b == 0) { continue; } // looks binary
                let body = String::from_utf8_lossy(&bytes);
                match body.lines().enumerate().find(|(_, l)| l.to_lowercase().contains(t.as_str())) {
                    Some((n, l)) => line = Some(json!({ "line": n + 1, "text": l.trim().chars().take(200).collect::<String>() })),
                    None => continue,
                }
            }
            let mut v = entry(fname, &p);
            v["path"] = json!(p.display().to_string());
            if let Some(l) = line { v["match"] = l; }
            found.push(v);
        }
        if stopped.is_some() { break; }
    }
    Ok(json!({ "results": found, "looked_at": seen, "stopped": stopped }))
}

fn hostname() -> String {
    if let Ok(h) = std::env::var("COMPUTERNAME") { return h; }
    std::process::Command::new("hostname").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|h| !h.is_empty()).unwrap_or_else(|| "computer".into())
}

fn info(c: &Config) -> Value {
    json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "hostname": hostname(), "version": VERSION,
        "user": std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default(), "home": home().display().to_string(),
        "roots": c.roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>(), "read_only": c.read_only })
}

/// Run one job. Everything that changes files is refused when read-only.
fn run_tool(c: &Config, tool: &str, a: &Value) -> Result<Value, String> {
    let writes = matches!(tool, "write" | "mkdir" | "copy" | "move" | "delete");
    if writes && c.read_only {
        return Err("this computer is read-only (its owner set --read-only)".into());
    }
    match tool {
        "info" => Ok(info(c)),
        "list" => {
            let p = resolve(c, a["path"].as_str().unwrap_or("~"), true)?;
            let hidden = a["hidden"].as_bool().unwrap_or(false);
            let mut items: Vec<Value> = fs::read_dir(&p).map_err(|e| format!("{}: {e}", p.display()))?.flatten()
                .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
                .filter(|(n, p)| (hidden || !n.starts_with('.')) && !denied(p))
                .map(|(n, p)| entry(n, &p)).collect();
            items.sort_by(|x, y| (x["kind"] != "folder").cmp(&(y["kind"] != "folder")).then(x["name"].as_str().cmp(&y["name"].as_str())));
            let total = items.len();
            items.truncate(1000);
            Ok(json!({ "path": p.display().to_string(), "items": items, "total": total }))
        }
        "stat" => {
            let p = resolve(c, str_arg(a, "path")?, true)?;
            let mut v = entry(p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), &p);
            v["path"] = json!(p.display().to_string());
            Ok(v)
        }
        "read" => {
            let p = resolve(c, str_arg(a, "path")?, true)?;
            let mut f = fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            let size = f.metadata().map(|m| m.len()).unwrap_or(0);
            if f.metadata().map(|m| m.is_dir()).unwrap_or(false) {
                return Err("that is a folder; use list".into());
            }
            let offset = a["offset"].as_u64().unwrap_or(0).min(size);
            let max = a["max_bytes"].as_u64().unwrap_or(READ_DEFAULT).clamp(1, READ_MAX);
            f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let mut buf = vec![];
            f.take(max).read_to_end(&mut buf).map_err(|e| e.to_string())?;
            let more = offset + (buf.len() as u64) < size;
            let mut v = json!({ "path": p.display().to_string(), "size": size, "offset": offset, "bytes": buf.len(), "more": more });
            match String::from_utf8(buf) {
                Ok(t) if !t.contains('\0') => { v["encoding"] = json!("text"); v["content"] = json!(t); }
                Ok(t) => { v["encoding"] = json!("base64"); v["content"] = json!(base64(t.as_bytes())); }
                Err(e) => {
                    let b = e.into_bytes();
                    // A cut in the middle of a letter is still text.
                    match std::str::from_utf8(&b[..b.len().saturating_sub(3)]) {
                        Ok(_) if b.len() > 3 && !b.contains(&0) => { v["encoding"] = json!("text"); v["content"] = json!(String::from_utf8_lossy(&b)); }
                        _ => { v["encoding"] = json!("base64"); v["content"] = json!(base64(&b)); }
                    }
                }
            }
            Ok(v)
        }
        "search" => search(c, a),
        "write" => {
            let p = resolve(c, str_arg(a, "path")?, false)?;
            let content = str_arg(a, "content")?;
            if content.len() > WRITE_MAX {
                return Err("at most 5 MB at a time".into());
            }
            if p.is_dir() {
                return Err("that is a folder".into());
            }
            let existed = p.exists();
            let mut f = fs::OpenOptions::new().create(true).write(true).append(a["append"] == true).truncate(a["append"] != true).open(&p).map_err(|e| e.to_string())?;
            f.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
            Ok(json!({ "path": p.display().to_string(), "bytes": content.len(), "replaced": existed && a["append"] != true }))
        }
        "mkdir" => {
            // The deepest folder that exists must be inside a root; then make the rest.
            let raw = expand(str_arg(a, "path")?);
            let mut base = raw.clone();
            while !base.exists() { base = base.parent().ok_or("bad path")?.to_path_buf(); }
            resolve(c, &base.display().to_string(), true)?;
            if raw.components().any(|c| matches!(c, Component::ParentDir)) || denied(&raw) {
                return Err("bad path".into());
            }
            fs::create_dir_all(&raw).map_err(|e| e.to_string())?;
            Ok(json!({ "made": resolve(c, &raw.display().to_string(), true)?.display().to_string() }))
        }
        "copy" => {
            let from = resolve(c, str_arg(a, "from")?, true)?;
            let mut to = resolve(c, str_arg(a, "to")?, false)?;
            if to.is_dir() { to = to.join(from.file_name().ok_or("bad path")?); }
            if to.exists() && a["overwrite"] != true { return Err(format!("{} exists; pass overwrite: true to replace it", to.display())); }
            if to.starts_with(&from) { return Err("cannot copy a folder into itself".into()); }
            let mut n = 0;
            copy_tree(&from, &to, &mut n)?;
            Ok(json!({ "from": from.display().to_string(), "to": to.display().to_string(), "files": n.max(1) }))
        }
        "move" => {
            let from = resolve(c, str_arg(a, "from")?, true)?;
            let mut to = resolve(c, str_arg(a, "to")?, false)?;
            if to.is_dir() { to = to.join(from.file_name().ok_or("bad path")?); }
            if to.exists() { return Err(format!("{} exists already", to.display())); }
            if is_root(c, &from) { return Err("an allowed folder itself cannot be moved".into()); }
            if fs::rename(&from, &to).is_err() {
                let mut n = 0;
                copy_tree(&from, &to, &mut n)?;
                if from.is_dir() { fs::remove_dir_all(&from) } else { fs::remove_file(&from) }.map_err(|e| e.to_string())?;
            }
            Ok(json!({ "from": from.display().to_string(), "to": to.display().to_string() }))
        }
        "delete" => {
            let p = resolve(c, str_arg(a, "path")?, true)?;
            if is_root(c, &p) { return Err("an allowed folder itself cannot be deleted".into()); }
            if p.is_dir() {
                if a["recursive"] == true { fs::remove_dir_all(&p) } else { fs::remove_dir(&p) }.map_err(|e| format!("{e} (a full folder needs recursive: true)"))?;
            } else {
                fs::remove_file(&p).map_err(|e| e.to_string())?;
            }
            Ok(json!({ "deleted": p.display().to_string() }))
        }
        other => Err(format!("this computer has no tool '{other}' (update agent-node?)")),
    }
}

// ---------------- talking to the server ----------------

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(secs))).http_status_as_error(false).build().into()
}

fn post(c: &Config, path: &str, body: &Value, secs: u64) -> Result<(u16, String), String> {
    let mut r = agent(secs).post(&format!("{}{path}", c.server)).header("Authorization", &format!("Bearer {}", c.token))
        .header("Content-Type", "application/json").header("User-Agent", &format!("agent-node/{VERSION} ({})", std::env::consts::OS))
        .send(body.to_string()).map_err(|e| e.to_string())?;
    let s = r.status().as_u16();
    Ok((s, r.body_mut().read_to_string().unwrap_or_default()))
}

fn log(msg: &str) {
    let t = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    eprintln!("[{t}] {msg}");
}

fn run() -> Result<(), String> {
    let c = load_config()?;
    log(&format!("agent-node {VERSION} connecting to {} (allowed: {})", c.server, c.roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(", ")));
    let mut wait = 2;
    let mut said_online = false;
    let me = info(&c); // once: it does not change while running
    loop {
        match post(&c, "/v1/nodes/work/poll", &me, 40) {
            Ok((200, body)) => {
                wait = 2;
                let job: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let (id, tool) = (job["id"].as_str().unwrap_or(""), job["tool"].as_str().unwrap_or(""));
                // A crash in one job must not stop the program.
                let out = std::panic::catch_unwind(|| run_tool(&c, tool, &job["args"])).unwrap_or_else(|_| Err("the tool crashed".into()));
                log(&format!("{tool}: {}", if out.is_ok() { "ok" } else { "refused or failed" }));
                let answer = match out { Ok(v) => json!({ "ok": true, "result": v }), Err(e) => json!({ "ok": false, "error": e }) };
                let _ = post(&c, &format!("/v1/nodes/work/{id}"), &answer, 30);
            }
            Ok((204, _)) => {
                wait = 2;
                if !said_online { log("connected; waiting for work"); said_online = true; }
            }
            Ok((401 | 403, _)) => return Err("The server refused this token (revoked, or not a node token). Make a new one and run setup again.".into()),
            Ok((code, _)) => { log(&format!("server answered {code}; trying again in {wait} s")); std::thread::sleep(Duration::from_secs(wait)); wait = (wait * 2).min(60); said_online = false; }
            Err(e) => { log(&format!("cannot reach the server ({e}); trying again in {wait} s")); std::thread::sleep(Duration::from_secs(wait)); wait = (wait * 2).min(60); said_online = false; }
        }
    }
}

// ---------------- setup and autostart ----------------

fn installed_exe() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home).join("agent-node").join("agent-node.exe")
    } else {
        home().join(".local").join("bin").join("agent-node")
    }
}

fn sh(cmd: &str, args: &[&str]) -> bool {
    std::process::Command::new(cmd).args(args).status().map(|s| s.success()).unwrap_or(false)
}

fn install() -> Result<(), String> {
    load_config()?;
    let exe = installed_exe();
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    fs::create_dir_all(exe.parent().unwrap()).map_err(|e| e.to_string())?;
    if fs::canonicalize(&me).ok() != fs::canonicalize(&exe).ok() {
        let tmp = exe.with_extension("new");
        fs::copy(&me, &tmp).map_err(|e| format!("copy to {}: {e}", exe.display()))?;
        fs::rename(&tmp, &exe).map_err(|e| e.to_string())?;
    }
    let exe_s = exe.display().to_string();
    if cfg!(target_os = "macos") {
        let plist = home().join("Library/LaunchAgents/app.assistant.node.plist");
        let logf = home().join("Library/Logs/agent-node.log").display().to_string();
        fs::create_dir_all(plist.parent().unwrap()).map_err(|e| e.to_string())?;
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
        fs::write(&plist, format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>app.assistant.node</string>
  <key>ProgramArguments</key><array><string>{}</string><string>run</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>30</integer>
  <key>ProcessType</key><string>Background</string>
  <key>LowPriorityIO</key><true/>
  <key>StandardErrorPath</key><string>{}</string>
  <key>StandardOutPath</key><string>{}</string>
</dict></plist>
"#, esc(&exe_s), esc(&logf), esc(&logf))).map_err(|e| e.to_string())?;
        let uid = String::from_utf8_lossy(&std::process::Command::new("id").arg("-u").output().map_err(|e| e.to_string())?.stdout).trim().to_string();
        let target = format!("gui/{uid}");
        let _ = sh("launchctl", &["bootout", &format!("{target}/app.assistant.node")]);
        if !sh("launchctl", &["bootstrap", &target, &plist.display().to_string()]) {
            return Err("launchctl could not start it; see the log at ~/Library/Logs/agent-node.log".into());
        }
        println!("Installed. It runs now and at every login. Log: {logf}");
        println!("To read Documents, Desktop or Downloads, macOS needs your OK: System Settings > Privacy & Security > Full Disk Access > + > {exe_s}");
    } else if cfg!(target_os = "linux") {
        let unit = home().join(".config/systemd/user/agent-node.service");
        fs::create_dir_all(unit.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&unit, format!("[Unit]\nDescription=agent-node: connects this computer to your assistant\nAfter=network-online.target\n\n[Service]\nExecStart={exe_s} run\nRestart=always\nRestartSec=30\nNice=10\nIOSchedulingClass=idle\n\n[Install]\nWantedBy=default.target\n")).map_err(|e| e.to_string())?;
        if !(sh("systemctl", &["--user", "daemon-reload"]) && sh("systemctl", &["--user", "enable", "--now", "agent-node"])) {
            return Err("systemctl --user failed; is systemd running for your user?".into());
        }
        println!("Installed. It runs now and at every login. Log: journalctl --user -u agent-node");
        println!("To keep it running while you are logged out: loginctl enable-linger $USER");
    } else if cfg!(windows) {
        // A task at logon, hidden, restarted by itself if it stops.
        let tr = format!("powershell -NoProfile -WindowStyle Hidden -Command \"while ($true) {{ & '{exe_s}' run; Start-Sleep 30 }}\"");
        if !sh("schtasks", &["/Create", "/F", "/SC", "ONLOGON", "/RL", "LIMITED", "/TN", "agent-node", "/TR", &tr]) {
            return Err("schtasks could not make the task".into());
        }
        let _ = sh("schtasks", &["/Run", "/TN", "agent-node"]);
        println!("Installed. It runs now and at every login (Task Scheduler: agent-node).");
    } else {
        return Err("no autostart for this system; run `agent-node run` yourself".into());
    }
    Ok(())
}

fn uninstall() -> Result<(), String> {
    if cfg!(target_os = "macos") {
        let uid = String::from_utf8_lossy(&std::process::Command::new("id").arg("-u").output().map_err(|e| e.to_string())?.stdout).trim().to_string();
        let _ = sh("launchctl", &["bootout", &format!("gui/{uid}/app.assistant.node")]);
        let _ = fs::remove_file(home().join("Library/LaunchAgents/app.assistant.node.plist"));
    } else if cfg!(target_os = "linux") {
        let _ = sh("systemctl", &["--user", "disable", "--now", "agent-node"]);
        let _ = fs::remove_file(home().join(".config/systemd/user/agent-node.service"));
    } else if cfg!(windows) {
        let _ = sh("schtasks", &["/End", "/TN", "agent-node"]);
        let _ = sh("schtasks", &["/Delete", "/F", "/TN", "agent-node"]);
    }
    println!("It no longer starts at login. Settings stay in {} (delete that folder to remove the token).", config_dir().display());
    Ok(())
}

fn setup(args: &[String]) -> Result<(), String> {
    let mut c = load_config().unwrap_or(Config { server: String::new(), token: String::new(), roots: vec![], read_only: false });
    let mut roots = vec![];
    let mut i = 0;
    while i < args.len() {
        let val = || args.get(i + 1).cloned().ok_or(format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--server" => { c.server = val()?.trim_end_matches('/').to_string(); i += 1; }
            "--token" => { c.token = val()?; i += 1; }
            "--root" => { roots.push(expand(&val()?)); i += 1; }
            "--read-only" => c.read_only = true,
            "--read-write" => c.read_only = false,
            other => return Err(format!("unknown option {other}")),
        }
        i += 1;
    }
    if !roots.is_empty() { c.roots = roots; }
    if c.roots.is_empty() { c.roots = vec![home()]; }
    if !c.server.starts_with("http://") && !c.server.starts_with("https://") { return Err("--server must start with http:// or https://".into()); }
    if !c.token.starts_with("tok_") { return Err("--token must be the node token from the server (starts with tok_)".into()); }
    for r in &c.roots {
        if !r.is_dir() { return Err(format!("{} is not a folder", r.display())); }
    }
    save_config(&c)?;
    println!("Saved to {}.", config_path().display());
    status()
}

fn status() -> Result<(), String> {
    let c = load_config()?;
    println!("Server:  {}\nAllowed: {}\nMode:    {}", c.server, c.roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(", "), if c.read_only { "read-only" } else { "read and write (the server asks you before changes)" });
    // A short poll proves the server, the token and the network in one go.
    let mut probe = info(&c);
    probe["probe"] = json!(true);
    match post(&c, "/v1/nodes/work/poll", &probe, 40) {
        Ok((200 | 204, _)) => { println!("Connection: OK"); Ok(()) }
        Ok((401 | 403, _)) => Err("Connection: the server refused the token".into()),
        Ok((code, _)) => Err(format!("Connection: the server answered {code}")),
        Err(e) => Err(format!("Connection: cannot reach the server ({e})")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("setup") => setup(&args[1..]),
        Some("install") => install(),
        Some("uninstall") => uninstall(),
        Some("run") => run(),
        Some("status") => status(),
        Some("--version" | "version") => { println!("agent-node {VERSION}"); Ok(()) }
        _ => {
            println!("agent-node {VERSION}: connects this computer to your assistant server.\n\n  agent-node setup --server URL --token TOKEN [--root FOLDER]... [--read-only]\n  agent-node install     start now and at every login\n  agent-node status      test the connection\n  agent-node run         run in this window\n  agent-node uninstall   stop starting at login");
            Ok(())
        }
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(root: &Path, ro: bool) -> Config {
        Config { server: String::new(), token: String::new(), roots: vec![root.to_path_buf()], read_only: ro }
    }

    #[test]
    fn paths_stay_inside_the_allowed_folders() {
        let base = std::env::temp_dir().join(format!("agent-node-test-{}", std::process::id()));
        let (root, outside) = (base.join("root"), base.join("outside"));
        for d in [root.join("docs"), root.join(".ssh"), outside.clone()] { fs::create_dir_all(d).unwrap(); }
        fs::write(root.join("docs/a.txt"), "hello world\nsecond line").unwrap();
        fs::write(outside.join("secret.txt"), "no").unwrap();
        fs::write(root.join(".ssh/id_x"), "key").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        let c = cfg(&root, false);
        let real_root = fs::canonicalize(&root).unwrap();
        assert!(resolve(&c, "docs/a.txt", true).unwrap().starts_with(&real_root));
        assert!(resolve(&c, &outside.join("secret.txt").display().to_string(), true).is_err());
        assert!(resolve(&c, "docs/../../outside/secret.txt", true).is_err(), "no way out with ..");
        #[cfg(unix)]
        assert!(resolve(&c, "escape/secret.txt", true).is_err(), "no way out through a link");
        assert!(resolve(&c, ".ssh/id_x", true).unwrap_err().contains("protected"));
        let r = run_tool(&c, "read", &json!({ "path": "docs/a.txt" })).unwrap();
        assert_eq!((r["encoding"].as_str(), r["content"].as_str()), (Some("text"), Some("hello world\nsecond line")));
        let s = run_tool(&c, "search", &json!({ "path": root.display().to_string(), "text": "SECOND" })).unwrap();
        assert_eq!(s["results"][0]["match"]["line"], 2);
        let l = run_tool(&c, "list", &json!({ "path": root.display().to_string(), "hidden": true })).unwrap();
        assert!(l["items"].as_array().unwrap().iter().all(|i| i["name"] != ".ssh"), "protected folders are not even listed");
        run_tool(&c, "copy", &json!({ "from": "docs/a.txt", "to": "docs/b.txt" })).unwrap();
        run_tool(&c, "move", &json!({ "from": "docs/b.txt", "to": "docs/c.txt" })).unwrap();
        run_tool(&c, "write", &json!({ "path": "docs/new.txt", "content": "x" })).unwrap();
        run_tool(&c, "mkdir", &json!({ "path": root.join("made/deep").display().to_string() })).unwrap();
        run_tool(&c, "delete", &json!({ "path": "docs/c.txt" })).unwrap();
        assert!(run_tool(&c, "delete", &json!({ "path": root.display().to_string(), "recursive": true })).is_err(), "the root itself stays");
        assert!(run_tool(&cfg(&root, true), "write", &json!({ "path": "docs/z.txt", "content": "x" })).unwrap_err().contains("read-only"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
