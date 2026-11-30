//! The Activity pane: what the session is doing, newest first.
//!
//! The recap leads because one sentence of prose beats a hundred tool names when
//! you are scanning a fleet. Under it sit the files the session changed, then
//! every trace in the tail: prompts, thinking, replies, tool calls, and
//! results. The pane scrolls, so nothing is cut for length.
//!
//! Rows are built at a fixed width and never wrapped by the widget. That is what
//! makes scrolling exact: one row of content is one row of screen, so the offset
//! that shows the cursor can be computed rather than guessed.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{App, Focus};
use crate::filter::type_names;
use crate::model::{duration_short, one_line, Activity, Session, Trace, TraceKind};
use crate::ui::{label_value, ACCENT, LABEL, SELECTED_BG};

/// Two spaces of indent, the label column, and the space after it.
const ROW_INDENT: usize = 15;

/// One built row, and the tool it points at when it points at one.
struct Row {
    line: Line<'static>,
    tool: Option<usize>,
}

impl Row {
    fn plain(line: Line<'static>) -> Self {
        Row { line, tool: None }
    }
}

pub fn draw(frame: &mut Frame, app: &App, session: &Session, area: Rect) {
    let activity = &session.detail.activity;
    if activity.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "Nothing recorded in the transcript tail yet.",
                Style::new().fg(LABEL),
            ))
            .wrap(Wrap { trim: false }),
            area,
        );
        return;
    }

    // The position readout is pinned. Letting it scroll with the list would
    // take away the one thing that says where in the list you are.
    let [status, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    if !activity.trace.is_empty() {
        frame.render_widget(Paragraph::new(status_line(app, activity)), status);
    }

    let width = body.width as usize;
    let height = body.height as usize;
    let rows = build_rows(app, session, width);

    // The cursor rides the middle of the pane, so the same key moves the same
    // distance whether the list is at its start, its end, or anywhere between.
    let focused = !matches!(app.focus, Focus::Sessions | Focus::SessionFilter);
    let anchor = focused
        .then(|| {
            rows.iter()
                .position(|row| row.tool == Some(app.trace_cursor))
        })
        .flatten();
    let offset = anchor
        .map(|row| row.saturating_sub(height / 2))
        .unwrap_or(0)
        .min(rows.len().saturating_sub(height));

    let visible: Vec<Line> = rows
        .into_iter()
        .skip(offset)
        .take(height)
        .map(|row| {
            if focused && row.tool == Some(app.trace_cursor) {
                highlight(row.line, width)
            } else {
                row.line
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(visible), body);
}

/// Where the cursor is in the list, or how long the list is when nothing is
/// browsing it yet. The filter query follows.
fn status_line(app: &App, activity: &Activity) -> Line<'static> {
    let total = activity.trace.len();
    let shown = app.visible_trace().len();
    let filtered = !app.trace_filter.is_empty();
    let in_list = matches!(app.focus, Focus::Sessions | Focus::SessionFilter);
    let count = match (in_list, filtered) {
        (true, false) => format!("  {total}"),
        (true, true) => format!("  {shown} of {total}"),
        (false, _) if shown == 0 => format!("  0 of {total}"),
        (false, false) => format!("  {} of {total}", app.trace_cursor + 1),
        (false, true) => format!("  {} of {shown} ({total})", app.trace_cursor + 1),
    };
    let mut spans = vec![
        Span::styled("trace", Style::new().fg(ACCENT).bold()),
        Span::styled(count, Style::new().fg(LABEL)),
    ];
    if app.focus == Focus::Filter {
        spans.push(Span::styled(
            format!("  /{}", app.trace_filter),
            Style::new().fg(Color::Yellow),
        ));
        spans.push(Span::styled("▏", Style::new().fg(Color::Yellow)));
    } else if filtered {
        spans.push(Span::styled(
            format!("  /{}", app.trace_filter),
            Style::new().fg(Color::Yellow),
        ));
    } else if in_list {
        spans.push(Span::styled(
            "  enter to browse",
            Style::new().fg(Color::Gray),
        ));
    } else if app.focus == Focus::Pane {
        spans.push(Span::styled("  / to filter", Style::new().fg(Color::Gray)));
    }
    Line::from(spans)
}

fn build_rows(app: &App, session: &Session, width: usize) -> Vec<Row> {
    let activity = &session.detail.activity;
    let room = width.saturating_sub(ROW_INDENT);

    // Filtering hides the header rows.
    if app.focus == Focus::Filter || !app.trace_filter.is_empty() {
        let mut rows = type_rows(app, width);
        rows.extend(trace_rows(&app.visible_trace(), room));
        return rows;
    }
    let mut rows = recap_rows(activity, width);
    rows.extend(turn_rows(activity));
    rows.extend(file_rows(session, width));
    rows.extend(trace_rows(&app.visible_trace(), room));
    rows
}

/// Example queries for the filter.
const FILTER_GUIDE: [(&str, &str); 3] = [
    ("type:bash", "only Bash calls"),
    ("cargo test", "traces with these words"),
    ("type:bash cargo", "Bash calls with cargo"),
];

/// While typing, list the types to use.
fn type_rows(app: &App, width: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    // An empty query shows how to filter.
    if app.focus == Focus::Filter && app.trace_filter.is_empty() {
        for (query, meaning) in FILTER_GUIDE {
            rows.push(Row::plain(Line::from(vec![
                Span::styled(format!("{query:<16}"), Style::new().fg(Color::Yellow)),
                Span::styled(meaning, Style::new().fg(LABEL)),
            ])));
        }
        rows.push(Row::plain(Line::raw("")));
    }
    if app.focus == Focus::Filter {
        let names = type_names(app.all_trace()).join(" ");
        for text in wrap(&format!("type: {names}"), width) {
            rows.push(Row::plain(Line::from(Span::styled(
                text,
                Style::new().fg(LABEL),
            ))));
        }
    }
    if app.visible_trace().is_empty() {
        rows.push(Row::plain(Line::from(Span::styled(
            "No trace matches the filter.",
            Style::new().fg(LABEL),
        ))));
    }
    if !rows.is_empty() {
        rows.push(Row::plain(Line::raw("")));
    }
    rows
}

fn recap_rows(activity: &Activity, width: usize) -> Vec<Row> {
    let Some(recap) = &activity.recap else {
        return Vec::new();
    };
    let mut rows: Vec<Row> = wrap(recap, width)
        .into_iter()
        .map(|text| Row::plain(Line::raw(text)))
        .collect();
    rows.push(Row::plain(Line::raw("")));
    rows
}

/// Who is steering, and how long the turn before this one took.
fn turn_rows(activity: &Activity) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(driver) = &activity.driver {
        rows.push(Row::plain(label_value("driving", driver.label())));
    }
    if let Some(turn) = &activity.last_turn {
        rows.push(Row::plain(label_value(
            "last turn",
            format!(
                "{} · {} messages",
                duration_short(turn.duration_ms / 1000),
                turn.messages
            ),
        )));
    }
    if !rows.is_empty() {
        rows.push(Row::plain(Line::raw("")));
    }
    rows
}

/// Edited files, shown relative to the session's directory when they sit under
/// it. Plans and scratch files land elsewhere and keep their full path.
fn file_rows(session: &Session, width: usize) -> Vec<Row> {
    let files = &session.detail.activity.files;
    if files.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![Row::plain(heading("files touched", files.len()))];
    for path in files.iter().rev() {
        let shown = path.strip_prefix(&session.cwd).unwrap_or(path);
        rows.push(Row::plain(Line::from(Span::styled(
            format!(
                "  {}",
                clip(&shown.to_string_lossy(), width.saturating_sub(2))
            ),
            Style::new().fg(Color::Gray),
        ))));
    }
    rows.push(Row::plain(Line::raw("")));
    rows
}

/// The list itself carries no heading: the pinned status row above the pane
/// names it, and repeating that would cost a row of the list.
fn trace_rows(trace: &[&Trace], room: usize) -> Vec<Row> {
    trace
        .iter()
        .enumerate()
        .map(|(index, call)| Row {
            line: trace_line(call, room),
            tool: Some(index),
        })
        .collect()
}

/// One row per trace, text flattened to fit.
fn trace_line(call: &Trace, room: usize) -> Line<'static> {
    // The trailing space is not padding: a tool name wider than the column would
    // otherwise run straight into what follows it.
    let (label, label_style, text_style) = match call.kind {
        TraceKind::Tool => (
            call.name.clone(),
            Style::new().bold(),
            Style::new().fg(Color::Gray),
        ),
        TraceKind::Prompt => (
            "you".into(),
            Style::new().fg(ACCENT).bold(),
            Style::new().fg(ACCENT),
        ),
        TraceKind::Thinking => (
            "thinking".into(),
            Style::new().fg(LABEL).italic(),
            Style::new().fg(LABEL).italic(),
        ),
        TraceKind::Reply => ("reply".into(), Style::new().bold(), Style::new()),
        TraceKind::Result => (
            "↳ result".into(),
            Style::new().fg(LABEL),
            Style::new().fg(LABEL),
        ),
    };
    let mut spans = vec![Span::styled(format!("  {label:<12} "), label_style)];

    // A written summary says why a call ran; only the command says what it does.
    let summary = clip(&one_line(&call.summary), room);
    let mut left = room;
    if !summary.is_empty() {
        left = left.saturating_sub(summary.chars().count() + 3);
        spans.push(Span::raw(summary));
        spans.push(Span::styled(" · ", Style::new().fg(LABEL)));
    }
    if !call.text.is_empty() && left > 2 {
        spans.push(Span::styled(clip(&one_line(&call.text), left), text_style));
    }
    Line::from(spans)
}

/// The popup and preview title: the kind, and the tool name.
fn trace_title(call: &Trace) -> String {
    match call.kind {
        TraceKind::Tool => format!(" tool · {} ", call.name),
        kind => format!(" {} ", kind.label()),
    }
}

/// Lines holding the full text of one trace.
fn trace_body(call: &Trace) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if !call.summary.is_empty() {
        lines.push(Line::raw(call.summary.clone()));
        lines.push(Line::raw(""));
    }
    if call.text.is_empty() {
        lines.push(Line::from(Span::styled(
            "This trace has no text.",
            Style::new().fg(LABEL),
        )));
    }
    lines.extend(
        call.text
            .lines()
            .map(|line| Line::from(Span::styled(line.to_string(), Style::new().fg(Color::Gray)))),
    );
    lines
}

/// Full text of the trace under the cursor, docked at the screen bottom.
pub fn draw_preview(frame: &mut Frame, app: &App, area: Rect) {
    let Some(call) = app.selected_trace() else {
        return;
    };
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(trace_body(call))
            .block(
                Block::bordered()
                    .title(trace_title(call))
                    .border_style(Style::new().fg(LABEL)),
            )
            .wrap(Wrap { trim: false }),
        area,
    );
}

/// The rows the preview needs at `width`, borders included.
pub fn preview_height(app: &App, width: u16) -> u16 {
    let Some(call) = app.selected_trace() else {
        return 0;
    };
    let inner = width.saturating_sub(2) as usize;
    let content: usize = trace_body(call)
        .iter()
        .map(|line| wrapped_height(line, inner))
        .sum();
    (content as u16).saturating_add(2)
}

/// The whole text of the trace the cursor is on. The pane has room for a row
/// of it; this has room for the rest.
pub fn draw_trace(frame: &mut Frame, app: &App, area: Rect) {
    let Some(call) = app.selected_trace() else {
        return;
    };

    let mut lines = trace_body(call);
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        app.copy_notice
            .clone()
            .unwrap_or_else(|| {
                format!(
                    "{} of {} · ↑/↓ prev/next · y copy · esc close",
                    app.trace_cursor + 1,
                    app.visible_trace().len()
                )
            }),
        Style::new().fg(LABEL),
    )));

    // Sized to the command it holds. A fixed height leaves a one-line call
    // sitting in an empty box.
    let width = 88.min(area.width.saturating_sub(4));
    let inner = width.saturating_sub(2) as usize;
    let content: usize = lines.iter().map(|line| wrapped_height(line, inner)).sum();
    let height = (content as u16 + 2).min(area.height.saturating_sub(2));
    let popup = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    };

    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines)
            .block(
                Block::bordered()
                    .title(trace_title(call))
                    .border_style(Style::new().fg(ACCENT)),
            )
            .wrap(Wrap { trim: false }),
        popup,
    );
}

/// How many rows a line takes once the popup wraps it.
fn wrapped_height(line: &Line, width: usize) -> usize {
    if width == 0 {
        return 1;
    }
    let length: usize = line.spans.iter().map(|s| s.content.chars().count()).sum();
    length.div_ceil(width).max(1)
}

fn heading(text: &'static str, count: usize) -> Line<'static> {
    Line::from(vec![
        Span::styled(text, Style::new().fg(ACCENT).bold()),
        Span::styled(format!("  {count}"), Style::new().fg(LABEL)),
    ])
}

/// Pad to the full width so the selection reads as a bar rather than as a patch
/// behind the text.
pub(super) fn highlight(line: Line<'static>, width: usize) -> Line<'static> {
    let used: usize = line.spans.iter().map(|s| s.content.chars().count()).sum();
    let mut line = line;
    if used < width {
        line.spans.push(Span::raw(" ".repeat(width - used)));
    }
    line.style(Style::new().bg(SELECTED_BG))
}

/// Greedy word wrap. The pane builds its own rows because a widget that wraps
/// for itself makes the scroll offset unknowable.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    if width < 2 {
        return Vec::new();
    }
    let mut rows = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            rows.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        rows.push(line);
    }
    // A single word longer than the pane survives the loop intact, so every row
    // is cut to width on the way out.
    rows.into_iter().map(|row| clip(&row, width)).collect()
}

/// One row per call, so a target that would wrap is cut instead. A wrapped tool
/// list doubles in height and stops reading as a list.
///
/// A path is identified by its end, so it loses its front; everything else
/// loses its tail.
pub(super) fn clip(text: &str, room: usize) -> String {
    let length = text.chars().count();
    if room < 2 || length <= room {
        return text.to_string();
    }
    if text.starts_with('/') {
        let dropped = length - room + 1;
        return std::iter::once('…')
            .chain(text.chars().skip(dropped))
            .collect();
    }
    text.chars().take(room - 1).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::{clip, wrap};

    #[test]
    fn a_path_keeps_the_end_and_prose_keeps_the_start() {
        assert_eq!(clip("/repo/src/ui/activity.rs", 12), "…activity.rs");
        assert_eq!(clip("run the whole suite", 8), "run the…");
        assert_eq!(clip("short", 12), "short");
    }

    #[test]
    fn wrapping_fills_each_row_and_cuts_an_unbreakable_word() {
        assert_eq!(wrap("one two three four", 9), ["one two", "three", "four"]);
        assert_eq!(wrap(&"x".repeat(20), 6), ["xxxxx…"]);
        assert!(wrap("anything", 1).is_empty());
    }
}
