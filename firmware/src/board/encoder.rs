//! The knob, which is not a quadrature encoder.
//!
//! **Adapted from teetotum-rs/firmware** (`teetotum/src/encoder.rs` at commit 1930984, MIT OR
//! Apache-2.0, (c) 2026 Stefan Grühn; see `docs/THIRD-PARTY.md`). Theirs: the finding that
//! each direction has a line of its own, and the shape of this driver, an interrupt that
//! latches into a counter. Changes here: position tracking, `PULSES_PER_REVOLUTION` and `Drop`
//! removed, the lines renamed by direction, and **the rule for what counts as a step
//! replaced**, for the reason below.
//!
//! Two pins reach the ESP32-S3 from the knob, and the obvious reading of them (channels A and
//! B, a quarter cycle apart) is wrong. Each direction of turn pulses exactly one of them:
//! **GPIO8 low and back for a click clockwise, GPIO7 for a click anticlockwise.** Something on
//! the board decodes the phases before these pins.
//!
//! # What counts as a click
//!
//! Upstream counts a step for any edge that finds its line low. On our board that counted a
//! clockwise click up and straight back down: the display read 25, 26, 25, 26. A recording of
//! the two lines (`src/bin/knobscan.rs`) showed why. A couple of hundred microseconds after a
//! line rises, the *other* line throws a train of spikes a few microseconds wide, and an
//! interrupt that happens to look during one sees that line low. A real click holds its line
//! low for at least 1 ms, even in a spin as fast as a hand manages; the longest spike recorded
//! is 61 microseconds. So a click is a
//! pulse that lasted, and the judging of that lives in `timer_core::knob`, where it is tested
//! against the recording. This file only feeds it.
//!
//! Upstream measured its own rule over-counting (37 to 41 steps a revolution against 30 by
//! polling) and left the cause open. These spikes may well be it.
//!
//! # An edge is latched, not looked for
//!
//! A pass of the main loop that redraws the face takes 40 to 60 ms (measured), and a click on
//! a fast spin is over in 1 ms. A loop that samples the pins steps straight over clicks whenever
//! it is busy, which is exactly when the knob is being turned. The edges are therefore caught
//! by the GPIO interrupt, and [`Encoder::poll`] collects what it counted. A pass through the
//! loop may take as long as it likes.
//!
//! # What this takes from the rest of the chip
//!
//! The ESP32-S3 has **one** GPIO interrupt for all of its pins, so an [`Encoder`] takes the
//! handler for the whole port. That is why it asks for [`Io`] rather than reaching for it
//! quietly. Anything else that wants a GPIO interrupt later has to share this handler.

use core::cell::RefCell;
use core::sync::atomic::{AtomicI32, Ordering};

use critical_section::Mutex;
use esp_hal::gpio::{Event, Input, Io};
use esp_hal::handler;
use esp_hal::time::Instant;
use timer_core::knob::PulseLine;

/// One of the knob's two lines, once it belongs to the interrupt.
struct Line {
    pin: Input<'static>,
    pulse: PulseLine,
}

impl Line {
    /// Deals with this line's share of an interrupt, and says whether a click just ended.
    fn service(&mut self, now_us: u64) -> bool {
        if !self.pin.is_interrupt_set() {
            return false;
        }
        // Cleared before the pin is read, never after: an edge that comes between the two then
        // raises the interrupt again, and the level it left behind gets looked at.
        self.pin.clear_interrupt();
        self.pulse.sample(self.pin.is_low(), now_us)
    }
}

struct Lines {
    clockwise: Line,
    anticlockwise: Line,
}

/// The lines, reachable from the interrupt handler and from nowhere else.
static LINES: Mutex<RefCell<Option<Lines>>> = Mutex::new(RefCell::new(None));

/// Clicks counted by the handler and not yet collected.
static STEPS: AtomicI32 = AtomicI32::new(0);

/// The knob.
pub struct Encoder {
    _taken: (),
}

impl Encoder {
    /// Takes the two direction lines, both of which rest high, and the GPIO interrupt with
    /// them. Build only one.
    pub fn new(
        io: &mut Io<'_>,
        mut clockwise: Input<'static>,
        mut anticlockwise: Input<'static>,
    ) -> Self {
        io.set_interrupt_handler(edge);

        critical_section::with(|cs| {
            clockwise.listen(Event::AnyEdge);
            anticlockwise.listen(Event::AnyEdge);
            // Whatever the pins did before anyone was listening is not a turn of the knob.
            clockwise.clear_interrupt();
            anticlockwise.clear_interrupt();
            STEPS.store(0, Ordering::Relaxed);

            LINES.borrow_ref_mut(cs).replace(Lines {
                clockwise: Line {
                    pin: clockwise,
                    pulse: PulseLine::new(),
                },
                anticlockwise: Line {
                    pin: anticlockwise,
                    pulse: PulseLine::new(),
                },
            });
        });

        Self { _taken: () }
    }

    /// Returns the clicks turned since the last call. Positive is clockwise.
    ///
    /// This reads a counter rather than a pin: a call that comes late collects everything
    /// that happened while it was away.
    pub fn poll(&mut self) -> i32 {
        STEPS.swap(0, Ordering::Relaxed)
    }

    /// Drops what the knob has done so far: the clicks not yet collected, which it returns
    /// for the log, and a click that is under way, which will not count when it ends.
    pub fn forget(&mut self) -> i32 {
        critical_section::with(|cs| {
            if let Some(lines) = LINES.borrow_ref_mut(cs).as_mut() {
                // The level is read as well: a line that fell a moment ago, whose edge has
                // not been served yet, is part of what came before.
                let now_us = Instant::now().duration_since_epoch().as_micros();
                for line in [&mut lines.clockwise, &mut lines.anticlockwise] {
                    // The pending flag is read first, so that an opening bounce that rises
                    // between the two reads is still seen as an edge waiting. A fall that
                    // lands between them is found low and disowned with the rest.
                    let unserved = line.pin.is_interrupt_set();
                    line.pulse.forget_at(line.pin.is_low(), unserved, now_us);
                }
            }
            STEPS.swap(0, Ordering::Relaxed)
        })
    }
}

#[handler]
fn edge() {
    let now_us = Instant::now().duration_since_epoch().as_micros();
    let mut steps = 0;

    critical_section::with(|cs| {
        let mut lines = LINES.borrow_ref_mut(cs);
        let Some(lines) = lines.as_mut() else {
            return;
        };
        if lines.clockwise.service(now_us) {
            steps += 1;
        }
        if lines.anticlockwise.service(now_us) {
            steps -= 1;
        }
    });

    if steps != 0 {
        STEPS.fetch_add(steps, Ordering::Relaxed);
    }
}
