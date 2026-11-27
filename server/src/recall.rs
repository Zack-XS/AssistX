//! Searching memory more often, without putting all of memory in the prompt.
//!
//! 1. **Basic facts.** A small base memory is in every prompt: the short profile (`core`, built by
//!    dreaming from current, user-said, non-sensitive facts) and the next few upcoming dates.
//! 2. **Search rule.** `CUES` is the one list of phrases that mean "this may be in memory" ("when is",
//!    "last time", "my mom", ...). The turn rules tell the model to search on them, and the core adds
//!    a short hint to a chat message that matches one, or names a known person, place or thing. The
//!    hint names what matched; it never carries memory text.
//! 3. **One retry.** A hinted turn that answers without `search_memory` is asked once to search and
//!    answer again (src/engine.rs). Each hinted turn logs `memory.search_check` for the review pack.

use crate::App;
use crate::memory::{self, Entry};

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
    "last time", "remember", "did i tell you", "i told you", "you said", "we talked", "again", "before",
    // plans
    "am i", "do i have", "is there", "coming up", "this week", "next week", "this weekend", "tomorrow", "tonight",
    "upcoming", "plans",
    // likes
    "favorite", "favourite", "likes", "like to", "hates", "allergic", "usual", "usually", "normally", "always",
    // count
    "how many", "how often", "how much did",
    // gifts and dates
    "birthday", "anniversary", "gift for", "present for", "what should i get",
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
    out.dedup();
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

/// The hint for a chat message, or None when it does not look like a memory question.
pub fn hint_for(text: &str, names: &[String]) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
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
    Some(format!(
        "[core] Memory check: {}. Call search_memory before you answer (up to 3 queries in one call, e.g. the name and the thing asked). \
         Then review what you found: newer facts win, a `done` date is past, `outside` facts are what a source said, \
         and if two facts disagree say both. If nothing is found, say so and ask; never guess.",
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
    hint_for(text, &known_names(&memory::all_current(&app.db)))
}

/// Dated lines still to come (`(Fri 2026-11-20, upcoming)` or `today`), soonest first, at most `n`.
pub fn upcoming_lines(entries: &[Entry], n: usize) -> Vec<String> {
    let mut found: Vec<(String, String)> = Vec::new();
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

/// The base memory put in every prompt: the short profile and the next 3 dates.
pub fn base_memory(app: &App) -> String {
    let core = memory::read_core(&app.db);
    let core: Vec<&str> = core.lines().filter(|l| !l.trim().is_empty()).take(14).collect();
    let up = upcoming_lines(&memory::all_current(&app.db), 3);
    let mut s = String::new();
    if core.is_empty() {
        s.push_str("(none yet)\n");
    } else {
        s.push_str(&core.join("\n"));
        s.push('\n');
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
    fn questions_are_told_apart_from_statements() {
        assert!(is_question("when is Mia's birthday"));
        assert!(is_question("Mia's birthday?"));
        assert!(is_question("Do I have plans tomorrow"));
        assert!(!is_question("remember my dog is Biscuit"));
        assert!(!is_question("Dover is nice")); // "do" only as a whole word
    }

    #[test]
    fn upcoming_is_soonest_first_and_user_only() {
        let es = vec![
            entry("Mia timeline", "People/mia", "user", "- Party (Sat 2026-12-05, upcoming)\n- Lunch (Mon 2026-11-02, done)"),
            entry("Kim timeline", "People/kim", "user", "- Dentist (Tue 2026-12-01, upcoming)"),
            entry("Ad", "Other/ad", "outside", "- Sale (Wed 2026-11-30, upcoming)"),
        ];
        let up = upcoming_lines(&es, 3);
        assert_eq!(up.len(), 2);
        assert!(up[0].starts_with("Kim: Dentist"));
        assert!(up[1].starts_with("Mia: Party"));
    }
}
