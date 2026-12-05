//! Skill checks on choices. The game reads a `[Skill · Difficulty]` tag at the start of a choice's text
//! (it shows the chance) and the dice themselves are thrown by nodes. The editor keeps both in step, so
//! the tag is never typed by hand. Everything is built from the project's own parts: the story function
//! `check(skill, difficulty)`, the variables in the `Skills` folder, the `DC_…` constants in the
//! `Difficulty` folder and the variables `success`, `last_roll` and `last_total`.

use crate::edit::{delete_nodes, follow_placement, make_node, references_to, set_port, text};
use crate::project::{node_id, node_type, nodes, str_field};
use serde::Serialize;
use serde_json::{json, Value as Json};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Choice {
    /// Variable or constant name.
    pub name: String,
    /// As written in the tag.
    pub label: String,
    pub value: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Options {
    /// Node id of the `check` function.
    pub function: String,
    pub skills: Vec<Choice>,
    pub difficulties: Vec<Choice>,
}

/// The tag of one choice.
#[derive(Serialize, Clone, Debug)]
pub struct Check {
    pub skill: String,
    pub difficulty: String,
    /// The tag as stored, with the space after it.
    pub prefix: String,
    /// The choice's text without the tag.
    pub text: Json,
    /// Whether the nodes that throw the dice for it were found.
    pub wired: bool,
}

struct Chain {
    roll: String,
    result: Option<String>,
    condition: Option<String>,
    skill: String,
    difficulty: String,
}

const NEEDED: [&str; 3] = ["success", "last_roll", "last_total"];
/// How many steps (a question being asked, …) may lie between a choice and its dice.
const REACH: usize = 6;

fn list<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    v.get(key).and_then(Json::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn title_case(name: &str) -> String {
    name.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What a check can be made of, or None when the project lacks a part.
pub fn options(p: &Json) -> Option<Options> {
    let function = nodes(p).iter().find(|n| node_type(n) == "function" && str_field(n, "name") == Some("check") && list(n, "params").len() == 2)?;
    let vars = list(p, "variables");
    if !NEEDED.iter().all(|name| vars.iter().any(|v| str_field(v, "name") == Some(name))) {
        return None;
    }
    let (skills, difficulties) = parts(p)?;
    Some(Options { function: node_id(function).to_string(), skills, difficulties })
}

/// The project's skills and difficulties, or None when either is missing.
pub(crate) fn parts(p: &Json) -> Option<(Vec<Choice>, Vec<Choice>)> {
    let vars = list(p, "variables");
    let folder = |folder: &'static str| vars.iter().filter(move |v| str_field(v, "category") == Some(folder) && v["value"]["int"].is_i64());
    let entry = |v: &Json, label: String| Choice { name: str_field(v, "name").unwrap_or_default().to_string(), label, value: v["value"]["int"].as_i64().unwrap_or(0) };
    let skills: Vec<Choice> = folder("Skills")
        .map(|v| {
            let name = str_field(v, "name").unwrap_or_default();
            // `knowledge_skill` where plain `knowledge` is taken by something else.
            entry(v, title_case(name.strip_suffix("_skill").unwrap_or(name)))
        })
        .collect();
    let mut difficulties: Vec<Choice> = folder("Difficulty")
        .filter_map(|v| str_field(v, "name")?.strip_prefix("DC_").map(|n| entry(v, title_case(n))))
        .collect();
    difficulties.sort_by_key(|d| d.value);
    if skills.is_empty() || difficulties.is_empty() {
        return None;
    }
    Some((skills, difficulties))
}

fn node<'a>(p: &'a Json, id: &str) -> Option<&'a Json> {
    nodes(p).iter().find(|n| node_id(n) == id)
}

fn choice<'a>(p: &'a Json, block: &str, id: &str) -> Option<&'a Json> {
    list(node(p, block)?, "choices").iter().find(|c| str_field(c, "id") == Some(id))
}

/// Splits `[Skill · Difficulty] rest` when both names are ones the project knows.
fn read_tag(o: &Options, shown: &[Json]) -> Option<(Choice, Choice, String, Json)> {
    let first = shown.first().filter(|t| str_field(t, "t") == Some("text"))?;
    let v = str_field(first, "v")?;
    let (inside, after) = v.strip_prefix('[')?.split_once(']')?;
    let (skill, difficulty) = inside.split_once('·')?;
    let find = |list: &[Choice], written: &str| list.iter().find(|c| c.label.eq_ignore_ascii_case(written.trim())).cloned();
    let (skill, difficulty) = (find(&o.skills, skill)?, find(&o.difficulties, difficulty)?);
    let rest = after.strip_prefix(' ').unwrap_or(after);
    let prefix = v[..v.len() - rest.len()].to_string();
    let mut tokens = if rest.is_empty() { vec![] } else { vec![json!({ "t": "text", "v": rest })] };
    tokens.extend(shown[1..].iter().cloned());
    Some((skill, difficulty, prefix, Json::Array(tokens)))
}

fn with_tag(skill: &Choice, difficulty: &Choice, rest: &[Json]) -> Json {
    let mut tag = format!("[{} · {}] ", skill.label, difficulty.label);
    let mut tokens = rest.to_vec();
    match tokens.first_mut().filter(|t| str_field(t, "t") == Some("text")) {
        Some(first) => {
            tag.push_str(str_field(first, "v").unwrap_or_default());
            first["v"] = json!(tag);
        }
        None => tokens.insert(0, json!({ "t": "text", "v": tag })),
    }
    Json::Array(tokens)
}

/// The names of the skill and difficulty a Set node throws the dice with.
fn rolled(o: &Options, n: &Json) -> Option<(String, String)> {
    if node_type(n) != "set" {
        return None;
    }
    list(n, "ops").iter().find_map(|op| {
        let value = &op["value"];
        if value["call"].as_str() != Some(o.function.as_str()) {
            return None;
        }
        Some((value["args"][0]["var"].as_str()?.to_string(), value["args"][1]["var"].as_str()?.to_string()))
    })
}

/// The dice nodes behind a choice leading to `to`.
fn chain(p: &Json, o: &Options, to: Option<&str>) -> Option<Chain> {
    let mut at = node(p, to?)?;
    for _ in 0..REACH {
        if let Some((skill, difficulty)) = rolled(o, at) {
            let next = str_field(at, "next").and_then(|id| node(p, id));
            let result = next.filter(|n| node_type(n) == "block" && list(n, "lines").iter().any(|l| list(l, "text").iter().any(|t| t["e"]["var"] == json!("last_roll"))));
            let after = match result {
                Some(r) => str_field(r, "next").and_then(|id| node(p, id)),
                None => next,
            };
            let condition = after.filter(|n| node_type(n) == "condition" && list(n, "branches").iter().any(|b| b["cond"] == json!({ "var": "success" })));
            return Some(Chain {
                roll: node_id(at).to_string(),
                result: result.map(|n| node_id(n).to_string()),
                condition: condition.map(|n| node_id(n).to_string()),
                skill,
                difficulty,
            });
        }
        // Only a straight road: a menu or a branch ends the search.
        if node_type(at) == "block" && !list(at, "choices").is_empty() {
            return None;
        }
        at = node(p, str_field(at, "next")?)?;
    }
    None
}

/// The checks of a block's choices, by choice id.
pub fn checks(p: &Json, block: &str) -> Vec<(String, Check)> {
    let Some(o) = options(p) else { return vec![] };
    let Some(n) = node(p, block) else { return vec![] };
    list(n, "choices")
        .iter()
        .filter_map(|c| {
            let (skill, difficulty, prefix, text) = read_tag(&o, list(c, "shown"))?;
            let wired = chain(p, &o, str_field(c, "to")).is_some();
            Some((str_field(c, "id")?.to_string(), Check { skill: skill.name, difficulty: difficulty.name, prefix, text, wired }))
        })
        .collect()
}

fn node_mut<'a>(p: &'a mut Json, id: &str) -> Option<&'a mut Json> {
    p["nodes"].as_array_mut()?.iter_mut().find(|n| node_id(n) == id)
}

fn set_choice(p: &mut Json, block: &str, id: &str, key: &str, value: Json) {
    if let Some(c) = node_mut(p, block).and_then(|n| n["choices"].as_array_mut()).and_then(|cs| cs.iter_mut().find(|c| c["id"] == json!(id))) {
        c[key] = value;
    }
}

/// The line the game turns into the dice card.
fn result_line(skill: &Choice, difficulty: &Choice) -> Json {
    let t = |v: String| json!({ "t": "text", "v": v });
    let x = |name: &str| json!({ "t": "expr", "e": { "var": name } });
    let rolled = |n: i64| json!({ "bin": "==", "a": { "var": "last_roll" }, "b": { "lit": { "int": n } } });
    let when = |c: Json, then: &str, other: Json| json!({ "t": "cond", "c": c, "then": [{ "t": "text", "v": then }], "else": [other] });
    let outcome = when(rolled(12), "CRITICAL SUCCESS (double six)", when(rolled(2), "CRITICAL FAILURE (double one)", when(json!({ "var": "success" }), "SUCCESS", t("FAILURE".into()))));
    json!({ "speaker": { "kind": "none" }, "tags": [], "text": [
        t(format!("[{} · {} ", skill.label.to_uppercase(), difficulty.label)), x(&difficulty.name),
        t("] Roll ".into()), x("last_roll"), t(" + ".into()), x(&skill.name), t(" = ".into()), x("last_total"), t(" → ".into()),
        outcome
    ] })
}

/// Rewrites existing dice nodes for another skill or difficulty. Text the writer added stays.
fn retune(p: &mut Json, o: &Options, c: &Chain, skill: &Choice, difficulty: &Choice) {
    let old_skill = o.skills.iter().find(|s| s.name == c.skill).map(|s| s.label.clone());
    let old_difficulty = o.difficulties.iter().find(|d| d.name == c.difficulty).map(|d| d.label.clone());
    let retitle = |n: &mut Json| {
        let Some(mut title) = str_field(n, "title").map(str::to_string) else { return };
        if let Some(old) = &old_skill {
            title = title.replace(old.as_str(), &skill.label);
        }
        if let Some(old) = &old_difficulty {
            title = title.replace(&format!("({old})"), &format!("({})", difficulty.label));
        }
        n["title"] = json!(title);
    };
    if let Some(n) = node_mut(p, &c.roll) {
        for op in n["ops"].as_array_mut().into_iter().flatten() {
            if op["value"]["call"].as_str() == Some(o.function.as_str()) {
                op["value"]["args"] = json!([{ "var": skill.name }, { "var": difficulty.name }]);
            }
        }
        retitle(n);
    }
    if let Some(n) = c.result.as_deref().and_then(|id| node_mut(p, id)) {
        for line in n["lines"].as_array_mut().into_iter().flatten() {
            retune_line(o, line, skill, difficulty);
        }
        retitle(n);
    }
    let Some(condition) = c.condition.as_deref().and_then(|id| node_mut(p, id)) else { return };
    retitle(condition);
    let (success, failure) = ways(condition);
    for (id, what) in [(success, "success"), (failure, "failure")] {
        let Some(n) = id.and_then(|id| node_mut(p, &id)) else { continue };
        if old_skill.as_ref().is_some_and(|old| str_field(n, "title") == Some(format!("{old}: {what}").as_str())) {
            retitle(n);
        }
    }
}

/// The skill and difficulty of a dice result line: `[SKILL · Difficulty {DC}] Roll {last_roll} + {skill} …`.
fn read_dice(o: &Options, line: &Json) -> Option<(Choice, Choice)> {
    let tokens = list(line, "text");
    let head = str_field(tokens.first()?, "v")?;
    if !(head.starts_with('[') && head.contains('·')) || !tokens.iter().any(|t| t["e"]["var"] == json!("last_roll")) {
        return None;
    }
    let difficulty = o.difficulties.iter().find(|d| tokens.get(1).is_some_and(|t| t["e"]["var"] == json!(d.name)))?;
    let skill = tokens.iter().find_map(|t| o.skills.iter().find(|s| t["e"]["var"] == json!(s.name)))?;
    Some((skill.clone(), difficulty.clone()))
}

fn retune_line(o: &Options, line: &mut Json, skill: &Choice, difficulty: &Choice) {
    let Some((was_skill, _)) = read_dice(o, line) else { return };
    let Some(tokens) = line["text"].as_array_mut() else { return };
    tokens[0]["v"] = json!(format!("[{} · {} ", skill.label.to_uppercase(), difficulty.label));
    tokens[1]["e"]["var"] = json!(difficulty.name);
    for t in tokens.iter_mut() {
        if t["e"]["var"] == json!(was_skill.name) {
            t["e"]["var"] = json!(skill.name);
        }
    }
}

/// A dice result line, shown by the editor as a card instead of text.
#[derive(Serialize, Clone, Debug)]
pub struct DiceLine {
    pub skill: String,
    pub difficulty: String,
    /// How the line reads, with the rolled numbers left open.
    pub preview: String,
    /// Whether the dice node leading here was found.
    pub wired: bool,
}

/// The dice node that runs into block `block`.
fn roll_before(p: &Json, o: &Options, block: &str) -> Option<String> {
    nodes(p).iter().find(|n| str_field(n, "next") == Some(block) && rolled(o, n).is_some()).map(|n| node_id(n).to_string())
}

fn preview(line: &Json, skill: &Choice, difficulty: &Choice) -> String {
    list(line, "text")
        .iter()
        .map(|t| match str_field(t, "t") {
            Some("text") => str_field(t, "v").unwrap_or_default().to_string(),
            Some("expr") => match t["e"]["var"].as_str() {
                Some(v) if v == difficulty.name => difficulty.value.to_string(),
                Some(v) if v == skill.name => "‹skill›".into(),
                Some("last_roll") => "‹dice›".into(),
                Some("last_total") => "‹total›".into(),
                Some(v) => format!("{{{v}}}"),
                None => "{…}".into(),
            },
            Some("cond") if t.to_string().contains("\"success\"") => "SUCCESS / FAILURE".into(),
            _ => "{…}".into(),
        })
        .collect()
}

/// The dice result lines of a block, by line index.
pub fn dice_lines(p: &Json, block: &str) -> Vec<(usize, DiceLine)> {
    let Some(o) = options(p) else { return vec![] };
    let Some(n) = node(p, block) else { return vec![] };
    let wired = roll_before(p, &o, block).is_some();
    list(n, "lines")
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let (skill, difficulty) = read_dice(&o, line)?;
            let preview = preview(line, &skill, &difficulty);
            Some((i, DiceLine { skill: skill.name, difficulty: difficulty.name, preview, wired }))
        })
        .collect()
}

/// Changes skill or difficulty from the result card: the roll, the line and the choices' tags together.
pub fn set_dice(p: &mut Json, block: &str, line: usize, skill: &str, difficulty: &str) -> Result<(), String> {
    let o = options(p).ok_or("this project has no skill checks")?;
    let (skill, difficulty) = pick(&o, skill, difficulty)?;
    let n = node(p, block).ok_or("no such block")?;
    let (was_skill, was_difficulty) = list(n, "lines").get(line).and_then(|l| read_dice(&o, l)).ok_or("not a dice result line")?;
    match roll_before(p, &o, block) {
        Some(roll) => {
            let found = chain(p, &o, Some(&roll)).ok_or("no dice")?;
            apply(p, &o, &found, &skill, &difficulty);
        }
        None => {
            let alone = Chain { roll: String::new(), result: Some(block.to_string()), condition: None, skill: was_skill.name, difficulty: was_difficulty.name };
            retune(p, &o, &alone, &skill, &difficulty);
        }
    }
    Ok(())
}

fn pick(o: &Options, skill: &str, difficulty: &str) -> Result<(Choice, Choice), String> {
    let skill = o.skills.iter().find(|s| s.name == skill).cloned().ok_or_else(|| format!("no skill '{skill}'"))?;
    let difficulty = o.difficulties.iter().find(|d| d.name == difficulty).cloned().ok_or_else(|| format!("no difficulty '{difficulty}'"))?;
    Ok((skill, difficulty))
}

/// Retunes dice nodes and the tags of every choice that throws them.
fn apply(p: &mut Json, o: &Options, found: &Chain, skill: &Choice, difficulty: &Choice) {
    for (menu, other, rest) in sharing(p, o, &found.roll) {
        set_choice(p, &menu, &other, "shown", with_tag(skill, difficulty, &rest));
    }
    retune(p, o, found, skill, difficulty);
}

/// Where a "did it pass?" condition leads after success and after failure.
fn ways(condition: &Json) -> (Option<String>, Option<String>) {
    let success = list(condition, "branches").iter().find(|b| b["cond"] == json!({ "var": "success" })).and_then(|b| str_field(b, "to"));
    (success.map(str::to_string), str_field(condition, "else").map(str::to_string))
}

/// Every tagged choice whose road reaches the dice node `roll`: block, choice id, text without the tag.
fn sharing(p: &Json, o: &Options, roll: &str) -> Vec<(String, String, Vec<Json>)> {
    let mut found = vec![];
    for n in nodes(p) {
        for c in list(n, "choices") {
            let Some((_, _, _, rest)) = read_tag(o, list(c, "shown")) else { continue };
            if chain(p, o, str_field(c, "to")).is_some_and(|x| x.roll == roll) {
                found.push((node_id(n).to_string(), str_field(c, "id").unwrap_or_default().to_string(), rest.as_array().cloned().unwrap_or_default()));
            }
        }
    }
    found
}

/// Gives a choice a skill check, or changes the one it has. Without dice nodes they are built: roll →
/// result line → did it pass? Where the choice led becomes the way on after success; an unconnected
/// choice gets a new block for it. Failure gets a new block that returns to the choice's block.
pub fn set_check(p: &mut Json, block: &str, id: &str, skill: &str, difficulty: &str) -> Result<(), String> {
    let o = options(p).ok_or("this project has no skill checks (check function, Skills, Difficulty)")?;
    let (skill, difficulty) = pick(&o, skill, difficulty)?;
    let c = choice(p, block, id).ok_or("no such choice")?;
    let shown = list(c, "shown").to_vec();
    let to = str_field(c, "to").map(str::to_string);
    let rest = read_tag(&o, &shown).map(|(_, _, _, text)| text.as_array().cloned().unwrap_or_default()).unwrap_or(shown);
    let found = chain(p, &o, to.as_deref());
    set_choice(p, block, id, "shown", with_tag(&skill, &difficulty, &rest));
    if let Some(found) = found {
        // Other choices throwing the same dice get the same tag.
        apply(p, &o, &found, &skill, &difficulty);
        return Ok(());
    }

    let mut roll = make_node(p, "set", &format!("{} check ({})", skill.label, difficulty.label), None, false)?;
    let mut result = make_node(p, "block", &format!("{} result", skill.label), None, false)?;
    let mut condition = make_node(p, "condition", &format!("Did {} pass?", skill.label), None, false)?;
    let mut added = vec![];
    let mut outcome = |p: &mut Json, what: &str| -> Result<String, String> {
        let mut n = make_node(p, "block", &format!("{}: {what}", skill.label), None, true)?;
        n["next"] = json!(block);
        let id = node_id(&n).to_string();
        p["nodes"].as_array_mut().ok_or("no nodes")?.push(n);
        added.push(id.clone());
        Ok(id)
    };
    let success = match to.as_deref() {
        Some("@back") => block.to_string(),
        Some(target) => target.to_string(),
        None => outcome(p, "success")?,
    };
    let failure = outcome(p, "failure")?;
    roll["ops"] = json!([{ "target": "success", "op": "=", "value": { "call": o.function, "args": [{ "var": skill.name }, { "var": difficulty.name }] } }]);
    roll["next"] = result["id"].clone();
    result["lines"] = json!([result_line(&skill, &difficulty)]);
    result["next"] = condition["id"].clone();
    condition["branches"] = json!([{ "cond": { "var": "success" }, "to": success }]);
    condition["else"] = json!(failure);
    let head = node_id(&roll).to_string();
    for n in [roll, result, condition] {
        added.push(node_id(&n).to_string());
        p["nodes"].as_array_mut().ok_or("no nodes")?.push(n);
    }
    set_choice(p, block, id, "to", json!(head));
    for new in added {
        follow_placement(p, block, &new);
    }
    Ok(())
}

/// A block that is still as `set_check` made it for this way: its title, back to the menu, nothing written.
fn untouched(n: &Json, menu: &str, what: &str) -> bool {
    let blank = |l: &Json| list(l, "tags").is_empty() && list(l, "text").iter().all(|t| str_field(t, "v") == Some(""));
    node_type(n) == "block"
        && str_field(n, "title").is_some_and(|t| t.ends_with(&format!(": {what}")))
        && str_field(n, "next") == Some(menu)
        && str_field(n, "note").is_none()
        && list(n, "choices").is_empty()
        && list(n, "includes").is_empty()
        && list(n, "lines").iter().all(blank)
}

/// Whether any node outside `group` leads to node `id`.
fn used_outside(p: &Json, id: &str, group: &[String]) -> bool {
    references_to(p, id).iter().any(|r| !group.contains(r))
}

/// Takes a choice's check away: the tag, and the dice nodes nothing else uses. The choice then leads
/// where success led (nowhere, if that was a still empty block); blocks with writing in them stay.
pub fn remove_check(p: &mut Json, block: &str, id: &str) -> Result<(), String> {
    let o = options(p).ok_or("this project has no skill checks")?;
    let c = choice(p, block, id).ok_or("no such choice")?;
    let Some((_, _, _, rest)) = read_tag(&o, list(c, "shown")) else { return Ok(()) };
    let to = str_field(c, "to").map(str::to_string);
    let found = chain(p, &o, to.as_deref());
    set_choice(p, block, id, "shown", if rest.as_array().is_some_and(Vec::is_empty) { text("") } else { rest });
    let Some(found) = found else { return Ok(()) };
    let Some(condition) = found.condition.as_deref().and_then(|id| node(p, id)) else { return Ok(()) };
    let (success, failure) = ways(condition);
    let mut gone: Vec<String> = [Some(found.roll.clone()), found.result.clone(), found.condition.clone()].into_iter().flatten().collect();
    // A success block made for an unconnected choice goes, and the choice is unconnected again.
    let mut onward = success.clone();
    if let Some(n) = success.as_deref().and_then(|s| node(p, s)).filter(|n| untouched(n, block, "success")) {
        gone.push(node_id(n).to_string());
        onward = None;
    }
    if let Some(n) = failure.as_deref().and_then(|f| node(p, f)).filter(|n| untouched(n, block, "failure")) {
        gone.push(node_id(n).to_string());
    }
    let onward = onward.map(|t| if t == block { "@back".to_string() } else { t });
    // Whatever led into the dice (the choice, or a step after it) now leads onward.
    if to.as_deref() == Some(found.roll.as_str()) {
        set_choice(p, block, id, "to", json!(onward));
    } else {
        let before = nodes(p).iter().find(|n| str_field(n, "next") == Some(found.roll.as_str())).map(|n| node_id(n).to_string());
        if let Some(n) = before.and_then(|b| node_mut(p, &b)) {
            set_port(n, "next", json!(onward.filter(|t| t != "@back").or_else(|| Some(block.to_string()))))?;
        }
    }
    // A dice node something else also leads to stays.
    let all = gone.clone();
    gone.retain(|g| !used_outside(p, g, &all));
    delete_nodes(p, &gone);
    Ok(())
}
