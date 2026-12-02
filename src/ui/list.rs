//! The session list. One row per live session, ordered by the active sort.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use crate::app::{App, Focus};
use crate::history::ClosedSession;
use crate::model::{duration_short, Limits, Session, Status};
use crate::ui::{bar, border_color, context_color, status_color, ACCENT, LABEL, SELECTED_BG};

const BAR_CELLS: u16 = 6;
const PERCENT_CELLS: u16 = 4;
const AGE_CELLS: u16 = 7;
const DIR_CELLS_MAX: u16 = 14;
/// The status column, wide enough for the two-cell waiting marker.
const STATUS_CELLS: u16 = 2;
/// Status glyph, the four single-column gaps a five-column table inserts, the
/// bar, and the percentage. Whatever is left is split between name and dir.
const FIXED_CELLS: u16 = STATUS_CELLS + 4 + BAR_CELLS + PERCENT_CELLS;
/// Status glyph, three single-column gaps in a four-column table, and age.
const HISTORY_FIXED_CELLS: u16 = STATUS_CELLS + 3 + AGE_CELLS;

pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    if app.history_mode {
        draw_history(frame, app, area);
        return;
    }

    let block = Block::bordered()
        .title(Span::styled(" Sessions ", Style::new().fg(ACCENT)))
        .border_style(Style::new().fg(border_color(app.focus == Focus::Sessions)));

    if app.sessions.is_empty() {
        // Wrapped, because this pane is narrow by design and an unwrapped hint
        // is clipped mid-word at ordinary terminal widths.
        let hint = Paragraph::new(vec![
            Line::raw(""),
            Line::from(Span::styled(
                " No live sessions.",
                Style::new().fg(Color::Yellow),
            )),
            Line::raw(""),
            Line::from(Span::styled(
                " Start Claude Code, Codex, Pi, or Antigravity anywhere and it shows up here.",
                Style::new().fg(LABEL),
            )),
        ])
        .block(block)
        .wrap(Wrap { trim: false });
        frame.render_widget(hint, area);
        return;
    }

    // Widths are computed here rather than left to the table so both text columns
    // can mark their own truncation. The name is the column that identifies the
    // session, so it takes the larger share.
    let flexible = area.width.saturating_sub(2).saturating_sub(FIXED_CELLS);
    let dir_width = DIR_CELLS_MAX.min(flexible / 3);
    let name_width = flexible.saturating_sub(dir_width);

    let rows: Vec<Row> = app
        .sessions
        .iter()
        .map(|session| build_row(session, app.limits, name_width, dir_width))
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(STATUS_CELLS),
            Constraint::Length(name_width),
            Constraint::Length(dir_width),
            Constraint::Length(BAR_CELLS),
            Constraint::Length(PERCENT_CELLS),
        ],
    )
    .block(block)
    .row_highlight_style(Style::new().bg(SELECTED_BG).bold())
    .highlight_symbol("");

    let mut state = TableState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(table, area, &mut state);
}

fn draw_history(frame: &mut Frame, app: &App, area: Rect) {
    let focused = matches!(app.focus, Focus::Sessions | Focus::SessionFilter);
    let visible = app.visible_history();
    let title = if app.history.is_empty() {
        " Past sessions ".to_string()
    } else {
        format!(" Past sessions · {} of {} ", visible.len(), app.history.len())
    };
    let block = Block::bordered()
        .title(Span::styled(title, Style::new().fg(ACCENT)))
        .border_style(Style::new().fg(border_color(focused)));

    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let [filter_area, list_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);

    let filter_line = if app.focus == Focus::SessionFilter {
        Line::from(vec![
            Span::styled(format!("/{}", app.history_filter), Style::new().fg(Color::Yellow)),
            Span::styled("▏", Style::new().fg(Color::Yellow)),
        ])
    } else if !app.history_filter.is_empty() {
        Line::from(vec![
            Span::styled(format!("/{}", app.history_filter), Style::new().fg(Color::Yellow)),
            Span::styled("  esc live", Style::new().fg(LABEL)),
        ])
    } else {
        Line::from(Span::styled("/ to filter · esc live", Style::new().fg(LABEL)))
    };
    frame.render_widget(Paragraph::new(filter_line), filter_area);

    if list_area.height == 0 {
        return;
    }

    if visible.is_empty() {
        let message = if app.history.is_empty() {
            " No closed sessions found."
        } else {
            " No closed session matches."
        };
        let hint = Paragraph::new(vec![
            Line::raw(""),
            Line::from(Span::styled(message, Style::new().fg(LABEL))),
        ])
        .wrap(Wrap { trim: false });
        frame.render_widget(hint, list_area);
        return;
    }

    let flexible = list_area.width.saturating_sub(HISTORY_FIXED_CELLS);
    let dir_width = DIR_CELLS_MAX.min(flexible / 3);
    let name_width = flexible.saturating_sub(dir_width);

    let rows: Vec<Row> = visible
        .iter()
        .map(|session| build_history_row(session, name_width, dir_width))
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(STATUS_CELLS),
            Constraint::Length(name_width),
            Constraint::Length(dir_width),
            Constraint::Length(AGE_CELLS),
        ],
    )
    .row_highlight_style(Style::new().bg(SELECTED_BG).bold())
    .highlight_symbol("");

    let mut state = TableState::default().with_selected(Some(app.history_cursor));
    frame.render_stateful_widget(table, list_area, &mut state);
}

fn build_history_row<'a>(session: &'a ClosedSession, name_width: u16, dir_width: u16) -> Row<'a> {
    let tag = format!("[{}] ", session.client.short_label());
    let age = session
        .age_secs()
        .map(duration_short)
        .unwrap_or_else(|| "—".to_string());

    Row::new(vec![
        Cell::from(Span::styled(
            Status::Closed.glyph(),
            Style::new().fg(status_color(Status::Closed)),
        )),
        Cell::from(Line::from(vec![
            Span::styled(tag.clone(), Style::new().fg(LABEL)),
            Span::raw(elide(
                &session.display_name(),
                (name_width as usize).saturating_sub(tag.chars().count()),
            )),
        ])),
        Cell::from(Span::styled(
            elide(&session.dir_label(), dir_width as usize),
            Style::new().fg(LABEL),
        )),
        Cell::from(Span::styled(
            format!("{age:>width$}", width = AGE_CELLS as usize),
            Style::new().fg(LABEL),
        )),
    ])
}

fn build_row<'a>(session: &'a Session, limits: Limits, name_width: u16, dir_width: u16) -> Row<'a> {
    let ratio = session.context_ratio(limits);
    let color = context_color(ratio);
    let tag = format!("[{}] ", session.client.short_label());

    Row::new(vec![
        Cell::from(Span::styled(
            session.status.glyph(),
            glyph_style(session.status),
        )),
        // The client tag is dim so the name reads first.
        Cell::from(Line::from(vec![
            Span::styled(tag.clone(), Style::new().fg(LABEL)),
            Span::styled(
                elide(
                    &session.display_name(),
                    (name_width as usize).saturating_sub(tag.chars().count()),
                ),
                name_style(session.status),
            ),
        ])),
        Cell::from(Span::styled(
            elide(&session.dir_label(), dir_width as usize),
            Style::new().fg(LABEL),
        )),
        Cell::from(Span::styled(bar(ratio, BAR_CELLS as usize), Style::new().fg(color))),
        Cell::from(Span::styled(
            format!("{:>3.0}%", ratio * 100.0),
            Style::new().fg(color),
        )),
    ])
}

fn name_style(status: Status) -> Style {
    match status {
        // A waiting session is the one the user has to act on, so it is the only
        // row that carries the status colour into the name as well.
        Status::Waiting => Style::new().fg(Color::Yellow).bold(),
        Status::Busy => Style::new().bold(),
        _ => Style::new(),
    }
}

fn glyph_style(status: Status) -> Style {
    let style = Style::new().fg(status_color(status));
    match status {
        Status::Waiting => style.bold(),
        _ => style,
    }
}

/// Shorten to `width`, marking the cut. A silently clipped directory name reads
/// as a different directory, which is the mistake worth spending a character on.
fn elide(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}
