# AAC Keyboard

Minimal QWERTY keyboard for an arrow-key remote or joystick, built with Rust and Ratatui.

## Run

```sh
cargo run --release
```

Use **arrow keys** to move, **Enter** to select, and **Esc** to exit.

**For joystick operation on the Raspberry Pi, explicitly specify the ESP32 serial port when launching the crate:**

```sh
AAC_SERIAL_PORT=/dev/ttyUSB0 cargo run --release
```

Replace `/dev/ttyUSB0` with the actual ESP32 port if different (see below). Use this launch command for joystick operation in both local terminals and Raspberry Pi Connect.

From the top keyboard row, press **Up** to enter **DID YOU MEAN:** suggestions. Use **Left/Right** to choose a phrase, **Enter** to fill the message, and **Down** to return to the keyboard. Select **Speak** to say and save it.
The bottom row contains Space, Backspace, punctuation, Speak, and Clear.

## ESP32 joystick over USB

Connect the ESP32 to the Raspberry Pi with a data-capable USB cable. The joystick uses **GPIO34 (X)**, **GPIO35 (Y)**, and **GPIO27 (center press)**, with VCC at **3.3V** and common GND.

The existing ESP32 Arduino test sketch works as-is: it streams lines like `X: 0 | Y: 2048 | X- | Button: RELEASED` at **115200 baud**. The Rust app maps `X-` to Left, `X+` to Right, `Y-` to Up, `Y+` to Down, and `Button: PRESSED` to Enter/select. Return to center to make another single move, or hold a direction for automatic repeat after 500 ms. For reliable short button presses, change the ESP32 sketch's `delay(150)` to `delay(20)`. Leave the joystick centered during ESP32 startup calibration.

The app supports automatic USB serial discovery and reconnection, but automatic discovery did not work reliably on the tested Raspberry Pi. For joystick operation, explicitly set `AAC_SERIAL_PORT` when launching the crate:

```sh
AAC_SERIAL_PORT=/dev/ttyUSB0 cargo run --release
```

Find your actual port with `ls /dev/ttyUSB* /dev/ttyACM* 2>/dev/null`. Close the Arduino Serial Monitor before running the Rust app. If Linux denies access, add your account to the `dialout` group using `sudo usermod -aG dialout "$USER"` and sign out and back in.

## WhatsApp caregiver alert

Connect your WhatsApp account in the Kilat dashboard and create a send-only API key. From the project directory:

```sh
cp -n .env.example .env
chmod 600 .env
nano .env
cargo run --release
```

Set `KILAT_API_KEY` and `KILAT_TO_NUMBER` (country code, digits only). The `.env` file is ignored by Git. Navigate to **ALERT CAREGIVER** below the keyboard using the arrows or joystick, then press Enter or the joystick center button. This sends the current typed message through Kilat in a separate thread, keeping the keyboard responsive. The alert starts with `⚠️ *URGENT ALERT FROM PATIENT* ⚠️` on its own line, followed by the message (or `I need assistance.` if the message is blank). No separate GPIO button or `rppal` is required. The status line reports API acceptance or failure; acceptance does not confirm WhatsApp delivery. Additional requests are blocked while an alert is sending. Demo mode does not send alerts.

## Test the predictions

```sh
cargo run -- --demo
```

This opens `data/mock.db`, a seeded SQLite history with randomized timestamps and 1–3 word assistance requests. The database contains repeated phrases with deliberately different **frequency, time match, and recency** profiles. The five highest-ranked suggestions appear horizontally.

To regenerate the demo with time patterns relative to the current local time:

```sh
cargo run -- --reset-demo
```

To inspect the underlying rows:

```sh
sqlite3 -header -column data/mock.db 'SELECT time, text FROM history ORDER BY time DESC LIMIT 15;'
```

Normal mode (`cargo run`) stores completed messages in `data/history.db`. The `history` table has two columns: `time` (full date and 24-hour time with timezone) and `text` (with surrounding whitespace removed). A row is added only when **Speak** is selected with a nonempty message, even if the OS has no speech engine installed. Typing, correcting, clearing, or selecting a suggestion does not save an input. Existing databases may still contain the unused `input_events` table created by an earlier version; it receives no new rows.

Scores use normalized frequency, Gaussian similarity to historical times (120-minute width, wrapping at midnight), and inverse recency decay (24-hour constant):

`score = 0.4 * frequency + 0.4 * time_match + 0.2 * recency`

Case-insensitive matching prefers phrases that start with the entered text, then fills remaining slots with phrases containing it elsewhere.

On macOS, **Speak** uses the built-in `say` command. On Raspberry Pi OS/Linux, install `espeak-ng` first:

```sh
sudo apt install espeak-ng
```

Requires a terminal at least 66 columns by 24 rows. The predictor works entirely offline.

## Prototype verification

Run from the project directory:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --release --locked
cargo build --release --locked
python3 tests/terminal_smoke.py target/release/aac-keyboard
```

The 61 Rust tests cover:

| Area | Tests | What is verified |
| --- | ---: | --- |
| AAC application and TUI | 21 | Navigation, editing, suggestions, rendering, speech history, worker isolation and alert states |
| Prediction and SQLite | 16 | Scoring formula, ranking, time-of-day matching, malformed rows, persistent history and demo isolation |
| ESP32 input | 9 | Serial parsing, direction mapping, button transitions, center idle and repeat timing |
| Kilat API | 15 | Exact HTTP payload and authorization, missing credentials, invalid recipients, local HTTP responses, connection failure and timeout |

The POSIX terminal smoke script adds four end-to-end scenarios: invalid CLI argument handling; keyboard navigation through Speak and Alert Caregiver; demo safety and isolation; and demo reset. It launches the compiled binary in a real pseudo-terminal, uses a temporary SQLite database, substitutes a harmless speech executable, and explicitly disables live credentials and hardware access. The HTTP integration tests use a loopback server, not the Kilat service.

Before the physical demonstration, manually verify on the Raspberry Pi: USB joystick detection and reconnection, audible speech through the speaker, display readability, and one authorized live caregiver alert with working Internet and credentials. HTTP acceptance is not proof of WhatsApp delivery. Do not rely on the prototype as the sole emergency communication method.
