//! The clipboard panel and the shortcut sheet, as the app has them: what goes
//! on them, what's asked of them, and pasting into the window you were in and
//! no other.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use nightsky_engine::Context;
use nightsky_win::clipboard::whole::Whole;
use nightsky_win::window;

use super::actions::Ran;
use super::copies::{Changed, Copies, Copy, Disk, Limits, ago, one_line};
use super::work::Job;
use super::{App, locked};
use crate::island::board::{Ask, BoardSaid, BoardShow, Body, CopyRow, Does, KeyGroup, Kind};
use crate::island::{Goal, Show};
use crate::log;

/// As much of a copy as its row shows, and as typing looks through.
const SHOWN: usize = 160;
const LOOKED_THROUGH: usize = 4000;
/// How long a paste waits for the window to be in front and the keys to be up.
const PASTE_WAIT: Duration = Duration::from_millis(1500);

/// Which board is up.
#[derive(Default)]
pub(super) struct Boards {
    last: u32,
    now: Option<(u32, Kind)>,
    copies: Copies,
    /// What the settings said last: whether it's kept on the disk is acted on
    /// when it changes, and once at the start.
    kept: Option<bool>,
}

/// What the clipboard panel may keep now, if anything.
fn limits(config: &nightsky_engine::Config, paused: bool) -> Option<Limits> {
    let c = &config.clipboard;
    (c.on && !paused).then(|| Limits { items: usize::from(c.items.clamp(10, 200)), pictures: c.pictures })
}

/// A copy as its row.
fn row(c: &Copy, app: &str, now: u64) -> CopyRow {
    let about = if app.is_empty() { ago(c.at, now) } else { format!("{app} · {}", ago(c.at, now)) };
    let (text, find) = match &*c.whole {
        Whole::Text { text, .. } => {
            let start: String = text.chars().take(LOOKED_THROUGH).collect();
            (one_line(text, SHOWN), start.to_lowercase())
        }
        Whole::Picture(_) => ("Picture".into(), "picture image screenshot".into()),
    };
    CopyRow { id: c.id, text, find: format!("{find} {}", app.to_lowercase()), about, small: c.small.clone(), words: matches!(*c.whole, Whole::Text { .. }), pinned: c.pinned }
}

impl App {
    /// A key, a wheel or Start asked for the clipboard panel; again closes it.
    pub(super) fn clipboard_panel(&mut self) -> Ran {
        if !self.engine.config().clipboard.on {
            return Ran::Failed("The clipboard panel is off. Turn it on in Settings › Start and files › Clipboard".into());
        }
        let body = self.copies_body();
        self.open_board(Kind::Clipboard, String::new(), body)
    }

    /// The shortcut sheet, for the app in front.
    pub(super) fn key_sheet(&mut self) -> Ran {
        let (about, body) = self.sheet_body();
        self.open_board(Kind::Keys, about, body)
    }

    fn open_board(&mut self, kind: Kind, about: String, body: Body) -> Ran {
        if locked() {
            return Ran::Failed("The PC is locked".into());
        }
        if self.boards.now.is_some_and(|(_, k)| k == kind) {
            self.island.show(Show::Board(BoardShow::Close));
            return Ran::Shown;
        }
        // It can't be drawn over a game that has the screen, and would take
        // the game's keyboard.
        if crate::fullscreen::busy() {
            return Ran::Done(None);
        }
        let before = self.window_you_were_in();
        self.boards.last = self.boards.last.wrapping_add(1).max(1);
        let id = self.boards.last;
        self.boards.now = Some((id, kind));
        self.close_start();
        self.island.show(Show::Board(BoardShow::Open(Box::new(Ask { id, kind, about, body, before }))));
        Ran::Shown
    }

    /// The window in front (0: none). Start or a board of Project Night Sky's own may
    /// have the keyboard now: what you were in is the last window that isn't.
    pub(super) fn window_you_were_in(&self) -> isize {
        let front = window::front().filter(|h| !ours(*h)).unwrap_or(self.focus.front.window);
        if front != 0 && window::exists(front) { front } else { 0 }
    }

    /// Win+V, when it's Project Night Sky's.
    pub(super) fn on_win_v(&mut self) {
        if win_v_on(self.engine.config(), self.paused()) {
            let _ = self.clipboard_panel();
        }
    }

    pub(super) fn sync_clips_key(&self) {
        nightsky_win::alt_tab::set_clips(win_v_on(self.engine.config(), self.paused()), self.hwnd.0 as isize);
    }

    /// What a board said.
    pub(super) fn on_board(&mut self, said: BoardSaid) {
        match said {
            BoardSaid::Opened(id) => {
                if self.boards.now.is_some_and(|(now, _)| now == id) && !self.paused() && !locked() {
                    self.nav_enter(Goal::Board);
                }
            }
            BoardSaid::Closed(id) => {
                if self.boards.now.is_some_and(|(now, _)| now == id) {
                    self.boards.now = None;
                }
            }
            BoardSaid::Do { does, over, .. } => match does {
                Does::Paste { copy, plain } => self.paste_copy(copy, plain, over),
                Does::Pin(id) => {
                    let Some(limits) = limits(self.engine.config(), self.paused()) else { return };
                    match self.boards.copies.pin(id, limits) {
                        Some(changed) => self.copies_changed(changed),
                        None => self.island.show(Show::Failed { label: "Pin".into(), reason: "There's no room for more pins. Unpin one first".into() }),
                    }
                }
                Does::Delete(id) => {
                    let changed = self.boards.copies.delete(id);
                    self.copies_changed(changed);
                }
                Does::DeleteAll => {
                    let changed = self.boards.copies.clear();
                    log::info(format!("clipboard: {} copies deleted", changed.gone.len()));
                    self.copies_changed(changed);
                }
            },
        }
    }

    /// The board has closed and the keyboard is back: the copy goes on the
    /// clipboard and into `over`, the window that board was opened over.
    fn paste_copy(&mut self, id: u64, plain: bool, over: isize) {
        let Some(copy) = self.boards.copies.get(id) else { return };
        self.work.send(Job::Paste { whole: copy.whole.clone(), id, plain, to: over });
        let changed = self.boards.copies.used(id);
        self.copies_changed(changed);
    }

    /// Something was copied: what the worker found of it.
    pub(super) fn copied(&mut self, copy: Copy) {
        // Turned off or paused while the worker had it.
        let Some(limits) = limits(self.engine.config(), self.paused()) else { return };
        let changed = self.boards.copies.add(copy, limits);
        self.copies_changed(changed);
    }

    /// Whether the worker should keep all of what's copied.
    pub(super) fn keeps_copies(&self) -> bool {
        limits(self.engine.config(), self.paused()).is_some()
    }

    fn copies_changed(&mut self, changed: Changed) {
        if self.boards.kept == Some(true) && changed != Changed::default() {
            let save = changed.save.iter().filter_map(|id| self.boards.copies.get(*id).cloned()).collect();
            self.work.send(Job::Copies(Disk::Change { save, gone: changed.gone }));
        }
        if let Some((id, Kind::Clipboard)) = self.boards.now {
            let body = self.copies_body();
            self.island.show(Show::Board(BoardShow::Fill { id, body }));
        }
    }

    /// At the start, and when the settings change.
    pub(super) fn copies_settings_changed(&mut self) {
        self.sync_clips_key();
        let c = &self.engine.config().clipboard;
        let (on, keep) = (c.on, c.on && c.keep);
        let was = self.boards.kept.replace(keep);
        if !on {
            self.boards.copies.forget();
            if matches!(self.boards.now, Some((_, Kind::Clipboard))) {
                self.island.show(Show::Board(BoardShow::Close));
            }
        }
        match (was, keep) {
            (Some(true), true) | (Some(false), false) => {}
            // What was kept comes back; and what's here since is kept too.
            (_, true) => {
                self.work.send(Job::Copies(Disk::Load));
                let save = self.boards.copies.all().to_vec();
                self.work.send(Job::Copies(Disk::Change { save, gone: Vec::new() }));
            }
            // Off, nothing stays on the disk; nor from before, at the start.
            (_, false) => self.work.send(Job::Copies(Disk::Clear)),
        }
        if let Some(limits) = limits(self.engine.config(), false).filter(|_| on) {
            let changed = self.boards.copies.limit(limits);
            if !changed.gone.is_empty() {
                self.copies_changed(changed);
            }
        }
    }

    /// The kept ones, read from the disk.
    pub(super) fn copies_loaded(&mut self, kept: Vec<Copy>) {
        let Some(limits) = limits(self.engine.config(), false).filter(|_| self.boards.kept == Some(true)) else { return };
        let changed = self.boards.copies.load(kept, limits);
        self.copies_changed(changed);
    }

    fn copies_body(&self) -> Body {
        let now = crate::now::unix();
        let mut names: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
        let rows = self
            .boards
            .copies
            .shown()
            .map(|c| {
                let app = if c.from.is_empty() { "" } else { names.entry(&c.from).or_insert_with(|| self.named(None, &c.from)) };
                row(c, app, now)
            })
            .collect();
        Body::Copies(rows)
    }

    /// The app in front, and what the sheet says for it.
    fn sheet_body(&self) -> (String, Body) {
        let front = &self.focus.front;
        let mut groups = Vec::new();
        let app = if front.exe.is_empty() {
            String::new()
        } else {
            self.engine.config().apps.iter().find(|a| a.matcher.exe.as_ref().is_some_and(|e| e.0.iter().any(|x| x.eq_ignore_ascii_case(&front.exe)))).map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
                if front.program.is_empty() { self.app_name(&front.exe) } else { front.program.clone() }
            })
        };
        // The desktop has no shortcuts of its own to list, nor has a game.
        let desktop = ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&front.class.as_str());
        if !app.is_empty() && !desktop && self.engine.context() != Context::Game {
            let rows = self.engine.app_shortcuts(&front.exe);
            groups.push(KeyGroup { title: app.clone(), rows, none: format!("Project Night Sky has no list for {app}. Its menus or its help have them.") });
        }
        groups.extend(self.engine.own_shortcuts().into_iter().map(|g| KeyGroup { title: g.title, rows: g.rows, none: String::new() }));
        if self.device.connected.load(Ordering::Acquire) {
            let rows = self.engine.dial_shortcuts();
            groups.push(KeyGroup { title: format!("Dial · {}", self.engine.context_name()), rows, none: String::new() });
        }
        (if desktop { String::new() } else { app }, Body::Keys(groups))
    }
}

/// Win+V is Project Night Sky's: chosen in Settings, with the panel on.
pub(super) fn win_v_on(config: &nightsky_engine::Config, paused: bool) -> bool {
    config.clipboard.on && config.clipboard.win_v && !paused
}

/// Whether a window is one of Project Night Sky's.
fn ours(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0;
    // SAFETY: writes the window's process id into `pid`.
    unsafe { GetWindowThreadProcessId(windows::Win32::Foundation::HWND(hwnd as *mut _), Some(&mut pid)) };
    pid == std::process::id()
}

/// How a paste went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pasted {
    Yes,
    /// It's on the clipboard, and wasn't sent: the window isn't in front any
    /// more, or it's one that takes no keys from Project Night Sky.
    Copied,
    Busy,
}

/// Whether Ctrl+V may be sent now: only to the very window it's for, and with
/// no key held that would make it another shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum May {
    Send,
    Wait,
    Never,
}

fn may_paste(to: isize, front: Option<isize>, held: bool, seen: bool) -> May {
    match front {
        _ if to == 0 => May::Never,
        Some(f) if f == to => if held { May::Wait } else { May::Send },
        // It was in front and another is now: that one isn't where it goes.
        Some(_) if seen => May::Never,
        _ => May::Wait,
    }
}

/// The paste asked for last. One still waiting when another comes gives up:
/// what's on the clipboard isn't its own any more.
static LAST: AtomicU32 = AtomicU32::new(0);

/// Puts a copy on the clipboard, on the worker, and sends Ctrl+V to `to`
/// from a thread of its own: it waits for the window and the keys, and the
/// worker has other things to do. `said` hears how it went.
pub(super) fn paste(whole: &Whole, id: u64, plain: bool, to: isize, said: fn(Pasted)) {
    let turn = LAST.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    if !nightsky_win::clipboard::whole::put(whole, plain, id) {
        return said(Pasted::Busy);
    }
    if to == 0 {
        // The desktop, or nothing: there's nowhere to wait for.
        return said(Pasted::Copied);
    }
    let last = move || LAST.load(Ordering::Acquire) == turn;
    let send = move || {
        let sent = send_paste(to, last);
        if sent || last() {
            said(if sent { Pasted::Yes } else { Pasted::Copied });
        }
    };
    if std::thread::Builder::new().name("nightsky-paste".into()).stack_size(128 * 1024).spawn(send).is_err() {
        said(Pasted::Copied);
    }
}

/// Ctrl+V into `to`, once it's in front and the keys are let go; or not at
/// all. `last`: it's still the paste to do.
pub(crate) fn send_paste(to: isize, last: impl Fn() -> bool) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT};
    if to == 0 || window::above_us(to) {
        return false;
    }
    let held = || {
        [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_RETURN, VK_LBUTTON].iter().any(|k| {
            // SAFETY: a plain query.
            unsafe { GetAsyncKeyState(i32::from(k.0)) < 0 }
        })
    };
    let until = Instant::now() + PASTE_WAIT;
    let mut seen = false;
    while Instant::now() < until && last() {
        let front = window::front();
        match may_paste(to, front, held(), seen) {
            May::Send if seen => return nightsky_win::input::combo(&[VK_CONTROL.0, u16::from(b'V')]),
            May::Never => return false,
            _ => {}
        }
        seen |= front == Some(to);
        // A moment for the window to take its keyboard back.
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_goes_to_its_own_window_or_nowhere() {
        assert_eq!(may_paste(7, Some(7), false, false), May::Send);
        assert_eq!(may_paste(7, Some(7), true, true), May::Wait, "a key is still held");
        assert_eq!(may_paste(7, None, false, false), May::Wait, "between two windows");
        assert_eq!(may_paste(7, Some(8), false, false), May::Wait, "the board is only now going");
        assert_eq!(may_paste(7, Some(8), false, true), May::Never, "you went elsewhere");
        assert_eq!(may_paste(0, Some(8), false, false), May::Never);
        assert_eq!(may_paste(0, None, false, true), May::Never);
    }

    #[test]
    fn a_paste_with_nowhere_to_go_or_a_newer_one_after_it_doesnt_wait() {
        let began = Instant::now();
        assert!(!send_paste(0, || true), "the desktop");
        // A window that's never in front: only the newer paste ends the wait.
        assert!(!send_paste(isize::MAX, || false));
        assert!(began.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn nothing_is_kept_when_its_off_or_paused() {
        let mut c = nightsky_engine::Config::defaults();
        assert_eq!(limits(&c, false), Some(Limits { items: 50, pictures: true }));
        assert_eq!(limits(&c, true), None);
        assert!(!c.clipboard.keep && !win_v_on(&c, false), "in memory only, and Win+V is Windows'");
        c.clipboard.win_v = true;
        assert!(win_v_on(&c, false) && !win_v_on(&c, true));
        c.clipboard.items = 9999;
        assert_eq!(limits(&c, false).unwrap().items, 200);
        c.clipboard.on = false;
        assert!(limits(&c, false).is_none() && !win_v_on(&c, false));
    }

    #[test]
    fn a_row_has_the_start_of_the_words_and_finds_more() {
        let long = format!("Dear reader,\n\n{} the end", "word ".repeat(300));
        let c = Copy::new(Whole::Text { text: long, html: None, rtf: None }, "notes.exe".into());
        let r = row(&c, "Notes", c.at + 300);
        assert!(r.text.starts_with("Dear reader, word") && r.text.chars().count() == SHOWN);
        assert!(r.find.contains("the end") && r.find.ends_with(" notes"));
        assert_eq!(r.about, "Notes · 5 min");
        assert_eq!(row(&c, "", c.at).about, "now");
        assert!(!format!("{r:?}").contains("reader"), "a log never has its words");
    }
}
