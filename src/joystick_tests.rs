use super::*;
use std::sync::mpsc;

fn line(direction: &str, button: &str) -> String {
    format!("X: 2048 | Y: 2048 | {direction} | Button: {button}")
}

#[test]
fn named_directions_and_crlf_are_accepted() {
    for (label, action) in [
        ("LEFT", Action::Left),
        ("RIGHT", Action::Right),
        ("UP", Action::Up),
        ("DOWN", Action::Down),
    ] {
        assert_eq!(
            parse(&format!(" {}\r\n", line(label, "PRESSED"))),
            Some((Some(action), true))
        );
    }
    assert_eq!(parse(&line("CENTER", "RELEASED")), Some((None, false)));
}

#[test]
fn malformed_or_partial_serial_lines_are_ignored() {
    for input in [
        "",
        "noise",
        "X: 0",
        "X: 0 | Y: 0 | X-",
        "Y: 0 | X: 0 | X- | Button: PRESSED",
        "X: 0 | Y: 0 | UNKNOWN | Button: PRESSED",
        "X: 0 | Y: 0 | X- | Button: UNKNOWN",
    ] {
        assert_eq!(parse(input), None, "{input}");
    }
}

#[test]
fn center_is_idle_even_after_long_hold() {
    let (tx, rx) = mpsc::channel();
    let mut state = State::new();
    let t = Instant::now();
    for ms in [0, 500, 1000, 5000] {
        state.update(
            &line("CENTER", "RELEASED"),
            t + Duration::from_millis(ms),
            &tx,
        );
    }
    assert!(rx.try_recv().is_err());
}

#[test]
fn button_release_allows_next_press_and_bad_data_does_not_rearm() {
    let (tx, rx) = mpsc::channel();
    let mut state = State::new();
    let t = Instant::now();
    for (i, input) in [
        line("CENTER", "PRESSED"),
        "garbage".into(),
        line("CENTER", "PRESSED"),
        line("CENTER", "RELEASED"),
        line("CENTER", "PRESSED"),
    ]
    .iter()
    .enumerate()
    {
        state.update(input, t + Duration::from_millis(i as u64 * 20), &tx);
    }
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [Action::Select, Action::Select]
    );
}

#[test]
fn exact_repeat_delay_and_interval_boundaries() {
    let (tx, rx) = mpsc::channel();
    let mut state = State::new();
    let t = Instant::now();
    for (ms, expected) in [
        (0, true),
        (499, false),
        (500, true),
        (649, false),
        (650, true),
    ] {
        state.update(
            &line("RIGHT", "RELEASED"),
            t + Duration::from_millis(ms),
            &tx,
        );
        assert_eq!(rx.try_recv().ok(), expected.then_some(Action::Right));
    }
}

#[test]
fn returning_to_center_resets_repeat_timer() {
    let (tx, rx) = mpsc::channel();
    let mut state = State::new();
    let t = Instant::now();
    for (ms, direction) in [
        (0, "LEFT"),
        (500, "LEFT"),
        (510, "CENTER"),
        (520, "LEFT"),
        (700, "LEFT"),
    ] {
        state.update(
            &line(direction, "RELEASED"),
            t + Duration::from_millis(ms),
            &tx,
        );
    }
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [Action::Left, Action::Left, Action::Left]
    );
}

#[test]
fn direction_change_and_button_press_have_correct_order() {
    let (tx, rx) = mpsc::channel();
    let mut state = State::new();
    let t = Instant::now();
    state.update(&line("LEFT", "RELEASED"), t, &tx);
    state.update(&line("UP", "PRESSED"), t + Duration::from_millis(10), &tx);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [Action::Left, Action::Up, Action::Select]
    );
}
