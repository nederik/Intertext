//! Validates an .intertext project and plays it in the terminal with scripted picks.
//! cargo run -p intertext-core --example play_project -- <project.intertext> [seed] [picks e.g. 0,1,0] [dice e.g. 7]
//! Without `dice`, game functions use their project mock.

use intertext_core::runner::{Event, Mock, Runner};
use intertext_core::validate::{validate, Severity};
use intertext_core::{Database, Value};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).expect("project path");
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut picks: std::collections::VecDeque<usize> =
        args.get(3).map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect()).unwrap_or_default();
    let dice: Option<i64> = args.get(4).and_then(|s| s.parse().ok());

    let project: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let problems = validate(&project);
    for p in &problems {
        let sev = if matches!(p.severity, Severity::Error) { "ERROR" } else { "warn " };
        println!("{sev} [{}] {}", p.node.clone().unwrap_or_default(), p.message);
    }
    println!("--- {} problems ({} errors)", problems.len(), problems.iter().filter(|p| matches!(p.severity, Severity::Error)).count());

    let bundle = intertext_core::export::bundle(&project);
    let db = Arc::new(Database::from_bundle(&bundle).expect("bundle"));
    let mut r = Runner::new(db, seed);
    r.mocks.insert("roll_2d6".into(), match dice {
        Some(d) => Mock::Fixed(Value::Int(d)),
        None => Mock::Range(2, 12),
    });
    r.start(None);
    for _ in 0..5000 {
        match r.continue_story() {
            Event::Line { speaker, text, .. } => println!("{:>12} | {text}", if speaker.is_empty() { "-" } else { &speaker }),
            Event::Game { name, args, wait, .. } => {
                println!("{:>12} | {name}({}){}", "▶", args.join(", "), if wait { "  [waits]" } else { "" });
                if wait {
                    r.resume();
                }
            }
            Event::WaitSignal { signal, .. } => {
                println!("{:>12} | waits for signal '{signal}' (sent)", "⏳");
                r.signal(&signal);
            }
            Event::Choices { options, .. } => {
                for (i, o) in options.iter().enumerate() {
                    println!("             [{i}] {}", o.text);
                }
                match picks.pop_front() {
                    Some(p) => {
                        println!("             > {p}");
                        r.choose(p)
                    }
                    None => {
                        println!("(no more picks)");
                        return;
                    }
                }
            }
            Event::Trace { .. } | Event::Paused { .. } => {}
            Event::End { error } => {
                println!("END {}", error.unwrap_or_default());
                return;
            }
        }
    }
}
