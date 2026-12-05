//! Passive checks: a skill notices something without any dice. In the story that is a condition calling
//! the function `passive(skill, difficulty)` and leading to a block whose line starts `[SKILL · Passive]`.
//! The editor builds and keeps both, so neither is written by hand.

use crate::check::{parts, Choice};
use crate::edit::{delete_nodes, follow_placement, make_node, references_to, set_port};
use crate::project::{edges_of, node_id, node_type, nodes, str_field, EdgeKind};
use serde::Serialize;
use serde_json::{json, Value as Json};

#[derive(Serialize, Clone, Debug)]
pub struct Options {
    /// Node id of the `passive` function.
    pub function: String,
    pub skills: Vec<Choice>,
    pub difficulties: Vec<Choice>,
}

/// A line carrying a passive tag.
#[derive(Serialize, Clone, Debug)]
pub struct Passive {
    pub skill: String,
    /// From the condition leading here; None when there is none.
    pub difficulty: Option<String>,
    /// The tag as stored, with the space after it.
    pub prefix: String,
    /// The line without the tag.
    pub text: Json,
    /// Shown only the first time.
    pub once: bool,
}

/// Where a new passive check can go around a block.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Spots {
    pub before: bool,
    pub after: bool,
}

fn list<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    v.get(key).and_then(Json::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn node<'a>(p: &'a Json, id: &str) -> Option<&'a Json> {
    nodes(p).iter().find(|n| node_id(n) == id)
}

fn node_mut<'a>(p: &'a mut Json, id: &str) -> Option<&'a mut Json> {
    p["nodes"].as_array_mut()?.iter_mut().find(|n| node_id(n) == id)
}

/// What a passive check can be made of, or None when the project lacks a part.
pub fn options(p: &Json) -> Option<Options> {
    let function = nodes(p).iter().find(|n| node_type(n) == "function" && str_field(n, "name") == Some("passive") && list(n, "params").len() == 2)?;
    let (skills, difficulties) = parts(p)?;
    Some(Options { function: node_id(function).to_string(), skills, difficulties })
}

/// Splits `[SKILL · Passive] rest` when the skill is one the project knows.
fn read_tag(o: &Options, tokens: &[Json]) -> Option<(Choice, String, Vec<Json>)> {
    let first = tokens.first().filter(|t| str_field(t, "t") == Some("text"))?;
    let v = str_field(first, "v")?;
    let (inside, after) = v.strip_prefix('[')?.split_once(']')?;
    let (skill, kind) = inside.split_once('·')?;
    if !kind.trim().eq_ignore_ascii_case("passive") {
        return None;
    }
    let skill = o.skills.iter().find(|s| s.label.eq_ignore_ascii_case(skill.trim()))?.clone();
    let rest = after.strip_prefix(' ').unwrap_or(after);
    let prefix = v[..v.len() - rest.len()].to_string();
    let mut out = if rest.is_empty() { vec![] } else { vec![json!({ "t": "text", "v": rest })] };
    out.extend(tokens[1..].iter().cloned());
    Some((skill, prefix, out))
}

fn tag(skill: &Choice) -> String {
    format!("[{} · Passive] ", skill.label.to_uppercase())
}

fn seen_once(block: &str) -> Json {
    json!({ "bin": "==", "a": { "visits": block }, "b": { "lit": { "int": 0 } } })
}

fn conjunction(a: Option<Json>, b: Option<Json>) -> Option<Json> {
    match (a, b) {
        (Some(a), Some(b)) => Some(json!({ "bin": "and", "a": a, "b": b })),
        (a, b) => a.or(b),
    }
}

/// `cond` without the parts of its "and" chain that `drop` picks; None when nothing is left.
fn without(cond: &Json, drop: &dyn Fn(&Json) -> bool) -> Option<Json> {
    if drop(cond) {
        None
    } else if cond["bin"] == json!("and") {
        conjunction(without(&cond["a"], drop), without(&cond["b"], drop))
    } else {
        Some(cond.clone())
    }
}

/// The `passive(...)` call among the parts of an "and" chain.
fn call_in<'a>(o: &Options, cond: &'a Json) -> Option<&'a Json> {
    if cond["call"].as_str() == Some(o.function.as_str()) {
        Some(cond)
    } else if cond["bin"] == json!("and") {
        call_in(o, &cond["a"]).or_else(|| call_in(o, &cond["b"]))
    } else {
        None
    }
}

/// The condition branches that check for block `seen`: condition id and branch index.
fn leading(p: &Json, o: &Options, seen: &str) -> Vec<(String, usize)> {
    nodes(p)
        .iter()
        .filter(|n| node_type(n) == "condition")
        .flat_map(|n| {
            list(n, "branches")
                .iter()
                .enumerate()
                .filter(|(_, b)| str_field(b, "to") == Some(seen) && call_in(o, &b["cond"]).is_some())
                .map(move |(i, _)| (node_id(n).to_string(), i))
        })
        .collect()
}

/// The passive tags of a block's lines, by line index.
pub fn passives(p: &Json, block: &str) -> Vec<(usize, Passive)> {
    let Some(o) = options(p) else { return vec![] };
    let Some(n) = node(p, block) else { return vec![] };
    let found = leading(p, &o, block);
    let branch = found.first().and_then(|(c, i)| Some(&node(p, c)?["branches"][*i]["cond"]));
    list(n, "lines")
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let (skill, prefix, text) = read_tag(&o, list(line, "text"))?;
            let difficulty = branch.and_then(|c| call_in(&o, c)).and_then(|c| c["args"][1]["var"].as_str()).map(str::to_string);
            let once = branch.is_some_and(|c| without(c, &|x| *x == seen_once(block)).as_ref() != Some(c));
            Some((i, Passive { skill: skill.name, difficulty, prefix, text: Json::Array(text), once }))
        })
        .collect()
}

/// The arrows (not includes or calls) that lead into `id` from other nodes: node id and port.
fn arrows_into(p: &Json, id: &str) -> Vec<(String, String)> {
    nodes(p)
        .iter()
        .filter(|n| node_id(n) != id)
        .flat_map(|n| edges_of(n))
        .filter(|e| e.to == id && e.kind == EdgeKind::Flow)
        .map(|e| (e.from, e.port))
        .collect()
}

fn redirect(p: &mut Json, arrows: &[(String, String)], to: Option<&str>) -> Result<(), String> {
    for (from, port) in arrows {
        if let Some(n) = node_mut(p, from) {
            set_port(n, port, json!(to))?;
        }
    }
    Ok(())
}

/// Whether the game can enter this block by name, past any arrow.
fn entered_by_name(p: &Json, n: &Json) -> bool {
    p["start"].as_str() == Some(node_id(n)) || ["character", "trigger"].iter().any(|k| str_field(n, k).is_some_and(|v| !v.is_empty()))
}

pub fn spots(p: &Json, block: &str) -> Option<Spots> {
    options(p)?;
    let n = node(p, block).filter(|n| node_type(n) == "block")?;
    let spots = Spots {
        before: !entered_by_name(p, n) && !arrows_into(p, block).is_empty(),
        after: list(n, "choices").is_empty() && list(n, "includes").is_empty(),
    };
    (spots.before || spots.after).then_some(spots)
}

fn condition_title(skill: &Choice, difficulty: &Choice) -> String {
    format!("Passive: {} ({})", skill.label, difficulty.label)
}

fn block_title(skill: &Choice) -> String {
    format!("Passive: {} notices", skill.label)
}

fn call(o: &Options, skill: &str, difficulty: &str) -> Json {
    json!({ "call": o.function, "args": [{ "var": skill }, { "var": difficulty }] })
}

fn defaults(o: &Options) -> (Choice, Choice) {
    let skill = o.skills.iter().find(|s| s.name == "perception").unwrap_or(&o.skills[0]);
    let difficulty = o.difficulties.iter().find(|d| d.name == "DC_MEDIUM").unwrap_or(&o.difficulties[0]);
    (skill.clone(), difficulty.clone())
}

/// A new condition that checks for block `seen` and otherwise goes to `onward`.
fn new_condition(p: &mut Json, o: &Options, seen: &str, skill: &Choice, difficulty: &Choice, onward: Option<&str>) -> Result<String, String> {
    let mut n = make_node(p, "condition", &condition_title(skill, difficulty), None, false)?;
    let cond = conjunction(Some(seen_once(seen)), Some(call(o, &skill.name, &difficulty.name)));
    n["branches"] = json!([{ "cond": cond, "to": seen }]);
    n["else"] = json!(onward);
    let id = node_id(&n).to_string();
    p["nodes"].as_array_mut().ok_or("no nodes")?.push(n);
    Ok(id)
}

/// Builds a passive check right before or right after a block: a condition and the block with the line
/// the skill notices, both going on to the same place. Returns the new block's id.
pub fn add(p: &mut Json, block: &str, before: bool) -> Result<String, String> {
    let o = options(p).ok_or("this project has no passive checks (passive function, Skills, Difficulty)")?;
    let spots = spots(p, block).ok_or("no passive check fits around this block")?;
    if !(if before { spots.before } else { spots.after }) {
        return Err("a passive check cannot go there".into());
    }
    let onward = if before { Some(block.to_string()) } else { node(p, block).and_then(|n| str_field(n, "next")).map(str::to_string) };
    let arrows = arrows_into(p, block);
    let (skill, difficulty) = defaults(&o);
    let mut seen = make_node(p, "block", &block_title(&skill), None, false)?;
    seen["lines"] = json!([{ "speaker": { "kind": "none" }, "text": [{ "t": "text", "v": tag(&skill) }], "tags": [] }]);
    seen["next"] = json!(onward);
    let seen_id = node_id(&seen).to_string();
    p["nodes"].as_array_mut().ok_or("no nodes")?.push(seen);
    let condition = new_condition(p, &o, &seen_id, &skill, &difficulty, onward.as_deref())?;
    if before {
        redirect(p, &arrows, Some(&condition))?;
    } else if let Some(n) = node_mut(p, block) {
        n["next"] = json!(condition);
    }
    follow_placement(p, block, &condition);
    follow_placement(p, block, &seen_id);
    Ok(seen_id)
}

/// Builds the missing condition in front of a block that only has the tag.
pub fn wire(p: &mut Json, block: &str, line: usize) -> Result<(), String> {
    let o = options(p).ok_or("this project has no passive checks")?;
    if !leading(p, &o, block).is_empty() {
        return Ok(());
    }
    let n = node(p, block).ok_or("no such block")?;
    let (skill, _, _) = list(n, "lines").get(line).and_then(|l| read_tag(&o, list(l, "text"))).ok_or("not a passive line")?;
    let onward = str_field(n, "next").map(str::to_string);
    let arrows = arrows_into(p, block);
    let (_, difficulty) = defaults(&o);
    let condition = new_condition(p, &o, block, &skill, &difficulty, onward.as_deref())?;
    redirect(p, &arrows, Some(&condition))?;
    follow_placement(p, block, &condition);
    Ok(())
}

/// Changes skill, difficulty or "only once": the tag and the conditions leading to it together.
pub fn set(p: &mut Json, block: &str, line: usize, skill: &str, difficulty: Option<&str>, once: bool) -> Result<(), String> {
    let o = options(p).ok_or("this project has no passive checks")?;
    let skill = o.skills.iter().find(|s| s.name == skill).cloned().ok_or_else(|| format!("no skill '{skill}'"))?;
    let difficulty = match difficulty {
        Some(d) => Some(o.difficulties.iter().find(|x| x.name == d).cloned().ok_or_else(|| format!("no difficulty '{d}'"))?),
        None => None,
    };
    let n = node(p, block).ok_or("no such block")?;
    let (was, _, rest) = list(n, "lines").get(line).and_then(|l| read_tag(&o, list(l, "text"))).ok_or("not a passive line")?;
    let mut tokens = rest;
    match tokens.first_mut().filter(|t| str_field(t, "t") == Some("text")) {
        Some(first) => first["v"] = json!(format!("{}{}", tag(&skill), str_field(first, "v").unwrap_or_default())),
        None => tokens.insert(0, json!({ "t": "text", "v": tag(&skill) })),
    }
    let found = leading(p, &o, block);
    if let Some(n) = node_mut(p, block) {
        n["lines"][line]["text"] = Json::Array(tokens);
        if str_field(n, "title") == Some(block_title(&was).as_str()) {
            n["title"] = json!(block_title(&skill));
        }
    }
    for (id, i) in found {
        let Some(n) = node_mut(p, &id) else { continue };
        let cond = n["branches"][i]["cond"].clone();
        let Some(old) = call_in(&o, &cond) else { continue };
        let old_difficulty = old["args"][1]["var"].as_str().unwrap_or_default().to_string();
        let now = difficulty.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| old_difficulty.clone());
        let others = without(&cond, &|x| x["call"].as_str() == Some(o.function.as_str()) || *x == seen_once(block));
        let checked = conjunction(once.then(|| seen_once(block)), Some(call(&o, &skill.name, &now)));
        n["branches"][i]["cond"] = conjunction(checked, others).unwrap_or(Json::Null);
        let titled = |d: &str| o.difficulties.iter().find(|x| x.name == d).cloned();
        if let (Some(a), Some(b)) = (titled(&old_difficulty), titled(&now)) {
            if str_field(n, "title") == Some(condition_title(&was, &a).as_str()) {
                n["title"] = json!(condition_title(&skill, &b));
            }
        }
    }
    Ok(())
}

/// Nothing written in the block, nothing added to it.
fn blank(n: &Json) -> bool {
    str_field(n, "note").is_none()
        && list(n, "choices").is_empty()
        && list(n, "includes").is_empty()
        && list(n, "lines").iter().all(|l| list(l, "tags").is_empty() && list(l, "text").iter().all(|t| str_field(t, "v").is_some_and(|v| v.trim().is_empty())))
}

/// Takes a passive check away. A written line stays and is then always shown; an empty block goes, and
/// the story runs past where the check was.
pub fn remove(p: &mut Json, block: &str, line: usize) -> Result<(), String> {
    let o = options(p).ok_or("this project has no passive checks")?;
    let n = node(p, block).ok_or("no such block")?;
    let (_, _, rest) = list(n, "lines").get(line).and_then(|l| read_tag(&o, list(l, "text"))).ok_or("not a passive line")?;
    let found = leading(p, &o, block);
    if let Some(n) = node_mut(p, block) {
        n["lines"][line]["text"] = Json::Array(rest);
    }
    let empty = node(p, block).is_some_and(blank);
    for (id, i) in found {
        let Some(n) = node(p, &id) else { continue };
        let others = without(&n["branches"][i]["cond"], &|x| x["call"].as_str() == Some(o.function.as_str()) || *x == seen_once(block));
        match others {
            // Other demands stay on the branch.
            Some(others) => {
                if let Some(n) = node_mut(p, &id) {
                    n["branches"][i]["cond"] = others;
                }
            }
            None if list(n, "branches").len() == 1 => {
                let onward = if empty { str_field(n, "else").map(str::to_string) } else { Some(block.to_string()) };
                let arrows = arrows_into(p, &id);
                redirect(p, &arrows, onward.as_deref())?;
                if p["start"] == json!(id) {
                    p["start"] = json!(onward);
                }
                delete_nodes(p, &[id]);
            }
            None => {
                if let Some(branches) = node_mut(p, &id).and_then(|n| n["branches"].as_array_mut()) {
                    branches.remove(i);
                }
            }
        }
    }
    if empty && references_to(p, block).is_empty() && p["start"] != json!(block) {
        delete_nodes(p, &[block.to_string()]);
    }
    Ok(())
}
