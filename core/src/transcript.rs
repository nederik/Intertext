//! Conformance transcript runner (shared format with the C# test runner).

use crate::db::Database;
use crate::runner::{Event, Mock, Runner};
use crate::value::Value;
use serde_json::Value as Json;
use std::collections::VecDeque;
use std::sync::Arc;

/// Runs a conformance case: `bundle` is the bundle JSON, `run` is run.json.
/// run.json: `{ seed, start, picks, signals, gameFunctions }`, or `{ seed, gameFunctions, runs: [{ start,
/// picks, signals }] }` to start several times in one runner (each run is logged as `START <start>`).
pub fn run_case(bundle: &str, run: &str) -> Result<String, String> {
    let db = Arc::new(Database::from_bundle_str(bundle)?);
    let run: Json = serde_json::from_str(run).map_err(|e| e.to_string())?;
    let seed = run["seed"].as_u64().unwrap_or(0);

    let mut runner = Runner::new(db.clone(), seed);
    if let Some(gf) = run.get("gameFunctions").and_then(|g| g.as_object()) {
        for (k, v) in gf {
            runner.mocks.insert(k.clone(), Mock::Fixed(Value::from_json(v)?));
        }
    }
    let mut log: Vec<String> = vec![];
    match run.get("runs").and_then(|r| r.as_array()) {
        Some(runs) => {
            for r in runs {
                log.push(format!("START {}", r["start"].as_str().unwrap_or_default()));
                if !one_run(&mut runner, &db, r, &mut log) {
                    break;
                }
            }
        }
        None => {
            one_run(&mut runner, &db, &run, &mut log);
        }
    }
    Ok(log.join("\n"))
}

/// Plays one start until the end (or until picks/signals run out). Returns false if the start failed.
fn one_run(runner: &mut Runner, db: &Database, r: &Json, log: &mut Vec<String>) -> bool {
    let start = r["start"].as_str().unwrap_or_default().to_string();
    let mut picks: VecDeque<usize> = r["picks"].as_array().into_iter().flatten().filter_map(|p| p.as_u64().map(|x| x as usize)).collect();
    let mut signals: VecDeque<String> = r["signals"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
    if !runner.start(Some(&start)) {
        log.push(format!("ERROR unknown node {start}"));
        return false;
    }
    for _ in 0..10000 {
        match runner.continue_story() {
            Event::Line { speaker, text, tags, .. } => {
                let tags = if tags.is_empty() {
                    String::new()
                } else {
                    format!("|{}", tags.iter().map(|t| format!("{}:{}", t.key, t.value)).collect::<Vec<_>>().join(","))
                };
                log.push(format!("LINE {speaker}|{text}{tags}"));
            }
            Event::Choices { options, .. } => {
                log.push(format!("CHOICES {}", options.iter().map(|o| o.text.as_str()).collect::<Vec<_>>().join("|")));
                match picks.pop_front() {
                    None => {
                        log.push("END".into());
                        return true;
                    }
                    Some(p) => {
                        log.push(format!("PICK {p}"));
                        runner.choose(p);
                    }
                }
            }
            Event::Game { name, args, wait, .. } => {
                log.push(format!("EVENT {name}|{}{}", args.join(","), if wait { "|wait" } else { "" }));
                if wait {
                    log.push("RESUME".into());
                    runner.resume();
                }
            }
            Event::WaitSignal { signal, timeout, .. } => {
                log.push(format!("WAIT {signal}|{}", timeout.map(|t| db.format(&Value::Float(t))).unwrap_or_default()));
                match signals.pop_front() {
                    None => {
                        log.push("END".into());
                        return true;
                    }
                    Some(s) if s == "timeout" => {
                        log.push("TIMEOUT".into());
                        runner.timeout();
                    }
                    Some(s) => {
                        log.push(format!("SIGNAL {s}"));
                        runner.signal(&s);
                    }
                }
            }
            // The debugger is never switched on here.
            Event::Trace { .. } | Event::Paused { .. } => {}
            Event::End { error } => {
                log.push(match error {
                    None => "END".into(),
                    Some(e) => format!("ERROR {e}"),
                });
                return true;
            }
        }
    }
    log.push("ERROR transcript too long".into());
    true
}
