//! Dialogue values. See `docs/runtime-format.md` ("Values").

use serde_json::{json, Value as Json};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// Node reference; `None` is the empty reference.
    Node(Option<String>),
    /// Set of qualified items (`list.item`).
    List(BTreeSet<String>),
}

impl Value {
    pub const ZERO: Value = Value::Int(0);

    pub fn list<I: IntoIterator<Item = S>, S: Into<String>>(items: I) -> Value {
        Value::List(items.into_iter().map(Into::into).collect())
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Float(_))
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            Value::Int(i) => *i as f64,
            Value::Float(f) => *f,
            _ => 0.0,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Node(n) => n.as_deref().is_some_and(|s| !s.is_empty()),
        }
    }

    pub fn from_json(j: &Json) -> Result<Value, String> {
        let obj = j.as_object().ok_or("value must be an object")?;
        if let Some(v) = obj.get("int") {
            return v.as_i64().map(Value::Int).ok_or_else(|| "bad int".into());
        }
        if let Some(v) = obj.get("float") {
            return v.as_f64().map(Value::Float).ok_or_else(|| "bad float".into());
        }
        if let Some(v) = obj.get("bool") {
            return v.as_bool().map(Value::Bool).ok_or_else(|| "bad bool".into());
        }
        if let Some(v) = obj.get("str") {
            return Ok(Value::Str(v.as_str().unwrap_or_default().to_string()));
        }
        if let Some(v) = obj.get("node") {
            return Ok(Value::Node(v.as_str().map(str::to_string)));
        }
        if let Some(v) = obj.get("list") {
            let items = v.as_array().ok_or("bad list")?;
            return Ok(Value::List(items.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()));
        }
        Err("unknown value tag".into())
    }

    pub fn to_json(&self) -> Json {
        match self {
            Value::Int(i) => json!({ "int": i }),
            Value::Float(f) => json!({ "float": f }),
            Value::Bool(b) => json!({ "bool": b }),
            Value::Str(s) => json!({ "str": s }),
            Value::Node(n) => json!({ "node": n }),
            Value::List(l) => json!({ "list": l.iter().collect::<Vec<_>>() }),
        }
    }
}

/// Shortest round-trip decimal without exponent; matches the C# runtime.
pub fn format_float(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f == f64::INFINITY {
        "inf".into()
    } else if f == f64::NEG_INFINITY {
        "-inf".into()
    } else {
        format!("{f}")
    }
}
