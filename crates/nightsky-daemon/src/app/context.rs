//! The menu for what's selected in File Explorer or on the desktop, as a
//! crescent round the pointer. The right button there opens it (or holding it,
//! or `menu:context` on a key). Its options are always the same ones in the
//! same places for a kind of thing; what depends on the programs installed is
//! on the lists behind them, and everything Windows' own menu has is behind
//! More.
//!
//! Whatever goes wrong ends in Windows' own menu: the press that was held back
//! goes out after all. What the menu says is the user's own, and is never logged.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use nightsky_engine::Action;
use nightsky_ipc::menu::{self as ipc, Ask, Column, Kind, Out, Place, Say, Verb, View};
use nightsky_win::hold;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, WM_APP};

use super::menus::About;
use super::work::{Job, Said};
use super::actions::Ran;
use super::{App, TIMER_CONTEXT, channel, locked};
use crate::island::menu::{Hand, Line, MenuShow, Round};
use crate::island::{Art, Show};
use crate::log;
use crate::menu_helper::{Heard, Helper};

/// How the hook reaches the app.
pub(super) const WM_APP_HOLD: u32 = WM_APP + 40;
/// How long the helper has to say what's there. Longer, and it's Windows' menu.
const LOOK_MS: u32 = 300;
/// The same for a key, which may have had to start the helper first.
const KEY_LOOK_MS: u32 = 4000;
/// How long it has for the lines of Windows' own menu, once one was chosen
/// before they had come.
const LINES_MS: u32 = 1500;
/// Project Night Sky's start has better things to do than this for so long.
const WARM_AFTER: Duration = Duration::from_secs(12);

/// Project Night Sky's own lines are numbered from here, past all of Windows'.
const OWN: u32 = 0x2_0000;

/// Project Night Sky's own options and lines.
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
    /// Windows' own menu, drawn by Windows.
    Windows,
    Open,
    OpenWith,
    Admin,
    Cut,
    Copy,
    Rename,
    Delete,
    Eject,
    Properties,
    New,
    Apps,
    More,
    /// The settings page for what the menu looks like.
    Style,
    View(View),
    SortBy(Column),
    SortDown(bool),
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
    const PLAIN: [Own; 25] = [
        Own::CopyPath, Own::Terminal, Own::PinDock, Own::PinStart, Own::Shelf, Own::Wallpaper, Own::Cleanup, Own::Paste, Own::Refresh, Own::ViewList, Own::SortList, Own::Windows,
        Own::Open, Own::OpenWith, Own::Admin, Own::Cut, Own::Copy, Own::Rename, Own::Delete, Own::Eject, Own::Properties, Own::New, Own::Apps, Own::More, Own::Style,
    ];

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

/// What the middle says at rest: what's selected, and never its name.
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

/// A program, or a shortcut.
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

/// Project Night Sky's own lines for what's selected, before Windows' on the whole list.
fn own_lines(p: &Place, known: &Known) -> Vec<Line> {
    let line = |own: Own, name: &str, icon: &'static str| Line::new(own.id(), name).icon(icon);
    let mut lines = vec![line(Own::CopyPath, if p.count > 1 { "Copy paths" } else { "Copy path" }, "link")];
    if p.can.paste && p.kind != Kind::Background {
        lines.push(line(Own::Paste, "Paste here", "paste"));
    }
    if is_app(p) {
        lines.push(line(Own::PinDock, "Pin to dock", "dock"));
        if !known.on_start {
            lines.push(line(Own::PinStart, "Pin to Start", "pin"));
        }
    }
    if known.shelf && matches!(p.kind, Kind::Files | Kind::Folder) {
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

/// What Windows calls what its own lines do, whatever the language. A line
/// that's none of these is another program's.
const WINDOWS_VERBS: [&str; 34] = [
    "open", "openas", "opennewwindow", "opennewtab", "opencontaining", "explore", "find", "edit", "print", "printto", "runas", "runasuser", "cut", "copy", "paste", "pastelink", "link", "delete", "rename", "properties",
    "pintohome", "pintohomefile", "pintostartscreen", "taskbarpin", "previousversions", "setdesktopwallpaper", "rotate90", "rotate270", "extract", "troubleshoot", "eject", "format", "copyaspath", "undo",
];

/// What's known so far of what the options and the lists are made of.
pub(super) struct Known<'a> {
    /// Windows' own menu, and what's behind its lines.
    pub(super) lines: Option<&'a [ipc::Line]>,
    pub(super) behind: &'a HashMap<u32, Vec<ipc::Line>>,
    /// Nothing more of it comes.
    pub(super) full: bool,
    pub(super) shelf: bool,
    pub(super) on_start: bool,
    /// A press opened it, so Windows' own can be had for it instead.
    pub(super) pressed: bool,
}

impl Known<'_> {
    /// The lines behind one of Windows', once they've been read.
    fn of(&self, l: &ipc::Line) -> Option<&[ipc::Line]> {
        self.behind.get(&l.id).map(Vec::as_slice)
    }

    /// Behind which line of Windows' one with this verb is.
    fn behind_with(&self, verb: &str) -> Option<&[ipc::Line]> {
        self.lines?.iter().filter(|l| l.more).filter_map(|l| self.of(l)).find(|sub| sub.iter().any(|l| l.verb == verb))
    }

    fn with_verb(&self, verb: &str) -> Option<&ipc::Line> {
        self.lines?.iter().find(|l| l.verb == verb)
    }

    /// The programs that open it, then Windows' own ways to find another.
    fn open_with(&self) -> Option<Vec<Line>> {
        let sub = self.behind_with("openas").map(|sub| windows_lines(sub, self.behind));
        sub.or_else(|| self.full.then(|| self.with_verb("openas").map(|l| windows_lines(std::slice::from_ref(l), self.behind)).unwrap_or_default()))
    }

    fn new_things(&self) -> Option<Vec<Line>> {
        self.behind_with("newfolder").map(|sub| windows_lines(sub, self.behind)).or(self.full.then(Vec::new))
    }

    /// Lines other programs have put there. Windows keeps its own at the
    /// bottom, from the group with the previous versions or New; a group of
    /// one list alone is one of its own too ("Open with", "Send to"), unless
    /// something on it says otherwise.
    fn apps(&self) -> Option<Vec<Line>> {
        let lines = self.lines?;
        let mut theirs: Vec<ipc::Line> = Vec::new();
        for group in lines.split(|l| l.id == 0).filter(|g| !g.is_empty()) {
            let new = |l: &ipc::Line| self.of(l).is_some_and(|sub| sub.iter().any(|l| l.verb == "newfolder"));
            if group.iter().any(|l| ["previousversions", "cut", "copy", "link", "delete", "properties"].contains(&l.verb.as_str()) || new(l)) {
                break;
            }
            let said = |l: &ipc::Line| !l.verb.is_empty() && !WINDOWS_VERBS.contains(&l.verb.as_str());
            if let [only] = group
                && only.more
                && !self.of(only).is_some_and(|sub| sub.iter().any(said))
            {
                continue;
            }
            theirs.extend(group.iter().filter(|l| !WINDOWS_VERBS.contains(&l.verb.as_str())).cloned());
        }
        Some(windows_lines(&theirs, self.behind))
    }

    /// Everything, ours first.
    fn all(&self, p: &Place) -> Vec<Line> {
        // Ours are ready long before Windows', but then the list would jump.
        let Some(theirs) = self.lines else { return Vec::new() };
        let mut lines = own_lines(p, self);
        lines.push(Line::separator());
        lines.extend(windows_lines(theirs, self.behind));
        let style = p.kind == Kind::Background;
        if style || self.pressed {
            lines.push(Line::separator());
        }
        if style {
            lines.push(Line::new(Own::Style.id(), "Menu style").icon("color_filters"));
        }
        if self.pressed {
            lines.push(Line::new(Own::Windows.id(), "Windows' own menu"));
        }
        lines
    }
}

/// The options round the crescent, the most used first and the one to be
/// careful with last. They keep their places: one that can't be had is greyed
/// and says why.
pub(super) fn options(p: &Place, comes_out: bool, known: &Known) -> Vec<Line> {
    let line = |own: Own, name: &str, icon: &'static str| Line::new(own.id(), name).icon(icon);
    let can = |yes: bool, why: &'static str, l: Line| if yes { l } else { l.not_now(why) };
    let list = |l: Line, lines: Option<Vec<Line>>, none: &'static str| match lines {
        Some(lines) if lines.is_empty() => l.not_now(none),
        lines => l.behind(lines.unwrap_or_default()),
    };
    let counted = |l: Line, lines: Option<Vec<Line>>, none: &'static str| {
        let n = lines.as_ref().map_or(0, |l| l.iter().filter(|l| !l.is_separator()).count());
        list(l, lines, none).count(n)
    };
    let open = line(Own::Open, "Open", if p.kind == Kind::Files { "open_file" } else { "folder" });
    let terminal = line(Own::Terminal, "Terminal", "terminal");
    let cut = can(p.can.cut, "Can't be moved", line(Own::Cut, "Cut", "cut"));
    let copy = can(p.can.copy, "Can't be copied", line(Own::Copy, "Copy", "copy"));
    let rename = can(p.can.rename, if p.count > 1 { "One at a time" } else { "Can't be renamed" }, line(Own::Rename, "Rename", "rename"));
    let delete = can(p.can.delete, "Can't be deleted", line(Own::Delete, "Delete", "bin").careful());
    let apps = counted(line(Own::Apps, "Apps", "component"), known.apps(), "Nothing from apps");
    let more = line(Own::More, "More", "more").behind(known.all(p));
    match p.kind {
        Kind::Files => {
            let second = if is_app(p) {
                can(known.lines.is_none() || known.with_verb("runas").is_some(), "Not for this", line(Own::Admin, "As admin", "shield"))
            } else {
                // Only the programs count, not the ways to find another.
                let with = known.open_with();
                let n = with.as_ref().map_or(0, |l| l.iter().take_while(|l| !l.is_separator()).count());
                list(line(Own::OpenWith, "Open with", "apps"), with, "One kind at a time").count(n)
            };
            vec![open, second, cut, copy, rename, apps, more, delete]
        }
        Kind::Folder => vec![open, terminal, cut, copy, rename, apps, more, delete],
        Kind::Background => vec![
            can(p.can.paste, "No files copied", line(Own::Paste, "Paste", "paste")),
            list(line(Own::New, "New", "add"), known.new_things(), "Not in here"),
            line(Own::ViewList, "View", "view").behind(view_lines(p)),
            line(Own::SortList, "Sort by", "sort").behind(sort_lines(p)),
            line(Own::Refresh, "Refresh", "refresh"),
            terminal,
            apps,
            more,
        ],
        Kind::Drive => {
            let mut lines = vec![open, terminal, line(Own::CopyPath, "Copy path", "link"), line(Own::Cleanup, "Clean up", "cleanup"), line(Own::Properties, "Properties", "info"), apps, more];
            if comes_out {
                lines.push(line(Own::Eject, "Eject", "eject"));
            }
            lines
        }
    }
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
    /// The helper was asked what's there, or has said, and the button hasn't
    /// said yet what it is.
    Looking,
    /// It's on show.
    Open,
    /// Something was chosen, and is being done.
    Doing,
}

struct Now {
    id: u32,
    /// It was the right button, so there's a press to give back.
    press: bool,
    /// Where it was asked for.
    at: (i32, i32),
    /// It's to open once it's known what's there: with the button held, or not.
    go: Option<bool>,
    /// The button came up already.
    up: bool,
    stage: Stage,
    place: Option<Place>,
    comes_out: bool,
    on_start: bool,
    lines: Option<Vec<ipc::Line>>,
    behind: HashMap<u32, Vec<ipc::Line>>,
    full: bool,
    /// What the options were last said to be.
    shown: Vec<Line>,
    /// The menu's number, once it's open.
    menu: Option<u32>,
    /// What's being done: its name and icon for the island.
    doing: (String, String),
    /// What the paths are wanted for.
    own: Option<Own>,
    /// It runs as administrator once Windows' line for that is known.
    admin: bool,
    /// The helper that knows of it has ended.
    lost: bool,
}

impl Now {
    fn options(&self, shelf: bool) -> Vec<Line> {
        let known = Known { lines: self.lines.as_deref(), behind: &self.behind, full: self.full, shelf, on_start: self.on_start, pressed: self.press };
        self.place.as_ref().map(|p| options(p, self.comes_out, &known)).unwrap_or_default()
    }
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
    /// Watches the right button while it's wanted, and has the helper ready for it.
    pub(super) fn sync_hold(&mut self) {
        let c = self.engine.config();
        let on = c.controls.hold_menu && !self.paused() && Helper::exe().is_some();
        hold::click_opens(!c.controls.menu_by_holding);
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

    /// The right button, over files or the desktop.
    pub(super) fn on_hold(&mut self, event: hold::Event) {
        use hold::Event;
        if self.on_hold_drop(event) {
            return;
        }
        let open = self.context.now.as_ref().is_some_and(|n| n.stage == Stage::Open && !n.up);
        let hand = |app: &App, hand: Hand| app.island.show(Show::Menu(MenuShow::Hand(hand)));
        match event {
            Event::Pressed(x, y) => {
                // A menu still up from before goes: this is another.
                self.context_forget();
                self.context_press(x, y);
            }
            Event::Tap => self.context_go(false),
            Event::Held(x, y) => {
                // Nothing was said of the press when only holding opens it.
                if self.engine.config().controls.menu_by_holding {
                    self.context_forget();
                    self.context_press(x, y);
                }
                self.context_go(true);
            }
            Event::Gone => self.context_forget(),
            Event::Drag => {
                self.context_forget();
                self.drop_begins();
            }
            Event::Up => {
                if let Some(n) = self.context.now.as_mut().filter(|n| n.press) {
                    n.up = true;
                    hand(self, Hand::LetGo);
                }
            }
            Event::Scroll(far) if open => hand(self, Hand::Scroll(far)),
            Event::Left if open => hand(self, Hand::Press),
            Event::Other if open => self.island.show(Show::Menu(MenuShow::Close)),
            // Nothing is open for it: the way up was never heard.
            Event::Scroll(_) | Event::Left | Event::Other if self.context.now.is_none() => hold::over(),
            Event::Scroll(_) | Event::Left | Event::Other | Event::Dropped => {}
        }
    }

    /// The button is down there: what's there is asked for at once, so it's
    /// known by the time it's clear that it's a click.
    fn context_press(&mut self, x: i32, y: i32) {
        let busy = locked() || self.paused() || self.engine.modal() || crate::fullscreen::busy() || !self.context.ready;
        if let Some(top) = hold::files_at(x, y).filter(|_| !busy) {
            self.context_look(top, Some((x, y)), (x, y));
        }
    }

    /// It was a click, or it's held: the menu opens, now or once it's known
    /// what's there. With nothing to open one for, Windows has the press.
    fn context_go(&mut self, held: bool) {
        let Some(n) = self.context.now.as_mut().filter(|n| n.press && n.stage == Stage::Looking) else { return hold::give_back() };
        (n.go, n.up) = (Some(held), !held);
        if n.place.is_some() {
            self.context_open();
        }
    }

    /// `menu:context`: for what's selected in the Explorer window, or on the
    /// desktop, in front.
    pub(super) fn context_for_selection(&mut self) -> Result<(), String> {
        let front = nightsky_win::window::front().filter(|w| ["CabinetWClass", "Progman", "WorkerW"].contains(&nightsky_win::focus::class(*w).as_str()));
        let Some(top) = front else { return Err("It's for File Explorer and the desktop".into()) };
        let at = super::menus::over(top);
        self.context_forget();
        if self.menu_helper().is_none() {
            return Err("Project Night Sky's menu helper is missing".into());
        }
        self.context_look(top, None, at);
        Ok(())
    }

    fn context_look(&mut self, top: isize, press: Option<(i32, i32)>, at: (i32, i32)) {
        let Some(helper) = self.menu_helper() else { return };
        self.context.last = self.context.last.wrapping_add(1).max(1);
        let id = self.context.last;
        self.context.now = Some(Now {
            id,
            press: press.is_some(),
            at,
            go: press.is_none().then_some(false),
            up: press.is_none(),
            stage: Stage::Looking,
            place: None,
            comes_out: false,
            on_start: false,
            lines: None,
            behind: HashMap::new(),
            full: false,
            shown: Vec::new(),
            menu: None,
            doing: Default::default(),
            own: None,
            admin: false,
            lost: false,
        });
        helper.ask(Ask::Look { id, top, at: press });
        self.later(TIMER_CONTEXT, if self.context.ready { LOOK_MS } else { KEY_LOOK_MS });
        // As a press there would: renaming, and what opens, belong in front.
        if press.is_some() && nightsky_win::window::front() != Some(top) {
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
        if !self.context.now.as_ref().is_some_and(|n| (n.stage == Stage::Looking && n.place.is_none()) || n.admin) {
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
        if !n.press || n.stage == Stage::Doing {
            let reason = if n.place.is_some() { "Windows' menu didn't answer" } else { "Nothing here has a menu" };
            self.island.show(Show::Failed { label: "Menu".into(), reason: reason.into() });
        } else if n.stage != Stage::Looking {
            hold::right_click(n.at.0, n.at.1);
        } else if n.go.is_some() {
            hold::give_back();
        }
        // Else the button is still to say what it is, and hears it then.
    }

    /// Nothing more comes of what's open, or was about to be.
    fn context_forget(&mut self) {
        self.context_timer_off();
        let Some(n) = self.context.now.take() else { return };
        if n.stage == Stage::Open {
            if !n.up {
                hold::over();
            }
            self.island.show(Show::Menu(MenuShow::Close));
        }
        if let (Some(h), true) = (&self.context.helper, n.stage != Stage::Doing) {
            h.ask(Ask::Drop { id: n.id });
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
                Some(place) => self.context_found(place),
                None => self.context_windows(),
            },
            Say::Looked { .. } => {}
            Say::Lines { behind: 0, lines, .. } => {
                n.lines = Some(lines);
                if n.admin {
                    return self.context_admin();
                }
                self.context_know();
            }
            Say::Lines { behind, lines, .. } => {
                n.behind.insert(behind, lines);
                self.context_know();
            }
            Say::Full { .. } => {
                n.full = true;
                self.context_know();
            }
            // Pictures come last, when every line is there.
            Say::Icon { line, picture, .. } => {
                if let Some(menu) = n.menu {
                    let art = Arc::new(Art { pixels: picture.pixels, width: picture.width, height: picture.height });
                    self.island.show(Show::Menu(MenuShow::Icon { id: menu, line, art }));
                }
            }
            Say::Paths { paths, .. } => {
                let own = n.own.take();
                self.context_forget();
                if let Some(own) = own {
                    self.own_done(own, paths);
                }
            }
            Say::Ran { out, .. } => {
                if n.stage == Stage::Doing && !n.admin {
                    let doing = std::mem::take(&mut n.doing);
                    self.context_ran(out, doing);
                    self.context.now = None;
                    return;
                }
                // It couldn't read Windows' menu.
                (n.lines, n.full) = (Some(Vec::new()), true);
                if n.admin {
                    return self.context_admin();
                }
                self.context_know();
            }
        }
    }

    fn context_lost(&mut self) {
        self.context.ready = false;
        let Some(n) = self.context.now.as_mut() else { return };
        match n.stage {
            Stage::Looking => self.context_windows(),
            Stage::Open => {
                (n.lost, n.full) = (true, true);
                n.lines.get_or_insert_default();
                self.context_know();
            }
            Stage::Doing => {
                let label = std::mem::take(&mut n.doing).0;
                self.context.now = None;
                self.context_timer_off();
                self.island.show(Show::Failed { label: if label.is_empty() { "Menu".into() } else { label }, reason: "Windows' menu stopped working".into() });
            }
        }
    }

    /// What's there is known. Windows' whole menu is read from here on: the
    /// lists are ready by the time anyone looks at them.
    fn context_found(&mut self, place: Place) {
        self.context_timer_off();
        let on_start = is_app(&place) && self.pinned_on_start(&place.path);
        let Some(n) = self.context.now.as_mut() else { return };
        (n.comes_out, n.on_start) = (comes_out(&place.path), on_start);
        n.place = Some(place);
        let (id, go) = (n.id, n.go.is_some());
        if go {
            self.context_open();
        }
        if let Some(h) = &self.context.helper {
            h.ask(Ask::Menu { id });
        }
    }

    fn context_open(&mut self) {
        let shelf = self.shelf_there();
        let Some(n) = self.context.now.as_mut() else { return };
        let Some(name) = n.place.as_ref().map(title) else { return };
        n.stage = Stage::Open;
        n.shown = n.options(shelf);
        let (id, at, lines, held) = (n.id, n.at, n.shown.clone(), n.go == Some(true) && !n.up);
        let pid = self.context.helper.as_ref().map_or(0, Helper::pid);
        let menu = self.open_menu(About::Context(id), &name, at, lines, pid, Some(Round { held, drop: None }));
        if let Some(n) = self.context.now.as_mut() {
            n.menu = Some(menu);
        }
    }

    /// The shelf is the island's: with that off there's none to send to.
    fn shelf_there(&self) -> bool {
        let island = &self.engine.config().island;
        island.enabled && island.shelf
    }

    /// More is known of Windows' lines: the options that show it change.
    fn context_know(&mut self) {
        let shelf = self.shelf_there();
        let Some(n) = self.context.now.as_mut() else { return };
        let Some(menu) = n.menu.filter(|_| n.stage == Stage::Open) else { return };
        let now = n.options(shelf);
        for line in now.iter().filter(|l| !n.shown.contains(l)) {
            self.island.show(Show::Menu(MenuShow::Put { id: menu, line: Box::new(line.clone()) }));
        }
        n.shown = now;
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

    /// Windows' own line for running it as administrator, once that's known.
    fn context_admin(&mut self) {
        let Some(n) = self.context.now.as_mut() else { return };
        let Some(lines) = &n.lines else {
            (n.admin, n.stage) = (true, Stage::Doing);
            return self.later(TIMER_CONTEXT, LINES_MS);
        };
        let line = lines.iter().find(|l| l.verb == "runas").map(|l| l.id);
        let id = n.id;
        n.admin = false;
        self.context_timer_off();
        match line {
            Some(line) => self.context_ask(Ask::Run { id, line }, ("As admin", "shield")),
            None => {
                self.context_forget();
                self.context.now = None;
                self.island.show(Show::Failed { label: "As admin".into(), reason: "Windows can't run this as administrator".into() });
            }
        }
    }

    /// The menu couldn't be shown.
    pub(super) fn context_native(&mut self, id: u32) {
        if self.context.now.as_ref().is_some_and(|n| n.id == id) {
            self.context_windows();
        }
    }

    /// It went with nothing chosen.
    pub(super) fn context_closed(&mut self, id: u32) {
        if self.context.now.as_ref().is_some_and(|n| n.id == id) {
            self.context_forget();
        }
    }

    /// An option or a line was chosen.
    pub(super) fn context_chosen(&mut self, id: u32, line: u32) {
        let Some(n) = self.context.now.as_mut().filter(|n| n.id == id) else { return };
        if !std::mem::replace(&mut n.up, true) {
            hold::over();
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
            Own::Open => self.context_verb(Verb::Open),
            Own::Cut => self.context_verb(Verb::Cut),
            Own::Copy => self.context_verb(Verb::Copy),
            Own::Rename => self.context_verb(Verb::Rename),
            Own::Delete => self.context_verb(Verb::Delete),
            Own::Eject => self.context_verb(Verb::Eject),
            Own::Properties => self.context_verb(Verb::Properties),
            Own::Admin => self.context_admin(),
            Own::Paste => self.context_verb(Verb::Paste),
            Own::Refresh => self.context_verb(Verb::Refresh),
            Own::View(v) => self.context_verb(Verb::View(v)),
            Own::SortBy(by) => self.context_verb(Verb::Sort(by, place.sort.is_some_and(|(_, down)| down))),
            Own::SortDown(down) => self.context_verb(Verb::Sort(place.sort.map_or(Column::Name, |(by, _)| by), down)),
            // These only open their lists.
            Own::ViewList | Own::SortList | Own::OpenWith | Own::New | Own::Apps | Own::More => self.context_forget(),
            Own::Windows => self.context_windows(),
            Own::Style => {
                self.context_forget();
                self.open_settings_at("menu");
            }
            // Every path selected, not only the first, which is known here.
            Own::CopyPath | Own::Shelf if place.count > 1 => {
                n.own = Some(own);
                let id = n.id;
                self.context_ask(Ask::Paths { id }, ("Copy paths", "link"));
            }
            _ => {
                self.context_forget();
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

    fn nothing(behind: &HashMap<u32, Vec<ipc::Line>>) -> Known<'_> {
        Known { lines: None, behind, full: false, shelf: false, on_start: false, pressed: true }
    }

    /// Options as they show: greyed ones in brackets, lists with their count.
    fn names(p: &Place, comes_out: bool, known: &Known) -> Vec<String> {
        let said = |l: &Line| match (l.off, l.count) {
            (true, _) => format!("({})", l.label),
            (_, 0) => l.label.clone(),
            (_, n) => format!("{} {n}", l.label),
        };
        options(p, comes_out, known).iter().map(said).collect()
    }

    fn theirs(id: u32, text: &str, verb: &str) -> ipc::Line {
        ipc::Line { id, text: text.into(), verb: verb.into(), ..ipc::Line::default() }
    }

    fn list(id: u32, text: &str) -> ipc::Line {
        ipc::Line { id, text: text.into(), more: true, ..ipc::Line::default() }
    }

    /// Windows' menu for a file, as it comes, with made-up programs, in no
    /// language there is.
    fn a_file() -> (Vec<ipc::Line>, HashMap<u32, Vec<ipc::Line>>) {
        let bar = ipc::Line::default;
        let lines = vec![
            theirs(1, "Opun", "open"), theirs(2, "Prunt", "print"), list(0x1_0001, "Beam"), theirs(3, "Edut in Pad", "{ca6cc9f1-867a-481e-951e-a28c5e4f01ea}"), theirs(4, "Favourut", "pintohomefile"), theirs(5, "Opun with Coder", "coder"),
            bar(), list(0x1_0002, "Packer"),
            bar(), list(0x1_0003, "Opun wuth"),
            bar(), list(0x1_0004, "Guve uccess"), theirs(6, "Older versuns", "previousversions"),
            bar(), list(0x1_0005, "Sund to"),
            bar(), theirs(7, "Cut", "cut"), theirs(8, "Copy", "copy"),
        ];
        let behind = HashMap::from([
            (0x1_0002, vec![theirs(20, "Pack", "pack")]),
            (0x1_0003, vec![theirs(30, "Pad", ""), theirs(31, "Coder", ""), bar(), theirs(32, "Shop", ""), theirs(33, "Choose", "openas")]),
        ]);
        (lines, behind)
    }

    #[test]
    fn every_kind_has_its_options_and_they_keep_their_places() {
        let none = HashMap::new();
        let known = nothing(&none);
        assert_eq!(names(&place(Kind::Files), false, &known), ["Open", "Open with", "Cut", "Copy", "Rename", "Apps", "More", "Delete"]);
        assert_eq!(names(&place(Kind::Folder), false, &known), ["Open", "Terminal", "Cut", "Copy", "Rename", "Apps", "More", "Delete"]);
        assert_eq!(names(&place(Kind::Background), false, &known), ["Paste", "New", "View", "Sort by", "Refresh", "Terminal", "Apps", "More"]);
        assert_eq!(names(&place(Kind::Drive), true, &known), ["Open", "Terminal", "Copy path", "Clean up", "Properties", "Apps", "More", "Eject"]);
        assert_eq!(names(&place(Kind::Drive), false, &known).len(), 7, "a disk that stays in");
        let mut p = place(Kind::Files);
        p.path = "C:\\made up\\Some App.LNK".into();
        assert_eq!(names(&p, false, &known)[1], "As admin");
        let known = Known { lines: Some(&[]), full: true, ..nothing(&none) };
        assert_eq!(names(&p, false, &known)[1], "(As admin)", "a shortcut to a picture");
    }

    #[test]
    fn what_cant_be_had_is_greyed_where_it_was_and_says_why() {
        let none = HashMap::new();
        let known = nothing(&none);
        let mut p = place(Kind::Files);
        p.can = Can::default();
        assert_eq!(names(&p, false, &known), ["Open", "Open with", "(Cut)", "(Copy)", "(Rename)", "Apps", "More", "(Delete)"]);
        assert!(options(&p, false, &known).iter().all(|l| l.off == !l.why.is_empty()));
        p.count = 3;
        assert_eq!((title(&p).as_str(), options(&p, false, &known)[4].why), ("3 items", "One at a time"));
        let mut p = place(Kind::Background);
        p.can.paste = false;
        assert_eq!(names(&p, false, &known)[0], "(Paste)");
    }

    #[test]
    fn only_delete_is_careful_and_its_last() {
        let none = HashMap::new();
        for kind in [Kind::Files, Kind::Folder, Kind::Background, Kind::Drive] {
            let all = options(&place(kind), true, &nothing(&none));
            for (i, l) in all.iter().enumerate() {
                assert_eq!(l.care, l.id == Own::Delete.id(), "{}", l.label);
                assert!(!l.care || i == all.len() - 1);
            }
        }
    }

    #[test]
    fn other_programs_lines_are_told_from_windows_in_any_language() {
        let (lines, mut behind) = a_file();
        let known = Known { lines: Some(&lines), full: true, ..nothing(&behind) };
        assert_eq!(labels(&known.apps().unwrap()), ["Beam", "Edut in Pad", "Opun with Coder", "Packer"]);
        assert_eq!(labels(&known.open_with().unwrap()), ["Pad", "Coder", "-", "Shop", "Choose"]);
        assert_eq!(names(&place(Kind::Files), false, &known), ["Open", "Open with 2", "Cut", "Copy", "Rename", "Apps 4", "More", "Delete"]);
        // Nothing of Windows' menu is left out of the whole list.
        let all = known.all(&place(Kind::Files));
        assert!(lines.iter().filter(|l| l.id != 0).all(|l| all.iter().any(|a| a.id == l.id)));
        assert_eq!(all.last().unwrap().id, Own::Windows.id());
        // Over nothing it's about the desktop, so the menu's own look is there too.
        let last = |p: &Place, pressed: bool| labels(&Known { lines: Some(&lines), pressed, ..nothing(&behind) }.all(p)).into_iter().rev().take(3).map(String::from).collect::<Vec<_>>();
        assert_eq!(last(&place(Kind::Background), true), ["Windows' own menu", "Menu style", "-"]);
        assert_eq!(last(&place(Kind::Background), false)[..2], ["Menu style", "-"]);
        assert!(!labels(&all).contains(&"Menu style"));

        // Before they've been read, lists open and say so; read and empty, they're greyed.
        behind.clear();
        let known = nothing(&behind);
        let file = options(&place(Kind::Files), false, &known);
        assert_eq!((file[1].sub.as_deref(), file[5].sub.as_deref(), file[6].sub.as_deref()), (Some(&[][..]), Some(&[][..]), Some(&[][..])));
        let known = Known { lines: Some(&[]), full: true, ..nothing(&behind) };
        assert_eq!(names(&place(Kind::Files), false, &known), ["Open", "(Open with)", "Cut", "Copy", "Rename", "(Apps)", "More", "Delete"]);
    }

    #[test]
    fn the_empty_desktop_has_new_things_and_no_list_of_windows_among_the_apps() {
        let bar = ipc::Line::default;
        let lines = [theirs(1, "Opun Coder", "coder"), bar(), list(0x1_0001, "Guve uccess"), bar(), list(0x1_0002, "Nuw"), bar(), theirs(2, "Prop", "properties")];
        let behind = HashMap::from([(0x1_0002, vec![theirs(9, "Fulder", "newfolder"), theirs(10, "Text", ".txt")])]);
        let known = Known { lines: Some(&lines), full: true, ..nothing(&behind) };
        assert_eq!(labels(&known.apps().unwrap()), ["Opun Coder"]);
        assert_eq!(labels(&known.new_things().unwrap()), ["Fulder", "Text"]);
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
        let none = HashMap::new();
        let own = |p: &Place, shelf: bool, on_start: bool| labels(&own_lines(p, &Known { shelf, on_start, ..nothing(&none) })).into_iter().map(String::from).collect::<Vec<_>>();
        let mut p = place(Kind::Files);
        assert_eq!(own(&p, true, false), ["Copy path", "Paste here", "Send to shelf"]);
        p.can.paste = false;
        p.path = "C:\\made up\\Some App.LNK".into();
        assert_eq!(own(&p, false, false), ["Copy path", "Pin to dock", "Pin to Start"]);
        assert_eq!(own(&p, false, true), ["Copy path", "Pin to dock"], "it's on Start already");
        p.path = "C:\\made up\\sea.JPG".into();
        assert_eq!(own(&p, false, false), ["Copy path", "Set as wallpaper"]);
        p.count = 2;
        assert_eq!(own(&p, false, false), ["Copy paths"]);
        let back = options(&place(Kind::Background), false, &nothing(&none));
        let marked: Vec<&str> = back[3].sub.as_ref().unwrap().iter().filter(|l| l.mark == crate::island::menu::Mark::Dot).map(|l| l.label.as_str()).collect();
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
