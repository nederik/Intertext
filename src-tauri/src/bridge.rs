//! Debug builds only: serves the same commands over http://127.0.0.1:1421/<command> so the UI can be
//! opened and tested in an ordinary browser against the real backend. Not compiled into release.

use crate::*;
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

pub fn start() {
    let Ok(listener) = TcpListener::bind("127.0.0.1:1421") else { return };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = handle(stream);
            });
        }
    });
}

fn arg<T: serde::de::DeserializeOwned>(args: &Json, key: &str) -> Result<T, String> {
    serde_json::from_value(args.get(key).cloned().unwrap_or(Json::Null)).map_err(|e| format!("{key}: {e}"))
}

fn to_json<T: serde::Serialize>(r: Result<T, String>) -> Result<Json, String> {
    r.map(|v| serde_json::to_value(v).unwrap_or(Json::Null))
}

fn dispatch(cmd: &str, a: &Json) -> Result<Json, String> {
    match cmd {
        "startup_embedded" => Ok(serde_json::json!(false)),
        "get_settings" => to_json(Ok(godot_project::load_settings())),
        "forget_project" => to_json(godot_project::forget_project(&arg::<String>(a, "path")?)),
        "discard_draft" => {
            godot_project::clear_draft();
            Ok(Json::Null)
        }
        "open_project" => to_json(do_open_project(&arg::<String>(a, "path")?, None)),
        "refresh_godot_data" => to_json(do_refresh_godot_data(arg(a, "project")?)),
        "validate_project" => to_json(Ok(validate(&arg(a, "project")?))),
        "layout_graph" => to_json(Ok(layout(&arg::<LayoutInput>(a, "input")?))),
        "save_project" => to_json(do_save(arg(a, "project")?, arg::<Option<Vec<String>>>(a, "overwrite")?.unwrap_or_default())),
        "save_draft" => to_json(do_save_draft(&arg(a, "project")?)),
        "save_character" => to_json(do_save_character(&arg(a, "character")?, arg::<Option<String>>(a, "portrait")?.as_deref())),
        "play_start" => to_json(do_play_start(&arg(a, "project")?, arg::<Option<String>>(a, "start")?.as_deref(), arg(a, "seed")?, arg(a, "breakpoints")?)),
        "play_choose" => to_json(with_session(|s| Ok(s.choose(arg(a, "index")?)))),
        "play_resume" => to_json(with_session(|s| Ok(s.resume()))),
        "play_signal" => to_json(with_session(|s| Ok(s.signal(&arg::<String>(a, "name")?)))),
        "play_timeout" => to_json(with_session(|s| Ok(s.timeout()))),
        "play_step" => to_json(with_session(|s| Ok(s.step()))),
        "play_continue" => to_json(with_session(|s| Ok(s.continue_run()))),
        "play_set_breakpoints" => to_json(with_session(|s| {
            s.set_breakpoints(arg(a, "breakpoints")?);
            Ok(())
        })),
        "play_back" => to_json(with_session(|s| Ok(s.back()))),
        "play_set_variable" => to_json(with_session(|s| s.set_variable(&arg::<String>(a, "name")?, &arg::<Json>(a, "value")?))),
        "play_set_mocks" => to_json(with_session(|s| {
            s.set_mocks(&arg(a, "project")?);
            Ok(())
        })),
        "control_next" => Ok(crate::mcp::control::next(std::time::Duration::from_secs(25)).unwrap_or(Json::Null)),
        "control_reply" => {
            crate::mcp::control::reply(arg(a, "id")?, arg(a, "result")?);
            Ok(Json::Null)
        }
        "play_stop" => {
            *STATE.play.lock().unwrap() = None;
            Ok(Json::Null)
        }
        other => Err(format!("unknown command {other}")),
    }
}

fn handle(mut stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let cmd = parts.next().unwrap_or("/").trim_start_matches('/').to_string();

    let (status, payload) = if method == "OPTIONS" {
        ("204 No Content", String::new())
    } else {
        let args: Json = serde_json::from_slice(&body).unwrap_or(json!({}));
        match dispatch(&cmd, &args) {
            Ok(v) => ("200 OK", v.to_string()),
            Err(e) => ("400 Bad Request", json!({ "error": e }).to_string()),
        }
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Allow-Methods: POST, OPTIONS\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    )
}
