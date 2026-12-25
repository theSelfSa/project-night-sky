//! Start's idle life, rationed: the conductor plays a style's acts, small moves
//! that each belong to one module, one at a time.
//!
//! - **One act at a time, never two.** One starts every 2.8 to 4.2 s, in a
//!   fixed shuffled order: never mechanical, and the same every time, for tests.
//! - **The first a little after the open:** 1.1 s in, the boot at rest.
//! - **Quiet after input:** none starts within 2 s of a key, the pointer or the dial.
//! - **Fatigue:** half as often once 60 s have passed untouched; none after 5 minutes.
//! - **None in Calm or on battery saver** (unless Settings keeps life going there).
//!
//! The continuous looks (the crawl, the minute line) aren't acts: they're
//! compositor loops on the parts ([`super::parts::Loop`]), which cost the
//! daemon nothing.

use super::module::ModId;
use super::parts::PartId;
use super::place::Rect;
use super::style::Cue;

/// The shortest and longest wait between one act's start and the next's (s).
const EVERY: (f32, f32) = (2.8, 4.2);
/// None within this long of input (s).
const QUIET: f32 = 2.0;
/// The first comes this long after the open (s): the boot is at rest by then.
const FIRST: f32 = 1.1;
/// Half as often after this long untouched; none after the second (s).
const TIRED: f32 = 60.0;
const DONE: f32 = 300.0;

/// One act: a small move of one module's, its cues, how long it runs (ms in
/// the theme's time) and the area it touches on the sheet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Act {
    pub module: ModId,
    pub cues: Vec<Cue>,
    pub ms: f32,
    pub area: Rect,
    /// It lies under the words, faint (a scan band under 5%): the one kind
    /// allowed across the search line and the top hit.
    pub under_words: bool,
    /// The style's number for it while its parts are lent (`View::act`): parts
    /// that exist only while it plays, so they cost nothing at rest.
    pub lends: Option<u8>,
    /// Teeth it turns the machine's shaft: played as a dial click is, without the
    /// reticle, so the dock's drive gear and pawl tick too.
    pub shaft: i32,
}

/// The parts acts and reactions show while they run, unseen at rest: and
/// the machine's short-lived parts (a shutter's leaves), lent from the pool.
pub(crate) fn shows_only_in_acts(id: PartId) -> bool {
    matches!(id, PartId::Act(_) | PartId::Beneath(_) | PartId::Tracer(_) | PartId::Glow(_) | PartId::Brief(_))
}

/// Who plays the acts, and when.
#[derive(Clone, Debug)]
pub(crate) struct Conductor {
    /// A small fixed generator: the waits and the order are the same each open.
    seed: u32,
    /// The order acts come in, as a shuffled list of their places.
    order: Vec<usize>,
    /// The next in that order.
    next: usize,
    /// When the next may start (s since the open).
    due: f32,
    /// When input was last heard (s since the open).
    heard: f32,
    /// The act running: which, and until when (s since the open).
    running: Option<(usize, f32)>,
}

impl Conductor {
    /// A fresh conductor for an open: the first act a little after it, and
    /// the open counted as heard for the fatigue (the slowing and the stop).
    pub(crate) fn new() -> Self {
        Self { seed: 0x5EED_1234, order: Vec::new(), next: 0, due: FIRST, heard: 0.0, running: None }
    }

    fn random(&mut self) -> f32 {
        // xorshift32: small, fixed, enough for an order and some waits.
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    /// The wait before the next act, at `now`: longer once untouched a while.
    fn wait(&mut self, now: f32) -> f32 {
        let w = EVERY.0 + (EVERY.1 - EVERY.0) * self.random();
        if now - self.heard >= TIRED { 2.0 * w } else { w }
    }

    /// Input was heard at `now` (s since the open): nothing starts for 2 s.
    pub(crate) fn heard(&mut self, now: f32) {
        self.heard = now;
        self.due = self.due.max(now + QUIET);
    }

    /// At `now` (s since the open), the act to start, if one is due: its
    /// place among `acts` (whose lengths are in ms of the theme's time, at
    /// `pace` real ms a theme ms). None while one runs, in Calm, on battery
    /// saver, too soon after input, or once long untouched.
    pub(crate) fn tick(&mut self, now: f32, acts: &[Act], lively: bool, pace: f32) -> Option<usize> {
        if let Some((_, until)) = self.running {
            if now < until {
                return None;
            }
            self.running = None;
        }
        if !lively || acts.is_empty() || now < self.due || now - self.heard >= DONE {
            return None;
        }
        if self.order.len() != acts.len() {
            self.order = (0..acts.len()).collect();
            // Fisher and Yates, on the fixed generator.
            for i in (1..self.order.len()).rev() {
                let j = ((self.random() * (i + 1) as f32) as usize).min(i);
                self.order.swap(i, j);
            }
            self.next = 0;
        }
        let at = self.order[self.next % self.order.len()];
        self.next += 1;
        let until = now + acts[at].ms * pace / 1000.0;
        self.running = Some((at, until));
        let wait = self.wait(now);
        self.due = until.max(now + wait);
        Some(at)
    }

    /// An act is playing at `now` (s since the open).
    pub(crate) fn playing(&self, now: f32) -> bool {
        self.running.is_some_and(|(_, until)| now < until)
    }

    /// Untouched five minutes at `now`: no more acts, and what turns at rest
    /// holds still.
    pub(crate) fn done(&self, now: f32) -> bool {
        now - self.heard >= DONE
    }

    /// Untouched for a minute at `now` (s since the open): acts come half as
    /// often, and what turns at rest for show holds still.
    pub(crate) fn tired(&self, now: f32) -> bool {
        now - self.heard >= TIRED
    }

    /// When it next needs a turn (s since the open), while life runs: the end
    /// of the act running, else the next act's start. None in Calm or once done.
    pub(crate) fn wake(&self, now: f32, lively: bool, any: bool) -> Option<f32> {
        if !lively || !any || now - self.heard >= DONE {
            return None;
        }
        Some(self.running.map_or(self.due, |(_, until)| until))
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two acts of 900 and 520 ms.
    fn acts() -> Vec<Act> {
        [900.0, 520.0].into_iter().enumerate().map(|(n, ms)| Act { module: ModId(n as u8), cues: Vec::new(), ms, area: Rect::default(), under_words: false, lends: None, shaft: 0 }).collect()
    }

    /// Runs the conductor for `seconds` in 10 ms steps, input heard at
    /// `inputs`, life running as `lively` says: when each act started and ended.
    fn run(seconds: f32, inputs: &[f32], lively: bool) -> Vec<(f32, f32)> {
        let acts = acts();
        let mut c = Conductor::new();
        let mut played = Vec::new();
        let mut heard = inputs.iter().copied().peekable();
        let mut t = 0.0;
        while t < seconds {
            while heard.peek().is_some_and(|h| *h <= t) {
                c.heard(heard.next().unwrap());
            }
            if let Some(i) = c.tick(t, &acts, lively, 1.0) {
                played.push((t, t + acts[i].ms / 1000.0));
            }
            t += 0.01;
        }
        played
    }

    /// Idle life starts 1.1 s after the open, as the design times it: the boot
    /// is at rest by then. The open isn't input. Left a minute, it's tired (the
    /// crawl rests); input wakes it.
    #[test]
    fn a_minute_untouched_is_tired_and_input_wakes_it() {
        let mut c = Conductor::new();
        assert!(!c.tired(59.9));
        assert!(c.tired(60.0));
        c.heard(70.0);
        assert!(!c.tired(129.9) && c.tired(130.0));
    }

    #[test]
    fn idle_life_starts_a_little_after_the_open() {
        let played = run(10.0, &[], true);
        let first = played.first().expect("an act").0;
        assert!((first - 1.1).abs() <= 0.011, "the first act at {first} s");
    }

    #[test]
    fn the_conductor_never_plays_two_acts_at_once() {
        let played = run(600.0, &[], true);
        assert!(played.len() > 30, "{} acts in ten minutes", played.len());
        for w in played.windows(2) {
            assert!(w[1].0 >= w[0].1, "one ends before the next starts: {w:?}");
            assert!(w[1].0 - w[0].0 >= 2.8 - 0.011, "at least 2.8 s apart: {w:?}");
        }
        // The same order every time, and both acts get their turn.
        assert_eq!(played, run(600.0, &[], true));
        let lengths: std::collections::HashSet<u32> = played.iter().map(|(a, b)| ((b - a) * 1000.0).round() as u32).collect();
        assert_eq!(lengths.len(), 2);
    }

    #[test]
    fn no_act_within_two_seconds_of_input() {
        let inputs: Vec<f32> = (0..60).map(|k| 3.0 + k as f32 * 6.3).collect();
        let played = run(400.0, &inputs, true);
        assert!(!played.is_empty());
        for (start, _) in &played {
            // The open itself isn't input: only what was heard since.
            let Some(last) = inputs.iter().copied().filter(|h| h <= start).reduce(f32::max) else { continue };
            assert!(start - last >= 2.0 - 0.011, "an act at {start} s, {:.2} s after input", start - last);
        }
    }

    #[test]
    fn idle_slows_after_a_minute_and_stops_after_five() {
        let played = run(420.0, &[], true);
        let between = |a: f32, b: f32| played.iter().filter(|(s, _)| *s >= a && *s < b).count() as f32;
        let (first, second) = (between(2.0, 60.0), between(60.0, 118.0));
        assert!(second <= first * 0.65 && second > 0.0, "{first} acts in the first minute, {second} in the second");
        assert_eq!(between(300.0, 420.0), 0.0, "none after five minutes");
        // A key wakes it again.
        let again = run(420.0, &[330.0], true);
        assert!(again.iter().any(|(s, _)| *s > 332.0), "{again:?}");
    }

    #[test]
    fn calm_and_battery_saver_play_no_acts_and_ask_no_frames() {
        assert!(run(600.0, &[], false).is_empty());
        let mut c = Conductor::new();
        assert_eq!(c.tick(10.0, &acts(), false, 1.0), None);
        assert_eq!(c.wake(10.0, false, true), None, "no turn asked for");
        assert_eq!(c.wake(10.0, true, false), None, "nor with no acts");
        assert!(c.wake(10.0, true, true).is_some());
        // And Start's own rule: life rests in Calm, and on battery saver unless kept.
        assert!(!super::super::idle_life(true, false, false) && !super::super::idle_life(false, true, false));
    }
}
