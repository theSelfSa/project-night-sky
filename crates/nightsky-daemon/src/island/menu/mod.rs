//! Project Night Sky's one menu: a list of lines with icons, ticks, greyed lines and
//! submenus, in the theme's look. The tray icon's menu, a window's own menu
//! and the menu of what's selected in Explorer are all this one.
//!
//! - [`model`]: the lines and the highlight, with no window in it.
//! - [`place`]: where each card stands.
//! - [`view`]: the windows, the drawing, the keys, the pointer and the dial.
//! - [`uia`]: what Narrator reads.

pub(crate) mod model;
pub(crate) mod place;
pub(super) mod uia;
pub(super) mod view;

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
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuShow {
    Open(Box<Ask>),
    /// The lines of a submenu that were still being read.
    Fill { id: u32, line: u32, lines: Vec<Line> },
    /// An icon that came late.
    Icon { id: u32, line: u32, art: Arc<super::Art> },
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
