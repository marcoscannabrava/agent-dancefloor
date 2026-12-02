//! The right-hand pane: three views over the selected session.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Tabs, Wrap};
use ratatui::Frame;

use crate::app::{App, Focus, Tab};
use crate::model::{duration_short, tokens_short, Session, Status};
use crate::ui::activity::{clip, highlight};
use crate::ui::{bar, context_color, label_value, status_color, ACCENT, LABEL};

pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    let pane_focused = !matches!(app.focus, Focus::Sessions | Focus::SessionFilter);
    let mut block = Block::bordered()
        .border_style(Style::new().fg(crate::ui::border_color(pane_focused)));
    if pane_focused {
        if let Some(session) = app.selected_session() {
            block = block.title(Span::styled(
                format!(
                    " [{}] {} ",
                    session.client.short_label(),
                    session.display_name()
                ),
                Style::new().fg(ACCENT).bold(),
            ));
        }
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [tabs_area, content] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);

    frame.render_widget(tab_bar(app, tabs_area.width), tabs_area);

    let Some(session) = app.selected_session() else {
        frame.render_widget(
            Paragraph::new(Span::styled("Nothing selected.", Style::new().fg(LABEL))),
            content,
        );
        return;
    };

    match app.tab {
        Tab::Detail => draw_detail(frame, app, session, content),
        Tab::Activity => super::activity::draw(frame, app, session, content),
        Tab::Agents => draw_agents(frame, app, session, content),
    }
}

/// The tab bar, shortened until it fits.
fn tab_bar(app: &App, width: u16) -> Tabs<'static> {
    // Numbers and wide dividers, then less.
    let styles: [(bool, bool, &str); 4] = [
        (true, true, " │ "),
        (false, true, " │ "),
        (false, true, "│"),
        (true, false, "│"),
    ];
    let mut chosen = styles[styles.len() - 1];
    for style in styles {
        let (numbered, named, divider) = style;
        let used: usize = Tab::ALL
            .iter()
            .enumerate()
            .map(|(i, tab)| tab_title(i, *tab, numbered, named).width() + 2)
            .sum::<usize>()
            + divider.chars().count() * (Tab::ALL.len() - 1);
        if used <= width as usize {
            chosen = style;
            break;
        }
    }
    let (numbered, named, divider) = chosen;
    let titles: Vec<Line> = Tab::ALL
        .iter()
        .enumerate()
        .map(|(i, tab)| tab_title(i, *tab, numbered, named))
        .collect();
    Tabs::new(titles)
        .select(app.tab.index())
        .highlight_style(Style::new().fg(ACCENT).bold())
        .divider(Span::styled(divider, Style::new().fg(LABEL)))
}

fn tab_title(index: usize, tab: Tab, numbered: bool, named: bool) -> Line<'static> {
    let mut spans = Vec::new();
    if numbered {
        let gap = if named { " " } else { "" };
        spans.push(Span::styled(format!("{}{gap}", index + 1), Style::new().fg(LABEL)));
    }
    if named {
        spans.push(Span::raw(tab.title()));
    }
    Line::from(spans)
}

fn draw_detail(frame: &mut Frame, app: &App, session: &Session, area: Rect) {
    let mut lines = heading_lines(session);
    lines.insert(1, context_line(app, session, area.width));
    lines.extend(location_lines(session));
    lines.extend(runtime_lines(session));
    lines.extend(usage_lines(app, session, area.width));
    lines.extend(problem_lines(&session.detail));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

/// Name, status, and how long the status has held.
fn heading_lines(session: &Session) -> Vec<Line<'static>> {
    vec![
        Line::from(vec![
            Span::styled(
                format!("{}  ", session.client.label()),
                Style::new().fg(ACCENT).bold(),
            ),
            Span::styled(session.display_name(), Style::new().fg(ACCENT).bold()),
            Span::styled(
                format!(
                    "  {} {}",
                    session.status.glyph(),
                    session.status.description()
                ),
                // The waiting state is the reason to open this pane at all, so it
                // is coloured rather than left in label grey.
                if session.status == Status::Waiting {
                    Style::new().fg(status_color(session.status)).bold()
                } else {
                    Style::new().fg(LABEL)
                },
            ),
            Span::styled(
                session
                    .status_age_secs(App::now_ms())
                    .map(|s| format!(" for {}", duration_short(s)))
                    .unwrap_or_default(),
                Style::new().fg(LABEL),
            ),
        ]),
        Line::raw(""),
    ]
}

/// Where the session works and what it is working on.
fn location_lines(session: &Session) -> Vec<Line<'static>> {
    let detail = &session.detail;
    let mut lines = Vec::new();

    // The heading shows the title; keep the client's name.
    if !session.name.is_empty() && session.name != session.display_name() {
        lines.push(label_value("name", session.name.clone()));
    }
    lines.push(label_value(
        "cwd",
        session.cwd.to_string_lossy().to_string(),
    ));
    lines.push(label_value(
        "branch",
        detail.git_branch.clone().unwrap_or_else(|| "—".into()),
    ));

    if let Some(worktree) = &detail.worktree {
        lines.push(label_value(
            "worktree",
            format!("{} (from {})", worktree.name, worktree.original_branch),
        ));
        lines.push(label_value("wt branch", worktree.branch.clone()));
        lines.push(label_value("wt path", worktree.path.clone()));
    }
    if let Some(pr) = &detail.pull_request {
        lines.push(label_value(
            "pr",
            format!("#{} {}", pr.number, pr.repository),
        ));
        lines.push(label_value("pr url", pr.url.clone()));
    }

    lines.push(label_value(
        "model",
        detail.model.clone().unwrap_or_else(|| "—".into()),
    ));
    lines.push(label_value(
        "mode",
        format!(
            "{} · perms {}",
            detail.mode.clone().unwrap_or_else(|| "—".into()),
            detail.permission_mode.clone().unwrap_or_else(|| "—".into()),
        ),
    ));
    if let Some(effort) = &detail.effort {
        lines.push(label_value("effort", effort.clone()));
    }
    lines
}

/// How long it has run, and what it costs to run.
fn runtime_lines(session: &Session) -> Vec<Line<'static>> {
    let detail = &session.detail;
    let mut lines = vec![Line::raw("")];
    if session.status != Status::Closed {
        lines.push(label_value(
            "uptime",
            duration_short(session.uptime_secs(App::now_ms())),
        ));
    }
    lines.push(label_value(
        "last write",
        detail
            .transcript_age_secs
            .map(|s| format!("{} ago", duration_short(s)))
            .unwrap_or_else(|| "—".into()),
    ));

    if let Some(proc) = &session.proc {
        lines.push(label_value(
            "process",
            format!(
                "pid {} · cpu {:.1}% · rss {} MiB",
                session.pid,
                proc.cpu_percent,
                proc.rss_kib / 1024
            ),
        ));
    }
    if !session.version.is_empty() || !session.kind.is_empty() || !session.entrypoint.is_empty() {
        lines.push(label_value(
            "client",
            format!(
                "v{} · {} · {}",
                session.version, session.kind, session.entrypoint
            ),
        ));
    }
    lines.push(label_value(
        "agents",
        format!("{} spawned", detail.subagents.len()),
    ));
    lines
}

/// Says so when the transcript could not be read, rather than showing a pane
/// that looks merely empty.
fn problem_lines(detail: &crate::model::Detail) -> Vec<Line<'static>> {
    if let Some(error) = &detail.read_error {
        return vec![
            Line::raw(""),
            Line::from(Span::styled(
                format!("transcript unreadable: {error}"),
                Style::new().fg(Color::Red),
            )),
        ];
    }
    if detail.transcript.is_none() {
        return vec![
            Line::raw(""),
            Line::from(Span::styled(
                "no transcript found for this session",
                Style::new().fg(Color::Yellow),
            )),
        ];
    }
    Vec::new()
}

/// Context use as one line: counts, a bar, the percent.
fn context_line(app: &App, session: &Session, width: u16) -> Line<'static> {
    let used = session
        .detail
        .usage
        .as_ref()
        .map(|u| u.total())
        .unwrap_or(0);
    let (limit, source) = session.context_limit(app.limits);
    let ratio = session.context_ratio(app.limits);
    let color = context_color(ratio);

    // The `~` means nobody said what the window is, so 200k is the fallback.
    let counts = format!(
        "{} / {}{}",
        tokens_short(used),
        tokens_short(limit),
        if source.is_guess() { "~" } else { "" }
    );
    let percent = format!(" {:>3.0}%", ratio * 100.0);
    let fixed = 12 + counts.chars().count() + 2 + percent.len();
    let cells = (width as usize).saturating_sub(fixed).min(30);

    let mut spans = vec![
        Span::styled(format!("{:<12}", "context"), Style::new().fg(LABEL)),
        Span::styled(counts, Style::new().fg(color)),
    ];
    if cells > 0 {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(bar(ratio, cells), Style::new().fg(color)));
    }
    spans.push(Span::styled(percent, Style::new().fg(color)));
    Line::from(spans)
}

fn draw_agents(frame: &mut Frame, app: &App, session: &Session, area: Rect) {
    let agents = &session.detail.subagents;
    if agents.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "This session has spawned no subagents.",
                Style::new().fg(LABEL),
            )),
            area,
        );
        return;
    }

    // Pinned, like the Activity readout.
    let [status, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    let focused = app.focus != Focus::Sessions;
    let mut spans = vec![
        Span::styled("agents", Style::new().fg(ACCENT).bold()),
        Span::styled(
            if focused {
                format!("  {} of {}", app.agent_cursor + 1, agents.len())
            } else {
                format!("  {}", agents.len())
            },
            Style::new().fg(LABEL),
        ),
    ];
    if !focused {
        spans.push(Span::styled(
            "  enter to browse",
            Style::new().fg(Color::Gray),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), status);

    // One row per screen row, so scroll is exact.
    let width = body.width as usize;
    let height = body.height as usize;
    let mut rows: Vec<(Line, Option<usize>)> = Vec::new();
    for (index, agent) in agents.iter().enumerate() {
        rows.push((
            Line::from(vec![
                Span::styled(agent.name.clone(), Style::new().bold()),
                Span::styled(format!("  {}", agent.agent_type), Style::new().fg(ACCENT)),
                Span::styled(
                    format!("  depth {}", agent.spawn_depth),
                    Style::new().fg(LABEL),
                ),
            ]),
            Some(index),
        ));
        // The description says what the agent does.
        if !agent.description.is_empty() {
            rows.push((
                Line::from(Span::styled(
                    format!("  {}", clip(&agent.description, width.saturating_sub(2))),
                    Style::new().fg(Color::Gray),
                )),
                Some(index),
            ));
        }
        rows.push((
            Line::from(Span::styled(
                format!(
                    "  {} KiB · idle {}",
                    agent.bytes / 1024,
                    agent
                        .age_secs
                        .map(duration_short)
                        .unwrap_or_else(|| "—".into())
                ),
                Style::new().fg(LABEL),
            )),
            Some(index),
        ));
        rows.push((Line::raw(""), None));
    }

    // Keep the cursor row in the middle.
    let anchor = focused
        .then(|| rows.iter().position(|(_, a)| *a == Some(app.agent_cursor)))
        .flatten();
    let offset = anchor
        .map(|row| row.saturating_sub(height / 2))
        .unwrap_or(0)
        .min(rows.len().saturating_sub(height));

    let visible: Vec<Line> = rows
        .into_iter()
        .skip(offset)
        .take(height)
        .map(|(line, agent)| {
            if focused && agent == Some(app.agent_cursor) {
                highlight(line, width)
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(visible), body);
}

/// Token usage breakdown with horizontal bars like the context bar, plus tail totals.
fn usage_lines(app: &App, session: &Session, width: u16) -> Vec<Line<'static>> {
    let detail = &session.detail;
    let mut lines = vec![
        Line::raw(""),
        Line::from(Span::styled("usage", Style::new().fg(ACCENT).bold())),
    ];

    match &detail.usage {
        Some(usage) => {
            let total = usage.total();
            let (limit, _) = session.context_limit(app.limits);
            lines.push(usage_bar_line(
                "cache read",
                usage.cache_read,
                total,
                Color::Cyan,
                width,
            ));
            lines.push(usage_bar_line(
                "cache write",
                usage.cache_creation,
                total,
                Color::Yellow,
                width,
            ));
            lines.push(usage_bar_line(
                "input",
                usage.input,
                total,
                Color::Blue,
                width,
            ));
            lines.push(usage_bar_line(
                "output",
                usage.output,
                total,
                Color::Magenta,
                width,
            ));
            let peak_ratio = if limit == 0 {
                0.0
            } else {
                detail.usage_peak as f64 / limit as f64
            };
            lines.push(usage_bar_line(
                "peak",
                detail.usage_peak,
                limit,
                context_color(peak_ratio),
                width,
            ));
        }
        None => lines.push(Line::from(Span::styled(
            "no usage recorded yet",
            Style::new().fg(LABEL),
        ))),
    }

    let totals = &detail.totals;
    let mut tail_parts = vec![
        format!("{} asst · {} user", totals.assistant_messages, totals.user_messages),
        format!("{} out", tokens_short(totals.output_tokens)),
    ];
    if totals.thinking_tokens > 0 {
        tail_parts.push(format!("{} think", tokens_short(totals.thinking_tokens)));
    }
    if totals.cache_creation_tokens > 0 {
        tail_parts.push(format!("{} cache w", tokens_short(totals.cache_creation_tokens)));
    }
    if totals.web_searches > 0 {
        tail_parts.push(format!("{} web", totals.web_searches));
    }
    lines.push(label_value("recent", tail_parts.join(" · ")));
    if let Some(tier) = &detail.service_tier {
        lines.push(label_value("tier", tier.clone()));
    }
    lines
}

/// One usage row: label, right-aligned token count, bar, and percentage.
fn usage_bar_line(
    label: &'static str,
    value: u64,
    denom: u64,
    color: Color,
    width: u16,
) -> Line<'static> {
    let ratio = if denom == 0 {
        0.0
    } else {
        (value as f64 / denom as f64).clamp(0.0, 1.0)
    };
    let count = format!("{:>6}", tokens_short(value));
    let percent = format!(" {:>3.0}%", ratio * 100.0);
    let fixed = 12 + count.chars().count() + 2 + percent.len();
    let cells = (width as usize).saturating_sub(fixed).min(30);

    let mut spans = vec![
        Span::styled(format!("{label:<12}"), Style::new().fg(LABEL)),
        Span::styled(count, Style::new().fg(color)),
    ];
    if cells > 0 {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(bar(ratio, cells), Style::new().fg(color)));
    }
    spans.push(Span::styled(percent, Style::new().fg(color)));
    Line::from(spans)
}
