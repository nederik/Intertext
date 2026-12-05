//! Runtime node graph parsed from Intertext runtime JSON (`docs/runtime-format.md`).

use crate::value::Value;
use serde_json::Value as Json;

pub type R<T> = Result<T, String>;

#[derive(Clone, Debug)]
pub enum Expr {
    Lit(Value),
    Var(String),
    Un(String, Box<Expr>),
    Bin(String, Box<Expr>, Box<Expr>),
    Fn(String, Vec<Expr>),
    Visits(String),
    TurnsSince(String),
    Turns,
    ChoiceCount(String, String),
    Call(String, Vec<Expr>),
    GameCall(String, Vec<Expr>),
    /// How many times the game sent a signal.
    SignalCount(String),
}

fn s(j: &Json) -> String {
    j.as_str().unwrap_or_default().to_string()
}

fn opt_s(j: &Json, key: &str) -> Option<String> {
    j.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

fn arr<'a>(j: &'a Json, key: &str) -> &'a [Json] {
    j.get(key).and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or(&[])
}

fn flag(j: &Json, key: &str) -> bool {
    j.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

impl Expr {
    pub fn parse_opt(j: Option<&Json>) -> R<Option<Expr>> {
        match j {
            None | Some(Json::Null) => Ok(None),
            Some(v) => Expr::parse(v).map(Some),
        }
    }

    pub fn parse(j: &Json) -> R<Expr> {
        let args = |j: &Json| -> R<Vec<Expr>> { arr(j, "args").iter().map(Expr::parse).collect() };
        let sub = |key: &str| -> R<Box<Expr>> {
            Expr::parse(j.get(key).ok_or_else(|| format!("missing {key}"))?).map(Box::new)
        };
        if let Some(v) = j.get("lit") {
            return Ok(Expr::Lit(Value::from_json(v)?));
        }
        if let Some(v) = j.get("var") {
            return Ok(Expr::Var(s(v)));
        }
        if let Some(v) = j.get("un") {
            return Ok(Expr::Un(s(v), sub("a")?));
        }
        if let Some(v) = j.get("bin") {
            return Ok(Expr::Bin(s(v), sub("a")?, sub("b")?));
        }
        if let Some(v) = j.get("fn") {
            return Ok(Expr::Fn(s(v), args(j)?));
        }
        if let Some(v) = j.get("visits") {
            return Ok(Expr::Visits(s(v)));
        }
        if let Some(v) = j.get("turnsSince") {
            return Ok(Expr::TurnsSince(s(v)));
        }
        if j.get("turns").is_some() {
            return Ok(Expr::Turns);
        }
        if let Some(v) = j.get("choiceCount") {
            return Ok(Expr::ChoiceCount(s(&v["node"]), s(&v["choice"])));
        }
        if let Some(v) = j.get("call") {
            return Ok(Expr::Call(s(v), args(j)?));
        }
        if let Some(v) = j.get("gcall") {
            return Ok(Expr::GameCall(s(v), args(j)?));
        }
        if let Some(v) = j.get("signalCount") {
            return Ok(Expr::SignalCount(s(v)));
        }
        Err("unknown expression".into())
    }
}

#[derive(Clone, Debug)]
pub enum Token {
    Text(String),
    Expr(Expr),
    Cond(Expr, Vec<Token>, Vec<Token>),
    Vary { kind: String, key: String, items: Vec<Vec<Token>> },
}

impl Token {
    pub fn parse(j: &Json) -> R<Token> {
        match j.get("t").and_then(|t| t.as_str()).unwrap_or_default() {
            "text" => Ok(Token::Text(s(&j["v"]))),
            "expr" => Ok(Token::Expr(Expr::parse(&j["e"])?)),
            "cond" => Ok(Token::Cond(Expr::parse(&j["c"])?, Token::list(j, "then")?, Token::list(j, "else")?)),
            "vary" => Ok(Token::Vary {
                kind: s(&j["kind"]),
                key: s(&j["key"]),
                items: arr(j, "items").iter().map(Token::parse_array).collect::<R<_>>()?,
            }),
            other => Err(format!("unknown token {other}")),
        }
    }

    pub fn parse_array(j: &Json) -> R<Vec<Token>> {
        j.as_array().map(|a| a.iter().map(Token::parse).collect()).unwrap_or(Ok(vec![]))
    }

    pub fn list(owner: &Json, key: &str) -> R<Vec<Token>> {
        owner.get(key).map(Token::parse_array).unwrap_or(Ok(vec![]))
    }
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub is_ref: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Speaker {
    None,
    Char(String),
    Var(String),
}

#[derive(Clone, Debug)]
pub struct Tag {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub speaker: Speaker,
    pub text: Vec<Token>,
    pub tags: Vec<Tag>,
    pub glue: bool,
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    pub shown: Vec<Token>,
    pub after: Vec<Token>,
    pub sticky: bool,
    pub cond: Option<Expr>,
    pub fallback: bool,
    /// Node id, `@back` or none.
    pub to: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SetOp {
    pub target: String,
    pub op: String,
    pub value: Expr,
}

/// One command of a game event node: the game runs `name(args)`; `wait` pauses the dialogue until resumed.
#[derive(Clone, Debug)]
pub struct Command {
    pub name: String,
    pub args: Vec<Expr>,
    pub wait: bool,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Block {
        lines: Vec<Line>,
        choices: Vec<Choice>,
        includes: Vec<String>,
        next: Option<String>,
        params: Vec<Param>,
    },
    Set { ops: Vec<SetOp>, next: Option<String> },
    Condition { branches: Vec<(Expr, Option<String>)>, otherwise: Option<String> },
    Switch { value: Expr, cases: Vec<(Expr, Option<String>)>, default: Option<String> },
    Call { target: String, args: Vec<Expr>, next: Option<String> },
    Return { value: Option<Expr> },
    JumpVar { var: String },
    End,
    Function { params: Vec<Param>, next: Option<String> },
    Event { commands: Vec<Command>, next: Option<String> },
    /// Weighted random branch.
    Random { branches: Vec<(Expr, Option<String>)>, no_repeat: bool },
    /// Pauses until the game sends `signal` (or the host reports a timeout).
    WaitSignal { signal: String, timeout: Option<f64>, next: Option<String>, timeout_next: Option<String> },
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

impl Node {
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Block { .. } => "block",
            Kind::Set { .. } => "set",
            Kind::Condition { .. } => "condition",
            Kind::Switch { .. } => "switch",
            Kind::Call { .. } => "call",
            Kind::Return { .. } => "return",
            Kind::JumpVar { .. } => "jumpVar",
            Kind::End => "end",
            Kind::Function { .. } => "function",
            Kind::Event { .. } => "event",
            Kind::Random { .. } => "random",
            Kind::WaitSignal { .. } => "waitSignal",
        }
    }

    pub fn parse(j: &Json) -> R<Node> {
        let id = opt_s(j, "id").ok_or("node without id")?;
        let name = opt_s(j, "name").unwrap_or_else(|| id.clone());
        let ty = j.get("type").and_then(|t| t.as_str()).unwrap_or_default();
        let kind = match ty {
            "block" => Kind::Block {
                lines: arr(j, "lines").iter().map(parse_line).collect::<R<_>>()?,
                choices: arr(j, "choices").iter().map(parse_choice).collect::<R<_>>()?,
                includes: arr(j, "includes").iter().map(s).collect(),
                next: opt_s(j, "next"),
                params: parse_params(j),
            },
            "set" => Kind::Set {
                ops: arr(j, "ops")
                    .iter()
                    .map(|o| {
                        Ok(SetOp { target: s(&o["target"]), op: s(&o["op"]), value: Expr::parse(&o["value"])? })
                    })
                    .collect::<R<_>>()?,
                next: opt_s(j, "next"),
            },
            "condition" => Kind::Condition {
                branches: arr(j, "branches")
                    .iter()
                    .map(|b| Ok((Expr::parse(&b["cond"])?, opt_s(b, "to"))))
                    .collect::<R<_>>()?,
                otherwise: opt_s(j, "else"),
            },
            "switch" => Kind::Switch {
                value: Expr::parse(&j["value"])?,
                cases: arr(j, "cases")
                    .iter()
                    .map(|c| Ok((Expr::parse(&c["match"])?, opt_s(c, "to"))))
                    .collect::<R<_>>()?,
                default: opt_s(j, "default"),
            },
            "call" => Kind::Call {
                target: opt_s(j, "target").unwrap_or_default(),
                args: arr(j, "args").iter().map(Expr::parse).collect::<R<_>>()?,
                next: opt_s(j, "next"),
            },
            "return" => Kind::Return { value: Expr::parse_opt(j.get("value"))? },
            "jumpVar" => Kind::JumpVar { var: opt_s(j, "var").unwrap_or_default() },
            "end" => Kind::End,
            "function" => Kind::Function { params: parse_params(j), next: opt_s(j, "next") },
            "random" => Kind::Random {
                branches: arr(j, "branches")
                    .iter()
                    .map(|b| Ok((Expr::parse(&b["weight"])?, opt_s(b, "to"))))
                    .collect::<R<_>>()?,
                no_repeat: flag(j, "noRepeat"),
            },
            "waitSignal" => Kind::WaitSignal {
                signal: opt_s(j, "signal").unwrap_or_default(),
                timeout: j.get("timeout").and_then(|t| t.as_f64()),
                next: opt_s(j, "next"),
                timeout_next: opt_s(j, "timeoutNext"),
            },
            "event" => Kind::Event {
                commands: arr(j, "commands")
                    .iter()
                    .map(|c| {
                        Ok(Command {
                            name: s(&c["name"]),
                            args: arr(c, "args").iter().map(Expr::parse).collect::<R<_>>()?,
                            wait: flag(c, "wait"),
                        })
                    })
                    .collect::<R<_>>()?,
                next: opt_s(j, "next"),
            },
            other => return Err(format!("unknown node type {other}")),
        };
        Ok(Node { id, name, kind })
    }
}

fn parse_params(j: &Json) -> Vec<Param> {
    arr(j, "params").iter().map(|p| Param { name: s(&p["name"]), is_ref: flag(p, "ref") }).collect()
}

fn parse_line(j: &Json) -> R<Line> {
    let speaker = match j.get("speaker") {
        Some(sp) => match sp.get("kind").and_then(|k| k.as_str()) {
            Some("char") => Speaker::Char(s(&sp["id"])),
            Some("var") => Speaker::Var(s(&sp["name"])),
            _ => Speaker::None,
        },
        None => Speaker::None,
    };
    Ok(Line {
        speaker,
        text: Token::list(j, "text")?,
        tags: arr(j, "tags")
            .iter()
            .map(|t| Tag { key: s(&t["key"]), value: opt_s(t, "value").unwrap_or_default() })
            .collect(),
        glue: flag(j, "glue"),
    })
}

fn parse_choice(j: &Json) -> R<Choice> {
    Ok(Choice {
        id: opt_s(j, "id").unwrap_or_default(),
        shown: Token::list(j, "shown")?,
        after: Token::list(j, "after")?,
        sticky: flag(j, "sticky"),
        cond: Expr::parse_opt(j.get("cond"))?,
        fallback: flag(j, "fallback"),
        to: opt_s(j, "to"),
    })
}
