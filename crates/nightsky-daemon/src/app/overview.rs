//! All windows at once ([`crate::island`]'s overview): which windows and
//! desktops it lists, what typing keeps, where the keys go, and what's done
//! to a window or a desktop from it. It's an open [`super::switcher`] that
//! stays open, so the dial turns, picks and backs out of it as it does there.

use std::time::{Duration, Instant};

use nightsky_win::desktops::{Ask, Desktops, Which};
use nightsky_win::focus;
use windows::core::GUID;

use super::App;
use crate::island::{DropTo, Mini, OverDesk, OverSaid, OverState, Show, Spot, SwitchItem, SwitchShow};
use crate::log;

/// How long after something changed the lists are read again.
const AGAIN_MS: u32 = 60;
/// How long after losing the keyboard it looks at who has it.
const LOST_MS: u32 = 120;
/// How long a window closed from it stays off it while it's going: one that
/// asks first ("Save changes?") is back in its place after that.
const CLOSES_WITHIN: Duration = Duration::from_millis(1500);
/// How long a window sent to another screen has to get there. A busy one, or
/// one that sizes itself again for another scale, takes a while.
const GETS_THERE: Duration = Duration::from_secs(3);
/// How long after a desktop changed losing the keyboard is put down to that.
const CHANGED_WITHIN: Duration = Duration::from_secs(1);

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_DELETE: u16 = 0x2E;

/// What a key asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Do {
    Nothing,
    /// Something it shows changed.
    Changed,
    Pick,
    Cancel,
    Close(isize),
    Go(u128),
    Add,
    Remove(u128),
    /// A window to a desktop.
    Move(isize, u128),
}

/// How well what's typed finds a window; none when a word isn't in it.
fn found(text: &str, item: &SwitchItem) -> Option<u32> {
    let (app, title) = (item.app.to_lowercase(), item.title.to_lowercase());
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.iter().any(|w| !app.contains(w) && !title.contains(w)) {
        return None;
    }
    let first = words.first()?;
    let starts_a_word = |s: &str| s.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(first));
    Some(if app.starts_with(first) {
        4
    } else if title.starts_with(first) {
        3
    } else if starts_a_word(&app) || starts_a_word(&title) {
        2
    } else {
        1
    })
}

/// Everything the overview knows; nothing here touches Windows.
#[derive(Debug)]
pub(super) struct Over {
    /// Every window, the one used last first; ones that opened since at the end.
    all: Vec<SwitchItem>,
    text: String,
    spot: Spot,
    /// The window the strip was reached from, to come back to.
    from: usize,
    desks: Vec<OverDesk>,
    current: usize,
    moves: bool,
    note: Option<String>,
    /// The window that was in front: found last, as you're already on it.
    pub(super) front: isize,
    /// The desktop it opened on.
    pub(super) desk: Option<GUID>,
    /// It has the keyboard to itself.
    pub(super) keys: bool,
    sent: Option<OverState>,
    /// Windows closed from it: when, and where each was in the list.
    closing: Vec<(isize, usize, Instant)>,
    /// The window last sent to another screen.
    sending: Option<Sending>,
    /// Windows went to another desktop under it.
    changed: Option<Instant>,
}

/// A window sent to another screen.
#[derive(Clone, Copy, Debug)]
struct Sending {
    hwnd: isize,
    screen: isize,
    since: Instant,
    /// When it was seen there.
    there: Option<Instant>,
}

/// How a window sent to another screen is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sent {
    /// None is on its way, or it's there.
    There,
    Going,
    /// It never went.
    Not(isize),
}

impl Over {
    pub(super) fn new(all: Vec<SwitchItem>, index: usize, front: isize) -> Self {
        Self { all, text: String::new(), spot: Spot::Window(index), from: index, desks: Vec::new(), current: 0, moves: false, note: None, front, desk: None, keys: false, sent: None, closing: Vec::new(), sending: None, changed: None }
    }

    /// The windows that match what's typed, in their order.
    pub(super) fn shown(&self) -> Vec<&SwitchItem> {
        self.all.iter().filter(|i| self.text.trim().is_empty() || found(&self.text, i).is_some()).collect()
    }

    pub(super) fn windows(&self) -> Vec<isize> {
        self.shown().iter().map(|i| i.hwnd).collect()
    }

    /// The marked window.
    pub(super) fn chosen(&self) -> Option<isize> {
        let Spot::Window(i) = self.spot else { return None };
        self.shown().get(i).map(|i| i.hwnd)
    }

    fn cards(&self) -> usize {
        if self.desks.is_empty() { 0 } else { self.desks.len() + 1 }
    }

    /// The strip's card `k`: a desktop, or the one that adds one, last.
    fn card(&self, k: usize) -> Spot {
        if k < self.desks.len() { Spot::Desk(k) } else { Spot::Add }
    }

    /// Along by `by`, round the ends, whatever the mark is on.
    pub(super) fn step(&mut self, by: i32) {
        let along = |at: usize, n: usize| (at as i32 + by).rem_euclid(n.max(1) as i32) as usize;
        self.spot = match self.spot {
            Spot::Window(i) => Spot::Window(along(i, self.shown().len())),
            Spot::Desk(k) => self.card(along(k, self.cards())),
            Spot::Add => self.card(along(self.desks.len(), self.cards())),
        };
        self.note = None;
    }

    /// Marks window `hwnd`; false if it isn't shown.
    pub(super) fn point_at(&mut self, hwnd: isize) -> bool {
        let at = self.shown().iter().position(|i| i.hwnd == hwnd);
        if let Some(i) = at {
            self.spot = Spot::Window(i);
        }
        at.is_some()
    }

    /// Up or down a row. `beside` is the window a row over (none past the
    /// last), and whether `at` is in the first row.
    pub(super) fn row(&mut self, down: bool, beside: impl Fn(usize, bool) -> Option<usize>) {
        self.note = None;
        let n = self.shown().len();
        match (self.spot, down) {
            (Spot::Window(i), _) => {
                if let Some(to) = beside(i, down).filter(|t| *t < n) {
                    self.spot = Spot::Window(to);
                } else if !down && self.cards() > 0 {
                    self.from = i;
                    self.spot = Spot::Desk(self.current.min(self.desks.len() - 1));
                }
            }
            (_, true) if n > 0 => self.spot = Spot::Window(self.from.min(n - 1)),
            _ => {}
        }
    }

    /// What's typed changed: the best match is marked, or with nothing typed
    /// the window that was.
    fn retyped(&mut self, was: Option<isize>) {
        self.note = None;
        if self.text.trim().is_empty() {
            let at = was.and_then(|h| self.shown().iter().position(|i| i.hwnd == h));
            self.spot = Spot::Window(at.unwrap_or(0));
            return;
        }
        let best = self.shown().iter().enumerate().max_by_key(|(k, i)| (found(&self.text, i), i.hwnd != self.front, std::cmp::Reverse(*k))).map(|(k, _)| k);
        self.spot = Spot::Window(best.unwrap_or(0));
    }

    pub(super) fn typed(&mut self, c: char) -> bool {
        if c.is_control() || (c.is_whitespace() && self.text.is_empty()) || self.text.chars().count() >= 60 {
            return false;
        }
        let was = self.chosen();
        self.text.push(c);
        self.retyped(was);
        true
    }

    fn rub_out(&mut self, word: bool) -> Do {
        if self.text.is_empty() {
            return Do::Nothing;
        }
        let was = self.chosen();
        if word {
            let kept = self.text.trim_end();
            // Past the space, however many bytes it takes.
            let to = kept.char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
            self.text.truncate(to);
        } else {
            self.text.pop();
        }
        self.retyped(was);
        Do::Changed
    }

    /// The desktop a window is on now; none when it's on all of them.
    fn desk_of(&self, hwnd: isize) -> Option<usize> {
        let mut on = self.desks.iter().enumerate().filter(|(_, d)| d.windows.iter().any(|w| w.hwnd == hwnd)).map(|(k, _)| k);
        on.next().filter(|_| on.next().is_none())
    }

    /// The marked window to desktop `k`, when it's another one.
    fn send(&self, k: usize) -> Do {
        let (Some(hwnd), Some(desk)) = (self.chosen(), self.desks.get(k)) else { return Do::Nothing };
        if !self.moves || self.desk_of(hwnd).is_none_or(|on| on == k) {
            return Do::Nothing;
        }
        Do::Move(hwnd, desk.id)
    }

    /// A key that isn't a character.
    pub(super) fn key(&mut self, vk: u16, ctrl: bool, shift: bool, beside: impl Fn(usize, bool) -> Option<usize>) -> Do {
        let before = (self.spot, self.note.is_some());
        match vk {
            VK_ESCAPE if !self.text.is_empty() => {
                let was = self.chosen();
                self.text.clear();
                self.retyped(was);
                return Do::Changed;
            }
            VK_ESCAPE => return Do::Cancel,
            VK_BACK => return self.rub_out(ctrl),
            VK_RETURN | VK_SPACE if vk == VK_RETURN || self.text.is_empty() => {
                return match self.spot {
                    Spot::Window(_) if self.chosen().is_some() => Do::Pick,
                    Spot::Window(_) => Do::Nothing,
                    Spot::Desk(k) => self.desks.get(k).map_or(Do::Nothing, |d| Do::Go(d.id)),
                    Spot::Add => Do::Add,
                };
            }
            VK_DELETE => {
                return match self.spot {
                    Spot::Window(_) => self.chosen().map_or(Do::Nothing, Do::Close),
                    Spot::Desk(k) if self.desks.len() > 1 => self.desks.get(k).map_or(Do::Nothing, |d| Do::Remove(d.id)),
                    _ => Do::Nothing,
                };
            }
            0x31..=0x39 if ctrl => return self.send((vk - 0x31) as usize),
            VK_LEFT | VK_RIGHT if ctrl => {
                let on = self.chosen().and_then(|h| self.desk_of(h));
                let to = on.and_then(|k| if vk == VK_LEFT { k.checked_sub(1) } else { Some(k + 1) });
                return to.map_or(Do::Nothing, |k| self.send(k));
            }
            VK_LEFT => self.step(-1),
            VK_RIGHT => self.step(1),
            VK_TAB => self.step(if shift { -1 } else { 1 }),
            VK_UP => self.row(false, beside),
            VK_DOWN => self.row(true, beside),
            VK_HOME | VK_END => {
                let last = |n: usize| if vk == VK_HOME { 0 } else { n.saturating_sub(1) };
                self.spot = match self.spot {
                    Spot::Window(_) => Spot::Window(last(self.shown().len())),
                    _ => self.card(last(self.cards())),
                };
                self.note = None;
            }
            _ => return Do::Nothing,
        }
        if (self.spot, self.note.is_some()) == before { Do::Nothing } else { Do::Changed }
    }

    /// The windows there are now: the ones it had keep their places, new
    /// ones come after them, and the mark stays on its window (or, gone, on
    /// the one that takes its place). One closed from it is left off while it
    /// goes; one that hasn't gone by then is back where it was.
    pub(super) fn relist(&mut self, now: Vec<SwitchItem>, at: Instant) {
        let marked = self.chosen();
        self.closing.retain(|(hwnd, ..)| now.iter().any(|n| n.hwnd == *hwnd));
        let going = |hwnd: isize| self.closing.iter().any(|(h, _, since)| *h == hwnd && at.saturating_duration_since(*since) < CLOSES_WITHIN);
        let mut now: Vec<Option<SwitchItem>> = now.into_iter().filter(|n| !going(n.hwnd)).map(Some).collect();
        let mut kept: Vec<SwitchItem> = Vec::with_capacity(now.len());
        for old in &self.all {
            if let Some(slot) = now.iter_mut().find(|n| n.as_ref().is_some_and(|n| n.hwnd == old.hwnd)) {
                kept.extend(slot.take());
            }
        }
        // The one closed last first: each place is from before the next went.
        for (hwnd, place, since) in std::mem::take(&mut self.closing).into_iter().rev() {
            if at.saturating_duration_since(since) < CLOSES_WITHIN {
                self.closing.insert(0, (hwnd, place, since));
            } else if let Some(item) = now.iter_mut().find(|n| n.as_ref().is_some_and(|n| n.hwnd == hwnd)).and_then(Option::take) {
                kept.insert(place.min(kept.len()), item);
            }
        }
        kept.extend(now.into_iter().flatten());
        self.all = kept;
        self.settle(marked);
    }

    /// A window closed from it goes at once.
    pub(super) fn remove(&mut self, hwnd: isize, at: Instant) {
        let marked = self.chosen();
        if let Some(place) = self.all.iter().position(|i| i.hwnd == hwnd) {
            self.all.remove(place);
            self.closing.push((hwnd, place, at));
        }
        for d in &mut self.desks {
            d.windows.retain(|w| w.hwnd != hwnd);
        }
        self.note = None;
        self.settle(marked);
    }

    fn settle(&mut self, marked: Option<isize>) {
        let Spot::Window(i) = self.spot else { return };
        let shown = self.windows();
        let at = marked.and_then(|h| shown.iter().position(|w| *w == h));
        self.spot = Spot::Window(at.unwrap_or(i.min(shown.len().saturating_sub(1))));
    }

    /// The desktops as they are now; the mark stays on its desktop.
    pub(super) fn set_desks(&mut self, desks: Vec<OverDesk>, current: usize, moves: bool) {
        let on = match self.spot {
            Spot::Desk(k) => self.desks.get(k).map(|d| d.id),
            _ => None,
        };
        self.desks = desks;
        for d in &mut self.desks {
            d.windows.retain(|w| !self.closing.iter().any(|(h, ..)| *h == w.hwnd));
        }
        self.current = current;
        self.moves = moves;
        self.spot = match self.spot {
            Spot::Desk(k) if !self.desks.is_empty() => Spot::Desk(self.desks.iter().position(|d| Some(d.id) == on).unwrap_or(k.min(self.desks.len() - 1))),
            Spot::Desk(_) | Spot::Add if self.desks.is_empty() => Spot::Window(self.from.min(self.shown().len().saturating_sub(1))),
            spot => spot,
        };
    }

    /// Whether the window sent to another screen is on it by `at`
    /// (`screen_of`: the screen a window is on).
    fn sent(&mut self, at: Instant, screen_of: impl Fn(isize) -> isize) -> Sent {
        let Some(s) = self.sending.as_mut().filter(|s| s.there.is_none()) else { return Sent::There };
        if screen_of(s.hwnd) == s.screen {
            s.there = Some(at);
            return Sent::There;
        }
        if at.saturating_duration_since(s.since) < GETS_THERE {
            return Sent::Going;
        }
        let hwnd = s.hwnd;
        self.sending = None;
        Sent::Not(hwnd)
    }

    /// When it has to be read again with nothing telling it to: a window is
    /// on its way out, or to another screen.
    fn again_in(&self, at: Instant) -> Option<u32> {
        let closes = self.closing.iter().map(|(.., since)| CLOSES_WITHIN.saturating_sub(at.saturating_duration_since(*since)).as_millis() as u32 + 1).min();
        let goes = self.sending.filter(|s| s.there.is_none()).map(|_| 2 * AGAIN_MS);
        closes.into_iter().chain(goes).min()
    }

    /// It lost the keyboard by `at`, with window `front` in front now: true
    /// when that's no window you went to, so it takes the keyboard back. A
    /// desktop changed under it, or a window it sent off woke up as it went.
    fn takes_back(&mut self, at: Instant, front: Option<isize>) -> bool {
        let just = |then: Instant| at.saturating_duration_since(then) < CHANGED_WITHIN;
        let changed = self.changed.take().is_some_and(just);
        // The taskbar, the desktop or nothing in front is no window either.
        changed || front.is_none_or(|f| self.sending.is_some_and(|s| s.hwnd == f && s.there.is_none_or(just)))
    }

    pub(super) fn say(&mut self, note: impl Into<String>) {
        self.note = Some(note.into());
    }

    /// What the island shows, when that's news to it.
    pub(super) fn news(&mut self) -> Option<OverState> {
        let state = OverState { items: self.shown().into_iter().cloned().collect(), spot: self.spot, text: self.text.clone(), desks: self.desks.clone(), current: self.current, moves: self.moves, note: self.note.clone() };
        if self.sent.as_ref() == Some(&state) {
            return None;
        }
        self.sent = Some(state.clone());
        Some(state)
    }
}

/// The strip's desktops: every window by the desktop it's on (`on`; none for
/// one on all of them), the one at the back first.
fn over_desks(d: &Desktops, windows: &[(Mini, Option<GUID>)]) -> Vec<OverDesk> {
    d.list
        .iter()
        .enumerate()
        .map(|(k, x)| OverDesk { id: x.id.to_u128(), name: x.title(k), windows: windows.iter().rev().filter(|(_, on)| on.is_none_or(|id| id == x.id)).map(|(w, _)| *w).collect() })
        .collect()
}

impl App {
    /// Every window at once in rows, whatever style Alt+Tab has, with the
    /// desktops over them: it stays open for the keys, the pointer and the
    /// dial. Again puts it away.
    pub(super) fn overview(&mut self) -> Result<(), String> {
        if self.switcher.is_open() {
            self.switch_close(false);
            return Ok(());
        }
        if !self.engine.config().island.switcher {
            return Err("Project Night Sky's window switcher is off".into());
        }
        if crate::fullscreen::busy() {
            return Err("A game or a presentation has the screen".into());
        }
        let front = self.window_you_were_in();
        self.overview_ready(front);
        // The hook keeps the keys until the overview's own window has them.
        nightsky_win::alt_tab::set_sticky_open(true);
        let d = self.desktops_now();
        if let Some(over) = self.switcher.over() {
            over.desk = d.list.get(d.current).map(|x| x.id);
            // The strip has its room from the first frame; what's on each
            // desktop comes right after.
            over.set_desks(over_desks(&d, &[]), d.current, d.full);
        }
        self.overview_show();
        self.overview_desks();
        self.overview_show();
        Ok(())
    }

    /// The pointer rested in the hot corner: all windows, unless something
    /// is up already or has the screen to itself.
    pub(super) fn on_corner(&mut self) {
        if self.switcher.is_open() || crate::fullscreen::taken(nightsky_win::window::front()) {
            return;
        }
        if let Err(why) = self.overview() {
            log::info(format!("the hot corner: {why}"));
        }
    }

    /// The corner makes way for something full screen, and for an
    /// administrator's window in front, which a click on it couldn't go on to.
    pub(super) fn corner_aside(&self) {
        let used = self.engine.config().switcher.corner().is_some();
        nightsky_win::corner::hide(used && (self.full_screen || nightsky_win::window::front().is_some_and(nightsky_win::window::above_us)));
    }

    /// The hot corner as it's set, on the screens there are now.
    pub(super) fn set_corner(&self) {
        let config = self.engine.config();
        let corner = config.switcher.corner().filter(|_| config.island.switcher);
        self.corner_aside();
        nightsky_win::corner::set(corner, config.switcher.corner_wait(), self.hwnd.0 as isize, super::WM_APP_CORNER);
    }

    /// Sends the island what's new.
    pub(super) fn overview_show(&mut self) {
        if let Some(state) = self.switcher.over_news() {
            self.island.show(Show::Switcher(SwitchShow::Overview(Box::new(state))));
        }
    }

    /// Reads the desktops and what's on each.
    fn overview_desks(&mut self) {
        let d = self.desktops_now();
        let windows: Vec<(Mini, Option<GUID>)> = focus::taskbar_windows_everywhere()
            .into_iter()
            .map(|(w, here)| {
                // One Windows can't place that shows here is on every desktop.
                let on = nightsky_win::desktops::desktop_of(w.hwnd);
                let on = if here && on.is_some_and(|id| !d.list.iter().any(|x| x.id == id)) { None } else { on };
                (Mini { hwnd: w.hwnd, at: w.at, minimized: w.minimized }, on)
            })
            .collect();
        if let Some(over) = self.switcher.over() {
            over.set_desks(over_desks(&d, &windows), d.current, d.full);
        }
    }

    /// Windows or desktops changed while it's up: it's read again shortly.
    pub(super) fn overview_soon(&self) {
        if self.switcher.is_over() {
            self.later(super::TIMER_OVERVIEW, AGAIN_MS);
        }
    }

    /// Reads it all again.
    pub(super) fn overview_again(&mut self) {
        if !self.switcher.is_over() {
            return;
        }
        // Windows went to another desktop meanwhile: its windows are the ones now.
        let d = self.desktops_now();
        let here = d.list.get(d.current).map(|x| x.id);
        let now = Instant::now();
        // Looked at first: once it's there, what's read next has it there.
        let stuck = match self.switcher.over().map(|o| o.sent(now, super::switcher::screen_of)) {
            Some(Sent::Not(hwnd)) => Some(hwnd),
            _ => None,
        };
        let items = self.overview_items();
        if let Some(over) = self.switcher.over() {
            over.relist(items, now);
            if here != over.desk {
                over.desk = here;
                over.changed = Some(now);
                // The one it came from isn't on this desktop.
                over.front = 0;
            }
        }
        self.overview_desks();
        match stuck {
            Some(hwnd) => self.overview_no(hwnd, refusal(hwnd)),
            None => self.overview_show(),
        }
        if let Some(ms) = self.switcher.over().and_then(|o| o.again_in(now)) {
            self.later(super::TIMER_OVERVIEW, ms);
        }
    }

    /// The overview's own window lost the keyboard: to another window you
    /// went to (it closes), or as a desktop changed (it takes it back).
    pub(super) fn overview_lost(&mut self) {
        if !self.switcher.is_over() || self.island.overview_has_keys() {
            return;
        }
        // Reads the desktop there is now, if that hasn't been done yet.
        self.overview_again();
        let front = nightsky_win::window::front();
        if self.switcher.over().is_some_and(|o| o.takes_back(Instant::now(), front)) {
            self.island.overview_take_keys();
        } else {
            self.switch_leave();
        }
    }

    /// Something was done on it.
    pub(super) fn on_overview(&mut self, said: OverSaid) {
        if !self.switcher.is_over() {
            return;
        }
        match said {
            OverSaid::Pick(hwnd) => {
                if self.switcher.over().is_some_and(|o| o.point_at(hwnd)) {
                    self.switch_close(true);
                }
            }
            OverSaid::Close(hwnd) => self.overview_do(Do::Close(hwnd)),
            OverSaid::Missed => self.switch_close(false),
            OverSaid::Turn(by) => {
                if let Some(over) = self.switcher.over() {
                    over.step(by);
                }
                self.overview_show();
            }
            OverSaid::Go(id) => self.overview_do(Do::Go(id)),
            OverSaid::Add => self.overview_do(Do::Add),
            OverSaid::Remove(id) => self.overview_do(Do::Remove(id)),
            OverSaid::Drop { hwnd, to } => self.overview_drop(hwnd, to),
            OverSaid::Typed(c) => {
                if self.switcher.over().is_some_and(|o| o.typed(c)) {
                    self.overview_show();
                }
            }
            OverSaid::Key { vk, ctrl, shift } => {
                let what = self.switcher.over().map_or(Do::Nothing, |o| o.key(vk, ctrl, shift, crate::island::spread::over));
                self.overview_do(what);
            }
            OverSaid::Focus(true) => {
                if let Some(over) = self.switcher.over() {
                    over.keys = true;
                }
                nightsky_win::alt_tab::set_sticky_open(false);
            }
            OverSaid::Focus(false) => self.later(super::TIMER_OVERVIEW_LOST, LOST_MS),
        }
    }

    pub(super) fn overview_do(&mut self, what: Do) {
        match what {
            Do::Nothing => {}
            Do::Changed => self.overview_show(),
            Do::Pick => self.switch_close(true),
            Do::Cancel => self.switch_close(false),
            Do::Close(hwnd) => {
                if nightsky_win::window::close(hwnd) {
                    if let Some(over) = self.switcher.over() {
                        over.remove(hwnd, Instant::now());
                    }
                    self.overview_show();
                    // One that asks first ("Save changes?") comes back.
                    self.overview_soon();
                } else {
                    self.overview_no(hwnd, "That window runs as administrator, so it can't be closed from here");
                }
            }
            Do::Go(id) => {
                self.ask_desktops(Ask::Go(Which::Id(GUID::from_u128(id))));
                self.switch_leave();
            }
            Do::Add => {
                self.ask_desktops(Ask::New { name: None, go: false });
            }
            Do::Remove(id) => {
                if self.desktops_now().list.len() > 1 {
                    self.ask_desktops(Ask::Close(Which::Id(GUID::from_u128(id))));
                }
            }
            Do::Move(hwnd, id) => self.overview_drop(hwnd, DropTo::Desk(id)),
        }
    }

    /// Sends a window where it was let go.
    fn overview_drop(&mut self, hwnd: isize, to: DropTo) {
        let to = match to {
            DropTo::Screen(screen) => {
                if nightsky_win::window_move::send(hwnd, screen) {
                    // It moves on its own thread: looked at until it's there.
                    if let Some(over) = self.switcher.over() {
                        over.sending = Some(Sending { hwnd, screen, since: Instant::now(), there: None });
                    }
                    self.overview_soon();
                } else {
                    self.overview_no(hwnd, refusal(hwnd));
                }
                return;
            }
            DropTo::Desk(id) => Which::Id(GUID::from_u128(id)),
            DropTo::NewDesk => {
                self.ask_desktops(Ask::New { name: None, go: false });
                Which::Made
            }
        };
        self.dock.desk_moving = Some((nightsky_win::desktops::icon_key(hwnd), Instant::now()));
        self.ask_desktops(Ask::MoveWindow { hwnd, to, follow: false });
    }

    /// What came of the windows sent to desktops.
    pub(super) fn overview_moves(&mut self, moves: Vec<(isize, bool)>) {
        for (hwnd, went) in moves {
            if went {
                self.overview_soon();
            } else {
                log::info("Windows didn't let a window go to another desktop");
                if self.switcher.is_over() {
                    self.overview_no(hwnd, refusal(hwnd));
                }
            }
        }
    }

    /// It couldn't be done: the window goes back, and why is said quietly.
    fn overview_no(&mut self, hwnd: isize, why: &str) {
        self.island.show(Show::Switcher(SwitchShow::Refused(hwnd)));
        if let Some(over) = self.switcher.over() {
            over.say(why);
        }
        self.overview_show();
    }
}

fn refusal(hwnd: isize) -> &'static str {
    if nightsky_win::window::above_us(hwnd) {
        "That window runs as administrator, so it can't be moved from here"
    } else {
        "Windows didn't let that window move"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(hwnd: isize, app: &str, title: &str) -> SwitchItem {
        SwitchItem { hwnd, title: title.into(), app: app.into(), icon: String::new(), at: (0, 0, 800, 600), minimized: false, above_us: false }
    }

    fn some() -> Vec<SwitchItem> {
        vec![item(1, "Firefox", "Rust book"), item(2, "Notepad", "Firework plans"), item(3, "Firefox", "Weather"), item(4, "Terminal", "build"), item(5, "Word", "My fire drill")]
    }

    fn over() -> Over {
        Over::new(some(), 1, 1)
    }

    fn desk(id: u128, windows: &[isize]) -> OverDesk {
        OverDesk { id, name: format!("Desktop {id}"), windows: windows.iter().map(|h| Mini { hwnd: *h, at: (0, 0, 800, 600), minimized: false }).collect() }
    }

    fn desks() -> Vec<OverDesk> {
        vec![desk(10, &[1, 2, 3]), desk(20, &[4]), desk(30, &[5])]
    }

    /// Two rows: three windows, then two.
    fn beside(at: usize, down: bool) -> Option<usize> {
        match (at, down) {
            (0..=2, true) => Some((at + 3).min(4)),
            (3..=4, false) => Some(at - 3),
            _ => None,
        }
    }

    fn typed(o: &mut Over, text: &str) {
        text.chars().for_each(|c| {
            o.typed(c);
        });
    }

    #[test]
    fn typing_keeps_what_matches_in_order_and_marks_the_best() {
        let mut o = over();
        typed(&mut o, "fire");
        assert_eq!(o.windows(), [1, 2, 3, 5], "by app and by title, in their order");
        assert_eq!(o.chosen(), Some(3), "an app that starts with it, and not the one you're on");
        typed(&mut o, " DRILL");
        assert_eq!((o.windows(), o.chosen()), (vec![5], Some(5)), "every word, in either");
        assert_eq!(o.key(VK_BACK, true, false, beside), Do::Changed);
        assert_eq!(o.text, "fire ", "the last word");
        assert_eq!(o.windows(), [1, 2, 3, 5]);
        typed(&mut o, "zzz");
        assert_eq!((o.windows(), o.chosen()), (vec![], None));
        assert_eq!(o.key(VK_RETURN, false, false, beside), Do::Nothing, "nothing to open");
        assert_eq!(o.key(VK_DELETE, false, false, beside), Do::Nothing);
        o.step(1);
        assert_eq!(o.spot, Spot::Window(0), "and nothing to go along");
        // Escape clears what's typed first, then closes.
        assert_eq!(o.key(VK_ESCAPE, false, false, beside), Do::Changed);
        assert_eq!(o.windows().len(), 5);
        assert_eq!(o.key(VK_ESCAPE, false, false, beside), Do::Cancel);
        assert_eq!(o.key(VK_BACK, false, false, beside), Do::Nothing);
    }

    #[test]
    fn a_title_that_starts_with_it_beats_one_that_only_has_it() {
        let mut o = Over::new(vec![item(1, "A", "xbuild"), item(2, "B", "the build"), item(3, "C", "build")], 0, 0);
        typed(&mut o, "build");
        assert_eq!(o.chosen(), Some(3));
        o.remove(3, Instant::now());
        assert_eq!(o.windows(), [1, 2]);
        typed(&mut o, " ");
        assert_eq!(o.chosen(), Some(2), "then a word that does");
    }

    #[test]
    fn space_picks_until_something_is_typed_and_clearing_goes_back_to_the_window() {
        let mut o = over();
        assert_eq!(o.key(VK_SPACE, false, false, beside), Do::Pick);
        assert!(!o.typed(' '), "a space first is no search");
        typed(&mut o, "w");
        assert_eq!(o.key(VK_SPACE, false, false, beside), Do::Nothing, "now it's typed");
        assert_eq!(o.key(VK_BACK, false, false, beside), Do::Changed);
        assert_eq!(o.chosen(), Some(5), "the one found stays marked");
        assert!(!o.typed('\u{8}') && !o.typed('\r'));
    }

    #[test]
    fn the_arrows_go_along_the_rows_and_up_to_the_desktops() {
        let mut o = over();
        o.set_desks(desks(), 1, true);
        assert_eq!(o.key(VK_DOWN, false, false, beside), Do::Changed);
        assert_eq!(o.spot, Spot::Window(4));
        assert_eq!(o.key(VK_DOWN, false, false, beside), Do::Nothing, "nothing below");
        assert_eq!(o.key(VK_RIGHT, false, false, beside), Do::Changed);
        assert_eq!(o.spot, Spot::Window(0), "round the end");
        o.key(VK_TAB, false, true, beside);
        assert_eq!(o.spot, Spot::Window(4));
        o.key(VK_UP, false, false, beside);
        o.key(VK_UP, false, false, beside);
        assert_eq!(o.spot, Spot::Desk(1), "the desktop you're on");
        assert_eq!(o.key(VK_RETURN, false, false, beside), Do::Go(20));
        assert_eq!(o.key(VK_DELETE, false, false, beside), Do::Remove(20));
        o.key(VK_END, false, false, beside);
        assert_eq!((o.spot, o.key(VK_RETURN, false, false, beside)), (Spot::Add, Do::Add));
        assert_eq!(o.key(VK_DELETE, false, false, beside), Do::Nothing);
        o.key(VK_RIGHT, false, false, beside);
        assert_eq!(o.spot, Spot::Desk(0));
        o.key(VK_DOWN, false, false, beside);
        assert_eq!(o.spot, Spot::Window(1), "back where it came from");
        // With no desktops to be had there's no strip to go to.
        o.set_desks(vec![], 0, false);
        assert_eq!(o.key(VK_UP, false, false, beside), Do::Nothing);
    }

    #[test]
    fn a_window_goes_to_a_desktop_by_its_number_or_the_next_one_along() {
        let mut o = over();
        o.set_desks(desks(), 0, true);
        assert_eq!(o.key(0x32, true, false, beside), Do::Move(2, 20));
        assert_eq!(o.key(0x31, true, false, beside), Do::Nothing, "it's there");
        assert_eq!(o.key(0x39, true, false, beside), Do::Nothing, "there's no ninth");
        assert_eq!(o.key(VK_RIGHT, true, false, beside), Do::Move(2, 20));
        assert_eq!(o.key(VK_LEFT, true, false, beside), Do::Nothing);
        assert_eq!(o.key(0x32, false, false, beside), Do::Nothing, "without Ctrl it's typed");
        o.point_at(5);
        assert_eq!(o.key(VK_LEFT, true, false, beside), Do::Move(5, 20));
        // One on every desktop stays, and so does everything when they can't be moved.
        o.set_desks(vec![desk(10, &[5]), desk(20, &[5])], 0, true);
        assert_eq!(o.key(0x32, true, false, beside), Do::Nothing);
        o.set_desks(desks(), 0, false);
        assert_eq!(o.key(0x32, true, false, beside), Do::Nothing);
    }

    #[test]
    fn windows_that_come_and_go_leave_the_others_in_their_places() {
        let mut o = over();
        o.point_at(4);
        let mut now = some();
        now.retain(|i| i.hwnd != 2);
        now.insert(0, item(9, "New", "new"));
        now.reverse();
        let t = Instant::now();
        o.relist(now, t);
        assert_eq!(o.windows(), [1, 3, 4, 5, 9]);
        assert_eq!(o.chosen(), Some(4), "the mark stays on its window");
        o.remove(4, t);
        assert_eq!(o.chosen(), Some(5), "then on the one that takes its place");
        o.remove(9, t);
        o.remove(5, t);
        assert_eq!(o.chosen(), Some(3));
        o.relist(vec![], t);
        assert_eq!((o.chosen(), o.spot), (None, Spot::Window(0)));
    }

    #[test]
    fn a_closed_window_stays_off_while_it_goes_and_one_that_asks_first_is_back_in_its_place() {
        let (mut o, t) = (over(), Instant::now());
        let after = |ms| t + Duration::from_millis(ms);
        o.point_at(2);
        o.remove(2, t);
        o.remove(3, t);
        assert_eq!((o.windows(), o.chosen()), (vec![1, 4, 5], Some(4)));
        // Windows still has both a moment later: nothing moves for it.
        o.relist(some(), after(60));
        o.set_desks(desks(), 0, true);
        assert_eq!((o.windows(), o.chosen()), (vec![1, 4, 5], Some(4)));
        assert_eq!(o.desks[0].windows.iter().map(|w| w.hwnd).collect::<Vec<_>>(), [1], "nor on its desktop");
        assert_eq!(o.again_in(after(60)), Some(1441), "looked at again when it has had its time");
        // One went; the other asked whether to save.
        let mut now = some();
        now.retain(|i| i.hwnd != 3);
        o.relist(now.clone(), after(1501));
        assert_eq!((o.windows(), o.chosen()), (vec![1, 2, 4, 5], Some(4)), "back where it was, and the mark stays");
        assert_eq!(o.again_in(after(1501)), None, "nothing left to wait for");
        // Two that both come back are in their old order.
        o.remove(1, after(2000));
        o.remove(2, after(2000));
        o.relist(now, after(4000));
        assert_eq!(o.windows(), [1, 2, 4, 5]);
    }

    #[test]
    fn a_window_sent_to_a_slow_screen_has_time_to_get_there() {
        let (mut o, t) = (over(), Instant::now());
        let after = |ms| t + Duration::from_millis(ms);
        let going = Sending { hwnd: 2, screen: 7, since: t, there: None };
        assert_eq!((o.sent(t, |_| 1), o.again_in(t)), (Sent::There, None), "none was sent");
        o.sending = Some(going);
        assert_eq!(o.sent(after(60), |_| 1), Sent::Going);
        assert!(o.again_in(after(60)).is_some(), "it's looked at again");
        assert_eq!(o.sent(after(900), |_| 7), Sent::There);
        assert_eq!(o.again_in(after(900)), None);
        assert_eq!(o.sent(after(9000), |_| 1), Sent::There, "moved on by itself: that's no refusal");
        o.sending = Some(going);
        assert_eq!(o.sent(after(3001), |_| 1), Sent::Not(2));
        assert_eq!((o.sent(after(3002), |_| 1), o.again_in(after(3002))), (Sent::There, None), "said once");
    }

    #[test]
    fn it_takes_the_keyboard_back_unless_you_went_to_a_window() {
        let (mut o, t) = (over(), Instant::now());
        let after = |ms| t + Duration::from_millis(ms);
        assert!(!o.takes_back(t, Some(4)), "you clicked a window on another screen");
        assert!(o.takes_back(t, None), "the desktop or the taskbar");
        // The desktop changed under it, and was read again before this.
        o.changed = Some(t);
        assert!(o.takes_back(after(120), Some(4)));
        assert!(!o.takes_back(after(130), Some(4)), "that counts once");
        o.changed = Some(t);
        assert!(!o.takes_back(after(5000), Some(4)), "and not for long");
        // One it sent to another screen woke up on the way.
        o.sending = Some(Sending { hwnd: 4, screen: 7, since: t, there: Some(after(300)) });
        assert!(o.takes_back(after(400), Some(4)) && !o.takes_back(after(400), Some(5)));
        assert!(!o.takes_back(after(5000), Some(4)), "you went to it yourself");
    }

    #[test]
    fn a_word_goes_whatever_the_space_before_it() {
        for space in [' ', '\u{A0}', '\u{3000}'] {
            let mut o = over();
            typed(&mut o, &format!("fire{space}drill"));
            o.key(VK_BACK, true, false, beside);
            assert_eq!(o.text, format!("fire{space}"));
        }
    }

    #[test]
    fn the_mark_stays_on_its_desktop_as_they_come_and_go() {
        let mut o = over();
        o.set_desks(desks(), 0, true);
        o.spot = Spot::Desk(2);
        o.set_desks(vec![desk(10, &[]), desk(30, &[])], 0, true);
        assert_eq!(o.spot, Spot::Desk(1));
        o.set_desks(vec![desk(10, &[])], 0, true);
        assert_eq!(o.spot, Spot::Desk(0));
        assert_eq!(o.key(VK_DELETE, false, false, beside), Do::Nothing, "the last one stays");
        o.set_desks(vec![], 0, true);
        assert!(matches!(o.spot, Spot::Window(_)));
    }

    #[test]
    fn the_island_only_hears_what_is_new() {
        let mut o = over();
        assert!(o.news().is_some());
        assert_eq!(o.news(), None);
        o.step(1);
        assert_eq!(o.news().unwrap().spot, Spot::Window(2));
        o.say("no");
        assert_eq!(o.news().unwrap().note.as_deref(), Some("no"));
        o.step(1);
        assert_eq!(o.news().unwrap().note, None, "said until the next thing you do");
    }

    #[test]
    fn a_desktops_windows_are_the_back_one_first_and_one_on_all_is_on_each() {
        use nightsky_win::desktops::Desktop;
        let id = |n: u128| GUID::from_u128(n);
        let d = Desktops { list: vec![Desktop { id: id(1), ..Default::default() }, Desktop { id: id(2), name: "Work".into(), ..Default::default() }], current: 0, full: true };
        let w = |h: isize| Mini { hwnd: h, at: (0, 0, 1, 1), minimized: false };
        let on = over_desks(&d, &[(w(1), Some(id(1))), (w(2), None), (w(3), Some(id(2))), (w(4), Some(id(1)))]);
        let hwnds = |k: usize| on[k].windows.iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((on[0].name.as_str(), on[1].name.as_str()), ("Desktop 1", "Work"));
        assert_eq!((hwnds(0), hwnds(1)), (vec![4, 2, 1], vec![3, 2]));
    }
}
