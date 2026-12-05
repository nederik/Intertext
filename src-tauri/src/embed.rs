//! Showing the Intertext window inside another program's window (the Godot editor's Intertext tab).
//!
//! The Godot addon sends `embed` with the editor's window handle and the tab's rectangle (pixels, relative to
//! the editor window's client area) whenever the tab is shown, moves or changes size, and `embed` with
//! `visible: false` when another tab is chosen. The window becomes a child window of the editor (Win32
//! `SetParent`), the same way Godot shows a running game inside its Game tab. `release` makes it a normal
//! window again; with `closeIfSaved` it closes instead when nothing is unsaved (the editor is quitting).
//!
//! Windows only; elsewhere the commands answer with an error and the addon opens the app in its own window.

use serde_json::{json, Value as Json};
use std::sync::OnceLock;
use tauri::{AppHandle, Emitter};

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Called once at startup.
pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

/// `intertext --embedded`: start hidden and wait for the addon to place the window.
static START_EMBEDDED: OnceLock<bool> = OnceLock::new();

pub fn set_start_embedded() {
    let _ = START_EMBEDDED.set(true);
}

pub fn start_embedded() -> bool {
    START_EMBEDDED.get().copied().unwrap_or(false)
}

/// Runs `f` on the window's thread and waits for it (up to 3 s).
fn on_main<T: Send + 'static>(f: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let app = APP.get().ok_or("the window is not ready yet")?.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let a = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(f(&a));
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(3)).map_err(|_| "the window did not answer".to_string())?
}

/// Answers a control request (`embed` or `release`).
pub fn handle(cmd: &str, payload: &Json) -> Json {
    let result = match cmd {
        "embed" => {
            let num = |k: &str| payload.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let place = Place {
                parent: num("parent") as isize,
                x: num("x").round() as i32,
                y: num("y").round() as i32,
                w: num("w").round().max(1.0) as i32,
                h: num("h").round().max(1.0) as i32,
                visible: payload.get("visible").and_then(|v| v.as_bool()).unwrap_or(true),
            };
            on_main(move |app| imp::embed(app, place))
        }
        "release" => {
            let close = payload.get("closeIfSaved").and_then(|v| v.as_bool()).unwrap_or(false);
            on_main(move |app| imp::release(app, close))
        }
        _ => Err(format!("unknown request {cmd}")),
    };
    match result {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "error": e }),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub parent: isize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub visible: bool,
}

/// Tells the interface whether it is inside another window (no own window buttons or dragging then).
fn tell(app: &AppHandle, embedded: bool) {
    let _ = app.emit("embedded", embedded);
}

#[cfg(windows)]
mod imp {
    use super::{tell, Place};
    use std::sync::Mutex;
    use tauri::{AppHandle, Emitter, Manager};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// The window's styles before it was embedded, and the parent it is in.
    static SAVED: Mutex<Option<(isize, isize, isize)>> = Mutex::new(None);

    fn hwnd(app: &AppHandle) -> Result<HWND, String> {
        let w = app.get_webview_window("main").ok_or("no main window")?;
        let h = w.hwnd().map_err(|e| e.to_string())?;
        Ok(h.0 as HWND)
    }

    pub fn embed(app: &AppHandle, p: Place) -> Result<(), String> {
        let child = hwnd(app)?;
        let parent = p.parent as HWND;
        unsafe {
            if parent.is_null() || IsWindow(parent) == 0 {
                return Err("the Godot editor window was not found".into());
            }
            let mut saved = SAVED.lock().unwrap();
            let newly = !matches!(*saved, Some((_, _, current)) if current == p.parent);
            if newly {
                let style = GetWindowLongPtrW(child, GWL_STYLE);
                let ex = GetWindowLongPtrW(child, GWL_EXSTYLE);
                if saved.is_none() {
                    *saved = Some((style, ex, p.parent));
                } else if let Some(s) = saved.as_mut() {
                    s.2 = p.parent;
                }
                let child_style = (style & !((WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_MAXIMIZE | WS_MINIMIZE) as isize))
                    | (WS_CHILD | WS_CLIPSIBLINGS) as isize;
                SetWindowLongPtrW(child, GWL_STYLE, child_style);
                SetWindowLongPtrW(child, GWL_EXSTYLE, ex & !(WS_EX_APPWINDOW as isize));
                SetParent(child, parent);
            }
            let show = if p.visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            SetWindowPos(child, HWND_TOP, p.x, p.y, p.w, p.h, SWP_NOACTIVATE | SWP_FRAMECHANGED | show);
            drop(saved);
            if newly {
                tell(app, true);
            }
        }
        Ok(())
    }

    pub fn release(app: &AppHandle, close_if_saved: bool) -> Result<(), String> {
        let child = hwnd(app)?;
        let saved = SAVED.lock().unwrap().take();
        unsafe {
            if let Some((style, ex, _)) = saved {
                ShowWindow(child, SW_HIDE);
                SetParent(child, std::ptr::null_mut());
                SetWindowLongPtrW(child, GWL_STYLE, style & !(WS_CHILD as isize));
                SetWindowLongPtrW(child, GWL_EXSTYLE, ex);
                SetWindowPos(child, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED);
            }
        }
        tell(app, false);
        // The interface decides: close when nothing is unsaved, else show the window so the writer can save.
        let _ = app.emit("released", close_if_saved);
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Place;
    use tauri::AppHandle;

    pub fn embed(_app: &AppHandle, _p: Place) -> Result<(), String> {
        Err("showing Intertext inside another window works on Windows only".into())
    }

    pub fn release(_app: &AppHandle, _close_if_saved: bool) -> Result<(), String> {
        Err("showing Intertext inside another window works on Windows only".into())
    }
}
