//! Playtest sessions on the Rust runtime (same semantics as the game's C# runtime).

use intertext_core::export::bundle;
use intertext_core::runner::ChoiceOption;
use intertext_core::{Database, Event, Mock, Runner, Value};
use serde::Serialize;
use serde_json::{Map, Value as Json};
use std::sync::Arc;

/// Where the playthrough is (everything Back restores).
#[derive(Clone)]
struct Position {
    runner: Runner,
    /// Events of the last step.
    last: Vec<Event>,
    ended: bool,
    error: Option<String>,
}

pub struct Session {
    at: Position,
    history: Vec<Position>,
    /// Scenes started by a signal: (signal, node id), from blocks' `trigger` field.
    triggers: Vec<(String, String)>,
    breakpoints: Vec<String>,
    /// Variable values shown last, to tell which ones a step changed.
    shown: Map<String, Json>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayStep {
    /// Lines produced since the last step.
    pub events: Vec<Event>,
    pub choices: Option<Vec<ChoiceOption>>,
    /// Paused on a waiting game event (`play_resume` continues).
    pub waiting_event: Option<Event>,
    /// Paused on a Wait for signal node (`play_signal` / `play_timeout` continue).
    pub waiting_signal: Option<Event>,
    /// The debugger is stopped before this node (`play_step` / `play_continue`).
    pub paused: Option<String>,
    /// Variables this step changed.
    pub changed: Vec<String>,
    /// A short message for the log (e.g. what a sent signal did).
    pub note: Option<String>,
    pub ended: bool,
    pub error: Option<String>,
    /// Node to highlight on the canvas.
    pub current: Option<String>,
    pub variables: Map<String, Json>,
    pub visits: Map<String, Json>,
    pub turns: i64,
    pub can_back: bool,
}

pub fn mocks_from(project: &Json) -> Vec<(String, Mock)> {
    let mut out = vec![];
    for g in project["gameFunctions"].as_array().into_iter().flatten() {
        let Some(name) = g["name"].as_str() else { continue };
        let m = &g["mock"];
        let mock = match m["kind"].as_str() {
            Some("range") => Mock::Range(m["min"].as_i64().unwrap_or(0), m["max"].as_i64().unwrap_or(0)),
            _ => Mock::Fixed(Value::from_json(&m["value"]).unwrap_or(Value::ZERO)),
        };
        out.push((name.to_string(), mock));
    }
    out
}

/// What the runner is stopped at.
#[derive(Default)]
struct Stop {
    choices: Option<Vec<ChoiceOption>>,
    waiting_event: Option<Event>,
    waiting_signal: Option<Event>,
    paused: Option<String>,
}

impl Session {
    /// `debug`: the breakpoints, for the Play panel (also turns on trace lines); None plays without the debugger.
    pub fn start(project: &Json, start: Option<&str>, seed: u64, debug: Option<Vec<String>>) -> Result<(Session, PlayStep), String> {
        let db = Arc::new(Database::from_bundle(&bundle(project))?);
        let mut runner = Runner::new(db, seed);
        for (k, m) in mocks_from(project) {
            runner.mocks.insert(k, m);
        }
        runner.debug.trace = debug.is_some();
        let breakpoints = debug.unwrap_or_default();
        runner.set_breakpoints(breakpoints.clone());
        if !runner.start(start) {
            return Err(match start {
                Some(s) => format!("Node {s} not found"),
                None => "The project has no start node. Select a node and press ▶ Play above it, or set a start scene in the Story panel.".into(),
            });
        }
        let triggers = project["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| Some((n["trigger"].as_str().filter(|t| !t.is_empty())?.to_string(), n["id"].as_str()?.to_string())))
            .collect();
        let at = Position { runner, last: vec![], ended: false, error: None };
        let mut s = Session { at, history: vec![], triggers, breakpoints, shown: Map::new() };
        s.shown = s.variables();
        let step = s.advance();
        Ok((s, step))
    }

    /// Plays until something has to be decided: a choice, a wait, a breakpoint or the end.
    fn advance(&mut self) -> PlayStep {
        let mut events = vec![];
        self.at.ended = false;
        self.at.error = None;
        for _ in 0..20_000 {
            match self.at.runner.continue_story() {
                e @ (Event::Line { .. } | Event::Trace { .. } | Event::Game { wait: false, .. }) => events.push(e),
                e @ Event::Game { .. } => {
                    events.push(e);
                    break;
                }
                Event::Choices { .. } | Event::WaitSignal { .. } | Event::Paused { .. } => break,
                Event::End { error } => {
                    self.at.ended = true;
                    self.at.error = error;
                    break;
                }
            }
        }
        self.at.last = events.clone();
        self.view(events)
    }

    fn variables(&self) -> Map<String, Json> {
        let runner = &self.at.runner;
        let mut variables = Map::new();
        let mut names: Vec<&String> = runner.globals.keys().collect();
        names.sort();
        for k in names {
            variables.insert(k.clone(), runner.globals[k].to_json());
        }
        // Scene-local variables (their current value, or the start value).
        for def in runner.database().variables.iter().filter(|v| v.scene.is_some()) {
            let v = runner.state.scene_vars.get(&def.name).unwrap_or(&def.initial);
            variables.insert(def.name.clone(), v.to_json());
        }
        variables
    }

    /// The current state for the window, with the events to add to the log.
    fn view(&mut self, events: Vec<Event>) -> PlayStep {
        let variables = self.variables();
        let changed = variables.iter().filter(|(k, v)| self.shown.get(*k).is_some_and(|old| old != *v)).map(|(k, _)| k.clone()).collect();
        self.shown = variables.clone();
        let runner = &self.at.runner;
        let visits = runner.state.visits.iter().map(|(k, v)| (k.clone(), Json::from(*v))).collect();
        let stop = if self.at.ended { Stop::default() } else { self.stop() };
        PlayStep {
            events,
            choices: stop.choices,
            waiting_event: stop.waiting_event,
            waiting_signal: stop.waiting_signal,
            paused: stop.paused,
            changed,
            note: None,
            ended: self.at.ended,
            error: self.at.error.clone(),
            current: runner.current_node().map(str::to_string),
            variables,
            visits,
            turns: runner.state.turns,
            can_back: !self.history.is_empty(),
        }
    }

    /// What the runner is stopped at right now, without changing it (it repeats the event while stopped).
    fn stop(&self) -> Stop {
        let mut probe = self.at.runner.clone();
        match probe.continue_story() {
            Event::Choices { options, .. } => Stop { choices: Some(options), ..Default::default() },
            e @ Event::Game { wait: true, .. } if self.at.runner.is_waiting_for_event() => Stop { waiting_event: Some(e), ..Default::default() },
            e @ Event::WaitSignal { .. } => Stop { waiting_signal: Some(e), ..Default::default() },
            Event::Paused { node } => Stop { paused: Some(node), ..Default::default() },
            _ => Stop::default(),
        }
    }

    fn remember(&mut self) {
        self.history.push(self.at.clone());
        if self.history.len() > 500 {
            self.history.remove(0);
        }
    }

    pub fn choose(&mut self, index: usize) -> PlayStep {
        self.remember();
        self.at.runner.choose(index);
        self.advance()
    }

    /// The (pretend) game finished the waiting game event.
    pub fn resume(&mut self) -> PlayStep {
        self.remember();
        self.at.runner.resume();
        self.advance()
    }

    /// Debugger: run the node it is paused at, then pause again.
    pub fn step(&mut self) -> PlayStep {
        self.remember();
        self.at.runner.debug_step();
        self.advance()
    }

    /// Debugger: run to the next breakpoint.
    pub fn continue_run(&mut self) -> PlayStep {
        self.remember();
        self.at.runner.debug_continue();
        self.advance()
    }

    pub fn set_breakpoints(&mut self, ids: Vec<String>) {
        self.at.runner.set_breakpoints(ids.clone());
        self.breakpoints = ids;
    }

    /// The (pretend) game sent a signal. It is always counted; it resumes a Wait for signal node waiting
    /// for it, or, once the dialogue has ended, starts a scene triggered by it.
    pub fn signal(&mut self, name: &str) -> PlayStep {
        self.remember();
        if self.at.runner.signal(name) {
            return self.advance();
        }
        let count = self.at.runner.state.signal_counts.get(name).copied().unwrap_or(0);
        if self.at.ended {
            if let Some((_, node)) = self.triggers.iter().find(|(s, _)| s == name).cloned() {
                if self.at.runner.start(Some(&node)) {
                    let mut step = self.advance();
                    step.note = Some(format!("Signal \u{201c}{name}\u{201d} started a scene"));
                    return step;
                }
            }
        }
        let mut step = self.view(vec![]);
        step.note = Some(format!("Signal \u{201c}{name}\u{201d} sent (count {count})"));
        step
    }

    /// The (pretend) game's timer for the waiting signal ran out.
    pub fn timeout(&mut self) -> PlayStep {
        self.remember();
        self.at.runner.timeout();
        self.advance()
    }

    /// Undoes the last step (choice, signal, debugger step…); returns the state just before it.
    pub fn back(&mut self) -> PlayStep {
        let mut events = vec![];
        if let Some(prev) = self.history.pop() {
            self.at = prev;
            // Breakpoints are the writer's, not part of the playthrough.
            self.at.runner.set_breakpoints(self.breakpoints.clone());
            events = self.at.last.clone();
        }
        let mut step = self.view(events);
        step.changed.clear();
        step
    }

    pub fn set_variable(&mut self, name: &str, value: &Json) -> Result<PlayStep, String> {
        let v = Value::from_json(value)?;
        if self.at.runner.database().scene_var(name).is_some() {
            self.at.runner.state.scene_vars.insert(name.to_string(), v);
        } else {
            self.at.runner.globals.insert(name.to_string(), v);
        }
        let mut step = self.view(vec![]);
        step.changed.clear();
        Ok(step)
    }

    pub fn set_mocks(&mut self, project: &Json) {
        self.at.runner.mocks.clear();
        for (k, m) in mocks_from(project) {
            self.at.runner.mocks.insert(k, m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn project() -> Json {
        let block = |id: &str, next: Json| json!({ "id": id, "name": id, "type": "block", "lines": [ { "text": [ { "t": "text", "v": id } ] } ], "choices": [], "includes": [], "next": next });
        let mut scene = block("scene", json!(null));
        scene["trigger"] = json!("bell");
        json!({
            "start": "a", "lists": [], "gameFunctions": [],
            "variables": [ { "name": "x", "value": { "int": 0 } } ],
            "nodes": [
                { "id": "a", "name": "a", "type": "set", "next": "b", "ops": [ { "target": "x", "op": "+=", "value": { "lit": { "int": 1 } } } ] },
                block("b", json!("w")),
                { "id": "w", "name": "w", "type": "waitSignal", "signal": "bell", "timeout": null, "next": null, "timeoutNext": null },
                scene
            ]
        })
    }

    #[test]
    fn breakpoints_steps_and_changed_variables() {
        let (mut s, step) = Session::start(&project(), None, 1, Some(vec!["a".into()])).unwrap();
        assert_eq!(step.paused.as_deref(), Some("a"));
        assert!(step.changed.is_empty() && step.events.is_empty());
        let step = s.step();
        assert_eq!((step.paused.as_deref(), step.changed), (Some("b"), vec!["x".to_string()]));
        assert!(matches!(&step.events[..], [Event::Trace { .. }]));
        let step = s.back();
        assert_eq!((step.paused.as_deref(), step.variables["x"].clone()), (Some("a"), json!({ "int": 0 })));
        assert!(step.changed.is_empty());
        // Removing the breakpoint keeps the pause; editing a value is not a change made by the story.
        s.set_breakpoints(vec![]);
        let step = s.set_variable("x", &json!({ "int": 5 })).unwrap();
        assert_eq!((step.paused.as_deref(), step.changed.len()), (Some("a"), 0));
        let step = s.continue_run();
        assert!(step.waiting_signal.is_some() && step.paused.is_none());
        assert_eq!(step.variables["x"], json!({ "int": 6 }));
    }

    #[test]
    fn back_after_the_end_still_lets_a_signal_start_its_scene() {
        let (mut s, _) = Session::start(&project(), None, 1, None).unwrap();
        assert!(s.signal("bell").ended);
        assert!(s.signal("bell").note.unwrap().contains("started a scene"));
        assert!(s.back().ended, "Back returns to the ended story");
        assert!(s.signal("bell").note.unwrap().contains("started a scene"));
        s.back();
        let step = s.back();
        assert!(!step.ended && step.waiting_signal.is_some(), "Back returns to the wait");
    }

    #[test]
    fn without_the_debugger_there_are_no_trace_lines() {
        let (_, step) = Session::start(&project(), None, 1, None).unwrap();
        assert!(matches!(&step.events[..], [Event::Line { .. }]));
    }
}
