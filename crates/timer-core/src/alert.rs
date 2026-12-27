//! When the alarm sounds.
//!
//! The device has no speaker. Its alarm is a vibration motor, felt through a desk or a hand,
//! and one buzz is easy to miss from across a room. So a finished countdown buzzes at once and
//! then again every [`EVERY_MS`] until it is acknowledged, and gives up after [`TIMES`]: an
//! alarm nobody answers should not run a battery flat.
//!
//! Acknowledging is whatever takes the countdown out of `Done`: a tap, a hold, a turn of the
//! knob. This module does not know about any of those; it watches the state.
//!
//! Watching the state alone cannot tell one finished countdown from the next when no pass
//! saw anything in between (an answer and a second finish inside one pass, which a fast
//! simulator can do). So a front-end also says [`Alert::finished`] when the timer reports that
//! a countdown has run out, before it asks [`Alert::update`].
//!
//! Both front-ends ask [`Alert::update`] at the start of a pass, after the tick and before any
//! input (the firmware once more before its second touch reading), and sound their alarm when it says so:
//! the firmware plays a pattern on the motor, the simulator prints a line.

use crate::State;

/// How many times the alarm sounds for one finished countdown.
pub const TIMES: u32 = 5;

/// From one sounding to the next.
pub const EVERY_MS: u64 = 2500;

/// What the alarm is doing about the countdown it is watching.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Alert {
    /// How many more times to sound, and when the next one is due. `None` while the countdown
    /// is anywhere but `Done`, and from `finished` until the next `update`.
    pending: Option<(u32, u64)>,
}

impl Alert {
    pub const fn new() -> Self {
        Self { pending: None }
    }

    /// Whether the alarm is still going to sound again unless somebody acknowledges it.
    pub fn is_sounding(&self) -> bool {
        matches!(self.pending, Some((left, _)) if left > 0)
    }

    /// A countdown has just run out: whatever alarm was going belonged to an earlier one, and
    /// the next [`Alert::update`] sounds afresh.
    pub fn finished(&mut self) {
        self.pending = None;
    }

    /// Feeds in where the countdown stands. Returns `true` when the alarm should sound now.
    /// `now_ms` is any clock that only moves forward.
    pub fn update(&mut self, state: State, now_ms: u64) -> bool {
        if state != State::Done {
            self.pending = None;
            return false;
        }
        match self.pending {
            // Just finished: sound at once.
            None => {
                self.pending = Some((TIMES - 1, now_ms.saturating_add(EVERY_MS)));
                true
            }
            Some((left, due)) if left > 0 && now_ms >= due => {
                // The next one is timed from now, not from when this one was due: a front-end
                // that was away for a while owes one alarm, not a burst of them.
                self.pending = Some((left - 1, now_ms.saturating_add(EVERY_MS)));
                true
            }
            Some(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    /// Runs the alarm against a fixed state, one update every 10 ms, and lists when it sounded.
    fn soundings(alert: &mut Alert, state: State, from_ms: u64, to_ms: u64) -> Vec<u64> {
        (from_ms..to_ms)
            .step_by(10)
            .filter(|&now| alert.update(state, now))
            .collect()
    }

    #[test]
    fn nothing_sounds_until_the_countdown_is_done() {
        let mut alert = Alert::new();
        for state in [State::Idle, State::Running, State::Paused] {
            assert_eq!(soundings(&mut alert, state, 0, 10_000), []);
        }
        assert!(!alert.is_sounding());
    }

    #[test]
    fn it_sounds_at_once_then_repeats_then_gives_up() {
        let mut alert = Alert::new();
        let times = soundings(&mut alert, State::Done, 1000, 60_000);
        assert_eq!(times, [1000, 3500, 6000, 8500, 11_000]);
        assert_eq!(times.len(), TIMES as usize);
        assert!(!alert.is_sounding());
    }

    #[test]
    fn acknowledging_stops_it_and_the_next_countdown_starts_afresh() {
        let mut alert = Alert::new();
        assert_eq!(soundings(&mut alert, State::Done, 0, 3000), [0, 2500]);
        assert!(alert.is_sounding());

        assert_eq!(soundings(&mut alert, State::Idle, 3000, 9000), []);
        assert!(!alert.is_sounding());

        let times = soundings(&mut alert, State::Done, 9000, 12_000);
        assert_eq!(times, [9000, 11_500]);
    }

    #[test]
    fn a_front_end_that_was_away_owes_one_alarm_not_a_burst() {
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, 0));
        // Away for twenty seconds.
        assert!(alert.update(State::Done, 20_000));
        assert!(!alert.update(State::Done, 20_010));
        assert!(alert.update(State::Done, 22_500));
    }

    #[test]
    fn a_countdown_that_finishes_before_the_last_alarm_was_seen_to_end_still_sounds() {
        // An answer and the next finish inside one pass: the state reads Done on both sides.
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, 0));
        assert!(!alert.update(State::Done, 17));

        alert.finished();
        assert!(alert.update(State::Done, 34));
        assert_eq!(
            soundings(&mut alert, State::Done, 40, 60_000).len(),
            TIMES as usize - 1
        );
    }

    #[test]
    fn a_clock_at_its_end_does_not_overflow() {
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, u64::MAX));
    }
}
