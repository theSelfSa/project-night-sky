//! What the wallpaper picker is doing: which picture has the focus, what is
//! typed, which screen a change goes to, which transition it plays, what it
//! previews. Pure: inputs in, what to do out, on a clock it is given
//! (seconds).
//!
//! Controls:
//! - **Dial:** a card per detent, skimming when fast; the knob press sets
//!   and closes (as Enter and a double click do: nothing more is taken
//!   until it opens again);
//!   press-and-turn changes the transition; the menu key held 0.35 s plays
//!   the transition in a loop until let go (letting go applies nothing),
//!   tapped opens the card's menu; the other keys are the buttons
//!   (favourite, shuffle, target, source, sort).
//! - **Mouse:** the wheel moves, a click focuses, a double click sets and closes,
//!   resting 0.6 s on a card plays a small preview in it, a right click
//!   opens the card's menu, and a card dropped on a screen is set there.
//! - **Keys:** arrows, Home/End, Page Up/Down, Enter sets and closes, Space previews
//!   while held, Escape closes the menu, ends a preview, clears the search,
//!   then closes. While the search line is empty, T and Shift+T change the
//!   transition, S and Shift+S the style, F marks a favourite, R shuffles,
//!   O changes the sort, C or Insert ticks it for the wallpaper changing on
//!   its own, A aims at every screen and 1–9 at one, H shows the
//!   hidden ones (or hides them again), U chooses a cutout of the picture's
//!   subject and Delete forgets it, `?` shows the keys again; any other
//!   character starts a search (`/` starts one that begins with those
//!   letters, `#red` or `#warm` filter by colour). Tab and Shift+Tab change
//!   the source (the wallpaper sets are sources too); Ctrl+T, Ctrl+D and Ctrl+R always change
//!   the transition, mark a favourite and shuffle. The menu key or
//!   Shift+F10 opens the card's menu.

use std::collections::{HashSet, VecDeque};

use crate::wall::effects::Effect;
use crate::wall::fit::Fit;

/// Where a picture comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Everything together, as skwd-wall shows it: pictures, videos and
    /// Wallpaper Engine's in one list. A filter only: no item comes from it.
    All,
    Folders,
    Favourites,
    /// Pictures the wallpaper sources downloaded (daily and online).
    Online,
    /// Wallpaper Engine's library, set through Wallpaper Engine.
    Engine,
    /// Lively's library, set through Lively.
    Lively,
    /// One of the wallpaper sets (by its place in the picker's list).
    Set(u8),
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Folders => "Folders",
            Self::Favourites => "Favourites",
            Self::Online => "Online",
            Self::Engine => "Wallpaper Engine",
            Self::Lively => "Lively",
            Self::Set(_) => "Set",
        }
    }

    /// Whether its pictures play through another app (no transition).
    pub fn live(self) -> bool {
        matches!(self, Self::Engine | Self::Lively)
    }
}

/// The order cards stand in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    /// Newest first.
    Date,
    /// By hue, greys last.
    Colour,
    Random,
}

impl Sort {
    fn next(self, by: i32) -> Self {
        const ALL: [Sort; 4] = [Sort::Name, Sort::Date, Sort::Colour, Sort::Random];
        let at = ALL.iter().position(|s| *s == self).unwrap_or(0) as i32;
        ALL[(at + by).rem_euclid(4) as usize]
    }
}

/// One picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The file (a folder or online picture), or `we:<id>` / `lively:<id>`.
    pub path: String,
    pub name: String,
    pub folder: String,
    /// Its key colour (0xRRGGBB), once known.
    pub colour: Option<u32>,
    /// Seconds since 1970 it was last written (0: not known).
    pub modified: u64,
    pub source: Source,
    /// The picture that stands for it, when that isn't `path` (a Wallpaper
    /// Engine or Lively preview).
    pub thumb: Option<String>,
    /// The video it plays, when `path` isn't one (a Wallpaper Engine video).
    pub plays: Option<String>,
}

impl Item {
    /// The file a card shows and a preview plays.
    pub fn picture(&self) -> &str {
        self.thumb.as_deref().unwrap_or(&self.path)
    }
}

/// A wallpaper set as the picker sees it: its name and its members' keys
/// (as `everyday::library::norm` makes them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickSet {
    pub name: String,
    pub members: HashSet<String>,
}

fn norm(key: &str) -> String {
    crate::everyday::library::norm(key)
}

/// Where a change goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    All,
    Screen(usize),
}

/// What the dial's keys do in the picker (the keyboard has letters for them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Favourite,
    Shuffle,
    Target,
    Source,
    Sort,
}

/// One line of a card's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    SetAll,
    SetOn(usize),
    /// Mark it a favourite (true) or not.
    Favourite(bool),
    /// Tick it for the wallpaper changing on its own (true), or not.
    Tick(bool),
    ShowInFolder,
    /// Add it to the set at this place in the list (true), or take it out.
    AddTo(u8, bool),
    /// Never show it again (true), or show it again.
    Hide(bool),
    /// Choose a folder of wallpapers.
    Folder,
}

/// The This wallpaper page (E), open over a card: what that one wallpaper
/// keeps of its own, and what can be done to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The item it is for.
    pub item: usize,
    /// The highlighted row.
    pub at: usize,
    /// Its own transition and fit (none: the usual), as kept.
    pub transition: Option<Effect>,
    pub fit: Option<Fit>,
    /// It has a cutout of its subject.
    pub cutout: bool,
}

/// The page's rows, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Transition,
    Fit,
    Cutout,
    Desk,
    Favourite,
    /// Ticked for the wallpaper changing on its own.
    Rotation,
    Never,
}

impl Row {
    pub const ALL: [Row; 7] = [Row::Transition, Row::Fit, Row::Cutout, Row::Desk, Row::Favourite, Row::Rotation, Row::Never];
}

/// The fits a page goes round, after the usual one.
pub const FITS: [Fit; 6] = [Fit::Fill, Fit::Fit, Fit::Stretch, Fit::Tile, Fit::Centre, Fit::Span];

/// A card's menu, open.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    /// The item it is for.
    pub item: usize,
    pub entries: Vec<Entry>,
    /// The highlighted entry.
    pub at: usize,
}

/// What a preview plays in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Full screen, over the picker.
    Full,
    /// Inside the card of this item.
    Mini(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// Dial detents (+ clockwise).
    Turn(i32),
    /// Detents turned with the knob held down.
    HeldTurn(i32),
    /// The knob pressed (it reports on release).
    Press,
    /// The dial's menu key went down, and came up.
    MenuDown,
    MenuUp,
    Key { vk: u16, ctrl: bool, shift: bool },
    KeyUp { vk: u16 },
    Char(char),
    /// Wheel notches (+ down/away).
    Wheel(i32),
    /// A card (by item) clicked.
    Click { index: usize, double: bool },
    /// A row of the This wallpaper page clicked.
    PageRow(usize),
    /// A right click, on a card or not.
    RightClick(Option<usize>),
    /// The pointer is over this card (by item), or none.
    Hover(Option<usize>),
    Button(Button),
    /// A menu line clicked.
    MenuPick(usize),
    /// A click away from an open menu.
    MenuAway,
    /// A screen in the screens map clicked.
    Aim(Target),
    /// A card dragged onto a screen.
    Drop { index: usize, screen: usize },
    /// Win+W again, held: so many cards on, round the ends.
    Walk(i32),
    /// Win let go: the focus is chosen.
    Choose,
    /// Time passes.
    Tick,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Set { path: String, target: Target, transition: Option<Effect> },
    Preview { path: String, transition: Option<Effect>, kind: Kind },
    PreviewEnd,
    Close,
    /// After a set by Enter, the knob or a double click: the picker closes.
    Leave,
    /// The transition chosen for the next change (none: the usual one).
    Transition(Option<Effect>),
    Target(Target),
    Favourite { path: String, on: bool },
    /// Ticked for the wallpaper changing on its own, or not.
    Tick { path: String, on: bool },
    ShowInFolder { path: String },
    /// Hidden (never again) or shown again.
    Hide { path: String, on: bool },
    /// Added to the set named, or taken out.
    AddTo { path: String, set: String, add: bool },
    /// A cutout of its subject chosen for this picture (U), or forgotten (Delete).
    Cutout { path: String, choose: bool },
    /// Choose a folder of wallpapers.
    Folder,
    /// Hidden ones are shown, or not.
    ShowHidden(bool),
    Source(Source),
    Sort(Sort),
    /// The next style (S: +1, Shift+S: -1).
    Style(i32),
    /// Show the keys again (`?`).
    Keys,
    /// The This wallpaper page opened for this picture: what it keeps is
    /// to be read into it ([`Pick::fill_page`]).
    PageOpened { path: String },
    /// What this picture keeps of its own changed.
    Own { path: String, transition: Option<Effect>, fit: Option<Fit> },
    /// Edit the desk's widgets on this picture (after it's set).
    EditDesk { path: String },
}

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_DELETE: u16 = 0x2E;
const VK_INSERT: u16 = 0x2D;
const VK_APPS: u16 = 0x5D;
const VK_F2: u16 = 0x71;
const VK_F10: u16 = 0x79;

/// Sets a card's menu offers to add to.
pub const MENU_SETS: usize = 6;
/// Cards a page moves.
pub const PAGE: usize = 8;
/// Detents a second past which the dial skims.
#[cfg(test)]
pub const SKIM_RATE: f64 = 8.0;
/// How long the menu key is held before the preview plays.
pub const HOLD: f64 = 0.35;
/// How long the focus rests at an end before a step past it goes round.
const WRAP_REST: f64 = 0.4;
/// How long the pointer rests on a card before its small preview plays.
pub const HOVER: f64 = 0.6;
/// How long the transition's name shows after it changes.
pub const CHIP: f64 = 1.5;

#[derive(Clone, Debug)]
pub struct Pick {
    items: Vec<Item>,
    /// The items the source and the search let through, in order, by index.
    shown: Vec<usize>,
    /// Which of `shown` has the focus.
    focus: usize,
    /// A picture was set and the picker leaves: nothing more is taken.
    left: bool,
    /// Choosing closes the picker (`close_after_choosing`, skwd-wall's
    /// `closeOnSelection`); else it stays open.
    close_after: bool,
    query: String,
    /// A search was begun with `/`: letters type, though the line is empty.
    typing: bool,
    /// The character of the key just used as a command, which must not
    /// reach the search.
    eat: Option<char>,
    target: Target,
    screens: usize,
    /// Transitions to cycle through (built ones), and the one chosen.
    transitions: Vec<Effect>,
    transition: Option<Effect>,
    /// When the transition last changed, for its chip.
    chip_from: Option<f64>,
    favourites: HashSet<String>,
    /// Ticked for the wallpaper changing on its own, by `norm` key.
    ticked: HashSet<String>,
    /// The wallpaper sets; the hidden ones' keys, and whether they show.
    sets: Vec<PickSet>,
    hidden: HashSet<String>,
    show_hidden: bool,
    sources: Vec<Source>,
    source: Source,
    sort: Sort,
    /// When recent detents came, for skimming.
    turns: VecDeque<f64>,
    previewing: Option<Kind>,
    /// The menu key is down, since then.
    menu_key: Option<f64>,
    /// The card under the pointer, since then.
    hover: Option<(usize, f64)>,
    menu: Option<Menu>,
    page: Option<Page>,
    now: f64,
    seed: u64,
    /// Moved, typed, tabbed or set since it opened: from then on a new list
    /// keeps the card in focus; until then it goes to the wallpaper in use.
    touched: bool,
    /// When a step last brought the focus to an end (a step past it then
    /// waits a moment before going round, so a fast turn stops there).
    reached_end: f64,
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\0').eq_ignore_ascii_case(b.trim_end_matches('\0'))
}

/// Hue (degrees), saturation and lightness of 0xRRGGBB.
fn hsl(rgb: u32) -> (f32, f32, f32) {
    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
    let b = (rgb & 0xFF) as f32 / 255.0;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s, l)
}

/// Whether a colour answers a `#word` filter; None for a word it doesn't know.
pub fn colour_matches(word: &str, rgb: u32) -> Option<bool> {
    let (h, s, l) = hsl(rgb);
    let hue = |lo: f32, hi: f32| s >= 0.2 && l > 0.08 && l < 0.92 && if lo <= hi { h >= lo && h < hi } else { h >= lo || h < hi };
    Some(match word {
        "red" => hue(345.0, 15.0),
        "orange" => hue(15.0, 45.0),
        "yellow" => hue(45.0, 70.0),
        "green" => hue(70.0, 165.0),
        "teal" | "cyan" => hue(165.0, 200.0),
        "blue" => hue(200.0, 255.0),
        "purple" | "violet" => hue(255.0, 300.0),
        "pink" => hue(300.0, 345.0),
        "warm" => hue(330.0, 70.0),
        "cool" => hue(150.0, 290.0),
        "dark" => l < 0.3,
        "light" | "bright" => l > 0.65,
        "grey" | "gray" | "mono" => s < 0.2,
        _ => return None,
    })
}

/// Where a colour stands in the Colour sort: colours by hue (red first),
/// then greys from dark to light, then pictures whose colour isn't known.
pub fn colour_rank(rgb: Option<u32>) -> (u8, u32) {
    match rgb.map(hsl) {
        Some((h, s, l)) if s >= 0.2 && l > 0.08 && l < 0.92 => {
            // Red's hue wraps: 345° and up sorts with 0°.
            let h = if h >= 345.0 { h - 360.0 } else { h };
            (0, ((h + 15.0) * 100.0) as u32)
        }
        Some((_, _, l)) => (1, (l * 10_000.0) as u32),
        None => (2, 0),
    }
}

/// The character a letter or digit key types (the number pad's digits too).
fn key_char(vk: u16) -> Option<char> {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(u32::from(vk)),
        0x60..=0x69 => char::from_u32(u32::from(vk - 0x60 + 0x30)),
        _ => None,
    }
}

fn digit(vk: u16) -> Option<usize> {
    match vk {
        0x31..=0x39 => Some(usize::from(vk - 0x31)),
        // The number pad's 1 to 9.
        0x61..=0x69 => Some(usize::from(vk - 0x61)),
        _ => None,
    }
}

impl Pick {
    pub fn new(items: Vec<Item>, current: Option<&str>, screens: usize, transitions: Vec<Effect>, favourites: HashSet<String>) -> Self {
        let mut p = Self {
            items,
            shown: Vec::new(),
            focus: 0,
            left: false,
            close_after: false,
            query: String::new(),
            typing: false,
            eat: None,
            target: Target::All,
            screens: screens.max(1),
            transitions,
            transition: None,
            chip_from: None,
            favourites,
            ticked: HashSet::new(),
            sets: Vec::new(),
            hidden: HashSet::new(),
            show_hidden: false,
            sources: Vec::new(),
            source: Source::All,
            sort: Sort::Name,
            turns: VecDeque::new(),
            previewing: None,
            menu_key: None,
            hover: None,
            menu: None,
            page: None,
            now: 0.0,
            reached_end: f64::NEG_INFINITY,
            seed: 0x9E37_79B9,
            touched: false,
        };
        p.find_sources();
        // One list, on the picture in use.
        p.refilter_to(current.map(str::to_string));
        p
    }

    /// The same picker, closing once a picture is chosen, or not.
    pub fn closing_after(mut self, on: bool) -> Self {
        self.close_after = on;
        self
    }

    /// The same pictures, sets and hidden ones, opened afresh on the
    /// wallpaper in use (`engine`: Wallpaper Engine runs, so its items can
    /// still be chosen).
    pub fn again(&self, current: Option<&str>, engine: bool, screens: usize, transitions: Vec<Effect>, favourites: HashSet<String>) -> Self {
        let items = self.items.iter().filter(|i| engine || i.source != Source::Engine).cloned().collect();
        let mut p = Self::new(items, current, screens, transitions, favourites).with_sets(self.sets.clone(), self.hidden.clone(), current);
        p.ticked = self.ticked.clone();
        p
    }

    /// The same picker with a new list (as it arrives), keeping what was
    /// chosen. The lists come in parts, the folders' before the other
    /// apps': until you touch it, each goes to the wallpaper in use.
    pub fn with_items(&self, items: Vec<Item>, current: Option<&str>) -> Self {
        let keep = self.focused().map(|i| i.path.clone()).or_else(|| current.map(str::to_string));
        let mut p = Self { items, ..self.clone() };
        p.find_sources();
        if !p.sources.contains(&p.source) {
            p.source = Source::All;
        }
        p.refilter_to(keep);
        p.go_to_the_one_in_use(current);
        p
    }

    /// Untouched, the focus is on the wallpaper in use, when it's shown.
    fn go_to_the_one_in_use(&mut self, current: Option<&str>) {
        if !self.touched
            && let Some(at) = current.and_then(|c| self.shown.iter().position(|&i| same(&self.items[i].path, c)))
        {
            self.focus = at;
        }
    }

    /// The same picker with the wallpaper sets and the hidden ones known.
    pub fn with_sets(&self, sets: Vec<PickSet>, hidden: HashSet<String>, current: Option<&str>) -> Self {
        let keep = self.focused().map(|i| i.path.clone());
        let mut p = Self { sets, hidden, ..self.clone() };
        p.find_sources();
        if !p.sources.contains(&p.source) {
            p.source = Source::All;
        }
        p.refilter_to(keep);
        p.go_to_the_one_in_use(current);
        p
    }

    fn find_sources(&mut self) {
        // Tab goes round them: all, then each source on its own (the
        // folders only when there's more than them).
        let extras: Vec<Source> = [Source::Online, Source::Engine, Source::Lively].into_iter().filter(|&x| self.items.iter().any(|i| i.source == x)).collect();
        let mut s = vec![Source::All];
        if !extras.is_empty() {
            s.push(Source::Folders);
        }
        s.push(Source::Favourites);
        s.extend(extras);
        s.extend((0..self.sets.len().min(256)).map(|i| Source::Set(i as u8)));
        self.sources = s;
    }

    /// The source's name: a set's own.
    pub fn source_name(&self) -> String {
        match self.source {
            Source::Set(i) => self.sets.get(usize::from(i)).map_or_else(|| "Set".to_string(), |s| s.name.clone()),
            s => s.name().to_string(),
        }
    }

    pub fn sets(&self) -> &[PickSet] {
        &self.sets
    }

    pub fn is_hidden(&self, path: &str) -> bool {
        !self.hidden.is_empty() && self.hidden.contains(&norm(path))
    }

    fn in_set(&self, set: u8, path: &str) -> bool {
        self.sets.get(usize::from(set)).is_some_and(|s| s.members.contains(&norm(path)))
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The items shown, in order.
    pub fn shown(&self) -> &[usize] {
        &self.shown
    }

    /// The focus among `shown`.
    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn focused(&self) -> Option<&Item> {
        self.shown.get(self.focus).map(|&i| &self.items[i])
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Whether keys type into the search line.
    pub fn typing(&self) -> bool {
        self.typing || !self.query.is_empty()
    }

    pub fn transition(&self) -> Option<Effect> {
        self.transition
    }

    /// How much the transition's chip shows, 0 to 1.
    #[cfg(test)]
    pub fn chip(&self, now: f64) -> f32 {
        self.chip_from.map_or(0.0, |at| {
            let t = now - at;
            if t < 0.0 || t > CHIP { 0.0 } else { (((CHIP - t) / 0.25).min(1.0)) as f32 }
        })
    }

    pub fn target(&self) -> Target {
        self.target
    }

    #[cfg(test)]
    pub fn source(&self) -> Source {
        self.source
    }

    #[cfg(test)]
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    #[cfg(test)]
    pub fn sort(&self) -> Sort {
        self.sort
    }

    pub fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref()
    }

    /// What the page's picture keeps, read by the app's side.
    pub fn fill_page(&mut self, transition: Option<Effect>, fit: Option<Fit>, cutout: bool) {
        if let Some(p) = self.page.as_mut() {
            (p.transition, p.fit, p.cutout) = (transition, fit, cutout);
        }
    }

    /// A cutout chosen or forgotten for the page's picture.
    pub fn page_cutout(&mut self, path: &str, on: bool) {
        if let Some(p) = self.page.as_mut().filter(|p| self.items.get(p.item).is_some_and(|i| same(&i.path, path))) {
            p.cutout = on;
        }
    }

    fn open_page(&mut self) -> Vec<Said> {
        let Some(item) = self.shown.get(self.focus).copied() else { return Vec::new() };
        self.menu = None;
        let mut out = self.end_preview();
        self.page = Some(Page { item, at: 0, transition: None, fit: None, cutout: false });
        out.push(Said::PageOpened { path: self.items[item].path.clone() });
        out
    }

    fn page_move(&mut self, by: i64) {
        if let Some(p) = self.page.as_mut() {
            p.at = (p.at as i64 + by).clamp(0, Row::ALL.len() as i64 - 1) as usize;
        }
    }

    /// The highlighted row's value turned (left, right, or a press).
    fn page_turn(&mut self, row: Row, by: i32) -> Vec<Said> {
        let Some(p) = self.page.as_mut() else { return Vec::new() };
        let Some(path) = self.items.get(p.item).map(|i| i.path.clone()) else { return Vec::new() };
        match row {
            Row::Transition if !self.transitions.is_empty() => {
                // None (the usual one) is one more place round.
                let n = self.transitions.len() as i32 + 1;
                let at = p.transition.and_then(|t| self.transitions.iter().position(|x| *x == t)).map_or(0, |i| i as i32 + 1);
                let next = (at + by).rem_euclid(n);
                p.transition = (next > 0).then(|| self.transitions[(next - 1) as usize]);
            }
            Row::Fit => {
                let n = FITS.len() as i32 + 1;
                let at = p.fit.and_then(|f| FITS.iter().position(|x| *x == f)).map_or(0, |i| i as i32 + 1);
                let next = (at + by).rem_euclid(n);
                p.fit = (next > 0).then(|| FITS[(next - 1) as usize]);
            }
            _ => return Vec::new(),
        }
        vec![Said::Own { path, transition: p.transition, fit: p.fit }]
    }

    /// The highlighted row done (Enter, a press, a click).
    fn page_do(&mut self, row: Row) -> Vec<Said> {
        let Some(item) = self.page.as_ref().map(|p| p.item) else { return Vec::new() };
        let Some(path) = self.items.get(item).map(|i| i.path.clone()) else { return Vec::new() };
        match row {
            Row::Transition | Row::Fit => self.page_turn(row, 1),
            Row::Cutout => vec![Said::Cutout { path, choose: true }],
            Row::Desk => {
                // Set first: the widgets' layout belongs to the picture shown.
                self.page = None;
                let mut out = self.set_item(item, self.target);
                out.push(Said::EditDesk { path });
                out
            }
            Row::Favourite => self.button(Button::Favourite),
            Row::Rotation => self.tick_item(item),
            Row::Never => {
                self.page = None;
                let on = !self.is_hidden(&path);
                self.hide(item, on)
            }
        }
    }

    /// The page's own keys; true when it took the key.
    fn page_key(&mut self, vk: u16, shift: bool) -> Option<Vec<Said>> {
        let at = self.page.as_ref()?.at;
        let row = Row::ALL[at.min(Row::ALL.len() - 1)];
        self.eat = key_char(vk);
        Some(match vk {
            VK_UP => {
                self.page_move(-1);
                Vec::new()
            }
            VK_DOWN => {
                self.page_move(1);
                Vec::new()
            }
            VK_LEFT => self.page_turn(row, -1),
            VK_RIGHT => self.page_turn(row, 1),
            VK_RETURN | VK_SPACE => self.page_do(row),
            VK_ESCAPE | VK_BACK | 0x45 => {
                self.page = None;
                Vec::new()
            }
            0x54 => self.page_turn(Row::Transition, if shift { -1 } else { 1 }),
            0x55 => self.page_do(Row::Cutout),
            VK_DELETE => {
                let path = self.items.get(self.page.as_ref()?.item)?.path.clone();
                vec![Said::Cutout { path, choose: false }]
            }
            0x4C => self.page_do(Row::Desk),
            0x46 => self.page_do(Row::Favourite),
            0x43 | VK_INSERT => self.page_do(Row::Rotation),
            0x4E => self.page_do(Row::Never),
            // Screens (1–9, A) as on the cards.
            0x41 => self.aim(Target::All),
            _ if digit(vk).is_some() => digit(vk).map(|s| self.aim(Target::Screen(s))).unwrap_or_default(),
            _ => {
                self.eat = None;
                Vec::new()
            }
        })
    }

    #[cfg(test)]
    pub fn previewing(&self) -> Option<Kind> {
        self.previewing
    }

    pub fn is_ticked(&self, path: &str) -> bool {
        self.ticked.contains(&norm(path))
    }

    /// The wallpapers ticked, as the everyday thread keeps them.
    pub fn set_ticked(&mut self, ticked: HashSet<String>) {
        self.ticked = ticked;
    }

    fn tick_item(&mut self, item: usize) -> Vec<Said> {
        let Some(path) = self.items.get(item).map(|i| i.path.clone()) else { return Vec::new() };
        let on = self.ticked.insert(norm(&path));
        if !on {
            self.ticked.remove(&norm(&path));
        }
        vec![Said::Tick { path, on }]
    }

    pub fn is_favourite(&self, path: &str) -> bool {
        self.favourites.iter().any(|f| same(f, path))
    }

    /// A picture's key colour came in (for the colour filters and sort).
    pub fn coloured(&mut self, path: &str, rgb: u32) {
        let mut changed = false;
        for i in self.items.iter_mut().filter(|i| same(&i.path, path) || i.thumb.as_deref().is_some_and(|t| same(t, path))) {
            changed |= i.colour != Some(rgb);
            i.colour = Some(rgb);
        }
        if changed && (self.query.starts_with('#') || self.sort == Sort::Colour) {
            self.refilter();
        }
    }

    /// When something timed is next due (a held key's preview, a resting
    /// pointer's, the transition's name going), so the picker can wake for
    /// it with nothing else happening.
    pub fn next_tick(&self) -> Option<f64> {
        let mut due: Vec<f64> = Vec::new();
        if let Some(at) = self.menu_key
            && self.previewing != Some(Kind::Full)
            && self.menu.is_none()
        {
            due.push(at + HOLD);
        }
        if let Some((_, since)) = self.hover
            && self.previewing.is_none()
            && self.menu.is_none()
            && self.menu_key.is_none()
        {
            due.push(since + HOVER);
        }
        if let Some(at) = self.chip_from
            && self.now <= at + CHIP
        {
            due.push(at + CHIP);
        }
        due.into_iter().reduce(f64::min)
    }

    /// How fast the dial runs: 0 at a walk, 1 at a skim.
    #[cfg(test)]
    pub fn skim(&self, now: f64) -> f32 {
        let recent = self.turns.iter().filter(|t| (0.0..0.5).contains(&(now - **t))).count() as f64 / 0.5;
        ((recent - SKIM_RATE) / SKIM_RATE).clamp(0.0, 1.0) as f32
    }

    fn step(&mut self, by: i64) -> Vec<Said> {
        if self.shown.is_empty() {
            return Vec::new();
        }
        let last = self.shown.len() as i64 - 1;
        let raw = self.focus as i64 + by;
        // One step past an end goes round, once the focus has rested there;
        // more at once, or straight after arriving, stops at the end.
        let rested = self.now - self.reached_end >= WRAP_REST;
        let to = match raw {
            r if r < 0 && by == -1 && self.focus == 0 && rested => last,
            r if r > last && by == 1 && self.focus as i64 == last && rested => 0,
            r => r.clamp(0, last),
        } as usize;
        self.move_to(to)
    }

    /// The focus moves: a preview of what it was on ends.
    fn move_to(&mut self, to: usize) -> Vec<Said> {
        if to == self.focus {
            return Vec::new();
        }
        if to == 0 || to + 1 == self.shown.len() {
            self.reached_end = self.now;
        }
        self.focus = to;
        self.end_preview()
    }

    fn set_item(&mut self, item: usize, target: Target) -> Vec<Said> {
        let Some(it) = self.items.get(item) else { return Vec::new() };
        let path = it.path.clone();
        let mut out = self.end_preview();
        out.push(Said::Set { path, target, transition: self.transition });
        out
    }

    fn set(&mut self) -> Vec<Said> {
        match self.shown.get(self.focus).copied() {
            Some(i) => self.set_item(i, self.target),
            None => Vec::new(),
        }
    }

    /// So many on, round the ends however quick.
    fn walk(&mut self, by: i32) -> Vec<Said> {
        if self.shown.is_empty() || self.menu.is_some() || self.page.is_some() {
            return Vec::new();
        }
        let n = self.shown.len() as i64;
        self.move_to((self.focus as i64 + i64::from(by)).rem_euclid(n) as usize)
    }

    /// Enter, the knob or a double click: the focus is set.
    fn choose(&mut self) -> Vec<Said> {
        let out = self.set();
        self.leaving(out)
    }

    /// A picture was chosen. With `close_after_choosing` the picker leaves,
    /// taking nothing more (a second press can't set again); else it stays
    /// open. A card dropped on a screen never closes it: the next one may
    /// be for another screen.
    fn leaving(&mut self, mut out: Vec<Said>) -> Vec<Said> {
        if self.close_after && out.iter().any(|s| matches!(s, Said::Set { .. })) {
            out.push(Said::Leave);
            self.left = true;
        }
        out
    }

    fn preview(&mut self, kind: Kind) -> Vec<Said> {
        let item = match kind {
            Kind::Full => self.shown.get(self.focus).copied(),
            Kind::Mini(i) => Some(i),
        };
        let Some(path) = item.and_then(|i| self.items.get(i)).map(|i| i.picture().to_string()) else { return Vec::new() };
        self.previewing = Some(kind);
        vec![Said::Preview { path, transition: self.transition, kind }]
    }

    fn end_preview(&mut self) -> Vec<Said> {
        if self.previewing.take().is_some() { vec![Said::PreviewEnd] } else { Vec::new() }
    }

    fn cycle_transition(&mut self, by: i32) -> Vec<Said> {
        if self.transitions.is_empty() {
            return Vec::new();
        }
        // None (the usual one) is one more place round the cycle.
        let n = self.transitions.len() as i32 + 1;
        let at = self.transition.and_then(|t| self.transitions.iter().position(|x| *x == t)).map_or(0, |i| i as i32 + 1);
        let next = (at + by).rem_euclid(n);
        self.transition = if next == 0 { None } else { Some(self.transitions[(next - 1) as usize]) };
        self.chip_from = Some(self.now);
        let mut out = vec![Said::Transition(self.transition)];
        // What plays shows the new one: a full preview goes on with it, and
        // otherwise the focused card plays it small.
        let kind = match self.previewing {
            Some(Kind::Full) => Kind::Full,
            _ => match self.shown.get(self.focus) {
                Some(&i) => Kind::Mini(i),
                None => return out,
            },
        };
        self.menu = None;
        out.extend(self.preview(kind));
        out
    }

    fn aim(&mut self, target: Target) -> Vec<Said> {
        let target = match target {
            Target::Screen(s) if s >= self.screens => return Vec::new(),
            t => t,
        };
        self.target = target;
        vec![Said::Target(target)]
    }

    fn cycle_target(&mut self, by: i32) -> Vec<Said> {
        if self.screens < 2 {
            return Vec::new();
        }
        let n = self.screens as i32 + 1;
        let at = match self.target {
            Target::All => 0,
            Target::Screen(s) => s as i32 + 1,
        };
        let next = (at + by).rem_euclid(n);
        self.aim(if next == 0 { Target::All } else { Target::Screen((next - 1) as usize) })
    }

    fn cycle_source(&mut self, by: i32) -> Vec<Said> {
        let n = self.sources.len() as i32;
        let at = self.sources.iter().position(|s| *s == self.source).unwrap_or(0) as i32;
        self.source = self.sources[(at + by).rem_euclid(n) as usize];
        let mut out = self.end_preview();
        self.refilter();
        out.push(Said::Source(self.source));
        out
    }

    fn cycle_sort(&mut self) -> Vec<Said> {
        self.sort = self.sort.next(1);
        if self.sort == Sort::Random {
            self.shake();
        }
        self.refilter();
        vec![Said::Sort(self.sort)]
    }

    fn shake(&mut self) -> u64 {
        // xorshift: plenty for a jump or a deal.
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    fn shuffle(&mut self) -> Vec<Said> {
        if self.shown.len() < 2 {
            return Vec::new();
        }
        let mut to = (self.shake() % self.shown.len() as u64) as usize;
        if to == self.focus {
            to = (to + 1) % self.shown.len();
        }
        self.move_to(to)
    }

    fn favourite(&mut self, item: usize) -> Vec<Said> {
        let Some(path) = self.items.get(item).map(|i| i.path.clone()) else { return Vec::new() };
        let on = !self.is_favourite(&path);
        if on {
            self.favourites.insert(path.clone());
        } else {
            self.favourites.retain(|f| !same(f, &path));
        }
        if self.source == Source::Favourites {
            self.refilter();
        }
        vec![Said::Favourite { path, on }]
    }

    fn button(&mut self, b: Button) -> Vec<Said> {
        self.menu = None;
        match b {
            Button::Favourite => match self.shown.get(self.focus).copied() {
                Some(i) => self.favourite(i),
                None => Vec::new(),
            },
            Button::Shuffle => self.shuffle(),
            Button::Target => self.cycle_target(1),
            Button::Source => self.cycle_source(1),
            Button::Sort => self.cycle_sort(),
        }
    }

    fn open_menu(&mut self, item: usize) -> Vec<Said> {
        let Some(it) = self.items.get(item) else { return Vec::new() };
        let mut entries = vec![Entry::SetAll];
        if self.screens > 1 {
            entries.extend((0..self.screens).map(Entry::SetOn));
        }
        entries.push(Entry::Favourite(!self.is_favourite(&it.path)));
        entries.push(Entry::Tick(!self.is_ticked(&it.path)));
        // The first few sets (a long list would run off the screen).
        for s in 0..self.sets.len().min(MENU_SETS) as u8 {
            entries.push(Entry::AddTo(s, !self.in_set(s, &it.path)));
        }
        entries.push(Entry::Hide(!self.is_hidden(&it.path)));
        if !it.source.live() {
            entries.push(Entry::ShowInFolder);
        }
        entries.push(Entry::Folder);
        let mut out = self.end_preview();
        if let Some(at) = self.shown.iter().position(|&i| i == item) {
            self.focus = at;
        }
        self.menu = Some(Menu { item, entries, at: 0 });
        out.extend(Vec::new());
        out
    }

    fn menu_choose(&mut self, at: usize) -> Vec<Said> {
        let Some(menu) = self.menu.take() else { return Vec::new() };
        let Some(entry) = menu.entries.get(at).copied() else { return Vec::new() };
        match entry {
            Entry::SetAll => {
                let out = self.set_item(menu.item, Target::All);
                self.leaving(out)
            }
            Entry::SetOn(s) => {
                let out = self.set_item(menu.item, Target::Screen(s));
                self.leaving(out)
            }
            Entry::Favourite(_) => self.favourite(menu.item),
            Entry::Tick(_) => self.tick_item(menu.item),
            Entry::ShowInFolder => self.items.get(menu.item).map(|i| vec![Said::ShowInFolder { path: i.path.clone() }]).unwrap_or_default(),
            Entry::AddTo(s, add) => {
                let Some(path) = self.items.get(menu.item).map(|i| i.path.clone()) else { return Vec::new() };
                let Some(set) = self.sets.get_mut(usize::from(s)) else { return Vec::new() };
                if add {
                    set.members.insert(norm(&path));
                } else {
                    set.members.remove(&norm(&path));
                }
                let name = set.name.clone();
                self.refilter();
                vec![Said::AddTo { path, set: name, add }]
            }
            Entry::Hide(on) => self.hide(menu.item, on),
            Entry::Folder => vec![Said::Folder],
        }
    }

    /// Never shows `item` again (`on`), or shows it again.
    fn hide(&mut self, item: usize, on: bool) -> Vec<Said> {
        let Some(path) = self.items.get(item).map(|i| i.path.clone()) else { return Vec::new() };
        if on {
            self.hidden.insert(norm(&path));
        } else {
            self.hidden.remove(&norm(&path));
        }
        // A card hidden away: the focus stays where it stood.
        let at = self.focus;
        self.refilter();
        if !self.focused().is_some_and(|i| same(&i.path, &path)) {
            self.focus = at.min(self.shown.len().saturating_sub(1));
        }
        vec![Said::Hide { path, on }]
    }

    fn menu_move(&mut self, by: i64) {
        if let Some(m) = self.menu.as_mut() {
            let last = m.entries.len().saturating_sub(1) as i64;
            m.at = (m.at as i64 + by).clamp(0, last) as usize;
        }
    }

    fn refilter(&mut self) {
        let keep = self.focused().map(|i| i.path.clone());
        self.refilter_to(keep);
    }

    fn refilter_to(&mut self, keep: Option<String>) {
        let q = self.query.trim().to_lowercase();
        let source = self.source;
        let mut shown: Vec<usize> = (0..self.items.len())
            .filter(|&i| {
                let it = &self.items[i];
                if !self.show_hidden && self.is_hidden(&it.path) {
                    return false;
                }
                let from_here = match source {
                    Source::All => true,
                    Source::Favourites => self.is_favourite(&it.path),
                    Source::Set(s) => self.in_set(s, &it.path),
                    s => it.source == s,
                };
                if !from_here {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                if let Some(word) = q.strip_prefix('#') {
                    if word == "fav" || word == "favourite" || word == "favorite" {
                        return self.is_favourite(&it.path);
                    }
                    return match it.colour.map(|c| colour_matches(word, c)) {
                        Some(Some(yes)) => yes,
                        // An unknown word or a colour not in yet: kept.
                        _ => true,
                    };
                }
                q.split_whitespace().all(|w| it.name.to_lowercase().contains(w) || it.folder.to_lowercase().contains(w))
            })
            .collect();
        let items = &self.items;
        match self.sort {
            Sort::Name => shown.sort_by_cached_key(|&i| (items[i].name.to_lowercase(), items[i].folder.to_lowercase())),
            Sort::Date => shown.sort_by_key(|&i| std::cmp::Reverse(items[i].modified)),
            Sort::Colour => shown.sort_by_cached_key(|&i| (colour_rank(items[i].colour), items[i].name.to_lowercase())),
            Sort::Random => {
                let seed = self.seed;
                shown.sort_by_cached_key(|&i| {
                    // A stable deal for this seed: the same picture keeps its place.
                    let mut h = seed ^ 0xA076_1D64_78BD_642F;
                    for b in items[i].path.bytes() {
                        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3);
                    }
                    h
                });
            }
        }
        self.shown = shown;
        self.focus = keep.and_then(|k| self.shown.iter().position(|&i| same(&self.items[i].path, &k))).unwrap_or(0);
    }

    /// A hover held long enough plays its small preview; a held menu key
    /// plays the full one.
    fn tick(&mut self) -> Vec<Said> {
        if let Some(at) = self.menu_key
            && self.now - at >= HOLD
            && self.previewing != Some(Kind::Full)
            && self.menu.is_none()
        {
            return self.preview(Kind::Full);
        }
        if let Some((item, since)) = self.hover
            && self.now - since >= HOVER
            && self.previewing.is_none()
            && self.menu.is_none()
            && self.menu_key.is_none()
        {
            return self.preview(Kind::Mini(item));
        }
        Vec::new()
    }

    pub fn input(&mut self, input: Input, now: f64) -> Vec<Said> {
        // What a new list must not move under you.
        let at = |p: &Self| (p.shown.get(p.focus).copied(), p.query.clone(), p.typing, p.source, p.menu.is_some(), p.page.is_some(), p.previewing);
        let before = (!self.touched).then(|| at(self));
        let said = self.take(input, now);
        if before.is_some_and(|b| b != at(self)) || said.iter().any(|s| matches!(s, Said::Set { .. })) {
            self.touched = true;
        }
        said
    }

    fn take(&mut self, input: Input, now: f64) -> Vec<Said> {
        self.now = self.now.max(now);
        if self.left {
            return Vec::new();
        }
        match input {
            Input::Walk(by) => self.walk(by),
            Input::Choose => self.choose(),
            Input::Turn(n) => {
                if self.menu.is_some() {
                    self.menu_move(i64::from(n));
                    return Vec::new();
                }
                if self.page.is_some() {
                    self.page_move(i64::from(n));
                    return Vec::new();
                }
                for _ in 0..n.unsigned_abs() {
                    self.turns.push_back(now);
                }
                while self.turns.len() > 64 {
                    self.turns.pop_front();
                }
                self.step(i64::from(n))
            }
            Input::HeldTurn(n) => self.cycle_transition(n.signum()),
            Input::Press => match (self.menu.as_ref().map(|m| m.at), self.page.as_ref().map(|p| p.at)) {
                (Some(at), _) => self.menu_choose(at),
                (None, Some(at)) => self.page_do(Row::ALL[at.min(Row::ALL.len() - 1)]),
                (None, None) => self.choose(),
            },
            Input::MenuDown => {
                if self.menu_key.is_none() {
                    self.menu_key = Some(now);
                }
                Vec::new()
            }
            Input::MenuUp => {
                let Some(at) = self.menu_key.take() else { return Vec::new() };
                if self.previewing == Some(Kind::Full) {
                    return self.end_preview();
                }
                if now - at < HOLD {
                    // A tap: away from the page, or the card's menu, or away again.
                    if self.page.take().is_some() {
                        return Vec::new();
                    }
                    if self.menu.take().is_some() {
                        return Vec::new();
                    }
                    if let Some(i) = self.shown.get(self.focus).copied() {
                        return self.open_menu(i);
                    }
                }
                Vec::new()
            }
            Input::Wheel(n) => {
                if self.menu.is_some() {
                    self.menu_move(i64::from(n));
                    return Vec::new();
                }
                if self.page.is_some() {
                    self.page_move(i64::from(n));
                    return Vec::new();
                }
                self.step(i64::from(n))
            }
            Input::PageRow(row) => {
                let Some(r) = Row::ALL.get(row).copied() else { return Vec::new() };
                if let Some(p) = self.page.as_mut() {
                    p.at = row;
                }
                self.page_do(r)
            }
            Input::Click { index, double } => {
                self.menu = None;
                self.page = None;
                match self.shown.iter().position(|&i| i == index) {
                    Some(at) => {
                        let mut out = self.move_to(at);
                        if double {
                            out.extend(self.choose());
                        }
                        out
                    }
                    None => Vec::new(),
                }
            }
            Input::RightClick(Some(index)) => self.open_menu(index),
            Input::RightClick(None) | Input::MenuAway => {
                self.menu = None;
                Vec::new()
            }
            Input::MenuPick(at) => self.menu_choose(at),
            Input::Hover(over) => {
                if self.hover.map(|(i, _)| i) == over {
                    return Vec::new();
                }
                self.hover = over.map(|i| (i, now));
                if matches!(self.previewing, Some(Kind::Mini(_))) { self.end_preview() } else { Vec::new() }
            }
            Input::Button(b) => self.button(b),
            Input::Aim(t) => self.aim(t),
            Input::Drop { index, screen } => {
                self.menu = None;
                if screen >= self.screens {
                    return Vec::new();
                }
                if let Some(at) = self.shown.iter().position(|&i| i == index) {
                    self.focus = at;
                }
                self.set_item(index, Target::Screen(screen))
            }
            Input::Key { vk, ctrl, shift } => self.key(vk, ctrl, shift),
            Input::KeyUp { vk } if vk == VK_SPACE && self.previewing == Some(Kind::Full) && self.menu_key.is_none() => self.end_preview(),
            Input::KeyUp { .. } => Vec::new(),
            Input::Char(c) => self.char(c),
            Input::Tick => self.tick(),
        }
    }

    fn char(&mut self, c: char) -> Vec<Said> {
        if self.eat.take().is_some_and(|e| e.eq_ignore_ascii_case(&c)) || c.is_control() {
            return Vec::new();
        }
        if !self.typing() {
            match c {
                ' ' => return Vec::new(),
                '?' => return vec![Said::Keys],
                '/' => {
                    self.typing = true;
                    return Vec::new();
                }
                _ => {}
            }
        }
        self.menu = None;
        self.query.push(c);
        let mut out = self.end_preview();
        self.refilter();
        out.extend(Vec::new());
        out
    }

    fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Vec<Said> {
        // A command letter's own character must not reach the search.
        self.eat = None;
        if self.menu.is_some() {
            match vk {
                VK_UP | VK_LEFT => self.menu_move(-1),
                VK_DOWN | VK_RIGHT => self.menu_move(1),
                VK_RETURN | VK_SPACE => {
                    let at = self.menu.as_ref().map_or(0, |m| m.at);
                    self.eat = (vk == VK_SPACE).then_some(' ');
                    return self.menu_choose(at);
                }
                VK_ESCAPE | VK_APPS => self.menu = None,
                _ => {}
            }
            return Vec::new();
        }
        if let Some(out) = self.page_key(vk, shift) {
            return out;
        }
        let typing = self.typing();
        match vk {
            VK_LEFT | VK_UP => return self.step(-1),
            VK_RIGHT | VK_DOWN => return self.step(1),
            VK_PRIOR => return self.step(-(PAGE as i64)),
            VK_NEXT => return self.step(PAGE as i64),
            VK_HOME => return self.move_to(0),
            VK_END => return self.move_to(self.shown.len().saturating_sub(1)),
            VK_RETURN => return self.choose(),
            VK_SPACE if !typing => {
                return if self.previewing == Some(Kind::Full) { Vec::new() } else { self.preview(Kind::Full) };
            }
            VK_ESCAPE => {
                // Escape stops a full preview; a card playing small under the
                // pointer stops too, but doesn't take the key.
                if self.previewing == Some(Kind::Full) {
                    return self.end_preview();
                }
                let mut out = self.end_preview();
                if !typing {
                    out.push(Said::Close);
                    return out;
                }
                self.query.clear();
                self.typing = false;
                self.refilter();
                return out;
            }
            VK_BACK => {
                if self.query.pop().is_none() {
                    self.typing = false;
                }
                self.refilter();
            }
            VK_TAB => return self.cycle_source(if shift { -1 } else { 1 }),
            VK_F2 => return vec![Said::Folder],
            VK_APPS => return self.shown.get(self.focus).copied().map(|i| self.open_menu(i)).unwrap_or_default(),
            VK_F10 if shift => return self.shown.get(self.focus).copied().map(|i| self.open_menu(i)).unwrap_or_default(),
            0x54 if ctrl => return self.cycle_transition(if shift { -1 } else { 1 }),
            0x44 if ctrl => return self.button(Button::Favourite),
            0x52 if ctrl => return self.shuffle(),
            _ if ctrl => {}
            // The command letters, while the search line is empty.
            0x54 if !typing => {
                self.eat = key_char(vk);
                return self.cycle_transition(if shift { -1 } else { 1 });
            }
            0x46 if !typing => {
                self.eat = key_char(vk);
                return self.button(Button::Favourite);
            }
            0x43 if !typing => {
                self.eat = key_char(vk);
                return self.shown.get(self.focus).copied().map(|i| self.tick_item(i)).unwrap_or_default();
            }
            VK_INSERT if !typing => return self.shown.get(self.focus).copied().map(|i| self.tick_item(i)).unwrap_or_default(),
            0x53 if !typing => {
                self.eat = key_char(vk);
                return vec![Said::Style(if shift { -1 } else { 1 })];
            }
            0x52 if !typing => {
                self.eat = key_char(vk);
                return self.shuffle();
            }
            0x4F if !typing => {
                self.eat = key_char(vk);
                return self.cycle_sort();
            }
            0x41 if !typing => {
                self.eat = key_char(vk);
                return self.aim(Target::All);
            }
            // U chooses a cutout of the focused picture's subject; Delete forgets it.
            0x55 if !typing => {
                self.eat = key_char(vk);
                return self.focused().map(|i| vec![Said::Cutout { path: i.path.clone(), choose: true }]).unwrap_or_default();
            }
            VK_DELETE if !typing => return self.focused().map(|i| vec![Said::Cutout { path: i.path.clone(), choose: false }]).unwrap_or_default(),
            // E: this wallpaper's own page.
            0x45 if !typing => {
                self.eat = key_char(vk);
                return self.open_page();
            }
            0x48 if !typing => {
                self.eat = key_char(vk);
                self.show_hidden = !self.show_hidden;
                self.refilter();
                return vec![Said::ShowHidden(self.show_hidden)];
            }
            _ if !typing && digit(vk).is_some() => {
                self.eat = key_char(vk);
                return digit(vk).map(|s| self.aim(Target::Screen(s))).unwrap_or_default();
            }
            _ => {}
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<Item> {
        [("Sea at dusk", "Coast", 0x2050C0, 5), ("Red dunes", "Desert", 0xC03020, 3), ("Forest", "Woods", 0x208040, 9), ("Night city", "Tokyo", 0x101018, 1), ("Sea fog", "Coast", 0xC8D0D8, 7)]
            .iter()
            .map(|(n, f, c, m)| Item { path: format!("D:\\Pictures\\{n}.jpg"), name: n.to_string(), folder: f.to_string(), colour: Some(*c), modified: *m, source: Source::Folders, thumb: None, plays: None })
            .collect()
    }

    fn names(p: &Pick) -> Vec<&str> {
        p.shown().iter().map(|&i| p.items()[i].name.as_str()).collect()
    }

    fn pick() -> Pick {
        Pick::new(items(), Some("d:\\pictures\\forest.jpg"), 2, vec![Effect::Skwd("fade"), Effect::Skwd("iris")], HashSet::new())
    }

    fn key(vk: u16) -> Input {
        Input::Key { vk, ctrl: false, shift: false }
    }

    fn typed(p: &mut Pick, text: &str) {
        for c in text.chars() {
            p.input(Input::Char(c), 0.0);
        }
    }

    /// A key as Windows sends it: the key, then its character.
    fn letter(p: &mut Pick, c: char) -> Vec<Said> {
        let mut out = p.input(Input::Key { vk: c.to_ascii_uppercase() as u16, ctrl: false, shift: c.is_ascii_uppercase() }, 0.0);
        out.extend(p.input(Input::Char(c), 0.0));
        out
    }

    #[test]
    fn u_and_delete_ask_for_the_focused_pictures_cutout() {
        let mut p = pick();
        let focused = p.focused().map(|i| i.path.clone()).unwrap();
        assert_eq!(p.input(key(0x55), 0.0), vec![Said::Cutout { path: focused.clone(), choose: true }]);
        assert_eq!(p.input(key(VK_DELETE), 0.1), vec![Said::Cutout { path: focused, choose: false }]);
    }

    #[test]
    fn it_opens_on_the_picture_in_use_in_name_order() {
        let p = pick();
        assert_eq!(p.focused().unwrap().name, "Forest");
        assert_eq!(names(&p), vec!["Forest", "Night city", "Red dunes", "Sea at dusk", "Sea fog"]);
        assert_eq!(Pick::new(items(), Some("elsewhere.png"), 1, vec![], HashSet::new()).focus(), 0);
    }

    #[test]
    fn turns_keys_and_the_wheel_move_and_go_round_only_after_a_rest() {
        let mut p = pick();
        p.input(Input::Turn(1), 0.0);
        assert_eq!(p.focused().unwrap().name, "Night city");
        p.input(Input::Turn(9), 0.1);
        assert_eq!(p.focus(), 4, "a fast turn stops at the end");
        p.input(Input::Turn(1), 0.2);
        assert_eq!(p.focus(), 4, "straight after arriving, it holds");
        p.input(Input::Turn(1), 0.7);
        assert_eq!(p.focus(), 0, "rested there, one step goes round");
        p.input(Input::Turn(-1), 0.8);
        assert_eq!(p.focus(), 0, "and holds at the other end a moment");
        p.input(key(VK_LEFT), 1.3);
        assert_eq!(p.focus(), 4, "round the other way");
        p.input(key(VK_HOME), 1.4);
        assert_eq!(p.focus(), 0);
        p.input(Input::Wheel(-3), 1.5);
        assert_eq!(p.focus(), 0, "more than one step at once never goes round");
        p.input(key(VK_END), 1.6);
        assert_eq!(p.focus(), 4);
        p.input(key(VK_LEFT), 1.7);
        assert_eq!(p.focus(), 3);
    }

    #[test]
    fn press_enter_and_a_double_click_set_the_focus_and_stay_open() {
        let only = |name: &str, target| vec![Said::Set { path: format!("D:\\Pictures\\{name}.jpg"), target, transition: None }];
        let mut p = pick();
        assert_eq!(p.input(Input::Press, 0.0), only("Forest", Target::All));
        p.input(key(VK_RIGHT), 0.1);
        assert_eq!(p.input(key(VK_RETURN), 0.2), only("Night city", Target::All), "still open: Enter sets the next");
        assert_eq!(p.input(Input::Click { index: 1, double: true }, 0.3), only("Red dunes", Target::All));
        assert_eq!(p.focused().unwrap().name, "Red dunes", "the selection moved to the card set");
        assert_eq!(p.input(key(VK_ESCAPE), 0.4), vec![Said::Close]);
    }

    #[test]
    fn with_close_after_choosing_enter_and_a_double_click_set_and_leave() {
        let set = |name: &str, target| vec![Said::Set { path: format!("D:\\Pictures\\{name}.jpg"), target, transition: None }, Said::Leave];
        let pick = || super::tests::pick().closing_after(true);
        let mut p = pick();
        assert_eq!(p.input(Input::Press, 0.0), set("Forest", Target::All));
        // Leaving, nothing more is taken: a second press, Enter or click sets nothing.
        assert_eq!(p.input(Input::Press, 0.05), vec![]);
        assert_eq!(p.input(key(VK_RETURN), 0.06), vec![]);
        assert_eq!(p.input(Input::Click { index: 0, double: true }, 0.07), vec![]);
        assert_eq!(p.input(key(VK_ESCAPE), 0.08), vec![]);
        let mut p = pick();
        assert_eq!(p.input(key(VK_RETURN), 0.0), set("Forest", Target::All));
        assert_eq!(p.input(key(VK_RETURN), 0.01), vec![], "a second Enter doesn't set again");
        let mut p = pick();
        assert_eq!(p.input(Input::Click { index: 1, double: false }, 0.0), vec![]);
        assert_eq!(p.focused().unwrap().name, "Red dunes");
        letter(&mut p, '2');
        assert_eq!(p.input(Input::Click { index: 0, double: true }, 0.0), set("Sea at dusk", Target::Screen(1)));
        // The card's menu sets and leaves too; a drop on a screen stays,
        // for the next screen's.
        let mut p = pick();
        p.input(Input::RightClick(Some(0)), 0.0);
        assert!(matches!(p.input(key(VK_RETURN), 0.0).as_slice(), [Said::Set { .. }, Said::Leave]), "the menu's set leaves");
        let mut p = pick();
        assert!(matches!(p.input(Input::Drop { index: 0, screen: 1 }, 0.0).as_slice(), [Said::Set { .. }]), "a drop stays");
        assert_eq!(p.input(Input::Press, 0.1).last(), Some(&Said::Leave), "still taking presses");
    }

    #[test]
    fn digits_and_a_aim_at_screens_only_while_not_typing() {
        let mut p = pick();
        assert_eq!(letter(&mut p, '2'), vec![Said::Target(Target::Screen(1))]);
        assert_eq!(p.query(), "", "the digit's character went nowhere");
        assert_eq!(letter(&mut p, '3'), vec![], "no third screen");
        assert_eq!(p.target(), Target::Screen(1));
        assert_eq!(letter(&mut p, 'a'), vec![Said::Target(Target::All)]);
        assert_eq!(p.input(key(0x62), 0.0), vec![Said::Target(Target::Screen(1))], "the number pad's 2");
        p.input(Input::Char('2'), 0.0);
        assert_eq!(p.query(), "", "its character went nowhere too");
        // Typing: they're letters.
        typed(&mut p, "s");
        letter(&mut p, 'a');
        assert_eq!(p.query(), "sa");
        assert_eq!(p.target(), Target::Screen(1));
        assert_eq!(p.input(Input::Aim(Target::All), 0.0), vec![Said::Target(Target::All)], "a click on the map");
    }

    #[test]
    fn a_command_key_with_no_character_eats_nothing_after() {
        let mut p = pick();
        p.input(Input::Key { vk: 0x46, ctrl: false, shift: false }, 0.0);
        // Its character never came (another program took it): the next one types.
        typed(&mut p, "s");
        assert_eq!(p.query(), "s");
    }

    #[test]
    fn a_slash_starts_a_search_that_begins_with_a_command_letter() {
        let mut p = pick();
        p.input(Input::Char('/'), 0.0);
        assert!(p.typing());
        letter(&mut p, 'f');
        assert_eq!(p.query(), "f");
        assert_eq!(names(&p), vec!["Forest", "Sea fog"]);
        p.input(key(VK_BACK), 0.0);
        assert!(p.typing(), "still typing on an empty line");
        p.input(key(VK_BACK), 0.0);
        assert!(!p.typing(), "another backspace leaves the line");
        assert_eq!(letter(&mut p, 'f').len(), 1, "a favourite again");
    }

    #[test]
    fn the_menu_key_held_previews_and_tapped_opens_the_menu() {
        let mut p = pick();
        p.input(Input::MenuDown, 0.0);
        assert_eq!(p.input(Input::Tick, 0.2), vec![]);
        assert!(matches!(p.input(Input::Tick, 0.4).as_slice(), [Said::Preview { kind: Kind::Full, .. }]));
        assert_eq!(p.input(Input::Tick, 0.5), vec![], "once");
        assert_eq!(p.input(Input::MenuUp, 2.0), vec![Said::PreviewEnd], "letting go applies nothing");
        assert!(p.menu().is_none());
        p.input(Input::MenuDown, 3.0);
        assert_eq!(p.input(Input::MenuUp, 3.1), vec![]);
        let m = p.menu().expect("a tap opens the menu");
        assert_eq!(m.entries, vec![Entry::SetAll, Entry::SetOn(0), Entry::SetOn(1), Entry::Favourite(true), Entry::Tick(true), Entry::Hide(true), Entry::ShowInFolder, Entry::Folder]);
        p.input(Input::MenuDown, 4.0);
        p.input(Input::MenuUp, 4.1);
        assert!(p.menu().is_none(), "another tap closes it");
    }

    #[test]
    fn space_previews_while_held() {
        let mut p = pick();
        assert!(matches!(p.input(key(VK_SPACE), 0.0).as_slice(), [Said::Preview { kind: Kind::Full, .. }]));
        assert_eq!(p.input(key(VK_SPACE), 0.1), vec![], "the key repeating");
        assert_eq!(p.input(Input::Char(' '), 0.1), vec![]);
        assert_eq!(p.query(), "");
        assert_eq!(p.input(Input::KeyUp { vk: VK_SPACE }, 2.5), vec![Said::PreviewEnd]);
        // Escape ends one too, before closing.
        p.input(key(VK_SPACE), 3.0);
        assert_eq!(p.input(key(VK_ESCAPE), 3.1), vec![Said::PreviewEnd]);
        assert_eq!(p.input(key(VK_ESCAPE), 3.2), vec![Said::Close]);
    }

    #[test]
    fn e_opens_this_wallpapers_page_and_its_keys_change_what_it_keeps() {
        let mut p = pick();
        p.input(Input::Turn(2), 0.0);
        let path = p.focused().unwrap().path.clone();
        assert_eq!(p.input(key(0x45), 0.1), vec![Said::PageOpened { path: path.clone() }]);
        p.fill_page(None, None, true);
        assert_eq!(p.page().map(|g| (g.at, g.cutout)), Some((0, true)));
        // T turns its own transition round, the usual one (none) one more place.
        let first = p.transitions[0];
        assert_eq!(p.input(key(0x54), 0.2), vec![Said::Own { path: path.clone(), transition: Some(first), fit: None }]);
        // A turn moves the rows, not the cards; right on Fit turns the fit.
        p.input(Input::Turn(1), 0.3);
        assert_eq!(p.focused().unwrap().path, path, "the cards held still");
        assert_eq!(p.input(key(VK_RIGHT), 0.4), vec![Said::Own { path: path.clone(), transition: Some(first), fit: Some(FITS[0]) }]);
        assert_eq!(p.input(key(VK_LEFT), 0.5), vec![Said::Own { path: path.clone(), transition: Some(first), fit: None }], "back to the usual");
        // Delete forgets the cutout; U chooses one.
        assert_eq!(p.input(key(VK_DELETE), 0.6), vec![Said::Cutout { path: path.clone(), choose: false }]);
        assert_eq!(p.input(key(0x55), 0.7), vec![Said::Cutout { path: path.clone(), choose: true }]);
        // Escape leaves the page, not the picker; a second one closes it.
        assert_eq!(p.input(key(VK_ESCAPE), 0.8), vec![]);
        assert!(p.page().is_none());
        assert_eq!(p.input(key(VK_ESCAPE), 0.9), vec![Said::Close]);
    }

    #[test]
    fn the_pages_edit_layout_sets_the_picture_first_and_never_show_hides_it() {
        let mut p = pick();
        let path = p.focused().unwrap().path.clone();
        p.input(key(0x45), 0.0);
        let out = p.input(key(0x4C), 0.1);
        assert!(matches!(out.first(), Some(Said::Set { path: q, .. }) if *q == path), "{out:?}");
        assert_eq!(out.last(), Some(&Said::EditDesk { path: path.clone() }));
        assert!(p.page().is_none());
        p.input(key(0x45), 0.2);
        // A click on the Never show row hides it, and the page goes.
        let never = Row::ALL.iter().position(|r| *r == Row::Never).unwrap();
        assert_eq!(p.input(Input::PageRow(never), 0.3), vec![Said::Hide { path: path.clone(), on: true }]);
        assert!(p.page().is_none() && !p.shown().iter().any(|&i| p.items()[i].path == path));
    }

    #[test]
    fn moving_the_focus_ends_a_preview() {
        let mut p = pick();
        p.input(key(VK_SPACE), 0.0);
        assert_eq!(p.input(Input::Turn(1), 0.1), vec![Said::PreviewEnd]);
        assert_eq!(p.previewing(), None);
        // Just arrived at the end, nothing moves and nothing ends.
        p.input(key(VK_END), 0.2);
        p.input(key(VK_SPACE), 0.3);
        assert_eq!(p.input(Input::Turn(1), 0.4), vec![]);
    }

    #[test]
    fn resting_on_a_card_plays_it_small() {
        let mut p = pick();
        p.input(Input::Hover(Some(3)), 0.0);
        assert_eq!(p.input(Input::Tick, 0.5), vec![]);
        assert_eq!(p.input(Input::Tick, 0.65), vec![Said::Preview { path: "D:\\Pictures\\Night city.jpg".into(), transition: None, kind: Kind::Mini(3) }]);
        assert_eq!(p.input(Input::Hover(Some(3)), 0.7), vec![], "still there");
        assert_eq!(p.input(Input::Hover(Some(1)), 0.8), vec![Said::PreviewEnd]);
        assert_eq!(p.input(Input::Hover(None), 0.9), vec![]);
        assert_eq!(p.input(Input::Tick, 5.0), vec![]);
    }

    #[test]
    fn it_says_when_to_wake_for_what_is_timed() {
        let mut p = pick();
        assert_eq!(p.next_tick(), None, "nothing waits");
        p.input(Input::Hover(Some(1)), 1.0);
        assert_eq!(p.next_tick(), Some(1.0 + HOVER));
        p.input(Input::MenuDown, 1.2);
        assert_eq!(p.next_tick(), Some(1.2 + HOLD), "the held key first");
        p.input(Input::Tick, 1.6);
        assert_eq!(p.previewing(), Some(Kind::Full));
        assert_eq!(p.next_tick(), None, "playing: nothing more to wake for");
    }

    #[test]
    fn a_new_transition_shows_its_name_and_plays_in_the_focused_card() {
        let mut p = pick();
        let out = letter(&mut p, 't');
        assert_eq!(out[0], Said::Transition(Some(Effect::Skwd("fade"))));
        assert!(matches!(out[1], Said::Preview { kind: Kind::Mini(2), transition: Some(Effect::Skwd("fade")), .. }), "{out:?}");
        assert_eq!(p.query(), "");
        assert!(p.chip(0.5) > 0.99 && p.chip(2.0) == 0.0);
        assert!(matches!(p.input(Input::HeldTurn(1), 0.0).as_slice(), [Said::Transition(Some(Effect::Skwd("iris"))), Said::Preview { .. }]));
        assert!(matches!(letter(&mut p, 'T').as_slice(), [Said::Transition(Some(Effect::Skwd("fade"))), ..]), "Shift+T goes back");
        // During a full preview, it goes on with the new one.
        p.input(key(VK_SPACE), 1.0);
        assert!(matches!(p.input(Input::HeldTurn(1), 1.1).as_slice(), [Said::Transition(_), Said::Preview { kind: Kind::Full, .. }]));
        let mut set = p.clone();
        assert!(matches!(set.input(Input::Press, 2.0).as_slice(), [Said::PreviewEnd, Said::Set { transition: Some(Effect::Skwd("iris")), .. }]));
        let ctrl_t = Input::Key { vk: 0x54, ctrl: true, shift: false };
        assert!(matches!(p.input(ctrl_t, 3.0).as_slice(), [Said::Transition(None), ..]), "round to the usual one");
    }

    #[test]
    fn escape_over_a_card_playing_small_still_clears_the_search() {
        let mut p = pick();
        typed(&mut p, "coast");
        let item = p.shown()[0];
        p.input(Input::Hover(Some(item)), 0.0);
        let out = p.input(Input::Tick, 5.0);
        assert!(matches!(out.as_slice(), [Said::Preview { kind: Kind::Mini(_), .. }]), "{out:?}");
        assert_eq!(p.input(key(VK_ESCAPE), 5.0), vec![Said::PreviewEnd]);
        assert_eq!(p.query(), "");
    }

    #[test]
    fn sets_are_sources_and_hidden_ones_stay_away_until_asked() {
        let sets = vec![PickSet { name: "Calm".into(), members: ["d:\\pictures\\sea at dusk.jpg", "d:\\pictures\\sea fog.jpg"].iter().map(|s| s.to_string()).collect() }];
        let hidden: HashSet<String> = ["d:\\pictures\\night city.jpg".to_string()].into();
        let mut p = pick().with_sets(sets, hidden, None);
        assert_eq!(names(&p), vec!["Forest", "Red dunes", "Sea at dusk", "Sea fog"], "hidden: not shown");
        assert_eq!(p.focused().unwrap().name, "Forest", "the focus kept");
        // Tab goes round the sources to the set.
        assert_eq!(p.sources(), &[Source::All, Source::Favourites, Source::Set(0)]);
        p.input(key(VK_TAB), 0.0);
        p.input(key(VK_TAB), 0.0);
        assert_eq!((p.source(), p.source_name().as_str()), (Source::Set(0), "Calm"));
        assert_eq!(names(&p), vec!["Sea at dusk", "Sea fog"]);
        p.input(Input::Key { vk: VK_TAB, ctrl: false, shift: true }, 0.0);
        p.input(Input::Key { vk: VK_TAB, ctrl: false, shift: true }, 0.0);
        assert_eq!(p.source(), Source::All);
        // H shows the hidden ones, marked; H again hides them.
        assert_eq!(letter(&mut p, 'h'), vec![Said::ShowHidden(true)]);
        assert_eq!(p.query(), "", "H is a command, not a search");
        assert!(names(&p).contains(&"Night city") && p.is_hidden("D:\\Pictures\\Night city.jpg"));
        letter(&mut p, 'h');
        assert!(!names(&p).contains(&"Night city"));
        // The menu: add to the set, then never show again.
        let forest = p.shown()[p.focus()];
        p.input(key(VK_APPS), 0.0);
        let m = p.menu().unwrap().clone();
        assert_eq!(&m.entries[4..], &[Entry::Tick(true), Entry::AddTo(0, true), Entry::Hide(true), Entry::ShowInFolder, Entry::Folder]);
        let out = p.input(Input::MenuPick(5), 0.0);
        assert_eq!(out, vec![Said::AddTo { path: "D:\\Pictures\\Forest.jpg".into(), set: "Calm".into(), add: true }]);
        assert!(p.sets()[0].members.contains("d:\\pictures\\forest.jpg"));
        p.input(Input::Click { index: forest, double: false }, 0.0);
        p.input(key(VK_APPS), 0.0);
        assert_eq!(p.menu().unwrap().entries[5], Entry::AddTo(0, false), "now it takes it out");
        let out = p.input(Input::MenuPick(6), 0.0);
        assert_eq!(out, vec![Said::Hide { path: "D:\\Pictures\\Forest.jpg".into(), on: true }]);
        assert_eq!(names(&p), vec!["Red dunes", "Sea at dusk", "Sea fog"]);
        assert_eq!(p.focused().unwrap().name, "Red dunes", "the focus stays in its place");
    }

    #[test]
    fn typing_searches_names_and_folders_and_escape_clears_then_closes() {
        let mut p = pick();
        typed(&mut p, "coast");
        assert_eq!(p.shown().len(), 2);
        p.input(key(VK_BACK), 0.0);
        assert_eq!(p.query(), "coas");
        assert_eq!(p.input(key(VK_ESCAPE), 0.0), vec![]);
        assert_eq!(p.shown().len(), 5, "cleared");
        assert_eq!(p.input(key(VK_ESCAPE), 0.0), vec![Said::Close]);
        // The focus stays on its picture while the list narrows, when it can.
        let mut p = pick();
        typed(&mut p, "o");
        assert_eq!(p.focused().unwrap().name, "Forest");
    }

    #[test]
    fn colour_words_filter_by_key_colour() {
        let mut p = pick();
        typed(&mut p, "#red");
        assert_eq!(names(&p), vec!["Red dunes"]);
        assert_eq!(colour_matches("dark", 0x101018), Some(true));
        assert_eq!(colour_matches("blue", 0x2050C0), Some(true));
        assert_eq!(colour_matches("warm", 0x2050C0), Some(false));
        assert_eq!(colour_matches("warm", 0xC03020), Some(true));
        assert_eq!(colour_matches("grey", 0xC8D0D8), Some(true));
        assert_eq!(colour_matches("sparkly", 0x2050C0), None);
    }

    #[test]
    fn a_colour_coming_in_refilters() {
        let mut list = items();
        list[2].colour = None;
        let mut p = Pick::new(list, None, 1, vec![], HashSet::new());
        typed(&mut p, "#green");
        assert_eq!(names(&p), vec!["Forest"], "not known yet: kept");
        p.coloured("D:\\Pictures\\Forest.jpg", 0xC03020);
        assert_eq!(names(&p), Vec::<&str>::new());
    }

    #[test]
    fn sorts_by_name_date_colour_and_a_stable_deal() {
        let mut p = pick();
        assert_eq!(p.input(Input::Button(Button::Sort), 0.0), vec![Said::Sort(Sort::Date)]);
        assert_eq!(names(&p), vec!["Forest", "Sea fog", "Sea at dusk", "Red dunes", "Night city"], "newest first");
        assert_eq!(p.focused().unwrap().name, "Forest", "the focus stays on its picture");
        p.input(Input::Button(Button::Sort), 0.0);
        assert_eq!(names(&p), vec!["Red dunes", "Forest", "Sea at dusk", "Night city", "Sea fog"], "hue, then greys dark to light");
        p.input(Input::Button(Button::Sort), 0.0);
        let dealt: Vec<String> = names(&p).iter().map(|s| s.to_string()).collect();
        assert_eq!(dealt.len(), 5);
        typed(&mut p, "s");
        let narrowed: Vec<&str> = names(&p);
        assert_eq!(narrowed, dealt.iter().map(String::as_str).filter(|n| n.to_lowercase().contains('s')).collect::<Vec<_>>(), "the same deal while it narrows");
        p.input(Input::Button(Button::Sort), 0.0);
        assert_eq!(p.sort(), Sort::Name);
        assert_eq!(colour_rank(None).0, 2);
        assert!(colour_rank(Some(0xFF0010)) < colour_rank(Some(0xFF8000)), "red that wraps comes first");
    }

    #[test]
    fn sources_come_from_the_items_and_favourites_is_one() {
        let mut list = items();
        list.push(Item { path: "we:123".into(), name: "Rain".into(), folder: "Wallpaper Engine".into(), colour: None, modified: 0, source: Source::Engine, thumb: Some("C:\\we\\123\\preview.gif".into()), plays: None });
        let mut p = Pick::new(list, Some("d:\\pictures\\forest.jpg"), 1, vec![], HashSet::new());
        assert_eq!(p.sources(), &[Source::All, Source::Folders, Source::Favourites, Source::Engine]);
        assert_eq!(p.shown().len(), 6, "one list: pictures and Wallpaper Engine's together");
        assert_eq!(names(&p)[2], "Rain", "in the one order (by name)");
        letter(&mut p, 'f');
        assert_eq!(p.input(key(VK_TAB), 0.0), vec![Said::Source(Source::Folders)]);
        assert_eq!(p.shown().len(), 5, "Tab still filters by source");
        assert_eq!(p.input(key(VK_TAB), 0.0), vec![Said::Source(Source::Favourites)]);
        assert_eq!(names(&p), vec!["Forest"]);
        assert_eq!(p.input(Input::Button(Button::Source), 0.0), vec![Said::Source(Source::Engine)]);
        assert_eq!(names(&p), vec!["Rain"]);
        assert_eq!(p.focused().unwrap().picture(), "C:\\we\\123\\preview.gif");
        assert!(matches!(p.input(Input::RightClick(Some(5)), 0.0).as_slice(), []));
        assert!(!p.menu().unwrap().entries.contains(&Entry::ShowInFolder), "a live wallpaper has no file to show");
        p.input(key(VK_ESCAPE), 0.0);
        assert_eq!(p.input(Input::Key { vk: VK_TAB, ctrl: false, shift: true }, 0.0), vec![Said::Source(Source::Favourites)]);
        // It opens on the one list, on the picture in use.
        let mut list = items();
        list.push(Item { path: "C:\\cache\\daily.jpg".into(), name: "Daily".into(), folder: "Bing".into(), colour: None, modified: 0, source: Source::Online, thumb: None, plays: None });
        list.push(Item { path: "we:9".into(), name: "Aurora".into(), folder: "Wallpaper Engine".into(), colour: None, modified: 0, source: Source::Engine, thumb: None, plays: None });
        let p = Pick::new(list.clone(), Some("c:\\cache\\daily.jpg"), 1, vec![], HashSet::new());
        assert_eq!((p.source(), p.focused().unwrap().name.as_str()), (Source::All, "Daily"));
        let p = Pick::new(list, Some("we:9"), 1, vec![], HashSet::new());
        assert_eq!((p.source(), p.focused().unwrap().name.as_str(), p.focus()), (Source::All, "Aurora", 0), "a Wallpaper Engine item playing: it opens there");
    }

    #[test]
    fn the_menu_sets_marks_and_shows_in_the_folder() {
        let mut p = pick();
        assert_eq!(p.input(Input::RightClick(Some(1)), 0.0), vec![]);
        assert_eq!(p.focused().unwrap().name, "Red dunes", "the focus goes to it");
        p.input(Input::Turn(2), 0.0);
        assert_eq!(p.menu().unwrap().at, 2, "turning moves the highlight, not the cards");
        assert_eq!(p.input(Input::Press, 0.0), vec![Said::Set { path: "D:\\Pictures\\Red dunes.jpg".into(), target: Target::Screen(1), transition: None }]);
        assert!(p.menu().is_none());
        p.input(Input::RightClick(Some(1)), 0.0);
        assert_eq!(p.input(Input::MenuPick(3), 0.0), vec![Said::Favourite { path: "D:\\Pictures\\Red dunes.jpg".into(), on: true }]);
        p.input(Input::RightClick(Some(1)), 0.0);
        assert_eq!(p.menu().unwrap().entries[3], Entry::Favourite(false));
        p.input(key(VK_DOWN), 0.0);
        p.input(Input::Wheel(9), 0.0);
        assert_eq!(p.input(key(VK_RETURN), 0.0), vec![Said::Folder], "the last one");
        assert_eq!(p.input(key(VK_F2), 0.0), vec![Said::Folder], "and by its key");
        p.input(Input::RightClick(Some(1)), 0.0);
        p.input(key(VK_DOWN), 0.0);
        p.input(Input::Wheel(9), 0.0);
        p.input(key(VK_UP), 0.0);
        assert_eq!(p.input(key(VK_RETURN), 0.0), vec![Said::ShowInFolder { path: "D:\\Pictures\\Red dunes.jpg".into() }]);
        p.input(key(VK_APPS), 0.0);
        assert!(p.menu().is_some(), "the menu key on the keyboard");
        assert_eq!(p.input(key(VK_ESCAPE), 0.0), vec![]);
        assert!(p.menu().is_none());
        p.input(Input::Key { vk: VK_F10, ctrl: false, shift: true }, 0.0);
        p.input(Input::MenuAway, 0.0);
        assert!(p.menu().is_none());
        // One screen: no screen lines.
        let mut one = Pick::new(items(), None, 1, vec![], HashSet::new());
        one.input(Input::RightClick(Some(0)), 0.0);
        assert_eq!(one.menu().unwrap().entries, vec![Entry::SetAll, Entry::Favourite(true), Entry::Tick(true), Entry::Hide(true), Entry::ShowInFolder, Entry::Folder]);
        // Ticked for changing on its own from the menu, C or Insert; the
        // menu then offers to take it out.
        let path = one.items()[0].path.clone();
        assert_eq!(one.input(Input::MenuPick(2), 0.0), vec![Said::Tick { path: path.clone(), on: true }]);
        assert!(one.is_ticked(&path.to_uppercase()));
        one.input(Input::RightClick(Some(0)), 0.0);
        assert_eq!(one.menu().unwrap().entries[2], Entry::Tick(false));
        one.input(key(VK_ESCAPE), 0.0);
        let focused = one.focused().unwrap().path.clone();
        let was = one.is_ticked(&focused);
        assert_eq!(one.input(key(0x43), 0.0), vec![Said::Tick { path: focused.clone(), on: !was }], "C");
        assert_eq!(one.input(key(VK_INSERT), 0.0), vec![Said::Tick { path: focused.clone(), on: was }], "Insert");
        typed(&mut one, "x");
        assert!(one.input(key(0x43), 0.0).is_empty(), "C types while searching");
    }

    #[test]
    fn a_card_dropped_on_a_screen_is_set_there() {
        let mut p = pick();
        assert_eq!(p.input(Input::Drop { index: 4, screen: 1 }, 0.0), vec![Said::Set { path: "D:\\Pictures\\Sea fog.jpg".into(), target: Target::Screen(1), transition: None }]);
        assert_eq!(p.focused().unwrap().name, "Sea fog");
        assert_eq!(p.target(), Target::All, "the target for the next press is unchanged");
        assert_eq!(p.input(Input::Drop { index: 4, screen: 2 }, 0.0), vec![], "no such screen");
    }

    #[test]
    fn the_buttons_and_tab_and_the_target_cycle() {
        let mut p = pick();
        assert_eq!(p.input(Input::Button(Button::Target), 0.0), vec![Said::Target(Target::Screen(0))]);
        assert_eq!(p.input(Input::Button(Button::Target), 0.0), vec![Said::Target(Target::Screen(1))]);
        assert_eq!(p.input(Input::Button(Button::Target), 0.0), vec![Said::Target(Target::All)]);
        let was = p.focus();
        p.input(Input::Button(Button::Shuffle), 0.0);
        assert_ne!(p.focus(), was);
        let mut one = Pick::new(items(), None, 1, vec![], HashSet::new());
        assert_eq!(one.input(Input::Button(Button::Target), 0.0), vec![], "one screen: no targets to choose");
    }

    #[test]
    fn favourites_mark_and_filter() {
        let mut p = pick();
        assert!(matches!(letter(&mut p, 'f').as_slice(), [Said::Favourite { on: true, .. }]));
        assert!(p.is_favourite("D:\\PICTURES\\FOREST.JPG"));
        typed(&mut p, "#fav");
        assert_eq!(p.shown().len(), 1);
        let ctrl_d = Input::Key { vk: 0x44, ctrl: true, shift: false };
        assert!(matches!(p.input(ctrl_d, 0.0).as_slice(), [Said::Favourite { on: false, .. }]), "Ctrl+D while typing");
    }

    #[test]
    fn a_fast_dial_skims() {
        let many = (0..100).map(|i| Item { path: format!("{i}.jpg"), name: i.to_string(), folder: String::new(), colour: None, modified: 0, source: Source::Folders, thumb: None, plays: None }).collect();
        let mut p = Pick::new(many, None, 1, vec![], HashSet::new());
        for k in 0..4 {
            p.input(Input::Turn(1), f64::from(k) * 0.12);
        }
        assert_eq!(p.skim(0.4), 0.0, "8 a second is a walk");
        for k in 0..12 {
            p.input(Input::Turn(1), 1.0 + f64::from(k) * 0.03);
        }
        assert!(p.skim(1.35) > 0.9, "{}", p.skim(1.35));
        assert_eq!(p.skim(3.0), 0.0, "and it eases off");
    }

    #[test]
    fn s_r_and_o_change_the_style_shuffle_and_sort_while_not_typing() {
        let mut p = pick();
        assert_eq!(p.input(key(0x53), 1.0), vec![Said::Style(1)]);
        assert_eq!(p.input(Input::Key { vk: 0x53, ctrl: false, shift: true }, 1.0), vec![Said::Style(-1)]);
        // Their characters reach nothing.
        assert!(p.input(Input::Char('s'), 1.0).is_empty() || p.query().is_empty());
        assert_eq!(p.query(), "");
        let at = p.focus();
        p.input(key(0x52), 1.0);
        p.input(Input::Char('r'), 1.0);
        assert_ne!(p.focus(), at, "R shuffles");
        assert_eq!(p.input(key(0x4F), 1.0), vec![Said::Sort(Sort::Date)]);
        p.input(Input::Char('o'), 1.0);
        assert_eq!(p.query(), "");
        assert_eq!(p.input(Input::Char('?'), 1.0), vec![Said::Keys]);
        // Typing, they are letters.
        p.input(Input::Char('/'), 1.0);
        p.input(key(0x53), 1.0);
        p.input(Input::Char('s'), 1.0);
        assert_eq!(p.query(), "s");
    }

    /// The list in two parts, as it comes: the folders, then Wallpaper
    /// Engine's with the one in use. Nothing touched, it opens on that one;
    /// any move, search, source or set first, and your card is kept.
    #[test]
    fn a_list_in_two_parts_opens_on_the_one_in_use_until_you_touch_it() {
        const USE: &str = "we:3175687247";
        let walls: Vec<Item> = ["A", "B", "C"].iter().map(|n| Item { path: format!("D:\\walls\\{n}.jpg"), name: format!("test {n}"), folder: "walls".into(), colour: None, modified: 0, source: Source::Folders, thumb: None, plays: None }).collect();
        let mut all = walls.clone();
        all.extend([("we:1", "Akira"), (USE, "Ghost"), ("we:2", "Vishvarupa")].map(|(p, n)| Item { path: p.into(), name: n.into(), folder: "Wallpaper Engine".into(), colour: None, modified: 0, source: Source::Engine, thumb: None, plays: None }));
        let opened = || Pick::new(Vec::new(), Some(USE), 1, vec![Effect::Skwd("fade")], HashSet::new()).with_items(walls.clone(), Some(USE));
        let on = |p: &Pick| p.focused().unwrap().path.clone();
        let p = opened();
        assert_eq!(on(&p), "D:\\walls\\A.jpg", "not in the first list");
        let p = p.with_sets(Vec::new(), HashSet::new(), Some(USE)).with_items(all.clone(), Some(USE));
        assert_eq!(on(&p), USE);
        // The wallpaper changed meanwhile (the dial, a timer): the new one.
        assert_eq!(on(&p.with_items(all.clone(), Some("we:2"))), "we:2");
        // Resting, waking and the pointer passing over aren't a choice.
        let mut p = opened();
        for i in [Input::Tick, Input::Hover(Some(1)), Input::Hover(None), Input::MenuAway] {
            p.input(i, 0.1);
        }
        assert_eq!(on(&p.with_items(all.clone(), Some(USE))), USE);
        // Moved, and moved back even: that card.
        let mut p = opened();
        p.input(Input::Turn(1), 0.1);
        assert_eq!(on(&p.with_items(all.clone(), Some(USE))), "D:\\walls\\B.jpg");
        p.input(Input::Turn(-1), 0.2);
        let p = p.with_items(all.clone(), Some(USE));
        assert_eq!(on(&p), "D:\\walls\\A.jpg");
        assert_eq!(on(&p.with_sets(Vec::new(), HashSet::new(), Some(USE))), "D:\\walls\\A.jpg");
        // Typed, tabbed, set, or its page opened.
        let mut p = opened();
        typed(&mut p, "test");
        assert_eq!(on(&p.with_items(all.clone(), Some(USE))), "D:\\walls\\A.jpg");
        for k in [0x09, 0x0D, 0x45] {
            let mut p = opened();
            p.input(key(k), 0.1);
            assert!(p.touched, "key {k:#x}");
        }
    }

    #[test]
    fn a_new_list_keeps_the_choices() {
        let mut p = Pick::new(Vec::new(), Some("D:\\Pictures\\Forest.jpg"), 2, vec![Effect::Skwd("fade")], HashSet::new());
        letter(&mut p, '2');
        letter(&mut p, 't');
        let p = p.with_items(items(), Some("D:\\Pictures\\Forest.jpg"));
        assert_eq!((p.target(), p.transition(), p.focused().unwrap().name.as_str()), (Target::Screen(1), Some(Effect::Skwd("fade")), "Forest"));
    }
}
