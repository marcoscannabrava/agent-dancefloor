//! The Activity pane: a waterfall-inspired view of turns and tool calls.
//!
//! Turns appear newest first so live work stays at the top, while steps inside
//! each turn read chronologically top-to-bottom. Tool results are paired onto
//! their calls (with ✓ / ✗ / … status and duration) and shown in full in the
//! preview or popup. Thinking is hidden by default and toggled with `t`; turns
//! fold and unfold with `space`.
//!
//! Rows are built at a fixed width and never wrapped by the widget. That is what
//! makes scrolling exact: one row of content is one row of screen, so the offset
//! that shows the cursor can be computed rather than guessed.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{App, Focus, TurnGroup};
use crate::filter::type_names;
use crate::model::{duration_ms_short, one_line, Session, Trace, TraceKind};
use crate::ui::{bar, ACCENT, LABEL, SELECTED_BG};

const MINI_BAR_CELLS: usize = 6;
const BAR_MIN_WIDTH: usize = 76;
const DUR_MIN_WIDTH: usize = 52;

/// One built row, and the visible-trace index it points at when selectable.
struct Row {
    line: Line<'static>,
    trace_index: Option<usize>,
}

impl Row {
    fn plain(line: Line<'static>) -> Self {
        Row {
            line,
            trace_index: None,
        }
    }
}

pub fn draw(frame: &mut Frame, app: &App, session: &Session, area: Rect) {
    let activity = &session.detail.activity;
    if activity.trace.is_empty() {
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

    let [status, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    frame.render_widget(Paragraph::new(status_line(app)), status);

    let width = body.width as usize;
    let height = body.height as usize;
    let rows = build_rows(app, width);

    // Keep the selected row centered as the user scrolls.
    let focused = !matches!(app.focus, Focus::Sessions | Focus::SessionFilter);
    let anchor = focused
        .then(|| {
            rows.iter()
                .position(|row| row.trace_index == Some(app.trace_cursor))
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
            if focused && row.trace_index == Some(app.trace_cursor) {
                highlight(row.line, width)
            } else {
                row.line
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(visible), body);
}

/// Pinned summary bar: turn/call/error counts, cursor position, or active filter.
fn status_line(app: &App) -> Line<'static> {
    let in_list = matches!(app.focus, Focus::Sessions | Focus::SessionFilter);
    let filtered = app.is_filtering_activity();

    let mut spans = vec![Span::styled("activity", Style::new().fg(ACCENT).bold())];

    if filtered {
        let total = app.all_trace().len();
        let shown = app.visible_trace().len();
        let count = if shown == 0 {
            format!("  0 of {total}")
        } else if in_list {
            format!("  {shown} of {total}")
        } else {
            format!("  {} of {shown} ({total})", app.trace_cursor + 1)
        };
        spans.push(Span::styled(count, Style::new().fg(LABEL)));
        spans.push(Span::styled(
            format!("  /{}", app.trace_filter),
            Style::new().fg(Color::Yellow),
        ));
        if app.focus == Focus::Filter {
            spans.push(Span::styled("▏", Style::new().fg(Color::Yellow)));
        }
        return Line::from(spans);
    }

    let turns = app.activity_turns();
    let named_turns = turns.iter().filter(|t| t.prompt.is_some()).count();
    let total_calls: usize = turns.iter().map(|t| t.tool_calls).sum();
    let total_errors: usize = turns.iter().map(|t| t.errors).sum();
    let visible_len = app.visible_trace().len();

    if !in_list && visible_len > 0 {
        spans.push(Span::styled(
            format!("  {} of {visible_len}", app.trace_cursor + 1),
            Style::new().fg(LABEL),
        ));
    }

    let mut stats = Vec::new();
    if named_turns > 0 {
        stats.push(format!(
            "{named_turns} turn{}",
            if named_turns == 1 { "" } else { "s" }
        ));
    }
    if total_calls > 0 {
        stats.push(format!(
            "{total_calls} call{}",
            if total_calls == 1 { "" } else { "s" }
        ));
    } else if named_turns == 0 {
        stats.push(format!(
            "{visible_len} item{}",
            if visible_len == 1 { "" } else { "s" }
        ));
    }
    if !stats.is_empty() {
        spans.push(Span::styled(
            format!("  {}", stats.join(" · ")),
            Style::new().fg(LABEL),
        ));
    }
    if total_errors > 0 {
        spans.push(Span::styled(
            format!("  {total_errors}✗"),
            Style::new().fg(Color::Red).bold(),
        ));
    }
    if app.show_thinking {
        spans.push(Span::styled("  thinking", Style::new().fg(Color::Magenta)));
    }

    if in_list {
        spans.push(Span::styled(
            "  enter to browse",
            Style::new().fg(Color::Gray),
        ));
    } else if app.focus == Focus::Pane {
        spans.push(Span::styled(
            "  / filter · t thinking · space fold",
            Style::new().fg(LABEL),
        ));
    }
    Line::from(spans)
}

fn build_rows(app: &App, width: usize) -> Vec<Row> {
    if app.is_filtering_activity() {
        let mut rows = type_rows(app, width);
        for (index, trace) in app.visible_trace().into_iter().enumerate() {
            rows.push(Row {
                line: step_line(trace, "", 0, width),
                trace_index: Some(index),
            });
        }
        return rows;
    }

    let turns = app.activity_turns();
    let mut rows = Vec::new();
    let mut trace_index = 0usize;

    for (turn_pos, turn) in turns.iter().enumerate() {
        let collapsed = app.collapsed_turns.contains(&turn.number);
        if let Some(prompt) = turn.prompt {
            rows.push(Row {
                line: turn_header_line(turn, prompt, collapsed, width),
                trace_index: Some(trace_index),
            });
            trace_index += 1;
        }
        if !collapsed {
            let step_count = turn.steps.len();
            for (step_pos, step) in turn.steps.iter().enumerate() {
                let guide = if turn.prompt.is_some() {
                    if step_pos + 1 == step_count {
                        "└ "
                    } else {
                        "│ "
                    }
                } else {
                    ""
                };
                rows.push(Row {
                    line: step_line(step, guide, turn.max_step_ms, width),
                    trace_index: Some(trace_index),
                });
                trace_index += 1;
            }
        }
        if !collapsed && turn.prompt.is_some() && turn_pos + 1 < turns.len() {
            rows.push(Row::plain(Line::raw("")));
        }
    }

    if rows.is_empty() {
        rows.push(Row::plain(Line::from(Span::styled(
            "Only thinking recorded so far — press t to show.",
            Style::new().fg(LABEL),
        ))));
    }
    rows
}

/// One-line Turn header: chevron, turn badge, 1-line prompt, right-aligned counts & duration.
fn turn_header_line(
    turn: &TurnGroup<'_>,
    prompt: &Trace,
    collapsed: bool,
    width: usize,
) -> Line<'static> {
    let chevron = if collapsed { "▸ " } else { "▾ " };
    let badge = format!("T{} ", turn.number);

    // Build right-side metadata badges when width allows.
    let mut right_spans: Vec<Span<'static>> = Vec::new();
    let mut right_width = 0usize;
    if width >= 44 {
        if turn.tool_calls > 0 {
            let calls = format!(
                " {} call{}",
                turn.tool_calls,
                if turn.tool_calls == 1 { "" } else { "s" }
            );
            right_width += calls.chars().count();
            right_spans.push(Span::styled(calls, Style::new().fg(LABEL)));
        }
        if turn.errors > 0 {
            let errs = format!(" {}✗", turn.errors);
            right_width += errs.chars().count();
            right_spans.push(Span::styled(errs, Style::new().fg(Color::Red).bold()));
        }
        if let Some(ms) = turn.duration_ms {
            let dur = format!(" {:>6}", duration_ms_short(ms));
            right_width += dur.chars().count();
            right_spans.push(Span::styled(dur, Style::new().fg(LABEL)));
        }
    }

    let left_fixed = chevron.chars().count() + badge.chars().count() + 1;
    let prompt_room = width
        .saturating_sub(left_fixed)
        .saturating_sub(if right_width > 0 { right_width + 1 } else { 0 });
    let prompt_text = clip(&one_line(&prompt.text), prompt_room);
    let prompt_len = prompt_text.chars().count();

    let mut spans = vec![
        Span::styled(chevron, Style::new().fg(ACCENT)),
        Span::styled(badge, Style::new().fg(ACCENT).bold()),
        Span::raw(" "),
        Span::styled(prompt_text, Style::new().bold()),
    ];

    if right_width > 0 {
        let used = left_fixed + prompt_len;
        let pad = width.saturating_sub(used + right_width).max(1);
        spans.push(Span::raw(" ".repeat(pad)));
        spans.extend(right_spans);
    }

    Line::from(spans)
}

/// One waterfall step row: tree guide, icon, label, summary/target, status, duration, mini bar.
fn step_line(call: &Trace, guide: &str, max_step_ms: u64, width: usize) -> Line<'static> {
    let (icon, icon_color, label, label_style, text_style) = match call.kind {
        TraceKind::Tool => {
            let (icon, color) = tool_icon(&call.name);
            let name_color = if call.is_error {
                Color::Red
            } else {
                color
            };
            (
                icon,
                name_color,
                call.name.clone(),
                Style::new().fg(name_color).bold(),
                Style::new().fg(Color::Gray),
            )
        }
        TraceKind::Prompt => (
            "▸",
            ACCENT,
            "prompt".into(),
            Style::new().fg(ACCENT).bold(),
            Style::new().fg(ACCENT),
        ),
        TraceKind::Reply => (
            "◆",
            Color::White,
            "Reply".into(),
            Style::new().bold(),
            Style::new(),
        ),
        TraceKind::Thinking => (
            "·",
            LABEL,
            "Thinking".into(),
            Style::new().fg(LABEL).italic(),
            Style::new().fg(LABEL).italic(),
        ),
        TraceKind::Result => (
            "↳",
            if call.is_error { Color::Red } else { LABEL },
            "result".into(),
            Style::new().fg(if call.is_error { Color::Red } else { LABEL }),
            Style::new().fg(LABEL),
        ),
    };

    // Right-side columns: status glyph + optional duration + optional mini waterfall bar.
    let mut right_spans: Vec<Span<'static>> = Vec::new();
    let mut right_width = 0usize;

    if call.kind == TraceKind::Tool {
        let (glyph, color) = if call.is_error {
            ("✗", Color::Red)
        } else if call.pending {
            ("…", Color::Yellow)
        } else if call.duration_ms.is_some() || !call.result_text.is_empty() {
            ("✓", Color::Green)
        } else {
            ("", LABEL)
        };
        if !glyph.is_empty() {
            right_spans.push(Span::styled(format!(" {glyph}"), Style::new().fg(color).bold()));
            right_width += 2;
        }
    }

    if width >= DUR_MIN_WIDTH {
        if let Some(ms) = call.duration_ms {
            let dur = format!(" {:>6}", duration_ms_short(ms));
            right_width += dur.chars().count();
            let dur_color = if call.is_error { Color::Red } else { LABEL };
            right_spans.push(Span::styled(dur, Style::new().fg(dur_color)));

            if width >= BAR_MIN_WIDTH && max_step_ms > 0 {
                let ratio = (ms as f64 / max_step_ms as f64).clamp(0.0, 1.0);
                let bar_color = if call.is_error {
                    Color::Red
                } else {
                    Color::Yellow
                };
                right_spans.push(Span::raw(" "));
                right_spans.push(Span::styled(
                    bar(ratio, MINI_BAR_CELLS),
                    Style::new().fg(bar_color),
                ));
                right_width += 1 + MINI_BAR_CELLS;
            }
        }
    }

    let label_col = format!("{label:<10} ");
    let prefix_width = guide.chars().count() + 2 + label_col.chars().count();
    let room = width
        .saturating_sub(prefix_width)
        .saturating_sub(if right_width > 0 { right_width + 1 } else { 0 });

    let mut spans = Vec::new();
    if !guide.is_empty() {
        spans.push(Span::styled(guide.to_string(), Style::new().fg(LABEL)));
    }
    spans.push(Span::styled(format!("{icon} "), Style::new().fg(icon_color)));
    spans.push(Span::styled(label_col, label_style));

    let mut content_used = 0usize;
    let summary = clip(&one_line(&call.summary), room);
    let mut left = room;
    if !summary.is_empty() {
        let len = summary.chars().count();
        content_used += len;
        left = left.saturating_sub(len + 3);
        spans.push(Span::raw(summary));
        if !call.text.is_empty() && left > 2 {
            spans.push(Span::styled(" · ", Style::new().fg(LABEL)));
            content_used += 3;
        }
    }
    if !call.text.is_empty() && left > 2 {
        let clipped = clip(&one_line(&call.text), left);
        content_used += clipped.chars().count();
        spans.push(Span::styled(clipped, text_style));
    }

    if right_width > 0 {
        let used = prefix_width + content_used;
        let pad = width.saturating_sub(used + right_width).max(1);
        spans.push(Span::raw(" ".repeat(pad)));
        spans.extend(right_spans);
    }

    Line::from(spans)
}

/// Tool icon & color matching the HTML explorer waterfall palette.
fn tool_icon(name: &str) -> (&'static str, Color) {
    match name.to_lowercase().as_str() {
        "bash" | "exec" | "shell" | "run_command" => ("$", Color::Yellow),
        "edit" | "write" | "multiedit" | "notebookedit" | "write_file" | "edit_file" => {
            ("✎", Color::Cyan)
        }
        "read" | "read_file" => ("◱", Color::Blue),
        "grep" | "glob" | "search" => ("⌕", Color::Magenta),
        "agent" | "task" => ("◈", Color::Green),
        "todowrite" | "taskcreate" | "taskupdate" => ("☑", Color::Cyan),
        "webfetch" | "websearch" => ("◍", Color::Blue),
        _ => ("⚙", Color::Yellow),
    }
}

/// Example queries for the filter.
const FILTER_GUIDE: [(&str, &str); 4] = [
    ("type:bash", "only Bash calls"),
    ("type:error", "only failed calls"),
    ("cargo test", "traces with these words"),
    ("type:bash cargo", "Bash calls with cargo"),
];

/// While typing, list the types to use.
fn type_rows(app: &App, width: usize) -> Vec<Row> {
    let mut rows = Vec::new();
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

/// The popup and preview title: kind, tool name, status, and duration.
fn trace_title(call: &Trace) -> String {
    match call.kind {
        TraceKind::Tool => {
            let mut parts = vec![format!("tool · {}", call.name)];
            if call.is_error {
                parts.push("✗ error".into());
            } else if call.pending {
                parts.push("… running".into());
            } else if call.duration_ms.is_some() || !call.result_text.is_empty() {
                parts.push("✓".into());
            }
            if let Some(ms) = call.duration_ms {
                parts.push(duration_ms_short(ms));
            }
            format!(" {} ", parts.join(" · "))
        }
        TraceKind::Prompt => " prompt ".into(),
        kind => format!(" {} ", kind.label()),
    }
}

/// Lines holding the full text of one trace (including paired tool output).
fn trace_body(call: &Trace) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if !call.summary.is_empty() {
        lines.push(Line::raw(call.summary.clone()));
        lines.push(Line::raw(""));
    }
    if call.text.is_empty() && call.result_text.is_empty() {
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
    if !call.result_text.is_empty() {
        if !lines.is_empty() {
            lines.push(Line::raw(""));
        }
        let (heading, color) = if call.is_error {
            ("error", Color::Red)
        } else {
            ("result", ACCENT)
        };
        lines.push(Line::from(Span::styled(
            heading,
            Style::new().fg(color).bold(),
        )));
        let result_style = if call.is_error {
            Style::new().fg(Color::Red)
        } else {
            Style::new().fg(LABEL)
        };
        lines.extend(
            call.result_text
                .lines()
                .map(|line| Line::from(Span::styled(line.to_string(), result_style))),
        );
    }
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
                    .border_style(Style::new().fg(if call.is_error { Color::Red } else { LABEL })),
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

/// The whole text of the trace the cursor is on.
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
                    .border_style(Style::new().fg(if call.is_error { Color::Red } else { ACCENT })),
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
