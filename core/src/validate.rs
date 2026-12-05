//! Project validation. Errors block export to Godot; warnings are shown but do not block.

use crate::project::{character_of, dialogue_scenes, display_name, edges_of, for_each_expr, node_id, node_type, nodes, story_regions, str_field};
use serde::Serialize;
use serde_json::Value as Json;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    pub node: Option<String>,
    pub severity: Severity,
    pub message: String,
}

const BUILTINS: &[&str] =
    &["count", "min", "max", "randomItem", "all", "int", "float", "floor", "ceil", "abs", "minOf", "maxOf", "random", "next", "prev"];

pub fn validate(project: &Json) -> Vec<Problem> {
    let mut out = vec![];
    let err = |out: &mut Vec<Problem>, node: Option<&str>, msg: String| {
        out.push(Problem { node: node.map(str::to_string), severity: Severity::Error, message: msg })
    };
    let warn = |out: &mut Vec<Problem>, node: Option<&str>, msg: String| {
        out.push(Problem { node: node.map(str::to_string), severity: Severity::Warning, message: msg })
    };

    let ns = nodes(project);
    let by_id: HashMap<&str, &Json> = ns.iter().map(|n| (node_id(n), n)).collect();

    // ---- declarations ----
    let mut globals: HashSet<String> = HashSet::new();
    let mut consts: HashSet<String> = HashSet::new();
    let mut list_items: HashSet<String> = HashSet::new();
    // Scene-local variables: name -> scene root id.
    let mut scene_vars: HashMap<String, String> = HashMap::new();
    let scene_ids: HashSet<&str> = dialogue_scenes(project).iter().map(|n| node_id(n)).collect();
    let region_roots: HashSet<&str> =
        nodes(project).iter().filter(|n| scene_ids.contains(node_id(n)) || character_of(n).is_some()).map(|n| node_id(n)).collect();
    for v in project.get("variables").and_then(|v| v.as_array()).into_iter().flatten() {
        let name = str_field(v, "name").unwrap_or_default().to_string();
        if name.is_empty() {
            err(&mut out, None, "A variable has no name".into());
        } else if !globals.insert(name.clone()) {
            err(&mut out, None, format!("Variable '{name}' is declared twice"));
        }
        let is_const = v.get("const").and_then(|c| c.as_bool()).unwrap_or(false);
        if let Some(scene) = str_field(v, "scene").filter(|s| !s.is_empty()) {
            if is_const {
                err(&mut out, None, format!("Constant '{name}' cannot be scene-local"));
            } else if !region_roots.contains(scene) {
                err(&mut out, None, format!("Variable '{name}' belongs to a scene that no longer exists"));
            }
            scene_vars.insert(name.clone(), scene.to_string());
        }
        if is_const {
            consts.insert(name);
        }
    }
    for l in project.get("lists").and_then(|v| v.as_array()).into_iter().flatten() {
        let name = str_field(l, "name").unwrap_or_default().to_string();
        if name.is_empty() {
            err(&mut out, None, "A list has no name".into());
        } else if !globals.insert(name.clone()) {
            err(&mut out, None, format!("'{name}' is declared twice"));
        }
        let items: Vec<String> =
            l["items"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect();
        let mut seen = HashSet::new();
        for i in &items {
            if !seen.insert(i.clone()) {
                err(&mut out, None, format!("List '{name}' has item '{i}' twice"));
            }
            list_items.insert(format!("{name}.{i}"));
        }
        for i in l["initial"].as_array().into_iter().flatten().filter_map(|i| i.as_str()) {
            if !seen.contains(i) {
                err(&mut out, None, format!("List '{name}' starts with unknown item '{i}'"));
            }
        }
    }
    let game_fns: HashSet<String> = project
        .get("gameFunctions")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|g| str_field(g, "name").map(str::to_string))
        .collect();
    // Game events declared in C# ([DialogueEvent]): name -> params (with kind/options for pickers).
    let game_events: HashMap<String, Vec<Json>> = project
        .get("gameEvents")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let name = str_field(g, "name")?.to_string();
            Some((name, g.get("params").and_then(|p| p.as_array()).cloned().unwrap_or_default()))
        })
        .collect();
    // Signals declared in C# ([DialogueSignal]); entries are names or { name, ... }.
    let game_signals: HashSet<String> = project
        .get("gameSignals")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|g| g.as_str().or_else(|| str_field(g, "name")).map(str::to_string))
        .collect();
    let characters: HashSet<String> = project
        .get("characters")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|c| str_field(c, "id").map(str::to_string))
        .collect();

    // Param names anywhere count as locals (scope is dynamic at runtime).
    let mut locals: HashSet<String> = HashSet::new();
    for n in ns {
        for p in n.get("params").and_then(|p| p.as_array()).into_iter().flatten() {
            if let Some(name) = str_field(p, "name") {
                locals.insert(name.to_string());
            }
        }
    }

    // Which region (scene / conversation / function root) each node belongs to.
    let mut region_of: HashMap<String, String> = HashMap::new();
    for (root, members) in story_regions(project) {
        for m in members {
            region_of.insert(m, root.clone());
        }
    }
    let scene_label = |root: &str| by_id.get(root).map(|n| display_name(n)).unwrap_or_else(|| root.to_string());
    let mut triggered: HashMap<String, &str> = HashMap::new();

    // ---- nodes ----
    let mut names: HashMap<String, &str> = HashMap::new();
    let mut ids = HashSet::new();
    for n in ns {
        let id = node_id(n);
        if id.is_empty() {
            err(&mut out, None, "A node has no id".into());
            continue;
        }
        if !ids.insert(id) {
            err(&mut out, Some(id), format!("Duplicate node id {id}"));
        }
        if let Some(name) = str_field(n, "name") {
            if let Some(other) = names.insert(name.to_string(), id) {
                err(&mut out, Some(id), format!("Name '{name}' is also used by another node ({other})"));
            }
        }
        let label = display_name(n);

        for e in edges_of(n) {
            if !by_id.contains_key(e.to.as_str()) {
                err(&mut out, Some(id), format!("'{label}' points to a missing node"));
            }
        }

        match node_type(n) {
            "block" => {
                let choices = n.get("choices").and_then(|c| c.as_array()).cloned().unwrap_or_default();
                let mut choice_ids = HashSet::new();
                for (i, c) in choices.iter().enumerate() {
                    let cid = str_field(c, "id").unwrap_or_default();
                    if cid.is_empty() || !choice_ids.insert(cid.to_string()) {
                        err(&mut out, Some(id), format!("Choice {} in '{label}' has a missing or duplicate id", i + 1));
                    }
                    if c.get("to").map(|t| t.is_null()).unwrap_or(true) {
                        err(&mut out, Some(id), format!("Choice {} in '{label}' is not connected", i + 1));
                    }
                    let fallback = c.get("fallback").and_then(|f| f.as_bool()).unwrap_or(false);
                    let empty = c.get("shown").and_then(|s| s.as_array()).map(|a| a.is_empty()).unwrap_or(true);
                    if !fallback && empty {
                        err(&mut out, Some(id), format!("Choice {} in '{label}' has no text", i + 1));
                    }
                }
                for inc in n.get("includes").and_then(|c| c.as_array()).into_iter().flatten() {
                    let target = inc.as_str().unwrap_or_default();
                    if by_id.get(target).map(|t| node_type(t) != "block").unwrap_or(false) {
                        err(&mut out, Some(id), format!("'{label}' includes choices from a node that is not a block"));
                    }
                }
                for l in n.get("lines").and_then(|c| c.as_array()).into_iter().flatten() {
                    match l.get("speaker").and_then(|s| str_field(s, "kind")) {
                        Some("char") => {
                            let c = l["speaker"]["id"].as_str().unwrap_or_default();
                            if !characters.contains(c) {
                                warn(&mut out, Some(id), format!("'{label}': unknown speaker '{c}'"));
                            }
                        }
                        Some("var") => {
                            let v = l["speaker"]["name"].as_str().unwrap_or_default();
                            if !globals.contains(v) && !locals.contains(v) {
                                err(&mut out, Some(id), format!("'{label}': speaker variable '{v}' is not declared"));
                            }
                        }
                        _ => {}
                    }
                }
                let ends = choices.is_empty()
                    && n.get("includes").and_then(|c| c.as_array()).map(|a| a.is_empty()).unwrap_or(true)
                    && n.get("next").map(|x| x.is_null()).unwrap_or(true);
                if ends && character_of(n).is_none() {
                    warn(&mut out, Some(id), format!("'{label}' ends the dialogue"));
                }
            }
            "set" => {
                for o in n.get("ops").and_then(|c| c.as_array()).into_iter().flatten() {
                    let t = str_field(o, "target").unwrap_or_default();
                    if t.is_empty() {
                        err(&mut out, Some(id), format!("'{label}' sets nothing"));
                    } else if consts.contains(t) {
                        err(&mut out, Some(id), format!("'{label}' changes the constant '{t}'"));
                    } else if !globals.contains(t) && !locals.contains(t) {
                        err(&mut out, Some(id), format!("'{label}' sets undeclared variable '{t}'"));
                    }
                }
            }
            "condition" => {
                for (i, b) in n.get("branches").and_then(|c| c.as_array()).into_iter().flatten().enumerate() {
                    if b.get("to").map(|t| t.is_null()).unwrap_or(true) {
                        err(&mut out, Some(id), format!("Branch {} of '{label}' is not connected", i + 1));
                    }
                }
            }
            "switch" => {
                for (i, c) in n.get("cases").and_then(|c| c.as_array()).into_iter().flatten().enumerate() {
                    if c.get("to").map(|t| t.is_null()).unwrap_or(true) {
                        err(&mut out, Some(id), format!("Case {} of '{label}' is not connected", i + 1));
                    }
                }
            }
            "event" => {
                let commands = n.get("commands").and_then(|c| c.as_array()).cloned().unwrap_or_default();
                if commands.is_empty() {
                    warn(&mut out, Some(id), format!("'{label}' has no commands"));
                }
                for (i, c) in commands.iter().enumerate() {
                    let name = str_field(c, "name").unwrap_or_default();
                    if name.is_empty() {
                        err(&mut out, Some(id), format!("Command {} in '{label}' has no game event", i + 1));
                        continue;
                    }
                    let Some(params) = game_events.get(name) else {
                        err(&mut out, Some(id), format!("'{label}' uses unknown game event '{name}'"));
                        continue;
                    };
                    let args = c.get("args").and_then(|a| a.as_array()).cloned().unwrap_or_default();
                    if args.len() != params.len() {
                        err(&mut out, Some(id), format!("'{name}' in '{label}' needs {} value(s), has {}", params.len(), args.len()));
                    }
                    for (p, a) in params.iter().zip(args.iter()) {
                        let kind = str_field(p, "kind").unwrap_or("value");
                        let Some(lit) = a.get("lit").and_then(|l| l.get("str")).and_then(|v| v.as_str()) else { continue };
                        let options: Vec<&str> = p.get("options").and_then(|o| o.as_array()).into_iter().flatten().filter_map(|o| o.as_str()).collect();
                        let pname = str_field(p, "name").unwrap_or_default();
                        if kind == "asset" && !options.contains(&lit) {
                            err(&mut out, Some(id), format!("'{name}' in '{label}': file {lit} not found ({pname})"));
                        } else if kind == "enum" && !options.contains(&lit) {
                            err(&mut out, Some(id), format!("'{name}' in '{label}': '{lit}' is not a {pname} value"));
                        }
                    }
                }
            }
            "random" => {
                let branches = n.get("branches").and_then(|c| c.as_array()).cloned().unwrap_or_default();
                if branches.is_empty() {
                    err(&mut out, Some(id), format!("'{label}' has no branches"));
                }
                for (i, b) in branches.iter().enumerate() {
                    if b.get("to").map(|t| t.is_null()).unwrap_or(true) {
                        err(&mut out, Some(id), format!("Branch {} of '{label}' is not connected", i + 1));
                    }
                }
            }
            "waitSignal" => {
                let s = str_field(n, "signal").unwrap_or_default();
                if s.is_empty() {
                    err(&mut out, Some(id), format!("'{label}' does not wait for any signal"));
                } else if !game_signals.contains(s) {
                    err(&mut out, Some(id), format!("'{label}' waits for unknown signal '{s}'"));
                }
                match n.get("timeout").and_then(|t| t.as_f64()) {
                    Some(t) if t <= 0.0 => err(&mut out, Some(id), format!("'{label}': the timeout must be more than 0 seconds")),
                    None if str_field(n, "timeoutNext").is_some() => {
                        warn(&mut out, Some(id), format!("'{label}' has a timeout exit but no timeout"))
                    }
                    _ => {}
                }
            }
            "call" => {
                if str_field(n, "target").map(|t| t.is_empty()).unwrap_or(true) {
                    err(&mut out, Some(id), format!("'{label}' does not call anything"));
                }
            }
            "jumpVar" => {
                let v = str_field(n, "var").unwrap_or_default();
                if !globals.contains(v) && !locals.contains(v) {
                    err(&mut out, Some(id), format!("'{label}' jumps to undeclared variable '{v}'"));
                }
            }
            "function" => {
                // Body may only contain logic nodes.
                let mut seen = HashSet::new();
                let mut q: VecDeque<&str> = str_field(n, "next").into_iter().collect();
                while let Some(cur) = q.pop_front() {
                    if !seen.insert(cur) {
                        continue;
                    }
                    let Some(b) = by_id.get(cur) else { continue };
                    let t = node_type(b);
                    if !matches!(t, "set" | "condition" | "switch" | "return") {
                        err(&mut out, Some(node_id(b)), format!("'{}' cannot be used inside function '{label}'", display_name(b)));
                        continue;
                    }
                    for e in edges_of(b) {
                        q.push_back(by_id.get(e.to.as_str()).map(|x| node_id(x)).unwrap_or(""));
                    }
                }
            }
            _ => {}
        }

        // Scenes started by a signal
        if let Some(t) = str_field(n, "trigger").filter(|t| !t.is_empty()) {
            if !scene_ids.contains(id) {
                err(&mut out, Some(id), format!("'{label}' is not a dialogue scene, so a signal cannot start it"));
            } else if !game_signals.contains(t) {
                err(&mut out, Some(id), format!("'{label}' starts on unknown signal '{t}'"));
            } else if let Some(other) = triggered.insert(t.to_string(), id) {
                err(&mut out, Some(id), format!("Signal '{t}' starts two scenes ('{}' and '{label}')", scene_label(other)));
            }
        }

        // Scene-local variables are only usable inside their scene.
        let here = region_of.get(id).map(String::as_str);
        let check_scope = |out: &mut Vec<Problem>, v: &str| {
            if let Some(scene) = scene_vars.get(v) {
                if here != Some(scene.as_str()) && !locals.contains(v) {
                    out.push(Problem {
                        node: Some(id.to_string()),
                        severity: Severity::Error,
                        message: format!("'{label}' uses '{v}', which only exists inside '{}'", scene_label(scene)),
                    });
                }
            }
        };
        for o in n.get("ops").and_then(|c| c.as_array()).into_iter().flatten() {
            check_scope(&mut out, str_field(o, "target").unwrap_or_default());
        }
        for l in n.get("lines").and_then(|c| c.as_array()).into_iter().flatten() {
            if l.get("speaker").and_then(|s| str_field(s, "kind")) == Some("var") {
                check_scope(&mut out, l["speaker"]["name"].as_str().unwrap_or_default());
            }
        }
        if node_type(n) == "jumpVar" {
            check_scope(&mut out, str_field(n, "var").unwrap_or_default());
        }
        let mut used = vec![];
        for_each_expr(n, &mut |e| {
            if let Some(v) = str_field(e, "var") {
                used.push(v.to_string());
            }
        });
        used.dedup();
        for v in used {
            check_scope(&mut out, &v);
        }

        // Expressions
        let mut expr_problems = vec![];
        for_each_expr(n, &mut |e| {
            if let Some(v) = str_field(e, "var") {
                if !globals.contains(v) && !locals.contains(v) {
                    expr_problems.push(format!("'{label}' uses undeclared variable '{v}'"));
                }
            }
            if let Some(f) = str_field(e, "fn") {
                if !BUILTINS.contains(&f) {
                    expr_problems.push(format!("'{label}' uses unknown function '{f}'"));
                }
            }
            if let Some(f) = str_field(e, "call") {
                if by_id.get(f).map(|x| node_type(x) != "function").unwrap_or(true) {
                    expr_problems.push(format!("'{label}' calls a missing function"));
                }
            }
            if let Some(g) = str_field(e, "gcall") {
                if !game_fns.contains(g) {
                    expr_problems.push(format!("'{label}' calls unknown game function '{g}'"));
                }
            }
            if let Some(s) = str_field(e, "signalCount") {
                if !game_signals.contains(s) {
                    expr_problems.push(format!("'{label}' counts unknown signal '{s}'"));
                }
            }
            for k in ["visits", "turnsSince"] {
                if let Some(t) = str_field(e, k) {
                    if !by_id.contains_key(t) {
                        expr_problems.push(format!("'{label}' counts visits of a missing node"));
                    }
                }
            }
            if let Some(lit) = e.get("lit").and_then(|l| l.get("list")).and_then(|l| l.as_array()) {
                for item in lit.iter().filter_map(|i| i.as_str()) {
                    if !list_items.contains(item) {
                        expr_problems.push(format!("'{label}' uses unknown list item '{item}'"));
                    }
                }
            }
        });
        for p in expr_problems {
            err(&mut out, Some(id), p);
        }
    }

    // ---- start / reachability ----
    let start = str_field(project, "start");
    match start {
        Some(s) if !by_id.contains_key(s) => err(&mut out, None, "The start node is missing".into()),
        _ => {}
    }
    let mut roots: Vec<&str> = start.into_iter().collect();
    // Dialogue scenes the game can start by name: blocks nothing leads into (no arrow, no node value).
    let mut has_incoming: HashSet<String> = HashSet::new();
    for n in ns {
        for e in edges_of(n) {
            has_incoming.insert(e.to.clone());
        }
        for_each_expr(n, &mut |e| {
            if let Some(id) = e.get("lit").and_then(|l| l.get("node")).and_then(|v| v.as_str()) {
                has_incoming.insert(id.to_string());
            }
        });
    }
    for n in ns {
        let scene = node_type(n) == "block" && !has_incoming.contains(node_id(n));
        if character_of(n).is_some() || node_type(n) == "function" || scene {
            roots.push(node_id(n));
        }
    }
    let mut reached: HashSet<&str> = HashSet::new();
    let mut q: VecDeque<&str> = roots.into_iter().collect();
    while let Some(cur) = q.pop_front() {
        if !reached.insert(cur) {
            continue;
        }
        if let Some(n) = by_id.get(cur) {
            for e in edges_of(n) {
                if let Some(t) = by_id.get(e.to.as_str()) {
                    q.push_back(node_id(t));
                }
            }
            // nodes referenced from expressions (functions) and variables holding nodes
            for_each_expr(n, &mut |e| {
                if let Some(f) = str_field(e, "call") {
                    if let Some(t) = by_id.get(f) {
                        q.push_back(node_id(t));
                    }
                }
                if let Some(id) = e.get("lit").and_then(|l| l.get("node")).and_then(|x| x.as_str()) {
                    if let Some(t) = by_id.get(id) {
                        q.push_back(node_id(t));
                    }
                }
            });
        }
    }
    for v in project.get("variables").and_then(|v| v.as_array()).into_iter().flatten() {
        if let Some(id) = v.get("value").and_then(|x| x.get("node")).and_then(|x| x.as_str()) {
            if let Some(t) = by_id.get(id) {
                // A node stored in a variable is reachable through jumps.
                let mut q2: VecDeque<&str> = VecDeque::from([node_id(t)]);
                while let Some(cur) = q2.pop_front() {
                    if !reached.insert(cur) {
                        continue;
                    }
                    if let Some(n) = by_id.get(cur) {
                        for e in edges_of(n) {
                            if let Some(t) = by_id.get(e.to.as_str()) {
                                q2.push_back(node_id(t));
                            }
                        }
                    }
                }
            }
        }
    }
    for n in ns {
        let id = node_id(n);
        if !reached.contains(id) {
            warn(&mut out, Some(id), format!("'{}' can never be reached", display_name(n)));
        }
    }
    out
}

pub fn has_errors(problems: &[Problem]) -> bool {
    problems.iter().any(|p| p.severity == Severity::Error)
}
