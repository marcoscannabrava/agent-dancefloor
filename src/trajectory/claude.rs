//! Claude Code logs, with subagent files.

use std::io::BufRead;
use std::path::Path;

use serde_json::Value;

use super::*;

pub fn load(log: &Path) -> std::io::Result<Trajectory> {
    let mut trajectory = Trajectory::default();
    let mut images = ImageBudget::default();
    let mut main = read_agent(log, &mut trajectory, &mut images)?;
    main.id = "main".to_string();
    main.title = "Main agent".to_string();
    trajectory.agents.push(main);
    trajectory.agents.extend(subagents(log, &mut images));
    Ok(trajectory)
}

/// Agents in `<stem>/subagents/`, oldest first.
fn subagents(log: &Path, images: &mut ImageBudget) -> Vec<Agent> {
    let (Some(parent), Some(stem)) = (log.parent(), log.file_stem()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(parent.join(stem).join("subagents")) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let mut scratch = Trajectory::default();
        let Ok(mut agent) = read_agent(&path, &mut scratch, images) else {
            continue;
        };
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("agent");
        agent.id = stem.trim_start_matches("agent-").to_string();
        let meta = std::fs::read_to_string(path.with_extension("meta.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or(Value::Null);
        let field = |key: &str| meta.get(key).and_then(Value::as_str).map(str::to_string);
        agent.agent_type = field("agentType");
        agent.spawn_call = field("toolUseId");
        agent.title = field("description")
            .or_else(|| field("name"))
            .unwrap_or_else(|| agent.id.clone());
        if agent.model.is_none() {
            agent.model = field("pickedEffortModel");
        }
        let start = agent.steps.first().and_then(|s| s.ts).unwrap_or(i64::MAX);
        found.push((start, agent));
    }
    found.sort_by_key(|(start, _)| *start);
    found.into_iter().map(|(_, agent)| agent).collect()
}

/// Running state while reading one log.
struct Reader<'a> {
    agent: Agent,
    calls: CallIndex,
    turn: u32,
    /// A person named the session.
    named: bool,
    images: &'a mut ImageBudget,
}

fn read_agent(
    log: &Path,
    trajectory: &mut Trajectory,
    images: &mut ImageBudget,
) -> std::io::Result<Agent> {
    let file = std::fs::File::open(log)?;
    let mut reader = Reader {
        agent: Agent {
            log_path: log.display().to_string(),
            ..Default::default()
        },
        calls: CallIndex::default(),
        turn: 0,
        named: false,
        images,
    };
    for (index, line) in std::io::BufReader::new(file).lines().enumerate() {
        let Ok(entry) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        reader.entry(&entry, index as u32 + 1, trajectory);
    }
    Ok(reader.agent)
}

/// Prompt prefixes that are not typed text.
const NOT_PROMPT: [&str; 4] = [
    "<system-reminder>",
    "<local-command",
    "Caveat:",
    "<task-notification>",
];

impl Reader<'_> {
    fn entry(&mut self, entry: &Value, line: u32, trajectory: &mut Trajectory) {
        // Old logs inline subagents; skip them.
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true)
            && entry.get("agentId").is_none()
        {
            return;
        }
        let ts = parse_ts(entry.get("timestamp"));
        let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
        if trajectory.cwd.is_none() {
            trajectory.cwd = text("cwd");
        }
        if let Some(branch) = text("gitBranch").filter(|b| !b.is_empty()) {
            trajectory.git_branch = Some(branch);
        }
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "user" => self.user(entry, ts, line),
            "assistant" => self.assistant(entry, ts, line),
            "system" => self.system(entry, ts, line),
            "custom-title" | "agent-name" => {
                self.named = true;
                trajectory.title = text("customTitle").or(text("agentName"));
            }
            "ai-title" if !self.named => trajectory.title = text("aiTitle"),
            "cost-state" => trajectory.cost_usd = entry.get("totalCostUSD").and_then(Value::as_f64),
            _ => {}
        }
    }

    fn user(&mut self, entry: &Value, ts: Option<i64>, line: u32) {
        let Some(content) = entry.pointer("/message/content") else {
            return;
        };
        let blocks = content.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let results: Vec<&Value> = blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
            .collect();
        if !results.is_empty() {
            let extra = entry.get("toolUseResult");
            for block in results {
                self.result(block, extra, ts);
            }
            return;
        }
        if entry.get("isMeta").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let text = block_text(content);
        let text = text.trim();
        if text.is_empty() || NOT_PROMPT.iter().any(|p| text.starts_with(p)) {
            return;
        }
        if let Some(command) = slash_command(text) {
            let mut step = Step::text(StepKind::System, self.turn, ts, line, &command);
            step.label = Some("command".to_string());
            self.agent.steps.push(step);
            return;
        }
        self.turn += 1;
        self.agent
            .steps
            .push(Step::text(StepKind::Prompt, self.turn, ts, line, text));
    }

    fn result(&mut self, block: &Value, extra: Option<&Value>, ts: Option<i64>) {
        let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
            return;
        };
        let content = block.get("content").unwrap_or(&Value::Null);
        let mut images = Vec::new();
        for part in content.as_array().into_iter().flatten() {
            if part.get("type").and_then(Value::as_str) != Some("image") {
                continue;
            }
            let media = part
                .pointer("/source/media_type")
                .and_then(Value::as_str)
                .unwrap_or("image/png");
            if let Some(data) = part.pointer("/source/data").and_then(Value::as_str) {
                images.extend(self.images.take(media, data));
            }
        }
        let extra = extra.filter(|v| v.is_object());
        let field = |key: &str| extra.and_then(|v| v.get(key));
        let (text, truncated) = match field("stdout").and_then(Value::as_str) {
            Some(stdout) if !stdout.is_empty() => cap_flag(stdout),
            _ => cap_flag(&block_text(content)),
        };
        let stderr = field("stderr")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(cap);
        let patch =
            field("structuredPatch").filter(|p| p.as_array().is_some_and(|a| !a.is_empty()));
        let child = field("agentId").and_then(Value::as_str).map(str::to_string);
        let call_ts = call_time(&self.agent.steps, &self.calls, id);
        let Some(call) = self.calls.find(&mut self.agent.steps, id) else {
            return;
        };
        call.result = Some(ToolResult {
            ts,
            ms: span(call_ts, ts),
            error: block.get("is_error").and_then(Value::as_bool) == Some(true),
            text,
            truncated,
            stderr,
            patch: patch.map(cap_value),
            images,
            interrupted: field("interrupted").and_then(Value::as_bool) == Some(true),
        });
        if call.child.is_none() {
            call.child = child;
        }
    }

    fn assistant(&mut self, entry: &Value, ts: Option<i64>, line: u32) {
        let Some(message) = entry.get("message") else {
            return;
        };
        let group = message
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string);
        let same = group.is_some()
            && self
                .agent
                .steps
                .last()
                .is_some_and(|s| s.kind == StepKind::Model && s.group == group);
        if !same {
            let mut step = Step::new(StepKind::Model, self.turn, ts, line);
            step.group = group;
            self.agent.steps.push(step);
        }
        let index = self.agent.steps.len() - 1;
        let model = message
            .get("model")
            .and_then(Value::as_str)
            .filter(|m| !m.starts_with('<'));
        let step = &mut self.agent.steps[index];
        step.end_ts = ts.or(step.end_ts);
        if let Some(model) = model {
            step.model = Some(model.to_string());
            self.agent.model.get_or_insert_with(|| model.to_string());
        }
        if let Some(stop) = message.get("stop_reason").and_then(Value::as_str) {
            step.stop = Some(stop.to_string());
        }
        if let Some(usage) = message.get("usage") {
            step.usage = Some(read_usage(usage));
        }
        let thinking_ms = entry.get("thinkingDurationMs").and_then(Value::as_u64);
        for block in message
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = |key: &str| block.get(key).and_then(Value::as_str).unwrap_or("");
            let part = match block.get("type").and_then(Value::as_str) {
                Some("text") if !text("text").trim().is_empty() => Part::Text {
                    text: cap(text("text")),
                },
                Some("thinking") => Part::Thinking {
                    text: cap(text("thinking")),
                    ms: thinking_ms,
                    hidden: text("thinking").trim().is_empty(),
                },
                Some("redacted_thinking") => Part::Thinking {
                    text: String::new(),
                    ms: None,
                    hidden: true,
                },
                Some("tool_use") => {
                    let id = text("id");
                    let input = block.get("input").cloned().unwrap_or(Value::Null);
                    self.calls.add(id, index, step.parts.len());
                    Part::Call(Box::new(new_call(id, text("name"), input)))
                }
                _ => continue,
            };
            step.parts.push(part);
        }
    }

    fn system(&mut self, entry: &Value, ts: Option<i64>, line: u32) {
        let subtype = entry.get("subtype").and_then(Value::as_str).unwrap_or("");
        let content = entry.get("content").and_then(Value::as_str).unwrap_or("");
        let text = match subtype {
            "turn_duration" => {
                if let Some(ms) = entry.get("durationMs").and_then(Value::as_u64) {
                    self.agent.turns.push(TurnTime {
                        turn: self.turn,
                        ms,
                    });
                }
                return;
            }
            "compact_boundary" => {
                let meta = entry.get("compactMetadata");
                let trigger = meta
                    .and_then(|m| m.get("trigger"))
                    .and_then(Value::as_str)
                    .unwrap_or("manual");
                let tokens = meta
                    .and_then(|m| m.get("preTokens"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                format!(
                    "Context compacted ({trigger}, {} tokens before)",
                    crate::model::tokens_short(tokens)
                )
            }
            "away_summary" => content.to_string(),
            "stop_hook_summary" => return,
            _ => {
                let text = strip_tags(content);
                if text.is_empty() {
                    return;
                }
                text
            }
        };
        let mut step = Step::text(StepKind::System, self.turn, ts, line, &text);
        step.label = Some(match subtype {
            "compact_boundary" => "compact".to_string(),
            "away_summary" => "recap".to_string(),
            other => other.replace('_', " "),
        });
        self.agent.steps.push(step);
    }
}

/// Start time of the step holding a call.
fn call_time(steps: &[Step], calls: &CallIndex, id: &str) -> Option<i64> {
    let (step, _) = *calls.places.get(id)?;
    steps.get(step).and_then(|s| s.end_ts.or(s.ts))
}

/// Text without `<tag>` wrappers.
fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let close = tail.find('>').filter(|end| {
            let name = tail[1..*end].trim_start_matches('/');
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
        match close {
            Some(end) => rest = &tail[end + 1..],
            None => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// `/model opus` from command tags.
fn slash_command(text: &str) -> Option<String> {
    let tag = |name: &str| {
        let open = format!("<{name}>");
        let close = format!("</{name}>");
        let start = text.find(&open)? + open.len();
        let end = text[start..].find(&close)? + start;
        Some(text[start..end].trim().to_string())
    };
    let name = tag("command-name")?;
    let args = tag("command-args").unwrap_or_default();
    Some(format!("{name} {args}").trim().to_string())
}

pub(super) fn read_usage(usage: &Value) -> Usage {
    let n = |path: &str| usage.pointer(path).and_then(Value::as_u64).unwrap_or(0);
    Usage {
        input: n("/input_tokens"),
        cache_read: n("/cache_read_input_tokens"),
        cache_write: n("/cache_creation_input_tokens"),
        output: n("/output_tokens"),
        thinking: n("/output_tokens_details/thinking_tokens"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(lines: &[&str]) -> Agent {
        let mut trajectory = Trajectory::default();
        let mut images = ImageBudget::default();
        let mut reader = Reader {
            agent: Agent::default(),
            calls: CallIndex::default(),
            turn: 0,
            named: false,
            images: &mut images,
        };
        for (i, line) in lines.iter().enumerate() {
            reader.entry(
                &serde_json::from_str(line).unwrap(),
                i as u32 + 1,
                &mut trajectory,
            );
        }
        reader.agent
    }

    const CALL: &str = r#"{"type":"assistant","timestamp":"2026-01-01T00:00:01Z","message":{"id":"m1","model":"claude-x","content":[{"type":"thinking","thinking":"look first"}],"usage":{"input_tokens":5,"cache_read_input_tokens":100,"output_tokens":7}},"thinkingDurationMs":300}"#;
    const CALL2: &str = r#"{"type":"assistant","timestamp":"2026-01-01T00:00:02Z","message":{"id":"m1","stop_reason":"tool_use","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls","description":"List"}}]}}"#;
    const RESULT: &str = r#"{"type":"user","timestamp":"2026-01-01T00:00:05Z","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":"boom"}]},"toolUseResult":{"stdout":"","stderr":"boom","interrupted":false}}"#;

    #[test]
    fn groups_lines_by_message_and_pairs_results() {
        let agent = run(&[
            r#"{"type":"user","timestamp":"2026-01-01T00:00:00Z","message":{"content":"fix it"}}"#,
            CALL,
            CALL2,
            RESULT,
        ]);
        assert_eq!(agent.steps.len(), 2);
        assert_eq!(agent.steps[0].kind, StepKind::Prompt);
        let step = &agent.steps[1];
        assert_eq!(step.turn, 1);
        assert_eq!(step.parts.len(), 2);
        assert_eq!(step.stop.as_deref(), Some("tool_use"));
        assert_eq!(step.usage.unwrap().context(), 105);
        let Part::Call(call) = &step.parts[1] else {
            panic!("no call")
        };
        let result = call.result.as_ref().unwrap();
        assert!(result.error);
        assert_eq!(result.ms, Some(3000));
        assert_eq!(result.stderr.as_deref(), Some("boom"));
        assert_eq!(call.summary, "List");
    }

    #[test]
    fn commands_and_reminders_are_not_prompts() {
        let agent = run(&[
            r#"{"type":"user","message":{"content":"<command-name>/model</command-name><command-args>opus</command-args>"}}"#,
            r#"{"type":"user","message":{"content":"<system-reminder>x</system-reminder>"}}"#,
            r#"{"type":"user","isMeta":true,"message":{"content":"meta"}}"#,
        ]);
        assert_eq!(agent.steps.len(), 1);
        assert_eq!(agent.steps[0].kind, StepKind::System);
        assert!(matches!(&agent.steps[0].parts[0], Part::Text { text } if text == "/model opus"));
    }

    #[test]
    fn records_compaction_and_turn_time() {
        let agent = run(&[
            r#"{"type":"user","message":{"content":"go"}}"#,
            r#"{"type":"system","subtype":"turn_duration","durationMs":4000}"#,
            r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"auto","preTokens":300000}}"#,
        ]);
        assert_eq!(agent.turns[0].ms, 4000);
        assert_eq!(
            strip_tags("<local-command-stdout></local-command-stdout>"),
            ""
        );
        assert_eq!(strip_tags("<b>a < b</b>"), "a < b");
        assert_eq!(agent.steps[1].label.as_deref(), Some("compact"));
    }

    #[test]
    fn attaches_subagents_by_tool_use_id() {
        let dir = std::env::temp_dir().join(format!("df-traj-{}", std::process::id()));
        let sub = dir.join("s1").join("subagents");
        std::fs::create_dir_all(&sub).unwrap();
        let log = dir.join("s1.jsonl");
        std::fs::write(
            &log,
            r#"{"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"t9","name":"Agent","input":{"description":"Look","prompt":"go"}}]}}"#,
        )
        .unwrap();
        std::fs::write(
            sub.join("agent-abc.jsonl"),
            r#"{"type":"user","agentId":"abc","isSidechain":true,"message":{"content":"go"}}"#,
        )
        .unwrap();
        std::fs::write(
            sub.join("agent-abc.meta.json"),
            r#"{"agentType":"Explore","description":"Look","toolUseId":"t9"}"#,
        )
        .unwrap();
        let trajectory = super::super::load(crate::model::ClientKind::Claude, &log).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(trajectory.agents.len(), 2);
        assert_eq!(trajectory.agents[1].parent.as_deref(), Some("main"));
        assert_eq!(trajectory.agents[1].agent_type.as_deref(), Some("Explore"));
        let Part::Call(call) = &trajectory.agents[0].steps[0].parts[0] else {
            panic!()
        };
        assert_eq!(call.child.as_deref(), Some("abc"));
    }
}
