//! Commits and pushes Intertext's own files in the game's repository (never anything else).
//! Only when the Godot project folder is the top of its own repository: a project inside another
//! repository (like the demo in Intertext's own repository) is never committed.

use serde::Serialize;
use std::path::Path;
use std::process::Command;

#[derive(Serialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GitResult {
    /// Commit message if a commit was made.
    pub committed: Option<String>,
    pub pushed: bool,
    /// Commits waiting to be pushed after this call.
    pub unpushed: u32,
    pub error: Option<String>,
    pub skipped: Option<String>,
}

fn git(root: &Path, args: &[&str]) -> Result<(bool, String, String), String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).arg("-c").arg("core.quotepath=off").args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("git could not start: {e}"))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

fn unpushed(root: &Path) -> u32 {
    match git(root, &["rev-list", "--count", "@{u}..HEAD"]) {
        Ok((true, out, _)) => out.parse().unwrap_or(0),
        _ => 0,
    }
}

/// Same folder, however it is spelled (git prints `C:/x/y`, Windows paths use backslashes).
fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Stages exactly `paths` (relative to `root`, additions and deletions), commits them with
/// `message` if anything changed, then pushes. Other changes in the repo are left untouched.
pub fn publish(root: &Path, paths: &[String], message: &str) -> GitResult {
    let mut r = GitResult::default();
    match git(root, &["rev-parse", "--show-toplevel"]) {
        Ok((true, top, _)) if same_dir(Path::new(&top), root) => {}
        Ok((true, _, _)) => {
            r.skipped = Some("The project folder is inside another git repository, so nothing is committed".into());
            return r;
        }
        Ok(_) => {
            r.skipped = Some("The project folder is not a git repository".into());
            return r;
        }
        Err(e) => {
            r.skipped = Some(e);
            return r;
        }
    }

    for p in paths {
        let args: Vec<&str> = if root.join(p).exists() {
            vec!["add", "-A", "--", p]
        } else {
            vec!["rm", "--cached", "--ignore-unmatch", "-q", "--", p]
        };
        match git(root, &args) {
            Ok((true, _, _)) => {}
            Ok((false, _, err)) => {
                r.error = Some(format!("git {} {p}: {err}", args[0]));
                return r;
            }
            Err(e) => {
                r.error = Some(e);
                return r;
            }
        }
    }

    let mut diff_args = vec!["diff", "--cached", "--quiet", "--"];
    diff_args.extend(paths.iter().map(String::as_str));
    let changed = matches!(git(root, &diff_args), Ok((false, _, _)));

    if changed {
        let mut commit_args = vec!["commit", "-q", "-m", message, "--"];
        commit_args.extend(paths.iter().map(String::as_str));
        match git(root, &commit_args) {
            Ok((true, _, _)) => r.committed = Some(message.to_string()),
            Ok((false, out, err)) => {
                r.error = Some(format!("git commit failed: {}", if err.is_empty() { out } else { err }));
                return r;
            }
            Err(e) => {
                r.error = Some(e);
                return r;
            }
        }
    }

    if unpushed(root) > 0 || r.committed.is_some() {
        match git(root, &["push", "-q"]) {
            Ok((true, _, _)) => r.pushed = true,
            Ok((false, _, err)) => r.error = Some(format!("git push failed (the commit is kept locally and will be pushed on the next save): {err}")),
            Err(e) => r.error = Some(e),
        }
    }
    r.unpushed = unpushed(root);
    r
}
