//! Firmware for the Waveshare ESP32-S3-Knob-Touch-LCD-1.8.
//!
//! The timer itself lives in `timer-core` and its face in `timer-ui`, both shared with the
//! desktop simulator. What is here is only what is about this board: which pin carries what,
//! and how to talk to what is on the other end of it.

#![no_std]

pub mod board;
