use super::*;
use ratatui::{Terminal, backend::TestBackend};

fn app() -> App {
    let db = Connection::open_in_memory().unwrap();
    db.execute(
        "CREATE TABLE history (time TEXT NOT NULL,text TEXT NOT NULL)",
        [],
    )
    .unwrap();
    App::new(db, true).unwrap()
}

fn count(app: &App) -> i64 {
    app.db
        .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
        .unwrap()
}

fn draw(app: &App, width: u16, height: u16) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| render(f, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn screen(buffer: &ratatui::buffer::Buffer) -> String {
    buffer
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect::<String>()
}

#[test]
fn all_keys_reachable_with_arrow_actions() {
    let mut app = app();
    for (r, keys) in KEYS.iter().enumerate() {
        assert_eq!(app.row, r);
        for (c, key) in keys.iter().enumerate() {
            assert_eq!(KEYS[app.row][app.col], *key);
            assert_eq!(app.col, c);
            apply_action(&mut app, Action::Right);
        }
        for _ in keys.iter() {
            apply_action(&mut app, Action::Left);
        }
        apply_action(&mut app, Action::Down);
    }
    assert_eq!((app.row, app.col), (4, 0));
}

#[test]
fn repeated_boundary_moves_never_leave_keyboard() {
    let mut app = app();
    for _ in 0..100 {
        apply_action(&mut app, Action::Up);
        apply_action(&mut app, Action::Left);
    }
    assert_eq!((app.row, app.col), (0, 0));
    for _ in 0..100 {
        apply_action(&mut app, Action::Down);
        apply_action(&mut app, Action::Right);
    }
    assert_eq!((app.row, app.col), (4, 0));
}

#[test]
fn punctuation_and_unicode_backspace_do_not_save() {
    let mut app = app();
    app.message = "水".into();
    app.row = 3;
    app.col = 1;
    app.select();
    app.select();
    assert!(app.message.is_empty());
    app.col = 2;
    app.select();
    app.col = 3;
    app.select();
    assert_eq!(app.message, ".?");
    assert_eq!(count(&app), 0);
}

#[test]
fn suggestions_refresh_after_edit_and_clear() {
    let mut app = app();
    history::record(&app.db, "water", Local::now()).unwrap();
    history::record(&app.db, "help", Local::now()).unwrap();
    app.refresh().unwrap();
    assert_eq!(app.suggestions.len(), 2);
    app.col = 1;
    app.select();
    assert_eq!(app.message, "w");
    assert_eq!(app.suggestions.len(), 1);
    assert_eq!(app.suggestions[0].text, "water");
    app.row = 3;
    app.col = 5;
    app.select();
    assert_eq!(app.suggestions.len(), 2);
    assert_eq!(count(&app), 2);
}

#[test]
fn speak_blank_never_calls_engine_or_saves() {
    let mut app = app();
    for text in ["", "   "] {
        app.message = text.into();
        app.speak_with(|_| panic!("blank speech"));
        assert_eq!(app.notice, "Enter a message first");
    }
    assert_eq!(count(&app), 0);
}

#[test]
fn speak_records_exactly_once_per_selection() {
    let mut app = app();
    app.message = "  need water ".into();
    for i in 1..=2 {
        app.speak_with(|text| {
            assert_eq!(text, "  need water ");
            Ok(())
        });
        assert_eq!(count(&app), i);
        assert_eq!(app.notice, "Speaking");
    }
    assert_eq!(app.message, "  need water ");
    assert_eq!(
        app.db
            .query_row("SELECT text FROM history", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "need water"
    );
}

#[test]
fn missing_speech_engine_still_saves_completed_phrase() {
    let mut app = app();
    app.message = "help".into();
    app.speak_with(|_| Err("engine unavailable".into()));
    assert_eq!(app.notice, "engine unavailable");
    assert_eq!(count(&app), 1);
}

#[test]
fn database_failure_blocks_speech_and_reports_error() {
    let mut app = app();
    app.db.execute("DROP TABLE history", []).unwrap();
    app.message = "help".into();
    app.speak_with(|_| panic!("speech after database error"));
    assert!(app.notice.starts_with("History error:"));
}

#[test]
fn minimum_terminal_renders_all_controls_and_selected_alert() {
    let mut app = app();
    app.row = 4;
    let b = draw(&app, 66, 24);
    let text = screen(&b);
    for label in [
        "MESSAGE",
        "DID YOU MEAN:",
        "SPEAK",
        "CLEAR",
        "ALERT CAREGIVER",
        "ESC: quit",
    ] {
        assert!(text.contains(label), "{label} missing");
    }
    assert!(
        b.content()
            .iter()
            .any(|c| c.symbol() == "A" && c.bg == Color::Green)
    );
}

#[test]
fn undersized_terminal_displays_resize_warning() {
    for (w, h) in [(65, 24), (80, 23)] {
        assert!(screen(&draw(&app(), w, h)).contains("Resize terminal to at least 66 x 24"));
    }
}

#[test]
fn render_long_unicode_message_and_suggestion_without_panic() {
    let mut app = app();
    app.message = "水".repeat(200);
    history::record(&app.db, &app.message, Local::now()).unwrap();
    app.refresh().unwrap();
    assert!(screen(&draw(&app, 66, 24)).contains("ALERT CAREGIVER"));
}

#[test]
fn demo_does_not_invoke_alert_transport() {
    let mut app = app();
    app.alert_caregiver_with(|_| panic!("demo attempted network"));
    assert!(app.alert_result.is_none());
    assert_eq!(app.notice, "Demo mode: no caregiver alert sent");
}

#[test]
fn alert_worker_snapshots_message_and_keeps_editing_available() {
    let mut app = app();
    app.demo = false;
    app.message = "help me".into();
    let (release, wait) = mpsc::channel();
    app.alert_caregiver_with(move |text| {
        wait.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(text, "help me");
        "accepted (mock)".into()
    });
    assert!(!app.poll_alert());
    app.select();
    assert_eq!(app.message, "help meq");
    app.alert_caregiver_with(|_| panic!("duplicate alert"));
    assert_eq!(app.notice, "Caregiver alert already sending...");
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !app.poll_alert() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(app.notice, "accepted (mock)");
    assert!(app.alert_result.is_none());
    assert_eq!(count(&app), 0);
}

#[test]
fn alert_worker_disconnect_recovers_for_next_attempt() {
    let mut app = app();
    let (tx, rx) = mpsc::channel();
    app.alert_result = Some(rx);
    drop(tx);
    assert!(app.poll_alert());
    assert_eq!(app.notice, "Caregiver alert failed");
    assert!(app.alert_result.is_none());
    assert!(!app.poll_alert());
}
