//! How long the motor's effects really last.
//!
//! The DRV2605L's ROM effects have no length in the datasheet's table, and the alarm repeats
//! on a timer, so the pattern has to be known to fit inside the gap. The chip clears its GO bit
//! when a sequence ends; this plays a few sequences, polls that bit, and logs how long each
//! one kept the chip busy. **It buzzes**, for about ten seconds in all.
//!
//! The screen stays dark: this binary does not bring the display up.

#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::delay::Delay;
use esp_hal::gpio::{Level, Output, OutputConfig};
use esp_hal::i2c::master::{Config as I2cConfig, I2c, SoftwareTimeout};
use esp_hal::time::{Duration, Instant, Rate};
use knob_timer_firmware::board::haptic::{self, Haptic};
use log::{info, warn};

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
fn main() -> ! {
    esp_println::logger::init_logger_from_env();
    // The library crate links `alloc` through the display driver; see `main.rs`.
    esp_alloc::heap_allocator!(size: 8 * 1024);
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    let delay = Delay::new();

    let mut i2c = I2c::new(
        peripherals.I2C0,
        // The same deadline as the timer's bus: a chip that holds the bus makes a transfer
        // fail and does not stop this program without a word.
        I2cConfig::default()
            .with_frequency(Rate::from_khz(400))
            .with_software_timeout(SoftwareTimeout::Transaction(Duration::from_millis(20))),
    )
    .expect("I2C configuration")
    .with_sda(peripherals.GPIO11)
    .with_scl(peripherals.GPIO12);

    let mut motor = Haptic::new(
        Output::new(peripherals.GPIO38, Level::Low, OutputConfig::default()),
        &mut i2c,
        &delay,
    );
    delay.delay_millis(1000);

    let sequences: [(&str, &[u8]); 7] = [
        ("the alarm (haptic::FINISHED)", haptic::FINISHED),
        ("1  strong click", &[1]),
        ("14 strong buzz", &[14]),
        ("16 alert 1000 ms", &[16]),
        ("47 buzz 1", &[47]),
        ("52 pulsing strong 1", &[52]),
        ("58 transition click 1", &[58]),
    ];

    for (name, sequence) in sequences {
        let started = Instant::now();
        motor.play(&mut i2c, sequence);
        loop {
            match motor.is_playing(&mut i2c) {
                Ok(true) if started.elapsed().as_millis() < 5000 => delay.delay_millis(2),
                Ok(true) => {
                    warn!("hapticscan: {name}: still playing after 5 s, giving up");
                    motor.stop(&mut i2c);
                    break;
                }
                Ok(false) => {
                    info!("hapticscan: {name}: {} ms", started.elapsed().as_millis());
                    break;
                }
                Err(err) => {
                    warn!("hapticscan: {name}: {err:?}");
                    break;
                }
            }
        }
        delay.delay_millis(700);
    }

    info!("hapticscan: done");
    loop {
        delay.delay_millis(1000);
    }
}
