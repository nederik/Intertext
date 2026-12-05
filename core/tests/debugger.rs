//! The playtest debugger: it pauses and explains, but must never change what the story does.

use intertext_core::{Database, Event, Mock, Runner, Value};
use serde_json::{json, Value as Json};
use std::path::PathBuf;
use std::sync::Arc;

fn story() -> Json {
    json!({
        "manifest": { "generator": "Intertext", "schema": 1, "start": "a", "variables": [ { "name": "trust", "value": {"int": 0} } ], "lists": [], "gameFunctions": [], "files": [] },
        "nodes": [
            { "id": "a", "name": "a", "type": "set", "next": "b", "ops": [ { "target": "trust", "op": "+=", "value": {"lit": {"int": 2}} } ] },
            { "id": "b", "name": "b", "type": "condition", "else": "c", "branches": [ { "cond": {"bin": ">=", "a": {"var": "trust"}, "b": {"lit": {"int": 1}}}, "to": "c" } ] },
            { "id": "c", "name": "c", "type": "block", "lines": [ { "text": [ {"t": "text", "v": "Hi."} ] } ], "choices": [ { "id": "x", "shown": [ {"t": "text", "v": "Go"} ], "to": "d" } ] },
            { "id": "d", "name": "d", "type": "end" }
        ]
    })
}

fn runner(bundle: &Json) -> Runner {
    Runner::new(Arc::new(Database::from_bundle(bundle).unwrap()), 1)
}

fn paused(e: Event) -> String {
    match e {
        Event::Paused { node } => node,
        other => panic!("expected a pause, got {other:?}"),
    }
}

fn trace(e: Event) -> String {
    match e {
        Event::Trace { text, .. } => text,
        other => panic!("expected a trace line, got {other:?}"),
    }
}

#[test]
fn breakpoint_step_and_continue() {
    let mut r = runner(&story());
    r.debug.trace = true;
    r.set_breakpoints(["b".to_string()]);
    r.start(None);
    assert_eq!(trace(r.continue_story()), "trust: 0 \u{2192} 2");
    assert_eq!(paused(r.continue_story()), "b");
    assert_eq!(paused(r.continue_story()), "b", "stays paused");
    assert_eq!(r.state.visits.get("b"), None, "pauses before entering the node");
    r.debug_step();
    assert_eq!(trace(r.continue_story()), "branch 1 (trust = 2)");
    assert_eq!(paused(r.continue_story()), "c");
    r.debug_step();
    assert!(matches!(r.continue_story(), Event::Line { .. }));
    assert!(matches!(r.continue_story(), Event::Choices { .. }));
    // Still stepping after the choice; Continue then runs to the end.
    r.choose(0);
    assert_eq!(paused(r.continue_story()), "d");
    r.debug_continue();
    assert!(matches!(r.continue_story(), Event::End { error: None }));
}

#[test]
fn a_breakpoint_hits_again_in_a_loop() {
    let mut b = story();
    b["nodes"][1]["branches"][0]["to"] = json!("a");
    let mut r = runner(&b);
    r.set_breakpoints(["a".to_string()]);
    r.start(None);
    for _ in 0..3 {
        assert_eq!(paused(r.continue_story()), "a");
        r.debug_continue();
    }
}

#[test]
fn removing_the_breakpoint_keeps_the_current_pause() {
    let mut r = runner(&story());
    r.set_breakpoints(["a".to_string()]);
    r.start(None);
    assert_eq!(paused(r.continue_story()), "a");
    r.set_breakpoints([]);
    assert_eq!(paused(r.continue_story()), "a");
    r.debug_continue();
    assert!(matches!(r.continue_story(), Event::Line { .. }));
}

/// Plays a conformance case; with `debug`, traces and pauses before every node.
fn play(bundle: &Json, run: &Json, debug: bool) -> (Vec<String>, u64) {
    let mut r = runner(bundle);
    for (k, v) in run["gameFunctions"].as_object().into_iter().flatten() {
        r.mocks.insert(k.clone(), Mock::Fixed(Value::from_json(v).unwrap()));
    }
    let runs = run["runs"].as_array().cloned().unwrap_or_else(|| vec![run.clone()]);
    let mut log = vec![];
    for one in &runs {
        let mut picks = one["picks"].as_array().cloned().unwrap_or_default().into_iter();
        let mut signals = one["signals"].as_array().cloned().unwrap_or_default().into_iter();
        r.debug.trace = debug;
        r.start(one["start"].as_str());
        if debug {
            r.debug_step();
        }
        for _ in 0..300_000 {
            match r.continue_story() {
                Event::Trace { .. } => {}
                Event::Paused { .. } => r.debug_step(),
                Event::Game { wait, name, args, .. } => {
                    log.push(format!("{name} {args:?} {wait}"));
                    if wait {
                        r.resume();
                    }
                }
                Event::Choices { options, .. } => {
                    log.push(format!("{options:?}"));
                    match picks.next() {
                        Some(p) => r.choose(p.as_u64().unwrap() as usize),
                        None => break,
                    }
                }
                Event::WaitSignal { signal, .. } => {
                    log.push(signal);
                    match signals.next() {
                        Some(s) if s == "timeout" => {
                            r.timeout();
                        }
                        Some(s) => {
                            r.signal(s.as_str().unwrap());
                        }
                        None => break,
                    }
                }
                e @ Event::End { .. } => {
                    log.push(format!("{e:?}"));
                    break;
                }
                e => log.push(format!("{e:?}")),
            }
        }
    }
    (log, r.state.rng)
}

#[test]
fn debugging_never_changes_the_story() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("conformance");
    let mut checked = 0;
    for case in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()) {
        // An endless loop only stops at the per-call step limit, which every pause restarts by design.
        if case.ends_with("08_step_limit") {
            continue;
        }
        let read = |f: &str| serde_json::from_str::<Json>(&std::fs::read_to_string(case.join(f)).unwrap()).unwrap();
        let (bundle, run) = (read("bundle.json"), read("run.json"));
        assert_eq!(play(&bundle, &run, false), play(&bundle, &run, true), "{}", case.display());
        checked += 1;
    }
    assert!(checked >= 12);
}
