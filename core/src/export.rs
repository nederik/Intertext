//! Project → runtime files for the game (paths relative to the Godot project root).
//!
//! File mapping (automatic):
//! - `dialogues/functions.json`: function nodes and their bodies
//! - `dialogues/characters/<id>.json`: nodes reachable only from that character's entry node
//! - `dialogues/main.json`: everything else
//! - `dialogues/manifest.json`: declarations + file list
//! - `scripts/dialogue/generated/DialogueVars.cs` (C# projects) or `dialogue_vars.gd` (GDScript projects):
//!   typed accessors for game code

use crate::csharp;
use crate::project::{character_of, edges_of, node_id, node_type, nodes, str_field, EDITOR_FIELDS};
use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub const DIALOGUES_DIR: &str = "dialogues";
pub const VARS_FILE: &str = "scripts/dialogue/generated/DialogueVars.cs";
/// The GDScript counterpart of `VARS_FILE`.
pub const GD_VARS_FILE: &str = "scripts/dialogue/generated/dialogue_vars.gd";
pub const GENERATOR: &str = "Intertext";

#[derive(Clone, Debug, PartialEq)]
pub struct ExportFile {
    pub path: String,
    pub content: String,
}

fn runtime_node(n: &Json) -> Json {
    let mut m: Map<String, Json> = n.as_object().cloned().unwrap_or_default();
    for f in EDITOR_FIELDS {
        m.remove(*f);
    }
    if !m.contains_key("name") {
        m.insert("name".into(), json!(node_id(n)));
    }
    Json::Object(m)
}

/// Which file (relative to `dialogues/`) each node goes to.
pub fn assign_files(project: &Json) -> HashMap<String, String> {
    let ns = nodes(project);
    let by_id: HashMap<&str, &Json> = ns.iter().map(|n| (node_id(n), n)).collect();
    let mut owner: HashMap<String, String> = HashMap::new();

    // Functions and their bodies.
    for n in ns.iter().filter(|n| node_type(n) == "function") {
        let mut q: VecDeque<&str> = VecDeque::from([node_id(n)]);
        while let Some(cur) = q.pop_front() {
            if owner.contains_key(cur) {
                continue;
            }
            owner.insert(cur.to_string(), "functions.json".into());
            if let Some(b) = by_id.get(cur) {
                for e in edges_of(b) {
                    if let Some(t) = by_id.get(e.to.as_str()) {
                        q.push_back(node_id(t));
                    }
                }
            }
        }
    }

    let entries: HashMap<&str, &str> =
        ns.iter().filter_map(|n| character_of(n).map(|c| (node_id(n), c))).collect();

    // Reach sets: from start (main) and from each character entry, not crossing other entries/functions.
    let reach = |root: &str| -> HashSet<String> {
        let mut seen = HashSet::new();
        let mut q = VecDeque::from([root.to_string()]);
        while let Some(cur) = q.pop_front() {
            if !seen.insert(cur.clone()) {
                continue;
            }
            if let Some(n) = by_id.get(cur.as_str()) {
                for e in edges_of(n) {
                    let t = e.to.as_str();
                    let stop = (entries.contains_key(t) && t != root)
                        || by_id.get(t).map(|x| node_type(x) == "function").unwrap_or(false);
                    if !stop && by_id.contains_key(t) {
                        q.push_back(t.to_string());
                    }
                }
            }
        }
        seen
    };

    let main_reach = str_field(project, "start").map(reach).unwrap_or_default();
    let mut char_reach: Vec<(String, HashSet<String>)> =
        entries.iter().map(|(id, c)| (c.to_string(), reach(id))).collect();
    char_reach.sort_by(|a, b| a.0.cmp(&b.0));

    for n in ns {
        let id = node_id(n);
        if owner.contains_key(id) {
            continue;
        }
        if let Some(c) = entries.get(id) {
            owner.insert(id.to_string(), format!("characters/{c}.json"));
            continue;
        }
        let holders: Vec<&String> = char_reach.iter().filter(|(_, r)| r.contains(id)).map(|(c, _)| c).collect();
        let file = if holders.len() == 1 && !main_reach.contains(id) {
            format!("characters/{}.json", holders[0])
        } else {
            "main.json".to_string()
        };
        owner.insert(id.to_string(), file);
    }
    owner
}

fn manifest(project: &Json, files: &[String]) -> Json {
    let variables: Vec<Json> = project
        .get("variables")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|v| {
            let mut o = json!({ "name": v["name"], "value": v["value"] });
            if v.get("const").and_then(|c| c.as_bool()).unwrap_or(false) {
                o["const"] = json!(true);
            }
            if let Some(scene) = str_field(v, "scene").filter(|s| !s.is_empty()) {
                o["scene"] = json!(scene);
            }
            o
        })
        .collect();
    let lists: Vec<Json> = project
        .get("lists")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|l| json!({ "name": l["name"], "items": l["items"], "initial": l["initial"] }))
        .collect();
    let game_functions: Vec<Json> = project
        .get("gameFunctions")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|g| {
            let mut f = json!({ "name": g["name"], "params": g.get("params").cloned().unwrap_or(json!([])), "returns": g.get("returns").cloned().unwrap_or(json!("int")) });
            with_script(&mut f, g);
            f
        })
        .collect();
    // Name, params, default wait; for GDScript also the script and method the runtime calls, and each
    // parameter's kind (an enum parameter arrives as a member name; the GDScript runtime turns it into the value).
    let game_events: Vec<Json> = project
        .get("gameEvents")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|g| {
            let params: Vec<Json> = g
                .get("params")
                .and_then(|p| p.as_array())
                .into_iter()
                .flatten()
                .map(|p| {
                    let mut q = json!({ "name": p["name"], "type": p["type"] });
                    if p["kind"] == json!("enum") {
                        q["enum"] = p.get("csType").cloned().unwrap_or(Json::Null);
                    }
                    q
                })
                .collect();
            let mut e = json!({ "name": g["name"], "params": params, "wait": g.get("wait").cloned().unwrap_or(json!(false)) });
            with_script(&mut e, g);
            e
        })
        .collect();
    // Signals the game can send ([DialogueSignal]) and the scenes they start (for the host).
    let signals: Vec<Json> = project
        .get("gameSignals")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|g| g.as_str().or_else(|| str_field(g, "name")).map(|n| json!(n)))
        .collect();
    let triggers: Vec<Json> = nodes(project)
        .iter()
        .filter_map(|n| {
            let t = str_field(n, "trigger").filter(|t| !t.is_empty())?;
            Some(json!({ "signal": t, "node": node_id(n) }))
        })
        .collect();
    json!({
        "generator": GENERATOR,
        "schema": crate::db::SCHEMA,
        "start": project.get("start").cloned().unwrap_or(Json::Null),
        "variables": variables,
        "lists": lists,
        "gameFunctions": game_functions,
        "gameEvents": game_events,
        "signals": signals,
        "triggers": triggers,
        "files": files,
    })
}

/// Copies `script` and `method` (GDScript game code) when the declaration has them.
fn with_script(out: &mut Json, decl: &Json) {
    for key in ["script", "method"] {
        if let Some(v) = decl.get(key).filter(|v| v.is_string()) {
            out[key] = v.clone();
        }
    }
}

/// Bundle used by the playtest runtime: `{ manifest, nodes }`.
pub fn bundle(project: &Json) -> Json {
    let ns: Vec<Json> = nodes(project).iter().map(runtime_node).collect();
    json!({ "manifest": manifest(project, &[]), "nodes": ns })
}

fn pretty(j: &Json) -> String {
    let mut s = serde_json::to_string_pretty(j).unwrap_or_default();
    s.push('\n');
    s
}

/// Which typed accessor files to write for game code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Langs {
    pub csharp: bool,
    pub gdscript: bool,
}

/// All files Intertext writes into a C# Godot project.
pub fn export(project: &Json) -> Vec<ExportFile> {
    export_with(project, Langs { csharp: true, gdscript: false })
}

/// All files Intertext writes into the Godot project: the dialogue files and the accessors for `langs`.
pub fn export_with(project: &Json, langs: Langs) -> Vec<ExportFile> {
    let owners = assign_files(project);
    let mut groups: BTreeMap<String, Vec<Json>> = BTreeMap::new();
    groups.entry("main.json".into()).or_default();
    for n in nodes(project) {
        let file = owners.get(node_id(n)).cloned().unwrap_or_else(|| "main.json".into());
        groups.entry(file).or_default().push(runtime_node(n));
    }
    let mut files: Vec<String> = groups.keys().cloned().collect();
    // main first, then characters, then functions — stable and readable.
    files.sort_by_key(|f| (if f == "main.json" { 0 } else if f.starts_with("characters/") { 1 } else { 2 }, f.clone()));

    let mut out = vec![ExportFile { path: format!("{DIALOGUES_DIR}/manifest.json"), content: pretty(&manifest(project, &files)) }];
    for f in &files {
        let mut list = groups.remove(f).unwrap_or_default();
        list.sort_by(|a, b| node_id(a).cmp(node_id(b)));
        out.push(ExportFile {
            path: format!("{DIALOGUES_DIR}/{f}"),
            content: pretty(&json!({ "generator": GENERATOR, "schema": crate::db::SCHEMA, "nodes": list })),
        });
    }
    if langs.csharp {
        out.push(ExportFile { path: VARS_FILE.into(), content: csharp::dialogue_vars(project) });
    }
    if langs.gdscript {
        out.push(ExportFile { path: GD_VARS_FILE.into(), content: crate::gdscript::dialogue_vars(project) });
    }
    out
}

/// True if the file content looks like something Intertext generated.
pub fn is_intertext_file(path: &str, content: &str) -> bool {
    if path.ends_with(".cs") {
        content.contains(csharp::SIGNATURE)
    } else if path.ends_with(".gd") {
        content.contains(crate::gdscript::SIGNATURE)
    } else {
        serde_json::from_str::<Json>(content).ok().and_then(|j| j.get("generator").and_then(|g| g.as_str()).map(|g| g == GENERATOR)).unwrap_or(false)
    }
}
