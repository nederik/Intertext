//! Intertext desktop app: Tauri commands over `intertext-core`.

mod embed;
mod godot_project;
#[cfg(debug_assertions)]
mod bridge;
mod git;
mod mcp;
mod play;

use intertext_core::godot::Character;
use intertext_core::layout::{layout, LayoutInput, LayoutOutput};
use intertext_core::validate::{validate, Problem};
use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use serde_json::Value as Json;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use tauri::{Emitter, Manager};

#[derive(Default)]
pub(crate) struct AppState {
    root: Mutex<Option<PathBuf>>,
    play: Mutex<Option<play::Session>>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

/// Shared by the Tauri commands and the debug HTTP bridge.
pub(crate) static STATE: LazyLock<AppState> = LazyLock::new(AppState::default);

fn root() -> Result<PathBuf, String> {
    STATE.root.lock().unwrap().clone().ok_or_else(|| "No Godot project folder selected".to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GodotData {
    characters: Vec<Character>,
    project: Json,
}

// ---------------- command implementations ----------------

pub(crate) fn do_open_project(path: &str, app: Option<&tauri::AppHandle>) -> Result<godot_project::OpenResult, String> {
    let root = godot_project::check_root(path)?;
    let result = godot_project::open_project(&root)?;
    godot_project::remember_project(path)?;
    *STATE.root.lock().unwrap() = Some(root.clone());
    *STATE.play.lock().unwrap() = None;
    if let Some(app) = app {
        start_watcher(app, &root);
    }
    Ok(result)
}

/// Watches character resources and C# scripts so the editor can refresh speakers and game functions.
fn start_watcher(app: &tauri::AppHandle, root: &PathBuf) {
    let handle = app.clone();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            let relevant = ev.paths.iter().any(|p| {
                let s = p.to_string_lossy();
                (s.ends_with(".tres") || s.ends_with(".cs") || s.ends_with(".gd")) && !s.contains("generated")
            });
            if relevant {
                let _ = handle.emit("godot-data-changed", ());
            }
        }
    });
    if let Ok(mut w) = watcher {
        let _ = w.watch(&root.join("data").join("characters"), RecursiveMode::NonRecursive);
        let _ = w.watch(&root.join("scripts"), RecursiveMode::Recursive);
        *STATE.watcher.lock().unwrap() = Some(w);
    }
}

pub(crate) fn do_refresh_godot_data(mut project: Json) -> Result<GodotData, String> {
    let root = root()?;
    let characters = godot_project::load_characters(&root);
    let code = godot_project::scan_godot_code(&root);
    godot_project::merge_godot_data(&mut project, &characters, &code);
    Ok(GodotData { characters, project })
}

pub(crate) fn do_save(project: Json, overwrite: Vec<String>) -> Result<godot_project::SaveResult, String> {
    godot_project::save(&root()?, project, &overwrite)
}

pub(crate) fn do_save_draft(project: &Json) -> Result<(), String> {
    godot_project::save_draft(&root()?, project)
}

pub(crate) fn do_save_character(character: &Character, portrait: Option<&str>) -> Result<Vec<String>, String> {
    godot_project::save_character(&root()?, character, portrait)
}

pub(crate) fn do_play_start(project: &Json, start: Option<&str>, seed: Option<u64>, breakpoints: Vec<String>) -> Result<play::PlayStep, String> {
    let seed = seed.unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
    });
    let (session, step) = play::Session::start(project, start, seed, Some(breakpoints))?;
    *STATE.play.lock().unwrap() = Some(session);
    Ok(step)
}

pub(crate) fn with_session<T>(f: impl FnOnce(&mut play::Session) -> Result<T, String>) -> Result<T, String> {
    let mut guard = STATE.play.lock().unwrap();
    let s = guard.as_mut().ok_or("No playtest running")?;
    f(s)
}

// ---------------- tauri commands ----------------

/// True when started with `--embedded`: the window stays hidden until the Godot addon places it.
#[tauri::command]
fn startup_embedded() -> bool {
    embed::start_embedded()
}

#[tauri::command]
fn get_settings() -> godot_project::Settings {
    godot_project::load_settings()
}

#[tauri::command]
fn open_project(app: tauri::AppHandle, path: String) -> Result<godot_project::OpenResult, String> {
    do_open_project(&path, Some(&app))
}

#[tauri::command]
fn refresh_godot_data(project: Json) -> Result<GodotData, String> {
    do_refresh_godot_data(project)
}

#[tauri::command]
fn validate_project(project: Json) -> Vec<Problem> {
    validate(&project)
}

#[tauri::command]
async fn layout_graph(input: LayoutInput) -> LayoutOutput {
    tauri::async_runtime::spawn_blocking(move || layout(&input)).await.unwrap_or_default()
}

#[tauri::command]
async fn save_project(project: Json, overwrite: Vec<String>) -> Result<godot_project::SaveResult, String> {
    tauri::async_runtime::spawn_blocking(move || do_save(project, overwrite)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn forget_project(path: String) -> Result<godot_project::Settings, String> {
    godot_project::forget_project(&path)
}

/// Drops the recovery draft (the user chose to discard unsaved changes).
#[tauri::command]
fn discard_draft() {
    godot_project::clear_draft();
}

#[tauri::command]
fn save_draft(project: Json) -> Result<(), String> {
    do_save_draft(&project)
}

#[tauri::command]
fn save_character(character: Character, portrait: Option<String>) -> Result<Vec<String>, String> {
    do_save_character(&character, portrait.as_deref())
}

#[tauri::command]
fn play_start(project: Json, start: Option<String>, seed: Option<u64>, breakpoints: Vec<String>) -> Result<play::PlayStep, String> {
    do_play_start(&project, start.as_deref(), seed, breakpoints)
}

#[tauri::command]
fn play_choose(index: usize) -> Result<play::PlayStep, String> {
    with_session(|s| Ok(s.choose(index)))
}

#[tauri::command]
fn play_resume() -> Result<play::PlayStep, String> {
    with_session(|s| Ok(s.resume()))
}

#[tauri::command]
fn play_signal(name: String) -> Result<play::PlayStep, String> {
    with_session(|s| Ok(s.signal(&name)))
}

#[tauri::command]
fn play_timeout() -> Result<play::PlayStep, String> {
    with_session(|s| Ok(s.timeout()))
}

#[tauri::command]
fn play_step() -> Result<play::PlayStep, String> {
    with_session(|s| Ok(s.step()))
}

#[tauri::command]
fn play_continue() -> Result<play::PlayStep, String> {
    with_session(|s| Ok(s.continue_run()))
}

#[tauri::command]
fn play_set_breakpoints(breakpoints: Vec<String>) -> Result<(), String> {
    with_session(|s| {
        s.set_breakpoints(breakpoints);
        Ok(())
    })
}

#[tauri::command]
fn play_back() -> Result<play::PlayStep, String> {
    with_session(|s| Ok(s.back()))
}

#[tauri::command]
fn play_set_variable(name: String, value: Json) -> Result<play::PlayStep, String> {
    with_session(|s| s.set_variable(&name, &value))
}

#[tauri::command]
fn play_set_mocks(project: Json) -> Result<(), String> {
    with_session(|s| {
        s.set_mocks(&project);
        Ok(())
    })
}

#[tauri::command]
fn play_stop() {
    *STATE.play.lock().unwrap() = None;
}

/// Live MCP link: the next request for the window (waits up to 25 s), or null.
#[tauri::command]
async fn control_next() -> Option<Json> {
    tauri::async_runtime::spawn_blocking(|| mcp::control::next(std::time::Duration::from_secs(25))).await.ok().flatten()
}

#[tauri::command]
fn control_reply(id: u64, result: Json) {
    mcp::control::reply(id, result);
}

/// `intertext --embedded`: start hidden and wait for the Godot addon to show the window in its tab.
pub fn set_start_embedded() {
    embed::set_start_embedded();
}

/// `intertext --project <folder>`: open this Godot project on start.
pub fn set_startup_project(path: String) {
    godot_project::set_startup_project(path);
}

/// `intertext --mcp`: MCP server over stdio (no window). See docs/llm-guide.md.
pub fn run_mcp(args: Vec<String>) {
    mcp::run(&args);
}

/// Debug only: serves the HTTP bridge without opening a window, so the UI can be tested in a
/// browser (`intertext --bridge` from a debug build). Set INTERTEXT_DATA_DIR to keep tests off real settings.
#[cfg(debug_assertions)]
pub fn serve_bridge_headless() {
    bridge::start();
    mcp::control::start_server();
    loop {
        std::thread::park();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(debug_assertions)]
    bridge::start();
    mcp::control::start_server();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            embed::init(app.handle());
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_title("Intertext");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            startup_embedded,
            forget_project,
            discard_draft,
            open_project,
            refresh_godot_data,
            validate_project,
            layout_graph,
            save_project,
            save_draft,
            save_character,
            play_start,
            play_choose,
            play_resume,
            play_signal,
            play_timeout,
            play_step,
            play_continue,
            play_set_breakpoints,
            play_back,
            play_set_variable,
            play_set_mocks,
            play_stop,
            control_next,
            control_reply
        ])
        .build(tauri::generate_context!())
        .expect("error while running Intertext")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                mcp::control::stop_server();
            }
        });
}
