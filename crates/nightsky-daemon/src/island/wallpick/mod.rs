//! The wallpaper picker: a full-screen view on the island thread, opened by
//! `wallpaper:pick`, that changes the wallpaper with a transition.

pub mod backdrop;
pub mod engine;
pub mod layout;
pub mod load;
pub mod pick;
pub mod stage;
pub mod view;

use std::sync::Arc;

use nightsky_theme::WallPicker;

use super::Art;
use crate::wall::effects::Effect;

/// What opening the picker needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    /// The monitor (HMONITOR) it opens on.
    pub screen: isize,
    /// The wallpaper in use (its original).
    pub current: Option<String>,
    pub style: WallPicker,
    /// The transitions a press-and-turn goes through.
    pub transitions: Vec<Effect>,
    /// A focused video plays on its card.
    pub moving: bool,
    /// Choosing a picture closes the picker (`[wallpaper] close_after_choosing`).
    pub close_after: bool,
    /// Opened by Win+W, and held on Win.
    pub hold: Option<Held>,
}

/// The switcher held on Win: it never takes the keyboard, the next
/// wallpaper has the focus as it opens, and Win coming up chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub id: u32,
    /// Forward (1) or back (-1) from the wallpaper in use.
    pub by: i32,
    /// Wallpaper Engine runs: its items in the last list are still good.
    pub engine: bool,
}

/// What the island hears for the picker.
#[derive(Clone, Debug, PartialEq)]
pub enum WallShow {
    Open(Box<Opening>),
    /// The pictures in the folders, listed after it opened.
    Items(Vec<pick::Item>),
    Close,
    /// Win+W again: so many on (or back).
    Step(i32),
    /// Win came up: the focus is chosen.
    LetGo,
    /// A change of wallpaper started playing, and takes `seconds`.
    Changing { seconds: f64 },
    /// A change of wallpaper couldn't be made.
    Unchanged,
    /// A change chosen in the picker began, as change `id`.
    Chosen { id: u64, path: String },
    /// Windows shows `path` now.
    Landed { path: String },
    Thumb { path: String, art: Option<Arc<Art>>, colour: Option<u32> },
    /// The same picture at the near tier's size; `own` is its own size.
    Sharp { path: String, art: Option<Arc<Art>>, own: (u32, u32) },
    /// A frame of what plays on the card of `path`; none: it stopped.
    Playing { path: String, art: Option<Arc<Art>> },
    /// The file `path` was made again, sharper: its card takes it.
    Again(String),
    /// The preview asked for last plays as `id`.
    Previewing(u64),
    /// A frame of the small preview `id`.
    PreviewFrame { id: u64, art: Arc<Art> },
    /// Key colours of pictures (by the file a card shows).
    Colours(Vec<(String, u32)>),
    /// The wallpaper sets, and the keys of those never to show.
    /// The wallpaper sets, the keys of those never to show, and of those
    /// ticked for the wallpaper changing on its own.
    Sets { sets: Vec<pick::PickSet>, hidden: Vec<String>, ticked: Vec<String> },
}

/// What the picker tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum WallSaid {
    /// Change the wallpaper to this (with this transition, else the
    /// usual one), on these screens (monitor ids; none: every screen).
    /// `here`: the picker's own screen is one of them.
    Set { path: String, effect: Option<Effect>, screens: Option<Vec<String>>, here: bool },
    /// Win was let go before the pictures were listed: so many on (or back).
    Walk(i32),
    /// The switcher held on Win, opened as this, is over.
    Over(u32),
    /// The picker shows change `id`'s picture: its cover can go.
    Taken(u64),
    /// The card in focus, and those beside it: made ready ahead.
    Focused { path: String, around: Vec<String> },
    /// What it shows, in its order: Next and Previous walk it.
    Order(Vec<String>),
    /// Choose a folder of wallpapers. `owner`: as for a cutout.
    Folder { owner: Option<isize> },
    /// U: choose a cutout of this picture's subject; Delete (`choose` false): forget it.
    /// `owner`: the picker's window, which the Open dialog sits over.
    Cutout { path: String, choose: bool, owner: Option<isize> },
    Closed,
    /// Play a transition over and over, changing nothing.
    Preview(Box<crate::wall::preview::Ask>),
    PreviewEnd,
    ShowInFolder(String),
    /// Never show it again (true), or show it again.
    Hide { path: String, on: bool },
    /// Add it to the set named (true), or take it out.
    AddTo { path: String, set: String, add: bool },
    /// Ticked for the wallpaper changing on its own (true), or not.
    Tick { path: String, on: bool },
    /// Open the desk's widget editor once this picture shows.
    EditDesk { path: String },
}
