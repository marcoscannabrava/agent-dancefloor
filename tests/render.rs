//! Drives the real render path over a test backend.
//!
//! ratatui's layout helpers panic when a fixed-size region cannot fit, so a new
//! panel with an unguarded `Constraint::Length` breaks the app on a small
//! terminal and nowhere else. These sizes are the ones that would catch it.

use std::path::PathBuf;
use std::time::Duration;

use dancefloor::app::{App, Focus, Tab};
use dancefloor::model::{
    Activity, ClientKind, ContextUsage, Detail, Driver, Limits, ProcStat, PullRequest, Session,
    Status, Subagent, TailTotals, Trace, TraceKind, Turn, Worktree,
};
use dancefloor::ui;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::Terminal;

const SIZES: [(u16, u16); 6] = [(20, 8), (40, 12), (80, 24), (120, 40), (200, 60), (1, 1)];

fn populated_session() -> Session {
    Session {
        client: ClientKind::Claude,
        pid: 4242,
        session_id: "00000000-0000-4000-8000-000000000000".into(),
        cwd: PathBuf::from("/Users/someone/code/dancefloor"),
        name: "dancefloor-be".into(),
        status: Status::Busy,
        version: "2.1.237".into(),
        kind: "interactive".into(),
        entrypoint: "cli".into(),
        started_at_ms: App::now_ms() - 90_000,
        status_updated_at_ms: App::now_ms() - 5_000,
        proc: Some(ProcStat {
            rss_kib: 431_792,
            cpu_percent: 7.3,
        }),
        configured_model: None,
        detail: Detail {
            transcript: Some(PathBuf::from("/tmp/transcript.jsonl")),
            transcript_age_secs: Some(12),
            model: Some("claude-opus-5".into()),
            effort: Some("high".into()),
            service_tier: Some("standard".into()),
            usage: Some(ContextUsage {
                input: 2,
                cache_read: 104_287,
                cache_creation: 743,
                output: 811,
            }),
            usage_peak: 120_000,
            long_context_models: Vec::new(),
            totals: TailTotals {
                assistant_messages: 86,
                user_messages: 50,
                output_tokens: 40_000,
                thinking_tokens: 1_200,
                cache_creation_tokens: 9_000,
                web_searches: 2,
            },
            title: Some("Add the subagents pane".into()),
            git_branch: Some("main".into()),
            permission_mode: Some("auto".into()),
            mode: Some("normal".into()),
            worktree: Some(Worktree {
                name: "fix/thing".into(),
                branch: "worktree-fix+thing".into(),
                original_branch: "main".into(),
                path: "/Users/someone/code/web-shop/.claude/worktrees/fix+thing".into(),
            }),
            pull_request: Some(PullRequest {
                number: 863,
                url: "https://github.com/example/repo/pull/863".into(),
                repository: "example/repo".into(),
            }),
            last_prompt: Some("add a pane for subagents".into()),
            activity: Activity {
                recap: Some("Added the pane and wired its key. Next: run the tests.".into()),
                driver: Some(Driver::Skill("pstack:poteto-mode".into())),
                last_turn: Some(Turn {
                    duration_ms: 418_374,
                    messages: 135,
                }),
                trace: vec![
                    Trace::tool(
                        "Edit",
                        String::new(),
                        "/Users/someone/code/dancefloor/src/ui/activity.rs",
                    ),
                    Trace::tool(
                        "Bash",
                        "Run the test suite",
                        "cargo test --quiet 2>&1 | tail -20",
                    ),
                ],
                files: vec![PathBuf::from(
                    "/Users/someone/code/dancefloor/src/ui/activity.rs",
                )],
            },
            subagents: vec![Subagent {
                name: "code-review".into(),
                agent_type: "general-purpose".into(),
                description: "/code-review".into(),
                spawn_depth: 1,
                age_secs: Some(240),
                bytes: 18_432,
                client: None,
                session_id: None,
                transcript: None,
            }],
            read_error: None,
        },
    }
}

fn app_with(sessions: Vec<Session>) -> App {
    let mut app = App::new(
        PathBuf::from("/nonexistent"),
        Duration::from_secs(2),
        Limits::default(),
    );
    app.sessions = sessions;
    app
}

fn render(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    terminal.draw(|frame| ui::draw(frame, app)).expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            if let Some(cell) = buffer.cell((x, y)) {
                out.push_str(cell.symbol());
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn renders_every_pane_at_every_size() {
    let app_states = [
        app_with(Vec::new()),
        app_with(vec![populated_session()]),
        app_with(vec![populated_session(), populated_session()]),
    ];

    for mut app in app_states {
        for tab in Tab::ALL {
            app.tab = tab;
            // Focus decides what the pane draws, so each state is its own size
            // sweep. The open tool call is a popup sized off the terminal.
            for focus in [Focus::Sessions, Focus::Pane, Focus::Trace, Focus::Filter] {
                app.focus = focus;
                for (width, height) in SIZES {
                    render(&app, width, height);
                }
            }
        }
    }
}

/// A session with more tool calls than the pane has rows, so scrolling has
/// something to do.
fn busy_session(calls: usize) -> Session {
    let mut session = populated_session();
    session.detail.activity.trace = (0..calls)
        .map(|index| {
            Trace::tool(
                "Bash",
                format!("step {index}"),
                format!("cargo run -- --step {index}"),
            )
        })
        .collect();
    session
}

#[test]
fn a_tool_row_shows_the_summary_and_the_command() {
    let mut app = app_with(vec![populated_session()]);
    app.tab = Tab::Activity;

    let screen = render(&app, 140, 40);
    assert!(
        screen.contains("Run the test suite"),
        "summary missing:\n{screen}"
    );
    assert!(
        screen.contains("cargo test --quiet"),
        "command missing:\n{screen}"
    );
}

#[test]
fn focusing_the_pane_scrolls_the_list_under_the_cursor() {
    let mut app = app_with(vec![busy_session(200)]);
    app.tab = Tab::Activity;

    let screen = render(&app, 140, 24);
    assert!(screen.contains("200 calls"), "count missing:\n{screen}");
    assert!(
        screen.contains("enter to browse"),
        "hint missing:\n{screen}"
    );
    assert!(
        screen.contains("step 0"),
        "first call missing:\n{screen}"
    );

    // Taller, because the focused pane gives rows to the preview.
    app.focus = Focus::Pane;
    let screen = render(&app, 140, 32);
    assert!(screen.contains("1 of 200"), "position missing:\n{screen}");

    for _ in 0..80 {
        app.select_next_trace();
    }
    let screen = render(&app, 140, 32);
    // The readout is pinned, so it survives scrolling.
    assert!(screen.contains("81 of 200"), "position missing:\n{screen}");
    assert!(screen.contains("step 80"), "cursor row missing:\n{screen}");
    assert!(
        !screen.contains("step 0 "),
        "top row did not scroll away:\n{screen}"
    );
}

/// Browsing the trace shows the full text, newlines kept, at the bottom.
#[test]
fn the_focused_trace_previews_at_the_bottom() {
    let mut session = populated_session();
    session.detail.activity.trace = vec![Trace::text(
        TraceKind::Thinking,
        "first thought\nsecond thought",
    )];
    let mut app = app_with(vec![session]);
    app.tab = Tab::Activity;
    app.focus = Focus::Pane;

    // Thinking is hidden by default until toggled with `t`.
    let hidden = render(&app, 120, 30);
    assert!(
        hidden.contains("press t to show"),
        "thinking hidden hint missing:\n{hidden}"
    );

    app.toggle_thinking();
    app.focus = Focus::Sessions;
    let screen = render(&app, 120, 30);
    assert!(
        !screen.contains(" thinking ─"),
        "preview while unfocused:\n{screen}"
    );

    app.focus = Focus::Pane;
    let screen = render(&app, 120, 30);
    let rows: Vec<&str> = screen.lines().collect();
    // Header, preview borders and lines, footer: the text sits near the end.
    let tail = rows[rows.len() - 5..].join("\n");
    assert!(tail.contains("first thought"), "preview missing:\n{screen}");
    assert!(tail.contains("second thought"), "newline lost:\n{screen}");
    // The row itself is flattened to one line.
    assert!(
        screen.contains("first thought second thought"),
        "row not flattened:\n{screen}"
    );
}

/// The cursor has to be visible, not merely tracked. This reads the cell colours
/// back out, because a selection that renders in the default background is the
/// same as no selection at all.
#[test]
fn the_cursor_row_is_drawn_as_a_selected_row() {
    let mut app = app_with(vec![busy_session(40)]);
    app.tab = Tab::Activity;

    assert!(
        selection_bg(&app, "step 0").is_none(),
        "unfocused pane must not draw a cursor"
    );

    app.focus = Focus::Pane;
    assert_eq!(selection_bg(&app, "step 0"), Some(Color::Indexed(238)));
    assert!(
        selection_bg(&app, "step 1").is_none(),
        "only the cursor row is selected"
    );

    app.select_next_trace();
    assert_eq!(selection_bg(&app, "step 1"), Some(Color::Indexed(238)));
}

/// The background of the row holding `needle`, or None when it is the default.
fn selection_bg(app: &App, needle: &str) -> Option<Color> {
    let (width, height) = (140u16, 30u16);
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    terminal.draw(|frame| ui::draw(frame, app)).expect("draw");
    let buffer = terminal.backend().buffer().clone();

    for y in 0..height {
        let mut row = String::new();
        for x in 0..width {
            row.push_str(buffer.cell((x, y)).expect("cell").symbol());
        }
        if !row.contains(needle) {
            continue;
        }
        let bg = buffer
            .cell((row.find(needle).unwrap() as u16, y))
            .unwrap()
            .bg;
        return (bg != Color::Reset).then_some(bg);
    }
    panic!("no row contains {needle}");
}

#[test]
fn the_cursor_stops_at_both_ends_of_the_list() {
    let mut app = app_with(vec![busy_session(3)]);
    app.focus = Focus::Pane;

    app.select_previous_trace();
    assert_eq!(app.trace_cursor, 0);
    for _ in 0..10 {
        app.select_next_trace();
    }
    assert_eq!(app.trace_cursor, 2);
}

#[test]
fn an_open_trace_shows_the_command_in_full() {
    let mut session = populated_session();
    let long = format!("cargo test {}", "--verbose ".repeat(30));
    session.detail.activity.trace = vec![Trace::tool("Bash", "Run the suite loudly", long.clone())];

    let mut app = app_with(vec![session]);
    app.tab = Tab::Activity;
    app.focus = Focus::Pane;

    // The row has space for one line of it, so the row is cut.
    let screen = render(&app, 90, 30);
    assert!(!screen.contains(&long), "row was not cut:\n{screen}");

    app.open_trace();
    let screen = render(&app, 90, 30);
    assert!(
        screen.contains("Run the suite loudly"),
        "summary missing:\n{screen}"
    );
    assert!(screen.contains("y copy"), "copy hint missing:\n{screen}");
    // Wrapped across the popup, so the tail is what proves it is all there.
    assert!(
        screen.contains("--verbose --verbose"),
        "command not shown in full:\n{screen}"
    );
}

/// Esc walks back out one level at a time rather than quitting from inside.
#[test]
fn focus_moves_in_and_back_out() {
    let mut app = app_with(vec![busy_session(3)]);
    assert_eq!(app.focus, Focus::Sessions);

    app.focus_pane();
    assert_eq!(app.focus, Focus::Pane);
    app.open_trace();
    assert_eq!(app.focus, Focus::Trace);
    app.close_trace();
    assert_eq!(app.focus, Focus::Pane);
    app.focus_sessions();
    assert_eq!(app.focus, Focus::Sessions);
}

/// Moving to another session must not carry the old session's cursor across.
#[test]
fn changing_session_resets_the_trace_cursor() {
    let mut app = app_with(vec![busy_session(50), busy_session(50)]);
    app.focus = Focus::Pane;
    for _ in 0..20 {
        app.select_next_trace();
    }
    assert_eq!(app.trace_cursor, 20);

    app.select_next();
    assert_eq!(app.trace_cursor, 0);
}

#[test]
fn renders_help_overlay_at_every_size() {
    let mut app = app_with(vec![populated_session()]);
    app.show_help = true;
    for (width, height) in SIZES {
        render(&app, width, height);
    }
}

#[test]
fn detail_pane_shows_the_session_facts() {
    let app = app_with(vec![populated_session()]);
    let screen = render(&app, 140, 40);

    assert!(screen.contains("dancefloor-be"), "name missing:\n{screen}");
    assert!(screen.contains("claude-opus-5"), "model missing:\n{screen}");
    assert!(screen.contains("#863"), "pr missing:\n{screen}");
    assert!(screen.contains("main"), "branch missing:\n{screen}");
    // 105_843 of an inferred 200k window, and the ~ must say it was inferred.
    assert!(
        screen.contains("105k / 200k~"),
        "context missing:\n{screen}"
    );
    assert!(
        screen.contains("53%"),
        "context percentage missing:\n{screen}"
    );
    // Usage breakdown with bars is integrated into Detail.
    assert!(screen.contains("cache read"), "cache read missing:\n{screen}");
    assert!(screen.contains("cache write"), "cache write missing:\n{screen}");
    assert!(screen.contains("peak"), "peak missing:\n{screen}");
    assert!(screen.contains("99%"), "cache read bar pct missing:\n{screen}");
    assert!(screen.contains("60%"), "peak bar pct missing:\n{screen}");
    assert!(screen.contains("86 asst · 50 user"), "recent totals missing:\n{screen}");
    assert!(screen.contains("standard"), "tier missing:\n{screen}");
}

#[test]
fn tabs_are_ordered_detail_activity_agents_without_prompt_or_usage() {
    assert_eq!(Tab::ALL, [Tab::Detail, Tab::Activity, Tab::Agents]);
    let app = app_with(vec![populated_session()]);
    let screen = render(&app, 140, 40);
    let detail_pos = screen.find("1 Detail").expect("1 Detail tab");
    let activity_pos = screen.find("2 Activity").expect("2 Activity tab");
    let agents_pos = screen.find("3 Agents").expect("3 Agents tab");
    assert!(detail_pos < activity_pos && activity_pos < agents_pos);
    assert!(!screen.contains("Prompt"), "Prompt tab should be removed:\n{screen}");
    assert!(!screen.contains("Usage"), "Usage tab should be removed:\n{screen}");
}

/// The bug this guards: a 1M session under 200k of usage was measured against
/// the standard window, so 169k read as 85% in alarm red instead of 17%.
#[test]
fn a_long_window_is_believed_before_usage_proves_it() {
    let mut session = populated_session();
    session.detail.usage = Some(ContextUsage {
        input: 2,
        cache_read: 163_349,
        cache_creation: 5_805,
        output: 300,
    });
    session.detail.usage_peak = 169_456;

    // Nothing names the window yet, so the pane says 200k and marks it a guess.
    let app = app_with(vec![session.clone()]);
    let screen = render(&app, 140, 40);
    assert!(screen.contains("169k / 200k~"), "guess missing:\n{screen}");
    assert!(
        screen.contains("85%"),
        "guess percentage missing:\n{screen}"
    );

    // A cost-state line billed this model at [1m], so the guess is over.
    session.detail.long_context_models = vec!["claude-opus-5".into()];
    let app = app_with(vec![session.clone()]);
    let screen = render(&app, 140, 40);
    assert!(
        screen.contains("169k / 1.0M"),
        "recorded missing:\n{screen}"
    );
    assert!(
        !screen.contains("1.0M~"),
        "recorded still a guess:\n{screen}"
    );
    assert!(screen.contains("17%"), "recorded percentage:\n{screen}");

    // Settings alone carry the same weight once the family matches.
    session.detail.long_context_models.clear();
    session.configured_model = Some("opus[1m]".into());
    let app = app_with(vec![session.clone()]);
    let screen = render(&app, 140, 40);
    assert!(
        screen.contains("169k / 1.0M"),
        "configured missing:\n{screen}"
    );

    // ...but not for a session that moved to another model.
    session.detail.model = Some("claude-sonnet-5".into());
    let app = app_with(vec![session]);
    let screen = render(&app, 140, 40);
    assert!(
        screen.contains("169k / 200k~"),
        "sonnet wrongly widened:\n{screen}"
    );
}

/// The Activity waterfall groups steps by turn (newest turn first, chronological
/// inside each turn), drops noisy metadata (`driving`, `last turn`, `recap`),
/// pairs tool results onto calls, and supports folding turns.
#[test]
fn the_activity_pane_shows_the_waterfall() {
    let mut session = populated_session();
    let mut read_call = Trace::tool("Read", "", "/repo/src/auth.rs")
        .with_ts(Some(1_000))
        .with_call_id(Some("c1".into()));
    read_call.duration_ms = Some(25);
    read_call.pending = false;
    read_call.result_text = "fn auth() {}".into();

    let mut bash_call = Trace::tool("Bash", "Run auth tests", "cargo test auth")
        .with_ts(Some(1_100))
        .with_call_id(Some("c2".into()));
    bash_call.duration_ms = Some(4_200);
    bash_call.pending = false;
    bash_call.is_error = true;
    bash_call.result_text = "assertion failed".into();

    session.detail.activity.trace = vec![
        Trace::text(TraceKind::Prompt, "First turn prompt").with_ts(Some(100)),
        Trace::tool("Grep", "", "login").with_ts(Some(200)),
        Trace::text(TraceKind::Prompt, "Fix the auth bug").with_ts(Some(900)),
        read_call,
        bash_call,
        Trace::text(TraceKind::Reply, "Found the failure.").with_ts(Some(5_400)),
    ];

    let mut app = app_with(vec![session]);
    app.tab = Tab::Activity;

    let screen = render(&app, 140, 40);
    // Clutter removed.
    assert!(!screen.contains("driving"), "driving should be removed:\n{screen}");
    assert!(!screen.contains("last turn"), "last turn should be removed:\n{screen}");
    assert!(!screen.contains("Next: run the tests"), "recap should be removed:\n{screen}");

    // Newest turn first, chronological inside each turn.
    let t2 = screen.find("T2").expect("T2 missing");
    let read_pos = screen.find("Read").expect("Read missing");
    let bash_pos = screen.find("Run auth tests").expect("Bash missing");
    let reply_pos = screen.find("Found the failure.").expect("Reply missing");
    let t1 = screen.find("T1").expect("T1 missing");
    assert!(t2 < read_pos && read_pos < bash_pos && bash_pos < reply_pos && reply_pos < t1);
    assert!(screen.contains("1✗"), "error badge missing:\n{screen}");
    assert!(screen.contains("4.2s"), "duration missing:\n{screen}");

    // Focusing and folding T2 hides its children.
    app.focus = Focus::Pane;
    app.toggle_turn_fold();
    let folded = render(&app, 140, 40);
    assert!(folded.contains("▸ T2"), "folded chevron missing:\n{folded}");
    assert!(!folded.contains("Run auth tests"), "folded children still visible:\n{folded}");

    // Unfolding brings them back, and selecting Bash shows its paired error result in preview.
    app.toggle_turn_fold();
    app.select_next_trace(); // Read
    app.select_next_trace(); // Bash
    let preview = render(&app, 140, 40);
    assert!(preview.contains("assertion failed"), "paired tool result missing:\n{preview}");
}

#[test]
fn an_activity_free_session_says_so() {
    let mut session = populated_session();
    session.detail.activity = Activity::default();
    let mut app = app_with(vec![session]);
    app.tab = Tab::Activity;

    let screen = render(&app, 140, 40);
    assert!(
        screen.contains("Nothing recorded"),
        "hint missing:\n{screen}"
    );
}

#[test]
fn empty_state_explains_itself_rather_than_showing_a_blank_pane() {
    let app = app_with(Vec::new());
    let screen = render(&app, 80, 24);
    assert!(
        screen.contains("No live sessions"),
        "empty hint missing:\n{screen}"
    );
}

fn agent(index: usize, transcript: Option<PathBuf>) -> Subagent {
    Subagent {
        name: format!("agent {index}"),
        agent_type: "Explore".into(),
        description: format!("look into part {index}"),
        spawn_depth: 1,
        age_secs: Some(index as u64),
        bytes: 2048,
        client: None,
        session_id: None,
        transcript,
    }
}

#[test]
fn the_agents_pane_scrolls_under_the_cursor() {
    let mut session = populated_session();
    session.detail.subagents = (0..40).map(|i| agent(i, None)).collect();
    let mut app = app_with(vec![session]);
    app.tab = Tab::Agents;

    let screen = render(&app, 140, 24);
    assert!(screen.contains("agents  40"), "count missing:\n{screen}");
    assert!(
        screen.contains("agent 0 "),
        "first agent missing:\n{screen}"
    );

    app.focus_pane();
    for _ in 0..30 {
        app.cursor_down();
    }
    assert_eq!(app.agent_cursor, 30);
    let screen = render(&app, 140, 24);
    assert!(screen.contains("31 of 40"), "position missing:\n{screen}");
    assert!(screen.contains("agent 30"), "cursor row missing:\n{screen}");
    assert!(
        !screen.contains("agent 0 "),
        "list did not scroll:\n{screen}"
    );
    assert_eq!(selection_bg(&app, "agent 30"), Some(Color::Indexed(238)));

    for _ in 0..30 {
        app.cursor_down();
    }
    assert_eq!(app.agent_cursor, 39, "cursor ran past the end");
}

#[test]
fn enter_on_an_agent_opens_its_thread() {
    let log = std::env::temp_dir().join(format!("dancefloor-thread-{}.jsonl", std::process::id()));
    let lines = [
        r#"{"type":"user","isSidechain":true,"agentId":"a1","message":{"content":"find the bug"}}"#,
        r#"{"type":"assistant","isSidechain":true,"agentId":"a1","message":{"content":[{"type":"thinking","thinking":"check the parser"},{"type":"tool_use","name":"Grep","input":{"pattern":"fn parse"}}]}}"#,
    ];
    let mut text = lines.join("\n");
    std::fs::write(&log, &text).expect("write log");

    let mut session = populated_session();
    session.detail.subagents = vec![agent(0, Some(log.clone()))];
    let mut app = app_with(vec![session]);
    app.tab = Tab::Agents;
    app.focus_pane();
    app.open_selected();
    assert_eq!(app.focus, Focus::Thread);

    let screen = render(&app, 120, 30);
    for needle in ["find the bug", "check the parser", "Grep", "fn parse"] {
        assert!(screen.contains(needle), "{needle} missing:\n{screen}");
    }

    // A live log grows; the open thread follows.
    for i in 0..60 {
        text.push_str(&format!(
            "\n{{\"type\":\"assistant\",\"isSidechain\":true,\"agentId\":\"a1\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"reply {i}\"}}]}}}}"
        ));
    }
    std::fs::write(&log, &text).expect("grow log");
    app.refresh();
    app.thread_end();
    let screen = render(&app, 120, 30);
    assert!(screen.contains("reply 59"), "end not shown:\n{screen}");
    assert!(
        !screen.contains("find the bug"),
        "did not scroll:\n{screen}"
    );

    app.thread_home();
    app.scroll_thread(-5);
    let screen = render(&app, 120, 30);
    assert!(screen.contains("find the bug"), "top not shown:\n{screen}");

    app.close_thread();
    assert_eq!(app.focus, Focus::Pane);
    assert!(app.thread.is_none());
    let _ = std::fs::remove_file(&log);
}

#[test]
fn renders_an_open_thread_at_every_size() {
    let log = std::env::temp_dir().join(format!("dancefloor-sizes-{}.jsonl", std::process::id()));
    std::fs::write(
        &log,
        r#"{"type":"user","message":{"content":"a prompt long enough to wrap at the smaller sizes"}}"#,
    )
    .expect("write log");
    let mut session = populated_session();
    session.detail.subagents = vec![agent(0, Some(log.clone()))];
    let mut app = app_with(vec![session]);
    app.tab = Tab::Agents;
    app.focus_pane();
    app.open_selected();
    for (width, height) in SIZES {
        render(&app, width, height);
    }
    let _ = std::fs::remove_file(&log);
}

/// The filter keeps matching rows only.
#[test]
fn the_filter_narrows_the_trace() {
    let mut session = busy_session(3);
    session
        .detail
        .activity
        .trace
        .push(Trace::text(TraceKind::Reply, "All green now"));
    let mut app = app_with(vec![session]);

    app.start_filter();
    assert_eq!(app.tab, Tab::Activity);
    assert_eq!(app.focus, Focus::Filter);
    for letter in "type:reply".chars() {
        app.filter_push(letter);
    }
    assert_eq!(app.visible_trace().len(), 1);
    let screen = render(&app, 120, 30);
    assert!(screen.contains("All green now"), "reply missing:\n{screen}");
    assert!(!screen.contains("step 1"), "tool row kept:\n{screen}");
    assert!(screen.contains("/type:reply"), "query missing:\n{screen}");

    app.clear_filter();
    for letter in "step 2".chars() {
        app.filter_push(letter);
    }
    app.keep_filter();
    assert_eq!(app.focus, Focus::Pane);
    assert_eq!(app.selected_trace().map(|t| t.summary.as_str()), Some("step 2"));

    app.clear_filter();
    assert_eq!(app.visible_trace().len(), 4);
}

#[test]
fn a_filter_with_no_match_says_so() {
    let mut app = app_with(vec![busy_session(3)]);
    app.start_filter();
    for letter in "nothing-like-this".chars() {
        app.filter_push(letter);
    }
    assert!(app.selected_trace().is_none());
    let screen = render(&app, 120, 30);
    assert!(screen.contains("No trace matches"), "notice missing:\n{screen}");
}

#[test]
fn the_list_shows_the_title_not_the_registry_name() {
    let app = app_with(vec![populated_session()]);
    let screen = render(&app, 120, 30);
    assert!(screen.contains("[CL] Add the sub"), "title missing:\n{screen}");
}

#[test]
fn a_nameless_session_shows_its_directory() {
    let mut session = populated_session();
    session.client = ClientKind::Codex;
    session.name.clear();
    session.detail.title = None;
    let app = app_with(vec![session]);
    let screen = render(&app, 120, 30);
    assert!(screen.contains("[CX] dancefloor"), "dir missing:\n{screen}");
}

#[test]
fn every_tab_fits_at_sixty_columns() {
    let app = app_with(vec![populated_session()]);
    let screen = render(&app, 60, 30);
    assert!(screen.contains("Activity"), "tab clipped:\n{screen}");
}

#[test]
fn selecting_a_session_hides_the_sessions_pane() {
    let mut app = app_with(vec![populated_session()]);
    let browsing = render(&app, 120, 30);
    assert!(browsing.contains("Sessions"), "Sessions pane should show while browsing:\n{browsing}");

    app.focus_pane();
    let selected = render(&app, 120, 30);
    assert!(
        !selected.contains("┌ Sessions"),
        "Sessions pane should hide when a session is selected:\n{selected}"
    );
    assert!(
        selected.contains("[CL] Add the subagents pane"),
        "selected session title should show in pane border:\n{selected}"
    );

    app.focus_sessions();
    let returned = render(&app, 120, 30);
    assert!(returned.contains("┌ Sessions"), "Sessions pane should return on esc:\n{returned}");
}

#[test]
fn a_narrow_screen_stacks_the_list_above_the_pane() {
    let app = app_with(vec![populated_session()]);
    let screen = render(&app, 70, 30);
    let lines: Vec<&str> = screen.lines().collect();
    let list = lines.iter().position(|l| l.contains("Sessions")).expect("list");
    let tabs = lines.iter().position(|l| l.contains("Detail")).expect("tabs");
    assert!(list < tabs, "not stacked:\n{screen}");
}

#[test]
fn arrows_step_through_open_traces() {
    let mut session = populated_session();
    session.detail.activity.trace = vec![
        Trace::tool("Bash", "older call", "echo older"),
        Trace::tool("Bash", "newer call", "echo newer"),
    ];
    let mut app = app_with(vec![session]);
    app.tab = Tab::Activity;
    app.focus = Focus::Pane;
    app.open_trace();
    assert!(render(&app, 90, 30).contains("echo newer"));

    app.step_trace(1);
    let screen = render(&app, 90, 30);
    assert!(screen.contains("echo older"), "did not step:\n{screen}");
    assert!(screen.contains("2 of 2"), "position missing:\n{screen}");
}

#[test]
fn an_empty_filter_explains_the_syntax() {
    let mut app = app_with(vec![busy_session(3)]);
    app.start_filter();
    let screen = render(&app, 120, 40);
    assert!(screen.contains("type:bash"), "guide missing:\n{screen}");
    assert!(screen.contains("traces with these words"), "guide missing:\n{screen}");
}

#[test]
fn explorer_opens_from_the_session_list_and_from_a_thread() {
    let dir = std::env::temp_dir().join(format!("dancefloor-explorer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let log = dir.join("main.jsonl");
    std::fs::write(
        &log,
        r#"{"type":"user","message":{"content":"ship the explorer"}}"#,
    )
    .expect("write log");

    let mut session = populated_session();
    session.detail.transcript = Some(log.clone());
    session.detail.subagents = vec![agent(0, Some(log.clone()))];
    let mut app = app_with(vec![session]);

    app.open_explorer();
    let page = app.pending_browser.take().expect("page queued");
    let html = std::fs::read_to_string(&page).expect("read page");
    assert!(html.contains("ship the explorer"), "prompt missing from page");

    // From an open thread, too.
    app.tab = Tab::Agents;
    app.focus_pane();
    app.open_selected();
    assert_eq!(app.focus, Focus::Thread);
    app.open_explorer();
    assert!(app.pending_browser.is_some(), "no page from the thread");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn explorer_without_a_log_says_so() {
    let mut session = populated_session();
    session.detail.transcript = None;
    let mut app = app_with(vec![session]);
    app.open_explorer();
    assert!(app.pending_browser.is_none());
    assert_eq!(app.notice.as_deref(), Some("no log for this session"));
}

#[test]
fn history_mode_renders_at_every_size() {
    let sample = dancefloor::history::ClosedSession {
        client: ClientKind::Claude,
        session_id: "closed-1".into(),
        title: "Refactor auth middleware".into(),
        cwd: PathBuf::from("/work/app"),
        transcript: PathBuf::from("/nonexistent/closed-1.jsonl"),
        modified_at: Some(std::time::SystemTime::now()),
        prompt: Some("refactor auth".into()),
    };

    for (history, query) in [
        (Vec::new(), ""),
        (vec![sample.clone()], ""),
        (vec![sample.clone()], "auth"),
        (vec![sample], "nomatch"),
    ] {
        let mut app = app_with(Vec::new());
        app.history_mode = true;
        app.history = history;
        app.history_filter = query.into();
        for tab in Tab::ALL {
            app.tab = tab;
            for focus in [Focus::SessionFilter, Focus::Sessions, Focus::Pane] {
                app.focus = focus;
                for (width, height) in SIZES {
                    render(&app, width, height);
                }
            }
        }
    }
}

#[test]
fn slash_is_context_sensitive_between_activity_and_old_sessions() {
    let mut app = app_with(vec![populated_session()]);
    // From Sessions -> Past Sessions mode.
    app.focus = Focus::Sessions;
    app.tab = Tab::Activity;
    app.start_search();
    assert!(app.history_mode);
    assert_eq!(app.focus, Focus::SessionFilter);

    // Esc exits back to live sessions.
    app.exit_history_mode();
    assert!(!app.history_mode);
    assert_eq!(app.focus, Focus::Sessions);

    // From non-Activity Pane -> Past Sessions mode.
    app.focus = Focus::Pane;
    app.tab = Tab::Detail;
    app.start_search();
    assert!(app.history_mode);
    assert_eq!(app.focus, Focus::SessionFilter);
    app.exit_history_mode();

    // From Activity Pane -> Activity trace filter.
    app.focus = Focus::Pane;
    app.tab = Tab::Activity;
    app.start_search();
    assert!(!app.history_mode);
    assert_eq!(app.focus, Focus::Filter);
}

#[test]
fn closed_session_previews_and_opens_explorer() {
    let root = std::env::temp_dir().join(format!(
        "dancefloor-closed-explorer-{}",
        std::process::id()
    ));
    let proj = root.join("projects/myrepo");
    std::fs::create_dir_all(&proj).expect("dir");
    let log = proj.join("old-sess.jsonl");
    std::fs::write(
        &log,
        r#"{"type":"user","cwd":"/work/myrepo","message":{"content":"audit the closed session"}}
{"type":"custom-title","customTitle":"Closed Audit"}
"#,
    )
    .expect("write log");

    let mut app = App::new(root.clone(), Duration::from_secs(2), Limits::default());
    app.provider_homes.codex = root.join("no-codex");
    app.provider_homes.pi_sessions = root.join("no-pi");
    app.provider_homes.antigravity = root.join("no-antigravity");

    app.start_search();
    assert!(app.history_mode);
    assert_eq!(app.focus, Focus::SessionFilter);
    assert_eq!(app.visible_history().len(), 1);

    app.history_push('a');
    app.history_push('u');
    app.keep_history_filter();
    assert_eq!(app.focus, Focus::Sessions);

    let screen = render(&app, 120, 30);
    assert!(screen.contains("Past sessions"), "title missing:\n{screen}");
    assert!(screen.contains("Closed Audit"), "session missing:\n{screen}");

    app.open_explorer();
    let page = app.pending_browser.take().expect("explorer page queued");
    let html = std::fs::read_to_string(&page).expect("read page");
    assert!(
        html.contains("audit the closed session"),
        "closed prompt missing from explorer html"
    );

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn open_or_focus_queues_focus_for_live_and_resume_for_closed() {
    use dancefloor::launcher::SessionAction;

    let live_session = populated_session();
    let mut app = app_with(vec![live_session]);

    app.open_or_focus_session();
    assert_eq!(
        app.pending_session_action.take(),
        Some(SessionAction::Focus {
            pid: 4242,
            title: "Add the subagents pane".into(),
            dir: "dancefloor".into(),
        })
    );

    let mut closed_session = populated_session();
    closed_session.status = Status::Closed;
    closed_session.pid = 0;
    closed_session.session_id = "old-123".into();
    let mut app = app_with(vec![closed_session]);

    app.open_or_focus_session();
    assert_eq!(
        app.pending_session_action.take(),
        Some(SessionAction::Resume {
            client: ClientKind::Claude,
            session_id: "old-123".into(),
            cwd: PathBuf::from("/Users/someone/code/dancefloor"),
            transcript: Some(PathBuf::from("/tmp/transcript.jsonl")),
        })
    );
}
