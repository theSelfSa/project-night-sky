//! Tells a key, a click or a touch from the pointer moving, without ever
//! asking which key: Windows says when it last heard any input, and the mouse
//! and its like say what they did. Input none of them accounts for is a press.
//!
//! Should Windows give no word of theirs over its lock screen, where the
//! pointer is still tells a move. A wrong guess does little: the press went to
//! Windows either way, and the design comes back by itself.

/// Input within this of something the mouse did is that thing: both carry the
/// time of the same event, and Windows rounds it (ms).
const SAME: u32 = 32;
/// How long the mouse's own word of an input may lag behind Windows' (ms).
const LAG: u32 = 60;

/// What an input came from, as far as it's known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Mouse,
    /// Its taps and clicks come as the mouse's.
    Touchpad,
    /// Hovers as well, so it only ever counts as moving.
    Pen,
    Touch,
    /// No pointer said it did anything: a key.
    Unseen,
}

impl By {
    pub const ALL: [By; 5] = [By::Mouse, By::Touchpad, By::Pen, By::Touch, By::Unseen];

    pub fn say(self) -> &'static str {
        match self {
            By::Mouse => "mouse",
            By::Touchpad => "touchpad",
            By::Pen => "pen",
            By::Touch => "touch",
            By::Unseen => "no pointer",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// What pressed, and when, on Windows' clock.
    Press(By, u32),
    /// Only the pointer moved, or the wheel turned.
    Move,
}

#[derive(Debug, Default)]
pub struct Ear {
    /// The last input Windows told of, already accounted for or being looked at.
    last: Option<u32>,
    /// Input nothing has accounted for yet: its time, and when it was noticed.
    open: Option<(u32, u32)>,
    /// When a pointer last said anything.
    told: Option<u32>,
    pointer: Option<(i32, i32)>,
}

/// Apart on Windows' clock of milliseconds, which goes round after 49 days.
fn apart(a: u32, b: u32) -> u32 {
    (a.wrapping_sub(b) as i32).unsigned_abs()
}

impl Ear {
    /// A pointer did something at `time`; `down` if a button or a finger went down.
    pub fn told(&mut self, by: By, time: u32, down: bool) -> Heard {
        self.told = Some(time);
        if self.open.is_some_and(|(at, _)| apart(at, time) <= SAME) {
            self.open = None;
        }
        if down { Heard::Press(by, time) } else { Heard::Move }
    }

    /// A look, a few dozen times a second: `last` is the time of the last
    /// input of any kind, `pointer` where the pointer is.
    pub fn look(&mut self, now: u32, last: u32, pointer: Option<(i32, i32)>) -> Option<Heard> {
        let moved = pointer.is_some() && self.pointer.is_some() && pointer != self.pointer;
        self.pointer = pointer.or(self.pointer);
        let known = self.last.replace(last);
        // It can go back a little when two inputs come close together: that's
        // no new one.
        let newer = known.is_some_and(|k| (last.wrapping_sub(k) as i32) > 0);
        if newer && !moved && self.told.is_none_or(|m| apart(m, last) > SAME) {
            // An older one still open keeps its place: a key held repeats.
            self.open.get_or_insert((last, now));
        }
        if moved {
            // A pointer can move with no word from a mouse: a pen, a touchpad.
            self.open = None;
            return Some(Heard::Move);
        }
        let (at, noticed) = self.open?;
        if apart(now, noticed) < LAG {
            return None;
        }
        self.open = None;
        Some(Heard::Press(By::Unseen, at))
    }

    /// Whatever is heard from here on is new.
    pub fn forget(&mut self) {
        *self = Ear { last: self.last, pointer: self.pointer, ..Ear::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Option<(i32, i32)> = Some((10, 10));

    /// Looks every 20 ms from `from` to `to`; the first thing heard.
    fn until(e: &mut Ear, from: u32, to: u32, last: u32, at: Option<(i32, i32)>) -> Option<(u32, Heard)> {
        (from..to).step_by(20).find_map(|t| e.look(t, last, at).map(|h| (t, h)))
    }

    #[test]
    fn nothing_new_is_nothing() {
        let mut e = Ear::default();
        assert_eq!(until(&mut e, 0, 2000, 5, HERE), None, "what was before it came up doesn't count");
    }

    #[test]
    fn input_the_mouse_does_not_explain_is_a_press() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        let (at, heard) = until(&mut e, 1020, 2000, 1010, HERE).unwrap();
        assert_eq!(heard, Heard::Press(By::Unseen, 1010));
        assert!(at <= 1100, "heard at {at}");
        assert_eq!(until(&mut e, at + 20, 3000, 1010, HERE), None, "once");
    }

    #[test]
    fn a_mouse_move_is_never_a_press() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        // Told by the mouse first, or by Windows first, or with the pointer
        // held at the screen's edge: the one that cleared the test window.
        e.told(By::Mouse, 1010, false);
        assert_eq!(until(&mut e, 1020, 1500, 1010, HERE), None);
        assert_eq!(e.look(1520, 1515, HERE), None);
        e.told(By::Mouse, 1516, false);
        assert_eq!(until(&mut e, 1540, 2000, 1515, HERE), None);
        // A pen, with no word from a mouse at all.
        assert_eq!(e.look(2020, 2010, Some((11, 10))), Some(Heard::Move));
        assert_eq!(until(&mut e, 2040, 2500, 2010, Some((11, 10))), None);
    }

    #[test]
    fn a_button_is_a_press_at_once() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        assert_eq!(e.told(By::Mouse, 1010, true), Heard::Press(By::Mouse, 1010));
        assert_eq!(until(&mut e, 1020, 1500, 1010, HERE), None, "and not twice");
    }

    #[test]
    fn a_key_after_a_move_is_still_heard() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        e.told(By::Mouse, 1010, false);
        e.look(1020, 1010, HERE);
        assert_eq!(until(&mut e, 1100, 1500, 1090, HERE).map(|h| h.1), Some(Heard::Press(By::Unseen, 1090)));
    }

    /// Windows doesn't promise that its last input only goes forward.
    #[test]
    fn a_last_input_that_goes_back_is_no_press() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        assert_eq!(until(&mut e, 1020, 1500, 850, HERE), None);
        assert_eq!(until(&mut e, 1500, 2000, 1490, HERE).map(|h| h.1), Some(Heard::Press(By::Unseen, 1490)), "and the next one is heard");
    }

    #[test]
    fn a_finger_is_a_press_and_a_pen_or_the_touchpad_is_not() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        assert_eq!(e.told(By::Touch, 1010, true), Heard::Press(By::Touch, 1010));
        for (by, at) in [(By::Pen, 2000), (By::Touchpad, 3000)] {
            assert_eq!(e.told(by, at, false), Heard::Move);
            assert_eq!(until(&mut e, at + 10, at + 500, at, HERE), None, "{by:?}");
        }
    }

    /// With no word from any pointer, moving it still never opens.
    #[test]
    fn moves_are_told_by_the_pointer_alone_too() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        for i in 1..200u32 {
            let t = 1000 + i * 20;
            assert_eq!(e.look(t, t - 5, Some((10 + i as i32, 10))), Some(Heard::Move));
        }
        assert_eq!(until(&mut e, 5000, 6000, 4975, Some((209, 10))), None);
    }

    #[test]
    fn the_clock_going_round_changes_nothing() {
        let mut e = Ear::default();
        e.look(u32::MAX - 40, u32::MAX - 100, HERE);
        e.look(u32::MAX - 10, u32::MAX - 20, HERE);
        assert_eq!(e.look(60, u32::MAX - 20, HERE), Some(Heard::Press(By::Unseen, u32::MAX - 20)));
        e.told(By::Mouse, 4, false);
        assert_eq!(e.look(100, 3, HERE), None);
    }

    #[test]
    fn what_was_half_heard_is_forgotten() {
        let mut e = Ear::default();
        e.look(1000, 900, HERE);
        e.look(1020, 1010, HERE);
        e.forget();
        assert_eq!(until(&mut e, 1040, 2000, 1010, HERE), None);
    }
}
