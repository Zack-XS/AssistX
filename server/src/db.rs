//! SQLite store. One file in the data dir.
//!
//! Gaps vs docs/04: no SQLCipher yet, and the raw log is the `messages` table.

use rusqlite::Connection;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

pub struct Db(Mutex<Connection>);

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS tokens (
  id TEXT PRIMARY KEY, hash TEXT NOT NULL UNIQUE, scope TEXT NOT NULL,
  label TEXT NOT NULL DEFAULT '', created TEXT NOT NULL, revoked INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS threads (
  id TEXT PRIMARY KEY, owner_id TEXT NOT NULL DEFAULT 'owner', title TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL DEFAULT 'user', created TEXT NOT NULL, archived INTEGER NOT NULL DEFAULT 0,
  next_seq INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS turns (
  id TEXT PRIMARY KEY, thread_id TEXT NOT NULL REFERENCES threads(id), source TEXT NOT NULL,
  status TEXT NOT NULL, client_msg_id TEXT, input TEXT NOT NULL DEFAULT '{}',
  created TEXT NOT NULL, finished TEXT, error_code TEXT, error_message TEXT, tokens_used INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS turns_client_msg ON turns(thread_id, client_msg_id) WHERE client_msg_id IS NOT NULL;
CREATE TABLE IF NOT EXISTS messages (
  n INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, owner_id TEXT NOT NULL DEFAULT 'owner',
  thread_id TEXT NOT NULL REFERENCES threads(id), turn_id TEXT,
  role TEXT NOT NULL, trust TEXT NOT NULL, body TEXT NOT NULL, created TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS messages_thread ON messages(thread_id, n);
CREATE TABLE IF NOT EXISTS events (
  n INTEGER PRIMARY KEY AUTOINCREMENT, seq INTEGER NOT NULL, type TEXT NOT NULL, ts INTEGER NOT NULL,
  thread_id TEXT, turn_id TEXT, data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_thread ON events(thread_id, n);
CREATE TABLE IF NOT EXISTS approvals (
  id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, turn_id TEXT NOT NULL, kind TEXT NOT NULL,
  risk TEXT NOT NULL, question TEXT NOT NULL, reason TEXT, details TEXT NOT NULL, call_hash TEXT NOT NULL,
  status TEXT NOT NULL, answer TEXT, answered_by TEXT, created INTEGER NOT NULL, expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS approvals_status ON approvals(status, created);
CREATE TABLE IF NOT EXISTS actions (
  n INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, thread_id TEXT NOT NULL, turn_id TEXT,
  plugin TEXT NOT NULL, tool TEXT NOT NULL, args TEXT NOT NULL, result TEXT, ok INTEGER,
  outcome TEXT NOT NULL, decision TEXT NOT NULL, approval_id TEXT, undoable INTEGER NOT NULL DEFAULT 0,
  created TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS actions_thread ON actions(thread_id, n);
"#;

impl Db {
    /// Open the database file, encrypted with SQLCipher (docs/06). The key comes from
    /// `AGENT_DB_KEY` (any passphrase) or else from `db.key` next to the file (32 random bytes,
    /// mode 0600, made on first run). A plain database from an older version is encrypted in
    /// place; the plain copy is removed once the encrypted one reads back.
    pub fn open(path: &Path) -> rusqlite::Result<Db> {
        let key = db_key(path).map_err(rusqlite::Error::InvalidParameterName)?;
        // A plain SQLite file starts with this header; an encrypted one looks like noise.
        let plain = { use std::io::Read; let mut h = [0u8; 16]; std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut h)).is_ok() && &h == b"SQLite format 3\0" };
        if plain && opens_with(path, None) {
            encrypt_in_place(path, &key).map_err(|e| rusqlite::Error::InvalidParameterName(format!("encrypting the old database: {e}")))?;
        }
        let c = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        set_key(&c, &key)?;
        // A wrong key only shows on the first read.
        c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
            .map_err(|_| rusqlite::Error::InvalidParameterName("the database key is wrong (AGENT_DB_KEY or db.key)".into()))?;
        Self::setup(c)
    }

    /// An account's database: encrypted with its own 32 byte key (hex), never with the server's `db.key` (docs/15).
    pub fn open_keyed(path: &Path, key_hex: &str) -> rusqlite::Result<Db> {
        if key_hex.len() != 64 || !key_hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(rusqlite::Error::InvalidParameterName("bad account key".into()));
        }
        let c = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        set_key(&c, &format!("\"x'{key_hex}'\""))?;
        c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).map_err(|_| rusqlite::Error::InvalidParameterName("the account key is wrong".into()))?;
        Self::setup(c)
    }

    pub fn open_memory() -> rusqlite::Result<Db> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(c: Connection) -> rusqlite::Result<Db> {
        c.execute_batch(SCHEMA)?;
        c.execute_batch(crate::memory::SCHEMA)?;
        c.execute_batch(crate::extra_schema())?;
        c.execute_batch(crate::ambient::SCHEMA)?;
        c.execute_batch(crate::calendar::SCHEMA)?;
        c.execute_batch(crate::attachments::SCHEMA)?;
        c.execute_batch(crate::lists::SCHEMA)?;
        c.execute_batch(crate::skills::SCHEMA)?;
        c.execute_batch(crate::skill_requests::SCHEMA)?;
        crate::skill_requests::settle_stuck(&c);
        c.execute_batch(crate::location::SCHEMA)?;
        c.execute_batch(crate::health::SCHEMA)?;
        c.execute_batch(crate::phone::SCHEMA)?;
        c.execute_batch(crate::google_home::SCHEMA)?;
        c.execute_batch(crate::audit::SCHEMA)?;
        c.execute_batch(crate::mind::SCHEMA)?;
        c.execute_batch(crate::signals::SCHEMA)?;
        c.execute_batch(crate::travel::SCHEMA)?;
        c.execute_batch(crate::detect::SCHEMA)?;
        c.execute_batch(crate::embed::SCHEMA)?;
        c.execute_batch(crate::recipes::SCHEMA)?;
        c.execute_batch(crate::summary::SCHEMA)?;
        migrate(&c, MIGRATIONS)?;
        crate::auth::upgrade_tokens(&c);
        Ok(Db(Mutex::new(c)))
    }
}

/// One upgrade step: add `column` to `table` (skipped when the table already has it).
pub struct Migration {
    pub table: &'static str,
    pub column: &'static str,
    pub def: &'static str,
}

/// Steps in order. Step N brings `PRAGMA user_version` to N. Only ever append.
pub const MIGRATIONS: &[Migration] = &[
    Migration { table: "calendar_events", column: "skip", def: "TEXT NOT NULL DEFAULT '[]'" },
    Migration { table: "memory_vectors", column: "ver", def: "INTEGER NOT NULL DEFAULT 0" },
];

/// The schema version this build expects.
pub const CURRENT_VERSION: i64 = MIGRATIONS.len() as i64;

/// Add a column unless the table has it already. A real failure (no such table, bad type) is
/// logged and returned, never swallowed. Safe to run on every start.
pub fn add_column(c: &Connection, table: &str, column: &str, def: &str) -> rusqlite::Result<()> {
    let has = c
        .prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |r| r.get::<_, String>(1))?
        .any(|name| name.map(|x| x == column).unwrap_or(false));
    if has {
        return Ok(());
    }
    c.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {def}"), []).map(|_| ()).map_err(|e| {
        eprintln!("schema: could not add {table}.{column}: {e}");
        e
    })
}

/// Run the steps after the stored version, one at a time, saving the version after each.
/// A failed step is logged and returned; the version stays at the last good step.
pub fn migrate(c: &Connection, steps: &[Migration]) -> rusqlite::Result<()> {
    let from: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, m) in steps.iter().enumerate().skip(from.max(0) as usize) {
        let n = i as i64 + 1;
        if let Err(e) = add_column(c, m.table, m.column, m.def) {
            eprintln!("migration {n} failed");
            return Err(e);
        }
        c.execute_batch(&format!("PRAGMA user_version = {n}"))?;
    }
    Ok(())
}

/// The key as SQLCipher wants it: a passphrase from the environment, or raw hex from `db.key`.
pub(crate) fn db_key(path: &Path) -> Result<String, String> {
    key_from("AGENT_DB_KEY", &key_file(path, "db.key"))
}

/// Where a key file lives: systemd's credentials folder (`LoadCredential=`), else `AGENT_KEY_DIR`, else beside the
/// database. A key kept apart from `data/` means a copy of `data/` alone cannot be opened (security review #10).
pub(crate) fn key_file(path: &Path, name: &str) -> std::path::PathBuf {
    // The credentials folder is read-only and holds only what the unit lists: use it only when the key is there.
    if let Ok(d) = std::env::var("CREDENTIALS_DIRECTORY")
        && Path::new(d.trim()).join(name).is_file()
    {
        return Path::new(d.trim()).join(name);
    }
    if let Ok(d) = std::env::var("AGENT_KEY_DIR")
        && !d.trim().is_empty()
    {
        return Path::new(d.trim()).join(name);
    }
    path.with_file_name(name)
}

/// The server's own database (`server.db`: accounts, phones, admin log), encrypted with SQLCipher (security review
/// #10). Key: `AGENT_SERVER_DB_KEY`, or the file `server.key` (see `key_file`), made on first run. A plain file from an
/// older version is encrypted in place, checked, and its plain copy removed.
pub fn open_server(path: &Path) -> Result<Connection, String> {
    let key = key_from("AGENT_SERVER_DB_KEY", &key_file(path, "server.key"))?;
    let plain = { use std::io::Read; let mut h = [0u8; 16]; std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut h)).is_ok() && &h == b"SQLite format 3\0" };
    if plain && opens_with(path, None) {
        encrypt_in_place(path, &key).map_err(|e| format!("encrypting server.db: {e}"))?;
        let backup = path.with_extension("db.plain-backup");
        match std::fs::remove_file(&backup) {
            Ok(()) => eprintln!("security: server.db is now encrypted; the plain copy was checked and removed"),
            Err(e) => eprintln!("security: server.db is now encrypted, but the plain copy {} could not be removed: {e}", backup.display()),
        }
    }
    let c = Connection::open(path).map_err(|e| format!("server database: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    set_key(&c, &key).map_err(|e| e.to_string())?;
    c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
        .map_err(|_| "the server database key is wrong (AGENT_SERVER_DB_KEY or server.key)".to_string())?;
    Ok(c)
}

/// A key from `var` (any passphrase) or else the hex `file` (32 random bytes, 0600, made when missing).
fn key_from(var: &str, file: &Path) -> Result<String, String> {
    if let Ok(k) = std::env::var(var)
        && !k.trim().is_empty()
    {
        return Ok(format!("'{}'", k.trim().replace('\'', "''")));
    }
    let file = file.to_path_buf();
    let hex = match std::fs::read_to_string(&file) {
        Ok(s) if s.trim().len() == 64 && s.trim().chars().all(|c| c.is_ascii_hexdigit()) => s.trim().to_string(),
        Ok(_) => return Err(format!("{} is not a 64 character hex key", file.display())),
        Err(_) => {
            let hex = crate::util::random_hex(32);
            write_private(&file, &hex).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
            hex
        }
    };
    Ok(format!("\"x'{hex}'\""))
}

pub(crate) fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)?;
        f.write_all(text.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(file, text)
    }
}

pub(crate) fn set_key(c: &Connection, key: &str) -> rusqlite::Result<()> {
    c.execute_batch(&format!("PRAGMA key = {key};"))
}

/// Can this file be read with this key (`None` = as a plain database)?
pub(crate) fn opens_with(path: &Path, key: Option<&str>) -> bool {
    let Ok(c) = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { return false };
    if let Some(k) = key
        && set_key(&c, k).is_err()
    {
        return false;
    }
    c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_ok()
}

/// Copy a plain database into an encrypted one, check it, swap them, then remove the plain file.
fn encrypt_in_place(path: &Path, key: &str) -> Result<(), String> {
    let tmp = path.with_extension("db.encrypting");
    let _ = std::fs::remove_file(&tmp);
    {
        let c = Connection::open(path).map_err(|e| e.to_string())?;
        // Fold the write-ahead log into the main file first, so nothing is left behind in it.
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).map_err(|e| e.to_string())?;
        let t = tmp.display().to_string().replace('\'', "''");
        c.execute_batch(&format!("ATTACH DATABASE '{t}' AS enc KEY {key}; SELECT sqlcipher_export('enc'); DETACH DATABASE enc;"))
            .map_err(|e| e.to_string())?;
    }
    if !opens_with(&tmp, Some(key)) {
        let _ = std::fs::remove_file(&tmp);
        return Err("the encrypted copy could not be read back".into());
    }
    let backup = path.with_extension("db.plain-backup");
    std::fs::rename(path, &backup).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&backup, std::fs::Permissions::from_mode(0o600));
    }
    for side in ["db-wal", "db-shm"] {
        let _ = std::fs::remove_file(path.with_extension(side));
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    // The encrypted copy was read back with the key above, so the plain copy is no longer the only one.
    match std::fs::remove_file(&backup) {
        Ok(()) => eprintln!("security: the database is now encrypted; the plain copy was checked and removed"),
        Err(e) => eprintln!("security: the database is now encrypted, but the plain copy {} could not be removed: {e}", backup.display()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(c: &Connection) -> i64 {
        c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_fresh_db_reaches_the_current_version() {
        let db = Db::open_memory().unwrap();
        assert_eq!(version(&db.lock()), CURRENT_VERSION);
    }

    #[test]
    fn a_db_at_the_old_version_upgrades() {
        let db = Db::open_memory().unwrap();
        let c = db.lock();
        c.execute_batch("ALTER TABLE calendar_events DROP COLUMN skip; ALTER TABLE memory_vectors DROP COLUMN ver; PRAGMA user_version = 0;").unwrap();
        migrate(&c, MIGRATIONS).unwrap();
        assert_eq!(version(&c), CURRENT_VERSION);
        c.prepare("SELECT skip FROM calendar_events").unwrap();
        c.prepare("SELECT ver FROM memory_vectors").unwrap();
        migrate(&c, MIGRATIONS).unwrap(); // running again changes nothing
    }

    #[test]
    fn add_column_is_idempotent_and_reports_a_missing_table() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t (x TEXT);").unwrap();
        add_column(&c, "t", "a", "TEXT").unwrap();
        add_column(&c, "t", "a", "TEXT").unwrap();
        assert!(add_column(&c, "nope", "a", "TEXT").is_err(), "a missing table is an error, not ignored");
    }

    #[test]
    fn a_failed_column_in_hub_is_reported() {
        // admin_log is a view here, so the column cannot be added; the upgrade must say so.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE VIEW admin_log AS SELECT 1 AS id;").unwrap();
        let e = crate::hub::open_schema(&c).unwrap_err();
        assert!(e.contains("admin_log.name"), "{e}");
    }

    #[test]
    fn a_failing_migration_is_reported_not_swallowed() {
        let c = Connection::open_in_memory().unwrap();
        let steps = [
            Migration { table: "t", column: "a", def: "TEXT" },
            Migration { table: "t", column: "b", def: "NOT A TYPE ((" },
        ];
        c.execute_batch("CREATE TABLE t (x TEXT);").unwrap();
        assert!(migrate(&c, &steps).is_err());
        assert_eq!(version(&c), 1, "stops at the last good step");
    }

    #[test]
    fn the_file_is_encrypted_and_an_old_plain_one_is_converted() {
        let dir = std::env::temp_dir().join(format!("dbenc{}", crate::util::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        // An old plain database with a row in it.
        let p = dir.join("core.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch("CREATE TABLE old (x TEXT); INSERT INTO old VALUES ('kept');").unwrap();
        }
        let db = Db::open(&p).unwrap();
        let x: String = db.lock().query_row("SELECT x FROM old", [], |r| r.get(0)).unwrap();
        assert_eq!(x, "kept", "data survives");
        drop(db);
        assert!(!opens_with(&p, None), "the file can no longer be read without the key");
        assert!(std::fs::read(&p).unwrap().windows(4).all(|w| w != b"kept"), "no plain text in the file");
        assert!(!p.with_extension("db.plain-backup").exists(), "plain copy removed after the check");
        let key = std::fs::read_to_string(dir.join("db.key")).unwrap();
        assert_eq!(key.len(), 64);
        // Opens again with the same key; a wrong key is refused, not silently replaced.
        assert!(Db::open(&p).is_ok());
        std::fs::write(dir.join("db.key"), "0".repeat(64)).unwrap();
        assert!(Db::open(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

impl Db {
    /// Short critical sections only; never hold this across an `.await`.
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod server_db_tests {
    #[test]
    fn a_plain_server_db_is_encrypted_and_its_plain_copy_removed() {
        let dir = std::env::temp_dir().join(format!("srvdb{}", crate::util::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.db");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE accounts (username TEXT); INSERT INTO accounts VALUES ('dana');").unwrap();
        }
        let c = super::open_server(&path).unwrap();
        let name: String = c.query_row("SELECT username FROM accounts", [], |r| r.get(0)).unwrap();
        assert_eq!(name, "dana", "the data survived");
        drop(c);
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.starts_with(b"SQLite format 3") && !String::from_utf8_lossy(&raw).contains("dana"), "encrypted on disk");
        assert!(!path.with_extension("db.plain-backup").exists(), "no plain copy left");
        assert!(dir.join("server.key").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
