//! Flat steps for the in-terminal thread view.
//!
//! Built from the trajectory parser, so the TUI and the
//! explorer page read logs the same way.

use std::path::Path;

use serde_json::Value;

use crate::trajectory::{self, Part, StepKind};

/// One thing an agent did.
#[derive(Debug, PartialEq)]
pub enum Step {
    Prompt(String),
    Thinking(String),
    /// Text the agent wrote back.
    Reply(String),
    Call {
        tool: String,
        summary: String,
        input: String,
    },
}

/// Input keys that name a call's target.
const INPUT_KEYS: [&str; 12] = [
    "command",
    "CommandLine",
    "cmd",
    "file_path",
    "Path",
    "path",
    "pattern",
    "url",
    "query",
    "skill",
    "prompt",
    "Prompt",
];

/// Read one agent log (detecting client from path).
pub fn thread(log: &Path) -> std::io::Result<Vec<Step>> {
    let client = trajectory::client_for(log);
    let trajectory = trajectory::load(client, log)?;
    let mut steps = Vec::new();
    let Some(agent) = trajectory.agents.first() else {
        return Ok(steps);
    };
    for step in &agent.steps {
        for part in &step.parts {
            match (step.kind, part) {
                (StepKind::Prompt, Part::Text { text }) => steps.push(Step::Prompt(text.clone())),
                (StepKind::Model, Part::Text { text }) => {
                    steps.push(Step::Reply(text.trim().to_string()))
                }
                (StepKind::Model, Part::Thinking { text, hidden, .. }) => {
                    steps.push(Step::Thinking(if *hidden {
                        "(redacted)".to_string()
                    } else {
                        text.trim().to_string()
                    }))
                }
                (StepKind::Model, Part::Call(call)) => steps.push(Step::Call {
                    tool: call.name.clone(),
                    summary: call.summary.clone(),
                    input: call_input(&call.input),
                }),
                _ => {}
            }
        }
    }
    Ok(steps)
}

/// The input that says what the call did.
fn call_input(input: &Value) -> String {
    if let Some(text) = input.as_str() {
        return text.to_string();
    }
    if let Some(parts) = input.as_array() {
        return parts
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
    }
    for key in INPUT_KEYS {
        match input.get(key) {
            Some(Value::String(text)) => return text.clone(),
            Some(Value::Array(parts)) => return call_input(&Value::Array(parts.clone())),
            _ => {}
        }
    }
    serde_json::to_string_pretty(input).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(lines: &[&str]) -> Vec<Step> {
        let dir =
            std::env::temp_dir().join(format!("df-digest-{}-{}", std::process::id(), lines.len()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("t.jsonl");
        std::fs::write(&log, lines.join("\n")).unwrap();
        let got = thread(&log).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        got
    }

    #[test]
    fn claude_keeps_prompt_thinking_and_calls() {
        let got = steps(&[
            r#"{"type":"user","message":{"content":"fix it"}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"look first"},{"type":"text","text":"hi"},{"type":"tool_use","name":"Bash","input":{"command":"ls\n-la","description":"List"}}]}}"#,
        ]);
        assert_eq!(
            got,
            vec![
                Step::Prompt("fix it".into()),
                Step::Thinking("look first".into()),
                Step::Reply("hi".into()),
                Step::Call {
                    tool: "Bash".into(),
                    summary: "List".into(),
                    input: "ls\n-la".into(),
                },
            ]
        );
    }

    #[test]
    fn claude_skips_inline_sidechains() {
        let got = steps(&[r#"{"type":"user","isSidechain":true,"message":{"content":"sub"}}"#]);
        assert!(got.is_empty());
    }
}
