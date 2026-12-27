//! The touch controller, as far as a tap needs it.
//!
//! A CST816D on the I2C bus at `0x15`. The protocol facts, the two register constants with
//! their comments, and the reset timing are from teetotum-rs/firmware (`teetotum/src/touch.rs`
//! at commit 1930984, MIT OR Apache-2.0, (c) 2026 Stefan Grühn; see `docs/THIRD-PARTY.md`),
//! measured on the real board. The rest is ours.
//!
//! One six-byte burst from register `0x01` gives a gesture code, the number of fingers, then X
//! and Y as twelve bits each. What the timer gets is where the finger is, or nothing; taps,
//! double taps, holds and swipes are made of that by `timer_core::touch::TouchTracker`, which
//! decides swipes by travel rather than trusting the chip's gesture code (upstream found the
//! code arrives mid-touch, names only two wipes in three, and cannot be masked off).
//!
//! # The chip's frame is upside down
//!
//! The controller reports in the panel's mounting frame, which is turned half a circle from
//! the picture (upstream measured this; the panel itself needs the same correction, see
//! `panel.rs`). So `x' = 359 - x`, `y' = 359 - y`. **Verified on our unit on 2026-09-17:** a
//! tap on the label at the top of the face (y = 100) logged `finger down at (239, 67)`, one
//! at three o'clock logged `(309, 168)`, and swipes came out the way the finger went. The
//! first reading of every contact is logged for exactly this kind of check; the line shows
//! for a grip at the edge too, which is otherwise answered with nothing.
//!
//! # GPIO10
//!
//! Upstream lists GPIO10 as the touch reset and marks the row unverified: the chip answers
//! without ever being pulsed. But every upstream program that reads the touch screen drives
//! the pin high as a push-pull output, and its firmware pulses it at start-up. **No run exists
//! with the pin left floating**, and a reset line that floats low is a chip that never
//! answers. So this does what upstream's firmware does: pulse it once, then hold it high.
//!
//! # A failed read is not a reading
//!
//! Upstream polls this chip continuously and reports no failed reads. Other CST816 parts are
//! known to sleep and stop answering while nothing touches them, and whether this one ever
//! does is not known yet. A read that fails is reported as [`Reading::Failed`], and the caller
//! carries on as if it had not asked: fed to the tracker as "no finger", two failures either
//! side of a frame would split one press into two taps. Only once the chip has failed to
//! answer [`FAILURES_MEAN_EMPTY`] reads in a row is it taken to have nothing under it, so
//! that a chip which dozed off right after a lift cannot leave the finger down forever.
//!
//! Failures are counted and logged, sparsely. A dead or mis-wired controller looks exactly
//! like a screen nobody is touching, and the log is the only place the difference shows.
//!
//! The interrupt line (GPIO9) pulses rather than staying asserted, so the chip is polled.

use esp_hal::Blocking;
use esp_hal::delay::Delay;
use esp_hal::gpio::Output;
use esp_hal::i2c::master::{Error, I2c};
use log::{info, warn};
use timer_core::Point;

/// Where the controller answers on the bus.
pub const ADDRESS: u8 = 0x15;

/// First of the six contact registers: gesture, finger count, X high, X low, Y high, Y low.
const REG_STATUS: u8 = 0x01;
/// Identity register: `0xB4` a CST816T, `0xB5` a CST816S, `0xB6` the CST816D on this board.
const REG_CHIP_ID: u8 = 0xA7;

/// What the identity register reads on this board.
const CHIP_ID_CST816D: u8 = 0xB6;

/// This many failed reads in a row, and the chip is taken to have nothing under it.
pub const FAILURES_MEAN_EMPTY: u32 = 3;

/// One look at the touch screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// A finger, in the picture's frame.
    Finger(Point),
    /// Nothing on the glass.
    Empty,
    /// The controller did not answer. Not a reading: carry on as if nothing had been asked.
    Failed,
}

impl Reading {
    /// The finger, or `None` for no finger, which is what the tracker takes. A failed read
    /// counts as no finger here, so ask first.
    pub fn finger(self) -> Option<Point> {
        match self {
            Reading::Finger(at) => Some(at),
            Reading::Empty | Reading::Failed => None,
        }
    }
}

/// The touch controller. It shares its bus with the haptic driver, so the bus is lent to each
/// call rather than owned.
pub struct Touch<'d> {
    /// Held high for as long as the controller is in use.
    _reset: Output<'d>,
    /// Reads that have failed since start-up.
    failures: u32,
    /// Reads that have failed since the last one that did not.
    failures_in_a_row: u32,
    /// Whether the last reading that was one found a finger.
    down: bool,
}

impl<'d> Touch<'d> {
    /// Pulses the reset line, with upstream's timing, and keeps it high.
    pub fn new(mut reset: Output<'d>, delay: &Delay) -> Self {
        reset.set_low();
        delay.delay_millis(10);
        reset.set_high();
        delay.delay_millis(50);
        Self {
            _reset: reset,
            failures: 0,
            failures_in_a_row: 0,
            down: false,
        }
    }

    /// Asks the controller what it is, and says so in the log. Worth doing once at start-up:
    /// it is the only moment a missing controller announces itself.
    pub fn identify(&mut self, i2c: &mut I2c<'_, Blocking>) {
        let mut id = [0u8; 1];
        match i2c.write_read(ADDRESS, &[REG_CHIP_ID], &mut id) {
            Ok(()) if id[0] == CHIP_ID_CST816D => info!("Touch: CST816D answers at {ADDRESS:#04x}"),
            Ok(()) => warn!(
                "Touch: chip id {:#04x}, expected {CHIP_ID_CST816D:#04x}",
                id[0]
            ),
            Err(err) => warn!("Touch: no answer at {ADDRESS:#04x}: {err:?}"),
        }
    }

    /// Where the finger is right now, in the picture's frame. The first reading of every
    /// contact is logged, rotation applied, which is how the rotation gets checked.
    pub fn read(&mut self, i2c: &mut I2c<'_, Blocking>) -> Reading {
        let mut status = [0u8; 6];
        let reading = match i2c.write_read(ADDRESS, &[REG_STATUS], &mut status) {
            Ok(()) => {
                self.failures_in_a_row = 0;
                let [_gesture, fingers, x_high, x_low, y_high, y_low] = status;
                if fingers == 0 {
                    Reading::Empty
                } else {
                    // Twelve bits each: the low nibble of the high byte, then the low byte.
                    // The top bits of the high bytes carry the contact's own state, not
                    // position.
                    let x = (i32::from(x_high & 0x0F) << 8) | i32::from(x_low);
                    let y = (i32::from(y_high & 0x0F) << 8) | i32::from(y_low);
                    Reading::Finger(picture_frame(x, y))
                }
            }
            Err(err) => {
                self.note_failure(err);
                if self.failures_in_a_row >= FAILURES_MEAN_EMPTY {
                    Reading::Empty
                } else {
                    Reading::Failed
                }
            }
        };
        match reading {
            Reading::Finger(at) => {
                if !self.down {
                    info!("Touch: finger down at ({}, {})", at.x, at.y);
                }
                self.down = true;
            }
            Reading::Empty => self.down = false,
            Reading::Failed => {}
        }
        reading
    }

    /// Logs the first failure and then every time the count doubles: enough to see that reads
    /// fail and roughly how often, without a line a hundred times a second if they all do.
    fn note_failure(&mut self, err: Error) {
        self.failures = self.failures.saturating_add(1);
        self.failures_in_a_row = self.failures_in_a_row.saturating_add(1);
        if self.failures.is_power_of_two() {
            warn!(
                "Touch: {} failed reads so far, latest {err:?}",
                self.failures
            );
        }
    }
}

/// The controller's point turned into the picture's: half a circle round, and never outside
/// the panel whatever the chip reports.
fn picture_frame(x: i32, y: i32) -> Point {
    let last = timer_core::touch::PANEL_PX - 1;
    Point::new((last - x).clamp(0, last), (last - y).clamp(0, last))
}
