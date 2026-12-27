//! The timer's logic, and nothing else.
//!
//! This crate knows nothing about screens, knobs or chips. It is handed what the user did
//! ([`Input`]) and how much time went by ([`Pomodoro::tick`]), and it answers with a state to
//! draw and, now and then, an [`Event`] to react to. That is what lets the same code run in
//! the desktop simulator, in `cargo test`, and on the ESP32-S3.
//!
//! # The cycle
//!
//! Focus, short break, focus, short break, and after every [`ROUNDS`]th focus a long break;
//! then round one again. Each of the three kinds of phase keeps a length of its own.
//!
//! **Nothing advances by itself.** A phase that runs out stops at [`State::Done`], the alarm
//! nags (`alert`), and the tap that answers it starts the next phase. A break begins when you
//! have actually put the work down, and a focus when you have actually sat down again.
//!
//! # The gestures
//!
//! The device has a knob that turns but does not press, and a touch screen.
//!
//! | | Idle | Running | Paused | Done |
//! |---|---|---|---|---|
//! | turn | sets this phase's length | nothing: a sleeve must not change a running timer | nothing | next phase, idle, and sets it |
//! | tap | start | pause | resume | next phase, started |
//! | double tap | as a tap, for now | as a tap, for now | as a tap, for now | as a tap, for now |
//! | hold | back to focus, round 1 | this phase again, idle | this phase again, idle | back to focus, round 1 |
//!
//! Hold works in two steps: once to give up on the phase, once more to give up on the cycle.
//! A tap carries where it landed and a double tap exists, for the settings-by-label and the
//! skip that are decided but not built (design decisions D8 and D12). Until the skip is
//! built, a double tap does what one tap does: two quick taps must not add up to nothing.

#![no_std]

pub mod alert;
pub mod knob;
pub mod touch;

/// Shortest length the knob can set, in minutes.
pub const MIN_MINUTES: u32 = 1;
/// Longest length the knob can set, in minutes. Two digits is what the screen shows.
pub const MAX_MINUTES: u32 = 99;

/// Focus phases in a cycle; the long break follows the last of them.
pub const ROUNDS: u32 = 4;

/// A place on the panel: x to the right, y down, both 0 to 359. The glass is the circle
/// inside that square, centred between pixels 179 and 180.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// The middle of the glass, to the nearest pixel.
    pub const CENTRE: Point = Point::new(180, 180);
}

/// Which way a swipe went, in the picture's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// What the user did, in the device's own vocabulary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// The knob moved by this many clicks. Positive is clockwise.
    Turn(i32),
    /// A short touch, and where it landed.
    Tap(Point),
    /// Two short touches in quick succession, and where the first landed.
    DoubleTap(Point),
    /// A touch held down.
    Hold,
}

/// What kind of phase this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

/// Where the phase stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Set and waiting. The knob changes the length.
    Idle,
    /// Counting down.
    Running,
    /// Stopped part way, keeping its remaining time.
    Paused,
    /// Reached zero and not yet answered.
    Done,
}

/// Something that happened and is worth reacting to once: a line in a log, a click of the
/// motor. What is on the screen is not an event; it is read from the [`Pomodoro`] itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A phase began counting from its full length.
    Started(Phase),
    Paused,
    Resumed,
    /// The phase reached zero. The alarm starts here.
    Finished(Phase),
    /// The phase was given up and stands idle at its full length again.
    PhaseReset,
    /// The cycle was given up: focus, round one.
    CycleReset,
}

/// How long each kind of phase lasts, in minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lengths {
    pub focus: u32,
    pub short_break: u32,
    pub long_break: u32,
}

impl Default for Lengths {
    fn default() -> Self {
        Self {
            focus: 25,
            short_break: 5,
            long_break: 15,
        }
    }
}

impl Lengths {
    fn of(&self, phase: Phase) -> u32 {
        match phase {
            Phase::Focus => self.focus,
            Phase::ShortBreak => self.short_break,
            Phase::LongBreak => self.long_break,
        }
    }

    fn of_mut(&mut self, phase: Phase) -> &mut u32 {
        match phase {
            Phase::Focus => &mut self.focus,
            Phase::ShortBreak => &mut self.short_break,
            Phase::LongBreak => &mut self.long_break,
        }
    }

    /// The same lengths, each pulled into what the knob could have set.
    fn clamped(self) -> Self {
        Self {
            focus: self.focus.clamp(MIN_MINUTES, MAX_MINUTES),
            short_break: self.short_break.clamp(MIN_MINUTES, MAX_MINUTES),
            long_break: self.long_break.clamp(MIN_MINUTES, MAX_MINUTES),
        }
    }
}

/// The pomodoro cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pomodoro {
    lengths: Lengths,
    phase: Phase,
    /// Which focus this is, or which focus the current break follows: 1 to [`ROUNDS`].
    round: u32,
    remaining_ms: u32,
    state: State,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self::new(Lengths::default())
    }
}

impl Pomodoro {
    /// The first focus of a cycle, idle.
    pub fn new(lengths: Lengths) -> Self {
        let lengths = lengths.clamped();
        Self {
            lengths,
            phase: Phase::Focus,
            round: 1,
            remaining_ms: lengths.focus * 60_000,
            state: State::Idle,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Which focus of the cycle this is, or which one the current break follows. Counts from 1.
    pub fn round(&self) -> u32 {
        self.round
    }

    pub fn lengths(&self) -> Lengths {
        self.lengths
    }

    /// The current phase's length in seconds.
    pub fn total_secs(&self) -> u32 {
        self.lengths.of(self.phase) * 60
    }

    /// Whole seconds left, rounded up: a phase that has 0.4 s to go still shows `00:01`, and
    /// `00:00` is only ever shown once it is over.
    pub fn remaining_secs(&self) -> u32 {
        self.remaining_ms.div_ceil(1000)
    }

    /// Applies what the user did. See the table at the top of this crate.
    pub fn handle(&mut self, input: Input) -> Option<Event> {
        match (self.state, input) {
            (State::Idle, Input::Turn(clicks)) => {
                self.adjust(clicks);
                None
            }
            (State::Running | State::Paused, Input::Turn(_)) => None,
            // Reaching for the knob when a phase is over means "the next one, but not yet".
            (State::Done, Input::Turn(clicks)) => {
                self.advance();
                self.adjust(clicks);
                None
            }

            (State::Idle, Input::Tap(_)) => {
                self.state = State::Running;
                Some(Event::Started(self.phase))
            }
            (State::Running, Input::Tap(_)) => {
                self.state = State::Paused;
                Some(Event::Paused)
            }
            (State::Paused, Input::Tap(_)) => {
                self.state = State::Running;
                Some(Event::Resumed)
            }
            (State::Done, Input::Tap(_)) => {
                self.advance();
                self.state = State::Running;
                Some(Event::Started(self.phase))
            }
            // The skip (design decision D12) is not built yet. Meanwhile a second quick tap
            // must not cancel the first: the two, which the touch driver folds into one, do
            // what one tap does.
            (_, Input::DoubleTap(at)) => self.handle(Input::Tap(at)),

            (State::Running | State::Paused, Input::Hold) => {
                self.rewind();
                Some(Event::PhaseReset)
            }
            (State::Idle | State::Done, Input::Hold) => {
                self.phase = Phase::Focus;
                self.round = 1;
                self.rewind();
                Some(Event::CycleReset)
            }
        }
    }

    /// Moves time forward by `elapsed_ms`.
    ///
    /// Returns [`Event::Finished`] on the one tick that reaches zero. Time past zero is
    /// dropped, not carried into the next phase: the next phase does not start until somebody
    /// taps.
    pub fn tick(&mut self, elapsed_ms: u32) -> Option<Event> {
        if self.state != State::Running {
            return None;
        }
        self.remaining_ms = self.remaining_ms.saturating_sub(elapsed_ms);
        if self.remaining_ms == 0 {
            self.state = State::Done;
            return Some(Event::Finished(self.phase));
        }
        None
    }

    /// Changes the current phase's length by `clicks` minutes and stands it at the new length.
    fn adjust(&mut self, clicks: i32) {
        let minutes = i64::from(self.lengths.of(self.phase)) + i64::from(clicks);
        let minutes = minutes.clamp(i64::from(MIN_MINUTES), i64::from(MAX_MINUTES));
        *self.lengths.of_mut(self.phase) = minutes as u32;
        self.rewind();
    }

    /// The current phase again, idle at its full length.
    fn rewind(&mut self) {
        self.remaining_ms = self.lengths.of(self.phase) * 60_000;
        self.state = State::Idle;
    }

    /// On to the next phase of the cycle, idle at its full length.
    fn advance(&mut self) {
        (self.phase, self.round) = match self.phase {
            Phase::Focus if self.round >= ROUNDS => (Phase::LongBreak, self.round),
            Phase::Focus => (Phase::ShortBreak, self.round),
            Phase::ShortBreak => (Phase::Focus, self.round + 1),
            Phase::LongBreak => (Phase::Focus, 1),
        };
        self.rewind();
    }
}

/// What the start of a pass found: see [`advance`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Advance {
    /// What the tick had to say, for the log.
    pub event: Option<Event>,
    /// Whether the alarm should sound now.
    pub sound: bool,
}

/// The start of every pass, the same in both front-ends: time moves on, and then the alarm
/// is asked, before any input is heard.
///
/// When the tick finishes a countdown, the touches under way are forgotten (they belong to
/// the countdown that has just ended, see [`touch::TouchTracker::forget`]) and the alarm
/// starts over. A front-end that keeps knob clicks of its own from before this moment drops
/// them too.
///
/// `elapsed_ms` is the countdown's time, which the simulator (`--speed`) and a test build of
/// the firmware may speed up; `now_ms` is the alarm's clock, which is real time.
///
/// The end of every pass's input is the same in both as well: [`alert::Alert::answered`] is
/// asked whether the buzz under way should be cut short.
pub fn advance(
    timer: &mut Pomodoro,
    taps: &mut touch::TouchTracker,
    alarm: &mut alert::Alert,
    elapsed_ms: u32,
    now_ms: u64,
) -> Advance {
    let event = timer.tick(elapsed_ms);
    if let Some(Event::Finished(_)) = event {
        taps.forget();
        alarm.finished();
    }
    Advance {
        event,
        sound: alarm.update(timer.state(), now_ms),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    /// Runs the current phase out and answers the alarm with a tap.
    fn finish_and_tap(timer: &mut Pomodoro) {
        if timer.state() != State::Running {
            timer.handle(Input::Tap(Point::CENTRE));
        }
        assert_eq!(timer.tick(u32::MAX), Some(Event::Finished(timer.phase())));
        timer.handle(Input::Tap(Point::CENTRE));
    }

    #[test]
    fn starts_idle_at_the_first_focus() {
        let timer = Pomodoro::default();
        assert_eq!(timer.state(), State::Idle);
        assert_eq!(timer.phase(), Phase::Focus);
        assert_eq!(timer.round(), 1);
        assert_eq!(timer.remaining_secs(), 25 * 60);
        assert_eq!(timer.total_secs(), 25 * 60);
    }

    #[test]
    fn the_cycle_is_four_focuses_three_short_breaks_and_a_long_one() {
        let mut timer = Pomodoro::default();
        let mut seen = Vec::new();
        for _ in 0..9 {
            seen.push((timer.phase(), timer.round()));
            finish_and_tap(&mut timer);
        }
        assert_eq!(
            seen,
            [
                (Phase::Focus, 1),
                (Phase::ShortBreak, 1),
                (Phase::Focus, 2),
                (Phase::ShortBreak, 2),
                (Phase::Focus, 3),
                (Phase::ShortBreak, 3),
                (Phase::Focus, 4),
                (Phase::LongBreak, 4),
                (Phase::Focus, 1),
            ]
        );
    }

    #[test]
    fn a_double_tap_does_what_a_tap_does_until_the_skip_is_built() {
        let mut timer = Pomodoro::default();
        let double = Input::DoubleTap(Point::CENTRE);
        assert_eq!(timer.handle(double), Some(Event::Started(Phase::Focus)));
        assert_eq!(timer.handle(double), Some(Event::Paused));
        assert_eq!(timer.handle(double), Some(Event::Resumed));
        assert_eq!(timer.tick(u32::MAX), Some(Event::Finished(Phase::Focus)));
        assert_eq!(
            timer.handle(double),
            Some(Event::Started(Phase::ShortBreak))
        );
    }

    #[test]
    fn nothing_advances_until_the_alarm_is_answered() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        assert_eq!(timer.tick(u32::MAX), Some(Event::Finished(Phase::Focus)));
        for _ in 0..1000 {
            assert_eq!(timer.tick(60_000), None);
        }
        assert_eq!(timer.state(), State::Done);
        assert_eq!(timer.phase(), Phase::Focus);
        assert_eq!(timer.remaining_secs(), 0);
    }

    #[test]
    fn the_tap_that_answers_the_alarm_starts_the_next_phase() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        timer.tick(u32::MAX);
        assert_eq!(
            timer.handle(Input::Tap(Point::CENTRE)),
            Some(Event::Started(Phase::ShortBreak))
        );
        assert_eq!(timer.state(), State::Running);
        assert_eq!(timer.remaining_secs(), 5 * 60);
    }

    #[test]
    fn the_knob_after_done_moves_on_without_starting() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        timer.tick(u32::MAX);
        assert_eq!(timer.handle(Input::Turn(2)), None);
        assert_eq!(timer.phase(), Phase::ShortBreak);
        assert_eq!(timer.state(), State::Idle);
        assert_eq!(timer.remaining_secs(), 7 * 60);
    }

    #[test]
    fn the_knob_after_the_fourth_focus_moves_on_to_the_long_break() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        for _ in 0..6 {
            finish_and_tap(&mut timer);
        }
        timer.tick(u32::MAX);
        assert_eq!((timer.phase(), timer.round()), (Phase::Focus, 4));
        assert_eq!(timer.handle(Input::Turn(5)), None);
        assert_eq!(timer.phase(), Phase::LongBreak);
        assert_eq!(timer.state(), State::Idle);
        assert_eq!(timer.remaining_secs(), 20 * 60);
    }

    #[test]
    fn each_kind_of_phase_remembers_its_own_length() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Turn(5));
        assert_eq!(timer.lengths().focus, 30);

        finish_and_tap(&mut timer); // now in the short break, running
        timer.handle(Input::Hold); // give the break up, to set it
        timer.handle(Input::Turn(-2));
        assert_eq!(timer.lengths().short_break, 3);

        finish_and_tap(&mut timer); // focus 2
        assert_eq!(timer.phase(), Phase::Focus);
        assert_eq!(timer.remaining_secs(), 30 * 60);
        finish_and_tap(&mut timer); // short break 2
        assert_eq!(timer.remaining_secs(), 3 * 60);
        assert_eq!(timer.lengths().long_break, 15);
    }

    #[test]
    fn knob_stays_within_bounds() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Turn(-1000));
        assert_eq!(timer.lengths().focus, MIN_MINUTES);
        timer.handle(Input::Turn(i32::MAX));
        assert_eq!(timer.lengths().focus, MAX_MINUTES);
        timer.handle(Input::Turn(i32::MIN));
        assert_eq!(timer.lengths().focus, MIN_MINUTES);
    }

    #[test]
    fn lengths_handed_in_are_pulled_into_bounds() {
        let timer = Pomodoro::new(Lengths {
            focus: 0,
            short_break: 500,
            long_break: 15,
        });
        assert_eq!(
            timer.lengths(),
            Lengths {
                focus: MIN_MINUTES,
                short_break: MAX_MINUTES,
                long_break: 15
            }
        );
    }

    #[test]
    fn knob_is_ignored_while_counting() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        timer.handle(Input::Turn(7));
        assert_eq!(timer.lengths().focus, 25);

        timer.handle(Input::Tap(Point::CENTRE));
        assert_eq!(timer.state(), State::Paused);
        timer.handle(Input::Turn(7));
        assert_eq!(timer.lengths().focus, 25);
    }

    #[test]
    fn tap_starts_pauses_and_resumes() {
        let mut timer = Pomodoro::default();
        assert_eq!(
            timer.handle(Input::Tap(Point::CENTRE)),
            Some(Event::Started(Phase::Focus))
        );
        assert_eq!(timer.tick(10_000), None);

        assert_eq!(timer.handle(Input::Tap(Point::CENTRE)), Some(Event::Paused));
        assert_eq!(timer.tick(10_000), None);
        assert_eq!(timer.remaining_secs(), 25 * 60 - 10);

        assert_eq!(
            timer.handle(Input::Tap(Point::CENTRE)),
            Some(Event::Resumed)
        );
        assert_eq!(timer.state(), State::Running);
    }

    #[test]
    fn time_only_moves_while_running() {
        let mut timer = Pomodoro::default();
        assert_eq!(timer.tick(30_000), None);
        assert_eq!(timer.remaining_secs(), 25 * 60);
    }

    #[test]
    fn hold_gives_up_the_phase_first_and_the_cycle_second() {
        let mut timer = Pomodoro::default();
        finish_and_tap(&mut timer);
        finish_and_tap(&mut timer);
        assert_eq!((timer.phase(), timer.round()), (Phase::Focus, 2));
        timer.tick(60_000);

        assert_eq!(timer.handle(Input::Hold), Some(Event::PhaseReset));
        assert_eq!((timer.phase(), timer.round()), (Phase::Focus, 2));
        assert_eq!(timer.state(), State::Idle);
        assert_eq!(timer.remaining_secs(), 25 * 60);

        assert_eq!(timer.handle(Input::Hold), Some(Event::CycleReset));
        assert_eq!((timer.phase(), timer.round()), (Phase::Focus, 1));
        assert_eq!(timer.state(), State::Idle);
    }

    #[test]
    fn hold_on_a_paused_phase_gives_up_the_phase_only() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        finish_and_tap(&mut timer); // the short break, running
        timer.tick(90_000);
        assert_eq!(timer.handle(Input::Tap(Point::CENTRE)), Some(Event::Paused));
        assert_eq!(timer.handle(Input::Hold), Some(Event::PhaseReset));
        assert_eq!((timer.phase(), timer.round()), (Phase::ShortBreak, 1));
        assert_eq!(timer.state(), State::Idle);
        assert_eq!(timer.remaining_secs(), 5 * 60);
    }

    #[test]
    fn hold_on_a_finished_phase_gives_up_the_cycle() {
        let mut timer = Pomodoro::default();
        finish_and_tap(&mut timer);
        timer.tick(u32::MAX);
        assert_eq!(timer.state(), State::Done);
        assert_eq!(timer.handle(Input::Hold), Some(Event::CycleReset));
        assert_eq!((timer.phase(), timer.round()), (Phase::Focus, 1));
    }

    #[test]
    fn a_reset_keeps_the_lengths() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Turn(10));
        timer.handle(Input::Hold);
        assert_eq!(timer.lengths().focus, 35);
        assert_eq!(timer.remaining_secs(), 35 * 60);
    }

    #[test]
    fn seconds_round_up() {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        timer.tick(1);
        assert_eq!(timer.remaining_secs(), 25 * 60);
        timer.tick(999);
        assert_eq!(timer.remaining_secs(), 25 * 60 - 1);
    }

    /// Whatever is done to it, the timer stays consistent with itself.
    #[test]
    fn invariants_hold_under_random_input() {
        // A small xorshift, so the run is the same every time.
        let mut seed: u32 = 0x9e37_79b9;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };

        for round in 0..200 {
            let mut timer = Pomodoro::new(Lengths {
                focus: next() % 200,
                short_break: next() % 200,
                long_break: next() % 200,
            });
            for _ in 0..500 {
                let before = timer.clone();
                let event = match next() % 9 {
                    0 => timer.handle(Input::Tap(Point::CENTRE)),
                    8 => timer.handle(Input::DoubleTap(Point::new(
                        (next() % 360) as i32,
                        (next() % 360) as i32,
                    ))),
                    1 => timer.handle(Input::Hold),
                    2 => timer.handle(Input::Turn((next() % 7) as i32 - 3)),
                    3 => timer.handle(Input::Turn(if next() % 2 == 0 {
                        i32::MIN
                    } else {
                        i32::MAX
                    })),
                    4 => timer.tick(u32::MAX),
                    5 => timer.tick(0),
                    _ => timer.tick(next() % 120_000),
                };

                let lengths = timer.lengths();
                for minutes in [lengths.focus, lengths.short_break, lengths.long_break] {
                    assert!(
                        (MIN_MINUTES..=MAX_MINUTES).contains(&minutes),
                        "round {round}"
                    );
                }
                assert!((1..=ROUNDS).contains(&timer.round()));
                if timer.phase() == Phase::LongBreak {
                    assert_eq!(timer.round(), ROUNDS);
                }
                assert!(timer.remaining_secs() <= timer.total_secs());
                match timer.state() {
                    State::Idle => assert_eq!(timer.remaining_secs(), timer.total_secs()),
                    State::Running | State::Paused => assert!(timer.remaining_secs() > 0),
                    State::Done => assert_eq!(timer.remaining_secs(), 0),
                }
                // `Finished` is reported on the way into `Done`, and only then.
                let entered_done = before.state() != State::Done && timer.state() == State::Done;
                assert_eq!(
                    matches!(event, Some(Event::Finished(_))),
                    entered_done,
                    "round {round}"
                );
                // A phase only changes on the way out of `Done`, or by giving the cycle up.
                if timer.phase() != before.phase() || timer.round() != before.round() {
                    assert!(
                        before.state() == State::Done || event == Some(Event::CycleReset),
                        "round {round}: {before:?} -> {timer:?}"
                    );
                }
            }
        }
    }

    // ---- one pass, as both front-ends run it ----

    /// One pass in the order both front-ends keep: [`advance`], then the touch reading, then
    /// the question whether an alarm was answered. Returns whether the alarm sounded.
    fn pass(
        timer: &mut Pomodoro,
        taps: &mut touch::TouchTracker,
        alarm: &mut alert::Alert,
        elapsed_ms: u32,
        finger: Option<Point>,
        now_ms: u64,
    ) -> bool {
        let sounded = advance(timer, taps, alarm, elapsed_ms, now_ms).sound;
        match taps.update(finger, now_ms) {
            Some(touch::Touch::Tap(at)) => drop(timer.handle(Input::Tap(at))),
            Some(touch::Touch::DoubleTap(at)) => drop(timer.handle(Input::DoubleTap(at))),
            Some(touch::Touch::Hold) => drop(timer.handle(Input::Hold)),
            Some(touch::Touch::Swipe(_)) | None => {}
        }
        // Asked in every pass, as the front-ends do; the tests that care ask for themselves.
        let _ = alarm.answered(timer.state());
        sounded
    }

    /// As [`pass`], with a knob: `clicks` are heard after the touch. Returns whether the
    /// alarm sounded and whether it was cut short.
    fn pass_with_knob(
        timer: &mut Pomodoro,
        taps: &mut touch::TouchTracker,
        alarm: &mut alert::Alert,
        elapsed_ms: u32,
        finger: Option<Point>,
        clicks: i32,
        now_ms: u64,
    ) -> (bool, bool) {
        let sounded = advance(timer, taps, alarm, elapsed_ms, now_ms).sound;
        match taps.update(finger, now_ms) {
            Some(touch::Touch::Tap(at)) => drop(timer.handle(Input::Tap(at))),
            Some(touch::Touch::DoubleTap(at)) => drop(timer.handle(Input::DoubleTap(at))),
            Some(touch::Touch::Hold) => drop(timer.handle(Input::Hold)),
            Some(touch::Touch::Swipe(_)) | None => {}
        }
        if clicks != 0 {
            timer.handle(Input::Turn(clicks));
        }
        (sounded, alarm.answered(timer.state()))
    }

    /// A focus phase running with `left_ms` to go, and a tracker that has seen the glass empty.
    fn nearly_done(left_ms: u32) -> (Pomodoro, touch::TouchTracker, alert::Alert) {
        let mut timer = Pomodoro::default();
        timer.handle(Input::Tap(Point::CENTRE));
        let total_ms = timer.total_secs() * 1000;
        assert_eq!(timer.tick(total_ms - left_ms), None);
        let mut taps = touch::TouchTracker::new();
        taps.update(None, 0);
        (timer, taps, alert::Alert::new())
    }

    #[test]
    fn a_tap_made_just_before_the_end_does_not_start_the_next_phase() {
        // 250 ms to go; a 40 ms tap now would be answered about 370 ms from now.
        let (mut timer, mut taps, mut alarm) = nearly_done(250);
        let mut sounded = 0;
        for now in (10..=2000u64).step_by(10) {
            let finger = (now <= 40).then_some(Point::CENTRE);
            sounded += u32::from(pass(&mut timer, &mut taps, &mut alarm, 10, finger, now));
        }
        assert_eq!((timer.phase(), timer.state()), (Phase::Focus, State::Done));
        assert_eq!(sounded, 1);
    }

    #[test]
    fn a_hold_that_straddles_the_end_does_not_give_up_the_cycle() {
        let (mut timer, mut taps, mut alarm) = nearly_done(300);
        for now in (10..=2000u64).step_by(10) {
            pass(
                &mut timer,
                &mut taps,
                &mut alarm,
                10,
                Some(Point::CENTRE),
                now,
            );
        }
        assert_eq!((timer.phase(), timer.state()), (Phase::Focus, State::Done));
    }

    #[test]
    fn a_tap_made_after_the_end_answers_the_alarm() {
        let (mut timer, mut taps, mut alarm) = nearly_done(100);
        for now in (10..=2000u64).step_by(10) {
            let finger = (500..=540).contains(&now).then_some(Point::CENTRE);
            pass(&mut timer, &mut taps, &mut alarm, 10, finger, now);
        }
        assert_eq!(
            (timer.phase(), timer.state()),
            (Phase::ShortBreak, State::Running)
        );
    }

    #[test]
    fn the_alarm_sounds_even_when_a_turn_answers_it_in_the_pass_it_finished_in() {
        let (mut timer, mut taps, mut alarm) = nearly_done(5);
        let found = advance(&mut timer, &mut taps, &mut alarm, 10, 10);
        // The alarm is asked before the knob is heard.
        assert_eq!(found.event, Some(Event::Finished(Phase::Focus)));
        assert!(found.sound);
        timer.handle(Input::Turn(1));
        assert_ne!(timer.state(), State::Done);
        // And that first buzz is left to play out: without it nobody would know of the end.
        assert!(!alarm.answered(timer.state()));
        assert!(!alarm.update(timer.state(), 20));
        assert!(!alarm.answered(timer.state()));
    }

    /// Ten-millisecond passes from 10 ms to `until_ms`, with a finger and a knob that are
    /// functions of the time. Lists the passes the alarm sounded in and the ones it was cut in.
    fn passes(
        timer: &mut Pomodoro,
        taps: &mut touch::TouchTracker,
        alarm: &mut alert::Alert,
        until_ms: u64,
        finger: impl Fn(u64) -> Option<Point>,
        clicks: impl Fn(u64) -> i32,
    ) -> (Vec<u64>, Vec<u64>) {
        let (mut sounded, mut cut) = (Vec::new(), Vec::new());
        for now in (10..=until_ms).step_by(10) {
            let (sound, stop) =
                pass_with_knob(timer, taps, alarm, 10, finger(now), clicks(now), now);
            if sound {
                sounded.push(now);
            }
            if stop {
                cut.push(now);
            }
        }
        (sounded, cut)
    }

    #[test]
    fn a_turn_cuts_the_alarm_short_in_the_pass_it_arrives_in() {
        // The countdown ends at 100 ms; the knob moves at 500 ms, in the middle of the first
        // buzz, which lasts some 0.8 s on the board.
        let (mut timer, mut taps, mut alarm) = nearly_done(100);
        let (sounded, cut) = passes(
            &mut timer,
            &mut taps,
            &mut alarm,
            20_000,
            |_| None,
            |now| i32::from(now == 500),
        );
        assert_eq!(sounded, [100]);
        assert_eq!(cut, [500]);
        assert_eq!(
            (timer.phase(), timer.state()),
            (Phase::ShortBreak, State::Idle)
        );
    }

    #[test]
    fn a_tap_cuts_the_alarm_short_when_it_is_answered_not_when_it_is_made() {
        // A 40 ms tap from 3 s on. It is answered once the double-tap window has gone by, and
        // that is when the buzz stops; the repeat at 2.6 s has sounded by then.
        let (mut timer, mut taps, mut alarm) = nearly_done(100);
        let (sounded, cut) = passes(
            &mut timer,
            &mut taps,
            &mut alarm,
            20_000,
            |now| (3000..=3040).contains(&now).then_some(Point::CENTRE),
            |_| 0,
        );
        assert_eq!(sounded, [100, 2600]);
        assert_eq!(cut.len(), 1);
        assert!((3300..=3500).contains(&cut[0]), "cut at {cut:?}");
        assert_eq!(
            (timer.phase(), timer.state()),
            (Phase::ShortBreak, State::Running)
        );
    }

    #[test]
    fn a_hold_cuts_the_alarm_short_when_it_lands() {
        let (mut timer, mut taps, mut alarm) = nearly_done(100);
        let (sounded, cut) = passes(
            &mut timer,
            &mut taps,
            &mut alarm,
            20_000,
            |now| (1000..=2000).contains(&now).then_some(Point::CENTRE),
            |_| 0,
        );
        assert_eq!(sounded, [100]);
        assert_eq!(cut.len(), 1);
        assert!((1600..=1700).contains(&cut[0]), "cut at {cut:?}");
        assert_eq!((timer.phase(), timer.state()), (Phase::Focus, State::Idle));
        assert_eq!(timer.round(), 1);
    }

    #[test]
    fn an_alarm_nobody_answers_is_never_cut() {
        let (mut timer, mut taps, mut alarm) = nearly_done(100);
        let (sounded, cut) = passes(&mut timer, &mut taps, &mut alarm, 60_000, |_| None, |_| 0);
        assert_eq!(sounded.len(), alert::TIMES as usize);
        assert_eq!(cut, []);
    }

    #[test]
    fn a_turn_in_the_pass_a_countdown_finishes_in_leaves_its_one_buzz_alone() {
        let (mut timer, mut taps, mut alarm) = nearly_done(100);
        let (sounded, cut) = passes(
            &mut timer,
            &mut taps,
            &mut alarm,
            20_000,
            |_| None,
            |now| i32::from(now == 100),
        );
        assert_eq!(sounded, [100]);
        assert_eq!(cut, []);
        assert_eq!(
            (timer.phase(), timer.state()),
            (Phase::ShortBreak, State::Idle)
        );
    }

    #[test]
    fn the_second_reading_of_the_pass_a_countdown_finishes_in_cannot_answer() {
        // The firmware asks the alarm twice in a pass that redraws, so the alarm's own
        // protection of a first buzz is over by the second touch reading. What protects it
        // there is the recogniser, which forgot every touch at the finish: whatever the
        // finger does around the end, nothing is cut in that pass.
        let mut tried = 0;
        for down_at in (-900i64..=60).step_by(5) {
            for up_after in [5i64, 20, 40, 100, 400, 5000] {
                // One second to go, so that a touch from well before the end is seen whole.
                let (mut timer, mut taps, mut alarm) = nearly_done(1000);
                let finger = |now: u64| {
                    let since_end = now as i64 - 1000;
                    (down_at..down_at + up_after)
                        .contains(&since_end)
                        .then_some(Point::CENTRE)
                };
                // Up to the last pass before the end, ten milliseconds at a time.
                for now in (10..=990u64).step_by(10) {
                    pass(&mut timer, &mut taps, &mut alarm, 10, finger(now), now);
                }
                // A touch that was answered before the end paused or gave up the countdown:
                // not the case in hand.
                if timer.state() != State::Running {
                    continue;
                }
                tried += 1;

                // The finishing pass, as the firmware runs it when it redraws.
                assert!(advance(&mut timer, &mut taps, &mut alarm, 10, 1000).sound);
                if let Some(found) = taps.update(finger(1000), 1000) {
                    panic!("first reading heard {found:?} (down at {down_at})");
                }
                assert!(!alarm.answered(timer.state()));
                // Drawing takes some twenty to forty milliseconds; then the second look.
                for drawn in [20u64, 40] {
                    let (mut timer, mut taps, mut alarm) = (timer.clone(), taps.clone(), alarm);
                    let now = 1000 + drawn;
                    assert!(!advance(&mut timer, &mut taps, &mut alarm, drawn as u32, now).sound);
                    if let Some(found) = taps.update(finger(now), now) {
                        panic!("second reading heard {found:?} (down at {down_at})");
                    }
                    assert!(!alarm.answered(timer.state()));
                    assert_eq!(timer.state(), State::Done);
                }
            }
        }
        // Most of them: only the touches answered before the end fall out.
        assert!(tried > 600, "{tried}");
    }

    #[test]
    fn a_whole_cycle_at_sixty_times_the_speed_sounds_and_is_cut_once_a_phase() {
        // The cycle with time handed over as a fast build of the firmware hands it: sixty
        // times the real milliseconds for the countdown, the real ones for the alarm. It is
        // the timer and the alarm that are tried here, not the firmware's loop: the passes
        // are an even ten milliseconds with one `advance` each, and the inputs go straight to
        // the timer. A turn answers each alarm one second in (a click on and a click back, in
        // two passes' worth of input, so that the length stays) and a tap starts the next
        // phase a second later.
        let mut timer = Pomodoro::default();
        let mut taps = touch::TouchTracker::new();
        let mut alarm = alert::Alert::new();
        let (mut sounded, mut cut, mut seen) = (0, 0, Vec::new());
        let mut done_since: Option<u64> = None;
        let mut idle_since: Option<u64> = Some(0);
        for now in (10..=400_000u64).step_by(10) {
            let advanced = advance(&mut timer, &mut taps, &mut alarm, 600, now);
            sounded += u32::from(advanced.sound);
            if let Some(Event::Finished(phase)) = advanced.event {
                seen.push((phase, timer.round()));
                done_since = Some(now);
            }
            if done_since.is_some_and(|since| now == since + 1000) {
                timer.handle(Input::Turn(1));
                timer.handle(Input::Turn(-1));
                done_since = None;
                idle_since = Some(now);
            }
            if idle_since.is_some_and(|since| now == since + 1000) {
                timer.handle(Input::Tap(Point::CENTRE));
                idle_since = None;
            }
            cut += u32::from(alarm.answered(timer.state()));
            if seen.len() == 8 && timer.state() == State::Idle {
                break;
            }
        }
        assert_eq!(
            seen,
            [
                (Phase::Focus, 1),
                (Phase::ShortBreak, 1),
                (Phase::Focus, 2),
                (Phase::ShortBreak, 2),
                (Phase::Focus, 3),
                (Phase::ShortBreak, 3),
                (Phase::Focus, 4),
                (Phase::LongBreak, 4),
            ]
        );
        assert_eq!((timer.phase(), timer.round()), (Phase::Focus, 1));
        assert_eq!((sounded, cut), (8, 8));
    }

    #[test]
    fn two_countdowns_that_finish_in_passes_next_to_each_other_both_sound() {
        // A fast simulator: one-minute phases, each over within a frame, each answered.
        let mut timer = Pomodoro::new(Lengths {
            focus: 1,
            short_break: 1,
            long_break: 1,
        });
        let mut taps = touch::TouchTracker::new();
        let mut alarm = alert::Alert::new();
        timer.handle(Input::Tap(Point::CENTRE));
        for frame in 1..=6u64 {
            let found = advance(&mut timer, &mut taps, &mut alarm, 61_000, frame * 17);
            assert!(found.sound, "frame {frame}");
            timer.handle(Input::Tap(Point::CENTRE));
        }
    }
}
