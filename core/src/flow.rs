//! Where the story can go from a node, read from the editor project without running it. The window
//! uses this to hide controls that could never do anything.

use crate::project::{edges_of, node_id, node_type, nodes, str_field, EdgeKind};
use serde_json::Value as Json;
use std::collections::{HashMap, HashSet};

fn list<'a>(n: &'a Json, key: &str) -> &'a [Json] {
    n.get(key).and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or(&[])
}

struct Story<'a> {
    by_id: HashMap<&'a str, &'a Json>,
}

impl<'a> Story<'a> {
    /// Where a line still held by glue can travel once block `n` has played its lines. Shown choices
    /// and the end of the dialogue send the held line out as it is, so they lead nowhere here.
    /// A menu counts as showing its choices: its fallback is the safety net for when they have all
    /// gone, not somewhere a sentence continues. Only a block of nothing but fallbacks is passed through.
    fn after_block(&self, n: &'a Json) -> Vec<&'a str> {
        let includes = list(n, "includes");
        if list(n, "choices").is_empty() && includes.is_empty() {
            return str_field(n, "next").into_iter().collect();
        }
        let mut choices: Vec<&Json> = list(n, "choices").iter().collect();
        for inc in includes.iter().filter_map(Json::as_str) {
            if let Some(b) = self.by_id.get(inc) {
                choices.extend(list(b, "choices"));
            }
        }
        let flag = |c: &Json, key: &str| c.get(key).and_then(Json::as_bool).unwrap_or(false);
        if choices.iter().any(|c| !flag(c, "fallback")) {
            return vec![];
        }
        choices
            .iter()
            .filter_map(|c| match str_field(c, "to") {
                Some("@back") => Some(node_id(n)),
                to => to,
            })
            .collect()
    }

    /// Walks on from `start` with a held line: (can it meet another line, can it reach a Return).
    fn walk(&self, start: Vec<&'a str>, calling: &mut HashSet<&'a str>) -> (bool, bool) {
        let mut queue = start;
        let mut seen = HashSet::new();
        let mut returns = false;
        while let Some(id) = queue.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(&n) = self.by_id.get(id) else { continue };
            match node_type(n) {
                "block" if !list(n, "lines").is_empty() => return (true, returns),
                "block" => queue.extend(self.after_block(n)),
                "set" | "condition" | "switch" | "random" => queue.extend(self.targets(n, &["next", "else", "default"], &["branches", "cases"])),
                "event" if list(n, "commands").is_empty() => queue.extend(str_field(n, "next")),
                "call" => {
                    let Some(target) = str_field(n, "target") else { continue };
                    if calling.insert(target) {
                        let (line, back) = self.walk(vec![target], calling);
                        calling.remove(target);
                        if line {
                            return (true, returns);
                        }
                        if back {
                            queue.extend(str_field(n, "next"));
                        }
                    }
                }
                "return" => returns = true,
                // The target is only known while playing.
                "jumpVar" => return (true, returns),
                _ => {}
            }
        }
        (false, returns)
    }

    /// The nodes named by `fields` of `n` and by `to` in the entries of `arrays`.
    fn targets(&self, n: &'a Json, fields: &[&str], arrays: &[&str]) -> Vec<&'a str> {
        let mut out: Vec<&str> = fields.iter().filter_map(|k| str_field(n, k)).collect();
        for key in arrays {
            out.extend(list(n, key).iter().filter_map(|x| str_field(x, "to")));
        }
        out
    }

    /// Whether the flow that starts at `from` can get to node `to`.
    fn reaches(&self, from: &str, to: &str) -> bool {
        let mut queue = vec![from.to_string()];
        let mut seen = HashSet::new();
        while let Some(id) = queue.pop() {
            if id == to {
                return true;
            }
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(n) = self.by_id.get(id.as_str()) {
                queue.extend(edges_of(n).into_iter().filter(|e| e.kind != EdgeKind::Include).map(|e| e.to));
            }
        }
        false
    }
}

/// Whether "join with next" on the **last** line of block `block` can ever do anything: some way on
/// from the block plays another line before the held one has to be shown (choices, a game event,
/// a wait or the end). Lines above the last one always have a next line.
pub fn joins_onward(project: &Json, block: &str) -> bool {
    let story = Story { by_id: nodes(project).iter().map(|n| (node_id(n), n)).collect() };
    let Some(&n) = story.by_id.get(block).filter(|n| node_type(n) == "block") else { return false };
    let (line, returns) = story.walk(story.after_block(n), &mut HashSet::new());
    if line || !returns {
        return line;
    }
    // A Return goes on after whichever Call & return node led here.
    let mut inside = vec![node_id(n)];
    let mut seen = HashSet::new();
    while let Some(here) = inside.pop() {
        if !seen.insert(here) {
            continue;
        }
        for call in nodes(project).iter().filter(|c| node_type(c) == "call") {
            if !str_field(call, "target").is_some_and(|t| story.reaches(t, here)) {
                continue;
            }
            let (line, returns) = story.walk(str_field(call, "next").into_iter().collect(), &mut HashSet::new());
            if line {
                return true;
            }
            if returns {
                inside.push(node_id(call));
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn block(id: &str, lines: usize, next: Option<&str>) -> Json {
        json!({ "id": id, "type": "block", "lines": vec![json!({}); lines], "choices": [], "includes": [], "next": next })
    }

    fn menu(id: &str, choices: Json) -> Json {
        json!({ "id": id, "type": "block", "lines": [], "choices": choices, "includes": [], "next": null })
    }

    fn joins(nodes: Vec<Json>) -> bool {
        joins_onward(&json!({ "nodes": nodes }), "a")
    }

    #[test]
    fn only_when_another_line_can_follow() {
        assert!(!joins(vec![block("a", 1, None)]));
        assert!(joins(vec![block("a", 1, Some("b")), block("b", 1, None)]));
        // Through nodes without text.
        let set = |next: &str| json!({ "id": "s", "type": "set", "ops": [], "next": next });
        assert!(joins(vec![block("a", 1, Some("s")), set("b"), block("b", 1, None)]));
        // Set, then a block that only offers choices: the held line is shown first.
        let choice = json!([{ "id": "c", "sticky": false, "cond": null, "to": "b" }]);
        assert!(!joins(vec![block("a", 1, Some("s")), set("m"), menu("m", choice.clone()), block("b", 1, None)]));
        // The block's own choices.
        let mut own = menu("a", choice);
        own["lines"] = json!([{}]);
        assert!(!joins(vec![own, block("b", 1, None)]));
        // Either side of a condition is enough.
        let cond = json!({ "id": "k", "type": "condition", "branches": [{ "to": null }], "else": "b" });
        assert!(joins(vec![block("a", 1, Some("k")), cond, block("b", 1, None)]));
    }

    #[test]
    fn fallbacks_loops_and_stops() {
        let fallback = json!([{ "id": "f", "fallback": true, "sticky": true, "cond": null, "to": "b" }]);
        assert!(joins(vec![block("a", 1, Some("m")), menu("m", fallback.clone()), block("b", 1, None)]));
        // A menu with a visible choice shows it, whatever its fallback does.
        let mut both = fallback;
        both.as_array_mut().unwrap().push(json!({ "id": "c", "sticky": false, "cond": null, "to": "b" }));
        assert!(!joins(vec![block("a", 1, Some("m")), menu("m", both), block("b", 1, None)]));
        // A loop back to itself plays the line again.
        assert!(joins(vec![block("a", 1, Some("a"))]));
        // A loop without text ends the search.
        let set = |id: &str, next: &str| json!({ "id": id, "type": "set", "ops": [], "next": next });
        assert!(!joins(vec![block("a", 1, Some("s")), set("s", "t"), set("t", "s")]));
        let event = json!({ "id": "e", "type": "event", "commands": [{}], "next": "b" });
        assert!(!joins(vec![block("a", 1, Some("e")), event, block("b", 1, None)]));
    }

    #[test]
    fn calls_and_returns() {
        let call = |next: Option<&str>| json!({ "id": "k", "type": "call", "target": "a", "next": next });
        let ret = json!({ "id": "r", "type": "return" });
        let scene = vec![block("a", 1, Some("r")), ret.clone()];
        assert!(!joins(scene.clone()));
        assert!(joins([scene.clone(), vec![call(Some("b")), block("b", 1, None)]].concat()));
        assert!(!joins([scene, vec![call(None), block("b", 1, None)]].concat()));
        // Out of a call that says nothing, on to the line after it.
        let silent = json!({ "id": "k", "type": "call", "target": "r", "next": "b" });
        assert!(joins(vec![block("a", 1, Some("k")), silent, ret, block("b", 1, None)]));
    }
}
