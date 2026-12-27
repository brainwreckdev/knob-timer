# Contributing

Issues and pull requests are welcome. This is a small project built around one unit of the
Waveshare ESP32-S3-Knob-Touch-LCD-1.8, so a report of how another unit behaves (a boot log, a
`knobscan` recording) is as useful as code.

## Before you open a pull request

From the repository root:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all --check
```

and, if you touched anything the firmware builds, from `firmware/` after `. ~/export-esp.sh`:

```sh
cargo build --release --bins
cargo clippy --release --bins
cargo fmt --check
```

CI runs all of these. If the face changed, render it (`cargo run -p sim -- --screenshots
screenshots`), look at every PNG, and copy the six the documents use into `docs/faces/`; CI
compares them byte for byte.

## House rules

- **Behaviour goes in `timer-core`, looks in `timer-ui`, both `no_std`.** The simulator and
  the firmware only carry input in and pixels out, and must keep running the same logic and
  drawing the same face. A change that works in only one of them is in the wrong crate.
- **A host test with every behaviour.** `timer-core` takes time as elapsed milliseconds and
  input as values, never from a clock or a pin, so that everything it does can be tested on
  the desk.
- **Anything drawn is a field of `timer_ui::Face`.** Both front-ends redraw when the face
  changes and only then.
- **Say only what was seen.** "Works on the board" needs a log line or a person who watched
  it, and the README's Status table and `docs/design.md` Part A keep measured, borrowed and
  unknown apart. If a change makes one of their statements untrue, change the statement in
  the same pull request.
- **When the board surprises you, measure before fixing.** `firmware/src/bin/knobscan.rs` is
  the pattern: record, replay candidate rules on the desk, then fix.
- **Do not tidy `firmware/src/board/panel.rs`**, and do not bump the esp-* crates in
  `firmware/Cargo.toml` without a board on the desk: they are pinned as a set, and neither
  can be checked without the panel.
- Files adapted from teetotum-rs/firmware keep their attribution header;
  `docs/THIRD-PARTY.md` lists them. New third-party code or data needs a line there, and a
  licence that fits MIT OR Apache-2.0.

## Licence of contributions

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion
in this work by you shall be dual licensed as MIT OR Apache-2.0, without any additional terms
or conditions.
