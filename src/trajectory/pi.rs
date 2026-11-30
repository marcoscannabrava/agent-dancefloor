//! Pi session logs, on the active branch.

use std::path::Path;

use serde_json::Value;

use super::*;

pub fn load(log: &Path) -> std::io::Result<Trajectory> {
    let text = std::fs::read_to_string(log)?;
    let entries: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let mut trajectory = Trajectory::default();
    if let Some(header) = entries
        .iter()
        .find(|e| e.get("type").and_then(Value::as_str) == Some("session"))
    {
        let text = |key: &str| header.get(key).and_then(Value::as_str).map(str::to_string);
        trajectory.session_id = text("id").unwrap_or_default();
        trajectory.cwd = text("cwd");
    }
    // Line numbers by entry id.
    let lines: HashMap<&str, u32> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((e.get("id")?.as_str()?, i as u32 + 1)))
        .collect();
    let mut images = ImageBudget::default();
    let mut agent = Agent {
        id: "main".to_string(),
        title: "Main agent".to_string(),
        log_path: log.display().to_string(),
        ..Default::default()
    };
    let mut calls = CallIndex::default();
    let mut turn = 0;
    for entry in crate::providers::pi::active_path(&entries) {
        let ts = parse_ts(entry.get("timestamp"));
        let line = entry
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| lines.get(id).copied())
            .unwrap_or(0);
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "session_info" => {
                trajectory.title = entry
                    .get("name")
                    .or_else(|| entry.get("title"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            }
            "compaction" => {
                let mut step = Step::text(StepKind::System, turn, ts, line, "Context compacted");
                step.label = Some("compact".to_string());
                agent.steps.push(step);
            }
            "message" => {
                let message = entry.get("message").unwrap_or(&Value::Null);
                let content = message.get("content").unwrap_or(&Value::Null);
                match message.get("role").and_then(Value::as_str).unwrap_or("") {
                    "user" => {
                        let text = block_text(content);
                        if !text.trim().is_empty() {
                            turn += 1;
                            agent.steps.push(Step::text(
                                StepKind::Prompt,
                                turn,
                                ts,
                                line,
                                text.trim(),
                            ));
                        }
                    }
                    "assistant" => {
                        let mut step = Step::new(StepKind::Model, turn, ts, line);
                        let text = |key: &str| {
                            message.get(key).and_then(Value::as_str).map(str::to_string)
                        };
                        step.model = text("model");
                        step.stop = text("stopReason");
                        if agent.model.is_none() {
                            agent.model = step.model.clone();
                        }
                        if let Some(u) = message.get("usage") {
                            let n = |key: &str| u.get(key).and_then(Value::as_u64).unwrap_or(0);
                            step.usage = Some(Usage {
                                input: n("input"),
                                cache_read: n("cacheRead"),
                                cache_write: n("cacheWrite"),
                                output: n("output"),
                                thinking: 0,
                            });
                        }
                        let index = agent.steps.len();
                        for part in content.as_array().into_iter().flatten() {
                            let field =
                                |key: &str| part.get(key).and_then(Value::as_str).unwrap_or("");
                            let item = match field("type") {
                                "text" if !field("text").trim().is_empty() => Part::Text {
                                    text: cap(field("text")),
                                },
                                "thinking" => Part::Thinking {
                                    text: cap(field("thinking")),
                                    ms: None,
                                    hidden: field("thinking").trim().is_empty(),
                                },
                                "toolCall" => {
                                    calls.add(field("id"), index, step.parts.len());
                                    let input =
                                        part.get("arguments").cloned().unwrap_or(Value::Null);
                                    Part::Call(Box::new(new_call(
                                        field("id"),
                                        field("name"),
                                        input,
                                    )))
                                }
                                _ => continue,
                            };
                            step.parts.push(item);
                        }
                        agent.steps.push(step);
                    }
                    "toolResult" => {
                        let id = message
                            .get("toolCallId")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let call_ts = calls
                            .places
                            .get(id)
                            .and_then(|(s, _)| agent.steps.get(*s))
                            .and_then(|s| s.ts);
                        let mut found = Vec::new();
                        for part in content.as_array().into_iter().flatten() {
                            if part.get("type").and_then(Value::as_str) == Some("image") {
                                let media = part
                                    .get("mimeType")
                                    .and_then(Value::as_str)
                                    .unwrap_or("image/png");
                                if let Some(data) = part.get("data").and_then(Value::as_str) {
                                    found.extend(images.take(media, data));
                                }
                            }
                        }
                        let (text, truncated) = cap_flag(&block_text(content));
                        if let Some(call) = calls.find(&mut agent.steps, id) {
                            call.result = Some(ToolResult {
                                ts,
                                ms: span(call_ts, ts),
                                error: message.get("isError").and_then(Value::as_bool)
                                    == Some(true),
                                text,
                                truncated,
                                images: found,
                                ..Default::default()
                            });
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    trajectory.agents.push(agent);
    Ok(trajectory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_pi_calls_on_the_active_branch() {
        let dir = std::env::temp_dir().join(format!("df-pi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("s.jsonl");
        std::fs::write(
            &log,
            [
                r#"{"type":"session","id":"s1","cwd":"/w"}"#,
                r#"{"type":"message","id":"a","parentId":null,"timestamp":"2026-01-01T00:00:00Z","message":{"role":"user","content":"go"}}"#,
                r#"{"type":"message","id":"b","parentId":"a","timestamp":"2026-01-01T00:00:01Z","message":{"role":"assistant","model":"m","content":[{"type":"toolCall","id":"c1","name":"bash","arguments":{"command":"ls"}}]}}"#,
                r#"{"type":"message","id":"c","parentId":"b","timestamp":"2026-01-01T00:00:03Z","message":{"role":"toolResult","toolCallId":"c1","isError":true,"content":[{"type":"text","text":"no"}]}}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        let trajectory = load(&log).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        let steps = &trajectory.agents[0].steps;
        assert_eq!(steps.len(), 2);
        let Part::Call(call) = &steps[1].parts[0] else {
            panic!()
        };
        let result = call.result.as_ref().unwrap();
        assert!(result.error);
        assert_eq!(result.ms, Some(2000));
    }
}
