//! The menu for what's selected in File Explorer or on the desktop. Holding
//! the right button there (or `menu:context` on a key) opens a wheel of six
//! places that are always in the same direction, with the whole menu, Project Night Sky's
//! own lines and Windows', behind More.
//!
//! Whatever goes wrong ends in Windows' own menu: the press that was held back
//! goes out after all. What the menu says is the user's own, and is never logged.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use nightsky_engine::{Action, Effect, Hand, Place as OnWheel};
use nightsky_ipc::menu::{self as ipc, Ask, Column, Kind, Out, Place, Say, Verb, View};
use nightsky_win::hold;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, WM_APP};

use super::menus::About;
use super::work::{Job, Said};
use super::actions::Ran;
use super::{App, TIMER_CONTEXT, channel, locked};
use crate::island::menu::{Line, MenuShow};
use crate::island::{Art, Show};
use crate::log;
use crate::menu_helper::{Heard, Helper};

/// How the hook reaches the app.
pub(super) const WM_APP_HOLD: u32 = WM_APP + 40;
/// How long the helper has to say what's there. Longer, and it's Windows' menu.
const LOOK_MS: u32 = 300;
/// The same for a key, which may have had to start the helper first.
const KEY_LOOK_MS: u32 = 4000;
/// How long it has for the lines of Windows' own menu.
const LINES_MS: u32 = 1500;
/// Project Night Sky's start has better things to do than this for so long.
const WARM_AFTER: Duration = Duration::from_secs(12);

/// Project Night Sky's own lines are numbered from here, past all of Windows'.
const OWN: u32 = 0x2_0000;

/// What a place on the wheel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Verb(Verb),
    Own(Own),
    /// Opens a list at the press.
    List(Part),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    All,
    New,
    View,
    Sort,
}

/// Project Night Sky's own lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Own {
    CopyPath,
    Terminal,
    PinDock,
    PinStart,
    Shelf,
    Wallpaper,
    Cleanup,
    Paste,
    Refresh,
    ViewList,
    SortList,
    View(View),
    SortBy(Column),
    SortDown(bool),
    /// Windows' own menu, drawn by Windows.
    Windows,
}

const VIEWS: [(View, &str); 8] = [
    (View::ExtraLarge, "Extra large icons"),
    (View::Large, "Large icons"),
    (View::Medium, "Medium icons"),
    (View::Small, "Small icons"),
    (View::List, "List"),
    (View::Details, "Details"),
    (View::Tiles, "Tiles"),
    (View::Content, "Content"),
];
const COLUMNS: [(Column, &str); 4] = [(Column::Name, "Name"), (Column::Date, "Date modified"), (Column::Type, "Type"), (Column::Size, "Size")];

impl Own {
    const PLAIN: [Own; 12] = [Own::CopyPath, Own::Terminal, Own::PinDock, Own::PinStart, Own::Shelf, Own::Wallpaper, Own::Cleanup, Own::Paste, Own::Refresh, Own::ViewList, Own::SortList, Own::Windows];

    fn id(self) -> u32 {
        OWN + match self {
            Own::View(v) => 100 + VIEWS.iter().position(|(w, _)| *w == v).unwrap_or(0) as u32,
            Own::SortBy(c) => 200 + COLUMNS.iter().position(|(d, _)| *d == c).unwrap_or(0) as u32,
            Own::SortDown(down) => 300 + u32::from(down),
            plain => Self::PLAIN.iter().position(|o| *o == plain).unwrap_or(0) as u32,
        }
    }

    fn of(id: u32) -> Option<Own> {
        let n = id.checked_sub(OWN)? as usize;
        Some(match n {
            100.. if n < 200 => Own::View(VIEWS.get(n - 100)?.0),
            200.. if n < 300 => Own::SortBy(COLUMNS.get(n - 200)?.0),
            300 => Own::SortDown(false),
            301 => Own::SortDown(true),
            _ => *Self::PLAIN.get(n)?,
        })
    }
}

fn drive_root(path: &str) -> bool {
    path.len() <= 3 && path.as_bytes().get(1) == Some(&b':')
}

/// A disk that comes out: a stick, a card, a disc.
fn comes_out(path: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    const REMOVABLE: u32 = 2;
    const DISC: u32 = 5;
    // SAFETY: the text lives for the call.
    drive_root(path) && matches!(unsafe { GetDriveTypeW(&windows::core::HSTRING::from(path)) }, REMOVABLE | DISC)
}

/// The wheel's seven places clockwise from Cancel, More always at the bottom.
/// One that can't be had for this kind of thing stays empty; one that's only
/// not possible now is greyed, with why.
fn places(p: &Place, comes_out: bool) -> [Option<(Does, OnWheel)>; 7] {
    let place = |does: Does, label: &str, icon: &str| Some((does, OnWheel { label: label.into(), icon: icon.into(), ..OnWheel::default() }));
    let when = |can: bool, it: Option<(Does, OnWheel)>| it.filter(|_| can);
    let unless = |why: Option<&str>, it: Option<(Does, OnWheel)>| it.map(|(does, w)| (does, OnWheel { why_not: why.map(str::to_string), ..w }));
    let open = place(Does::Verb(Verb::Open), "Open", "open");
    let copy = when(p.can.copy, place(Does::Verb(Verb::Copy), "Copy", "copy"));
    let cut = when(p.can.cut, place(Does::Verb(Verb::Cut), "Cut", "cut"));
    let delete = when(p.can.delete, place(Does::Verb(Verb::Delete), "Delete", "bin")).map(|(does, w)| (does, OnWheel { careful: true, ..w }));
    let paste = when(!p.folder.is_empty(), unless((!p.can.paste).then_some("No files copied"), place(Does::Verb(Verb::Paste), "Paste", "paste")));
    let more = place(Does::List(Part::All), "More", "more");
    let path = place(Does::Own(Own::CopyPath), "Copy path", "link");
    let terminal = place(Does::Own(Own::Terminal), "Terminal", "terminal");
    match p.kind {
        Kind::Files => {
            let rename = place(Does::Verb(Verb::Rename), "Rename", "rename");
            let rename = if p.count > 1 { unless(Some("One at a time"), rename) } else { when(p.can.rename, rename) };
            [open, copy, paste, more, delete, cut, rename]
        }
        Kind::Folder => [open, copy, terminal, more, delete, cut, path],
        Kind::Background => [place(Does::List(Part::New), "New", "add"), paste, place(Does::List(Part::View), "View", "view"), more, place(Does::List(Part::Sort), "Sort by", "sort"), terminal, path],
        Kind::Drive => {
            let eject = when(comes_out, place(Does::Verb(Verb::Eject), "Eject", "eject"));
            [open, eject, place(Does::Verb(Verb::Properties), "Properties", "info"), more, place(Does::Own(Own::Cleanup), "Disk cleanup", "cleanup"), path, None]
        }
    }
}

/// What the wheel is called: what's selected, and never its name.
fn title(p: &Place) -> String {
    match p.kind {
        Kind::Files if p.count > 1 => format!("{} items", p.count),
        Kind::Files => "File".into(),
        Kind::Folder => "Folder".into(),
        Kind::Background if p.desktop => "Desktop".into(),
        Kind::Background => "This folder".into(),
        Kind::Drive => "Drive".into(),
    }
}

fn has_ending(path: &str, endings: &[&str]) -> bool {
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| endings.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Something the dock opens: a program or a shortcut to one.
fn is_app(p: &Place) -> bool {
    p.kind == Kind::Files && p.count == 1 && has_ending(&p.path, &["exe", "lnk"])
}

fn view_lines(p: &Place) -> Vec<Line> {
    VIEWS.iter().map(|(v, name)| Line::new(Own::View(*v).id(), name).dot(p.view == Some(*v))).collect()
}

fn sort_lines(p: &Place) -> Vec<Line> {
    let mut lines: Vec<Line> = COLUMNS.iter().map(|(c, name)| Line::new(Own::SortBy(*c).id(), name).dot(p.sort.is_some_and(|(by, _)| by == *c))).collect();
    lines.push(Line::separator());
    for (down, name) in [(false, "Ascending"), (true, "Descending")] {
        lines.push(Line::new(Own::SortDown(down).id(), name).dot(p.sort.is_some_and(|(_, d)| d == down)).off(p.sort.is_none()));
    }
    lines
}

/// Project Night Sky's own lines for what's selected, before Windows'.
fn own_lines(p: &Place, shelf: bool, on_start: bool) -> Vec<Line> {
    let line = |own: Own, name: &str, icon: &'static str| Line::new(own.id(), name).icon(icon);
    let mut lines = Vec::new();
    if p.kind == Kind::Background {
        lines.push(line(Own::ViewList, "View", "view").behind(view_lines(p)));
        lines.push(line(Own::SortList, "Sort by", "sort").behind(sort_lines(p)));
        lines.push(line(Own::Refresh, "Refresh", "refresh"));
        lines.push(Line::separator());
        lines.push(line(Own::Paste, "Paste", "paste").off(!p.can.paste));
    }
    lines.push(line(Own::CopyPath, if p.count > 1 { "Copy paths" } else { "Copy path" }, "link"));
    if p.kind != Kind::Files {
        lines.push(line(Own::Terminal, "Open Terminal here", "terminal"));
    }
    if is_app(p) {
        lines.push(line(Own::PinDock, "Pin to dock", "dock"));
        if !on_start {
            lines.push(line(Own::PinStart, "Pin to Start", "pin"));
        }
    }
    if shelf && matches!(p.kind, Kind::Files | Kind::Folder) {
        lines.push(line(Own::Shelf, "Send to shelf", "shelf"));
    }
    if p.kind == Kind::Files && p.count == 1 && nightsky_win::wallpaper::is_picture(std::path::Path::new(&p.path)) {
        lines.push(line(Own::Wallpaper, "Set as wallpaper", "wallpaper"));
    }
    lines
}

/// Lines of Windows' own menu Project Night Sky has its own of, right above: opening
/// Windows Terminal, and setting the wallpaper (its own has the transitions).
fn ours_instead(l: &ipc::Line) -> bool {
    matches!(l.verb.as_str(), "{9f156763-7844-4dc4-b2b1-901f640f5155}" | "setdesktopwallpaper")
}

/// Windows' own lines as Project Night Sky's menu shows them, with what's been read of
/// the lines behind them so far.
fn windows_lines(lines: &[ipc::Line], behind: &HashMap<u32, Vec<ipc::Line>>) -> Vec<Line> {
    lines
        .iter()
        .filter(|l| !ours_instead(l))
        .map(|l| {
            if l.id == 0 {
                return Line::separator();
            }
            let line = Line::new(l.id, &l.text).off(l.off);
            let line = if l.dot { line.dot(true) } else { line.tick(l.tick) };
            if l.more { line.behind(behind.get(&l.id).map(|b| windows_lines(b, behind)).unwrap_or_default()) } else { line }
        })
        .collect()
}

/// Arguments that open Windows Terminal in a folder. `;` starts its next
/// command, and a backslash before the closing quote would escape it.
fn terminal_args(folder: &str) -> String {
    let folder = folder.replace(';', "\\;");
    if folder.ends_with('\\') { format!("-d \"{folder}.\"") } else { format!("-d \"{folder}\"") }
}

fn powershell_args(folder: &str) -> String {
    format!("-NoExit -Command \"Set-Location -LiteralPath '{}'\"", folder.replace('\'', "''"))
}

/// Paths as they go on the clipboard: one a line, as they are.
fn as_text(paths: &[String]) -> String {
    paths.join("\r\n")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The helper was asked what's there.
    Looking,
    /// The wheel is up.
    Wheel,
    /// A list was chosen before its lines had come.
    Waiting(Part),
    /// The list is up.
    List,
    /// Something was chosen, and is being done.
    Doing,
}

struct Now {
    id: u32,
    /// The right button is held for it, so there's a press to give back.
    hold: bool,
    /// Where it was pressed, and so where a list opens.
    at: (i32, i32),
    /// The button came up already.
    up: bool,
    stage: Stage,
    place: Option<Place>,
    does: Vec<Option<Does>>,
    lines: Option<Vec<ipc::Line>>,
    behind: HashMap<u32, Vec<ipc::Line>>,
    full: bool,
    icons: Vec<(u32, Arc<Art>)>,
    /// The list's number, once it's open.
    list: Option<u32>,
    /// What's being done: its name and icon for the island.
    doing: (String, String),
    /// What the paths are wanted for.
    own: Option<Own>,
    /// The helper that knows of it has ended.
    lost: bool,
}

#[derive(Default)]
pub(super) struct Context {
    helper: Option<Helper>,
    /// It has read its first menu, so a look is quick.
    ready: bool,
    watching: bool,
    last: u32,
    now: Option<Now>,
}

impl App {
    /// Watches for the hold while it's wanted, and has the helper ready for it.
    pub(super) fn sync_hold(&mut self) {
        let c = self.engine.config();
        let on = c.controls.hold_menu && c.island.enabled && !self.paused() && Helper::exe().is_some();
        hold::watch_hold(on, self.hwnd.0 as isize, WM_APP_HOLD);
        hold::stand_aside(self.focus.front.game && self.engine.config().settings.game_guard);
        if on && !std::mem::replace(&mut self.context.watching, on) {
            if let Some(h) = self.menu_helper() {
                h.warm(WARM_AFTER);
            }
        }
        self.context.watching = on;
    }

    fn menu_helper(&mut self) -> Option<Helper> {
        if self.context.helper.is_none() {
            self.context.helper = Helper::exe().and_then(|exe| Helper::new(exe, channel::enqueue_menu_helper));
        }
        self.context.helper.clone()
    }

    /// The right button, held over files or the desktop.
    pub(super) fn on_hold(&mut self, event: hold::Event) {
        let now = self.now();
        match event {
            hold::Event::Held(x, y) => self.hold_began(x, y),
            hold::Event::Up => {
                if let Some(n) = self.context.now.as_mut().filter(|n| n.hold) {
                    n.up = true;
                    if n.stage == Stage::Wheel {
                        let effects = self.engine.let_go(now);
                        self.apply(effects);
                    }
                }
            }
            hold::Event::Scroll(far) if self.engine.places_open() => self.scroll_notches(far, now),
            hold::Event::Left if self.engine.places_open() => self.press_for(Hand::Mouse, nightsky_protocol::Control::KnobPress, now),
            hold::Event::Other if self.engine.places_open() => {
                let effects = self.engine.quiet();
                self.apply(effects);
            }
            // Nothing is open for it: the way up was never heard.
            hold::Event::Scroll(_) | hold::Event::Left | hold::Event::Other if self.context.now.is_none() => hold::over(),
            hold::Event::Scroll(_) | hold::Event::Left | hold::Event::Other => {}
        }
        self.schedule_tick();
    }

    fn hold_began(&mut self, x: i32, y: i32) {
        self.context_drop();
        let top = hold::files_at(x, y);
        let busy = locked() || self.paused() || self.engine.modal() || crate::fullscreen::busy() || !self.context.ready;
        let Some(top) = top.filter(|_| !busy) else { return hold::give_back() };
        self.context_look(top, Some((x, y)), (x, y), true);
    }

    /// `menu:context`: for what's selected in the Explorer window, or on the
    /// desktop, in front.
    pub(super) fn context_for_selection(&mut self) -> Result<(), String> {
        let front = nightsky_win::window::front().filter(|w| ["CabinetWClass", "Progman", "WorkerW"].contains(&nightsky_win::focus::class(*w).as_str()));
        let Some(top) = front else { return Err("It's for File Explorer and the desktop".into()) };
        let (left, t, right, bottom) = nightsky_win::window::frame(top);
        let (x, y) = super::menus::pointer();
        let at = if (left..right).contains(&x) && (t..bottom).contains(&y) { (x, y) } else { ((left + right) / 2, (t + bottom) / 2) };
        self.context_drop();
        if self.menu_helper().is_none() {
            return Err("Project Night Sky's menu helper is missing".into());
        }
        self.context_look(top, None, at, false);
        Ok(())
    }

    fn context_look(&mut self, top: isize, press: Option<(i32, i32)>, at: (i32, i32), hold: bool) {
        let Some(helper) = self.menu_helper() else {
            if hold {
                hold::give_back();
            }
            return;
        };
        self.context.last = self.context.last.wrapping_add(1).max(1);
        let id = self.context.last;
        self.context.now = Some(Now {
            id,
            hold,
            at,
            up: false,
            stage: Stage::Looking,
            place: None,
            does: Vec::new(),
            lines: None,
            behind: HashMap::new(),
            full: false,
            icons: Vec::new(),
            list: None,
            doing: Default::default(),
            own: None,
            lost: false,
        });
        helper.ask(Ask::Look { id, top, at: press });
        self.later(TIMER_CONTEXT, if self.context.ready { LOOK_MS } else { KEY_LOOK_MS });
        // As a press there would: renaming, and what opens, belong in front.
        if hold && nightsky_win::window::front() != Some(top) {
            nightsky_win::focus::bring_forward_now(top);
        }
    }

    fn context_timer_off(&self) {
        // SAFETY: a timer on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_CONTEXT) };
    }

    /// The helper had its time.
    pub(super) fn context_due(&mut self) {
        self.context_timer_off();
        if !self.context.now.as_ref().is_some_and(|n| matches!(n.stage, Stage::Looking | Stage::Waiting(_))) {
            return;
        }
        self.context.ready = false;
        if let Some(h) = &self.context.helper {
            h.replace();
        }
        self.context_windows();
    }

    /// Project Night Sky has no menu for it: Windows' own, where there was a press to ask
    /// for one, else a word about it.
    fn context_windows(&mut self) {
        self.context_timer_off();
        let Some(n) = self.context.now.take() else { return };
        if !n.hold {
            let reason = if n.place.is_some() || n.stage != Stage::Looking { "Windows' menu didn't answer" } else { "Nothing here has a menu" };
            self.island.show(Show::Failed { label: "Menu".into(), reason: reason.into() });
        } else if n.stage == Stage::Looking {
            hold::give_back();
        } else {
            hold::right_click(n.at.0, n.at.1);
        }
    }

    /// Nothing more comes of what's open.
    fn context_drop(&mut self) {
        self.context_timer_off();
        let Some(n) = self.context.now.take() else { return };
        if n.stage == Stage::Looking && n.hold {
            hold::give_back();
        }
        if let (Some(h), true) = (&self.context.helper, n.stage != Stage::Doing) {
            h.ask(Ask::Drop { id: n.id });
        }
    }

    /// The wheel closed with nothing chosen.
    pub(super) fn context_tidy(&mut self) {
        if self.context.now.as_ref().is_some_and(|n| n.stage == Stage::Wheel) && !self.engine.places_open() {
            self.context_drop();
        }
    }

    /// What the helper said.
    pub(super) fn on_menu_helper(&mut self, heard: Heard) {
        let say = match heard {
            Heard::Said(say) => say,
            Heard::Lost => return self.context_lost(),
        };
        if matches!(say, Say::Ready) {
            self.context.ready = true;
            return;
        }
        let id = match &say {
            Say::Ready => 0,
            Say::Looked { id, .. } | Say::Lines { id, .. } | Say::Full { id } | Say::Icon { id, .. } | Say::Paths { id, .. } | Say::Ran { id, .. } => *id,
        };
        let Some(n) = self.context.now.as_mut().filter(|n| n.id == id) else { return };
        match say {
            Say::Ready => {}
            Say::Looked { place, .. } if n.stage == Stage::Looking => match place {
                Some(place) => self.context_wheel(place),
                None => self.context_windows(),
            },
            Say::Looked { .. } => {}
            Say::Lines { behind: 0, lines, .. } => {
                n.lines = Some(lines);
                self.context_waiting();
            }
            Say::Lines { behind, lines, .. } => {
                n.behind.insert(behind, lines);
                if let (Some(menu), Some(lines)) = (n.list, n.behind.get(&behind)) {
                    let lines = windows_lines(lines, &n.behind);
                    self.island.show(Show::Menu(MenuShow::Fill { id: menu, line: behind, lines }));
                }
                self.context_waiting();
            }
            Say::Full { .. } => {
                n.full = true;
                self.context_waiting();
            }
            Say::Icon { line, picture, .. } => {
                let art = Arc::new(Art { pixels: picture.pixels, width: picture.width, height: picture.height });
                if let Some(menu) = n.list {
                    self.island.show(Show::Menu(MenuShow::Icon { id: menu, line, art: art.clone() }));
                }
                n.icons.push((line, art));
            }
            Say::Paths { paths, .. } => {
                let own = n.own.take();
                self.context_drop();
                if let Some(own) = own {
                    self.own_done(own, paths);
                }
            }
            Say::Ran { out, .. } => {
                let (stage, doing) = (n.stage, std::mem::take(&mut n.doing));
                match stage {
                    Stage::Doing => {
                        self.context_ran(out, doing);
                        self.context.now = None;
                    }
                    // It couldn't read Windows' menu.
                    Stage::Waiting(_) => self.context_windows(),
                    _ => n.lines = Some(Vec::new()),
                }
            }
        }
    }

    fn context_lost(&mut self) {
        self.context.ready = false;
        let Some(n) = self.context.now.as_mut() else { return };
        match n.stage {
            Stage::Looking | Stage::Waiting(_) => self.context_windows(),
            Stage::Wheel | Stage::List => n.lost = true,
            Stage::Doing => {
                let label = std::mem::take(&mut n.doing).0;
                self.context.now = None;
                self.island.show(Show::Failed { label: if label.is_empty() { "Menu".into() } else { label }, reason: "Windows' menu stopped working".into() });
            }
        }
    }

    /// What's there is known: its wheel opens.
    fn context_wheel(&mut self, place: Place) {
        self.context_timer_off();
        let seven = places(&place, comes_out(&place.path));
        let name = title(&place);
        let now = self.now();
        let Some(n) = self.context.now.as_mut() else { return };
        n.does = seven.iter().map(|p| p.as_ref().map(|(does, _)| *does)).collect();
        n.place = Some(place);
        n.stage = Stage::Wheel;
        let (id, held, hold, at) = (n.id, n.hold && !n.up, n.hold, n.at);
        let hand = if hold { Hand::Mouse } else { self.engine.hand() };
        let effects = self.engine.open_places(hand, &name, seven.into_iter().map(|p| p.map(|(_, w)| w)).collect(), held, now);
        self.apply(effects);
        if hold {
            self.aim.start_at(at);
            self.sync_aim();
        }
        self.schedule_tick();
        // The whole menu is read while the wheel is looked at, for More and New.
        if let Some(h) = &self.context.helper {
            h.ask(Ask::Menu { id });
        }
    }

    /// A place on the wheel was chosen.
    pub(super) fn context_placed(&mut self, place: usize) {
        let Some(n) = self.context.now.as_mut().filter(|n| n.stage == Stage::Wheel) else { return };
        let Some(does) = n.does.get(place).copied().flatten() else { return self.context_drop() };
        match does {
            Does::Verb(verb) => self.context_verb(verb),
            Does::Own(own) => self.context_own(own),
            Does::List(part) => {
                n.stage = Stage::Waiting(part);
                if n.lost && matches!(part, Part::All | Part::New) {
                    return self.context_windows();
                }
                self.later(TIMER_CONTEXT, LINES_MS);
                self.context_waiting();
            }
        }
    }

    fn context_verb(&mut self, verb: Verb) {
        let (name, icon) = match verb {
            Verb::Open => ("Open", "open"),
            Verb::Copy => ("Copied", "copy"),
            Verb::Cut => ("Cut", "cut"),
            Verb::Paste => ("Pasted", "paste"),
            Verb::Delete => ("In the Recycle Bin", "bin"),
            Verb::Rename => ("Rename", "rename"),
            Verb::Eject => ("Ejected", "eject"),
            Verb::Properties => ("Properties", "info"),
            Verb::Refresh => ("Refresh", "refresh"),
            Verb::View(_) => ("View", "view"),
            Verb::Sort(..) => ("Sort by", "sort"),
        };
        let Some(n) = self.context.now.as_mut() else { return };
        let ask = Ask::Do { id: n.id, verb };
        self.context_ask(ask, (name, icon));
    }

    /// Has the helper do something with what's selected; `Ran` ends it.
    fn context_ask(&mut self, ask: Ask, (name, icon): (&str, &str)) {
        let Some(n) = self.context.now.as_mut() else { return };
        if n.lost {
            self.context.now = None;
            self.island.show(Show::Failed { label: name.into(), reason: "Windows' menu stopped working".into() });
            return;
        }
        n.stage = Stage::Doing;
        n.doing = (name.into(), icon.into());
        if let Some(h) = &self.context.helper {
            nightsky_win::focus::let_forward(h.pid());
            h.ask(ask);
        }
    }

    /// The island says what can't be seen to have happened, and why something didn't.
    fn context_ran(&mut self, out: Out, (label, icon): (String, String)) {
        let quiet = !matches!(icon.as_str(), "copy" | "cut" | "bin" | "eject");
        let reason = match out {
            Out::Done if quiet => return,
            Out::Done => return self.island.show(Show::Did { icon, label }),
            Out::Stopped => return,
            Out::Gone => "It isn't there any more".to_string(),
            Out::CantRecycle => "It can't go to the Recycle Bin, so it wasn't deleted".to_string(),
            Out::Failed(code) => {
                log::warn(format!("menu: it failed with 0x{code:08X}"));
                "Windows couldn't do it".to_string()
            }
        };
        let label = match icon.as_str() {
            "copy" => "Copy".into(),
            "bin" => "Delete".into(),
            "paste" => "Paste".into(),
            "eject" => "Eject".into(),
            _ if label.is_empty() => "Menu".into(),
            _ => label,
        };
        self.island.show(Show::Failed { label, reason });
    }

    /// A list that was chosen opens once its lines are there.
    fn context_waiting(&mut self) {
        let shelf = self.engine.config().island.shelf;
        let Some((part, place)) = self.context.now.as_ref().and_then(|n| if let Stage::Waiting(part) = n.stage { Some((part, n.place.clone()?)) } else { None }) else { return };
        let on_start = part == Part::All && is_app(&place) && self.pinned_on_start(&place.path);
        let Some(n) = self.context.now.as_mut() else { return };
        let (name, lines) = match part {
            Part::View => ("View", view_lines(&place)),
            Part::Sort => ("Sort by", sort_lines(&place)),
            Part::New => {
                let made = n.behind.values().find(|lines| lines.iter().any(|l| l.verb == "newfolder"));
                match made {
                    Some(lines) => ("New", windows_lines(lines, &n.behind)),
                    None if n.full => return self.context_windows(),
                    None => return,
                }
            }
            Part::All => {
                let Some(theirs) = &n.lines else { return };
                let mut lines = own_lines(&place, shelf, on_start);
                lines.push(Line::separator());
                lines.extend(windows_lines(theirs, &n.behind));
                if n.hold {
                    lines.push(Line::separator());
                    lines.push(Line::new(Own::Windows.id(), "Windows' own menu"));
                }
                ("Menu", lines)
            }
        };
        n.stage = Stage::List;
        let (id, at, icons) = (n.id, n.at, n.icons.clone());
        self.context_timer_off();
        let pid = self.context.helper.as_ref().map_or(0, Helper::pid);
        let menu = self.open_menu(About::Context(id), name, at, lines, pid);
        for (line, art) in icons {
            self.island.show(Show::Menu(MenuShow::Icon { id: menu, line, art }));
        }
        if let Some(n) = self.context.now.as_mut() {
            n.list = Some(menu);
        }
    }

    /// The list couldn't be shown.
    pub(super) fn context_native(&mut self, id: u32) {
        if self.context.now.as_ref().is_some_and(|n| n.id == id) {
            self.context_windows();
        }
    }

    /// The list went with nothing chosen.
    pub(super) fn context_closed(&mut self, id: u32) {
        if self.context.now.as_ref().is_some_and(|n| n.id == id) {
            self.context_drop();
        }
    }

    /// A line of the list was chosen.
    pub(super) fn context_chosen(&mut self, id: u32, line: u32) {
        if self.context.now.as_ref().is_none_or(|n| n.id != id) {
            return;
        }
        match Own::of(line) {
            Some(own) => self.context_own(own),
            None => self.context_ask(Ask::Run { id, line }, ("", "")),
        }
    }

    fn context_own(&mut self, own: Own) {
        let Some(n) = self.context.now.as_mut() else { return };
        let Some(place) = n.place.clone() else { return };
        match own {
            Own::Paste => self.context_verb(Verb::Paste),
            Own::Refresh => self.context_verb(Verb::Refresh),
            Own::View(v) => self.context_verb(Verb::View(v)),
            Own::SortBy(by) => self.context_verb(Verb::Sort(by, place.sort.is_some_and(|(_, down)| down))),
            Own::SortDown(down) => self.context_verb(Verb::Sort(place.sort.map_or(Column::Name, |(by, _)| by), down)),
            Own::ViewList | Own::SortList => self.context_drop(),
            Own::Windows => self.context_windows(),
            // Every path selected, not only the first, which is known here.
            Own::CopyPath | Own::Shelf if place.count > 1 => {
                n.own = Some(own);
                let id = n.id;
                self.context_ask(Ask::Paths { id }, ("Copy paths", "link"));
            }
            _ => {
                self.context_drop();
                self.own_done(own, vec![place.path]);
            }
        }
    }

    /// Project Night Sky's own line, with what it's for.
    fn own_done(&mut self, own: Own, paths: Vec<String>) {
        let Some(first) = paths.first().filter(|p| !p.is_empty()).cloned() else { return };
        let name = || std::path::Path::new(&first).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        match own {
            Own::CopyPath => self.start_copy(&as_text(&paths), if paths.len() > 1 { "Copied the paths" } else { "Copied the path" }),
            Own::Terminal => {
                let (target, args) = match windows_terminal() {
                    Some(wt) => (wt, terminal_args(&first)),
                    None => ("powershell.exe".to_string(), powershell_args(&first)),
                };
                self.work.send(Job::Open { target, args: Some(args), said: Said::naming(Some(("Terminal".into(), "terminal".into())), &Action::None) });
            }
            Own::Cleanup => {
                let letter: String = first.chars().take(2).collect();
                self.work.send(Job::Open { target: "cleanmgr.exe".into(), args: Some(format!("/d {letter}")), said: Said::naming(Some(("Disk cleanup".into(), "cleanup".into())), &Action::None) });
            }
            Own::PinDock => {
                let label = if self.pin_from_start(&name(), &first) { format!("{} is on the dock", name()) } else { format!("{} was on the dock", name()) };
                self.island.show(Show::Did { icon: "pin".into(), label });
            }
            Own::PinStart => {
                self.pin_on_start(&name(), &first);
                self.island.show(Show::Did { icon: "pin".into(), label: format!("{} is on Start", name()) });
            }
            Own::Shelf => self.island.show(Show::Shelve(paths)),
            Own::Wallpaper => {
                let did = Some(("Wallpaper".to_string(), "wallpaper".to_string()));
                if let Ran::Failed(reason) = self.run(Action::Wallpaper(Some(first)), did) {
                    self.island.show(Show::Failed { label: "Wallpaper".into(), reason });
                }
            }
            _ => {}
        }
    }
}

/// Windows Terminal's own command, where it's installed.
fn windows_terminal() -> Option<String> {
    let wt = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Microsoft\\WindowsApps\\wt.exe");
    // It's a link to a packaged program, which only says that it's there.
    std::fs::symlink_metadata(&wt).is_ok().then(|| wt.display().to_string())
}

/// Whether these effects opened or closed a wheel, so what's behind the menu's
/// may have to go.
pub(super) fn touches_wheel(effects: &[Effect]) -> bool {
    effects.iter().any(|e| matches!(e, Effect::WheelClosed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightsky_ipc::menu::Can;

    fn place(kind: Kind) -> Place {
        let (path, count) = match kind {
            Kind::Files => ("C:\\made up\\a.txt", 1),
            Kind::Folder => ("C:\\made up\\b", 1),
            Kind::Background => ("C:\\made up", 0),
            Kind::Drive => ("E:\\", 1),
        };
        let can = Can { copy: true, cut: true, delete: true, rename: true, paste: true };
        Place { kind, count, path: path.into(), folder: "C:\\made up".into(), desktop: false, can, view: Some(View::Details), sort: Some((Column::Date, true)) }
    }

    fn names(p: &Place, comes_out: bool) -> Vec<String> {
        places(p, comes_out).iter().map(|x| x.as_ref().map_or("-".into(), |(_, w)| if w.why_not.is_some() { format!("({})", w.label) } else { w.label.clone() })).collect()
    }

    #[test]
    fn every_kind_has_its_places_and_more_is_at_the_bottom() {
        assert_eq!(names(&place(Kind::Files), false), ["Open", "Copy", "Paste", "More", "Delete", "Cut", "Rename"]);
        assert_eq!(names(&place(Kind::Folder), false), ["Open", "Copy", "Terminal", "More", "Delete", "Cut", "Copy path"]);
        assert_eq!(names(&place(Kind::Background), false), ["New", "Paste", "View", "More", "Sort by", "Terminal", "Copy path"]);
        assert_eq!(names(&place(Kind::Drive), true), ["Open", "Eject", "Properties", "More", "Disk cleanup", "Copy path", "-"]);
    }

    #[test]
    fn what_cant_be_had_leaves_a_gap_and_nothing_moves() {
        let mut p = place(Kind::Files);
        p.can = Can::default();
        assert_eq!(names(&p, false), ["Open", "-", "(Paste)", "More", "-", "-", "-"]);
        p.can = place(Kind::Files).can;
        p.count = 3;
        assert_eq!(names(&p, false)[6], "(Rename)");
        assert_eq!(title(&p), "3 items");
        assert_eq!(names(&place(Kind::Drive), false)[1], "-", "a disk that stays in");
    }

    #[test]
    fn only_delete_is_careful() {
        for kind in [Kind::Files, Kind::Folder, Kind::Background, Kind::Drive] {
            for (does, w) in places(&place(kind), true).into_iter().flatten() {
                assert_eq!(w.careful, does == Does::Verb(Verb::Delete), "{}", w.label);
            }
        }
    }

    #[test]
    fn a_line_of_our_own_is_known_by_its_number_and_never_windows() {
        let all = Own::PLAIN.into_iter().chain(VIEWS.iter().map(|(v, _)| Own::View(*v))).chain(COLUMNS.iter().map(|(c, _)| Own::SortBy(*c))).chain([Own::SortDown(false), Own::SortDown(true)]);
        let mut ids = Vec::new();
        for own in all {
            assert_eq!(Own::of(own.id()), Some(own));
            assert!(!ids.contains(&own.id()));
            ids.push(own.id());
        }
        for theirs in [0, 1, 0x7FFF, 0x1_0001, 0x1_FFFF, OWN + 50, OWN + 108, OWN + 999] {
            assert_eq!(Own::of(theirs), None, "{theirs:#x}");
        }
    }

    fn labels(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|l| if l.is_separator() { "-" } else { l.label.as_str() }).collect()
    }

    #[test]
    fn our_own_lines_fit_what_is_selected() {
        let mut p = place(Kind::Files);
        assert_eq!(labels(&own_lines(&p, true, false)), ["Copy path", "Send to shelf"]);
        p.path = "C:\\made up\\Some App.LNK".into();
        assert_eq!(labels(&own_lines(&p, false, false)), ["Copy path", "Pin to dock", "Pin to Start"]);
        assert_eq!(labels(&own_lines(&p, false, true)), ["Copy path", "Pin to dock"], "it's on Start already");
        p.path = "C:\\made up\\sea.JPG".into();
        assert_eq!(labels(&own_lines(&p, false, false)), ["Copy path", "Set as wallpaper"]);
        p.count = 2;
        assert_eq!(labels(&own_lines(&p, false, false)), ["Copy paths"]);
        assert_eq!(labels(&own_lines(&place(Kind::Folder), true, false)), ["Copy path", "Open Terminal here", "Send to shelf"]);
        let back = own_lines(&place(Kind::Background), true, false);
        assert_eq!(labels(&back), ["View", "Sort by", "Refresh", "-", "Paste", "Copy path", "Open Terminal here"]);
        let marked: Vec<&str> = back[1].sub.as_ref().unwrap().iter().filter(|l| l.mark == crate::island::menu::Mark::Dot).map(|l| l.label.as_str()).collect();
        assert_eq!(marked, ["Date modified", "Descending"]);
    }

    #[test]
    fn windows_lines_keep_their_order_and_fill_in() {
        let line = |id: u32, text: &str, verb: &str, more: bool| ipc::Line { id, text: text.into(), verb: verb.into(), more, ..ipc::Line::default() };
        let theirs = [line(1, "&Open", "open", false), line(2, "Open in Terminal", "{9f156763-7844-4dc4-b2b1-901f640f5155}", false), line(0x1_0001, "Se&nd to", "", true), ipc::Line::default(), line(3, "P&roperties", "properties", false)];
        let mut behind = HashMap::new();
        let shown = windows_lines(&theirs, &behind);
        assert_eq!(labels(&shown), ["Open", "Send to", "-", "Properties"]);
        assert_eq!(shown[1].sub, Some(Vec::new()), "still being read");
        behind.insert(0x1_0001, vec![line(9, "Desktop", "", false)]);
        assert_eq!(labels(windows_lines(&theirs, &behind)[1].sub.as_ref().unwrap()), ["Desktop"]);
    }

    #[test]
    fn a_terminal_opens_in_any_folder() {
        assert_eq!(terminal_args("C:\\made up"), "-d \"C:\\made up\"");
        assert_eq!(terminal_args("E:\\"), "-d \"E:\\.\"", "or the quote would be escaped");
        assert_eq!(terminal_args("C:\\a;b"), "-d \"C:\\a\\;b\"");
        assert_eq!(powershell_args("C:\\it's $here"), "-NoExit -Command \"Set-Location -LiteralPath 'C:\\it''s $here'\"");
    }

    #[test]
    fn paths_are_copied_one_a_line() {
        assert_eq!(as_text(&["C:\\a b".into(), "D:\\c".into()]), "C:\\a b\r\nD:\\c");
    }
}
