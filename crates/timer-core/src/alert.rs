//! When the alarm sounds.
//!
//! The device has no speaker. Its alarm is a vibration motor, felt through a desk or a hand,
//! and one buzz is easy to miss from across a room. So a finished countdown buzzes at once and
//! then again every [`EVERY_MS`] until it is acknowledged, and gives up after [`TIMES`]: an
//! alarm nobody answers should not run a battery flat.
//!
//! Acknowledging (answering) is whatever takes the countdown out of `Done`: a tap, a hold, a
//! turn of the knob. This module does not know about any of those; it watches the state.
//!
//! Watching the state alone cannot tell one finished countdown from the next when no pass
//! saw anything in between (an answer and a second finish inside one pass, which a fast
//! simulator can do). So a front-end also says [`Alert::finished`] when the timer reports that
//! a countdown has run out, before it asks [`Alert::update`].
//!
//! Both front-ends ask [`Alert::update`] at the start of a pass, after the tick and before any
//! input (the firmware once more before its second touch reading), and sound their alarm when it says so:
//! the firmware plays a pattern on the motor, the simulator prints a line.
//!
//! A pattern lasts a moment, and an alarm that has been answered should not go on buzzing. So
//! after the input of a pass both front-ends ask [`Alert::answered`], and cut the pattern
//! short when it says so: the firmware stops the motor, the simulator prints a line.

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
    /// The alarm began at the latest `update` and nothing has asked since: its first sounding
    /// has only just started.
    fresh: bool,
}

impl Alert {
    pub const fn new() -> Self {
        Self {
            pending: None,
            fresh: false,
        }
    }

    /// Whether the alarm is still going to sound again unless somebody acknowledges it.
    pub fn is_sounding(&self) -> bool {
        matches!(self.pending, Some((left, _)) if left > 0)
    }

    /// A countdown has just run out: whatever alarm was going belonged to an earlier one, and
    /// the next [`Alert::update`] sounds afresh.
    pub fn finished(&mut self) {
        self.pending = None;
        self.fresh = false;
    }

    /// Feeds in where the countdown stands. Returns `true` when the alarm should sound now.
    /// `now_ms` is any clock that only moves forward.
    pub fn update(&mut self, state: State, now_ms: u64) -> bool {
        self.fresh = false;
        if state != State::Done {
            self.pending = None;
            return false;
        }
        match self.pending {
            // Just finished: sound at once.
            None => {
                self.pending = Some((TIMES - 1, now_ms.saturating_add(EVERY_MS)));
                self.fresh = true;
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

    /// Asked after the input of a pass, with where the countdown stands now. Returns `true`
    /// when the alarm has just been answered and whatever is sounding should be cut short.
    ///
    /// It says so once for each alarm, and only for an alarm that an earlier `update` began:
    /// the first sounding of a countdown is not cut by an answer that arrives before the
    /// alarm is next asked. Without that, a turn of the knob in the very pass a countdown
    /// finished in would leave a finished phase that nobody ever heard of. The protection
    /// lasts until the next `update` and no longer; the firmware asks twice in a pass that
    /// redraws, and what keeps its second touch reading from answering is the recogniser,
    /// which has just forgotten every touch (tested in the crate's pass tests). A repeat that fell
    /// due in the pass it is answered in is cut at once.
    ///
    /// It is `true` for an alarm that has sounded all its [`TIMES`] as well. This module does
    /// not know how long a sounding lasts, so the last one may still be going.
    pub fn answered(&mut self, state: State) -> bool {
        if state == State::Done || self.pending.is_none() {
            return false;
        }
        self.pending = None;
        !core::mem::take(&mut self.fresh)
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
    fn an_answer_cuts_the_alarm_short_once() {
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, 0));
        assert!(!alert.update(State::Done, 10));
        // Still unanswered: nothing to cut.
        assert!(!alert.answered(State::Done));

        assert!(alert.answered(State::Running));
        assert!(!alert.is_sounding());
        assert!(!alert.answered(State::Running));
        assert!(!alert.update(State::Running, 20));
        assert!(!alert.answered(State::Running));
    }

    #[test]
    fn any_way_out_of_done_is_an_answer() {
        for state in [State::Idle, State::Running, State::Paused] {
            let mut alert = Alert::new();
            assert!(alert.update(State::Done, 0));
            assert!(!alert.update(State::Done, 10));
            assert!(alert.answered(state), "{state:?}");
        }
    }

    #[test]
    fn nothing_is_cut_when_no_alarm_was_going() {
        let mut alert = Alert::new();
        for state in [State::Idle, State::Running, State::Paused, State::Done] {
            assert!(!alert.answered(state), "{state:?}");
            assert!(!alert.update(State::Running, 0));
            assert!(!alert.answered(state), "{state:?}");
        }
    }

    #[test]
    fn the_first_sounding_is_not_cut_before_the_alarm_is_asked_again() {
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, 0));
        // Asking while it is still unanswered does not use the protection up.
        assert!(!alert.answered(State::Done));
        // Answered before the next update: the alarm is over, and its one sounding plays out.
        assert!(!alert.answered(State::Idle));
        assert_eq!(alert, Alert::new());
        assert!(!alert.is_sounding());
        assert!(!alert.update(State::Idle, 10));
        assert!(!alert.answered(State::Idle));

        // The next countdown's alarm is its own.
        assert!(alert.update(State::Done, 5000));
        assert!(!alert.update(State::Done, 5010));
        assert!(alert.answered(State::Idle));
    }

    #[test]
    fn a_finish_leaves_the_alarm_as_new() {
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, 0));
        alert.finished();
        assert_eq!(alert, Alert::new());
    }

    #[test]
    fn a_repeat_answered_in_the_pass_it_fell_due_is_cut() {
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, 0));
        assert!(alert.update(State::Done, EVERY_MS));
        assert!(alert.answered(State::Running));
    }

    #[test]
    fn an_answer_after_the_alarm_gave_up_still_cuts() {
        let mut alert = Alert::new();
        let times = soundings(&mut alert, State::Done, 0, 60_000);
        assert_eq!(times.len(), TIMES as usize);
        assert!(!alert.is_sounding());
        assert!(alert.answered(State::Idle));
        assert!(!alert.answered(State::Idle));
    }

    #[test]
    fn a_clock_at_its_end_does_not_overflow() {
        let mut alert = Alert::new();
        assert!(alert.update(State::Done, u64::MAX));
    }
}
