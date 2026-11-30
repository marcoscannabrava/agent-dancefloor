//! Codex rollouts, with child threads.

use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::*;

pub fn load(log: &Path) -> std::io::Result<Trajectory> {
    let mut trajectory = Trajectory::default();
    let mut images = ImageBudget::default();
    let (mut main, meta) = read_thread(log, &mut images)?;
    main.id = "main".to_string();
    main.title = "Main agent".to_string();
    trajectory.session_id = meta.id.clone().unwrap_or_default();
    trajectory.cwd = meta.cwd;
    trajectory.git_branch = meta.branch;
    trajectory.title = meta.id.as_deref().and_then(|id| thread_name(log, id));
    trajectory.agents.push(main);
    if let Some(id) = &meta.id {
        for path in child_logs(log, id) {
            let Ok((mut agent, child)) = read_thread(&path, &mut images) else {
                continue;
            };
            agent.id = child.id.unwrap_or_else(|| path.display().to_string());
            agent.agent_type = child.kind.clone();
            agent.title = child.kind.unwrap_or_else(|| "subagent".to_string());
            agent.parent = Some("main".to_string());
            trajectory.agents.push(agent);
        }
    }
    Ok(trajectory)
}

#[derive(Default)]
struct Meta {
    id: Option<String>,
    cwd: Option<String>,
    branch: Option<String>,
    parent: Option<String>,
    /// Subagent role, such as `review`.
    kind: Option<String>,
}

fn read_meta(payload: &Value) -> Meta {
    let text = |path: &str| {
        payload
            .pointer(path)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    Meta {
        id: text("/id").or_else(|| text("/session_id")),
        cwd: text("/cwd"),
        branch: text("/git/branch"),
        parent: text("/parent_thread_id"),
        kind: text("/source/subagent").or_else(|| {
            payload
                .pointer("/source/subagent")
                .filter(|v| !v.is_null())
                .map(|v| v.to_string())
        }),
    }
}

struct Reader<'a> {
    agent: Agent,
    calls: CallIndex,
    turn: u32,
    /// The step that takes model output.
    open: Option<usize>,
    model: Option<String>,
    images: &'a mut ImageBudget,
}

fn read_thread(log: &Path, images: &mut ImageBudget) -> std::io::Result<(Agent, Meta)> {
    let file = std::fs::File::open(log)?;
    let mut meta = Meta::default();
    let mut reader = Reader {
        agent: Agent {
            log_path: log.display().to_string(),
            ..Default::default()
        },
        calls: CallIndex::default(),
        turn: 0,
        open: None,
        model: None,
        images,
    };
    for (index, line) in std::io::BufReader::new(file).lines().enumerate() {
        let Ok(entry) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        if entry.get("type").and_then(Value::as_str) == Some("session_meta") && meta.id.is_none() {
            meta = read_meta(entry.get("payload").unwrap_or(&Value::Null));
        }
        reader.entry(&entry, index as u32 + 1);
    }
    reader.agent.model = reader.model.clone();
    Ok((reader.agent, meta))
}

impl Reader<'_> {
    fn entry(&mut self, entry: &Value, line: u32) {
        let ts = parse_ts(entry.get("timestamp"));
        let payload = entry.get("payload").unwrap_or(&Value::Null);
        let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "turn_context" => {
                if let Some(model) = payload.get("model").and_then(Value::as_str) {
                    self.model = Some(model.to_string());
                }
            }
            "event_msg" => match kind {
                "token_count" => self.usage(payload),
                "task_complete" => {
                    if let Some(ms) = payload.get("duration_ms").and_then(Value::as_u64) {
                        self.agent.turns.push(TurnTime {
                            turn: self.turn,
                            ms,
                        });
                    }
                    self.open = None;
                }
                "turn_aborted" => {
                    let step = Step::text(StepKind::System, self.turn, ts, line, "Turn aborted");
                    self.push_system(step, "aborted");
                }
                _ => {}
            },
            "compacted" => {
                let step = Step::text(StepKind::System, self.turn, ts, line, "Context compacted");
                self.push_system(step, "compact");
            }
            "response_item" => self.item(payload, kind, ts, line),
            _ => {}
        }
    }

    fn push_system(&mut self, mut step: Step, label: &str) {
        step.label = Some(label.to_string());
        self.agent.steps.push(step);
        self.open = None;
    }

    fn item(&mut self, p: &Value, kind: &str, ts: Option<i64>, line: u32) {
        let role = p.get("role").and_then(Value::as_str).unwrap_or("");
        match kind {
            "message" if role == "user" => {
                let text = text_of(p.get("content"));
                if text.trim().is_empty() || is_injected(&text) {
                    return;
                }
                self.turn += 1;
                self.agent.steps.push(Step::text(
                    StepKind::Prompt,
                    self.turn,
                    ts,
                    line,
                    text.trim(),
                ));
                self.open = None;
            }
            "message" if role == "assistant" => {
                let text = text_of(p.get("content"));
                if !text.trim().is_empty() {
                    self.model_step(ts, line).parts.push(Part::Text {
                        text: cap(text.trim()),
                    });
                }
            }
            "reasoning" => {
                let summary = text_of(p.get("summary"));
                let body = text_of(p.get("content"));
                let text = [summary.trim(), body.trim()]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let hidden = text.is_empty();
                self.model_step(ts, line).parts.push(Part::Thinking {
                    text: cap(&text),
                    ms: None,
                    hidden,
                });
            }
            "function_call" | "custom_tool_call" | "local_shell_call" | "web_search_call" => {
                let id = p
                    .get("call_id")
                    .or_else(|| p.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let name = match kind {
                    "local_shell_call" => "shell",
                    "web_search_call" => "web_search",
                    _ => p.get("name").and_then(Value::as_str).unwrap_or("tool"),
                }
                .to_string();
                let input = match kind {
                    "local_shell_call" => p.pointer("/action/command").cloned(),
                    "web_search_call" => p.get("action").cloned(),
                    _ => p
                        .get("arguments")
                        .or_else(|| p.get("input"))
                        .map(|raw| match raw {
                            Value::String(text) => serde_json::from_str::<Value>(text)
                                .ok()
                                .filter(Value::is_object)
                                .unwrap_or_else(|| raw.clone()),
                            other => other.clone(),
                        }),
                }
                .unwrap_or(Value::Null);
                let step = self.open_index(ts, line);
                let parts = &mut self.agent.steps[step].parts;
                self.calls.add(&id, step, parts.len());
                parts.push(Part::Call(Box::new(new_call(&id, &name, input))));
            }
            "function_call_output" | "custom_tool_call_output" | "local_shell_call_output" => {
                let Some(id) = p.get("call_id").and_then(Value::as_str) else {
                    return;
                };
                self.result(id, p.get("output"), ts);
            }
            _ => {}
        }
    }

    fn result(&mut self, id: &str, output: Option<&Value>, ts: Option<i64>) {
        let mut images = Vec::new();
        let mut error = false;
        let text = match output {
            Some(Value::Object(map)) => {
                error = map.get("success").and_then(Value::as_bool) == Some(false);
                map.get("output")
                    .or_else(|| map.get("content"))
                    .map(block_text)
                    .unwrap_or_default()
            }
            Some(Value::Array(parts)) => {
                for part in parts {
                    let url = part.get("image_url").and_then(Value::as_str).unwrap_or("");
                    if let Some((head, data)) = url
                        .strip_prefix("data:")
                        .and_then(|u| u.split_once(";base64,"))
                    {
                        images.extend(self.images.take(head, data));
                    }
                }
                block_text(&Value::Array(parts.clone()))
            }
            Some(Value::String(raw)) => serde_json::from_str::<Value>(raw)
                .ok()
                .and_then(|v| {
                    error |= v
                        .pointer("/metadata/exit_code")
                        .and_then(Value::as_i64)
                        .is_some_and(|c| c != 0);
                    v.get("output").and_then(Value::as_str).map(str::to_string)
                })
                .unwrap_or_else(|| raw.clone()),
            _ => String::new(),
        };
        error |= failed_exit(&text);
        let (text, truncated) = cap_flag(&text);
        let call_ts = self
            .calls
            .places
            .get(id)
            .and_then(|(step, _)| self.agent.steps.get(*step))
            .and_then(|s| s.end_ts.or(s.ts));
        if let Some(call) = self.calls.find(&mut self.agent.steps, id) {
            call.result = Some(ToolResult {
                ts,
                ms: span(call_ts, ts),
                error,
                text,
                truncated,
                images,
                ..Default::default()
            });
        }
    }

    fn usage(&mut self, payload: &Value) {
        let Some(u) = payload.pointer("/info/last_token_usage") else {
            return;
        };
        let n = |key: &str| u.get(key).and_then(Value::as_u64).unwrap_or(0);
        let cached = n("cached_input_tokens");
        let usage = Usage {
            input: n("input_tokens").saturating_sub(cached),
            cache_read: cached,
            cache_write: 0,
            output: n("output_tokens"),
            thinking: n("reasoning_output_tokens"),
        };
        if let Some(step) = self.open.and_then(|i| self.agent.steps.get_mut(i)) {
            step.usage = Some(usage);
        }
        // One response ends here.
        self.open = None;
    }

    fn open_index(&mut self, ts: Option<i64>, line: u32) -> usize {
        if let Some(index) = self.open {
            let step = &mut self.agent.steps[index];
            step.end_ts = ts.or(step.end_ts);
            return index;
        }
        let mut step = Step::new(StepKind::Model, self.turn, ts, line);
        step.model = self.model.clone();
        self.agent.steps.push(step);
        let index = self.agent.steps.len() - 1;
        self.open = Some(index);
        index
    }

    fn model_step(&mut self, ts: Option<i64>, line: u32) -> &mut Step {
        let index = self.open_index(ts, line);
        &mut self.agent.steps[index]
    }
}

/// Text of message parts of any kind.
fn text_of(content: Option<&Value>) -> String {
    content.map(block_text).unwrap_or_default()
}

/// Codex sends context as user messages too.
fn is_injected(text: &str) -> bool {
    let text = text.trim();
    (text.starts_with('<') && text.ends_with('>')) || text.starts_with("# AGENTS.md")
}

/// `Process exited with code 2` and similar.
fn failed_exit(text: &str) -> bool {
    let head: String = text.chars().take(400).collect::<String>().to_lowercase();
    ["exit code: ", "exited with code ", "exit_code: "]
        .iter()
        .any(|marker| {
            head.find(marker).is_some_and(|at| {
                let rest = &head[at + marker.len()..];
                let code: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '-')
                    .collect();
                code.parse::<i64>().is_ok_and(|c| c != 0)
            })
        })
}

/// Name from `session_index.jsonl`.
fn thread_name(log: &Path, id: &str) -> Option<String> {
    let home = log
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "sessions"))?
        .parent()?;
    let text = std::fs::read_to_string(home.join("session_index.jsonl")).ok()?;
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|v| v.get("id").and_then(Value::as_str) == Some(id))
        .filter_map(|v| {
            v.get("thread_name")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .next_back()
}

/// Rollouts whose parent is `id`, from the same day on.
fn child_logs(log: &Path, id: &str) -> Vec<PathBuf> {
    let Some(day) = log.parent() else {
        return Vec::new();
    };
    let mut days = vec![day.to_path_buf()];
    // The next two days catch runs past midnight.
    if let (Some(month), Some(name)) = (day.parent(), day.file_name().and_then(|n| n.to_str())) {
        if let Ok(n) = name.parse::<u32>() {
            days.extend((1..=2).map(|d| month.join(format!("{:02}", n + d))));
        }
    }
    let started = std::fs::metadata(log)
        .and_then(|m| m.created().or_else(|_| m.modified()))
        .ok();
    let mut found = Vec::new();
    for dir in days {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()) {
            if path == log || path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            // Skip files older than the parent.
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if let (Some(started), Some(modified)) = (started, modified) {
                if modified < started {
                    continue;
                }
            }
            if first_meta(&path).and_then(|m| m.parent).as_deref() == Some(id) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn first_meta(path: &Path) -> Option<Meta> {
    let file = std::fs::File::open(path).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(file).read_line(&mut line).ok()?;
    let entry: Value = serde_json::from_str(&line).ok()?;
    (entry.get("type").and_then(Value::as_str) == Some("session_meta"))
        .then(|| read_meta(entry.get("payload").unwrap_or(&Value::Null)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(lines: &[&str]) -> Agent {
        let mut images = ImageBudget::default();
        let mut reader = Reader {
            agent: Agent::default(),
            calls: CallIndex::default(),
            turn: 0,
            open: None,
            model: None,
            images: &mut images,
        };
        for (i, line) in lines.iter().enumerate() {
            reader.entry(&serde_json::from_str(line).unwrap(), i as u32 + 1);
        }
        reader.agent
    }

    #[test]
    fn reads_prompts_from_response_items_and_pairs_calls() {
        let agent = run(&[
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>x</environment_context>"}]}}"#,
            r#"{"type":"response_item","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"fix it"}]}}"#,
            r#"{"type":"turn_context","payload":{"model":"gpt-x"}}"#,
            r#"{"type":"response_item","timestamp":"2026-01-01T00:00:01Z","payload":{"type":"reasoning","summary":[]}}"#,
            r#"{"type":"response_item","timestamp":"2026-01-01T00:00:02Z","payload":{"type":"function_call","name":"exec_command","call_id":"c1","arguments":"{\"cmd\":\"git status\"}"}}"#,
            r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":100,"cached_input_tokens":80,"output_tokens":5}}}}"#,
            r#"{"type":"response_item","timestamp":"2026-01-01T00:00:04Z","payload":{"type":"function_call_output","call_id":"c1","output":"Process exited with code 1\nfatal"}}"#,
            r#"{"type":"event_msg","payload":{"type":"task_complete","duration_ms":9000}}"#,
        ]);
        assert_eq!(agent.steps.len(), 2);
        assert_eq!(agent.steps[0].kind, StepKind::Prompt);
        let step = &agent.steps[1];
        assert_eq!(step.model.as_deref(), Some("gpt-x"));
        assert_eq!(step.usage.unwrap().context(), 100);
        assert!(matches!(step.parts[0], Part::Thinking { hidden: true, .. }));
        let Part::Call(call) = &step.parts[1] else {
            panic!()
        };
        assert_eq!(call.target, "git status");
        let result = call.result.as_ref().unwrap();
        assert!(result.error);
        assert_eq!(result.ms, Some(2000));
        assert_eq!(agent.turns[0].ms, 9000);
    }

    #[test]
    fn exit_code_zero_is_not_an_error() {
        assert!(!failed_exit("Exit code: 0\nok"));
        assert!(failed_exit("Exit code: 2"));
        assert!(!failed_exit("all good"));
    }
}
