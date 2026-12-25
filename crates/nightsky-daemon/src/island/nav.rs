//! Moving round the dock and its panels with the dial, the way Settings does it
//! (`apps/settings/src/dialnav.ts`): turning moves a highlight, a click chooses,
//! and the top middle key goes back. A slider locks on with a click, and only
//! then does turning change it, so a turn can never change a value by accident.
//!
//! This is the part with no drawing in it: where the highlight is among however
//! many targets there are, and what a turn means.

use std::time::Duration;

/// Where the dial was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Dock,
    Dashboard,
    /// Project Night Sky's own Start, while it's open.
    Start,
    /// The wallpaper picker, while it's open.
    Wall,
    /// A menu, while it's open.
    Menu,
    /// The clipboard panel or the shortcut sheet, while it's open.
    Board,
}

/// What the dial asks of the overlays while they have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Enter(Goal),
    /// The knob turned, to the right or not.
    Turn(bool),
    Click,
    Back,
    /// The menu key: what a right-click opens.
    Menu,
    /// The menu key let go (only the wallpaper picker hears it: held, it
    /// plays a preview until then).
    MenuUp,
    /// One of the wallpaper picker's buttons, from a dial key.
    Button(crate::island::WallButton),
    /// The top keys: the next group to the right, or to the left.
    Panel(bool),
    /// The dial is the engine's again.
    Leave,
}

/// What a turn did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turned {
    /// The highlight moved on.
    Moved,
    /// Locked on: this notch changes the value, right or not.
    Adjust(bool),
    /// There's nothing to move to.
    Nothing,
}

/// The highlight over a list of targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    at: Option<usize>,
    locked: bool,
}

impl Cursor {
    pub fn at(&self) -> Option<usize> {
        self.at
    }

    pub fn locked(&self) -> bool {
        self.at.is_some() && self.locked
    }

    /// Comes up on the first target.
    pub fn start(&mut self) {
        *self = Self { at: Some(0), locked: false };
    }

    /// Comes up on target `at`, for going back to where it was.
    pub fn start_at(&mut self, at: usize) {
        *self = Self { at: Some(at), locked: false };
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// One notch. The highlight goes round, as it does in Settings.
    pub fn turn(&mut self, right: bool, count: usize) -> Turned {
        let Some(at) = self.at else { return Turned::Nothing };
        if self.locked {
            return Turned::Adjust(right);
        }
        if count == 0 {
            return Turned::Nothing;
        }
        self.at = Some(if right { (at + 1) % count } else { (at + count - 1) % count });
        Turned::Moved
    }

    pub fn lock(&mut self) {
        self.locked = self.at.is_some();
    }

    /// Lets go; true if it was locked.
    pub fn unlock(&mut self) -> bool {
        std::mem::take(&mut self.locked)
    }

    /// The list changed: stays in it. Locked, there's no list to leave.
    pub fn fit(&mut self, count: usize) {
        if let Some(at) = self.at {
            self.at = Some(at.min(count.saturating_sub(1)));
            self.locked &= count > 0;
        }
    }

    /// The list changed under it: it follows what it was on, if that's still there.
    pub fn follow(&mut self, found: Option<usize>, count: usize) {
        if let (Some(_), Some(found)) = (self.at, found) {
            self.at = Some(found);
        }
        self.fit(count);
    }
}

/// How far one notch moves a slider of 0 to 1: a step, and more on a spin, as
/// the engine does for the knob on its own.
pub fn step(gap: Option<Duration>) -> f32 {
    match gap.map(|g| g.as_millis()) {
        Some(0..25) => 0.06,
        Some(25..50) => 0.04,
        _ => 0.02,
    }
}

/// A slider's level after one notch.
pub fn nudge(level: f32, right: bool, by: f32) -> f32 {
    (level + if right { by } else { -by }).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_moves_the_highlight_and_goes_round() {
        let mut c = Cursor::default();
        assert_eq!(c.turn(true, 3), Turned::Nothing, "not up yet");
        c.start();
        assert_eq!(c.at(), Some(0));
        assert_eq!(c.turn(true, 3), Turned::Moved);
        assert_eq!(c.turn(true, 3), Turned::Moved);
        assert_eq!(c.at(), Some(2));
        c.turn(true, 3);
        assert_eq!(c.at(), Some(0), "round to the first");
        c.turn(false, 3);
        assert_eq!(c.at(), Some(2), "and back to the last");
    }

    #[test]
    fn a_plain_turn_never_changes_a_value_and_a_locked_one_never_moves() {
        let mut c = Cursor::default();
        c.start();
        assert_eq!(c.turn(true, 4), Turned::Moved);
        c.lock();
        assert!(c.locked());
        assert_eq!(c.turn(true, 4), Turned::Adjust(true));
        assert_eq!(c.turn(false, 4), Turned::Adjust(false));
        assert_eq!(c.at(), Some(1), "the highlight stays on the slider");
        assert!(c.unlock());
        assert!(!c.unlock(), "only once");
        assert_eq!(c.turn(true, 4), Turned::Moved);
    }

    #[test]
    fn nothing_to_move_to_is_no_movement() {
        let mut c = Cursor::default();
        c.start();
        assert_eq!(c.turn(true, 0), Turned::Nothing);
        assert_eq!(c.at(), Some(0));
    }

    #[test]
    fn a_list_that_shrinks_keeps_the_highlight_on_it() {
        let mut c = Cursor::default();
        c.start_at(5);
        c.fit(3);
        assert_eq!(c.at(), Some(2));
        c.lock();
        c.fit(0);
        assert_eq!(c.at(), Some(0));
        assert!(!c.locked(), "nothing left to hold on to");
        // Not up, it stays down.
        let mut c = Cursor::default();
        c.fit(3);
        assert_eq!(c.at(), None);
    }

    #[test]
    fn it_follows_what_it_was_on_when_that_moves() {
        let mut c = Cursor::default();
        c.start_at(1);
        c.follow(Some(4), 6);
        assert_eq!(c.at(), Some(4));
        // Gone: it stays where it was.
        c.follow(None, 6);
        assert_eq!(c.at(), Some(4));
        c.follow(None, 2);
        assert_eq!(c.at(), Some(1));
    }

    #[test]
    fn a_stopped_highlight_forgets_its_lock() {
        let mut c = Cursor::default();
        c.start();
        c.lock();
        c.stop();
        assert_eq!(c, Cursor::default());
        c.lock();
        assert!(!c.locked());
    }

    #[test]
    fn a_slider_moves_a_step_a_notch_and_stops_at_its_ends() {
        assert!((nudge(0.5, true, step(None)) - 0.52).abs() < 1e-6);
        assert!((nudge(0.5, false, step(Some(Duration::from_secs(1)))) - 0.48).abs() < 1e-6);
        assert_eq!(nudge(0.99, true, 0.02), 1.0);
        assert_eq!(nudge(0.01, false, 0.02), 0.0);
    }

    #[test]
    fn a_spin_moves_a_slider_further() {
        let (slow, quick, spin) = (step(Some(Duration::from_millis(120))), step(Some(Duration::from_millis(40))), step(Some(Duration::from_millis(15))));
        assert!(slow < quick && quick < spin, "{slow} {quick} {spin}");
    }
}
