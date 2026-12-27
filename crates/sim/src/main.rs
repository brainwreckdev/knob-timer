//! The timer in a desktop window.
//!
//! Runs the same `timer-core` and draws with the same `timer-ui` as the firmware, so the face
//! and the behaviour can be worked on without the board. What stands in for the hardware:
//!
//! | Board            | Here                                                        |
//! |------------------|-------------------------------------------------------------|
//! | knob             | mouse wheel, or the arrow keys                              |
//! | touch: tap       | click where you mean it, or Space for the middle            |
//! | touch: double tap| double click, or D                                          |
//! | touch: hold      | hold the mouse button for 0.6 s, or press R                 |
//! | touch: swipe     | drag the mouse 36 px or more, or Shift with an arrow key    |
//! | round bezel      | the grey corners, which the board never shows               |
//!
//! The keys for tap, double tap and hold go straight to the timer: they skip the recogniser
//! the mouse goes through, so they answer at once where a click waits out the double-tap
//! window.
//!
//! `--speed N` runs time N times faster. `--screenshots DIR` writes one PNG per state and
//! exits without opening a window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics_simulator::sdl2::{Keycode, Mod, MouseButton, MouseWheelDirection};
use embedded_graphics_simulator::{
    OutputSettingsBuilder, SimulatorDisplay, SimulatorEvent, Window,
};
use timer_core::alert::Alert;
use timer_core::touch::{Touch, TouchTracker};
use timer_core::{Direction, Event, Input, Pomodoro};
use timer_ui::{Face, SIZE};

const USAGE: &str = "usage: sim [--speed N] | sim --screenshots DIR";

/// What the corners are painted with: clearly not part of the picture.
const BEZEL: Rgb565 = Rgb565::new(9, 19, 10);

enum Mode {
    Window { speed: u32 },
    Screenshots(PathBuf),
    Help,
}

fn main() -> ExitCode {
    // Lossy, so that an argument that is not UTF-8 is an unknown argument and not a panic.
    let args = std::env::args_os().skip(1);
    let args = args.map(|arg| arg.to_string_lossy().into_owned());

    let result = match parse(args) {
        Ok(Mode::Help) => {
            println!("{USAGE}");
            Ok(())
        }
        Ok(Mode::Window { speed }) => {
            run(speed);
            Ok(())
        }
        Ok(Mode::Screenshots(dir)) => screenshots(&dir),
        Err(message) => Err(format!("{message}\n{USAGE}")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Mode, String> {
    let mut speed = None;
    let mut screenshots = None;

    // A flag's value is never empty and never starts with `-`: `--screenshots --speed` or
    // `--screenshots -h` is a forgotten directory, not a directory called `--speed` or `-h`,
    // and an empty one would put the pictures wherever the command was run.
    let value = |flag: &str, args: &mut dyn Iterator<Item = String>| {
        args.next()
            .filter(|value| !value.is_empty() && !value.starts_with('-'))
            .ok_or(format!("{flag} needs a value"))
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Mode::Help),
            "--speed" => {
                let text = value("--speed", &mut args)?;
                let parsed = text
                    .parse()
                    .ok()
                    .filter(|speed| (1..=3600).contains(speed))
                    .ok_or(format!("--speed wants 1..=3600, got {text:?}"))?;
                speed = Some(parsed);
            }
            "--screenshots" => {
                screenshots = Some(PathBuf::from(value("--screenshots", &mut args)?));
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }

    match (screenshots, speed) {
        (Some(_), Some(_)) => Err("--speed means nothing with --screenshots".into()),
        (Some(dir), None) => Ok(Mode::Screenshots(dir)),
        (None, speed) => Ok(Mode::Window {
            speed: speed.unwrap_or(1),
        }),
    }
}

/// The simulator's mouse point as the timer's kind of point. Both count pixels from the top
/// left of the panel. A press always lands inside it (the window is the panel), but a drag
/// can leave it and keep reporting; the tracker takes such points in its stride.
fn spot(point: Point) -> timer_core::Point {
    timer_core::Point::new(point.x, point.y)
}

/// Draws the face, then paints over everything the round bezel hides.
fn render(display: &mut SimulatorDisplay<Rgb565>, face: &Face) {
    // Drawing into the simulator cannot fail, and the fonts carry every glyph the face uses.
    timer_ui::draw(display, face).expect("the face draws");

    // Measured from the true middle of the panel, which lies between pixels 179 and 180;
    // doubled so that it stays in whole numbers.
    let size = SIZE as i32;
    let corners = (0..size)
        .flat_map(|y| (0..size).map(move |x| Point::new(x, y)))
        .filter(|point| {
            let (dx, dy) = (2 * point.x + 1 - size, 2 * point.y + 1 - size);
            dx * dx + dy * dy > size * size
        })
        .map(|point| Pixel(point, BEZEL));
    display.draw_iter(corners).expect("the bezel draws");
}

fn run(speed: u32) {
    let mut display = SimulatorDisplay::<Rgb565>::new(Size::new(SIZE, SIZE));
    let mut window = Window::new("knob-timer", &OutputSettingsBuilder::new().scale(2).build());

    let mut timer = Pomodoro::default();
    let mut alert = Alert::new();
    let mut touch = TouchTracker::new();
    let mut mouse_down = false;
    let mut mouse_at = timer_core::Point::CENTRE;

    let started = Instant::now();
    // Time already handed to the timer, in whole milliseconds since `started`. Counting from
    // a fixed start keeps the fractions a per-frame difference would round away.
    let mut accounted_ms: u64 = 0;

    println!(
        "wheel / arrows: knob   click / Space: tap   double click / D: double tap   hold / R: hold   drag / Shift+arrow: swipe   Q: quit"
    );

    // The window has to have been shown once before it can be asked for events.
    let face = Face::of(&timer);
    render(&mut display, &face);
    let mut shown = face;
    window.update(&display);

    'running: loop {
        // One pass, in the firmware's order: the tick, the alarm, what the user did, and the
        // picture last. `window.update` at the bottom sleeps out the frame, so the time is
        // read right after it and right before the input: a tap that starts the timer is not
        // charged for the frame that came before it.
        let now_ms = started.elapsed().as_millis() as u64;
        let elapsed_ms = u32::try_from(now_ms - accounted_ms).unwrap_or(u32::MAX);
        accounted_ms = now_ms;

        // The alarm runs on real time, not on `--speed`: it is about the person, not the
        // countdown. The board plays a pattern on its vibration motor where this prints.
        let found = timer_core::advance(
            &mut timer,
            &mut touch,
            &mut alert,
            elapsed_ms.saturating_mul(speed),
            now_ms,
        );
        if let Some(event) = found.event {
            println!("{event:?}");
        }
        if found.sound {
            println!("bzz bzz bzz");
        }

        let mut keys = Vec::new();
        let mut turns = 0;
        let mut swipes = Vec::new();
        let mut touches = Vec::new();
        for event in window.events() {
            match event {
                SimulatorEvent::Quit => break 'running,
                // A key held down repeats. That suits the knob, which keeps turning, and would
                // turn one tap into a stutter of starts and pauses.
                SimulatorEvent::KeyDown {
                    keycode,
                    keymod,
                    repeat,
                } => {
                    let shifted = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
                    match keycode {
                        Keycode::Q => break 'running,
                        Keycode::Left if shifted && !repeat => swipes.push(Direction::Left),
                        Keycode::Right if shifted && !repeat => swipes.push(Direction::Right),
                        Keycode::Up if shifted && !repeat => swipes.push(Direction::Up),
                        Keycode::Down if shifted && !repeat => swipes.push(Direction::Down),
                        Keycode::Right | Keycode::Up if !shifted => turns += 1,
                        Keycode::Left | Keycode::Down if !shifted => turns -= 1,
                        Keycode::Space | Keycode::Return if !repeat => {
                            keys.push(Input::Tap(timer_core::Point::CENTRE))
                        }
                        Keycode::D if !repeat => {
                            keys.push(Input::DoubleTap(timer_core::Point::CENTRE))
                        }
                        Keycode::R if !repeat => keys.push(Input::Hold),
                        _ => {}
                    }
                }
                // One detent per wheel event whatever its size: a trackpad reports a flick as
                // a few events with large deltas, and the knob should not spin through an
                // hour on one of them. With "natural" scrolling the system hands the deltas
                // over already reversed and says so; undo it, so that away from you is up.
                SimulatorEvent::MouseWheel {
                    scroll_delta,
                    direction,
                } => {
                    let flip = if direction == MouseWheelDirection::Flipped {
                        -1
                    } else {
                        1
                    };
                    if scroll_delta.y != 0 {
                        turns += scroll_delta.y.signum() * flip;
                    }
                }
                // The mouse is the finger. The recogniser is told at the moment of each event
                // as well as once a frame: a quick click can put its press and its release
                // into the same batch, and looking only afterwards would see neither.
                SimulatorEvent::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    point,
                } => {
                    mouse_down = true;
                    mouse_at = spot(point);
                    touches.extend(touch.update(Some(mouse_at), now_ms));
                }
                SimulatorEvent::MouseButtonUp {
                    mouse_btn: MouseButton::Left,
                    point,
                } => {
                    mouse_down = false;
                    mouse_at = spot(point);
                    touches.extend(touch.update(None, now_ms));
                }
                SimulatorEvent::MouseMove { point } => {
                    mouse_at = spot(point);
                    if mouse_down {
                        touches.extend(touch.update(Some(mouse_at), now_ms));
                    }
                }
                _ => {}
            }
        }

        // The same recogniser the firmware feeds from the touch controller decides what the
        // contact was.
        touches.extend(touch.update(mouse_down.then_some(mouse_at), now_ms));

        // What the window handed over in the pass a countdown finished in was done during
        // the frame before, while it still ran. None of it answers the alarm, as on the
        // board, where the knob's counter is emptied at this moment.
        let finished = matches!(found.event, Some(Event::Finished(_)));
        if finished {
            touch.forget();
            // One more reading, as the board takes right after it forgets: without it the
            // recogniser would take the next frame's new press for one from before the end.
            let _ = touch.update(mouse_down.then_some(mouse_at), now_ms);
            if turns != 0 || !keys.is_empty() || !touches.is_empty() || !swipes.is_empty() {
                println!("input from before the countdown ended: ignored");
            }
            swipes.clear();
            touches.clear();
        }
        for found in &touches {
            match found {
                // Said here because the timer has nothing to say about it yet.
                Touch::DoubleTap(at) => println!("double tap at ({}, {})", at.x, at.y),
                // There is one mode today, so a swipe has nowhere to go; it is reported all
                // the same.
                Touch::Swipe(direction) => println!("swipe {direction:?}"),
                Touch::Tap(_) | Touch::Hold => {}
            }
        }
        for direction in swipes {
            println!("swipe {direction:?}");
        }
        let busy = touch.busy(now_ms);
        if turns != 0 && busy && !finished {
            println!("knob ignored: the mouse is on the glass");
        }

        for input in heard(finished, keys, &touches, turns, busy) {
            if let Some(event) = timer.handle(input) {
                println!("{event:?}");
            }
        }
        // Where the board tells its motor to stop, whether or not a buzz is still playing.
        if alert.answered(timer.state()) {
            println!("alarm answered: motor told to stop");
        }

        // Like the firmware, draw only when the face has changed.
        let face = Face::of(&timer);
        if shown != face {
            render(&mut display, &face);
            shown = face;
        }
        // Presents the picture, and sleeps as long as it takes to hold 60 frames a second.
        window.update(&display);
    }
}

/// What the timer is told in one pass, in the board's order: the keys, the touches, and the
/// knob last, as one net number, the way the board's counter hands its clicks over.
///
/// A turn under a finger on the glass (`busy`) is dropped: on the board such a finger nudges
/// the knob. In the pass a countdown finished in, everything is dropped.
fn heard(
    finished: bool,
    keys: Vec<Input>,
    touches: &[Touch],
    turns: i32,
    busy: bool,
) -> Vec<Input> {
    if finished {
        return Vec::new();
    }
    let mut inputs = keys;
    for found in touches {
        match *found {
            Touch::Tap(at) => inputs.push(Input::Tap(at)),
            Touch::DoubleTap(at) => inputs.push(Input::DoubleTap(at)),
            Touch::Hold => inputs.push(Input::Hold),
            Touch::Swipe(_) => {}
        }
    }
    if turns != 0 && !busy {
        inputs.push(Input::Turn(turns));
    }
    inputs
}

/// Writes one picture per state, for the README and for looking at the face without a window.
fn screenshots(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;

    let idle = Pomodoro::default();

    let mut running = Pomodoro::default();
    running.handle(Input::Tap(timer_core::Point::CENTRE));
    running.tick(9 * 60_000 + 18_000);

    let mut paused = running.clone();
    paused.handle(Input::Tap(timer_core::Point::CENTRE));

    let mut done = Pomodoro::default();
    done.handle(Input::Tap(timer_core::Point::CENTRE));
    done.tick(u32::MAX);

    // The short break after the first focus, part way through.
    let mut short_break = done.clone();
    short_break.handle(Input::Tap(timer_core::Point::CENTRE));
    short_break.tick(2 * 60_000 + 47_000);

    let mut break_over = short_break.clone();
    break_over.tick(u32::MAX);

    // The long break, which comes after the fourth focus, waiting to be started.
    let mut long_break = Pomodoro::default();
    for _ in 0..7 {
        long_break.handle(Input::Tap(timer_core::Point::CENTRE));
        long_break.tick(u32::MAX);
    }
    long_break.handle(Input::Turn(0));

    // The two that are hardest on the layout: wide digits throughout, and narrow ones.
    let mut widest = Pomodoro::default();
    widest.handle(Input::Turn(74));
    widest.handle(Input::Tap(timer_core::Point::CENTRE));
    widest.tick(50 * 60_000 + 12_000);

    let mut narrowest = Pomodoro::default();
    narrowest.handle(Input::Turn(-13));
    narrowest.handle(Input::Tap(timer_core::Point::CENTRE));
    narrowest.tick(49_000);

    let settings = OutputSettingsBuilder::new().scale(1).build();
    for (name, timer) in [
        ("idle", &idle),
        ("running", &running),
        ("paused", &paused),
        ("done", &done),
        ("short-break", &short_break),
        ("break-over", &break_over),
        ("long-break", &long_break),
        ("widest", &widest),
        ("narrowest", &narrowest),
    ] {
        let mut display = SimulatorDisplay::<Rgb565>::new(Size::new(SIZE, SIZE));
        render(&mut display, &Face::of(timer));
        let path = dir.join(format!("{name}.png"));
        display
            .to_rgb_output_image(&settings)
            .save_png(&path)
            .map_err(|err| format!("{}: {err}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Mode, String> {
        parse(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn the_arguments_mean_what_the_usage_says() {
        assert!(matches!(parsed(&[]), Ok(Mode::Window { speed: 1 })));
        assert!(matches!(
            parsed(&["--speed", "60"]),
            Ok(Mode::Window { speed: 60 })
        ));
        assert!(matches!(
            parsed(&["--speed", "3600"]),
            Ok(Mode::Window { speed: 3600 })
        ));
        assert!(matches!(
            parsed(&["--screenshots", "out"]),
            Ok(Mode::Screenshots(dir)) if dir == Path::new("out")
        ));
        assert!(matches!(parsed(&["-h"]), Ok(Mode::Help)));
        assert!(matches!(parsed(&["--help"]), Ok(Mode::Help)));
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        for args in [
            &["--speed"][..],
            &["--speed", "0"],
            &["--speed", "3601"],
            &["--speed", "-5"],
            &["--speed", "fast"],
            &["--screenshots"],
            &["--screenshots", ""],
            &["--screenshots", "-h"],
            &["--screenshots", "--speed"],
            &["--screenshots", "out", "--speed", "2"],
            &["--speed", "2", "--screenshots", "out"],
            &["out"],
        ] {
            assert!(parsed(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn a_pass_tells_the_timer_touches_first_and_the_knob_last() {
        let at = timer_core::Point::new(100, 200);
        assert_eq!(
            heard(
                false,
                vec![Input::Hold],
                &[Touch::Tap(at), Touch::Swipe(Direction::Left)],
                3,
                false
            ),
            [Input::Hold, Input::Tap(at), Input::Turn(3)]
        );
        // Clicks that cancelled each other are no turn at all.
        assert_eq!(heard(false, Vec::new(), &[], 0, false), []);
    }

    #[test]
    fn a_turn_under_a_finger_is_dropped() {
        assert_eq!(
            heard(false, Vec::new(), &[Touch::Hold], -2, true),
            [Input::Hold]
        );
    }

    #[test]
    fn nothing_from_the_pass_a_countdown_finished_in_reaches_the_timer() {
        let at = timer_core::Point::CENTRE;
        assert_eq!(
            heard(
                true,
                vec![Input::Tap(at), Input::Hold],
                &[Touch::DoubleTap(at)],
                1,
                false
            ),
            []
        );

        // And so the alarm it started is still there to be answered.
        let mut timer = Pomodoro::default();
        let mut touch = TouchTracker::new();
        let mut alert = Alert::new();
        timer.handle(Input::Tap(at));
        let found = timer_core::advance(&mut timer, &mut touch, &mut alert, u32::MAX, 17);
        let finished = matches!(found.event, Some(Event::Finished(_)));
        assert!(finished && found.sound);
        for input in heard(finished, vec![Input::Tap(at)], &[], 1, false) {
            timer.handle(input);
        }
        assert_eq!(timer.state(), timer_core::State::Done);
    }
}
