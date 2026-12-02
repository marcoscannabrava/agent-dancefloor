//! Discovers and filters closed (historical) sessions across Claude, Codex, and Pi.
//!
//! Scanning is bounded to the newest files per provider and reads only a small
//! head and tail window per transcript so opening `/` stays instantaneous even
//! with hundreds of multi-megabyte logs on disk. Full `Detail` is hydrated
//! lazily only for the currently selected closed session.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::model::{ClientKind, Detail, Session, SessionKey, Status};
use crate::providers::{self, ProviderHomes};
use crate::{settings, subagents, transcript};

/// Maximum closed sessions to inspect per provider.
pub const HISTORY_MAX: usize = 200;

const HEAD_BYTES: u64 = 32 * 1024;
const TAIL_BYTES: u64 = 64 * 1024;
const PROMPT_PREVIEW_CHARS: usize = 120;

/// Lightweight metadata for one closed session on disk.
#[derive(Debug, Clone)]
pub struct ClosedSession {
    pub client: ClientKind,
    pub session_id: String,
    pub title: String,
    pub cwd: PathBuf,
    pub transcript: PathBuf,
    pub modified_at: Option<SystemTime>,
    pub prompt: Option<String>,
}

impl ClosedSession {
    pub fn key(&self) -> SessionKey {
        SessionKey::new(self.client, self.session_id.clone())
    }

    pub fn dir_label(&self) -> String {
        self.cwd
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.cwd.to_string_lossy().to_string())
    }

    /// Title, then first line of prompt, then directory, then session id.
    pub fn display_name(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.clone();
        }
        if let Some(prompt) = self.prompt.as_deref() {
            let line = prompt
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim();
            if !line.is_empty() {
                return truncate_chars(line, 60);
            }
        }
        let dir = self.dir_label();
        if !dir.is_empty() {
            return dir;
        }
        self.session_id.clone()
    }

    pub fn age_secs(&self) -> Option<u64> {
        self.modified_at
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .map(|d| d.as_secs())
    }

    /// Case-insensitive multi-word AND match across title, cwd, client, id, and prompt.
    pub fn matches(&self, query: &str) -> bool {
        let words: Vec<String> = query
            .split_whitespace()
            .map(|w| w.to_lowercase())
            .collect();
        if words.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {} {} {} {} {}",
            self.title,
            self.dir_label(),
            self.cwd.to_string_lossy(),
            self.client.label(),
            self.client.short_label(),
            self.session_id,
            self.prompt.as_deref().unwrap_or("")
        )
        .to_lowercase();
        words.iter().all(|word| haystack.contains(word.as_str()))
    }

    /// Build a full `Session` so all 5 right-hand tabs and `O`/`S`/`o` work identically.
    pub fn hydrate(&self, homes: &ProviderHomes) -> Session {
        let mut cwd = self.cwd.clone();
        let mut configured_model = None;
        let mut detail = match self.client {
            ClientKind::Claude => {
                let mut detail = transcript::read(&self.transcript);
                detail.subagents = subagents::read(&self.transcript);
                configured_model = settings::model_for(&homes.claude, &self.cwd);
                detail
            }
            ClientKind::Codex => match providers::codex::parse_rollout(&self.transcript) {
                Ok((_, detail, parsed_cwd)) => {
                    if !parsed_cwd.as_os_str().is_empty() {
                        cwd = parsed_cwd;
                    }
                    detail
                }
                Err(_) => Detail {
                    transcript: Some(self.transcript.clone()),
                    ..Default::default()
                },
            },
            ClientKind::Pi => match providers::pi::parse_session(&self.transcript) {
                Ok((_, detail, parsed_cwd)) => {
                    if !parsed_cwd.as_os_str().is_empty() {
                        cwd = parsed_cwd;
                    }
                    detail
                }
                Err(_) => Detail {
                    transcript: Some(self.transcript.clone()),
                    ..Default::default()
                },
            },
            ClientKind::Antigravity => match providers::antigravity::parse_session(
                &homes.antigravity,
                &self.session_id,
                &self.transcript,
            ) {
                Ok((detail, parsed_cwd)) => {
                    if !parsed_cwd.as_os_str().is_empty() {
                        cwd = parsed_cwd;
                    }
                    detail
                }
                Err(_) => Detail {
                    transcript: Some(self.transcript.clone()),
                    ..Default::default()
                },
            },
        };

        if detail.transcript.is_none() {
            detail.transcript = Some(self.transcript.clone());
        }
        if detail.transcript_age_secs.is_none() {
            detail.transcript_age_secs = self.age_secs();
        }
        if detail.title.as_deref().is_none_or(|t| t.trim().is_empty())
            && !self.title.trim().is_empty()
        {
            detail.title = Some(self.title.clone());
        }
        if detail.last_prompt.is_none() {
            detail.last_prompt = self.prompt.clone();
        }

        Session {
            client: self.client,
            pid: 0,
            session_id: self.session_id.clone(),
            cwd,
            name: String::new(),
            status: Status::Closed,
            version: String::new(),
            kind: String::new(),
            entrypoint: String::new(),
            started_at_ms: 0,
            status_updated_at_ms: 0,
            proc: None,
            configured_model,
            detail,
        }
    }
}

/// Scan closed sessions across all providers, newest first, excluding live sessions.
pub fn scan(homes: &ProviderHomes, live: &HashSet<SessionKey>) -> Vec<ClosedSession> {
    let mut found = Vec::new();
    found.extend(scan_claude(&homes.claude));
    found.extend(scan_codex(&homes.codex));
    found.extend(scan_pi(&homes.pi_sessions));
    found.extend(scan_antigravity(&homes.antigravity));

    // Newest first before dedup so the freshest file wins on any key collision.
    found.sort_by_key(|s| std::cmp::Reverse(s.modified_at));

    let mut seen = HashSet::new();
    found.retain(|s| {
        let key = s.key();
        !live.contains(&key) && seen.insert(key)
    });
    found
}

fn scan_claude(claude_home: &Path) -> Vec<ClosedSession> {
    let projects = claude_home.join("projects");
    let Ok(dirs) = std::fs::read_dir(&projects) else {
        return Vec::new();
    };
    let mut files: Vec<(PathBuf, Option<SystemTime>)> = Vec::new();
    for dir in dirs.flatten() {
        let dir_path = dir.path();
        if !dir_path.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir_path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") || !path.is_file() {
                continue;
            }
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            files.push((path, modified));
        }
    }
    files.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    files
        .into_iter()
        .take(HISTORY_MAX)
        .filter_map(|(path, modified)| parse_claude_meta(&path, modified))
        .collect()
}

fn parse_claude_meta(path: &Path, modified_at: Option<SystemTime>) -> Option<ClosedSession> {
    let session_id = path.file_stem()?.to_string_lossy().into_owned();
    let lines = read_head_and_tail(path).ok()?;

    let mut cwd: Option<PathBuf> = None;
    let mut custom_title: Option<String> = None;
    let mut agent_name: Option<String> = None;
    let mut ai_title: Option<String> = None;
    let mut prompt: Option<String> = None;

    for line in &lines {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if cwd.is_none() {
            if let Some(raw_cwd) = entry.get("cwd").and_then(Value::as_str) {
                if !raw_cwd.is_empty() {
                    cwd = Some(PathBuf::from(raw_cwd));
                }
            }
        }
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "custom-title" => {
                if let Some(t) = non_empty_str(entry.get("customTitle")) {
                    custom_title = Some(t);
                }
            }
            "agent-name" => {
                if let Some(t) = non_empty_str(entry.get("agentName")) {
                    agent_name = Some(t);
                }
            }
            "ai-title" => {
                if let Some(t) = non_empty_str(entry.get("aiTitle")) {
                    ai_title = Some(t);
                }
            }
            "user" => {
                if entry.get("isMeta").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                if let Some(text) = claude_user_text(&entry) {
                    prompt = Some(truncate_chars(&text, PROMPT_PREVIEW_CHARS));
                }
            }
            _ => {}
        }
    }

    let title = custom_title.or(agent_name).or(ai_title).unwrap_or_default();
    Some(ClosedSession {
        client: ClientKind::Claude,
        session_id,
        title,
        cwd: cwd.unwrap_or_default(),
        transcript: path.to_path_buf(),
        modified_at,
        prompt,
    })
}

fn claude_user_text(entry: &Value) -> Option<String> {
    let content = entry.pointer("/message/content")?;
    let raw = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || (trimmed.starts_with('<') && trimmed.ends_with('>')) {
        return None;
    }
    Some(trimmed.to_string())
}

fn scan_codex(codex_home: &Path) -> Vec<ClosedSession> {
    let root = codex_home.join("sessions");
    if !root.is_dir() {
        return Vec::new();
    }
    let names = providers::codex::thread_names(codex_home);
    let mut files: Vec<(PathBuf, Option<SystemTime>)> = Vec::new();
    for year in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        for month in std::fs::read_dir(year.path()).into_iter().flatten().flatten() {
            for day in std::fs::read_dir(month.path()).into_iter().flatten().flatten() {
                for entry in std::fs::read_dir(day.path()).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("jsonl") && path.is_file()
                    {
                        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                        files.push((path, modified));
                    }
                }
            }
        }
    }
    files.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    files
        .into_iter()
        .take(HISTORY_MAX)
        .filter_map(|(path, modified)| parse_codex_meta(&path, modified, &names))
        .collect()
}

fn parse_codex_meta(
    path: &Path,
    modified_at: Option<SystemTime>,
    names: &HashMap<String, String>,
) -> Option<ClosedSession> {
    let lines = read_head_and_tail(path).ok()?;
    let mut id: Option<String> = None;
    let mut cwd = PathBuf::new();
    let mut primary = true;
    let mut prompt: Option<String> = None;

    for line in &lines {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "session_meta" => {
                let payload = v.get("payload").unwrap_or(&Value::Null);
                if !providers::codex::is_primary_thread(payload) {
                    primary = false;
                }
                if id.is_none() {
                    id = payload
                        .get("id")
                        .or_else(|| payload.get("session_id"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
                if cwd.as_os_str().is_empty() {
                    if let Some(raw) = payload.get("cwd").and_then(Value::as_str) {
                        cwd = PathBuf::from(raw);
                    }
                }
            }
            "response_item" => {
                let p = v.get("payload").unwrap_or(&Value::Null);
                if p.get("type").and_then(Value::as_str) == Some("message")
                    && p.get("role").and_then(Value::as_str) == Some("user")
                {
                    if let Some(text) = p
                        .get("content")
                        .and_then(Value::as_array)
                        .and_then(|a| {
                            a.iter()
                                .rev()
                                .find(|x| {
                                    x.get("type").and_then(Value::as_str) == Some("input_text")
                                })
                                .and_then(|x| x.get("text").and_then(Value::as_str))
                        })
                        .map(str::trim)
                        .filter(|t| {
                            !t.is_empty()
                                && !((t.starts_with('<') && t.ends_with('>'))
                                    || t.starts_with("# AGENTS.md"))
                        })
                    {
                        prompt = Some(truncate_chars(text, PROMPT_PREVIEW_CHARS));
                    }
                }
            }
            _ => {}
        }
    }

    if !primary {
        return None;
    }

    let session_id = id.unwrap_or_else(|| {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });
    let title = names.get(&session_id).cloned().unwrap_or_default();

    Some(ClosedSession {
        client: ClientKind::Codex,
        session_id,
        title,
        cwd,
        transcript: path.to_path_buf(),
        modified_at,
        prompt,
    })
}

fn scan_pi(pi_sessions: &Path) -> Vec<ClosedSession> {
    if !pi_sessions.is_dir() {
        return Vec::new();
    }
    providers::pi::session_files(pi_sessions)
        .into_iter()
        .take(HISTORY_MAX)
        .filter_map(|path| {
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            parse_pi_meta(&path, modified)
        })
        .collect()
}

fn parse_pi_meta(path: &Path, modified_at: Option<SystemTime>) -> Option<ClosedSession> {
    let lines = read_head_and_tail(path).ok()?;
    let mut id: Option<String> = None;
    let mut cwd = PathBuf::new();
    let mut primary = true;
    let mut title = String::new();
    let mut prompt: Option<String> = None;

    for line in &lines {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "session" => {
                if v.get("parentSession").is_some_and(|p| !p.is_null()) {
                    primary = false;
                }
                if id.is_none() {
                    id = v.get("id").and_then(Value::as_str).map(str::to_owned);
                }
                if cwd.as_os_str().is_empty() {
                    if let Some(raw) = v.get("cwd").and_then(Value::as_str) {
                        cwd = PathBuf::from(raw);
                    }
                }
            }
            "session_info" => {
                if let Some(t) = non_empty_str(v.get("name").or_else(|| v.get("title"))) {
                    title = t;
                }
            }
            "message" => {
                let message = v.get("message").unwrap_or(&Value::Null);
                if message.get("role").and_then(Value::as_str) == Some("user") {
                    if let Some(text) = pi_user_text(message.get("content")) {
                        prompt = Some(truncate_chars(&text, PROMPT_PREVIEW_CHARS));
                    }
                }
            }
            _ => {}
        }
    }

    if !primary {
        return None;
    }

    let session_id = id.unwrap_or_else(|| {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });

    Some(ClosedSession {
        client: ClientKind::Pi,
        session_id,
        title,
        cwd,
        transcript: path.to_path_buf(),
        modified_at,
        prompt,
    })
}

fn pi_user_text(content: Option<&Value>) -> Option<String> {
    let content = content?;
    let raw = match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn scan_antigravity(home: &Path) -> Vec<ClosedSession> {
    let workspaces = providers::antigravity::history_workspaces(home);
    providers::antigravity::recent_brain_sessions(home)
        .into_iter()
        .take(HISTORY_MAX * 2)
        .filter_map(|(id, path, modified)| {
            parse_antigravity_meta(home, &id, &path, modified, &workspaces)
        })
        .take(HISTORY_MAX)
        .collect()
}

fn parse_antigravity_meta(
    home: &Path,
    session_id: &str,
    path: &Path,
    modified_at: Option<SystemTime>,
    workspaces: &HashMap<String, PathBuf>,
) -> Option<ClosedSession> {
    if !providers::antigravity::is_primary_transcript(path) {
        return None;
    }
    let lines = read_head_and_tail(path).ok()?;
    let mut prompt: Option<String> = None;
    for line in &lines {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry.get("type").and_then(Value::as_str) == Some("USER_INPUT") {
            if let Some(raw) = entry.get("content").and_then(Value::as_str) {
                let extracted = providers::antigravity::extract_user_request(raw);
                if !extracted.is_empty() {
                    prompt = Some(truncate_chars(&extracted, PROMPT_PREVIEW_CHARS));
                }
            }
        }
    }
    let title = providers::antigravity::annotation_title(home, session_id).unwrap_or_default();
    let cwd = workspaces.get(session_id).cloned().unwrap_or_default();
    Some(ClosedSession {
        client: ClientKind::Antigravity,
        session_id: session_id.to_owned(),
        title,
        cwd,
        transcript: path.to_path_buf(),
        modified_at,
        prompt,
    })
}

/// Read at most `HEAD_BYTES` from the start and `TAIL_BYTES` from the end.
fn read_head_and_tail(path: &Path) -> std::io::Result<Vec<String>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len <= HEAD_BYTES + TAIL_BYTES {
        let mut buf = Vec::with_capacity(len as usize);
        file.read_to_end(&mut buf)?;
        let text = String::from_utf8_lossy(&buf);
        return Ok(text
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect());
    }

    let mut head_buf = vec![0u8; HEAD_BYTES as usize];
    file.read_exact(&mut head_buf)?;
    let head_text = String::from_utf8_lossy(&head_buf);
    let mut lines: Vec<String> = head_text
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    // Drop the final line if it was cut mid-line.
    if !head_buf.ends_with(b"\n") {
        lines.pop();
    }

    file.seek(SeekFrom::Start(len - TAIL_BYTES))?;
    let mut tail_buf = vec![0u8; TAIL_BYTES as usize];
    file.read_exact(&mut tail_buf)?;
    let tail_text = String::from_utf8_lossy(&tail_buf);
    for (idx, line) in tail_text.lines().enumerate() {
        if idx == 0 || line.is_empty() {
            continue;
        }
        lines.push(line.to_string());
    }
    Ok(lines)
}

fn non_empty_str(val: Option<&Value>) -> Option<String> {
    val.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max.saturating_sub(1)).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dancefloor-history-{}-{label}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn scans_all_providers_skips_subagents_and_excludes_live() {
        let root = test_root("scan");
        let homes = ProviderHomes {
            claude: root.join("claude"),
            codex: root.join("codex"),
            pi_agent: root.join("pi"),
            pi_sessions: root.join("pi/sessions"),
            antigravity: root.join("antigravity"),
        };

        // Claude session + subagent (subagent must be skipped)
        let claude_proj = homes.claude.join("projects/repo");
        std::fs::create_dir_all(claude_proj.join("c-old/subagents")).unwrap();
        std::fs::write(
            claude_proj.join("c-old.jsonl"),
            r#"{"type":"user","cwd":"/work/alpha","message":{"content":"fix login"}}
{"type":"custom-title","customTitle":"Fix login bug"}
"#,
        )
        .unwrap();
        std::fs::write(
            claude_proj.join("c-old/subagents/agent-1.jsonl"),
            r#"{"type":"user","cwd":"/work/alpha","message":{"content":"subagent"}}
"#,
        )
        .unwrap();
        // Live Claude session (must be excluded)
        std::fs::write(
            claude_proj.join("c-live.jsonl"),
            r#"{"type":"user","cwd":"/work/alpha","message":{"content":"still running"}}
"#,
        )
        .unwrap();

        // Codex primary + guardian (guardian must be skipped)
        let codex_day = homes.codex.join("sessions/2026/05/01");
        std::fs::create_dir_all(&codex_day).unwrap();
        std::fs::write(
            homes.codex.join("session_index.jsonl"),
            r#"{"id":"cx-1","thread_name":"Refactor parser"}
"#,
        )
        .unwrap();
        std::fs::write(
            codex_day.join("rollout-user.jsonl"),
            r#"{"type":"session_meta","payload":{"id":"cx-1","cwd":"/work/beta","thread_source":"user"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"refactor it"}]}}
"#,
        )
        .unwrap();
        std::fs::write(
            codex_day.join("rollout-guardian.jsonl"),
            r#"{"type":"session_meta","payload":{"id":"cx-guard","cwd":"/work/beta","source":{"subagent":{"other":"guardian"}},"thread_source":"guardian_review"}}
"#,
        )
        .unwrap();

        // Pi primary + child (child must be skipped)
        std::fs::create_dir_all(&homes.pi_sessions).unwrap();
        std::fs::write(
            homes.pi_sessions.join("primary.jsonl"),
            r#"{"type":"session","version":3,"id":"pi-1","cwd":"/work/gamma"}
{"type":"message","id":"u1","parentId":null,"message":{"role":"user","content":[{"type":"text","text":"add tests"}]}}
{"type":"session_info","id":"n1","parentId":"u1","name":"Test coverage"}
"#,
        )
        .unwrap();
        std::fs::write(
            homes.pi_sessions.join("child.jsonl"),
            r#"{"type":"session","version":3,"id":"pi-child","cwd":"/work/gamma","parentSession":"pi-1"}
"#,
        )
        .unwrap();

        // Antigravity primary + subagent (subagent must be skipped)
        let ag_primary = homes
            .antigravity
            .join("brain/ag-1/.system_generated/logs/transcript.jsonl");
        let ag_sub = homes
            .antigravity
            .join("brain/ag-sub/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(ag_primary.parent().unwrap()).unwrap();
        std::fs::create_dir_all(ag_sub.parent().unwrap()).unwrap();
        std::fs::create_dir_all(homes.antigravity.join("annotations")).unwrap();
        std::fs::write(
            homes.antigravity.join("annotations/ag-1.pbtxt"),
            r#"title:"Antigravity Task""#,
        )
        .unwrap();
        std::fs::write(
            homes.antigravity.join("history.jsonl"),
            r#"{"display":"build feature","timestamp":1000,"workspace":"/work/delta","conversationId":"ag-1"}
"#,
        )
        .unwrap();
        std::fs::write(
            &ag_primary,
            r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-12-02T19:00:00Z","content":"<USER_REQUEST>\nbuild feature\n</USER_REQUEST>"}
"#,
        )
        .unwrap();
        std::fs::write(
            &ag_sub,
            r#"{"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-02T19:00:01Z","content":"subagent"}
"#,
        )
        .unwrap();

        let mut live = HashSet::new();
        live.insert(SessionKey::new(ClientKind::Claude, "c-live"));

        let found = scan(&homes, &live);
        let keys: HashSet<SessionKey> = found.iter().map(ClosedSession::key).collect();
        assert_eq!(found.len(), 4, "found: {found:?}");
        assert!(keys.contains(&SessionKey::new(ClientKind::Claude, "c-old")));
        assert!(keys.contains(&SessionKey::new(ClientKind::Codex, "cx-1")));
        assert!(keys.contains(&SessionKey::new(ClientKind::Pi, "pi-1")));
        assert!(keys.contains(&SessionKey::new(ClientKind::Antigravity, "ag-1")));

        // Verify filtering & hydration
        let claude = found
            .iter()
            .find(|s| s.client == ClientKind::Claude)
            .unwrap();
        assert_eq!(claude.display_name(), "Fix login bug");
        assert!(claude.matches("login alpha"));
        assert!(claude.matches("claude"));
        assert!(!claude.matches("beta"));

        let hydrated = claude.hydrate(&homes);
        assert_eq!(hydrated.status, Status::Closed);
        assert_eq!(hydrated.display_name(), "Fix login bug");
        assert_eq!(hydrated.detail.last_prompt.as_deref(), Some("fix login"));
        assert_eq!(hydrated.detail.transcript, Some(claude.transcript.clone()));

        std::fs::remove_dir_all(root).ok();
    }
}
