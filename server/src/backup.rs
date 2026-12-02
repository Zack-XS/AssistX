//! One-file backup and restore of the encrypted databases and their keys (`agent-core backup|restore <file>`).
//!
//! The bundle holds each database as an encrypted copy plus its key file, so it opens anywhere without the
//! original data folder. The bundle therefore carries the key: keep it private (it is written 0600).
//! shortcut: covers core.db and server.db only (the files in `FILES`); account databases under accounts/ and
//! keys held in AGENT_DB_KEY or a separate AGENT_KEY_DIR are not bundled. Extend `FILES` when needed.

use crate::db::{key_file, opens_with, set_key, write_private};
use rusqlite::Connection;
use std::path::Path;

const MAGIC: &[u8] = b"ASSISTX-BACKUP-1\n";
/// (database, its key file name)
const FILES: [(&str, &str); 2] = [("core.db", "db.key"), ("server.db", "server.key")];

fn hex_ok(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn pragma_key(hex: &str) -> String {
    format!("\"x'{hex}'\"")
}

/// A consistent encrypted copy of a database, read back with its key before it is trusted.
fn snapshot(db: &Path, key_hex: &str, out: &Path) -> Result<(), String> {
    let key = pragma_key(key_hex);
    let _ = std::fs::remove_file(out);
    {
        let c = Connection::open(db).map_err(|e| e.to_string())?;
        set_key(&c, &key).map_err(|e| e.to_string())?;
        let o = out.display().to_string().replace('\'', "''");
        // Takes the committed state even while the server is running (WAL).
        c.execute_batch(&format!("ATTACH DATABASE '{o}' AS bk KEY {key}; SELECT sqlcipher_export('bk'); DETACH DATABASE bk;"))
            .map_err(|e| format!("{}: {e}", db.display()))?;
    }
    if !opens_with(out, Some(&key)) {
        let _ = std::fs::remove_file(out);
        return Err(format!("{}: the copy could not be read back", db.display()));
    }
    Ok(())
}

fn read_key(path: &Path) -> Result<String, String> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let s = s.trim();
    if hex_ok(s) { Ok(s.to_string()) } else { Err(format!("{} is not a 64 character hex key", path.display())) }
}

/// Write the bundle. Returns the names saved.
pub fn backup(data_dir: &Path, out: &Path) -> Result<Vec<String>, String> {
    if out.exists() {
        return Err(format!("{} already exists; choose a new file", out.display()));
    }
    let mut parts: Vec<(String, Vec<u8>)> = vec![];
    for (db, keyname) in FILES {
        let path = data_dir.join(db);
        if !path.exists() {
            continue;
        }
        let key = read_key(&key_file(&path, keyname))?;
        let tmp = data_dir.join(format!("{db}.backup-tmp"));
        let r = snapshot(&path, &key, &tmp).and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&tmp);
        parts.push((db.to_string(), r?));
        parts.push((keyname.to_string(), key.into_bytes()));
    }
    if parts.is_empty() {
        return Err(format!("no core.db or server.db in {}", data_dir.display()));
    }
    let mut buf = MAGIC.to_vec();
    for (n, b) in &parts {
        buf.extend(format!("{n} {}\n", b.len()).bytes());
        buf.extend(b);
    }
    let tmp = out.with_extension("partial");
    let _ = std::fs::remove_file(&tmp);
    write_private(&tmp, "").and_then(|_| std::fs::write(&tmp, &buf)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, out).map_err(|e| e.to_string())?;
    Ok(parts.into_iter().map(|p| p.0).collect())
}

fn parse(buf: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut rest = buf.strip_prefix(MAGIC).ok_or("not an AssistX backup file")?;
    let mut parts = vec![];
    while !rest.is_empty() {
        let nl = rest.iter().position(|b| *b == b'\n').ok_or("backup file is cut short")?;
        let head = std::str::from_utf8(&rest[..nl]).map_err(|_| "bad backup header")?;
        let (name, len) = head.split_once(' ').ok_or("bad backup header")?;
        let len: usize = len.parse().map_err(|_| "bad backup header")?;
        if !FILES.iter().any(|(d, k)| *d == name || *k == name) {
            return Err(format!("unexpected entry '{name}' in backup"));
        }
        let body = rest.get(nl + 1..nl + 1 + len).ok_or("backup file is cut short")?;
        parts.push((name.to_string(), body.to_vec()));
        rest = &rest[nl + 1 + len..];
    }
    Ok(parts)
}

/// Restore into `data_dir`. Everything is checked in a scratch folder first; then each database is swapped in, and
/// an existing one is moved aside as `<name>.before-restore` (never deleted). Stop the server first.
pub fn restore(data_dir: &Path, bundle: &Path) -> Result<Vec<String>, String> {
    let parts = parse(&std::fs::read(bundle).map_err(|e| format!("{}: {e}", bundle.display()))?)?;
    let get = |n: &str| parts.iter().find(|p| p.0 == n).map(|p| &p.1);
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let stage = data_dir.join(".restore-tmp");
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let run = || -> Result<Vec<String>, String> {
        let mut done = vec![];
        for (db, keyname) in FILES {
            let (Some(dbb), Some(kb)) = (get(db), get(keyname)) else { continue };
            let key = String::from_utf8_lossy(kb).trim().to_string();
            if !hex_ok(&key) {
                return Err(format!("{keyname} in the backup is not a valid key"));
            }
            let sdb = stage.join(db);
            std::fs::write(&sdb, dbb).map_err(|e| e.to_string())?;
            if !opens_with(&sdb, Some(&pragma_key(&key))) {
                return Err(format!("{db} in the backup does not open with its key"));
            }
            write_private(&stage.join(keyname), &key).map_err(|e| e.to_string())?;
            done.push((db, keyname));
        }
        if done.is_empty() {
            return Err("the backup holds no database".into());
        }
        for (db, keyname) in &done {
            for name in [db, keyname] {
                let dest = data_dir.join(name);
                if dest.exists() {
                    std::fs::rename(&dest, data_dir.join(format!("{name}.before-restore"))).map_err(|e| e.to_string())?;
                }
            }
            for side in ["db-wal", "db-shm"] {
                let _ = std::fs::remove_file(data_dir.join(db).with_extension(side));
            }
            std::fs::rename(stage.join(db), data_dir.join(db)).map_err(|e| e.to_string())?;
            std::fs::rename(stage.join(keyname), data_dir.join(keyname)).map_err(|e| e.to_string())?;
        }
        Ok(done.iter().flat_map(|(a, b)| [a.to_string(), b.to_string()]).collect())
    };
    let r = run();
    let _ = std::fs::remove_dir_all(&stage);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bk{}", crate::util::random_hex(4)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn backup_then_restore_into_a_new_folder_reads_the_data() {
        let (a, b) = (dir(), dir());
        let db = Db::open(&a.join("core.db")).unwrap();
        db.lock().execute_batch("CREATE TABLE t (x TEXT); INSERT INTO t VALUES ('kept');").unwrap();
        let f = a.join("out.bak");
        backup(&a, &f).unwrap();
        assert!(backup(&a, &f).is_err(), "never overwrites a backup");
        drop(db);
        restore(&b, &f).unwrap();
        let r = Db::open(&b.join("core.db")).unwrap();
        let x: String = r.lock().query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(x, "kept");
        let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    }

    #[test]
    fn restore_moves_the_old_files_aside_and_refuses_a_damaged_bundle() {
        let (a, b) = (dir(), dir());
        Db::open(&a.join("core.db")).unwrap();
        let f = a.join("out.bak");
        backup(&a, &f).unwrap();
        Db::open(&b.join("core.db")).unwrap();
        restore(&b, &f).unwrap();
        assert!(b.join("core.db.before-restore").exists() && b.join("db.key.before-restore").exists());
        let mut bad = std::fs::read(&f).unwrap();
        bad.truncate(bad.len() - 5);
        let g = a.join("bad.bak");
        std::fs::write(&g, bad).unwrap();
        assert!(restore(&b, &g).is_err());
        assert!(Db::open(&b.join("core.db")).is_ok(), "live files untouched by a refused restore");
        let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    }
}
