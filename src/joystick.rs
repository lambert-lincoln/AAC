use std::{
    io::{self, BufRead, BufReader},
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

use serialport::SerialPortType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    Select,
}

const BAUD: u32 = 115_200;
const REPEAT_DELAY: Duration = Duration::from_millis(500);
const REPEAT_INTERVAL: Duration = Duration::from_millis(150);

pub fn start(sender: Sender<Action>) {
    thread::spawn(move || {
        loop {
            if let Some(name) = serial_port() {
                if let Ok(port) = serialport::new(name, BAUD)
                    .timeout(Duration::from_secs(1))
                    .open()
                {
                    let mut reader = BufReader::new(port);
                    let mut state = State::new();
                    loop {
                        let mut line = String::new();
                        match reader.read_line(&mut line) {
                            Ok(0) => break,
                            Ok(_) => state.update(&line, Instant::now(), &sender),
                            Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
                            Err(_) => break,
                        }
                    }
                }
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}

fn serial_port() -> Option<String> {
    if let Ok(name) = std::env::var("AAC_SERIAL_PORT") {
        if !name.is_empty() {
            return Some(name);
        }
    }
    serialport::available_ports()
        .ok()?
        .into_iter()
        .find(|port| {
            port.port_name.starts_with("/dev/ttyUSB")
                || port.port_name.starts_with("/dev/ttyACM")
                || (port.port_name.starts_with("/dev/cu.")
                    && matches!(&port.port_type, SerialPortType::UsbPort(_)))
        })
        .map(|port| port.port_name)
}

// Parses the existing ESP32 sketch's "X: ... | Y: ... | X- | Button: RELEASED" output.
fn parse(line: &str) -> Option<(Option<Action>, bool)> {
    let mut fields = line.trim().split('|');
    if !fields.next()?.trim().starts_with("X:") || !fields.next()?.trim().starts_with("Y:") {
        return None;
    }
    let direction = match fields.next()?.trim() {
        "X-" | "LEFT" => Some(Action::Left),
        "X+" | "RIGHT" => Some(Action::Right),
        "Y-" | "UP" => Some(Action::Up),
        "Y+" | "DOWN" => Some(Action::Down),
        "CENTER" => None,
        _ => return None,
    };
    let pressed = match fields.next()?.trim().strip_prefix("Button:")?.trim() {
        "PRESSED" => true,
        "RELEASED" => false,
        _ => return None,
    };
    Some((direction, pressed))
}

struct State {
    direction: Option<Action>,
    held_since: Instant,
    last_move: Instant,
    pressed: bool,
}

impl State {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            direction: None,
            held_since: now,
            last_move: now,
            pressed: false,
        }
    }

    fn update(&mut self, line: &str, now: Instant, sender: &Sender<Action>) {
        let Some((direction, pressed)) = parse(line) else {
            return;
        };

        if direction != self.direction {
            self.direction = direction;
            self.held_since = now;
            self.last_move = now;
            if let Some(action) = direction {
                let _ = sender.send(action);
            }
        } else if let Some(action) = direction {
            if now.duration_since(self.held_since) >= REPEAT_DELAY
                && now.duration_since(self.last_move) >= REPEAT_INTERVAL
            {
                self.last_move = now;
                let _ = sender.send(action);
            }
        }

        if pressed && !self.pressed {
            let _ = sender.send(Action::Select);
        }
        self.pressed = pressed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn maps_all_directions_and_center_press() {
        let (sender, receiver) = mpsc::channel();
        let mut state = State::new();
        let now = Instant::now();
        for (index, (label, expected)) in [
            ("X-", Action::Left),
            ("X+", Action::Right),
            ("Y-", Action::Up),
            ("Y+", Action::Down),
        ]
        .into_iter()
        .enumerate()
        {
            let time = now + Duration::from_millis(index as u64 * 50);
            state.update(
                "X: 2048 | Y: 2048 | CENTER | Button: RELEASED",
                time,
                &sender,
            );
            let line = format!("X: 0 | Y: 4095 | {label} | Button: RELEASED");
            state.update(&line, time, &sender);
            assert_eq!(receiver.try_recv().unwrap(), expected);
        }
        state.update(
            "X: 2048 | Y: 2048 | CENTER | Button: PRESSED",
            now + Duration::from_millis(250),
            &sender,
        );
        state.update(
            "X: 2048 | Y: 2048 | CENTER | Button: PRESSED",
            now + Duration::from_millis(300),
            &sender,
        );
        assert_eq!(
            receiver.try_iter().collect::<Vec<_>>(),
            vec![Action::Select]
        );
    }

    #[test]
    fn held_direction_repeats_only_after_delay() {
        let (sender, receiver) = mpsc::channel();
        let mut state = State::new();
        let now = Instant::now();
        let line = "X: 4095 | Y: 2048 | X+ | Button: RELEASED";
        state.update(line, now, &sender);
        state.update(line, now + Duration::from_millis(150), &sender);
        state.update(line, now + Duration::from_millis(550), &sender);
        assert_eq!(
            receiver.try_iter().collect::<Vec<_>>(),
            vec![Action::Right, Action::Right]
        );
    }
}
