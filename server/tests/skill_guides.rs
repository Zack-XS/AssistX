//! Guides for email, calendar, lists and home-assistant: every tool a guide names exists,
//! risky tools keep their approval, and the small-model sections are present.

use std::path::PathBuf;

fn plugin(id: &str) -> (Vec<(String, serde_yaml::Value)>, String) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins").join(id);
    let y: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(dir.join("plugin.yaml")).unwrap()).unwrap();
    let tools = y["tools"].as_sequence().unwrap().iter().map(|t| (t["name"].as_str().unwrap().to_string(), t.clone())).collect();
    (tools, std::fs::read_to_string(dir.join("guide.md")).unwrap())
}

/// Names written as `name {..}` or `name` `{..}` in the guide's table rows.
fn called(guide: &str) -> Vec<String> {
    let mut out = vec![];
    for line in guide.lines().filter(|l| l.starts_with('|')) {
        let parts: Vec<&str> = line.split('`').skip(1).step_by(2).collect();
        for (i, part) in parts.iter().enumerate() {
            let w = part.split_whitespace().next().unwrap_or("");
            let word = !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            let next_args = parts.get(i + 1).is_some_and(|n| n.starts_with('{'));
            if word && (part.contains('{') || (*part == w && next_args)) {
                out.push(w.to_string());
            }
        }
    }
    out
}

#[test]
fn every_tool_a_guide_table_calls_exists() {
    for id in ["email", "calendar", "lists", "home-assistant"] {
        let (tools, guide) = plugin(id);
        let calls = called(&guide);
        assert!(calls.len() >= 5, "{id}: guide tables name too few tools");
        for c in calls {
            assert!(tools.iter().any(|(n, _)| *n == c), "{id}: guide calls unknown tool {c}");
        }
    }
}

#[test]
fn risky_tools_keep_their_approval() {
    let ask = |id: &str, name: &str| {
        let (tools, _) = plugin(id);
        let t = &tools.iter().find(|(n, _)| n == name).unwrap().1;
        t["autonomy"].as_str() == Some("ask")
    };
    assert!(ask("email", "send") && ask("email", "delete_draft"));
    assert!(ask("calendar", "delete_event") && ask("calendar", "cancel_event"));
    assert!(ask("lists", "delete_list"));
    assert!(ask("home-assistant", "control") && ask("home-assistant", "call"));
    let (tools, _) = plugin("home-assistant");
    assert_eq!(tools.iter().find(|(n, _)| n == "status").unwrap().1["tags"][0].as_str(), Some("reads"));
}

#[test]
fn guides_have_the_small_model_sections() {
    let need = [
        ("email", ["## Pick the right tool", "## Flows", "## Errors -> what to do"]),
        ("home-assistant", ["## user says -> you call", "## Questions first, then actions", "## Errors -> what to do"]),
        ("calendar", ["## Pick the right tool (start here)", "Several events in one message", "If the RESULT says"]),
        ("lists", ["## Pick the right tool", "Several things in one message", "If the RESULT says"]),
    ];
    for (id, parts) in need {
        let (_, guide) = plugin(id);
        for p in parts {
            assert!(guide.contains(p), "{id}: guide lacks {p:?}");
        }
    }
    // pick-the-right-tool comes before the detailed tool list
    let (_, g) = plugin("email");
    assert!(g.find("## Pick the right tool").unwrap() < g.find("## Tools").unwrap());
    // status-before-control rule for locks and doors
    let (_, ha) = plugin("home-assistant");
    assert!(ha.contains("`status` first"));
}
