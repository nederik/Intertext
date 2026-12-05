//! Project operations for the MCP server, built on the shared editing rules in `intertext_core::edit`
//! (the same code the Intertext window runs through WASM), plus search and overview. Shorthands that are easy for an LLM to write
//! (plain text lines, `{var}` interpolation, scalar values) are expanded into the real format here.

use intertext_core::edit::{clear_refs, follow_placement, get_port, has_next_port, make_node, new_id, rename_variable, set_port, type_label, unique_name};
use intertext_core::project::{display_name, edges_of, node_id, node_type, str_field};
use intertext_core::slug::slug;
use serde_json::{json, Map, Value as Json};
use std::collections::{HashMap, HashSet};

type R<T> = Result<T, String>;

// ---------------- small helpers ----------------

fn nodes(p: &Json) -> Vec<Json> {
    p["nodes"].as_array().cloned().unwrap_or_default()
}

fn nodes_mut(p: &mut Json) -> &mut Vec<Json> {
    if !p["nodes"].is_array() {
        p["nodes"] = json!([]);
    }
    p["nodes"].as_array_mut().unwrap()
}

fn arr_mut<'a>(j: &'a mut Json, key: &str) -> &'a mut Vec<Json> {
    if !j[key].is_array() {
        j[key] = json!([]);
    }
    j[key].as_array_mut().unwrap()
}

/// Finds a node by id or name.
pub fn resolve(p: &Json, r: &str) -> Option<String> {
    let ns = nodes(p);
    ns.iter()
        .find(|n| node_id(n) == r)
        .or_else(|| ns.iter().find(|n| str_field(n, "name") == Some(r)))
        .map(|n| node_id(n).to_string())
}

fn resolve_ref(p: &Json, v: &Json) -> R<Json> {
    match v {
        Json::Null => Ok(Json::Null),
        Json::String(s) if s == "@back" => Ok(json!("@back")),
        Json::String(s) if s.is_empty() => Ok(Json::Null),
        // Not found yet: maybe a node created later in the same batch. Resolved at the end of the batch.
        Json::String(s) => Ok(Json::String(resolve(p, s).unwrap_or_else(|| format!("{PENDING}{s}")))),
        other => Err(format!("expected a node id or name, got {other}")),
    }
}

const PENDING: &str = "@ref:";

/// Resolves forward references left by `resolve_ref` once the whole batch has run.
fn finish_refs(p: &mut Json) -> R<()> {
    fn fix(p_snapshot: &Json, v: &mut Json, missing: &mut Vec<String>) {
        if let Some(name) = v.as_str().and_then(|s| s.strip_prefix(PENDING)) {
            match resolve(p_snapshot, name) {
                Some(id) => *v = json!(id),
                None => missing.push(name.to_string()),
            }
        }
    }
    let snapshot = p.clone();
    let mut missing = vec![];
    for n in nodes_mut(p) {
        for k in ["next", "else", "default", "target", "timeoutNext"] {
            if let Some(v) = n.get_mut(k) {
                fix(&snapshot, v, &mut missing);
            }
        }
        for key in ["choices", "branches", "cases"] {
            for c in n.get_mut(key).and_then(|v| v.as_array_mut()).into_iter().flatten() {
                if let Some(v) = c.get_mut("to") {
                    fix(&snapshot, v, &mut missing);
                }
            }
        }
        for v in n.get_mut("includes").and_then(|v| v.as_array_mut()).into_iter().flatten() {
            fix(&snapshot, v, &mut missing);
        }
    }
    for g in p.get_mut("groups").and_then(|v| v.as_array_mut()).into_iter().flatten() {
        for v in g.get_mut("nodes").and_then(|v| v.as_array_mut()).into_iter().flatten() {
            fix(&snapshot, v, &mut missing);
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        missing.sort();
        missing.dedup();
        Err(format!("no node with id or name: {}", missing.join(", ")))
    }
}

fn node_index(p: &Json, id: &str) -> Option<usize> {
    nodes(p).iter().position(|n| node_id(n) == id)
}

// ---------------- shorthand expansion ----------------

/// Scalars become literals; objects are taken as expressions as they are.
pub fn expr_from(v: &Json) -> Json {
    match v {
        Json::Bool(b) => json!({ "lit": { "bool": b } }),
        Json::Number(n) if n.is_i64() || n.is_u64() => json!({ "lit": { "int": n } }),
        Json::Number(n) => json!({ "lit": { "float": n } }),
        Json::String(s) => json!({ "lit": { "str": s } }),
        Json::Null => json!({ "lit": { "int": 0 } }),
        other => other.clone(),
    }
}

/// "Hello {name}, ready?" → text and expr tokens. Token arrays are kept as they are.
pub fn tokens_from(v: &Json) -> Json {
    let Some(s) = v.as_str() else { return v.clone() };
    let mut out = vec![];
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        let name = &after[..close];
        let is_ident = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
        if !is_ident {
            out.push(json!({ "t": "text", "v": &rest[..open + 1] }));
            rest = after;
            continue;
        }
        if open > 0 {
            out.push(json!({ "t": "text", "v": &rest[..open] }));
        }
        out.push(json!({ "t": "expr", "e": { "var": name } }));
        rest = &after[close + 1..];
    }
    if !rest.is_empty() || out.is_empty() {
        out.push(json!({ "t": "text", "v": rest }));
    }
    // merge neighbouring text tokens
    let mut merged: Vec<Json> = vec![];
    for t in out {
        if t["t"] == "text" {
            if let Some(last) = merged.last_mut() {
                if last["t"] == "text" {
                    let joined = format!("{}{}", last["v"].as_str().unwrap_or(""), t["v"].as_str().unwrap_or(""));
                    last["v"] = json!(joined);
                    continue;
                }
            }
        }
        merged.push(t);
    }
    Json::Array(merged)
}

fn speaker_from(p: &Json, v: &Json) -> Json {
    match v {
        Json::Null => json!({ "kind": "none" }),
        Json::String(s) if s.is_empty() || s == "narrator" || s == "none" => json!({ "kind": "none" }),
        Json::String(s) if s.starts_with('$') => json!({ "kind": "var", "name": &s[1..] }),
        Json::String(s) => {
            // character id, or a display name
            let id = p["characters"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|c| c["id"] == json!(s) || c["displayName"].as_str().map(|d| d.eq_ignore_ascii_case(s)).unwrap_or(false))
                .and_then(|c| c["id"].as_str())
                .unwrap_or(s);
            json!({ "kind": "char", "id": id })
        }
        other => other.clone(),
    }
}

fn tags_from(v: &Json) -> Json {
    Json::Array(
        v.as_array()
            .into_iter()
            .flatten()
            .map(|t| match t.as_str() {
                Some(s) => {
                    let (k, val) = s.split_once(':').unwrap_or((s, ""));
                    json!({ "key": k.trim(), "value": val.trim() })
                }
                None => t.clone(),
            })
            .collect(),
    )
}

fn line_from(p: &Json, v: &Json) -> Json {
    if let Some(s) = v.as_str() {
        // "tamsin: Hello" → speaker + text, when the prefix is a character id/name
        if let Some((who, text)) = s.split_once(':') {
            let who = who.trim();
            let known = p["characters"].as_array().into_iter().flatten().any(|c| {
                c["id"] == json!(who) || c["displayName"].as_str().map(|d| d.eq_ignore_ascii_case(who)).unwrap_or(false)
            });
            if known {
                return json!({ "speaker": speaker_from(p, &json!(who)), "text": tokens_from(&json!(text.trim_start())), "tags": [] });
            }
        }
        return json!({ "speaker": { "kind": "none" }, "text": tokens_from(v), "tags": [] });
    }
    let mut l = v.clone();
    l["speaker"] = speaker_from(p, v.get("speaker").unwrap_or(&Json::Null));
    l["text"] = tokens_from(v.get("text").unwrap_or(&json!("")));
    l["tags"] = tags_from(v.get("tags").unwrap_or(&json!([])));
    l
}

fn choice_from(p: &mut Json, v: &Json) -> R<Json> {
    let mut c = if v.is_string() { json!({ "text": v }) } else { v.clone() };
    if c.get("shown").is_none() {
        c["shown"] = tokens_from(c.get("text").unwrap_or(&json!("")));
    } else {
        c["shown"] = tokens_from(&c["shown"]);
    }
    if let Some(o) = c.as_object_mut() {
        o.remove("text");
    }
    c["after"] = tokens_from(c.get("after").unwrap_or(&json!([])));
    if c.get("id").and_then(|i| i.as_str()).map(|s| s.is_empty()).unwrap_or(true) {
        c["id"] = json!(new_id(p, "c"));
    }
    for k in ["sticky", "fallback"] {
        if c.get(k).is_none() {
            c[k] = json!(false);
        }
    }
    c["cond"] = match c.get("cond") {
        None | Some(Json::Null) => Json::Null,
        Some(e) => expr_from(e),
    };
    c["to"] = resolve_ref(p, c.get("to").unwrap_or(&Json::Null))?;
    Ok(c)
}

fn game_event_wait(p: &Json, name: &str) -> bool {
    p["gameEvents"].as_array().into_iter().flatten().find(|e| e["name"] == json!(name)).and_then(|e| e["wait"].as_bool()).unwrap_or(false)
}

/// Expands shorthands in node fields given by the caller (create/update).
fn expand_fields(p: &mut Json, fields: &Map<String, Json>) -> R<Map<String, Json>> {
    let mut out = Map::new();
    for (k, v) in fields {
        let val = match k.as_str() {
            "lines" => Json::Array(v.as_array().into_iter().flatten().map(|l| line_from(p, l)).collect()),
            "choices" => {
                let mut list = vec![];
                for c in v.as_array().into_iter().flatten() {
                    list.push(choice_from(p, c)?);
                }
                Json::Array(list)
            }
            "next" | "else" | "default" | "target" | "timeoutNext" => resolve_ref(p, v)?,
            "includes" => {
                let mut list = vec![];
                for i in v.as_array().into_iter().flatten() {
                    list.push(resolve_ref(p, i)?);
                }
                Json::Array(list)
            }
            "args" => Json::Array(v.as_array().into_iter().flatten().map(expr_from).collect()),
            "value" => expr_from(v),
            "ops" => Json::Array(
                v.as_array()
                    .into_iter()
                    .flatten()
                    .map(|o| {
                        let mut o = o.clone();
                        if o.get("op").is_none() {
                            o["op"] = json!("=");
                        }
                        o["value"] = expr_from(o.get("value").unwrap_or(&Json::Null));
                        o
                    })
                    .collect(),
            ),
            "branches" => {
                let mut list = vec![];
                for b in v.as_array().into_iter().flatten() {
                    let to = resolve_ref(p, b.get("to").unwrap_or(&Json::Null))?;
                    // Random branches have a weight, condition branches a cond.
                    list.push(match b.get("weight") {
                        Some(w) => json!({ "weight": expr_from(w), "to": to }),
                        None => json!({ "cond": expr_from(b.get("cond").unwrap_or(&json!(true))), "to": to }),
                    });
                }
                Json::Array(list)
            }
            "cases" => {
                let mut list = vec![];
                for c in v.as_array().into_iter().flatten() {
                    list.push(json!({ "match": expr_from(c.get("match").unwrap_or(&Json::Null)), "to": resolve_ref(p, c.get("to").unwrap_or(&Json::Null))? }));
                }
                Json::Array(list)
            }
            "commands" => Json::Array(
                v.as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| {
                        let name = c["name"].as_str().unwrap_or("").to_string();
                        let wait = c.get("wait").and_then(|w| w.as_bool()).unwrap_or_else(|| game_event_wait(p, &name));
                        let args: Vec<Json> = c["args"].as_array().into_iter().flatten().map(expr_from).collect();
                        json!({ "name": name, "args": args, "wait": wait })
                    })
                    .collect(),
            ),
            "params" => Json::Array(
                v.as_array()
                    .into_iter()
                    .flatten()
                    .map(|x| if let Some(s) = x.as_str() { json!({ "name": s }) } else { x.clone() })
                    .collect(),
            ),
            _ => v.clone(),
        };
        out.insert(k.clone(), val);
    }
    Ok(out)
}

// ---------------- node factory & ports ----------------

/// Port keys: next, target, else, default, timeout, c:<choiceId>, b:<i>, case:<i>, r:<i>; also "choice:N" (1-based).
fn normalize_port(n: &Json, port: &str) -> R<String> {
    if let Some(num) = port.strip_prefix("choice:") {
        let i: usize = num.parse().map_err(|_| format!("bad port {port}"))?;
        let c = n["choices"].as_array().and_then(|c| c.get(i.wrapping_sub(1))).ok_or_else(|| format!("'{}' has no choice {i}", display_name(n)))?;
        return Ok(format!("c:{}", c["id"].as_str().unwrap_or("")));
    }
    Ok(port.to_string())
}

// ---------------- the edit batch ----------------

#[derive(Default)]
pub struct EditResult {
    pub created: Vec<Json>,
}

/// Applies a batch of operations to the project (all or nothing: the caller keeps the original on error).
pub fn apply(p: &mut Json, ops: &[Json]) -> R<EditResult> {
    let mut res = EditResult::default();
    for (i, op) in ops.iter().enumerate() {
        apply_one(p, op, &mut res).map_err(|e| format!("operation {} ({}): {e}", i + 1, op["op"].as_str().unwrap_or("?")))?;
    }
    finish_refs(p)?;
    Ok(res)
}

fn need<'a>(op: &'a Json, key: &str) -> R<&'a str> {
    op[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| format!("missing '{key}'"))
}

fn apply_one(p: &mut Json, op: &Json, res: &mut EditResult) -> R<()> {
    match op["op"].as_str().unwrap_or("") {
        "create" => {
            let ty = op["type"].as_str().unwrap_or("block");
            let title = op["title"].as_str().unwrap_or("");
            let mut n = make_node(p, ty, title, op["name"].as_str(), false)?;
            let fields: Map<String, Json> = op
                .as_object()
                .unwrap()
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "op" | "type" | "title" | "name" | "after" | "start" | "id"))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            // Push first so later fields (and later operations) can refer to this node by name.
            let id = node_id(&n).to_string();
            nodes_mut(p).push(n.clone());
            let expanded = expand_fields(p, &fields)?;
            for (k, v) in expanded {
                n[k] = v;
            }
            if ty == "event" && n["commands"].as_array().map(|c| c.is_empty()).unwrap_or(true) {
                n["commands"] = json!([{ "name": "", "args": [], "wait": false }]);
            }
            let idx = node_index(p, &id).unwrap();
            p["nodes"][idx] = n.clone();
            if let Some(after) = op.get("after").filter(|a| !a.is_null()) {
                let (anchor, port) = match after {
                    Json::String(s) => (s.clone(), "next".to_string()),
                    o => (o["node"].as_str().unwrap_or("").to_string(), o["port"].as_str().unwrap_or("next").to_string()),
                };
                let aid = resolve(p, &anchor).ok_or_else(|| format!("no node '{anchor}' to add after"))?;
                let aidx = node_index(p, &aid).unwrap();
                let port = normalize_port(&p["nodes"][aidx], &port)?;
                let prev = get_port(&p["nodes"][aidx], &port);
                // Insert between: the new node continues to the old target when it has a single "next".
                if !prev.is_null() && has_next_port(&p["nodes"][idx]) && p["nodes"][idx]["next"].is_null() {
                    p["nodes"][idx]["next"] = prev;
                }
                set_port(&mut p["nodes"][aidx], &port, json!(id))?;
                follow_placement(p, &aid, &id);
            }
            if op["start"].as_bool().unwrap_or(false) || p["start"].is_null() && ty == "block" && op.get("after").is_none() && nodes(p).len() == 1 {
                p["start"] = json!(id);
            }
            let created = p["nodes"][idx].clone();
            res.created.push(json!({ "id": id, "name": created["name"], "type": ty }));
        }
        "update" => {
            let id = resolve(p, need(op, "node")?).ok_or_else(|| format!("no node '{}'", op["node"]))?;
            let set = op["set"].as_object().ok_or("missing 'set' object")?.clone();
            let expanded = expand_fields(p, &set)?;
            let idx = node_index(p, &id).unwrap();
            for (k, v) in expanded {
                if matches!(k.as_str(), "id" | "type") {
                    return Err(format!("'{k}' cannot be changed"));
                }
                if k == "name" {
                    let nm = unique_name(p, &slug(v.as_str().unwrap_or("")), Some(&id));
                    p["nodes"][idx]["name"] = json!(nm);
                    continue;
                }
                if v.is_null() && matches!(k.as_str(), "title" | "note" | "character" | "ui") {
                    if let Some(o) = p["nodes"][idx].as_object_mut() {
                        o.remove(&k);
                    }
                    continue;
                }
                p["nodes"][idx][k] = v;
            }
        }
        "delete" => {
            let id = resolve(p, need(op, "node")?).ok_or_else(|| format!("no node '{}'", op["node"]))?;
            let name = nodes(p).iter().find(|n| node_id(n) == id).and_then(|n| str_field(n, "name").map(str::to_string)).unwrap_or_default();
            nodes_mut(p).retain(|n| node_id(n) != id);
            // Also forward references made earlier in this batch (by name or id).
            clear_refs(p, &HashSet::from([id.clone(), format!("{PENDING}{name}"), format!("{PENDING}{id}")]));
        }
        "connect" | "disconnect" => {
            let from = resolve(p, need(op, "from")?).ok_or_else(|| format!("no node '{}'", op["from"]))?;
            let idx = node_index(p, &from).unwrap();
            let port = normalize_port(&p["nodes"][idx], op["port"].as_str().unwrap_or("next"))?;
            let to = if op["op"] == "connect" { resolve_ref(p, op.get("to").unwrap_or(&Json::Null))? } else { Json::Null };
            set_port(&mut p["nodes"][idx], &port, to)?;
        }
        "add_choice" => {
            let id = resolve(p, need(op, "node")?).ok_or_else(|| format!("no node '{}'", op["node"]))?;
            let c = choice_from(p, op.get("choice").unwrap_or(op))?;
            let idx = node_index(p, &id).unwrap();
            if node_type(&p["nodes"][idx]) != "block" {
                return Err("choices belong to dialogue (block) nodes".into());
            }
            arr_mut(&mut p["nodes"][idx], "choices").push(c);
        }
        "add_line" => {
            let id = resolve(p, need(op, "node")?).ok_or_else(|| format!("no node '{}'", op["node"]))?;
            let l = line_from(p, op.get("line").unwrap_or(&Json::Null));
            let idx = node_index(p, &id).unwrap();
            arr_mut(&mut p["nodes"][idx], "lines").push(l);
        }
        "set_start" => {
            let id = resolve(p, need(op, "node")?).ok_or_else(|| format!("no node '{}'", op["node"]))?;
            p["start"] = json!(id);
        }
        "add_variable" => {
            let name = slug(need(op, "name")?);
            if p["variables"].as_array().into_iter().flatten().any(|v| v["name"] == json!(name)) || p["lists"].as_array().into_iter().flatten().any(|l| l["name"] == json!(name)) {
                return Err(format!("'{name}' already exists"));
            }
            let mut v = json!({ "name": name, "value": value_from(op.get("value").unwrap_or(&json!(0))) });
            if op["const"].as_bool().unwrap_or(false) {
                v["const"] = json!(true);
            }
            if let Some(note) = op["note"].as_str() {
                v["note"] = json!(note);
            }
            if let Some(c) = op["category"].as_str().filter(|c| !c.trim().is_empty()) {
                v["category"] = json!(c.trim());
            }
            if let Some(sc) = op.get("scene").filter(|s| !s.is_null()) {
                v["scene"] = resolve_ref(p, sc)?;
            }
            arr_mut(p, "variables").push(v);
        }
        "update_variable" => {
            let name = need(op, "name")?.to_string();
            let idx = p["variables"].as_array().and_then(|vs| vs.iter().position(|v| v["name"] == json!(name))).ok_or_else(|| format!("no variable '{name}'"))?;
            if let Some(v) = op.get("value") {
                p["variables"][idx]["value"] = value_from(v);
            }
            if let Some(c) = op["const"].as_bool() {
                p["variables"][idx]["const"] = json!(c);
            }
            if let Some(note) = op["note"].as_str() {
                p["variables"][idx]["note"] = json!(note);
            }
            if let Some(c) = op.get("category") {
                match c.as_str().map(str::trim).filter(|c| !c.is_empty()) {
                    Some(c) => p["variables"][idx]["category"] = json!(c),
                    None => {
                        p["variables"][idx].as_object_mut().map(|o| o.remove("category"));
                    }
                }
            }
            if let Some(sc) = op.get("scene") {
                if sc.is_null() || sc.as_str() == Some("") {
                    p["variables"][idx].as_object_mut().map(|o| o.remove("scene"));
                } else {
                    p["variables"][idx]["scene"] = resolve_ref(p, sc)?;
                }
            }
            if let Some(new) = op["rename"].as_str() {
                let new = slug(new);
                rename_variable(p, &name, &new);
                p["variables"][idx]["name"] = json!(new);
            }
        }
        "remove_variable" => {
            let name = need(op, "name")?;
            arr_mut(p, "variables").retain(|v| v["name"] != json!(name));
        }
        "add_list" => {
            let name = slug(need(op, "name")?);
            let items: Vec<String> = op["items"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(slug)).collect();
            let initial: Vec<String> = op["initial"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(slug)).collect();
            let mut l = json!({ "name": name, "items": items, "initial": initial });
            if let Some(c) = op["category"].as_str().filter(|c| !c.trim().is_empty()) {
                l["category"] = json!(c.trim());
            }
            arr_mut(p, "lists").push(l);
        }
        "remove_list" => {
            let name = need(op, "name")?;
            arr_mut(p, "lists").retain(|v| v["name"] != json!(name));
        }
        "add_group" => {
            let id = new_id(p, "g");
            let mut ns = vec![];
            for r in op["nodes"].as_array().into_iter().flatten() {
                ns.push(resolve_ref(p, r)?);
            }
            arr_mut(p, "groups").push(json!({ "id": id, "name": need(op, "name")?, "color": op["color"].as_str().unwrap_or("#8fb8e8"), "nodes": ns }));
        }
        "remove_group" => {
            let name = need(op, "name")?;
            arr_mut(p, "groups").retain(|g| g["name"] != json!(name) && g["id"] != json!(name));
        }
        other => return Err(format!("unknown op '{other}'")),
    }
    Ok(())
}

/// Variable values: tagged values as they are, scalars become tagged ({int}/{float}/{bool}/{str}).
fn value_from(v: &Json) -> Json {
    match v {
        Json::Bool(b) => json!({ "bool": b }),
        Json::Number(n) if n.is_i64() || n.is_u64() => json!({ "int": n }),
        Json::Number(n) => json!({ "float": n }),
        Json::String(s) => json!({ "str": s }),
        Json::Null => json!({ "int": 0 }),
        other => other.clone(),
    }
}

// ---------------- reading ----------------

fn token_text(t: &Json) -> String {
    t.as_array()
        .into_iter()
        .flatten()
        .map(|tok| match tok["t"].as_str() {
            Some("text") => tok["v"].as_str().unwrap_or("").to_string(),
            Some("expr") => match tok["e"]["var"].as_str() {
                Some(v) => format!("{{{v}}}"),
                None => "{…}".into(),
            },
            Some("cond") => format!("[if …: {}]", token_text(&tok["then"])),
            Some("vary") => format!("[{}: {}]", tok["kind"].as_str().unwrap_or(""), tok["items"].as_array().into_iter().flatten().map(token_text).collect::<Vec<_>>().join(" | ")),
            _ => String::new(),
        })
        .collect()
}

/// Every edge into each node (flow, call, include, and node values used by Jump to variable).
fn incoming(p: &Json) -> HashMap<String, Vec<(String, String)>> {
    let mut m: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for n in nodes(p) {
        for e in edges_of(&n) {
            m.entry(e.to.clone()).or_default().push((e.from.clone(), e.port.clone()));
        }
        intertext_core::project::for_each_expr(&n, &mut |e| {
            if let Some(id) = e.get("lit").and_then(|l| l.get("node")).and_then(|v| v.as_str()) {
                m.entry(id.to_string()).or_default().push((node_id(&n).to_string(), "value".into()));
            }
        });
    }
    m
}

/// A compact, readable summary of a node for an LLM.
pub fn describe(p: &Json, n: &Json) -> Json {
    let mut d = n.clone();
    if let Some(lines) = n["lines"].as_array() {
        d["text"] = json!(lines
            .iter()
            .map(|l| {
                let sp = match l["speaker"]["kind"].as_str() {
                    Some("char") => format!("{}: ", l["speaker"]["id"].as_str().unwrap_or("")),
                    Some("var") => format!("${}: ", l["speaker"]["name"].as_str().unwrap_or("")),
                    _ => String::new(),
                };
                format!("{sp}{}", token_text(&l["text"]))
            })
            .collect::<Vec<_>>());
    }
    let inc = incoming(p);
    d["incoming"] = json!(inc.get(node_id(n)).cloned().unwrap_or_default().iter().map(|(f, port)| json!({ "from": f, "port": port })).collect::<Vec<_>>());
    d["outgoing"] = json!(edges_of(n).iter().map(|e| json!({ "port": e.port, "to": e.to })).collect::<Vec<_>>());
    d
}

/// Dialogue scenes: blocks nothing leads into (plus the start node), not character conversations.
pub fn scenes(p: &Json) -> Vec<Json> {
    let inc = incoming(p);
    let start = p["start"].as_str().unwrap_or("");
    let mut out: Vec<Json> = nodes(p)
        .into_iter()
        .filter(|n| node_type(n) == "block" && n.get("character").map(|c| c.is_null() || c == "").unwrap_or(true))
        .filter(|n| node_id(n) == start || !inc.contains_key(node_id(n)))
        .map(|n| {
            let mut s = json!({ "id": node_id(&n), "name": n["name"], "title": display_name(&n), "start": node_id(&n) == start });
            if let Some(t) = n["trigger"].as_str().filter(|t| !t.is_empty()) {
                s["startsOnSignal"] = json!(t);
            }
            s
        })
        .collect();
    out.sort_by_key(|s| !s["start"].as_bool().unwrap_or(false));
    out
}

pub fn overview(p: &Json) -> Json {
    let ns = nodes(p);
    let mut counts: HashMap<String, usize> = HashMap::new();
    for n in &ns {
        *counts.entry(node_type(n).to_string()).or_default() += 1;
    }
    json!({
        "start": p["start"],
        "scenes": scenes(p),
        "characterConversations": p["characters"].as_array().into_iter().flatten().map(|c| {
            let entry = ns.iter().find(|n| n["character"] == c["id"]).map(|n| json!(node_id(n)));
            json!({ "character": c["id"], "displayName": c["displayName"], "entry": entry })
        }).collect::<Vec<_>>(),
        "functions": ns.iter().filter(|n| node_type(n) == "function").map(|n| json!({ "id": node_id(n), "name": n["name"], "params": n["params"] })).collect::<Vec<_>>(),
        "variables": p["variables"],
        "lists": p["lists"],
        "gameFunctions": p["gameFunctions"].as_array().into_iter().flatten().map(|g| json!({ "name": g["name"], "params": g["params"], "returns": g["returns"] })).collect::<Vec<_>>(),
        "gameEvents": p["gameEvents"].as_array().into_iter().flatten().map(|g| json!({
            "name": g["name"], "wait": g["wait"],
            "params": g["params"].as_array().into_iter().flatten().map(|x| json!({ "name": x["name"], "type": x["type"], "kind": x["kind"], "options": x["options"] })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "gameSignals": p["gameSignals"].as_array().into_iter().flatten().map(|g| json!({ "name": g["name"], "doc": g["doc"] })).collect::<Vec<_>>(),
        "gameChoices": p["gameChoices"].as_array().into_iter().flatten().map(|g| json!({ "variable": g["variable"], "options": g["options"] })).collect::<Vec<_>>(),
        "groups": p["groups"].as_array().into_iter().flatten().map(|g| json!({ "name": g["name"], "nodes": g["nodes"] })).collect::<Vec<_>>(),
        "tagTemplates": p["tagTemplates"],
        "nodeCounts": counts,
    })
}

/// Searches everything: nodes (any text inside them), variables, lists, characters, game functions and
/// events, groups and tag templates. Case-insensitive.
pub fn search(p: &Json, query: &str, limit: usize) -> Vec<Json> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let hit = |s: &str| s.to_lowercase().contains(&q);
    let mut out = vec![];
    // Readable text first; ids, links and token plumbing are skipped (node ids are checked separately).
    fn strings(j: &Json, out: &mut Vec<String>) {
        const SKIP: &[&str] = &["ui", "id", "key", "to", "next", "target", "else", "default", "includes", "t", "kind", "type", "op"];
        match j {
            Json::String(s) => out.push(s.clone()),
            Json::Array(a) => a.iter().for_each(|x| strings(x, out)),
            Json::Object(o) => o.iter().filter(|(k, _)| !SKIP.contains(&k.as_str())).for_each(|(_, v)| strings(v, out)),
            _ => {}
        }
    }
    for n in nodes(p) {
        let mut all = vec![display_name(&n)];
        strings(&n, &mut all);
        all.push(node_id(&n).to_string());
        if let Some(m) = all.iter().find(|s| hit(s)) {
            out.push(json!({ "kind": type_label(node_type(&n)), "id": node_id(&n), "label": display_name(&n), "match": m }));
        }
    }
    let named = |key: &str, kind: &str, out: &mut Vec<Json>| {
        for x in p[key].as_array().into_iter().flatten() {
            let mut all = vec![];
            strings(x, &mut all);
            if let Some(m) = all.iter().find(|s| hit(s)) {
                let label = x["displayName"].as_str().or(x["name"].as_str()).or(x["key"].as_str()).unwrap_or("");
                out.push(json!({ "kind": kind, "label": label, "match": m }));
            }
        }
    };
    named("variables", "Variable", &mut out);
    named("lists", "List", &mut out);
    named("characters", "Character", &mut out);
    named("gameFunctions", "Game function", &mut out);
    named("gameEvents", "Game event", &mut out);
    named("gameSignals", "Game signal", &mut out);
    named("groups", "Group", &mut out);
    named("tagTemplates", "Tag", &mut out);
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Json {
        json!({
            "generator": "Intertext", "kind": "project", "version": 1, "start": null, "seq": 1,
            "characters": [ { "id": "tamsin", "displayName": "Tamsin" } ],
            "variables": [ { "name": "trust", "value": { "int": 0 } } ], "lists": [],
            "gameFunctions": [], "gameEvents": [ { "name": "play_sound", "wait": false, "params": [] }, { "name": "wait_seconds", "wait": true, "params": [ { "name": "seconds", "type": "float", "kind": "value", "options": [] } ] } ],
            "tagTemplates": [], "nodes": [], "groups": [], "notes": []
        })
    }

    #[test]
    fn creates_a_scene_with_choices_and_an_event() {
        let mut p = sample();
        let r = apply(&mut p, &[
            json!({ "op": "create", "type": "block", "title": "Market", "name": "market", "lines": ["The market is loud.", "tamsin: Trust is {trust}."], "choices": [ { "text": "Leave", "to": "bye" } ] }),
            json!({ "op": "create", "type": "block", "title": "Bye", "name": "bye", "lines": [ { "speaker": "Tamsin", "text": "See you." } ] }),
            json!({ "op": "create", "type": "event", "title": "Rain", "after": "bye", "commands": [ { "name": "wait_seconds", "args": [1.5] } ] }),
        ]).unwrap();
        assert_eq!(r.created.len(), 3);
        let market = &p["nodes"][0];
        assert_eq!(p["start"], market["id"], "first scene becomes the start");
        assert_eq!(market["lines"][1]["speaker"], json!({ "kind": "char", "id": "tamsin" }));
        assert_eq!(market["lines"][1]["text"][1], json!({ "t": "expr", "e": { "var": "trust" } }));
        let bye = &p["nodes"][1];
        assert_eq!(market["choices"][0]["to"], bye["id"]);
        assert!(market.get("branches").is_none() && market.get("cases").is_none(), "no stray fields: {market}");
        let ev = &p["nodes"][2];
        assert_eq!(bye["next"], ev["id"], "after: inserts the event after 'bye'");
        assert_eq!(ev["commands"][0]["wait"], json!(true), "wait defaults to the C# declaration");
        assert_eq!(ev["commands"][0]["args"][0], json!({ "lit": { "float": 1.5 } }));
        let problems = intertext_core::validate::validate(&p);
        assert!(problems.iter().all(|x| !matches!(x.severity, intertext_core::validate::Severity::Error)), "{problems:?}");
    }

    #[test]
    fn random_and_wait_for_signal_nodes() {
        let mut p = sample();
        p["gameSignals"] = json!([{ "name": "door_opened" }]);
        apply(&mut p, &[
            json!({ "op": "create", "type": "block", "name": "a", "lines": ["A"] }),
            json!({ "op": "create", "type": "random", "name": "r", "after": "a", "noRepeat": true, "branches": [ { "weight": 3, "to": "w" }, { "weight": { "var": "x" }, "to": "a" } ] }),
            json!({ "op": "create", "type": "waitSignal", "name": "w", "signal": "door_opened", "timeout": 5, "timeoutNext": "a" }),
            json!({ "op": "connect", "from": "w", "port": "next", "to": "a" }),
            json!({ "op": "add_variable", "name": "tries", "value": 0, "category": "Shop", "scene": "a" }),
        ]).unwrap();
        fn find(p: &Json, n: &str) -> Json {
            nodes(p).into_iter().find(|x| x["name"] == json!(n)).unwrap()
        }
        let (a, r, w) = (find(&p, "a"), find(&p, "r"), find(&p, "w"));
        assert_eq!(a["next"], r["id"]);
        assert_eq!(r["branches"][0], json!({ "weight": { "lit": { "int": 3 } }, "to": w["id"] }));
        assert_eq!(r["branches"][1]["weight"], json!({ "var": "x" }));
        assert_eq!(w["timeoutNext"], a["id"]);
        assert_eq!(w["next"], a["id"]);
        let v = p["variables"].as_array().unwrap().iter().find(|v| v["name"] == "tries").unwrap().clone();
        assert_eq!(v["category"], json!("Shop"));
        assert_eq!(v["scene"], a["id"]);
        apply(&mut p, &[json!({ "op": "delete", "node": "a" })]).unwrap();
        assert!(find(&p, "w")["timeoutNext"].is_null());
    }

    #[test]
    fn insert_between_keeps_the_old_target() {
        let mut p = sample();
        apply(&mut p, &[
            json!({ "op": "create", "type": "block", "name": "a", "lines": ["A"], "next": null }),
            json!({ "op": "create", "type": "block", "name": "b", "lines": ["B"] }),
            json!({ "op": "connect", "from": "a", "port": "next", "to": "b" }),
            json!({ "op": "create", "type": "event", "name": "ev", "after": "a", "commands": [ { "name": "play_sound", "args": ["res://x.ogg"] } ] }),
        ]).unwrap();
        let id = |n: &str| resolve(&p, n).unwrap();
        let a = &p["nodes"][node_index(&p, &id("a")).unwrap()];
        let ev = &p["nodes"][node_index(&p, &id("ev")).unwrap()];
        assert_eq!(a["next"], json!(id("ev")));
        assert_eq!(ev["next"], json!(id("b")));
    }

    #[test]
    fn delete_clears_references_and_rename_updates_uses() {
        let mut p = sample();
        apply(&mut p, &[
            json!({ "op": "create", "type": "block", "name": "a", "lines": ["{trust}"], "choices": [ { "text": "go", "to": "b" } ] }),
            json!({ "op": "create", "type": "block", "name": "b", "lines": ["B"] }),
            json!({ "op": "create", "type": "set", "name": "s", "ops": [ { "target": "trust", "op": "+=", "value": 1 } ] }),
            json!({ "op": "delete", "node": "b" }),
            json!({ "op": "update_variable", "name": "trust", "rename": "trust_tamsin" }),
        ]).unwrap();
        assert_eq!(p["nodes"][0]["choices"][0]["to"], Json::Null);
        assert_eq!(p["nodes"][0]["lines"][0]["text"][0]["e"]["var"], json!("trust_tamsin"));
        assert_eq!(p["nodes"][1]["ops"][0]["target"], json!("trust_tamsin"));
        assert_eq!(p["variables"][0]["name"], json!("trust_tamsin"));
    }

    #[test]
    fn a_node_added_after_a_moved_one_follows_it() {
        let mut p = sample();
        apply(&mut p, &[json!({ "op": "create", "type": "block", "name": "a", "ui": { "dx": 10, "dy": -900 } })]).unwrap();
        apply(&mut p, &[json!({ "op": "create", "type": "end", "name": "b", "after": "a" })]).unwrap();
        assert_eq!(p["nodes"][1]["ui"], p["nodes"][0]["ui"]);
    }

    #[test]
    fn search_finds_nodes_and_declarations() {
        let mut p = sample();
        apply(&mut p, &[json!({ "op": "create", "type": "block", "name": "harbour", "lines": ["The harbour smells of salt."] })]).unwrap();
        let r = search(&p, "salt", 10);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["kind"], json!("Dialogue"));
        let r = search(&p, "wait_sec", 10);
        assert_eq!(r[0]["kind"], json!("Game event"));
        assert_eq!(search(&p, "tamsin", 10)[0]["kind"], json!("Character"));
    }
}
