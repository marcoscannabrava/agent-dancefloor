//! Opens a file in the user's editor or browser.

use std::path::Path;
use std::process::{Command, Stdio};

/// `$VISUAL`, then `$EDITOR`, then `vi`.
fn editor_command() -> Vec<String> {
    ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .map(|value| {
            value
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .find(|parts| !parts.is_empty())
        .unwrap_or_else(|| vec!["vi".to_string()])
}

/// Returns the error to show, or None.
pub fn open(path: &Path) -> Option<String> {
    let parts = editor_command();
    let (program, args) = parts.split_first()?;
    match Command::new(program).args(args).arg(path).status() {
        Ok(status) if status.success() => None,
        Ok(status) => Some(format!("{program} exited with {status}")),
        Err(error) => Some(format!("cannot run {program}: {error}")),
    }
}

/// `$BROWSER` entries, then the system opener.
fn browser_commands(target: &str) -> Vec<Vec<String>> {
    let mut found: Vec<Vec<String>> = std::env::var("BROWSER")
        .unwrap_or_default()
        .split(':')
        .map(|entry| {
            let mut parts: Vec<String> = entry.split_whitespace().map(str::to_string).collect();
            if parts.iter().any(|p| p.contains("%s")) {
                parts.iter_mut().for_each(|p| *p = p.replace("%s", target));
            } else if !parts.is_empty() {
                parts.push(target.to_string());
            }
            parts
        })
        .filter(|parts| !parts.is_empty())
        .collect();
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    found.push(vec![opener.to_string(), target.to_string()]);
    found
}

/// Start a browser; do not wait for it.
pub fn open_browser(path: &Path) -> Option<String> {
    let target = path.display().to_string();
    for parts in browser_commands(&target) {
        let (program, args) = parts.split_first()?;
        let child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            // Reap it so no zombie stays.
            std::thread::spawn(move || child.wait());
            return None;
        }
    }
    Some(format!("open {target} in a browser"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_list_ends_with_system_opener() {
        let list = browser_commands("/tmp/x.html");
        assert_eq!(list.last().unwrap().last().unwrap(), "/tmp/x.html");
    }
}
