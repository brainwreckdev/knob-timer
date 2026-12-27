//! The display's QSPI transport as wired on this board.
//!
//! **Adapted from teetotum-rs/firmware** (`teetotum/src/display.rs` at commit 1930984, MIT OR
//! Apache-2.0, (c) 2026 Stefan Grühn; see `docs/THIRD-PARTY.md`). The protocol and the reasons
//! for each oddity are theirs, found on the real panel. Changes here: the zero-copy DMA path,
//! the cache and measurement helpers, `apply_config` and the `fill_*` / `pixels_*` calls
//! removed; `register` made private; the transfer size made a field, so that `send_pixels`
//! cuts a frame into transfers itself where upstream's sends one.
//!
//! The ST77916 speaks a command-address-data protocol over four data lines: an 8-bit opcode
//! says what kind of transfer follows, a 24-bit address carries the actual register as its
//! middle byte, and only pixel payloads use all four lines. Registers are written one line at a
//! time.

use esp_hal::Blocking;
use esp_hal::delay::Delay;
use esp_hal::gpio::Output;
use esp_hal::spi::master::{Address, Command, DataMode, SpiDma};
use st77916::{ControllerInterface, ResetInterface};

/// The display's QSPI transport.
pub struct DisplayBus<'d> {
    spi: SpiDma<'d, Blocking>,
    /// Chip select, driven by hand rather than by the SPI peripheral.
    ///
    /// The peripheral would release it after every transfer, and the controller treats each
    /// release as the end of a transaction. A frame is far larger than one DMA transfer, so a
    /// frame sent that way arrives as many truncated writes, which looks like stripes. ESP-IDF
    /// sends a frame as a single transfer with chip select held down; holding it by hand is
    /// the same thing.
    cs: Output<'d>,
    /// The most one transfer may carry: the size of the DMA buffer the bus was built with.
    chunk: usize,
}

impl<'d> DisplayBus<'d> {
    /// Opcode for writing a register, its parameters travelling on one line.
    const WRITE_REGISTER: u16 = 0x02;
    /// Opcode for writing pixels, the payload travelling on all four lines.
    const WRITE_PIXELS: u16 = 0x32;
    /// RAMWR, the register a pixel write is addressed to.
    const RAMWR: u32 = 0x2C;

    /// The bus as wired: a QSPI peripheral and the chip select we drive ourselves.
    ///
    /// `chunk` is the size of the DMA transmit buffer `spi` was given. The bus refuses a
    /// transfer larger than that buffer, so a frame is cut into pieces of this size.
    pub fn new(spi: SpiDma<'d, Blocking>, cs: Output<'d>, chunk: usize) -> Self {
        assert!(chunk > 0);
        Self { spi, cs, chunk }
    }

    fn register(&mut self, cmd: u8, data: &[u8]) -> Result<(), esp_hal::spi::Error> {
        self.cs.set_low();
        let result = self.spi.half_duplex_write(
            DataMode::Single,
            Command::_8Bit(Self::WRITE_REGISTER, DataMode::Single),
            Address::_24Bit(u32::from(cmd) << 8, DataMode::Single),
            0,
            data,
        );
        self.cs.set_high();
        result
    }

    /// Sends `data` as the contents of the current window, with chip select held down
    /// throughout.
    ///
    /// The window must already be set. Only the opening transfer carries the RAMWR command;
    /// the rest are bare data continuing the same write.
    pub fn send_frame(&mut self, data: &[u8]) -> Result<(), esp_hal::spi::Error> {
        self.cs.set_low();
        let result = self.stream(data);
        self.cs.set_high();
        result
    }

    fn stream(&mut self, data: &[u8]) -> Result<(), esp_hal::spi::Error> {
        let mut opened = false;
        for piece in data.chunks(self.chunk) {
            if opened {
                self.spi.half_duplex_write(
                    DataMode::Quad,
                    Command::None,
                    Address::None,
                    0,
                    piece,
                )?;
            } else {
                self.spi.half_duplex_write(
                    DataMode::Quad,
                    Command::_8Bit(Self::WRITE_PIXELS, DataMode::Single),
                    Address::_24Bit(Self::RAMWR << 8, DataMode::Single),
                    0,
                    piece,
                )?;
                opened = true;
            }
        }
        Ok(())
    }
}

impl ControllerInterface for DisplayBus<'_> {
    type Error = esp_hal::spi::Error;

    fn send_command(&mut self, cmd: u8) -> Result<(), Self::Error> {
        self.register(cmd, &[])
    }

    fn send_command_with_data(&mut self, cmd: u8, data: &[u8]) -> Result<(), Self::Error> {
        self.register(cmd, data)
    }

    fn send_pixels(&mut self, pixels: &[u8]) -> Result<(), Self::Error> {
        self.send_frame(pixels)
    }
}

/// The display's reset line.
pub struct DisplayReset<'d> {
    pub pin: Output<'d>,
    pub delay: Delay,
}

impl ResetInterface for DisplayReset<'_> {
    type Error = core::convert::Infallible;

    fn reset(&mut self) -> Result<(), Self::Error> {
        // The datasheet asks for at least 10 us low and 120 ms before the panel accepts
        // commands. Upstream ran at those minima and got a panel that came up on some boots
        // and not on others; these are deliberately generous.
        self.pin.set_low();
        self.delay.delay_millis(20);
        self.pin.set_high();
        self.delay.delay_millis(200);
        Ok(())
    }
}
