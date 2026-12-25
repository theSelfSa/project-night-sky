//! The search behind Project Night Sky's Start page.
//!
//! The daemon gathers what can be found (apps, games, actions, desktops,
//! windows, recent files, settings pages) as [`Entry`] values and builds an
//! [`Index`] from them. Each keystroke is one [`Index::query`], which returns
//! the hits best first: a command when the text is one ("timer 10 tea"), an
//! answer when it is a sum or a unit change, then the matches, then a web
//! search.
//!
//! Files on whole drives are found by name in [`names`], which the index
//! helper (`nightsky-index`) runs.
//!
//! This crate is pure logic: no Windows calls, no files, no clock. The daemon
//! hands it everything, so every rule here is covered by quick tests.

#![forbid(unsafe_code)]

mod answers;
pub mod commands;
mod index;
pub mod names;
mod rank;

pub use answers::{Answer, answer};
pub use commands::Command;
pub use index::{Index, Quality, normalise};
pub use rank::{HALF_LIFE_SECS, Use, Uses};

/// What sort of thing an entry is. The order here is the order of a tie:
/// apps and games first, the web always last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    App,
    Game,
    Action,
    Desktop,
    Window,
    File,
    Folder,
    Setting,
    Answer,
    Web,
}

impl Kind {
    /// The group a kind ties in. Kinds in one group are ranked by use before
    /// their own order: an often played game can come before an app.
    pub fn group(self) -> u8 {
        match self {
            Kind::App | Kind::Game => 0,
            Kind::Action | Kind::Desktop | Kind::Window => 1,
            Kind::File | Kind::Folder => 2,
            Kind::Setting => 3,
            Kind::Answer => 4,
            Kind::Web => 5,
        }
    }
}

/// What running a hit means, as the daemon names it: an app id, a path, a
/// window handle, a settings route. Opaque to the search.
pub type Target = String;

/// One thing Start can find.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    /// What it is called, e.g. "Windows Terminal".
    pub title: String,
    /// The line under the title, e.g. a file's folder. Shown, never searched.
    pub subtitle: String,
    /// More words it answers to, e.g. "vscode code editor". Searched, never shown.
    pub words: String,
    pub target: Target,
    /// How likely it is before any use, from 0 (nothing known) to about 1
    /// (a pinned app). Ties in match and kind go to the higher weight.
    pub weight: f32,
}

impl Entry {
    /// An entry with no subtitle, no extra words and no weight.
    pub fn new(kind: Kind, title: impl Into<String>, target: impl Into<String>) -> Entry {
        Entry { kind, title: title.into(), subtitle: String::new(), words: String::new(), target: target.into(), weight: 0.0 }
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Entry {
        self.subtitle = subtitle.into();
        self
    }

    pub fn words(mut self, words: impl Into<String>) -> Entry {
        self.words = words.into();
        self
    }

    pub fn weight(mut self, weight: f32) -> Entry {
        self.weight = weight;
        self
    }
}

/// What a hit does when it is chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Runs the entry at this place in the list the index was built from.
    Entry(usize),
    /// Runs a typed command, such as "timer 10 tea".
    Command(Command),
    /// Copies the answer to a sum or a unit change.
    Answer { value: String },
    /// Searches the web for this text.
    Web { query: String },
}

/// One result, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub kind: Kind,
    pub title: String,
    pub subtitle: String,
    pub target: Target,
    /// How the text matched an entry; `None` for lines made from the text
    /// itself, like the web line.
    pub quality: Option<Quality>,
    pub act: Act,
}
