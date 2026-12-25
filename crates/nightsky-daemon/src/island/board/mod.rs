//! A board: a panel in the middle of the screen with a list you type to
//! find in. The clipboard panel and the shortcut sheet are both this one.
//!
//! - [`model`]: what's on it, the search and the highlight, with no window.
//! - [`place`]: where each line stands.
//! - [`view`]: the window, the drawing, the keys, the pointer and the dial.
//!
//! What Narrator reads of it is a menu, as Project Night Sky's menu is ([`super::menu`]).

pub(crate) mod model;
pub(crate) mod place;
#[cfg(test)]
mod shots;
pub(super) mod view;

use std::sync::Arc;

pub use model::{Body, CopyRow, Does, KeyGroup};

/// Which of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Clipboard,
    Keys,
}

impl Kind {
    /// Its name, as it's stencilled, and in kana.
    pub(super) fn tag(self) -> (&'static str, &'static str) {
        match self {
            Kind::Clipboard => ("CLIPBOARD", "複写"),
            Kind::Keys => ("SHORTCUTS", "操作"),
        }
    }

    /// What Narrator calls it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Clipboard => "Clipboard",
            Kind::Keys => "Shortcuts",
        }
    }
}

/// A board to open.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: u32,
    pub kind: Kind,
    /// Beside its name: the app the shortcuts are for.
    pub about: String,
    pub body: Body,
    /// The window you were in, which the keyboard goes back to; 0 for none.
    pub before: isize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BoardShow {
    Open(Box<Ask>),
    /// What's on it changed while it's open.
    Fill { id: u32, body: Body },
    Close,
}

/// What a board tells the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardSaid {
    Opened(u32),
    Closed(u32),
    /// Something to do. For a paste it's closed and the keyboard is back;
    /// `over`: the window this board was opened over, where the paste goes.
    Do { id: u32, does: Does, over: isize },
}

/// A picture on a row.
pub(crate) type Small = Arc<super::Art>;
