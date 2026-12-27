//! What is wired to the ESP32-S3 on this board.
//!
//! This table comes from teetotum-rs/firmware (`docs/hardware/pins.md`), whose author
//! measured most of its rows on a real board. That list began as KrX3D's ESPHome configuration
//! for this board; Waveshare's schematic agrees with it on the pins below, and is wrong about
//! GPIO38 and about the UART to the other chip. "Measured" below means measured by them; "ours"
//! means this firmware has used the pin on our own board and it did what the row says (first
//! run 2026-09-16). Only the rows this firmware could care about are copied; upstream's table
//! has the rest (the DAC, the microphone, the remaining SD lines).
//!
//! | What                         | GPIO            | Status     |
//! |------------------------------|-----------------|------------|
//! | Display QSPI clock           | 13              | ours       |
//! | Display QSPI data 0..3       | 15, 16, 17, 18  | ours       |
//! | Display chip select          | 14              | ours       |
//! | Display reset                | 21              | ours       |
//! | Backlight (high = on)        | 47              | ours       |
//! | Touch I2C SDA / SCL          | 11 / 12         | ours       |
//! | Touch interrupt              | 9               | measured   |
//! | Touch reset                  | 10              | unverified |
//! | Knob, clockwise pulse        | 8               | ours       |
//! | Knob, anticlockwise pulse    | 7               | ours       |
//! | Haptic driver enable         | 38              | ours       |
//! | Battery voltage divider      | 1               | unverified |
//! | UART to the other ESP32 TX/RX| 40 / 39         | measured   |
//! | SD card CLK/CMD/D0/D3        | 4 / 3 / 5 / 2   | measured   |
//!
//! On the touch I2C bus: the CST816D touch controller at `0x15`, and the DRV2605L haptic
//! driver at `0x5A`. Two warnings from upstream for whoever wires up the haptic driver. It
//! answers on the bus either way, but drives nothing until GPIO38 is high (its diagnostic
//! reads `0xE9` with the line low). And writing the reset bit (`0x80` to its MODE register)
//! moves it from `0x5A` to `0x40` with part of its register map zeroed until, in upstream's
//! words, "a fresh boot".
//!
//! The board carries a second microcontroller, a classic ESP32 that does Bluetooth audio. It
//! runs its own firmware whatever this one does. This firmware does not talk to it.

pub mod display;
pub mod encoder;
pub mod framebuffer;
pub mod haptic;
pub mod panel;
pub mod touch;
