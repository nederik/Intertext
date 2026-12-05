//! MCP server over stdio (JSON-RPC 2.0, one message per line). Started with `intertext.exe --mcp`.
//!
//! Live mode: a running Intertext window answers (see `control.rs`); edits show on its canvas at once and are
//! one Ctrl+Z each. File mode: no window, so `narrative/story.intertext` of the last opened (or `--root`)
//! Godot project is read and written directly.

use super::control::Live;
use super::ops;
use crate::godot_project;
use crate::play::Session;
use intertext_core::runner::Event;
use intertext_core::validate::{validate, Severity};
use serde_json::{json, Value as Json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

const GUIDE: &str = include_str!("../../../docs/llm-guide.md");
const PROTOCOL: &str = "2025-06-18";

pub fn run(args: &[String]) {
    let root_arg = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)).cloned();
    let server = Server { root_arg };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Json>(&line) else {
            let _ = writeln!(stdout, "{}", json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "parse error" } }));
            let _ = stdout.flush();
            continue;
        };
        // Notifications (no id) get no answer.
        let Some(id) = msg.get("id").cloned() else { continue };
        let method = msg["method"].as_str().unwrap_or("");
        let reply = match server.handle(method, &msg["params"]) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        };
        let _ = writeln!(stdout, "{reply}");
        let _ = stdout.flush();
    }
}

struct Server {
    root_arg: Option<String>,
}

/// Where the project lives for this call.
enum Target {
    Live(Live),
    File(PathBuf),
}

struct Loaded {
    target: Target,
    project: Json,
    version: Json,
    root: String,
}

fn text(v: &Json) -> Json {
    json!({ "content": [ { "type": "text", "text": serde_json::to_string_pretty(v).unwrap_or_default() } ] })
}

fn problems(p: &Json) -> Vec<Json> {
    validate(p)
        .into_iter()
        .map(|x| json!({ "severity": if matches!(x.severity, Severity::Error) { "error" } else { "warning" }, "node": x.node, "message": x.message }))
        .collect()
}

impl Server {
    fn handle(&self, method: &str, params: &Json) -> Result<Json, (i64, String)> {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                "capabilities": { "tools": {}, "resources": {} },
                "serverInfo": { "name": "intertext", "title": "Intertext", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Intertext edits branching dialogue for a Godot game. Call intertext_guide once before editing; use intertext_overview to see the story, intertext_edit to change it, intertext_play to test, intertext_save to send it to Godot (only when the user asks).",
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "resources/list" => Ok(json!({ "resources": [ { "uri": "intertext://guide", "name": "Intertext guide", "mimeType": "text/markdown", "description": "How Intertext stories work and how to edit them through MCP." } ] })),
            "resources/read" => match params["uri"].as_str() {
                Some("intertext://guide") => Ok(json!({ "contents": [ { "uri": "intertext://guide", "mimeType": "text/markdown", "text": GUIDE } ] })),
                _ => Err((-32002, "unknown resource".into())),
            },
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                Ok(match self.call(name, &args) {
                    Ok(v) => v,
                    Err(e) => json!({ "content": [ { "type": "text", "text": e } ], "isError": true }),
                })
            }
            other => Err((-32601, format!("unknown method {other}"))),
        }
    }

    fn load(&self) -> Result<Loaded, String> {
        if let Some(live) = Live::find() {
            let r = live.call("get_project", Json::Null)?;
            return Ok(Loaded { project: r["project"].clone(), version: r["version"].clone(), root: r["root"].as_str().unwrap_or("").to_string(), target: Target::Live(live) });
        }
        let root = self
            .root_arg
            .clone()
            .or_else(|| godot_project::load_settings().last_root)
            .ok_or("No Godot project: open one in Intertext once, or start the server with --root <folder>")?;
        let root = godot_project::check_root(&root)?;
        let opened = godot_project::open_project(&root)?;
        Ok(Loaded { project: opened.project, version: Json::Null, root: root.to_string_lossy().to_string(), target: Target::File(root) })
    }

    /// Writes an edited project: as one undo step in the open window, or into story.intertext.
    fn commit(&self, l: &Loaded, project: &Json, select: Option<&str>) -> Result<(), String> {
        match &l.target {
            Target::Live(live) => {
                let r = live.call("apply_project", json!({ "project": project, "version": l.version, "select": select }))?;
                if r["conflict"].as_bool().unwrap_or(false) {
                    return Err("conflict".into());
                }
                Ok(())
            }
            Target::File(root) => godot_project::write_project_file(root, project),
        }
    }

    fn call(&self, name: &str, a: &Json) -> Result<Json, String> {
        match name {
            "intertext_guide" => Ok(json!({ "content": [ { "type": "text", "text": GUIDE } ] })),
            "intertext_status" => {
                let l = self.load()?;
                let ps = problems(&l.project);
                Ok(text(&json!({
                    "mode": match l.target { Target::Live(_) => "live (Intertext window open: edits appear on its canvas, Ctrl+Z undoes them)", Target::File(_) => "file (Intertext closed: editing narrative/story.intertext directly)" },
                    "project": l.root,
                    "nodes": l.project["nodes"].as_array().map(|n| n.len()).unwrap_or(0),
                    "errors": ps.iter().filter(|p| p["severity"] == "error").count(),
                    "warnings": ps.iter().filter(|p| p["severity"] == "warning").count(),
                })))
            }
            "intertext_overview" => Ok(text(&ops::overview(&self.load()?.project))),
            "intertext_search" => {
                let l = self.load()?;
                let q = a["query"].as_str().ok_or("missing 'query'")?;
                Ok(text(&json!(ops::search(&l.project, q, a["limit"].as_u64().unwrap_or(40) as usize))))
            }
            "intertext_get" => {
                let l = self.load()?;
                let ids: Vec<String> = match &a["nodes"] {
                    Json::Array(v) => v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                    Json::String(s) => vec![s.clone()],
                    _ => return Err("missing 'nodes' (id or name, or a list of them)".into()),
                };
                let mut out = vec![];
                for r in ids {
                    let id = ops::resolve(&l.project, &r).ok_or_else(|| format!("no node with id or name '{r}'"))?;
                    let n = l.project["nodes"].as_array().unwrap().iter().find(|n| n["id"] == json!(id)).unwrap();
                    out.push(ops::describe(&l.project, n));
                }
                Ok(text(&json!(out)))
            }
            "intertext_edit" => {
                let ops_list = a["operations"].as_array().ok_or("missing 'operations' (a list)")?.clone();
                // One retry if the user changed something in the window between read and write.
                for attempt in 0..2 {
                    let l = self.load()?;
                    let mut p = l.project.clone();
                    let res = ops::apply(&mut p, &ops_list)?;
                    let select = res.created.last().and_then(|c| c["id"].as_str()).map(str::to_string);
                    match self.commit(&l, &p, select.as_deref()) {
                        Err(e) if e == "conflict" && attempt == 0 => continue,
                        Err(e) => return Err(e),
                        Ok(()) => {
                            let ps = problems(&p);
                            return Ok(text(&json!({
                                "ok": true,
                                "created": res.created,
                                "errors": ps.iter().filter(|x| x["severity"] == "error").cloned().collect::<Vec<_>>(),
                                "warnings": ps.iter().filter(|x| x["severity"] == "warning").count(),
                                "where": match l.target { Target::Live(_) => "applied in the open Intertext window (Ctrl+Z undoes it)", Target::File(_) => "written to narrative/story.intertext (not yet sent to Godot: use intertext_save)" },
                            })));
                        }
                    }
                }
                Err("the project kept changing in the Intertext window; try again".into())
            }
            "intertext_validate" => Ok(text(&json!(problems(&self.load()?.project)))),
            "intertext_play" => {
                let l = self.load()?;
                let start = a["start"].as_str().map(|s| ops::resolve(&l.project, s).unwrap_or_else(|| s.to_string()));
                let picks: Vec<usize> = a["picks"].as_array().into_iter().flatten().filter_map(|x| x.as_u64().map(|v| v as usize)).collect();
                let signals: Vec<String> = a["signals"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
                Ok(text(&json!(play(&l.project, start.as_deref(), a["seed"].as_u64().unwrap_or(1), &picks, &signals)?)))
            }
            "intertext_save" => {
                let l = self.load()?;
                match &l.target {
                    Target::Live(live) => Ok(text(&live.call("save", Json::Null)?)),
                    Target::File(root) => {
                        let r = godot_project::save(root, l.project.clone(), &[])?;
                        Ok(text(&json!({
                            "saved": r.saved, "sentToGodot": r.exported, "written": r.written, "conflicts": r.conflicts,
                            "errors": r.problems.iter().filter(|p| matches!(p.severity, Severity::Error)).map(|p| p.message.clone()).collect::<Vec<_>>(),
                            "git": r.git.map(|g| json!({ "committed": g.committed, "pushed": g.pushed, "error": g.error, "skipped": g.skipped })),
                        })))
                    }
                }
            }
            other => Err(format!("unknown tool {other}")),
        }
    }
}

/// Plays the story like Intertext's Play panel: picks are 0-based choice indexes, waiting game events resume,
/// Wait for signal nodes take the next of `signals` (a signal name, or "timeout").
fn play(project: &Json, start: Option<&str>, seed: u64, picks: &[usize], signals: &[String]) -> Result<Vec<String>, String> {
    let (mut s, mut step) = Session::start(project, start, seed, None)?;
    let mut out = vec![];
    let mut picks = picks.iter();
    let mut signals = signals.iter();
    for _ in 0..500 {
        for e in &step.events {
            match e {
                Event::Line { speaker, text, .. } => out.push(if speaker.is_empty() { text.clone() } else { format!("{speaker}: {text}") }),
                Event::Game { name, args, wait, .. } => out.push(format!("[game event] {name}({}){}", args.join(", "), if *wait { " (waits)" } else { "" })),
                _ => {}
            }
        }
        if step.ended {
            out.push(match &step.error {
                Some(e) => format!("[error] {e}"),
                None => "[end]".into(),
            });
            break;
        }
        if step.waiting_event.is_some() {
            step = s.resume();
            continue;
        }
        if let Some(Event::WaitSignal { signal, timeout, .. }) = &step.waiting_signal {
            let t = timeout.map(|t| format!(", timeout {t}s")).unwrap_or_default();
            out.push(format!("[waits for signal] {signal}{t}"));
            match signals.next() {
                Some(x) if x == "timeout" => {
                    out.push("[timeout]".into());
                    step = s.timeout();
                }
                Some(x) => {
                    out.push(format!("[signal] {x}"));
                    step = s.signal(x);
                }
                None => {
                    out.push("[stop] waiting for a signal (pass 'signals')".into());
                    break;
                }
            }
            continue;
        }
        if let Some(choices) = &step.choices {
            out.push(format!("[choices] {}", choices.iter().map(|c| format!("{}) {}", c.index, c.text)).collect::<Vec<_>>().join("  ")));
            match picks.next() {
                Some(&i) if i < choices.len() => {
                    out.push(format!("[pick {i}] {}", choices[i].text));
                    step = s.choose(i);
                }
                Some(&i) => {
                    out.push(format!("[stop] pick {i} is not one of the choices"));
                    break;
                }
                None => {
                    out.push("[stop] waiting for a choice (pass more picks)".into());
                    break;
                }
            }
            continue;
        }
        break;
    }
    Ok(out)
}

fn tools() -> Json {
    let node_ref = json!({ "type": "string", "description": "node id or name" });
    json!([
        { "name": "intertext_guide", "description": "Read first: how Intertext stories, nodes, choices, variables and game events work, with examples of intertext_edit operations.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "intertext_status", "description": "Mode (live window or file), project folder, node count, problem count.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "intertext_overview", "description": "The story at a glance: dialogue scenes, character conversations, functions, variables, lists, game functions/events (with allowed values), groups, tags.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "intertext_search", "description": "Search everything (any text in nodes, variables, lists, characters, game functions/events, groups, tags).", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" }, "limit": { "type": "integer" } }, "required": ["query"] } },
        { "name": "intertext_get", "description": "Full JSON of nodes with readable text, incoming and outgoing links.", "inputSchema": { "type": "object", "properties": { "nodes": { "oneOf": [ node_ref, { "type": "array", "items": node_ref } ] } }, "required": ["nodes"] } },
        { "name": "intertext_edit", "description": "Apply a batch of operations atomically (one undo step in the window). Ops: create, update, delete, connect, disconnect, add_choice, add_line, set_start, add_variable, update_variable, remove_variable, add_list, remove_list, add_group, remove_group. See intertext_guide for fields and shorthands. Returns created ids and current errors.", "inputSchema": { "type": "object", "properties": { "operations": { "type": "array", "items": { "type": "object", "properties": { "op": { "type": "string" } }, "required": ["op"] } } }, "required": ["operations"] } },
        { "name": "intertext_validate", "description": "Current problems (errors block sending to Godot).", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "intertext_play", "description": "Playtest: run from the start node (or 'start') with 0-based choice 'picks'; returns the transcript. Game functions use the project's stand-in values; waiting game events continue automatically; Wait for signal nodes take the next of 'signals' (a signal name, or \"timeout\").", "inputSchema": { "type": "object", "properties": { "start": node_ref, "picks": { "type": "array", "items": { "type": "integer" } }, "signals": { "type": "array", "items": { "type": "string" } }, "seed": { "type": "integer" } } } },
        { "name": "intertext_save", "description": "Like Ctrl+S in Intertext: save, export to Godot and commit + push the Intertext files. Only when the user asks for it.", "inputSchema": { "type": "object", "properties": {} } }
    ])
}
