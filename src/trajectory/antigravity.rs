//! Antigravity session logs (`brain/<id>/.system_generated/logs/transcript.jsonl`).

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::providers::antigravity as provider;

use super::*;

pub fn load(log: &Path) -> std::io::Result<Trajectory> {
    let session_id = session_id_from_log(log);
    let home = antigravity_home_from_log(log);

    let mut trajectory = Trajectory {
        session_id: session_id.clone(),
        ..Default::default()
    };
    if let Some(home) = &home {
        trajectory.title = provider::annotation_title(home, &session_id);
        trajectory.cwd = provider::history_workspaces(home)
            .remove(&session_id)
            .map(|p| p.display().to_string());
    }

    let mut visited = HashSet::new();
    visited.insert(session_id.clone());

    let (main, spawned) = load_agent(
        "main",
        "Main agent",
        None,
        None,
        None,
        log,
        home.as_deref(),
    )?;
    trajectory.agents.push(main);

    let mut queue: VecDeque<SpawnedAgent> = spawned.into_iter().collect();
    while let Some(child) = queue.pop_front() {
        if !visited.insert(child.id.clone()) {
            continue;
        }
        let Some(child_log) = child.log else {
            continue;
        };
        if !child_log.is_file() {
            continue;
        }
        if let Ok((agent, nested)) = load_agent(
            &child.id,
            &child.title,
            child.agent_type,
            Some(child.parent),
            Some(child.spawn_call),
            &child_log,
            home.as_deref(),
        ) {
            trajectory.agents.push(agent);
            queue.extend(nested);
        }
    }

    Ok(trajectory)
}

struct SpawnedAgent {
    id: String,
    title: String,
    agent_type: Option<String>,
    parent: String,
    spawn_call: String,
    log: Option<PathBuf>,
}

struct PendingCall {
    id: String,
    step_idx: usize,
    part_idx: usize,
    ts: Option<i64>,
    name: String,
    role: String,
    agent_type: String,
}

fn load_agent(
    id: &str,
    title: &str,
    agent_type: Option<String>,
    parent: Option<String>,
    spawn_call: Option<String>,
    log: &Path,
    home: Option<&Path>,
) -> std::io::Result<(Agent, Vec<SpawnedAgent>)> {
    let text = std::fs::read_to_string(log)?;
    let mut agent = Agent {
        id: id.to_string(),
        title: title.to_string(),
        agent_type,
        parent,
        spawn_call,
        log_path: log.display().to_string(),
        ..Default::default()
    };

    let mut pending: VecDeque<PendingCall> = VecDeque::new();
    let mut spawned = Vec::new();
    let mut turn = 0u32;

    for (line_no, raw_line) in text.lines().enumerate() {
        let Ok(entry) = serde_json::from_str::<Value>(raw_line) else {
            continue;
        };
        let line = line_no as u32 + 1;
        let ts = parse_ts(entry.get("created_at"));
        let step_index = entry.get("step_index").and_then(Value::as_u64).unwrap_or(line as u64);
        let step_type = entry.get("type").and_then(Value::as_str).unwrap_or("");
        let step_status = entry.get("status").and_then(Value::as_str).unwrap_or("");

        match step_type {
            "USER_INPUT" => {
                let raw = entry.get("content").and_then(Value::as_str).unwrap_or("");
                let prompt = provider::extract_user_request(raw);
                if !prompt.is_empty() {
                    turn += 1;
                    agent
                        .steps
                        .push(Step::text(StepKind::Prompt, turn, ts, line, &prompt));
                }
            }
            "PLANNER_RESPONSE" => {
                pending.clear();
                let mut step = Step::new(StepKind::Model, turn, ts, line);
                step.model = entry
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|m| !m.is_empty())
                    .map(str::to_string);
                if agent.model.is_none() {
                    agent.model = step.model.clone();
                }
                let input = entry.get("input_tokens").and_then(Value::as_u64);
                let cache_read = entry.get("cache_read_tokens").and_then(Value::as_u64);
                let output = entry.get("output_tokens").and_then(Value::as_u64);
                if input.is_some() || cache_read.is_some() || output.is_some() {
                    step.usage = Some(Usage {
                        input: input.unwrap_or(0),
                        cache_read: cache_read.unwrap_or(0),
                        cache_write: 0,
                        output: output.unwrap_or(0),
                        thinking: 0,
                    });
                }
                if let Some(thinking) = entry.get("thinking").and_then(Value::as_str) {
                    if !thinking.trim().is_empty() {
                        step.parts.push(Part::Thinking {
                            text: cap(thinking),
                            ms: None,
                            hidden: false,
                        });
                    }
                }
                if let Some(content) = entry.get("content").and_then(Value::as_str) {
                    if !content.trim().is_empty() {
                        step.parts.push(Part::Text { text: cap(content) });
                    }
                }

                let step_idx = agent.steps.len();
                let calls = entry
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                for (i, call) in calls.iter().enumerate() {
                    let name = call.get("name").and_then(Value::as_str).unwrap_or("");
                    let raw_args = call.get("args").unwrap_or(&Value::Null);
                    let decoded = provider::decode_tool_args(raw_args);
                    let call_id = format!("s{step_index}-c{i}");
                    let mut tool_call = new_call(&call_id, name, decoded.clone());
                    if tool_call.summary.is_empty() {
                        if let Some(summary) = decoded
                            .get("toolSummary")
                            .and_then(Value::as_str)
                            .or_else(|| {
                                (name == "invoke_subagent")
                                    .then(|| decoded.get("Role").and_then(Value::as_str))
                                    .flatten()
                            })
                        {
                            tool_call.summary = summary.to_string();
                        }
                    }
                    let part_idx = step.parts.len();
                    step.parts.push(Part::Call(Box::new(tool_call)));
                    pending.push_back(PendingCall {
                        id: call_id,
                        step_idx,
                        part_idx,
                        ts,
                        name: name.to_string(),
                        role: decoded
                            .get("Role")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        agent_type: decoded
                            .get("TypeName")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    });
                }
                agent.steps.push(step);
            }
            "GENERIC" => {
                let raw = entry.get("content").and_then(Value::as_str).unwrap_or("");
                let (step_dur_ms, mut body) = provider::strip_step_timestamps(raw);
                let err_msg = entry.get("error").and_then(Value::as_str).unwrap_or("");
                let error = step_status == "ERROR" || !err_msg.is_empty();
                if body.is_empty() && !err_msg.is_empty() {
                    body = err_msg.to_string();
                }

                if let Some(p) = pending.pop_front() {
                    let (text, truncated) = cap_flag(&body);
                    let mut child_id_for_call = None;
                    if p.name == "invoke_subagent" {
                        if let Some((child_id, uri_path)) = provider::parse_subagent_result(&body) {
                            let child_log = uri_path
                                .filter(|path| path.is_file())
                                .or_else(|| home.and_then(|h| provider::session_transcript_path(h, &child_id)));
                            let child_title = if p.role.is_empty() {
                                child_id.chars().take(8).collect()
                            } else {
                                p.role.clone()
                            };
                            child_id_for_call = Some(child_id.clone());
                            spawned.push(SpawnedAgent {
                                id: child_id,
                                title: child_title,
                                agent_type: (!p.agent_type.is_empty()).then_some(p.agent_type),
                                parent: id.to_string(),
                                spawn_call: p.id.clone(),
                                log: child_log,
                            });
                        }
                    }

                    if let Some(Part::Call(call)) = agent
                        .steps
                        .get_mut(p.step_idx)
                        .and_then(|s| s.parts.get_mut(p.part_idx))
                    {
                        if child_id_for_call.is_some() {
                            call.child = child_id_for_call;
                        }
                        call.result = Some(ToolResult {
                            ts,
                            ms: step_dur_ms.or_else(|| span(p.ts, ts)),
                            error,
                            text,
                            truncated,
                            ..Default::default()
                        });
                    }
                }
            }
            "SYSTEM_MESSAGE" => {
                let raw = entry.get("content").and_then(Value::as_str).unwrap_or("");
                if !raw.trim().is_empty() {
                    let mut step = Step::text(StepKind::System, turn, ts, line, raw.trim());
                    step.label = Some("system".to_string());
                    agent.steps.push(step);
                }
            }
            "ERROR_MESSAGE" => {
                let err = entry.get("error").and_then(Value::as_str).unwrap_or("");
                if !err.trim().is_empty() {
                    let mut step = Step::text(StepKind::System, turn, ts, line, err.trim());
                    step.label = Some("error".to_string());
                    agent.steps.push(step);
                }
            }
            _ => {}
        }
    }

    Ok((agent, spawned))
}

/// Extract `<id>` from `.../brain/<id>/.system_generated/logs/transcript.jsonl`.
fn session_id_from_log(log: &Path) -> String {
    let mut prev: Option<&std::ffi::OsStr> = None;
    for comp in log.components() {
        let name = comp.as_os_str();
        if prev.and_then(|p| p.to_str()) == Some("brain") {
            if let Some(id) = name.to_str() {
                return id.to_string();
            }
        }
        prev = Some(name);
    }
    log.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("antigravity")
        .to_string()
}

/// Extract `<home>` from `<home>/brain/<id>/.system_generated/logs/transcript.jsonl`.
fn antigravity_home_from_log(log: &Path) -> Option<PathBuf> {
    for ancestor in log.ancestors() {
        if ancestor.file_name().and_then(|n| n.to_str()) == Some("brain") {
            return ancestor.parent().map(Path::to_path_buf);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_calls_and_attaches_subagents() {
        let root = std::env::temp_dir().join(format!("df-ag-traj-{}", std::process::id()));
        let main_id = "aaaa-1111";
        let child_id = "bbbb-2222";
        let main_log = root
            .join("brain")
            .join(main_id)
            .join(".system_generated/logs/transcript.jsonl");
        let child_log = root
            .join("brain")
            .join(child_id)
            .join(".system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(main_log.parent().unwrap()).unwrap();
        std::fs::create_dir_all(child_log.parent().unwrap()).unwrap();
        std::fs::write(
            &child_log,
            [
                r#"{"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-02T19:00:02Z","content":"investigate"}"#,
                r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-02T19:00:03Z","model":"gemini-4-neon-medium","content":"found it"}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        let child_uri = format!("file://{}", child_log.display());
        std::fs::write(
            &main_log,
            [
                r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-12-02T19:00:00Z","content":"<USER_REQUEST>\ncheck repo\n</USER_REQUEST>"}"#.to_string(),
                r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-02T19:00:01Z","model":"gemini-4-neon-medium","input_tokens":100,"cache_read_tokens":50,"output_tokens":20,"thinking":"checking","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"ls\"","toolSummary":"\"List files\""}},{"name":"invoke_subagent","args":{"Role":"\"Researcher\"","TypeName":"\"research\""}}]}"#.to_string(),
                r#"{"step_index":2,"source":"MODEL","type":"GENERIC","status":"ERROR","error":"boom","created_at":"2026-12-02T19:00:02Z","content":"Created At: 2026-12-02T14:00:01-05:00\nCompleted At: 2026-12-02T14:00:02-05:00\nfailed"}"#.to_string(),
                serde_json::json!({
                    "step_index": 3,
                    "source": "MODEL",
                    "type": "GENERIC",
                    "status": "DONE",
                    "created_at": "2026-12-02T19:00:03Z",
                    "content": format!("Created the following subagent:\n{{\"conversationId\":\"{child_id}\",\"logAbsoluteUri\":\"{child_uri}\"}}")
                })
                .to_string(),
            ]
            .join("\n"),
        )
        .unwrap();

        let trajectory = super::super::load(ClientKind::Antigravity, &main_log).unwrap();
        std::fs::remove_dir_all(&root).ok();

        assert_eq!(trajectory.session_id, main_id);
        assert_eq!(trajectory.agents.len(), 2);
        assert_eq!(trajectory.agents[1].id, child_id);
        assert_eq!(trajectory.agents[1].title, "Researcher");
        assert_eq!(trajectory.agents[1].parent.as_deref(), Some("main"));

        let model_step = &trajectory.agents[0].steps[1];
        let Part::Call(cmd_call) = &model_step.parts[1] else {
            panic!("expected cmd call")
        };
        assert_eq!(cmd_call.target, "ls");
        assert_eq!(cmd_call.summary, "List files");
        let res = cmd_call.result.as_ref().unwrap();
        assert!(res.error);
        assert_eq!(res.ms, Some(1000));

        let Part::Call(sub_call) = &model_step.parts[2] else {
            panic!("expected subagent call")
        };
        assert_eq!(sub_call.child.as_deref(), Some(child_id));
    }
}
