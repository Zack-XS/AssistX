//! Smart memory queries (docs/04). Memory may grow very large; nothing here shrinks it. Every
//! entry gets plain labels (kind, folder, who it is about, who said it, how sure, status, date) and
//! can be reached by words, by label filters, or by browsing:
//!
//! - `search_memory` takes `query` / `queries` and any mix of filters (`folder`, `person`, `kind`,
//!   `status`, `source`, `since`, `until`, `min_confidence`), a `sort`, and `limit` / `offset` to page.
//! - `memory_overview` is the table of contents: counts by folder, kind, source and status, the
//!   people kept, and the filter to use for each.
//!
//! Browsing (no words) runs in SQL with `ORDER BY`, `LIMIT`, `OFFSET`, so a very large store is
//! never loaded whole. Word queries find candidates with search by meaning, then apply the same
//! filters in SQL.

use crate::App;
use crate::db::Db;
use crate::memory::{self, COLS, Entry, row_entry};
use crate::util;
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};

pub const KINDS: [&str; 5] = ["profile", "timeline", "group", "question", "fact"];
const DEFAULT_LIMIT: usize = 15;
const MAX_LIMIT: usize = 50;
/// Candidates taken from word search per query when no filter is set (with a filter, all entries are ranked).
const CANDIDATES: i64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Relevance,
    Newest,
    Oldest,
    Importance,
    /// Least sure first: what to check with the user.
    Doubtful,
}

#[derive(Clone, Debug)]
pub struct Query {
    pub words: Vec<String>,
    pub folder: Option<String>,
    /// Only the files directly in `folder`, not its subfolders (the page opens one folder at a time).
    pub direct: bool,
    pub person: Option<String>,
    pub kind: Option<String>,
    /// `current` (default: current and disputed), `disputed`, `outdated`, or `any`.
    pub status: Option<String>,
    /// `you`, `assistant`, or `outside`.
    pub source: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    /// The days as asked (YYYY-MM-DD), for the answer.
    pub since_day: Option<String>,
    pub until_day: Option<String>,
    pub min_confidence: Option<f64>,
    pub sort: Sort,
    pub limit: usize,
    pub offset: usize,
}

pub struct Page {
    pub items: Vec<Entry>,
    pub total: usize,
    /// "my mom" -> names it was swapped for, shown in the answer.
    pub resolved: Vec<(String, Vec<String>)>,
}

fn text(a: &Value, k: &str) -> Option<String> {
    a[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// `2026-11-15` -> start of that day, plus `days` more days, in the user's zone (a real instant, like `memory.updated`).
fn day_start(s: &str, tz: &str, days: i64) -> Result<i64, String> {
    crate::remember::day_of(s).map(|d| crate::scheduler::zone(tz).local_to_utc((d + days) * 86_400)).ok_or_else(|| format!("'{s}' is not a date. Use YYYY-MM-DD, like 2026-11-15."))
}

/// Read the tool arguments. Plain-language errors, so a small model can fix its call.
/// `tz` is the user's time zone name: `since` and `until` are days in that zone.
pub fn from_args(a: &Value, tz: &str) -> Result<Query, String> {
    let mut words: Vec<String> = a["queries"].as_array().map(|l| l.iter().filter_map(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default();
    if let Some(q) = text(a, "query") {
        words.insert(0, q);
    }
    words.dedup();
    words.truncate(3);
    let one_of = |k: &str, ok: &[&str]| -> Result<Option<String>, String> {
        match text(a, k) {
            None => Ok(None),
            Some(v) => {
                let v = v.to_lowercase();
                if ok.contains(&v.as_str()) { Ok(Some(v)) } else { Err(format!("`{k}` must be one of: {}.", ok.join(", "))) }
            }
        }
    };
    let kind = one_of("kind", &KINDS)?;
    let status = one_of("status", &["current", "disputed", "outdated", "any"])?;
    let source = one_of("source", &["you", "assistant", "outside"])?;
    let sort = match one_of("sort", &["relevance", "newest", "oldest", "importance", "doubtful"])?.as_deref() {
        Some("newest") => Sort::Newest,
        Some("oldest") => Sort::Oldest,
        Some("importance") => Sort::Importance,
        Some("doubtful") => Sort::Doubtful,
        Some(_) => Sort::Relevance,
        None => if words.is_empty() { Sort::Newest } else { Sort::Relevance },
    };
    let since_day = text(a, "since");
    let since = since_day.as_deref().map(|s| day_start(s, tz, 0)).transpose()?;
    // `until` is a day too, and that day is included.
    let until_day = text(a, "until");
    let until = until_day.as_deref().map(|s| day_start(s, tz, 1)).transpose()?;
    Ok(Query {
        words, folder: text(a, "folder"), direct: a["direct"].as_bool().unwrap_or(false), person: text(a, "person"), kind, status, source, since, until, since_day, until_day,
        min_confidence: a["min_confidence"].as_f64().map(|c| c.clamp(0.0, 1.0)),
        sort,
        limit: a["limit"].as_u64().map(|n| n as usize).unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT),
        offset: a["offset"].as_u64().unwrap_or(0) as usize,
    })
}

impl Query {
    /// True when any filter besides the default status narrows the result.
    fn filtered(&self) -> bool {
        self.folder.is_some() || self.person.is_some() || self.kind.is_some() || self.source.is_some() || self.since.is_some() || self.until.is_some()
            || self.min_confidence.is_some() || self.status.as_deref().is_some_and(|s| s != "current")
    }

    /// The filters that were really used, for the answer (so the model sees what it asked).
    pub fn used(&self) -> Value {
        let mut m = serde_json::Map::new();
        if !self.words.is_empty() { m.insert("queries".into(), json!(self.words)); }
        for (k, v) in [("folder", &self.folder), ("person", &self.person), ("kind", &self.kind), ("status", &self.status), ("source", &self.source)] {
            if let Some(v) = v { m.insert(k.into(), json!(v)); }
        }
        if let Some(d) = &self.since_day { m.insert("since".into(), json!(d)); }
        if let Some(d) = &self.until_day { m.insert("until".into(), json!(d)); }
        if let Some(c) = self.min_confidence { m.insert("min_confidence".into(), json!(c)); }
        Value::Object(m)
    }
}

// ---------------- labels ----------------

/// What kind of entry this is, in one plain word.
pub fn kind_of(e: &Entry) -> &'static str {
    let t = e.title.trim_end();
    if t.ends_with(" profile") {
        "profile"
    } else if t.ends_with(" timeline") {
        "timeline"
    } else if t.ends_with(" group") {
        "group"
    } else if memory::top_of(&e.topic_path) == "Questions" {
        "question"
    } else {
        "fact"
    }
}

fn said_by(trust: &str) -> &'static str {
    match trust {
        "user" => "you said it",
        "inferred" => "the assistant worked it out",
        _ => "an outside source said it",
    }
}

fn sure(c: f64) -> &'static str {
    if c >= 0.8 { "sure" } else if c >= 0.5 { "likely" } else { "not sure" }
}

/// One entry as the model and the app read it: plain labels first, then the summary.
/// Keeps the older keys (`topic`, `trust`) so nothing that read them breaks.
pub fn label(e: &Entry) -> Value {
    let who: Vec<&String> = e.people.iter().take(6).collect();
    json!({
        "id": format!("mem:{}", e.id), "title": e.title, "kind": kind_of(e), "folder": e.topic_path, "topic": e.topic_path,
        "about": who, "said_by": said_by(&e.source_trust), "trust": e.source_trust, "sure": sure(e.confidence),
        "status": e.status, "updated": util::iso(e.updated).get(..10).unwrap_or(""),
        "summary": if e.sensitive() { "personal notes (sensitive)".to_string() } else { e.summary.clone() },
    })
}

// ---------------- running a query ----------------

fn like(s: &str) -> String {
    format!("%{}%", s.to_lowercase().replace(['%', '_'], ""))
}

/// The WHERE clause and its values. `ids` limits the search to word-search candidates.
fn filter_sql(db: &Db, q: &Query, ids: Option<&[String]>) -> (String, Vec<Sql>) {
    let mut w: Vec<String> = Vec::new();
    let mut p: Vec<Sql> = Vec::new();
    let mut add = |clause: &str, vals: Vec<Sql>| {
        // Number each `?` after the ones already used: `?3`, `?4`, ...
        let mut c = String::new();
        let mut parts = clause.split('?');
        c.push_str(parts.next().unwrap_or(""));
        for (part, v) in parts.zip(vals) {
            p.push(v);
            c.push_str(&format!("?{}{part}", p.len()));
        }
        w.push(c);
    };
    match q.status.as_deref() {
        None | Some("current") => add("status IN ('current', 'disputed')", vec![]),
        Some("any") => {}
        Some(s) => add("status = ?", vec![Sql::Text(s.into())]),
    }
    if let Some(f) = &q.folder {
        let path = memory::clean_topic_in(f, &memory::custom_tops(&memory::folder_rows(db)));
        if q.direct {
            add("topic_path = ?", vec![Sql::Text(path)]);
        } else {
            add("(topic_path = ? OR topic_path LIKE ?)", vec![Sql::Text(path.clone()), Sql::Text(format!("{path}/%"))]);
        }
    }
    if let Some(name) = &q.person {
        let slug = memory::slug_of(name);
        add("(lower(title) LIKE ? OR lower(people) LIKE ? OR lower(topic_path) LIKE ?)", vec![Sql::Text(like(name)), Sql::Text(like(name)), Sql::Text(like(&slug))]);
    }
    if let Some(k) = &q.kind {
        match k.as_str() {
            "profile" => add("title LIKE '% profile'", vec![]),
            "timeline" => add("title LIKE '% timeline'", vec![]),
            "group" => add("title LIKE '% group'", vec![]),
            "question" => add("topic_path LIKE 'Questions%'", vec![]),
            _ => add("(title NOT LIKE '% profile' AND title NOT LIKE '% timeline' AND title NOT LIKE '% group' AND topic_path NOT LIKE 'Questions%')", vec![]),
        }
    }
    if let Some(s) = &q.source {
        let t = match s.as_str() { "you" => "user", "assistant" => "inferred", _ => "outside" };
        add("source_trust = ?", vec![Sql::Text(t.into())]);
    }
    if let Some(t) = q.since { add("updated >= ?", vec![Sql::Integer(t)]); }
    if let Some(t) = q.until { add("updated < ?", vec![Sql::Integer(t)]); }
    if let Some(c) = q.min_confidence { add("confidence >= ?", vec![Sql::Real(c)]); }
    if let Some(ids) = ids {
        add("id IN (SELECT value FROM json_each(?))", vec![Sql::Text(json!(ids).to_string())]);
    }
    (if w.is_empty() { "1".into() } else { w.join(" AND ") }, p)
}

fn order_sql(s: Sort) -> &'static str {
    match s {
        Sort::Newest | Sort::Relevance => "updated DESC, n DESC",
        Sort::Oldest => "updated ASC, n ASC",
        Sort::Importance => "importance DESC, updated DESC",
        Sort::Doubtful => "confidence ASC, updated DESC",
    }
}

/// Entries that hold every word, for the statuses word search leaves out (`outdated`, `any`).
fn plain_text_ids(db: &Db, words: &[String], take: i64) -> Vec<String> {
    let c = db.lock();
    let mut out: Vec<String> = Vec::new();
    for w in words {
        let r = c.prepare("SELECT id FROM memory WHERE lower(title || ' ' || summary || ' ' || detail) LIKE ?1 ORDER BY updated DESC LIMIT ?2")
            .and_then(|mut st| st.query_map(rusqlite::params![like(w), take], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect::<Vec<_>>()));
        match r {
            Ok(v) => out.extend(v),
            Err(e) => eprintln!("memory: text search failed: {e}"),
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|i| seen.insert(i.clone()));
    out
}

/// Run a query. Blocking: call from a blocking thread (word search may call the embedder).
pub fn run(app: &App, q: &Query) -> Page {
    let started = std::time::Instant::now();
    let page = if q.words.is_empty() { browse(&app.db, q) } else { search(app, q) };
    eprintln!("memory: query {} -> {} of {} in {} ms", q.used(), page.items.len(), page.total, started.elapsed().as_millis());
    page
}

fn browse(db: &Db, q: &Query) -> Page {
    let (clause, params) = filter_sql(db, q, None);
    let c = db.lock();
    let total: i64 = c.query_row(&format!("SELECT COUNT(*) FROM memory WHERE {clause}"), rusqlite::params_from_iter(params.iter()), |r| r.get(0)).unwrap_or(0);
    let mut all = params.clone();
    all.push(Sql::Integer(q.limit as i64));
    all.push(Sql::Integer(q.offset as i64));
    let sql = format!("SELECT {COLS} FROM memory WHERE {clause} ORDER BY {} LIMIT ?{} OFFSET ?{}", order_sql(q.sort), params.len() + 1, params.len() + 2);
    let items = c.prepare(&sql).and_then(|mut st| st.query_map(rusqlite::params_from_iter(all.iter()), row_entry).map(|r| r.flatten().collect())).unwrap_or_else(|e| {
        eprintln!("memory: browse failed: {e}");
        vec![]
    });
    Page { items, total: total.max(0) as usize, resolved: vec![] }
}

fn search(app: &App, q: &Query) -> Page {
    let db = &app.db;
    // "my mom" also searches the name it points at.
    let resolved: Vec<(String, Vec<String>)> = q.words.iter().flat_map(|w| resolve_relations(db, w)).collect();
    let words = with_names(&q.words, &resolved);
    // Candidates in relevance order: by words and meaning, or plain text for the statuses search skips.
    let plain = matches!(q.status.as_deref(), Some("outdated") | Some("any"));
    // With a filter, rank the whole store: the filters run after ranking, so a cut at CANDIDATES would drop matches.
    // shortcut: this ranks every entry per word when filtering; move the filter into the ranking query if stores get very large.
    let take = if q.filtered() { db.lock().query_row("SELECT COUNT(*) FROM memory", [], |r| r.get::<_, i64>(0)).unwrap_or(CANDIDATES).max(CANDIDATES) } else { CANDIDATES };
    let ids: Vec<String> = if plain {
        plain_text_ids(db, &words, take)
    } else {
        let mut seen = std::collections::HashSet::new();
        words.iter().flat_map(|w| crate::embed::search(app, w, take)).map(|e| e.id).filter(|i| seen.insert(i.clone())).collect()
    };
    if ids.is_empty() {
        return Page { items: vec![], total: 0, resolved };
    }
    let (clause, params) = filter_sql(db, q, Some(&ids));
    let rows: Vec<Entry> = {
        let c = db.lock();
        c.prepare(&format!("SELECT {COLS} FROM memory WHERE {clause}"))
            .and_then(|mut st| st.query_map(rusqlite::params_from_iter(params.iter()), row_entry).map(|r| r.flatten().collect()))
            .unwrap_or_else(|e| {
                eprintln!("memory: filter failed: {e}");
                vec![]
            })
    };
    let mut rows = rows;
    match q.sort {
        Sort::Relevance => {
            let pos = |e: &Entry| ids.iter().position(|i| *i == e.id).unwrap_or(usize::MAX);
            rows.sort_by_key(pos);
        }
        Sort::Newest => rows.sort_by(|a, b| b.updated.cmp(&a.updated)),
        Sort::Oldest => rows.sort_by(|a, b| a.updated.cmp(&b.updated)),
        Sort::Importance => rows.sort_by(|a, b| b.importance.partial_cmp(&a.importance).unwrap_or(std::cmp::Ordering::Equal)),
        Sort::Doubtful => rows.sort_by(|a, b| a.confidence.partial_cmp(&b.confidence).unwrap_or(std::cmp::Ordering::Equal)),
    }
    let total = rows.len();
    Page { items: rows.into_iter().skip(q.offset).take(q.limit).collect(), total, resolved }
}

/// How the answer reads: labelled results, how many there are in all, and how to get the rest.
pub fn answer(q: &Query, page: &Page) -> Value {
    let shown_to = q.offset + page.items.len();
    let mut out = json!({
        "total": page.total,
        "showing": if page.items.is_empty() { "none".to_string() } else { format!("{}-{}", q.offset + 1, shown_to) },
        "next_offset": if shown_to < page.total { json!(shown_to) } else { Value::Null },
        "filters": q.used(),
    });
    if !page.resolved.is_empty() {
        out["resolved"] = json!(page.resolved.iter().map(|(p, n)| (p.clone(), json!(n))).collect::<serde_json::Map<_, _>>());
    }
    out
}

// ---------------- "my mom" -> the name ----------------

/// Words for the same relation. "my mom", "my mum" and "my mother" mean one person.
const RELATIONS: &[&[&str]] = &[
    &["mom", "mum", "mother", "mama", "mommy"], &["dad", "father", "papa", "daddy"], &["brother", "bro"], &["sister", "sis"],
    &["wife"], &["husband"], &["son"], &["daughter"], &["grandma", "grandmother", "nana", "granny"], &["grandpa", "grandfather"],
    &["aunt"], &["uncle"], &["cousin"], &["boss"], &["friend"], &["girlfriend"], &["boyfriend"], &["partner"], &["teacher"],
    &["doctor"], &["dentist"],
];

fn has_word(hay: &str, needle: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let at = from + i;
        let end = at + needle.len();
        if edge(hay[..at].chars().next_back()) && edge(hay[end..].chars().next()) {
            return true;
        }
        from = end;
    }
    false
}

/// Names of the people whose profile says they are this relation to the user ("Relation: mom").
/// A relation to someone else ("mother of Mia") does not count.
fn people_who_are(db: &Db, group: &[&str]) -> Vec<String> {
    let likes: Vec<String> = group.iter().map(|g| format!("lower(detail) LIKE '%{g}%'")).collect();
    let sql = format!("SELECT {COLS} FROM memory WHERE status IN ('current', 'disputed') AND source_trust != 'outside' AND title LIKE '% profile' AND topic_path LIKE 'People/%' AND ({}) ORDER BY importance DESC LIMIT 40", likes.join(" OR "));
    let rows: Vec<Entry> = {
        let c = db.lock();
        c.prepare(&sql).and_then(|mut st| st.query_map([], row_entry).map(|r| r.flatten().collect())).unwrap_or_else(|e| {
            eprintln!("memory: relation lookup failed: {e}");
            vec![]
        })
    };
    rows.iter()
        .filter(|e| {
            let rel = e.detail.lines().find_map(|l| l.trim().strip_prefix("Relation:")).map(|r| r.trim().to_lowercase()).unwrap_or_default();
            !rel.is_empty() && !crate::links::is_user_relation(&rel) && !rel.contains(" of ") && !rel.contains("'s ") && group.iter().any(|g| has_word(&rel, g))
        })
        .map(|e| e.title.trim_end_matches(" profile").trim().to_string())
        .take(4)
        .collect()
}

/// "my mom" in a question -> the names it points at: `[("my mom", ["Anna"])]`.
pub fn resolve_relations(db: &Db, text: &str) -> Vec<(String, Vec<String>)> {
    let t = text.to_lowercase().replace('\u{2019}', "'");
    let mut out = Vec::new();
    for group in RELATIONS {
        for syn in group.iter() {
            let phrase = format!("my {syn}");
            if has_word(&t, &phrase) {
                let names = people_who_are(db, group);
                if !names.is_empty() {
                    out.push((phrase, names));
                }
                break;
            }
        }
    }
    out
}

/// The question again with each "my mom" swapped for the name, next to the original.
fn with_names(words: &[String], resolved: &[(String, Vec<String>)]) -> Vec<String> {
    let mut out: Vec<String> = words.to_vec();
    for w in words {
        let low = w.to_lowercase().replace('\u{2019}', "'");
        for (phrase, names) in resolved {
            // "my mom's birthday" -> "Anna's birthday"
            if let Some(at) = low.find(phrase.as_str()) {
                let mut s = w.clone();
                s.replace_range(at..at + phrase.len(), &names[0]);
                out.push(s);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|w| seen.insert(w.clone()));
    out.truncate(6);
    out
}

// ---------------- everything about one person, place or thing ----------------

fn lines_with(detail: &str, marks: &[&str]) -> Vec<String> {
    detail.lines().map(|l| l.trim().trim_start_matches(['-', '*', ' '])).filter(|l| marks.iter().any(|m| l.contains(m))).map(|l| l.chars().take(160).collect()).collect()
}

fn text_of(e: &Entry, max: usize) -> String {
    if e.sensitive() { "personal notes (sensitive)".into() } else { e.detail.chars().take(max).collect() }
}

/// Everything memory holds about one person, place or thing in one answer: profile, timeline,
/// other files in its folder, links, dates coming up, and entries that only mention it. The name
/// may be "my mom". Returns the answer and whether any of it came from an outside source.
pub fn about(app: &App, name: &str) -> (Value, bool) {
    let name = name.trim();
    let mut label_name = name.to_string();
    let mut via: Option<Value> = None;
    let resolved = resolve_relations(&app.db, name);
    if let Some((phrase, names)) = resolved.first() {
        label_name = names[0].clone();
        via = Some(json!({ phrase: names }));
    }
    let slug = memory::slug_of(&label_name);
    let labels = app.link_labels();
    let mut found = Vec::new();
    let mut outside = false;
    let mut in_folders: Vec<String> = Vec::new();
    for top in ["People", "Places", "Things"] {
        let folder = format!("{top}/{slug}");
        let files = memory::entries_in_folder(&app.db, &folder);
        if files.is_empty() {
            continue;
        }
        outside |= files.iter().any(|e| e.source_trust == "outside");
        in_folders.extend(files.iter().map(|e| e.id.clone()));
        let profile = files.iter().find(|e| kind_of(e) == "profile");
        let timeline = files.iter().find(|e| kind_of(e) == "timeline");
        let mut upcoming: Vec<String> = Vec::new();
        for e in profile.iter().chain(timeline.iter()).filter(|e| !e.sensitive()) {
            upcoming.extend(lines_with(&e.detail, &[", upcoming)", ", today)"]));
        }
        let newest_lines: Vec<String> = timeline.map(|t| {
            let all: Vec<&str> = t.detail.lines().filter(|l| !l.trim().is_empty()).collect();
            all.iter().rev().take(25).rev().map(|l| l.chars().take(200).collect()).collect()
        }).unwrap_or_default();
        found.push(json!({
            "folder": folder, "is_a": match top { "People" => "person", "Places" => "place", _ => "thing" },
            "profile": profile.map(|e| json!({ "label": label(e), "facts": text_of(e, 1800) })),
            "timeline": timeline.map(|e| json!({ "label": label(e), "newest_lines": if e.sensitive() { vec![] } else { newest_lines.clone() } })),
            "other_files": files.iter().filter(|e| !matches!(kind_of(e), "profile" | "timeline")).map(label).collect::<Vec<_>>(),
            "coming_up": upcoming,
            "linked": labels.get(&folder).map(|l| l.iter().take(10).cloned().collect::<Vec<_>>()).unwrap_or_default(),
        }));
    }
    // Entries that only name them (a note, a fact in another folder).
    let pat = like(&label_name);
    let mentions: Vec<Entry> = {
        let c = app.db.lock();
        c.prepare(&format!("SELECT {COLS} FROM memory WHERE status IN ('current', 'disputed') AND (lower(people) LIKE ?1 OR lower(places) LIKE ?1 OR lower(summary) LIKE ?1 OR lower(detail) LIKE ?1) ORDER BY updated DESC LIMIT 30"))
            .and_then(|mut st| st.query_map([pat], row_entry).map(|r| r.flatten().collect::<Vec<Entry>>()))
            .unwrap_or_default()
    }.into_iter().filter(|e| !in_folders.contains(&e.id)).take(8).collect();
    outside |= mentions.iter().any(|e| e.source_trust == "outside");
    let mut v = json!({
        "name": label_name, "found": found.len(),
        "results": found,
        "mentioned_in": mentions.iter().map(label).collect::<Vec<_>>(),
    });
    if let Some(via) = via { v["resolved"] = via; }
    if found.is_empty() {
        // Close names, so the next call can be right.
        let like_q = format!("%{}%", label_name.to_lowercase().replace(['%', '_'], ""));
        let near: Vec<String> = {
            let c = app.db.lock();
            c.prepare("SELECT title FROM memory WHERE status IN ('current', 'disputed') AND title LIKE '% profile' AND lower(title) LIKE ?1 LIMIT 8")
                .and_then(|mut st| st.query_map([like_q], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect())).unwrap_or_default()
        };
        v["did_you_mean"] = json!(near.iter().map(|t| t.trim_end_matches(" profile")).collect::<Vec<_>>());
        v["note"] = json!("Nothing is filed under that name. Try search_memory with the name, or memory_overview to see who is kept.");
    }
    (v, outside)
}

// ---------------- the table of contents ----------------

/// Counts by folder, kind, source and status; the people kept; the newest entries. Each count
/// says which filter reaches it, so the next call is easy to write.
pub fn overview(db: &Db) -> Value {
    let c = db.lock();
    let rows = |sql: &str| -> Vec<(String, i64)> {
        c.prepare(sql).and_then(|mut st| st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map(|x| x.flatten().collect())).unwrap_or_else(|e| {
            eprintln!("memory: overview failed: {e}");
            vec![]
        })
    };
    let live = "status IN ('current', 'disputed')";
    let total: i64 = c.query_row(&format!("SELECT COUNT(*) FROM memory WHERE {live}"), [], |r| r.get(0)).unwrap_or(0);
    // Two levels of folders: `People`, `People/family`.
    let mut folders: std::collections::BTreeMap<String, i64> = Default::default();
    for (path, n) in rows(&format!("SELECT topic_path, COUNT(*) FROM memory WHERE {live} GROUP BY topic_path")) {
        let mut acc = String::new();
        for seg in path.split('/').take(2) {
            if !acc.is_empty() { acc.push('/'); }
            acc.push_str(seg);
            *folders.entry(acc.clone()).or_default() += n;
        }
    }
    let kinds = rows(&format!("SELECT CASE WHEN title LIKE '% profile' THEN 'profile' WHEN title LIKE '% timeline' THEN 'timeline' WHEN title LIKE '% group' THEN 'group' WHEN topic_path LIKE 'Questions%' THEN 'question' ELSE 'fact' END, COUNT(*) FROM memory WHERE {live} GROUP BY 1"));
    let sources = rows(&format!("SELECT source_trust, COUNT(*) FROM memory WHERE {live} GROUP BY source_trust"));
    let statuses = rows("SELECT status, COUNT(*) FROM memory GROUP BY status");
    let people: Vec<String> = c.prepare(&format!("SELECT title FROM memory WHERE {live} AND title LIKE '% profile' ORDER BY importance DESC, updated DESC LIMIT 60"))
        .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0)).map(|x| x.flatten().collect())).unwrap_or_default();
    let doubtful: i64 = c.query_row(&format!("SELECT COUNT(*) FROM memory WHERE status = 'current' AND confidence < 0.5"), [], |r| r.get(0)).unwrap_or(0);
    let newest: Vec<Entry> = c.prepare(&format!("SELECT {COLS} FROM memory WHERE {live} ORDER BY updated DESC, n DESC LIMIT 5"))
        .and_then(|mut st| st.query_map([], row_entry).map(|x| x.flatten().collect())).unwrap_or_default();
    drop(c);
    let source_word = |s: &str| match s { "user" => "you", "inferred" => "assistant", _ => "outside" };
    json!({
        "total": total,
        "by_folder": folders.iter().map(|(f, n)| json!({ "folder": f, "count": n, "use": format!("search_memory {{\"folder\":\"{f}\"}}") })).collect::<Vec<_>>(),
        "by_kind": kinds.iter().map(|(k, n)| json!({ "kind": k, "count": n, "use": format!("search_memory {{\"kind\":\"{k}\"}}") })).collect::<Vec<_>>(),
        "by_source": sources.iter().map(|(s, n)| json!({ "source": source_word(s), "count": n, "use": format!("search_memory {{\"source\":\"{}\"}}", source_word(s)) })).collect::<Vec<_>>(),
        "by_status": statuses.iter().map(|(s, n)| json!({ "status": s, "count": n })).collect::<Vec<_>>(),
        "people": people.iter().map(|t| t.trim_end_matches(" profile").to_string()).collect::<Vec<_>>(),
        "not_sure": { "count": doubtful, "use": "search_memory {\"sort\":\"doubtful\"}" },
        "newest": newest.iter().map(label).collect::<Vec<_>>(),
        "tip": "Browse with search_memory and filters alone (no words), or add words. Use `offset` to read on. `load mem:<id>` reads one entry in full.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{Trust, create};

    fn mk(db: &Db, title: &str, folder: &str, trust: Trust, people: &[&str], conf: f64) -> Entry {
        create(db, Entry { title: title.into(), summary: format!("{title} summary"), topic_path: folder.into(), confidence: conf,
            people: people.iter().map(|s| s.to_string()).collect(), ..Default::default() }, trust, "test")
    }

    fn q(a: Value) -> Query {
        from_args(&a, "UTC").unwrap()
    }

    fn ids(p: &Page) -> Vec<String> {
        p.items.iter().map(|e| e.title.clone()).collect()
    }

    fn seeded() -> Db {
        let db = Db::open_memory().unwrap();
        mk(&db, "Mia profile", "People/mia", Trust::User, &["Mia"], 0.9);
        mk(&db, "Mia timeline", "People/mia", Trust::User, &["Mia"], 0.9);
        mk(&db, "Sam profile", "People/sam", Trust::Inferred, &["Sam"], 0.4);
        mk(&db, "Piano lessons", "Things", Trust::User, &["Mia"], 0.8);
        mk(&db, "Email says sale", "Other", Trust::Outside, &[], 0.3);
        db
    }

    #[test]
    fn labels_say_what_an_entry_is() {
        let db = seeded();
        let e = memory::search(&db, "piano", 5).remove(0);
        let l = label(&e);
        assert_eq!((l["kind"].as_str(), l["said_by"].as_str(), l["sure"].as_str()), (Some("fact"), Some("you said it"), Some("sure")));
        assert_eq!(label(&memory::search(&db, "profile", 9).into_iter().find(|e| e.title == "Sam profile").unwrap())["kind"], "profile");
    }

    #[test]
    fn browsing_filters_by_folder_person_kind_and_source() {
        let db = seeded();
        let page = |a: Value| browse(&db, &q(a));
        assert_eq!(page(json!({})).total, 5);
        assert_eq!(page(json!({ "folder": "People" })).total, 3);
        assert_eq!(page(json!({ "folder": "people/mia" })).total, 2);
        assert_eq!(page(json!({ "folder": "People", "direct": true })).total, 0, "direct: only files in that very folder");
        assert_eq!(page(json!({ "folder": "People/mia", "direct": true })).total, 2);
        assert_eq!(page(json!({ "person": "mia" })).total, 3, "by title, people list or folder");
        assert_eq!(ids(&page(json!({ "kind": "timeline" }))), vec!["Mia timeline"]);
        assert_eq!(page(json!({ "kind": "profile" })).total, 2);
        assert_eq!(ids(&page(json!({ "source": "outside" }))), vec!["Email says sale"]);
        assert_eq!(ids(&page(json!({ "source": "assistant" }))), vec!["Sam profile"]);
        assert_eq!(ids(&page(json!({ "min_confidence": 0.85, "kind": "profile" }))), vec!["Mia profile"]);
        assert_eq!(page(json!({ "kind": "fact" })).total, 2);
    }

    #[test]
    fn paging_gives_every_entry_once_and_says_where_to_go_next() {
        let db = Db::open_memory().unwrap();
        for i in 0..7 {
            mk(&db, &format!("Fact {i}"), "Things", Trust::User, &[], 0.8);
        }
        let first = browse(&db, &q(json!({ "limit": 3 })));
        let a = answer(&q(json!({ "limit": 3 })), &first);
        assert_eq!((a["total"].as_u64(), a["showing"].as_str(), a["next_offset"].as_u64()), (Some(7), Some("1-3"), Some(3)));
        let last = browse(&db, &q(json!({ "limit": 3, "offset": 6 })));
        assert_eq!(last.items.len(), 1);
        assert!(answer(&q(json!({ "limit": 3, "offset": 6 })), &last)["next_offset"].is_null());
        let mut all: Vec<String> = Vec::new();
        for off in [0, 3, 6] {
            all.extend(ids(&browse(&db, &q(json!({ "limit": 3, "offset": off })))));
        }
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 7);
    }

    #[test]
    fn dates_and_status_filters() {
        let db = seeded();
        let old = mk(&db, "Old fact", "Things", Trust::User, &[], 0.8);
        db.lock().execute("UPDATE memory SET updated = ?1 WHERE id = ?2", rusqlite::params![crate::remember::day_of("2026-01-10").unwrap() * 86_400 + 100, old.id]).unwrap();
        memory::update(&db, &mk(&db, "Gone fact", "Things", Trust::User, &[], 0.8).id, &json!({ "status": "outdated" }), "user", None, None).ok().unwrap();
        assert_eq!(ids(&browse(&db, &q(json!({ "since": "2026-01-01", "until": "2026-01-31" })))), vec!["Old fact"]);
        assert_eq!(browse(&db, &q(json!({ "until": "2026-01-09" }))).total, 0);
        assert_eq!(ids(&browse(&db, &q(json!({ "status": "outdated" })))), vec!["Gone fact"]);
        assert_eq!(browse(&db, &q(json!({ "status": "any" }))).total, 7);
        assert_eq!(browse(&db, &q(json!({}))).total, 6, "outdated stays out unless asked for");
    }

    #[test]
    fn bad_arguments_get_plain_errors() {
        assert!(from_args(&json!({ "kind": "banana" }), "UTC").unwrap_err().contains("must be one of"));
        assert!(from_args(&json!({ "since": "last week" }), "UTC").unwrap_err().contains("YYYY-MM-DD"));
        assert_eq!(from_args(&json!({ "limit": 9999 }), "UTC").unwrap().limit, MAX_LIMIT);
        assert_eq!(from_args(&json!({}), "UTC").unwrap().sort, Sort::Newest);
        assert_eq!(from_args(&json!({ "query": "x" }), "UTC").unwrap().sort, Sort::Relevance);
    }

    fn person(db: &Db, name: &str, detail: &str) {
        create(db, Entry { title: format!("{name} profile"), summary: name.into(), detail: detail.into(), topic_path: format!("People/{}", memory::slug_of(name)), ..Default::default() }, Trust::User, "test");
    }

    #[test]
    fn my_mom_becomes_the_name_of_the_person_whose_relation_is_mom() {
        let db = Db::open_memory().unwrap();
        person(&db, "Anna", "Relation: mom\nBirthday: August 9");
        person(&db, "Rasam", "Relation: dad");
        person(&db, "Zoey", "Relation: mother of Mia");
        person(&db, "Zack", "Relation: me");
        assert_eq!(resolve_relations(&db, "When is my mom's birthday?"), vec![("my mom".to_string(), vec!["Anna".to_string()])]);
        assert_eq!(resolve_relations(&db, "call my Mum")[0].1, vec!["Anna".to_string()], "mum, mom and mother are one");
        let both = resolve_relations(&db, "my dad and my mother");
        assert_eq!(both.len(), 2);
        assert!(resolve_relations(&db, "mom jokes").is_empty(), "only 'my <relation>' counts");
        assert!(resolve_relations(&db, "my sister").is_empty(), "no one is filed as a sister");
        let w = with_names(&["my mom's birthday".to_string()], &resolve_relations(&db, "my mom"));
        assert_eq!(w, vec!["my mom's birthday".to_string(), "Anna's birthday".to_string()]);
    }

    #[test]
    fn doubtful_sort_puts_the_least_sure_first() {
        let db = seeded();
        assert_eq!(ids(&browse(&db, &q(json!({ "sort": "doubtful", "limit": 2 })))), vec!["Email says sale", "Sam profile"]);
    }

    #[test]
    fn overview_counts_and_points_at_filters() {
        let db = seeded();
        let o = overview(&db);
        assert_eq!(o["total"], 5);
        let folder = |f: &str| o["by_folder"].as_array().unwrap().iter().find(|x| x["folder"] == f).map(|x| x["count"].as_i64().unwrap());
        assert_eq!((folder("People"), folder("People/mia"), folder("Things")), (Some(3), Some(2), Some(1)));
        assert_eq!(o["people"].as_array().unwrap().len(), 2);
        assert_eq!(o["not_sure"]["count"], 2);
        assert!(o["by_kind"].as_array().unwrap().iter().any(|k| k["kind"] == "profile" && k["count"] == 2));
        assert_eq!(o["newest"].as_array().unwrap().len(), 5);
    }
}
