//! Turns "where is the finger right now" into taps, double taps, holds and swipes.
//!
//! The touch controller reports a contact for as long as it lasts, many times over. This keeps
//! the one rule that makes that usable, **one answer per contact**, in a place where it can be
//! tested without a finger. The rule and the hold time are teetotum-rs/firmware's (`Taps` in
//! `teetotum/src/touch.rs`, MIT OR Apache-2.0, (c) 2026 Stefan Grühn; see
//! `docs/THIRD-PARTY.md`); so is the travel rule for swipes, which they found more reliable
//! than the chip's own gesture codes. The code is ours.
//!
//! What a contact becomes:
//!
//! - **Nothing**, if it began within [`RIM_PX`] of the edge of the glass. A hand gripping the
//!   puck lands there; nothing worth tapping does. A grip is ignored from start to end: it
//!   neither pairs with a tap nor holds one up.
//! - A **swipe**, if the finger got [`SWIPE_PX`] from where it landed before it was answered
//!   as a hold, towards the
//!   farthest point it reached. Coming back does not undo it. Answered at the lift.
//! - A **hold**, if it stayed down for [`HOLD_MS`] without ever getting that far. Answered
//!   once, while the finger is still down, so that the alarm it cuts short stops at once. A
//!   finger that creeps, less than a swipe's worth in the hold time, is a hold: swipes are
//!   brisk.
//! - Otherwise a **tap**, at the point where it began. A tap is not answered at the lift: it
//!   waits [`DOUBLE_TAP_MS`], and if a second contact begins inside that window, lifts within
//!   [`DOUBLE_TAP_MS`] of its own start and does not travel, the two are one **double tap**.
//!   The moment the second contact can no longer be a tap, the first is answered on its own.
//!
//! # What the wait costs
//!
//! The window is the price of double taps, and every single tap pays it: a tap is answered
//! about 330 ms after the finger was last seen, 30 ms to be sure it has lifted and then the
//! window. Start, pause and answering the alarm all come that late.
//!
//! # A lift has to last
//!
//! A contact ends only once the finger has been missing for [`RELEASE_MS`] **and** for two
//! readings in a row. Both, because readings are not evenly spaced: the loop stops for a
//! frame's worth of drawing now and then, and after such a gap one reading alone would satisfy
//! the clock. One stray "no finger" in the middle of a contact therefore cannot split it.
//!
//! A read that failed is not a reading and must not be fed in as "no finger": two failures
//! either side of a frame would split a press in two, and the halves would pair into a double
//! tap. The firmware skips them (see `firmware/src/board/touch.rs`).
//!
//! # A finger that was there from the start
//!
//! A finger resting on the glass at power-up is not a touch, and lifting it is not a tap.
//! No touch is answered until the screen has been seen empty once. The resting finger still
//! keeps the knob quiet ([`TouchTracker::busy`]) until it lifts and for [`SETTLE_MS`] after,
//! unless it rests at the rim.
//!
//! # A touch belongs to the countdown it was made in
//!
//! A tap is answered a third of a second after the lift and a hold 600 ms after the finger
//! landed, and a countdown can run out in between. Answered then, a tap meant to pause would
//! start the next phase, and a hold meant to give up the phase would give up the cycle. The
//! front-ends call [`TouchTracker::forget`] when a countdown finishes: what was under way
//! then is dropped, and answering the alarm takes a touch that began after it.
//!
//! # A finger nudges the knob
//!
//! Pressing or wiping the glass moves the knob a little (measured on the board on
//! 2026-09-17: a swipe logged two clicks, a double tap one). A turn that arrives while a
//! finger is on the glass, or within [`SETTLE_MS`] of its lift, is the finger's doing; the
//! front-ends ask [`TouchTracker::busy`] and drop it. A grip does not count, so that a thumb
//! on the rim while turning still turns.
//!
//! The simulator feeds this the mouse, the firmware the touch controller. Both hand over
//! points in the picture's frame: x to the right, y down, 0 to [`PANEL_PX`]&nbsp;−&nbsp;1.

use crate::{Direction, Point};

/// The panel's edge in pixels. The visible glass is the circle inside it.
pub const PANEL_PX: i32 = 360;

/// How long a finger rests before the touch counts as a hold.
pub const HOLD_MS: u64 = 600;

/// How long a finger has to be missing before the contact is over.
pub const RELEASE_MS: u64 = 30;

/// How long a lifted tap waits for a second one before it is answered as a single tap, and
/// how long that second one may stay down and still be a tap.
pub const DOUBLE_TAP_MS: u64 = 300;

/// How far a finger has to get from where it landed for the contact to be a swipe.
pub const SWIPE_PX: i32 = 36;

/// Contacts beginning this close to the edge of the glass are a grip, not a touch.
pub const RIM_PX: i32 = 20;

/// For this long after a finger lifts, a knob click is still taken to be the finger's doing.
pub const SETTLE_MS: u64 = 300;

/// What a contact turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    /// A short touch, at the point where it began.
    Tap(Point),
    /// Two short touches in quick succession, at the point where the first began.
    DoubleTap(Point),
    /// A touch that stayed down.
    Hold,
    /// A touch that travelled.
    Swipe(Direction),
}

/// A contact in progress.
#[derive(Clone, Copy, Debug)]
struct Contact {
    began: u64,
    first: Point,
    /// The point farthest from `first` seen so far; a swipe points towards it.
    far: Point,
    /// Ever [`SWIPE_PX`] from `first`. Never unset: coming back does not undo a travel.
    moved: bool,
    last_seen: u64,
    misses: u32,
    /// Answered as a hold already.
    held: bool,
    /// Began at the rim; ignored to the end.
    grip: bool,
    /// Began inside the double-tap window after a tap, and may still be its second half.
    second: bool,
}

impl Contact {
    fn new(at: Point, now_ms: u64, grip: bool, second: bool) -> Self {
        Self {
            began: now_ms,
            first: at,
            far: at,
            moved: false,
            last_seen: now_ms,
            misses: 0,
            held: false,
            grip,
            second,
        }
    }

    /// Notes where the finger is. True the first time the contact has travelled far enough
    /// to be a swipe.
    fn see(&mut self, at: Point, now_ms: u64) -> bool {
        self.last_seen = now_ms;
        self.misses = 0;
        if distance2(at, self.first) > distance2(self.far, self.first) {
            self.far = at;
        }
        let just_moved =
            !self.moved && distance2(self.far, self.first) >= i64::from(SWIPE_PX * SWIPE_PX);
        self.moved |= just_moved;
        just_moved
    }

    fn direction(&self) -> Direction {
        let (dx, dy) = (
            i64::from(self.far.x) - i64::from(self.first.x),
            i64::from(self.far.y) - i64::from(self.first.y),
        );
        if dx.abs() >= dy.abs() {
            if dx < 0 {
                Direction::Left
            } else {
                Direction::Right
            }
        } else if dy < 0 {
            Direction::Up
        } else {
            Direction::Down
        }
    }
}

/// The square of the distance between two points. In `i64` and saturating, so that no pair
/// of points overflows it.
fn distance2(a: Point, b: Point) -> i64 {
    let (dx, dy) = (
        i64::from(a.x) - i64::from(b.x),
        i64::from(a.y) - i64::from(b.y),
    );
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

/// Follows one contact at a time, and one tap waiting to see if it is a double.
#[derive(Clone, Debug, Default)]
pub struct TouchTracker {
    /// Whether the screen has been seen empty since start-up.
    armed: bool,
    /// A finger that was on the glass at start-up and has not lifted yet. It is not a touch,
    /// but it nudges the knob like any other.
    resting: bool,
    contact: Option<Contact>,
    /// A tap that has lifted and is waiting out the double-tap window: where, and when it lifted.
    pending: Option<(Point, u64)>,
    /// Answers found but not yet given, oldest first. One call can find two (a waiting tap
    /// and a hold, when the loop was away for longer than the hold time); they are handed out
    /// one per call, in order. Two
    /// slots would do (`the_queue_never_holds_more_than_two`); four is cheap.
    queue: [Option<Touch>; 4],
    /// Set by [`TouchTracker::forget`] until the next reading: a finger that reading finds
    /// newly on the glass landed before the forgetting, between two readings.
    stale: bool,
    /// When the last contact that was not a grip ended, or a finger resting at start-up lifted.
    last_lift: Option<u64>,
}

impl TouchTracker {
    pub const fn new() -> Self {
        Self {
            armed: false,
            resting: false,
            stale: false,
            contact: None,
            pending: None,
            queue: [None; 4],
            last_lift: None,
        }
    }

    /// Feeds in one reading: where the finger is, or `None` for no finger. `now_ms` is any
    /// clock that only moves forward. Never answers more than once per call; if a call has two
    /// things to say, the second waits for the next call.
    pub fn update(&mut self, finger: Option<Point>, now_ms: u64) -> Option<Touch> {
        self.step(finger, now_ms);
        let first = self.queue[0].take();
        self.queue.rotate_left(1);
        first
    }

    /// Drops every touch that is under way: answers not yet given, a tap waiting out its
    /// window, and the contact on the glass now, which stays silent until it lifts. Touches
    /// that begin afterwards count as usual, and [`TouchTracker::busy`] is not affected.
    ///
    /// A finger that the very next reading finds newly on the glass is silenced as well: it
    /// landed since the reading before, which was before this call.
    pub fn forget(&mut self) {
        self.stale = true;
        self.queue = [None; 4];
        self.pending = None;
        if let Some(contact) = &mut self.contact {
            // A contact answered as a hold says nothing more, whatever it does next.
            contact.held = true;
            contact.second = false;
        }
    }

    /// Whether a finger is on the glass, or lifted less than [`SETTLE_MS`] ago. A knob click
    /// that arrives then is the finger's doing and should be dropped. A grip at the rim does
    /// not count: a thumb on the edge while turning must still turn.
    pub fn busy(&self, now_ms: u64) -> bool {
        self.resting
            || self.contact.is_some_and(|contact| !contact.grip)
            || self
                .last_lift
                .is_some_and(|lifted| now_ms.saturating_sub(lifted) < SETTLE_MS)
    }

    fn say(&mut self, answer: Touch) {
        if let Some(slot) = self.queue.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(answer);
        }
    }

    fn step(&mut self, finger: Option<Point>, now_ms: u64) {
        let stale = core::mem::take(&mut self.stale);
        if !self.armed {
            match finger {
                // A grip at the rim does not count, as in `busy`. Once it has been on the
                // glass proper it counts until it lifts, wherever it slides to.
                Some(at) => self.resting |= !at_the_rim(at),
                None => {
                    self.armed = true;
                    if self.resting {
                        self.resting = false;
                        self.last_lift = Some(now_ms);
                    }
                }
            }
            return;
        }

        match (finger, self.contact) {
            (Some(at), None) => {
                let grip = at_the_rim(at);
                let mut second = false;
                if grip {
                    // A grip is nothing: it neither pairs with a waiting tap nor holds it up.
                    self.expire_pending(now_ms);
                } else if let Some((where_, lifted)) = self.pending {
                    if now_ms.saturating_sub(lifted) < DOUBLE_TAP_MS {
                        second = true;
                    } else {
                        // The window ran out unseen, while the loop was away drawing: that
                        // tap was a single one, and this contact is a new one.
                        self.pending = None;
                        self.say(Touch::Tap(where_));
                    }
                }
                let mut contact = Contact::new(at, now_ms, grip, second && !stale);
                contact.held = stale;
                self.contact = Some(contact);
            }
            (Some(at), Some(mut contact)) => {
                let travelled_now = contact.see(at, now_ms);
                if contact.grip {
                    self.expire_pending(now_ms);
                    self.contact = Some(contact);
                    return;
                }
                let down_for = now_ms.saturating_sub(contact.began);
                if contact.second && (travelled_now || down_for >= DOUBLE_TAP_MS) {
                    // This one can no longer be the second half of a double tap, so the tap
                    // that was waiting on it is a single one, said now.
                    contact.second = false;
                    self.say_pending_tap();
                }
                if !contact.held && !contact.moved && down_for >= HOLD_MS {
                    contact.held = true;
                    self.say(Touch::Hold);
                }
                self.contact = Some(contact);
            }
            (None, Some(mut contact)) => {
                if contact.grip {
                    self.expire_pending(now_ms);
                }
                contact.misses = contact.misses.saturating_add(1);
                if contact.misses < 2 || now_ms.saturating_sub(contact.last_seen) < RELEASE_MS {
                    self.contact = Some(contact);
                    return;
                }
                self.contact = None;
                if contact.grip {
                    return;
                }
                self.last_lift = Some(now_ms);
                if contact.held {
                    return;
                }
                if contact.moved {
                    self.say(Touch::Swipe(contact.direction()));
                    return;
                }
                if contact.second
                    && let Some((where_, _)) = self.pending.take()
                {
                    self.say(Touch::DoubleTap(where_));
                    return;
                }
                self.pending = Some((contact.first, now_ms));
            }
            (None, None) => self.expire_pending(now_ms),
        }
    }

    /// The tap waiting out its window, answered as a single tap once the window has passed.
    fn expire_pending(&mut self, now_ms: u64) {
        if let Some((where_, lifted)) = self.pending
            && now_ms.saturating_sub(lifted) >= DOUBLE_TAP_MS
        {
            self.pending = None;
            self.say(Touch::Tap(where_));
        }
    }

    /// The tap waiting out its window, answered now because something else has happened.
    fn say_pending_tap(&mut self) {
        if let Some((where_, _)) = self.pending.take() {
            self.say(Touch::Tap(where_));
        }
    }
}

/// Whether a point lies within [`RIM_PX`] of the edge of the round glass. Anything outside
/// the panel is rim too, however far outside.
fn at_the_rim(point: Point) -> bool {
    // Twice the distance from the true centre, which lies between pixels 179 and 180; kept
    // doubled so that the arithmetic stays whole, and in saturating `i64` so that no point
    // overflows it.
    let panel = i64::from(PANEL_PX);
    let (dx, dy) = (
        2 * i64::from(point.x) + 1 - panel,
        2 * i64::from(point.y) + 1 - panel,
    );
    let limit = i64::from(2 * (PANEL_PX / 2 - RIM_PX));
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy)) > limit * limit
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    const MID: Point = Point::CENTRE;

    /// A tracker that has already seen the screen empty, as it has a moment after start-up.
    fn armed() -> TouchTracker {
        let mut touch = TouchTracker::new();
        assert_eq!(touch.update(None, 0), None);
        touch
    }

    /// Feeds readings ten milliseconds apart, starting at `start_ms`, and collects the answers.
    fn feed(
        touch: &mut TouchTracker,
        start_ms: u64,
        readings: &[Option<Point>],
    ) -> Vec<(u64, Touch)> {
        let timed: Vec<_> = readings
            .iter()
            .enumerate()
            .map(|(i, &finger)| (start_ms + i as u64 * 10, finger))
            .collect();
        run(touch, &timed)
    }

    /// Feeds `(now_ms, finger)` readings and collects the answers with when they came.
    fn run(touch: &mut TouchTracker, readings: &[(u64, Option<Point>)]) -> Vec<(u64, Touch)> {
        readings
            .iter()
            .filter_map(|&(now, finger)| touch.update(finger, now).map(|answer| (now, answer)))
            .collect()
    }

    /// `n` readings of the finger at `at`, then `m` empty ones.
    fn contact(at: Point, n: usize, m: usize) -> Vec<Option<Point>> {
        let mut v = std::vec![Some(at); n];
        v.extend(core::iter::repeat_n(None, m));
        v
    }

    /// The same, ten milliseconds apart from `start_ms`.
    fn timed(start_ms: u64, at: Point, n: usize, m: usize) -> Vec<(u64, Option<Point>)> {
        contact(at, n, m)
            .into_iter()
            .enumerate()
            .map(|(i, finger)| (start_ms + i as u64 * 10, finger))
            .collect()
    }

    /// The answers without their times.
    fn kinds(answers: &[(u64, Touch)]) -> Vec<Touch> {
        answers.iter().map(|&(_, answer)| answer).collect()
    }

    /// A short press and lift at `at`, from `start_ms`: seen three times, released 30 ms
    /// after the last.
    fn tap(start_ms: u64, at: Point) -> Vec<(u64, Option<Point>)> {
        timed(start_ms, at, 3, 3)
    }

    // ---- taps and double taps ----

    #[test]
    fn a_short_touch_is_a_tap_once_its_window_has_passed() {
        let mut touch = armed();
        let answers = feed(&mut touch, 100, &contact(MID, 3, 40));
        // Last seen at 120, released at 150; the window runs from the release.
        assert_eq!(answers, [(450, Touch::Tap(MID))]);
    }

    #[test]
    fn a_tap_is_answered_where_it_began() {
        let mut touch = armed();
        let mut readings = std::vec![Some(Point::new(100, 120)), Some(Point::new(110, 125))];
        readings.extend(core::iter::repeat_n(None, 40));
        let answers = feed(&mut touch, 0, &readings);
        assert_eq!(answers, [(340, Touch::Tap(Point::new(100, 120)))]);
    }

    #[test]
    fn a_contact_of_one_reading_is_a_tap() {
        let mut touch = armed();
        let answers = feed(&mut touch, 0, &contact(MID, 1, 40));
        assert_eq!(answers, [(330, Touch::Tap(MID))]);
    }

    #[test]
    fn two_quick_taps_are_a_double_tap() {
        let mut touch = armed();
        let mut readings = tap(100, MID); // released at 150
        readings.extend(timed(200, MID, 4, 40));
        assert_eq!(run(&mut touch, &readings), [(260, Touch::DoubleTap(MID))]);
    }

    #[test]
    fn a_double_tap_is_answered_where_the_first_began() {
        let mut touch = armed();
        let (a, b) = (Point::new(100, 100), Point::new(250, 250));
        let mut readings = tap(0, a);
        readings.extend(timed(90, b, 3, 40));
        assert_eq!(kinds(&run(&mut touch, &readings)), [Touch::DoubleTap(a)]);
    }

    #[test]
    fn two_slow_taps_are_two_taps() {
        let mut touch = armed();
        let mut readings = contact(MID, 4, 35); // released at 60; window to 360
        readings.extend(contact(MID, 4, 40));
        let answers = feed(&mut touch, 0, &readings);
        assert_eq!(kinds(&answers), [Touch::Tap(MID), Touch::Tap(MID)]);
        assert_eq!(answers[0].0, 360);
    }

    #[test]
    fn the_window_is_measured_from_the_release_and_closes_at_exactly_300_ms() {
        // Released at 50: a second contact at 349 pairs, one at 350 does not.
        for (begin, pairs) in [(349, true), (350, false)] {
            let mut touch = armed();
            let mut readings = tap(0, MID);
            readings.extend(timed(begin, MID, 2, 40));
            let answers = kinds(&run(&mut touch, &readings));
            if pairs {
                assert_eq!(answers, [Touch::DoubleTap(MID)], "second at {begin}");
            } else {
                assert_eq!(
                    answers,
                    [Touch::Tap(MID), Touch::Tap(MID)],
                    "second at {begin}"
                );
            }
        }
    }

    #[test]
    fn three_quick_taps_are_a_double_tap_then_a_tap() {
        let mut touch = armed();
        let mut readings = tap(0, MID);
        readings.extend(tap(90, MID));
        readings.extend(timed(180, MID, 3, 40));
        let answers = run(&mut touch, &readings);
        assert_eq!(kinds(&answers), [Touch::DoubleTap(MID), Touch::Tap(MID)]);
    }

    #[test]
    fn a_second_contact_that_stays_down_is_not_a_double_tap() {
        // Tap, then a press that lasts: the tap is a single one, said the moment the press
        // has been down too long to be a tap, and the press goes on to be a hold.
        let mut touch = armed();
        let mut readings = tap(0, MID); // released at 50
        readings.extend(timed(100, MID, 71, 6)); // down 100 to 800
        let answers = run(&mut touch, &readings);
        assert_eq!(answers, [(400, Touch::Tap(MID)), (700, Touch::Hold)]);
    }

    #[test]
    fn a_second_contact_that_travels_is_not_a_double_tap() {
        let mut touch = armed();
        let mut readings = tap(0, MID); // released at 50
        readings.push((100, Some(MID)));
        // Moves at once, then dawdles for three seconds before lifting.
        readings.extend(timed(110, Point::new(MID.x + 100, MID.y), 300, 3));
        let answers = run(&mut touch, &readings);
        assert_eq!(
            kinds(&answers),
            [Touch::Tap(MID), Touch::Swipe(Direction::Right)]
        );
        assert_eq!(
            answers[0].0, 110,
            "the tap waits for nothing once the finger has moved"
        );
    }

    #[test]
    fn a_second_tap_that_comes_after_a_gap_still_pairs_or_does_not_by_the_clock() {
        // The loop was away; the first tap's window ran out unseen, then a new contact began.
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 4)); // released at 50
        // 450 ms later a new contact begins: the old tap is said at once, on its own.
        assert_eq!(touch.update(Some(MID), 500), Some(Touch::Tap(MID)));
        let answers = feed(&mut touch, 510, &[None; 40]);
        assert_eq!(answers, [(830, Touch::Tap(MID))]); // the new one, after its own window
    }

    #[test]
    fn a_second_tap_after_a_gap_inside_the_window_pairs() {
        // The loop was away for part of the window, with no reading in between.
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 4)); // released at 50
        let answers = feed(&mut touch, 250, &contact(MID, 3, 40));
        assert_eq!(kinds(&answers), [Touch::DoubleTap(MID)]);
    }

    // ---- a countdown finishing under a touch ----

    #[test]
    fn forgetting_drops_a_tap_that_is_waiting_out_its_window() {
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 4)); // released at 50, answered at 350
        touch.forget();
        assert_eq!(feed(&mut touch, 70, &[None; 60]), []);

        // The next touch is a touch like any other.
        let answers = feed(&mut touch, 1000, &contact(MID, 3, 40));
        assert_eq!(kinds(&answers), [Touch::Tap(MID)]);
    }

    #[test]
    fn a_finger_first_seen_right_after_forgetting_landed_before_it() {
        // It came down between two readings, and the countdown ended in between.
        let mut touch = armed();
        touch.forget();
        assert_eq!(feed(&mut touch, 10, &contact(MID, 3, 60)), []);
        // Held on instead: no hold either.
        let mut touch = armed();
        touch.forget();
        assert_eq!(feed(&mut touch, 10, &contact(MID, 100, 0)), []);

        // Forgotten twice with a reading after each, as the simulator does in the pass a
        // countdown finishes in: the press of the next frame is new.
        let mut touch = armed();
        touch.forget();
        touch.update(None, 10);
        touch.forget();
        touch.update(None, 10);
        let answers = feed(&mut touch, 27, &contact(MID, 3, 40));
        assert_eq!(kinds(&answers), [Touch::Tap(MID)]);

        // One empty reading after the forgetting, and a finger is new.
        let mut touch = armed();
        touch.forget();
        touch.update(None, 10);
        let answers = feed(&mut touch, 20, &contact(MID, 3, 40));
        assert_eq!(kinds(&answers), [Touch::Tap(MID)]);
    }

    #[test]
    fn forgetting_silences_the_contact_on_the_glass_until_it_lifts() {
        // Forgotten while down: neither a tap at the lift ...
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 0));
        touch.forget();
        assert_eq!(feed(&mut touch, 30, &contact(MID, 2, 60)), []);

        // ... nor a hold if it stays ...
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 0));
        touch.forget();
        assert!(touch.busy(30));
        assert_eq!(feed(&mut touch, 30, &contact(MID, 100, 60)), []);

        // ... nor a swipe if it travels.
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 0));
        touch.forget();
        let away = Point::new(MID.x + 2 * SWIPE_PX, MID.y);
        assert_eq!(feed(&mut touch, 30, &contact(away, 5, 60)), []);

        // A hold begun afterwards counts.
        let answers = feed(&mut touch, 2000, &contact(MID, 70, 10));
        assert_eq!(kinds(&answers), [Touch::Hold]);
    }

    #[test]
    fn forgetting_drops_the_first_half_of_a_double_tap_too() {
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 4)); // released at 50
        feed(&mut touch, 100, &contact(MID, 2, 0)); // the second half, down
        touch.forget();
        assert_eq!(feed(&mut touch, 120, &contact(MID, 1, 60)), []);
    }

    #[test]
    fn forgetting_drops_an_answer_that_was_found_but_not_yet_given() {
        // The loop was away for a second: one reading finds the waiting tap and the hold.
        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 4)); // released at 50
        assert_eq!(touch.update(Some(MID), 100), None);
        assert_eq!(touch.update(Some(MID), 1400), Some(Touch::Tap(MID)));
        assert_eq!(touch.update(Some(MID), 1410), Some(Touch::Hold));

        let mut touch = armed();
        feed(&mut touch, 0, &contact(MID, 3, 4));
        assert_eq!(touch.update(Some(MID), 100), None);
        assert_eq!(touch.update(Some(MID), 1400), Some(Touch::Tap(MID)));
        touch.forget();
        assert_eq!(touch.update(Some(MID), 1410), None); // the hold that was queued
    }

    #[test]
    fn a_finger_resting_at_start_up_still_keeps_the_knob_quiet() {
        let mut touch = TouchTracker::new();
        assert!(!touch.busy(0));
        touch.update(Some(MID), 0);
        touch.update(Some(MID), 500);
        assert!(touch.busy(500));
        // Lifted: still busy for the settling time, then not, and never a touch.
        assert_eq!(touch.update(None, 510), None);
        assert!(touch.busy(510 + SETTLE_MS - 1));
        assert!(!touch.busy(510 + SETTLE_MS));

        // Sliding off over the rim does not end it.
        let mut touch = TouchTracker::new();
        touch.update(Some(MID), 0);
        touch.update(Some(Point::new(2, 180)), 100);
        assert!(touch.busy(100));
        touch.update(None, 110);
        assert!(touch.busy(110 + SETTLE_MS - 1));

        // A thumb on the rim at start-up does not keep the knob quiet.
        let mut touch = TouchTracker::new();
        touch.update(Some(Point::new(2, 180)), 0);
        assert!(!touch.busy(0));
    }

    #[test]
    fn a_contact_dragged_from_one_end_of_the_numbers_to_the_other_does_not_overflow() {
        let mut touch = armed();
        touch.update(Some(Point::new(i32::MIN, i32::MIN)), 10);
        touch.update(Some(Point::new(i32::MAX, i32::MAX)), 20);
        assert_eq!(feed(&mut touch, 30, &[None; 10]), []);
        assert_eq!(
            distance2(Point::new(i32::MIN, 0), Point::new(i32::MAX, 0)),
            i64::MAX
        );
    }

    #[test]
    fn a_point_however_far_away_is_rim_and_does_not_overflow() {
        let mut touch = armed();
        let far = Point::new(i32::MAX, i32::MIN);
        assert_eq!(feed(&mut touch, 0, &contact(far, 3, 60)), []);

        // A contact that begins on the glass and is dragged that far is a swipe.
        let answers = run(
            &mut touch,
            &[
                (1000, Some(MID)),
                (1010, Some(Point::new(i32::MAX, MID.y))),
                (1020, None),
                (1060, None),
            ],
        );
        assert_eq!(kinds(&answers), [Touch::Swipe(Direction::Right)]);
    }

    // ---- holds ----

    #[test]
    fn a_long_touch_is_one_hold_and_no_tap() {
        let mut touch = armed();
        assert_eq!(touch.update(Some(MID), 1000), None);
        assert_eq!(touch.update(Some(MID), 1599), None);
        assert_eq!(touch.update(Some(MID), 1600), Some(Touch::Hold));
        assert_eq!(touch.update(Some(MID), 3000), None);
        assert_eq!(feed(&mut touch, 3010, &[None; 60]), []);
    }

    #[test]
    fn a_hold_is_not_delayed_by_the_window() {
        let mut touch = armed();
        assert_eq!(
            feed(&mut touch, 0, &contact(MID, 70, 6)),
            [(600, Touch::Hold)]
        );
    }

    #[test]
    fn a_hold_that_then_drags_is_only_a_hold() {
        let mut touch = armed();
        let mut readings = timed(0, MID, 70, 0);
        readings.extend(timed(700, Point::new(MID.x + 100, MID.y), 5, 6));
        assert_eq!(kinds(&run(&mut touch, &readings)), [Touch::Hold]);
    }

    #[test]
    fn a_hold_then_a_quick_tap_are_a_hold_and_a_tap() {
        let mut touch = armed();
        let mut readings = timed(0, MID, 70, 3); // hold at 600, released at 720
        readings.extend(timed(800, MID, 3, 40));
        let answers = run(&mut touch, &readings);
        assert_eq!(kinds(&answers), [Touch::Hold, Touch::Tap(MID)]);
    }

    #[test]
    fn a_tap_then_a_hold_are_answered_in_order() {
        let mut touch = armed();
        let mut readings = tap(0, MID); // released at 50; window open
        readings.extend(timed(90, MID, 70, 6)); // held past HOLD_MS
        let answers = run(&mut touch, &readings);
        // The tap is said once the press has been down too long to be a second tap.
        assert_eq!(answers, [(390, Touch::Tap(MID)), (690, Touch::Hold)]);
    }

    // ---- swipes ----

    #[test]
    fn a_swipe_is_answered_at_the_lift_in_the_direction_it_moved_most() {
        for (from, to, expect) in [
            (Point::new(200, 180), Point::new(120, 190), Direction::Left),
            (Point::new(120, 180), Point::new(200, 170), Direction::Right),
            (Point::new(180, 220), Point::new(170, 140), Direction::Up),
            (Point::new(180, 140), Point::new(190, 220), Direction::Down),
        ] {
            let mut touch = armed();
            let mut readings = std::vec![Some(from), Some(from), Some(to), Some(to)];
            readings.extend(core::iter::repeat_n(None, 6));
            let answers = feed(&mut touch, 0, &readings);
            assert_eq!(answers, [(60, Touch::Swipe(expect))], "{from:?} -> {to:?}");
        }
    }

    #[test]
    fn a_swipe_is_measured_from_where_it_began_and_a_diagonal_goes_sideways() {
        for (d, expect) in [
            (Point::new(40, 40), Direction::Right),
            (Point::new(-40, 40), Direction::Left),
            (Point::new(40, -40), Direction::Right),
            (Point::new(-40, -40), Direction::Left),
            (Point::new(0, -60), Direction::Up),
        ] {
            let mut touch = armed();
            let to = Point::new(MID.x + d.x, MID.y + d.y);
            let mut readings = std::vec![(0, Some(MID)), (10, Some(to))];
            readings.extend(timed(20, to, 1, 6));
            assert_eq!(
                kinds(&run(&mut touch, &readings)),
                [Touch::Swipe(expect)],
                "{d:?}"
            );
        }
    }

    #[test]
    fn a_swipe_needs_36_px_as_the_crow_flies() {
        // 25² + 26² = 1301 ≥ 36²; 25² + 25² = 1250 is short of it.
        for (d, swipes) in [(Point::new(25, 26), true), (Point::new(25, 25), false)] {
            let mut touch = armed();
            let to = Point::new(MID.x + d.x, MID.y + d.y);
            let mut readings = std::vec![(0, Some(MID)), (10, Some(to))];
            readings.extend(timed(20, to, 1, 40));
            let answers = kinds(&run(&mut touch, &readings));
            if swipes {
                assert_eq!(answers, [Touch::Swipe(Direction::Down)], "{d:?}");
            } else {
                assert_eq!(answers, [Touch::Tap(MID)], "{d:?}");
            }
        }
    }

    #[test]
    fn a_swipe_that_then_rests_is_not_a_hold() {
        let mut touch = armed();
        let far = Point::new(MID.x + SWIPE_PX, MID.y);
        let mut readings = std::vec![Some(MID)];
        readings.extend(core::iter::repeat_n(Some(far), 100)); // a second, well past HOLD_MS
        readings.extend(core::iter::repeat_n(None, 6));
        let answers = feed(&mut touch, 0, &readings);
        // 101 readings down, then the third empty one (30 ms after the last) releases it.
        assert_eq!(answers, [(1030, Touch::Swipe(Direction::Right))]);
    }

    #[test]
    fn a_finger_that_goes_out_and_comes_back_is_a_swipe_not_a_hold() {
        let mut touch = armed();
        let mut readings = std::vec![(0, Some(MID))];
        readings.extend(timed(10, Point::new(MID.x + 100, MID.y), 29, 0)); // out, to 290
        readings.extend(timed(300, MID, 50, 6)); // back, and down to 790
        let answers = run(&mut touch, &readings);
        assert_eq!(answers, [(820, Touch::Swipe(Direction::Right))]);
    }

    #[test]
    fn a_finger_that_creeps_is_a_hold_and_its_swipe_is_lost() {
        // Half a pixel a reading: 30 px at the hold time, 50 px by the lift. Swipes are brisk;
        // this documents where the line is.
        let mut touch = armed();
        let readings: Vec<_> = (0..100u64)
            .map(|i| (i * 10, Some(Point::new(MID.x + (i / 2) as i32, MID.y))))
            .chain((100..110u64).map(|i| (i * 10, None)))
            .collect();
        assert_eq!(kinds(&run(&mut touch, &readings)), [Touch::Hold]);
    }

    #[test]
    fn a_touch_that_drifts_a_little_is_still_a_tap() {
        let mut touch = armed();
        let near = Point::new(MID.x + SWIPE_PX - 1, MID.y);
        let mut readings = std::vec![Some(MID), Some(near), Some(near)];
        readings.extend(core::iter::repeat_n(None, 40));
        let answers = feed(&mut touch, 0, &readings);
        assert_eq!(answers, [(350, Touch::Tap(MID))]);
    }

    #[test]
    fn a_tap_then_a_swipe_are_answered_in_order() {
        let mut touch = armed();
        let mut readings = tap(0, MID);
        readings.extend([
            (90, Some(MID)),
            (100, Some(Point::new(MID.x - 60, MID.y))),
            (110, Some(Point::new(MID.x - 60, MID.y))),
        ]);
        readings.extend(timed(120, MID, 0, 6));
        let answers = run(&mut touch, &readings);
        assert_eq!(
            answers,
            [(100, Touch::Tap(MID)), (140, Touch::Swipe(Direction::Left))]
        );
    }

    #[test]
    fn a_swipe_then_a_quick_tap_are_a_swipe_and_a_tap() {
        let mut touch = armed();
        let far = Point::new(MID.x + 60, MID.y);
        let mut readings = std::vec![(0, Some(MID)), (10, Some(far))];
        readings.extend(timed(20, far, 1, 3)); // released at 50
        readings.extend(timed(100, MID, 3, 40));
        let answers = run(&mut touch, &readings);
        assert_eq!(
            kinds(&answers),
            [Touch::Swipe(Direction::Right), Touch::Tap(MID)]
        );
    }

    // ---- the rim ----

    #[test]
    fn a_grip_at_the_rim_is_nothing() {
        let mut touch = armed();
        let rim = Point::new(PANEL_PX - 5, PANEL_PX / 2);
        assert_eq!(feed(&mut touch, 0, &contact(rim, 100, 40)), []); // a long one
        assert_eq!(feed(&mut touch, 2000, &contact(rim, 3, 40)), []); // a short one
        let mut readings = std::vec![
            Some(rim),
            Some(Point::new(200, 180)),
            Some(Point::new(120, 180))
        ];
        readings.extend(core::iter::repeat_n(None, 6));
        assert_eq!(feed(&mut touch, 4000, &readings), []); // a slide in from the rim
    }

    #[test]
    fn a_grip_inside_the_window_neither_pairs_nor_holds_up_the_tap() {
        let mut touch = armed();
        let mut readings = tap(0, MID); // released at 50; window to 350
        // A hand comes to rest on the rim at 100 and stays for five seconds.
        readings.extend(timed(100, Point::new(PANEL_PX - 5, PANEL_PX / 2), 490, 40));
        let answers = run(&mut touch, &readings);
        assert_eq!(answers, [(350, Touch::Tap(MID))]);
    }

    #[test]
    fn a_swipe_may_end_at_the_rim_but_not_begin_there() {
        let mut touch = armed();
        let edge = Point::new(355, 180);
        let mut readings = std::vec![(0, Some(Point::new(250, 180))), (10, Some(edge))];
        readings.extend(timed(20, edge, 1, 6));
        assert_eq!(
            kinds(&run(&mut touch, &readings)),
            [Touch::Swipe(Direction::Right)]
        );

        let inward = Point::new(200, 180);
        let mut readings = std::vec![(100, Some(Point::new(345, 180))), (110, Some(inward))];
        readings.extend(timed(120, inward, 1, 6));
        assert_eq!(run(&mut touch, &readings), []);
    }

    #[test]
    fn the_rim_is_measured_from_the_middle_of_the_glass() {
        assert!(!at_the_rim(Point::CENTRE));
        // Twenty pixels in on each axis is 159.5 from the centre, just inside; nineteen is out.
        assert!(!at_the_rim(Point::new(180, 20)));
        assert!(at_the_rim(Point::new(180, 19)));
        assert!(!at_the_rim(Point::new(179, 339)));
        assert!(at_the_rim(Point::new(179, 340)));
        assert!(!at_the_rim(Point::new(20, 180)));
        assert!(at_the_rim(Point::new(19, 180)));
        assert!(!at_the_rim(Point::new(339, 179)));
        assert!(at_the_rim(Point::new(340, 179)));
        assert!(at_the_rim(Point::new(60, 60))); // 169 px out: the corners are all rim
        assert!(!at_the_rim(Point::new(80, 80))); // 141 px out
        // Outside the panel altogether, where the simulator's mouse can go.
        for outside in [
            Point::new(-1, 180),
            Point::new(360, 180),
            Point::new(-500, -500),
            Point::new(10_000, 10_000),
        ] {
            assert!(at_the_rim(outside), "{outside:?}");
        }
    }

    #[test]
    fn a_drag_far_out_of_the_panel_is_a_swipe_that_way() {
        let mut touch = armed();
        let out = Point::new(-2000, 5000);
        let mut readings = std::vec![(0, Some(MID)), (10, Some(out))];
        readings.extend(timed(20, out, 1, 6));
        assert_eq!(
            kinds(&run(&mut touch, &readings)),
            [Touch::Swipe(Direction::Down)]
        );
    }

    // ---- readings that are not evenly spaced, or missing ----

    #[test]
    fn one_empty_reading_does_not_split_a_tap() {
        let mut touch = armed();
        let readings = [Some(MID), Some(MID), None, Some(MID), Some(MID)];
        let mut readings = readings.to_vec();
        readings.extend(core::iter::repeat_n(None, 40));
        let answers = feed(&mut touch, 100, &readings);
        assert_eq!(kinds(&answers), [Touch::Tap(MID)]);
    }

    #[test]
    fn one_empty_reading_does_not_restart_a_hold() {
        let mut touch = armed();
        let mut readings = std::vec![Some(MID); 80];
        readings[30] = None;
        let answers = feed(&mut touch, 100, &readings);
        assert_eq!(answers, [(700, Touch::Hold)]);
    }

    #[test]
    fn an_empty_reading_after_the_hold_does_not_add_a_tap() {
        let mut touch = armed();
        let mut readings = std::vec![Some(MID); 90];
        readings[70] = None;
        let mut answers = feed(&mut touch, 100, &readings);
        answers.extend(feed(&mut touch, 1000, &[None; 60]));
        assert_eq!(answers, [(700, Touch::Hold)]);
    }

    #[test]
    fn one_reading_after_a_long_gap_does_not_end_the_contact() {
        let mut touch = armed();
        assert_eq!(touch.update(Some(MID), 100), None);
        // The loop was away drawing for 150 ms and comes back to one empty reading.
        assert_eq!(touch.update(None, 250), None);
        assert_eq!(touch.update(Some(MID), 260), None);
        assert_eq!(touch.update(None, 270), None);
        assert_eq!(touch.update(None, 280), None); // two misses, but only 20 ms since the finger
        assert_eq!(touch.update(None, 290), None); // released here; the window opens
        assert_eq!(touch.update(None, 589), None);
        assert_eq!(touch.update(None, 590), Some(Touch::Tap(MID)));
    }

    #[test]
    fn a_release_needs_30_ms_and_a_hold_600_both_inclusive() {
        let mut touch = armed();
        assert_eq!(touch.update(Some(MID), 100), None);
        assert_eq!(touch.update(None, 110), None);
        assert_eq!(touch.update(None, 129), None); // 29 ms: not yet
        assert_eq!(touch.update(None, 130), None); // 30 ms: released; the window opens
        assert_eq!(touch.update(None, 429), None);
        assert_eq!(touch.update(None, 430), Some(Touch::Tap(MID)));

        let mut touch = armed();
        assert_eq!(touch.update(Some(MID), 7), None);
        assert_eq!(touch.update(Some(MID), 606), None);
        assert_eq!(touch.update(Some(MID), 607), Some(Touch::Hold));
    }

    #[test]
    fn a_clock_that_jumps_forward_is_taken_at_its_word() {
        let mut touch = armed();
        // A tap is waiting, and the loop is away for five seconds: said on its return.
        let mut readings = tap(0, MID);
        readings.push((5000, None));
        assert_eq!(run(&mut touch, &readings), [(5000, Touch::Tap(MID))]);
        // A contact begins, the loop is away, and the finger is still there: a hold at once.
        assert_eq!(touch.update(Some(MID), 6000), None);
        assert_eq!(touch.update(Some(MID), 11_000), Some(Touch::Hold));
        // A lift still needs two readings, however long the first is after the finger.
        assert_eq!(touch.update(None, 20_000), None);
        assert_eq!(touch.update(None, 20_010), None); // released; it was a hold, so nothing
        assert_eq!(touch.update(None, 30_000), None);
    }

    #[test]
    fn a_clock_that_stands_still_or_runs_backwards_does_no_harm() {
        let mut touch = armed();
        for _ in 0..1000 {
            assert_eq!(touch.update(Some(MID), 50), None);
        }
        for _ in 0..1000 {
            assert_eq!(touch.update(None, 50), None);
        }
        assert_eq!(touch.update(None, 80), None); // released; now the window
        assert_eq!(touch.update(None, 380), Some(Touch::Tap(MID)));

        let mut touch = armed();
        assert_eq!(touch.update(Some(MID), 1000), None);
        assert_eq!(touch.update(Some(MID), 500), None);
        assert_eq!(touch.update(None, 400), None);
        assert_eq!(touch.update(None, 300), None);
        assert_eq!(touch.update(None, 200), None);
        let _ = feed(&mut touch, 0, &contact(MID, 3, 60));
    }

    #[test]
    fn a_finger_resting_at_start_up_is_not_a_touch() {
        let mut touch = TouchTracker::new();
        assert_eq!(feed(&mut touch, 0, &contact(MID, 4, 40)), []);
        let answers = feed(&mut touch, 500, &contact(MID, 2, 40));
        assert_eq!(kinds(&answers), [Touch::Tap(MID)]);
    }

    // ---- the knob ----

    #[test]
    fn the_glass_is_busy_while_a_finger_is_on_it_and_for_a_moment_after() {
        let touch = TouchTracker::new();
        assert!(!touch.busy(0));
        let mut touch = armed();
        assert!(!touch.busy(0));
        assert_eq!(touch.update(Some(MID), 100), None);
        assert!(touch.busy(100));
        let _ = touch.update(Some(MID), 5000); // a hold by now, and still busy
        assert!(touch.busy(5000));
        assert_eq!(touch.update(None, 5010), None);
        assert_eq!(touch.update(None, 5020), None);
        assert!(touch.busy(5020)); // not released yet
        assert_eq!(touch.update(None, 5030), None); // released
        assert!(touch.busy(5030));
        assert!(touch.busy(5329));
        assert!(!touch.busy(5330));
    }

    #[test]
    fn a_grip_does_not_make_the_glass_busy() {
        let mut touch = armed();
        let rim = Point::new(PANEL_PX - 5, PANEL_PX / 2);
        assert_eq!(touch.update(Some(rim), 100), None);
        assert!(!touch.busy(100));
        assert_eq!(feed(&mut touch, 110, &[None; 6]), []);
        assert!(!touch.busy(200));
    }

    // ---- whatever comes in ----

    /// A pseudo-random sequence that is the same on every run.
    fn xorshift(seed: u32) -> impl FnMut() -> u32 {
        let mut state = seed;
        move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        }
    }

    /// Two answers can be found in one call, never more, and they never leave a hole: `say`
    /// cannot misorder and the queue cannot overflow. Readings 40 ms apart at most never
    /// find two at once; it takes the loop coming back to a press that is already old.
    #[test]
    fn the_queue_never_holds_more_than_two() {
        let mut next = xorshift(0x1234_5678);
        let mut touch = TouchTracker::new();
        let mut now = 0u64;
        let mut fullest = 0;
        for _ in 0..500_000 {
            now += u64::from(next() % 40);
            // Weighted towards long contacts and clean lifts, so that holds and swipes happen.
            let finger = match next() % 16 {
                0..=3 => None,
                4..=9 => Some(MID),
                _ => Some(Point::new((next() % 360) as i32, (next() % 360) as i32)),
            };
            touch.step(finger, now);
            let filled = touch.queue.iter().filter(|slot| slot.is_some()).count();
            fullest = fullest.max(filled);
            assert!(
                touch.queue[filled..].iter().all(|slot| slot.is_none()),
                "a hole in the queue: {:?}",
                touch.queue
            );
            touch.queue[0].take();
            touch.queue.rotate_left(1);
        }
        assert_eq!(fullest, 1);

        // A tap is waiting, a second press begins, and the loop is away for a second: the
        // tap and the hold are found together and handed out in order, one per call.
        let mut touch = armed();
        assert_eq!(run(&mut touch, &tap(0, MID)), []);
        assert_eq!(touch.update(Some(MID), 100), None);
        assert_eq!(touch.update(Some(MID), 1100), Some(Touch::Tap(MID)));
        assert_eq!(touch.update(Some(MID), 1110), Some(Touch::Hold));
        assert_eq!(touch.update(Some(MID), 1120), None);
    }

    #[derive(Clone, Copy, Debug)]
    struct Press {
        began: u64,
        /// When the finger was last seen.
        ended: u64,
        first: Point,
        rim: bool,
        answered: Option<Touch>,
    }

    /// Random presses, each a plausible one (at most one empty reading at a time, at least
    /// 40 ms apart), and every answer traced back to the press it was for. Each press is
    /// answered at most once; a grip never; a hold only while the finger is down and
    /// [`HOLD_MS`] after it landed; a double tap pairs a press with the next one that was not
    /// a grip.
    #[test]
    fn every_answer_belongs_to_one_press_and_no_press_gets_two() {
        let mut next = xorshift(0xdead_beef);
        for round in 0..300 {
            let mut touch = armed();
            let mut now = 10u64;
            let mut presses: Vec<Press> = Vec::new();
            // (when, what, presses begun by then)
            let mut answers: Vec<(u64, Touch, usize)> = Vec::new();
            let feed = |touch: &mut TouchTracker, finger, now, begun, answers: &mut Vec<_>| {
                if let Some(answer) = touch.update(finger, now) {
                    answers.push((now, answer, begun));
                }
            };
            for _ in 0..60 {
                for _ in 0..4 + next() % 40 {
                    now += 10;
                    feed(&mut touch, None, now, presses.len(), &mut answers);
                }
                let readings = 1 + next() % 120;
                let rim = next().is_multiple_of(8);
                let start = if rim {
                    Point::new(2, 180)
                } else {
                    Point::new(60 + (next() % 240) as i32, 60 + (next() % 240) as i32)
                };
                let drift = next() % 3;
                let began = now + 10;
                let mut first = None;
                let mut last_was_empty = false;
                for i in 0..readings {
                    now += 10;
                    if !last_was_empty && i > 0 && i + 1 < readings && next().is_multiple_of(10) {
                        last_was_empty = true;
                        feed(&mut touch, None, now, presses.len() + 1, &mut answers);
                        continue;
                    }
                    last_was_empty = false;
                    let at = match drift {
                        0 => start,
                        1 => {
                            Point::new(start.x + (next() % 5) as i32, start.y + (next() % 5) as i32)
                        }
                        _ => Point::new(start.x + i as i32 * 3, start.y),
                    };
                    first.get_or_insert(at);
                    feed(&mut touch, Some(at), now, presses.len() + 1, &mut answers);
                }
                presses.push(Press {
                    began,
                    ended: now,
                    first: first.expect("every press is seen at least once"),
                    rim,
                    answered: None,
                });
            }
            for _ in 0..80 {
                now += 10;
                feed(&mut touch, None, now, presses.len(), &mut answers);
            }

            for &(when, answer, begun) in &answers {
                let blame = |presses: &[Press]| {
                    std::format!("round {round}: {answer:?} at {when}\n{answers:#?}\n{presses:#?}")
                };
                match answer {
                    Touch::Hold | Touch::Swipe(_) => {
                        let press = presses[begun - 1];
                        assert!(
                            press.answered.is_none(),
                            "answered twice\n{}",
                            blame(&presses)
                        );
                        assert!(!press.rim, "a grip answered\n{}", blame(&presses));
                        if answer == Touch::Hold {
                            assert!(
                                when >= press.began + HOLD_MS && when <= press.ended,
                                "a hold at the wrong time\n{}",
                                blame(&presses)
                            );
                        }
                        presses[begun - 1].answered = Some(answer);
                    }
                    Touch::Tap(at) | Touch::DoubleTap(at) => {
                        let i = presses
                            .iter()
                            .rposition(|p| p.answered.is_none() && p.first == at && p.began < when)
                            .unwrap_or_else(|| panic!("no press to blame\n{}", blame(&presses)));
                        assert!(!presses[i].rim, "a grip answered\n{}", blame(&presses));
                        presses[i].answered = Some(answer);
                        if matches!(answer, Touch::DoubleTap(_)) {
                            let j = (i + 1..presses.len())
                                .find(|&j| !presses[j].rim)
                                .unwrap_or_else(|| panic!("no second press\n{}", blame(&presses)));
                            assert!(
                                presses[j].answered.is_none() && presses[j].began < when,
                                "the second press does not fit\n{}",
                                blame(&presses)
                            );
                            presses[j].answered = Some(answer);
                        }
                    }
                }
            }
        }
    }
}
