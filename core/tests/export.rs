//! Project → export → runtime round trip, file mapping and validation.

use intertext_core::export::{assign_files, bundle, export, is_intertext_file};
use intertext_core::validate::{has_errors, validate, Severity};
use intertext_core::{Database, Event, Runner};
use serde_json::{json, Value as Json};
use std::sync::Arc;

fn text(s: &str) -> Json {
    json!([{ "t": "text", "v": s }])
}

fn sample() -> Json {
    json!({
        "generator": "Intertext", "kind": "project", "version": 1,
        "start": "n_hub",
        "characters": [ { "id": "mira", "displayName": "Mira", "isMain": true, "color": [0.86, 0.62, 0.36, 1.0] } ],
        "variables": [ { "name": "trust", "value": { "int": 0 } }, { "name": "DIFFICULTY", "value": { "int": 8 }, "const": true } ],
        "lists": [ { "name": "bag", "items": ["key", "lantern"], "initial": ["lantern"] } ],
        "gameFunctions": [ { "name": "roll_2d6", "params": [], "returns": "int" } ],
        "tagTemplates": [],
        "nodes": [
            { "id": "n_hub", "name": "hub", "title": "Hub", "type": "block", "ui": { "dx": 40, "dy": 12 },
              "lines": [ { "text": text("Who will you talk to?") } ],
              "choices": [
                { "id": "c1", "shown": text("Mira"), "sticky": true, "to": "n_call" },
                { "id": "c2", "shown": text("Leave"), "sticky": true, "to": "n_end" } ] },
            { "id": "n_call", "name": "call_mira", "type": "call", "target": "n_bas", "next": "n_hub" },
            { "id": "n_bas", "name": "mira", "title": "Mira", "type": "block", "character": "mira",
              "lines": [ { "speaker": { "kind": "char", "id": "mira" }, "text": text("You're late.") } ],
              "choices": [ { "id": "c1", "shown": text("I'm sorry."), "to": "n_bas_set" } ] },
            { "id": "n_bas_set", "name": "mira_trust", "type": "set", "next": "n_bas_ret",
              "ops": [ { "target": "trust", "op": "+=", "value": { "lit": { "int": 1 } } } ] },
            { "id": "n_bas_ret", "name": "mira_ret", "type": "return" },
            { "id": "n_end", "name": "finish", "type": "end" },
            { "id": "fn_x", "name": "double", "type": "function", "params": [ { "name": "x" } ], "next": "fn_x_r" },
            { "id": "fn_x_r", "name": "double_r", "type": "return", "value": { "bin": "*", "a": { "var": "x" }, "b": { "lit": { "int": 2 } } } }
        ],
        "groups": [], "notes": []
    })
}

#[test]
fn files_are_assigned_automatically() {
    let owners = assign_files(&sample());
    assert_eq!(owners["n_hub"], "main.json");
    assert_eq!(owners["n_call"], "main.json");
    assert_eq!(owners["n_end"], "main.json");
    assert_eq!(owners["n_bas"], "characters/mira.json");
    assert_eq!(owners["n_bas_set"], "characters/mira.json");
    assert_eq!(owners["n_bas_ret"], "characters/mira.json");
    assert_eq!(owners["fn_x"], "functions.json");
    assert_eq!(owners["fn_x_r"], "functions.json");
}

#[test]
fn export_writes_signed_runtime_files() {
    let files = export(&sample());
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "dialogues/manifest.json",
            "dialogues/main.json",
            "dialogues/characters/mira.json",
            "dialogues/functions.json",
            "scripts/dialogue/generated/DialogueVars.cs"
        ]
    );
    for f in &files {
        assert!(is_intertext_file(&f.path, &f.content), "{} not signed", f.path);
        assert!(!f.content.contains("\"title\""), "editor field leaked into {}", f.path);
        assert!(!f.content.contains("\"ui\""), "manual position leaked into {}", f.path);
    }
    let manifest: Json = serde_json::from_str(&files[0].content).unwrap();
    assert_eq!(manifest["files"], json!(["main.json", "characters/mira.json", "functions.json"]));
    let vars = &files[4].content;
    assert!(vars.contains("public static long Trust { get => S.GetInt(\"trust\"); set => S.SetInt(\"trust\", value); }"));
    assert!(vars.contains("public const long Difficulty = 8;"));
    assert!(vars.contains("public const string Key = \"bag.key\";"));
    assert!(!is_intertext_file("dialogues/characters/mira.ink", "=== mira ===\n->->"));
    assert!(!is_intertext_file("dialogues/main.json", r#"{ "generator": "other" }"#));
}

#[test]
fn exported_bundle_plays() {
    let db = Arc::new(Database::from_bundle(&bundle(&sample())).unwrap());
    let mut r = Runner::new(db, 1);
    assert!(r.start(None));
    let mut log = vec![];
    for pick in [0usize, 0, 1] {
        loop {
            match r.continue_story() {
                Event::Line { text, .. } => log.push(text),
                Event::Trace { .. } | Event::Paused { .. } => unreachable!("the debugger is off"),
                Event::WaitSignal { .. } => {
                    r.timeout();
                }
                Event::Game { wait, .. } => {
                    if wait {
                        r.resume();
                    }
                }
                Event::Choices { .. } => {
                    r.choose(pick);
                    break;
                }
                Event::End { error } => {
                    assert!(error.is_none(), "{error:?}");
                    break;
                }
            }
        }
    }
    assert!(matches!(r.continue_story(), Event::End { error: None }));
    assert_eq!(log, vec!["Who will you talk to?", "You're late.", "Who will you talk to?"]);
    assert_eq!(r.globals["trust"], intertext_core::Value::Int(1));
}

#[test]
fn validation_finds_problems() {
    let ok = validate(&sample());
    assert!(!has_errors(&ok), "{ok:?}");

    let mut bad = sample();
    bad["nodes"][0]["choices"][1]["to"] = Json::Null;
    bad["nodes"][3]["ops"][0]["target"] = json!("missing");
    bad["nodes"][2]["lines"][0]["text"] = json!([{ "t": "expr", "e": { "var": "unheard_of" } }]);
    bad["nodes"].as_array_mut().unwrap().push(json!({ "id": "n_lost", "name": "lost", "type": "end" }));
    let p = validate(&bad);
    let errors: Vec<&str> = p.iter().filter(|x| x.severity == Severity::Error).map(|x| x.message.as_str()).collect();
    assert!(errors.iter().any(|m| m.contains("Choice 2") && m.contains("not connected")), "{errors:?}");
    assert!(errors.iter().any(|m| m.contains("undeclared variable 'missing'")), "{errors:?}");
    assert!(errors.iter().any(|m| m.contains("undeclared variable 'unheard_of'")), "{errors:?}");
    assert!(p.iter().any(|x| x.severity == Severity::Warning && x.message.contains("never be reached")));
}
