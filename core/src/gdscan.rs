//! Reading what a GDScript file offers the story. GDScript has no user-defined annotations, so game code is
//! marked with tags in `##` doc comments right above the declaration:
//!
//! ```gdscript
//! ## Two six-sided dice.
//! ## @dialogue_function roll_2d6
//! static func roll_2d6() -> int: ...
//!
//! ## @dialogue_event play_sound
//! ## @dialogue_asset sound res://audio *.ogg;*.wav
//! static func play_sound(sound: String) -> void: ...
//!
//! ## @dialogue_event wait_seconds wait
//! static func wait_seconds(seconds: float) -> void: ...
//!
//! ## @dialogue_signal
//! const LAMP_RELIT := "lamp_relit"
//!
//! ## @dialogue_choices weather
//! const WEATHERS := ["rain", "sun"]
//! ```
//!
//! The name after the tag is optional (the function's own name is used). `wait` makes the dialogue wait
//! until an event's function returns (it may `await`). Enum parameters are offered as their member names.

use crate::godot::{EventParam, GameChoicesDecl, GameEventDecl, GameFunction, GameSignalDecl};

/// Everything found in one GDScript file.
#[derive(Default, Debug)]
pub struct GdScan {
    pub functions: Vec<GameFunction>,
    pub events: Vec<GameEventDecl>,
    pub signals: Vec<GameSignalDecl>,
    pub choices: Vec<GameChoicesDecl>,
    /// `enum Name { A, B }` declarations: (name, member names).
    pub enums: Vec<(String, Vec<String>)>,
}

fn map_type(t: Option<&str>) -> &'static str {
    match t.map(str::trim) {
        Some("int") => "int",
        Some("float") => "float",
        Some("bool") => "bool",
        Some("String") | Some("StringName") => "str",
        Some("void") => "none",
        _ => "any",
    }
}

fn is_primitive(t: &str) -> bool {
    matches!(t, "int" | "float" | "bool" | "String" | "StringName" | "Variant" | "")
}

/// `name: Type = default`, `name := default` or `name` → (name, type).
fn split_param(p: &str) -> (String, Option<String>) {
    let decl = p.split('=').next().unwrap_or("").trim();
    match decl.split_once(':') {
        Some((n, t)) if !t.trim().is_empty() => (n.trim().to_string(), Some(t.trim().to_string())),
        Some((n, _)) => (n.trim().to_string(), None),
        None => (decl.to_string(), None),
    }
}

fn quoted(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' || c == '\'' {
            let mut v = String::new();
            while let Some(d) = chars.next() {
                if d == '\\' {
                    if let Some(e) = chars.next() {
                        v.push(e);
                    }
                } else if d == c {
                    break;
                } else {
                    v.push(d);
                }
            }
            out.push(v);
        }
    }
    out
}

/// The text of `line` without a trailing `# comment` (outside strings).
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    for (i, c) in line.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (None, '"') | (None, '\'') => quote = Some(c),
            (None, '#') => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Reads one declaration that may continue over several lines until its brackets close. Returns the text
/// and the index of its last line.
fn gather(lines: &[&str], start: usize, open: char, close: char) -> (String, usize) {
    let (mut text, mut depth, mut seen, mut i) = (String::new(), 0i32, false, start);
    loop {
        let l = strip_comment(lines[i]);
        text.push_str(l);
        text.push('\n');
        for c in l.chars() {
            if c == open {
                depth += 1;
                seen = true;
            } else if c == close {
                depth -= 1;
            }
        }
        if !seen || depth <= 0 || i + 1 >= lines.len() {
            return (text, i);
        }
        i += 1;
    }
}

/// Scans one GDScript file. `file` is its path relative to the project (for display), `res` its `res://` path.
pub fn scan(source: &str, file: &str, res: &str) -> GdScan {
    let mut out = GdScan::default();
    let lines: Vec<&str> = source.lines().collect();
    let class = lines
        .iter()
        .find_map(|l| l.trim().strip_prefix("class_name ").map(|r| r.split_whitespace().next().unwrap_or("").to_string()))
        .unwrap_or_else(|| file.rsplit('/').next().unwrap_or(file).trim_end_matches(".gd").to_string());
    let mut doc: Vec<String> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if let Some(d) = t.strip_prefix("##") {
            doc.push(d.trim().to_string());
            i += 1;
            continue;
        }
        let tags: Vec<Vec<&str>> = doc.iter().filter(|d| d.starts_with("@dialogue_")).map(|d| d.split_whitespace().collect()).collect();
        let text: String = doc.iter().filter(|d| !d.starts_with('@')).cloned().collect::<Vec<_>>().join(" ");
        let tag = |name: &str| tags.iter().find(|w| w[0] == name);

        if let Some(rest) = t.strip_prefix("enum ") {
            let (decl, end) = gather(&lines, i, '{', '}');
            let name: String = rest.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if let (false, Some(open), Some(close)) = (name.is_empty(), decl.find('{'), decl.rfind('}')) {
                let members = decl[open + 1..close]
                    .split(',')
                    .map(|m| m.split('=').next().unwrap_or("").trim().to_string())
                    .filter(|m| !m.is_empty() && m.chars().all(|c| c.is_alphanumeric() || c == '_'))
                    .collect();
                out.enums.push((name, members));
            }
            doc.clear();
            i = end + 1;
            continue;
        }

        let func = t.strip_prefix("static func ").or_else(|| t.strip_prefix("func "));
        if let (Some(_), true) = (func, tag("@dialogue_function").is_some() || tag("@dialogue_event").is_some()) {
            let (decl, end) = gather(&lines, i, '(', ')');
            let decl = decl.replace('\n', " ");
            let after_func = decl.split_once("func ").map(|(_, r)| r).unwrap_or("");
            let method: String = after_func.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let params_src = match (decl.find('('), decl.rfind(')')) {
                (Some(a), Some(b)) if b > a => &decl[a + 1..b],
                _ => "",
            };
            let ret = decl.rsplit_once("->").map(|(_, r)| r.trim().trim_end_matches(':').trim().to_string());
            let params: Vec<(String, Option<String>)> = params_src.split(',').map(str::trim).filter(|p| !p.is_empty()).map(split_param).collect();
            if !method.is_empty() {
                if let Some(w) = tag("@dialogue_function") {
                    out.functions.push(GameFunction {
                        name: w.get(1).map(|s| s.to_string()).unwrap_or_else(|| method.clone()),
                        params: params.iter().map(|(_, ty)| map_type(ty.as_deref()).to_string()).collect(),
                        returns: map_type(ret.as_deref()).to_string(),
                        file: file.to_string(),
                        script: Some(res.to_string()),
                        method: Some(method.clone()),
                    });
                }
                if let Some(w) = tag("@dialogue_event") {
                    let words: Vec<&str> = w[1..].to_vec();
                    let explicit = words.iter().find(|x| **x != "wait" && **x != "nowait").map(|s| s.to_string());
                    let assets: Vec<&Vec<&str>> = tags.iter().filter(|w| w[0] == "@dialogue_asset").collect();
                    out.events.push(GameEventDecl {
                        name: explicit.unwrap_or_else(|| method.clone()),
                        params: params
                            .iter()
                            .map(|(name, ty)| {
                                let asset = assets.iter().find(|a| a.get(1) == Some(&name.as_str()));
                                let ty_name = ty.clone().unwrap_or_default();
                                let (t, kind) = if asset.is_some() {
                                    ("str".to_string(), "asset")
                                } else if !is_primitive(&ty_name) {
                                    // Resolved against enum declarations later; anything else becomes a typed-in value.
                                    ("str".to_string(), "enum")
                                } else {
                                    (map_type(ty.as_deref()).to_string(), "value")
                                };
                                EventParam {
                                    name: name.clone(),
                                    ty: t,
                                    kind: kind.into(),
                                    cs_type: ty_name,
                                    folder: asset.and_then(|a| a.get(2)).map(|s| s.to_string()),
                                    pattern: asset.map(|a| a.get(3).map(|s| s.to_string()).unwrap_or_else(|| "*".into())),
                                    options: vec![],
                                }
                            })
                            .collect(),
                        wait: words.contains(&"wait"),
                        file: file.to_string(),
                        script: Some(res.to_string()),
                        method: Some(method.clone()),
                    });
                }
            }
            doc.clear();
            i = end + 1;
            continue;
        }

        if let Some(rest) = t.strip_prefix("const ") {
            let field: String = rest.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if tag("@dialogue_signal").is_some() {
                let value = strip_comment(rest).split_once('=').map(|(_, v)| v).unwrap_or("");
                if let Some(name) = quoted(value).into_iter().next().filter(|n| !n.is_empty()) {
                    out.signals.push(GameSignalDecl { name, field: format!("{class}.{field}"), doc: text.clone(), file: file.to_string() });
                }
            }
            if let Some(w) = tag("@dialogue_choices") {
                let (decl, end) = gather(&lines, i, '[', ']');
                let value = decl.split_once('=').map(|(_, v)| v).unwrap_or("");
                let options = quoted(value);
                if let (Some(variable), false) = (w.get(1), options.is_empty()) {
                    out.choices.push(GameChoicesDecl { variable: variable.to_string(), options, field: format!("{class}.{field}"), file: file.to_string() });
                }
                doc.clear();
                i = end + 1;
                continue;
            }
        }
        doc.clear();
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"class_name StoryApi
extends RefCounted

enum Sound { THUNDER, WAVES = 3,
    GULLS }

## Two six-sided dice.
## @dialogue_function roll_2d6
static func roll_2d6() -> int:
	return 7

## @dialogue_function
static func greet(name: String, times := 2) -> String:
	return name

## @dialogue_event play_sound
## @dialogue_asset clip res://audio *.ogg
static func play_sound(clip: String, sound: Sound, volume: float = 1.0) -> void:
	pass

## @dialogue_event wait_seconds wait
static func wait_seconds(
		seconds: float) -> void:
	await Engine.get_main_loop().create_timer(seconds).timeout

## Not marked: ignored.
static func helper() -> int:
	return 1

## The lamp is lit again.
## @dialogue_signal
const LAMP_RELIT := "lamp_relit"

## @dialogue_choices weather
const WEATHERS := [
	"rain", # wet
	"sun",
]
"#;

    #[test]
    fn finds_everything() {
        let s = scan(SRC, "scripts/story_api.gd", "res://scripts/story_api.gd");
        let f: Vec<(&str, &str, Vec<String>, &str)> = s.functions.iter().map(|f| (f.name.as_str(), f.method.as_deref().unwrap(), f.params.clone(), f.returns.as_str())).collect();
        assert_eq!(f, [("roll_2d6", "roll_2d6", vec![], "int"), ("greet", "greet", vec!["str".to_string(), "any".to_string()], "str")]);
        assert_eq!(s.functions[0].script.as_deref(), Some("res://scripts/story_api.gd"));

        assert_eq!(s.events.len(), 2);
        let play = &s.events[0];
        assert_eq!((play.name.as_str(), play.wait), ("play_sound", false));
        assert_eq!(play.params[0].kind, "asset");
        assert_eq!(play.params[0].folder.as_deref(), Some("res://audio"));
        assert_eq!(play.params[0].pattern.as_deref(), Some("*.ogg"));
        assert_eq!((play.params[1].kind.as_str(), play.params[1].cs_type.as_str()), ("enum", "Sound"));
        assert_eq!((play.params[2].kind.as_str(), play.params[2].ty.as_str()), ("value", "float"));
        let wait = &s.events[1];
        assert_eq!((wait.name.as_str(), wait.wait, wait.params.len()), ("wait_seconds", true, 1));

        assert_eq!(s.signals.len(), 1);
        assert_eq!((s.signals[0].name.as_str(), s.signals[0].field.as_str(), s.signals[0].doc.as_str()), ("lamp_relit", "StoryApi.LAMP_RELIT", "The lamp is lit again."));
        assert_eq!(s.choices.len(), 1);
        assert_eq!(s.choices[0].options, ["rain", "sun"]);
        assert_eq!(s.choices[0].variable, "weather");
        assert_eq!(s.enums, [("Sound".to_string(), vec!["THUNDER".to_string(), "WAVES".to_string(), "GULLS".to_string()])]);
    }
}
