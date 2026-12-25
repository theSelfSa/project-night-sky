//! The window switcher, from Alt+Tab and from the dial; with `[switcher]`,
//! from Win+Tab (held on Win) and Ctrl+Alt+Tab (it stays open), and the
//! pointer: a click picks, a middle click or the X closes, the wheel moves.
//! Which windows it lists: this desktop or all, this screen only, never the
//! excluded apps, and at most so many. Alt and the key above Tab lists only
//! the front app's own, grouped as the dock groups them.

use std::time::{Duration, Instant};

use nightsky_engine::{SwitchDesktops, SwitchOp, SwitcherSettings};
use nightsky_win::focus::SwitchWindow;
use nightsky_win::{focus, input};
use windows::Win32::UI::WindowsAndMessaging::SetTimer;

use super::overview::{Do, Over};
use super::{App, TIMER_SAME_APP, TIMER_SWITCH, WM_APP_SWITCH, window_icon};
use crate::island::{Show, SwitchItem, SwitchShow};
use crate::log;

/// How long after a window came or went the front app's are counted again.
const SAME_APP_MS: u32 = 80;
/// A quick Alt+Tab flips windows without any of this coming up.
const SWITCH_SHOW_MS: u128 = 90;
/// How often Alt is looked at while the switcher is open.
const SWITCH_POLL_MS: u32 = 15;
/// How long without a key before `nightsky-keys` is checked on.
const TOLD_CHECK: Duration = Duration::from_secs(1);
/// How long without a key before it's no longer trusted to say Alt came up: a
/// secure desktop hides that from it as well.
const TOLD_LIMIT: Duration = Duration::from_secs(15);

pub(super) const VK_ALT: u16 = 0xA4;

/// Windhawk's mod that replaces Alt+Tab with its own switcher.
pub(super) const WINDHAWK_ALT_TAB: &str = "alt-tab-flip-3d";

/// Project Night Sky's window switcher, and Windows' own.
#[derive(Default)]
pub(super) struct SwitcherState {
    /// The window switcher, while it's open.
    open: Option<Switching>,
    /// Windows' own switcher is in front.
    windows_up: bool,
    /// Windows' switcher, opened from the dial, closed without Alt's release
    /// going through.
    alt_owed: bool,
    /// Windhawk's Alt+Tab mod is on, and Project Night Sky's keys hold off for it.
    held_off: bool,
    /// Windhawk's mods, watched so a switch there is seen at once.
    windhawk: Option<nightsky_win::window_motion::WindhawkWatch>,
}

/// What keeps a switcher open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// Alt+Tab: letting go of Alt picks.
    Alt,
    /// Win+Tab: letting go of Win picks.
    Win,
    /// The dial, or Ctrl+Alt+Tab: it stays open until a pick or Esc.
    Nothing,
}

/// An open window switcher.
struct Switching {
    windows: Vec<isize>,
    index: usize,
    /// What's held on the keyboard: letting go of it picks.
    held: Held,
    since: Instant,
    /// It came up on screen (a quick Alt+Tab never does).
    shown: bool,
    /// `nightsky-keys` says when Alt (or Win) comes up: over an administrator
    /// window it always reads as up from here.
    told: bool,
    /// The last key that moved it.
    touched: Instant,
    items: Vec<SwitchItem>,
    /// All windows at once: what it lists and marks is in here instead.
    over: Option<Box<Over>>,
}

impl SwitcherState {
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// All windows at once is up.
    pub(super) fn is_over(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.over.is_some())
    }

    pub(super) fn over(&mut self) -> Option<&mut Over> {
        self.open.as_mut()?.over.as_deref_mut()
    }

    pub(super) fn over_news(&mut self) -> Option<crate::island::OverState> {
        self.over()?.news()
    }
}

/// What the switcher should do after a look at Alt.
#[derive(Debug, PartialEq)]
enum Tick {
    /// Alt came up: the window it's on is the choice.
    Pick,
    /// Time to come up on screen.
    Show(SwitchShow),
    Wait,
}

impl Switching {
    /// Opens `step` away from the window in front, which comes first. `None`
    /// with no windows to switch between.
    fn new(items: Vec<SwitchItem>, held: Held, step: i32, now: Instant) -> Option<Self> {
        if items.is_empty() {
            return None;
        }
        let n = items.len() as i32;
        let index = if n == 1 { 0 } else { step.rem_euclid(n) as usize };
        let windows = items.iter().map(|i| i.hwnd).collect();
        Some(Self { windows, index, held, since: now, shown: false, told: false, touched: now, items, over: None })
    }

    /// From now on it stays open with the keys let go (Ctrl+Alt+Tab).
    fn stay_open(&mut self) {
        self.held = Held::Nothing;
        self.told = false;
    }

    /// Lets go of a key (or the helper's word for it) picks.
    fn picks_on_release(&self) -> bool {
        self.held != Held::Nothing
    }

    /// Goes to `hwnd`; what to tell the island, if it's up and that moved it.
    fn point_at(&mut self, hwnd: isize) -> Option<SwitchShow> {
        let at = self.windows.iter().position(|w| *w == hwnd)?;
        let moved = at != self.index;
        self.index = at;
        (self.shown && moved).then_some(SwitchShow::Move(at))
    }

    /// A window closed from it goes from the list. The one after it takes
    /// its place if it was the chosen one (the one before, at the end). None
    /// if it isn't on the list; then what to tell the island, if it's up.
    fn remove(&mut self, hwnd: isize) -> Option<Option<SwitchShow>> {
        let at = self.windows.iter().position(|w| *w == hwnd)?;
        self.windows.remove(at);
        if at < self.items.len() {
            self.items.remove(at);
        }
        if at < self.index || (at == self.index && self.index >= self.windows.len()) {
            self.index = self.index.saturating_sub(1);
        }
        Some(self.shown.then_some(SwitchShow::Remove { hwnd, index: self.index }))
    }

    /// Comes up on screen.
    fn reveal(&mut self) -> SwitchShow {
        self.shown = true;
        SwitchShow::Open { items: std::mem::take(&mut self.items), index: self.index }
    }

    /// Moves along, round the ends; what to tell the island, if it's up.
    fn step(&mut self, step: i32) -> Option<SwitchShow> {
        self.index = (self.index as i32 + step).rem_euclid(self.windows.len() as i32) as usize;
        self.shown.then_some(SwitchShow::Move(self.index))
    }

    /// A key moved it, through `nightsky-keys` if `helper`.
    fn pressed(&mut self, helper: bool, now: Instant) {
        self.told |= helper;
        self.touched = now;
    }

    /// Stops waiting for `nightsky-keys` if it went quiet. True if that just happened.
    fn helper_went_quiet(&mut self, now: Instant, helper_runs: impl FnOnce() -> bool) -> bool {
        let quiet = self.told && stop_waiting_for_helper(now.saturating_duration_since(self.touched), helper_runs);
        self.told &= !quiet;
        quiet
    }

    /// What to do, given whether the held key (Alt or Win) is down.
    fn tick(&mut self, down: bool, now: Instant) -> Tick {
        if self.picks_on_release() && !self.told && !down {
            Tick::Pick
        } else if !self.shown && now.saturating_duration_since(self.since).as_millis() >= SWITCH_SHOW_MS {
            Tick::Show(self.reveal())
        } else {
            Tick::Wait
        }
    }

    /// The window it's on.
    fn chosen(&self) -> Option<isize> {
        match &self.over {
            Some(over) => over.chosen(),
            None => self.windows.get(self.index).copied(),
        }
    }

    /// What to tell the island when it closes, if it ever came up.
    fn closing(&self, picked: bool) -> Option<SwitchShow> {
        self.shown.then_some(SwitchShow::Close { picked })
    }
}

/// Whether to stop waiting for `nightsky-keys` and look at Alt instead, after
/// `quiet` without a key.
fn stop_waiting_for_helper(quiet: Duration, helper_runs: impl FnOnce() -> bool) -> bool {
    quiet >= TOLD_LIMIT || (quiet >= TOLD_CHECK && !helper_runs())
}

/// What a message from the Alt+Tab hook, `nightsky-keys` or the island's
/// pointer means.
#[derive(Debug, PartialEq)]
enum SwitchKey {
    /// Change the volume by this many percent.
    Volume(i8),
    Mute,
    /// Tab or Shift+Tab: opens the switcher, or moves it; held on Alt, on
    /// Win (Win+Tab), or on nothing (Ctrl+Alt+Tab: it stays open).
    Tab { step: i32, helper: bool, held: Held },
    /// Win+Tab's Tab, still held and repeating.
    TabAgain { step: i32, helper: bool },
    /// Alt and the key above Tab: the front app's own windows.
    Same { step: i32, helper: bool },
    /// An arrow, or the wheel, only moves an open switcher.
    Arrow(i32),
    /// The arrow up, or `down`: a row up or down, where there are rows.
    Row { down: bool },
    /// `nightsky-keys` saw Alt (or Win) come up; `refused`, and it couldn't
    /// pass on changing the front window.
    Released { refused: bool },
    /// Enter or Space, in one that stays open.
    Enter,
    Cancel,
    /// The pointer clicked a window, or closed one.
    PickAt(isize),
    CloseAt(isize),
    /// A click on the switcher that found no window.
    Missed,
    Nothing,
}

fn read_key(key: usize) -> SwitchKey {
    use nightsky_win::alt_tab::{
        CANCEL, CLOSE_AT, DOWN, ENTER, FROM_HELPER, LEFT, MISSED, NEXT, PICK_AT, POINTER_SHIFT, PREVIOUS, REFUSED, RELEASED, REPEAT, RIGHT, SAME_NEXT, SAME_PREVIOUS, STICKY_NEXT, STICKY_PREVIOUS, UP, VOLUME_DOWN, VOLUME_MUTE, VOLUME_UP, WIN_NEXT, WIN_PREVIOUS,
    };
    let hwnd = (key >> POINTER_SHIFT) as isize;
    match key & 0xF000 {
        PICK_AT if hwnd != 0 => return SwitchKey::PickAt(hwnd),
        CLOSE_AT if hwnd != 0 => return SwitchKey::CloseAt(hwnd),
        0 => {}
        _ => return SwitchKey::Nothing,
    }
    let (key, helper) = (key & !FROM_HELPER, key & FROM_HELPER != 0);
    match key {
        VOLUME_UP => SwitchKey::Volume(2),
        VOLUME_DOWN => SwitchKey::Volume(-2),
        VOLUME_MUTE => SwitchKey::Mute,
        NEXT => SwitchKey::Tab { step: 1, helper, held: Held::Alt },
        PREVIOUS => SwitchKey::Tab { step: -1, helper, held: Held::Alt },
        WIN_NEXT => SwitchKey::Tab { step: 1, helper, held: Held::Win },
        WIN_PREVIOUS => SwitchKey::Tab { step: -1, helper, held: Held::Win },
        key if key == WIN_NEXT | REPEAT => SwitchKey::TabAgain { step: 1, helper },
        key if key == WIN_PREVIOUS | REPEAT => SwitchKey::TabAgain { step: -1, helper },
        SAME_NEXT => SwitchKey::Same { step: 1, helper },
        SAME_PREVIOUS => SwitchKey::Same { step: -1, helper },
        STICKY_NEXT => SwitchKey::Tab { step: 1, helper, held: Held::Nothing },
        STICKY_PREVIOUS => SwitchKey::Tab { step: -1, helper, held: Held::Nothing },
        RELEASED => SwitchKey::Released { refused: false },
        REFUSED => SwitchKey::Released { refused: true },
        ENTER => SwitchKey::Enter,
        CANCEL => SwitchKey::Cancel,
        LEFT => SwitchKey::Arrow(-1),
        RIGHT => SwitchKey::Arrow(1),
        UP => SwitchKey::Row { down: false },
        DOWN => SwitchKey::Row { down: true },
        MISSED => SwitchKey::Missed,
        _ => SwitchKey::Nothing,
    }
}

/// Of `windows` (the one used last first), those the switcher lists: none
/// of the excluded apps; with `here`, only those on the screen it opens on
/// (all of them if that screen has none); and at most `most`.
fn kept(windows: Vec<SwitchWindow>, exclude: &[String], here: Option<&dyn Fn(&SwitchWindow) -> bool>, most: Option<usize>) -> Vec<SwitchWindow> {
    let mut list: Vec<SwitchWindow> = windows.into_iter().filter(|w| !crate::fullscreen::excepted(exclude, w.path.as_deref(), w.app_id.as_deref())).collect();
    if let Some(here) = here {
        let on_it: Vec<SwitchWindow> = list.iter().filter(|w| here(w)).cloned().collect();
        if !on_it.is_empty() {
            list = on_it;
        }
    }
    if let Some(most) = most {
        list.truncate(most.max(1));
    }
    list
}

/// The front app's own windows, of `windows` with each one's app as the dock
/// groups them (`key`): the one in front first, then as they were used. None
/// when the one in front isn't on the list.
fn same_app(windows: Vec<SwitchWindow>, front: isize, mut key: impl FnMut(&SwitchWindow) -> String) -> Vec<SwitchWindow> {
    let Some(at) = windows.iter().position(|w| w.hwnd == front) else { return Vec::new() };
    let app = key(&windows[at]);
    let mut list: Vec<SwitchWindow> = windows.into_iter().filter(|w| w.hwnd == front || key(w) == app).collect();
    if let Some(at) = list.iter().position(|w| w.hwnd == front) {
        list[..=at].rotate_right(1);
    }
    list
}

/// How far along to open: one past the window in front, as Alt+Tab does; but
/// when the window in front isn't on the list (an excluded app, another
/// screen), its first window is already the one past it.
fn first_step(front_listed: bool, step: i32) -> i32 {
    if front_listed || step <= 0 { step } else { step - 1 }
}

/// Which desktops' windows to list.
fn all_desktops(s: &SwitcherSettings) -> bool {
    match s.desktops() {
        SwitchDesktops::This => false,
        SwitchDesktops::All => true,
        SwitchDesktops::Windows => nightsky_win::desktops::alt_tab_shows_all(),
    }
}

/// The screen a window is on (a minimized one: where it was).
pub(super) fn screen_of(hwnd: isize) -> isize {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    // SAFETY: a plain query; a stale handle gives the nearest screen.
    unsafe { MonitorFromWindow(windows::Win32::Foundation::HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST) }.0 as isize
}

/// Whether a window can take the keyboard back: it's there, not minimized,
/// and on this desktop.
fn still_here(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
    let window = windows::Win32::Foundation::HWND(hwnd as *mut _);
    // SAFETY: plain queries; a window that closed isn't visible.
    hwnd != 0 && unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() } && nightsky_win::desktops::on_this_desktop(hwnd)
}

/// The window in front, and the screen the switcher comes up on: its screen,
/// as the island places it.
fn front() -> (isize, isize) {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: plain queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        (hwnd.0 as isize, MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY).0 as isize)
    }
}

impl App {
    /// Says so in the log when Windows' own switcher takes the screen, which
    /// shouldn't happen while Project Night Sky's Alt+Tab is on.
    pub(super) fn note_windows_switcher(&mut self) {
        let up = nightsky_win::alt_tab::windows_switcher_in_front();
        if up && !self.switcher.windows_up {
            if alt_down() {
                log::warn("Windows' own Alt+Tab came up");
                // Windows may have dropped the hook for being slow.
                nightsky_win::alt_tab::rearm();
                nightsky_win::mouse::rearm();
                nightsky_win::hold::rearm();
            } else {
                log::warn("Windows' task view came up");
            }
        }
        self.switcher.windows_up = up;
    }

    /// Windows lets only the app that last pressed a key change the front
    /// window: a key nothing uses makes that us. Alt round it keeps it from
    /// reaching the app. Alt comes up before the window moves: Windows drops our
    /// keys once an admin window is in front, and Alt would stay down.
    pub(super) fn bring_to_front(&self, hwnd: isize) -> bool {
        may_switch();
        focus::bring_forward(hwnd)
    }

    /// The same at once: a minimized window comes straight back without its
    /// flight out of the dock, for keys that go to it right after.
    pub(super) fn bring_to_front_now(&self, hwnd: isize) -> bool {
        may_switch();
        focus::bring_forward_now(hwnd)
    }

    /// As [`Self::bring_to_front`], for a window picked in the switcher or
    /// on the dock: one that wasn't minimized arrives with window motion's
    /// Switch effect, while the switcher's own close runs as it does.
    pub(super) fn switch_to_front(&self, hwnd: isize) -> bool {
        may_switch();
        focus::switch_to(hwnd)
    }

    /// Takes Alt+Tab (and Win+Tab, Ctrl+Alt+Tab if asked), or gives them
    /// back to Windows. While Windhawk's Flip 3D mod is on it takes none of
    /// them: the mod swallows Alt+Tab in its own hook in Explorer, and with
    /// two hooks the one set last hears the keys first, so which switcher
    /// came up would be down to which started last. The dial still opens
    /// Project Night Sky's.
    pub(super) fn set_switch_keys(&mut self) {
        let config = self.engine.config();
        let (on, keys) = (config.island.switcher, config.switcher.clone());
        let windhawk = nightsky_win::window_motion::windhawk_on(WINDHAWK_ALT_TAB);
        if on && self.switcher.windhawk.is_none() {
            self.switcher.windhawk = nightsky_win::window_motion::WindhawkWatch::new();
        }
        let held_off = on && windhawk;
        if held_off != self.switcher.held_off {
            if held_off {
                log::warn(format!("Windhawk's {WINDHAWK_ALT_TAB} mod is on: Project Night Sky leaves Alt+Tab to it"));
            } else if on {
                log::info(format!("Windhawk's {WINDHAWK_ALT_TAB} mod is off: Project Night Sky takes Alt+Tab again"));
            }
            self.switcher.held_off = held_off;
        }
        let take = on && !held_off;
        nightsky_win::alt_tab::set(take, self.hwnd.0 as isize, WM_APP_SWITCH);
        nightsky_win::alt_tab::set_switch_keys(take && keys.win_tab, take && keys.sticky);
        nightsky_win::alt_tab::set_same_app(keys.same_app_scan().filter(|_| take).unwrap_or(0));
        self.note_same_app();
        self.set_corner();
    }

    /// Whether the front app has another window to go to: only then is its
    /// key taken at all. Looked at as windows come, go and change places, and
    /// never while a switcher is up.
    pub(super) fn note_same_app(&mut self) {
        let config = self.engine.config();
        if self.switcher.open.is_some() {
            return;
        }
        let on = config.island.switcher && !self.switcher.held_off && config.switcher.same_app;
        let many = on && self.same_windows().len() > 1;
        nightsky_win::alt_tab::set_same_many(many);
    }

    /// A window came or went: the front app may have another now.
    pub(super) fn same_app_soon(&self) {
        if self.engine.config().switcher.same_app {
            self.later(TIMER_SAME_APP, SAME_APP_MS);
        }
    }

    /// The front app's windows, on the desktops and the screen the switcher
    /// lists; one left out of Alt+Tab still has its own.
    fn same_windows(&mut self) -> Vec<SwitchWindow> {
        let settings = &self.engine.config().switcher;
        let (this_screen, everywhere) = (settings.this_screen, all_desktops(settings));
        let (front, screen) = front();
        if front == 0 {
            return Vec::new();
        }
        let mut windows = if everywhere { focus::switchable_everywhere() } else { focus::switchable() };
        if this_screen {
            windows.retain(|w| w.hwnd == front || screen_of(w.hwnd) == screen);
        }
        if windows.len() < 2 || !windows.iter().any(|w| w.hwnd == front) {
            return Vec::new();
        }
        let pins = self.pins();
        same_app(windows, front, |w| self.window_key(w, &pins))
    }

    /// Looks again when a Windhawk mod is switched on or off.
    pub(super) fn windhawk_switcher_check(&mut self) {
        if self.switcher.windhawk.as_ref().is_some_and(nightsky_win::window_motion::WindhawkWatch::changed) {
            self.set_switch_keys();
        }
    }

    /// For `nightsky status`: who has the keys.
    pub(super) fn switcher_status(&self) -> serde_json::Value {
        let config = self.engine.config();
        serde_json::json!({
            "on": config.island.switcher,
            "windhawk": nightsky_win::window_motion::windhawk_on(WINDHAWK_ALT_TAB),
            "held_off": self.switcher.held_off,
            "win_tab": config.switcher.win_tab,
            "sticky": config.switcher.sticky,
            "same_app": config.switcher.same_app,
        })
    }

    pub(super) fn on_switch_key(&mut self, key: usize) {
        match read_key(key) {
            SwitchKey::Volume(step) => self.volume_key(step),
            SwitchKey::Mute => {
                if let Some(audio) = &self.sound.audio {
                    let _ = audio.master_key_mute();
                }
            }
            SwitchKey::Tab { step, helper, held: Held::Win } if self.engine.config().switcher.win_tab_overview() => {
                // Pressed again, it puts it away; over an Alt+Tab, it moves that.
                let held = self.switcher.open.as_ref().is_some_and(Switching::picks_on_release);
                if held {
                    self.switch_move(step);
                } else {
                    if !helper {
                        let _ = input::combo(&[0xE8]);
                    }
                    if let Err(why) = self.overview() {
                        log::info(format!("Win+Tab: {why}"));
                    }
                }
            }
            SwitchKey::TabAgain { step, helper } => {
                self.switch_move(step);
                if let Some(open) = self.switcher.open.as_mut().filter(|o| o.held != Held::Nothing) {
                    open.pressed(helper, Instant::now());
                }
            }
            SwitchKey::Same { step, helper } => {
                if self.switcher.open.is_some() {
                    self.switch_move(step);
                } else {
                    // Alt alone would wake the app's menu when it's let go,
                    // whether or not there's anything to go to.
                    if !helper {
                        let _ = input::combo(&[0xE8]);
                    }
                    let windows = self.same_windows();
                    if windows.len() < 2 {
                        // Its other window went just now.
                        nightsky_win::alt_tab::set_same_many(false);
                        return;
                    }
                    self.switch_up(windows, true, Held::Alt, false, step);
                }
                if let Some(open) = self.switcher.open.as_mut().filter(|o| o.held != Held::Nothing) {
                    open.pressed(helper, Instant::now());
                }
            }
            SwitchKey::Tab { step, helper, held } => {
                if let Some(open) = &mut self.switcher.open {
                    // Ctrl+Alt+Tab over an Alt+Tab already open keeps it open.
                    if held == Held::Nothing && open.held != Held::Nothing {
                        open.stay_open();
                        nightsky_win::alt_tab::set_sticky_open(true);
                    }
                    self.switch_move(step);
                } else {
                    // Alt alone would wake the app's menu when it's let go,
                    // and Win alone would open Start.
                    if !helper && held != Held::Nothing {
                        let _ = input::combo(&[0xE8]);
                    }
                    if self.switch_open(held, held == Held::Nothing, step) && held == Held::Nothing {
                        nightsky_win::alt_tab::set_sticky_open(true);
                    }
                }
                if let Some(open) = &mut self.switcher.open {
                    if open.held != Held::Nothing {
                        open.pressed(helper, Instant::now());
                    }
                }
            }
            SwitchKey::Released { refused } => {
                if refused {
                    log::warn("Windows didn't let nightsky-keys pass on changing the front window");
                }
                // One that stays open (the dial's, Ctrl+Alt+Tab) waits for a pick.
                if self.switcher.open.as_ref().is_some_and(Switching::picks_on_release) {
                    self.switch_close(true);
                } else if self.switcher.is_over() && !self.island.overview_has_keys() {
                    // Over an administrator's window the keyboard couldn't be
                    // had until now: nightsky-keys has just passed that on.
                    self.island.overview_take_keys();
                }
            }
            SwitchKey::Enter if self.switcher.is_over() => self.overview_enter(),
            SwitchKey::Enter => self.switch_close(true),
            SwitchKey::Cancel => self.switch_close(false),
            SwitchKey::Arrow(step) => self.switch_move(step),
            SwitchKey::Row { down } if self.switcher.is_over() => {
                if let Some(over) = self.switcher.over() {
                    over.row(down, crate::island::spread::over);
                }
                self.overview_show();
            }
            SwitchKey::Row { down } => {
                let Some(open) = &self.switcher.open else { return };
                let to = crate::island::spread::beside(open.index, down).filter(|i| *i < open.windows.len());
                self.switch_move(to.map_or(if down { 1 } else { -1 }, |to| to as i32 - open.index as i32));
            }
            SwitchKey::PickAt(hwnd) => {
                let Some(open) = &mut self.switcher.open else { return };
                if let Some(show) = open.point_at(hwnd) {
                    self.island.show(Show::Switcher(show));
                }
                if open.chosen() == Some(hwnd) {
                    self.switch_close(true);
                }
            }
            SwitchKey::CloseAt(hwnd) => self.switch_close_window(hwnd),
            SwitchKey::Missed => {
                // A click beside the cards of one that stays open puts it away.
                if self.switcher.open.as_ref().is_some_and(|o| !o.picks_on_release()) {
                    self.switch_close(false);
                }
            }
            SwitchKey::Nothing => {}
        }
    }

    /// Closes a window from the switcher, as its close button would (with
    /// the close effect); the list closes up round the gap.
    fn switch_close_window(&mut self, hwnd: isize) {
        if self.switcher.open.as_ref().is_none_or(|o| !o.windows.contains(&hwnd)) {
            return;
        }
        if !nightsky_win::window::close(hwnd) {
            log::warn("the switcher couldn't close a window (one running as administrator refuses)");
            return;
        }
        let Some(open) = &mut self.switcher.open else { return };
        let show = open.remove(hwnd).flatten();
        if open.windows.is_empty() {
            return self.switch_close(false);
        }
        if let Some(show) = show {
            self.island.show(Show::Switcher(show));
        }
    }

    /// The windows the switcher lists, by `[switcher]`, and whether the one
    /// in front is among them.
    fn switch_windows(&self) -> (Vec<SwitchWindow>, bool) {
        let settings = &self.engine.config().switcher;
        let windows = if all_desktops(settings) { focus::switchable_everywhere() } else { focus::switchable() };
        let (front, screen) = front();
        let on_screen = |w: &SwitchWindow| screen_of(w.hwnd) == screen;
        let here: Option<&dyn Fn(&SwitchWindow) -> bool> = settings.this_screen.then_some(&on_screen as &dyn Fn(&SwitchWindow) -> bool);
        let list = kept(windows, &settings.exclude, here, settings.most());
        let front_listed = list.first().is_some_and(|w| w.hwnd == front);
        (list, front_listed)
    }

    /// What the island shows of a window.
    fn switch_item(&self, w: SwitchWindow) -> SwitchItem {
        let app = w.path.as_deref().and_then(|p| p.rsplit('\\').next()).map(|exe| self.app_name(exe)).unwrap_or_default();
        let icon = window_icon(&w);
        let above_us = nightsky_win::window::above_us(w.hwnd);
        SwitchItem { hwnd: w.hwnd, title: w.title, app, icon, at: w.at, minimized: w.minimized, above_us }
    }

    /// Lists these windows, `step` away from the one in front. Nothing shows
    /// yet.
    fn switch_with(&mut self, windows: Vec<SwitchWindow>, front_listed: bool, held: Held, step: i32) -> bool {
        let items = windows.into_iter().map(|w| self.switch_item(w)).collect();
        let Some(open) = Switching::new(items, held, first_step(front_listed, step), Instant::now()) else { return false };
        self.switcher.open = Some(open);
        nightsky_win::alt_tab::set_open(true);
        true
    }

    /// Lists the windows, `step` away from the one in front; held on `held`.
    /// It comes up at once with `reveal`, else once a quick press has had its
    /// moment.
    fn switch_open(&mut self, held: Held, reveal: bool, step: i32) -> bool {
        let (windows, front_listed) = self.switch_windows();
        self.switch_up(windows, front_listed, held, reveal, step)
    }

    /// The same with these windows.
    fn switch_up(&mut self, windows: Vec<SwitchWindow>, front_listed: bool, held: Held, reveal: bool, step: i32) -> bool {
        if !self.switch_with(windows, front_listed, held, step) {
            return false;
        }
        match self.switcher.open.as_mut().filter(|_| reveal).map(Switching::reveal) {
            Some(show) => self.island.show(Show::Switcher(show)),
            // SAFETY: a timer on our own window.
            None => unsafe {
                SetTimer(Some(self.hwnd), TIMER_SWITCH, SWITCH_POLL_MS, None);
            },
        }
        true
    }

    /// The windows all windows at once lists. One not on this desktop has
    /// nowhere on the screen to come from, as a minimized one hasn't.
    pub(super) fn overview_items(&mut self) -> Vec<SwitchItem> {
        let everywhere = all_desktops(&self.engine.config().switcher);
        let (windows, _) = self.switch_windows();
        windows
            .into_iter()
            .map(|w| {
                let away = everywhere && !nightsky_win::desktops::on_this_desktop(w.hwnd);
                let mut item = self.switch_item(w);
                // Windows says it stands where its button is, past every
                // screen: what it's as big as is where it comes back to.
                if item.minimized && let Some((r, _)) = nightsky_win::window_motion::minimized_place(item.hwnd) {
                    item.at = (r.left, r.top, r.right, r.bottom);
                }
                item.minimized |= away;
                item
            })
            .collect()
    }

    /// Lists the windows for all of them at once (none, on an empty
    /// desktop, still shows the others). Nothing shows yet. `front` is the
    /// window it came up over.
    pub(super) fn overview_ready(&mut self, front: isize) {
        let items = self.overview_items();
        // On the one after the one you're on, as Alt+Tab.
        let on_it = items.first().is_some_and(|i| i.hwnd == front);
        let index = usize::from(on_it && items.len() > 1);
        let now = Instant::now();
        let over = Some(Box::new(Over::new(items, index, front)));
        self.switcher.open = Some(Switching { windows: Vec::new(), index: 0, held: Held::Nothing, since: now, shown: true, told: false, touched: now, items: Vec::new(), over });
        nightsky_win::alt_tab::set_open(true);
    }

    /// Enter, or the dial's press, on whatever is marked.
    fn overview_enter(&mut self) {
        let what = self.switcher.over().map_or(Do::Nothing, |o| o.key(0x0D, false, false, |_, _| None));
        self.overview_do(what);
    }

    /// Puts it away with nothing chosen and the front window left as it is
    /// now: you went somewhere else.
    pub(super) fn switch_leave(&mut self) {
        if let Some(over) = self.switcher.over() {
            over.front = 0;
        }
        self.switch_close(false);
    }

    fn switch_move(&mut self, step: i32) {
        if let Some(over) = self.switcher.over() {
            over.step(step);
            return self.overview_show();
        }
        let Some(open) = &mut self.switcher.open else { return };
        if let Some(show) = open.step(step) {
            self.island.show(Show::Switcher(show));
        }
    }

    pub(super) fn switch_close(&mut self, picked: bool) {
        let Some(open) = self.switcher.open.take() else { return };
        nightsky_win::alt_tab::set_open(false);
        if picked {
            if let Some(hwnd) = open.chosen() {
                if self.engine.config().switcher.desktops() != SwitchDesktops::This && !nightsky_win::desktops::on_this_desktop(hwnd) {
                    // On another desktop: go there with it.
                    self.ask_desktops(nightsky_win::desktops::Ask::ShowWindow(hwnd));
                } else if !self.switch_to_front(hwnd) {
                    log::warn("the switcher could not bring its window forward");
                } else if open.told {
                    log::info("Alt+Tab came through nightsky-keys");
                }
            }
        } else if let Some(over) = open.over.as_deref().filter(|o| o.keys && still_here(o.front)) {
            // It took the keyboard: the window that had it gets it back,
            // unless it was closed or sent away meanwhile.
            if !self.bring_to_front(over.front) {
                log::warn("all windows could not give the keyboard back");
            }
        }
        if let Some(show) = open.closing(picked) {
            self.island.show(Show::Switcher(show));
        }
        // Windows came and went while it was up, unlooked at.
        self.note_same_app();
    }

    /// Looks at Alt (or Win) while the switcher is open, and brings it up
    /// after a moment.
    pub(super) fn switch_tick(&mut self) {
        let Some(open) = &mut self.switcher.open else { return };
        if open.helper_went_quiet(Instant::now(), nightsky_win::admin_keys::running) {
            log::warn("nightsky-keys went quiet, watching Alt from here");
        }
        let down = match open.held {
            Held::Alt => alt_down(),
            Held::Win => win_down(),
            Held::Nothing => true,
        };
        match open.tick(down, Instant::now()) {
            Tick::Pick => return self.switch_close(true),
            Tick::Show(show) => self.island.show(Show::Switcher(show)),
            Tick::Wait => {}
        }
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), TIMER_SWITCH, SWITCH_POLL_MS, None) };
    }

    /// The dial drives the same switcher as the keyboard.
    pub(super) fn switch_op(&mut self, op: SwitchOp) -> bool {
        if !self.engine.config().island.switcher {
            let went = switch(op);
            self.switcher.alt_owed = owes_alt(op, went);
            return went;
        }
        match op {
            SwitchOp::Open => return self.switch_open(Held::Nothing, true, 1),
            SwitchOp::Next => self.switch_move(1),
            SwitchOp::Previous => self.switch_move(-1),
            SwitchOp::Pick if self.switcher.is_over() => self.overview_enter(),
            SwitchOp::Pick => self.switch_close(true),
            SwitchOp::Cancel => self.switch_close(false),
        }
        true
    }

    /// Windows refuses made-up keys on the lock screen, so a release it refused
    /// happens now. A second one does no harm if the first got through.
    pub(super) fn let_go_of_alt_owed(&mut self) {
        if std::mem::take(&mut self.switcher.alt_owed) {
            input::key_up(VK_ALT);
        }
    }
}

/// Whether Alt may still be down after `op` did or didn't go through.
fn owes_alt(op: SwitchOp, went: bool) -> bool {
    !went && matches!(op, SwitchOp::Pick | SwitchOp::Cancel)
}

/// Makes us the app that last pressed a key, so Windows lets us change the
/// front window: Alt round a key nothing uses (see `bring_to_front`).
fn may_switch() {
    let _ = input::key_down(VK_ALT);
    let _ = input::combo(&[0xE8]);
    let _ = input::key_up(VK_ALT);
}

/// Whether Alt is held on the keyboard.
fn alt_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
    // SAFETY: plain key state query.
    let state = unsafe { GetAsyncKeyState(VK_MENU.0 as i32) };
    state as u16 & 0x8000 != 0
}

/// Whether a Win key is held on the keyboard.
fn win_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
    // SAFETY: plain key state queries.
    let held = |vk: i32| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0;
    held(VK_LWIN.0 as i32) || held(VK_RWIN.0 as i32)
}

/// Drives the Alt+Tab switcher like a hand on the keyboard: Alt stays down
/// while it is open, Tab and Shift+Tab move, letting go of Alt chooses.
fn switch(op: SwitchOp) -> bool {
    const TAB: u16 = 0x09;
    const SHIFT: u16 = 0xA0;
    match op {
        SwitchOp::Open => input::key_down(VK_ALT) && input::combo(&[TAB]),
        SwitchOp::Next => input::combo(&[TAB]),
        SwitchOp::Previous => input::combo(&[SHIFT, TAB]),
        SwitchOp::Pick => input::key_up(VK_ALT),
        SwitchOp::Cancel => {
            let esc = input::combo(&[0x1B]);
            input::key_up(VK_ALT) && esc
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_trusted_while_it_runs_and_only_for_so_long() {
        assert!(!stop_waiting_for_helper(Duration::ZERO, || false));
        assert!(!stop_waiting_for_helper(TOLD_CHECK, || true));
        assert!(stop_waiting_for_helper(TOLD_CHECK, || false));
        assert!(stop_waiting_for_helper(TOLD_LIMIT, || true));
    }

    #[test]
    fn only_a_release_that_failed_leaves_alt_owed() {
        assert!(owes_alt(SwitchOp::Cancel, false));
        assert!(owes_alt(SwitchOp::Pick, false));
        assert!(!owes_alt(SwitchOp::Cancel, true));
        assert!(!owes_alt(SwitchOp::Pick, true));
        assert!(!owes_alt(SwitchOp::Open, false));
    }

    const WAIT_TO_SHOW: Duration = Duration::from_millis(SWITCH_SHOW_MS as u64);

    fn item(hwnd: isize) -> SwitchItem {
        SwitchItem { hwnd, title: String::new(), app: String::new(), icon: String::new(), at: (0, 0, 0, 0), minimized: false, above_us: false }
    }

    fn items(n: isize) -> Vec<SwitchItem> {
        (1..=n).map(item).collect()
    }

    /// Opened from the keyboard, as Alt+Tab does, at `now`.
    fn alt_tab(n: isize, step: i32, now: Instant) -> Switching {
        Switching::new(items(n), Held::Alt, step, now).expect("windows to switch between")
    }

    #[test]
    fn every_key_reads_as_what_it_means() {
        use nightsky_win::alt_tab::{CANCEL, LEFT, NEXT, PREVIOUS, RIGHT, VOLUME_DOWN, VOLUME_MUTE, VOLUME_UP};
        assert_eq!(read_key(NEXT), SwitchKey::Tab { step: 1, helper: false, held: Held::Alt });
        assert_eq!(read_key(PREVIOUS), SwitchKey::Tab { step: -1, helper: false, held: Held::Alt });
        assert_eq!(read_key(LEFT), SwitchKey::Arrow(-1));
        assert_eq!(read_key(nightsky_win::alt_tab::UP), SwitchKey::Row { down: false });
        assert_eq!(read_key(nightsky_win::alt_tab::DOWN), SwitchKey::Row { down: true });
        assert_eq!(read_key(RIGHT), SwitchKey::Arrow(1));
        assert_eq!(read_key(CANCEL), SwitchKey::Cancel);
        assert_eq!(read_key(VOLUME_UP), SwitchKey::Volume(2));
        assert_eq!(read_key(VOLUME_DOWN), SwitchKey::Volume(-2));
        assert_eq!(read_key(VOLUME_MUTE), SwitchKey::Mute);
        assert_eq!(read_key(0), SwitchKey::Nothing);
        assert_eq!(read_key(99), SwitchKey::Nothing);
    }

    #[test]
    fn the_helper_says_the_same_things_and_tab_says_who_sent_it() {
        use nightsky_win::alt_tab::{FROM_HELPER, NEXT, PREVIOUS, REFUSED, RELEASED, VOLUME_UP};
        assert_eq!(read_key(NEXT | FROM_HELPER), SwitchKey::Tab { step: 1, helper: true, held: Held::Alt });
        assert_eq!(read_key(PREVIOUS | FROM_HELPER), SwitchKey::Tab { step: -1, helper: true, held: Held::Alt });
        assert_eq!(read_key(RELEASED | FROM_HELPER), SwitchKey::Released { refused: false });
        assert_eq!(read_key(REFUSED | FROM_HELPER), SwitchKey::Released { refused: true });
        assert_eq!(read_key(VOLUME_UP | FROM_HELPER), SwitchKey::Volume(2));
        assert_eq!(read_key(FROM_HELPER), SwitchKey::Nothing);
    }

    #[test]
    fn the_same_apps_key_and_a_held_win_tab_read_as_themselves() {
        use nightsky_win::alt_tab::{FROM_HELPER, REPEAT, SAME_NEXT, SAME_PREVIOUS, WIN_NEXT, WIN_PREVIOUS};
        assert_eq!(read_key(SAME_NEXT), SwitchKey::Same { step: 1, helper: false });
        assert_eq!(read_key(SAME_PREVIOUS | FROM_HELPER), SwitchKey::Same { step: -1, helper: true });
        assert_eq!(read_key(WIN_NEXT), SwitchKey::Tab { step: 1, helper: false, held: Held::Win });
        assert_eq!(read_key(WIN_NEXT | REPEAT), SwitchKey::TabAgain { step: 1, helper: false });
        assert_eq!(read_key(WIN_PREVIOUS | REPEAT | FROM_HELPER), SwitchKey::TabAgain { step: -1, helper: true });
    }

    /// The front app's windows only, the one in front first and the rest as
    /// they were used, by the dock's own key for each.
    #[test]
    fn the_same_app_is_what_the_dock_groups_together() {
        // An editor with three windows, two browser profiles with an app id
        // each, a packaged app of two windows, and a web app of the browser.
        let list = || vec![
            window(1, "C:\\tools\\edit.exe", None),
            window(2, "C:\\b\\browser.exe", Some("Browser.Home")),
            window(3, "C:\\tools\\edit.exe", None),
            window(4, "C:\\b\\browser.exe", Some("Browser.Work")),
            window(5, "C:\\w\\host.exe", Some("Notes_1x!App")),
            window(6, "C:\\b\\browser.exe", Some("Browser.Home")),
            window(7, "C:\\TOOLS\\Edit.exe", None),
            window(8, "C:\\w\\host.exe", Some("Notes_1x!App")),
            window(9, "C:\\b\\browser.exe", Some("Browser._crx_mail")),
        ];
        let key = |w: &SwitchWindow| w.app_id.clone().or(w.path.clone()).unwrap().to_lowercase();
        let of = |front: isize| hwnds(&same_app(list(), front, key));
        assert_eq!(of(1), [1, 3, 7]);
        assert_eq!(of(2), [2, 6], "one profile's windows, not the other's");
        assert_eq!(of(4), [4]);
        assert_eq!(of(8), [8, 5], "the one in front first, wherever it was listed");
        assert_eq!(of(9), [9], "a web app is an app of its own");
        assert!(of(77).is_empty(), "nothing that's listed is in front");
    }

    #[test]
    fn it_opens_one_step_from_the_window_in_front() {
        let now = Instant::now();
        assert_eq!(alt_tab(3, 1, now).chosen(), Some(2));
        assert_eq!(alt_tab(3, -1, now).chosen(), Some(3));
        assert_eq!(alt_tab(1, 1, now).chosen(), Some(1));
        assert_eq!(alt_tab(1, -1, now).chosen(), Some(1));
        assert!(Switching::new(Vec::new(), Held::Alt, 1, now).is_none());
    }

    #[test]
    fn steps_go_round_the_ends() {
        let mut open = alt_tab(3, 1, Instant::now());
        for hwnd in [3, 1, 2] {
            open.step(1);
            assert_eq!(open.chosen(), Some(hwnd));
        }
        open.step(-1);
        open.step(-1);
        assert_eq!(open.chosen(), Some(3));
    }

    #[test]
    fn one_window_stays_where_it_is() {
        let mut open = alt_tab(1, 1, Instant::now());
        open.step(1);
        open.step(-1);
        assert_eq!(open.chosen(), Some(1));
    }

    #[test]
    fn a_quick_alt_tab_picks_without_coming_up() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        assert_eq!(open.tick(true, now), Tick::Wait);
        assert_eq!(open.tick(false, now), Tick::Pick);
        assert_eq!(open.closing(true), None);
        assert_eq!(open.chosen(), Some(2));
    }

    #[test]
    fn a_held_alt_tab_comes_up_once_where_it_has_got_to() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        // Moves before it's up tell the island nothing.
        assert_eq!(open.step(1), None);
        assert_eq!(open.tick(true, now + WAIT_TO_SHOW - Duration::from_millis(1)), Tick::Wait);
        assert_eq!(open.tick(true, now + WAIT_TO_SHOW), Tick::Show(SwitchShow::Open { items: items(3), index: 2 }));
        assert_eq!(open.tick(true, now + WAIT_TO_SHOW * 2), Tick::Wait);
        assert_eq!(open.step(1), Some(SwitchShow::Move(0)));
        assert_eq!(open.tick(false, now + WAIT_TO_SHOW * 3), Tick::Pick);
        assert_eq!(open.closing(true), Some(SwitchShow::Close { picked: true }));
        assert_eq!(open.closing(false), Some(SwitchShow::Close { picked: false }));
    }

    #[test]
    fn a_pick_still_finds_its_window_once_the_island_has_the_list() {
        let now = Instant::now();
        let mut open = alt_tab(3, 2, now);
        open.tick(true, now + WAIT_TO_SHOW);
        assert_eq!(open.chosen(), Some(3));
    }

    #[test]
    fn the_dial_ignores_alt_and_picks_with_a_click() {
        let now = Instant::now();
        let mut open = Switching::new(items(2), Held::Nothing, 1, now).expect("windows");
        assert_eq!(open.reveal(), SwitchShow::Open { items: items(2), index: 1 });
        assert_eq!(open.tick(false, now + WAIT_TO_SHOW), Tick::Wait);
        assert_eq!(open.step(1), Some(SwitchShow::Move(0)));
    }

    #[test]
    fn over_an_admin_window_alt_reads_up_and_the_helper_is_believed() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        open.pressed(true, now);
        assert_eq!(open.tick(false, now), Tick::Wait);
        // It still comes up, with Alt reading as up the whole time.
        assert!(matches!(open.tick(false, now + WAIT_TO_SHOW), Tick::Show(_)));
    }

    #[test]
    fn a_press_from_the_hook_doesnt_undo_what_the_helper_said() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        open.pressed(true, now);
        open.pressed(false, now);
        assert_eq!(open.tick(false, now), Tick::Wait);
    }

    #[test]
    fn a_helper_gone_quiet_leaves_alt_to_be_watched_from_here() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        open.pressed(true, now);
        assert!(!open.helper_went_quiet(now + TOLD_CHECK, || true));
        assert!(open.helper_went_quiet(now + TOLD_CHECK, || false));
        assert_eq!(open.tick(false, now + TOLD_CHECK), Tick::Pick);
        // It's said once.
        assert!(!open.helper_went_quiet(now + TOLD_LIMIT, || false));
    }

    #[test]
    fn a_new_key_gives_the_helper_more_time() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        open.pressed(true, now);
        open.pressed(true, now + TOLD_LIMIT);
        assert!(!open.helper_went_quiet(now + TOLD_LIMIT, || false));
    }

    #[test]
    fn with_no_helper_there_is_nothing_to_go_quiet() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        assert!(!open.helper_went_quiet(now + TOLD_LIMIT, || panic!("not asked")));
    }

    #[test]
    fn the_new_keys_and_the_pointer_read_as_what_they_mean() {
        use nightsky_win::alt_tab::{CLOSE_AT, ENTER, FROM_HELPER, MISSED, PICK_AT, POINTER_SHIFT, STICKY_NEXT, STICKY_PREVIOUS, WIN_NEXT, WIN_PREVIOUS};
        assert_eq!(read_key(WIN_NEXT), SwitchKey::Tab { step: 1, helper: false, held: Held::Win });
        assert_eq!(read_key(WIN_PREVIOUS | FROM_HELPER), SwitchKey::Tab { step: -1, helper: true, held: Held::Win });
        assert_eq!(read_key(STICKY_NEXT), SwitchKey::Tab { step: 1, helper: false, held: Held::Nothing });
        assert_eq!(read_key(STICKY_PREVIOUS | FROM_HELPER), SwitchKey::Tab { step: -1, helper: true, held: Held::Nothing });
        assert_eq!(read_key(ENTER), SwitchKey::Enter);
        assert_eq!(read_key(MISSED), SwitchKey::Missed);
        // A window's handle rides above the code, high bits and all.
        let hwnd: isize = 0x0004_1A2C;
        assert_eq!(read_key(PICK_AT | (hwnd as usize) << POINTER_SHIFT), SwitchKey::PickAt(hwnd));
        assert_eq!(read_key(CLOSE_AT | (hwnd as usize) << POINTER_SHIFT), SwitchKey::CloseAt(hwnd));
        // No window, or a code that means nothing: nothing.
        assert_eq!(read_key(PICK_AT), SwitchKey::Nothing);
        assert_eq!(read_key(0x3000 | 7 << POINTER_SHIFT), SwitchKey::Nothing);
    }

    #[test]
    fn win_tab_picks_when_win_comes_up() {
        let now = Instant::now();
        let mut open = Switching::new(items(3), Held::Win, 1, now).expect("windows");
        assert!(open.picks_on_release());
        assert_eq!(open.tick(true, now), Tick::Wait);
        assert_eq!(open.tick(false, now), Tick::Pick);
        assert_eq!(open.chosen(), Some(2));
    }

    #[test]
    fn ctrl_alt_tab_stays_open_with_the_keys_let_go() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        open.pressed(true, now);
        open.stay_open();
        assert!(!open.picks_on_release());
        // What the helper said no longer holds it: nothing does.
        assert!(!open.told);
        assert!(matches!(open.tick(false, now + WAIT_TO_SHOW), Tick::Show(_)));
        assert_eq!(open.tick(false, now + WAIT_TO_SHOW * 4), Tick::Wait);
        assert_eq!(open.step(1), Some(SwitchShow::Move(2)));
        assert_eq!(open.chosen(), Some(3));
    }

    #[test]
    fn the_pointer_goes_to_a_window_and_says_so_only_when_it_moved() {
        let now = Instant::now();
        let mut open = Switching::new(items(3), Held::Nothing, 1, now).expect("windows");
        open.reveal();
        assert_eq!(open.point_at(3), Some(SwitchShow::Move(2)));
        assert_eq!(open.chosen(), Some(3));
        assert_eq!(open.point_at(3), None);
        assert_eq!(open.point_at(99), None);
        assert_eq!(open.chosen(), Some(3));
    }

    #[test]
    fn closing_a_window_closes_up_the_list_round_the_chosen_one() {
        let now = Instant::now();
        // One before the chosen one: it stays on the same window.
        let mut open = Switching::new(items(4), Held::Nothing, 2, now).expect("windows");
        open.reveal();
        assert_eq!(open.remove(1), Some(Some(SwitchShow::Remove { hwnd: 1, index: 1 })));
        assert_eq!(open.chosen(), Some(3));
        // The chosen one: the next takes its place.
        assert_eq!(open.remove(3), Some(Some(SwitchShow::Remove { hwnd: 3, index: 1 })));
        assert_eq!(open.chosen(), Some(4));
        // The chosen one at the end: the one before.
        assert_eq!(open.remove(4), Some(Some(SwitchShow::Remove { hwnd: 4, index: 0 })));
        assert_eq!(open.chosen(), Some(2));
        // One it doesn't list.
        assert_eq!(open.remove(99), None);
        assert_eq!(open.remove(2), Some(Some(SwitchShow::Remove { hwnd: 2, index: 0 })));
        assert_eq!(open.chosen(), None);
    }

    #[test]
    fn a_window_closed_before_it_comes_up_leaves_its_list_too() {
        let now = Instant::now();
        let mut open = alt_tab(3, 1, now);
        assert_eq!(open.remove(2), Some(None));
        assert_eq!(open.chosen(), Some(3));
        assert_eq!(open.tick(true, now + WAIT_TO_SHOW), Tick::Show(SwitchShow::Open { items: vec![item(1), item(3)], index: 1 }));
    }

    fn window(hwnd: isize, exe: &str, app_id: Option<&str>) -> SwitchWindow {
        SwitchWindow { hwnd, title: String::new(), path: Some(format!("C:\\Apps\\{exe}")), app_id: app_id.map(str::to_string), at: (0, 0, 0, 0), minimized: false }
    }

    fn hwnds(list: &[SwitchWindow]) -> Vec<isize> {
        list.iter().map(|w| w.hwnd).collect()
    }

    #[test]
    fn excluded_apps_go_by_process_path_or_app_id() {
        let all = vec![window(1, "Notes.exe", None), window(2, "Paint.exe", Some("Made.Up.Paint")), window(3, "Clock.exe", None), window(4, "Notes.exe", None)];
        assert_eq!(hwnds(&kept(all.clone(), &[], None, None)), vec![1, 2, 3, 4]);
        assert_eq!(hwnds(&kept(all.clone(), &["notes.exe".into()], None, None)), vec![2, 3]);
        assert_eq!(hwnds(&kept(all.clone(), &["Made.Up.Paint".into()], None, None)), vec![1, 3, 4]);
        assert_eq!(hwnds(&kept(all.clone(), &["C:\\Apps\\Clock.exe".into()], None, None)), vec![1, 2, 4]);
        assert_eq!(hwnds(&kept(all, &["  ".into()], None, None)), vec![1, 2, 3, 4]);
    }

    #[test]
    fn this_screen_keeps_its_windows_or_all_when_it_has_none() {
        let all = vec![window(1, "a.exe", None), window(2, "b.exe", None), window(3, "c.exe", None)];
        let odd = |w: &SwitchWindow| w.hwnd % 2 == 1;
        assert_eq!(hwnds(&kept(all.clone(), &[], Some(&odd), None)), vec![1, 3]);
        let none = |_: &SwitchWindow| false;
        assert_eq!(hwnds(&kept(all, &[], Some(&none), None)), vec![1, 2, 3]);
    }

    #[test]
    fn at_most_so_many_in_the_order_they_were_used() {
        let all = vec![window(1, "a.exe", None), window(2, "b.exe", None), window(3, "c.exe", None)];
        assert_eq!(hwnds(&kept(all.clone(), &[], None, Some(2))), vec![1, 2]);
        assert_eq!(hwnds(&kept(all.clone(), &[], None, Some(0))), vec![1]);
        assert_eq!(hwnds(&kept(all.clone(), &["a.exe".into()], None, Some(1))), vec![2]);
        assert_eq!(hwnds(&kept(all, &[], None, Some(9))), vec![1, 2, 3]);
    }

    #[test]
    fn with_the_front_window_left_off_the_first_listed_is_the_next() {
        assert_eq!(first_step(true, 1), 1);
        assert_eq!(first_step(false, 1), 0);
        assert_eq!(first_step(true, -1), -1);
        assert_eq!(first_step(false, -1), -1);
    }
}
