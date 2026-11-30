//! Write an explorer page for every live session.

fn main() {
    let home = dancefloor::discovery::claude_home().unwrap();
    let mut app =
        dancefloor::app::App::new(home, std::time::Duration::from_secs(2), Default::default());
    app.refresh();
    for s in &app.sessions {
        let Some(log) = &s.detail.transcript else {
            continue;
        };
        println!(
            "{:?} {} -> {:?}",
            s.client,
            s.session_id,
            dancefloor::explorer::write_log(s.client, log, None)
        );
    }
}
