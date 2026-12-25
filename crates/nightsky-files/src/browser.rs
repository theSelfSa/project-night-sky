//! One window's contents and what every key, click and turn does to them.
//! There's no window here and no drawing: what Windows has to do is left in
//! `todo`, so all of it can be tested.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::common::{self, Common, Read};
use crate::data::{self, Effect};
use crate::folder::{self, By, Entry, Sort, Trouble, arrange};
use crate::ops::{self, Done, Record, What};
use crate::pick::{Go, Pick};
use crate::place::{CELL_NAME, CELL_PAD, Frame, ROW, Rect, SIDE_HEAD, SIDE_ROW, STRIP, View};
use crate::side::{self, Place};

/// A pointer that moved this far with the button down is dragging.
const DRAG: f32 = 5.0;
/// Letters typed within this of each other are one word to jump to.
const WORD: Duration = Duration::from_millis(1000);
/// Dragged files held over a folder this long open it.
const SPRING: u32 = 800;
/// A folder read this quickly shows at once, without an empty frame first.
const AT_ONCE: Duration = Duration::from_millis(12);
/// More files than this aren't opened all at once.
const MOST_OPEN: usize = 15;
/// A notch of the wheel.
const NOTCH: f64 = 84.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

pub mod vk {
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const RETURN: u16 = 0x0D;
    pub const ESCAPE: u16 = 0x1B;
    pub const SPACE: u16 = 0x20;
    pub const PRIOR: u16 = 0x21;
    pub const NEXT: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const DELETE: u16 = 0x2E;
    pub const APPS: u16 = 0x5D;
    pub const F2: u16 = 0x71;
    pub const F3: u16 = 0x72;
    pub const F4: u16 = 0x73;
    pub const F5: u16 = 0x74;
    pub const F10: u16 = 0x79;
}

/// What's under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Hit {
    #[default]
    Nothing,
    /// The top strip where there's nothing else: the window is moved by it.
    Strip,
    /// Minimize, maximize, close.
    Caption(usize),
    Tab(usize),
    TabClose(usize),
    NewTab,
    /// Back, forward, up.
    Button(usize),
    Crumb(usize),
    Path,
    Filter,
    FilterClear,
    Side(usize),
    Head(By),
    /// A file; `grip` on its icon or name, and not only in its row.
    File { place: usize, grip: bool },
    /// Among the files, on none.
    Blank,
    /// The scroll bar: on what's dragged, or above or below it.
    Thumb,
    Track(bool),
    /// List, or pictures.
    Way(usize),
}

/// What the button is down on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Press {
    #[default]
    None,
    On(Hit),
    /// A file's icon or name: dragged, or with `later` only clicked when let go.
    File { place: usize, x: f32, y: f32, later: bool, ctrl: bool },
    /// Where a box may be drawn from, in the files' own space.
    Area { x: f32, y: f64, more: bool, drawn: bool },
    Thumb { grab: f32 },
}

/// Which text is being typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Path,
    Filter,
    Name,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Typing {
    pub field: Field,
    pub at: Rect,
    pub text: String,
    /// What's selected of it to begin with, in UTF-16 units.
    pub select: (usize, usize),
}

/// Something the timers are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tick {
    /// Files held over a folder: it opens.
    Spring = 1,
    /// The folder changed: it's read again.
    Again = 2,
    /// What was said has been read.
    Said = 3,
    /// A folder that hasn't come yet says so.
    Slow = 4,
}

/// Whose menu is asked for: some files', a place's, or with none the folder's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub folder: PathBuf,
    pub items: Vec<PathBuf>,
    /// Where, in the window.
    pub at: (f32, f32),
    /// They're the files selected here, and not a place in the sidebar.
    pub ours: bool,
}

/// What was chosen in a menu and is ours to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Nothing,
    Open,
    OpenTab,
    OpenWindow,
    Rename,
    Delete { good: bool },
    Cut,
    Copy,
    Paste,
    NewFolder,
}

/// What Windows is asked to do, once this has been let go of.
pub enum Do {
    Title(String),
    /// For Narrator: what the keyboard is on.
    Name(String),
    Type(Typing),
    /// The box's place or text has changed.
    MoveType(Rect),
    EndType,
    Drag(Vec<PathBuf>),
    Menu(Ask),
    Window(PathBuf),
    Close,
    Caption(usize),
    Open(PathBuf),
    Work(u64, What),
    Watch(PathBuf),
    Timer(Tick, u32),
    NoTimer(Tick),
    Capture(bool),
    /// The preview: of this, which is there in the window.
    Peek { path: PathBuf, name: String, folder: bool, at: Rect },
    PeekClose(Option<Rect>),
}

/// Where Back goes to: a folder as it was left.
#[derive(Clone, Debug, PartialEq)]
struct Stop {
    path: PathBuf,
    at: Option<String>,
    by: f64,
}

/// To be selected once it's there.
struct Hope {
    names: HashSet<String>,
    rename: bool,
    tries: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Reading,
    /// Read before, and this is some of it or all.
    Part,
    Whole,
    Trouble(Trouble),
}

pub struct Tab {
    pub id: u64,
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    pub shown: Vec<u32>,
    pub pick: Pick,
    /// How many are selected, and their size: none with a folder among them.
    pub chosen: (usize, Option<u64>),
    pub filter: String,
    pub sort: Sort,
    pub view: View,
    /// How far it's scrolled, and where to.
    pub by: f64,
    to: f64,
    pub state: State,
    /// It's been so long that it says it's reading.
    pub slow: bool,
    back: Vec<Stop>,
    ahead: Vec<Stop>,
    turn: u64,
    stop: Arc<AtomicBool>,
    reading: Option<Instant>,
    took: Duration,
    /// It changed while it was being read.
    again: bool,
    hope: Option<Hope>,
    /// What to go back to once it's read.
    left: Option<Stop>,
}

impl Tab {
    fn new(id: u64, path: PathBuf, view: View, sort: Sort) -> Tab {
        Tab {
            id,
            path,
            entries: Vec::new(),
            shown: Vec::new(),
            pick: Pick::default(),
            chosen: (0, None),
            filter: String::new(),
            sort,
            view,
            by: 0.0,
            to: 0.0,
            state: State::Reading,
            slow: false,
            back: Vec::new(),
            ahead: Vec::new(),
            turn: 0,
            stop: Arc::default(),
            reading: None,
            took: Duration::ZERO,
            again: false,
            hope: None,
            left: None,
        }
    }

    pub fn entry(&self, place: usize) -> Option<&Entry> {
        self.shown.get(place).map(|e| &self.entries[*e as usize])
    }

    /// The place the keyboard is on.
    pub fn place(&self) -> Option<usize> {
        self.pick.place(&self.shown)
    }

    fn at_name(&self) -> Option<String> {
        self.pick.at.map(|e| self.entries[e as usize].name.to_string())
    }

    fn arrange(&mut self, common: &Common) {
        let kinds = &common.kinds;
        self.shown = arrange(&self.entries, self.sort, &self.filter, &|e| kinds.name(e).to_string());
    }

    fn stop_here(&self) -> Stop {
        Stop { path: self.path.clone(), at: self.at_name(), by: self.to }
    }

    pub fn can_go(&self, button: usize) -> bool {
        match button {
            0 => !self.back.is_empty(),
            1 => !self.ahead.is_empty(),
            _ => self.path.parent().is_some(),
        }
    }

    fn count(&mut self) {
        let mut bytes = Some(0u64);
        if self.pick.count() > 0 {
            for e in &self.shown {
                if self.pick.has(*e) {
                    let e = &self.entries[*e as usize];
                    bytes = bytes.filter(|_| !e.folder()).map(|b| b + e.size);
                }
            }
        }
        self.chosen = (self.pick.count(), bytes);
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Part of the path, as it's drawn.
#[derive(Clone, Debug)]
pub struct Crumb {
    pub at: Rect,
    pub path: PathBuf,
    pub name: String,
}

/// Where dragged files would go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Here,
    File(usize),
    Tab(usize),
    Crumb(usize),
    Side(usize),
}

pub struct Browser {
    pub frame: Frame,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub hover: Hit,
    press: Press,
    /// The text being typed, and the file it names.
    pub typing: Option<(Field, Option<String>)>,
    pub said: Option<String>,
    pub drop: Option<Mark>,
    /// The sidebar has the keyboard, on this place.
    pub in_side: Option<usize>,
    pub side_by: f32,
    pub crumbs: Vec<Crumb>,
    /// Where each name drawn ends: what's right of it isn't a grip.
    pub ends: Vec<(usize, f32)>,
    /// The window is in front, and it's maximized.
    pub active: bool,
    pub zoomed: bool,
    pub peek: bool,
    word: (String, Option<Instant>),
    pointer: (f32, f32),
    pub todo: Vec<Do>,
    pub dirty: bool,
    undoing: bool,
}

impl Browser {
    pub fn new(common: &mut Common, path: PathBuf, select: Option<String>, w: f32, h: f32) -> Browser {
        let view = common.habits.view;
        let mut b = Browser {
            frame: Frame::new(w, h, view),
            tabs: Vec::new(),
            tab: 0,
            hover: Hit::Nothing,
            press: Press::None,
            typing: None,
            said: None,
            drop: None,
            in_side: None,
            side_by: 0.0,
            crumbs: Vec::new(),
            ends: Vec::new(),
            active: true,
            zoomed: false,
            peek: false,
            word: (String::new(), None),
            pointer: (-1.0, -1.0),
            todo: Vec::new(),
            dirty: true,
            undoing: false,
        };
        b.open_tab(common, path, select);
        b
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.tab]
    }

    fn tab_mut(&mut self) -> &mut Tab {
        self.dirty = true;
        &mut self.tabs[self.tab]
    }

    pub fn resize(&mut self, w: f32, h: f32) {
        self.frame = Frame::new(w, h, self.tab().view);
        let most = self.frame.most_scroll(self.tab().shown.len());
        let t = self.tab_mut();
        t.to = t.to.min(most);
        t.by = t.by.min(most);
        self.move_typing();
    }

    // Folders and tabs

    pub fn open_tab(&mut self, common: &mut Common, path: PathBuf, select: Option<String>) {
        self.end_typing();
        let tab = Tab::new(common.id(), path.clone(), common.habits.view, common.habits.sort);
        let i = if self.tabs.is_empty() { 0 } else { self.tab + 1 };
        self.tabs.insert(i, tab);
        self.tab = i;
        if let Some(name) = select {
            self.tabs[i].hope = Some(Hope { names: HashSet::from([name]), rename: false, tries: 2 });
        }
        self.load(common);
        self.tab_shows();
    }

    /// The tab in front is another, or holds another folder.
    fn tab_shows(&mut self) {
        self.frame = Frame::new(self.frame.w, self.frame.h, self.tab().view);
        self.press = Press::None;
        self.in_side = None;
        self.ends.clear();
        self.word.1 = None;
        self.close_peek();
        self.todo.push(Do::Title(side::last(&self.tab().path)));
        self.todo.push(Do::Watch(self.tab().path.clone()));
        self.crumbs.clear();
        self.dirty = true;
        self.tell();
    }

    pub fn show_tab(&mut self, common: &Common, i: usize) {
        if i >= self.tabs.len() || i == self.tab {
            return;
        }
        self.end_typing();
        self.tab = i;
        self.tab_shows();
        // It isn't watched while it's behind.
        self.reload(common);
    }

    pub fn close_tab(&mut self, common: &Common, i: usize) {
        if self.tabs.len() <= 1 {
            self.todo.push(Do::Close);
            return;
        }
        if i >= self.tabs.len() {
            return;
        }
        self.end_typing();
        self.tabs.remove(i);
        let front = i == self.tab;
        if self.tab > i || self.tab == self.tabs.len() {
            self.tab -= 1;
        }
        self.dirty = true;
        self.hover = Hit::Nothing;
        if front {
            self.tab_shows();
            self.reload(common);
        }
    }

    /// Goes to another folder. Back comes to this one again.
    pub fn go(&mut self, common: &Common, path: PathBuf, select: Option<String>) {
        if side::same(&path, &self.tab().path) && !matches!(self.tab().state, State::Trouble(_)) {
            if let Some(name) = select {
                self.hope([name], false);
            }
            self.reload(common);
            return;
        }
        let here = self.tab().stop_here();
        let t = self.tab_mut();
        t.back.push(here);
        t.ahead.clear();
        t.left = None;
        t.hope = select.map(|name| Hope { names: HashSet::from([name]), rename: false, tries: 2 });
        t.path = path;
        self.enter(common);
    }

    fn back(&mut self, common: &Common, ahead: bool) {
        let here = self.tab().stop_here();
        let t = self.tab_mut();
        let Some(stop) = (if ahead { t.ahead.pop() } else { t.back.pop() }) else { return };
        if ahead { t.back.push(here) } else { t.ahead.push(here) }
        t.path.clone_from(&stop.path);
        t.hope = None;
        t.left = Some(stop);
        self.enter(common);
    }

    /// The folder this one is in, with this one selected.
    pub fn up(&mut self, common: &Common) {
        let path = self.tab().path.clone();
        if let Some(parent) = path.parent() {
            self.go(common, parent.to_path_buf(), Some(side::last(&path)));
        }
    }

    /// The tab's path is another now.
    fn enter(&mut self, common: &Common) {
        self.end_typing();
        let t = self.tab_mut();
        t.entries = Vec::new();
        t.shown = Vec::new();
        t.pick = Pick::default();
        t.chosen = (0, None);
        t.filter.clear();
        t.by = 0.0;
        t.to = 0.0;
        self.said = None;
        self.hover = Hit::Nothing;
        self.load(common);
        self.tab_shows();
    }

    /// Reads the folder for the first time.
    fn load(&mut self, common: &Common) {
        let t = self.tab_mut();
        t.state = State::Reading;
        t.slow = false;
        t.again = false;
        self.read(common);
        self.todo.push(Do::Timer(Tick::Slow, 120));
    }

    fn read(&mut self, common: &Common) {
        let t = &mut self.tabs[self.tab];
        t.stop.store(true, Ordering::Relaxed);
        t.stop = Arc::default();
        t.turn += 1;
        t.reading = Some(Instant::now());
        let (ready, wait) = std::sync::mpsc::sync_channel(1);
        common::read(common, &t.path, t.id, t.turn, t.stop.clone(), ready);
        if t.state == State::Reading {
            // Most folders are read before this is over, and then their first
            // frame has the files on it.
            let _ = wait.recv_timeout(AT_ONCE);
        }
    }

    /// Reads it again, as something in it changed.
    pub fn reload(&mut self, common: &Common) {
        if self.tab().reading.is_some() {
            self.tab_mut().again = true;
        } else {
            self.read(common);
        }
    }

    /// The shell says the folder changed. A folder that changes all the time
    /// is read again only so often.
    pub fn changed(&mut self) {
        if self.tab().state == State::Reading || self.tab().again {
            return;
        }
        let t = self.tab_mut();
        t.again = true;
        let wait = (t.took * 4).clamp(Duration::from_millis(40), Duration::from_secs(2));
        self.todo.push(Do::Timer(Tick::Again, wait.as_millis() as u32));
    }

    /// A folder's contents have come.
    pub fn heard(&mut self, common: &Common, r: Read) {
        let Some(i) = self.tabs.iter().position(|t| t.id == r.tab && t.turn == r.turn) else { return };
        let front = i == self.tab;
        let known = matches!(self.tabs[i].state, State::Whole);
        // Read again: it stays as it is until all of it has come.
        if r.part && known {
            return;
        }
        if !r.part {
            let t = &mut self.tabs[i];
            t.took = t.reading.take().map_or(Duration::ZERO, |b| b.elapsed());
        }
        self.dirty |= front;
        let list = match r.what {
            Ok(list) => list,
            Err(trouble) => return self.trouble(common, i, trouble, known),
        };
        // While the button is down on a file it must stay under the pointer.
        if front && known && (self.press != Press::None || self.drop.is_some()) {
            self.changed();
            return;
        }
        let t = &mut self.tabs[i];
        let first = matches!(t.state, State::Reading | State::Trouble(_));
        t.state = if r.part { State::Part } else { State::Whole };
        let same = !first && t.entries == list;
        if !same {
            let was = t.pick.place(&t.shown);
            let old = std::mem::replace(&mut t.entries, list);
            t.pick = t.pick.moved(|e| &old[e as usize].name, t.entries.iter().map(|e| &*e.name));
            t.arrange(common);
            t.pick.keep_shown(&t.shown);
            // What the keyboard was on has gone: it's on what took its place.
            if let (Some(was), None) = (was, t.pick.at) {
                t.pick.at = t.shown.get(was.min(t.shown.len().saturating_sub(1))).copied();
            }
            t.count();
        }
        let frame = Frame::new(self.frame.w, self.frame.h, t.view);
        if let Some(left) = t.left.take_if(|_| !r.part) {
            t.pick.at = left.at.and_then(|name| t.entries.iter().position(|e| *e.name == *name)).map(|e| e as u32).filter(|e| t.shown.contains(e));
            t.by = left.by;
            t.to = left.by;
            if let Some(e) = t.pick.at {
                t.pick.only(e);
                t.count();
            }
        }
        let most = frame.most_scroll(t.shown.len());
        t.by = t.by.min(most);
        t.to = t.to.min(most);
        if front {
            self.hopes(r.part);
            self.move_typing();
            self.tell();
            if !same && self.peek {
                self.follow_peek();
            }
        }
        if std::mem::take(&mut self.tabs[i].again) && !r.part && front {
            self.changed();
        }
    }

    /// What was hoped for may be there now.
    fn hopes(&mut self, part: bool) {
        let frame = self.frame;
        let t = &mut self.tabs[self.tab];
        let Some(hope) = &mut t.hope else { return };
        let mut first = None;
        let found: Vec<u32> = t.shown.iter().copied().filter(|e| hope.names.contains(&*t.entries[*e as usize].name)).collect();
        if found.is_empty() {
            if !part {
                hope.tries = hope.tries.saturating_sub(1);
                if hope.tries == 0 {
                    t.hope = None;
                }
            }
            return;
        }
        let rename = hope.rename;
        t.hope = None;
        t.pick.clear();
        for e in found {
            let place = t.shown.iter().position(|s| *s == e).unwrap_or(0);
            t.pick.press(&t.shown, place, first.is_some(), false);
            first.get_or_insert(place);
        }
        t.count();
        if let Some(p) = first {
            t.to = frame.reveal(p, t.shown.len(), t.to);
            t.by = t.to;
            if rename {
                self.rename();
            }
        }
        self.dirty = true;
    }

    fn hope(&mut self, names: impl IntoIterator<Item = String>, rename: bool) {
        self.tab_mut().hope = Some(Hope { names: names.into_iter().collect(), rename, tries: 3 });
    }

    /// A folder can't be read.
    fn trouble(&mut self, common: &Common, i: usize, trouble: Trouble, known: bool) {
        let t = &mut self.tabs[i];
        // A file was asked for: its folder, with it selected.
        if t.path.is_file() {
            let path = t.path.clone();
            if let (Some(dir), true) = (path.parent(), i == self.tab) {
                t.path = dir.to_path_buf();
                t.hope = Some(Hope { names: HashSet::from([side::last(&path)]), rename: false, tries: 2 });
                self.enter_again(common);
            }
            return;
        }
        // It was there and has gone: the nearest folder that still is.
        if known && trouble == Trouble::Gone && i == self.tab {
            let gone = side::last(&t.path);
            let near = t.path.ancestors().skip(1).find(|p| p.is_dir()).map_or_else(side::home, Path::to_path_buf);
            t.path = near;
            self.enter_again(common);
            self.say(format!("{gone} isn't there any more"));
            return;
        }
        t.entries = Vec::new();
        t.shown = Vec::new();
        t.pick = Pick::default();
        t.chosen = (0, None);
        t.state = State::Trouble(trouble);
        self.tell();
    }

    /// The same, with no way back to where nothing is.
    fn enter_again(&mut self, common: &Common) {
        let hope = self.tab_mut().hope.take();
        self.enter(common);
        if self.tab().hope.is_none() {
            self.tab_mut().hope = hope;
        }
    }

    /// Windows' names for kinds have come: the list may go by them.
    pub fn kinds(&mut self, common: &Common) {
        self.dirty = true;
        let t = &mut self.tabs[self.tab];
        if t.sort.by == By::Kind {
            t.arrange(common);
        }
    }

    // What's said

    pub fn say(&mut self, words: String) {
        self.said = Some(words);
        self.dirty = true;
        self.todo.push(Do::Timer(Tick::Said, 6000));
    }

    /// Tells Narrator what the keyboard is on.
    fn tell(&mut self) {
        self.todo.push(Do::Name(self.words()));
    }

    pub fn words(&self) -> String {
        let t = self.tab();
        let folder = side::last(&t.path);
        if let Some(i) = self.in_side {
            return format!("place {}", i + 1);
        }
        match (t.state, t.place()) {
            (State::Trouble(w), _) => format!("{folder}, {}", w.words()),
            (State::Reading, _) => format!("{folder}, reading"),
            (_, Some(p)) => {
                let Some(e) = t.entry(p) else { return folder };
                let kind = if e.folder() { "folder".into() } else { folder::size_words(e.size) };
                let on = if t.pick.has(t.shown[p]) { "selected" } else { "not selected" };
                format!("{}, {kind}, {on}, {} of {}", e.name, p + 1, t.shown.len())
            }
            (_, None) => format!("{folder}, {} items", t.shown.len()),
        }
    }

    // Files

    pub fn path_of(&self, place: usize) -> Option<PathBuf> {
        self.tab().entry(place).map(|e| self.tab().path.join(&*e.name))
    }

    /// The files selected.
    pub fn chosen(&self) -> Vec<PathBuf> {
        let t = self.tab();
        t.pick.list(&t.shown).into_iter().map(|e| t.path.join(&*t.entries[e as usize].name)).collect()
    }

    /// Whether a folder is among what's selected.
    pub fn folder_chosen(&self) -> bool {
        let t = self.tab();
        t.pick.list(&t.shown).into_iter().any(|e| t.entries[e as usize].folder())
    }

    /// Another file is selected, or has the keyboard.
    fn picked(&mut self, show: Option<usize>, at_once: bool) {
        let frame = self.frame;
        let t = self.tab_mut();
        t.count();
        if let Some(p) = show {
            t.to = frame.reveal(p, t.shown.len(), t.to);
            if at_once {
                t.by = t.to;
            }
        }
        self.tell();
        self.follow_peek();
    }

    fn step(&mut self, go: Go, m: Mods, at_once: bool) {
        let t = self.tab_mut();
        let at = t.pick.go(&t.shown, go, m.ctrl, m.shift);
        if at.is_some() {
            self.picked(at, at_once);
        }
    }

    /// Opens what's selected: a folder here, a file with its program.
    pub fn open(&mut self, common: &mut Common) {
        let t = self.tab();
        let list: Vec<(PathBuf, bool)> = t.pick.list(&t.shown).into_iter().map(|e| &t.entries[e as usize]).map(|e| (t.path.join(&*e.name), e.folder())).collect();
        match list.as_slice() {
            [] => {}
            [(path, true)] => {
                let path = path.clone();
                self.go(common, path, None);
            }
            many if many.len() > MOST_OPEN => self.say(format!("{} is too many to open at once", folder::count_words(many.len()))),
            _ => {
                let front = self.tab;
                for (path, is_folder) in list {
                    if is_folder { self.open_tab(common, path, None) } else { self.todo.push(Do::Open(path)) }
                }
                self.show_tab(common, front);
            }
        }
    }

    fn work(&mut self, what: What) {
        let id = self.tab().id;
        self.todo.push(Do::Work(id, what));
    }

    pub fn copy(&mut self, common: &mut Common, cut: bool) {
        let files = self.chosen();
        if files.is_empty() {
            return;
        }
        let n = files.len();
        match common.clip.set(files, cut) {
            Ok(()) => self.say(format!("{} {}", items(n), if cut { "to move" } else { "copied" })),
            Err(_) => self.say("They couldn't be copied: is something else using the clipboard?".into()),
        }
    }

    pub fn paste(&mut self, common: &mut Common) {
        if matches!(self.tab().state, State::Trouble(_)) {
            return;
        }
        let Some((from, cut)) = common.clip.get() else { return self.say("There are no files to paste".into()) };
        let to = self.tab().path.clone();
        if cut {
            // Where they already are there's nothing to move.
            if from.iter().all(|p| p.parent() == Some(&to)) {
                common.clip.moved();
                self.dirty = true;
                return;
            }
            common.clip.moved();
            self.work(What::Move { from, to });
        } else {
            self.work(What::Copy { from, to });
        }
    }

    /// To the Recycle Bin, or `good`: for good, which Windows asks about.
    pub fn delete(&mut self, good: bool) {
        let files = self.chosen();
        if !files.is_empty() {
            self.close_peek();
            self.work(if good { What::Erase(files) } else { What::Bin(files) });
        }
    }

    pub fn new_folder(&mut self) {
        if matches!(self.tab().state, State::Whole | State::Part) {
            let at = self.tab().path.clone();
            let name = ops::new_name(&at);
            self.tab_mut().filter.clear();
            self.work(What::Folder { at, name });
        }
    }

    pub fn undo(&mut self, undo: &mut Vec<Record>) {
        if self.undoing {
            return;
        }
        match undo.pop() {
            Some(r) => {
                self.undoing = true;
                self.work(What::Undo(r));
            }
            None => self.say("There's nothing to undo".into()),
        }
    }

    /// A job this window asked for has ended.
    pub fn done(&mut self, common: &Common, tab: u64, d: Done, undo: &mut Vec<Record>) {
        if let Some(was) = d.undone {
            self.say(format!("{was} undone"));
        }
        if let Some(t) = d.trouble {
            self.say(t);
        }
        self.undoing = false;
        let made_folder = d.undo.as_ref().is_some_and(|u| u.was == "New folder");
        if let Some(r) = d.undo {
            undo.push(r);
            if undo.len() > 50 {
                undo.remove(0);
            }
        }
        if self.tab().id == tab {
            let here = self.tab().path.clone();
            let names: Vec<String> = d.made.iter().filter(|p| p.parent().is_some_and(|f| side::same(f, &here))).map(|p| side::last(p)).collect();
            if !names.is_empty() {
                self.hope(names, made_folder);
            }
            self.arrange_again(common);
            self.reload(common);
        }
    }

    // Typing

    /// The name of the file the keyboard is on, to change.
    pub fn rename(&mut self) {
        let Some(place) = self.tab().place() else { return };
        let frame = self.frame;
        let t = self.tab_mut();
        t.pick.only(t.shown[place]);
        t.count();
        t.to = frame.reveal(place, t.shown.len(), t.to);
        t.by = t.to;
        let Some(e) = self.tab().entry(place) else { return };
        let name = e.name.to_string();
        let stem: usize = name[..folder::stem(&name, e.folder())].encode_utf16().count();
        self.begin(Field::Name, Some(name.clone()), name, (0, stem));
    }

    pub fn type_path(&mut self) {
        let text = self.tab().path.to_string_lossy().into_owned();
        let len = text.encode_utf16().count();
        self.begin(Field::Path, None, text, (0, len));
    }

    pub fn type_filter(&mut self) {
        let text = self.tab().filter.clone();
        let len = text.encode_utf16().count();
        self.begin(Field::Filter, None, text, (0, len));
    }

    fn begin(&mut self, field: Field, of: Option<String>, text: String, select: (usize, usize)) {
        self.end_typing();
        self.close_peek();
        self.typing = Some((field, of));
        self.dirty = true;
        if let Some(at) = self.typing_at() {
            self.todo.push(Do::Type(Typing { field, at, text, select }));
        }
    }

    /// Where the box for typing is now.
    pub fn typing_at(&self) -> Option<Rect> {
        let (field, of) = self.typing.as_ref()?;
        Some(match field {
            Field::Path => Rect::new(self.frame.path.x + 10.0, self.frame.path.y, self.frame.path.w - 20.0, self.frame.path.h),
            Field::Filter => Rect::new(self.frame.filter.x + 30.0, self.frame.filter.y, self.frame.filter.w - 58.0, self.frame.filter.h),
            Field::Name => {
                let t = self.tab();
                let place = t.shown.iter().position(|e| Some(&*t.entries[*e as usize].name) == of.as_deref())?;
                self.name_rect(place)
            }
        })
    }

    /// Where a file's name is drawn.
    pub fn name_rect(&self, place: usize) -> Rect {
        let c = self.frame.cell(place, self.tab().by);
        match self.frame.view {
            View::List => {
                let w = self.frame.columns()[0].map_or(c.w, |n| n.1);
                Rect::new(c.x + 30.0, c.y + 2.0, (w - 36.0).max(60.0), ROW - 4.0)
            }
            View::Grid(_) => Rect::new(c.x + 6.0, c.bottom() - CELL_NAME - CELL_PAD / 2.0 - 3.0, c.w - 12.0, ROW - 4.0),
        }
    }

    /// The box goes along when the file it names does, and away when it's gone.
    fn move_typing(&mut self) {
        if self.typing.is_none() {
            return;
        }
        match self.typing_at() {
            Some(at) => self.todo.push(Do::MoveType(at)),
            None => self.end_typing(),
        }
    }

    /// The box goes, and nothing comes of it.
    pub fn end_typing(&mut self) {
        if self.typing.take().is_some() {
            self.dirty = true;
            self.todo.push(Do::EndType);
        }
    }

    /// Something was typed in the box: the filter goes along.
    pub fn typed(&mut self, common: &Common, text: &str) {
        if matches!(self.typing, Some((Field::Filter, _))) {
            self.set_filter(common, text);
        }
    }

    fn set_filter(&mut self, common: &Common, text: &str) {
        if self.tab().filter == text {
            return;
        }
        self.tab_mut().filter = text.to_string();
        self.arrange_again(common);
        let t = self.tab_mut();
        t.by = 0.0;
        t.to = 0.0;
    }

    fn arrange_again(&mut self, common: &Common) {
        let frame = self.frame;
        let t = self.tab_mut();
        t.arrange(common);
        t.pick.keep_shown(&t.shown);
        t.count();
        let most = frame.most_scroll(t.shown.len());
        t.by = t.by.min(most);
        t.to = t.to.min(most);
    }

    /// Enter in the box, or with `left` something else was clicked. A name
    /// counts either way, as in Explorer; a path only with Enter.
    pub fn enter_typed(&mut self, common: &Common, text: &str, left: bool) {
        let Some((field, of)) = self.typing.clone() else { return };
        match field {
            Field::Name => {
                let was = of.unwrap_or_default();
                match ops::fit_name(text) {
                    Ok(name) if name != was => {
                        let path = self.tab().path.join(&was);
                        self.work(What::Rename { path, name });
                    }
                    Ok(_) => {}
                    Err(why) => {
                        self.say(why.into());
                        if !left {
                            return;
                        }
                    }
                }
                self.end_typing();
            }
            Field::Path => {
                self.end_typing();
                if !left && !text.trim().is_empty() {
                    // ".." and names of folders here count from here.
                    let path = self.tab().path.join(common::typed(text));
                    self.go(common, std::path::absolute(&path).unwrap_or(path), None);
                }
            }
            Field::Filter => {
                self.set_filter(common, text);
                self.end_typing();
                if !left {
                    // Down into what was found.
                    self.step(Go::First, Mods::default(), true);
                }
            }
        }
    }

    /// Esc in the box.
    pub fn leave_typed(&mut self, common: &Common) {
        if matches!(self.typing, Some((Field::Filter, _))) {
            self.set_filter(common, "");
        }
        self.end_typing();
    }

    // The preview

    fn follow_peek(&mut self) {
        if self.peek {
            self.show_peek();
        }
    }

    fn show_peek(&mut self) {
        let Some(place) = self.tab().place() else { return self.close_peek() };
        let Some(path) = self.path_of(place) else { return };
        let Some(e) = self.tab().entry(place) else { return };
        let (name, folder) = (e.name.to_string(), e.folder());
        self.todo.push(Do::Peek { path, name, folder, at: self.frame.cell(place, self.tab().to) });
    }

    pub fn close_peek(&mut self) {
        if std::mem::take(&mut self.peek) {
            let at = self.tabs.get(self.tab).and_then(|t| t.place().map(|p| self.frame.cell(p, t.by)));
            self.todo.push(Do::PeekClose(at));
        }
    }

    // Keys

    /// A key. True when it was for something here.
    pub fn key(&mut self, common: &mut Common, undo: &mut Vec<Record>, key: u16, m: Mods) -> bool {
        if let Some(i) = self.in_side
            && !m.ctrl
            && !m.alt
            && self.side_key(common, i, key)
        {
            return true;
        }
        let across = self.frame.cells().0 as isize;
        let grid = self.tab().view != View::List;
        match (key, m.ctrl, m.alt) {
            (vk::LEFT, false, true) => self.back(common, false),
            (vk::RIGHT, false, true) => self.back(common, true),
            (vk::UP, false, true) => self.up(common),
            (k, false, true) if k == u16::from(b'D') => self.type_path(),
            (_, _, true) => return false,
            (vk::BACK, false, _) => self.back_key(common),
            (vk::UP, _, _) => self.step(if grid { Go::Row(-across) } else { Go::By(-1) }, m, true),
            (vk::DOWN, _, _) => self.step(if grid { Go::Row(across) } else { Go::By(1) }, m, true),
            (vk::LEFT, _, _) if grid => self.step(Go::By(-1), m, true),
            (vk::RIGHT, _, _) if grid => self.step(Go::By(1), m, true),
            (vk::HOME, _, _) => self.step(Go::First, m, false),
            (vk::END, _, _) => self.step(Go::Last, m, false),
            (vk::PRIOR, _, _) => self.step(Go::By(-(self.frame.page() as isize * across)), m, false),
            (vk::NEXT, _, _) => self.step(Go::By(self.frame.page() as isize * across), m, false),
            (vk::RETURN, false, _) => self.open(common),
            (vk::RETURN, true, _) => self.open_in_tab(common),
            (vk::DELETE, false, _) => self.delete(m.shift),
            (vk::F2, false, _) => self.rename(),
            (vk::F3, false, _) => self.type_filter(),
            (vk::F4, false, _) => self.type_path(),
            (vk::F5, false, _) => self.reload(common),
            (vk::APPS, _, _) => self.menu_at_keyboard(),
            (vk::F10, false, _) if m.shift => self.menu_at_keyboard(),
            (vk::ESCAPE, _, _) => self.escape(common),
            (vk::SPACE, true, _) => {
                let t = self.tab_mut();
                t.pick.toggle();
                self.picked(None, true);
            }
            (vk::TAB, true, _) => {
                let n = self.tabs.len();
                self.show_tab(common, (self.tab + if m.shift { n - 1 } else { 1 }) % n);
            }
            (vk::TAB, false, _) if self.frame.side.w > 0.0 && !common.places.is_empty() => {
                let at = common.places.iter().position(|p| side::same(&p.path, &self.tab().path)).unwrap_or(0);
                self.in_side = Some(at);
                self.side_moved(common);
            }
            (k, true, _) => match u8::try_from(k).unwrap_or(0) {
                b'A' => {
                    let t = self.tab_mut();
                    t.pick.all(&t.shown);
                    self.picked(None, true);
                }
                b'C' => self.copy(common, false),
                b'X' => self.copy(common, true),
                b'V' => self.paste(common),
                b'Z' => self.undo(undo),
                b'T' => {
                    let path = self.tab().path.clone();
                    self.open_tab(common, path, None);
                }
                b'W' => self.close_tab(common, self.tab),
                b'N' if m.shift => self.new_folder(),
                b'N' => self.todo.push(Do::Window(self.tab().path.clone())),
                b'L' => self.type_path(),
                b'F' => self.type_filter(),
                b'R' => self.reload(common),
                b'H' => self.turn_hidden(common),
                _ => return false,
            },
            _ => return false,
        }
        // The word typed so far ends: a Space now is the preview's.
        self.word.1 = None;
        true
    }

    /// Backspace goes back, as Explorer's does, and up when there's no back.
    fn back_key(&mut self, common: &Common) {
        if self.tab().can_go(0) { self.back(common, false) } else { self.up(common) }
    }

    fn escape(&mut self, common: &mut Common) {
        if self.peek {
            self.close_peek();
        } else if matches!(self.press, Press::Area { .. }) {
            self.press = Press::None;
            self.todo.push(Do::Capture(false));
            self.dirty = true;
        } else if !self.tab().filter.is_empty() {
            self.set_filter(common, "");
        }
    }

    fn turn_hidden(&mut self, common: &mut Common) {
        common.habits.hidden = !common.habits.hidden;
        self.say(if common.habits.hidden { "Hidden files show" } else { "Hidden files don't show" }.into());
        self.reload(common);
    }

    fn open_in_tab(&mut self, common: &mut Common) {
        if let Some(p) = self.tab().place().filter(|p| self.tab().entry(*p).is_some_and(Entry::folder))
            && let Some(path) = self.path_of(p)
        {
            self.open_tab(common, path, None);
        }
    }

    /// A key while the sidebar has the keyboard.
    fn side_key(&mut self, common: &mut Common, at: usize, key: u16) -> bool {
        let last = common.places.len().saturating_sub(1);
        match key {
            vk::UP => self.in_side = Some(at.saturating_sub(1)),
            vk::DOWN => self.in_side = Some((at + 1).min(last)),
            vk::HOME => self.in_side = Some(0),
            vk::END => self.in_side = Some(last),
            vk::RETURN | vk::SPACE => {
                if let Some(p) = common.places.get(at).map(|p| p.path.clone()) {
                    self.go(common, p, None);
                }
                return true;
            }
            vk::TAB | vk::ESCAPE => {
                self.in_side = None;
                self.dirty = true;
                self.tell();
                return true;
            }
            _ => return false,
        }
        self.side_moved(common);
        true
    }

    fn side_moved(&mut self, common: &Common) {
        self.dirty = true;
        let Some(i) = self.in_side else { return };
        if let Some((r, _)) = side_rows(&common.places).get(i).copied() {
            let h = self.frame.side.h;
            self.side_by = self.side_by.min(r).max(r + SIDE_ROW - h);
        }
        if let Some(p) = common.places.get(i) {
            self.todo.push(Do::Name(format!("{}, {}, {} of {}", p.name, p.group.title(), i + 1, common.places.len())));
        }
    }

    /// A letter: jumps to the next file that starts with what's typed. Space
    /// opens the preview, unless it's within a word.
    pub fn letter(&mut self, c: char) {
        if c.is_control() || self.in_side.is_some() {
            return;
        }
        let now = Instant::now();
        let goes_on = self.word.1.is_some_and(|t| now - t < WORD);
        if c == ' ' && !goes_on {
            if self.peek {
                self.close_peek();
            } else if self.tab().place().is_some() {
                let t = self.tab_mut();
                if t.pick.count() == 0
                    && let Some(e) = t.pick.at
                {
                    t.pick.only(e);
                    t.count();
                }
                self.peek = true;
                self.show_peek();
            }
            return;
        }
        if !goes_on {
            self.word.0.clear();
        }
        self.word.0.push(c);
        self.word.1 = Some(now);
        let word = self.word.0.clone();
        let t = self.tab();
        let at = t.place();
        // One letter again and again goes through all that start with it.
        let again = word.chars().count() > 1 && word.chars().all(|w| w == c);
        let found = if again {
            folder::jump(&t.entries, &t.shown, at.map_or(0, |a| a + 1), &c.to_string())
        } else {
            let from = if word.chars().count() == 1 { at.map_or(0, |a| a + 1) } else { at.unwrap_or(0) };
            folder::jump(&t.entries, &t.shown, from, &word)
        };
        if let Some(p) = found {
            let t = self.tab_mut();
            t.pick.only(t.shown[p]);
            self.picked(Some(p), true);
        }
    }

    /// A turn or press of the dial.
    pub fn dial(&mut self, common: &mut Common, what: nightsky_win::files::Dial) {
        use nightsky_win::files::Dial;
        if self.typing.is_some() {
            return;
        }
        self.in_side = None;
        match what {
            Dial::Left => self.step(Go::By(-1), Mods::default(), true),
            Dial::Right => self.step(Go::By(1), Mods::default(), true),
            Dial::Press => self.open(common),
            Dial::Up => self.up(common),
            Dial::Smaller => self.set_view(common, self.tab().view.step(false)),
            Dial::Larger => self.set_view(common, self.tab().view.step(true)),
        }
    }

    pub fn set_view(&mut self, common: &mut Common, view: View) {
        if view == self.tab().view {
            return;
        }
        self.end_typing();
        common.habits.view = view;
        // What was at the top stays in sight, or what the keyboard is on.
        let top = self.frame.shown(self.tab().shown.len(), self.tab().by).start;
        self.frame = Frame::new(self.frame.w, self.frame.h, view);
        let frame = self.frame;
        let t = self.tab_mut();
        t.view = view;
        let n = t.shown.len();
        let (across, _, h) = frame.cells();
        t.to = ((top / across) as f64 * f64::from(h)).min(frame.most_scroll(n));
        if let Some(p) = t.place() {
            t.to = frame.reveal(p, n, t.to);
        }
        t.by = t.to;
        self.ends.clear();
        self.hover = Hit::Nothing;
        self.follow_peek();
    }

    pub fn sort_by(&mut self, common: &mut Common, by: By) {
        let t = self.tab_mut();
        t.sort = if t.sort.by == by { Sort { by, down: !t.sort.down } } else { Sort { by, down: by.starts_down() } };
        common.habits.sort = t.sort;
        t.arrange(common);
        let at = t.place();
        self.picked(at, true);
        self.move_typing();
    }

    // The pointer

    pub fn hit(&self, common: &Common, x: f32, y: f32) -> Hit {
        let f = &self.frame;
        if x < 0.0 || y < 0.0 || x >= f.w || y >= f.h {
            return Hit::Nothing;
        }
        if y < STRIP {
            if let Some(i) = (0..3).find(|i| f.caption(*i).has(x, y)) {
                return Hit::Caption(i);
            }
            let n = self.tabs.len();
            if let Some(i) = (0..n).find(|i| f.tab(*i, n).has(x, y)) {
                let close = n > 1 && f.tab(i, n).w > 70.0 && Frame::tab_close(f.tab(i, n)).has(x, y);
                return if close { Hit::TabClose(i) } else { Hit::Tab(i) };
            }
            return if f.new_tab(n).has(x, y) { Hit::NewTab } else { Hit::Strip };
        }
        if let Some(i) = (0..3).find(|i| f.button(*i).has(x, y)) {
            return Hit::Button(i);
        }
        if f.path.has(x, y) {
            return self.crumbs.iter().position(|c| c.at.has(x, y)).map_or(Hit::Path, Hit::Crumb);
        }
        if f.filter.has(x, y) {
            return if !self.tab().filter.is_empty() && x > f.filter.right() - 28.0 { Hit::FilterClear } else { Hit::Filter };
        }
        if f.side.has(x, y) {
            let y = y - f.side.y + self.side_by;
            return side_rows(&common.places).iter().position(|(top, _)| y >= *top && y < top + SIDE_ROW).map_or(Hit::Nothing, Hit::Side);
        }
        if f.head.has(x, y) {
            let col = f.columns().iter().position(|c| c.is_some_and(|(left, w)| x >= left && x < left + w));
            return col.map_or(Hit::Nothing, |i| Hit::Head(By::ALL[i]));
        }
        if let Some(i) = (0..2).find(|i| f.way(*i).has(x, y)) {
            return Hit::Way(i);
        }
        if f.files.has(x, y) {
            let t = self.tab();
            let n = t.shown.len();
            if let Some(thumb) = f.thumb(n, t.by)
                && x >= thumb.x
            {
                return if thumb.has(x, y) { Hit::Thumb } else { Hit::Track(y > thumb.y) };
            }
            for place in f.shown(n, t.by) {
                let c = f.cell(place, t.by);
                if !c.has(x, y) {
                    continue;
                }
                if f.view == View::List {
                    let end = self.ends.iter().find(|(p, _)| *p == place).map_or(c.x, |e| e.1);
                    return Hit::File { place, grip: x < end };
                }
                // A picture's cell has room round it that's on no file.
                return if c.inset(4.0).has(x, y) { Hit::File { place, grip: true } } else { Hit::Blank };
            }
            return Hit::Blank;
        }
        Hit::Nothing
    }

    /// A point of the window in the files' own space.
    fn within(&self, x: f32, y: f32) -> (f32, f64) {
        (x, f64::from(y - self.frame.files.y) + self.tab().by)
    }

    pub fn down(&mut self, common: &mut Common, x: f32, y: f32, m: Mods, twice: bool) {
        let hit = self.hit(common, x, y);
        self.pointer = (x, y);
        self.dirty = true;
        if self.in_side.take().is_some() {
            self.tell();
        }
        if !matches!(hit, Hit::Side(_) | Hit::Strip | Hit::Caption(_)) && self.peek && !matches!(hit, Hit::File { .. }) {
            self.close_peek();
        }
        match hit {
            Hit::File { place, .. } if twice && !m.ctrl && !m.shift => {
                let t = self.tab_mut();
                t.pick.only(t.shown[place]);
                self.press = Press::None;
                self.open(common);
            }
            Hit::File { place, grip } => {
                let t = self.tab_mut();
                let on = t.pick.has(t.shown[place]);
                // A click on one of several selected may be the start of
                // dragging them all: the others are let go when it's up.
                let later = on && grip && !m.shift;
                if !later {
                    t.pick.press(&t.shown, place, m.ctrl, m.shift);
                }
                let (px, py) = self.within(x, y);
                self.press = if grip { Press::File { place, x, y, later, ctrl: m.ctrl } } else { Press::Area { x: px, y: py, more: m.ctrl || m.shift, drawn: false } };
                self.todo.push(Do::Capture(true));
                self.picked(None, true);
            }
            Hit::Blank => {
                if !m.ctrl && !m.shift {
                    self.tab_mut().pick.clear();
                    self.picked(None, true);
                }
                let (px, py) = self.within(x, y);
                self.press = Press::Area { x: px, y: py, more: m.ctrl || m.shift, drawn: false };
                self.todo.push(Do::Capture(true));
            }
            Hit::Thumb => {
                let t = self.tab();
                let top = self.frame.thumb(t.shown.len(), t.by).map_or(y, |r| r.y);
                self.press = Press::Thumb { grab: y - top };
                self.todo.push(Do::Capture(true));
            }
            Hit::Track(below) => self.scroll(if below { f64::from(self.frame.files.h) } else { -f64::from(self.frame.files.h) }),
            // A tab comes to the front as it's pressed, as everywhere.
            Hit::Tab(i) => {
                self.show_tab(common, i);
                self.press = Press::On(hit);
            }
            Hit::Strip | Hit::Nothing => {}
            other => {
                self.press = Press::On(other);
                self.todo.push(Do::Capture(true));
            }
        }
    }

    pub fn moved(&mut self, common: &Common, x: f32, y: f32) {
        self.pointer = (x, y);
        match self.press {
            Press::File { place, x: x0, y: y0, later, .. } if (x - x0).abs().max((y - y0).abs()) > DRAG => {
                self.press = Press::None;
                let t = self.tab_mut();
                if !later && !t.pick.has(t.shown[place]) {
                    t.pick.only(t.shown[place]);
                }
                self.close_peek();
                self.todo.push(Do::Capture(false));
                self.todo.push(Do::Drag(self.chosen()));
            }
            Press::Area { x: x0, y: y0, more, drawn } => {
                let (px, py) = self.within(x, y);
                if !drawn {
                    if f64::from((px - x0).abs()).max((py - y0).abs()) <= f64::from(DRAG) {
                        return;
                    }
                    self.press = Press::Area { x: x0, y: y0, more, drawn: true };
                    self.tab_mut().pick.box_begins(more);
                }
                self.draw_box();
            }
            Press::Thumb { grab } => {
                let by = self.frame.scroll_at(self.tab().shown.len(), y - grab);
                let t = self.tab_mut();
                t.by = by;
                t.to = by;
            }
            _ => {
                let hit = self.hit(common, x, y);
                if hit != self.hover {
                    self.hover = hit;
                    self.dirty = true;
                }
            }
        }
    }

    fn draw_box(&mut self) {
        let Press::Area { x, y, drawn: true, .. } = self.press else { return };
        let (px, py) = self.within(self.pointer.0, self.pointer.1);
        let places = self.frame.boxed(self.tab().shown.len(), (x, y), (px, py));
        let t = self.tab_mut();
        t.pick.box_has(&t.shown, places.into_iter());
        t.count();
    }

    /// The box being drawn, in the window.
    pub fn drawn_box(&self) -> Option<Rect> {
        let Press::Area { x, y, drawn: true, .. } = self.press else { return None };
        let f = self.frame.files;
        let y0 = (y - self.tab().by) as f32 + f.y;
        let (px, py) = (self.pointer.0.clamp(f.x, f.right()), self.pointer.1);
        let (top, bottom) = (y0.min(py).max(f.y), y0.max(py).min(f.bottom()));
        Some(Rect::new(x.min(px), top, (px - x).abs(), (bottom - top).max(0.0)))
    }

    pub fn up_at(&mut self, common: &mut Common, x: f32, y: f32) {
        let press = std::mem::take(&mut self.press);
        self.dirty = true;
        if press != Press::None {
            self.todo.push(Do::Capture(false));
        }
        match press {
            Press::File { place, later: true, ctrl, .. } => {
                let t = self.tab_mut();
                if t.shown.get(place).is_some() {
                    if ctrl { t.pick.press(&t.shown, place, true, false) } else { t.pick.only(t.shown[place]) }
                }
                self.picked(None, true);
            }
            Press::Area { drawn: true, .. } => {
                self.tab_mut().pick.box_ends();
                self.picked(None, true);
            }
            Press::On(hit) if hit == self.hit(common, x, y) => self.click(common, hit),
            _ => {}
        }
        self.hover = self.hit(common, x, y);
    }

    fn click(&mut self, common: &mut Common, hit: Hit) {
        match hit {
            Hit::Caption(i) => self.todo.push(Do::Caption(i)),
            Hit::TabClose(i) => self.close_tab(common, i),
            Hit::NewTab => {
                let path = self.tab().path.clone();
                self.open_tab(common, path, None);
            }
            Hit::Button(0) => self.back(common, false),
            Hit::Button(1) => self.back(common, true),
            Hit::Button(_) => self.up(common),
            Hit::Crumb(i) => {
                // The last is this folder: its box opens, as beside it.
                if i + 1 == self.crumbs.len() {
                    self.type_path();
                } else if let Some(c) = self.crumbs.get(i) {
                    let (path, from) = (c.path.clone(), self.crumbs.get(i + 1).map(|c| side::last(&c.path)));
                    self.go(common, path, from);
                }
            }
            Hit::Path => self.type_path(),
            Hit::Filter => self.type_filter(),
            Hit::FilterClear => self.set_filter(common, ""),
            Hit::Side(i) => {
                if let Some(p) = common.places.get(i).map(|p| p.path.clone()) {
                    self.go(common, p, None);
                }
            }
            Hit::Head(by) => self.sort_by(common, by),
            Hit::Way(i) => {
                let view = match (i, self.tab().view) {
                    (0, _) => View::List,
                    (_, View::List) => View::Grid(1),
                    (_, grid) => grid,
                };
                self.set_view(common, view);
            }
            _ => {}
        }
    }

    /// The middle button: a folder in a tab of its own, a tab closed.
    pub fn middle(&mut self, common: &mut Common, x: f32, y: f32) {
        let path = match self.hit(common, x, y) {
            Hit::Tab(i) | Hit::TabClose(i) => return self.close_tab(common, i),
            Hit::File { place, .. } if self.tab().entry(place).is_some_and(Entry::folder) => self.path_of(place),
            Hit::Side(i) => common.places.get(i).map(|p| p.path.clone()),
            Hit::Crumb(i) => self.crumbs.get(i).map(|c| c.path.clone()),
            _ => None,
        };
        if let Some(p) = path {
            self.open_tab(common, p, None);
        }
    }

    /// The mouse's own back and forward.
    pub fn side_button(&mut self, common: &Common, ahead: bool) {
        self.back(common, ahead);
    }

    pub fn right(&mut self, common: &Common, x: f32, y: f32) {
        self.end_typing();
        self.close_peek();
        match self.hit(common, x, y) {
            Hit::File { place, .. } => {
                let t = self.tab_mut();
                if !t.pick.has(t.shown[place]) {
                    t.pick.only(t.shown[place]);
                }
                self.picked(None, true);
                self.ask((x, y));
            }
            Hit::Blank => {
                self.tab_mut().pick.clear();
                self.picked(None, true);
                self.ask((x, y));
            }
            Hit::Side(i) => {
                if let Some(p) = common.places.get(i) {
                    self.todo.push(Do::Menu(Ask { folder: p.path.clone(), items: vec![p.path.clone()], at: (x, y), ours: false }));
                }
            }
            _ => {}
        }
    }

    fn ask(&mut self, at: (f32, f32)) {
        if matches!(self.tab().state, State::Whole | State::Part) {
            let ask = Ask { folder: self.tab().path.clone(), items: self.chosen(), at, ours: true };
            self.todo.push(Do::Menu(ask));
        }
    }

    /// The menu key: by the file the keyboard is on.
    fn menu_at_keyboard(&mut self) {
        self.close_peek();
        let t = self.tab();
        let at = match t.place().filter(|_| t.pick.count() > 0) {
            Some(p) => {
                let c = self.frame.cell(p, t.by);
                (c.x + 40.0, (c.y + c.h * 0.7).clamp(self.frame.files.y, self.frame.files.bottom()))
            }
            None => (self.frame.files.x + 20.0, self.frame.files.y + 20.0),
        };
        self.ask(at);
    }

    /// What was chosen in a menu that isn't Windows' to do.
    pub fn chose(&mut self, common: &mut Common, ask: &Ask, what: Chosen) {
        match what {
            Chosen::Nothing => {}
            Chosen::Open if ask.ours => self.open(common),
            Chosen::Open => self.go(common, ask.folder.clone(), None),
            Chosen::OpenTab | Chosen::OpenWindow => {
                let Some(path) = ask.items.first().cloned() else { return };
                if what == Chosen::OpenTab { self.open_tab(common, path, None) } else { self.todo.push(Do::Window(path)) }
            }
            Chosen::Rename => self.rename(),
            Chosen::Delete { good } => self.delete(good),
            Chosen::Cut => self.copy(common, true),
            Chosen::Copy => self.copy(common, false),
            Chosen::Paste => self.paste(common),
            Chosen::NewFolder => self.new_folder(),
        }
    }

    pub fn drags_thumb(&self) -> bool {
        matches!(self.press, Press::Thumb { .. })
    }

    pub fn left(&mut self) {
        if self.hover != Hit::Nothing {
            self.hover = Hit::Nothing;
            self.dirty = true;
        }
    }

    /// Windows took the pointer away in the middle of something.
    pub fn lost(&mut self) {
        if let Press::Area { drawn: true, .. } = self.press {
            self.tab_mut().pick.box_ends();
        }
        self.press = Press::None;
    }

    fn scroll(&mut self, by: f64) {
        let most = self.frame.most_scroll(self.tab().shown.len());
        let t = self.tab_mut();
        t.to = (t.to + by).clamp(0.0, most);
    }

    /// The wheel, in notches: down is more.
    pub fn wheel(&mut self, common: &mut Common, x: f32, y: f32, notches: f64, ctrl: bool) {
        if ctrl {
            self.set_view(common, self.tab().view.step(notches < 0.0));
        } else if self.frame.side.has(x, y) {
            let tall = side_rows(&common.places).last().map_or(0.0, |(y, _)| y + SIDE_ROW + 8.0);
            self.side_by = (self.side_by + (notches * NOTCH) as f32).clamp(0.0, (tall - self.frame.side.h).max(0.0));
            self.dirty = true;
        } else {
            if matches!(self.typing, Some((Field::Name, _))) {
                self.end_typing();
            }
            self.scroll(notches * NOTCH);
        }
    }

    /// Whether something is moving.
    pub fn moving(&self) -> bool {
        let t = self.tab();
        (t.by - t.to).abs() > 0.01 || self.edge().is_some()
    }

    /// The pointer is past the top or the bottom with a box being drawn, or
    /// files held near them: how fast it scrolls.
    fn edge(&self) -> Option<f64> {
        let f = self.frame.files;
        let y = self.pointer.1;
        let reach = match (self.press, self.drop) {
            (Press::Area { drawn: true, .. }, _) => 0.0,
            (_, Some(Mark::Here | Mark::File(_))) => 24.0,
            _ => return None,
        };
        let past = if y < f.y + reach { y - f.y - reach } else if y > f.bottom() - reach { y - f.bottom() + reach } else { return None };
        let t = self.tab();
        let more = if past < 0.0 { t.by > 0.0 } else { t.by < self.frame.most_scroll(t.shown.len()) };
        more.then_some(f64::from(past.clamp(-60.0, 60.0)) * 20.0)
    }

    /// Moves on by `dt` seconds.
    pub fn advance(&mut self, dt: f32, calm: bool) {
        if let Some(speed) = self.edge() {
            let most = self.frame.most_scroll(self.tab().shown.len());
            let t = self.tab_mut();
            t.by = (t.by + speed * f64::from(dt)).clamp(0.0, most);
            t.to = t.by;
            self.draw_box();
        }
        let t = &mut self.tabs[self.tab];
        let left = t.to - t.by;
        if left != 0.0 {
            t.by = if calm || left.abs() < 0.5 { t.to } else { t.by + left * f64::from(1.0 - (-18.0 * dt).exp()) };
            self.dirty = true;
            self.move_typing();
        }
    }

    pub fn tick(&mut self, common: &Common, what: Tick) {
        self.todo.push(Do::NoTimer(what));
        match what {
            Tick::Spring => {
                if let Some((mark, path)) = self.drop.and_then(|m| Some((m, self.goes_to(common, m)?))) {
                    match mark {
                        Mark::Here => {}
                        Mark::Tab(i) => self.show_tab(common, i),
                        _ => self.go(common, path, None),
                    }
                    self.drop = None;
                }
            }
            Tick::Again => {
                self.tab_mut().again = false;
                self.reload(common);
            }
            Tick::Said => {
                self.said = None;
                self.dirty = true;
            }
            Tick::Slow => {
                if self.tab().state == State::Reading {
                    self.tab_mut().slow = true;
                }
            }
        }
    }

    // Files dragged over

    fn goes_to(&self, common: &Common, mark: Mark) -> Option<PathBuf> {
        match mark {
            Mark::Here => matches!(self.tab().state, State::Whole | State::Part).then(|| self.tab().path.clone()),
            Mark::File(p) => self.path_of(p),
            Mark::Tab(i) => self.tabs.get(i).map(|t| t.path.clone()),
            Mark::Crumb(i) => self.crumbs.get(i).map(|c| c.path.clone()),
            Mark::Side(i) => common.places.get(i).map(|p: &Place| p.path.clone()),
        }
    }

    fn mark_at(&self, common: &Common, x: f32, y: f32) -> Option<Mark> {
        match self.hit(common, x, y) {
            Hit::File { place, grip } if self.tab().entry(place).is_some_and(Entry::folder) && (grip || self.frame.view == View::List) => Some(Mark::File(place)),
            Hit::File { .. } | Hit::Blank | Hit::Head(_) => Some(Mark::Here),
            Hit::Tab(i) | Hit::TabClose(i) => Some(Mark::Tab(i)),
            Hit::Crumb(i) => Some(Mark::Crumb(i)),
            Hit::Side(i) => Some(Mark::Side(i)),
            _ => None,
        }
    }

    /// Files are held over the window: what letting go would do.
    pub fn over(&mut self, common: &Common, (x, y): (f32, f32), files: &[PathBuf], m: Mods, can: (bool, bool)) -> Effect {
        self.pointer = (x, y);
        let mark = self.mark_at(common, x, y);
        let effect = mark.and_then(|k| self.goes_to(common, k)).map_or(Effect::Nothing, |to| data::effect(files, &to, m.ctrl, m.shift, can));
        // Held over a tab, or over a folder, it opens, whatever dropping does.
        if mark != self.drop {
            self.drop = mark;
            self.dirty = true;
            self.todo.push(if matches!(mark, None | Some(Mark::Here)) { Do::NoTimer(Tick::Spring) } else { Do::Timer(Tick::Spring, SPRING) });
        }
        effect
    }

    pub fn away(&mut self) {
        if self.drop.take().is_some() {
            self.dirty = true;
            self.todo.push(Do::NoTimer(Tick::Spring));
        }
    }

    pub fn dropped(&mut self, common: &Common, at: (f32, f32), files: &[PathBuf], m: Mods, can: (bool, bool)) -> Effect {
        let effect = self.over(common, at, files, m, can);
        let to = self.drop.and_then(|k| self.goes_to(common, k));
        self.away();
        if let Some(to) = to {
            match effect {
                Effect::Nothing => {}
                Effect::Copy => self.work(What::Copy { from: files.to_vec(), to }),
                Effect::Move => self.work(What::Move { from: files.to_vec(), to }),
            }
        }
        effect
    }
}

/// Where each place in the sidebar is from its top, and whether its group's
/// name is over it.
pub fn side_rows(places: &[Place]) -> Vec<(f32, bool)> {
    let mut y = 6.0;
    let mut out = Vec::with_capacity(places.len());
    for (i, p) in places.iter().enumerate() {
        let first = i == 0 || places[i - 1].group != p.group;
        if first {
            y += SIDE_HEAD;
        }
        out.push((y, first));
        y += SIDE_ROW;
    }
    out
}

pub fn items(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{} items", folder::count_words(n)) }
}

#[cfg(test)]
#[path = "browser_tests.rs"]
mod tests;
