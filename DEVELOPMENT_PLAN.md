# AAC communicator: development plan

Current scope: Rust terminal keyboard, offline phrase history, five adaptive suggestions, and serial input from an ESP32 joystick. No model training or cloud services needed for the first predictor.

## 1. Prepare serial dependency (now)

- Add `serialport` with default features disabled to avoid Linux `libudev` build requirements.
- Keep existing arrow/Enter keyboard interaction for development.
- **Verify:** dependency resolves and existing app/tests still build.

## 2. Save completed phrases (complete)

- Add `rusqlite` with its `bundled` SQLite feature for easier cross-platform builds.
- Make one history row for each completed phrase the user chooses to speak, not for each individual keypress.
- Store `timestamp` (date + 24-hour time, including timezone) and `text` as the two fields. Display timestamp as `HH:MM` under the **Time** column; keep its full date internally so recency can be calculated.
- Use one local SQLite file. Retain duplicate phrases as separate events to measure frequency.
- **Verify:** speaking a phrase writes one row, restarting retains history, blank phrases are ignored.

## 3. Rank candidates offline (complete)

- Normalize text for grouping and matching (trim and case-insensitive comparison); preserve the original phrase for display/speech.
- Aggregate distinct phrases. Compute a score between 0 and 1 for each component:
  - `frequency`: phrase count divided by the highest count in history.
  - `time_match`: mean Gaussian similarity to each previous time of day, using 120 minutes as the standard deviation and circular 24-hour distance.
  - `recency`: `1 / (1 + hours_since_last_use / 24)`.
- Final score: `0.4 * frequency + 0.4 * time_match + 0.2 * recency`. Sort descending; break ties predictably; show up to 5 distinct phrases.
- **Verify:** repeated phrases rank higher, morning/night habits differ, recent choices affect scores, and empty history shows no suggestions.

## 4. Filter and display suggestions (complete)

- Display 5 selectable predictions above the QWERTY keyboard; keep arrow keys and Enter as the only required controls.
- With an empty input, show the global top 5 for the current time.
- With typed input, compare case-insensitively. Rank prefix matches first, then fill remaining slots with substring matches.
- Selecting a suggestion fills the message so the user can speak or edit it.
- **Verify:** arrow/Enter navigation can reach all five suggestions, matching works regardless of case, and the keyboard remains usable with no suggestions.

## 5. Connect the physical controller (implemented; on-device test pending)

- Read ESP32 serial telemetry at 115200 baud with `serialport`. Map X-/X+/Y-/Y+ and center press to the same commands as arrow keys and Enter.
- Debounce repeated telemetry, repeat held directions after 500 ms, and reconnect automatically after unplugging.
- **Verify:** automated input mapping tests pass; test the full USB path with the physical controller on the Raspberry Pi.

## Deferred

- IoT caregiver alerts, more advanced language prediction, and personalized models are separate stages after the local communicator works reliably.
