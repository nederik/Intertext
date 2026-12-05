//! Helpers over the editor project JSON (`narrative/story.intertext`).
//!
//! The project stores nodes in the runtime shape (see `docs/runtime-format.md`) plus editor-only
//! fields (`title`, `character`, `note`). Editing lives in `edit.rs`; this module reads it for
//! validation, export, layout and playtest.

use serde_json::Value as Json;

/// Editor-only node fields stripped on export.
pub const EDITOR_FIELDS: &[&str] = &["title", "character", "note", "ui"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Flow,
    Call,
    Include,
}

#[derive(Clone, Debug)]
pub struct Edge {
    /// Stable edge id: `<node>:<port>`.
    pub id: String,
    pub from: String,
    pub to: String,
    pub port: String,
    pub kind: EdgeKind,
}

pub fn nodes(project: &Json) -> &[Json] {
    project.get("nodes").and_then(|n| n.as_array()).map(Vec::as_slice).unwrap_or(&[])
}

pub fn str_field<'a>(j: &'a Json, key: &str) -> Option<&'a str> {
    j.get(key).and_then(|v| v.as_str())
}

pub fn node_id(n: &Json) -> &str {
    str_field(n, "id").unwrap_or_default()
}

pub fn node_type(n: &Json) -> &str {
    str_field(n, "type").unwrap_or_default()
}

pub fn display_name(n: &Json) -> String {
    str_field(n, "title")
        .filter(|t| !t.is_empty())
        .or_else(|| str_field(n, "name"))
        .unwrap_or_else(|| node_id(n))
        .to_string()
}

/// Outgoing edges of a node, in port order.
pub fn edges_of(n: &Json) -> Vec<Edge> {
    let id = node_id(n).to_string();
    let mut out = vec![];
    let mut push = |port: String, to: Option<&str>, kind: EdgeKind| {
        if let Some(t) = to.filter(|t| !t.is_empty() && *t != "@back") {
            out.push(Edge { id: format!("{id}:{port}"), from: id.clone(), to: t.to_string(), port, kind });
        }
    };
    let arr = |key: &str| n.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    match node_type(n) {
        "block" => {
            for c in arr("choices") {
                push(format!("c:{}", str_field(&c, "id").unwrap_or_default()), str_field(&c, "to"), EdgeKind::Flow);
            }
            for (i, inc) in arr("includes").iter().enumerate() {
                push(format!("inc:{i}"), inc.as_str(), EdgeKind::Include);
            }
            push("next".into(), str_field(n, "next"), EdgeKind::Flow);
        }
        "set" | "function" | "event" => push("next".into(), str_field(n, "next"), EdgeKind::Flow),
        "condition" => {
            for (i, b) in arr("branches").iter().enumerate() {
                push(format!("b:{i}"), str_field(b, "to"), EdgeKind::Flow);
            }
            push("else".into(), str_field(n, "else"), EdgeKind::Flow);
        }
        "switch" => {
            for (i, c) in arr("cases").iter().enumerate() {
                push(format!("case:{i}"), str_field(c, "to"), EdgeKind::Flow);
            }
            push("default".into(), str_field(n, "default"), EdgeKind::Flow);
        }
        "call" => {
            push("target".into(), str_field(n, "target"), EdgeKind::Call);
            push("next".into(), str_field(n, "next"), EdgeKind::Flow);
        }
        "random" => {
            for (i, b) in arr("branches").iter().enumerate() {
                push(format!("r:{i}"), str_field(b, "to"), EdgeKind::Flow);
            }
        }
        "waitSignal" => {
            push("next".into(), str_field(n, "next"), EdgeKind::Flow);
            push("timeout".into(), str_field(n, "timeoutNext"), EdgeKind::Flow);
        }
        _ => {}
    }
    out
}

/// Ids that something leads into: an arrow, or a node value in an expression.
fn incoming_ids(project: &Json) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for n in nodes(project) {
        for e in edges_of(n) {
            out.insert(e.to);
        }
        for_each_expr(n, &mut |e| {
            if let Some(id) = e.get("lit").and_then(|l| l.get("node")).and_then(|v| v.as_str()) {
                out.insert(id.to_string());
            }
        });
    }
    out
}

/// Dialogue scenes: blocks nothing leads into (the game starts them by name) plus the start node,
/// start first. Character conversation entries are not scenes. Mirrors `dialogueScenes` in ops.ts.
pub fn dialogue_scenes(project: &Json) -> Vec<&Json> {
    let incoming = incoming_ids(project);
    let start = str_field(project, "start").unwrap_or_default();
    let mut scenes: Vec<&Json> = nodes(project)
        .iter()
        .filter(|n| node_type(n) == "block" && character_of(n).is_none() && (node_id(n) == start || !incoming.contains(node_id(n))))
        .collect();
    scenes.sort_by_key(|n| node_id(n) != start);
    scenes
}

/// What each part of the story belongs to: (root id, member ids) for every scene, character
/// conversation and function, with the nodes reached from it (arrows and node values) without entering
/// another root. A node reached from several roots belongs to the first. Mirrors `storyRegions` in ops.ts.
pub fn story_regions(project: &Json) -> Vec<(String, Vec<String>)> {
    story_regions_with_kind(project).into_iter().map(|r| (r.root, r.nodes)).collect()
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Region {
    pub root: String,
    /// "scene", "conversation" or "function".
    pub kind: &'static str,
    pub nodes: Vec<String>,
}

/// `story_regions` with what each region's root is.
pub fn story_regions_with_kind(project: &Json) -> Vec<Region> {
    let ns = nodes(project);
    let by_id: std::collections::HashMap<&str, &Json> = ns.iter().map(|n| (node_id(n), n)).collect();
    let mut roots: Vec<(&Json, &'static str)> = dialogue_scenes(project).into_iter().map(|n| (n, "scene")).collect();
    roots.extend(ns.iter().filter(|n| character_of(n).is_some()).map(|n| (n, "conversation")));
    roots.extend(ns.iter().filter(|n| node_type(n) == "function").map(|n| (n, "function")));
    let root_ids: std::collections::HashSet<&str> = roots.iter().map(|(n, _)| node_id(n)).collect();
    let mut owner: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out = vec![];
    for (root, kind) in roots {
        let rid = node_id(root);
        if owner.contains(rid) {
            continue;
        }
        let mut members = vec![];
        let mut queue = std::collections::VecDeque::from([rid.to_string()]);
        while let Some(id) = queue.pop_front() {
            if owner.contains(&id) || (id != rid && root_ids.contains(id.as_str())) {
                continue;
            }
            let Some(n) = by_id.get(id.as_str()) else { continue };
            owner.insert(id.clone());
            members.push(id.clone());
            for e in edges_of(n) {
                queue.push_back(e.to);
            }
            for_each_expr(n, &mut |e| {
                if let Some(t) = e.get("lit").and_then(|l| l.get("node")).and_then(|v| v.as_str()) {
                    queue.push_back(t.to_string());
                }
            });
        }
        out.push(Region { root: rid.to_string(), kind, nodes: members });
    }
    out
}

/// Like `for_each_expr`, but the callback may change the expressions. Missing fields stay missing.
pub fn for_each_expr_mut(n: &mut Json, f: &mut dyn FnMut(&mut Json)) {
    fn walk_expr(e: &mut Json, f: &mut dyn FnMut(&mut Json)) {
        if !e.is_object() {
            return;
        }
        f(e);
        for k in ["a", "b"] {
            if let Some(x) = e.get_mut(k) {
                walk_expr(x, f);
            }
        }
        for a in e.get_mut("args").and_then(|a| a.as_array_mut()).into_iter().flatten() {
            walk_expr(a, f);
        }
    }
    fn walk_tokens(t: &mut Json, f: &mut dyn FnMut(&mut Json)) {
        for tok in t.as_array_mut().into_iter().flatten() {
            let kind = str_field(tok, "t").unwrap_or_default().to_string();
            match kind.as_str() {
                "expr" => {
                    if let Some(e) = tok.get_mut("e") {
                        walk_expr(e, f);
                    }
                }
                "cond" => {
                    if let Some(e) = tok.get_mut("c") {
                        walk_expr(e, f);
                    }
                    for k in ["then", "else"] {
                        if let Some(t) = tok.get_mut(k) {
                            walk_tokens(t, f);
                        }
                    }
                }
                "vary" => {
                    for item in tok.get_mut("items").and_then(|v| v.as_array_mut()).into_iter().flatten() {
                        walk_tokens(item, f);
                    }
                }
                _ => {}
            }
        }
    }
    fn each<'a>(n: &'a mut Json, key: &str) -> impl Iterator<Item = &'a mut Json> {
        n.get_mut(key).and_then(|v| v.as_array_mut()).into_iter().flatten()
    }
    fn field(j: &mut Json, key: &str, f: &mut dyn FnMut(&mut Json), tokens: bool) {
        if let Some(x) = j.get_mut(key) {
            if tokens {
                walk_tokens(x, f)
            } else {
                walk_expr(x, f)
            }
        }
    }
    for l in each(n, "lines") {
        field(l, "text", f, true);
    }
    for c in each(n, "choices") {
        field(c, "shown", f, true);
        field(c, "after", f, true);
        field(c, "cond", f, false);
    }
    for o in each(n, "ops") {
        field(o, "value", f, false);
    }
    for b in each(n, "branches") {
        field(b, "cond", f, false);
        field(b, "weight", f, false);
    }
    for c in each(n, "cases") {
        field(c, "match", f, false);
    }
    for a in each(n, "args") {
        walk_expr(a, f);
    }
    for c in each(n, "commands") {
        for a in each(c, "args") {
            walk_expr(a, f);
        }
    }
    field(n, "value", f, false);
}

/// Character id if the node is a character conversation entry.
pub fn character_of(n: &Json) -> Option<&str> {
    str_field(n, "character").filter(|c| !c.is_empty())
}

/// Visits every expression object in a node (conditions, values, args, text tokens).
pub fn for_each_expr(n: &Json, f: &mut dyn FnMut(&Json)) {
    fn walk_expr(e: &Json, f: &mut dyn FnMut(&Json)) {
        if !e.is_object() {
            return;
        }
        f(e);
        for k in ["a", "b"] {
            if let Some(x) = e.get(k) {
                walk_expr(x, f);
            }
        }
        if let Some(args) = e.get("args").and_then(|a| a.as_array()) {
            for a in args {
                walk_expr(a, f);
            }
        }
    }
    fn walk_tokens(t: &Json, f: &mut dyn FnMut(&Json)) {
        for tok in t.as_array().into_iter().flatten() {
            match str_field(tok, "t").unwrap_or_default() {
                "expr" => walk_expr(&tok["e"], f),
                "cond" => {
                    walk_expr(&tok["c"], f);
                    walk_tokens(&tok["then"], f);
                    walk_tokens(&tok["else"], f);
                }
                "vary" => {
                    for item in tok["items"].as_array().into_iter().flatten() {
                        walk_tokens(item, f);
                    }
                }
                _ => {}
            }
        }
    }
    let arr = |key: &str| n.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default();
    for l in arr("lines") {
        walk_tokens(&l["text"], f);
    }
    for c in arr("choices") {
        walk_tokens(&c["shown"], f);
        walk_tokens(&c["after"], f);
        walk_expr(&c["cond"], f);
    }
    for o in arr("ops") {
        walk_expr(&o["value"], f);
    }
    for b in arr("branches") {
        walk_expr(&b["cond"], f);
        walk_expr(&b["weight"], f);
    }
    for c in arr("cases") {
        walk_expr(&c["match"], f);
    }
    for a in arr("args") {
        walk_expr(&a, f);
    }
    for c in arr("commands") {
        for a in c.get("args").and_then(|v| v.as_array()).into_iter().flatten() {
            walk_expr(a, f);
        }
    }
    for k in ["value"] {
        if let Some(v) = n.get(k) {
            walk_expr(v, f);
        }
    }
}
