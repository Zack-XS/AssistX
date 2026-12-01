//! Search by meaning (docs/04, Search). Each memory entry gets a vector from a local embedding
//! model (any OpenAI-compatible `/v1/embeddings`, for example Ollama with `nomic-embed-text`).
//! Vectors are f32 little-endian BLOBs in `memory_vectors`; cosine is plain Rust.
//! `search_memory` merges FTS5 and vector hits with reciprocal rank fusion.
//!
//! Off when `AGENT_EMBED_MODEL` is unset. When the embedding server does not answer, search
//! falls back to FTS5 alone and the core tries again a few minutes later.

use crate::App;
use crate::db::Db;
use crate::memory::{self, Entry};
use crate::util;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS memory_vectors (
  entry_id TEXT PRIMARY KEY, model TEXT NOT NULL, dim INTEGER NOT NULL, vec BLOB NOT NULL, text_hash TEXT NOT NULL,
  ver INTEGER NOT NULL DEFAULT 0
);
"#;

/// Entries sent per embedding request, and batches per background pass.
const BATCH: usize = 32;
const BATCHES_PER_PASS: usize = 8;
/// After a failed call, leave the embedding server alone for this long.
const BACKOFF_SECS: i64 = 300;
/// RRF constant (the usual 60).
const RRF_K: f64 = 60.0;
/// Vector hits below this cosine are noise, not meaning.
const MIN_COSINE: f32 = 0.45;

/// Turns texts into vectors. `query` says whether the texts are search queries or documents.
pub trait Embedder: Send + Sync {
    fn model(&self) -> String;
    fn embed(&self, texts: &[String], query: bool) -> Result<Vec<Vec<f32>>, String>;
}

/// An OpenAI-compatible embeddings endpoint on this computer.
pub struct HttpEmbedder {
    url: String,
    model: String,
    agent: ureq::Agent,
}

impl HttpEmbedder {
    pub fn new(base_url: &str, model: &str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into();
        HttpEmbedder { url: format!("{}/embeddings", base_url.trim_end_matches('/')), model: model.to_string(), agent }
    }
}

/// Models trained with task prefixes (nomic) want them; others do not.
fn prefixed(model: &str, text: &str, query: bool) -> String {
    if model.contains("nomic") {
        format!("{}{text}", if query { "search_query: " } else { "search_document: " })
    } else {
        text.to_string()
    }
}

impl Embedder for HttpEmbedder {
    fn model(&self) -> String {
        self.model.clone()
    }
    fn embed(&self, texts: &[String], query: bool) -> Result<Vec<Vec<f32>>, String> {
        let input: Vec<String> = texts.iter().map(|t| prefixed(&self.model, t, query)).collect();
        let body = json!({ "model": self.model, "input": input });
        let mut resp = self.agent.post(&self.url).header("Content-Type", "application/json").send(body.to_string()).map_err(|e| format!("embedding server: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().map_err(|e| format!("embedding server: {e}"))?;
        if status != 200 {
            return Err(format!("embedding server answered {status}"));
        }
        parse_embeddings(&text, texts.len())
    }
}

/// `{"data":[{"index":0,"embedding":[...]},...]}` in input order.
pub fn parse_embeddings(text: &str, n: usize) -> Result<Vec<Vec<f32>>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("embedding reply: {e}"))?;
    let mut rows: Vec<(usize, Vec<f32>)> = v["data"].as_array().ok_or("embedding reply has no data")?.iter().enumerate()
        .map(|(i, d)| (d["index"].as_u64().map(|x| x as usize).unwrap_or(i),
            d["embedding"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect()).unwrap_or_default()))
        .collect();
    rows.sort_by_key(|r| r.0);
    if rows.len() != n || rows.iter().any(|r| r.1.is_empty()) {
        return Err("embedding reply has the wrong number of vectors".into());
    }
    Ok(rows.into_iter().map(|r| r.1).collect())
}

/// Only a loopback address: memory text never leaves this computer for embedding.
fn loopback(url: &str) -> bool {
    let rest = url.strip_prefix("http://").unwrap_or("");
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let name = if host.starts_with('[') { format!("{}]", host.split(']').next().unwrap_or("")) } else { host.split(':').next().unwrap_or("").to_string() };
    name == "localhost" || name == "[::1]" || (name.starts_with("127.") && name.split('.').all(|p| p.parse::<u8>().is_ok()))
}

/// The embedder from `AGENT_EMBED_MODEL` and `AGENT_EMBED_URL` (default the local Ollama), or none.
pub fn global() -> Option<Arc<dyn Embedder>> {
    static E: OnceLock<Option<Arc<dyn Embedder>>> = OnceLock::new();
    E.get_or_init(|| {
        let model = std::env::var("AGENT_EMBED_MODEL").ok().map(|m| m.trim().to_string()).filter(|m| !m.is_empty())?;
        let url = std::env::var("AGENT_EMBED_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| "http://127.0.0.1:11434/v1".into());
        if !loopback(url.trim()) {
            eprintln!("AGENT_EMBED_URL must be a loopback http address; search by meaning is off");
            return None;
        }
        Some(Arc::new(HttpEmbedder::new(url.trim(), &model)) as Arc<dyn Embedder>)
    }).clone()
}

// ---------------- vectors ----------------

pub fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

pub fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 { 0.0 } else { dot / (na.sqrt() * nb.sqrt()) }
}

/// Characters of an entry in one embedded piece (about 750 tokens; the model reads 2048).
const PIECE_CHARS: usize = 3000;
/// Pieces per entry. A very long entry is cut after this many.
const MAX_PIECES: usize = 4;

/// What gets embedded for an entry: piece 0 under the entry's own id, the rest as `<id>#<n>`.
/// Sensitive entries too: the vector stays on this computer.
fn pieces_of(e: &Entry) -> Vec<(String, String)> {
    let chars: Vec<char> = e.detail.chars().collect();
    let first: String = chars.iter().take(PIECE_CHARS).collect();
    let mut out = vec![(e.id.clone(), format!("{}\n{}\n{}\n{} {}", e.title, e.summary, first, e.topic_path, e.tags.join(" ")))];
    for (n, part) in chars.chunks(PIECE_CHARS).enumerate().skip(1).take(MAX_PIECES - 1) {
        out.push((format!("{}#{n}", e.id), format!("{}\n{}", e.title, part.iter().collect::<String>())));
    }
    out
}

/// The entry a vector row belongs to (`m_1#2` -> `m_1`).
fn base_id(id: &str) -> &str {
    id.split('#').next().unwrap_or(id)
}

fn text_hash(text: &str) -> String {
    util::sha256_hex(text.as_bytes())[..16].to_string()
}

/// Something about the vectors changed: searches must reload them. Call inside the same
/// transaction (or lock) as the change.
pub fn bump(c: &rusqlite::Connection) {
    let r = c.execute("INSERT INTO meta (key, value) VALUES ('embed_gen', '1') ON CONFLICT(key) DO UPDATE SET value = CAST(value AS INTEGER) + 1", []);
    if let Err(e) = r {
        eprintln!("embed: could not note a vector change: {e}");
    }
}

/// Entries whose vector is missing, from another model, or older than the entry (its version moved).
/// One query: no entry is read or hashed unless it needs work.
pub fn stale(db: &Db, model: &str, limit: usize) -> Vec<Entry> {
    memory::needing_vectors(db, model, limit)
}

/// Embed up to one pass worth of stale entries. Returns how many entries were stored.
/// A batch that fails is skipped; its entries stay stale for the next pass.
pub fn embed_pending(db: &Db, emb: &dyn Embedder) -> Result<usize, String> {
    let model = emb.model();
    {
        // Vectors of entries that no longer exist (erased, forgotten) go.
        let c = db.lock();
        let n = c.execute("DELETE FROM memory_vectors WHERE (CASE WHEN instr(entry_id, '#') > 0 THEN substr(entry_id, 1, instr(entry_id, '#') - 1) ELSE entry_id END) NOT IN (SELECT id FROM memory)", []);
        match n {
            Ok(0) => {}
            Ok(_) => bump(&c),
            Err(e) => eprintln!("embed: cleanup failed: {e}"),
        }
    }
    let todo = stale(db, &model, BATCH * BATCHES_PER_PASS);
    // (entry index, vector id, text)
    let pieces: Vec<(usize, String, String)> = todo.iter().enumerate().flat_map(|(i, e)| pieces_of(e).into_iter().map(move |(id, t)| (i, id, t))).collect();
    let mut vecs: Vec<Option<Vec<f32>>> = vec![None; pieces.len()];
    let mut last_err: Option<String> = None;
    for (k, chunk) in pieces.chunks(BATCH).enumerate() {
        let texts: Vec<String> = chunk.iter().map(|p| p.2.clone()).collect();
        // One bad batch must not stop the rest of the pass.
        match emb.embed(&texts, false) {
            Ok(v) if v.len() == chunk.len() => {
                for (j, x) in v.into_iter().enumerate() {
                    vecs[k * BATCH + j] = Some(x);
                }
            }
            Ok(v) => {
                eprintln!("embed: asked for {} vectors, got {}", chunk.len(), v.len());
                last_err = Some("wrong number of vectors".into());
            }
            Err(e) => {
                eprintln!("embed: batch of {} failed: {e}", chunk.len());
                last_err = Some(e);
            }
        }
    }
    let mut done = 0;
    let mut c = db.lock();
    for (i, e) in todo.iter().enumerate() {
        let mine: Vec<usize> = (0..pieces.len()).filter(|k| pieces[*k].0 == i).collect();
        if mine.iter().any(|k| vecs[*k].is_none()) {
            continue; // a piece failed: keep the old vectors and try the entry again next pass
        }
        let r = (|| -> rusqlite::Result<()> {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM memory_vectors WHERE entry_id = ?1 OR entry_id LIKE ?2", params![e.id, format!("{}#%", e.id)])?;
            for k in &mine {
                let v = vecs[*k].as_ref().unwrap();
                tx.execute(
                    "INSERT INTO memory_vectors (entry_id, model, dim, vec, text_hash, ver) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![pieces[*k].1, model, v.len() as i64, to_blob(v), text_hash(&pieces[*k].2), e.version],
                )?;
            }
            bump(&tx);
            tx.commit()
        })();
        match r {
            Ok(()) => done += 1,
            Err(err) => eprintln!("embed: could not store vectors for {}: {err}", e.id),
        }
    }
    match last_err {
        Some(e) if done == 0 => Err(e),
        _ => Ok(done),
    }
}

/// Vectors kept in memory between searches, one set per database, reloaded when `embed_gen` moves.
struct Cached {
    generation: String,
    model: String,
    rows: Vec<(String, Vec<f32>)>,
}

fn cache() -> &'static Mutex<HashMap<String, Cached>> {
    static C: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Entries ranked by cosine to the query vector (only vectors of the current model).
/// The vectors are read from the database once and kept until they change.
pub fn nearest(db: &Db, model: &str, q: &[f32], limit: usize) -> Vec<(String, f32)> {
    let (db_id, generation, allowed): (String, String, std::collections::HashSet<String>) = {
        let c = db.lock();
        let _ = c.execute("INSERT OR IGNORE INTO meta (key, value) VALUES ('embed_cache_id', ?1)", [util::new_id("ec")]);
        let _ = c.execute("INSERT OR IGNORE INTO meta (key, value) VALUES ('embed_gen', '1')", []);
        let get = |k: &str| c.query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| r.get::<_, String>(0)).unwrap_or_default();
        let allowed = c.prepare("SELECT id FROM memory WHERE status IN ('current', 'disputed')")
            .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect()))
            .unwrap_or_default();
        (get("embed_cache_id"), get("embed_gen"), allowed)
    };
    let mut map = cache().lock().unwrap_or_else(|e| e.into_inner());
    let fresh = map.get(&db_id).is_some_and(|c| c.generation == generation && c.model == model);
    if !fresh {
        let rows: Vec<(String, Vec<f32>)> = {
            let c = db.lock();
            c.prepare("SELECT entry_id, vec FROM memory_vectors WHERE model = ?1")
                .and_then(|mut st| st.query_map([model], |r| Ok((r.get::<_, String>(0)?, from_blob(&r.get::<_, Vec<u8>>(1)?)))).map(|x| x.flatten().collect()))
                .unwrap_or_else(|e| {
                    eprintln!("embed: could not load vectors: {e}");
                    vec![]
                })
        };
        map.insert(db_id.clone(), Cached { generation, model: model.to_string(), rows });
    }
    let rows = &map[&db_id].rows;
    // The best piece of each entry counts.
    let mut best: HashMap<&str, f32> = HashMap::new();
    for (id, v) in rows {
        let base = base_id(id);
        if !allowed.contains(base) || v.len() != q.len() {
            continue;
        }
        let s = cosine(q, v);
        if s >= MIN_COSINE {
            let e = best.entry(base).or_insert(s);
            if s > *e { *e = s; }
        }
    }
    let mut scored: Vec<(String, f32)> = best.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    scored.truncate(limit);
    scored
}

/// Reciprocal rank fusion of ranked id lists.
pub fn rrf(lists: &[Vec<String>], limit: usize) -> Vec<String> {
    let mut score: HashMap<&str, f64> = HashMap::new();
    let mut first: HashMap<&str, usize> = HashMap::new();
    let mut n = 0;
    for list in lists {
        for (rank, id) in list.iter().enumerate() {
            *score.entry(id).or_default() += 1.0 / (RRF_K + rank as f64 + 1.0);
            first.entry(id).or_insert_with(|| { n += 1; n });
        }
    }
    let mut ids: Vec<&str> = score.keys().copied().collect();
    ids.sort_by(|a, b| score[b].partial_cmp(&score[a]).unwrap_or(std::cmp::Ordering::Equal).then(first[a].cmp(&first[b])));
    ids.into_iter().take(limit).map(String::from).collect()
}

/// FTS5 plus vectors, merged with RRF. With no embedder (or a failed query) this is FTS5 alone.
pub fn hybrid(db: &Db, emb: Option<&dyn Embedder>, query: &str, limit: i64) -> Result<Vec<Entry>, (Vec<Entry>, String)> {
    let fts = memory::search(db, query, limit * 3);
    let Some(emb) = emb else { return Ok(fts.into_iter().take(limit as usize).collect()) };
    if query.trim().is_empty() {
        return Ok(fts);
    }
    let q = match emb.embed(&[query.chars().take(1000).collect()], true) {
        Ok(mut v) if !v.is_empty() => v.remove(0),
        Ok(_) => return Err((fts.into_iter().take(limit as usize).collect(), "empty embedding".into())),
        Err(e) => return Err((fts.into_iter().take(limit as usize).collect(), e)),
    };
    let near = nearest(db, &emb.model(), &q, (limit * 3) as usize);
    let mut by_id: HashMap<String, Entry> = fts.iter().map(|e| (e.id.clone(), e.clone())).collect();
    let missing: Vec<String> = near.iter().map(|n| n.0.clone()).filter(|id| !by_id.contains_key(id)).collect();
    for e in memory::get_many(db, &missing) {
        by_id.insert(e.id.clone(), e);
    }
    let mut lists = vec![fts.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), near.iter().map(|n| n.0.clone()).collect()];
    // A third, small vote: facts the assistant loaded or used lately rank a little higher.
    let mut used: Vec<(&String, i64)> = by_id.iter().filter_map(|(id, e)| e.last_used.map(|t| (id, t))).collect();
    if used.len() >= 2 {
        used.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        lists.push(used.into_iter().map(|(id, _)| id.clone()).collect());
    }
    let fused = rrf(&lists, limit as usize);
    Ok(fused.into_iter().filter_map(|id| by_id.remove(&id)).filter(|e| e.status != "outdated").collect())
}

// ---------------- in the app ----------------

fn backing_off(app: &App) -> bool {
    util::unix_now() < app.mark("embed_backoff")
}

/// `search_memory` for the model and the API. Blocking: call from a blocking thread.
pub fn search(app: &App, query: &str, limit: i64) -> Vec<Entry> {
    let emb = global().filter(|_| !backing_off(app));
    match hybrid(&app.db, emb.as_deref(), query, limit) {
        Ok(v) => v,
        Err((v, _)) => {
            app.set_mark("embed_backoff", util::unix_now() + BACKOFF_SECS);
            v
        }
    }
}

/// Called by the core timer: embed new and changed entries (and backfill old ones) in the background.
pub fn maybe_work(app: &Arc<App>) {
    let Some(emb) = global() else { return };
    if backing_off(app) || app.mark("embed_busy") == 1 {
        return;
    }
    app.set_mark("embed_busy", 1);
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(e) = embed_pending(&app.db, emb.as_ref()) {
            eprintln!("search by meaning: {e} (trying again in {} minutes)", BACKOFF_SECS / 60);
            app.set_mark("embed_backoff", util::unix_now() + BACKOFF_SECS);
        }
        app.set_mark("embed_busy", 0);
    });
}

/// For `GET /v1/status`-style reports: model, how many entries have a vector, how many wait.
pub fn status(app: &App) -> Value {
    let Some(emb) = global() else { return json!({ "on": false }) };
    let model = emb.model();
    let have: i64 = app.db.lock().query_row("SELECT COUNT(*) FROM memory_vectors WHERE model = ?1", [&model], |r| r.get(0)).unwrap_or(0);
    json!({ "on": true, "model": model, "vectors": have, "waiting": stale(&app.db, &model, 10_000).len(), "backing_off": backing_off(app) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{Trust, create};
    use std::sync::Mutex;

    /// Words to fixed axes, so "car" and "vehicle" land near each other without a model.
    struct Fake {
        model: String,
        calls: Mutex<usize>,
        fail: bool,
    }

    impl Fake {
        fn new(model: &str) -> Self {
            Fake { model: model.into(), calls: Mutex::new(0), fail: false }
        }
    }

    impl Embedder for Fake {
        fn model(&self) -> String {
            self.model.clone()
        }
        fn embed(&self, texts: &[String], _query: bool) -> Result<Vec<Vec<f32>>, String> {
            *self.calls.lock().unwrap() += 1;
            if self.fail {
                return Err("down".into());
            }
            Ok(texts.iter().map(|t| {
                let t = t.to_lowercase();
                let axis = |words: &[&str]| if words.iter().any(|w| t.contains(w)) { 1.0 } else { 0.0 };
                vec![axis(&["car", "vehicle", "drive"]), axis(&["dog", "puppy", "pet"]), axis(&["piano", "music"]), 0.1]
            }).collect())
        }
    }

    fn entry(db: &Db, title: &str, summary: &str) -> Entry {
        create(db, Entry { title: title.into(), summary: summary.into(), topic_path: "Things".into(), ..Default::default() }, Trust::User, "test")
    }

    #[test]
    fn blobs_round_trip_and_cosine() {
        let v = vec![0.5f32, -1.25, 3.0];
        assert_eq!(from_blob(&to_blob(&v)), v);
        assert!((cosine(&[1.0, 0.0], &[2.0, 0.0]) - 1.0).abs() < 1e-6);
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0, "different sizes never match");
    }

    #[test]
    fn rrf_rewards_agreement() {
        let a = vec!["x".to_string(), "y".into(), "z".into()];
        let b = vec!["z".to_string(), "w".into()];
        let out = rrf(&[a, b], 10);
        assert_eq!(out[0], "z", "in both lists beats first in one");
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn parses_openai_reply_in_index_order() {
        let v = parse_embeddings(r#"{"data":[{"index":1,"embedding":[2.0]},{"index":0,"embedding":[1.0]}]}"#, 2).unwrap();
        assert_eq!(v, vec![vec![1.0], vec![2.0]]);
        assert!(parse_embeddings(r#"{"data":[]}"#, 1).is_err());
    }

    #[test]
    fn only_loopback_addresses() {
        assert!(loopback("http://127.0.0.1:11434/v1") && loopback("http://localhost:11434/v1") && loopback("http://[::1]:11434/v1"));
        assert!(!loopback("https://api.example.com/v1") && !loopback("http://192.168.1.4:11434/v1") && !loopback("http://localhost.evil.com/v1"));
    }

    #[test]
    fn hybrid_finds_by_meaning_and_backfills_and_reembeds() {
        let db = Db::open_memory().unwrap();
        let car = entry(&db, "Red hatchback", "The user drives a red car to work");
        let dog = entry(&db, "Rex", "Their puppy, a beagle");
        let fake = Fake::new("fake-1");
        assert_eq!(embed_pending(&db, &fake).unwrap(), 2, "backfill both");
        assert_eq!(embed_pending(&db, &fake).unwrap(), 0, "nothing left");
        // "vehicle" is not a word in either entry: FTS alone finds nothing, the vector finds the car.
        assert!(memory::search(&db, "vehicle", 10).is_empty());
        let hits = hybrid(&db, Some(&fake as &dyn Embedder), "vehicle", 10).ok().unwrap();
        assert_eq!(hits.first().map(|e| e.id.clone()), Some(car.id.clone()));
        assert!(!hits.iter().any(|e| e.id == dog.id), "unrelated entries stay out");
        // A changed entry is embedded again; a new model re-embeds everything.
        memory::update(&db, &dog.id, &json!({ "summary": "Their pet dog moved to a farm" }), "user", None, None).ok().unwrap();
        assert_eq!(embed_pending(&db, &fake).unwrap(), 1);
        assert_eq!(embed_pending(&db, &Fake::new("fake-2")).unwrap(), 2);
        // An erased entry loses its vector.
        memory::erase(&db, &car.id);
        embed_pending(&db, &Fake::new("fake-2")).unwrap();
        let n: i64 = db.lock().query_row("SELECT COUNT(*) FROM memory_vectors", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn a_down_embedder_falls_back_to_fts() {
        let db = Db::open_memory().unwrap();
        let e = entry(&db, "Piano lessons", "Tuesdays at five");
        let down = Fake { fail: true, ..Fake::new("x") };
        assert!(embed_pending(&db, &down).is_err());
        let (hits, _) = hybrid(&db, Some(&down as &dyn Embedder), "piano", 5).err().unwrap();
        assert_eq!(hits[0].id, e.id);
        assert_eq!(hybrid(&db, None, "piano", 5).ok().unwrap()[0].id, e.id);
    }
    /// Fails any batch that holds the word "poison", until `heal` is set.
    struct Flaky {
        inner: Fake,
        heal: std::sync::atomic::AtomicBool,
    }

    impl Embedder for Flaky {
        fn model(&self) -> String {
            self.inner.model()
        }
        fn embed(&self, texts: &[String], q: bool) -> Result<Vec<Vec<f32>>, String> {
            if !self.heal.load(std::sync::atomic::Ordering::SeqCst) && texts.iter().any(|t| t.contains("poison")) {
                return Err("bad batch".into());
            }
            self.inner.embed(texts, q)
        }
    }

    #[test]
    fn one_failing_batch_is_skipped_and_retried_on_the_next_pass() {
        let db = Db::open_memory().unwrap();
        for i in 0..BATCH {
            entry(&db, &format!("Car {i}"), "A vehicle");
        }
        let bad = entry(&db, "Poison", "poison goes here");
        let f = Flaky { inner: Fake::new("f"), heal: false.into() };
        assert_eq!(embed_pending(&db, &f).unwrap(), BATCH, "the good batch is stored although the last one failed");
        assert_eq!(stale(&db, "f", 10).iter().map(|e| e.id.clone()).collect::<Vec<_>>(), vec![bad.id.clone()]);
        f.heal.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(embed_pending(&db, &f).unwrap(), 1);
        assert!(stale(&db, "f", 10).is_empty());
    }

    #[test]
    fn an_unchanged_entry_is_never_embedded_twice() {
        let db = Db::open_memory().unwrap();
        let e = entry(&db, "Rex", "Their puppy");
        let fake = Fake::new("once");
        assert_eq!(embed_pending(&db, &fake).unwrap(), 1);
        let calls = *fake.calls.lock().unwrap();
        for _ in 0..3 {
            assert_eq!(embed_pending(&db, &fake).unwrap(), 0);
        }
        assert_eq!(*fake.calls.lock().unwrap(), calls, "no entry was read and sent again");
        memory::update(&db, &e.id, &json!({ "detail": "now bigger" }), "user", None, None).ok().unwrap();
        assert_eq!(stale(&db, "once", 10).len(), 1, "a new version needs a new vector");
    }

    #[test]
    fn a_long_entry_is_found_by_its_last_part() {
        let db = Db::open_memory().unwrap();
        let mut e = entry(&db, "Long notes", "Things written over time");
        let detail = format!("{} I practise piano every day.", "filler ".repeat(700)); // about 4900 chars: the piano line is in piece 1
        e = memory::update(&db, &e.id, &json!({ "detail": detail }), "user", None, None).ok().unwrap();
        let fake = Fake::new("long");
        embed_pending(&db, &fake).unwrap();
        let n: i64 = db.lock().query_row("SELECT COUNT(*) FROM memory_vectors", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2, "two pieces");
        let q = fake.embed(&["music".to_string()], true).unwrap().remove(0);
        assert_eq!(nearest(&db, "long", &q, 5).first().map(|x| x.0.clone()), Some(e.id.clone()), "found through piece 1, reported once under the entry id");
        assert_eq!(nearest(&db, "long", &q, 5).len(), 1);
        memory::erase(&db, &e.id);
        let n: i64 = db.lock().query_row("SELECT COUNT(*) FROM memory_vectors", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "erase removes every piece");
    }

    #[test]
    fn the_vector_cache_follows_erase_and_new_entries() {
        let db = Db::open_memory().unwrap();
        let car = entry(&db, "Red hatchback", "A red car");
        let fake = Fake::new("cache");
        embed_pending(&db, &fake).unwrap();
        let q = fake.embed(&["vehicle".to_string()], true).unwrap().remove(0);
        assert_eq!(nearest(&db, "cache", &q, 5).len(), 1);
        memory::erase(&db, &car.id);
        assert!(nearest(&db, "cache", &q, 5).is_empty(), "an erased entry is gone from the cached vectors at once");
        let van = entry(&db, "White van", "A vehicle for work");
        embed_pending(&db, &fake).unwrap();
        assert_eq!(nearest(&db, "cache", &q, 5).first().map(|x| x.0.clone()), Some(van.id.clone()), "a new vector shows up in the next search");
    }

    #[test]
    fn two_databases_do_not_share_cached_vectors() {
        let (a, b) = (Db::open_memory().unwrap(), Db::open_memory().unwrap());
        entry(&a, "Red hatchback", "A red car");
        let fake = Fake::new("two");
        embed_pending(&a, &fake).unwrap();
        let q = fake.embed(&["vehicle".to_string()], true).unwrap().remove(0);
        assert_eq!(nearest(&a, "two", &q, 5).len(), 1);
        assert!(nearest(&b, "two", &q, 5).is_empty());
    }
}
