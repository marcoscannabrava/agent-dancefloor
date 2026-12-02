//! Antigravity CLI (`agy`) provider.
//!
//! Reads live processes, `~/.gemini/antigravity-cli/history.jsonl`,
//! `annotations/<id>.pbtxt`, and `brain/<id>/.system_generated/logs/transcript.jsonl`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Result;
use serde_json::Value;

use crate::model::{
    ClientKind, ContextUsage, Detail, ProcessSnapshot, Session, Status, Subagent, Trace,
    TraceKind, PROMPT_CHARS_MAX, SESSIONS_MAX, SUBAGENTS_MAX, TRANSCRIPT_TAIL_BYTES_MAX,
};

const PROMPT_TITLE_CHARS: usize = 60;

fn is_antigravity(command: &str) -> bool {
    matches!(
        command.to_ascii_lowercase().as_str(),
        "agy" | "agy.exe" | "antigravity" | "antigravity.exe"
    )
}

pub fn discover(home: &Path, processes: &ProcessSnapshot) -> Result<Vec<Session>> {
    let mut out = Vec::new();
    let workspaces = history_workspaces(home);
    let brain_sessions = recent_brain_sessions(home);
    let mut used_ids = HashSet::new();

    let mut candidates = processes
        .processes
        .iter()
        .filter(|p| is_antigravity(&p.command))
        .take(SESSIONS_MAX)
        .collect::<Vec<_>>();
    candidates.sort_by_key(|p| std::cmp::Reverse((p.started_at_ms, p.pid)));

    for process in candidates {
        let session_id = session_id_from_proc_fds(home, process.pid)
            .or_else(|| explicit_session_id(&process.args))
            .or_else(|| {
                match_session_by_cwd(
                    home,
                    process.cwd.as_deref(),
                    &brain_sessions,
                    &workspaces,
                    &used_ids,
                )
            });

        let (id, mut detail, cwd, status) = if let Some(id) = session_id {
            if !used_ids.insert(id.clone()) {
                continue;
            }
            let transcript = session_transcript_path(home, &id);
            let (detail, status) = transcript
                .as_deref()
                .and_then(|p| parse_transcript_record(home, p).ok())
                .map(|parsed| (parsed.detail, parsed.status))
                .unwrap_or_else(|| (Detail::default(), Status::Other));
            let cwd = process
                .cwd
                .clone()
                .or_else(|| workspaces.get(&id).cloned())
                .unwrap_or_default();
            (id, detail, cwd, status)
        } else {
            (
                format!("pid-{}", process.pid),
                Detail::default(),
                process.cwd.clone().unwrap_or_default(),
                Status::Other,
            )
        };

        if detail.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
            detail.title = annotation_title(home, &id)
                .or_else(|| detail.last_prompt.as_deref().map(prompt_title));
        }

        out.push(Session {
            client: ClientKind::Antigravity,
            pid: process.pid,
            session_id: id,
            cwd,
            name: String::new(),
            status,
            version: String::new(),
            kind: String::new(),
            entrypoint: String::new(),
            started_at_ms: process.started_at_ms.unwrap_or(0),
            status_updated_at_ms: 0,
            proc: Some(process.proc_stat()),
            configured_model: None,
            detail,
        });
    }

    Ok(out)
}

/// On Linux, `agy` holds open file descriptors to `presence/<id>.lock` and
/// `conversations/<id>.db`, which gives an exact PID -> conversation mapping
/// even when multiple sessions share the same working directory.
fn session_id_from_proc_fds(home: &Path, pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let fd_dir = format!("/proc/{pid}/fd");
        let entries = std::fs::read_dir(fd_dir).ok()?;
        let presence_dir = home.join("presence");
        let conversations_dir = home.join("conversations");
        let mut fallback_db: Option<String> = None;

        for entry in entries.flatten() {
            let Ok(target) = std::fs::read_link(entry.path()) else {
                continue;
            };
            if target.parent() == Some(presence_dir.as_path())
                && target.extension().and_then(|e| e.to_str()) == Some("lock")
            {
                if let Some(stem) = target.file_stem().and_then(|s| s.to_str()) {
                    if !stem.is_empty() {
                        return Some(stem.to_string());
                    }
                }
            }
            if fallback_db.is_none()
                && target.parent() == Some(conversations_dir.as_path())
                && target.extension().and_then(|e| e.to_str()) == Some("db")
            {
                if let Some(stem) = target.file_stem().and_then(|s| s.to_str()) {
                    if !stem.is_empty() {
                        fallback_db = Some(stem.to_string());
                    }
                }
            }
        }
        fallback_db
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (home, pid);
        None
    }
}

fn explicit_session_id(args: &[String]) -> Option<String> {
    args.windows(2)
        .find_map(|pair| {
            matches!(
                pair[0].as_str(),
                "--resume" | "-r" | "--conversation" | "--session"
            )
            .then(|| pair[1].clone())
        })
        .or_else(|| {
            args.iter().find_map(|arg| {
                arg.strip_prefix("--resume=")
                    .or_else(|| arg.strip_prefix("--conversation="))
                    .or_else(|| arg.strip_prefix("--session="))
                    .map(str::to_owned)
            })
        })
        .filter(|id| !id.is_empty() && !id.starts_with('-'))
}

fn match_session_by_cwd(
    home: &Path,
    cwd: Option<&Path>,
    brain_sessions: &[(String, PathBuf, Option<SystemTime>)],
    workspaces: &HashMap<String, PathBuf>,
    used_ids: &HashSet<String>,
) -> Option<String> {
    let cwd = cwd?;
    brain_sessions.iter().find_map(|(id, transcript, _)| {
        if used_ids.contains(id) {
            return None;
        }
        let ws = workspaces.get(id)?;
        if ws != cwd {
            return None;
        }
        if !is_primary_transcript(transcript) {
            return None;
        }
        let _ = home;
        Some(id.clone())
    })
}

/// Primary (user-interactive) Antigravity transcripts start with `USER_INPUT`,
/// while subagent transcripts start with `SYSTEM_MESSAGE`.
pub(crate) fn is_primary_transcript(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 4096];
    let Ok(n) = (&file).take(buf.len() as u64).read(&mut buf) else {
        return false;
    };
    let head = String::from_utf8_lossy(&buf[..n]);
    let Some(first_line) = head.lines().find(|l| !l.trim().is_empty()) else {
        return false;
    };
    if let Ok(v) = serde_json::from_str::<Value>(first_line) {
        return v.get("type").and_then(Value::as_str) == Some("USER_INPUT");
    }
    first_line.contains("\"type\":\"USER_INPUT\"") || first_line.contains("\"type\": \"USER_INPUT\"")
}

/// Locate the transcript for an Antigravity conversation id.
pub(crate) fn session_transcript_path(home: &Path, session_id: &str) -> Option<PathBuf> {
    let logs = home
        .join("brain")
        .join(session_id)
        .join(".system_generated")
        .join("logs");
    let compact = logs.join("transcript.jsonl");
    if compact.is_file() {
        return Some(compact);
    }
    let full = logs.join("transcript_full.jsonl");
    if full.is_file() {
        return Some(full);
    }
    None
}

/// All `(session_id, transcript_path, modified_at)` under `<home>/brain/`, newest first.
pub(crate) fn recent_brain_sessions(home: &Path) -> Vec<(String, PathBuf, Option<SystemTime>)> {
    let brain = home.join("brain");
    let Ok(entries) = std::fs::read_dir(&brain) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(id) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        let Some(transcript) = session_transcript_path(home, &id) else {
            continue;
        };
        let modified = std::fs::metadata(&transcript)
            .and_then(|m| m.modified())
            .ok();
        out.push((id, transcript, modified));
    }
    out.sort_by_key(|(_, _, modified)| std::cmp::Reverse(*modified));
    out
}

/// Map `conversationId` -> `workspace` from `<home>/history.jsonl`.
pub(crate) fn history_workspaces(home: &Path) -> HashMap<String, PathBuf> {
    let Ok(text) = std::fs::read_to_string(home.join("history.jsonl")) else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let (Some(id), Some(ws)) = (
            v.get("conversationId").and_then(Value::as_str),
            v.get("workspace").and_then(Value::as_str),
        ) else {
            continue;
        };
        if !id.is_empty() && !ws.is_empty() {
            out.insert(id.to_owned(), PathBuf::from(ws));
        }
    }
    out
}

/// Read `title:"..."` from `<home>/annotations/<id>.pbtxt`.
pub(crate) fn annotation_title(home: &Path, session_id: &str) -> Option<String> {
    let text = std::fs::read_to_string(
        home.join("annotations")
            .join(format!("{session_id}.pbtxt")),
    )
    .ok()?;
    parse_pbtxt_title(&text)
}

fn parse_pbtxt_title(text: &str) -> Option<String> {
    let idx = text.find("title:")?;
    let rest = text[idx + "title:".len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Extract the user's actual request from `<USER_REQUEST>...</USER_REQUEST>`,
/// stripping `<ADDITIONAL_METADATA>` and `<USER_SETTINGS_CHANGE>` wrappers.
pub(crate) fn extract_user_request(content: &str) -> String {
    if let Some(start) = content.find("<USER_REQUEST>") {
        let after = &content[start + "<USER_REQUEST>".len()..];
        let body = match after.find("</USER_REQUEST>") {
            Some(end) => &after[..end],
            None => after,
        };
        return body.trim().to_string();
    }
    content.trim().to_string()
}

/// Antigravity logs tool call `args` values as JSON-encoded strings (e.g.
/// `"CommandLine": "\"ls -la\""`). Decode each string value when it is valid
/// JSON so tool inputs display cleanly.
pub(crate) fn decode_tool_args(args: &Value) -> Value {
    let Some(map) = args.as_object() else {
        return args.clone();
    };
    let decoded = map
        .iter()
        .map(|(k, v)| {
            let next = match v {
                Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| v.clone()),
                other => other.clone(),
            };
            (k.clone(), next)
        })
        .collect();
    Value::Object(decoded)
}

/// Strip leading `Created At:` / `Completed At:` lines from a `GENERIC` tool
/// result and return `(duration_ms, cleaned_body)`.
pub(crate) fn strip_step_timestamps(content: &str) -> (Option<u64>, String) {
    let mut created_ms: Option<i64> = None;
    let mut completed_ms: Option<i64> = None;
    let mut body_start = 0usize;

    for line in content.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(ts) = trimmed.strip_prefix("Created At:") {
            if created_ms.is_none() {
                created_ms = crate::trajectory::parse_ts(Some(&Value::from(ts.trim())));
            }
            body_start += line.len();
        } else if let Some(ts) = trimmed.strip_prefix("Completed At:") {
            completed_ms = crate::trajectory::parse_ts(Some(&Value::from(ts.trim())));
            body_start += line.len();
        } else {
            break;
        }
    }

    let duration_ms = crate::trajectory::span(created_ms, completed_ms);
    let body = content[body_start..].trim().to_string();
    (duration_ms, body)
}

/// Extract `(conversationId, optional transcript path)` from an `invoke_subagent`
/// tool result body.
pub(crate) fn parse_subagent_result(content: &str) -> Option<(String, Option<PathBuf>)> {
    let start = content.find('{')?;
    let end = content.rfind('}')?;
    if end <= start {
        return None;
    }
    let obj: Value = serde_json::from_str(&content[start..=end]).ok()?;
    let id = obj.get("conversationId")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let path = obj
        .get("logAbsoluteUri")
        .and_then(Value::as_str)
        .and_then(|uri| uri.strip_prefix("file://"))
        .map(PathBuf::from);
    Some((id.to_owned(), path))
}

fn prompt_title(prompt: &str) -> String {
    let line = prompt
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() <= PROMPT_TITLE_CHARS {
        return line.to_owned();
    }
    line.chars()
        .take(PROMPT_TITLE_CHARS - 1)
        .collect::<String>()
        + "…"
}

fn tool_summary_and_text(name: &str, args: &Value) -> (String, String) {
    let get_str = |key: &str| args.get(key).and_then(Value::as_str).map(str::to_owned);
    let summary = get_str("toolSummary")
        .or_else(|| get_str("description"))
        .or_else(|| (name == "invoke_subagent").then(|| get_str("Role")).flatten())
        .unwrap_or_default();

    let text = get_str("CommandLine")
        .or_else(|| get_str("command"))
        .or_else(|| get_str("Path"))
        .or_else(|| get_str("path"))
        .or_else(|| get_str("query"))
        .or_else(|| get_str("Prompt"))
        .or_else(|| get_str("Message"))
        .unwrap_or_else(|| {
            if args.is_null() {
                String::new()
            } else {
                args.to_string()
            }
        });
    (summary, text)
}

fn record_edited_file(detail: &mut Detail, name: &str, args: &Value) {
    if matches!(name, "edit_file" | "write_file") {
        if let Some(path) = args
            .get("Path")
            .or_else(|| args.get("path"))
            .and_then(Value::as_str)
        {
            if !path.is_empty() {
                detail.activity.record_file(PathBuf::from(path));
            }
        }
    }
}

struct PendingCall {
    call_id: String,
    name: String,
    role: String,
    agent_type: String,
    prompt_preview: String,
}

struct ParsedTranscript {
    detail: Detail,
    status: Status,
}

fn read_tail_lines(path: &Path) -> Result<Vec<String>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let sought = if len > TRANSCRIPT_TAIL_BYTES_MAX {
        file.seek(SeekFrom::End(-(TRANSCRIPT_TAIL_BYTES_MAX as i64)))?;
        true
    } else {
        false
    };
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.lines();
    if sought {
        lines.next();
    }
    Ok(lines.map(str::to_owned).collect())
}

fn parse_transcript_record(home: &Path, path: &Path) -> Result<ParsedTranscript> {
    let lines = read_tail_lines(path)?;
    let mut detail = Detail {
        transcript: Some(path.to_path_buf()),
        transcript_age_secs: std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .map(|d| d.as_secs()),
        ..Default::default()
    };

    let mut pending_calls: VecDeque<PendingCall> = VecDeque::new();
    let mut seen_subagents: HashSet<String> = HashSet::new();
    let mut last_type = String::new();
    let mut last_status = String::new();
    let mut last_planner_had_tools = false;
    let mut last_planner_had_ask = false;

    for line in &lines {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let step_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        let step_status = v.get("status").and_then(Value::as_str).unwrap_or("");
        let step_index = v.get("step_index").and_then(Value::as_u64).unwrap_or(0);
        let ts_ms = crate::trajectory::parse_ts(v.get("created_at"));

        last_type = step_type.to_owned();
        last_status = step_status.to_owned();

        match step_type {
            "USER_INPUT" => {
                if let Some(raw) = v.get("content").and_then(Value::as_str) {
                    let prompt = extract_user_request(raw);
                    if !prompt.is_empty() {
                        let capped: String = prompt.chars().take(PROMPT_CHARS_MAX).collect();
                        detail.last_prompt = Some(capped.clone());
                        detail.totals.user_messages += 1;
                        detail
                            .activity
                            .record_trace(Trace::text(TraceKind::Prompt, &capped).with_ts(ts_ms));
                    }
                }
            }
            "PLANNER_RESPONSE" => {
                pending_calls.clear();
                detail.totals.assistant_messages += 1;
                if let Some(model) = v.get("model").and_then(Value::as_str) {
                    if !model.is_empty() {
                        if model.to_ascii_lowercase().starts_with("gemini")
                            && !detail.long_context_models.iter().any(|m| m == model)
                        {
                            detail.long_context_models.push(model.to_owned());
                        }
                        detail.model = Some(model.to_owned());
                    }
                }
                let input = v.get("input_tokens").and_then(Value::as_u64);
                let cache_read = v.get("cache_read_tokens").and_then(Value::as_u64);
                let output = v.get("output_tokens").and_then(Value::as_u64);
                if input.is_some() || cache_read.is_some() || output.is_some() {
                    let usage = ContextUsage {
                        input: input.unwrap_or(0),
                        cache_read: cache_read.unwrap_or(0),
                        cache_creation: 0,
                        output: output.unwrap_or(0),
                    };
                    detail.totals.output_tokens += usage.output;
                    detail.usage_peak = detail.usage_peak.max(usage.total());
                    detail.usage = Some(usage);
                }
                if let Some(thinking) = v.get("thinking").and_then(Value::as_str) {
                    if !thinking.trim().is_empty() {
                        detail.activity.record_trace(
                            Trace::text(TraceKind::Thinking, thinking).with_ts(ts_ms),
                        );
                    }
                }
                if let Some(content) = v.get("content").and_then(Value::as_str) {
                    if !content.trim().is_empty() {
                        detail
                            .activity
                            .record_trace(Trace::text(TraceKind::Reply, content).with_ts(ts_ms));
                    }
                }
                let calls = v
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                last_planner_had_tools = !calls.is_empty();
                last_planner_had_ask = false;

                for (idx, call) in calls.iter().enumerate() {
                    let name = call.get("name").and_then(Value::as_str).unwrap_or("");
                    if name == "ask_question" {
                        last_planner_had_ask = true;
                    }
                    let raw_args = call.get("args").unwrap_or(&Value::Null);
                    let args = decode_tool_args(raw_args);
                    let (summary, text) = tool_summary_and_text(name, &args);
                    record_edited_file(&mut detail, name, &args);
                    let call_id = format!("s{step_index}-c{idx}");
                    detail.activity.record_trace(
                        Trace::tool(name, summary, text)
                            .with_ts(ts_ms)
                            .with_call_id(Some(call_id.clone())),
                    );
                    let role = args
                        .get("Role")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let agent_type = args
                        .get("TypeName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let prompt_preview = args
                        .get("Prompt")
                        .and_then(Value::as_str)
                        .map(prompt_title)
                        .unwrap_or_default();
                    pending_calls.push_back(PendingCall {
                        call_id,
                        name: name.to_owned(),
                        role,
                        agent_type,
                        prompt_preview,
                    });
                }
            }
            "GENERIC" => {
                let raw_content = v.get("content").and_then(Value::as_str).unwrap_or("");
                let (step_dur_ms, mut body) = strip_step_timestamps(raw_content);
                let err_msg = v.get("error").and_then(Value::as_str).unwrap_or("");
                let is_error = step_status == "ERROR" || !err_msg.is_empty();
                if body.is_empty() && !err_msg.is_empty() {
                    body = err_msg.to_owned();
                }

                if let Some(pending) = pending_calls.pop_front() {
                    detail.activity.record_tool_result(
                        Some(&pending.call_id),
                        &body,
                        is_error,
                        ts_ms,
                    );
                    if let Some(dur) = step_dur_ms {
                        if let Some(tool) = detail.activity.trace.iter_mut().rev().find(|t| {
                            t.kind == TraceKind::Tool
                                && t.call_id.as_deref() == Some(pending.call_id.as_str())
                        }) {
                            tool.duration_ms = Some(dur);
                        }
                    }
                    if pending.name == "invoke_subagent" && detail.subagents.len() < SUBAGENTS_MAX {
                        if let Some((child_id, uri_path)) = parse_subagent_result(&body) {
                            if seen_subagents.insert(child_id.clone()) {
                                let child_transcript = uri_path
                                    .filter(|p| p.is_file())
                                    .or_else(|| session_transcript_path(home, &child_id));
                                let (bytes, age_secs) = child_transcript
                                    .as_deref()
                                    .and_then(|p| std::fs::metadata(p).ok())
                                    .map(|m| {
                                        let age = m
                                            .modified()
                                            .ok()
                                            .and_then(|t| SystemTime::now().duration_since(t).ok())
                                            .map(|d| d.as_secs());
                                        (m.len(), age)
                                    })
                                    .unwrap_or((0, None));
                                let name = if pending.role.is_empty() {
                                    child_id.chars().take(8).collect()
                                } else {
                                    pending.role
                                };
                                detail.subagents.push(Subagent {
                                    name,
                                    agent_type: pending.agent_type,
                                    description: pending.prompt_preview,
                                    spawn_depth: 1,
                                    age_secs,
                                    bytes,
                                    client: Some(ClientKind::Antigravity),
                                    session_id: Some(child_id),
                                    transcript: child_transcript,
                                });
                            }
                        }
                    }
                } else if !body.is_empty() {
                    detail
                        .activity
                        .record_tool_result(None, &body, is_error, ts_ms);
                }
            }
            _ => {}
        }
    }

    let status = if last_status == "RUNNING" {
        Status::Busy
    } else if last_type == "PLANNER_RESPONSE" {
        if last_planner_had_ask {
            Status::Waiting
        } else if last_planner_had_tools {
            Status::Busy
        } else {
            Status::Idle
        }
    } else if matches!(
        last_type.as_str(),
        "USER_INPUT" | "GENERIC" | "SYSTEM_MESSAGE"
    ) {
        Status::Busy
    } else {
        Status::Other
    };

    Ok(ParsedTranscript { detail, status })
}

pub fn parse_session(home: &Path, session_id: &str, path: &Path) -> Result<(Detail, PathBuf)> {
    let mut parsed = parse_transcript_record(home, path)?;
    if parsed.detail.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
        parsed.detail.title = annotation_title(home, session_id)
            .or_else(|| parsed.detail.last_prompt.as_deref().map(prompt_title));
    }
    let cwd = history_workspaces(home)
        .remove(session_id)
        .unwrap_or_default();
    Ok((parsed.detail, cwd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessInfo;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dancefloor-ag-{}-{label}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn agy_process(pid: u32, cwd: &str, args: Vec<&str>) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid: None,
            started_at_ms: Some(1_000),
            elapsed_secs: Some(10),
            rss_kib: 50_000,
            cpu_percent: 1.0,
            executable: "agy".into(),
            command: "agy".into(),
            args: args.into_iter().map(str::to_owned).collect(),
            cwd: Some(PathBuf::from(cwd)),
        }
    }

    #[test]
    fn extracts_user_request_and_pbtxt_title() {
        let raw = "<USER_REQUEST>\nfix the bug\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nnow\n</ADDITIONAL_METADATA>";
        assert_eq!(extract_user_request(raw), "fix the bug");
        assert_eq!(extract_user_request("plain prompt"), "plain prompt");
        assert_eq!(
            parse_pbtxt_title(r#"title:"Fix \"Auth\" Bug""#).as_deref(),
            Some(r#"Fix "Auth" Bug"#)
        );
    }

    #[test]
    fn parses_transcript_tools_subagents_and_status() {
        let root = test_root("parse");
        let id = "11111111-1111-1111-1111-111111111111";
        let child_id = "22222222-2222-2222-2222-222222222222";
        let log = root
            .join("brain")
            .join(id)
            .join(".system_generated/logs/transcript.jsonl");
        let child_log = root
            .join("brain")
            .join(child_id)
            .join(".system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::create_dir_all(child_log.parent().unwrap()).unwrap();
        std::fs::create_dir_all(root.join("annotations")).unwrap();
        std::fs::write(
            root.join("annotations").join(format!("{id}.pbtxt")),
            r#"title:"Antigravity Support""#,
        )
        .unwrap();
        std::fs::write(
            root.join("history.jsonl"),
            format!(
                r#"{{"display":"wire antigravity","timestamp":1000,"workspace":"/repo","conversationId":"{id}"}}"#
            ),
        )
        .unwrap();
        std::fs::write(
            &child_log,
            r#"{"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-02T19:00:02Z","content":"hello"}"#,
        )
        .unwrap();
        let child_uri = format!("file://{}", child_log.display());
        let transcript = [
            r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-12-02T19:00:00Z","content":"<USER_REQUEST>\nwire antigravity\n</USER_REQUEST>"}"#.to_string(),
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-02T19:00:01Z","model":"gemini-4-neon-medium","input_tokens":1000,"cache_read_tokens":500,"output_tokens":100,"thinking":"Let us inspect","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"cargo test\"","toolSummary":"\"Run tests\""}},{"name":"invoke_subagent","args":{"Role":"\"Codebase Researcher\"","TypeName":"\"research\"","Prompt":"\"Check files\""}}]}"#.to_string(),
            r#"{"step_index":2,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-12-02T19:00:02Z","content":"Created At: 2026-12-02T14:00:01-05:00\nCompleted At: 2026-12-02T14:00:03-05:00\nok"}"#.to_string(),
            serde_json::json!({
                "step_index": 3,
                "source": "MODEL",
                "type": "GENERIC",
                "status": "DONE",
                "created_at": "2026-12-02T19:00:03Z",
                "content": format!("Created At: 2026-12-02T14:00:02-05:00\nCompleted At: 2026-12-02T14:00:03-05:00\nCreated the following subagent:\n{{\"conversationId\":\"{child_id}\",\"logAbsoluteUri\":\"{child_uri}\"}}")
            }).to_string(),
            r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-02T19:00:04Z","model":"gemini-4-neon-medium","input_tokens":1200,"cache_read_tokens":800,"output_tokens":50,"content":"All done."}"#.to_string(),
        ]
        .join("\n");
        std::fs::write(&log, transcript).unwrap();

        let sessions = discover(
            &root,
            &ProcessSnapshot {
                processes: vec![agy_process(42, "/repo", vec!["agy"])],
            },
        )
        .unwrap();
        assert_eq!(sessions.len(), 1);
        let s = &sessions[0];
        assert_eq!(s.client, ClientKind::Antigravity);
        assert_eq!(s.session_id, id);
        assert_eq!(s.status, Status::Idle);
        assert_eq!(s.detail.title.as_deref(), Some("Antigravity Support"));
        assert_eq!(s.detail.last_prompt.as_deref(), Some("wire antigravity"));
        assert_eq!(s.detail.model.as_deref(), Some("gemini-4-neon-medium"));
        assert_eq!(s.detail.usage.as_ref().unwrap().total(), 2050);
        assert_eq!(s.detail.subagents.len(), 1);
        assert_eq!(s.detail.subagents[0].name, "Codebase Researcher");
        assert_eq!(s.detail.subagents[0].agent_type, "research");
        assert_eq!(
            s.detail.subagents[0].transcript.as_deref(),
            Some(child_log.as_path())
        );

        let cmd_trace = s
            .detail
            .activity
            .trace
            .iter()
            .find(|t| t.kind == TraceKind::Tool && t.name == "run_command")
            .unwrap();
        assert_eq!(cmd_trace.summary, "Run tests");
        assert_eq!(cmd_trace.text, "cargo test");
        assert_eq!(cmd_trace.duration_ms, Some(2000));
        assert!(!cmd_trace.pending);
        assert_eq!(cmd_trace.result_text, "ok");

        std::fs::remove_dir_all(root).ok();
    }
}
