//! What Project Night Sky set on a window and what the app had, so turning Glass off
//! gives each window its own values back exactly.
//!
//! Three values can be read back from DWM: the backdrop, the dark title and
//! the corners. Each is read before it's first set, and kept as the app's
//! own. If an app later sets one itself (Windows Terminal does on
//! activation, Explorer its dark title when the theme changes), what it set
//! becomes its own, so a restore never puts back something stale.
//!
//! The border and title colours and the extended frame can't be read back.
//! Restoring them sends what an app has when it sets nothing: the default
//! colour, and no extended frame. [`Kept::guessed`] says which were.

use crate::rule::COLOR_DEFAULT;

/// The values DWM reads back; None: it couldn't be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Readable {
    pub backdrop: Option<u32>,
    pub dark: Option<bool>,
    pub corners: Option<u32>,
}

/// What Project Night Sky wants on a window now; None leaves that value to the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub backdrop: Option<u32>,
    pub dark: Option<bool>,
    pub corners: Option<u32>,
    pub border: Option<u32>,
    pub title: Option<u32>,
    pub extend: bool,
}

/// One thing to set on a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Backdrop(u32),
    Dark(bool),
    Corners(u32),
    Border(u32),
    Title(u32),
    /// `DwmExtendFrameIntoClientArea`: -1 on every side, or none.
    Extend(bool),
}

/// What an app has when it sets nothing itself: sent back when its own
/// value couldn't be read. Backdrop "auto", corners "default", not dark.
pub const APP_DEFAULT: Readable = Readable { backdrop: Some(0), dark: Some(false), corners: Some(0) };

/// One window's values: the app's own, and what Project Night Sky set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The app's own values, as last read before or apart from Project Night Sky's.
    pub own: Readable,
    /// What Project Night Sky set and holds now.
    pub ours: Target,
}

impl Kept {
    /// What to set so the window has `want`, given what it has `now`.
    /// Updates what's kept as it goes.
    pub fn step(&mut self, now: Readable, want: Target) -> Vec<Change> {
        let mut out = Vec::new();
        step_one(&mut self.own.backdrop, &mut self.ours.backdrop, now.backdrop, want.backdrop, APP_DEFAULT.backdrop.unwrap_or(0), Change::Backdrop, &mut out);
        step_one(&mut self.own.dark, &mut self.ours.dark, now.dark, want.dark, false, Change::Dark, &mut out);
        step_one(&mut self.own.corners, &mut self.ours.corners, now.corners, want.corners, APP_DEFAULT.corners.unwrap_or(0), Change::Corners, &mut out);
        // Colours can't be read, so they're sent each time: an app may have
        // painted its own since. Taken back: the default colour.
        match (want.border, self.ours.border) {
            (Some(c), _) => out.push(Change::Border(c)),
            (None, Some(_)) => out.push(Change::Border(COLOR_DEFAULT)),
            (None, None) => {}
        }
        self.ours.border = want.border;
        match (want.title, self.ours.title) {
            (Some(c), _) => out.push(Change::Title(c)),
            (None, Some(_)) => out.push(Change::Title(COLOR_DEFAULT)),
            (None, None) => {}
        }
        self.ours.title = want.title;
        if want.extend {
            out.push(Change::Extend(true));
        } else if self.ours.extend {
            out.push(Change::Extend(false));
        }
        self.ours.extend = want.extend;
        out
    }

    /// Everything back as the app had it.
    pub fn restore(&mut self, now: Readable) -> Vec<Change> {
        self.step(now, Target::default())
    }

    /// Whether Project Night Sky holds anything on this window.
    pub fn holds(&self) -> bool {
        self.ours != Target::default()
    }

    /// The values a restore of this window can only send as the app's
    /// default, not read back: their names.
    pub fn guessed(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.ours.backdrop.is_some() && self.own.backdrop.is_none() {
            out.push("backdrop");
        }
        if self.ours.dark.is_some() && self.own.dark.is_none() {
            out.push("dark title");
        }
        if self.ours.corners.is_some() && self.own.corners.is_none() {
            out.push("corners");
        }
        if self.ours.border.is_some() {
            out.push("border colour");
        }
        if self.ours.title.is_some() {
            out.push("title colour");
        }
        if self.ours.extend {
            out.push("extended frame");
        }
        out
    }
}

/// One readable value: keeps the app's own, sets ours, or puts its own back.
fn step_one<T: Copy + PartialEq>(own: &mut Option<T>, ours: &mut Option<T>, now: Option<T>, want: Option<T>, app_default: T, change: fn(T) -> Change, out: &mut Vec<Change>) {
    match *ours {
        // Not ours yet: what it has now is the app's own.
        None => *own = now,
        // Ours, but the app set something else since: that's its own now.
        Some(set) => {
            if let Some(n) = now.filter(|n| *n != set) {
                *own = Some(n);
            }
        }
    }
    match want {
        Some(w) => {
            if now != Some(w) {
                out.push(change(w));
            }
        }
        None => {
            if ours.is_some() {
                let back = own.unwrap_or(app_default);
                if now != Some(back) {
                    out.push(change(back));
                }
            }
        }
    }
    *ours = want;
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAINT_OWN: Readable = Readable { backdrop: Some(2), dark: Some(false), corners: Some(0) };

    fn acrylic_dark() -> Target {
        Target { backdrop: Some(3), dark: Some(true), corners: None, border: None, title: None, extend: false }
    }

    #[test]
    fn glass_is_set_and_restore_gives_back_exactly_what_the_app_had() {
        let mut k = Kept::default();
        assert_eq!(k.step(PAINT_OWN, acrylic_dark()), [Change::Backdrop(3), Change::Dark(true)]);
        assert_eq!(k.own, PAINT_OWN);
        assert!(k.holds());
        // Asked again with nothing changed: nothing to do.
        let now = Readable { backdrop: Some(3), dark: Some(true), corners: Some(0) };
        assert_eq!(k.step(now, acrylic_dark()), []);
        assert_eq!(k.restore(now), [Change::Backdrop(2), Change::Dark(false)]);
        assert!(!k.holds());
        assert!(k.guessed().is_empty());
    }

    #[test]
    fn what_the_app_sets_itself_becomes_its_own_and_glass_goes_back_on() {
        let mut k = Kept::default();
        k.step(Readable { backdrop: Some(1), dark: Some(false), corners: Some(0) }, acrylic_dark());
        // Terminal on activation: its own values back.
        let reset = Readable { backdrop: Some(1), dark: Some(false), corners: Some(0) };
        assert_eq!(k.step(reset, acrylic_dark()), [Change::Backdrop(3), Change::Dark(true)]);
        // Explorer after a theme switch: its title went dark by itself.
        let now = Readable { backdrop: Some(3), dark: Some(true), corners: Some(0) };
        k.step(now, Target { dark: Some(false), ..acrylic_dark() });
        let explorer = Readable { backdrop: Some(3), dark: Some(true), corners: Some(0) };
        assert_eq!(k.step(explorer, Target { dark: Some(false), ..acrylic_dark() }), [Change::Dark(false)]);
        assert_eq!(k.own.dark, Some(true), "the app's newest own value");
        assert_eq!(k.restore(Readable { backdrop: Some(3), dark: Some(false), corners: Some(0) }), [Change::Backdrop(1), Change::Dark(true)]);
    }

    #[test]
    fn a_value_left_to_the_app_is_never_touched() {
        let mut k = Kept::default();
        let want = Target { backdrop: Some(3), ..Target::default() };
        assert_eq!(k.step(PAINT_OWN, want), [Change::Backdrop(3)]);
        let changed = Readable { backdrop: Some(3), dark: Some(true), corners: Some(3) };
        assert_eq!(k.step(changed, want), [], "dark and corners are the app's business");
        assert_eq!(k.restore(changed), [Change::Backdrop(2)]);
    }

    #[test]
    fn one_value_dropped_from_a_rule_goes_back_alone() {
        let mut k = Kept::default();
        k.step(PAINT_OWN, Target { corners: Some(1), ..acrylic_dark() });
        let now = Readable { backdrop: Some(3), dark: Some(true), corners: Some(1) };
        assert_eq!(k.step(now, acrylic_dark()), [Change::Corners(0)]);
    }

    #[test]
    fn unreadable_values_go_back_as_the_apps_default_and_say_so() {
        let mut k = Kept::default();
        let want = Target { backdrop: Some(3), dark: Some(true), corners: Some(1), border: Some(0x00FF_0000), title: Some(0x0011_2233), extend: true };
        let changes = k.step(Readable::default(), want);
        assert_eq!(changes, [Change::Backdrop(3), Change::Dark(true), Change::Corners(1), Change::Border(0x00FF_0000), Change::Title(0x0011_2233), Change::Extend(true)]);
        assert_eq!(k.guessed(), ["backdrop", "dark title", "corners", "border colour", "title colour", "extended frame"]);
        // Colours and the frame are sent again each time: they can't be read.
        let now = Readable { backdrop: Some(3), dark: Some(true), corners: Some(1) };
        assert_eq!(k.step(now, want), [Change::Border(0x00FF_0000), Change::Title(0x0011_2233), Change::Extend(true)]);
        assert_eq!(
            k.restore(now),
            [Change::Backdrop(0), Change::Dark(false), Change::Corners(0), Change::Border(COLOR_DEFAULT), Change::Title(COLOR_DEFAULT), Change::Extend(false)]
        );
        assert!(!k.holds());
    }

    #[test]
    fn nothing_held_means_nothing_restored() {
        let mut k = Kept::default();
        assert_eq!(k.restore(PAINT_OWN), []);
        assert_eq!(k.step(PAINT_OWN, Target::default()), []);
    }
}
