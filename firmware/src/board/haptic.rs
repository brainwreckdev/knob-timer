//! The vibration motor, which is this device's only alarm.
//!
//! A DRV2605L at `0x5A`, on the same I2C bus as the touch controller, driving a linear resonant
//! actuator. The chip is a waveform player: it carries a ROM of effects, a byte in its
//! sequencer names one, and it plays up to eight in a row on its own once told to go. So
//! sounding the alarm is a handful of register writes and no waiting.
//!
//! What is known about the part on this board comes from teetotum-rs/firmware
//! (`teetotum/src/haptic.rs` and `docs/hardware/haptics.md` at commit 1930984, MIT OR
//! Apache-2.0, (c) 2026 Stefan Grühn; see `docs/THIRD-PARTY.md`), measured on their unit: the
//! start-up order below is theirs, the register names are the datasheet's (TI SLOS854), and
//! the code is ours. Three of their findings shape this file:
//!
//! - **GPIO38 is the driver's enable line**, which no pin list mentions. With it low the chip
//!   answers on the bus, accepts every write and moves nothing.
//! - **The device reset must never be written** (`0x80` to MODE). On this board the chip then
//!   leaves `0x5A` for `0x40` with part of its register map zeroed until the next boot. Every
//!   write to MODE here goes through `Mode`, which has no such value.
//! - The actuator is an LRA resonating near 161 Hz, and the chip has to be told so and
//!   calibrated against it before the ROM effects feel like anything.
//!
//! # Calibration buzzes
//!
//! Auto-calibration drives the motor for a fraction of a second, and nothing is stored between
//! boots yet, so **every boot starts with a short buzz**. Upstream keeps the three resulting
//! registers in flash and writes them back instead; that is the way out when it starts to
//! annoy. The results are logged for that day.

use esp_hal::Blocking;
use esp_hal::delay::Delay;
use esp_hal::gpio::Output;
use esp_hal::i2c::master::{Error, I2c};
use log::{info, warn};

/// Where the driver answers on the bus.
pub const ADDRESS: u8 = 0x5A;

const REG_STATUS: u8 = 0x00;
const REG_MODE: u8 = 0x01;
const REG_LIBRARY: u8 = 0x03;
/// First of the eight sequencer slots; an effect number goes in, `0x00` ends the sequence.
const REG_SEQUENCE: u8 = 0x04;
const REG_GO: u8 = 0x0C;
const REG_RATED_VOLTAGE: u8 = 0x16;
const REG_OD_CLAMP: u8 = 0x17;
const REG_CAL_COMP: u8 = 0x18;
const REG_CAL_BEMF: u8 = 0x19;
const REG_FEEDBACK: u8 = 0x1A;
const REG_CONTROL4: u8 = 0x1E;

/// FEEDBACK bit 7: the actuator is an LRA, not a motor with an off-centre weight.
const FEEDBACK_LRA: u8 = 0x80;
/// FEEDBACK bits 6..0 as the datasheet suggests for an actuator nobody has characterised: brake
/// factor and loop gain in the middle of their ranges. Calibration refines them.
const FEEDBACK_START: u8 = 0x36;
/// CONTROL4 bits 5..4: how long auto-calibration runs. Zero is the shortest, 150 to 350 ms.
const CONTROL4_CAL_TIME: u8 = 0x30;
/// STATUS bit 3: the last calibration or diagnostic did **not** pass.
const STATUS_FAILED: u8 = 0x08;

/// The ROM library written for LRAs.
const LIBRARY_LRA: u8 = 6;

/// Rated voltage and overdrive clamp, in the chip's units: its power-up defaults, which
/// upstream measured and drives at. About 3 V peak, with room above it on a 5 V rail if the
/// alarm ever needs to be stronger.
const DRIVE: (u8, u8) = (0x3E, 0x8C);

/// What MODE may be set to. The reset bit is deliberately not among them; see the module docs.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Mode {
    /// Play the sequencer when told to go. Writing it also leaves standby.
    InternalTrigger = 0,
    AutoCalibration = 7,
}

/// A pause in a sequence, in units of 10 ms, up to 1270 ms.
const fn wait(tens_of_ms: u8) -> u8 {
    0x80 | (tens_of_ms & 0x7F)
}

/// ROM effect 14, "Strong Buzz, 100%".
///
/// The datasheet's effect table gives no lengths. Measured on the board with
/// `src/bin/hapticscan.rs`, which times the chip's own GO bit: 1 strong click 65 ms, 14 strong
/// buzz 198 ms, 16 alert 986 ms, 47 buzz 247 ms, 52 pulsing strong 331 ms, 58 transition click
/// 513 ms.
const STRONG_BUZZ: u8 = 14;

/// The alarm: three strong buzzes, a beat apart. A phone buzzes once or twice.
///
/// Plays for 830 ms (measured), so it is long over before `timer_core::alert` asks again.
pub const FINISHED: &[u8] = &[STRONG_BUZZ, wait(12), STRONG_BUZZ, wait(12), STRONG_BUZZ];

pub struct Haptic<'d> {
    /// Held high for as long as the motor may be wanted.
    _enable: Output<'d>,
}

impl<'d> Haptic<'d> {
    /// Takes the enable line, raises it, and brings the chip up: out of standby, told it
    /// drives an LRA, calibrated against it, and pointed at the LRA library. **Buzzes once**,
    /// for the calibration.
    ///
    /// A failure is logged and not returned: a timer that cannot buzz still counts down.
    pub fn new(mut enable: Output<'d>, i2c: &mut I2c<'_, Blocking>, delay: &Delay) -> Self {
        enable.set_high();
        // The datasheet gives 250 us from enable to ready.
        delay.delay_millis(1);

        let mut haptic = Self { _enable: enable };
        match haptic.start(i2c, delay) {
            Ok(()) => {}
            Err(err) => {
                warn!("Haptic: no answer at {ADDRESS:#04x}: {err:?}. The alarm is silent");
                // The failure may have come part-way through, with a calibration running and
                // the chip left in its calibration mode, where a later "go" would calibrate
                // instead of play. Each step is tried whether or not the one before worked.
                let _ = i2c.write(ADDRESS, &[REG_GO, 0]);
                let _ = i2c.write(ADDRESS, &[REG_LIBRARY, LIBRARY_LRA]);
                let _ = haptic.set_mode(i2c, Mode::InternalTrigger);
            }
        }
        haptic
    }

    fn start(&mut self, i2c: &mut I2c<'_, Blocking>, delay: &Delay) -> Result<(), Error> {
        self.set_mode(i2c, Mode::InternalTrigger)?;
        i2c.write(ADDRESS, &[REG_RATED_VOLTAGE, DRIVE.0])?;
        i2c.write(ADDRESS, &[REG_OD_CLAMP, DRIVE.1])?;
        i2c.write(ADDRESS, &[REG_FEEDBACK, FEEDBACK_LRA | FEEDBACK_START])?;

        let control4 = self.read(i2c, REG_CONTROL4)?;
        i2c.write(ADDRESS, &[REG_CONTROL4, control4 & !CONTROL4_CAL_TIME])?;
        self.set_mode(i2c, Mode::AutoCalibration)?;
        i2c.write(ADDRESS, &[REG_GO, 1])?;
        // GO clears itself when the run is over. The shortest run is 150 to 350 ms.
        let mut waited_ms = 0;
        while self.read(i2c, REG_GO)? & 1 != 0 && waited_ms < 2000 {
            delay.delay_millis(10);
            waited_ms += 10;
        }

        let timed_out = self.read(i2c, REG_GO)? & 1 != 0;
        if timed_out {
            // Still running: stop it, or the mode change below happens under a run in progress.
            i2c.write(ADDRESS, &[REG_GO, 0])?;
        }

        let status = self.read(i2c, REG_STATUS)?;
        let (compensation, back_emf, feedback) = (
            self.read(i2c, REG_CAL_COMP)?,
            self.read(i2c, REG_CAL_BEMF)?,
            self.read(i2c, REG_FEEDBACK)?,
        );
        if timed_out {
            warn!(
                "Haptic: calibration did not end within {waited_ms} ms and was stopped \
                 (status {status:#04x}). The alarm may be weak or silent"
            );
        } else if status & STATUS_FAILED == 0 {
            info!(
                "Haptic: calibrated in {waited_ms} ms: compensation {compensation:#04x}, \
                 back-EMF {back_emf:#04x}, feedback {feedback:#04x}"
            );
        } else {
            warn!(
                "Haptic: calibration did not pass (status {status:#04x}, after {waited_ms} ms). \
                 Is GPIO38 really the enable line on this unit?"
            );
        }

        i2c.write(ADDRESS, &[REG_LIBRARY, LIBRARY_LRA])?;
        self.set_mode(i2c, Mode::InternalTrigger)
    }

    /// Starts a sequence of up to eight ROM effects and pauses, and returns at once; the chip
    /// plays it through on its own. A sequence still playing is replaced.
    pub fn play(&mut self, i2c: &mut I2c<'_, Blocking>, sequence: &[u8]) {
        if let Err(err) = self.try_play(i2c, sequence) {
            warn!("Haptic: could not play: {err:?}");
        }
    }

    fn try_play(&mut self, i2c: &mut I2c<'_, Blocking>, sequence: &[u8]) -> Result<(), Error> {
        i2c.write(ADDRESS, &[REG_GO, 0])?;
        let mut slot = REG_SEQUENCE;
        for &effect in sequence.iter().take(8) {
            i2c.write(ADDRESS, &[slot, effect])?;
            slot += 1;
        }
        if sequence.len() < 8 {
            i2c.write(ADDRESS, &[slot, 0x00])?;
        }
        i2c.write(ADDRESS, &[REG_GO, 1])
    }

    /// Whether a sequence is still playing: the chip clears GO itself at the end of one.
    pub fn is_playing(&mut self, i2c: &mut I2c<'_, Blocking>) -> Result<bool, Error> {
        Ok(self.read(i2c, REG_GO)? & 1 != 0)
    }

    /// Cuts short whatever is playing.
    pub fn stop(&mut self, i2c: &mut I2c<'_, Blocking>) {
        if let Err(err) = i2c.write(ADDRESS, &[REG_GO, 0]) {
            warn!("Haptic: could not stop: {err:?}");
        }
    }

    fn set_mode(&mut self, i2c: &mut I2c<'_, Blocking>, mode: Mode) -> Result<(), Error> {
        i2c.write(ADDRESS, &[REG_MODE, mode as u8])
    }

    fn read(&mut self, i2c: &mut I2c<'_, Blocking>, register: u8) -> Result<u8, Error> {
        let mut byte = [0u8; 1];
        i2c.write_read(ADDRESS, &[register], &mut byte)?;
        Ok(byte[0])
    }
}
