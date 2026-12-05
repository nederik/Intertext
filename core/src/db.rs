//! Loaded dialogue database (manifest + nodes).

use crate::ast::{Node, R};
use crate::value::{format_float, Value};
use serde_json::Value as Json;
use std::collections::HashMap;

pub const SCHEMA: i64 = 1;

#[derive(Clone, Debug)]
pub struct VariableDef {
    pub name: String,
    pub initial: Value,
    pub is_const: bool,
    /// Scene-local: the scene (root node id) whose start resets it. Not a game-state global.
    pub scene: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ListDef {
    pub name: String,
    pub items: Vec<String>,
    pub initial: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Database {
    pub start: Option<String>,
    pub variables: Vec<VariableDef>,
    pub lists: Vec<ListDef>,
    nodes: HashMap<String, Node>,
    by_name: HashMap<String, String>,
    item_order: HashMap<String, (usize, usize)>,
}

impl Database {
    /// `{ "manifest": {...}, "nodes": [...] }`
    pub fn from_bundle(j: &Json) -> R<Database> {
        let mut db = Database::default();
        db.read_manifest(&j["manifest"])?;
        db.read_nodes(&j["nodes"])?;
        Ok(db)
    }

    pub fn from_bundle_str(s: &str) -> R<Database> {
        let j: Json = serde_json::from_str(s).map_err(|e| e.to_string())?;
        Database::from_bundle(&j)
    }

    fn read_manifest(&mut self, m: &Json) -> R<()> {
        if m.get("schema").and_then(|s| s.as_i64()) != Some(SCHEMA) {
            return Err(format!("manifest: unsupported schema (expected {SCHEMA})"));
        }
        self.start = m.get("start").and_then(|s| s.as_str()).map(str::to_string);
        for v in m.get("variables").and_then(|v| v.as_array()).into_iter().flatten() {
            self.variables.push(VariableDef {
                name: v["name"].as_str().unwrap_or_default().to_string(),
                initial: Value::from_json(&v["value"])?,
                is_const: v.get("const").and_then(|c| c.as_bool()).unwrap_or(false),
                scene: v.get("scene").and_then(|s| s.as_str()).filter(|s| !s.is_empty()).map(str::to_string),
            });
        }
        let strs = |j: &Json| -> Vec<String> {
            j.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
        };
        for l in m.get("lists").and_then(|v| v.as_array()).into_iter().flatten() {
            self.lists.push(ListDef {
                name: l["name"].as_str().unwrap_or_default().to_string(),
                items: strs(&l["items"]),
                initial: strs(&l["initial"]),
            });
        }
        for (li, l) in self.lists.iter().enumerate() {
            for (ii, item) in l.items.iter().enumerate() {
                self.item_order.insert(format!("{}.{}", l.name, item), (li, ii + 1));
            }
        }
        Ok(())
    }

    fn read_nodes(&mut self, nodes: &Json) -> R<()> {
        for n in nodes.as_array().into_iter().flatten() {
            let node = Node::parse(n)?;
            self.by_name.entry(node.name.clone()).or_insert_with(|| node.id.clone());
            self.nodes.insert(node.id.clone(), node);
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn find(&self, id_or_name: &str) -> Option<&Node> {
        self.nodes.get(id_or_name).or_else(|| self.by_name.get(id_or_name).and_then(|id| self.nodes.get(id)))
    }

    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.values()
    }

    pub fn get_const(&self, name: &str) -> Option<&Value> {
        self.variables.iter().find(|v| v.is_const && v.name == name).map(|v| &v.initial)
    }

    pub fn is_const(&self, name: &str) -> bool {
        self.get_const(name).is_some()
    }

    pub fn initial_globals(&self) -> Vec<(String, Value)> {
        let mut out: Vec<(String, Value)> =
            self.variables.iter().filter(|v| !v.is_const && v.scene.is_none()).map(|v| (v.name.clone(), v.initial.clone())).collect();
        for l in &self.lists {
            out.push((l.name.clone(), Value::list(l.initial.iter().map(|i| format!("{}.{}", l.name, i)))));
        }
        out
    }

    /// The scene-local variable definition named `name`, if it is one.
    pub fn scene_var(&self, name: &str) -> Option<&VariableDef> {
        self.variables.iter().find(|v| v.scene.is_some() && v.name == name)
    }

    /// Scene-local variables reset when node `id` starts.
    pub fn scene_vars_of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a VariableDef> + 'a {
        self.variables.iter().filter(move |v| v.scene.as_deref() == Some(id))
    }

    pub fn ordinal(&self, item: &str) -> usize {
        self.item_order.get(item).map(|o| o.1).unwrap_or(0)
    }

    pub fn sort_items<'a, I: IntoIterator<Item = &'a String>>(&self, items: I) -> Vec<String> {
        let mut v: Vec<&String> = items.into_iter().collect();
        v.sort_by(|a, b| {
            let ka = self.item_order.get(*a).copied().unwrap_or((usize::MAX, 0));
            let kb = self.item_order.get(*b).copied().unwrap_or((usize::MAX, 0));
            ka.cmp(&kb).then_with(|| a.cmp(b))
        });
        v.into_iter().cloned().collect()
    }

    pub fn list_of(&self, item: &str) -> Option<&ListDef> {
        self.item_order.get(item).map(|o| &self.lists[o.0])
    }

    pub fn format(&self, v: &Value) -> String {
        match v {
            Value::Int(i) => i.to_string(),
            Value::Float(f) => format_float(*f),
            Value::Bool(b) => if *b { "true".into() } else { "false".into() },
            Value::Str(s) => s.clone(),
            Value::Node(None) => String::new(),
            Value::Node(Some(id)) => self.get(id).map(|n| n.name.clone()).unwrap_or_else(|| id.clone()),
            Value::List(items) => self
                .sort_items(items)
                .iter()
                .map(|i| match i.find('.') {
                    Some(p) => i[p + 1..].to_string(),
                    None => i.clone(),
                })
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}
