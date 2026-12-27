//! The timer's face.
//!
//! Two things: [`Face`], which is everything the picture depends on, and [`draw`], which turns
//! a face into pixels on anything embedded-graphics can draw on. The simulator hands `draw` a
//! window and the firmware hands it a frame buffer, and because neither is named here the two
//! cannot drift apart: what the simulator shows is what the board shows.
//!
//! **Anything that appears on the screen has to be in [`Face`].** Both front-ends redraw when
//! the face changes and only then, so a value that is drawn but not part of the face would
//! update in one of them by luck and in the other not at all.
//!
//! The screen is a 360 x 360 panel behind a round bezel, so only the inscribed circle is
//! visible. Everything here stays inside it.

#![no_std]

mod digits;

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{Arc, Circle, PrimitiveStyle};
use timer_core::{Phase, Pomodoro, ROUNDS, State};
use u8g2_fonts::types::{FontColor, HorizontalAlignment, VerticalPosition};
use u8g2_fonts::{Error, FontRenderer, fonts};

/// The panel's edge in pixels. It is square; the visible part is the circle inside it.
pub const SIZE: u32 = 360;

/// The middle of the panel, for text. With an even edge the true middle falls between pixels
/// 179 and 180; half a pixel does not show in text.
const CENTRE: Point = Point::new(SIZE as i32 / 2, SIZE as i32 / 2);

/// The ring's diameter, measured to the middle of its stroke.
const RING_DIAMETER: u32 = 328;
const RING_WIDTH: u32 = 16;
/// The ring is placed by its corner, not its centre: an even diameter has no centre pixel, and
/// placing it by one puts it a pixel off to the top left.
const RING_TOP_LEFT: Point = Point::new(
    (SIZE - RING_DIAMETER) as i32 / 2,
    (SIZE - RING_DIAMETER) as i32 / 2,
);

const BACKGROUND: Rgb565 = Rgb565::BLACK;
const TRACK: Rgb565 = rgb(0x26, 0x2a, 0x30);
const DIGITS: Rgb565 = rgb(0xf2, 0xf2, 0xf2);
const HINT: Rgb565 = rgb(0x8a, 0x90, 0x99);

const LABEL_FONT: FontRenderer = FontRenderer::new::<fonts::u8g2_font_helvB18_tr>();
const HINT_FONT: FontRenderer = FontRenderer::new::<fonts::u8g2_font_helvR14_tr>();

/// The clock is four digits and a colon, each digit in a cell of one width.
const CLOCK_WIDTH: u32 = 4 * digits::DIGIT_WIDTH + digits::COLON_WIDTH;
/// Where the clock's pictures start: the corner that puts their ink in the middle of the panel.
const CLOCK_TOP_LEFT: Point = Point::new(
    CENTRE.x - CLOCK_WIDTH as i32 / 2,
    CENTRE.y - digits::HEIGHT as i32 / 2,
);
/// The middle of the label above the digits and of the hint below them.
const LABEL_Y: i32 = CENTRE.y - 80;
const HINT_Y: i32 = CENTRE.y + 84;

/// A colour written the way a designer writes it, packed into the panel's 16 bits.
const fn rgb(r: u8, g: u8, b: u8) -> Rgb565 {
    Rgb565::new(r >> 3, g >> 2, b >> 3)
}

/// Everything the picture depends on.
///
/// The ring follows the whole seconds the digits show rather than the milliseconds underneath,
/// so the face changes exactly once a second while counting and a front-end that redraws on
/// change redraws exactly that often.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    pub state: State,
    pub phase: Phase,
    /// Which focus of the cycle this is, or which one the break follows. Counts from 1.
    pub round: u32,
    pub remaining_secs: u32,
    pub total_secs: u32,
}

impl Face {
    pub fn of(timer: &Pomodoro) -> Self {
        Self {
            state: timer.state(),
            phase: timer.phase(),
            round: timer.round(),
            remaining_secs: timer.remaining_secs(),
            total_secs: timer.total_secs(),
        }
    }
}

/// The colour of work, of a short rest and of a long one, and of a timer that has been stopped.
const FOCUS: Rgb565 = rgb(0xe6, 0x4b, 0x3c);
const SHORT_BREAK: Rgb565 = rgb(0x4c, 0xc3, 0x6b);
const LONG_BREAK: Rgb565 = rgb(0x5b, 0x9b, 0xd5);
const PAUSED: Rgb565 = rgb(0xf0, 0xa8, 0x30);

/// The label of a focus, which says how far into the cycle it is. A table rather than
/// formatting: there is no allocator here, and there are four of them.
const FOCUS_LABELS: [&str; ROUNDS as usize] = ["FOCUS 1/4", "FOCUS 2/4", "FOCUS 3/4", "FOCUS 4/4"];

/// What a face looks like apart from its digits: the ring's colour and the two lines of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    accent: Rgb565,
    label: &'static str,
    hint: &'static str,
}

fn look(face: &Face) -> Look {
    let (colour, name) = match face.phase {
        Phase::Focus => {
            let index = (face.round.clamp(1, ROUNDS) - 1) as usize;
            (FOCUS, FOCUS_LABELS[index])
        }
        Phase::ShortBreak => (SHORT_BREAK, "SHORT BREAK"),
        Phase::LongBreak => (LONG_BREAK, "LONG BREAK"),
    };
    match face.state {
        State::Idle => Look {
            accent: colour,
            label: name,
            hint: "turn to set, tap to start",
        },
        State::Running => Look {
            accent: colour,
            label: name,
            hint: "tap to pause",
        },
        State::Paused => Look {
            accent: PAUSED,
            label: "PAUSED",
            hint: "tap to resume",
        },
        // What the tap that answers the alarm will start.
        State::Done => match face.phase {
            Phase::Focus => Look {
                accent: colour,
                label: "FOCUS DONE",
                hint: "tap for a break",
            },
            Phase::ShortBreak | Phase::LongBreak => Look {
                accent: colour,
                label: "BREAK OVER",
                hint: "tap to focus",
            },
        },
    }
}

/// Draws the whole face, background included.
pub fn draw<D>(target: &mut D, face: &Face) -> Result<(), Error<D::Error>>
where
    D: DrawTarget<Color = Rgb565>,
{
    let look = look(face);

    target.clear(BACKGROUND).map_err(Error::DisplayError)?;
    draw_ring(target, face, look.accent).map_err(Error::DisplayError)?;

    // Every digit is a picture in a cell of one width, the narrow ones in the middle of theirs,
    // so each digit and the colon keep their place. Setting the digits at their own widths
    // instead would move the whole clock sideways whenever a 1 came or went.
    let mut left = CLOCK_TOP_LEFT.x;
    for character in clock_text(face.remaining_secs).0 {
        let (picture, width) = match character {
            b'0'..=b'9' => (
                digits::DIGITS[(character - b'0') as usize],
                digits::DIGIT_WIDTH,
            ),
            _ => (digits::COLON, digits::COLON_WIDTH),
        };
        draw_picture(target, picture, width, Point::new(left, CLOCK_TOP_LEFT.y))
            .map_err(Error::DisplayError)?;
        left += width as i32;
    }

    LABEL_FONT.render_aligned(
        look.label,
        Point::new(CENTRE.x, LABEL_Y),
        VerticalPosition::Center,
        HorizontalAlignment::Center,
        FontColor::Transparent(look.accent),
        target,
    )?;

    HINT_FONT.render_aligned(
        look.hint,
        Point::new(CENTRE.x, HINT_Y),
        VerticalPosition::Center,
        HorizontalAlignment::Center,
        FontColor::Transparent(HINT),
        target,
    )?;

    Ok(())
}

/// Draws one of the clock's pictures: four bits of coverage a pixel, two pixels to a byte.
/// Only the pixels with ink are drawn, in the digits' colour dimmed by their coverage, which
/// is that colour mixed with the black the clock stands on.
fn draw_picture<D>(
    target: &mut D,
    picture: &[u8],
    width: u32,
    top_left: Point,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let row_bytes = width.div_ceil(2) as usize;
    let pixels = picture
        .chunks_exact(row_bytes)
        .zip(0..)
        .flat_map(|(row, y)| {
            (0..width as i32).filter_map(move |x| {
                let pair = row[x as usize / 2];
                let coverage = if x % 2 == 0 { pair >> 4 } else { pair & 0x0f };
                (coverage != 0)
                    .then(|| Pixel(top_left + Point::new(x, y), DIGIT_SHADES[coverage as usize]))
            })
        });
    target.draw_iter(pixels)
}

/// The digits' colour at each of the sixteen levels of coverage, over black.
const DIGIT_SHADES: [Rgb565; 16] = {
    let mut shades = [BACKGROUND; 16];
    shades[15] = DIGITS;
    let mut level = 1;
    while level < 15 {
        // The digits' colour is one grey, 0xf2 in each channel.
        let part = (0xf2 * level as u32 / 15) as u8;
        shades[level] = rgb(part, part, part);
        level += 1;
    }
    shades
};

/// The ring drains: whole when untouched, empty when done. What is left starts at twelve
/// o'clock and runs clockwise.
fn draw_ring<D>(target: &mut D, face: &Face, accent: Rgb565) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let ring = Circle::new(RING_TOP_LEFT, RING_DIAMETER);

    // A whole ring is a circle, which embedded-graphics draws several times faster than an arc
    // of 360 degrees. It matters because whole is what the ring is while the knob is being
    // turned, the one time the face is redrawn many times a second.
    if face.remaining_secs >= face.total_secs && face.remaining_secs != 0 {
        return ring
            .into_styled(PrimitiveStyle::with_stroke(accent, RING_WIDTH))
            .draw(target);
    }

    ring.into_styled(PrimitiveStyle::with_stroke(TRACK, RING_WIDTH))
        .draw(target)?;
    if face.remaining_secs == 0 {
        return Ok(());
    }

    // embedded-graphics puts 0 degrees at three o'clock and counts clockwise, hence the
    // quarter turn back.
    let sweep = face.remaining_secs as f32 / face.total_secs as f32 * 360.0;
    Arc::new(RING_TOP_LEFT, RING_DIAMETER, (-90.0).deg(), sweep.deg())
        .into_styled(PrimitiveStyle::with_stroke(accent, RING_WIDTH))
        .draw(target)
}

/// `MM:SS` without an allocator.
struct ClockText([u8; 5]);

#[cfg(test)]
impl ClockText {
    fn as_str(&self) -> &str {
        // Five ASCII bytes, written a few lines down.
        core::str::from_utf8(&self.0).unwrap_or("--:--")
    }
}

fn clock_text(total_secs: u32) -> ClockText {
    let minutes = (total_secs / 60).min(99);
    let seconds = total_secs % 60;
    let digit = |n: u32| b'0' + (n % 10) as u8;
    ClockText([
        digit(minutes / 10),
        digit(minutes),
        b':',
        digit(seconds / 10),
        digit(seconds),
    ])
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::convert::Infallible;

    use embedded_graphics::primitives::Rectangle;
    use std::vec::Vec;
    use timer_core::Input;

    use super::*;

    /// A panel that remembers the colour of every pixel, and whether anything but background
    /// was drawn outside it.
    struct Panel {
        colours: Vec<Rgb565>,
        lit: Vec<bool>,
        spilled: bool,
    }

    impl Panel {
        fn new() -> Self {
            Self {
                colours: std::vec![BACKGROUND; (SIZE * SIZE) as usize],
                lit: std::vec![false; (SIZE * SIZE) as usize],
                spilled: false,
            }
        }

        fn at(&self, x: u32, y: u32) -> Rgb565 {
            self.colours[(y * SIZE + x) as usize]
        }

        /// The lit pixels as (x, y).
        fn lit(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
            self.lit
                .iter()
                .enumerate()
                .filter(|&(_, &lit)| lit)
                .map(|(i, _)| ((i as u32 % SIZE) as i32, (i as u32 / SIZE) as i32))
        }
    }

    impl OriginDimensions for Panel {
        fn size(&self) -> Size {
            Size::new(SIZE, SIZE)
        }
    }

    impl DrawTarget for Panel {
        type Color = Rgb565;
        type Error = Infallible;

        fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
        where
            I: IntoIterator<Item = Pixel<Self::Color>>,
        {
            let area = Rectangle::new(Point::zero(), self.size());
            for Pixel(point, colour) in pixels {
                if area.contains(point) {
                    let index = (point.y as u32 * SIZE + point.x as u32) as usize;
                    self.colours[index] = colour;
                    self.lit[index] = colour != BACKGROUND;
                } else if colour != BACKGROUND {
                    self.spilled = true;
                }
            }
            Ok(())
        }
    }

    /// One face of every kind, and the ones with the most on them.
    fn faces() -> Vec<Face> {
        let mut faces = Vec::new();
        let mut timer = Pomodoro::default();
        // Walk a whole cycle, taking each phase idle, running, paused and done.
        for _ in 0..2 * ROUNDS {
            // Every phase but the first arrives running; give it up to see it idle.
            if timer.state() == State::Running {
                timer.handle(Input::Hold);
            }
            faces.push(Face::of(&timer));
            timer.handle(Input::Tap(timer_core::Point::CENTRE));
            timer.tick(9 * 60_000 / 10);
            faces.push(Face::of(&timer));
            timer.handle(Input::Tap(timer_core::Point::CENTRE));
            faces.push(Face::of(&timer));
            timer.handle(Input::Tap(timer_core::Point::CENTRE));
            timer.tick(u32::MAX);
            faces.push(Face::of(&timer));
            timer.handle(Input::Tap(timer_core::Point::CENTRE));
        }
        faces.push(Face::of(&Pomodoro::new(timer_core::Lengths {
            focus: 99,
            ..Default::default()
        })));
        faces
    }

    #[test]
    fn clock_text_pads_and_caps() {
        assert_eq!(clock_text(25 * 60).as_str(), "25:00");
        assert_eq!(clock_text(7).as_str(), "00:07");
        assert_eq!(clock_text(99 * 60 + 59).as_str(), "99:59");
        assert_eq!(clock_text(250 * 60 + 3).as_str(), "99:03");
    }

    /// Every picture is whole rows of its width, as tall as the others, and has ink in it.
    #[test]
    fn every_picture_of_the_clock_is_the_size_it_says() {
        let pictures = digits::DIGITS
            .iter()
            .map(|picture| (*picture, digits::DIGIT_WIDTH))
            .chain([(digits::COLON, digits::COLON_WIDTH)]);
        for (index, (picture, width)) in pictures.enumerate() {
            let row_bytes = width.div_ceil(2) as usize;
            assert_eq!(
                picture.len(),
                row_bytes * digits::HEIGHT as usize,
                "picture {index}"
            );
            assert!(
                picture.iter().any(|pair| *pair != 0),
                "picture {index} is empty"
            );
        }
    }

    /// The clock's text is only ever digits and one colon, so every character has a picture,
    /// and the clock is as wide whatever it shows.
    #[test]
    fn every_time_is_four_digits_around_a_colon() {
        for secs in 0..=99 * 60 + 59 {
            let text = clock_text(secs).0;
            assert_eq!(text[2], b':');
            for digit in [text[0], text[1], text[3], text[4]] {
                assert!(digit.is_ascii_digit(), "{secs} s");
            }
        }
    }

    /// The digits' colour is whole at full coverage and nothing at none.
    #[test]
    fn the_digit_shades_run_from_black_to_the_digit_colour() {
        assert_eq!(DIGIT_SHADES[0], BACKGROUND);
        assert_eq!(DIGIT_SHADES[15], DIGITS);
    }

    /// Nothing is drawn where the bezel hides it, and the text keeps clear of the ring.
    #[test]
    fn every_face_stays_inside_the_circle_and_the_text_inside_the_ring() {
        // Twice the distance from the true middle (between pixels 179 and 180), squared, so
        // the arithmetic stays whole.
        let reach = |(x, y): (i32, i32)| {
            let (dx, dy) = (2 * x + 1 - SIZE as i32, 2 * y + 1 - SIZE as i32);
            dx * dx + dy * dy
        };
        let ring_inner = (RING_DIAMETER - RING_WIDTH) as i32;
        let ring_outer = (RING_DIAMETER + RING_WIDTH) as i32;

        for face in faces() {
            let mut panel = Panel::new();
            draw(&mut panel, &face).expect("the face draws");
            assert!(!panel.spilled, "{face:?} draws outside the panel");

            let furthest = panel.lit().map(reach).max().expect("something is drawn");
            assert!(
                furthest <= (SIZE * SIZE) as i32,
                "{face:?} leaves the circle"
            );

            // Anything inside the ring's inner edge is text; it should stop well short of it.
            let margin = 24;
            let text_limit = (ring_inner - 2 * margin) * (ring_inner - 2 * margin);
            let between = panel
                .lit()
                .map(reach)
                .filter(|&r| r > text_limit && r < (ring_inner - 2) * (ring_inner - 2))
                .count();
            assert_eq!(
                between, 0,
                "{face:?} has text within {margin} px of the ring"
            );
            assert!(furthest <= (ring_outer + 2) * (ring_outer + 2));
        }
    }

    /// The ring sits in the middle of the panel: as far from the left edge as from the right.
    #[test]
    fn the_ring_is_centred() {
        let mut panel = Panel::new();
        draw(&mut panel, &Face::of(&Pomodoro::default())).expect("the face draws");
        let (mut left, mut right, mut top, mut bottom) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for (x, y) in panel.lit() {
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
        assert_eq!(left, SIZE as i32 - 1 - right);
        assert_eq!(top, SIZE as i32 - 1 - bottom);
    }

    fn face(state: State, phase: Phase, round: u32) -> Face {
        Face {
            state,
            phase,
            round,
            remaining_secs: 600,
            total_secs: 1200,
        }
    }

    #[test]
    fn every_state_of_every_phase_says_what_it_is_and_what_a_tap_does() {
        let expected = [
            (
                State::Idle,
                Phase::Focus,
                FOCUS,
                "FOCUS 2/4",
                "turn to set, tap to start",
            ),
            (
                State::Idle,
                Phase::ShortBreak,
                SHORT_BREAK,
                "SHORT BREAK",
                "turn to set, tap to start",
            ),
            (
                State::Idle,
                Phase::LongBreak,
                LONG_BREAK,
                "LONG BREAK",
                "turn to set, tap to start",
            ),
            (
                State::Running,
                Phase::Focus,
                FOCUS,
                "FOCUS 2/4",
                "tap to pause",
            ),
            (
                State::Running,
                Phase::ShortBreak,
                SHORT_BREAK,
                "SHORT BREAK",
                "tap to pause",
            ),
            (
                State::Running,
                Phase::LongBreak,
                LONG_BREAK,
                "LONG BREAK",
                "tap to pause",
            ),
            (
                State::Paused,
                Phase::Focus,
                PAUSED,
                "PAUSED",
                "tap to resume",
            ),
            (
                State::Paused,
                Phase::ShortBreak,
                PAUSED,
                "PAUSED",
                "tap to resume",
            ),
            (
                State::Paused,
                Phase::LongBreak,
                PAUSED,
                "PAUSED",
                "tap to resume",
            ),
            (
                State::Done,
                Phase::Focus,
                FOCUS,
                "FOCUS DONE",
                "tap for a break",
            ),
            (
                State::Done,
                Phase::ShortBreak,
                SHORT_BREAK,
                "BREAK OVER",
                "tap to focus",
            ),
            (
                State::Done,
                Phase::LongBreak,
                LONG_BREAK,
                "BREAK OVER",
                "tap to focus",
            ),
        ];
        for (state, phase, accent, label, hint) in expected {
            assert_eq!(
                look(&face(state, phase, 2)),
                Look {
                    accent,
                    label,
                    hint
                },
                "{state:?} {phase:?}"
            );
        }
        for round in 1..=ROUNDS {
            let label = look(&face(State::Running, Phase::Focus, round)).label;
            assert_eq!(label, FOCUS_LABELS[(round - 1) as usize]);
        }
    }

    #[test]
    fn the_ring_shows_what_is_left_clockwise_from_twelve() {
        // The middle of the ring's band at three, six and nine o'clock.
        let (near, far) = (
            RING_TOP_LEFT.x as u32,
            RING_TOP_LEFT.x as u32 + RING_DIAMETER - 1,
        );
        let middle = SIZE / 2;
        let (three, six, nine) = ((far, middle), (middle, far), (near, middle));
        let ring = |remaining_secs: u32| {
            let mut panel = Panel::new();
            let face = Face {
                remaining_secs,
                ..face(State::Running, Phase::Focus, 1)
            };
            draw(&mut panel, &face).expect("the face draws");
            [three, six, nine].map(|(x, y)| panel.at(x, y))
        };

        assert_eq!(ring(1200), [FOCUS, FOCUS, FOCUS]); // untouched: whole
        assert_eq!(ring(1000), [FOCUS, FOCUS, FOCUS]); // five sixths: past nine
        assert_eq!(ring(800), [FOCUS, FOCUS, TRACK]); // two thirds: past six
        assert_eq!(ring(400), [FOCUS, TRACK, TRACK]); // a third: past three
        assert_eq!(ring(100), [TRACK, TRACK, TRACK]); // a twelfth: not yet at three
        assert_eq!(ring(0), [TRACK, TRACK, TRACK]); // done: empty

        // Nothing left of nothing is empty too. The timer never makes such a face.
        let mut panel = Panel::new();
        let nothing = Face {
            remaining_secs: 0,
            total_secs: 0,
            ..face(State::Done, Phase::Focus, 1)
        };
        draw(&mut panel, &nothing).expect("the face draws");
        assert_eq!(
            [three, six, nine].map(|(x, y)| panel.at(x, y)),
            [TRACK, TRACK, TRACK]
        );
    }
}
