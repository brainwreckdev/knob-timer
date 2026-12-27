# knob-timer

Rust countdown timer for the Waveshare ESP32-S3-Knob-Touch-LCD-1.8: a pomodoro today, growing
into a simple timer and a breathing pacer. This file is the operating manual for a coding
agent working in this repository. The commands in it were written and run on macOS; where a
step differs on Linux, `README.md` says how.

A machine may carry notes of its own in `CLAUDE.local.md` (ignored by git): where things are
on that machine and how its owner tracks work. Where that file says something more specific
than this one, follow it.

Read in this order, once per session:

1. This file, to the end.
2. `README.md`: what the device is, how it is built, flashed and backed up.
3. `docs/design.md`: Part A is the measured state of the device and the code, Part B the
   plan. Section B7 is the build order.

## 1. Start of a session

```sh
git status --short                     # know what is already changed before you add to it
cargo --version                        # if "command not found", see section 11
```

Work is tracked in GitHub issues. If the task has an issue, read it in full before editing.
Do not comment on an issue, open one or close one unless the user asks: tell the user what
you found instead.

## 2. Where things are

```
crates/timer-core    behaviour: the timer, the pomodoro cycle, the touch and knob rules.
                     no_std, no dependencies, runs on the host and on the chip.
crates/timer-ui      looks: `Face` (every value the picture depends on) and `draw`. no_std.
crates/sim           the same timer in a desktop window, and the screenshot renderer.
firmware/            the board. Its own cargo project on Espressif's compiler, with its own
                     lockfile; deliberately not a workspace member.
firmware/src/board/  drivers inherited from teetotum-rs/firmware: panel, display bus, touch,
                     haptic motor, knob. Each file's header says what was changed.
firmware/src/bin/    main.rs is the timer; knobscan.rs and hapticscan.rs are measuring tools.
docs/design.md       the design notes. docs/figures/ holds its SVG figures, docs/faces/ its
                     screenshots. docs/THIRD-PARTY.md lists what was borrowed and the fonts.
tools/               serial_log.py records the board's log; make_digits.py draws the clock's
                     digits from the font into crates/timer-ui/src/digits.rs (generated, do
                     not edit); check_panel_table.py checks panel.rs against its published
                     source; preview_design.py renders the design notes as GitHub would.
screenshots/         the simulator's output. Ignored by git; regenerate it, never commit it.
```

**Where a change goes:** if it changes what the timer *does*, it goes in `timer-core`. If it
changes what the screen *shows*, it goes in `timer-ui`. The simulator and the firmware only
carry input in and pixels out. A change that would only work in one of the two front-ends is
in the wrong crate.

## 3. Rules of the house

- **Behaviour in `timer-core`, looks in `timer-ui`, both `no_std`.** The simulator and the
  firmware must keep running the same logic and drawing the same face.
- `timer-core` takes time as elapsed milliseconds and input as `Input`. It never reads a
  clock or a pin. That is what keeps it testable: **add a host test with every behaviour.**
- **Anything drawn must be a field of `timer_ui::Face`.** Both front-ends redraw when the
  face changes and only then; a value drawn from anywhere else will never repaint.
- Both front-ends run one pass in the same order: `timer_core::advance` (the tick, then the
  alarm; when a countdown finishes it forgets the touches under way), then inputs (touch
  before knob), then `Alert::answered` (whether to cut a buzz short), then draw if the face
  changed. Each front-end also drops what it
  collected before a finish: the firmware its knob clicks and a click under way, the
  simulator that pass's keys, clicks and wheel turns. The firmware advances once more before
  its second touch reading. Keep them
  alike, and keep that start of the pass in `advance`, where it is tested.
- To see a UI change, render screenshots and read the PNGs (section 5). There is no other
  way to see the window from here.
- **Only what a log or the user has confirmed counts as working on the board.** Working so
  far, on the owner's unit: display, touch, knob, countdown, alarm (esp-hal 1.3 build,
  2026-12-26), and the whole pomodoro cycle with the alarm cut short when answered (in the
  `fast` test build, 2026-12-27); the README's Status table is the record. Do not write "works on the board"
  anywhere without a log line or the user's word.
- **When the board surprises you, measure before fixing.** `firmware/src/bin/knobscan.rs` is
  the pattern: flash a tiny recorder, read the data, replay candidate rules on the desk, then
  fix. The board code began as another project's measurements of a *different* unit, and
  ours has already differed once (the knob).
- Do not tidy values in `firmware/src/board/panel.rs`: its header says where each table
  comes from, and none of the values can be checked without the panel.
- The esp-* crates in `firmware/Cargo.toml` are pinned as a set on purpose. Do not bump them
  without the board on the desk and the user's agreement.
- Files adapted from teetotum keep their attribution header; `docs/THIRD-PARTY.md` lists them.
- Flashing replaces what is on the board. The README says how to back up both chips first;
  ask the user whether that has been done before the first flash of a board.

## 4. Build and test on the host

From the repository root:

```sh
cargo test --workspace                  # every line "test result: ok. N passed; 0 failed"
cargo clippy --workspace --all-targets  # no line starting with "warning:" or "error:"
cargo fmt --all --check                 # prints nothing; a non-empty diff means run cargo fmt --all
```

All three must pass before a piece of work is called done; CI runs the same three. Run `cargo test -p timer-core` alone while
iterating; it takes well under a second.

## 5. Look at the face

```sh
cargo run -p sim -- --screenshots screenshots
```

writes one PNG per state into `screenshots/`: `idle`, `running`, `paused`, `done`,
`short-break`, `break-over`, `long-break`, and `widest` and `narrowest` (the clock at its
widest and narrowest digits, for checking that text stays inside the ring). Read the PNGs
with the Read tool and look at them. The grey corners are the part of the square panel that
the round bezel hides: only the circle inside it is visible on the board.

`cargo run -p sim` opens the window on the desktop (needs SDL2, see the README); `--speed 60`
makes a minute pass in a second. An agent cannot see that window; use screenshots.

## 6. Recipe: change a behaviour

1. Read the issue, if there is one (section 1).
2. Write the host test first, in the `tests` module of the relevant `crates/timer-core/src/`
   file. Run `cargo test -p timer-core` and watch it fail for the right reason.
3. Implement, in `timer-core` for behaviour or `timer-ui` for looks (section 2).
4. Run all three commands of section 4 until they pass.
5. If the face changed: section 5, look at every PNG, then copy the six the documents use:
   `cp screenshots/{idle,running,paused,done,short-break,long-break}.png docs/faces/`.
6. Check the firmware still builds (section 7, first block). It shares the crates.
7. Ask the user before flashing. If they say yes, flash and read the log (section 7).
8. Update the documents (section 8), then finish (section 9).

## 7. The board

Build, from `firmware/` (it has its own toolchain; `espup` writes `~/export-esp.sh`, which
puts it on PATH):

```sh
cd firmware
. ~/export-esp.sh
cargo build --release --bins   # the ELF: target/xtensa-esp32s3-none-elf/release/knob-timer
cargo clippy --release --bins  # no warnings
cargo fmt --check              # prints nothing
```

A linker warning about a LOAD segment with RWX permissions is expected on this target.

**You cannot watch a monitor**, so do not use `cargo run --release` (it flashes and then
sits in an interactive monitor). Flash and record instead:

```sh
ls /dev/cu.usbmodem*                                     # the S3's port on macOS; /dev/ttyACM* on Linux
espflash flash --chip esp32s3 --port PORT target/xtensa-esp32s3-none-elf/release/knob-timer
python3 ../tools/serial_log.py PORT out.log --seconds 60 &   # needs pyserial
# wait, or ask the user to turn the knob and tap; then read out.log with the Read tool
kill $(lsof -t PORT)                                     # the logger holds the port: kill it before the next flash
```

- If the only port is `/dev/cu.usbserial-*`, the USB-C plug is upside down and you are
  talking to the board's second chip. Ask the user to turn the plug over.
- What a good boot log says, in order: `PSRAM: 8192 KiB`, `Touch: CST816D answers at 0x15`,
  `Face: slowest frame so far N ms`. Then every pass that collected knob clicks logs their
  net number (`Knob: +1`, `Knob: -1`, more on a fast spin),
  every contact `Touch: finger down at (x, y)` followed by what it became (`Tap`, `Hold`,
  `DoubleTap`, `swipe`; nothing for a contact that began at the rim or was under way when a
  countdown ended), and a click that lands while a finger is on the glass logs that it
  was ignored. A countdown that ends logs `Timer: Finished(..)` and `Alarm: buzz` (again at
  each repeat), and the input that answers it `Alarm: answered, motor told to stop` (the stop was asked for; the log
  cannot say that a buzz was playing).
- To see a whole cycle on the board, build and flash with `--features fast`: the countdown
  runs sixty times faster (a minute lasts a second), the alarm and the gestures keep real
  time, so a tap made in the last 20 seconds on the clock, or a hold in the last 36, comes
  too late and does nothing. That build ran a whole cycle on the owner's unit on 2026-12-27. The log says `Test build: ...` at start-up. Afterwards build again without the
  feature (both builds write the same ELF), flash that, check that the boot log has `knob-timer is up` and no
  `Test build:` line after it (a log that begins late proves nothing), and say in your report which of the two is on the board.
- Other programs for the board: `cargo build --release --bin knobscan` (records the knob's two
  lines edge by edge) and `--bin hapticscan` (plays the motor's effects and times them). Flash
  them the same way, with their own ELF name.
- Flashing replaces whatever is on the board (section 3). Only flash when the user has asked
  for it or agreed to it.

## 8. Keep the documents true

The documents are part of the work, not an afterthought. After a change:

- `README.md`, the Status table: update it when something starts or stops working on the
  board (with the user's confirmation, section 3).
- `docs/design.md`, Part A: update a number the moment a measurement changes it. Part B7: when
  a build step lands, say so in its line with the date. The thirteen decisions in Part B are
  answered; do not reopen one without the owner, and if one changes, record the new answer
  under the old with a date, as the existing entries do.
- Figures: the graph-shaped ones are Mermaid blocks in the page; edit them in place. The
  to-scale ones are SVG files in `docs/figures/`, hand-drawn on a 940-wide canvas with the
  classes defined in each file's `<style>` (`.bx` box, `.t` text, `.tm` muted text, `.tc`
  monospace, `.f-focus`/`.f-rest`/`.f-long` the phase colours). Edit the SVG text directly;
  keep every file self-contained, and do not add scripts or external references.
- The design notes are Markdown so that GitHub renders them in place. Do not turn them back
  into a built HTML page.
- To look at the rendered page from a shell:

  ```sh
  python3 tools/preview_design.py out.png          # macOS; needs pandoc, Google Chrome and the network
  sips -c 1600 1000 --cropOffset 1 0 out.png --out part0.png   # then 1601, 3201, ... for the rest
  ```

  Read the parts with the Read tool. Crop with an offset of at least 1: `sips` treats an
  offset of `0 0` as "centre the crop" and gives you the middle of the page instead of the
  top.

## 9. Finish a task

Go through every line. A task is not done until all of them are true.

1. The three host commands in section 4 pass, and the firmware builds (section 7).
2. Every new behaviour has a host test, and the face was looked at if it changed.
3. The documents say what is now true (section 8).
4. If the work had an issue, your report says so; commenting on it or closing it is the
   user's call unless they asked you to.
5. Anything you found but did not do is in your report to the user; file it as an issue
   only if they ask.
6. `git status --short` lists exactly the files you meant to change, and nothing under
   `screenshots/`, no `__pycache__`.
7. Report to the user: what changed, how it was verified, which issues it touches,
   and what needs the board or the user next.

## 10. Git

- **Commit and push only when the user asks.** Until then, leave the changes in the working
  tree and show `git status` in your report.
- When asked: one commit per piece of work, message in the repo's voice, a short line saying
  what changed as a fact, an area in front when it helps. Examples:
  `Knob: a click that lands while a finger is on the glass is the finger's doing`,
  `Design notes: Markdown instead of a built HTML page`.
- Never commit `screenshots/`, `*.bin` or `__pycache__`; `.gitignore` covers all three.
- The branch is `main`. Changes reach it by pull request; CI must pass.

## 11. When something goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| `cargo: command not found` | an agent's shell is often not a login shell, so rustup's directory is not on PATH | `export PATH="$HOME/.cargo/bin:$PATH"`; with rustup from Homebrew on macOS also `/opt/homebrew/opt/rustup/bin` |
| firmware build cannot find the linker or libclang | `~/export-esp.sh` not sourced (it sets LIBCLANG_PATH and the xtensa tools' PATH) | `. ~/export-esp.sh` in that shell |
| `espflash` reports an `esp32`, not an `esp32s3` | plug upside down | ask the user to turn the USB-C plug over |
| `espflash` cannot open the port | the logger holds it | `kill $(lsof -t PORT)` and retry |
| no `/dev/cu.usbmodem*` at all | board off or not plugged in | ask the user; do not guess |
| `Touch: ...` never appears in the log | touch not answering | measure (section 3), do not tidy the driver |
| a value is drawn but never updates | it is not a `Face` field | move it into `timer_ui::Face` |
| `sips` crop shows the middle of the page | offset `0 0` centres | use an offset of 1 |
| `tools/preview_design.py` fails | pandoc, Chrome or network missing | say so; the page still renders on GitHub |

## 12. Never

- Never write board facts you did not measure or read in a log.
- Never bump the esp-* crates or tidy `panel.rs`.
- Never commit or push without being asked; never commit `screenshots/`.
- Never mark something done that the user was supposed to try on the board. Say it is waiting.
