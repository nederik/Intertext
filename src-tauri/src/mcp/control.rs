//! Live link between the MCP server and a running Intertext window.
//!
//! The Intertext app listens on 127.0.0.1 (random port) and writes `{port, token, pid}` to
//! `%APPDATA%\Intertext\control.json`. The MCP process sends requests there; the app queues them and the
//! frontend picks them up with `control_next` and answers with `control_reply`. All story logic stays in
//! Rust: the frontend only hands out the project, applies a new one as a single undo step, saves, selects.
//!
//! The Godot addon's Intertext tab sends `show_project` here: the window opens that project (or keeps it)
//! and comes to the front, so a second click never starts a second app; `embed` and `release` place the
//! window inside the tab (see embed.rs).
//!
//! The running game (the game's `IntertextLiveLink`, debug builds) uses the same server for `game_state`, which is
//! answered at once and only shown in the window.

use crate::godot_project::app_dir;
use serde_json::{json, Value as Json};
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

const FILE: &str = "control.json";

#[derive(Default)]
struct Control {
    queue: Mutex<VecDeque<Json>>,
    queued: Condvar,
    replies: Mutex<HashMap<u64, Json>>,
    replied: Condvar,
    seq: AtomicU64,
    token: Mutex<String>,
}

static CONTROL: LazyLock<Control> = LazyLock::new(Control::default);

fn random_token() -> String {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(Instant::now().elapsed().as_nanos() ^ std::process::id() as u128);
    let a = h.finish();
    let mut h2 = std::collections::hash_map::RandomState::new().build_hasher();
    h2.write_u64(a);
    format!("{:016x}{:016x}", a, h2.finish())
}

// ---------------- app side ----------------

/// Starts the control server for this Intertext window and publishes where to reach it.
pub fn start_server() {
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else { return };
    let Ok(addr) = listener.local_addr() else { return };
    let token = random_token();
    *CONTROL.token.lock().unwrap() = token.clone();
    let info = json!({ "port": addr.port(), "token": token, "pid": std::process::id() });
    let _ = std::fs::create_dir_all(app_dir());
    let _ = std::fs::write(app_dir().join(FILE), serde_json::to_string_pretty(&info).unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = serve(stream);
            });
        }
    });
}

/// Removes `control.json` if it is ours (on exit).
pub fn stop_server() {
    let path = app_dir().join(FILE);
    let ours = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Json>(&t).ok())
        .map(|j| j["pid"].as_u64() == Some(std::process::id() as u64))
        .unwrap_or(false);
    if ours {
        let _ = std::fs::remove_file(path);
    }
}

/// Frontend: waits up to `timeout` for the next request (`{id, cmd, payload}`).
pub fn next(timeout: Duration) -> Option<Json> {
    let q = CONTROL.queue.lock().unwrap();
    let (mut q, _) = CONTROL.queued.wait_timeout_while(q, timeout, |q| q.is_empty()).unwrap();
    q.pop_front()
}

/// Frontend: the answer to request `id`.
pub fn reply(id: u64, result: Json) {
    CONTROL.replies.lock().unwrap().insert(id, result);
    CONTROL.replied.notify_all();
}

fn forward(cmd: &str, payload: Json, timeout: Duration) -> Json {
    let id = CONTROL.seq.fetch_add(1, Ordering::SeqCst) + 1;
    CONTROL.queue.lock().unwrap().push_back(json!({ "id": id, "cmd": cmd, "payload": payload }));
    CONTROL.queued.notify_all();
    let r = CONTROL.replies.lock().unwrap();
    let (mut r, res) = CONTROL.replied.wait_timeout_while(r, timeout, |r| !r.contains_key(&id)).unwrap();
    if res.timed_out() {
        // Drop the request if the window never picked it up.
        CONTROL.queue.lock().unwrap().retain(|q| q["id"] != json!(id));
        return json!({ "error": "Intertext did not answer (is a project open in the window?)" });
    }
    r.remove(&id).unwrap_or(Json::Null)
}

/// Hands a message to the window without waiting for an answer (id 0). Only the newest one per command is
/// kept, so a busy or closed-project window never builds up a backlog.
fn post(cmd: &str, payload: Json) {
    let mut q = CONTROL.queue.lock().unwrap();
    q.retain(|m| !(m["id"] == json!(0) && m["cmd"] == json!(cmd)));
    q.push_back(json!({ "id": 0, "cmd": cmd, "payload": payload }));
    CONTROL.queued.notify_all();
}

fn serve(mut stream: TcpStream) -> std::io::Result<()> {
    let body = read_request(&mut stream)?;
    let req: Json = serde_json::from_str(&body).unwrap_or(Json::Null);
    let token = CONTROL.token.lock().unwrap().clone();
    let out = if req["token"].as_str() != Some(token.as_str()) {
        json!({ "error": "bad token" })
    } else {
        match req["cmd"].as_str().unwrap_or("") {
            "ping" => json!({ "ok": true }),
            // The Godot addon places the window in its Intertext tab, or lets it go (see embed.rs).
            "embed" | "release" => crate::embed::handle(req["cmd"].as_str().unwrap_or(""), &req["payload"]),
            // The running game reports where its dialogue is; it must never wait for this window.
            "game_state" => {
                post("game_state", req["payload"].clone());
                json!({ "ok": true })
            }
            cmd => forward(cmd, req["payload"].clone(), Duration::from_secs(180)),
        }
    };
    let text = out.to_string();
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", text.len(), text)?;
    stream.flush()
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h)?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut buf = vec![0; len];
    reader.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

// ---------------- MCP side ----------------

/// A connection to a running Intertext window.
pub struct Live {
    port: u16,
    token: String,
}

impl Live {
    /// The running Intertext window, if there is one that answers.
    pub fn find() -> Option<Live> {
        let info: Json = serde_json::from_str(&std::fs::read_to_string(app_dir().join(FILE)).ok()?).ok()?;
        let live = Live { port: info["port"].as_u64()? as u16, token: info["token"].as_str()?.to_string() };
        live.call_raw("ping", Json::Null, Duration::from_millis(800)).ok().filter(|r| r["ok"] == json!(true))?;
        Some(live)
    }

    pub fn call(&self, cmd: &str, payload: Json) -> Result<Json, String> {
        let r = self.call_raw(cmd, payload, Duration::from_secs(200))?;
        match r.get("error").and_then(|e| e.as_str()) {
            Some(e) => Err(e.to_string()),
            None => Ok(r),
        }
    }

    fn call_raw(&self, cmd: &str, payload: Json, timeout: Duration) -> Result<Json, String> {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], self.port));
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(timeout)).ok();
        let body = json!({ "token": self.token, "cmd": cmd, "payload": payload }).to_string();
        write!(s, "POST /control HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
            .map_err(|e| e.to_string())?;
        let mut resp = String::new();
        s.read_to_string(&mut resp).map_err(|e| e.to_string())?;
        let json_part = resp.split("\r\n\r\n").nth(1).unwrap_or("");
        serde_json::from_str(json_part).map_err(|e| format!("bad answer from Intertext: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_state_keeps_only_the_newest_and_leaves_requests_alone() {
        CONTROL.queue.lock().unwrap().push_back(json!({ "id": 7, "cmd": "get_project", "payload": null }));
        post("game_state", json!({ "node": "a" }));
        post("game_state", json!({ "node": "b" }));
        assert_eq!(next(Duration::ZERO).unwrap()["id"], json!(7));
        let m = next(Duration::ZERO).unwrap();
        assert_eq!((m["id"].clone(), m["payload"]["node"].clone()), (json!(0), json!("b")));
        assert!(next(Duration::ZERO).is_none());
    }
}
