//! Editing the project JSON: the one implementation of the story's editing rules. The Intertext window
//! uses it through WebAssembly (`wasm/`), the MCP server directly. Every function works on the project
//! JSON (`narrative/story.intertext`) in place.

use crate::project::{edges_of, for_each_expr, for_each_expr_mut, node_id, node_type, nodes, str_field, EdgeKind};
use crate::slug::slug;
use serde_json::{json, Map, Value as Json};
use std::collections::{HashMap, HashSet};

type R<T> = Result<T, String>;

/// Every node type, in the order the editor offers them.
pub const TYPES: &[&str] = &["block", "event", "waitSignal", "set", "condition", "switch", "random", "call", "return", "jumpVar", "end", "function"];

pub fn type_label(t: &str) -> &'static str {
    match t {
        "block" => "Dialogue",
        "event" => "Game event",
        "set" => "Set",
        "condition" => "Condition",
        "switch" => "Switch",
        "call" => "Call & return",
        "return" => "Return",
        "jumpVar" => "Jump to variable",
        "end" => "End",
        "function" => "Function",
        "random" => "Random",
        "waitSignal" => "Wait for signal",
        _ => "Node",
    }
}

/// What the editor shows as a node's name: its title, else its name, else its id.
pub fn node_label(n: &Json) -> String {
    str_field(n, "title")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .or_else(|| str_field(n, "name").filter(|s| !s.is_empty()))
        .unwrap_or_else(|| node_id(n))
        .to_string()
}

fn nodes_mut(p: &mut Json) -> &mut Vec<Json> {
    if !p["nodes"].is_array() {
        p["nodes"] = json!([]);
    }
    p["nodes"].as_array_mut().unwrap()
}

// ---------------- ids & names ----------------

fn to_base36(mut n: u64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut s = vec![];
    while n > 0 {
        s.push(D[(n % 36) as usize]);
        n /= 36;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

/// A new id (`n_1a`, `c_1b`, …) from the project's counter.
pub fn new_id(p: &mut Json, prefix: &str) -> String {
    let seq = p["seq"].as_u64().unwrap_or(1) + 1;
    p["seq"] = json!(seq);
    format!("{prefix}_{}", to_base36(seq))
}

/// `base`, or `base_2`, `base_3`, … if another node (not `except`) has that name already.
pub fn unique_name(p: &Json, base: &str, except: Option<&str>) -> String {
    let taken: HashSet<&str> = nodes(p).iter().filter(|n| Some(node_id(n)) != except).filter_map(|n| str_field(n, "name")).collect();
    let base = if base.is_empty() { "node" } else { base };
    let mut name = base.to_string();
    let mut i = 2;
    while taken.contains(name.as_str()) {
        name = format!("{base}_{i}");
        i += 1;
    }
    name
}

// ---------------- new nodes ----------------

/// Text tokens for a plain string.
pub fn text(v: &str) -> Json {
    if v.is_empty() {
        json!([])
    } else {
        json!([{ "t": "text", "v": v }])
    }
}

/// A new node (not yet added to the project). `name` overrides the name made from the title.
/// `starter`: the editor's starting content (an empty line, one condition branch, two even Random
/// branches, an unchosen game event, the first signal); without it every list starts empty.
pub fn make_node(p: &mut Json, ty: &str, title: &str, name: Option<&str>, starter: bool) -> R<Json> {
    if !TYPES.contains(&ty) {
        return Err(format!("unknown node type '{ty}' (use one of {})", TYPES.join(", ")));
    }
    let id = new_id(p, "n");
    let base = slug(name.filter(|n| !n.is_empty()).unwrap_or(if title.is_empty() { type_label(ty) } else { title }));
    let name = unique_name(p, &base, None);
    let mut n = json!({ "id": id, "name": name });
    if !title.is_empty() {
        n["title"] = json!(title);
    }
    n["type"] = json!(ty);
    let zero = json!({ "lit": { "int": 0 } });
    let extra = match (ty, starter) {
        ("block", true) => json!({ "lines": [{ "speaker": { "kind": "none" }, "text": [], "tags": [] }], "choices": [], "includes": [], "next": null, "params": [] }),
        ("block", false) => json!({ "lines": [], "choices": [], "includes": [], "next": null, "params": [] }),
        ("set", _) => json!({ "ops": [], "next": null }),
        ("condition", true) => json!({ "branches": [{ "cond": { "bin": "==", "a": zero, "b": zero }, "to": null }], "else": null }),
        ("condition", false) => json!({ "branches": [], "else": null }),
        ("switch", true) => json!({ "value": zero, "cases": [{ "match": zero, "to": null }], "default": null }),
        ("switch", false) => json!({ "value": zero, "cases": [], "default": null }),
        ("call", _) => json!({ "target": null, "args": [], "next": null }),
        ("jumpVar", _) => json!({ "var": "" }),
        ("function", _) => json!({ "params": [], "next": null }),
        ("event", true) => json!({ "commands": [{ "name": "", "args": [], "wait": false }], "next": null }),
        ("event", false) => json!({ "commands": [], "next": null }),
        ("random", true) => json!({ "branches": [{ "weight": { "lit": { "int": 1 } }, "to": null }, { "weight": { "lit": { "int": 1 } }, "to": null }], "noRepeat": false }),
        ("random", false) => json!({ "branches": [], "noRepeat": false }),
        ("waitSignal", _) => {
            let first = if starter { p["gameSignals"][0]["name"].as_str().unwrap_or("").to_string() } else { String::new() };
            json!({ "signal": first, "timeout": null, "next": null, "timeoutNext": null })
        }
        _ => json!({}),
    };
    for (k, v) in extra.as_object().unwrap() {
        n[k] = v.clone();
    }
    Ok(n)
}

/// A new choice for a dialogue block (not yet added).
pub fn new_choice(p: &mut Json, label: &str) -> Json {
    json!({ "id": new_id(p, "c"), "shown": text(label), "after": [], "sticky": false, "cond": null, "fallback": false, "to": null })
}

// ---------------- ports ----------------

/// Whether the node has a drawn `next` port (blocks only while they have no choices or includes).
pub fn has_next_port(n: &Json) -> bool {
    match node_type(n) {
        "set" | "call" | "event" | "function" | "waitSignal" => true,
        "block" => n["choices"].as_array().map(|c| c.is_empty()).unwrap_or(true) && n["includes"].as_array().map(|c| c.is_empty()).unwrap_or(true),
        _ => false,
    }
}

/// Where a port leads (null when nowhere). Ports: next, target, else, default, timeout, c:<choiceId>, b:i, case:i, r:i.
pub fn get_port(n: &Json, port: &str) -> Json {
    edges_of(n).into_iter().find(|e| e.port == port).map(|e| json!(e.to)).unwrap_or(Json::Null)
}

/// Points a port at `to` (a node id, or null to cut it).
pub fn set_port(n: &mut Json, port: &str, to: Json) -> R<()> {
    let label = node_label(n);
    match port {
        "next" | "else" | "default" | "target" => {
            if n.get(port).is_none() && !(port == "next" && has_next_port(n)) {
                return Err(format!("'{label}' has no '{port}' port"));
            }
            n[port] = to;
        }
        p if p.starts_with("c:") => {
            let id = &p[2..];
            let c = n["choices"].as_array_mut().and_then(|cs| cs.iter_mut().find(|c| c["id"] == json!(id))).ok_or_else(|| format!("'{label}' has no choice {id}"))?;
            c["to"] = to;
        }
        "timeout" | "timeoutNext" => {
            if node_type(n) != "waitSignal" {
                return Err(format!("'{label}' has no 'timeout' port"));
            }
            n["timeoutNext"] = to;
        }
        p if p.starts_with("b:") || p.starts_with("case:") || p.starts_with("r:") => {
            let (key, idx) = if let Some(i) = p.strip_prefix("b:").or_else(|| p.strip_prefix("r:")) { ("branches", i) } else { ("cases", &p[5..]) };
            let i: usize = idx.parse().map_err(|_| format!("bad port {p}"))?;
            let item = n[key].as_array_mut().and_then(|a| a.get_mut(i)).ok_or_else(|| format!("'{label}' has no port {p}"))?;
            item["to"] = to;
        }
        other => return Err(format!("unknown port '{other}' (use next, target, else, default, timeout, c:<choice>, b:N, case:N, r:N)")),
    }
    Ok(())
}

// ---------------- hand placement ----------------

/// Gives node `follower` the hand placement (`ui`, a nudge from the automatic spot) of `leader`, for a
/// new node hanging from one that was moved: it then appears right below it instead of far away at the
/// other end of a long arrow. A node that already has a placement of its own keeps it.
pub fn follow_placement(p: &mut Json, leader: &str, follower: &str) {
    let Some(ui) = nodes(p).iter().find(|n| node_id(n) == leader).and_then(|n| n.get("ui")).filter(|ui| ui.is_object()).cloned() else { return };
    if let Some(n) = p["nodes"].as_array_mut().and_then(|ns| ns.iter_mut().find(|n| node_id(n) == follower)) {
        if !n.get("ui").is_some_and(Json::is_object) {
            n["ui"] = ui;
        }
    }
}

// ---------------- copy & delete ----------------

/// Adds copies of `src` to the project (they may come from the clipboard, so the originals need not
/// exist any more). Each copy gets a new id and name, a "(copy)" title, no character entry, trigger or
/// position, and fresh variation keys (so "once"/"cycle" text does not share counters). Connections and
/// includes between the copied nodes lead to the copies; the ones to other nodes are cleared.
/// Expressions about a copied node (times visited, choice picked, node values, function calls) follow it
/// too; others stay as they are. Returns the new id of every original id, in order.
pub fn copy_nodes(p: &mut Json, src: &[Json]) -> Vec<(String, String)> {
    let ids: Vec<(String, String)> = src.iter().map(|n| (node_id(n).to_string(), new_id(p, "n"))).collect();
    let map: HashMap<&str, &str> = ids.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let mut taken: HashSet<String> = nodes(p).iter().filter_map(|n| str_field(n, "name").map(str::to_string)).collect();
    let mut copies = vec![];
    for (n, (_, new)) in src.iter().zip(&ids) {
        let mut copy = n.clone();
        let base = str_field(n, "name").unwrap_or("node");
        let mut name = format!("{base}_copy");
        let mut i = 2;
        while taken.contains(&name) {
            name = format!("{base}_copy_{i}");
            i += 1;
        }
        taken.insert(name.clone());
        copy["id"] = json!(new);
        copy["name"] = json!(name);
        copy["title"] = json!(format!("{} (copy)", node_label(n)));
        if let Some(o) = copy.as_object_mut() {
            o.remove("ui");
            o.remove("character");
        }
        for e in edges_of(n) {
            if e.kind != EdgeKind::Include {
                let _ = set_port(&mut copy, &e.port, map.get(e.to.as_str()).map(|t| json!(t)).unwrap_or(Json::Null));
            }
        }
        if node_type(&copy) == "block" {
            if let Some(o) = copy.as_object_mut() {
                o.remove("trigger");
            }
            let inc: Vec<Json> = copy["includes"].as_array().into_iter().flatten().filter_map(|i| i.as_str().and_then(|i| map.get(i)).map(|t| json!(t))).collect();
            copy["includes"] = json!(inc);
            // Also when the block has choices or includes: `next` is then no drawn port, but may still be set.
            copy["next"] = str_field(n, "next").and_then(|t| map.get(t)).map(|t| json!(t)).unwrap_or(Json::Null);
            rekey_varies(p, &mut copy);
        }
        for_each_expr_mut(&mut copy, &mut |e| {
            let remap = |v: &mut Json| {
                if let Some(t) = v.as_str().and_then(|s| map.get(s)) {
                    *v = json!(t);
                }
            };
            for k in ["visits", "turnsSince", "call"] {
                if let Some(v) = e.get_mut(k) {
                    remap(v);
                }
            }
            if let Some(v) = e.get_mut("choiceCount").and_then(|c| c.get_mut("node")) {
                remap(v);
            }
            if let Some(v) = e.get_mut("lit").and_then(|l| l.get_mut("node")) {
                remap(v);
            }
        });
        copies.push(copy);
    }
    nodes_mut(p).extend(copies);
    ids
}

/// New keys for every variation (`{a|b}`) in a block's lines and choices.
fn rekey_varies(p: &mut Json, block: &mut Json) {
    fn walk(p: &mut Json, ts: &mut Json) {
        for t in ts.as_array_mut().into_iter().flatten() {
            match str_field(t, "t").unwrap_or_default() {
                "vary" => {
                    t["key"] = json!(new_id(p, "v"));
                    for item in t.get_mut("items").and_then(|v| v.as_array_mut()).into_iter().flatten() {
                        walk(p, item);
                    }
                }
                "cond" => {
                    for k in ["then", "else"] {
                        if let Some(x) = t.get_mut(k) {
                            walk(p, x);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for l in block.get_mut("lines").and_then(|v| v.as_array_mut()).into_iter().flatten() {
        if let Some(t) = l.get_mut("text") {
            walk(p, t);
        }
    }
    for c in block.get_mut("choices").and_then(|v| v.as_array_mut()).into_iter().flatten() {
        for k in ["shown", "after"] {
            if let Some(t) = c.get_mut(k) {
                walk(p, t);
            }
        }
    }
}

/// Clears every arrow, include, start and group entry pointing at one of `gone` (the nodes stay).
pub fn clear_refs(p: &mut Json, gone: &HashSet<String>) {
    let hit = |v: &Json| v.as_str().map(|s| gone.contains(s)).unwrap_or(false);
    for n in nodes_mut(p) {
        for k in ["next", "else", "default", "target", "timeoutNext"] {
            if n.get(k).map(hit).unwrap_or(false) {
                n[k] = Json::Null;
            }
        }
        for key in ["choices", "branches", "cases"] {
            for c in n.get_mut(key).and_then(|v| v.as_array_mut()).into_iter().flatten() {
                if c.get("to").map(hit).unwrap_or(false) {
                    c["to"] = Json::Null;
                }
            }
        }
        if let Some(inc) = n.get_mut("includes").and_then(|v| v.as_array_mut()) {
            inc.retain(|i| !hit(i));
        }
    }
    if hit(&p["start"]) {
        p["start"] = Json::Null;
    }
    for g in p.get_mut("groups").and_then(|v| v.as_array_mut()).into_iter().flatten() {
        if let Some(ns) = g.get_mut("nodes").and_then(|v| v.as_array_mut()) {
            ns.retain(|n| !hit(n));
        }
    }
}

/// Removes nodes and clears every reference to them.
pub fn delete_nodes(p: &mut Json, ids: &[String]) {
    let gone: HashSet<String> = ids.iter().cloned().collect();
    nodes_mut(p).retain(|n| !gone.contains(node_id(n)));
    clear_refs(p, &gone);
}

// ---------------- queries ----------------

/// Nodes that point at `id` (arrows, includes, calls).
pub fn references_to(p: &Json, id: &str) -> Vec<String> {
    nodes(p).iter().filter(|n| edges_of(n).iter().any(|e| e.to == id)).map(|n| node_id(n).to_string()).collect()
}

fn names_list_item(item: &str, name: &str) -> bool {
    item.strip_prefix(name).map(|rest| rest.starts_with('.')).unwrap_or(false)
}

/// Every node that reads or writes variable or list `name`.
pub fn nodes_using_variable(p: &Json, name: &str) -> Vec<String> {
    nodes(p)
        .iter()
        .filter(|n| {
            let mut hit = false;
            for_each_expr(n, &mut |e| {
                if str_field(e, "var") == Some(name) {
                    hit = true;
                }
                if e["lit"]["list"].as_array().into_iter().flatten().any(|i| i.as_str().map(|i| names_list_item(i, name)).unwrap_or(false)) {
                    hit = true;
                }
            });
            hit || match node_type(n) {
                "set" => n["ops"].as_array().into_iter().flatten().any(|o| str_field(o, "target") == Some(name)),
                "jumpVar" => str_field(n, "var") == Some(name),
                "block" => n["lines"].as_array().into_iter().flatten().any(|l| l["speaker"]["kind"] == "var" && l["speaker"]["name"] == name),
                _ => false,
            }
        })
        .map(|n| node_id(n).to_string())
        .collect()
}

/// Rewrites variable or list `from` to `to` everywhere the story uses it: expressions, list items
/// (`from.item`), set targets, Jump to variable and speakers. The variable's own entry is the caller's.
pub fn rename_variable(p: &mut Json, from: &str, to: &str) {
    for n in nodes_mut(p) {
        for_each_expr_mut(n, &mut |e| {
            if str_field(e, "var") == Some(from) {
                e["var"] = json!(to);
            }
            if let Some(items) = e.get_mut("lit").and_then(|l| l.get_mut("list")).and_then(|l| l.as_array_mut()) {
                for it in items {
                    if let Some(rest) = it.as_str().filter(|i| names_list_item(i, from)).map(|i| i[from.len()..].to_string()) {
                        *it = json!(format!("{to}{rest}"));
                    }
                }
            }
        });
        for o in n.get_mut("ops").and_then(|v| v.as_array_mut()).into_iter().flatten() {
            if str_field(o, "target") == Some(from) {
                o["target"] = json!(to);
            }
        }
        if node_type(n) == "jumpVar" && str_field(n, "var") == Some(from) {
            n["var"] = json!(to);
        }
        for l in n.get_mut("lines").and_then(|v| v.as_array_mut()).into_iter().flatten() {
            if let Some(s) = l.get_mut("speaker").filter(|s| s["kind"] == "var" && s["name"] == from) {
                s["name"] = json!(to);
            }
        }
    }
}

// ---------------- normalize ----------------

fn arr(j: &Json, key: &str) -> Vec<Json> {
    j.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

fn or_null(j: &Json, key: &str) -> Json {
    j.get(key).cloned().unwrap_or(Json::Null)
}

/// Sets every key of `fields` on object `j` (keeps the order of the keys it already has).
fn put(j: &mut Json, fields: Vec<(&str, Json)>) {
    if !j.is_object() {
        *j = Json::Object(Map::new());
    }
    for (k, v) in fields {
        j[k] = v;
    }
}

/// Fills missing fields so older or hand-made project files are safe to edit.
pub fn normalize_project(p: &mut Json) {
    if !p.is_object() {
        *p = Json::Object(Map::new());
    }
    let seq = p["seq"].as_u64().map(Json::from).unwrap_or_else(|| json!(nodes(p).len().max(1)));
    let lists: Vec<Json> = arr(p, "lists")
        .into_iter()
        .map(|mut l| {
            let (items, initial) = (json!(arr(&l, "items")), json!(arr(&l, "initial")));
            put(&mut l, vec![("items", items), ("initial", initial)]);
            l
        })
        .collect();
    let events: Vec<Json> = arr(p, "gameEvents")
        .into_iter()
        .map(|mut g| {
            let params: Vec<Json> = arr(&g, "params")
                .into_iter()
                .map(|mut x| {
                    let o = json!(arr(&x, "options"));
                    put(&mut x, vec![("options", o)]);
                    x
                })
                .collect();
            put(&mut g, vec![("params", json!(params))]);
            g
        })
        .collect();
    let tags: Vec<Json> = arr(p, "tagTemplates")
        .into_iter()
        .map(|mut t| {
            let v = json!(arr(&t, "values"));
            put(&mut t, vec![("values", v)]);
            t
        })
        .collect();
    let groups: Vec<Json> = arr(p, "groups")
        .into_iter()
        .map(|mut g| {
            let v = json!(arr(&g, "nodes"));
            put(&mut g, vec![("nodes", v)]);
            g
        })
        .collect();
    let manifest = json!({ "files": arr(&p["exportManifest"], "files"), "assets": arr(&p["exportManifest"], "assets") });
    let ns: Vec<Json> = arr(p, "nodes").into_iter().map(normalize_node).collect();
    put(
        p,
        vec![
            ("generator", json!("Intertext")),
            ("start", or_null(p, "start")),
            ("characters", json!(arr(p, "characters"))),
            ("variables", json!(arr(p, "variables"))),
            ("lists", json!(lists)),
            ("gameFunctions", json!(arr(p, "gameFunctions"))),
            ("gameEvents", json!(events)),
            ("gameSignals", json!(arr(p, "gameSignals"))),
            ("gameChoices", json!(arr(p, "gameChoices"))),
            ("tagTemplates", json!(tags)),
            ("groups", json!(groups)),
            ("notes", json!(arr(p, "notes"))),
            ("exportManifest", manifest),
            ("seq", seq),
            ("nodes", json!(ns)),
        ],
    );
}

fn normalize_node(mut n: Json) -> Json {
    let f = |n: &Json, k: &str| json!(arr(n, k));
    let fields: Vec<(&str, Json)> = match node_type(&n) {
        "block" => {
            let lines: Vec<Json> = arr(&n, "lines")
                .into_iter()
                .map(|mut l| {
                    let speaker = l.get("speaker").filter(|s| !s.is_null()).cloned().unwrap_or(json!({ "kind": "none" }));
                    let (t, tags) = (f(&l, "text"), f(&l, "tags"));
                    put(&mut l, vec![("speaker", speaker), ("text", t), ("tags", tags)]);
                    l
                })
                .collect();
            let choices: Vec<Json> = arr(&n, "choices")
                .into_iter()
                .map(|mut c| {
                    let (s, a, to) = (f(&c, "shown"), f(&c, "after"), or_null(&c, "to"));
                    put(&mut c, vec![("shown", s), ("after", a), ("to", to)]);
                    c
                })
                .collect();
            vec![("lines", json!(lines)), ("choices", json!(choices)), ("includes", f(&n, "includes")), ("next", or_null(&n, "next")), ("params", f(&n, "params"))]
        }
        "set" => vec![("ops", f(&n, "ops")), ("next", or_null(&n, "next"))],
        "condition" => vec![("branches", f(&n, "branches")), ("else", or_null(&n, "else"))],
        "switch" => vec![("cases", f(&n, "cases")), ("default", or_null(&n, "default"))],
        "call" => vec![("target", or_null(&n, "target")), ("args", f(&n, "args")), ("next", or_null(&n, "next"))],
        "function" => vec![("params", f(&n, "params")), ("next", or_null(&n, "next"))],
        "event" => {
            let cmds: Vec<Json> = arr(&n, "commands")
                .into_iter()
                .map(|mut c| {
                    let (a, w) = (f(&c, "args"), json!(c["wait"].as_bool().unwrap_or(false)));
                    put(&mut c, vec![("args", a), ("wait", w)]);
                    c
                })
                .collect();
            vec![("commands", json!(cmds)), ("next", or_null(&n, "next"))]
        }
        "random" => {
            let branches: Vec<Json> = arr(&n, "branches")
                .into_iter()
                .map(|b| json!({ "weight": b.get("weight").filter(|w| !w.is_null()).cloned().unwrap_or(json!({ "lit": { "int": 1 } })), "to": or_null(&b, "to") }))
                .collect();
            vec![("branches", json!(branches)), ("noRepeat", json!(n["noRepeat"].as_bool().unwrap_or(false)))]
        }
        "waitSignal" => vec![
            ("signal", json!(n["signal"].as_str().unwrap_or(""))),
            ("timeout", n.get("timeout").filter(|t| t.is_number()).cloned().unwrap_or(Json::Null)),
            ("next", or_null(&n, "next")),
            ("timeoutNext", or_null(&n, "timeoutNext")),
        ],
        _ => vec![],
    };
    if !fields.is_empty() {
        put(&mut n, fields);
    }
    n
}
