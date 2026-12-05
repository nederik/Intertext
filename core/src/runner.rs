//! Dialogue runtime. Semantics are defined in `docs/runtime-format.md` and must stay identical to
//! the game's C# runtime (`scripts/dialogue/Core/DialogueRunner.cs`); `tests/conformance.rs` checks it.

use crate::ast::{Choice, Command, Expr, Kind, Line, Node, Param, SetOp, Speaker, Tag, Token};
use crate::db::Database;
use crate::value::Value;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

pub const MAX_DEPTH: usize = 256;
pub const MAX_STEPS: usize = 100_000;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct EventTag {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChoiceOption {
    pub index: usize,
    pub text: String,
    pub node: String,
    pub choice: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    Line { speaker: String, text: String, tags: Vec<EventTag>, node: String },
    Choices { options: Vec<ChoiceOption>, node: String },
    /// A game event command: the game runs `name(args)`. With `wait`, the dialogue pauses until `resume()`.
    Game {
        name: String,
        /// Arguments as display text (playtest, transcripts).
        args: Vec<String>,
        #[serde(skip)]
        values: Vec<Value>,
        wait: bool,
        node: String,
    },
    /// Paused until the game sends `signal` (`signal()`), or the host reports `timeout()`.
    WaitSignal { signal: String, timeout: Option<f64>, node: String },
    /// Playtest debugger only (`Debug::trace`): what a logic node did and why.
    Trace { text: String, node: String },
    /// Playtest debugger only: stopped before entering `node` (see `debug_continue` / `debug_step`).
    Paused { node: String },
    End { error: Option<String> },
}

/// Playtest debugger (Intertext only, not part of the runtime format). Everything off by default; it never
/// changes what the story does: no extra evaluation, no random numbers, no flushed lines.
#[derive(Clone, Debug, Default)]
pub struct Debug {
    /// Pause before entering these nodes (`Runner::set_breakpoints`).
    breakpoints: HashSet<String>,
    /// Emit `Event::Trace` for logic nodes.
    pub trace: bool,
    /// Pause before every node.
    stepping: bool,
    /// The pause before the current node was already reported: enter it.
    enter: bool,
}

/// A function that decides a lot (a loop) must not flood the log.
const MAX_QUEUED_TRACE: usize = 500;

/// How the playtest answers a game (C#) function.
#[derive(Clone, Debug)]
pub enum Mock {
    Fixed(Value),
    Range(i64, i64),
}

#[derive(Clone, Debug)]
struct Local {
    value: Value,
    reference: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct Frame {
    return_to: Option<String>,
    locals: HashMap<String, Local>,
}

#[derive(Clone, Debug)]
struct Held {
    speaker: String,
    text: String,
    tags: Vec<EventTag>,
    node: String,
}

#[derive(Clone, Debug)]
struct Pending {
    owner: String,
    choice: Choice,
    display: String,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub visits: HashMap<String, i64>,
    pub last_turn: HashMap<String, i64>,
    pub choice_counts: HashMap<String, i64>,
    pub vary: HashMap<String, i64>,
    pub turns: i64,
    pub current: Option<String>,
    pub waiting_block: Option<String>,
    /// Paused on a waiting game event: (event node, command index).
    pub waiting_event: Option<(String, usize)>,
    /// Paused on a Wait for signal node.
    pub waiting_signal: Option<String>,
    /// How many times each signal arrived.
    pub signal_counts: HashMap<String, i64>,
    /// Last branch index picked by each Random node (for "don't repeat").
    pub last_random: HashMap<String, usize>,
    /// Values of scene-local variables (missing = start value).
    pub scene_vars: HashMap<String, Value>,
    pub rng: u64,
}

#[derive(Clone)]
pub struct Runner {
    db: Arc<Database>,
    pub globals: HashMap<String, Value>,
    pub mocks: HashMap<String, Mock>,
    pub state: State,
    pub debug: Debug,
    mock_rng: u64,
    stack: Vec<Frame>,
    fn_frames: Vec<Frame>,
    queue: VecDeque<Event>,
    held: Option<Held>,
    waiting: Option<Event>,
    waiting_options: Vec<Pending>,
}

type Res<T> = Result<T, String>;

fn err<T>(msg: impl Into<String>) -> Res<T> {
    Err(msg.into())
}

fn to_tags(tags: &[Tag]) -> Vec<EventTag> {
    tags.iter().map(|t| EventTag { key: t.key.clone(), value: t.value.clone() }).collect()
}

fn choice_key(node: &str, choice: &str) -> String {
    format!("{node}/{choice}")
}

impl Runner {
    pub fn new(db: Arc<Database>, seed: u64) -> Runner {
        let mut r = Runner {
            db,
            globals: HashMap::new(),
            mocks: HashMap::new(),
            state: State { rng: seed, ..Default::default() },
            debug: Debug::default(),
            mock_rng: seed ^ 0x5DEECE66D,
            stack: vec![],
            fn_frames: vec![],
            queue: VecDeque::new(),
            held: None,
            waiting: None,
            waiting_options: vec![],
        };
        r.ensure_defaults();
        r
    }

    pub fn database(&self) -> &Arc<Database> {
        &self.db
    }

    fn ensure_defaults(&mut self) {
        for (k, v) in self.db.initial_globals() {
            self.globals.entry(k).or_insert(v);
        }
    }

    /// Node currently executing, waiting for a choice or waiting for a game event.
    pub fn current_node(&self) -> Option<&str> {
        if let Some((node, _)) = &self.state.waiting_event {
            Some(node)
        } else if let Some(node) = &self.state.waiting_signal {
            Some(node)
        } else if self.waiting.is_some() {
            self.state.waiting_block.as_deref()
        } else {
            self.state.current.as_deref()
        }
    }

    pub fn start(&mut self, id_or_name: Option<&str>) -> bool {
        let target = id_or_name.map(str::to_string).or_else(|| self.db.start.clone());
        let found = target.as_deref().and_then(|t| self.db.find(t)).map(|n| n.id.clone());
        self.reset_flow();
        match found {
            Some(id) => {
                self.reset_scene_vars(&id);
                self.state.current = Some(id);
                true
            }
            None => false,
        }
    }

    fn reset_flow(&mut self) {
        self.queue.clear();
        self.fn_frames.clear();
        self.stack.clear();
        self.held = None;
        self.waiting = None;
        self.waiting_options.clear();
        self.state.waiting_block = None;
        self.state.waiting_event = None;
        self.state.waiting_signal = None;
        self.state.current = None;
        self.debug.enter = false;
    }

    /// A scene or conversation starts (Start, or a call into it): its scene-local variables start over.
    fn reset_scene_vars(&mut self, root: &str) {
        let names: Vec<String> = self.db.scene_vars_of(root).map(|v| v.name.clone()).collect();
        for n in names {
            self.state.scene_vars.remove(&n);
        }
    }

    /// The game sent `name`: counted always; resumes a Wait for signal node waiting for it.
    /// Returns true when the dialogue resumed.
    pub fn signal(&mut self, name: &str) -> bool {
        *self.state.signal_counts.entry(name.to_string()).or_insert(0) += 1;
        let Some(id) = self.state.waiting_signal.clone() else { return false };
        let db = self.db.clone();
        match db.get(&id).map(|n| &n.kind) {
            Some(Kind::WaitSignal { signal, next, .. }) if signal == name => {
                self.waiting = None;
                self.state.waiting_signal = None;
                self.goto(next.clone());
                true
            }
            _ => false,
        }
    }

    /// The host's timer for the waiting signal ran out: take the timeout exit.
    pub fn timeout(&mut self) -> bool {
        let Some(id) = self.state.waiting_signal.take() else { return false };
        self.waiting = None;
        let db = self.db.clone();
        let to = match db.get(&id).map(|n| &n.kind) {
            Some(Kind::WaitSignal { timeout_next, .. }) => timeout_next.clone(),
            _ => None,
        };
        self.goto(to);
        true
    }

    pub fn is_waiting_for_signal(&self) -> bool {
        self.state.waiting_signal.is_some()
    }

    /// True while the dialogue is paused on a waiting game event.
    pub fn is_waiting_for_event(&self) -> bool {
        self.state.waiting_event.is_some()
    }

    /// The game finished a waiting game event: run the node's remaining commands, then go on.
    /// Returns false when nothing was waiting.
    pub fn resume(&mut self) -> bool {
        let Some((id, index)) = self.state.waiting_event.take() else { return false };
        self.waiting = None;
        let db = self.db.clone();
        let result = match db.get(&id) {
            Some(node) => self.run_commands(node, index + 1),
            None => err(format!("unknown node {id}")),
        };
        if let Err(e) = result {
            self.reset_flow();
            self.queue.push_back(Event::End { error: Some(e) });
        }
        true
    }

    /// Replaces the breakpoints. A current pause stays until Continue or Step, even if its breakpoint is removed.
    pub fn set_breakpoints(&mut self, ids: impl IntoIterator<Item = String>) {
        let was_paused = self.paused_at().is_some();
        self.debug.breakpoints = ids.into_iter().collect();
        if was_paused && self.paused_at().is_none() {
            self.debug.stepping = true;
        }
    }

    /// Leaves a pause and runs to the next breakpoint.
    pub fn debug_continue(&mut self) {
        self.debug.enter = self.paused_at().is_some();
        self.debug.stepping = false;
    }

    /// Leaves a pause, runs one node and pauses before the next one (also after a choice or a wait in between).
    pub fn debug_step(&mut self) {
        self.debug.enter = self.paused_at().is_some();
        self.debug.stepping = true;
    }

    /// The node the debugger is stopped before, if any.
    pub fn paused_at(&self) -> Option<&str> {
        if !self.queue.is_empty() || self.waiting.is_some() || self.debug.enter {
            return None;
        }
        let cur = self.state.current.as_deref()?;
        (self.debug.stepping || self.debug.breakpoints.contains(cur)).then_some(cur)
    }

    fn trace(&mut self, node: &str, text: impl FnOnce(&Self) -> String) {
        if self.debug.trace && self.queue.len() < MAX_QUEUED_TRACE {
            let text = text(self);
            self.queue.push_back(Event::Trace { text, node: node.to_string() });
        }
    }

    /// " (trust = 2, visits(shop) = 1)": the values an expression reads. Only looks, never evaluates.
    fn why(&self, exprs: &[&Expr]) -> String {
        fn walk(r: &Runner, e: &Expr, out: &mut Vec<String>) {
            let name = |id: &str| r.db.get(id).map(|n| n.name.clone()).unwrap_or_else(|| id.to_string());
            let item = match e {
                Expr::Var(v) => r.lookup(v).ok().map(|x| format!("{v} = {}", r.db.format(&x))),
                Expr::Visits(n) => Some(format!("visits({}) = {}", name(n), r.state.visits.get(n).copied().unwrap_or(0))),
                Expr::SignalCount(s) => Some(format!("signalCount({s}) = {}", r.state.signal_counts.get(s).copied().unwrap_or(0))),
                Expr::Turns => Some(format!("turns = {}", r.state.turns)),
                Expr::Un(_, a) => {
                    walk(r, a, out);
                    None
                }
                Expr::Bin(_, a, b) => {
                    walk(r, a, out);
                    walk(r, b, out);
                    None
                }
                Expr::Fn(_, args) | Expr::Call(_, args) | Expr::GameCall(_, args) => {
                    args.iter().for_each(|a| walk(r, a, out));
                    None
                }
                _ => None,
            };
            if let Some(i) = item {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        let mut out = vec![];
        exprs.iter().for_each(|e| walk(self, e, &mut out));
        if out.is_empty() { String::new() } else { format!(" ({})", out.join(", ")) }
    }

    pub fn continue_story(&mut self) -> Event {
        let mut steps = 0usize;
        loop {
            if let Some(e) = self.queue.pop_front() {
                return e;
            }
            if let Some(w) = &self.waiting {
                return w.clone();
            }
            if self.state.current.is_none() {
                if self.flush_held() {
                    continue;
                }
                return Event::End { error: None };
            }
            if let Some(node) = self.paused_at() {
                return Event::Paused { node: node.to_string() };
            }
            self.debug.enter = false;
            steps += 1;
            let result = if steps > MAX_STEPS { err("step limit exceeded") } else { self.step() };
            if let Err(e) = result {
                self.reset_flow();
                return Event::End { error: Some(e) };
            }
        }
    }

    pub fn choose(&mut self, index: usize) {
        let result = (|| -> Res<()> {
            if self.waiting.is_none() || !self.queue.is_empty() || index >= self.waiting_options.len() {
                return err(format!("invalid choice {index}"));
            }
            let pick = self.waiting_options[index].clone();
            self.waiting = None;
            self.waiting_options.clear();
            self.state.waiting_block = None;
            self.take_choice(&pick, true)
        })();
        if let Err(e) = result {
            self.reset_flow();
            self.queue.push_back(Event::End { error: Some(e) });
        }
    }

    /// Hot reload: swap the database and continue from a safe point.
    pub fn reload(&mut self, db: Arc<Database>) {
        self.db = db;
        self.ensure_defaults();
        if let Some(id) = self.state.waiting_signal.clone() {
            if !matches!(self.db.get(&id), Some(Node { kind: Kind::WaitSignal { .. }, .. })) {
                self.reset_flow();
            }
        } else if let Some((id, index)) = self.state.waiting_event.clone() {
            // Keep waiting if that command still exists; otherwise start over like a missing node.
            let still = matches!(self.db.get(&id), Some(Node { kind: Kind::Event { commands, .. }, .. }) if index < commands.len());
            if !still {
                self.reset_flow();
            }
        } else if self.waiting.is_some() {
            let block_id = self.state.waiting_block.take();
            self.waiting = None;
            self.waiting_options.clear();
            let db = self.db.clone();
            match block_id.as_deref().and_then(|b| db.get(b)) {
                Some(node @ Node { kind: Kind::Block { .. }, .. }) => {
                    if self.offer_choices(node, false).is_err() || self.waiting.is_none() {
                        self.reset_flow();
                    }
                }
                _ => self.reset_flow(),
            }
        } else if let Some(cur) = &self.state.current {
            if self.db.get(cur).is_none() {
                self.reset_flow();
            }
        }
    }

    // ---------------- flow ----------------

    fn goto(&mut self, id: Option<String>) {
        if id.is_none() {
            self.stack.clear();
        }
        self.state.current = id;
    }

    fn step(&mut self) -> Res<()> {
        let db = self.db.clone();
        let cur = self.state.current.clone().unwrap_or_default();
        let node = match db.get(&cur) {
            Some(n) => n,
            None => return err(format!("unknown node {cur}")),
        };
        *self.state.visits.entry(node.id.clone()).or_insert(0) += 1;
        self.state.last_turn.insert(node.id.clone(), self.state.turns);

        match &node.kind {
            Kind::Block { lines, choices, includes, next, .. } => {
                for line in lines {
                    self.emit_line(line, &node.id)?;
                }
                if !self.offer_choices(node, true)? {
                    if choices.is_empty() && includes.is_empty() {
                        self.goto(next.clone());
                    } else {
                        self.goto(None);
                    }
                }
            }
            Kind::Set { ops, next } => {
                self.apply_set(&node.id, ops)?;
                self.goto(next.clone());
            }
            Kind::Condition { branches, otherwise } => {
                let to = self.eval_condition(&node.id, branches, otherwise)?;
                self.goto(to);
            }
            Kind::Switch { value, cases, default } => {
                let to = self.eval_switch(&node.id, value, cases, default)?;
                self.goto(to);
            }
            Kind::Call { target, args, next } => {
                let t = match db.get(target) {
                    Some(t) => t,
                    None => return err(format!("unknown node {target}")),
                };
                let params: &[Param] = match &t.kind {
                    Kind::Block { params, .. } => params,
                    _ => &[],
                };
                if self.stack.len() >= MAX_DEPTH {
                    return err("call depth exceeded");
                }
                let mut frame = self.bind_frame(params, args)?;
                frame.return_to = next.clone();
                // After the arguments are evaluated: they may still read the old values.
                self.reset_scene_vars(&t.id);
                self.stack.push(frame);
                self.state.current = Some(t.id.clone());
            }
            Kind::Return { .. } => match self.stack.pop() {
                None => self.goto(None),
                Some(f) => self.goto(f.return_to),
            },
            Kind::JumpVar { var } => {
                let v = self.lookup(var)?;
                self.goto(match v {
                    Value::Node(n) => n,
                    _ => None,
                });
            }
            Kind::Event { .. } => self.run_commands(node, 0)?,
            Kind::Random { branches, no_repeat } => {
                let mut weights = Vec::with_capacity(branches.len());
                for (w, _) in branches {
                    weights.push(match self.eval(w)? {
                        Value::Int(i) => i.max(0),
                        Value::Float(f) => (f as i64).max(0),
                        _ => 0,
                    });
                }
                if *no_repeat {
                    if let Some(&last) = self.state.last_random.get(&node.id) {
                        let others = weights.iter().enumerate().any(|(i, w)| i != last && *w > 0);
                        if others && last < weights.len() {
                            weights[last] = 0;
                        }
                    }
                }
                let total: i64 = weights.iter().fold(0i64, |a, w| a.wrapping_add(*w));
                let pick = if branches.is_empty() {
                    None
                } else if total <= 0 {
                    Some(0)
                } else {
                    let mut r = self.random_range(0, total - 1);
                    let mut chosen = weights.len() - 1;
                    for (i, w) in weights.iter().enumerate() {
                        if r < *w {
                            chosen = i;
                            break;
                        }
                        r -= w;
                    }
                    Some(chosen)
                };
                match pick {
                    Some(i) => {
                        self.state.last_random.insert(node.id.clone(), i);
                        self.trace(&node.id, |_| {
                            let w: Vec<String> = weights.iter().map(|w| w.to_string()).collect();
                            format!("picked branch {} (weights {})", i + 1, w.join(", "))
                        });
                        self.goto(branches[i].1.clone());
                    }
                    None => self.goto(None),
                }
            }
            Kind::WaitSignal { signal, timeout, .. } => {
                self.flush_held();
                self.waiting = Some(Event::WaitSignal { signal: signal.clone(), timeout: *timeout, node: node.id.clone() });
                self.state.waiting_signal = Some(node.id.clone());
                self.state.current = Some(node.id.clone());
            }
            Kind::End | Kind::Function { .. } => self.goto(None),
        }
        Ok(())
    }

    /// Queues the event node's commands from `from` on; stops (paused) at the first waiting one.
    fn run_commands(&mut self, node: &Node, from: usize) -> Res<()> {
        let (commands, next): (&[Command], &Option<String>) = match &node.kind {
            Kind::Event { commands, next } => (commands, next),
            _ => return Ok(()),
        };
        for (i, c) in commands.iter().enumerate().skip(from) {
            // Lines held by glue come before the event.
            self.flush_held();
            let mut values = Vec::with_capacity(c.args.len());
            for a in &c.args {
                values.push(self.eval(a)?);
            }
            let args = values.iter().map(|v| self.db.format(v)).collect();
            let ev = Event::Game { name: c.name.clone(), args, values, wait: c.wait, node: node.id.clone() };
            if c.wait {
                self.waiting = Some(ev);
                self.state.waiting_event = Some((node.id.clone(), i));
                self.state.current = Some(node.id.clone());
                return Ok(());
            }
            self.queue.push_back(ev);
        }
        self.goto(next.clone());
        Ok(())
    }

    fn offer_choices(&mut self, block: &Node, allow_fallback: bool) -> Res<bool> {
        let db = self.db.clone();
        let (choices, includes) = match &block.kind {
            Kind::Block { choices, includes, .. } => (choices, includes),
            _ => return Ok(false),
        };
        let mut options: Vec<Pending> = choices
            .iter()
            .map(|c| Pending { owner: block.id.clone(), choice: c.clone(), display: block.id.clone() })
            .collect();
        for inc in includes {
            match db.get(inc) {
                Some(Node { kind: Kind::Block { choices: ic, .. }, id, .. }) => {
                    for c in ic {
                        options.push(Pending { owner: id.clone(), choice: c.clone(), display: block.id.clone() });
                    }
                }
                _ => return err(format!("unknown node {inc}")),
            }
        }

        let mut available = vec![];
        for o in options {
            if self.is_available(&o)? {
                available.push(o);
            }
        }
        let shown: Vec<Pending> = available.iter().filter(|o| !o.choice.fallback).cloned().collect();
        if !shown.is_empty() {
            self.flush_held();
            let mut list = vec![];
            for (i, o) in shown.iter().enumerate() {
                list.push(ChoiceOption {
                    index: i,
                    text: self.eval_text(&o.choice.shown)?.trim().to_string(),
                    node: o.owner.clone(),
                    choice: o.choice.id.clone(),
                });
            }
            self.waiting = Some(Event::Choices { options: list, node: block.id.clone() });
            self.waiting_options = shown;
            self.state.waiting_block = Some(block.id.clone());
            return Ok(true);
        }
        if allow_fallback {
            if let Some(fb) = available.iter().find(|o| o.choice.fallback).cloned() {
                self.take_choice(&fb, false)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn is_available(&mut self, o: &Pending) -> Res<bool> {
        let c = &o.choice;
        if !c.sticky && self.state.choice_counts.get(&choice_key(&o.owner, &c.id)).copied().unwrap_or(0) > 0 {
            return Ok(false);
        }
        match &c.cond {
            None => Ok(true),
            Some(e) => Ok(self.eval(e)?.truthy()),
        }
    }

    fn take_choice(&mut self, pick: &Pending, count_turn: bool) -> Res<()> {
        if count_turn {
            self.state.turns += 1;
        }
        *self.state.choice_counts.entry(choice_key(&pick.owner, &pick.choice.id)).or_insert(0) += 1;
        let after = self.eval_text(&pick.choice.after)?.trim().to_string();
        if !after.is_empty() {
            self.queue.push_back(Event::Line { speaker: String::new(), text: after, tags: vec![], node: pick.owner.clone() });
        }
        let to = match pick.choice.to.as_deref() {
            Some("@back") => Some(pick.display.clone()),
            other => other.map(str::to_string),
        };
        self.goto(to);
        Ok(())
    }

    fn emit_line(&mut self, line: &Line, node: &str) -> Res<()> {
        let text = self.eval_text(&line.text)?;
        if let Some(h) = &mut self.held {
            h.text.push_str(&text);
            h.tags.extend(to_tags(&line.tags));
            if !line.glue {
                self.flush_held();
            }
            return Ok(());
        }
        let speaker = self.resolve_speaker(&line.speaker)?;
        if line.glue {
            self.held = Some(Held { speaker, text, tags: to_tags(&line.tags), node: node.to_string() });
            return Ok(());
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        self.queue.push_back(Event::Line {
            speaker,
            text: trimmed.to_string(),
            tags: to_tags(&line.tags),
            node: node.to_string(),
        });
        Ok(())
    }

    fn flush_held(&mut self) -> bool {
        match self.held.take() {
            None => false,
            Some(h) => {
                let t = h.text.trim();
                if t.is_empty() {
                    return false;
                }
                self.queue.push_back(Event::Line { speaker: h.speaker, text: t.to_string(), tags: h.tags, node: h.node });
                true
            }
        }
    }

    fn resolve_speaker(&mut self, s: &Speaker) -> Res<String> {
        Ok(match s {
            Speaker::Char(id) => id.clone(),
            Speaker::Var(name) => {
                let v = self.lookup(name)?;
                self.db.format(&v)
            }
            Speaker::None => String::new(),
        })
    }

    fn apply_set(&mut self, node: &str, ops: &[SetOp]) -> Res<()> {
        for op in ops {
            let before = if self.debug.trace { self.lookup(&op.target).ok() } else { None };
            let mut v = self.eval(&op.value)?;
            if op.op != "=" {
                let cur = self.lookup(&op.target)?;
                v = self.bin_op(&op.op[..op.op.len() - 1], cur, v)?;
            }
            self.assign(&op.target, v);
            self.trace(node, |r| {
                let show = |v: Option<Value>| v.map(|v| r.db.format(&v)).filter(|t| !t.is_empty()).unwrap_or_else(|| "(empty)".into());
                format!("{}: {} \u{2192} {}", op.target, show(before), show(r.lookup(&op.target).ok()))
            });
        }
        Ok(())
    }

    fn eval_condition(&mut self, node: &str, branches: &[(Expr, Option<String>)], otherwise: &Option<String>) -> Res<Option<String>> {
        for (i, (c, to)) in branches.iter().enumerate() {
            if self.eval(c)?.truthy() {
                self.trace(node, |r| format!("branch {}{}", i + 1, r.why(&[c])));
                return Ok(to.clone());
            }
        }
        self.trace(node, |r| format!("else{}", r.why(&branches.iter().map(|(c, _)| c).collect::<Vec<_>>())));
        Ok(otherwise.clone())
    }

    fn eval_switch(&mut self, node: &str, value: &Expr, cases: &[(Expr, Option<String>)], default: &Option<String>) -> Res<Option<String>> {
        let v = self.eval(value)?;
        for (i, (m, to)) in cases.iter().enumerate() {
            let mv = self.eval(m)?;
            if equal(&v, &mv) {
                self.trace(node, |r| format!("case {} (value = {})", i + 1, r.db.format(&v)));
                return Ok(to.clone());
            }
        }
        self.trace(node, |r| format!("default (value = {})", r.db.format(&v)));
        Ok(default.clone())
    }

    // ---------------- variables ----------------

    fn current_frame(&self) -> Option<&Frame> {
        self.fn_frames.last().or(self.stack.last())
    }

    fn current_frame_mut(&mut self) -> Option<&mut Frame> {
        if !self.fn_frames.is_empty() {
            self.fn_frames.last_mut()
        } else {
            self.stack.last_mut()
        }
    }

    fn lookup(&self, name: &str) -> Res<Value> {
        if let Some(l) = self.current_frame().and_then(|f| f.locals.get(name)) {
            return match &l.reference {
                Some(r) => self.lookup_global(r),
                None => Ok(l.value.clone()),
            };
        }
        self.lookup_global(name)
    }

    fn lookup_global(&self, name: &str) -> Res<Value> {
        if let Some(c) = self.db.get_const(name) {
            return Ok(c.clone());
        }
        if let Some(def) = self.db.scene_var(name) {
            return Ok(self.state.scene_vars.get(name).cloned().unwrap_or_else(|| def.initial.clone()));
        }
        match self.globals.get(name) {
            Some(v) => Ok(v.clone()),
            None => err(format!("unknown variable {name}")),
        }
    }

    fn assign(&mut self, name: &str, v: Value) {
        let reference = match self.current_frame_mut().and_then(|f| f.locals.get_mut(name)) {
            Some(l) => match &l.reference {
                Some(r) => Some(r.clone()),
                None => {
                    l.value = v;
                    return;
                }
            },
            None => None,
        };
        let target = reference.unwrap_or_else(|| name.to_string());
        if self.db.scene_var(&target).is_some() {
            self.state.scene_vars.insert(target, v);
        } else if !self.db.is_const(&target) {
            self.globals.insert(target, v);
        }
    }

    fn bind_frame(&mut self, params: &[Param], args: &[Expr]) -> Res<Frame> {
        let mut frame = Frame::default();
        for (i, p) in params.iter().enumerate() {
            let arg = args.get(i);
            let local = match arg {
                Some(Expr::Var(name)) if p.is_ref => match self.resolve_ref_name(name) {
                    Some(r) => Local { value: Value::ZERO, reference: Some(r) },
                    None => Local { value: self.lookup(name)?, reference: None },
                },
                Some(a) => Local { value: self.eval(a)?, reference: None },
                None => Local { value: Value::ZERO, reference: None },
            };
            frame.locals.insert(p.name.clone(), local);
        }
        Ok(frame)
    }

    fn resolve_ref_name(&self, name: &str) -> Option<String> {
        match self.current_frame().and_then(|f| f.locals.get(name)) {
            Some(l) => l.reference.clone(),
            None => Some(name.to_string()),
        }
    }

    // ---------------- expressions ----------------

    fn eval_text(&mut self, tokens: &[Token]) -> Res<String> {
        let mut out = String::new();
        self.append_tokens(&mut out, tokens)?;
        Ok(out)
    }

    fn append_tokens(&mut self, out: &mut String, tokens: &[Token]) -> Res<()> {
        for t in tokens {
            match t {
                Token::Text(s) => out.push_str(s),
                Token::Expr(e) => {
                    let v = self.eval(e)?;
                    out.push_str(&self.db.format(&v));
                }
                Token::Cond(c, then, otherwise) => {
                    let branch = if self.eval(c)?.truthy() { then } else { otherwise };
                    self.append_tokens(out, branch)?;
                }
                Token::Vary { kind, key, items } => {
                    let k = self.state.vary.get(key).copied().unwrap_or(0);
                    self.state.vary.insert(key.clone(), k + 1);
                    let n = items.len() as i64;
                    if n == 0 {
                        continue;
                    }
                    let idx = match kind.as_str() {
                        "cycle" => k % n,
                        "once" => {
                            if k < n {
                                k
                            } else {
                                -1
                            }
                        }
                        "shuffle" => self.random_range(0, n - 1),
                        _ => k.min(n - 1),
                    };
                    if idx >= 0 {
                        self.append_tokens(out, &items[idx as usize])?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn eval(&mut self, e: &Expr) -> Res<Value> {
        match e {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Var(n) => self.lookup(n),
            Expr::Un(op, a) => {
                let a = self.eval(a)?;
                if op == "not" {
                    return Ok(Value::Bool(!a.truthy()));
                }
                match a {
                    Value::Int(i) => Ok(Value::Int(i.wrapping_neg())),
                    Value::Float(f) => Ok(Value::Float(-f)),
                    Value::Bool(b) => Ok(Value::Int(if b { -1 } else { 0 })),
                    _ => err("type error in neg"),
                }
            }
            Expr::Bin(op, a, b) => {
                if op == "and" {
                    return Ok(Value::Bool(self.eval(a)?.truthy() && self.eval(b)?.truthy()));
                }
                if op == "or" {
                    return Ok(Value::Bool(self.eval(a)?.truthy() || self.eval(b)?.truthy()));
                }
                let x = self.eval(a)?;
                let y = self.eval(b)?;
                self.bin_op(op, x, y)
            }
            Expr::Fn(name, args) => self.builtin(name, args),
            Expr::Visits(n) => Ok(Value::Int(self.state.visits.get(n).copied().unwrap_or(0))),
            Expr::TurnsSince(n) => Ok(Value::Int(match self.state.last_turn.get(n) {
                Some(last) => self.state.turns - last,
                None => -1,
            })),
            Expr::Turns => Ok(Value::Int(self.state.turns)),
            Expr::SignalCount(n) => Ok(Value::Int(self.state.signal_counts.get(n).copied().unwrap_or(0))),
            Expr::ChoiceCount(n, c) => Ok(Value::Int(self.state.choice_counts.get(&choice_key(n, c)).copied().unwrap_or(0))),
            Expr::Call(f, args) => {
                let db = self.db.clone();
                match db.get(f) {
                    Some(node @ Node { kind: Kind::Function { .. }, .. }) => self.run_function(node, args),
                    _ => err(format!("unknown function {f}")),
                }
            }
            Expr::GameCall(name, args) => {
                for a in args {
                    self.eval(a)?;
                }
                match self.mocks.get(name).cloned() {
                    Some(Mock::Fixed(v)) => Ok(v),
                    Some(Mock::Range(lo, hi)) => {
                        let r = mock_range(&mut self.mock_rng, lo, hi);
                        Ok(Value::Int(r))
                    }
                    None => err(format!("unknown game function {name}")),
                }
            }
        }
    }

    fn run_function(&mut self, f: &Node, args: &[Expr]) -> Res<Value> {
        let (params, next) = match &f.kind {
            Kind::Function { params, next } => (params, next),
            _ => return err(format!("unknown function {}", f.id)),
        };
        if self.fn_frames.len() >= MAX_DEPTH {
            return err("call depth exceeded");
        }
        let frame = self.bind_frame(params, args)?;
        self.fn_frames.push(frame);
        let result = self.run_function_body(next.clone());
        self.fn_frames.pop();
        result
    }

    fn run_function_body(&mut self, start: Option<String>) -> Res<Value> {
        let db = self.db.clone();
        let mut id = start;
        let mut steps = 0usize;
        loop {
            let cur = match id {
                None => return Ok(Value::ZERO),
                Some(c) => c,
            };
            steps += 1;
            if steps > MAX_STEPS {
                return err("step limit exceeded");
            }
            let n = match db.get(&cur) {
                Some(n) => n,
                None => return err(format!("unknown node {cur}")),
            };
            id = match &n.kind {
                Kind::Set { ops, next } => {
                    self.apply_set(&n.id, ops)?;
                    next.clone()
                }
                Kind::Condition { branches, otherwise } => self.eval_condition(&n.id, branches, otherwise)?,
                Kind::Switch { value, cases, default } => self.eval_switch(&n.id, value, cases, default)?,
                Kind::Return { value } => {
                    return match value {
                        None => Ok(Value::ZERO),
                        Some(v) => self.eval(v),
                    }
                }
                _ => return err(format!("invalid node in function: {}", n.type_name())),
            };
        }
    }

    fn bin_op(&mut self, op: &str, a: Value, b: Value) -> Res<Value> {
        match op {
            "+" => {
                if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
                    return Ok(Value::Str(self.db.format(&a) + &self.db.format(&b)));
                }
                if let Value::List(x) = &a {
                    return match &b {
                        Value::List(y) => Ok(Value::List(x.union(y).cloned().collect())),
                        _ => err("type error in +"),
                    };
                }
                arith(op, a, b)
            }
            "-" => {
                if let Value::List(x) = &a {
                    return match &b {
                        Value::List(y) => Ok(Value::List(x.difference(y).cloned().collect())),
                        _ => err("type error in -"),
                    };
                }
                arith(op, a, b)
            }
            "*" | "/" | "%" => arith(op, a, b),
            "==" => Ok(Value::Bool(equal(&a, &b))),
            "!=" => Ok(Value::Bool(!equal(&a, &b))),
            "<" | "<=" | ">" | ">=" => Ok(Value::Bool(match self.compare(&a, &b) {
                None => false,
                Some(c) => match op {
                    "<" => c < 0,
                    "<=" => c <= 0,
                    ">" => c > 0,
                    _ => c >= 0,
                },
            })),
            "has" => has(&a, &b, op).map(Value::Bool),
            "hasnt" => has(&a, &b, op).map(|h| Value::Bool(!h)),
            _ => err(format!("type error in {op}")),
        }
    }

    fn compare(&self, a: &Value, b: &Value) -> Option<i32> {
        if a.is_number() && b.is_number() {
            if let (Value::Int(x), Value::Int(y)) = (a, b) {
                return Some(x.cmp(y) as i32);
            }
            let (x, y) = (a.as_f64(), b.as_f64());
            return if x < y {
                Some(-1)
            } else if x > y {
                Some(1)
            } else if x == y {
                Some(0)
            } else {
                None
            };
        }
        match (a, b) {
            (Value::Str(x), Value::Str(y)) => Some(x.cmp(y) as i32),
            (Value::List(x), Value::List(y)) => {
                let mx = x.iter().map(|i| self.db.ordinal(i)).max().unwrap_or(0);
                let my = y.iter().map(|i| self.db.ordinal(i)).max().unwrap_or(0);
                Some(mx.cmp(&my) as i32)
            }
            _ => None,
        }
    }

    fn builtin(&mut self, name: &str, args: &[Expr]) -> Res<Value> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval(a)?);
        }
        let arg = |i: usize| vals.get(i).cloned().unwrap_or(Value::ZERO);
        let list_arg = |i: usize| -> Res<std::collections::BTreeSet<String>> {
            match vals.get(i) {
                Some(Value::List(l)) => Ok(l.clone()),
                _ => err(format!("type error in {name}")),
            }
        };
        let db = self.db.clone();
        match name {
            "count" => Ok(Value::Int(list_arg(0)?.len() as i64)),
            "min" => Ok(Value::list(db.sort_items(&list_arg(0)?).into_iter().take(1))),
            "max" => {
                let items = db.sort_items(&list_arg(0)?);
                Ok(Value::list(items.last().cloned()))
            }
            "randomItem" => {
                let items = db.sort_items(&list_arg(0)?);
                if items.is_empty() {
                    return Ok(Value::list(Vec::<String>::new()));
                }
                let i = self.random_range(0, items.len() as i64 - 1) as usize;
                Ok(Value::list([items[i].clone()]))
            }
            "all" => {
                let mut out = std::collections::BTreeSet::new();
                for item in list_arg(0)? {
                    if let Some(l) = db.list_of(&item) {
                        for i in &l.items {
                            out.insert(format!("{}.{}", l.name, i));
                        }
                    }
                }
                Ok(Value::List(out))
            }
            "int" => Ok(match as_number(arg(0), name)? {
                Value::Float(f) => Value::Int(f as i64),
                v => v,
            }),
            "float" => Ok(Value::Float(as_number(arg(0), name)?.as_f64())),
            "floor" => Ok(match as_number(arg(0), name)? {
                Value::Float(f) => Value::Int(f.floor() as i64),
                v => v,
            }),
            "ceil" => Ok(match as_number(arg(0), name)? {
                Value::Float(f) => Value::Int(f.ceil() as i64),
                v => v,
            }),
            "abs" => Ok(match as_number(arg(0), name)? {
                Value::Int(i) => Value::Int(i.wrapping_abs()),
                Value::Float(f) => Value::Float(f.abs()),
                v => v,
            }),
            "minOf" | "maxOf" => {
                let (a, b) = (as_number(arg(0), name)?, as_number(arg(1), name)?);
                let min = name == "minOf";
                if let (Value::Int(x), Value::Int(y)) = (&a, &b) {
                    return Ok(Value::Int(if min { *x.min(y) } else { *x.max(y) }));
                }
                let (x, y) = (a.as_f64(), b.as_f64());
                Ok(Value::Float(if min {
                    if x < y { x } else { y }
                } else if x > y {
                    x
                } else {
                    y
                }))
            }
            "random" => {
                let to_i = |v: Value| match v {
                    Value::Float(f) => f as i64,
                    Value::Int(i) => i,
                    _ => 0,
                };
                let lo = to_i(as_number(arg(0), name)?);
                let hi = to_i(as_number(arg(1), name)?);
                Ok(Value::Int(self.random_range(lo, hi)))
            }
            "next" | "prev" => {
                let items = db.sort_items(&list_arg(0)?);
                if items.is_empty() {
                    return Ok(Value::list(Vec::<String>::new()));
                }
                let item = if name == "next" { items.last().unwrap().clone() } else { items[0].clone() };
                let def = match db.list_of(&item) {
                    Some(d) => d,
                    None => return Ok(Value::list([item])),
                };
                let ord = db.ordinal(&item);
                let target = if name == "next" { (ord + 1).min(def.items.len()) } else { ord.saturating_sub(1).max(1) };
                Ok(Value::list([format!("{}.{}", def.name, def.items[target - 1])]))
            }
            _ => err(format!("unknown function {name}")),
        }
    }

    // ---------------- RNG ----------------

    fn random_range(&mut self, min: i64, max: i64) -> i64 {
        if max < min {
            return min;
        }
        let range = (max.wrapping_sub(min) as u64).wrapping_add(1);
        let r = splitmix(&mut self.state.rng);
        if range == 0 {
            return r as i64;
        }
        min.wrapping_add((r % range) as i64)
    }
}

pub fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E3779B97F4A7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

fn mock_range(state: &mut u64, lo: i64, hi: i64) -> i64 {
    if hi < lo {
        return lo;
    }
    let range = (hi.wrapping_sub(lo) as u64).wrapping_add(1);
    let r = splitmix(state);
    if range == 0 {
        r as i64
    } else {
        lo.wrapping_add((r % range) as i64)
    }
}

fn as_number(v: Value, op: &str) -> Res<Value> {
    match v {
        Value::Int(_) | Value::Float(_) => Ok(v),
        Value::Bool(b) => Ok(Value::Int(b as i64)),
        _ => err(format!("type error in {op}")),
    }
}

fn arith(op: &str, a: Value, b: Value) -> Res<Value> {
    let a = as_number(a, op)?;
    let b = as_number(b, op)?;
    if let (Value::Int(x), Value::Int(y)) = (&a, &b) {
        let (x, y) = (*x, *y);
        return Ok(Value::Int(match op {
            "+" => x.wrapping_add(y),
            "-" => x.wrapping_sub(y),
            "*" => x.wrapping_mul(y),
            "/" => {
                if y == 0 {
                    0
                } else if y == -1 {
                    x.wrapping_neg()
                } else {
                    x / y
                }
            }
            "%" => {
                if y == 0 || y == -1 {
                    0
                } else {
                    x % y
                }
            }
            _ => return err(format!("type error in {op}")),
        }));
    }
    let (p, q) = (a.as_f64(), b.as_f64());
    Ok(Value::Float(match op {
        "+" => p + q,
        "-" => p - q,
        "*" => p * q,
        "/" => p / q,
        "%" => p % q,
        _ => return err(format!("type error in {op}")),
    }))
}

fn equal(a: &Value, b: &Value) -> bool {
    if a.is_number() && b.is_number() {
        return match (a, b) {
            (Value::Int(x), Value::Int(y)) => x == y,
            _ => a.as_f64() == b.as_f64(),
        };
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Node(x), Value::Node(y)) => x == y,
        (Value::List(x), Value::List(y)) => x == y,
        _ => false,
    }
}

fn has(a: &Value, b: &Value, op: &str) -> Res<bool> {
    match (a, b) {
        (Value::List(x), Value::List(y)) => Ok(y.is_subset(x)),
        (Value::Str(x), Value::Str(y)) => Ok(x.contains(y.as_str())),
        _ => err(format!("type error in {op}")),
    }
}
