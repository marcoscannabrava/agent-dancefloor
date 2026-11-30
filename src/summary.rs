//! On-demand AI summary of a run.
//!
//! Runs `claude -p` only when the user asks. The result is cached
//! per session, with the log size, so the page can flag stale summaries.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::model::ClientKind;
use crate::trajectory::{self, Part, StepKind, Trajectory};

/// Most characters sent to the model.
const INPUT_MAX: usize = 150_000;
const MODEL_DEFAULT: &str = "sonnet";

const INSTRUCTIONS: &str = "You review the trajectory of a coding agent. \
The user message is a condensed log. Each line starts with a step reference \
in brackets, such as [main#12] or [a1b2#3]. Write for an engineer who must \
understand the run fast. Be concrete: name files, commands, and decisions. \
Cite the step references that support each item. Do not invent facts. \
Return only the JSON that the schema asks for.";

fn schema() -> Value {
    let items = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "text": {"type": "string"},
                "steps": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["text", "steps"]
        }
    });
    json!({
        "type": "object",
        "properties": {
            "summary": {"type": "string", "description": "What was asked, what the agent did, and the outcome. 3-6 sentences."},
            "outcome": {"type": "string", "enum": ["done", "partial", "failed", "unclear"]},
            "findings": items.clone(),
            "decisions": items.clone(),
            "problems": items.clone(),
            "open_items": items
        },
        "required": ["summary", "outcome", "findings", "decisions", "problems", "open_items"]
    })
}

/// Where a session's summary lives.
fn cache_path(client: ClientKind, id: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    Some(
        base.join("dancefloor")
            .join("summaries")
            .join(format!("{}-{id}.json", client.label().to_lowercase())),
    )
}

/// The saved summary, if any.
pub fn cached(client: ClientKind, id: &str) -> Option<Value> {
    let text = std::fs::read_to_string(cache_path(client, id)?).ok()?;
    serde_json::from_str(&text).ok()
}

/// Summarize a log and save the result.
pub fn run(client: ClientKind, log: &Path) -> Result<(), String> {
    let trajectory = trajectory::load(client, log).map_err(|e| e.to_string())?;
    let id = if trajectory.session_id.is_empty() {
        log.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        trajectory.session_id.clone()
    };
    let input = condense(&trajectory, INPUT_MAX);
    let mut summary = ask_model(&input)?;
    if let Some(map) = summary.as_object_mut() {
        map.insert("log_bytes".into(), json!(trajectory.log_bytes));
        map.insert("created_ms".into(), json!(crate::app::App::now_ms()));
        map.insert("model".into(), json!(model_name()));
    }
    let path = cache_path(client, &id).ok_or("no cache folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, summary.to_string()).map_err(|e| e.to_string())
}

fn model_name() -> String {
    std::env::var("DANCEFLOOR_SUMMARY_MODEL").unwrap_or_else(|_| MODEL_DEFAULT.to_string())
}

/// The command; `DANCEFLOOR_SUMMARIZER` replaces `claude`.
fn ask_model(input: &str) -> Result<Value, String> {
    let program = std::env::var("DANCEFLOOR_SUMMARIZER").unwrap_or_else(|_| "claude".into());
    let dir = std::env::temp_dir().join("dancefloor");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut child = Command::new(&program)
        .args([
            "-p",
            "--output-format",
            "json",
            "--no-session-persistence",
            "--tools",
            "",
        ])
        .args(["--model", &model_name()])
        .args(["--system-prompt", INSTRUCTIONS])
        .args(["--json-schema", &schema().to_string()])
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .chain(stdout.lines())
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        return Err(format!(
            "{program} failed: {}",
            reason.chars().take(80).collect::<String>()
        ));
    }
    parse_reply(&stdout)
}

/// Pull the summary out of the CLI reply.
fn parse_reply(stdout: &str) -> Result<Value, String> {
    let reply: Value =
        serde_json::from_str(stdout.trim()).map_err(|_| "reply is not JSON".to_string())?;
    if reply.get("is_error").and_then(Value::as_bool) == Some(true) {
        let text = reply
            .get("result")
            .and_then(Value::as_str)
            .unwrap_or("model error");
        return Err(text.chars().take(80).collect());
    }
    if let Some(found) = reply.get("structured_output").filter(|v| v.is_object()) {
        return Ok(found.clone());
    }
    if reply.get("summary").is_some() {
        return Ok(reply);
    }
    let text = reply
        .get("result")
        .and_then(Value::as_str)
        .ok_or("no result in reply")?;
    let body = text
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```");
    serde_json::from_str(body.trim()).map_err(|_| "summary is not JSON".to_string())
}

/// A short log with step references.
pub fn condense(trajectory: &Trajectory, max: usize) -> String {
    // Shrink the caps until the text fits.
    for (think, result, reply) in [
        (1200, 400, 4000),
        (500, 200, 2000),
        (200, 100, 1000),
        (0, 60, 600),
    ] {
        let text = condense_with(trajectory, think, result, reply);
        if text.len() <= max {
            return text;
        }
        if think == 0 {
            return head_tail(&text, max);
        }
    }
    String::new()
}

fn condense_with(trajectory: &Trajectory, think: usize, result: usize, reply: usize) -> String {
    let mut out = String::new();
    let title = trajectory.title.as_deref().unwrap_or("untitled");
    out.push_str(&format!(
        "Session: {title} ({}). cwd: {}\n",
        trajectory.client,
        trajectory.cwd.as_deref().unwrap_or("?")
    ));
    for agent in &trajectory.agents {
        out.push_str(&format!("\n## Agent {} — {}\n", agent.id, agent.title));
        for (index, step) in agent.steps.iter().enumerate() {
            let at = format!("[{}#{index}]", agent.id);
            match step.kind {
                StepKind::Prompt => {
                    for part in &step.parts {
                        if let Part::Text { text } = part {
                            out.push_str(&format!("{at} USER: {}\n", clip(text, reply)));
                        }
                    }
                }
                StepKind::System => {
                    for part in &step.parts {
                        if let Part::Text { text } = part {
                            let label = step.label.as_deref().unwrap_or("system");
                            out.push_str(&format!(
                                "{at} {}: {}\n",
                                label.to_uppercase(),
                                clip(text, 300)
                            ));
                        }
                    }
                }
                StepKind::Model => {
                    for part in &step.parts {
                        match part {
                            Part::Thinking {
                                text,
                                hidden: false,
                                ..
                            } if think > 0 => {
                                out.push_str(&format!("{at} THINKING: {}\n", clip(text, think)));
                            }
                            Part::Text { text } => {
                                out.push_str(&format!("{at} REPLY: {}\n", clip(text, reply)))
                            }
                            Part::Call(call) => {
                                let what = if call.summary.is_empty() {
                                    &call.target
                                } else {
                                    &call.summary
                                };
                                let outcome = match &call.result {
                                    Some(r) if r.error => {
                                        format!("ERROR: {}", clip(&r.text, result.max(200)))
                                    }
                                    Some(r) => format!("ok: {}", clip(&r.text, result)),
                                    None => "no result".to_string(),
                                };
                                let child = call
                                    .child
                                    .as_deref()
                                    .map(|c| format!(" (agent {c})"))
                                    .unwrap_or_default();
                                out.push_str(&format!(
                                    "{at} CALL {}({}){child} -> {outcome}\n",
                                    call.name,
                                    clip(what, 200)
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    out
}

/// One line, at most `max` chars.
fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    flat.chars().take(max).collect::<String>() + "…"
}

/// Keep the start and the end.
fn head_tail(text: &str, max: usize) -> String {
    let head_len = max * 3 / 10;
    let tail_len = max - head_len - 40;
    let mut head_end = head_len.min(text.len());
    while !text.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = text.len().saturating_sub(tail_len);
    while !text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    format!(
        "{}\n[… middle of the log left out …]\n{}",
        &text[..head_end],
        &text[tail_start..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_structured_output() {
        let got = parse_reply(
            r#"{"type":"result","is_error":false,"result":"","structured_output":{"summary":"s"}}"#,
        )
        .unwrap();
        assert_eq!(got["summary"], "s");
        let got = parse_reply(r#"{"result":"```json\n{\"summary\":\"t\"}\n```"}"#).unwrap();
        assert_eq!(got["summary"], "t");
        assert!(parse_reply(r#"{"is_error":true,"result":"nope"}"#).is_err());
    }

    #[test]
    fn condense_fits_the_cap() {
        let text = "x".repeat(10_000);
        let mut trajectory = Trajectory::default();
        let mut agent = trajectory::Agent {
            id: "main".into(),
            ..Default::default()
        };
        for i in 0..200 {
            agent
                .steps
                .push(trajectory::Step::text(StepKind::Prompt, i, None, i, &text));
        }
        trajectory.agents.push(agent);
        let out = condense(&trajectory, 50_000);
        assert!(out.len() <= 50_000);
        assert!(out.contains("[main#0]"));
        assert!(out.contains("[main#199]"));
    }
}
