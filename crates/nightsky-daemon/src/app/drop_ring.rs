//! Files dragged with the right button and let go: Windows asks what to do
//! with them in a menu of its own, and the crescent stands in for that one.
//! Explorer's menu is open all the while, unseen and with the keyboard, and is
//! told the line that's chosen; whatever goes wrong here, it's seen again.
//!
//! Nothing listens until a drag is under way. No line's words are logged.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use nightsky_win::{drop_menu, hold};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, WM_APP};

use super::menus::About;
use super::{App, TIMER_DROP};
use crate::island::Show;
use crate::island::menu::{DROP_DEEPER, Hand, Line, MenuShow, Round};

/// Explorer opened a menu, which is out of sight already.
pub(super) const WM_APP_DROP: u32 = WM_APP + 41;
/// How long after letting go its menu may still come.
const COMES_MS: u32 = 1500;
/// How long a list of its may take to open once it's been asked to.
const DEEPER_MS: u32 = 800;

static APP: AtomicIsize = AtomicIsize::new(0);
static EXPLORER: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
pub(super) struct Drops {
    watch: Option<drop_menu::Watch>,
    /// Its menus on show, the one behind a line of another after it.
    open: Vec<isize>,
    /// Ours, in their place.
    menu: Option<u32>,
    /// Lines still to be chosen, in menus that are about to open.
    then: Vec<usize>,
}

pub(super) fn owner(h: isize) -> u32 {
    let mut pid = 0;
    // SAFETY: a plain query.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(HWND(h as *mut _), Some(&mut pid)) };
    pid
}

/// Called as Explorer's menu opens, before it has drawn.
fn heard(h: isize) {
    if owner(h) != EXPLORER.load(Ordering::Relaxed) {
        return;
    }
    drop_menu::hide(h);
    // SAFETY: posting to the app's own window.
    let _ = unsafe { PostMessageW(Some(HWND(APP.load(Ordering::Relaxed) as *mut _)), WM_APP_DROP, WPARAM(0), LPARAM(h)) };
}

/// Ours for its lines: moving, copying and a shortcut always in the same
/// places, and what other programs offer after them.
pub(super) fn lines(theirs: &[drop_menu::Line]) -> Vec<Line> {
    fn whole(l: &drop_menu::Line, id: usize) -> Line {
        let line = Line::new(id as u32, &l.text).off(l.off).main(l.main);
        match &l.behind {
            Some(sub) => line.behind(behind(sub, id)).count(sub.iter().filter(|s| !s.text.is_empty()).count()),
            None => line,
        }
    }
    fn behind(sub: &[drop_menu::Line], id: usize) -> Vec<Line> {
        sub.iter().enumerate().map(|(i, l)| if l.text.is_empty() { Line::separator() } else { whole(l, id * DROP_DEEPER + i + 1) }).collect()
    }
    let known = |id: u32, name: &str, icon: &'static str| {
        let (i, l) = theirs.iter().enumerate().find(|(_, l)| l.id == id)?;
        Some(Line::new(i as u32 + 1, name).icon(icon).off(l.off).main(l.main))
    };
    // Cancel is the middle, a click beside it, or Esc.
    let others = theirs.iter().enumerate().filter(|(_, l)| (l.id > 3 || l.behind.is_some()) && !l.text.is_empty()).map(|(i, l)| whole(l, i + 1).icon("component"));
    [known(2, "Move here", "move"), known(1, "Copy here", "copy"), known(3, "Shortcut", "link")].into_iter().flatten().chain(others).collect()
}

/// Where a line is: its place in each of the menus down to it.
pub(super) fn path(mut line: usize) -> Vec<usize> {
    let mut path = Vec::new();
    while line > 0 {
        path.insert(0, (line % DROP_DEEPER).saturating_sub(1));
        line /= DROP_DEEPER;
    }
    path
}

impl App {
    /// The right button drags something: a menu may come of it.
    pub(super) fn drop_begins(&mut self) {
        let c = self.engine.config();
        if self.drops.menu.is_some() || !c.controls.hold_menu || self.paused() {
            return;
        }
        let (x, y) = super::menus::pointer();
        let Some(top) = hold::files_at(x, y) else { return };
        APP.store(self.hwnd.0 as isize, Ordering::Relaxed);
        EXPLORER.store(owner(top), Ordering::Relaxed);
        self.drops = Drops { watch: drop_menu::Watch::new(owner(top), heard), ..Drops::default() };
    }

    /// What the right button's hook says while it's about a drag; true if
    /// that's all there is to do about it.
    pub(super) fn on_hold_drop(&mut self, event: hold::Event) -> bool {
        use hold::Event;
        let hand = |hand| self.island.show(Show::Menu(MenuShow::Hand(hand)));
        match event {
            Event::Dropped => {
                if self.drops.watch.is_some() && self.drops.menu.is_none() {
                    self.later(TIMER_DROP, COMES_MS);
                }
                return true;
            }
            _ if self.drops.menu.is_none() => return false,
            // Explorer's is gone and nobody said so: the mouse is Windows' again.
            _ if !self.drops.open.first().is_some_and(|h| drop_menu::is_open(*h)) => {
                self.island.show(Show::Menu(MenuShow::Close));
                self.drop_over();
            }
            Event::Left | Event::Other => hand(Hand::Press),
            Event::Scroll(far) => hand(Hand::Scroll(far)),
            _ => return false,
        }
        true
    }

    /// Explorer opened a menu.
    pub(super) fn on_drop_menu(&mut self, h: isize) {
        if self.drops.watch.is_none() {
            return drop_menu::unhide(h);
        }
        if !self.drops.then.is_empty() {
            let line = self.drops.then.remove(0);
            self.drops.open.push(h);
            drop_menu::choose(h, line);
            if self.drops.then.is_empty() {
                self.drop_over();
            }
            return;
        }
        if self.drops.menu.is_some() {
            // By a key: the list there is the one behind our line.
            self.drops.open.push(h);
            return self.island.show(Show::Menu(MenuShow::Deeper(h)));
        }
        let theirs = drop_menu::read(h);
        if !drop_menu::is_drop(&theirs) || super::locked() {
            drop_menu::unhide(h);
            return self.drop_over();
        }
        // SAFETY: a timer on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_DROP) };
        hold::take_presses();
        let menu = self.open_menu(About::Drop, "Drop", super::menus::pointer(), lines(&theirs), 0, Some(Round { held: false, drop: Some(h) }));
        self.drops.open = vec![h];
        self.drops.menu = Some(menu);
    }

    /// No menu came of it, or a list of it never opened.
    pub(super) fn drop_due(&mut self) {
        // SAFETY: a timer on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_DROP) };
        self.drop_native();
    }

    fn drop_over(&mut self) {
        if self.drops.menu.is_some() {
            hold::over();
        }
        // SAFETY: a timer on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_DROP) };
        self.drops = Drops::default();
    }

    /// Ours couldn't be shown, or its line couldn't be run: Explorer's own is there.
    pub(super) fn drop_native(&mut self) {
        self.drops.open.iter().for_each(|h| drop_menu::unhide(*h));
        self.drop_over();
    }

    /// A line of ours was chosen.
    pub(super) fn drop_chosen(&mut self, line: u32) {
        let path = path(line as usize);
        // By the keys, lists of its own may be open already, if it's this one's.
        self.drops.open.retain(|h| drop_menu::is_open(*h));
        let at = (1..self.drops.open.len().min(path.len())).take_while(|k| drop_menu::highlighted(self.drops.open[k - 1]) == Some(path[k - 1])).count();
        let Some((&h, &first)) = self.drops.open.get(at).zip(path.get(at)) else { return self.drop_over() };
        hold::over();
        self.drops.then = path[at + 1..].to_vec();
        drop_menu::choose(h, first);
        if self.drops.then.is_empty() {
            self.drop_over();
        } else {
            self.later(TIMER_DROP, DEEPER_MS);
        }
    }

    /// Ours went with nothing chosen: so does Explorer's, and the files stay
    /// where they are.
    pub(super) fn drop_closed(&mut self) {
        if self.drops.then.is_empty() {
            self.drops.open.iter().rev().filter(|h| drop_menu::is_open(**h)).for_each(|h| drop_menu::cancel(*h));
            self.drop_over();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u32, text: &str) -> drop_menu::Line {
        drop_menu::Line { id, text: text.into(), ..Default::default() }
    }

    /// As Explorer has it, with 7-Zip's list, whose number is no number.
    fn explorers() -> Vec<drop_menu::Line> {
        let zip = drop_menu::Line { behind: Some(vec![line(40, "Extruct"), line(0, ""), line(41, "Add")]), ..line(0, "Zup") };
        vec![zip, line(1, "&Cupy"), drop_menu::Line { main: true, ..line(2, "&Muve") }, line(3, "Shurtcut"), line(0, ""), line(0, "Cancul")]
    }

    #[test]
    fn its_lines_are_ours_in_our_order_and_lead_back_to_its() {
        assert!(drop_menu::is_drop(&explorers()));
        let ours = lines(&explorers());
        assert_eq!(ours.iter().map(|l| (l.label.as_str(), l.main)).collect::<Vec<_>>(), [("Move here", true), ("Copy here", false), ("Shortcut", false), ("Zup", false)]);
        assert_eq!(ours.iter().map(|l| path(l.id as usize)).collect::<Vec<_>>(), [vec![2], vec![1], vec![3], vec![0]]);
        let zip = ours[3].sub.as_ref().unwrap();
        assert_eq!((ours[3].count, path(zip[0].id as usize), path(zip[2].id as usize)), (2, vec![0, 0], vec![0, 2]));
    }

    #[test]
    fn another_menu_of_explorers_is_left_alone() {
        assert!(!drop_menu::is_drop(&[line(28, "Undo"), line(29, "Paste")]));
        assert!(!drop_menu::is_drop(&[]));
        // Low numbers and a usual one, but no Cancel.
        assert!(!drop_menu::is_drop(&[drop_menu::Line { main: true, ..line(1, "Open") }, line(2, "Print"), line(0, "")]));
    }
}
