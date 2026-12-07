//! dancefloor — a terminal dashboard for live coding-agent sessions.

use std::time::Duration;

use dancefloor::{app, config, discovery, editor, launcher, model, ui};

use anyhow::{bail, Context, Result};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use app::{App, Focus, Tab};
use model::Limits;

const POLL: Duration = Duration::from_millis(120);
const INTERVAL_SECS_DEFAULT: u64 = 2;
const INTERVAL_SECS_MAX: u64 = 3600;

struct Options {
    interval: Duration,
    limits: Limits,
    once: bool,
}

fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("explore") {
        return explore(std::env::args().skip(2).collect());
    }
    let options = match parse_args()? {
        Some(options) => options,
        // --help printed its text; that is a successful run, not a refusal.
        None => return Ok(()),
    };

    let home = discovery::claude_home().unwrap_or_else(|_| {
        std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default()
            .join(".claude")
    });

    let mut app = App::new(home, options.interval, options.limits);
    app.refresh();

    if options.once {
        print_snapshot(&app);
        return Ok(());
    }

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> Result<()> {
    while !app.should_quit {
        terminal
            .draw(|frame| ui::draw(frame, app))
            .context("draw")?;

        // Poll on a short tick regardless of the refresh interval, so keys stay
        // responsive while data is re-read at its own pace.
        if event::poll(POLL).context("poll input")? {
            if let Event::Key(key) = event::read().context("read input")? {
                if key.kind == KeyEventKind::Press {
                    handle_key(app, key.code, key.modifiers);
                }
            }
        }

        app.poll_summary();
        if let Some(path) = app.pending_browser.take() {
            app.notice = Some(
                editor::open_browser(&path).unwrap_or_else(|| "explorer opened in your browser".into()),
            );
        }

        if let Some(path) = app.pending_open.take() {
            // Hand the terminal to the editor.
            ratatui::restore();
            app.notice = editor::open(&path);
            *terminal = ratatui::init();
            terminal.clear().context("clear")?;
        }

        if let Some(action) = app.pending_session_action.take() {
            match action {
                launcher::SessionAction::Resume {
                    client,
                    session_id,
                    cwd,
                    transcript,
                } => {
                    // Hand the terminal to the agent CLI.
                    ratatui::restore();
                    app.notice = launcher::resume(client, &session_id, &cwd, transcript.as_deref());
                    *terminal = ratatui::init();
                    terminal.clear().context("clear")?;
                    app.refresh();
                }
                launcher::SessionAction::Focus { pid, title, dir } => {
                    app.notice = launcher::focus_window(pid, &title, &dir);
                }
            }
        }

        if app.last_refresh.elapsed() >= app.interval {
            app.refresh();
        }
    }
    Ok(())
}

fn handle_key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    // Help swallows the next keypress so that closing it cannot also act.
    if app.show_help {
        app.show_help = false;
        return;
    }
    app.notice = None;
    if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }

    // An open trace: arrows step to the next one.
    if app.focus == Focus::Trace {
        match code {
            KeyCode::Char('y') => app.copy_trace(),
            KeyCode::Char('O') => app.open_explorer(),
            KeyCode::Char('j') | KeyCode::Down => app.step_trace(1),
            KeyCode::Char('k') | KeyCode::Up => app.step_trace(-1),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => app.close_trace(),
            _ => {}
        }
        return;
    }

    // Typed keys go to the query.
    if app.focus == Focus::Filter {
        match code {
            KeyCode::Enter => app.keep_filter(),
            KeyCode::Esc => app.clear_filter(),
            KeyCode::Backspace => app.filter_pop(),
            KeyCode::Down => app.select_next_trace(),
            KeyCode::Up => app.select_previous_trace(),
            KeyCode::Char('u') if modifiers.contains(KeyModifiers::CONTROL) => {
                app.trace_filter.clear();
                app.trace_cursor = 0;
            }
            KeyCode::Char(letter) if !modifiers.contains(KeyModifiers::CONTROL) => {
                app.filter_push(letter)
            }
            _ => {}
        }
        return;
    }

    // Typed keys go to the Past Sessions query.
    if app.focus == Focus::SessionFilter {
        match code {
            KeyCode::Enter => app.keep_history_filter(),
            KeyCode::Esc => app.exit_history_mode(),
            KeyCode::Backspace => app.history_pop(),
            KeyCode::Down => app.select_next(),
            KeyCode::Up => app.select_previous(),
            KeyCode::Char('n') if modifiers.contains(KeyModifiers::CONTROL) => app.select_next(),
            KeyCode::Char('p') if modifiers.contains(KeyModifiers::CONTROL) => app.select_previous(),
            KeyCode::Char('u') if modifiers.contains(KeyModifiers::CONTROL) => {
                app.history_clear_query();
            }
            KeyCode::Char(letter) if !modifiers.contains(KeyModifiers::CONTROL) => {
                app.history_push(letter)
            }
            _ => {}
        }
        return;
    }

    if app.focus == Focus::Thread {
        match code {
            KeyCode::Char('j') | KeyCode::Down => app.scroll_thread(1),
            KeyCode::Char('k') | KeyCode::Up => app.scroll_thread(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => app.page_thread(1),
            KeyCode::PageUp | KeyCode::Char('b') => app.page_thread(-1),
            KeyCode::Char('g') | KeyCode::Home => app.thread_home(),
            KeyCode::Char('G') | KeyCode::End => app.thread_end(),
            KeyCode::Char('a') => app.open_or_focus_session(),
        KeyCode::Char('o') => app.open_raw_log(),
            KeyCode::Char('O') => app.open_explorer(),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => app.close_thread(),
            _ => {}
        }
        return;
    }

    match code {
        KeyCode::Char('q') => app.should_quit = true,
        // `esc` leaves the pane, then Past Sessions mode, before it leaves the app.
        KeyCode::Esc => match app.focus {
            // A kept filter clears before leaving.
            Focus::Pane if app.tab == Tab::Activity && !app.trace_filter.is_empty() => {
                app.clear_filter()
            }
            Focus::Pane => app.focus_sessions(),
            Focus::Sessions if app.history_mode => app.exit_history_mode(),
            _ => app.should_quit = true,
        },
        KeyCode::Enter => match app.focus {
            Focus::Sessions => app.focus_pane(),
            _ => app.open_selected(),
        },
        KeyCode::Char('j') | KeyCode::Down => match app.focus {
            Focus::Sessions => app.select_next(),
            _ => app.cursor_down(),
        },
        KeyCode::Char('k') | KeyCode::Up => match app.focus {
            Focus::Sessions => app.select_previous(),
            _ => app.cursor_up(),
        },
        KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => app.next_tab(),
        KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => app.previous_tab(),
        KeyCode::Char('1') => app.tab = Tab::Detail,
        KeyCode::Char('2') => app.tab = Tab::Activity,
        KeyCode::Char('3') => app.tab = Tab::Agents,
        KeyCode::Char('a') => app.open_or_focus_session(),
        KeyCode::Char('o') => app.open_raw_log(),
        KeyCode::Char('O') => app.open_explorer(),
        KeyCode::Char('S') => app.start_summary(),
        KeyCode::Char('s') => app.cycle_sort(),
        KeyCode::Char('r') => {
            app.refresh();
            if app.history_mode {
                app.refresh_history();
            }
        }
        KeyCode::Char('t') if app.focus == Focus::Pane && app.tab == Tab::Activity => {
            app.toggle_thinking()
        }
        KeyCode::Char(' ') if app.focus == Focus::Pane && app.tab == Tab::Activity => {
            app.toggle_turn_fold()
        }
        KeyCode::Char('?') => app.show_help = true,
        KeyCode::Char('/') => app.start_search(),
        _ => {}
    }
}

/// `explore`: write the page for any log.
fn explore(args: Vec<String>) -> Result<()> {
    let no_open = args.iter().any(|a| a == "--no-open");
    let with_summary = args.iter().any(|a| a == "--summary");
    let Some(target) = args.iter().find(|a| !a.starts_with("--")) else {
        bail!("usage: dancefloor explore <SESSION-ID | LOG.jsonl> [--summary] [--no-open]");
    };
    let path = std::path::Path::new(target);
    let (client, log) = if path.is_file() {
        (dancefloor::trajectory::client_for(path), path.to_path_buf())
    } else {
        let mut homes = dancefloor::providers::ProviderHomes::from_env();
        if let Ok(home) = discovery::claude_home() {
            homes.claude = home;
        }
        dancefloor::trajectory::find_log(&homes, target)
            .with_context(|| format!("no log found for {target}"))?
    };
    if with_summary {
        eprintln!("summarizing with claude -p…");
        if let Err(error) = dancefloor::summary::run(client, &log) {
            bail!("summary failed: {error}");
        }
    }
    let page = dancefloor::explorer::write_log(client, &log, None).context("write explorer")?;
    println!("{}", page.display());
    if !no_open {
        if let Some(error) = editor::open_browser(&page) {
            eprintln!("{error}");
        }
    }
    Ok(())
}

/// `--once` writes one plain-text table and exits, for a shell prompt or a pipe.
fn print_snapshot(app: &App) {
    if let Some(error) = &app.scan_error {
        eprintln!("scan failed: {error}");
    }
    for warning in &app.provider_warnings {
        eprintln!("{} unavailable: {}", warning.provider, warning.message);
    }
    if app.sessions.is_empty() {
        println!("no live coding-agent sessions");
        return;
    }
    println!(
        "{:<8} {:<7} {:<20} {:<18} {:>5}  {:<16} {:>8}",
        "STATUS", "CLIENT", "NAME", "DIR", "CTX", "MODEL", "UP"
    );
    let now = App::now_ms();
    for session in &app.sessions {
        println!(
            "{:<8} {:<7} {:<20} {:<18} {:>4.0}%  {:<16} {:>8}",
            session.status.label(),
            session.client.short_label(),
            truncate(&session.display_name(), 20),
            truncate(&session.dir_label(), 18),
            session.context_ratio(app.limits) * 100.0,
            truncate(session.detail.model.as_deref().unwrap_or("—"), 16),
            model::duration_short(session.uptime_secs(now)),
        );
    }
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    text.chars()
        .take(width.saturating_sub(1))
        .collect::<String>()
        + "…"
}

fn parse_args() -> Result<Option<Options>> {
    let mut interval = Duration::from_secs(INTERVAL_SECS_DEFAULT);
    let mut limits = Limits::default();
    let mut once = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        // `--flag=value` and `--flag value` both, because the shorthand invites
        // the first and the older flag only ever took the second.
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag.to_string(), Some(value.to_string())),
            None => (arg, None),
        };
        match flag.as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("dancefloor {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--once" => once = true,
            "-i" | "--interval" => {
                let raw = value_for(&flag, inline, &mut args, "a value in seconds")?;
                let secs: u64 = raw
                    .parse()
                    .with_context(|| format!("--interval: {raw} is not a number of seconds"))?;
                if secs == 0 || secs > INTERVAL_SECS_MAX {
                    bail!("--interval must be between 1 and {INTERVAL_SECS_MAX} seconds");
                }
                interval = Duration::from_secs(secs);
            }
            "--context-limit" => {
                limits.pinned = Some(token_count(&flag, inline, &mut args)?);
            }
            "--context-default" => {
                limits.fallback = Some(token_count(&flag, inline, &mut args)?);
            }
            other => bail!("unknown argument: {other}\nrun with --help for usage"),
        }
    }

    // The flag wins over the file, so read the file only when no flag spoke.
    if limits.fallback.is_none() {
        limits.fallback = config::path()
            .as_deref()
            .and_then(config::default_context_limit);
    }

    Ok(Some(Options {
        interval,
        limits,
        once,
    }))
}

fn value_for(
    flag: &str,
    inline: Option<String>,
    args: &mut impl Iterator<Item = String>,
    wants: &str,
) -> Result<String> {
    // An empty `--flag=` must not fall through to the next argument, which
    // would silently eat the following flag as this one's value.
    match inline.or_else(|| args.next()) {
        Some(value) if !value.trim().is_empty() => Ok(value),
        _ => bail!("{flag} needs {wants}"),
    }
}

fn token_count(
    flag: &str,
    inline: Option<String>,
    args: &mut impl Iterator<Item = String>,
) -> Result<u64> {
    let raw = value_for(flag, inline, args, "a token count, such as 1m")?;
    model::tokens_parse(&raw).with_context(|| format!("{flag}: {raw} is not a token count"))
}

fn print_help() {
    println!(
        "dancefloor {} — a terminal dashboard for live coding-agent sessions

USAGE:
    dancefloor [OPTIONS]
    dancefloor explore <SESSION-ID | LOG.jsonl> [--summary] [--no-open]

OPTIONS:
    -i, --interval <SECONDS>   Refresh interval, 1 to {INTERVAL_SECS_MAX} (default {INTERVAL_SECS_DEFAULT})
        --context-limit <N>    Pin the context window for every session
        --context-default <N>  Window to assume when a session proves nothing
        --once                 Print one plain-text snapshot and exit
    -h, --help                 Show this help
    -V, --version              Show the version

A token count is written 1m, 200k or 750000.

Set the default once instead of per run, in {config}:

    {{ \"default_context_limit\": \"1m\" }}

A running session names no context window: the model id on an assistant
message drops the [1m] suffix, and the cost-state line that keeps it is
only written at shutdown. So a fresh 1M session reads as 200k until its
usage passes 200k, unless this default says otherwise.

KEYS:
    j k        move between sessions
    enter      focus the pane, then open a tool call or agent
    esc        back to the session list
    /          filter old sessions (or Activity when focused on Activity)
    y          copy an open tool call
    g G        top or end of an open agent thread
    a          open agent (closed session) or focus window (live session)
    o          open the raw log in $EDITOR
    O          open the trajectory explorer in your browser
    S          write an AI summary with claude -p, then open it
    tab        next pane, shift-tab previous
    1 - 3      Detail, Activity, Agents
    s          cycle sort order
    r          refresh now
    ?          help
    q          quit",
        env!("CARGO_PKG_VERSION"),
        config = config::path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "the dancefloor config file".into()),
    );
}
