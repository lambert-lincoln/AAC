use std::{
    io,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use chrono::Local;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Margin},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};
use rusqlite::Connection;

mod alert;
mod history;
mod joystick;
use history::Prediction;
use joystick::Action;

const KEYS: [&[&str]; 5] = [
    &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
    &["A", "S", "D", "F", "G", "H", "J", "K", "L"],
    &["Z", "X", "C", "V", "B", "N", "M"],
    &["SPACE", "BACK", ".", "?", "SPEAK", "CLEAR"],
    &["ALERT CAREGIVER"],
];

struct App {
    message: String,
    row: usize,
    col: usize,
    suggestion: Option<usize>,
    suggestions: Vec<Prediction>,
    notice: String,
    db: Connection,
    demo: bool,
    alert_result: Option<mpsc::Receiver<String>>,
}

impl App {
    fn new(db: Connection, demo: bool) -> rusqlite::Result<Self> {
        let mut app = Self {
            message: String::new(),
            row: 0,
            col: 0,
            suggestion: None,
            suggestions: Vec::new(),
            notice: String::new(),
            db,
            demo,
            alert_result: None,
        };
        app.refresh()?;
        Ok(app)
    }

    fn refresh(&mut self) -> rusqlite::Result<()> {
        self.suggestions = history::predictions(&self.db, Local::now(), &self.message)?;
        Ok(())
    }

    fn move_vertical(&mut self, delta: isize) {
        if self.suggestion.is_some() {
            if delta > 0 {
                self.suggestion = None;
            }
            return;
        }
        if delta < 0 && self.row == 0 && !self.suggestions.is_empty() {
            self.suggestion = Some(0);
            return;
        }
        self.row = (self.row as isize + delta).clamp(0, KEYS.len() as isize - 1) as usize;
        self.col = self.col.min(KEYS[self.row].len() - 1);
    }

    fn move_horizontal(&mut self, delta: isize) {
        if let Some(index) = self.suggestion.as_mut() {
            *index =
                (*index as isize + delta).clamp(0, self.suggestions.len() as isize - 1) as usize;
            return;
        }
        self.col = (self.col as isize + delta).clamp(0, KEYS[self.row].len() as isize - 1) as usize;
    }

    fn select(&mut self) {
        self.notice.clear();
        if let Some(index) = self.suggestion.take() {
            self.message = self.suggestions[index].text.clone();
            if let Err(error) = self.refresh() {
                self.notice = format!("History error: {error}");
            }
            return;
        }
        match KEYS[self.row][self.col] {
            "SPACE" => self.message.push(' '),
            "BACK" => {
                self.message.pop();
            }
            "CLEAR" => self.message.clear(),
            "SPEAK" => self.speak(),
            "ALERT CAREGIVER" => {
                self.alert_caregiver();
                return;
            }
            key => self.message.push_str(&key.to_ascii_lowercase()),
        }
        if let Err(error) = self.refresh() {
            self.notice = format!("History error: {error}");
        }
    }

    fn alert_caregiver(&mut self) {
        self.alert_caregiver_with(alert::send);
    }

    fn alert_caregiver_with(&mut self, send: impl FnOnce(&str) -> String + Send + 'static) {
        if self.demo {
            self.notice = "Demo mode: no caregiver alert sent".into();
        } else if self.alert_result.is_some() {
            self.notice = "Caregiver alert already sending...".into();
        } else {
            let (sender, receiver) = mpsc::channel();
            self.alert_result = Some(receiver);
            self.notice = "Sending caregiver alert...".into();
            let message = self.message.clone();
            std::thread::spawn(move || {
                let _ = sender.send(send(&message));
            });
        }
    }

    fn poll_alert(&mut self) -> bool {
        let Some(receiver) = &self.alert_result else {
            return false;
        };
        let notice = match receiver.try_recv() {
            Ok(notice) => notice,
            Err(mpsc::TryRecvError::Disconnected) => "Caregiver alert failed".into(),
            Err(mpsc::TryRecvError::Empty) => return false,
        };
        self.notice = notice;
        self.alert_result = None;
        true
    }

    fn speak(&mut self) {
        let program = if cfg!(target_os = "macos") {
            "say"
        } else {
            "espeak-ng"
        };
        self.speak_with(|message| {
            Command::new(program)
                .arg(message)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(|_| ())
                .map_err(|_| format!("Speech unavailable: install {program}"))
        });
    }

    fn speak_with(&mut self, speak: impl FnOnce(&str) -> Result<(), String>) {
        if self.message.trim().is_empty() {
            self.notice = "Enter a message first".into();
            return;
        }

        if let Err(error) = history::record(&self.db, &self.message, Local::now()) {
            self.notice = format!("History error: {error}");
            return;
        }

        match speak(&self.message) {
            Ok(()) => self.notice = "Speaking".into(),
            Err(notice) => self.notice = notice,
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let mode = std::env::args().nth(1);
    if !matches!(
        mode.as_deref(),
        None | Some("--demo") | Some("--reset-demo")
    ) {
        eprintln!("Usage: aac-keyboard [--demo | --reset-demo]");
        std::process::exit(2);
    }
    let demo = mode.is_some();
    let mut db = history::open(if demo {
        "data/mock.db"
    } else {
        "data/history.db"
    })?;
    if demo {
        let count: i64 = db.query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))?;
        if count == 0 || mode.as_deref() == Some("--reset-demo") {
            history::seed_mock(&mut db, Local::now())?;
        }
    }
    let app = App::new(db, demo)?;
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, app);
    ratatui::restore();
    result?;
    Ok(())
}

fn run(terminal: &mut ratatui::DefaultTerminal, mut app: App) -> io::Result<()> {
    let (sender, receiver) = mpsc::channel();
    joystick::start(sender);
    let mut needs_redraw = true;

    loop {
        if needs_redraw {
            terminal.draw(|frame| render(frame, &app))?;
            needs_redraw = false;
        }
        if event::poll(Duration::from_millis(50))? {
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                let action = match key.code {
                    KeyCode::Esc => return Ok(()),
                    KeyCode::Up => Some(Action::Up),
                    KeyCode::Down => Some(Action::Down),
                    KeyCode::Left => Some(Action::Left),
                    KeyCode::Right => Some(Action::Right),
                    KeyCode::Enter => Some(Action::Select),
                    _ => None,
                };
                if let Some(action) = action {
                    apply_action(&mut app, action);
                }
            }
            needs_redraw = true;
        }
        while let Ok(action) = receiver.try_recv() {
            apply_action(&mut app, action);
            needs_redraw = true;
        }
        needs_redraw |= app.poll_alert();
    }
}

fn apply_action(app: &mut App, action: Action) {
    match action {
        Action::Up => app.move_vertical(-1),
        Action::Down => app.move_vertical(1),
        Action::Left => app.move_horizontal(-1),
        Action::Right => app.move_horizontal(1),
        Action::Select => app.select(),
    }
}

fn render(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if area.width < 66 || area.height < 24 {
        frame.render_widget("Resize terminal to at least 66 x 24", area);
        return;
    }

    frame.render_widget(Block::bordered().title(" AAC / COMMUNICATOR "), area);
    let content = area.inner(Margin::new(1, 1));
    let sections = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(5),
        Constraint::Length(11),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(content);

    frame.render_widget(
        Paragraph::new("TYPE TO SPEAK")
            .alignment(Alignment::Center)
            .style(
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
        sections[0],
    );
    frame.render_widget(
        Paragraph::new(format!("{}▌", app.message))
            .block(Block::bordered().title(" MESSAGE "))
            .wrap(Wrap { trim: false }),
        sections[1],
    );

    let suggestion_block = Block::bordered().title(" DID YOU MEAN: ");
    let suggestion_area = suggestion_block.inner(sections[2]);
    frame.render_widget(suggestion_block, sections[2]);
    if app.suggestions.is_empty() {
        frame.render_widget("No saved phrases yet", suggestion_area);
    } else {
        let slots = Layout::horizontal([Constraint::Fill(1); 5]).split(suggestion_area);
        for (index, suggestion) in app.suggestions.iter().enumerate() {
            let style = if app.suggestion == Some(index) {
                Style::default().fg(Color::Black).bg(Color::Green)
            } else {
                Style::default().fg(Color::White).bg(Color::DarkGray)
            };
            frame.render_widget(
                Paragraph::new(suggestion.text.as_str())
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true })
                    .style(style),
                slots[index].inner(Margin::new(1, 0)),
            );
        }
    }

    let mut lines = Vec::new();
    for (row, keys) in KEYS.iter().enumerate() {
        let mut spans = Vec::new();
        for (col, key) in keys.iter().enumerate() {
            let width = if row >= 3 { key.len().max(7) } else { 3 };
            let cell = format!(" {:^width$} ", key);
            let style = if app.suggestion.is_none() && row == app.row && col == app.col {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD)
            } else if *key == "ALERT CAREGIVER" {
                Style::default()
                    .fg(Color::White)
                    .bg(Color::Red)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White).bg(Color::DarkGray)
            };
            spans.push(Span::styled(cell, style));
            spans.push(Span::raw(" "));
        }
        lines.push(Line::from(spans));
        if row < KEYS.len() - 1 {
            lines.push(Line::raw(""));
        }
    }
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::bordered().title(" KEYBOARD "))
            .alignment(Alignment::Center),
        sections[3],
    );
    frame.render_widget(
        Paragraph::new("ARROWS/JOYSTICK: move    ENTER/PRESS: select    ESC: quit")
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::Gray)),
        sections[4],
    );
    frame.render_widget(
        Paragraph::new(app.notice.as_str())
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::Yellow)),
        sections[5],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let db = Connection::open_in_memory().unwrap();
        db.execute(
            "CREATE TABLE history (time TEXT NOT NULL, text TEXT NOT NULL)",
            [],
        )
        .unwrap();
        App::new(db, true).unwrap()
    }

    #[test]
    fn navigation_clamps_to_shorter_rows() {
        let mut app = app();
        app.col = 9;
        app.move_vertical(1);
        assert_eq!((app.row, app.col), (1, 8));
        app.move_vertical(1);
        assert_eq!((app.row, app.col), (2, 6));
        app.move_horizontal(1);
        assert_eq!(app.col, 6);
    }

    #[test]
    fn select_edits_message() {
        let mut app = app();
        app.select();
        assert_eq!(app.message, "q");
        app.row = 3;
        app.col = 0;
        app.select();
        assert_eq!(app.message, "q ");
        app.col = 1;
        app.select();
        assert_eq!(app.message, "q");
        app.col = 5;
        app.select();
        assert!(app.message.is_empty());
    }

    #[test]
    fn selecting_prediction_fills_message() {
        let mut app = app();
        history::record(&app.db, "Need water", Local::now()).unwrap();
        app.refresh().unwrap();
        app.move_vertical(-1);
        assert_eq!(app.suggestion, Some(0));
        app.select();
        assert_eq!(app.message, "Need water");
        assert_eq!(app.suggestion, None);
        let count: i64 = app
            .db
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn horizontal_suggestions_use_left_right_and_down_exits() {
        let mut app = app();
        history::record(&app.db, "Need water", Local::now()).unwrap();
        history::record(&app.db, "Help me", Local::now()).unwrap();
        app.refresh().unwrap();
        app.move_vertical(-1);
        app.move_horizontal(1);
        assert_eq!(app.suggestion, Some(1));
        app.move_vertical(-1);
        assert_eq!(app.suggestion, Some(1));
        app.move_vertical(1);
        assert_eq!(app.suggestion, None);
    }

    #[test]
    fn typing_and_prediction_selection_do_not_save_history() {
        let mut app = app();
        app.select();
        assert_eq!(app.message, "q");
        app.move_horizontal(1);
        app.select();
        assert_eq!(app.message, "qw");
        let count: i64 = app
            .db
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
        assert!(app.suggestions.is_empty());
    }

    #[test]
    fn caregiver_button_is_reachable_and_demo_does_not_send_or_save() {
        let mut app = app();
        app.message = "need water".into();
        for _ in 0..4 {
            apply_action(&mut app, Action::Down);
        }
        assert_eq!(KEYS[app.row][app.col], "ALERT CAREGIVER");
        apply_action(&mut app, Action::Select);
        assert_eq!(app.notice, "Demo mode: no caregiver alert sent");
        assert!(app.alert_result.is_none());
        assert_eq!(app.message, "need water");
        assert_eq!(
            app.db
                .query_row("SELECT COUNT(*) FROM history", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn caregiver_button_prevents_overlapping_requests() {
        let mut app = app();
        app.demo = false;
        let (_sender, receiver) = mpsc::channel();
        app.alert_result = Some(receiver);
        app.row = 4;
        app.select();
        assert_eq!(app.notice, "Caregiver alert already sending...");
        assert!(app.alert_result.is_some());
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod regression;
