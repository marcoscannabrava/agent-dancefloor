//! Application state and the input handling that mutates it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::digest::Step;
use crate::history::{self, ClosedSession};
use crate::model::{ClientKind, Limits, Session, SessionKey, Status, Subagent, Trace, TraceKind};
use crate::filter::Filter;
use crate::{
    clipboard, digest, explorer, launcher, process, providers, settings, subagents, summary,
    transcript,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Detail,
    Activity,
    Agents,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Detail, Tab::Activity, Tab::Agents];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Detail => "Detail",
            Tab::Activity => "Activity",
            Tab::Agents => "Agents",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

/// Which half of the screen the keys act on, and whether a tool is open on top
/// of it. Nesting the states means arrows cannot move two things at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// Arrows move between sessions. `enter` steps into the pane.
    Sessions,
    /// Arrows move the cursor inside the pane. `esc` steps back out.
    Pane,
    /// The selected trace, open in full. `esc` closes it.
    Trace,
    /// The selected agent's thread, open in full. `esc` closes it.
    Thread,
    /// Typing the Activity filter. `enter` keeps it.
    Filter,
    /// Typing the Past Sessions filter in the Sessions pane. `enter` keeps it.
    SessionFilter,
}

/// One turn in the Activity waterfall: an optional prompt header followed by
/// its chronological steps (tool calls, replies, and optionally thinking).
pub struct TurnGroup<'a> {
    /// 1-based turn number, or 0 for steps before the first prompt in a truncated tail.
    pub number: usize,
    pub prompt: Option<&'a Trace>,
    pub steps: Vec<&'a Trace>,
    pub tool_calls: usize,
    pub errors: usize,
    pub duration_ms: Option<u64>,
    pub max_step_ms: u64,
}
pub struct Thread {
    pub title: String,
    pub path: PathBuf,
    pub steps: Vec<Step>,
    /// Log size at the last read.
    bytes: u64,
    /// First row shown. `usize::MAX` follows the end.
    pub scroll: usize,
    /// Set by draw, which knows the width.
    pub max_scroll: Cell<usize>,
    pub page: Cell<usize>,
}

impl Thread {
    /// The row the draw shows first.
    pub fn top(&self) -> usize {
        self.scroll.min(self.max_scroll.get())
    }
}

/// An AI summary that runs in the background.
pub struct SummaryJob {
    pub name: String,
    client: ClientKind,
    log: PathBuf,
    done: std::sync::mpsc::Receiver<Result<(), String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Status,
    Context,
    Uptime,
    Directory,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Sort::Status => "status",
            Sort::Context => "context",
            Sort::Uptime => "uptime",
            Sort::Directory => "dir",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Sort::Status => Sort::Context,
            Sort::Context => Sort::Uptime,
            Sort::Uptime => Sort::Directory,
            Sort::Directory => Sort::Status,
        }
    }
}

pub struct App {
    pub claude_home: PathBuf,
    pub provider_homes: providers::ProviderHomes,
    pub sessions: Vec<Session>,
    pub selected: usize,
    pub tab: Tab,
    pub sort: Sort,
    pub focus: Focus,
    /// Which tool the Activity pane points at, newest first. It survives a
    /// refresh, so a list that grows under the cursor does not move it.
    pub trace_cursor: usize,
    /// Which agent the Agents pane points at.
    pub agent_cursor: usize,
    /// The Activity filter query, as typed.
    pub trace_filter: String,
    /// Whether thinking traces are shown in the Activity waterfall (toggled with `t`).
    pub show_thinking: bool,
    /// Turn numbers currently collapsed in the Activity waterfall (toggled with `space`).
    pub collapsed_turns: HashSet<usize>,
    /// When true, the Sessions pane shows closed sessions instead of live ones.
    pub history_mode: bool,
    /// Closed sessions discovered on disk, newest first.
    pub history: Vec<ClosedSession>,
    /// The Past Sessions filter query, as typed.
    pub history_filter: String,
    /// Which filtered closed session is selected.
    pub history_cursor: usize,
    /// Lazily hydrated `Session` for the currently selected closed session.
    hydrated_history: Option<(SessionKey, Session)>,
    pub thread: Option<Thread>,
    /// What the last copy did. Shown in the open tool, cleared when it closes.
    pub copy_notice: Option<String>,
    /// A file to open in the editor.
    pub pending_open: Option<PathBuf>,
    /// A page to open in the browser.
    pub pending_browser: Option<PathBuf>,
    /// A session to resume in its agent CLI or focus in its window.
    pub pending_session_action: Option<launcher::SessionAction>,
    /// The AI summary that is running.
    pub summary_job: Option<SummaryJob>,
    /// Footer message; the next key clears it.
    pub notice: Option<String>,
    pub limits: Limits,
    pub interval: Duration,
    pub last_refresh: Instant,
    pub scan_error: Option<String>,
    pub provider_warnings: Vec<providers::ProviderWarning>,
    pub show_help: bool,
    pub should_quit: bool,
    /// Locating a transcript means scanning every project directory, so the
    /// answer is kept for the life of the session rather than re-derived.
    transcript_paths: HashMap<SessionKey, Option<PathBuf>>,
}

impl App {
    pub fn new(claude_home: PathBuf, interval: Duration, limits: Limits) -> Self {
        let mut provider_homes = providers::ProviderHomes::from_env();
        provider_homes.claude = claude_home.clone();
        Self {
            claude_home,
            provider_homes,
            sessions: Vec::new(),
            selected: 0,
            tab: Tab::Detail,
            sort: Sort::Status,
            focus: Focus::Sessions,
            trace_cursor: 0,
            agent_cursor: 0,
            trace_filter: String::new(),
            show_thinking: false,
            collapsed_turns: HashSet::new(),
            history_mode: false,
            history: Vec::new(),
            history_filter: String::new(),
            history_cursor: 0,
            hydrated_history: None,
            thread: None,
            copy_notice: None,
            pending_open: None,
            pending_browser: None,
            pending_session_action: None,
            summary_job: None,
            notice: None,
            limits,
            interval,
            last_refresh: Instant::now(),
            scan_error: None,
            provider_warnings: Vec::new(),
            show_help: false,
            should_quit: false,
            transcript_paths: HashMap::new(),
        }
    }

    pub fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    pub fn selected_session(&self) -> Option<&Session> {
        if self.history_mode {
            return self.hydrated_history.as_ref().map(|(_, s)| s);
        }
        self.sessions.get(self.selected)
    }

    /// Rebuild the whole session list. Selection follows the session that was
    /// highlighted, because sorting can move rows under the cursor.
    pub fn refresh(&mut self) {
        self.last_refresh = Instant::now();
        self.reload_thread();
        let anchor = self.sessions.get(self.selected).map(Session::key);
        let snapshot = process::snapshot();

        let mut sessions = match providers::claude::discover(&self.claude_home, &snapshot) {
            Ok(sessions) => {
                self.scan_error = None;
                sessions
            }
            Err(err) => {
                self.scan_error = Some(err.to_string());
                return;
            }
        };
        self.provider_warnings.clear();
        match providers::codex::discover(&self.provider_homes.codex, &snapshot) {
            Ok(mut found) => sessions.append(&mut found),
            Err(err) => self.provider_warnings.push(providers::ProviderWarning {
                provider: "Codex",
                message: err.to_string(),
            }),
        }
        match providers::pi::discover(&self.provider_homes.pi_sessions, &snapshot) {
            Ok(mut found) => sessions.append(&mut found),
            Err(err) => self.provider_warnings.push(providers::ProviderWarning {
                provider: "Pi",
                message: err.to_string(),
            }),
        }
        match providers::antigravity::discover(&self.provider_homes.antigravity, &snapshot) {
            Ok(mut found) => sessions.append(&mut found),
            Err(err) => self.provider_warnings.push(providers::ProviderWarning {
                provider: "Antigravity",
                message: err.to_string(),
            }),
        }

        for session in &mut sessions {
            if session.client != ClientKind::Claude {
                continue;
            }
            let path = self
                .transcript_paths
                .entry(session.key())
                .or_insert_with(|| transcript::locate(&self.claude_home, &session.session_id))
                .clone();
            if let Some(path) = path {
                session.detail = transcript::read(&path);
                session.detail.subagents = subagents::read(&path);
            }
            // Re-read every tick, not cached: settings can change under a
            // running session, and three small files cost nothing next to the
            // transcript tail above.
            if session.client == ClientKind::Claude {
                session.configured_model = settings::model_for(&self.claude_home, &session.cwd);
            }
        }

        // Providers may observe more than one launcher/runtime process for a
        // single transcript. The UI identity is the provider-qualified
        // session key, so enforce the same invariant at the merge boundary.
        let mut seen = HashSet::new();
        sessions.retain(|session| seen.insert(session.key()));

        self.sessions = sessions;
        self.sort_sessions();
        self.prune_transcript_cache();

        self.selected = anchor
            .and_then(|key| self.sessions.iter().position(|s| s.key() == key))
            .unwrap_or(self.selected)
            .min(self.sessions.len().saturating_sub(1));

        // The tail moves under the cursor on every refresh, so a list that lost
        // entries must not leave the cursor pointing past the end of it.
        self.trace_cursor = self
            .trace_cursor
            .min(self.visible_trace().len().saturating_sub(1));
        self.agent_cursor = self
            .agent_cursor
            .min(self.visible_agents().len().saturating_sub(1));
    }

    fn sort_sessions(&mut self) {
        let limits = self.limits;
        let now = Self::now_ms();
        match self.sort {
            // Waiting first, then busy, then the name: the sessions that need a
            // human stay on top, and the ordering is stable between refreshes.
            Sort::Status => {
                self.sessions
                    .sort_by(|a, b| match (a.status as u8).cmp(&(b.status as u8)) {
                        std::cmp::Ordering::Equal => {
                            a.display_name().to_lowercase().cmp(&b.display_name().to_lowercase())
                        }
                        other => other,
                    })
            }
            Sort::Context => self.sessions.sort_by(|a, b| {
                b.context_ratio(limits)
                    .partial_cmp(&a.context_ratio(limits))
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
            Sort::Uptime => self
                .sessions
                .sort_by_key(|session| std::cmp::Reverse(session.uptime_secs(now))),
            Sort::Directory => self.sessions.sort_by(|a, b| {
                a.dir_label()
                    .to_lowercase()
                    .cmp(&b.dir_label().to_lowercase())
                    .then_with(|| a.display_name().to_lowercase().cmp(&b.display_name().to_lowercase()))
            }),
        }
    }

    /// Drop cached paths for sessions that have exited, so the map cannot grow
    /// for as long as the process runs.
    fn prune_transcript_cache(&mut self) {
        if self.transcript_paths.len() <= self.sessions.len() {
            return;
        }
        let live: Vec<SessionKey> = self.sessions.iter().map(Session::key).collect();
        self.transcript_paths.retain(|id, _| live.contains(id));
    }

    pub fn select_next(&mut self) {
        if self.history_mode {
            let len = self.visible_history().len();
            if len == 0 {
                return;
            }
            self.history_cursor = (self.history_cursor + 1) % len;
            self.trace_cursor = 0;
            self.agent_cursor = 0;
            self.collapsed_turns.clear();
            self.hydrate_selected_history();
            return;
        }
        if self.sessions.is_empty() {
            return;
        }
        self.selected = (self.selected + 1) % self.sessions.len();
        self.trace_cursor = 0;
        self.agent_cursor = 0;
        self.collapsed_turns.clear();
    }

    pub fn select_previous(&mut self) {
        if self.history_mode {
            let len = self.visible_history().len();
            if len == 0 {
                return;
            }
            self.history_cursor = if self.history_cursor == 0 {
                len - 1
            } else {
                self.history_cursor - 1
            };
            self.trace_cursor = 0;
            self.agent_cursor = 0;
            self.collapsed_turns.clear();
            self.hydrate_selected_history();
            return;
        }
        if self.sessions.is_empty() {
            return;
        }
        self.selected = if self.selected == 0 {
            self.sessions.len() - 1
        } else {
            self.selected - 1
        };
        self.trace_cursor = 0;
        self.agent_cursor = 0;
        self.collapsed_turns.clear();
    }

    /// Context-sensitive `/`: filter Activity when focused on the Activity pane,
    /// otherwise filter old (closed) sessions in-place in the Sessions pane.
    pub fn start_search(&mut self) {
        if self.focus == Focus::Pane && self.tab == Tab::Activity {
            self.start_filter();
        } else {
            self.start_history_filter();
        }
    }

    /// Closed sessions matching the current history filter, newest first.
    pub fn visible_history(&self) -> Vec<&ClosedSession> {
        self.history
            .iter()
            .filter(|s| s.matches(&self.history_filter))
            .collect()
    }

    pub fn selected_history(&self) -> Option<&ClosedSession> {
        self.visible_history().get(self.history_cursor).copied()
    }

    /// Refresh the closed-session index from disk, preserving selection when possible.
    pub fn refresh_history(&mut self) {
        let anchor = self.selected_history().map(ClosedSession::key);
        let live: HashSet<SessionKey> = self.sessions.iter().map(Session::key).collect();
        self.history = history::scan(&self.provider_homes, &live);
        let visible_len = self.visible_history().len();
        self.history_cursor = anchor
            .and_then(|key| self.visible_history().iter().position(|s| s.key() == key))
            .unwrap_or(self.history_cursor)
            .min(visible_len.saturating_sub(1));
        self.hydrated_history = None;
        self.hydrate_selected_history();
    }

    /// Switch the Sessions pane to Past Sessions and start typing a filter.
    pub fn start_history_filter(&mut self) {
        if !self.history_mode {
            self.history_mode = true;
            self.history_filter.clear();
            self.history_cursor = 0;
            self.trace_cursor = 0;
            self.agent_cursor = 0;
            self.refresh_history();
        } else {
            self.hydrate_selected_history();
        }
        self.focus = Focus::SessionFilter;
    }

    pub fn history_push(&mut self, letter: char) {
        self.history_filter.push(letter);
        self.history_cursor = 0;
        self.trace_cursor = 0;
        self.agent_cursor = 0;
        self.hydrate_selected_history();
    }

    pub fn history_pop(&mut self) {
        self.history_filter.pop();
        self.history_cursor = 0;
        self.trace_cursor = 0;
        self.agent_cursor = 0;
        self.hydrate_selected_history();
    }

    pub fn history_clear_query(&mut self) {
        self.history_filter.clear();
        self.history_cursor = 0;
        self.trace_cursor = 0;
        self.agent_cursor = 0;
        self.hydrate_selected_history();
    }

    /// Keep the Past Sessions filter and return to normal browsing in the Sessions pane.
    pub fn keep_history_filter(&mut self) {
        self.focus = Focus::Sessions;
        self.hydrate_selected_history();
    }

    /// Leave Past Sessions mode and return to live sessions.
    pub fn exit_history_mode(&mut self) {
        self.history_mode = false;
        self.history_filter.clear();
        self.history_cursor = 0;
        self.hydrated_history = None;
        self.trace_cursor = 0;
        self.agent_cursor = 0;
        self.focus = Focus::Sessions;
    }

    /// Lazily hydrate full `Detail` for the currently selected closed session.
    pub fn hydrate_selected_history(&mut self) {
        let Some(selected) = self.selected_history().cloned() else {
            self.hydrated_history = None;
            return;
        };
        let key = selected.key();
        if self
            .hydrated_history
            .as_ref()
            .is_some_and(|(cached_key, _)| *cached_key == key)
        {
            return;
        }
        let session = selected.hydrate(&self.provider_homes);
        self.hydrated_history = Some((key, session));
    }

    /// Every trace of the session, oldest first.
    pub fn all_trace(&self) -> &[Trace] {
        self.selected_session()
            .map(|session| session.detail.activity.trace.as_slice())
            .unwrap_or(&[])
    }

    /// Turns for the Activity waterfall: newest turn first, steps chronological inside each turn.
    pub fn activity_turns(&self) -> Vec<TurnGroup<'_>> {
        let mut turns: Vec<TurnGroup<'_>> = Vec::new();
        let mut next_turn = 1usize;

        for trace in self.all_trace() {
            if trace.kind == TraceKind::Prompt {
                turns.push(TurnGroup {
                    number: next_turn,
                    prompt: Some(trace),
                    steps: Vec::new(),
                    tool_calls: 0,
                    errors: 0,
                    duration_ms: None,
                    max_step_ms: 0,
                });
                next_turn += 1;
                continue;
            }
            if trace.kind == TraceKind::Result {
                continue;
            }
            if trace.kind == TraceKind::Thinking && !self.show_thinking {
                continue;
            }
            if turns.is_empty() {
                turns.push(TurnGroup {
                    number: 0,
                    prompt: None,
                    steps: Vec::new(),
                    tool_calls: 0,
                    errors: 0,
                    duration_ms: None,
                    max_step_ms: 0,
                });
            }
            let turn = turns.last_mut().expect("turn exists");
            if trace.kind == TraceKind::Tool {
                turn.tool_calls += 1;
                if trace.is_error {
                    turn.errors += 1;
                }
            }
            if let Some(ms) = trace.duration_ms {
                turn.max_step_ms = turn.max_step_ms.max(ms);
            }
            turn.steps.push(trace);
        }

        for turn in &mut turns {
            let mut min_ts: Option<i64> = turn.prompt.and_then(|p| p.ts_ms);
            let mut max_ts: Option<i64> = min_ts;
            let mut tool_sum: u64 = 0;
            let mut any_tool_dur = false;
            for step in &turn.steps {
                if let Some(ts) = step.ts_ms {
                    min_ts = Some(min_ts.map_or(ts, |m| m.min(ts)));
                    let end = ts + step.duration_ms.unwrap_or(0) as i64;
                    max_ts = Some(max_ts.map_or(end, |m| m.max(end)));
                }
                if let Some(ms) = step.duration_ms {
                    tool_sum = tool_sum.saturating_add(ms);
                    any_tool_dur = true;
                }
            }
            turn.duration_ms = match (min_ts, max_ts) {
                (Some(start), Some(end)) if end > start => Some((end - start) as u64),
                _ if any_tool_dur => Some(tool_sum),
                _ => None,
            };
        }

        turns.reverse();
        turns
    }

    /// True when the Activity pane is showing a flat filtered list instead of the waterfall.
    pub fn is_filtering_activity(&self) -> bool {
        self.focus == Focus::Filter || !self.trace_filter.is_empty()
    }

    /// The traces currently shown on screen, in display order.
    pub fn visible_trace(&self) -> Vec<&Trace> {
        if self.is_filtering_activity() {
            let filter = Filter::parse(&self.trace_filter);
            return self
                .all_trace()
                .iter()
                .rev()
                .filter(|trace| filter.matches(trace))
                .collect();
        }
        let mut out = Vec::new();
        for turn in self.activity_turns() {
            if let Some(prompt) = turn.prompt {
                out.push(prompt);
            }
            if !self.collapsed_turns.contains(&turn.number) {
                out.extend(turn.steps);
            }
        }
        out
    }

    pub fn toggle_thinking(&mut self) {
        self.show_thinking = !self.show_thinking;
        self.trace_cursor = self
            .trace_cursor
            .min(self.visible_trace().len().saturating_sub(1));
    }

    /// Collapse or expand the turn under the cursor.
    pub fn toggle_turn_fold(&mut self) {
        if self.is_filtering_activity() {
            return;
        }
        let mut idx = 0usize;
        let mut target: Option<(usize, usize)> = None;
        for turn in self.activity_turns() {
            let header_idx = idx;
            let mut end_idx = idx;
            if turn.prompt.is_some() {
                end_idx += 1;
            }
            if !self.collapsed_turns.contains(&turn.number) {
                end_idx += turn.steps.len();
            }
            if self.trace_cursor >= idx && self.trace_cursor < end_idx {
                if turn.prompt.is_some() {
                    target = Some((turn.number, header_idx));
                }
                break;
            }
            idx = end_idx;
        }
        if let Some((turn_number, header_idx)) = target {
            if !self.collapsed_turns.remove(&turn_number) {
                self.collapsed_turns.insert(turn_number);
                self.trace_cursor = header_idx;
            }
        }
    }

    pub fn selected_trace(&self) -> Option<&Trace> {
        self.visible_trace().get(self.trace_cursor).copied()
    }

    /// Show Activity and start typing.
    pub fn start_filter(&mut self) {
        self.tab = Tab::Activity;
        self.focus = Focus::Filter;
    }

    pub fn filter_push(&mut self, letter: char) {
        self.trace_filter.push(letter);
        self.trace_cursor = 0;
    }

    pub fn filter_pop(&mut self) {
        self.trace_filter.pop();
        self.trace_cursor = 0;
    }

    /// Keep the query and browse.
    pub fn keep_filter(&mut self) {
        self.focus = Focus::Pane;
    }

    pub fn clear_filter(&mut self) {
        self.trace_filter.clear();
        self.trace_cursor = 0;
        self.focus = Focus::Pane;
    }

    /// Down the list is back in time, because the newest call is at the top.
    pub fn select_next_trace(&mut self) {
        let last = self.visible_trace().len().saturating_sub(1);
        self.trace_cursor = (self.trace_cursor + 1).min(last);
    }

    pub fn select_previous_trace(&mut self) {
        self.trace_cursor = self.trace_cursor.saturating_sub(1);
    }

    pub fn visible_agents(&self) -> &[Subagent] {
        self.selected_session()
            .map(|session| session.detail.subagents.as_slice())
            .unwrap_or(&[])
    }

    pub fn selected_agent(&self) -> Option<&Subagent> {
        self.visible_agents().get(self.agent_cursor)
    }

    pub fn select_next_agent(&mut self) {
        let last = self.visible_agents().len().saturating_sub(1);
        self.agent_cursor = (self.agent_cursor + 1).min(last);
    }

    pub fn select_previous_agent(&mut self) {
        self.agent_cursor = self.agent_cursor.saturating_sub(1);
    }

    /// Move the cursor of the current tab.
    pub fn cursor_down(&mut self) {
        match self.tab {
            Tab::Agents => self.select_next_agent(),
            _ => self.select_next_trace(),
        }
    }

    pub fn cursor_up(&mut self) {
        match self.tab {
            Tab::Agents => self.select_previous_agent(),
            _ => self.select_previous_trace(),
        }
    }

    /// Open what the cursor points at.
    pub fn open_selected(&mut self) {
        match self.tab {
            Tab::Agents => self.open_thread(),
            _ => self.open_trace(),
        }
    }

    pub fn open_thread(&mut self) {
        let Some(agent) = self.selected_agent() else {
            return;
        };
        let Some(path) = agent.transcript.clone() else {
            self.notice = Some("no log for this agent".to_string());
            return;
        };
        let title = match agent.agent_type.is_empty() {
            true => agent.name.clone(),
            false => format!("{} · {}", agent.agent_type, agent.name),
        };
        let thread = match digest::thread(&path) {
            Ok(steps) => Thread {
                title,
                bytes: file_size(&path),
                path,
                steps,
                scroll: 0,
                max_scroll: Cell::new(0),
                page: Cell::new(1),
            },
            Err(error) => {
                self.notice = Some(format!("read failed: {error}"));
                return;
            }
        };
        self.thread = Some(thread);
        self.focus = Focus::Thread;
    }

    pub fn close_thread(&mut self) {
        self.thread = None;
        self.focus = Focus::Pane;
    }

    /// Re-read a live log that grew.
    fn reload_thread(&mut self) {
        let Some(thread) = self.thread.as_mut() else {
            return;
        };
        let bytes = file_size(&thread.path);
        if bytes == thread.bytes {
            return;
        }
        if let Ok(steps) = digest::thread(&thread.path) {
            thread.steps = steps;
            thread.bytes = bytes;
        }
    }

    /// Scroll by rows. The end follows growth.
    pub fn scroll_thread(&mut self, rows: isize) {
        let Some(thread) = self.thread.as_mut() else {
            return;
        };
        let max = thread.max_scroll.get();
        let next = thread.top().saturating_add_signed(rows).min(max);
        thread.scroll = if next == max { usize::MAX } else { next };
    }

    /// Scroll by a page, signed.
    pub fn page_thread(&mut self, pages: isize) {
        let page = self.thread.as_ref().map_or(1, |t| t.page.get().max(1));
        self.scroll_thread(pages * page as isize);
    }

    pub fn thread_home(&mut self) {
        if let Some(thread) = self.thread.as_mut() {
            thread.scroll = 0;
        }
    }

    pub fn thread_end(&mut self) {
        if let Some(thread) = self.thread.as_mut() {
            thread.scroll = usize::MAX;
        }
    }

    /// Step into the pane. A pane with nothing to point at still takes focus, so
    /// that `enter` and `esc` mean the same thing on every tab.
    pub fn focus_pane(&mut self) {
        self.focus = Focus::Pane;
        self.trace_cursor = self
            .trace_cursor
            .min(self.visible_trace().len().saturating_sub(1));
        self.agent_cursor = self
            .agent_cursor
            .min(self.visible_agents().len().saturating_sub(1));
    }

    pub fn focus_sessions(&mut self) {
        self.focus = Focus::Sessions;
    }

    pub fn open_trace(&mut self) {
        if self.selected_trace().is_some() {
            self.copy_notice = None;
            self.focus = Focus::Trace;
        }
    }

    /// Show the next (1) or previous (-1) trace.
    pub fn step_trace(&mut self, step: isize) {
        self.copy_notice = None;
        if step > 0 {
            self.select_next_trace();
        } else {
            self.select_previous_trace();
        }
    }

    pub fn close_trace(&mut self) {
        self.copy_notice = None;
        self.focus = Focus::Pane;
    }

    /// The command is copied whole, not the row the pane had room for.
    pub fn copy_trace(&mut self) {
        let Some(tool) = self.selected_trace() else {
            return;
        };
        let text = if tool.text.is_empty() {
            tool.summary.clone()
        } else {
            tool.text.clone()
        };
        if text.is_empty() {
            self.copy_notice = Some("nothing to copy".to_string());
            return;
        }
        self.copy_notice = Some(match clipboard::copy(&text) {
            Some(error) => format!("copy failed: {error}"),
            None => format!("copied {} characters", text.chars().count()),
        });
    }

    /// Resume a closed session in its agent CLI, or focus the window of a live one.
    pub fn open_or_focus_session(&mut self) {
        let Some(session) = self.selected_session() else {
            self.notice = Some("no session selected".to_string());
            return;
        };
        if session.status == Status::Closed || session.pid == 0 {
            self.pending_session_action = Some(launcher::SessionAction::Resume {
                client: session.client,
                session_id: session.session_id.clone(),
                cwd: session.cwd.clone(),
                transcript: session.detail.transcript.clone(),
            });
        } else {
            self.pending_session_action = Some(launcher::SessionAction::Focus {
                pid: session.pid,
                title: session.display_name(),
                dir: session.dir_label(),
            });
        }
    }

    /// Queue the raw log for the editor.
    pub fn open_raw_log(&mut self) {
        if let Some(thread) = &self.thread {
            self.pending_open = Some(thread.path.clone());
            return;
        }
        match self
            .selected_session()
            .and_then(|s| s.detail.transcript.clone())
        {
            Some(path) => self.pending_open = Some(path),
            None => self.notice = Some("no log for this session".to_string()),
        }
    }

    /// The selected session's client and log.
    fn selected_log(&mut self) -> Option<(ClientKind, PathBuf, String)> {
        let Some(session) = self.selected_session() else {
            self.notice = Some("no session selected".to_string());
            return None;
        };
        let found = session
            .detail
            .transcript
            .clone()
            .map(|log| (session.client, log, session.display_name()));
        if found.is_none() {
            self.notice = Some("no log for this session".to_string());
        }
        found
    }

    /// Build the explorer page, then queue it.
    pub fn open_explorer(&mut self) {
        let Some((client, log, _)) = self.selected_log() else {
            return;
        };
        // An open thread names the agent to show.
        let focus = self.thread.as_ref().and_then(|thread| {
            thread
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.trim_start_matches("agent-").to_string())
        });
        match explorer::write_log(client, &log, focus.as_deref()) {
            Ok(path) => self.pending_browser = Some(path),
            Err(error) => self.notice = Some(format!("explorer failed: {error}")),
        }
    }

    /// Start an AI summary of the session.
    pub fn start_summary(&mut self) {
        if let Some(job) = &self.summary_job {
            self.notice = Some(format!("still summarizing {}", job.name));
            return;
        }
        let Some((client, log, name)) = self.selected_log() else {
            return;
        };
        let (send, done) = std::sync::mpsc::channel();
        let path = log.clone();
        std::thread::spawn(move || {
            let _ = send.send(summary::run(client, &path));
        });
        self.summary_job = Some(SummaryJob {
            name,
            client,
            log,
            done,
        });
    }

    /// Check the summary; open the page when done.
    pub fn poll_summary(&mut self) {
        let Some(job) = &self.summary_job else {
            return;
        };
        let outcome = match job.done.try_recv() {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("summary stopped".to_string()),
        };
        let job = self.summary_job.take().expect("checked above");
        match outcome {
            Ok(()) => match explorer::write_log(job.client, &job.log, None) {
                Ok(path) => {
                    self.pending_browser = Some(path);
                    self.notice = Some(format!("summary ready: {}", job.name));
                }
                Err(error) => self.notice = Some(format!("explorer failed: {error}")),
            },
            Err(error) => self.notice = Some(format!("summary failed: {error}")),
        }
    }

    pub fn next_tab(&mut self) {
        let index = (self.tab.index() + 1) % Tab::ALL.len();
        self.tab = Tab::ALL[index];
    }

    pub fn previous_tab(&mut self) {
        let index = (self.tab.index() + Tab::ALL.len() - 1) % Tab::ALL.len();
        self.tab = Tab::ALL[index];
    }

    pub fn cycle_sort(&mut self) {
        self.sort = self.sort.next();
        self.sort_sessions();
    }
}

fn file_size(path: &std::path::Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}
