//! Project Night Sky's menus, as the app has them: which one is open, what it's for, and
//! Windows' own in its place when the island can't show one. The tray icon's
//! menu is the way to quit, so that fallback is never left out.

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, KillTimer};

use super::{App, Later, TIMER_MENU, ask, locked};
use crate::island::{Goal, Show};
use crate::island::menu::{Ask, Claim, Line, MenuSaid, MenuShow};
use crate::{log, tray};

/// How long the island has to take a menu before Windows' own is shown.
const TAKE_MS: u32 = 250;
/// How long it then has to have it on screen.
const SHOW_MS: u32 = 1000;

/// What a menu is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    /// The tray icon.
    Tray,
    /// A window, from its preview on the dock: which, and where it was asked for.
    Window(isize, i32, i32),
    /// What's selected in Explorer or on the desktop: which time it was asked.
    Context(u32),
}

#[derive(Debug)]
struct Now {
    id: u32,
    about: About,
    claim: Claim,
    /// It's on screen.
    shown: bool,
    /// The island took it and is making it.
    taken: bool,
}

#[derive(Debug, Default)]
pub(super) struct Menus {
    last: u32,
    now: Option<Now>,
}

pub(super) fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: fills a local point.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// A window's own lines, as Project Night Sky's menu shows them.
fn window_lines(hwnd: isize) -> Vec<Line> {
    use windows::Win32::UI::WindowsAndMessaging::{SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE};
    let picture = |id: u32| match id {
        SC_RESTORE => Some("restore"),
        SC_MINIMIZE => Some("minimize"),
        SC_MAXIMIZE => Some("maximize"),
        SC_CLOSE => Some("close"),
        _ => None,
    };
    nightsky_win::window::window_menu_lines(hwnd)
        .into_iter()
        .map(|l| match l.id {
            None => Line::separator(),
            Some(id) => {
                let line = Line::new(id, &l.text).off(l.grayed);
                match picture(id) {
                    Some(name) => line.icon(name),
                    None => line,
                }
            }
        })
        .collect()
}

impl App {
    /// The tray icon's menu, at the pointer.
    pub(super) fn tray_menu(&mut self) {
        let lines = tray::lines(&self.menu_state());
        self.open_menu(About::Tray, "Project Night Sky", pointer(), lines, 0);
    }

    /// A window's own menu, at a point on the screen.
    pub(super) fn window_menu(&mut self, window: isize, x: i32, y: i32) {
        let lines = window_lines(window);
        self.open_menu(About::Window(window, x, y), "Window menu", (x, y), lines, 0);
    }

    pub(super) fn open_menu(&mut self, about: About, title: &str, at: (i32, i32), lines: Vec<Line>, lets_forward: u32) -> u32 {
        self.menus.last = self.menus.last.wrapping_add(1).max(1);
        let (id, claim) = (self.menus.last, Claim::default());
        self.menus.now = Some(Now { id, about, claim: claim.clone(), shown: false, taken: false });
        self.island.show(Show::Menu(MenuShow::Open(Box::new(Ask { id, title: title.into(), at, lines, claim, lets_forward }))));
        self.later(TIMER_MENU, TAKE_MS);
        id
    }

    /// The island had its time: still waiting, the menu is Windows' own.
    pub(super) fn menu_due(&mut self) {
        let Some(now) = self.menus.now.as_mut().filter(|n| !n.shown) else { return };
        if now.claim.take() {
            log::warn("menu: the island didn't take it in time; Windows' own instead");
            self.native_menu();
        } else if !std::mem::replace(&mut now.taken, true) {
            self.later(TIMER_MENU, SHOW_MS);
        } else {
            log::warn("menu: the island took it and didn't show it; Windows' own instead");
            self.island.show(Show::Menu(MenuShow::Close));
            self.native_menu();
        }
    }

    /// Windows' own menu for what was asked. It runs a loop of its own, so it
    /// opens once the app is free.
    fn native_menu(&mut self) {
        let Some(now) = self.menus.now.take() else { return };
        match now.about {
            About::Tray => ask(self.hwnd, Later::TrayNative),
            About::Window(window, x, y) => ask(self.hwnd, Later::WindowNative(window, x, y)),
            About::Context(id) => self.context_native(id),
        }
    }

    /// What a menu said.
    pub(super) fn on_menu(&mut self, said: MenuSaid) {
        let id = match said {
            MenuSaid::Opened(id) | MenuSaid::Failed(id) | MenuSaid::Closed(id) | MenuSaid::Chosen { id, .. } => id,
        };
        let Some(now) = self.menus.now.as_mut().filter(|n| n.id == id) else { return };
        match said {
            MenuSaid::Opened(_) => {
                now.shown = true;
                // SAFETY: a timer on our own window.
                let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_MENU) };
                // Whoever opened it, the dial can drive it.
                if !self.paused() && !locked() {
                    self.nav_enter(Goal::Menu);
                }
            }
            MenuSaid::Failed(_) => self.native_menu(),
            MenuSaid::Chosen { line, .. } => {
                let about = now.about;
                self.menus.now = None;
                self.menu_chosen(about, line);
            }
            MenuSaid::Closed(_) => {
                let about = now.about;
                self.menus.now = None;
                if let About::Context(id) = about {
                    self.context_closed(id);
                }
            }
        }
    }

    fn menu_chosen(&mut self, about: About, line: u32) {
        match about {
            About::Tray => ask(self.hwnd, Later::Command(tray::Command::of(line))),
            About::Window(window, ..) => {
                nightsky_win::window::window_menu_choose(window, line);
            }
            About::Context(id) => self.context_chosen(id, line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_menu_is_up_soon_even_if_the_island_never_shows_it() {
        const { assert!(TAKE_MS + SHOW_MS <= 1500) };
    }

    #[test]
    fn a_window_that_is_gone_still_has_lines_to_show() {
        let lines = window_lines(0);
        assert!(lines.iter().any(|l| l.id == windows::Win32::UI::WindowsAndMessaging::SC_CLOSE && !l.off));
    }
}
