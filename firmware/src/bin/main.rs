//! The pomodoro timer on the board: the knob sets a phase's minutes, a tap starts, pauses and
//! answers the alarm, a hold gives up the phase and then the cycle.
//!
//! Everything about the timer is in `timer-core` and everything about its face in `timer-ui`.
//! This file brings the board up and then does four things in a loop: move time forward,
//! read the touch screen, collect the knob, and redraw when the face has changed.
//!
//! The bring-up sequence (DMA buffers, QSPI pins, panel init and the waits around it, PSRAM)
//! follows teetotum-rs/firmware's `firmware/src/bin/knob.rs` and `teetotum/src/screen.rs` at
//! commit 1930984 (MIT OR Apache-2.0, (c) 2026 Stefan Grühn; see `docs/THIRD-PARTY.md`), which
//! run on this board. Changed here: the DMA buffers are set up the esp-hal 1.3 way, and the PSRAM
//! clock is named. The loop is ours.

#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::Blocking;
use esp_hal::clock::CpuClock;
use esp_hal::delay::Delay;
use esp_hal::gpio::{Input, InputConfig, Io, Level, Output, OutputConfig, Pull};
use esp_hal::i2c::master::{Config as I2cConfig, I2c, SoftwareTimeout};
use esp_hal::psram::{Psram, PsramConfig, PsramMode, SpiRamFreq};
use esp_hal::spi::master::{Config as SpiConfig, Spi};
use esp_hal::time::{Duration, Instant, Rate};
use esp_hal::{dma_rx_buffer, dma_tx_buffer};
use knob_timer_firmware::board::display::{DisplayBus, DisplayReset};
use knob_timer_firmware::board::encoder::Encoder;
use knob_timer_firmware::board::framebuffer::{self, Framebuffer};
use knob_timer_firmware::board::haptic::{self, Haptic};
use knob_timer_firmware::board::panel::{INIT_COMMANDS, POST_INIT_COMMANDS};
use knob_timer_firmware::board::touch::{Reading, Touch};
use log::{error, info, warn};
use st77916::{ColorMode, DisplaySize, St77916};
use timer_core::alert::Alert;
use timer_core::touch::{Touch as Touched, TouchTracker};
use timer_core::{Event, Input as TimerInput, Pomodoro};
use timer_ui::Face;

const DISPLAY_SIZE: DisplaySize =
    DisplaySize::new(framebuffer::WIDTH as u16, framebuffer::HEIGHT as u16);

/// How much one SPI transfer carries: thirty rows of the picture.
///
/// esp-hal moves at most 32736 bytes in one DMA transfer, and the bus copies each piece into
/// a DMA buffer of this size in internal RAM before sending it. This is the size upstream
/// uses.
const TRANSFER_BYTES: usize = framebuffer::WIDTH * 30 * 2;

/// The display's clock.
///
/// Upstream measured this path at 40 MHz: 20.84 ms a frame, 12.96 ms of it on the wire and the
/// rest copying out of PSRAM. It also runs clean at 80 MHz there. 40 is plenty for a face that
/// changes once a second, and leaves margin; 80 MHz has not been tried on this board.
const DISPLAY_CLOCK: Rate = Rate::from_mhz(40);

/// How long the loop rests between passes. The knob does not depend on it (its edges are
/// latched by interrupt); the touch screen is polled at this rate.
const LOOP_MS: u32 = 10;

/// How many times faster than the clock the countdown runs. One, unless this is a test build
/// (`--features fast`), where a minute lasts a second and a whole cycle of four focuses takes
/// a little over two minutes: that is what lets a person see all of it on the board. The
/// alarm, the touch screen and the knob keep real time in either build, as they do in the
/// simulator under `--speed`.
const SPEED: u32 = if cfg!(feature = "fast") { 60 } else { 1 };

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
fn main() -> ! {
    esp_println::logger::init_logger_from_env();
    // Nothing here allocates; the display driver crate links `alloc`, and a program that links
    // it must name an allocator.
    esp_alloc::heap_allocator!(size: 32 * 1024);

    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    let mut delay = Delay::new();

    // Dark until the first picture is in the panel: after a reset it still holds whatever it
    // showed last.
    let mut backlight = Output::new(peripherals.GPIO47, Level::Low, OutputConfig::default());

    // The picture lives in external RAM. The PSRAM on this module is the octal kind.
    //
    // The clock is named rather than left to the default: esp-hal 1.3 raised its default from
    // 40 to 80 MHz, and it does no timing tuning. 40 MHz is what this board has been seen
    // running at. A marginal PSRAM would not show in the log, only as a damaged picture.
    let psram = Psram::new(
        peripherals.PSRAM,
        PsramConfig {
            mode: PsramMode::OctalSpi,
            ram_frequency: SpiRamFreq::Freq40m,
            ..Default::default()
        },
    );
    let (psram_start, psram_size) = psram.raw_parts();
    info!("PSRAM: {} KiB at {:p}", psram_size / 1024, psram_start);
    // Checked before the slice is built: a PSRAM that did not come up reports a null start
    // and no bytes, and a slice must not be made of that.
    if psram_size < framebuffer::BYTES {
        halt(&mut delay, "PSRAM: not enough external RAM for a picture");
    }
    // SAFETY: the PSRAM is mapped for as long as `psram` lives, which is forever because
    // `main` never returns; this runs once, and nothing else is handed a pointer into it.
    let memory: &'static mut [u8] =
        unsafe { core::slice::from_raw_parts_mut(psram_start, psram_size) };
    let Some(mut frame) = Framebuffer::new(memory) else {
        halt(&mut delay, "PSRAM: not enough external RAM for a picture");
    };

    // The display: QSPI on SPI2, chip select by hand, see `board::display`.
    let dma_rx = dma_rx_buffer!(4).expect("DMA receive buffer");
    let dma_tx = dma_tx_buffer!(TRANSFER_BYTES).expect("DMA transmit buffer");
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(DISPLAY_CLOCK),
    )
    .expect("display SPI configuration")
    .with_sck(peripherals.GPIO13)
    .with_sio0(peripherals.GPIO15)
    .with_sio1(peripherals.GPIO16)
    .with_sio2(peripherals.GPIO17)
    .with_sio3(peripherals.GPIO18)
    .with_dma(peripherals.DMA_CH0)
    .with_buffers(dma_rx, dma_tx);

    let bus = DisplayBus::new(
        spi,
        Output::new(peripherals.GPIO14, Level::High, OutputConfig::default()),
        TRANSFER_BYTES,
    );
    let reset = DisplayReset {
        pin: Output::new(peripherals.GPIO21, Level::High, OutputConfig::default()),
        delay,
    };
    let mut display = match St77916::builder(bus, reset, DISPLAY_SIZE)
        .with_init_commands(INIT_COMMANDS)
        .build(ColorMode::Rgb565, &mut delay)
    {
        Ok(display) => display,
        Err(err) => {
            error!("Display: initialisation failed: {err:?}");
            halt(&mut delay, "Display: initialisation failed");
        }
    };
    delay.delay_millis(150);
    for &(cmd, data, wait) in POST_INIT_COMMANDS {
        if let Err(err) = display.send_command_with_data(cmd, data) {
            error!("Display: post-init command {cmd:#04x} failed: {err:?}");
        }
        delay.delay_millis(u32::from(wait));
    }

    // The knob: one pulse line per direction, latched by the GPIO interrupt.
    let mut io = Io::new(peripherals.IO_MUX);
    let pulled_up = InputConfig::default().with_pull(Pull::Up);
    let mut encoder = Encoder::new(
        &mut io,
        Input::new(peripherals.GPIO8, pulled_up),
        Input::new(peripherals.GPIO7, pulled_up),
    );

    // The touch controller, polled. The haptic driver sits on this bus too, at 0x5A.
    //
    // esp-hal leaves the bus timeout off on this chip and waits for a transfer without a
    // deadline. A chip that held the bus would then stop the loop, and with it the countdown
    // and the alarm, without a word in the log. With a deadline the transfer fails instead,
    // and a failed read or write is something every caller here already handles. The longest
    // transfer is a few bytes, well under a millisecond at 400 kHz.
    let mut i2c = I2c::new(
        peripherals.I2C0,
        I2cConfig::default()
            .with_frequency(Rate::from_khz(400))
            .with_software_timeout(SoftwareTimeout::Transaction(Duration::from_millis(20))),
    )
    .expect("touch I2C configuration")
    .with_sda(peripherals.GPIO11)
    .with_scl(peripherals.GPIO12);
    let mut touch = Touch::new(
        Output::new(peripherals.GPIO10, Level::High, OutputConfig::default()),
        &delay,
    );
    touch.identify(&mut i2c);

    // The motor, which is the alarm. Bringing it up calibrates it, and that is the short buzz
    // at start-up.
    let mut motor = Haptic::new(
        Output::new(peripherals.GPIO38, Level::Low, OutputConfig::default()),
        &mut i2c,
        &delay,
    );

    let mut timer = Pomodoro::default();
    let mut alert = Alert::new();
    let mut taps = TouchTracker::new();
    let mut shown: Option<Face> = None;
    let mut slowest_frame_ms: u64 = 0;
    let mut failed_frames: u32 = 0;

    let started = Instant::now();
    // Time already handed to the timer, in whole milliseconds since `started`. Counting from a
    // fixed start rather than from the previous pass keeps the fractions: a loop that rounds
    // each ten-millisecond pass down loses up to a millisecond of it, and a 25 minute timer can
    // run up to two and a half minutes long.
    let mut accounted_ms: u64 = 0;

    info!("knob-timer is up: turn to set, tap to start, pause and move on, hold to give up");
    if SPEED != 1 {
        warn!("Test build: the countdown runs {SPEED} times faster, a minute lasts a second");
    }

    loop {
        // One pass: the tick, the alarm, what the user did, and the picture last. Time first:
        // a tap that starts the timer must not be charged for the pass that came before it.
        // The simulator keeps the same order.
        //
        // The alarm sounds at once when the countdown finishes, and again every few seconds
        // until it is acknowledged. It is asked before the input is heard.
        let now_ms = started.elapsed().as_millis();
        advance(
            &mut timer,
            &mut taps,
            &mut alert,
            &mut encoder,
            &mut motor,
            &mut i2c,
            &mut accounted_ms,
            now_ms,
        );

        // The touch screen before the knob: a click that arrives while a finger is on the
        // glass is the finger's doing, and for that the finger has to have been seen first.
        if let Some(found) = look(&mut touch, &mut i2c, &mut taps, now_ms) {
            touched(&mut timer, found);
        }

        let steps = encoder.poll();
        if steps != 0 {
            if taps.busy(now_ms) {
                info!("Knob: {steps:+} with a finger on the glass: ignored");
            } else {
                info!("Knob: {steps:+}");
                // A turn changes what is on the screen or nothing; it never makes an event.
                timer.handle(TimerInput::Turn(steps));
            }
        }

        // Acknowledged: the buzz under way is cut short. When that is, is the alarm's to say
        // (`Alert::answered`): not the first buzz of a countdown that has only just finished,
        // which here means the knob cannot cut it in the pass it began in; a repeat that fell
        // due in the pass it is answered in is started and stopped at once.
        cut_short(&mut alert, &timer, &mut motor, &mut i2c);

        let face = Face::of(&timer);
        if shown != Some(face) {
            let draw_started = Instant::now();
            // The frame buffer cannot fail, and the fonts carry every glyph the face uses.
            if let Err(err) = timer_ui::draw(&mut frame, &face) {
                error!("Face: {err:?}");
            }
            let drawn_ms = draw_started.elapsed().as_millis();

            // Drawing and sending are the two long stretches of a pass, and the touch screen
            // goes unread during both. A look in between halves the longest gap, which is what
            // decides how short a tap can be and still be seen.
            // Time moves on first here too: a tap that pauses is owed the drawing time that
            // went before it, and one that starts must not be charged for it.
            let between_ms = started.elapsed().as_millis();
            advance(
                &mut timer,
                &mut taps,
                &mut alert,
                &mut encoder,
                &mut motor,
                &mut i2c,
                &mut accounted_ms,
                between_ms,
            );
            if let Some(found) = look(&mut touch, &mut i2c, &mut taps, between_ms) {
                touched(&mut timer, found);
                // The alarm was asked again just above, so a first buzz is no longer protected
                // by it here. It does not need to be: a countdown that finished in this pass
                // forgot its touches, and this reading cannot complete a new one so soon.
                cut_short(&mut alert, &timer, &mut motor, &mut i2c);
            }

            match display.flush_pixels(frame.bytes()) {
                Ok(()) => {
                    if shown.is_none() {
                        backlight.set_high();
                    }
                    shown = Some(face);

                    // The first frame's cost, and any worse one after it: these numbers are
                    // what says how long the touch screen goes unread.
                    let frame_ms = draw_started.elapsed().as_millis();
                    if frame_ms > slowest_frame_ms {
                        slowest_frame_ms = frame_ms;
                        info!(
                            "Face: slowest frame so far {frame_ms} ms ({drawn_ms} ms of it drawing)"
                        );
                    }
                }
                // A failed frame is tried again on the next pass, many times a second if
                // it keeps failing; the log hears of the first and then of each doubling.
                Err(err) => {
                    failed_frames = failed_frames.saturating_add(1);
                    if failed_frames.is_power_of_two() {
                        error!("Display: {failed_frames} frames failed so far, latest {err:?}");
                    }
                }
            }
        }

        delay.delay_millis(LOOP_MS);
    }
}

/// Moves time on to `now_ms` and asks the alarm, as `timer_core::advance` has it.
///
/// When a countdown finishes, the knob's clicks collected so far, and one that is under way,
/// are dropped along with the touches under way: they were made while the countdown ran,
/// when a turn means nothing, and must not answer an alarm that had not sounded yet.
#[allow(clippy::too_many_arguments)]
fn advance(
    timer: &mut Pomodoro,
    taps: &mut TouchTracker,
    alert: &mut Alert,
    encoder: &mut Encoder,
    motor: &mut Haptic<'_>,
    i2c: &mut I2c<'_, Blocking>,
    accounted_ms: &mut u64,
    now_ms: u64,
) {
    let elapsed_ms = u32::try_from(now_ms - *accounted_ms).unwrap_or(u32::MAX);
    *accounted_ms = now_ms;
    // The countdown's time is the one a test build speeds up; the alarm's clock is not.
    let found = timer_core::advance(timer, taps, alert, elapsed_ms.saturating_mul(SPEED), now_ms);
    if let Some(event) = found.event {
        info!("Timer: {event:?}");
        if let Event::Finished(_) = event {
            let dropped = encoder.forget();
            if dropped != 0 {
                info!("Knob: {dropped:+} before the countdown ended: ignored");
            }
        }
    }
    if found.sound {
        info!("Alarm: buzz");
        motor.play(i2c, haptic::FINISHED);
    }
}

/// Stops the motor if the input just heard answered an alarm. Asked after every input that
/// can answer one. Whether a buzz was playing at that moment is not known here, so the log
/// says what was done and not that a buzz was cut. A stop that did not reach the motor has
/// its own line from the driver, just before this one.
fn cut_short(
    alert: &mut Alert,
    timer: &Pomodoro,
    motor: &mut Haptic<'_>,
    i2c: &mut I2c<'_, Blocking>,
) {
    if alert.answered(timer.state()) {
        // The motor first: a line of log takes time.
        motor.stop(i2c);
        info!("Alarm: answered, motor told to stop");
    }
}

/// One look at the touch screen, handed to the recogniser. A read that failed is not a look:
/// the recogniser does not hear of it, because "no finger" twice either side of a frame would
/// split one press in two.
fn look(
    touch: &mut Touch<'_>,
    i2c: &mut I2c<'_, Blocking>,
    taps: &mut TouchTracker,
    now_ms: u64,
) -> Option<Touched> {
    match touch.read(i2c) {
        Reading::Failed => None,
        reading => taps.update(reading.finger(), now_ms),
    }
}

/// Hands a touch to the timer and logs what came of it. A swipe has nowhere to go until there
/// is more than one mode; it is logged so that the driver can be checked by hand.
fn touched(timer: &mut Pomodoro, found: Touched) {
    let input = match found {
        Touched::Tap(at) => TimerInput::Tap(at),
        Touched::DoubleTap(at) => TimerInput::DoubleTap(at),
        Touched::Hold => TimerInput::Hold,
        Touched::Swipe(direction) => {
            info!("Touch: swipe {direction:?} (nothing to switch to yet)");
            return;
        }
    };
    match timer.handle(input) {
        Some(event) => info!("Touch: {found:?} -> {event:?}"),
        None => info!("Touch: {found:?}"),
    }
}

/// Stops here, for faults nothing can be done about at run time. Says why once a second, so
/// that a monitor attached late still finds out.
fn halt(delay: &mut Delay, reason: &str) -> ! {
    loop {
        error!("{reason}. Halted.");
        delay.delay_millis(1000);
    }
}
