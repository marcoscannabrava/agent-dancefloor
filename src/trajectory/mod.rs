//! A full, linked record of one agent run.
//!
//! The explorer page reads only this model. Each client has its own
//! parser; all of them stream the log once, keep timestamps and usage,
//! and pair every tool call with its result.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::model::ClientKind;

mod antigravity;
mod claude;
mod codex;
mod pi;

/// Bump when the page must change.
pub const SCHEMA: u32 = 1;
/// Longest text body kept, in bytes.
pub const TEXT_MAX: usize = 256 * 1024;
/// Largest image kept, in base64 bytes.
const IMAGE_MAX: usize = 768 * 1024;
/// All images together, in base64 bytes.
const IMAGES_TOTAL_MAX: usize = 12 * 1024 * 1024;

#[derive(Debug, Default, Serialize)]
pub struct Trajectory {
    pub schema: u32,
    pub client: String,
    pub session_id: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub git_branch: Option<String>,
    pub log_path: String,
    pub log_bytes: u64,
    pub cost_usd: Option<f64>,
    pub agents: Vec<Agent>,
    /// Agent to show first.
    pub focus_agent: Option<String>,
    pub ai_summary: Option<Value>,
    pub generated_ms: i64,
}

#[derive(Debug, Default, Serialize)]
pub struct Agent {
    pub id: String,
    pub title: String,
    pub agent_type: Option<String>,
    pub model: Option<String>,
    /// Agent that started this one.
    pub parent: Option<String>,
    /// Call that started this one.
    pub spawn_call: Option<String>,
    pub log_path: String,
    pub steps: Vec<Step>,
    /// Wall time of each finished turn.
    pub turns: Vec<TurnTime>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct TurnTime {
    pub turn: u32,
    pub ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Prompt,
    Model,
    System,
}

#[derive(Debug, Serialize)]
pub struct Step {
    pub kind: StepKind,
    pub turn: u32,
    pub ts: Option<i64>,
    /// Time of the last line in the step.
    pub end_ts: Option<i64>,
    pub model: Option<String>,
    pub stop: Option<String>,
    pub usage: Option<Usage>,
    /// System step label, such as `compact`.
    pub label: Option<String>,
    pub parts: Vec<Part>,
    /// First log line, counted from 1.
    pub line: u32,
    /// Message id that groups lines.
    #[serde(skip)]
    pub group: Option<String>,
}

impl Step {
    pub fn new(kind: StepKind, turn: u32, ts: Option<i64>, line: u32) -> Self {
        Self {
            kind,
            turn,
            ts,
            end_ts: ts,
            model: None,
            stop: None,
            usage: None,
            label: None,
            parts: Vec::new(),
            line,
            group: None,
        }
    }

    /// One text part, as prompt or system.
    pub fn text(kind: StepKind, turn: u32, ts: Option<i64>, line: u32, text: &str) -> Self {
        let mut step = Self::new(kind, turn, ts, line);
        step.parts.push(Part::Text { text: cap(text) });
        step
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Part {
    Text {
        text: String,
    },
    Thinking {
        text: String,
        ms: Option<u64>,
        /// The client hid the text.
        hidden: bool,
    },
    Call(Box<ToolCall>),
}

#[derive(Debug, Serialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
    /// Why, as the agent wrote it.
    pub summary: String,
    /// What the call aimed at.
    pub target: String,
    pub result: Option<ToolResult>,
    /// Agent this call started.
    pub child: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct ToolResult {
    pub ts: Option<i64>,
    pub ms: Option<u64>,
    pub error: bool,
    pub text: String,
    pub truncated: bool,
    pub stderr: Option<String>,
    /// Edit hunks, as the client wrote them.
    pub patch: Option<Value>,
    /// Data URIs of returned images.
    pub images: Vec<String>,
    pub interrupted: bool,
}

#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct Usage {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub thinking: u64,
}

impl Usage {
    /// Tokens in the context window.
    pub fn context(&self) -> u64 {
        self.input + self.cache_read + self.cache_write
    }
}

/// Read the full run behind a log.
pub fn load(client: ClientKind, log: &Path) -> std::io::Result<Trajectory> {
    let mut trajectory = match client {
        ClientKind::Claude => claude::load(log)?,
        ClientKind::Codex => codex::load(log)?,
        ClientKind::Pi => pi::load(log)?,
        ClientKind::Antigravity => antigravity::load(log)?,
    };
    trajectory.schema = SCHEMA;
    trajectory.client = client.label().to_string();
    trajectory.log_path = log.display().to_string();
    trajectory.log_bytes = std::fs::metadata(log).map(|m| m.len()).unwrap_or(0);
    trajectory.generated_ms = crate::app::App::now_ms();
    link_children(&mut trajectory);
    Ok(trajectory)
}

/// Guess the client from a log path.
pub fn client_for(log: &Path) -> ClientKind {
    let text = log.to_string_lossy();
    if text.contains("/.codex/") || text.contains("rollout-") {
        ClientKind::Codex
    } else if text.contains("/.pi/") {
        ClientKind::Pi
    } else if text.contains("/antigravity-cli/")
        || text.contains("/.gemini/antigravity")
        || text.contains("/.system_generated/logs/transcript")
    {
        ClientKind::Antigravity
    } else {
        ClientKind::Claude
    }
}

/// Point spawn calls at their agents.
fn link_children(trajectory: &mut Trajectory) {
    let spawns: HashMap<String, String> = trajectory
        .agents
        .iter()
        .filter_map(|a| a.spawn_call.clone().map(|call| (call, a.id.clone())))
        .collect();
    let mut owners: HashMap<String, String> = HashMap::new();
    for agent in &mut trajectory.agents {
        for step in &mut agent.steps {
            for part in &mut step.parts {
                if let Part::Call(call) = part {
                    if call.child.is_none() {
                        call.child = spawns.get(&call.id).cloned();
                    }
                    if let Some(child) = &call.child {
                        owners.insert(child.clone(), agent.id.clone());
                    }
                }
            }
        }
    }
    let main = trajectory.agents.first().map(|a| a.id.clone());
    for agent in trajectory.agents.iter_mut().skip(1) {
        if let Some(owner) = owners.get(&agent.id) {
            agent.parent = Some(owner.clone());
        } else if agent.parent.is_none() {
            agent.parent = main.clone();
        }
    }
}

/// Pairs calls with results inside one agent.
#[derive(Default)]
pub(crate) struct CallIndex {
    places: HashMap<String, (usize, usize)>,
}

impl CallIndex {
    pub fn add(&mut self, call_id: &str, step: usize, part: usize) {
        self.places.insert(call_id.to_string(), (step, part));
    }

    /// The open call with this id.
    pub fn find<'a>(&self, steps: &'a mut [Step], call_id: &str) -> Option<&'a mut ToolCall> {
        let (step, part) = *self.places.get(call_id)?;
        match steps.get_mut(step)?.parts.get_mut(part)? {
            Part::Call(call) => Some(call),
            _ => None,
        }
    }
}

/// Image budget for one run.
#[derive(Default)]
pub(crate) struct ImageBudget {
    used: usize,
}

impl ImageBudget {
    /// A data URI, or None when too big.
    pub fn take(&mut self, media: &str, data: &str) -> Option<String> {
        if data.len() > IMAGE_MAX || self.used + data.len() > IMAGES_TOTAL_MAX {
            return None;
        }
        self.used += data.len();
        Some(format!("data:{media};base64,{data}"))
    }
}

/// Cut text to `TEXT_MAX` bytes.
pub fn cap(text: &str) -> String {
    cap_flag(text).0
}

/// Cut text; say if it was cut.
pub fn cap_flag(text: &str) -> (String, bool) {
    if text.len() <= TEXT_MAX {
        return (text.to_string(), false);
    }
    let mut end = TEXT_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}\n…", &text[..end]), true)
}

/// Cap every string inside a value.
pub fn cap_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(cap(text)),
        Value::Array(items) => Value::Array(items.iter().map(cap_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), cap_value(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Input keys that name a call's target.
const TARGET_KEYS: [&str; 14] = [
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
    "subagent_type",
    "prompt",
    "Prompt",
    "Message",
];

/// Build a call with summary and target.
pub fn new_call(id: &str, name: &str, input: Value) -> ToolCall {
    let summary = input
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        target: call_target(&input),
        input: cap_value(&input),
        summary,
        result: None,
        child: None,
    }
}

/// The one line that names the target.
fn call_target(input: &Value) -> String {
    let line = |text: &str| {
        text.lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(240)
            .collect()
    };
    if let Some(text) = input.as_str() {
        return line(text);
    }
    if let Some(parts) = input.as_array() {
        let words: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
        return line(&words.join(" "));
    }
    for key in TARGET_KEYS {
        match input.get(key) {
            Some(Value::String(text)) => return line(text),
            Some(Value::Array(parts)) => return call_target(&Value::Array(parts.clone())),
            _ => {}
        }
    }
    input
        .as_object()
        .and_then(|map| map.values().find_map(Value::as_str))
        .map(line)
        .unwrap_or_default()
}

/// Parse `2026-11-19T14:47:16.354Z` to ms.
pub fn parse_ts(value: Option<&Value>) -> Option<i64> {
    let text = value?.as_str()?;
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let num = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let mut millis = 0;
    let mut rest = &text[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits: String = frac.chars().take_while(char::is_ascii_digit).collect();
        rest = &frac[digits.len()..];
        let padded = format!("{digits:0<3}");
        millis = padded[..3].parse::<i64>().ok()?;
    }
    let offset_min = match rest.as_bytes().first() {
        Some(b'+') | Some(b'-') if rest.len() >= 6 => {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            let h = rest.get(1..3)?.parse::<i64>().ok()?;
            let m = rest.get(4..6)?.parse::<i64>().ok()?;
            sign * (h * 60 + m)
        }
        _ => 0,
    };
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second - offset_min * 60;
    Some(secs * 1000 + millis)
}

/// Days since 1970-01-01.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Time between two stamps.
pub fn span(from: Option<i64>, to: Option<i64>) -> Option<u64> {
    let (from, to) = (from?, to?);
    (to >= from).then(|| (to - from) as u64)
}

/// Text from a string or text blocks.
pub fn block_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| match part {
                Value::String(text) => Some(text.as_str()),
                _ => part.get("text").and_then(Value::as_str),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Find a log by session id.
pub fn find_log(
    homes: &crate::providers::ProviderHomes,
    id: &str,
) -> Option<(ClientKind, PathBuf)> {
    if let Some(path) = crate::transcript::locate(&homes.claude, id) {
        return Some((ClientKind::Claude, path));
    }
    let codex = homes.codex.join("sessions");
    if let Some(path) = find_file(&codex, 4, &|name| name.ends_with(&format!("{id}.jsonl"))) {
        return Some((ClientKind::Codex, path));
    }
    if let Some(path) = crate::providers::antigravity::session_transcript_path(&homes.antigravity, id)
    {
        return Some((ClientKind::Antigravity, path));
    }
    find_file(&homes.pi_sessions, 2, &|name| {
        name.ends_with(&format!("{id}.jsonl"))
    })
    .map(|path| (ClientKind::Pi, path))
}

/// Depth-limited search for a file name.
pub(crate) fn find_file(dir: &Path, depth: u32, matches: &dyn Fn(&str) -> bool) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                if let Some(found) = find_file(&path, depth - 1, matches) {
                    return Some(found);
                }
            }
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(matches)
        {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timestamps() {
        let ts = |s: &str| parse_ts(Some(&Value::from(s)));
        assert_eq!(ts("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(ts("1970-01-01T00:00:01.5Z"), Some(1500));
        assert_eq!(ts("2026-11-19T14:47:16.354Z"), Some(1_795_099_636_354));
        assert_eq!(ts("2026-11-19T15:47:16.354+01:00"), Some(1_795_099_636_354));
        assert_eq!(ts("nope"), None);
    }

    #[test]
    fn cap_keeps_char_boundaries() {
        let text = "é".repeat(TEXT_MAX);
        let (out, cut) = cap_flag(&text);
        assert!(cut);
        assert!(out.len() <= TEXT_MAX + 4);
    }

    #[test]
    fn call_target_prefers_command() {
        let call = new_call(
            "1",
            "Bash",
            serde_json::json!({"command": "ls\n-la", "description": "List"}),
        );
        assert_eq!(call.target, "ls");
        assert_eq!(call.summary, "List");
    }

    #[test]
    fn guesses_client_from_path() {
        assert_eq!(
            client_for(Path::new("/h/.codex/sessions/rollout-x.jsonl")),
            ClientKind::Codex
        );
        assert_eq!(
            client_for(Path::new("/h/.pi/agent/sessions/a/x.jsonl")),
            ClientKind::Pi
        );
        assert_eq!(
            client_for(Path::new("/h/.claude/projects/p/x.jsonl")),
            ClientKind::Claude
        );
        assert_eq!(
            client_for(Path::new(
                "/h/.gemini/antigravity-cli/brain/id/.system_generated/logs/transcript.jsonl"
            )),
            ClientKind::Antigravity
        );
    }
}
