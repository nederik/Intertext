//! Reading/writing the game's Godot files: character `.tres` resources and `[DialogueFunction]` C# methods.
//! GDScript files are read by `gdscan`.

use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub id: String,
    pub display_name: String,
    pub is_main: bool,
    /// RGBA, 0..1
    pub color: [f64; 4],
    /// `res://` path of the portrait, if one exists.
    #[serde(default)]
    pub portrait: Option<String>,
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    let inner = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
    inner.replace("\\\"", "\"").replace("\\\\", "\\")
}

/// Script of the addon's character resource, which new characters use.
pub const CHARACTER_SCRIPT: &str = "res://addons/intertext/runtime/intertext_character.gd";

/// Parses a character `.tres`: the addon's `IntertextCharacter` (snake_case fields) or a C# `CharacterData`
/// resource (`Id`, `DisplayName`, `IsMainCharacter`, `NameColor`). Returns `None` for other resources.
pub fn parse_character_tres(text: &str) -> Option<Character> {
    if !text.contains("IntertextCharacter") && !text.contains("CharacterData") {
        return None;
    }
    let mut c = Character { id: String::new(), display_name: String::new(), is_main: false, color: [1.0, 1.0, 1.0, 1.0], portrait: None };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "Id" | "id" => c.id = unquote(v),
            "DisplayName" | "display_name" => c.display_name = unquote(v),
            "IsMainCharacter" | "is_main" => c.is_main = v.trim() == "true",
            "NameColor" | "color" => {
                let inner = v.trim().trim_start_matches("Color(").trim_end_matches(')');
                let parts: Vec<f64> = inner.split(',').filter_map(|p| p.trim().parse().ok()).collect();
                if parts.len() >= 3 {
                    c.color = [parts[0], parts[1], parts[2], *parts.get(3).unwrap_or(&1.0)];
                }
            }
            _ => {}
        }
    }
    if c.id.is_empty() {
        None
    } else {
        if c.display_name.is_empty() {
            c.display_name = c.id.clone();
        }
        Some(c)
    }
}

fn num(f: f64) -> String {
    let r = (f * 100.0).round() / 100.0;
    let s = format!("{r}");
    if s.contains('.') { s } else { format!("{s}.0") }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Writes an `IntertextCharacter` `.tres` (the addon's character resource).
pub fn character_tres(c: &Character) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "[gd_resource type=\"Resource\" script_class=\"IntertextCharacter\" load_steps=2 format=3]\n");
    let _ = writeln!(s, "[ext_resource type=\"Script\" path=\"{CHARACTER_SCRIPT}\" id=\"1_script\"]\n");
    let _ = writeln!(s, "[resource]");
    let _ = writeln!(s, "script = ExtResource(\"1_script\")");
    let _ = writeln!(s, "id = {}", quote(&c.id));
    let _ = writeln!(s, "display_name = {}", quote(&c.display_name));
    let _ = writeln!(s, "is_main = {}", if c.is_main { "true" } else { "false" });
    let _ = writeln!(s, "color = Color({}, {}, {}, {})", num(c.color[0]), num(c.color[1]), num(c.color[2]), num(c.color[3]));
    s
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameFunction {
    pub name: String,
    /// Parameter types: int, float, bool, str, list, node
    pub params: Vec<String>,
    pub returns: String,
    /// Source file (relative), for display.
    pub file: String,
    /// GDScript only: the `res://` script and the static method the runtime calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

fn map_type(t: &str) -> &'static str {
    match t.trim() {
        "int" | "long" | "short" | "byte" => "int",
        "float" | "double" => "float",
        "bool" => "bool",
        "string" => "str",
        "void" => "none",
        "Value" | "Intertext.Runtime.Value" => "any",
        _ => "any",
    }
}

/// Finds `[DialogueFunction]` / `[DialogueFunction("name")]` static methods in a C# source file.
pub fn scan_dialogue_functions(source: &str, file: &str) -> Vec<GameFunction> {
    let mut out = vec![];
    let mut rest = source;
    while let Some(pos) = rest.find("[DialogueFunction") {
        // Skip mentions inside comments (`//`, `///`, `*`).
        let line_start = rest[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let prefix = rest[line_start..pos].trim_start();
        if prefix.starts_with("//") || prefix.starts_with('*') || prefix.starts_with("/*") {
            rest = &rest[pos + 1..];
            continue;
        }
        let after = &rest[pos + "[DialogueFunction".len()..];
        let Some(close) = after.find(']') else { break };
        let attr = &after[..close];
        let explicit = attr.split('"').nth(1).map(str::to_string);
        let sig_area = &after[close + 1..];
        let Some(paren) = sig_area.find('(') else { break };
        let head = &sig_area[..paren];
        let words: Vec<&str> = head.split_whitespace().collect();
        let Some(paren_end) = sig_area[paren..].find(')') else { break };
        let params_src = &sig_area[paren + 1..paren + paren_end];
        if words.len() >= 2 && words.contains(&"static") {
            let method = words[words.len() - 1];
            let ret = words[words.len() - 2];
            let params = params_src
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| {
                    let ty = p.split_whitespace().rev().nth(1).unwrap_or("Value");
                    map_type(ty).to_string()
                })
                .collect();
            out.push(GameFunction {
                name: explicit.unwrap_or_else(|| method.to_string()),
                params,
                returns: map_type(ret).to_string(),
                file: file.to_string(),
                script: None,
                method: None,
            });
        }
        rest = &sig_area[paren + paren_end..];
    }
    out
}

/// A parameter of a game event, as declared in C#.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EventParam {
    pub name: String,
    /// int, float, bool, str or any (enums: str)
    #[serde(rename = "type")]
    pub ty: String,
    /// `value` (typed in), `asset` (file picked from `folder`) or `enum` (one of `options`).
    pub kind: String,
    /// C# type name, used to find the enum declaration.
    #[serde(rename = "csType")]
    pub cs_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Picker values: asset paths (`res://…`) or enum member names. Filled after scanning.
    #[serde(default)]
    pub options: Vec<String>,
}

/// A `[DialogueEvent]` static method: a command the dialogue can send to the game.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameEventDecl {
    pub name: String,
    pub params: Vec<EventParam>,
    /// Default for "wait until done": `Wait = …` in the attribute, else true for methods returning a Task.
    pub wait: bool,
    pub file: String,
    /// GDScript only: the `res://` script and the static method the runtime calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

/// Splits on commas that are not inside brackets, parentheses, generics or quotes.
fn split_top(s: &str) -> Vec<&str> {
    let (mut depth, mut quote, mut start) = (0i32, false, 0usize);
    let mut out = vec![];
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => quote = !quote,
            '[' | '(' | '<' if !quote => depth += 1,
            ']' | ')' | '>' if !quote => depth -= 1,
            ',' if !quote && depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// Index of the `)` matching the `(` at `open`.
fn matching_paren(s: &str, open: usize) -> Option<usize> {
    let (mut depth, mut quote) = (0i32, false);
    for (i, ch) in s[open..].char_indices() {
        match ch {
            '"' => quote = !quote,
            '(' if !quote => depth += 1,
            ')' if !quote => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

fn in_comment(src: &str, pos: usize) -> bool {
    let line_start = src[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let prefix = src[line_start..pos].trim_start();
    prefix.starts_with("//") || prefix.starts_with('*') || prefix.starts_with("/*")
}

fn quoted(s: &str) -> Vec<String> {
    s.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

fn parse_event_param(p: &str) -> EventParam {
    // Leading attributes, e.g. [DialogueAsset("res://assets/audio", "*.ogg;*.wav")]
    let mut rest = p.trim();
    let (mut folder, mut pattern) = (None, None);
    while rest.starts_with('[') {
        let Some(end) = rest.find(']') else { break };
        let attr = &rest[1..end];
        if attr.trim_start().starts_with("DialogueAsset") {
            let q = quoted(attr);
            folder = q.first().cloned();
            pattern = Some(q.get(1).cloned().unwrap_or_else(|| "*".into()));
        }
        rest = rest[end + 1..].trim_start();
    }
    let decl = rest.split('=').next().unwrap_or("").trim();
    let words: Vec<&str> = decl.split_whitespace().collect();
    let name = words.last().copied().unwrap_or("value").to_string();
    let cs_type = if words.len() >= 2 { words[words.len() - 2] } else { "Value" }.to_string();
    let primitive = matches!(cs_type.as_str(), "int" | "long" | "short" | "byte" | "float" | "double" | "bool" | "string" | "Value");
    let (ty, kind) = if folder.is_some() {
        ("str".to_string(), "asset")
    } else if !primitive {
        // Resolved against enum declarations later; unknown types fall back to plain values.
        ("str".to_string(), "enum")
    } else {
        (map_type(&cs_type).to_string(), "value")
    };
    EventParam { name, ty, kind: kind.into(), cs_type, folder, pattern, options: vec![] }
}

/// Finds `[DialogueEvent]` / `[DialogueEvent("name", Wait = true)]` static methods in a C# source file.
pub fn scan_dialogue_events(source: &str, file: &str) -> Vec<GameEventDecl> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(rel) = source[from..].find("[DialogueEvent") {
        let pos = from + rel;
        from = pos + 1;
        if in_comment(source, pos) {
            continue;
        }
        let after = pos + "[DialogueEvent".len();
        // The attribute name must end here (not e.g. DialogueEventRegistry).
        if !matches!(source[after..].chars().next(), Some('(') | Some(']')) {
            continue;
        }
        let Some(close) = source[after..].find(']').map(|c| after + c) else { break };
        let attr_args = source[after..close].trim().trim_start_matches('(').trim_end_matches(')');
        let parts = split_top(attr_args);
        let explicit = parts.first().filter(|a| a.starts_with('"')).map(|a| a.trim_matches('"').to_string());
        let wait_attr = parts.iter().find_map(|a| {
            let (k, v) = a.split_once('=')?;
            (k.trim() == "Wait").then(|| v.trim() == "true")
        });
        let Some(open) = source[close..].find('(').map(|o| close + o) else { break };
        let words: Vec<&str> = source[close + 1..open].split_whitespace().collect();
        let Some(end) = matching_paren(source, open) else { break };
        if words.len() >= 2 && words.contains(&"static") {
            let method = words[words.len() - 1];
            let ret = words[words.len() - 2];
            out.push(GameEventDecl {
                name: explicit.unwrap_or_else(|| method.to_string()),
                params: split_top(&source[open + 1..end]).into_iter().map(parse_event_param).collect(),
                wait: wait_attr.unwrap_or(ret.starts_with("Task") || ret.contains(".Task")),
                file: file.to_string(),
                script: None,
                method: None,
            });
        }
        from = end;
    }
    out
}

/// A `[DialogueSignal] const string X = "name";` field: a signal the game can send to the dialogue.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameSignalDecl {
    pub name: String,
    /// The C# field (for display: `DialogueSignals.DoorOpened`).
    pub field: String,
    /// The `/// <summary>` text above it, if any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doc: String,
    pub file: String,
}

/// Finds `[DialogueSignal] public const string X = "name";` fields in a C# source file.
pub fn scan_dialogue_signals(source: &str, file: &str) -> Vec<GameSignalDecl> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(rel) = source[from..].find("[DialogueSignal") {
        let pos = from + rel;
        from = pos + 1;
        if in_comment(source, pos) {
            continue;
        }
        let after = pos + "[DialogueSignal".len();
        if !matches!(source[after..].chars().next(), Some('(') | Some(']')) {
            continue;
        }
        let Some(close) = source[after..].find(']').map(|c| after + c) else { break };
        let Some(semi) = source[close..].find(';').map(|s| close + s) else { break };
        let decl = &source[close + 1..semi];
        let Some((head, value)) = decl.split_once('=') else { continue };
        let words: Vec<&str> = head.split_whitespace().collect();
        let Some(name) = quoted(value).into_iter().next() else { continue };
        if !words.contains(&"const") || name.is_empty() {
            continue;
        }
        let field = words.last().copied().unwrap_or_default();
        let class = class_before(source, pos);
        out.push(GameSignalDecl {
            name,
            field: if class.is_empty() { field.to_string() } else { format!("{class}.{field}") },
            doc: doc_before(source, pos),
            file: file.to_string(),
        });
        from = semi;
    }
    out
}

/// Name of the last `class X` declared before `pos` (good enough for display).
fn class_before(src: &str, pos: usize) -> String {
    let head = &src[..pos];
    let Some(i) = head.rfind("class ") else { return String::new() };
    head[i + 6..].split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or_default().to_string()
}

/// The `///` doc comment lines right above the line at `pos`, with XML tags removed.
fn doc_before(src: &str, pos: usize) -> String {
    let line_start = src[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut lines = vec![];
    for l in src[..line_start].lines().rev() {
        let t = l.trim();
        match t.strip_prefix("///") {
            Some(d) => lines.push(d.trim().to_string()),
            None => break,
        }
    }
    lines.reverse();
    let mut text = lines.join(" ");
    while let (Some(a), Some(b)) = (text.find('<'), text.find('>')) {
        if b < a {
            break;
        }
        text.replace_range(a..=b, "");
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The names a story variable can take, from a field marked `[DialogueChoices("variable")]`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameChoicesDecl {
    pub variable: String,
    pub options: Vec<String>,
    /// The C# field (for display: `Weather.Winds`).
    pub field: String,
    pub file: String,
}

/// `s` without its `//` comments (a `//` inside a string stays).
fn without_comments(s: &str) -> String {
    s.lines()
        .map(|line| {
            let (mut quote, mut previous) = (false, ' ');
            for (i, ch) in line.char_indices() {
                if ch == '"' {
                    quote = !quote;
                } else if ch == '/' && previous == '/' && !quote {
                    return &line[..i - 1];
                }
                previous = ch;
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Index of the `;` that ends the statement `s` starts with.
fn statement_end(s: &str) -> Option<usize> {
    let (mut depth, mut quote) = (0i32, false);
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => quote = !quote,
            '{' | '(' | '[' if !quote => depth += 1,
            '}' | ')' | ']' if !quote => depth -= 1,
            ';' if !quote && depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

/// What is inside the list of an initializer: `{ … }`, `[ … ]` or `new[] { … }`.
fn list_body(value: &str) -> Option<&str> {
    let open = match value.find("[]") {
        Some(i) if !value[..i].contains(['{', '[']) => i + 2 + value[i + 2..].find('{')?,
        _ => value.find(['{', '['])?,
    };
    let shut = value.rfind(['}', ']'])?;
    (shut > open).then(|| &value[open + 1..shut])
}

/// Finds fields marked `[DialogueChoices("variable")]`. Each element of the field's list gives one name:
/// the string itself, or the first string of a `new(...)`.
pub fn scan_dialogue_choices(source: &str, file: &str) -> Vec<GameChoicesDecl> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(rel) = source[from..].find("[DialogueChoices(") {
        let pos = from + rel;
        from = pos + 1;
        if in_comment(source, pos) {
            continue;
        }
        let Some(close) = source[pos..].find(']').map(|c| pos + c) else { break };
        let Some(variable) = quoted(&source[pos..close]).into_iter().next() else { continue };
        let body = without_comments(&source[close + 1..]);
        let Some((head, value)) = statement_end(&body).and_then(|end| body[..end].split_once('=')) else { continue };
        let Some(items) = list_body(value) else { continue };
        let options: Vec<String> = split_top(items).into_iter().filter_map(|item| quoted(item).into_iter().next()).collect();
        if variable.is_empty() || options.is_empty() {
            continue;
        }
        let field = head.split_whitespace().last().unwrap_or_default();
        let class = class_before(source, pos);
        let field = if class.is_empty() { field.to_string() } else { format!("{class}.{field}") };
        out.push(GameChoicesDecl { variable, options, field, file: file.to_string() });
    }
    out
}

/// `enum Name { A, B = 2, C }` declarations: (name, member names).
pub fn scan_enums(source: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(rel) = source[from..].find("enum ") {
        let pos = from + rel;
        from = pos + 5;
        let word_start = pos == 0 || !source[..pos].chars().last().map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false);
        if !word_start || in_comment(source, pos) {
            continue;
        }
        let rest = &source[pos + 5..];
        let name: String = rest.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let (Some(open), Some(close)) = (rest.find('{'), rest.find('}')) else { continue };
        if name.is_empty() || close < open || rest[..open].contains(';') || rest[..open].contains('(') {
            continue;
        }
        let members = rest[open + 1..close]
            .split(',')
            .map(|m| m.split('=').next().unwrap_or("").trim())
            .map(|m| m.rsplit(']').next().unwrap_or(m).trim())
            .filter(|m| !m.is_empty() && m.chars().all(|c| c.is_alphanumeric() || c == '_'))
            .map(str::to_string)
            .collect::<Vec<_>>();
        out.push((name, members));
        from = pos + 5 + close;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_signals() {
        let src = r#"
            /// <code>[DialogueSignal] public const string Fake = "fake";</code>
            public static class DialogueSignals {
                /// <summary>A door opened.</summary>
                [DialogueSignal] public const string DoorOpened = "door_opened";

                [DialogueSignal]
                public const string ItemPicked = "item_picked";

                [DialogueSignal] public static string NotConst = "x";
            }"#;
        let s = scan_dialogue_signals(src, "scripts/s.cs");
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(s[0].name, "door_opened");
        assert_eq!(s[0].field, "DialogueSignals.DoorOpened");
        assert_eq!(s[0].doc, "A door opened.");
        assert_eq!(s[1].name, "item_picked");
        assert_eq!(s[1].doc, "");
    }

    #[test]
    fn tres_roundtrip() {
        let src = "[gd_resource type=\"Resource\" script_class=\"CharacterData\" load_steps=2 format=3]\n\n[ext_resource type=\"Script\" path=\"res://scripts/data/CharacterData.cs\" id=\"1_script\"]\n\n[resource]\nscript = ExtResource(\"1_script\")\nId = \"anne_marie\"\nDisplayName = \"Anne-Marie\"\nIsMainCharacter = true\nNameColor = Color(0.85, 0.55, 0.85, 1)\n";
        let c = parse_character_tres(src).unwrap();
        assert_eq!(c.id, "anne_marie");
        assert_eq!(c.display_name, "Anne-Marie");
        assert!(c.is_main);
        assert_eq!(c.color, [0.85, 0.55, 0.85, 1.0]);
        let again = parse_character_tres(&character_tres(&c)).unwrap();
        assert_eq!(again, c);
    }

    #[test]
    fn scans_choice_lists() {
        let src = r#"
            /// <code>[DialogueChoices("fake")]</code>
            public static class Weather {
                [DialogueChoices("season")]
                public static readonly Season[] Seasons =
                {
                    new("Spring", Mild), // the "first"; one
                    new("Winter", Cold, Rare: true),   // snow
                };
                [DialogueChoices("wind")]
                public static readonly Wind[] Winds = { new("North", "N", new[] { Cold, Strong }) };
                [DialogueChoices("mood")] public static readonly string[] Moods = new[] { "calm", "angry" };
                [DialogueChoices("side")] public static readonly string[] Sides = ["left", "right"];
            }"#;
        let found = scan_dialogue_choices(src, "Weather.cs");
        let names: Vec<(&str, Vec<&str>)> = found.iter().map(|c| (c.variable.as_str(), c.options.iter().map(String::as_str).collect())).collect();
        assert_eq!(names, [("season", vec!["Spring", "Winter"]), ("wind", vec!["North"]), ("mood", vec!["calm", "angry"]), ("side", vec!["left", "right"])]);
        assert_eq!(found[0].field, "Weather.Seasons");
    }

    #[test]
    fn scans_events_and_enums() {
        let src = r#"
            /// <code>[DialogueEvent("fake")] public static void Fake() {}</code>
            public enum Strength { Light, Heavy = 3, Huge }
            public static class Events {
                [DialogueEvent("play_sound")]
                public static void PlaySound([DialogueAsset("res://assets/audio", "*.ogg;*.wav")] string sound, float volume = 1f) { }

                [DialogueEvent("wait_seconds")]
                public static async Task WaitSeconds(double seconds) { await Task.Delay(1); }

                [DialogueEvent(Wait = false)]
                public static Task Shake(Strength strength) => Task.CompletedTask;
            }"#;
        let e = scan_dialogue_events(src, "scripts/e.cs");
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].name, "play_sound");
        assert!(!e[0].wait);
        assert_eq!(e[0].params.len(), 2);
        assert_eq!(e[0].params[0].name, "sound");
        assert_eq!(e[0].params[0].kind, "asset");
        assert_eq!(e[0].params[0].folder.as_deref(), Some("res://assets/audio"));
        assert_eq!(e[0].params[0].pattern.as_deref(), Some("*.ogg;*.wav"));
        assert_eq!(e[0].params[1].name, "volume");
        assert_eq!(e[0].params[1].ty, "float");
        assert_eq!(e[0].params[1].kind, "value");
        assert_eq!(e[1].name, "wait_seconds");
        assert!(e[1].wait);
        assert_eq!(e[1].params[0].ty, "float");
        assert_eq!(e[2].name, "Shake");
        assert!(!e[2].wait);
        assert_eq!(e[2].params[0].kind, "enum");
        assert_eq!(e[2].params[0].cs_type, "Strength");
        let enums = scan_enums(src);
        assert_eq!(enums, vec![("Strength".to_string(), vec!["Light".to_string(), "Heavy".into(), "Huge".into()])]);
    }

    #[test]
    fn scans_functions() {
        let src = r#"
            /// <summary>Finds and binds the static methods marked [DialogueFunction].</summary>
            /// <code>[DialogueFunction("fake")] public static long Fake() => 1;</code>
            public static class Dice {
                [DialogueFunction("roll_2d6")]
                public static long Roll2d6() => GD.RandRange(1, 6) + GD.RandRange(1, 6);

                [DialogueFunction]
                public static bool HasItem(string id, int count) { return true; }
            }"#;
        let f = scan_dialogue_functions(src, "scripts/x.cs");
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].name, "roll_2d6");
        assert_eq!(f[0].returns, "int");
        assert!(f[0].params.is_empty());
        assert_eq!(f[1].name, "HasItem");
        assert_eq!(f[1].params, vec!["str", "int"]);
        assert_eq!(f[1].returns, "bool");
    }
}
