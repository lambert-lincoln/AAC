# Augmentative and Alternative Communication Module (AAC)

AAC is a communication aid for people who have difficulty speaking but can operate a joystick. Users can compose a message, select a suggested phrase, have the device read it aloud, or send a request for help to a caregiver over WhatsApp.

The application runs on a Raspberry Pi 4B and is written in Rust using Ratatui. Speech and phrase prediction work offline; WhatsApp alerts require an internet connection.

## Getting started

Install Rust and Cargo, then clone and run the project:

```sh
git clone https://github.com/lambert-lincoln/AAC.git
cd AAC
cargo run --release
```

On Raspberry Pi OS or Linux, install the speech engine first:

```sh
sudo apt install espeak-ng
```

On macOS, the application uses the built-in `say` command instead. The terminal needs at least 66 columns and 24 rows.

Use the arrow keys to navigate, Enter to select, and Esc to quit. From the top row of the keyboard, press Up to reach the **DID YOU MEAN** suggestions. Move left or right to select a phrase, press Enter to fill the message, or press Down to return to the keyboard. **SPEAK** reads the message aloud; **CLEAR** removes it.

## Hardware and joystick setup

The prototype uses a Raspberry Pi 4B, an ESP32 DevKit, a KY-023 analog joystick, a MAX98357A I²S amplifier and a 4 Ω, 3 W speaker.

Connect the joystick to the ESP32:

| Joystick pin | ESP32 pin |
| --- | --- |
| VCC | 3.3 V |
| GND | GND |
| VRx | GPIO34 |
| VRy | GPIO35 |
| SW | GPIO27 |

Connect the ESP32 to the Raspberry Pi with a data-capable USB cable. The ESP32 sketch sends joystick readings and button states over serial at 115200 baud:

```text
X: 0 | Y: 2048 | X- | Button: RELEASED
```

The Rust application maps `X-`/`X+` to left/right, `Y-`/`Y+` to up/down, and a center press to select. Holding a direction for 500 ms starts automatic repeat. For more reliable short presses, use `delay(20)` instead of `delay(150)` in the ESP32 sketch. Keep the joystick centered during startup calibration.

On the Raspberry Pi, specify the serial port explicitly when launching the application, including when using Raspberry Pi Connect:

```sh
AAC_SERIAL_PORT=/dev/ttyUSB0 cargo run --release
```

Automatic serial discovery is available but was unreliable on our tested Pi. If the port differs, find it with `ls /dev/ttyUSB* /dev/ttyACM* 2>/dev/null`. Close the Arduino Serial Monitor before launching AAC. If Linux denies serial access, run `sudo usermod -aG dialout "$USER"` and sign out and back in.

## Phrase prediction

The application keeps a local SQLite history in `data/history.db`. Each entry contains the message and its timestamp. Only nonempty messages selected with **SPEAK** are saved, including when speech playback fails. Typing, editing, selecting a suggestion, and sending a caregiver alert do not add history entries.

Suggestions are ranked using three factors:

- Frequency: how often a phrase has been used, normalized against the most frequent phrase.
- Time match: how closely the current time matches previous usage, using Gaussian similarity with a 120-minute width and circular distance across midnight.
- Recency: how recently the phrase was used, with inverse decay and a 24-hour constant.

```text
score = 0.4 * frequency + 0.4 * time_match + 0.2 * recency
```

Matching is case-insensitive. Phrases that start with the entered text take priority over phrases containing it elsewhere; up to five suggestions are shown.

To try the predictor with sample data:

```sh
cargo run -- --demo
```

Demo mode uses `data/mock.db` rather than personal history and disables caregiver alerts. To regenerate the sample history relative to the current time, run `cargo run -- --reset-demo`. Inspect the sample database with:

```sh
sqlite3 -header -column data/mock.db 'SELECT time, text FROM history ORDER BY time DESC LIMIT 15;'
```

## Caregiver alerts over WhatsApp

Connect a WhatsApp account in the KILAT dashboard and create a send-only API key. From the project directory, create a local configuration file:

```sh
cp -n .env.example .env
chmod 600 .env
nano .env
```

Set `KILAT_API_KEY` and `KILAT_TO_NUMBER` in `.env`. Use the recipient's country code followed by digits only. Do not commit credentials; `.env` is ignored by Git.

Run AAC and select **ALERT CAREGIVER** below the keyboard. The current message is sent through the KILAT WhatsApp API with an urgent-alert header. If the message is empty, AAC sends `I need assistance.` instead.

The HTTP request runs in a separate thread so the interface remains responsive. The status line reports whether KILAT accepted the request or returned an error. Only one alert can be in progress at a time. API acceptance does not confirm delivery to the caregiver.

## Testing

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --release --locked
cargo build --release --locked
python3 tests/terminal_smoke.py target/release/aac-keyboard
```

The Rust tests cover the interface, prediction and SQLite history, joystick input, and HTTP alert handling. The terminal smoke tests exercise navigation, demo isolation, reset behavior, and invalid arguments. Tests use temporary data and local HTTP servers rather than sending live WhatsApp messages.

Before a hardware demonstration, check joystick detection and reconnection, speaker output, display readability, and an authorized live caregiver alert. This is a prototype and should not be used as the sole means of emergency communication.
