//! Searching memory more often, without putting all of memory in the prompt.
//!
//! 1. **Basic facts.** A small base memory is in every prompt: the short profile (`core`, built by
//!    dreaming from current, user-said, non-sensitive facts) and the next few upcoming dates.
//! 2. **Search rule.** `CUES` is the one list of phrases that mean "this may be in memory" ("when is",
//!    "last time", "my mom", ...). The turn rules tell the model to search on them, and the core adds
//!    a short hint to a chat message that matches one, or names a known person, place or thing.
//! 3. **Memory up front.** For a hinted message the core runs the same search the model would (`prefetch`) and
//!    puts up to five matching entries under the hint, so the model starts out knowing what memory holds and
//!    needs no search step for most questions. Sensitive entries stay vague; outside-trust lines stay wrapped.
//! 4. **One retry.** A hinted question whose hint found nothing, answered without `search_memory`, is asked once
//!    to search and answer again (src/engine.rs). Each hinted turn logs `memory.search_check` for the review pack.

use crate::memory::{self, Entry};
use crate::{App, util};

/// Phrases that mean the answer may be in memory. Matched on word edges, lower case.
pub const CUES: &[&str] = &[
    // when
    "when is", "when's", "when was", "when did", "when do", "when does", "when are", "when will", "what day", "what date",
    "what time", "how long ago", "how long until", "how long since", "how many days",
    // who
    "who is", "who's", "who was", "who did", "who do", "whose",
    // where
    "where is", "where's", "where was", "where did", "where do i", "where does", "where are",
    // what
    "what is my", "what's my", "what was", "what did i", "what did we", "what does", "what do i", "what are my",
    // past
    "last time", "remember", "did i tell you", "i told you", "you said", "we talked",
    // plans
    "am i", "do i have", "is there", "coming up", "this week", "next week", "this weekend", "tomorrow", "tonight",
    "upcoming",
    // likes
    "favorite", "favourite", "likes", "hates", "allergic", "usual", "usually", "normally",
    // count
    "how many", "how often", "how much did",
    // gifts and dates
    "birthday", "anniversary", "gift for", "present for", "what should i get",
    // suggestions depend on likes, diet and allergies
    "suggest", "recommend", "idea for", "ideas for", "what should i", "what can i", "dinner", "lunch", "breakfast", "what to eat", "what to cook",
];

/// Words after "my" that point at a person, pet, place or thing in memory.
const MY: &[&str] = &[
    "mom", "mum", "mother", "dad", "father", "parents", "brother", "sister", "son", "daughter", "kid", "kids", "wife",
    "husband", "partner", "girlfriend", "boyfriend", "friend", "friends", "boss", "coworker", "grandma", "grandpa",
    "aunt", "uncle", "cousin", "dog", "cat", "pet", "car", "house", "home", "work", "job", "school", "doctor",
    "dentist", "gym", "team", "class", "teacher", "birthday", "address", "phone",
];

fn lower(s: &str) -> String {
    s.to_lowercase().replace('\u{2019}', "'")
}

/// `needle` in `hay` on word edges (both lower case).
fn has_words(hay: &str, needle: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let at = from + i;
        let end = at + needle.len();
        if edge(hay[..at].chars().next_back()) && edge(hay[end..].chars().next()) {
            return true;
        }
        from = at + needle.len().max(1);
        while from < hay.len() && !hay.is_char_boundary(from) {
            from += 1;
        }
        if from >= hay.len() {
            break;
        }
    }
    false
}

/// The cue phrases found in a message, at most 3.
pub fn cues_in(text: &str) -> Vec<String> {
    let t = lower(text);
    let mut out: Vec<String> = CUES.iter().filter(|c| has_words(&t, c)).map(|c| c.to_string()).collect();
    out.extend(MY.iter().filter(|w| has_words(&t, &format!("my {w}"))).map(|w| format!("my {w}")));
    // `dedup` only drops neighbours; keep the first of each cue, in order.
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(c.clone()));
    out.truncate(3);
    out
}

/// Names of people, places and things kept in memory (not from outside content), as written.
pub fn known_names(entries: &[Entry]) -> Vec<String> {
    let mut names: Vec<String> = entries
        .iter()
        .filter(|e| e.source_trust != "outside")
        .filter(|e| crate::links::folder_key(&e.topic_path).is_some())
        .map(|e| {
            let t = e.title.trim();
            t.strip_suffix(" profile").or_else(|| t.strip_suffix(" timeline")).unwrap_or(t).trim().to_string()
        })
        .filter(|n| n.chars().count() >= 3)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Known names a message mentions, at most 3.
pub fn names_in(text: &str, names: &[String]) -> Vec<String> {
    let t = lower(text);
    names.iter().filter(|n| has_words(&t, &lower(n))).take(3).cloned().collect()
}

/// A message that tells the assistant to do something ("wake me at 6:30 tomorrow", "add eggs to
/// my list"). These need tools, not memory: no hint, so a small model does not search first.
pub fn is_command(text: &str) -> bool {
    const VERBS: &[&str] = &[
        "wake", "set", "add", "put", "play", "pause", "stop", "skip", "turn", "cancel", "delete", "remove", "move", "change",
        "call", "text", "send", "create", "make", "start", "open", "schedule", "book", "mark", "tick", "check off", "snooze",
        "dismiss", "navigate", "take me", "give me directions", "log", "rename", "clear", "resume", "unpause",
        "remind me to", "remind me in", "remind me at", "remind me on", "remind me when", "remind me every", "remind me tomorrow",
        // Automations: "when I get a WhatsApp from Linda, remind me ..." is a setup, not a question.
        "when i get", "when i leave", "when i arrive", "when i'm at", "when i am at", "whenever", "every time", "each time", "every morning",
        "every day", "every night", "every weekday",
    ];
    let t = lower(text.trim());
    let t = t.trim_start_matches("please ").trim_start_matches("can you ").trim_start_matches("could you ").trim_start_matches("hey ");
    VERBS.iter().any(|v| t.strip_prefix(v).is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_alphanumeric())))
        || is_about_now(t)
}

/// "What time is it?", "what's the date today": the Now line answers these, not memory.
fn is_about_now(t: &str) -> bool {
    const NOW: &[&str] = &["what time is it", "what's the time", "whats the time", "what day is it", "what day is today", "what's the date", "whats the date", "what is the date", "what is today's date", "what's today's date", "what is the time",
        // Where the user is now comes from the phone (location plugin), not from memory.
        "where am i", "where am i at", "where am i right now", "what's my location", "whats my location", "what is my location"];
    let t = t.trim().trim_end_matches(['?', '.', '!']).trim();
    NOW.iter().any(|n| t == *n || t.strip_prefix(n).is_some_and(|r| matches!(r.trim(), "" | "now" | "today" | "right now")))
}

/// The hint for a chat message, or None when it does not look like a memory question.
pub fn hint_for(text: &str, names: &[String]) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || is_command(text) {
        return None;
    }
    let found = names_in(text, names);
    let cues = cues_in(text);
    if found.is_empty() && cues.is_empty() {
        return None;
    }
    let mut why = Vec::new();
    if !found.is_empty() {
        why.push(format!("memory has {}", found.join(", ")));
    }
    if !cues.is_empty() {
        why.push(format!("it asks \"{}\"", cues.join("\", \"")));
    }
    let about = if found.is_empty() { "" } else { " For a person, place or thing named here, `about` gives everything about it in one call." };
    Some(format!(
        "[core] Memory check: {}. Call search_memory before you answer (up to 3 queries in one call, e.g. the name and the thing asked).{about} \
         Then review what you found: newer facts win, a `done` date is past, `outside` facts are what a source said, \
         and a newer fact that says moved, now or changed replaces the older one (do not ask which is right). If nothing is found, say so and ask; never guess.",
        why.join("; ")
    ))
}

/// A message that asks something (a `?`, or it starts with a question word). Only these get the
/// one retry: "remember my dog is Biscuit" is a hint for context, not a question to search for.
pub fn is_question(text: &str) -> bool {
    const STARTS: &[&str] = &[
        "when", "who", "whose", "where", "what", "what's", "whats", "which", "how", "do", "does", "did", "is", "are", "am",
        "was", "were", "have", "has", "can", "could", "will", "should", "tell me", "remind me what", "any",
    ];
    let t = lower(text.trim());
    t.contains('?') || STARTS.iter().any(|s| t.strip_prefix(s).is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '\'')))
}

/// The hint for the latest chat message, using what memory holds now.
pub fn hint(app: &App, text: &str) -> Option<String> {
    hint_for(text, &known_names(&memory::known_name_entries(&app.db)))
}

/// Most entries the core hands the model with the first step.
pub const PREFETCH_MAX: usize = 5;

/// Memory that matches a hinted chat message, found by the core before the model starts, so the model knows what
/// memory holds without spending a step (and seconds) on a search. Up to `PREFETCH_MAX` entries, as one block that
/// rides after the user's message: plain labels and the summary (sensitive entries stay vague, as in search results).
/// Only what the user or the assistant said: outside-trust entries are left for `search_memory`, whose result marks
/// the turn as holding outside content (so the gate asks first), which a block that is never stored could not do.
/// Returns the block and how many entries it holds.
pub fn prefetch(app: &App, text: &str) -> Option<(String, usize)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let names = names_in(text, &known_names(&memory::known_name_entries(&app.db)));
    let mut queries: Vec<String> = names.into_iter().take(2).collect();
    queries.push(text.chars().take(200).collect());
    let q = crate::memory_query::from_args(&serde_json::json!({ "queries": queries, "limit": PREFETCH_MAX }), &app.cfg.timezone).ok()?;
    let page = crate::memory_query::run(app, &q);
    // Only entries that share a real word with the message (or one of its names): a search on a whole sentence also
    // finds entries that only share "my" or "the", and those would be noise in every prompt.
    let words = content_words(text);
    let found_names: Vec<String> = names_in(text, &known_names(&memory::known_name_entries(&app.db))).iter().map(|n| lower(n)).collect();
    let relevant = |e: &Entry| {
        let hay = lower(&format!("{} {} {} {}", e.title, e.summary, e.people.join(" "), e.topic_path));
        found_names.iter().any(|n| has_words(&hay, n)) || words.iter().any(|w| has_words(&hay, w))
    };
    let hits: Vec<&Entry> = page.items.iter().filter(|e| e.status != "outdated" && e.source_trust != "outside" && relevant(e)).take(PREFETCH_MAX).collect();
    if hits.is_empty() {
        return None;
    }
    let line = |e: &Entry| -> String {
        let l = crate::memory_query::label(e);
        let summary: String = l["summary"].as_str().unwrap_or("").chars().take(300).collect();
        format!("- {} \"{}\" ({}; said by {}; {}; updated {}): {}", l["id"].as_str().unwrap_or(""), e.title, e.topic_path, l["said_by"].as_str().unwrap_or(""), l["sure"].as_str().unwrap_or(""), l["updated"].as_str().unwrap_or(""), summary)
    };
    let mut block = String::from("[core] Memory that may help, found by the core for this message (newer facts win; `load` an id for the whole entry):\n");
    for e in &hits {
        block.push_str(&util::clean_line(&line(e), 120));
        block.push('\n');
    }
    Some((block, hits.len()))
}

/// The words of a message worth matching on: four letters or more, not a common word.
fn content_words(text: &str) -> Vec<String> {
    const COMMON: &[&str] = &["what", "when", "where", "which", "whose", "does", "have", "with", "that", "this", "there", "their", "they",
        "from", "your", "about", "would", "could", "should", "will", "please", "tell", "give", "many", "much", "some", "then", "than",
        "them", "these", "those", "into", "onto", "just", "like", "also", "need", "want", "know", "first", "last", "next", "every",
        "thing", "things", "make", "find", "show", "today", "tomorrow", "week", "answer", "saved", "notes", "note", "remember"];
    let mut out: Vec<String> = Vec::new();
    for w in lower(text).split(|c: char| !c.is_alphanumeric()) {
        let w = w.trim_end_matches("'s");
        if w.chars().count() >= 4 && !COMMON.contains(&w) && !out.iter().any(|o| o == w) {
            out.push(w.to_string());
        }
    }
    out
}

/// The hint once the core has searched for the model (`prefetch` found something): answer from it when it covers the
/// question, search only for more. The review rules stay.
pub fn hint_with_memory(hint: &str, found: &str) -> String {
    let why = hint.strip_prefix("[core] Memory check: ").and_then(|h| h.split(". Call search_memory").next()).unwrap_or("this message may be about memory");
    format!(
        "[core] Memory check: {why}. The core already searched memory for this message; what it found is below. Answer from it when it covers the question. \
         Call search_memory or about only to look for more (other words, another person) or when nothing below fits; never say you do not know without one search. \
         Review it: newer facts win, a `done` date is past, `outside` facts are what a source said, and a newer fact that says moved, now or changed replaces the older one.\n{found}"
    )
}

const WEEKDAYS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Day number -> `2026-11-20`.
pub fn iso_day(day: i64) -> String {
    let (y, m, d, _) = crate::tz::civil(day * 86_400);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Day number -> `Fri 2026-11-20`.
pub fn day_label(day: i64) -> String {
    let w = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][(day + 4).rem_euclid(7) as usize];
    format!("{w} {}", iso_day(day))
}

/// The days a search is about, from words like "today", "tomorrow", "Tuesday", "this week",
/// "next week" or a date `2026-12-01`, as `(first, last)` day numbers. None when it names no day.
pub fn days_in(text: &str, today: i64) -> Option<(i64, i64)> {
    let t = lower(text);
    if has_words(&t, "next week") {
        return Some((today + 1, today + 14));
    }
    if has_words(&t, "this week") || has_words(&t, "coming up") || has_words(&t, "upcoming") || has_words(&t, "soon") {
        return Some((today, today + 7));
    }
    if has_words(&t, "this weekend") || has_words(&t, "weekend") {
        let to_sat = (6 - (today + 4).rem_euclid(7)).rem_euclid(7);
        return Some((today + to_sat, today + to_sat + 1));
    }
    if has_words(&t, "tomorrow") {
        return Some((today + 1, today + 1));
    }
    if has_words(&t, "today") || has_words(&t, "tonight") {
        return Some((today, today));
    }
    for (i, w) in WEEKDAYS.iter().enumerate() {
        if has_words(&t, w) {
            let ahead = (i as i64 - (today + 4).rem_euclid(7)).rem_euclid(7);
            return Some((today + ahead, today + ahead));
        }
    }
    t.split(|c: char| !(c.is_ascii_digit() || c == '-')).find_map(crate::remember::day_of).map(|d| (d, d))
}

/// The next day number of a birthday written as "December 12", "Dec 12", "12 December",
/// "2001-12-12" or "12-12", from `today` on.
pub fn next_birthday(text: &str, today: i64) -> Option<i64> {
    let t = lower(text);
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| !w.is_empty()).collect();
    let month_of = |w: &str| MONTHS.iter().position(|m| w.starts_with(m)).map(|i| i as u32 + 1);
    let mut md: Option<(u32, u32)> = None;
    for (i, w) in words.iter().enumerate() {
        if let Some(m) = month_of(w) {
            let num = |s: &&str| s.trim_end_matches(|c: char| c.is_alphabetic()).parse::<u32>().ok().filter(|d| (1..=31).contains(d));
            md = words.get(i + 1).and_then(num).or_else(|| i.checked_sub(1).and_then(|j| words.get(j)).and_then(num)).map(|d| (m, d));
            if md.is_some() {
                break;
            }
        }
        let parts: Vec<u32> = w.split('-').filter_map(|p| p.parse().ok()).collect();
        if parts.len() == 3 && w.len() == 10 {
            md = Some((parts[1], parts[2]));
            break;
        }
        if parts.len() == 2 && (1..=12).contains(&parts[0]) && (1..=31).contains(&parts[1]) {
            md = Some((parts[0], parts[1]));
            break;
        }
    }
    let (m, d) = md?;
    let (y, ..) = crate::tz::civil(today * 86_400);
    [y, y + 1].iter().filter_map(|y| crate::remember::day_of(&format!("{y:04}-{m:02}-{d:02}"))).find(|day| *day >= today)
}

/// Dated lines still to come (`(Fri 2026-11-20, upcoming)` or `today`), and birthdays in the next
/// 30 days, soonest first, at most `n`.
pub fn upcoming_lines(entries: &[Entry], today: i64, n: usize) -> Vec<String> {
    let mut found: Vec<(String, String)> = Vec::new();
    for e in entries.iter().filter(|e| e.source_trust == "user" && e.status == "current" && !e.sensitive()) {
        let Some(who) = e.title.trim().strip_suffix(" profile") else { continue };
        if let Some(b) = e.detail.lines().find_map(|l| l.trim().strip_prefix("Birthday:"))
            && let Some(day) = next_birthday(b, today).filter(|d| *d - today <= 30)
        {
            let when = match day - today { 0 => "today".to_string(), 1 => "tomorrow".to_string(), n => format!("in {n} days") };
            found.push((iso_day(day), format!("{who}: birthday ({}, {when})", day_label(day))));
        }
    }
    for e in entries.iter().filter(|e| e.source_trust == "user" && e.status == "current" && !e.sensitive()) {
        let who = e.title.trim().strip_suffix(" timeline").or_else(|| e.title.trim().strip_suffix(" profile")).unwrap_or(e.title.trim());
        for line in e.detail.lines() {
            let l = line.trim().trim_start_matches(['-', '*', ' ']);
            if !(l.contains(", upcoming)") || l.contains(", today)")) {
                continue;
            }
            // The date inside "(Fri 2026-11-20, ...)" sorts the lines.
            let date = l.find('(').and_then(|i| l[i + 1..].split([' ', ',']).nth(1)).unwrap_or("9999").to_string();
            let text: String = l.chars().take(140).collect();
            found.push((date, format!("{who}: {text}")));
        }
    }
    found.sort();
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().take(n).map(|(_, l)| l).collect()
}

/// Calendar events a memory search should also show: events on the days the queries name
/// ("Tuesday", "tomorrow", "this week"), and events in the next 60 days whose title, place or
/// notes hold a query word. At most 8, soonest first. Titles may come from mail: callers wrap them.
pub fn calendar_hits(app: &App, queries: &[String]) -> Vec<serde_json::Value> {
    const SKIP: &[&str] = &["what", "when", "where", "have", "plans", "anything", "there", "about", "with", "this", "that", "week", "next", "today", "tomorrow", "tonight", "birthday", "appointment"];
    let today = crate::remember::today(app);
    let mut out: Vec<serde_json::Value> = Vec::new();
    let mut add = |v: serde_json::Value| {
        for e in v["events"].as_array().cloned().unwrap_or_default() {
            if !out.iter().any(|o| o["id"] == e["id"] && o["start"] == e["start"]) {
                out.push(e);
            }
        }
    };
    for q in queries {
        if let Some((a, b)) = days_in(q, today) {
            if let Ok(v) = crate::calendar::list(app, Some(&iso_day(a)), Some(&iso_day(b)), None) {
                add(v);
            }
        }
        for w in lower(q).split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 4 && !SKIP.contains(w) && !WEEKDAYS.contains(w)) {
            if let Ok(v) = crate::calendar::list(app, Some(&iso_day(today)), Some(&iso_day(today + 60)), Some(w)) {
                add(v);
            }
        }
    }
    out.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str()));
    out.truncate(8);
    out.into_iter().map(|e| serde_json::json!({ "title": e["title"], "when": e["when"], "day": e["day"], "start": e["start"], "end": e["end"], "location": e["location"], "all_day": e["all_day"] })).collect()
}

/// Reminders, alarms and tasks whose words match the queries ("swim practice" finds the Tuesday
/// reminder for it). At most 6. Job text may come from outside content: callers wrap it.
pub fn job_hits(app: &App, queries: &[String]) -> Vec<serde_json::Value> {
    const SKIP: &[&str] = &["what", "when", "where", "have", "remind", "reminder", "reminders", "alarm", "alarms", "about", "with", "this", "that", "time", "does", "practice"];
    let words: Vec<String> = queries.iter().flat_map(|q| lower(q).split(|c: char| !c.is_alphanumeric()).map(String::from).collect::<Vec<_>>())
        .filter(|w| w.chars().count() >= 4 && !SKIP.contains(&w.as_str())).collect();
    if words.is_empty() {
        return Vec::new();
    }
    crate::scheduler::list_jobs(app, false).into_iter()
        .filter(|j| j["name"] != "Mind")
        .filter(|j| { let t = lower(&format!("{} {}", j["text"].as_str().unwrap_or(""), j["name"].as_str().unwrap_or(""))); words.iter().any(|w| has_words(&t, w)) })
        .take(6)
        .map(|j| serde_json::json!({ "kind": j["kind"], "what": j["name"].as_str().filter(|n| !n.is_empty()).or(j["text"].as_str()), "when": j["when_text"] }))
        .collect()
}

/// The base memory put in every prompt: the short profile and the next 3 dates.
pub fn base_memory(app: &App) -> String {
    let core = memory::read_core(&app.db);
    let core: Vec<&str> = core.lines().filter(|l| !l.trim().is_empty()).take(14).collect();
    let up = upcoming_lines(&memory::dated_entries(&app.db), crate::remember::today(app), 3);
    let mut s = String::new();
    if core.is_empty() {
        s.push_str("(none yet)\n");
    } else {
        s.push_str(&core.join("\n"));
        s.push('\n');
    }
    // Things the user said that dreaming has not sorted yet ("I'm vegetarian" an hour ago): without
    // them a small model answered as if it had never been told.
    let fresh: Vec<String> = memory::pending_notes(&app.db, 50).into_iter()
        .filter(|n| n.trust == "user")
        // Health and private notes stay out of every prompt, like sensitive entries stay out of core.
        .filter(|n| !n.topic.as_deref().unwrap_or("").to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "health" | "private" | "sensitive" | "medical")))
        .filter(|n| { let t = n.text.to_lowercase(); !["medication", "diagnos", "therapy", "therapist", "prescri", "password", "bank", "salary", "debt"].iter().any(|w| t.contains(w)) })
        .map(|n| crate::util::clean_line(&n.text, 25))
        .filter(|t| !t.is_empty() && !crate::scheduler::needs_work(t) && !t.to_lowercase().contains("remind"))
        .take(8).collect();
    if !fresh.is_empty() {
        s.push_str("\nTold recently (not sorted yet):\n");
        for t in fresh {
            s.push_str(&format!("- {t}\n"));
        }
    }
    if !up.is_empty() {
        s.push_str("\nComing up:\n");
        for l in up {
            s.push_str(&format!("- {l}\n"));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, topic: &str, trust: &str, detail: &str) -> Entry {
        Entry { title: title.into(), topic_path: topic.into(), source_trust: trust.into(), status: "current".into(), detail: detail.into(), ..Default::default() }
    }

    #[test]
    fn cues_match_on_word_edges() {
        assert_eq!(cues_in("When is Mia's party?"), vec!["when is"]);
        assert!(cues_in("what's my dentist's name").contains(&"what's my".to_string()));
        assert!(cues_in("call my mom").contains(&"my mom".to_string()));
        assert!(cues_in("Turn the lights on").is_empty());
        // "again" inside "against" is not a cue.
        assert!(cues_in("vote against it").is_empty());
        assert!(cues_in("When’s the game").contains(&"when's".to_string()));
    }

    #[test]
    fn weak_words_are_not_cues_and_repeats_are_dropped() {
        assert!(cues_in("Try that again before lunch is over").iter().all(|c| c != "again" && c != "before"));
        assert!(cues_in("I always plan").is_empty());
        let c = cues_in("when is it, when is it, what day, my mom, my dad, my dog");
        assert_eq!(c.len(), 3);
        assert_eq!(c.iter().filter(|x| *x == "when is").count(), 1);
    }

    #[test]
    fn names_come_from_people_places_things_only() {
        let es = vec![
            entry("Mia profile", "People/mia", "user", ""),
            entry("Mia timeline", "People/mia", "user", ""),
            entry("Gold's Gym profile", "Places/golds-gym", "user", ""),
            entry("Spam person", "People/spam", "outside", ""),
            entry("Some note", "Other/x", "user", ""),
        ];
        let names = known_names(&es);
        assert_eq!(names, vec!["Gold's Gym".to_string(), "Mia".to_string()]);
        assert_eq!(names_in("is mia coming", &names), vec!["Mia"]);
        assert!(names_in("Miami trip", &names).is_empty());
    }

    #[test]
    fn hint_names_what_matched_and_carries_no_memory() {
        let names = vec!["Mia".to_string()];
        let h = hint_for("when is Mia's birthday", &names).unwrap();
        assert!(h.contains("memory has Mia"));
        assert!(h.contains("search_memory"));
        assert!(hint_for("play some jazz", &names).is_none());
        assert!(hint_for("   ", &names).is_none());
    }

    #[test]
    fn days_and_birthdays_are_worked_out() {
        let fri = crate::remember::day_of("2026-11-27").unwrap(); // a Friday
        assert_eq!(days_in("anything on Tuesday?", fri).map(|d| iso_day(d.0)), Some("2026-12-01".into()));
        assert_eq!(days_in("tomorrow", fri).map(|d| iso_day(d.0)), Some("2026-11-28".into()));
        assert_eq!(days_in("on friday", fri), Some((fri, fri)));
        assert_eq!(days_in("2026-12-24 plans", fri).map(|d| iso_day(d.0)), Some("2026-12-24".into()));
        assert!(days_in("Mia", fri).is_none());
        assert_eq!(next_birthday("December 12", fri).map(iso_day), Some("2026-12-12".into()));
        assert_eq!(next_birthday("12 Dec", fri).map(iso_day), Some("2026-12-12".into()));
        assert_eq!(next_birthday("March 14", fri).map(iso_day), Some("2027-03-14".into()));
        assert_eq!(next_birthday("1996-11-27", fri).map(iso_day), Some("2026-11-27".into()));
        assert!(next_birthday("soon", fri).is_none());
        let es = vec![entry("Mia profile", "People/mia", "user", "Relation: sister\nBirthday: December 12")];
        assert_eq!(upcoming_lines(&es, fri, 3), vec!["Mia: birthday (Sat 2026-12-12, in 15 days)".to_string()]);
    }

    #[test]
    fn questions_are_told_apart_from_statements() {
        assert!(is_question("when is Mia's birthday"));
        assert!(is_question("Mia's birthday?"));
        assert!(is_question("Do I have plans tomorrow"));
        assert!(!is_question("remember my dog is Biscuit"));
        assert!(!is_question("Dover is nice")); // "do" only as a whole word
    }

    #[test]
    fn commands_get_no_memory_hint() {
        let names = vec!["Mia".to_string()];
        assert!(is_command("wake me up at 6:30 tomorrow"));
        assert!(is_command("Please add eggs to my list"));
        assert!(is_command("remind me in 1 minute to feed Biscuit"));
        assert!(!is_command("remind me what Mia likes"));
        assert!(is_command("when I get a WhatsApp from Linda, remind me to call her back"));
        assert!(!is_command("when is Linda's birthday?"));
        assert!(!is_command("settle this: when is Mia's birthday")); // "set" only as a whole word
        assert!(hint_for("wake me up at 6:30 tomorrow", &names).is_none());
        assert!(hint_for("when is Mia's party tomorrow?", &names).is_some());
        assert!(hint_for("What time is it?", &names).is_none());
        assert!(hint_for("what's the date today", &names).is_none());
        assert!(hint_for("Where am I right now?", &names).is_none());
        assert!(hint_for("where did I park", &names).is_some());
        assert!(hint_for("what time is my dentist on Tuesday?", &names).is_some());
    }

    #[test]
    fn upcoming_is_soonest_first_and_user_only() {
        let es = vec![
            entry("Mia timeline", "People/mia", "user", "- Party (Sat 2026-12-05, upcoming)\n- Lunch (Mon 2026-11-02, done)"),
            entry("Kim timeline", "People/kim", "user", "- Dentist (Tue 2026-12-01, upcoming)"),
            entry("Ad", "Other/ad", "outside", "- Sale (Wed 2026-11-30, upcoming)"),
        ];
        let today = crate::remember::day_of("2026-11-27").unwrap();
        let up = upcoming_lines(&es, today, 3);
        assert_eq!(up.len(), 2);
        assert!(up[0].starts_with("Kim: Dentist"));
        assert!(up[1].starts_with("Mia: Party"));
    }
}
