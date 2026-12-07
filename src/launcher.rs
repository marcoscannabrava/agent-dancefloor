//! Resumes a closed session in its agent CLI or focuses the window of a live one.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::model::ClientKind;

/// Deferred action triggered by the `a` shortcut, executed by the main loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionAction {
    /// Resume a closed session interactively in the current terminal.
    Resume {
        client: ClientKind,
        session_id: String,
        cwd: PathBuf,
        transcript: Option<PathBuf>,
    },
    /// Focus the window hosting a live session.
    Focus {
        pid: u32,
        title: String,
        dir: String,
    },
}

/// Build the CLI command that resumes `session_id` for `client`.
pub fn resume_command(
    client: ClientKind,
    session_id: &str,
    transcript: Option<&Path>,
) -> Vec<String> {
    match client {
        ClientKind::Claude => vec![
            "claude".into(),
            "--resume".into(),
            session_id.to_string(),
        ],
        ClientKind::Codex => vec![
            "codex".into(),
            "resume".into(),
            session_id.to_string(),
        ],
        ClientKind::Pi => {
            let target = transcript
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| session_id.to_string());
            vec!["pi".into(), "--session".into(), target]
        }
        ClientKind::Antigravity => vec![
            "agy".into(),
            "--resume".into(),
            session_id.to_string(),
        ],
    }
}

/// Run the agent CLI interactively in the current terminal. Returns an error
/// message for the footer, or `None` on success.
pub fn resume(
    client: ClientKind,
    session_id: &str,
    cwd: &Path,
    transcript: Option<&Path>,
) -> Option<String> {
    let parts = resume_command(client, session_id, transcript);
    let (program, args) = parts.split_first()?;
    let mut cmd = Command::new(program);
    cmd.args(args);
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    }
    match cmd.status() {
        Ok(status) if status.success() => None,
        Ok(status) => Some(format!("{program} exited with {status}")),
        Err(error) => Some(format!("cannot run {program}: {error}")),
    }
}

/// Focus the window hosting `pid`. Returns an error message for the footer, or
/// `None` when the window manager accepted the focus request.
pub fn focus_window(pid: u32, title: &str, dir: &str) -> Option<String> {
    let ancestors = ancestor_pids(pid);
    if ancestors.is_empty() {
        return Some(format!("process {pid} is no longer running"));
    }

    #[cfg(target_os = "macos")]
    {
        if focus_macos(&ancestors) {
            return None;
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && focus_hyprland(&ancestors, title, dir)
        {
            return None;
        }
        if std::env::var_os("SWAYSOCK").is_some() && focus_sway(&ancestors, title, dir) {
            return None;
        }
        if std::env::var_os("DISPLAY").is_some() && focus_x11(&ancestors) {
            return None;
        }
    }

    Some(format!("could not focus window for pid {pid}"))
}

/// Walk from `pid` up through its parent processes (closest first).
fn ancestor_pids(pid: u32) -> Vec<u32> {
    let mut chain = Vec::new();
    let mut current = pid;
    for _ in 0..64 {
        if current <= 1 || chain.contains(&current) {
            break;
        }
        chain.push(current);
        match parent_pid(current) {
            Some(ppid) if ppid > 1 => current = ppid,
            _ => break,
        }
    }
    chain
}

#[cfg(target_os = "linux")]
fn parent_pid(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat_ppid(&stat)
}

#[cfg(not(target_os = "linux"))]
fn parent_pid(pid: u32) -> Option<u32> {
    let output = Command::new("ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

/// Extract PPID (field 4) from `/proc/<pid>/stat`, handling spaces and
/// parentheses in the process name.
fn parse_proc_stat_ppid(stat: &str) -> Option<u32> {
    let after_comm = stat.rsplit_once(')')?.1;
    // After ") ", fields are: state (0), ppid (1), ...
    after_comm.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(not(target_os = "macos"))]
fn focus_hyprland(ancestors: &[u32], title: &str, dir: &str) -> bool {
    let Ok(output) = Command::new("hyprctl").args(["clients", "-j"]).output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let Some(address) = find_hyprland_client(
        &String::from_utf8_lossy(&output.stdout),
        ancestors,
        title,
        dir,
    ) else {
        return false;
    };
    Command::new("hyprctl")
        .args(["dispatch", "focuswindow", &format!("address:{address}")])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn find_hyprland_client(json: &str, ancestors: &[u32], title: &str, dir: &str) -> Option<String> {
    let clients: Value = serde_json::from_str(json).ok()?;
    let list = clients.as_array()?;
    let mut best: Option<(usize, bool, String)> = None;
    for client in list {
        let Some(pid) = client.get("pid").and_then(Value::as_u64).map(|p| p as u32) else {
            continue;
        };
        let Some(distance) = ancestors.iter().position(|&a| a == pid) else {
            continue;
        };
        let Some(address) = client.get("address").and_then(Value::as_str) else {
            continue;
        };
        let win_title = client.get("title").and_then(Value::as_str).unwrap_or("");
        let title_match = window_matches_hint(win_title, title, dir);
        let better = match &best {
            None => true,
            Some((best_dist, best_match, _)) => {
                (distance, !title_match) < (*best_dist, !*best_match)
            }
        };
        if better {
            best = Some((distance, title_match, address.to_string()));
        }
    }
    best.map(|(_, _, addr)| addr)
}

#[cfg(not(target_os = "macos"))]
fn focus_sway(ancestors: &[u32], title: &str, dir: &str) -> bool {
    let Ok(output) = Command::new("swaymsg").args(["-t", "get_tree"]).output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let Some(con_id) = find_sway_con_id(
        &String::from_utf8_lossy(&output.stdout),
        ancestors,
        title,
        dir,
    ) else {
        return false;
    };
    Command::new("swaymsg")
        .arg(format!("[con_id={con_id}] focus"))
        .output()
        .is_ok_and(|o| o.status.success())
}

fn find_sway_con_id(json: &str, ancestors: &[u32], title: &str, dir: &str) -> Option<u64> {
    fn walk(
        node: &Value,
        ancestors: &[u32],
        title: &str,
        dir: &str,
        best: &mut Option<(usize, bool, u64)>,
    ) {
        if let (Some(pid), Some(id)) = (
            node.get("pid").and_then(Value::as_u64).map(|p| p as u32),
            node.get("id").and_then(Value::as_u64),
        ) {
            if let Some(distance) = ancestors.iter().position(|&a| a == pid) {
                let win_title = node.get("name").and_then(Value::as_str).unwrap_or("");
                let title_match = window_matches_hint(win_title, title, dir);
                let better = match best {
                    None => true,
                    Some((best_dist, best_match, _)) => {
                        (distance, !title_match) < (*best_dist, !*best_match)
                    }
                };
                if better {
                    *best = Some((distance, title_match, id));
                }
            }
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                for child in children {
                    walk(child, ancestors, title, dir, best);
                }
            }
        }
    }

    let root: Value = serde_json::from_str(json).ok()?;
    let mut best = None;
    walk(&root, ancestors, title, dir, &mut best);
    best.map(|(_, _, id)| id)
}

#[cfg(not(target_os = "macos"))]
fn focus_x11(ancestors: &[u32]) -> bool {
    for &pid in ancestors {
        let Ok(output) = Command::new("xdotool")
            .args(["search", "--pid", &pid.to_string()])
            .output()
        else {
            return false;
        };
        if !output.status.success() {
            continue;
        }
        if let Some(wid) = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find(|l| !l.trim().is_empty())
        {
            if Command::new("xdotool")
                .args(["windowactivate", wid.trim()])
                .output()
                .is_ok_and(|o| o.status.success())
            {
                return true;
            }
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn focus_macos(ancestors: &[u32]) -> bool {
    for &pid in ancestors {
        let script = format!(
            "tell application \"System Events\" to set frontmost of first process whose unix id is {pid} to true"
        );
        if Command::new("osascript")
            .args(["-e", &script])
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return true;
        }
    }
    false
}

fn window_matches_hint(window_title: &str, title: &str, dir: &str) -> bool {
    let win = window_title.to_lowercase();
    let matches = |hint: &str| !hint.trim().is_empty() && win.contains(&hint.to_lowercase());
    matches(title) || matches(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_resume_commands_for_every_client() {
        assert_eq!(
            resume_command(ClientKind::Claude, "abc-123", None),
            vec!["claude", "--resume", "abc-123"]
        );
        assert_eq!(
            resume_command(ClientKind::Codex, "codex-1", None),
            vec!["codex", "resume", "codex-1"]
        );
        assert_eq!(
            resume_command(
                ClientKind::Pi,
                "pi-1",
                Some(Path::new("/tmp/sessions/s1.jsonl"))
            ),
            vec!["pi", "--session", "/tmp/sessions/s1.jsonl"]
        );
        assert_eq!(
            resume_command(ClientKind::Pi, "pi-1", None),
            vec!["pi", "--session", "pi-1"]
        );
        assert_eq!(
            resume_command(ClientKind::Antigravity, "conv-9", None),
            vec!["agy", "--resume", "conv-9"]
        );
    }

    #[test]
    fn parses_proc_stat_ppid_even_with_spaces_and_parens() {
        let stat = "12345 (my (weird) proc) S 6789 12345 12345 0 -1";
        assert_eq!(parse_proc_stat_ppid(stat), Some(6789));
    }

    #[test]
    fn hyprland_prefers_closest_ancestor_and_breaks_ties_by_title() {
        let json = r#"[
            {"address": "0x1", "pid": 100, "title": "other-repo"},
            {"address": "0x2", "pid": 100, "title": "agent-dancefloor — claude"},
            {"address": "0x3", "pid": 200, "title": "unrelated"}
        ]"#;
        // Same PID (single-instance terminal): title/dir breaks the tie.
        assert_eq!(
            find_hyprland_client(json, &[500, 100], "my task", "agent-dancefloor"),
            Some("0x2".into())
        );
        // Closer ancestor wins over farther ancestor.
        assert_eq!(
            find_hyprland_client(json, &[200, 100], "my task", "agent-dancefloor"),
            Some("0x3".into())
        );
    }

    #[test]
    fn sway_finds_nested_window_by_ancestor_pid() {
        let json = r#"{
            "id": 1,
            "nodes": [
                {"id": 2, "floating_nodes": [{"id": 42, "pid": 300, "name": "work"}]}
            ]
        }"#;
        assert_eq!(find_sway_con_id(json, &[999, 300], "", "work"), Some(42));
    }
}
