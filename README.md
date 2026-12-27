# knob-timer

A pomodoro timer for the Waveshare ESP32-S3-Knob-Touch-LCD-1.8, written in Rust. Turn the
knob to set a phase's minutes, tap the screen to start, pause and move on to the next phase,
hold to give up the phase and then the cycle. A simple timer and a breathing pacer are
planned as further modes; see [`docs/design.md`](docs/design.md).

**This project inherits its board-level code from
[teetotum-rs/firmware](https://github.com/teetotum-rs/firmware)** by Stefan Grühn, an open
firmware for the same board (MIT OR Apache-2.0). Without it, bringing the panel up would have
meant working out the board ourselves. What was taken and what was changed is listed under
[Provenance](#provenance-and-credits).

<img src="docs/faces/idle.png" width="180" alt="The idle face: focus 1 of 4, 25:00"> <img src="docs/faces/running.png" width="180" alt="The running face: 15:42 on a draining red ring">

## Status

| Part | State |
|---|---|
| Timer logic (`timer-core`) | Works. Tested on the host. |
| Face (`timer-ui`) | Works. Tested on the host and checked in screenshots. |
| Desktop simulator (`sim`) | Builds, renders screenshots and opens its window on macOS. Nobody has clicked through it yet. |
| Firmware (`firmware/`) | **Runs on the board** (first flashed 2026-09-16): display, touch, knob and the alarm work. The esp-* crates moved to the esp-hal 1.3 set on 2026-12-26; on that build the display, touch (tap, hold, double tap), the knob (also at full spin), a countdown from 1:00 to zero and the alarm were seen working the same day, in the log and by hand. On 2026-12-27 a whole cycle was run on the board in the test build that counts sixty times faster (below): four focuses, three short breaks and the long break in order, the round label counting up and starting over, an alarm left to nag five times, alarms answered by tap and by the knob, a buzz felt to stop part-way when answered, and the two-step hold; read in the log and confirmed by hand. A cycle at real speed has not been sat through. |

Measured on the board (the frame times again on the esp-hal 1.3 build, 2026-12-26): a frame
costs 44 ms when idle (with the current digits) and up to 59 ms while running (2026-12-27, current digits; about 22 ms of it the send at 40 MHz); the knob gives 30 clicks a revolution; the touch controller
has not failed a read in the logs so far, so it does not seem to sleep.

When the countdown ends the board buzzes: it has no speaker, so the vibration motor is the
alarm. Three strong buzzes, again every 2.5 s, five times. It stops at once when you turn, 0.6 s into a hold,
and about a third of a second after a tap, which is how long every tap waits to see whether
it is a double tap. A touch that was already under way when the countdown ended does not
count, nor does a turn of the knob from before it: answering the alarm takes a new one.
(When to stop is decided in `timer-core` and tested on the host; the stop itself is one call
in the firmware; a buzz was felt to stop part-way on the board on 2026-12-27.) The board also buzzes briefly at every start-up while the motor driver
calibrates itself; that goes away once the result is stored.

## Layout

```
crates/timer-core   the logic. no_std, no dependencies. Runs on the host and the chip.
crates/timer-ui     the face. Draws on anything embedded-graphics can draw on.
crates/sim          the timer in a desktop window.
firmware/           the board. Its own cargo project: different target, different compiler.
tools/              serial_log.py records the board's log; make_digits.py draws the clock's digits
                    from the font; check_panel_table.py checks the panel table against its
                    published source; preview_design.py renders the design notes as GitHub would.
docs/               design.md (the state of things and the plan), its figures and screenshots, notices.
```

The simulator and the firmware run the same `timer-core` and draw with the same `timer-ui`.
Work on behaviour and looks in the simulator; only what is about the board lives in
`firmware/`.

## Simulator

You need Rust 1.88 or newer and the SDL2 development files:

```sh
brew install sdl2                 # macOS
sudo apt install libsdl2-dev      # Debian, Ubuntu
cargo run -p sim
```

It was written on macOS on Apple Silicon. CI builds and tests it on Linux as well; the window
itself has only been opened on macOS, and Windows has not been tried.

| Board | Simulator |
|---|---|
| knob | mouse wheel, or arrow keys |
| tap | click, or Space |
| hold | hold the mouse button 0.6 s, or R |
| double tap | double click, or D |
| swipe | drag, or Shift + an arrow key |

Q quits.

`--speed 60` makes a minute pass in a second. `--screenshots DIR` writes one PNG per state
and exits. The grey corners are the part of the square panel that the round bezel hides.

```sh
cargo test --workspace                    # logic, face and simulator; links SDL2
cargo test -p timer-core -p timer-ui      # logic and face only; needs nothing but Rust
```

## Firmware

The ESP32-S3 is an Xtensa chip. Upstream Rust knows the Xtensa targets by name but cannot
build for them yet, so Espressif's fork of the compiler is still what builds this. `espup`
installs it next to your normal toolchain as the `esp` channel. The esp-* crates in use need
version 1.100 of it or newer.

```sh
# once
cargo install espup --locked      # or a prebuilt binary: https://github.com/esp-rs/espup/releases
espup install --targets esp32s3   # installs the compiler and writes ~/export-esp.sh
cargo install espflash --locked   # or: brew install espflash, or a binary: https://github.com/esp-rs/espflash/releases

# every new shell: puts the Xtensa tools on PATH and sets LIBCLANG_PATH
. ~/export-esp.sh

cd firmware
cargo build --release
```

If `espup` is not found after installing it, `~/.cargo/bin` is not on your PATH (it is not
when rustup comes from Homebrew); call it as `~/.cargo/bin/espup`.
`firmware/rust-toolchain.toml` selects the `esp` channel, so plain `cargo` does the right
thing inside that directory. `espup uninstall` removes the toolchain again;
`~/export-esp.sh` is yours to delete. These steps were run on macOS; CI runs the same build
on Linux. The serial port is `/dev/cu.usbmodem*` on macOS and `/dev/ttyACM*` on Linux, where
your user usually has to be in the `dialout` group to open it (not tried here).

### Before the first flash: back up the factory firmware

Flashing replaces the demo the board ships with. Waveshare publishes factory images on its
[wiki page](https://www.waveshare.com/wiki/ESP32-S3-Knob-Touch-LCD-1.8), but they need not
match what your board shipped with; your own dump is the only exact way back. The board has
two chips; save both.

```sh
espflash board-info                                              # which chip is on the wire?
espflash read-flash -B 921600 0 0x1000000 factory-esp32s3.bin   # the S3 has 16 MB
# turn the USB-C plug over, then:
espflash read-flash -B 921600 0 0x400000 factory-esp32.bin      # the ESP32 has 4 MB
```

The baud rate matters: upstream found the default times out on a 16 MB read, and that
`-B 921600` takes about four minutes. `*.bin` is ignored by git. Keep the files somewhere
safe. Writing them back has a catch of its own (upstream found that one 16 MB write times out
and that writing just the two slices holding data works), described in upstream's
[backup notes](https://github.com/teetotum-rs/firmware/blob/main/backup/README.md).

### The USB-C plug has two sides

Both chips run all the time. The plug's orientation only decides which one's serial port
reaches the USB socket: one way up it is the ESP32-S3 (native USB, `/dev/cu.usbmodem*`), the
other way it is the classic ESP32 through a CH340 bridge. This firmware is for the S3. If
`espflash` reports an `esp32`, turn the plug over.

### Flash and watch the log

```sh
cd firmware
cargo run --release
```

What to look for in the log, in order: `PSRAM: 8192 KiB`, `Touch: CST816D answers at 0x15`,
then `Face: slowest frame so far N ms`, the time one frame takes to draw and send (the touch
screen is read once in between, so it goes unread for about two thirds of that at most).
After that every pass that collected knob clicks logs their net number, `Knob: +1`, `-1`,
or more on a fast spin, every
contact `Touch: finger down at (x, y)`, and what it became: `Touch: Tap(...) -> Started(Focus)`,
`Hold -> PhaseReset`, `DoubleTap(...)`, or `swipe Right`. A contact that began at the rim, or
was under way when a countdown ended, becomes nothing and has no second line. A click that lands while a finger
is on the glass is logged as ignored: touching the screen nudges the knob. When a countdown
ends the log says `Timer: Finished(Focus)` and `Alarm: buzz`, again at each repeat, and when
a tap, a hold or a turn answers it, `Alarm: answered, motor told to stop` (not for a turn in the
very pass the countdown ended in, whose one buzz is left to play out). That line says the
stop was asked for, whether or not a buzz was playing just then; if the motor driver did not
take it, `Haptic: could not stop` comes just before.

To record the log to a file instead of watching it (which is what a script or a coding agent
has to do), use [`tools/serial_log.py`](tools/serial_log.py); it needs `pip install pyserial`. `firmware/src/bin/knobscan.rs` is a second
program for the board: it records the knob's two lines edge by edge, and is how the knob's
habit of spiking its idle line was found. Flash it with `cargo run --release --bin knobscan`.
`hapticscan` is a third: it plays the motor's effects and times each one.

### A test build that runs sixty times faster

A whole cycle of four focuses and their breaks is 2 h 10 min at the default lengths. To watch
all of it on the board, build the timer with the `fast` feature:

```sh
cd firmware
cargo run --release --features fast
```

In that build a minute of the countdown lasts a second, so the cycle takes a little over two
minutes plus the time you take to answer each alarm. Only the countdown is faster: the alarm
still repeats every 2.5 s, and the times that make a tap, a double tap and a hold, and the
knob's, are the real ones, as in the simulator under `--speed 60`. The clock jumps a few
seconds at a time, because one pass of the loop (a frame of 44 to 60 ms, see Status, and a
10 ms rest) is sixty times as long for the countdown. One thing does differ from the plain
build while a countdown runs: every pass draws a frame, so the touch screen is read twice a
frame and not every 10 ms, and a very short tap is easier to miss and a quick double tap
easier to take for one. And a tap still takes effect a third of a second after it is made
and a hold after 0.6 s, which is about 20 and 36 seconds on this build's clock: a tap or a
hold made later than that before the end does nothing, as any touch under way at the end
does nothing. The log says
`Test build: the countdown runs 60 times faster, a minute lasts a second` once at start-up.

This build ran on the board once, on 2026-12-27: a whole cycle in about three minutes
with the alarms answered at leisure, 59 ms for the slowest frame. Whether short taps are in
fact missed more often in it was not measured; that is read from the code.

It is not a build to leave on the board. Both builds write the same file, so build again
without the feature before flashing (`cargo run --release`), and check the log from its
start: it has the line `knob-timer is up` and no `Test build:` line after it.

## Hardware notes

The pin table is in [`firmware/src/board/mod.rs`](firmware/src/board/mod.rs). In short: a
360 x 360 ST77916 panel on QSPI, a CST816D touch controller and a DRV2605L haptic driver on
one I2C bus, and a knob that is not a quadrature encoder (one pulse line per direction, 30
clicks a revolution, no push). No speaker and no RTC chip. There is a DAC with a 3.5 mm jack and a microphone, but
upstream found them owned by the board's second microcontroller, a classic ESP32 doing
Bluetooth audio, which runs its own firmware regardless of ours.

## Provenance and credits

The timer itself (`crates/`) is written here. The knowledge of the board in `firmware/` was
inherited from **[teetotum-rs/firmware](https://github.com/teetotum-rs/firmware)**, Stefan
Grühn's open firmware for this same board, licensed MIT OR Apache-2.0, taken at commit
`1930984` on 2026-09-16:

| From teetotum | In this repo | What was done |
|---|---|---|
| the panel's init table (186 entries; its 181 manufacturer register writes are the ones Espressif publishes under Apache-2.0 in esp-bsp, see [`docs/THIRD-PARTY.md`](docs/THIRD-PARTY.md)) | `firmware/src/board/panel.rs` | copied |
| the QSPI display bus and its protocol findings | `firmware/src/board/display.rs` | adapted |
| the knob driver's shape (an interrupt that latches into a counter) | `firmware/src/board/encoder.rs` | adapted; the counting rule replaced after it miscounted on our unit |
| the measured pin table, the touch and motor protocols, the bring-up order | `firmware/src/board/mod.rs`, `touch.rs`, `haptic.rs`, `src/bin/main.rs` | facts restated, code written here |

Every file that carries their code says so in its header and lists its changes, as their
licence asks; both licence texts are kept in `docs/`. The full account, including the fonts
the face uses, is in [`docs/THIRD-PARTY.md`](docs/THIRD-PARTY.md).

## Contributing

Issues and pull requests are welcome; [`CONTRIBUTING.md`](CONTRIBUTING.md) has the few house
rules. The project is one person's, built for one unit of the board, so reports from other
units are worth as much as code. [`CLAUDE.md`](CLAUDE.md) is the same set of rules written as
an operating manual for coding agents, which did much of the work here.

## Licence

Licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE))
- MIT license ([`LICENSE-MIT`](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this work by you shall be dual licensed as above, without any
additional terms or conditions.

The files inherited from teetotum-rs/firmware carry that project's own copyright under the
same two licences. The panel's register values are Espressif's, under Apache-2.0. The fonts
have licences of their own: the clock's digits are Wix Madefor Display under the SIL Open Font
License 1.1, the text is X11 Helvetica under the Adobe/DEC notice. All of it is set out in
[`docs/THIRD-PARTY.md`](docs/THIRD-PARTY.md), which also says what to pass on with a built
image.
