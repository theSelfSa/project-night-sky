//! Project Night Sky's one menu: a list of lines with icons, ticks, greyed lines and
//! submenus, in the theme's look. The tray icon's menu, a window's own menu
//! and the menu of what's selected in Explorer are all this one.
//!
//! - [`model`]: the lines and the highlight, with no window in it.
//! - [`place`]: where each card stands.
//! - [`ring`]: the crescent for files, and where its lists stand; [`forms`],
//!   [`machine`], [`worn`]: what each theme makes it of and wears on it.
//! - [`view`]: the windows, the drawing, the keys, the pointer and the dial.
//! - [`picture`]: what each style looks like, for Settings.
//! - [`uia`]: what Narrator reads.

pub(super) mod crescent;
pub(super) mod forms;
pub(super) mod machine;
pub(crate) mod model;
pub(crate) mod picture;
pub(crate) mod place;
pub(crate) mod ring;
pub(super) mod uia;
pub(crate) mod view;
pub(super) mod worn;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

pub use model::{Line, Mark};

/// Who shows a menu that was asked for: the island, or Windows' own once the
/// island was too slow. Whoever takes it first does, and only one can.
#[derive(Clone, Debug, Default)]
pub struct Claim(Arc<AtomicU8>);

const WAITING: u8 = 0;
const TAKEN: u8 = 1;

impl PartialEq for Claim {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Claim {
    /// Takes it; false when the other side already has.
    pub fn take(&self) -> bool {
        self.0.compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
}

/// A menu to open.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: u32,
    /// What Narrator calls it.
    pub title: String,
    /// Where it opens, in screen pixels.
    pub at: (i32, i32),
    pub lines: Vec<Line>,
    pub claim: Claim,
    /// The program that does what's chosen, which may then bring up a window
    /// of its own in front (0: this one does).
    pub lets_forward: u32,
    /// As a crescent round the place, rather than a card beside it.
    pub round: Option<Round>,
}

/// How a crescent was opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Round {
    /// The button that opened it is still down: letting go on an option
    /// chooses it.
    pub held: bool,
    /// It stands in for this menu of Explorer's, which is open unseen and
    /// keeps the keyboard ([`nightsky_win::drop_menu`]).
    pub drop: Option<isize>,
}

/// Lines of Explorer's own menu are numbered by their place there, from one,
/// and those behind a line by its number times this and theirs.
pub const DROP_DEEPER: usize = 1000;

/// What the hand that holds the button does, which no window hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    LetGo,
    Press,
    /// The mouse wheel, 120 a notch, up positive.
    Scroll(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuShow {
    Open(Box<Ask>),
    /// An icon that came late.
    Icon { id: u32, line: u32, art: Arc<super::Art> },
    /// More is known of a line: this one takes its place.
    Put { id: u32, line: Box<Line> },
    Hand(Hand),
    /// Explorer's own unseen menu opened another behind its highlighted line.
    Deeper(isize),
    Close,
}

/// What the menu tells the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuSaid {
    Opened(u32),
    /// It couldn't be shown: the app shows Windows' own.
    Failed(u32),
    /// A line was chosen. The menu is closed and the keyboard is back.
    Chosen { id: u32, line: u32 },
    Closed(u32),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_side_ever_shows_a_menu() {
        let claim = Claim::default();
        let other = claim.clone();
        assert!(claim.take());
        assert!(!other.take() && !claim.take());
        // From two threads at once, over and over: always exactly one.
        for _ in 0..200 {
            let claim = Claim::default();
            let other = claim.clone();
            let there = std::thread::spawn(move || other.take());
            let here = claim.take();
            assert!(here ^ there.join().unwrap());
        }
    }
}
