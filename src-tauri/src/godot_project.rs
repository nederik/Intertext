//! Godot project access: settings, project file, characters, game functions, save chain.

use crate::git::{self, GitResult};
use intertext_core::export::{self, ExportFile};
use intertext_core::gdscan;
use intertext_core::godot::{self, Character, GameEventDecl, GameFunction};
use intertext_core::summary::commit_message;
use intertext_core::validate::{has_errors, validate, Problem};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::fs;
use std::path::{Path, PathBuf};

/// The story file inside a Godot project.
pub const PROJECT_FILE: &str = "narrative/story.intertext";
const MAX_RECENT: usize = 10;

// ---------------- settings ----------------

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The project opened last; Intertext reopens it on start.
    pub last_root: Option<String>,
    /// Recently opened projects, newest first.
    #[serde(default)]
    pub recent: Vec<String>,
}

/// Settings, the recovery draft and `control.json`: `%APPDATA%\Intertext` on Windows,
/// `~/Library/Application Support/Intertext` on macOS, `$XDG_CONFIG_HOME/intertext` (usually `~/.config/intertext`)
/// elsewhere. The Godot addon and the game runtimes look in the same place.
pub(crate) fn app_dir() -> PathBuf {
    // Tests point this elsewhere so they never touch the real settings or recovery draft.
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(dir) = env("INTERTEXT_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(windows) {
        if let Some(base) = env("APPDATA") {
            return PathBuf::from(base).join("Intertext");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = env("HOME") {
            return PathBuf::from(home).join("Library/Application Support/Intertext");
        }
    } else if let Some(base) = env("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".config"))) {
        return base.join("intertext");
    }
    std::env::temp_dir().join("Intertext")
}

/// The project given on the command line (`--project <folder>`); it wins over the last one opened.
static STARTUP_PROJECT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn set_startup_project(path: String) {
    let _ = STARTUP_PROJECT.set(path);
}

pub fn load_settings() -> Settings {
    let mut s: Settings = fs::read_to_string(app_dir().join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    if let Some(start) = STARTUP_PROJECT.get() {
        s.last_root = Some(start.clone());
    }
    if let Some(last) = s.last_root.clone() {
        if !s.recent.iter().any(|r| same_path(r, &last)) {
            s.recent.insert(0, last);
        }
    }
    s
}

fn same_path(a: &str, b: &str) -> bool {
    let norm = |p: &str| p.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// Remembers `path` as the last opened project and moves it to the top of the recent list.
pub fn remember_project(path: &str) -> Result<Settings, String> {
    let mut s = load_settings();
    s.recent.retain(|r| !same_path(r, path));
    s.recent.insert(0, path.to_string());
    s.recent.truncate(MAX_RECENT);
    s.last_root = Some(path.to_string());
    save_settings(&s)?;
    Ok(s)
}

/// Removes a project from the recent list (the folder itself is untouched).
pub fn forget_project(path: &str) -> Result<Settings, String> {
    let mut s = load_settings();
    s.recent.retain(|r| !same_path(r, path));
    if s.last_root.as_deref().is_some_and(|l| same_path(l, path)) {
        s.last_root = s.recent.first().cloned();
    }
    save_settings(&s)?;
    Ok(s)
}

pub fn save_settings(s: &Settings) -> Result<(), String> {
    fs::create_dir_all(app_dir()).map_err(|e| e.to_string())?;
    fs::write(app_dir().join("settings.json"), serde_json::to_string_pretty(s).unwrap()).map_err(|e| e.to_string())
}

pub fn check_root(root: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(root);
    if p.join("project.godot").exists() {
        Ok(p)
    } else {
        Err(format!("{root} is not a Godot project (project.godot not found)"))
    }
}

// ---------------- files ----------------

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("intertext-tmp");
    fs::write(&tmp, content).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes only if the content changed (avoids needless Godot reimports and git noise).
fn write_if_changed(path: &Path, content: &str) -> Result<bool, String> {
    if fs::read_to_string(path).map(|old| old == content).unwrap_or(false) {
        return Ok(false);
    }
    write_atomic(path, content)?;
    Ok(true)
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

// ---------------- godot data ----------------

pub fn load_characters(root: &Path) -> Vec<Character> {
    let mut out = vec![];
    let dir = root.join("data").join("characters");
    let Ok(entries) = fs::read_dir(&dir) else { return out };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("tres") {
            continue;
        }
        if let Some(mut c) = fs::read_to_string(&p).ok().and_then(|t| godot::parse_character_tres(&t)) {
            for ext in ["png", "jpg", "jpeg", "webp"] {
                let rel = format!("assets/portraits/{}.{ext}", c.id);
                if root.join(&rel).exists() {
                    c.portrait = Some(rel);
                    break;
                }
            }
            out.push(c);
        }
    }
    out.sort_by(|a, b| (!a.is_main, a.display_name.to_lowercase()).cmp(&(!b.is_main, b.display_name.to_lowercase())));
    out
}

/// Typed accessors to write: C# for a project with a `.csproj`, GDScript otherwise.
pub fn languages(root: &Path) -> export::Langs {
    let csharp = fs::read_dir(root)
        .map(|it| it.flatten().any(|e| e.path().extension().and_then(|x| x.to_str()) == Some("csproj")))
        .unwrap_or(false);
    export::Langs { csharp, gdscript: !csharp }
}

/// What Intertext reads from the Godot project's C# code.
pub struct GodotCode {
    pub functions: Vec<GameFunction>,
    pub events: Vec<GameEventDecl>,
    pub signals: Vec<godot::GameSignalDecl>,
    pub choices: Vec<godot::GameChoicesDecl>,
}

/// Scans `scripts/**/*.cs` for `[DialogueFunction]` and `[DialogueEvent]` methods (and the enums their
/// parameters use), and lists the files that `[DialogueAsset]` parameters can pick from.
pub fn scan_godot_code(root: &Path) -> GodotCode {
    #[derive(Default)]
    struct Found {
        functions: Vec<GameFunction>,
        events: Vec<GameEventDecl>,
        signals: Vec<godot::GameSignalDecl>,
        choices: Vec<godot::GameChoicesDecl>,
        enums: Vec<(String, Vec<String>)>,
    }
    fn walk(dir: &Path, root: &Path, out: &mut Found) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with('.') && !matches!(name.as_str(), "addons" | "bin" | "obj" | "tests" | "generated" | "node_modules" | "dialogues") {
                    walk(&p, root, out);
                }
            } else if name.ends_with(".gd") {
                if let Ok(src) = fs::read_to_string(&p) {
                    if src.contains("@dialogue_") || src.contains("enum ") {
                        let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                        let found = gdscan::scan(&src, &rel, &format!("res://{rel}"));
                        out.functions.extend(found.functions);
                        out.events.extend(found.events);
                        out.signals.extend(found.signals);
                        out.choices.extend(found.choices);
                        out.enums.extend(found.enums);
                    }
                }
            } else if name.ends_with(".cs") {
                if let Ok(src) = fs::read_to_string(&p) {
                    let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                    if src.contains("[DialogueFunction") {
                        out.functions.extend(godot::scan_dialogue_functions(&src, &rel));
                    }
                    if src.contains("[DialogueEvent") {
                        out.events.extend(godot::scan_dialogue_events(&src, &rel));
                    }
                    if src.contains("[DialogueSignal") {
                        out.signals.extend(godot::scan_dialogue_signals(&src, &rel));
                    }
                    if src.contains("[DialogueChoices") {
                        out.choices.extend(godot::scan_dialogue_choices(&src, &rel));
                    }
                    if src.contains("enum ") {
                        out.enums.extend(godot::scan_enums(&src));
                    }
                }
            }
        }
    }
    let mut found = Found::default();
    walk(root, root, &mut found);
    found.functions.sort_by(|a, b| a.name.cmp(&b.name));
    found.functions.dedup_by(|a, b| a.name == b.name);
    found.events.sort_by(|a, b| a.name.cmp(&b.name));
    found.events.dedup_by(|a, b| a.name == b.name);
    found.signals.sort_by(|a, b| a.name.cmp(&b.name));
    found.signals.dedup_by(|a, b| a.name == b.name);
    found.choices.sort_by(|a, b| a.variable.cmp(&b.variable));
    found.choices.dedup_by(|a, b| a.variable == b.variable);
    for ev in &mut found.events {
        for p in &mut ev.params {
            match p.kind.as_str() {
                "asset" => p.options = list_assets(root, p.folder.as_deref().unwrap_or("res://"), p.pattern.as_deref().unwrap_or("*")),
                "enum" => match found.enums.iter().find(|(n, _)| *n == p.cs_type) {
                    Some((_, members)) => p.options = members.clone(),
                    // Not an enum we can see: a plain typed-in value.
                    None => {
                        p.kind = "value".into();
                        p.ty = "any".into();
                    }
                },
                _ => {}
            }
        }
    }
    GodotCode { functions: found.functions, events: found.events, signals: found.signals, choices: found.choices }
}

/// `*` and `?` wildcards, case-insensitive (Windows file names).
fn wildcard(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// Files under a `res://` folder matching `pattern` ("*.ogg;*.wav"), as sorted `res://` paths.
/// Skips Godot's own files (`.import`, `.uid`, `.godot/`) and folders Godot ignores (`.gdignore`).
pub fn list_assets(root: &Path, folder: &str, pattern: &str) -> Vec<String> {
    const MAX: usize = 5000;
    let patterns: Vec<&str> = pattern.split(';').map(str::trim).filter(|p| !p.is_empty()).collect();
    let rel = folder.trim_start_matches("res://").trim_matches('/');
    let mut out = vec![];
    fn walk(dir: &Path, root: &Path, patterns: &[&str], out: &mut Vec<String>) {
        if out.len() >= MAX || dir.join(".gdignore").exists() {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with('.') {
                    walk(&p, root, patterns, out);
                }
            } else if !name.ends_with(".import") && !name.ends_with(".uid") && (patterns.is_empty() || patterns.iter().any(|pt| wildcard(pt, &name))) {
                let r = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                out.push(format!("res://{r}"));
                if out.len() >= MAX {
                    return;
                }
            }
        }
    }
    walk(&root.join(rel), root, &patterns, &mut out);
    out
}

fn default_mock(returns: &str) -> Json {
    match returns {
        "float" => json!({ "kind": "fixed", "value": { "float": 0.0 } }),
        "bool" => json!({ "kind": "fixed", "value": { "bool": false } }),
        "str" => json!({ "kind": "fixed", "value": { "str": "" } }),
        _ => json!({ "kind": "range", "min": 1, "max": 6 }),
    }
}

/// Refreshes the project's mirror of characters, game functions and game events from the Godot project.
pub fn merge_godot_data(project: &mut Json, characters: &[Character], code: &GodotCode) {
    project["characters"] = serde_json::to_value(characters).unwrap_or(json!([]));
    project["gameEvents"] = serde_json::to_value(&code.events).unwrap_or(json!([]));
    project["gameSignals"] = serde_json::to_value(&code.signals).unwrap_or(json!([]));
    project["gameChoices"] = serde_json::to_value(&code.choices).unwrap_or(json!([]));
    let old: Vec<Json> = project["gameFunctions"].as_array().cloned().unwrap_or_default();
    let merged: Vec<Json> = code
        .functions
        .iter()
        .map(|f| {
            let mock = old
                .iter()
                .find(|o| o["name"] == json!(f.name))
                .and_then(|o| o.get("mock").cloned())
                .unwrap_or_else(|| default_mock(&f.returns));
            let mut j = json!({ "name": f.name, "params": f.params, "returns": f.returns, "file": f.file, "mock": mock });
            if let (Some(script), Some(method)) = (&f.script, &f.method) {
                j["script"] = json!(script);
                j["method"] = json!(method);
            }
            j
        })
        .collect();
    project["gameFunctions"] = json!(merged);
}

/// A fresh project. Character conversations are not pre-made: the writer creates one when it is needed
/// (Story tab → "+ Create" next to the character), so the canvas only shows real story.
pub fn new_project(_characters: &[Character]) -> Json {
    let nodes: Vec<Json> = vec![];
    json!({
        "generator": "Intertext", "kind": "project", "version": 1,
        "start": null,
        "characters": [], "variables": [], "lists": [], "gameFunctions": [], "gameEvents": [], "gameSignals": [], "gameChoices": [],
        "tagTemplates": [
            { "key": "sound", "values": ["rain", "wind", "city"] },
            { "key": "light", "values": ["warm", "cold", "dark"] }
        ],
        "nodes": nodes, "groups": [], "notes": [],
        "exportManifest": { "files": [], "assets": [] },
        "seq": 1
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenResult {
    pub root: String,
    pub project: Json,
    pub is_new: bool,
    /// A crash-recovery draft newer than the project file, if any.
    pub draft: Option<Json>,
}

fn draft_path() -> PathBuf {
    app_dir().join("draft.intertext")
}

pub fn open_project(root: &Path) -> Result<OpenResult, String> {
    let characters = load_characters(root);
    let code = scan_godot_code(root);
    let path = root.join(PROJECT_FILE);
    let (mut project, is_new) = match fs::read_to_string(&path) {
        Ok(t) => (serde_json::from_str::<Json>(&t).map_err(|e| format!("{PROJECT_FILE}: {e}"))?, false),
        Err(_) => (new_project(&characters), true),
    };
    project["generator"] = json!(export::GENERATOR);
    merge_godot_data(&mut project, &characters, &code);

    let project_time = fs::metadata(&path).and_then(|m| m.modified()).ok();
    let draft = fs::metadata(draft_path())
        .and_then(|m| m.modified())
        .ok()
        .filter(|dt| project_time.map(|pt| dt > &pt).unwrap_or(true))
        .and_then(|_| fs::read_to_string(draft_path()).ok())
        .and_then(|t| serde_json::from_str::<Json>(&t).ok())
        .filter(|d| d.get("root").and_then(|r| r.as_str()) == Some(&root.to_string_lossy()))
        .and_then(|d| d.get("project").cloned())
        .filter(|d| d != &project);

    Ok(OpenResult { root: root.to_string_lossy().to_string(), project, is_new, draft })
}

/// Writes `narrative/story.intertext` only (no export, no git): used by the MCP server when Intertext is closed.
pub fn write_project_file(root: &Path, project: &Json) -> Result<(), String> {
    write_atomic(&root.join(PROJECT_FILE), &pretty(project))
}

pub fn save_draft(root: &Path, project: &Json) -> Result<(), String> {
    write_atomic(&draft_path(), &serde_json::to_string(&json!({ "root": root.to_string_lossy(), "project": project })).unwrap())
}

pub fn clear_draft() {
    let _ = fs::remove_file(draft_path());
}

// ---------------- save chain ----------------

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub saved: bool,
    pub exported: bool,
    pub problems: Vec<Problem>,
    pub written: Vec<String>,
    pub deleted: Vec<String>,
    /// Existing files not written by Intertext that would be overwritten; nothing was exported.
    pub conflicts: Vec<String>,
    pub git: Option<GitResult>,
    /// The project as saved (with the updated export manifest).
    pub project: Json,
}

fn pretty(j: &Json) -> String {
    let mut s = serde_json::to_string_pretty(j).unwrap_or_default();
    s.push('\n');
    s
}

pub fn save(root: &Path, mut project: Json, overwrite: &[String]) -> Result<SaveResult, String> {
    let path = root.join(PROJECT_FILE);
    let previous: Json = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Json::Null);
    let mut result = SaveResult::default();

    result.problems = validate(&project);
    if has_errors(&result.problems) {
        write_atomic(&path, &pretty(&project))?;
        result.saved = true;
        result.project = project;
        clear_draft();
        return Ok(result);
    }

    let files: Vec<ExportFile> = export::export_with(&project, languages(root));

    // Conflicts: existing files Intertext did not write.
    for f in &files {
        let p = root.join(&f.path);
        if let Ok(existing) = fs::read_to_string(&p) {
            if !export::is_intertext_file(&f.path, &existing) && !overwrite.contains(&f.path) {
                result.conflicts.push(f.path.clone());
            }
        }
    }
    if !result.conflicts.is_empty() {
        write_atomic(&path, &pretty(&project))?;
        result.saved = true;
        result.project = project;
        return Ok(result);
    }

    for f in &files {
        let p = root.join(&f.path);
        if overwrite.contains(&f.path) && p.exists() {
            let _ = fs::copy(&p, p.with_file_name(format!("{}.bak", p.file_name().unwrap().to_string_lossy())));
        }
        if write_if_changed(&p, &f.content)? {
            result.written.push(f.path.clone());
        }
    }

    // Remove Intertext files that are no longer produced.
    let new_paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
    let old_paths: Vec<String> = project["exportManifest"]["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["path"].as_str().map(str::to_string))
        .collect();
    for old in old_paths.iter().filter(|p| !new_paths.contains(p)) {
        let p = root.join(old);
        if let Ok(content) = fs::read_to_string(&p) {
            if export::is_intertext_file(old, &content) {
                fs::remove_file(&p).map_err(|e| format!("{old}: {e}"))?;
                result.deleted.push(old.clone());
            }
        }
    }

    let assets: Vec<Json> = project["exportManifest"]["assets"].as_array().cloned().unwrap_or_default();
    project["exportManifest"] = json!({
        "files": files.iter().map(|f| json!({ "path": f.path, "hash": fnv(&f.content) })).collect::<Vec<_>>(),
        "assets": assets,
    });
    write_atomic(&path, &pretty(&project))?;
    result.saved = true;
    result.exported = true;
    clear_draft();

    let mut git_paths: Vec<String> = vec![PROJECT_FILE.to_string()];
    git_paths.extend(new_paths);
    git_paths.extend(result.deleted.iter().cloned());
    git_paths.extend(assets.iter().filter_map(|a| a.as_str().map(str::to_string)));
    git_paths.sort();
    git_paths.dedup();
    let message = commit_message(&previous, &project);
    result.git = Some(git::publish(root, &git_paths, &message));
    result.project = project;
    Ok(result)
}

/// Writes a character `.tres` (and copies its portrait). Returns the relative paths written.
pub fn save_character(root: &Path, c: &Character, portrait_source: Option<&str>) -> Result<Vec<String>, String> {
    let mut written = vec![];
    let rel = format!("data/characters/{}.tres", c.id);
    let target = root.join(&rel);
    if let Ok(existing) = fs::read_to_string(&target) {
        if godot::parse_character_tres(&existing).is_none() {
            return Err(format!("{rel} exists and is not a character resource"));
        }
    }
    write_if_changed(&target, &godot::character_tres(c))?;
    written.push(rel);
    if let Some(src) = portrait_source {
        let ext = Path::new(src).extension().and_then(|x| x.to_str()).unwrap_or("png").to_lowercase();
        let rel = format!("assets/portraits/{}.{ext}", c.id);
        let dest = root.join(&rel);
        fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::copy(src, &dest).map_err(|e| format!("portrait: {e}"))?;
        written.push(rel);
    }
    Ok(written)
}
