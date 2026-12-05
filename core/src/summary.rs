//! Automatic English commit message: `Intertext: update intro, outro; add 2 choices; new character Tamsin`.

use crate::project::{display_name, node_id, nodes, str_field};
use serde_json::Value as Json;
use std::collections::HashMap;

fn list(names: &[String]) -> String {
    const MAX: usize = 4;
    if names.len() <= MAX {
        names.join(", ")
    } else {
        format!("{} +{} more", names[..MAX].join(", "), names.len() - MAX)
    }
}

fn count_choices(n: &Json) -> usize {
    n.get("choices").and_then(|c| c.as_array()).map(Vec::len).unwrap_or(0)
}

fn count_lines(n: &Json) -> usize {
    n.get("lines").and_then(|c| c.as_array()).map(Vec::len).unwrap_or(0)
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// `old` is the project as last saved (or `Json::Null` for the first save).
pub fn commit_message(old: &Json, new: &Json) -> String {
    if old.is_null() || old.get("nodes").is_none() {
        let n = nodes(new).len();
        let c = new.get("characters").and_then(|c| c.as_array()).map(Vec::len).unwrap_or(0);
        return format!("Intertext: initial export ({}, {})", plural(n, "node"), plural(c, "character"));
    }
    let old_nodes: HashMap<&str, &Json> = nodes(old).iter().map(|n| (node_id(n), n)).collect();
    let new_nodes: HashMap<&str, &Json> = nodes(new).iter().map(|n| (node_id(n), n)).collect();

    let mut added = vec![];
    let mut changed = vec![];
    let mut removed = vec![];
    let (mut choices_added, mut choices_removed, mut lines_added) = (0usize, 0usize, 0usize);

    for n in nodes(new) {
        match old_nodes.get(node_id(n)) {
            None => {
                added.push(display_name(n));
                choices_added += count_choices(n);
                lines_added += count_lines(n);
            }
            Some(o) if *o != n => {
                changed.push(display_name(n));
                let (a, b) = (count_choices(o), count_choices(n));
                if b > a { choices_added += b - a } else { choices_removed += a - b }
                let (a, b) = (count_lines(o), count_lines(n));
                if b > a {
                    lines_added += b - a;
                }
            }
            _ => {}
        }
    }
    for n in nodes(old) {
        if !new_nodes.contains_key(node_id(n)) {
            removed.push(display_name(n));
        }
    }

    let chars = |p: &Json| -> HashMap<String, String> {
        p.get("characters")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .filter_map(|c| Some((str_field(c, "id")?.to_string(), str_field(c, "displayName").unwrap_or_default().to_string())))
            .collect()
    };
    let (oc, nc) = (chars(old), chars(new));
    let mut new_chars: Vec<String> = nc.iter().filter(|(id, _)| !oc.contains_key(*id)).map(|(_, n)| n.clone()).collect();
    new_chars.sort();

    let decl_changed = old.get("variables") != new.get("variables") || old.get("lists") != new.get("lists");

    let mut parts = vec![];
    if !added.is_empty() {
        parts.push(format!("add {}", list(&added)));
    }
    if !changed.is_empty() {
        parts.push(format!("update {}", list(&changed)));
    }
    if !removed.is_empty() {
        parts.push(format!("remove {}", list(&removed)));
    }
    if choices_added > 0 {
        parts.push(format!("add {}", plural(choices_added, "choice")));
    }
    if choices_removed > 0 {
        parts.push(format!("remove {}", plural(choices_removed, "choice")));
    }
    if lines_added > 0 && added.is_empty() {
        parts.push(format!("add {}", plural(lines_added, "line")));
    }
    if new_chars.len() > 2 {
        parts.push(format!("add {} characters", new_chars.len()));
    } else {
        for c in &new_chars {
            parts.push(format!("new character {c}"));
        }
    }
    if decl_changed {
        parts.push("update variables".into());
    }
    if parts.is_empty() {
        parts.push("update dialogue".into());
    }
    format!("Intertext: {}", parts.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn message() {
        let old = json!({ "nodes": [ { "id": "a", "title": "intro", "choices": [] }, { "id": "b", "title": "outro" } ], "characters": [] });
        let new = json!({ "nodes": [
            { "id": "a", "title": "intro", "choices": [ {"id":"c1"}, {"id":"c2"} ] },
            { "id": "b", "title": "outro", "lines": [ {} ] } ],
            "characters": [ { "id": "tamsin", "displayName": "Tamsin" } ] });
        assert_eq!(commit_message(&old, &new), "Intertext: update intro, outro; add 2 choices; add 1 line; new character Tamsin");
        assert_eq!(commit_message(&Json::Null, &new), "Intertext: initial export (2 nodes, 1 character)");
    }
}
