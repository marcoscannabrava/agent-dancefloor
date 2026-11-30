//! Writes the trajectory explorer page.
//!
//! The page is one self-contained HTML file: style, script and data
//! are inlined, so it works offline and loads nothing.

use std::io;
use std::path::{Path, PathBuf};

use crate::model::ClientKind;
use crate::summary;
use crate::trajectory::{self, Trajectory};

const PAGE: &str = include_str!("../assets/explorer/index.html");
const STYLE: &str = include_str!("../assets/explorer/style.css");
const SCRIPT: &str = include_str!("../assets/explorer/app.js");

/// Build the page for a log; return its path.
pub fn write_log(client: ClientKind, log: &Path, focus_agent: Option<&str>) -> io::Result<PathBuf> {
    let mut trajectory = trajectory::load(client, log)?;
    if trajectory.session_id.is_empty() {
        trajectory.session_id = log
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    trajectory.focus_agent = focus_agent.map(str::to_string);
    trajectory.ai_summary = summary::cached(client, &trajectory.session_id);
    write(&trajectory)
}

/// Write the page to the temp folder.
pub fn write(trajectory: &Trajectory) -> io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("dancefloor");
    std::fs::create_dir_all(&dir)?;
    let name: String = trajectory
        .session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let path = dir.join(format!("{}-{name}.html", trajectory.client.to_lowercase()));
    std::fs::write(&path, render(trajectory)?)?;
    Ok(path)
}

/// The full page as text.
pub fn render(trajectory: &Trajectory) -> io::Result<String> {
    let data = serde_json::to_string(trajectory).map_err(io::Error::other)?;
    let title = trajectory
        .title
        .clone()
        .unwrap_or_else(|| format!("{} session", trajectory.client));
    Ok(PAGE
        .replacen("{{TITLE}}", &html_escape(&title), 1)
        .replacen("/*{{STYLE}}*/", STYLE, 1)
        .replacen("/*{{SCRIPT}}*/", SCRIPT, 1)
        .replacen("{{DATA}}", &script_safe(&data), 1))
}

/// JSON that cannot close its script tag.
fn script_safe(json: &str) -> String {
    // `<` only occurs inside JSON strings.
    json.replace('<', "\\u003c")
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        // Keeps placeholders out of the title.
        .replace('{', "&#123;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_cannot_close_the_script_tag() {
        let trajectory = Trajectory {
            title: Some("</script><b>".into()),
            client: "Claude".into(),
            ..Default::default()
        };
        let page = render(&trajectory).unwrap();
        assert_eq!(
            page.matches("</script>").count(),
            page.matches("<script").count()
        );
        assert!(page.contains("&lt;/script&gt;"));
        let start = page.find("id=\"data\">").unwrap() + 10;
        let end = start + page[start..].find("</script>").unwrap();
        let back: serde_json::Value = serde_json::from_str(&page[start..end]).unwrap();
        assert_eq!(back["title"], "</script><b>");
    }
}
