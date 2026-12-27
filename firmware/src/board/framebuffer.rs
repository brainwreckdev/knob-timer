//! The picture, as the panel wants it on the wire.
//!
//! `timer-ui` draws with embedded-graphics, which sets pixels in whatever order suits the
//! shape. The panel takes a window and then a run of pixels, so the two meet in the middle: the
//! face is drawn into this buffer, and the buffer goes out in one piece.
//!
//! 360 x 360 pixels at 16 bits is 253 KiB, which does not fit the chip's internal RAM alongside
//! everything else. It lives in the 8 MB of external PSRAM.
//!
//! Pixels are stored **big-endian**, because that is the order the panel reads them in and it
//! means the buffer can be sent as it lies.
//!
//! The shape of this (a picture in PSRAM handed over as a slice, big-endian, sent as it lies)
//! is teetotum-rs/firmware's `teetotum/src/framebuffer.rs` (MIT OR Apache-2.0, (c) 2026 Stefan
//! Grühn; see `docs/THIRD-PARTY.md`). The code was written here.

use core::convert::Infallible;

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

pub const WIDTH: usize = 360;
pub const HEIGHT: usize = 360;
/// The size of one picture in bytes.
pub const BYTES: usize = WIDTH * HEIGHT * 2;

pub struct Framebuffer {
    bytes: &'static mut [u8],
}

impl Framebuffer {
    /// Takes the first [`BYTES`] of `memory` for the picture, or `None` if there are not that
    /// many.
    pub fn new(memory: &'static mut [u8]) -> Option<Self> {
        let (bytes, _rest) = memory.split_at_mut_checked(BYTES)?;
        bytes.fill(0);
        Some(Self { bytes })
    }

    /// The picture as the panel reads it.
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }

    fn area() -> Rectangle {
        Rectangle::new(Point::zero(), Size::new(WIDTH as u32, HEIGHT as u32))
    }
}

impl OriginDimensions for Framebuffer {
    fn size(&self) -> Size {
        Size::new(WIDTH as u32, HEIGHT as u32)
    }
}

impl DrawTarget for Framebuffer {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, colour) in pixels {
            // Shapes are free to run past the edge; what falls outside is dropped.
            if point.x < 0 || point.y < 0 || point.x >= WIDTH as i32 || point.y >= HEIGHT as i32 {
                continue;
            }
            let index = (point.y as usize * WIDTH + point.x as usize) * 2;
            let [high, low] = colour.into_storage().to_be_bytes();
            self.bytes[index] = high;
            self.bytes[index + 1] = low;
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, colour: Self::Color) -> Result<(), Self::Error> {
        let area = area.intersection(&Self::area());
        let Some(bottom_right) = area.bottom_right() else {
            return Ok(());
        };
        let pixel = colour.into_storage().to_be_bytes();
        let (left, right) = (area.top_left.x as usize, bottom_right.x as usize);
        for y in area.top_left.y as usize..=bottom_right.y as usize {
            let row = &mut self.bytes[(y * WIDTH + left) * 2..(y * WIDTH + right + 1) * 2];
            for bytes in row.as_chunks_mut::<2>().0 {
                *bytes = pixel;
            }
        }
        Ok(())
    }

    fn clear(&mut self, colour: Self::Color) -> Result<(), Self::Error> {
        self.fill_solid(&Self::area(), colour)
    }
}
