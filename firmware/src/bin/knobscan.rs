//! What the knob's two lines really do, edge by edge.
//!
//! The knob driver was adapted from a project whose board pulses one line per direction. On
//! our board a clockwise click counted up and straight back down again. This recorder showed
//! why: the other line throws a train of short spikes after each click (see
//! `timer_core::knob`). It stays for the next surprise.
//!
//! This polls GPIO8 and GPIO7 as fast as the chip will go, keeps every change of level with
//! its time in a buffer, and prints the buffer once the knob has been still for a while.
//! Nothing is printed while the knob moves, because printing takes long enough to hide edges.
//!
//! Reading the output: one line per change, `E <microseconds since the burst began> <GPIO8>
//! <GPIO7>`, where 1 is high (at rest) and 0 is low. Turn a few clicks one way, stop, read.
//!
//! The screen stays dark: this binary does not bring the display up.

#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::gpio::{Input, InputConfig, Pull};
use esp_hal::time::{Duration, Instant};
use log::info;

/// How long the lines have to be still before a burst is considered over and printed.
const QUIET: Duration = Duration::from_millis(600);

/// Room for about 80 clicks of a fast spin: a click is about 26 changes, most of them spikes
/// on the other line.
const CAPACITY: usize = 2048;

#[derive(Clone, Copy)]
struct Edge {
    at: Instant,
    gpio8: bool,
    gpio7: bool,
}

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
fn main() -> ! {
    esp_println::logger::init_logger_from_env();
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));

    let pulled_up = InputConfig::default().with_pull(Pull::Up);
    let gpio8 = Input::new(peripherals.GPIO8, pulled_up);
    let gpio7 = Input::new(peripherals.GPIO7, pulled_up);

    let mut edges = [Edge {
        at: Instant::now(),
        gpio8: true,
        gpio7: true,
    }; CAPACITY];
    let mut count = 0;
    let mut last = (gpio8.is_high(), gpio7.is_high());
    let mut last_change = Instant::now();

    info!(
        "knobscan: at rest GPIO8={} GPIO7={}",
        last.0 as u8, last.1 as u8
    );
    info!("knobscan: turn a few clicks one way, then stop for a second");

    loop {
        let now = (gpio8.is_high(), gpio7.is_high());
        if now != last {
            let at = Instant::now();
            if count < CAPACITY {
                edges[count] = Edge {
                    at,
                    gpio8: now.0,
                    gpio7: now.1,
                };
                count += 1;
            }
            last = now;
            last_change = at;
        } else if count > 0 && last_change.elapsed() > QUIET {
            info!("--- burst of {count} edges ---");
            let began = edges[0].at;
            for edge in &edges[..count] {
                info!(
                    "E {:>8} {} {}",
                    (edge.at - began).as_micros(),
                    edge.gpio8 as u8,
                    edge.gpio7 as u8
                );
            }
            info!("--- end ---");
            count = 0;
        }
    }
}
