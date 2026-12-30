//! Alt+Tab for Project Night Sky's own switcher. Explorer holds the combination as a hot
//! key, so nothing else can register it: the only way in is a low-level keyboard
//! hook. It runs on a thread of its own and does nothing but read a few flags and
//! post a message, so typing never waits on Project Night Sky's work. If Project Night Sky stops, the
//! hook goes with it and Windows' Alt+Tab is back. If its message loop stalls,
//! nothing would answer a key taken here, so keys go past to Windows until it
//! runs again.
//!
//! Windows drops a hook it finds slow and doesn't say so: [`rearm`] sets it again.
//!
//! With the switch on, the Win key alone opens Project Night Sky's Start: see [`WinAlone`].
//! A press that begins with Windows' own Start in front is left unmasked, so
//! Windows closes its Start, and it opens Project Night Sky's (never two Starts).
//! Win+S opens Project Night Sky's ready to search: its S never reaches Windows. A
//! Windows' Start that comes up with no Win press heard (the hook blind over
//! an administrator's window) is closed with one Esc and Project Night Sky's opens
//! instead: see [`replace_unheard`].
//!
//! All of that Win key work is the fallback: while Start is taken at the
//! shell ([`crate::shell_start::live`]), explorer tells Project Night Sky of Win, Win+S
//! and Win and a number itself, over any window, and the hook leaves them
//! be ([`hook_takes_win`]). Alt+Tab and the volume keys stay here either way.
//!
//! Win+A comes through here too, for Project Night Sky's Quick Settings: Windows' own
//! is ShellHost's hotkey, which no code in explorer can take, so its A is
//! taken before the hotkey sees it ([`QuickKey`]). ShellHost's hotkey is
//! never touched, so giving it back is only letting the key go on: a game,
//! Project Night Sky paused or stuck, or Project Night Sky gone, and Windows' panel opens as ever.
//! Win+W is taken the same way from Windows' Widgets, for the wallpaper
//! switcher, held on Win as Alt+Tab is on Alt ([`WallKey`]).
//!
//! As options, Win+Tab opens the switcher too, held on Win in place of Task
//! View, and Ctrl+Alt+Tab opens one that stays open with the keys let go:
//! while it's up, Tab, the arrows, Enter, Space and Esc are its own with
//! nothing held ([`switch_key`]). Off, both are Windows' as ever.
//!
//! Alt and the key above Tab goes round the front app's own windows. That key
//! is known by where it is (its scan code), not by its letter, which moves
//! between layouts; and it's only taken while the app says the front app has
//! another window to go to, so with one window it goes on to the app
//! ([`set_same_app`], [`same_key`]).
//!
//! The volume keys come through here too. Windows answers them with its own
//! popup, and the only way to have the island answer instead is to take the key
//! before it gets there. They go back to Windows the same way.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetTickCount, GetTickCount64};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_MENU, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, FindWindowExW, GetClassNameW, GetForegroundWindow, GetMessageW, HC_ACTION, InternalGetWindowText, IsWindowVisible, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, LLKHF_EXTENDED, LLKHF_INJECTED, MSG, PostMessageW, PostThreadMessageW, RemovePropW, SetPropW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::{PCWSTR, w};

/// What a press means, as the `wparam` of the message posted to the app.
pub const NEXT: usize = 1;
pub const PREVIOUS: usize = 2;
pub const CANCEL: usize = 3;
pub const LEFT: usize = 4;
pub const RIGHT: usize = 5;
pub const VOLUME_UP: usize = 6;
pub const VOLUME_DOWN: usize = 7;
pub const VOLUME_MUTE: usize = 8;
/// Alt came up, from `nightsky-keys`: the app can't read that itself over an
/// administrator window.
pub const RELEASED: usize = 9;
/// As RELEASED, but Windows wouldn't let the app change the front window.
pub const REFUSED: usize = 10;
/// Enter or Space in a switcher that stays open: it picks.
pub const ENTER: usize = 11;
/// Ctrl+Alt+Tab, and with Shift: a switcher that stays open with the keys let go.
pub const STICKY_NEXT: usize = 12;
pub const STICKY_PREVIOUS: usize = 13;
/// Win+Tab, and with Shift: the switcher, held on Win as on Alt.
pub const WIN_NEXT: usize = 14;
pub const WIN_PREVIOUS: usize = 15;
/// From the island: a click on the switcher that found no window.
pub const MISSED: usize = 16;
/// The up and down arrows: in a switcher with rows, the window above or
/// below; in the others the one before or after.
pub const UP: usize = 17;
pub const DOWN: usize = 18;
/// Added to Win+Tab when it's the Tab still held, repeating.
pub const REPEAT: usize = 0x80;
/// Alt and the key above Tab, and with Shift: the front app's own windows.
pub const SAME_NEXT: usize = 19;
pub const SAME_PREVIOUS: usize = 20;
/// From the island: the pointer picked a window, or closed one. The
/// window's handle is in the bits from [`POINTER_SHIFT`] up.
pub const PICK_AT: usize = 0x1000;
pub const CLOSE_AT: usize = 0x2000;
pub const POINTER_SHIFT: u32 = 16;
/// Added to a press that came through `nightsky-keys`.
pub const FROM_HELPER: usize = 0x100;
/// Win and a number: the dock's app at that place (1 to 9, and 0 for the
/// tenth). With `DOCK_NEW` too, Shift was held: a new window.
pub const DOCK_NUMBER: usize = 0x200;
pub const DOCK_NEW: usize = 0x10;
/// On [`START_MESSAGE`]: Windows' own Start was in front as the press
/// began, and Windows closes it for this press. Project Night Sky's opens, or stays
/// open, and doesn't toggle closed.
pub const OPEN_ONLY: usize = 0x400;
/// On [`START_MESSAGE`]: Win+S. Project Night Sky's Start opens (never closes),
/// ready to search; the S never reaches Windows, so its search stays shut.
pub const SEARCH: usize = 0x800;
/// The S of Win+S.
const S_KEY: u16 = 0x53;
/// The extra information on the mask a hook sends as it takes Win+S's S:
/// the other hook (the app's or Night Sky Keys') never hears that S, and this
/// tells it the press it's following was a shortcut, so its Win coming up
/// doesn't open Start as well.
pub(crate) const SPOIL: usize = 0xC4A1_5E5E;

/// The message a press arrives as.
pub const SWITCH_MESSAGE: u32 = WM_APP + 7;
/// The Win key was pressed alone: Project Night Sky's Start opens, or closes if it's
/// open. `wparam` is `FROM_HELPER` when it came through `nightsky-keys`.
pub const START_MESSAGE: u32 = WM_APP + 29;
/// A real Win key reached the hook late: `wparam` is its key code, with
/// `LATE_UP` when it was coming up, and `lparam` how late (ms).
pub const LATE_MESSAGE: u32 = WM_APP + 30;
pub const LATE_UP: usize = 0x1_0000;
/// With it: the press was lost to Windows, and recovered ([`WinHeard::Lost`]).
pub const LATE_LOST: usize = 0x2_0000;
/// Later than this, a Win key's lateness is told (ms).
const LATE_MS: u32 = 200;
/// A Win going down heard this late, its key already up, was a press
/// Windows had whole while the hook was held up (past LowLevelHooksTimeout,
/// 1 s, Windows lets keys go on without a hook): lost to Windows (ms).
pub(crate) const LOST_MS: u32 = 900;
/// Set on the app's window while it's taking Alt+Tab, for `nightsky-keys` to read.
pub(crate) const TAKING: PCWSTR = w!("NightSky-alt-tab");
/// The same for the volume keys.
pub(crate) const TAKING_VOLUME: PCWSTR = w!("NightSky-volume");
/// The same for the Win key alone.
pub(crate) const TAKING_WIN: PCWSTR = w!("NightSky-win-key");
/// The same for Win+A.
pub(crate) const TAKING_QUICK: PCWSTR = w!("NightSky-quick");
/// The same for Win+W and Win+Shift+W.
pub(crate) const TAKING_WALL: PCWSTR = w!("NightSky-wall");
/// The same for Win+Tab, and for Ctrl+Alt+Tab staying open.
pub(crate) const TAKING_WIN_TAB: PCWSTR = w!("NightSky-win-tab");
pub(crate) const TAKING_STICKY: PCWSTR = w!("NightSky-sticky");
/// The scan code of the key that goes round the front app's windows, while
/// there's one to go to.
pub(crate) const TAKING_SAME: PCWSTR = w!("NightSky-same-app");
/// Set while a switcher that stays open is up: its keys need nothing held.
pub(crate) const STICKY_UP: PCWSTR = w!("NightSky-sticky-up");
/// When the app's message loop last ran, for `nightsky-keys`.
pub(crate) const PUMPING: PCWSTR = w!("NightSky-pump");

/// How often the app's message loop should call [`pump_beat`].
pub const BEAT_MS: u32 = 1000;
/// Silence longer than this means the app's message loop is stuck.
const STALE_MS: u64 = 2500;
/// Asks the hook's thread to set the hook again.
const REARM: u32 = WM_APP + 20;

const VK_VOLUME_MUTE: u16 = 0xAD;
const VK_VOLUME_DOWN: u16 = 0xAE;
const VK_VOLUME_UP: u16 = 0xAF;

/// What the hook is taking.
static ALT_TAB: AtomicBool = AtomicBool::new(false);
static VOLUME: AtomicBool = AtomicBool::new(false);
static DOCK: AtomicBool = AtomicBool::new(false);
/// Win+A opens Project Night Sky's Quick Settings.
static QUICK: AtomicBool = AtomicBool::new(false);
/// Win+W and Win+Shift+W change the wallpaper.
static WALL: AtomicBool = AtomicBool::new(false);
/// Win+V opens Project Night Sky's clipboard panel.
static CLIPS: AtomicBool = AtomicBool::new(false);
static CLIPS_KEY: Mutex<HeldKey> = Mutex::new(HeldKey::new(V_KEY));
/// What Win+A's A has done so far, on the hook's thread.
/// Win and Esc are wanted by Win+drag.
static DRAG: AtomicBool = AtomicBool::new(false);
/// The idle screen is up: the next key is its.
static IDLE: AtomicBool = AtomicBool::new(false);
static QUICK_KEY: Mutex<QuickKey> = Mutex::new(QuickKey::new(A_KEY));
static WALL_KEY: Mutex<WallKey> = Mutex::new(WallKey::new());
/// The Win key alone opens Project Night Sky's Start.
static WIN: AtomicBool = AtomicBool::new(false);
/// Alt and Alt+F4 are heard for the close effect (and never taken).
static CLOSE_KEYS: AtomicBool = AtomicBool::new(false);
/// What the Win key has done so far, on the hook's thread.
static WIN_ALONE: Mutex<WinAlone> = Mutex::new(WinAlone::new());
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);
/// The switcher is open: Esc and the arrows are its keys.
static OPEN: AtomicBool = AtomicBool::new(false);
/// Win+Tab opens the switcher, and Ctrl+Alt+Tab one that stays open.
static WIN_TAB: AtomicBool = AtomicBool::new(false);
static STICKY: AtomicBool = AtomicBool::new(false);
/// The key that goes round the front app's windows with Alt, by its scan code
/// (0: none), and whether the front app has another window to go to.
static SAME_KEY: AtomicU32 = AtomicU32::new(0);
static SAME_MANY: AtomicBool = AtomicBool::new(false);
/// When the Tab of a Win+Tab last went down (0: it came up).
static TAB_DOWN: AtomicU64 = AtomicU64::new(0);
/// A switcher that stays open is up: Tab, the arrows, Enter, Space and Esc
/// are its own with nothing held.
static STICKY_OPEN: AtomicBool = AtomicBool::new(false);
/// A game holds the screen: Alt+Tab stays Windows' own.
static LEAVE: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// When the app's message loop last ran, on [`now_ms`]'s clock.
static PUMP: AtomicU64 = AtomicU64::new(0);
/// When a real Win key was last heard, on [`now_ms`]'s clock (0: never).
static LAST_WIN: AtomicU64 = AtomicU64::new(0);
/// When a Win key a program sent was last heard, on [`now_ms`]'s clock (0: never).
static SENT_WIN: AtomicU64 = AtomicU64::new(0);
/// The last press the hook heard to its end, for `nightsky status`.
static LAST_PRESS: Mutex<Option<PressNote>> = Mutex::new(None);
/// What [`guard_windows_start`] last found, and when; when it last sent an
/// Esc; when Windows' Start was last replaced unheard ([`replace_unheard`]).
static LAST_GUARD: Mutex<Option<(Guarded, u64)>> = Mutex::new(None);
static LAST_ESC: AtomicU64 = AtomicU64::new(0);
static LAST_REPLACED: AtomicU64 = AtomicU64::new(0);
/// The real Win keys heard lately, as the hook heard them.
static TIMELINE: Mutex<VecDeque<WinNote>> = Mutex::new(VecDeque::new());
/// How many are kept.
const TIMELINE_LEN: usize = 16;

/// A real Win key as the hook heard it: for the app's evidence when two
/// Starts show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WinNote {
    pub vk: u16,
    pub up: bool,
    /// The key's own time, how much later the hook was called, and how much
    /// later it was done with the key (ms): Windows lets a key go on without
    /// a hook that hasn't returned by LowLevelHooksTimeout (1 s).
    pub time: u32,
    pub late: u32,
    pub returned: u32,
    /// What became of a press Windows may have had without the hook.
    pub recovery: Recovery,
    /// The mask was sent with it; Start was told.
    pub masked: bool,
    pub told: bool,
    /// Windows' own Start was in front as it went down.
    pub windows_start: bool,
    /// How long since the app's message loop had last run (ms).
    pub pump_age: u64,
}

/// What became of a press Windows may have had while the hook was held up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recovery {
    /// Nothing to recover: the hook was in time.
    #[default]
    None,
    /// Win going down was heard late, its key already up: told as a press.
    LostAtEntry,
    /// The hook was done with Win going down late, its key already up: told as a press.
    LostAtReturn,
    /// Done with it late, the key still down: looked at again 1.2 s after.
    Waiting,
    /// That look found Win up and the press not heard to end: told as a press.
    LostLater,
    /// That look found the press ended as usual, or Win still held: nothing.
    Settled,
}

impl std::fmt::Display for WinNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = if self.vk == VK_RWIN.0 { "RWin" } else { "LWin" };
        write!(
            f,
            "{name}{} at {} (hook called {} ms late, done {} ms late, mask {}{}{}{}, pump {} ms old)",
            if self.up { "↑" } else { "↓" },
            self.time,
            self.late,
            self.returned,
            if self.masked { "sent" } else { "not sent" },
            if self.told { ", Start told" } else { "" },
            if self.windows_start { ", Windows' Start in front" } else { "" },
            if self.recovery == Recovery::None { String::new() } else { format!(", recovery: {:?}", self.recovery) },
            self.pump_age
        )
    }
}

/// The real Win keys heard lately, oldest first.
pub fn win_timeline() -> Vec<WinNote> {
    TIMELINE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().copied().collect()
}

/// How long ago a real Win key was last heard (ms); none if never.
pub fn win_heard_ago() -> Option<u64> {
    let at = LAST_WIN.load(Ordering::Relaxed);
    (at != 0).then(|| now_ms().saturating_sub(at))
}

/// How long ago something was, from its time on [`now_ms`]'s clock (0: never).
fn ago(at: u64) -> Option<u64> {
    (at != 0).then(|| now_ms().saturating_sub(at))
}

/// A press as the hook heard it end, for `nightsky status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressNote {
    /// When, on [`now_ms`]'s clock.
    pub at: u64,
    pub kind: PressKind,
    /// Windows had it before the hook did, and it was recovered.
    pub lost: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressKind {
    /// The Win key on its own.
    Alone,
    /// Win with another key: Windows' shortcut.
    Shortcut,
    /// Win+S: Project Night Sky's Start, ready to search.
    Search,
}

impl PressKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Alone => "alone",
            Self::Shortcut => "shortcut",
            Self::Search => "search",
        }
    }
}

/// The last press the hook heard to its end, and how long ago (ms).
pub fn last_press() -> Option<(PressNote, u64)> {
    let note = (*LAST_PRESS.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
    Some((note, now_ms().saturating_sub(note.at)))
}

/// Notes how a press ended. A Win coming up after its press was already
/// told as lost is that press's own end, not a shortcut: the lost note stays.
fn note_press(heard: WinHeard) {
    let (kind, lost) = match heard {
        WinHeard::Released { alone, .. } => (if alone { PressKind::Alone } else { PressKind::Shortcut }, false),
        WinHeard::Lost { alone, .. } => (if alone { PressKind::Alone } else { PressKind::Shortcut }, true),
        WinHeard::Search { first: true, .. } => (PressKind::Search, false),
        _ => return,
    };
    let now = now_ms();
    let mut last = LAST_PRESS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if kind == PressKind::Shortcut && !lost && last.is_some_and(|l| l.lost && now.saturating_sub(l.at) < u64::from(WIN_REPEAT_MS)) {
        return;
    }
    *last = Some(PressNote { at: now, kind, lost });
}

/// What the guard last found, and how long ago (ms).
pub fn last_guard() -> Option<(Guarded, u64)> {
    let (did, at) = (*LAST_GUARD.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
    Some((did, now_ms().saturating_sub(at)))
}

/// How long since the app's message loop last ran (ms).
pub fn pump_age_ms() -> u64 {
    now_ms().saturating_sub(PUMP.load(Ordering::Relaxed))
}

/// Notes a real Win key the hook heard (`entered` and `returned`: when it
/// was called and done, on the hook's clock), and tells the app if it came
/// late or its press was lost to Windows.
#[allow(clippy::too_many_arguments)]
fn note_win(key: &KBDLLHOOKSTRUCT, up: bool, entered: u32, returned: u32, does: WinDoes, windows_start: bool, recovery: Recovery) {
    let (late, done) = (entered.wrapping_sub(key.time), returned.wrapping_sub(key.time));
    let told = does.open || matches!(recovery, Recovery::LostAtReturn);
    let note = WinNote { vk: key.vkCode as u16, up, time: key.time, late, returned: done, recovery, masked: does.mask_now || does.mask_after, told, windows_start, pump_age: pump_age_ms() };
    LAST_WIN.store(now_ms(), Ordering::Relaxed);
    push_note(note);
    let lost = matches!(recovery, Recovery::LostAtEntry | Recovery::LostAtReturn);
    if late.max(done) > LATE_MS || lost {
        tell_late(note.vk, up, late.max(done), lost);
    }
}

fn push_note(note: WinNote) {
    let mut timeline = TIMELINE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if timeline.len() == TIMELINE_LEN {
        timeline.pop_front();
    }
    timeline.push_back(note);
}

/// Tells the app a real Win key came `late` (ms), and whether its press was lost.
fn tell_late(vk: u16, up: bool, late: u32, lost: bool) {
    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    let what = usize::from(vk) | if up { LATE_UP } else { 0 } | if lost { LATE_LOST } else { 0 };
    // SAFETY: posts to our own window; a stale handle only fails.
    let _ = unsafe { PostMessageW(Some(target), LATE_MESSAGE, WPARAM(what), LPARAM(late as isize)) };
}

/// Forgets the Win keys heard so far, for the live test's lines.
#[cfg(test)]
pub(crate) fn clear_timeline() {
    TIMELINE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
}

/// What a hook does once it's done with a real Win going down `late` ms
/// after it was typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LateDown {
    /// In time, or its press already ended.
    InTime,
    /// Windows let it on without the hook, and Win is up again: the press
    /// was Windows' whole; tell it as a press now.
    Now(WinHeard),
    /// The same, Win still down: look again after [`RECOVER_MS`].
    Later,
}

/// How long after a late Win going down, its key still held then, the hook
/// looks again whether the press ended unheard.
pub(crate) const RECOVER_MS: u64 = 1200;

/// The hook is done with a real Win going down at `time`, `late` ms after
/// it was typed; `key_down`: Win reads down now. Past LowLevelHooksTimeout
/// Windows doesn't wait for a hook: past [`LOST_MS`], Windows has had the
/// key without it, and Win coming up may reach it late or never.
pub(crate) fn late_down(state: &Mutex<WinAlone>, time: u32, late: u32, key_down: bool) -> LateDown {
    if late < LOST_MS {
        return LateDown::InTime;
    }
    if key_down {
        return LateDown::Later;
    }
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recover(time).map_or(LateDown::InTime, LateDown::Now)
}

/// [`RECOVER_MS`] after a late Win going down at `time`: the press it
/// began, if it hasn't been heard to end and Win reads up (`key_down`
/// false), was Windows' whole.
pub(crate) fn recover_late(state: &Mutex<WinAlone>, time: u32, key_down: bool) -> Option<WinHeard> {
    if key_down {
        return None;
    }
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recover(time)
}

/// Tells the app of a press lost to Windows, as any press is told, and sets
/// the hook again: Windows may have dropped it.
fn tell_lost(heard: WinHeard, time: u32) {
    note_press(heard);
    let does = win_does(heard);
    if does.open {
        tell_start(HWND(TARGET.load(Ordering::Relaxed) as *mut _), if does.only_open { OPEN_ONLY } else { 0 }, time);
    }
    rearm();
}

/// Looks again [`RECOVER_MS`] after a late Win going down whose key was still
/// down, on a thread of its own: the hook never waits.
fn recover_later(vk: u16, time: u32, pressed: u32) {
    let _ = std::thread::Builder::new().name("nightsky-win-recover".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(RECOVER_MS));
        let heard = recover_late(&WIN_ALONE, time, held(vk));
        if let Some(heard) = heard {
            tell_lost(heard, time);
        }
        // SAFETY: no arguments.
        let now = unsafe { GetTickCount() };
        let recovery = if heard.is_some() { Recovery::LostLater } else { Recovery::Settled };
        push_note(WinNote { vk, up: false, time, late: pressed, returned: now.wrapping_sub(time), recovery, masked: false, told: heard.is_some_and(|h| win_does(h).open), windows_start: false, pump_age: pump_age_ms() });
        if heard.is_some() {
            tell_late(vk, false, now.wrapping_sub(time), true);
        }
    });
}

/// The core windows Windows' own Start shows in: Start's, and its search's,
/// which is the one in front while Start is up (measured on the build PC).
const START_TITLES: [&str; 2] = ["Start", "Search"];
/// The programs that own them.
const START_HOSTS: [&str; 2] = ["StartMenuExperienceHost.exe", "SearchHost.exe"];
const CORE_WINDOW: &str = "Windows.UI.Core.CoreWindow";

/// Whether `hwnd` is Windows' own Start: a core window titled "Start" or
/// "Search", or one of Start's or search's programs. Cheap enough for a
/// hook: no message is sent to it.
pub fn is_windows_start(hwnd: isize) -> bool {
    let hwnd = HWND(hwnd as *mut _);
    if hwnd.is_invalid() {
        return false;
    }
    let (mut class, mut title) = ([0u16; 40], [0u16; 16]);
    // SAFETY: plain window queries, with the buffers' lengths passed along;
    // InternalGetWindowText reads the title without asking the window.
    let (c, t) = unsafe { (GetClassNameW(hwnd, &mut class), InternalGetWindowText(hwnd, &mut title)) };
    if String::from_utf16_lossy(&class[..c.max(0) as usize]) != CORE_WINDOW {
        return false;
    }
    let title = String::from_utf16_lossy(&title[..t.max(0) as usize]);
    START_TITLES.contains(&title.as_str()) || host_of(hwnd).is_some_and(|exe| START_HOSTS.iter().any(|h| exe.eq_ignore_ascii_case(h)))
}

/// The file name of the program a window belongs to: no message is sent.
fn host_of(hwnd: HWND) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0;
    // SAFETY: reads the window's process id; the process is closed here.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        read.ok()?;
        String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().map(str::to_string)
    }
}

/// Windows' own Start has the keyboard: it's in front.
pub fn windows_start_in_front() -> bool {
    // SAFETY: no arguments.
    is_windows_start(unsafe { GetForegroundWindow() }.0 as isize)
}

/// Windows' own Start shows: its core window, whatever Windows' language calls
/// it, is visible and not cloaked (hidden, Windows keeps them cloaked). Not for
/// a hook: it asks the window manager.
pub fn windows_start_showing() -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut after = None;
    // Every store app's window is one of these: there are never many.
    for _ in 0..200 {
        // SAFETY: walks the windows at the top; one that's gone ends the walk. Plain queries after.
        let shows = unsafe {
            let Ok(hwnd) = FindWindowExW(None, after, w!("Windows.UI.Core.CoreWindow"), None) else { return false };
            after = Some(hwnd);
            let mut cloaked = 0u32;
            let read = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            IsWindowVisible(hwnd).as_bool() && read.is_ok() && cloaked == 0 && is_windows_start(hwnd.0 as isize)
        };
        if shows {
            return true;
        }
    }
    false
}

/// What [`guard_windows_start`] found and did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guarded {
    /// Windows' Start doesn't show; nothing was done.
    Clear,
    /// It doesn't show now, after it had: Project Night Sky's Start was put in front again.
    Refronted,
    /// It shows, in front: one Esc was sent to it, which closes it.
    EscSent,
    /// It shows, but something else is in front: nothing was sent.
    ShowsBehind,
}

impl Guarded {
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Refronted => "refronted",
            Self::EscSent => "esc_sent",
            Self::ShowsBehind => "shows_behind",
        }
    }
}

/// The check after the Win key opened or closed Project Night Sky's Start (150 and 500
/// ms after), one for the app and its live test alike. If Windows' own
/// Start shows and is in front, one Esc closes it (bringing another window
/// forward doesn't, on the build PC); Esc is never sent with anything else
/// in front. Once it's gone, `ours` (Project Night Sky's Start, if it's open) is put
/// in front again, as long as Windows' had shown for this press (`seen`,
/// kept by the caller): Esc gives the front back to whatever had it.
pub fn guard_windows_start(ours: Option<isize>, seen: &mut bool) -> Guarded {
    let did = guard(ours, seen);
    let now = now_ms();
    *LAST_GUARD.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((did, now));
    if did == Guarded::EscSent {
        LAST_ESC.store(now, Ordering::Relaxed);
    }
    did
}

fn guard(ours: Option<isize>, seen: &mut bool) -> Guarded {
    if !windows_start_showing() {
        // SAFETY: no arguments.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        return match ours {
            Some(ours) if *seen && front != ours => {
                *seen = false;
                crate::focus::bring_forward(ours);
                Guarded::Refronted
            }
            _ => Guarded::Clear,
        };
    }
    *seen = true;
    if !windows_start_in_front() {
        return Guarded::ShowsBehind;
    }
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput};
    let key = |up| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } } };
    // SAFETY: two inputs of our own making.
    unsafe { SendInput(&[key(false), key(true)], size_of::<INPUT>() as i32) };
    Guarded::EscSent
}

/// Why a Windows' Start that came to the front unheard is left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaveIt {
    /// A real Win key was heard lately: that press's own guard sees to it.
    Heard,
    /// A program sent a Win key lately (Project Night Sky's dock set to Windows' Start
    /// menu, a dial action, another tool): it was asked for.
    Sent,
    /// It was replaced less than [`REPLACE_EVERY_MS`] ago: never a loop.
    Recently,
    /// Project Night Sky's own guard sent it an Esc just now: it's on its way out.
    Closing,
}

/// No real Win key heard in this long before Windows' Start came, the hook
/// was blind to the press that opened it (ms).
pub const UNHEARD_MS: u64 = 2000;
/// Windows' Start is replaced unheard at most this often (ms); and not
/// within this long of an Esc from Project Night Sky's guard.
pub const REPLACE_EVERY_MS: u64 = 1500;

/// Whether a Windows' Start that just came to the front is Project Night Sky's to
/// replace (A3), from how long ago (ms; none: never) a real Win key was
/// heard, a program's Win key was heard, it was last replaced, and the
/// guard last sent an Esc.
pub fn may_replace(heard: Option<u64>, sent: Option<u64>, replaced: Option<u64>, esc: Option<u64>) -> Result<(), LeaveIt> {
    let within = |ago: Option<u64>, ms: u64| ago.is_some_and(|a| a < ms);
    if within(heard, UNHEARD_MS) {
        Err(LeaveIt::Heard)
    } else if within(sent, UNHEARD_MS) {
        Err(LeaveIt::Sent)
    } else if within(esc, REPLACE_EVERY_MS) {
        Err(LeaveIt::Closing)
    } else if within(replaced, REPLACE_EVERY_MS) {
        Err(LeaveIt::Recently)
    } else {
        Ok(())
    }
}

/// Windows' own Start (or its search) came to the front with no Win press
/// heard (the hook was blind: an administrator's window in front, or a hook
/// Windows had dropped; or Ctrl+Esc): if it's Project Night Sky's to replace
/// ([`may_replace`]), the guard closes it with one Esc, only while it's in
/// front. `Ok(Guarded::EscSent)`: Project Night Sky's opens in its place.
pub fn replace_unheard() -> Result<Guarded, LeaveIt> {
    may_replace(win_heard_ago(), ago(SENT_WIN.load(Ordering::Relaxed)), ago(LAST_REPLACED.load(Ordering::Relaxed)), ago(LAST_ESC.load(Ordering::Relaxed)))?;
    LAST_REPLACED.store(now_ms(), Ordering::Relaxed);
    Ok(guard_windows_start(None, &mut false))
}

/// Milliseconds since Windows started.
pub(crate) fn now_ms() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() }
}

/// Whether a message loop last seen at `last` has gone quiet.
pub(crate) fn stale(last: u64, now: u64) -> bool {
    now.saturating_sub(last) > STALE_MS
}

/// The app's message loop has stopped answering, so a hook shouldn't wait for it.
pub(crate) fn app_stalled() -> bool {
    stale(PUMP.load(Ordering::Relaxed), now_ms())
}

/// How long until the app counts as stuck, in ms, unless its message loop runs
/// again before that; 0 once it does.
pub(crate) fn app_quiet_in() -> u32 {
    quiet_in(PUMP.load(Ordering::Relaxed), now_ms())
}

fn quiet_in(last: u64, now: u64) -> u32 {
    (last + STALE_MS + 1).saturating_sub(now) as u32
}

/// The app's message loop is running. Call it from there every [`BEAT_MS`].
pub fn pump_beat() {
    let now = now_ms();
    PUMP.store(now, Ordering::Relaxed);
    let hwnd = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    // SAFETY: our own window; a stale handle only fails.
    let _ = unsafe { SetPropW(hwnd, PUMPING, Some(HANDLE(now as usize as *mut _))) };
}

unsafe extern "system" fn watch(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Alt and Alt+F4 are only heard, a moment before a window closes, and let through.
    if code == HC_ACTION as i32 && CLOSE_KEYS.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        crate::window_motion::heard_key(key.vkCode as u16, matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN), key.flags.0 & LLKHF_ALTDOWN.0 != 0);
    }
    if stale(PUMP.load(Ordering::Relaxed), now_ms()) {
        // SAFETY: passes the key on unchanged.
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    if code == HC_ACTION as i32 && IDLE.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if !injected(key) && crate::idle::key(key.vkCode as u16, matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) {
            return LRESULT(1);
        }
    }
    // Space on a file in Explorer, for Quick Look; Esc only while one is open.
    // With the switcher over it, the keys are the switcher's.
    if code == HC_ACTION as i32 && crate::look::listening() && !OPEN.load(Ordering::Relaxed) && !STICKY_OPEN.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if crate::look::heard_key(key.vkCode as u16, matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) {
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 && DRAG.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if !injected(key) && crate::win_drag::key(key.vkCode as u16, matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) {
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 {
        // Every key is heard first, the ones taken below included: any of
        // them between Win going down and up makes it a shortcut.
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        // SAFETY: no arguments.
        let entered = unsafe { GetTickCount() };
        #[cfg(test)]
        testing::hold_up(key, wparam);
        let on = hook_takes_win(WIN.load(Ordering::Relaxed), LEAVE.load(Ordering::Relaxed), crate::shell_start::live());
        let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
        // Read only as a real Win goes down, when it starts a press.
        let windows_start = on && !up && is_win(key.vkCode as u16) && !injected(key) && windows_start_in_front();
        let lost = on && !up && is_win(key.vkCode as u16) && !injected(key) && lost_to_windows(key, entered);
        if on && !up && is_win(key.vkCode as u16) && injected(key) {
            // A program pressed Win: the Start it opens was asked for, and
            // is left to open ([`replace_unheard`]).
            SENT_WIN.store(now_ms(), Ordering::Relaxed);
        }
        let around = if on { around(key, up) } else { Around::default() };
        if let Some(heard) = win_alone_at(&WIN_ALONE, on, key, wparam, windows_start, lost, around) {
            let does = win_does(heard);
            if does.take {
                // Win+S's S: Windows never has it, so its search stays shut.
                if does.spoil {
                    spoil_mask();
                }
                if does.search {
                    note_press(heard);
                    tell_start(HWND(TARGET.load(Ordering::Relaxed) as *mut _), SEARCH | OPEN_ONLY, key.time);
                }
                return LRESULT(1);
            }
            if matches!(heard, WinHeard::Released { .. }) {
                note_press(heard);
            }
            #[cfg(test)]
            if testing::OLD.load(Ordering::Relaxed) {
                if let Some(taken) = testing::old(heard, key) {
                    return taken;
                }
                // SAFETY: passes the key on unchanged.
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }
            let vk = key.vkCode as u16;
            if does.mask_after {
                mask_after(vk, matches!(heard, WinHeard::Again { .. }));
            }
            if does.mask_now {
                mask_win();
            }
            if does.lost {
                // Heard late with Win already up: Windows had the press.
                tell_lost(heard, key.time);
            } else if does.open {
                tell_start(HWND(TARGET.load(Ordering::Relaxed) as *mut _), if does.only_open { OPEN_ONLY } else { 0 }, key.time);
            }
            // How late the hook is done with it: Windows lets a key go on
            // without a hook that hasn't returned in time.
            // SAFETY: no arguments.
            let returned = unsafe { GetTickCount() };
            let mut recovery = if does.lost { Recovery::LostAtEntry } else { Recovery::None };
            if matches!(heard, WinHeard::Pressed { .. } | WinHeard::Again { .. }) {
                match late_down(&WIN_ALONE, key.time, returned.wrapping_sub(key.time).max(entered.wrapping_sub(key.time)), held(vk)) {
                    LateDown::InTime => {}
                    LateDown::Now(lost) => {
                        recovery = Recovery::LostAtReturn;
                        tell_lost(lost, key.time);
                    }
                    LateDown::Later => {
                        recovery = Recovery::Waiting;
                        recover_later(vk, key.time, entered.wrapping_sub(key.time));
                    }
                }
            }
            note_win(key, up, entered, returned, does, windows_start, recovery);
        }
    }
    if code == HC_ACTION as i32 && VOLUME.load(Ordering::Relaxed) && !LEAVE.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let vk = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) }.vkCode as u16;
        if let Some(what) = volume_press(vk) {
            // Held down it repeats, as it does for Windows; the key coming up
            // is taken too, so Windows never sees half of it.
            if matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                tell(what);
            }
            return LRESULT(1);
        }
    }
    // Win and a number are Project Night Sky's own hotkeys while the shell path holds
    // them: Windows tells the dock, over any window.
    let numbers_at_shell = crate::shell_start::own() & crate::shell_start::WANT_NUMBERS != 0;
    if code == HC_ACTION as i32 && DOCK.load(Ordering::Relaxed) && !numbers_at_shell && matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let vk = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) }.vkCode as u16;
        if let Some(what) = dock_number(vk, held(VK_LWIN.0) || held(VK_RWIN.0), held(VK_CONTROL.0) || held(VK_MENU.0), shift_held()) {
            // Win going up alone after this would open Start: an unused key
            // in between tells Windows it was a shortcut.
            mask_win();
            tell(what);
            return LRESULT(1);
        }
    }
    // Win+A: Project Night Sky's Quick Settings, its A never reaching ShellHost's hotkey.
    if code == HC_ACTION as i32 && QUICK.load(Ordering::Relaxed) && !LEAVE.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
        let does = QUICK_KEY.lock().unwrap_or_else(|p| p.into_inner()).hear(key.vkCode as u16, up, quick_around);
        if does.tell {
            // Win going up after this would open Start: the mask makes it a shortcut.
            mask_win();
            tell_quick(HWND(TARGET.load(Ordering::Relaxed) as *mut _), key.time);
        }
        if does.take {
            return LRESULT(1);
        }
    }
    // Win+V: Project Night Sky's clipboard panel, when it's chosen over Windows' own.
    if code == HC_ACTION as i32 && CLIPS.load(Ordering::Relaxed) && !LEAVE.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
        let does = CLIPS_KEY.lock().unwrap_or_else(|p| p.into_inner()).hear(key.vkCode as u16, up, key.time, quick_around);
        if does.tell {
            mask_win();
            tell_wall(HWND(TARGET.load(Ordering::Relaxed) as *mut _), crate::shell_start::PANEL_CLIPS, key.time);
        }
        if does.take {
            return LRESULT(1);
        }
    }
    // Win+W and Win+Shift+W: the wallpaper, the W never reaching Windows'
    // Widgets; then Win coming up, which chooses the one shown.
    if code == HC_ACTION as i32 && WALL.load(Ordering::Relaxed) && !LEAVE.load(Ordering::Relaxed) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
        let does = WALL_KEY.lock().unwrap_or_else(|p| p.into_inner()).hear(key.vkCode as u16, up, wall_around, shift_held);
        if does.mask {
            mask_win();
        }
        if let Some(what) = does.tell {
            tell_wall(HWND(TARGET.load(Ordering::Relaxed) as *mut _), what, key.time);
        }
        if does.take {
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 && ALT_TAB.load(Ordering::Relaxed) && matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let vk = key.vkCode as u16;
        let state = SwitchState {
            open: OPEN.load(Ordering::Relaxed),
            sticky_open: STICKY_OPEN.load(Ordering::Relaxed),
            leave: LEAVE.load(Ordering::Relaxed),
            win_tab: WIN_TAB.load(Ordering::Relaxed),
            sticky: STICKY.load(Ordering::Relaxed),
        };
        let what = same_press(key, same_now(), &state).or_else(|| switch_key(vk, mods_of(key, vk, &state), state, shift_held, windows_switcher_in_front));
        if let Some(mut what) = what {
            if matches!(what, WIN_NEXT | WIN_PREVIOUS) {
                // Win going up after this would open Start: the mask makes it a shortcut.
                mask_win();
                what |= repeated(&TAB_DOWN, now_ms());
            }
            tell(what);
            return LRESULT(1);
        }
    } else if code == HC_ACTION as i32 && TAB_DOWN.load(Ordering::Relaxed) != 0 {
        // SAFETY: for HC_ACTION, `lparam` points at the key's details.
        tab_up(&TAB_DOWN, unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) });
    }
    // SAFETY: passes the key on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn held(vk: u16) -> bool {
    // SAFETY: a plain key state query.
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// What Win and a number key asks of the dock, as the taskbar takes it: the
/// app at that place, Shift for a new window. Ctrl and Alt with it are
/// Windows' own and go on.
pub(crate) fn dock_number(vk: u16, win: bool, ctrl_or_alt: bool, shift: bool) -> Option<usize> {
    if !win || ctrl_or_alt || !(0x30..=0x39).contains(&vk) {
        return None;
    }
    let place = if vk == 0x30 { 10 } else { (vk - 0x30) as usize };
    Some(DOCK_NUMBER | place | if shift { DOCK_NEW } else { 0 })
}

/// The A of Win+A, and the W of Win+W.
pub(crate) const A_KEY: u16 = 0x41;
pub(crate) const W_KEY: u16 = 0x57;
/// The V of Win+V.
const V_KEY: u16 = 0x56;

/// Win+A as a hook hears it: its A going down with Win held and nothing
/// else (Win+Shift+A and Win+Ctrl+A stay Windows'), then that A's repeats
/// and its coming up. Only the first going down is told; the rest of that
/// A is taken too, so Windows never sees half of it. A program's A counts
/// as a typed one, as Win and a number's does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct QuickKey {
    /// The key with Win.
    key: u16,
    /// This A went down as Win+A and hasn't come up.
    held: bool,
}

/// What a hook does with a key, for Win+A.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuickDoes {
    /// Windows never has the key.
    pub take: bool,
    /// The app is told (with the mask first).
    pub tell: bool,
}

impl QuickKey {
    pub(crate) const fn new(key: u16) -> Self {
        Self { key, held: false }
    }

    /// `around` is read only for its key going down, so other keys cost nothing.
    pub(crate) fn hear(&mut self, vk: u16, up: bool, around: impl FnOnce() -> Around) -> QuickDoes {
        if vk != self.key {
            return QuickDoes::default();
        }
        if up {
            // Its own A coming up, Win still held or not.
            let take = std::mem::take(&mut self.held);
            return QuickDoes { take, tell: false };
        }
        if self.held {
            // Held down, it repeats.
            return QuickDoes { take: true, tell: false };
        }
        let around = around();
        if around.win && !around.other {
            self.held = true;
            return QuickDoes { take: true, tell: true };
        }
        QuickDoes::default()
    }
}

/// A key held down repeats at least this often: Windows' longest first wait
/// is a second, and Filter Keys' is two.
const REPEATS_WITHIN_MS: u32 = 2100;

/// A [`QuickKey`] that doesn't stay held when its key coming up was never
/// heard (the lock screen came, or Windows dropped the hook for a moment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeldKey {
    key: QuickKey,
    /// When its key was last heard.
    last: u32,
}

impl HeldKey {
    const fn new(key: u16) -> Self {
        Self { key: QuickKey::new(key), last: 0 }
    }

    /// `time`: the hook's, in ms. Going down again after longer than a held
    /// key ever waits, it's a new press, judged by the keys with it now.
    fn hear(&mut self, vk: u16, up: bool, time: u32, around: impl FnOnce() -> Around) -> QuickDoes {
        if vk != self.key.key {
            return QuickDoes::default();
        }
        if time.wrapping_sub(self.last) > REPEATS_WITHIN_MS {
            self.key.held = false;
        }
        self.last = time;
        self.key.hear(vk, up, around)
    }

    fn forget(&mut self) {
        self.key.held = false;
    }
}

/// Win and nothing else of Shift, Ctrl and Alt, for Win+A.
pub(crate) fn quick_around() -> Around {
    Around { win: held(VK_LWIN.0) || held(VK_RWIN.0), other: held(VK_SHIFT.0) || held(VK_CONTROL.0) || held(VK_MENU.0) }
}

/// Win with neither Ctrl nor Alt, for Win+W: Shift with it goes back.
pub(crate) fn wall_around() -> Around {
    Around { win: held(VK_LWIN.0) || held(VK_RWIN.0), other: held(VK_CONTROL.0) || held(VK_MENU.0) }
}

/// Win+W as a hook hears it, held as Alt+Tab is: W goes to the next
/// wallpaper and with Shift to the one before, each time it goes down while
/// Win stays held (so do the arrows), Win coming up chooses, and Esc puts
/// the switcher away. Those keys are taken whole, down and up; Win itself
/// always goes on to Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WallKey {
    /// Which of [`WALL_KEYS`] went down here and hasn't come up.
    down: [bool; 4],
    /// Win+W was pressed, and Win is still held.
    holding: bool,
}

/// W, Esc and the arrows.
const WALL_KEYS: [u16; 4] = [W_KEY, VK_ESCAPE.0, VK_LEFT.0, VK_RIGHT.0];

/// What a hook does with a key, for Win+W.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WallDoes {
    /// Windows never has the key.
    pub take: bool,
    /// Win coming up after it mustn't open Start.
    pub mask: bool,
    /// What the app is told: one of `shell_start`'s `WALL_` words.
    pub tell: Option<usize>,
}

impl WallKey {
    pub(crate) const fn new() -> Self {
        Self { down: [false; 4], holding: false }
    }

    /// Whether `vk` is one it cares about now: others cost nothing.
    pub(crate) fn minds(&self, vk: u16) -> bool {
        vk == W_KEY || ((self.holding || self.down.contains(&true)) && (is_win(vk) || WALL_KEYS.contains(&vk)))
    }

    /// `around` and `shift` are read only for a key of its own going down.
    pub(crate) fn hear(&mut self, vk: u16, up: bool, around: impl FnOnce() -> Around, shift: impl FnOnce() -> bool) -> WallDoes {
        use crate::shell_start::{WALL_CANCEL, WALL_LET_GO, WALL_NEXT, WALL_PREVIOUS};
        if !self.minds(vk) {
            return WallDoes::default();
        }
        if is_win(vk) {
            let tell = (up && std::mem::take(&mut self.holding)).then_some(WALL_LET_GO);
            return WallDoes { tell, ..WallDoes::default() };
        }
        let Some(k) = WALL_KEYS.iter().position(|w| *w == vk) else { return WallDoes::default() };
        if up {
            return WallDoes { take: std::mem::take(&mut self.down[k]), ..WallDoes::default() };
        }
        if self.down[k] {
            // Held down, it repeats.
            return WallDoes { take: true, ..WallDoes::default() };
        }
        let around = around();
        if !around.win {
            // Win came up unheard (a game had the keys meanwhile).
            self.holding = false;
        }
        if !around.win || around.other || (vk != W_KEY && !self.holding) {
            return WallDoes::default();
        }
        self.down[k] = true;
        let tell = match vk {
            v if v == VK_ESCAPE.0 => {
                self.holding = false;
                WALL_CANCEL
            }
            v if v == VK_LEFT.0 => WALL_PREVIOUS,
            v if v == VK_RIGHT.0 => WALL_NEXT,
            _ => {
                self.holding = true;
                if shift() { WALL_PREVIOUS } else { WALL_NEXT }
            }
        };
        WallDoes { take: true, mask: true, tell: Some(tell) }
    }
}

/// Tells the app what Win+W asks (one of `shell_start`'s `WALL_` words),
/// with the key's time, as [`tell_quick`] does.
pub(crate) fn tell_wall(app: HWND, what: usize, time: u32) -> bool {
    // SAFETY: posts to a window that may close, which only fails.
    unsafe { PostMessageW(Some(app), crate::shell_start::PANEL_MESSAGE, WPARAM(what), LPARAM(time as isize)) }.is_ok()
}

/// Whether a Win key reads down. Over an administrator window it may read
/// up while it's held.
pub fn win_held() -> bool {
    held(VK_LWIN.0) || held(VK_RWIN.0)
}

/// Starts or stops changing the wallpaper with Win+W and Win+Shift+W,
/// telling `hwnd` as [`set_quick`] does. Off, the W goes on to Windows.
pub fn set_wall(on: bool, hwnd: isize) {
    WALL.store(on, Ordering::Relaxed);
    listen(hwnd, SWITCH_MESSAGE);
    publish();
}

/// Whether the hook is taking Win+W right now.
pub fn wall_taken() -> bool {
    WALL.load(Ordering::Relaxed) && !LEAVE.load(Ordering::Relaxed) && THREAD.load(Ordering::Acquire) != 0
}

/// Tells the app Win+A was pressed, with the key's time, which the other
/// hook's telling of the same press has too.
pub(crate) fn tell_quick(app: HWND, time: u32) -> bool {
    // SAFETY: posts to a window that may close, which only fails.
    unsafe { PostMessageW(Some(app), crate::shell_start::PANEL_MESSAGE, WPARAM(crate::shell_start::PANEL_QUICK), LPARAM(time as isize)) }.is_ok()
}

/// Starts or stops opening Project Night Sky's Quick Settings with Win+A, telling
/// `hwnd` with [`crate::shell_start::PANEL_MESSAGE`]. Off, the A goes on to
/// Windows, whose hotkey for it was never touched.
pub fn set_quick(on: bool, hwnd: isize) {
    QUICK.store(on, Ordering::Relaxed);
    listen(hwnd, SWITCH_MESSAGE);
    publish();
}

/// Whether the hook is taking Win+A right now: switched on, no game, and
/// the hook running.
pub fn quick_taken() -> bool {
    QUICK.load(Ordering::Relaxed) && !LEAVE.load(Ordering::Relaxed) && THREAD.load(Ordering::Acquire) != 0
}

/// Starts or stops opening Project Night Sky's clipboard panel with Win+V, telling
/// `hwnd` as [`set_quick`] does. Off, the V goes on to Windows. Over an
/// administrator window it stays Windows': nothing could be pasted there.
pub fn set_clips(on: bool, hwnd: isize) {
    // Only as it changes: this is said again and again, also while V is down.
    if CLIPS.swap(on, Ordering::Relaxed) != on {
        CLIPS_KEY.lock().unwrap_or_else(|p| p.into_inner()).forget();
    }
    listen(hwnd, SWITCH_MESSAGE);
}

/// An unassigned key, down and up, so that Windows sees Win as part of a
/// shortcut and doesn't open Start when it's let go.
pub(crate) fn mask_win() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput};
    const UNASSIGNED: u16 = 0xE8;
    let key = |up| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(UNASSIGNED), dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } } };
    // SAFETY: two inputs of our own making.
    unsafe { SendInput(&[key(false), key(true)], size_of::<INPUT>() as i32) };
}

/// The mask, with [`SPOIL`] on it: sent from inside a hook as it takes
/// Win+S's S, so the other hook, which never hears that S, counts its press
/// a shortcut.
pub(crate) fn spoil_mask() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput};
    const UNASSIGNED: u16 = 0xE8;
    let key = |up| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(UNASSIGNED), dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, dwExtraInfo: SPOIL, ..Default::default() } } };
    // SAFETY: two inputs of our own making.
    unsafe { SendInput(&[key(false), key(true)], size_of::<INPUT>() as i32) };
}

/// What else is down as a key is heard: read only for S going down, the
/// one key it matters for (Win+S), so the hook stays cheap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Around {
    /// A Win key reads down.
    pub win: bool,
    /// Shift, Ctrl or Alt reads down: Win+Shift+S and the like are Windows'.
    pub other: bool,
}

/// [`Around`] for a real key going down; nothing for anything else.
pub(crate) fn around(key: &KBDLLHOOKSTRUCT, up: bool) -> Around {
    // Win+S is Project Night Sky's own hotkey, explorer's taken from it: its S goes on
    // to Windows, which tells Project Night Sky ([`crate::shell_start`]).
    if up || key.vkCode as u16 != S_KEY || injected(key) || crate::shell_start::own() & crate::shell_start::WANT_SEARCH != 0 {
        return Around::default();
    }
    Around { win: held(VK_LWIN.0) || held(VK_RWIN.0), other: held(VK_SHIFT.0) || held(VK_CONTROL.0) || held(VK_MENU.0) }
}

/// The mask, sent once Windows has taken Win going down (`vk`): a thread of
/// its own waits for the key's state to read down (it does only once the key
/// is past every hook), up to `MASK_WAIT_MS`, then sends it. For the key
/// repeating as it's held (`repeat`), whose state already reads down, it
/// waits `MASK_REPEAT_MS`. The hook only hands it over: it never waits.
pub(crate) fn mask_after(vk: u16, repeat: bool) {
    static SENDER: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<(u16, bool)>>> = std::sync::OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (send, asked) = std::sync::mpsc::channel::<(u16, bool)>();
        let _ = std::thread::Builder::new().name("nightsky-win-mask".into()).spawn(move || {
            while let Ok((vk, repeat)) = asked.recv() {
                if repeat {
                    std::thread::sleep(std::time::Duration::from_millis(MASK_REPEAT_MS));
                } else {
                    let since = std::time::Instant::now();
                    while !held(vk) && since.elapsed() < std::time::Duration::from_millis(MASK_WAIT_MS) {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }
                mask_win();
            }
        });
        Mutex::new(send)
    });
    let _ = sender.lock().unwrap_or_else(std::sync::PoisonError::into_inner).send((vk, repeat));
}

/// How long the mask waits for Win to read down, and after a repeat (ms).
const MASK_WAIT_MS: u64 = 150;
const MASK_REPEAT_MS: u64 = 15;

/// Held this long, Win on its own is no longer a press for Start.
const WIN_HELD_MS: u32 = 1000;
/// A Win key going down this long after it was last heard is a new press,
/// not the key repeating: its going up was missed (an admin window was in
/// front, or the hook was being set again).
const WIN_REPEAT_MS: u32 = 2000;

pub(crate) fn is_win(vk: u16) -> bool {
    vk == VK_LWIN.0 || vk == VK_RWIN.0
}

/// What a key means for the Win key alone. `closes`: the press began with
/// Windows' own Start in front, so it's Windows' to close it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WinHeard {
    /// A real Win went down, starting a press.
    Pressed { closes: bool },
    /// A real Win went down again during a press: the key repeating as it's
    /// held, or the other Win key with it.
    Again { closes: bool },
    /// A real Win came up, ending a press; `alone` when that press was the
    /// Win key on its own, which opens Start.
    Released { alone: bool, closes: bool },
    /// A real Win going down heard after it had already come up, late (see
    /// [`LOST_MS`]): Windows had the whole press without the hook, and the
    /// press ends here. `alone` as for `Released`, as best the hook knows.
    Lost { alone: bool, closes: bool },
    /// S during a press of Win alone, Win held and no Shift, Ctrl or Alt:
    /// Win+S, taken from Windows. `first`: its S going down, which opens
    /// Project Night Sky's Start ready to search; then the S repeating and coming up,
    /// taken too, so Windows never has half of it.
    Search { first: bool, closes: bool },
}

/// The Win key pressed alone, read one key at a time: Win (left or right)
/// goes down and comes up within a second with no other key between. Win
/// with anything else is Windows' shortcut.
///
/// Only hearing: the Win key itself always goes on to Windows as it came.
/// Keys a program sends (`LLKHF_INJECTED`) never count, Project Night Sky's own mask
/// included: they neither start nor end a press, nor come between.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WinAlone {
    press: Option<WinPress>,
    /// Win+S's S is being taken: when it was last heard (it repeats while
    /// held), until it comes up.
    search: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WinPress {
    vk: u16,
    /// When it went down, and was last heard (it repeats while held), on the
    /// hook's millisecond clock, which wraps.
    since: u32,
    last: u32,
    /// Another key came between.
    spoilt: bool,
    /// Windows' own Start was in front as it went down.
    closes: bool,
}

impl WinAlone {
    pub(crate) const fn new() -> Self {
        Self { press: None, search: None }
    }

    /// The other hook took a key of this press (Win+S's S): it's a shortcut.
    pub(crate) fn spoil(&mut self) {
        if let Some(press) = self.press.as_mut() {
            press.spoilt = true;
        }
    }

    /// The press whose Win last went down at `time`, if it hasn't been heard
    /// to end, ended now as lost to Windows; nothing if it ended already.
    /// It's told as a normal press, Project Night Sky's toggling: whether Windows' Start
    /// was in front was read as the hook got to the key, after Windows had
    /// already acted on this press (and put its own Start up), so it can't
    /// say Windows' Start was up first. The guard after it closes Windows'.
    pub(crate) fn recover(&mut self, time: u32) -> Option<WinHeard> {
        let press = self.press.filter(|p| p.last == time)?;
        self.press = None;
        Some(WinHeard::Lost { alone: !press.spoilt, closes: false })
    }

    /// Hears one key, going down or `up`, at `time`; `windows_start`:
    /// Windows' own Start is in front (read as a real Win goes down);
    /// `lost`: a Win going down heard late, its key already up again
    /// ([`lost_to_windows`]); `around`: what else reads down (for S).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hear_at(&mut self, vk: u16, up: bool, injected: bool, time: u32, windows_start: bool, lost: bool, around: Around) -> Option<WinHeard> {
        if injected {
            return None;
        }
        if !is_win(vk) {
            if vk == S_KEY {
                if let Some(heard) = self.hear_s(up, time, around) {
                    return Some(heard);
                }
            }
            if let Some(press) = self.press.as_mut() {
                press.spoilt = true;
            }
            return None;
        }
        if up {
            let press = self.press.take();
            let alone = press.is_some_and(|press| !press.spoilt && press.vk == vk && time.wrapping_sub(press.since) < WIN_HELD_MS);
            return Some(WinHeard::Released { alone, closes: press.is_some_and(|p| p.closes) });
        }
        if lost {
            // Windows had it all: the press ends here, so the Win coming up,
            // if it's heard after, doesn't tell Start again.
            let press = self.press.take().filter(|p| time.wrapping_sub(p.last) < WIN_REPEAT_MS);
            let alone = press.is_none_or(|p| !p.spoilt && p.vk == vk && time.wrapping_sub(p.since) < WIN_HELD_MS);
            // Windows' Start in front now is this press's own doing, not one
            // it found up: Project Night Sky's toggles as for any press.
            return Some(WinHeard::Lost { alone, closes: press.is_some_and(|p| p.closes) });
        }
        match self.press.as_mut() {
            Some(press) if time.wrapping_sub(press.last) < WIN_REPEAT_MS => {
                // Held, it repeats; the other Win key with it is a shortcut.
                press.spoilt |= press.vk != vk;
                press.last = time;
                Some(WinHeard::Again { closes: press.closes })
            }
            _ => {
                self.press = Some(WinPress { vk, since: time, last: time, spoilt: false, closes: windows_start });
                Some(WinHeard::Pressed { closes: windows_start })
            }
        }
    }

    /// S, going down or `up`, at `time`. Win+S when it goes down during a
    /// press of Win alone that's still fresh, with Win reading down and
    /// nothing else (a press with any key between, Win+Shift+S among them,
    /// is Windows'); then its repeats and its coming up are taken too. A
    /// taken S not heard for [`WIN_REPEAT_MS`] is over (its coming up was
    /// missed): the next S is typing again.
    fn hear_s(&mut self, up: bool, time: u32, around: Around) -> Option<WinHeard> {
        if self.search.is_some_and(|last| time.wrapping_sub(last) < WIN_REPEAT_MS) {
            self.search = if up { None } else { Some(time) };
            return Some(WinHeard::Search { first: false, closes: false });
        }
        self.search = None;
        if up || !around.win || around.other {
            return None;
        }
        let press = self.press.as_mut().filter(|p| !p.spoilt && time.wrapping_sub(p.last) < WIN_REPEAT_MS)?;
        press.spoilt = true;
        self.search = Some(time);
        Some(WinHeard::Search { first: true, closes: press.closes })
    }
}

/// Whether a program sent the key (`LLKHF_INJECTED`). In the live test,
/// keys it sends with its tag count as typed.
pub(crate) fn injected(key: &KBDLLHOOKSTRUCT) -> bool {
    let sent = key.flags.0 & LLKHF_INJECTED.0 != 0;
    #[cfg(test)]
    let sent = sent && !(testing::TAGGED_REAL.load(Ordering::Relaxed) && key.dwExtraInfo == testing::TAG);
    sent
}

/// Hears a key from a hook, while the switch is `on`. Off, it forgets any
/// press under way and hears nothing. `windows_start`: Windows' own Start
/// is in front.
/// In the tables, S comes only with Win held and nothing else read down.
#[cfg(test)]
pub(crate) fn win_alone(state: &Mutex<WinAlone>, on: bool, key: &KBDLLHOOKSTRUCT, wparam: WPARAM, windows_start: bool) -> Option<WinHeard> {
    win_alone_at(state, on, key, wparam, windows_start, false, Around { win: true, other: false })
}

/// A Win going down, heard `LOST_MS` late or more, with the key already up
/// again: Windows had the whole press while the hook was held up.
pub(crate) fn lost_to_windows(key: &KBDLLHOOKSTRUCT, entered: u32) -> bool {
    entered.wrapping_sub(key.time) >= LOST_MS && !held(key.vkCode as u16)
}

/// As [`win_alone`]; `lost`: [`lost_to_windows`]; `around`: [`around`].
/// The other hook's mask as it took Win+S's S ([`SPOIL`]) makes the press
/// under way a shortcut.
pub(crate) fn win_alone_at(state: &Mutex<WinAlone>, on: bool, key: &KBDLLHOOKSTRUCT, wparam: WPARAM, windows_start: bool, lost: bool, around: Around) -> Option<WinHeard> {
    let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
    let injected = injected(key);
    // The lock is let go before anything is sent: SendInput can call the
    // hooks again, on this same thread.
    let mut state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !on {
        *state = WinAlone::new();
        return None;
    }
    if injected && key.dwExtraInfo == SPOIL {
        state.spoil();
        return None;
    }
    state.hear_at(key.vkCode as u16, up, injected, key.time, windows_start, lost, around)
}

/// What a hook does about a Win key it heard, with the switch on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WinDoes {
    /// Send the mask now, from inside the hook: it goes in before the key
    /// being heard (measured on the build PC).
    pub mask_now: bool,
    /// Send it once Windows has taken the key (Win going down), from
    /// outside the hook: [`mask_after`].
    pub mask_after: bool,
    /// Tell the app: Project Night Sky's Start opens (or closes, if it's open)...
    pub open: bool,
    /// ...but only opens: Windows closes its own for this press.
    pub only_open: bool,
    /// The press was lost to Windows: the hook is set again, the app told.
    pub lost: bool,
    /// The key is taken: Windows never has it (Win+S's S).
    pub take: bool,
    /// Tell the app: Project Night Sky's Start opens ready to search ([`SEARCH`]).
    pub search: bool,
    /// Send the mask with [`SPOIL`] on it, from inside the hook.
    pub spoil: bool,
}

/// What a hook does about what it heard, with the switch on. The mask goes
/// with every real Win going down (as it repeats too) and coming up; Start
/// opens after a press of its own.
///
/// The Win key itself is never held back or sent again: Windows has every
/// real Win going down and up, as typed, and Win+E, Win+L or Win and a
/// number work as they always do. A key sent from inside a hook goes in
/// before the key being heard (the live test found), so a mask sent there
/// as Win goes down lands before it, and does nothing. That one is sent from
/// outside the hook once Windows has taken Win going down ([`mask_after`]):
/// Windows then has the mask while Win is held, and no late or dropped hook
/// on Win coming up can open its Start. The mask sent in the hook as Win
/// comes up lands before it, which also keeps Start shut when the hook is
/// in time.
///
/// A press lost to Windows (its Win going down heard only after Windows had
/// it all, the hook held up past LowLevelHooksTimeout) is told to the app as
/// any press is, and the guard closes Windows' Start after it.
///
/// A press that began with Windows' own Start in front has no mask: Windows
/// has a lone Win, and closes its Start; and Project Night Sky's opens. So the press
/// that finds Windows' Start up (opened where the hook couldn't hear, over
/// an admin window, say) leaves Project Night Sky's alone on the screen.
///
/// Win+S's S is taken, so Windows never opens its search, and Project Night Sky's
/// Start opens ready to search. Windows then has Win going down and up with
/// the masks between: no Start of its own. The mask sent with that S marks
/// the press a shortcut for the other hook, which never hears the S. A
/// press that began with Windows' Start in front sends none: Windows has a
/// lone Win and closes its Start, and the other hook's press, alone, only
/// opens Project Night Sky's.
pub(crate) fn win_does(heard: WinHeard) -> WinDoes {
    let none = WinDoes::default();
    match heard {
        WinHeard::Pressed { closes } | WinHeard::Again { closes } => WinDoes { mask_after: !closes, ..none },
        WinHeard::Released { alone, closes } => WinDoes { mask_now: !closes, open: alone, only_open: alone && closes, ..none },
        // Too late for a mask: Windows had the press, and its Start may be up.
        // Project Night Sky's is told as for any press, and the guard after it closes
        // Windows' (one Esc, only with it in front).
        WinHeard::Lost { alone, closes } => WinDoes { open: alone, only_open: alone && closes, lost: true, ..none },
        WinHeard::Search { first, closes } => WinDoes { take: true, search: first, spoil: first && !closes, ..none },
    }
}

/// Tells the app the Win key was pressed alone. `time` is the hook's time
/// for Win coming up, the same in every hook that hears it: the app opens
/// Start once for it, whichever of this and `nightsky-keys` told it first.
pub(crate) fn tell_start(app: HWND, from: usize, time: u32) -> bool {
    // SAFETY: posts to a window that may close, which only fails.
    unsafe { PostMessageW(Some(app), START_MESSAGE, WPARAM(from), LPARAM(time as isize)) }.is_ok()
}

/// Starts or stops opening Project Night Sky's Start with the Win key alone, telling
/// `hwnd` with [`START_MESSAGE`].
pub fn set_win(on: bool, hwnd: isize) {
    WIN.store(on, Ordering::Relaxed);
    listen(hwnd, SWITCH_MESSAGE);
    publish();
}

/// Starts or stops taking Win and a number for the dock, telling `hwnd` with `message`.
pub fn set_dock(on: bool, hwnd: isize, message: u32) {
    DOCK.store(on, Ordering::Relaxed);
    listen(hwnd, message);
}

/// Which volume key this is.
pub(crate) fn volume_press(vk: u16) -> Option<usize> {
    match vk {
        VK_VOLUME_UP => Some(VOLUME_UP),
        VK_VOLUME_DOWN => Some(VOLUME_DOWN),
        VK_VOLUME_MUTE => Some(VOLUME_MUTE),
        _ => None,
    }
}

/// What a key means with Alt held: `open` is whether the switcher is up.
pub(crate) fn press(vk: u16, open: bool, shift: impl FnOnce() -> bool) -> Option<usize> {
    match VIRTUAL_KEY(vk) {
        VK_TAB => Some(if shift() { PREVIOUS } else { NEXT }),
        VK_ESCAPE if open => Some(CANCEL),
        VK_LEFT if open => Some(LEFT),
        VK_RIGHT if open => Some(RIGHT),
        _ => None,
    }
}

/// Ctrl, Alt and Win as a key goes down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mods {
    pub alt: bool,
    pub ctrl: bool,
    pub win: bool,
}

/// Where the switcher's keys stand, for [`switch_key`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SwitchState {
    /// A switcher this hook told of is up.
    pub open: bool,
    /// One that stays open with the keys let go is up.
    pub sticky_open: bool,
    /// A game holds the screen.
    pub leave: bool,
    /// Win+Tab is the switcher's.
    pub win_tab: bool,
    /// Ctrl+Alt+Tab opens one that stays open.
    pub sticky: bool,
}

/// The modifiers held as `key` goes down. Alt is the key's own flag, as it
/// always was; with Ctrl held too Windows may not flag it, so for Ctrl+Alt+Tab
/// Alt's own state counts as well. Ctrl and Win are only read when they can
/// matter, so most keys cost nothing more.
pub(crate) fn mods_of(key: &KBDLLHOOKSTRUCT, vk: u16, state: &SwitchState) -> Mods {
    let flagged = key.flags.0 & LLKHF_ALTDOWN.0 != 0;
    let tab = vk == VK_TAB.0;
    let ctrl = tab && state.sticky && held(VK_CONTROL.0);
    let alt = flagged || (ctrl && held(VK_MENU.0));
    let win = !alt && state.win_tab && (tab || state.open) && (held(VK_LWIN.0) || held(VK_RWIN.0));
    Mods { alt, ctrl, win }
}

/// What a key going down means to the switcher, if anything. `shift` and
/// `windows_up` (Windows' own switcher in front) are only asked when needed.
/// With Win+Tab and Ctrl+Alt+Tab both off it's what it always was: Alt and
/// Tab, Esc or an arrow while it's up.
pub(crate) fn switch_key(vk: u16, mods: Mods, state: SwitchState, shift: impl FnOnce() -> bool, windows_up: impl FnOnce() -> bool) -> Option<usize> {
    let key = VIRTUAL_KEY(vk);
    // One that stays open has its keys with nothing held.
    if state.sticky_open {
        return match key {
            VK_TAB => Some(if shift() { PREVIOUS } else { NEXT }),
            VK_LEFT => Some(LEFT),
            VK_RIGHT => Some(RIGHT),
            VK_UP => Some(UP),
            VK_DOWN => Some(DOWN),
            VK_RETURN | VK_SPACE => Some(ENTER),
            VK_ESCAPE => Some(CANCEL),
            _ => None,
        };
    }
    if state.leave && !state.open {
        return None;
    }
    if key == VK_TAB && !state.open && windows_up() {
        // It came up over an admin window with no `nightsky-keys` to catch it.
        // Taking the key now would put a second switcher on top of it.
        return None;
    }
    if mods.alt && mods.ctrl && state.sticky && key == VK_TAB {
        return Some(if shift() { STICKY_PREVIOUS } else { STICKY_NEXT });
    }
    if mods.alt {
        return press(vk, state.open, shift);
    }
    if mods.win && state.win_tab && !mods.ctrl {
        return match key {
            VK_TAB => Some(if shift() { WIN_PREVIOUS } else { WIN_NEXT }),
            _ => press(vk, state.open, shift).filter(|_| state.open),
        };
    }
    None
}

/// [`REPEAT`] when the Tab going down is one that never came up. One whose
/// coming up was never heard (the lock screen took it) isn't held any more
/// once it stops repeating.
pub(crate) fn repeated(tab: &AtomicU64, now: u64) -> usize {
    let last = tab.swap(now.max(1), Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) <= u64::from(REPEATS_WITHIN_MS) { REPEAT } else { 0 }
}

/// A key coming up: if it's Tab, the next one down is a new press.
pub(crate) fn tab_up(tab: &AtomicU64, key: &KBDLLHOOKSTRUCT) {
    if key.vkCode as u16 == VK_TAB.0 {
        tab.store(0, Ordering::Relaxed);
    }
}

/// The key that goes round the front app's windows now, by its scan code: 0
/// while it's off, or the front app has no other window.
fn same_now() -> u32 {
    if SAME_MANY.load(Ordering::Relaxed) { SAME_KEY.load(Ordering::Relaxed) } else { 0 }
}

/// What a key going down means to the front app's own windows, with `same`
/// the scan code that's theirs (0: none). Ctrl and Win are only read for that
/// very key, so other keys cost nothing.
pub(crate) fn same_press(key: &KBDLLHOOKSTRUCT, same: u32, state: &SwitchState) -> Option<usize> {
    let extended = key.flags.0 & LLKHF_EXTENDED.0 != 0;
    let alt = key.flags.0 & LLKHF_ALTDOWN.0 != 0;
    if same == 0 || key.scanCode != same || extended || !alt {
        return None;
    }
    // SAFETY: plain key-state queries.
    let held = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0 as i32) } < 0;
    let mods = Mods { alt, ctrl: held(VK_CONTROL), win: held(VK_LWIN) || held(VK_RWIN) };
    same_key(key.vkCode as u16, mods, state, shift_held)
}

/// The same, once it's known to be that key: Alt alone, or with Shift to go
/// back. AltGr (Ctrl and Alt to Windows) types a letter on some layouts, and
/// on a Japanese keyboard that very key switches how you type: both go on.
fn same_key(vk: u16, mods: Mods, state: &SwitchState, shift: impl FnOnce() -> bool) -> Option<usize> {
    if !mods.alt || mods.ctrl || mods.win || typing_mode(vk) || (state.leave && !state.open) || state.sticky_open {
        return None;
    }
    Some(if shift() { SAME_PREVIOUS } else { SAME_NEXT })
}

/// A key that switches how an East Asian keyboard types (VK_KANA to VK_KANJI,
/// VK_CONVERT to VK_MODECHANGE, and the 0xF0s a Japanese one sends), or a
/// character sent as if typed, whose scan code is the character itself.
fn typing_mode(vk: u16) -> bool {
    matches!(vk, 0x15..=0x1A | 0x1C..=0x1F | 0xE5 | 0xE7 | 0xF0..=0xF6)
}

pub(crate) fn shift_held() -> bool {
    // SAFETY: plain key state query.
    unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000 != 0 }
}

/// Whether the hook takes the Win key alone (and Win+S's S, and a late
/// press's recovery): its switch is on, no game holds the screen, and the
/// shell path isn't live. Live, explorer tells Project Night Sky of every press
/// itself ([`crate::shell_start`]), and the hook is only the fallback.
pub(crate) fn hook_takes_win(win: bool, leave: bool, shell: bool) -> bool {
    win && !leave && !shell
}

/// Tells `nightsky-keys` what is Project Night Sky's right now: the Win key only while
/// the hook takes it, not while the shell path is live.
pub(crate) fn publish() {
    let hwnd = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    let leave = LEAVE.load(Ordering::Relaxed);
    let win = hook_takes_win(WIN.load(Ordering::Relaxed), false, crate::shell_start::live());
    let alt_tab = ALT_TAB.load(Ordering::Relaxed);
    let switch_keys = [(TAKING_WIN_TAB, alt_tab && WIN_TAB.load(Ordering::Relaxed)), (TAKING_STICKY, alt_tab && STICKY.load(Ordering::Relaxed))];
    for (name, taking) in [(TAKING, alt_tab), (TAKING_VOLUME, VOLUME.load(Ordering::Relaxed)), (TAKING_WIN, win), (TAKING_QUICK, QUICK.load(Ordering::Relaxed)), (TAKING_WALL, WALL.load(Ordering::Relaxed))].into_iter().chain(switch_keys) {
        // SAFETY: our own window; a stale handle only fails.
        unsafe {
            if taking && !leave {
                let _ = SetPropW(hwnd, name, Some(HANDLE(std::ptr::dangling_mut())));
            } else {
                let _ = RemovePropW(hwnd, name);
            }
        }
    }
    let same = if alt_tab && !leave { same_now() } else { 0 };
    // SAFETY: our own window; a stale handle only fails.
    unsafe {
        if same != 0 {
            let _ = SetPropW(hwnd, TAKING_SAME, Some(HANDLE(same as usize as *mut _)));
        } else {
            let _ = RemovePropW(hwnd, TAKING_SAME);
        }
    }
}

/// Windows' own switcher has the screen.
pub fn windows_switcher_in_front() -> bool {
    let mut name = [0u16; 32];
    // SAFETY: plain window queries, with the buffer's length passed along.
    let len = unsafe { GetClassNameW(GetForegroundWindow(), &mut name) };
    String::from_utf16_lossy(&name[..len.max(0) as usize]) == "XamlExplorerHostIslandWindow"
}

/// Hands a press to the app.
fn tell(what: usize) {
    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    // SAFETY: posts to our own window; a stale handle only fails.
    let _ = unsafe { PostMessageW(Some(target), MESSAGE.load(Ordering::Relaxed), WPARAM(what), LPARAM(0)) };
}

/// Starts or stops taking Alt+Tab, telling `hwnd` with `message`.
pub fn set(on: bool, hwnd: isize, message: u32) {
    ALT_TAB.store(on, Ordering::Relaxed);
    listen(hwnd, message);
    publish();
}

/// Starts or stops hearing Alt and Alt+F4 for the close effect.
pub(crate) fn set_close_keys(on: bool) {
    CLOSE_KEYS.store(on, Ordering::Relaxed);
    listen(TARGET.load(Ordering::Relaxed), MESSAGE.load(Ordering::Relaxed));
}

/// Runs the hook for Quick Look's keys, or not, as [`crate::look`] says.
pub(crate) fn sync_look() {
    listen(TARGET.load(Ordering::Relaxed), MESSAGE.load(Ordering::Relaxed));
}

/// Starts or stops telling [`crate::win_drag`] of Win and Esc.
pub fn set_drag(on: bool) {
    DRAG.store(on, Ordering::Relaxed);
    listen(TARGET.load(Ordering::Relaxed), MESSAGE.load(Ordering::Relaxed));
}

/// Starts or stops telling [`crate::idle`] of the keys.
pub fn set_idle(on: bool) {
    IDLE.store(on, Ordering::Relaxed);
    listen(TARGET.load(Ordering::Relaxed), MESSAGE.load(Ordering::Relaxed));
}

/// Sets the hook again, in case Windows dropped it. Nothing happens if it's off.
pub fn rearm() {
    let running = THREAD.load(Ordering::Acquire);
    if running != 0 {
        // SAFETY: a message to the hook's thread, which reads it in `listen`.
        let _ = unsafe { PostThreadMessageW(running, REARM, WPARAM(0), LPARAM(0)) };
    }
}

/// Starts or stops taking the volume keys, telling `hwnd` with `message`.
pub fn set_volume(on: bool, hwnd: isize, message: u32) {
    VOLUME.store(on, Ordering::Relaxed);
    listen(hwnd, message);
    publish();
}

/// Runs the hook while there's anything for it to take.
fn listen(hwnd: isize, message: u32) {
    TARGET.store(hwnd, Ordering::Relaxed);
    MESSAGE.store(message, Ordering::Relaxed);
    pump_beat();
    let on = ALT_TAB.load(Ordering::Relaxed) || VOLUME.load(Ordering::Relaxed) || DOCK.load(Ordering::Relaxed) || WIN.load(Ordering::Relaxed) || QUICK.load(Ordering::Relaxed) || WALL.load(Ordering::Relaxed) || CLIPS.load(Ordering::Relaxed) || CLOSE_KEYS.load(Ordering::Relaxed) || DRAG.load(Ordering::Relaxed) || IDLE.load(Ordering::Relaxed) || crate::look::listening();
    let running = THREAD.load(Ordering::Acquire);
    if !on {
        if running != 0 {
            THREAD.store(0, Ordering::Release);
            // SAFETY: asks the hook's thread to end.
            let _ = unsafe { PostThreadMessageW(running, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        return;
    }
    if running != 0 {
        return;
    }
    // Waits for the hook: Alt+Tab and the volume keys are switched on one right
    // after the other, and a second caller here would start a second hook.
    let (ready, started) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("nightsky-alt-tab".into()).spawn(move || {
        // SAFETY: the hook lives and ends on this thread, whose message loop runs it.
        unsafe {
            THREAD.store(GetCurrentThreadId(), Ordering::Release);
            let module = GetModuleHandleW(None).ok();
            let Ok(mut hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(watch), module.map(Into::into), 0) else {
                THREAD.store(0, Ordering::Release);
                return;
            };
            let _ = ready.send(());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == REARM {
                    // The new one first: there's never a moment without a hook.
                    if let Ok(fresh) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(watch), module.map(Into::into), 0) {
                        let _ = UnhookWindowsHookEx(hook);
                        hook = fresh;
                    }
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(hook);
        }
    });
    if spawned.is_ok() {
        let _ = started.recv_timeout(std::time::Duration::from_secs(1));
    }
}

/// The switcher opened or closed.
pub fn set_open(open: bool) {
    OPEN.store(open, Ordering::Relaxed);
    if !open {
        set_sticky_open(false);
    }
}

/// A switcher that stays open with the keys let go is up, or isn't: its
/// keys need nothing held. Said on the app's window too, for `nightsky-keys`.
pub fn set_sticky_open(on: bool) {
    if STICKY_OPEN.swap(on, Ordering::Relaxed) == on {
        return;
    }
    let hwnd = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    // SAFETY: our own window; a stale handle only fails.
    unsafe {
        if on {
            let _ = SetPropW(hwnd, STICKY_UP, Some(HANDLE(std::ptr::dangling_mut())));
        } else {
            let _ = RemovePropW(hwnd, STICKY_UP);
        }
    }
}

/// Whether Win+Tab opens the switcher, and Ctrl+Alt+Tab one that stays open.
/// Only while Alt+Tab is taken at all ([`set`]).
pub fn set_switch_keys(win_tab: bool, sticky: bool) {
    WIN_TAB.store(win_tab, Ordering::Relaxed);
    STICKY.store(sticky, Ordering::Relaxed);
    publish();
}

/// The key that goes round the front app's own windows with Alt, by its scan
/// code (0: none). Only while Alt+Tab is taken at all ([`set`]).
pub fn set_same_app(scan: u32) {
    if SAME_KEY.swap(scan, Ordering::Relaxed) != scan {
        publish();
    }
}

/// Whether the front app has another window to go to: with none, the key goes
/// on to the app as it was typed.
pub fn set_same_many(many: bool) {
    if SAME_MANY.swap(many, Ordering::Relaxed) != many {
        publish();
    }
}

/// A game has the screen, so Alt+Tab and the Win key belong to Windows.
pub fn leave_to_windows(leave: bool) {
    if LEAVE.swap(leave, Ordering::Relaxed) != leave {
        CLIPS_KEY.lock().unwrap_or_else(|p| p.into_inner()).forget();
    }
    publish();
}

/// For the live test only: what it sets in the real hook.
#[cfg(test)]
pub(crate) mod testing {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use windows::Win32::Foundation::{HWND, LRESULT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY};
    use windows::Win32::UI::WindowsAndMessaging::{KBDLLHOOKSTRUCT, WM_KEYUP, WM_SYSKEYUP};

    use super::{TARGET, WinHeard, is_win, tell_start};

    /// Keys the test sends with this as their extra information count as
    /// typed, while `TAGGED_REAL` is set. Project Night Sky's installed hooks never
    /// count a sent key, tagged or not.
    pub(crate) const TAG: usize = 0xC4A1_57A7;
    pub(crate) static TAGGED_REAL: AtomicBool = AtomicBool::new(false);
    /// The hook sits this long on a Win key coming up (ms): past Windows'
    /// LowLevelHooksTimeout, Windows lets the key go on without it.
    pub(crate) static HOLD_UP_MS: AtomicU32 = AtomicU32::new(0);
    /// The same, on a Win key going down.
    pub(crate) static HOLD_DOWN_MS: AtomicU32 = AtomicU32::new(0);
    /// The hook does as 02d291d did: no mask; the real Win coming up at the
    /// end of a press of its own is dropped and the mask and a Win up are
    /// sent in its place.
    pub(crate) static OLD: AtomicBool = AtomicBool::new(false);

    /// Keys into Windows' input, one SendInput, each with `tag` as its extra
    /// information: how many went in.
    pub(crate) fn send(keys: &[(u16, bool)], tag: usize) -> usize {
        let inputs: Vec<INPUT> = keys.iter().map(|&(vk, up)| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, dwExtraInfo: tag, ..Default::default() } } }).collect();
        // SAFETY: a slice of fully made INPUTs.
        unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) as usize }
    }

    /// Sits on a Win key coming up (or going down), as a late hook would.
    pub(crate) fn hold_up(key: &KBDLLHOOKSTRUCT, wparam: WPARAM) {
        let up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
        let ms = if up { HOLD_UP_MS.load(Ordering::Relaxed) } else { HOLD_DOWN_MS.load(Ordering::Relaxed) };
        if ms > 0 && is_win(key.vkCode as u16) && !super::injected(key) {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
        }
    }

    /// 02d291d's answer to a Win key: what the hook returns, if it takes it.
    pub(crate) fn old(heard: WinHeard, key: &KBDLLHOOKSTRUCT) -> Option<LRESULT> {
        let WinHeard::Released { alone: true, .. } = heard else { return None };
        let win = key.vkCode as u16;
        let keys = [(0xE8, false), (0xE8, true), (win, true)];
        let sent = send(&keys, 0);
        if sent == keys.len() {
            tell_start(HWND(TARGET.load(Ordering::Relaxed) as *mut _), 0, key.time);
            Some(LRESULT(1))
        } else {
            if sent == 1 {
                send(&[(0xE8, true)], 0);
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn with_the_new_keys_off_the_switcher_takes_what_it_always_did() {
        use super::{CANCEL, LEFT, Mods, NEXT, PREVIOUS, RIGHT, SwitchState, switch_key};
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB};
        let alt = Mods { alt: true, ..Mods::default() };
        let shut = SwitchState::default();
        let open = SwitchState { open: true, ..shut };
        let never = || panic!("not asked");
        assert_eq!(switch_key(VK_TAB.0, alt, shut, || false, || false), Some(NEXT));
        assert_eq!(switch_key(VK_TAB.0, alt, shut, || true, || false), Some(PREVIOUS));
        assert_eq!(switch_key(VK_TAB.0, Mods { ctrl: true, ..alt }, shut, || false, || false), Some(NEXT), "Ctrl+Alt+Tab is Alt+Tab, as before");
        assert_eq!(switch_key(VK_TAB.0, Mods::default(), shut, never, || false), None, "Tab alone");
        assert_eq!(switch_key(VK_TAB.0, Mods { win: true, ..Mods::default() }, shut, never, || false), None, "Win+Tab is Task View");
        assert_eq!(switch_key(VK_ESCAPE.0, alt, shut, never, never), None, "Esc with nothing up");
        assert_eq!(switch_key(VK_ESCAPE.0, alt, open, never, never), Some(CANCEL));
        assert_eq!(switch_key(VK_LEFT.0, alt, open, never, never), Some(LEFT));
        assert_eq!(switch_key(VK_RIGHT.0, alt, open, never, never), Some(RIGHT));
        assert_eq!(switch_key(VK_RETURN.0, alt, open, never, never), None, "Enter isn't the held switcher's");
        assert_eq!(switch_key(VK_TAB.0, alt, SwitchState { leave: true, ..shut }, never, never), None, "a game holds the screen");
        assert_eq!(switch_key(VK_TAB.0, alt, SwitchState { leave: true, ..open }, || false, never), Some(NEXT), "but one that's up goes on");
        assert_eq!(switch_key(VK_TAB.0, alt, shut, never, || true), None, "Windows' own is in front");
    }

    #[test]
    fn win_tab_is_held_on_win_and_ctrl_alt_tab_stays_open() {
        use super::{CANCEL, ENTER, LEFT, Mods, NEXT, PREVIOUS, STICKY_NEXT, STICKY_PREVIOUS, SwitchState, WIN_NEXT, WIN_PREVIOUS, switch_key};
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_SPACE, VK_TAB, VK_UP};
        let on = SwitchState { win_tab: true, sticky: true, ..SwitchState::default() };
        let win = Mods { win: true, ..Mods::default() };
        let ctrl_alt = Mods { alt: true, ctrl: true, win: false };
        assert_eq!(switch_key(VK_TAB.0, win, on, || false, || false), Some(WIN_NEXT));
        assert_eq!(switch_key(VK_TAB.0, win, on, || true, || false), Some(WIN_PREVIOUS));
        assert_eq!(switch_key(VK_TAB.0, Mods { ctrl: true, ..win }, on, || false, || false), None, "Ctrl+Win+Tab stays Windows'");
        assert_eq!(switch_key(VK_ESCAPE.0, win, SwitchState { open: true, ..on }, || false, || false), Some(CANCEL), "Esc while it's up on Win");
        assert_eq!(switch_key(VK_ESCAPE.0, win, on, || false, || false), None, "and not while it isn't");
        assert_eq!(switch_key(VK_TAB.0, ctrl_alt, on, || false, || false), Some(STICKY_NEXT));
        assert_eq!(switch_key(VK_TAB.0, ctrl_alt, on, || true, || false), Some(STICKY_PREVIOUS));
        assert_eq!(switch_key(VK_TAB.0, Mods { alt: true, ..Mods::default() }, on, || false, || false), Some(NEXT), "Alt+Tab is still held on Alt");
        // Up, it's driven with nothing held, and nothing else is taken.
        let up = SwitchState { open: true, sticky_open: true, ..on };
        let none = Mods::default();
        assert_eq!(switch_key(VK_TAB.0, none, up, || false, || false), Some(NEXT));
        assert_eq!(switch_key(VK_TAB.0, none, up, || true, || false), Some(PREVIOUS));
        assert_eq!(switch_key(VK_LEFT.0, none, up, || false, || false), Some(LEFT));
        assert_eq!(switch_key(VK_UP.0, none, up, || false, || false), Some(UP));
        assert_eq!(switch_key(VK_DOWN.0, none, up, || false, || false), Some(DOWN));
        assert_eq!(switch_key(VK_RETURN.0, none, up, || false, || false), Some(ENTER));
        assert_eq!(switch_key(VK_SPACE.0, none, up, || false, || false), Some(ENTER));
        assert_eq!(switch_key(VK_ESCAPE.0, none, up, || false, || false), Some(CANCEL));
        assert_eq!(switch_key(0x41, none, up, || false, || false), None, "A goes to the app");
        assert_eq!(switch_key(VK_RETURN.0, none, SwitchState { sticky_open: false, ..up }, || false, || false), None, "Enter is only taken while it stays open");
    }

    #[test]
    fn a_tab_whose_coming_up_was_never_heard_is_a_new_press_again() {
        use super::{REPEAT, repeated};
        let tab = std::sync::atomic::AtomicU64::new(0);
        assert_eq!(repeated(&tab, 5_000), 0, "a press");
        assert_eq!(repeated(&tab, 6_000), REPEAT, "held, at Windows' slowest");
        assert_eq!(repeated(&tab, 6_033), REPEAT);
        assert_eq!(repeated(&tab, 60_000), 0, "it can't have been held all that time");
    }

    #[test]
    fn the_key_above_tab_is_taken_with_alt_alone_and_by_its_place() {
        use super::{Mods, SAME_NEXT, SAME_PREVIOUS, SwitchState, same_key, same_press};
        use windows::Win32::UI::WindowsAndMessaging::{KBDLLHOOKSTRUCT, KBDLLHOOKSTRUCT_FLAGS, LLKHF_ALTDOWN, LLKHF_EXTENDED};
        const ABOVE_TAB: u32 = 0x29;
        let alt = Mods { alt: true, ..Mods::default() };
        let shut = SwitchState::default();
        let never = || panic!("not asked");
        // Whatever letter the layout has there (` is 0xC0, ² 0xDE, ^ 0xDC, § 0xBF).
        for vk in [0xC0, 0xDE, 0xDC, 0xBF] {
            assert_eq!(same_key(vk, alt, &shut, || false), Some(SAME_NEXT));
            assert_eq!(same_key(vk, alt, &shut, || true), Some(SAME_PREVIOUS));
        }
        assert_eq!(same_key(0xC0, Mods { ctrl: true, ..alt }, &shut, never), None, "AltGr types there on some layouts");
        assert_eq!(same_key(0xC0, Mods { win: true, ..alt }, &shut, never), None);
        assert_eq!(same_key(0xC0, Mods::default(), &shut, never), None, "without Alt it types");
        assert_eq!(same_key(0x19, alt, &shut, never), None, "a Japanese keyboard's own key there");
        assert_eq!(same_key(0xF3, alt, &shut, never), None);
        assert_eq!(same_key(0xE7, alt, &shut, never), None, "a character sent, not a key");
        assert_eq!(same_key(0xC0, alt, &SwitchState { leave: true, ..shut }, never), None, "a game holds the screen");
        assert_eq!(same_key(0xC0, alt, &SwitchState { leave: true, open: true, ..shut }, || false), Some(SAME_NEXT), "but one that's up goes on");
        assert_eq!(same_key(0xC0, alt, &SwitchState { sticky_open: true, open: true, ..shut }, never), None);
        // Another key, the same number on the keypad's side, or no other window.
        let key = |scan: u32, flags: u32| KBDLLHOOKSTRUCT { vkCode: 0xC0, scanCode: scan, flags: KBDLLHOOKSTRUCT_FLAGS(flags), ..Default::default() };
        assert_eq!(same_press(&key(0x1E, LLKHF_ALTDOWN.0), ABOVE_TAB, &shut), None);
        assert_eq!(same_press(&key(ABOVE_TAB, LLKHF_ALTDOWN.0 | LLKHF_EXTENDED.0), ABOVE_TAB, &shut), None);
        assert_eq!(same_press(&key(ABOVE_TAB, 0), ABOVE_TAB, &shut), None);
        assert_eq!(same_press(&key(ABOVE_TAB, LLKHF_ALTDOWN.0), 0, &shut), None, "one window: the app has its key");
    }

    #[test]
    fn the_hook_takes_the_win_key_only_as_the_fallback_to_the_shell() {
        use super::hook_takes_win;
        assert!(hook_takes_win(true, false, false), "the switch on, the shell path not live: the hook's");
        assert!(!hook_takes_win(true, false, true), "the shell path live: explorer tells Project Night Sky itself");
        assert!(!hook_takes_win(true, true, false), "a game holds the screen");
        assert!(!hook_takes_win(false, false, false), "the switch off");
    }

    #[test]
    fn win_a_takes_its_a_whole_and_tells_once() {
        use super::{Around, QuickDoes, QuickKey};
        let (win, alone, shift) = (|| Around { win: true, other: false }, Around::default, || Around { win: true, other: true });
        let (take, tell, pass) = (QuickDoes { take: true, tell: true }, QuickDoes { take: true, tell: false }, QuickDoes::default());
        let mut k = QuickKey::new(super::A_KEY);
        assert_eq!(k.hear(0x41, false, win), take, "Win+A: taken and told");
        assert_eq!(k.hear(0x41, false, win), tell, "held, it repeats: taken, not told again");
        assert_eq!(k.hear(0x41, true, alone), tell, "its A coming up, Win let go first or not: taken too");
        assert_eq!(k.hear(0x41, true, alone), pass, "an A coming up that wasn't Win+A's goes on");
        assert_eq!(k.hear(0x41, false, alone), pass, "A alone is typing");
        assert_eq!(k.hear(0x41, true, alone), pass);
        assert_eq!(k.hear(0x41, false, shift), pass, "Win+Shift+A and Win+Ctrl+A stay Windows'");
        assert_eq!(k.hear(0x42, false, || panic!("only an A reads the keys around it")), pass, "Win+B stays Windows'");
        assert_eq!(k.hear(0x41, false, win), take, "and again");
        assert_eq!(k.hear(0x41, true, win), tell);
    }

    #[test]
    fn win_v_isnt_held_for_good_when_its_v_coming_up_is_missed() {
        use super::{Around, HeldKey, QuickDoes, V_KEY};
        let (win, alone) = (|| Around { win: true, other: false }, Around::default);
        let (take, held, pass) = (QuickDoes { take: true, tell: true }, QuickDoes { take: true, tell: false }, QuickDoes::default());
        let mut k = HeldKey::new(V_KEY);
        assert_eq!(k.hear(V_KEY, false, 10_000, win), take);
        assert_eq!(k.hear(V_KEY, false, 11_000, win), held, "the longest wait before it repeats");
        assert_eq!(k.hear(V_KEY, false, 11_033, alone), held, "Win let go first: its v isn't typed into the panel");
        assert_eq!(k.hear(V_KEY, true, 11_050, alone), held);
        assert_eq!(k.hear(V_KEY, false, 11_100, alone), pass, "typing");
        // Its coming up is never heard.
        assert_eq!(k.hear(V_KEY, false, 20_000, win), take);
        assert_eq!(k.hear(V_KEY, false, 30_000, alone), pass, "a v typed later is typed");
        assert_eq!(k.hear(V_KEY, true, 30_050, alone), pass);
        assert_eq!(k.hear(V_KEY, false, 40_000, win), take);
        assert_eq!(k.hear(V_KEY, false, 50_000, win), take, "and Win+V again opens it");
        k.forget();
        assert_eq!(k.hear(V_KEY, false, 50_100, alone), pass, "turned off meanwhile, or a game came");
        // The clock goes round after 49 days.
        assert_eq!(k.hear(V_KEY, false, u32::MAX - 10, win), take);
        assert_eq!(k.hear(V_KEY, false, 20, win), held);
    }

    #[test]
    fn win_w_is_held_as_alt_tab_is_and_takes_its_own_keys_whole() {
        use super::{A_KEY, Around, W_KEY, WallDoes, WallKey};
        use crate::shell_start::{WALL_CANCEL, WALL_LET_GO, WALL_NEXT, WALL_PREVIOUS};
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LEFT, VK_LWIN, VK_RIGHT};
        let win = || Around { win: true, other: false };
        let none = WallDoes::default();
        let told = |what| WallDoes { take: true, mask: true, tell: Some(what) };
        let taken = WallDoes { take: true, ..none };
        let mut k = WallKey::new();
        let unread = || -> Around { panic!("only its own keys read the ones around them") };
        assert_eq!(k.hear(A_KEY, false, unread, || false), none);
        for vk in [VK_ESCAPE.0, VK_LEFT.0, VK_LWIN.0] {
            assert_eq!(k.hear(vk, false, unread, || false), none, "nothing held, {vk:#x} is Windows'");
            assert_eq!(k.hear(vk, true, unread, || false), none);
        }
        assert_eq!(k.hear(W_KEY, false, Around::default, || false), none, "a W alone is typing");
        assert_eq!(k.hear(W_KEY, false, || Around { win: true, other: true }, || false), none, "with Ctrl or Alt it's Windows'");
        for shift in [false, false, true] {
            assert_eq!(k.hear(W_KEY, false, win, || shift), told(if shift { WALL_PREVIOUS } else { WALL_NEXT }), "each W moves, Win still held");
            assert_eq!(k.hear(W_KEY, false, win, || shift), taken, "held down, it moves once");
            assert_eq!(k.hear(W_KEY, true, win, || shift), taken);
        }
        assert_eq!(k.hear(VK_RIGHT.0, false, win, || false), told(WALL_NEXT));
        assert_eq!(k.hear(VK_RIGHT.0, true, win, || false), taken);
        // Win comes up before the W does: chosen once, the rest of the W still taken.
        assert_eq!(k.hear(W_KEY, false, win, || false), told(WALL_NEXT));
        assert_eq!(k.hear(VK_LWIN.0, true, unread, || false), WallDoes { tell: Some(WALL_LET_GO), ..none }, "Win itself goes on to Windows");
        assert_eq!(k.hear(VK_LWIN.0, true, unread, || false), none);
        assert_eq!(k.hear(W_KEY, true, unread, || false), taken);
        assert_eq!(k, WallKey::new());
        // Esc puts it away; Win coming up after chooses nothing.
        assert_eq!(k.hear(W_KEY, false, win, || false), told(WALL_NEXT));
        assert_eq!(k.hear(W_KEY, true, win, || false), taken);
        assert_eq!(k.hear(VK_ESCAPE.0, false, win, || false), told(WALL_CANCEL));
        assert_eq!(k.hear(VK_ESCAPE.0, true, win, || false), taken);
        assert_eq!(k.hear(VK_LWIN.0, true, unread, || false), none);
        // Win came up unheard: Esc and the arrows are Windows' again.
        assert_eq!(k.hear(W_KEY, false, win, || false), told(WALL_NEXT));
        assert_eq!(k.hear(W_KEY, true, win, || false), taken);
        assert_eq!(k.hear(VK_LEFT.0, false, Around::default, || false), none);
        assert_eq!(k.hear(VK_ESCAPE.0, false, unread, || false), none);
    }

    #[test]
    fn win_and_a_number_is_the_docks_place_and_shift_a_new_window() {
        use super::{DOCK_NEW, DOCK_NUMBER, dock_number};
        assert_eq!(dock_number(0x31, true, false, false), Some(DOCK_NUMBER | 1));
        assert_eq!(dock_number(0x30, true, false, false), Some(DOCK_NUMBER | 10), "0 is the tenth");
        assert_eq!(dock_number(0x33, true, false, true), Some(DOCK_NUMBER | 3 | DOCK_NEW));
        assert_eq!(dock_number(0x31, false, false, false), None, "a number on its own is typing");
        assert_eq!(dock_number(0x31, true, true, false), None, "Ctrl or Alt with it is Windows' own");
        assert_eq!(dock_number(0x41, true, false, false), None);
    }

    use super::*;

    #[test]
    fn tab_always_counts_and_the_switcher_keys_only_while_its_open() {
        assert_eq!(press(VK_TAB.0, false, || false), Some(NEXT));
        assert_eq!(press(VK_TAB.0, true, || true), Some(PREVIOUS));
        for vk in [VK_ESCAPE, VK_LEFT, VK_RIGHT] {
            assert_eq!(press(vk.0, false, || false), None);
            assert!(press(vk.0, true, || false).is_some());
        }
        assert_eq!(press(0x41, true, || false), None);
    }

    #[test]
    fn a_quiet_message_loop_counts_as_stuck_only_after_a_while() {
        assert!(!stale(1000, 1000 + BEAT_MS as u64));
        assert!(!stale(1000, 1000 + STALE_MS));
        assert!(stale(1000, 1001 + STALE_MS));
        // The wait until then ends just as it's stale.
        for now in [1000, 2400, 3500, 3501, 9000] {
            let left = quiet_in(1000, now);
            assert!(stale(1000, now + u64::from(left)) && (left == 0) == stale(1000, now), "{now}: {left}");
        }
        // A beat from after the moment asked about, on another thread.
        assert!(!stale(2000, 1000));
    }

    const LWIN: u16 = VK_LWIN.0;
    const RWIN: u16 = VK_RWIN.0;
    const E: u16 = 0x45;
    const L: u16 = 0x4C;
    const ONE: u16 = 0x31;
    const S: u16 = 0x53;
    const MASK: u16 = 0xE8;
    const PRESSED: Option<WinHeard> = Some(WinHeard::Pressed { closes: false });
    const AGAIN: Option<WinHeard> = Some(WinHeard::Again { closes: false });
    const ALONE: Option<WinHeard> = Some(WinHeard::Released { alone: true, closes: false });
    const NOT_ALONE: Option<WinHeard> = Some(WinHeard::Released { alone: false, closes: false });
    /// Win+S's S going down, and its repeats and coming up.
    const SEARCHES: Option<WinHeard> = Some(WinHeard::Search { first: true, closes: false });
    const TAKEN: Option<WinHeard> = Some(WinHeard::Search { first: false, closes: false });

    /// A real key, going down or up, at a time.
    fn down(vk: u16, at: u32) -> (u16, bool, bool, u32) {
        (vk, false, false, at)
    }
    fn up(vk: u16, at: u32) -> (u16, bool, bool, u32) {
        (vk, true, false, at)
    }

    fn raw(vk: u16, injected: bool, time: u32) -> KBDLLHOOKSTRUCT {
        KBDLLHOOKSTRUCT { vkCode: vk as u32, time, flags: windows::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT_FLAGS(if injected { LLKHF_INJECTED.0 } else { 0 }), ..Default::default() }
    }

    fn wparam(up: bool) -> WPARAM {
        WPARAM(if up { WM_KEYUP } else { WM_KEYDOWN } as usize)
    }

    /// The Win-alone detector, as a table: the keys heard, the switch, and
    /// what each one means.
    #[test]
    fn win_alone_opens_start_and_win_with_anything_else_does_not() {
        let shift = VK_SHIFT.0;
        type Case = (&'static str, bool, Vec<((u16, bool, bool, u32), Option<WinHeard>)>);
        let cases: Vec<Case> = vec![
            ("Win alone opens", true, vec![(down(LWIN, 0), PRESSED), (up(LWIN, 120), ALONE)]),
            ("the right Win key too", true, vec![(down(RWIN, 0), PRESSED), (up(RWIN, 90), ALONE)]),
            ("held, it repeats: one press, still alone", true, vec![(down(LWIN, 0), PRESSED), (down(LWIN, 500), AGAIN), (down(LWIN, 533), AGAIN), (up(LWIN, 560), ALONE)]),
            ("Win+E does not", true, vec![(down(LWIN, 0), PRESSED), (down(E, 50), None), (up(E, 80), None), (up(LWIN, 120), NOT_ALONE)]),
            ("Win+L does not", true, vec![(down(LWIN, 0), PRESSED), (down(L, 50), None), (up(LWIN, 70), NOT_ALONE)]),
            ("Win+1 does not", true, vec![(down(LWIN, 0), PRESSED), (down(ONE, 50), None), (up(ONE, 80), None), (up(LWIN, 120), NOT_ALONE)]),
            ("Win+Shift+S does not", true, vec![(down(LWIN, 0), PRESSED), (down(shift, 40), None), (down(S, 60), None), (up(S, 90), None), (up(shift, 100), None), (up(LWIN, 130), NOT_ALONE)]),
            ("a key let go between counts", true, vec![(down(LWIN, 0), PRESSED), (up(E, 50), None), (up(LWIN, 120), NOT_ALONE)]),
            ("both Win keys is a shortcut", true, vec![(down(LWIN, 0), PRESSED), (down(RWIN, 30), AGAIN), (up(RWIN, 60), NOT_ALONE), (up(LWIN, 120), NOT_ALONE)]),
            ("held for a second does not", true, vec![(down(LWIN, 0), PRESSED), (down(LWIN, 500), AGAIN), (down(LWIN, 980), AGAIN), (up(LWIN, 1000), NOT_ALONE)]),
            ("held just under a second does", true, vec![(down(LWIN, 0), PRESSED), (up(LWIN, 999), ALONE)]),
            ("the clock wrapping round makes no difference", true, vec![(down(LWIN, u32::MAX - 50), PRESSED), (up(LWIN, 60), ALONE)]),
            ("the mask, sent by Project Night Sky, is not a key between", true, vec![(down(LWIN, 0), PRESSED), ((MASK, false, true, 1), None), ((MASK, true, true, 1), None), (up(LWIN, 120), ALONE)]),
            ("a Win sent by a program is not heard", true, vec![((LWIN, false, true, 0), None), ((LWIN, true, true, 50), None)]),
            ("nor does a sent one end a real press", true, vec![(down(LWIN, 0), PRESSED), ((LWIN, true, true, 50), None), (up(LWIN, 90), ALONE)]),
            ("a Win up with no Win down before it", true, vec![(up(LWIN, 50), NOT_ALONE)]),
            ("a missed up: the next press is a new one", true, vec![(down(LWIN, 0), PRESSED), (down(E, 20), None), (down(LWIN, 5000), PRESSED), (up(LWIN, 5100), ALONE)]),
            ("switched off, nothing", false, vec![(down(LWIN, 0), None), (up(LWIN, 120), None)]),
            ("Win+S searches: its S taken down, repeating and up", true, vec![(down(LWIN, 0), PRESSED), (down(S, 50), SEARCHES), (down(S, 550), TAKEN), (down(S, 583), TAKEN), (up(S, 600), TAKEN), (up(LWIN, 650), NOT_ALONE)]),
            ("Win+S with the right Win key", true, vec![(down(RWIN, 0), PRESSED), (down(S, 40), SEARCHES), (up(S, 90), TAKEN), (up(RWIN, 120), NOT_ALONE)]),
            ("Win+S, Win let go before S", true, vec![(down(LWIN, 0), PRESSED), (down(S, 50), SEARCHES), (up(LWIN, 80), NOT_ALONE), (down(S, 600), TAKEN), (up(S, 640), TAKEN)]),
            ("Win+S after Win was held a while: still Win+S", true, vec![(down(LWIN, 0), PRESSED), (down(LWIN, 500), AGAIN), (down(LWIN, 1500), AGAIN), (down(S, 1520), SEARCHES), (up(S, 1560), TAKEN), (up(LWIN, 1600), NOT_ALONE)]),
            ("S after Win+S is typing again", true, vec![(down(LWIN, 0), PRESSED), (down(S, 50), SEARCHES), (up(S, 90), TAKEN), (up(LWIN, 120), NOT_ALONE), (down(S, 400), None), (up(S, 430), None)]),
            ("a taken S whose coming up was missed: S is typing again later", true, vec![(down(LWIN, 0), PRESSED), (down(S, 50), SEARCHES), (up(LWIN, 120), NOT_ALONE), (down(S, 3000), None), (up(S, 3040), None)]),
            ("S on its own is typing", true, vec![(down(S, 0), None), (up(S, 40), None)]),
            ("Win+E then S is Windows'", true, vec![(down(LWIN, 0), PRESSED), (down(E, 30), None), (up(E, 50), None), (down(S, 70), None), (up(S, 90), None), (up(LWIN, 120), NOT_ALONE)]),
            ("Win+S twice in one press: the second S is Windows'", true, vec![(down(LWIN, 0), PRESSED), (down(S, 50), SEARCHES), (up(S, 80), TAKEN), (down(S, 200), None), (up(S, 230), None), (up(LWIN, 260), NOT_ALONE)]),
            ("an S a program sent is not heard", true, vec![(down(LWIN, 0), PRESSED), ((S, false, true, 50), None), ((S, true, true, 60), None), (up(LWIN, 90), ALONE)]),
            ("switched off, Win+S is Windows'", false, vec![(down(LWIN, 0), None), (down(S, 50), None), (up(S, 80), None), (up(LWIN, 120), None)]),
        ];
        for (name, on, keys) in cases {
            let state = Mutex::new(WinAlone::new());
            for (i, ((vk, up, injected, time), want)) in keys.into_iter().enumerate() {
                assert_eq!(win_alone(&state, on, &raw(vk, injected, time), wparam(up), false), want, "{name}, key {i}");
            }
        }
        // Switching off forgets a press under way.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(win_alone(&state, false, &raw(E, false, 10), wparam(false), false), None);
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 50), wparam(true), false), NOT_ALONE, "the press from before it was off is gone");
        // A press that begins with Windows' Start in front closes it: it
        // says so to its end.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), true), Some(WinHeard::Pressed { closes: true }));
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 500), wparam(false), false), Some(WinHeard::Again { closes: true }));
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 560), wparam(true), false), Some(WinHeard::Released { alone: true, closes: true }));
        // Win+S in a press that began with Windows' Start in front says so.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), true), Some(WinHeard::Pressed { closes: true }));
        assert_eq!(win_alone(&state, true, &raw(S, false, 40), wparam(false), false), Some(WinHeard::Search { first: true, closes: true }));
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 90), wparam(true), false), Some(WinHeard::Released { alone: false, closes: true }));
    }

    /// Win+S is only Win+S with Win reading down and nothing else: Shift,
    /// Ctrl or Alt down from before Win went down make it Windows' (Win+Shift+S
    /// pressed Shift first), and a press whose Win coming up was missed (Win
    /// reads up) never takes an S.
    #[test]
    fn win_s_needs_win_down_and_nothing_else() {
        let s_down = |state: &Mutex<WinAlone>, at: u32, around: Around| win_alone_at(state, true, &raw(S, false, at), wparam(false), false, false, around);
        let win_only = Around { win: true, other: false };
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(s_down(&state, 40, Around { win: true, other: true }), None, "Shift (or Ctrl, Alt) held from before Win");
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 90), wparam(true), false), NOT_ALONE, "and the press is Windows' shortcut");
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(s_down(&state, 40, Around { win: false, other: false }), None, "Win reads up: its coming up was missed");
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(s_down(&state, 2500, win_only), None, "a press not heard from in 2 s is stale");
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(s_down(&state, 40, win_only), SEARCHES);
        // What the hook reads around a key: only for a real S going down.
        assert_eq!(around(&raw(S, false, 0), true), Around::default(), "S coming up");
        assert_eq!(around(&raw(E, false, 0), false), Around::default(), "another key");
        assert_eq!(around(&raw(S, true, 0), false), Around::default(), "an S a program sent");
    }

    /// What a hook does with Win+S: the S taken, Start told once, the
    /// spoiling mask sent unless Windows' Start was up as the press began.
    #[test]
    fn win_s_is_taken_and_told_once() {
        let first = win_does(WinHeard::Search { first: true, closes: false });
        assert!(first.take && first.search && first.spoil && !first.open && !first.mask_now && !first.mask_after, "{first:?}");
        let found_up = win_does(WinHeard::Search { first: true, closes: true });
        assert!(found_up.take && found_up.search && !found_up.spoil, "Windows closes its Start with a lone Win: {found_up:?}");
        let more = win_does(WinHeard::Search { first: false, closes: false });
        assert_eq!(more, WinDoes { take: true, ..WinDoes::default() }, "repeats and S coming up: taken, nothing told");
        for heard in [WinHeard::Pressed { closes: false }, WinHeard::Again { closes: false }, WinHeard::Released { alone: true, closes: false }, WinHeard::Lost { alone: true, closes: false }] {
            let does = win_does(heard);
            assert!(!does.take && !does.search && !does.spoil, "{heard:?}: a Win key always goes on");
        }
    }

    /// One hook takes Win+S's S, so the other never hears it; the mask the
    /// first sends with it ([`SPOIL`]) reaches both, and the other's press
    /// becomes a shortcut: its Win coming up opens nothing. Either hook may
    /// be first. An untagged mask, or a sent key with any other tag, spoils
    /// nothing (Project Night Sky's own masks as Win goes down and up).
    #[test]
    fn win_s_in_one_hook_makes_the_others_press_a_shortcut() {
        let spoiler = KBDLLHOOKSTRUCT { dwExtraInfo: SPOIL, ..raw(MASK, true, 40) };
        for taker in [0, 1] {
            let hooks = [Mutex::new(WinAlone::new()), Mutex::new(WinAlone::new())];
            for h in &hooks {
                assert_eq!(win_alone(h, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
            }
            // S reaches the hook first in the chain, which takes it.
            assert_eq!(win_alone(&hooks[taker], true, &raw(S, false, 40), wparam(false), false), SEARCHES);
            for up in [false, true] {
                for h in &hooks {
                    assert_eq!(win_alone(h, true, &spoiler, wparam(up), false), None, "the spoiling mask is heard, and means nothing more");
                }
            }
            assert_eq!(win_alone(&hooks[taker], true, &raw(S, false, 80), wparam(true), false), TAKEN);
            for h in &hooks {
                assert_eq!(win_alone(h, true, &raw(LWIN, false, 120), wparam(true), false), NOT_ALONE, "hook {taker} took S: neither opens Start on Win up");
            }
        }
        // Other sent keys spoil nothing.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        let tagged = KBDLLHOOKSTRUCT { dwExtraInfo: 7, ..raw(MASK, true, 20) };
        assert_eq!(win_alone(&state, true, &tagged, wparam(false), false), None);
        assert_eq!(win_alone(&state, true, &raw(MASK, true, 30), wparam(false), false), None);
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 90), wparam(true), false), ALONE);
    }

    /// Windows' Start came to the front: Project Night Sky replaces it only with no
    /// real Win key heard and no program's Win key sent in 2 s, not within
    /// 1.5 s of replacing it last, and not within 1.5 s of its guard's Esc.
    #[test]
    fn windows_start_is_replaced_only_when_no_press_was_heard() {
        assert_eq!(may_replace(None, None, None, None), Ok(()), "nothing heard ever: the hook was blind");
        assert_eq!(may_replace(Some(2000), Some(5000), Some(1500), Some(1500)), Ok(()), "all long enough ago");
        assert_eq!(may_replace(Some(500), None, None, None), Err(LeaveIt::Heard), "a press heard: its own guard sees to it");
        assert_eq!(may_replace(Some(1999), None, None, None), Err(LeaveIt::Heard));
        assert_eq!(may_replace(None, Some(100), None, None), Err(LeaveIt::Sent), "a program asked for it");
        assert_eq!(may_replace(None, None, None, Some(1000)), Err(LeaveIt::Closing), "Project Night Sky's guard is closing it");
        assert_eq!(may_replace(None, None, Some(1000), None), Err(LeaveIt::Recently), "never a loop");
        assert_eq!(may_replace(Some(10), Some(10), Some(10), Some(10)), Err(LeaveIt::Heard), "a heard press goes first");
    }

    /// The last press, for `nightsky status`: alone, a shortcut, Win+S, or
    /// lost (and a Win coming up after a lost press doesn't hide that).
    #[test]
    fn the_last_press_is_noted_for_status() {
        note_press(WinHeard::Released { alone: true, closes: false });
        assert_eq!(last_press().map(|(p, _)| (p.kind, p.lost)), Some((PressKind::Alone, false)));
        note_press(WinHeard::Released { alone: false, closes: false });
        assert_eq!(last_press().map(|(p, _)| (p.kind, p.lost)), Some((PressKind::Shortcut, false)));
        note_press(WinHeard::Search { first: true, closes: false });
        assert_eq!(last_press().map(|(p, _)| p.kind), Some(PressKind::Search));
        note_press(WinHeard::Search { first: false, closes: false });
        note_press(WinHeard::Pressed { closes: false });
        assert_eq!(last_press().map(|(p, _)| p.kind), Some(PressKind::Search), "only a press's end is noted");
        note_press(WinHeard::Lost { alone: true, closes: false });
        note_press(WinHeard::Released { alone: false, closes: false });
        assert_eq!(last_press().map(|(p, _)| (p.kind, p.lost)), Some((PressKind::Alone, true)), "the lost press's own Win up");
        assert!(last_press().is_some_and(|(_, ago)| ago < 1000));
        assert_eq!((PressKind::Alone.name(), PressKind::Shortcut.name(), PressKind::Search.name()), ("alone", "shortcut", "search"));
        assert_eq!((Guarded::EscSent.name(), Guarded::ShowsBehind.name()), ("esc_sent", "shows_behind"));
    }

    /// Windows as far as the Win key goes: which keys are down, what it was
    /// given, and whether its Start opens (Win coming up when the key just
    /// before it was that Win going down).
    #[derive(Default)]
    struct Windows {
        down: std::collections::BTreeSet<u16>,
        last: Option<(u16, bool)>,
        given: Vec<(u16, bool, bool)>,
        start_opened: usize,
        /// Its search opened: S going down with a Win key down and no
        /// Shift, Ctrl or Alt (Win+Shift+S is its snipping, not search).
        searched: usize,
    }

    impl Windows {
        fn take(&mut self, vk: u16, up: bool, injected: bool) {
            let win_down = self.down.iter().any(|&k| is_win(k));
            let other = [VK_SHIFT.0, VK_CONTROL.0, VK_MENU.0].iter().any(|k| self.down.contains(k));
            self.searched += usize::from(!up && vk == S && win_down && !other);
            if up {
                self.down.remove(&vk);
                self.start_opened += usize::from(is_win(vk) && self.last == Some((vk, false)));
            } else {
                self.down.insert(vk);
            }
            self.last = Some((vk, up));
            self.given.push((vk, up, injected));
        }
    }

    /// Where the masks land against the key a hook is hearing, as the live
    /// test found: one sent from inside the hook goes in before the key,
    /// unless the hook was late (past LowLevelHooksTimeout), when the key has
    /// gone on without it and the mask comes after; one sent once Windows has
    /// taken the key ([`mask_after`]) comes after it. `down_in_hook`: the
    /// mask for Win going down sent from inside the hook too, as abcaf25 did.
    #[derive(Clone, Copy, Default)]
    struct Order {
        late_up: bool,
        late_down: bool,
        down_in_hook: bool,
    }

    /// Runs real keys through hooks, each doing what [`win_does`] says, into
    /// Windows, the masks landing as `order` has them. Returns Windows, and
    /// the times the hooks told the app Start's key came at. The hooks are a
    /// chain: a key one takes (Win+S's S) the hooks after it never hear, and
    /// Windows never has; a key one sends from inside it (the spoiling mask)
    /// every hook hears.
    fn type_into(keys: &[(u16, bool, bool, u32)], hooks: usize, on: bool, order: Order) -> (Windows, Vec<u32>) {
        let states: Vec<_> = (0..hooks).map(|_| Mutex::new(WinAlone::new())).collect();
        let mut windows = Windows::default();
        let mut told = Vec::new();
        for &(vk, up, injected, time) in keys {
            let (mut before, mut after) = (Vec::new(), Vec::new());
            let late = if up { order.late_up } else { order.late_down };
            let mut taken = false;
            for state in &states {
                if taken {
                    break;
                }
                if let Some(heard) = win_alone(state, on, &raw(vk, injected, time), wparam(up), false) {
                    let does = win_does(heard);
                    if does.spoil {
                        let spoiler = KBDLLHOOKSTRUCT { dwExtraInfo: SPOIL, ..raw(MASK, true, time) };
                        for k in [(MASK, false), (MASK, true)] {
                            for other in &states {
                                assert_eq!(win_alone(other, on, &spoiler, wparam(k.1), false), None);
                            }
                            if late { after.push(k) } else { before.push(k) }
                        }
                    }
                    if does.take {
                        taken = true;
                        if does.search {
                            told.push(time);
                        }
                        continue;
                    }
                    let mut mask = |into_hook: bool| {
                        // The mask comes back through the hooks too, as sent keys.
                        for k in [(MASK, false), (MASK, true)] {
                            for other in &states {
                                assert_eq!(win_alone(other, on, &raw(k.0, true, time), wparam(k.1), false), None, "the mask means nothing to a hook");
                            }
                            if into_hook && !late { before.push(k) } else { after.push(k) }
                        }
                    };
                    if does.mask_now {
                        mask(true);
                    }
                    if does.mask_after {
                        mask(order.down_in_hook);
                    }
                    if does.open {
                        told.push(time);
                    }
                }
            }
            for (k, u) in before {
                windows.take(k, u, true);
            }
            if !taken {
                windows.take(vk, up, injected);
            }
            for (k, u) in after {
                windows.take(k, u, true);
            }
        }
        (windows, told)
    }

    /// The Win key is only heard, never held back or sent again; the mask as
    /// Win goes down is sent once Windows has it, and the one as Win comes up
    /// from inside the hook: Windows' Start stays shut, the hooks in time or
    /// late on either key. A model of Windows, not Windows: the live test
    /// is for real keys.
    #[test]
    fn win_goes_on_to_windows_as_typed_and_its_start_stays_shut_however_late_the_hook() {
        for (late_down, late_up) in [(false, false), (false, true), (true, false), (true, true)] {
            let order = Order { late_up, late_down, down_in_hook: false };
            for hooks in [1, 2] {
                let lone = [down(LWIN, 0), down(LWIN, 500), up(LWIN, 600)];
                let (windows, told) = type_into(&lone, hooks, true, order);
                let real: Vec<_> = windows.given.iter().filter(|k| !k.2).map(|k| (k.0, k.1)).collect();
                assert_eq!(real, vec![(LWIN, false), (LWIN, false), (LWIN, true)], "every real Win, as typed, and nothing else of Win's ({hooks} hooks)");
                assert!(windows.given.iter().all(|k| !k.2 || k.0 == MASK), "nothing sent but the mask");
                assert_eq!(windows.start_opened, 0, "Windows' Start stays shut (late down {late_down}, late up {late_up}, {hooks} hooks)");
                assert!(windows.down.is_empty(), "Win and the mask are up");
                assert_eq!(told, vec![600; hooks], "each hook tells, at the time of Win coming up");
                assert_eq!(windows.given.iter().filter(|k| k.0 == MASK).count(), 6 * hooks, "a mask as Win goes down, as it repeats and as it comes up");
                for shortcut in [&[down(LWIN, 0), down(E, 30), up(E, 60), up(LWIN, 90)][..], &[down(LWIN, 0), down(L, 30), up(LWIN, 60), up(L, 90)], &[down(LWIN, 0), down(ONE, 30), up(ONE, 60), up(LWIN, 90)]] {
                    let (windows, told) = type_into(shortcut, hooks, true, order);
                    let real: Vec<_> = windows.given.iter().filter(|k| !k.2).map(|k| (k.0, k.1)).collect();
                    assert_eq!(real, shortcut.iter().map(|k| (k.0, k.1)).collect::<Vec<_>>(), "Windows has the shortcut as typed");
                    assert!(told.is_empty() && windows.start_opened == 0 && windows.down.is_empty());
                }
            }
            // Win+S: Windows has Win as typed, never the S; neither its search
            // nor its Start opens; Start is told once, at the S, whichever
            // the number of hooks (the other's press made a shortcut).
            for hooks in [1, 2] {
                let keys = [down(LWIN, 0), down(S, 40), down(S, 540), up(S, 560), up(LWIN, 600)];
                let (windows, told) = type_into(&keys, hooks, true, order);
                let real: Vec<_> = windows.given.iter().filter(|k| !k.2).map(|k| (k.0, k.1)).collect();
                assert_eq!(real, vec![(LWIN, false), (LWIN, true)], "Win as typed, no S ({hooks} hooks, late down {late_down}, late up {late_up})");
                assert_eq!((windows.searched, windows.start_opened), (0, 0), "Windows' search and Start stay shut ({hooks} hooks)");
                assert_eq!(told, vec![40], "told once, at the S ({hooks} hooks)");
                assert!(windows.down.is_empty());
                // Win+Shift+S and Win+E stay Windows' own.
                let snip = [down(LWIN, 0), down(VK_SHIFT.0, 20), down(S, 40), up(S, 60), up(VK_SHIFT.0, 70), up(LWIN, 90)];
                let (windows, told) = type_into(&snip, hooks, true, order);
                assert_eq!(windows.given.iter().filter(|k| !k.2).count(), snip.len(), "Win+Shift+S as typed");
                assert!(told.is_empty() && windows.start_opened == 0 && windows.searched == 0);
            }
            // Switched off, Windows has the Win key to itself and opens its Start.
            let (windows, told) = type_into(&[down(LWIN, 0), up(LWIN, 100)], 1, false, order);
            assert_eq!((windows.start_opened, told.len(), windows.given.len()), (1, 0, 2), "the model can fail");
            let (windows, told) = type_into(&[down(LWIN, 0), down(S, 40), up(S, 60), up(LWIN, 100)], 1, false, order);
            assert_eq!((windows.searched, told.len()), (1, 0), "switched off, Win+S is Windows' search: the model can fail");
        }
        // Why the mask as Win goes down is sent from outside the hook: from
        // inside, it lands before Win (abcaf25), and a hook late on Win
        // coming up lets Win up through before its mask: Windows' Start
        // opens. What the live test found with the hook 1.1 s late.
        let lone = [down(LWIN, 0), up(LWIN, 100)];
        assert_eq!(type_into(&lone, 1, true, Order { late_up: true, late_down: false, down_in_hook: true }).0.start_opened, 1);
        assert_eq!(type_into(&lone, 1, true, Order { late_up: true, late_down: false, down_in_hook: false }).0.start_opened, 0);
    }

    /// Presses through one hook into Windows, with Windows' own Start and
    /// Project Night Sky's: what shows after. Windows' Start opens or closes on a lone
    /// Win (Win coming up just after it went down); Project Night Sky's opens or closes
    /// when the hook tells it, or only opens. The hook reads Windows' Start
    /// in front as a real Win goes down. `on`: the switch at a key's time.
    fn play(keys: &[(u16, bool, bool, u32)], on: impl Fn(u32) -> bool, order: Order, windows_up: bool, ours_up: bool) -> (bool, bool, Windows) {
        let state = Mutex::new(WinAlone::new());
        let mut windows = Windows::default();
        let (mut shown, mut ours) = (windows_up, ours_up);
        for &(vk, up, injected, time) in keys {
            let before_count = windows.start_opened;
            let (mut before, mut after) = (Vec::new(), Vec::new());
            let late = if up { order.late_up } else { order.late_down };
            let in_front = shown && !up && is_win(vk) && !injected;
            let mut taken = false;
            if let Some(heard) = win_alone(&state, on(time), &raw(vk, injected, time), wparam(up), in_front) {
                let does = win_does(heard);
                taken = does.take;
                if does.spoil {
                    if late { after.extend([(MASK, false), (MASK, true)]) } else { before.extend([(MASK, false), (MASK, true)]) }
                }
                if does.search {
                    ours = true;
                }
                if does.mask_now {
                    if late { after.extend([(MASK, false), (MASK, true)]) } else { before.extend([(MASK, false), (MASK, true)]) }
                }
                if does.mask_after {
                    after.extend([(MASK, false), (MASK, true)]);
                }
                if does.open {
                    ours = does.only_open || !ours;
                }
            }
            for (k, u) in before {
                windows.take(k, u, true);
            }
            if !taken {
                windows.take(vk, up, injected);
            }
            for (k, u) in after {
                windows.take(k, u, true);
            }
            if windows.start_opened != before_count {
                shown = !shown;
            }
        }
        (shown, ours, windows)
    }

    /// A press lost to Windows, three times: each time Windows has the whole
    /// press while the hook is held up past LowLevelHooksTimeout (its Start
    /// opens), and the hook hears Win going down late, its key already up.
    /// Project Night Sky's toggles as for any press, nothing is masked (too late), the
    /// Win coming up (if heard at all) tells nothing more, and the guard after
    /// the press closes Windows' Start. A lost repeat of a spoilt press (Win+E)
    /// tells nothing.
    #[test]
    fn a_press_lost_to_windows_is_recovered() {
        let state = Mutex::new(WinAlone::new());
        let (mut shown, mut ours) = (false, false);
        for n in 0..3u32 {
            let t = n * 2500;
            let mut windows = Windows::default();
            windows.take(LWIN, false, false);
            windows.take(LWIN, true, false);
            if windows.start_opened == 1 {
                shown = !shown;
            }
            assert!(shown, "press {n}: Windows had it, and its Start is up");
            // Heard late, with Windows' Start (just opened) in front.
            let heard = win_alone_at(&state, true, &raw(LWIN, false, t), wparam(false), true, true, Around::default()).expect("heard");
            assert_eq!(heard, WinHeard::Lost { alone: true, closes: false }, "press {n}");
            let does = win_does(heard);
            assert!(does.lost && does.open && !does.only_open && !does.mask_now && !does.mask_after, "press {n}: {does:?}");
            ours = does.only_open || !ours;
            let after = win_alone(&state, true, &raw(LWIN, false, t + 80), wparam(true), false).map(win_does);
            assert_eq!(after.map(|d| d.open), Some(false), "press {n}: Win up heard after tells nothing more");
            // The guard after the Win-driven toggle: Windows' Start in front, one Esc.
            shown = false;
            assert_eq!((shown, ours), (false, n % 2 == 0), "press {n}: as a normal press");
        }
        // Win+E, its Win repeating heard late with Win up: no Start.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(win_alone(&state, true, &raw(E, false, 40), wparam(false), false), None);
        assert_eq!(win_alone_at(&state, true, &raw(LWIN, false, 500), wparam(false), false, true, Around::default()), Some(WinHeard::Lost { alone: false, closes: false }));
        // A late Win down whose key is still held isn't lost: the mask still lands in time.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone_at(&state, true, &raw(LWIN, false, 0), wparam(false), false, false, Around::default()), PRESSED);
    }

    /// Win going down, its hook done late (past LOST_MS), Windows letting
    /// the key on without it. Win already up then: the press is told at once.
    /// Win still down then: told 1.2 s after if Win coming up was never
    /// heard and Win reads up; nothing if it was heard (told as usual then),
    /// or Win is still held. Never told twice, three presses running.
    #[test]
    fn a_press_whose_hook_returns_late_is_recovered_without_win_up() {
        let late = LOST_MS + 200;
        // Win up never heard: recovered 1.2 s after, three presses toggling.
        let state = Mutex::new(WinAlone::new());
        let mut ours = false;
        for n in 0..3u32 {
            let t = n * 3000;
            assert_eq!(win_alone(&state, true, &raw(LWIN, false, t), wparam(false), false), PRESSED);
            assert_eq!(late_down(&state, t, late, true), LateDown::Later, "press {n}: still held as the hook is done");
            let heard = recover_late(&state, t, false).expect("recovered");
            assert_eq!(heard, WinHeard::Lost { alone: true, closes: false });
            let does = win_does(heard);
            assert!(does.open && !does.only_open && does.lost);
            ours = !ours;
            assert_eq!(ours, n % 2 == 0, "press {n}: as a normal press");
            assert_eq!(recover_late(&state, t, false), None, "press {n}: once");
        }
        // Win already up as the hook is done: told then, and not again.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(late_down(&state, 0, late, false), LateDown::Now(WinHeard::Lost { alone: true, closes: false }));
        assert_eq!(recover_late(&state, 0, false), None, "the look after finds it told");
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 1300), wparam(true), false).map(|h| win_does(h).open), Some(false), "a late Win up tells nothing more");
        // Win up heard before the look: told as usual, and the look does nothing.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(late_down(&state, 0, late, true), LateDown::Later);
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 90), wparam(true), false), ALONE);
        assert_eq!(recover_late(&state, 0, false), None);
        // Still held at the look: left to Win coming up.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(recover_late(&state, 0, true), None);
        // Win+E between: told as nothing.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(win_alone(&state, true, &raw(E, false, 40), wparam(false), false), None);
        assert_eq!(recover_late(&state, 0, false).map(|h| win_does(h).open), Some(false));
        // In time: nothing to recover.
        let state = Mutex::new(WinAlone::new());
        assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), false), PRESSED);
        assert_eq!(late_down(&state, 0, 30, false), LateDown::InTime);
        // Project Night Sky's open, then a press lost to Windows: by the time the hook
        // got to Win going down, Windows had put its own Start in front for
        // it. The press still toggles (Project Night Sky's closes), and the guard after
        // closes Windows': neither shows.
        for key_down in [false, true] {
            let state = Mutex::new(WinAlone::new());
            let (mut ours, mut shown) = (true, false);
            // Windows has the whole press: its Start opens.
            shown = !shown;
            assert_eq!(win_alone(&state, true, &raw(LWIN, false, 0), wparam(false), shown), Some(WinHeard::Pressed { closes: true }), "read late, Windows' Start in front");
            let heard = match late_down(&state, 0, late, key_down) {
                LateDown::Now(heard) => heard,
                LateDown::Later => recover_late(&state, 0, false).expect("recovered after"),
                LateDown::InTime => panic!("lost"),
            };
            let does = win_does(heard);
            assert!(does.open && !does.only_open, "toggles as a normal press: {does:?}");
            ours = does.only_open || !ours;
            // The guard after the Win-driven toggle closes Windows' Start.
            shown = false;
            assert_eq!((shown, ours), (false, false), "Project Night Sky's closed, Windows' closed (Win {} as the hook was done)", if key_down { "still down" } else { "up" });
        }
    }

    /// A lone Win press at `at`, held `hold` ms.
    fn tap(at: u32, hold: u32) -> [(u16, bool, bool, u32); 2] {
        [down(LWIN, at), up(LWIN, at + hold)]
    }

    /// Every press a user makes with the switch on leaves one Start at most,
    /// the hook in time or late on either key: the second and third presses
    /// with Project Night Sky's open, a quick double press, a held Win, Win+E, Win and a
    /// number, Windows' Start already up (alone, and with Project Night Sky's up too),
    /// and the switch going off mid-press.
    #[test]
    fn every_press_leaves_one_start_at_most() {
        let on = |_| true;
        for (late_down, late_up) in [(false, false), (false, true), (true, false), (true, true)] {
            let order = Order { late_up, late_down, down_in_hook: false };
            let case = |name: &str, keys: &[(u16, bool, bool, u32)], windows_up: bool, ours_up: bool, want: (bool, bool)| {
                let (shown, ours, windows) = play(keys, on, order, windows_up, ours_up);
                assert_eq!((shown, ours), want, "{name} (late down {late_down}, late up {late_up}): Windows' Start, Project Night Sky's");
                assert!(windows.down.is_empty(), "{name}: no key left down");
                assert_eq!(windows.searched, 0, "{name}: Windows' search stays shut");
            };
            let mut keys = tap(0, 90).to_vec();
            case("the first press opens Project Night Sky's", &keys, false, false, (false, true));
            keys.extend(tap(600, 90));
            case("the second closes it", &keys, false, false, (false, false));
            keys.extend(tap(1200, 90));
            case("the third opens it again", &keys, false, false, (false, true));
            case("a quick double press: open, then closed", &[down(LWIN, 0), up(LWIN, 60), down(LWIN, 150), up(LWIN, 210)], false, false, (false, false));
            case("held over a second: neither", &[down(LWIN, 0), down(LWIN, 500), down(LWIN, 533), down(LWIN, 1100), up(LWIN, 1200)], false, false, (false, false));
            case("held with Project Night Sky's open: it stays", &[down(LWIN, 0), down(LWIN, 500), up(LWIN, 1200)], false, true, (false, true));
            case("Win+E: neither", &[down(LWIN, 0), down(E, 40), up(E, 70), up(LWIN, 100)], false, false, (false, false));
            case("Win and a number: neither", &[down(LWIN, 0), down(ONE, 40), up(ONE, 70), up(LWIN, 100)], false, false, (false, false));
            case("Windows' Start up: the press closes it and opens Project Night Sky's", &tap(0, 90), true, false, (false, true));
            case("both up: the press leaves Project Night Sky's", &tap(0, 90), true, true, (false, true));
            case("Windows' Start up, held: Windows closes its own, Project Night Sky's stays shut", &[down(LWIN, 0), down(LWIN, 500), up(LWIN, 1200)], true, false, (false, false));
            let win_s = [down(LWIN, 0), down(S, 40), up(S, 70), up(LWIN, 100)];
            case("Win+S opens Project Night Sky's", &win_s, false, false, (false, true));
            case("Win+S with Project Night Sky's open: it stays", &win_s, false, true, (false, true));
            case("Win+S with Windows' Start up: Windows closes its own, Project Night Sky's opens", &win_s, true, false, (false, true));
            case("Win+S, then Win alone closes Project Night Sky's", &[down(LWIN, 0), down(S, 40), up(S, 70), up(LWIN, 100), down(LWIN, 700), up(LWIN, 780)], false, false, (false, false));
            case("Win+Shift+S: neither", &[down(LWIN, 0), down(VK_SHIFT.0, 20), down(S, 40), up(S, 60), up(VK_SHIFT.0, 70), up(LWIN, 90)], false, false, (false, false));
            // Switched off as the press is under way: Project Night Sky's is left as it
            // was; the mask as Win went down came after it, so Windows' Start
            // stays shut too.
            for ours_up in [false, true] {
                let (shown, ours, windows) = play(&tap(0, 90), |t| t < 50, order, false, ours_up);
                assert_eq!((shown, ours), (false, ours_up), "switched off mid-press (late down {late_down}, late up {late_up})");
                assert!(windows.down.is_empty());
            }
        }
    }

    /// The live proof, run by hand after warning the user (it presses the Win
    /// key, tagged, into the real desktop, for about 40 seconds; Windows'
    /// Start may flash, and the guard may send it one Esc):
    /// `cargo test -p nightsky-win --release -- --ignored live_win_key_leaves_one_start --nocapture --test-threads=1`.
    ///
    /// The real hook (`watch`, set through `set_win`) with its test switch on:
    /// keys this test sends tagged count as typed (Project Night Sky's installed hooks
    /// never count a sent key). A stand-in for Project Night Sky's Start takes the front
    /// as `start()` does, opens or closes on [`START_MESSAGE`], and runs the
    /// app's own guard ([`guard_windows_start`]) 150 and 500 ms after each.
    ///
    /// Steps, each printed, each checked: 1, 2 and 3 presses 600 ms apart; a
    /// double press 150 ms apart; Windows' Start opened first (Ctrl+Esc, not
    /// tagged, so the hook doesn't hear it), then Win. Win+S (tagged): from
    /// closed, with the stand-in open, and then Win alone. The blind hook:
    /// with the app's watch on Windows' Start coming to the front (a WinEvent
    /// hook, as the app's, calling [`replace_unheard`]), Windows' Start
    /// opened with Ctrl+Esc, untagged, which the hook doesn't count as a Win
    /// press: one Esc closes it and the stand-in opens; and opened with a
    /// Win press a program sent (untagged): left open, as it was asked for.
    /// Then three presses with the hook sitting 1.1 s (past
    /// LowLevelHooksTimeout, 1 s here) on each Win coming up, with 02d291d's
    /// logic (reported, not asserted) and with today's; and with today's, on
    /// each Win going down.
    ///
    /// It leaves the desktop as it found it: Windows' Start closed (through
    /// the same guard), no key down.
    #[test]
    #[ignore = "live: presses the Win key (tagged) into the real desktop for about 55 seconds; run by hand after warning the user"]
    fn live_win_key_leaves_one_start() {
        use std::sync::atomic::{AtomicBool, AtomicIsize};
        use std::time::{Duration, Instant};

        use windows::Win32::Graphics::Gdi::HBRUSH;
        use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
        use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, KillTimer, PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SetTimer, ShowWindow, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        };

        use super::testing::{HOLD_DOWN_MS, HOLD_UP_MS, OLD, TAG, TAGGED_REAL, send};

        /// The stand-in is open; the guard's own note that Windows' Start showed.
        static OURS: AtomicBool = AtomicBool::new(false);
        static SEEN: Mutex<bool> = Mutex::new(false);
        /// What the guard did, for the step's line.
        static GUARDED: Mutex<Vec<Guarded>> = Mutex::new(Vec::new());
        /// The app's watch on Windows' Start coming to the front is on; the
        /// stand-in; what the watch decided, for the step's line.
        static WATCHING: AtomicBool = AtomicBool::new(false);
        static STAND_IN: AtomicIsize = AtomicIsize::new(0);
        static REPLACED: Mutex<Vec<Result<Guarded, LeaveIt>>> = Mutex::new(Vec::new());
        /// Windows' Start came unheard, not yet in front: looked at again.
        static PENDING: AtomicBool = AtomicBool::new(false);
        /// As the app's `on_win_event` and `windows_start_came`: Windows'
        /// Start took the front; replaced unheard, Project Night Sky's opens (only
        /// opens); not yet in front, looked at again 150 and 500 ms after.
        unsafe extern "system" fn came(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, _object: i32, _child: i32, _thread: u32, _time: u32) {
            if !WATCHING.load(Ordering::Relaxed) || !is_windows_start(hwnd.0 as isize) {
                return;
            }
            let did = replace_unheard();
            let stand_in = HWND(STAND_IN.load(Ordering::Relaxed) as *mut _);
            match did {
                // SAFETY: posts to our own window.
                Ok(Guarded::EscSent) => unsafe {
                    let _ = PostMessageW(Some(stand_in), START_MESSAGE, WPARAM(OPEN_ONLY), LPARAM(0));
                },
                // SAFETY: timers on our own window.
                Ok(_) => unsafe {
                    PENDING.store(true, Ordering::Relaxed);
                    SetTimer(Some(stand_in), 4, 150, None);
                    SetTimer(Some(stand_in), 5, 500, None);
                },
                Err(_) => {}
            }
            REPLACED.lock().unwrap().push(did);
        }
        unsafe extern "system" fn stand_in(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            if message == START_MESSAGE {
                let open = wparam.0 & OPEN_ONLY != 0 || !OURS.load(Ordering::Relaxed);
                if open {
                    // As `start()` does: Alt round a key nothing uses, then the front.
                    send(&[(VK_MENU.0, false), (0xE8, false), (0xE8, true), (VK_MENU.0, true)], 0);
                    // SAFETY: our own window.
                    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
                    crate::focus::bring_forward(hwnd.0 as isize);
                } else {
                    // SAFETY: our own window.
                    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                }
                OURS.store(open, Ordering::Relaxed);
                *SEEN.lock().unwrap() = false;
                // The app's guard, as the app sets it.
                // SAFETY: timers on our own window.
                unsafe {
                    SetTimer(Some(hwnd), 1, 150, None);
                    SetTimer(Some(hwnd), 2, 500, None);
                }
                return LRESULT(0);
            }
            if message == WM_TIMER && (wparam.0 == 4 || wparam.0 == 5) {
                // SAFETY: our own timer.
                let _ = unsafe { KillTimer(Some(hwnd), wparam.0) };
                if PENDING.load(Ordering::Relaxed) {
                    let did = guard_windows_start(None, &mut false);
                    REPLACED.lock().unwrap().push(Ok(did));
                    if did == Guarded::EscSent || wparam.0 == 5 {
                        PENDING.store(false, Ordering::Relaxed);
                    }
                    if did == Guarded::EscSent {
                        // SAFETY: posts to our own window.
                        let _ = unsafe { PostMessageW(Some(hwnd), START_MESSAGE, WPARAM(OPEN_ONLY), LPARAM(0)) };
                    }
                }
                return LRESULT(0);
            }
            if message == WM_TIMER && (wparam.0 == 1 || wparam.0 == 2 || wparam.0 == 3) {
                // SAFETY: our own timer.
                let _ = unsafe { KillTimer(Some(hwnd), wparam.0) };
                let ours = OURS.load(Ordering::Relaxed).then_some(hwnd.0 as isize);
                let did = guard_windows_start(ours, &mut SEEN.lock().unwrap());
                if did != Guarded::Clear {
                    GUARDED.lock().unwrap().push(did);
                }
                if matches!(did, Guarded::EscSent | Guarded::ShowsBehind) && wparam.0 == 2 {
                    // SAFETY: our own window.
                    unsafe { SetTimer(Some(hwnd), 3, 300, None) };
                }
                return LRESULT(0);
            }
            // SAFETY: the default for everything else.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }

        // SAFETY: a window class and a window of this test's own.
        let hwnd = unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(stand_in), lpszClassName: w!("NightSky-start-stand-in"), hbrBackground: HBRUSH(16 as *mut _), ..Default::default() };
            RegisterClassW(&class);
            CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("NightSky-start-stand-in"), w!("Night Sky Start stand-in"), WS_POPUP, 200, 200, 480, 320, None, None, None, None).expect("the stand-in")
        };
        // Its message loop, beating as the app's does, for `ms`.
        let pump = |ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                let mut msg = MSG::default();
                // SAFETY: this thread's own messages.
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    // SAFETY: as above.
                    unsafe { DispatchMessageW(&msg) };
                }
                pump_beat();
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // A tagged Win press, held `hold` ms.
        let press = |hold: u64| {
            send(&[(VK_LWIN.0, false)], TAG);
            pump(hold);
            send(&[(VK_LWIN.0, true)], TAG);
        };
        // A tagged Win+S: S down 40 ms after Win, up 30 ms later, Win up 30 ms after.
        let press_s = || {
            send(&[(VK_LWIN.0, false)], TAG);
            pump(40);
            send(&[(S, false)], TAG);
            pump(30);
            send(&[(S, true)], TAG);
            pump(30);
            send(&[(VK_LWIN.0, true)], TAG);
        };
        // Both Starts as they are now.
        let state = || (windows_start_showing(), OURS.load(Ordering::Relaxed));
        // Project Night Sky's (the stand-in) shut, and Windows' through the guard.
        let shut = |pump: &dyn Fn(u64)| {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            OURS.store(false, Ordering::Relaxed);
            for _ in 0..3 {
                if !windows_start_showing() {
                    break;
                }
                let did = guard_windows_start(None, &mut false);
                println!("  cleaning up: the guard {did:?}");
                pump(400);
            }
            pump(200);
        };

        STAND_IN.store(hwnd.0 as isize, Ordering::Relaxed);
        // SAFETY: a WinEvent hook of this test's own, run by its message loop.
        let watch = unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(came), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        TAGGED_REAL.store(true, Ordering::Relaxed);
        set_win(true, hwnd.0 as isize);
        pump(300);
        clear_timeline();
        let mut failures = Vec::new();
        let step = |name: &str, (windows, ours): (bool, bool), want_ours: bool, checked: bool, failures: &mut Vec<String>| {
            let ok = !windows && ours == want_ours;
            let guarded = std::mem::take(&mut *GUARDED.lock().unwrap());
            let replaced = std::mem::take(&mut *REPLACED.lock().unwrap());
            if !replaced.is_empty() {
                println!("    Windows' Start came to the front: {replaced:?}");
            }
            // What the hook heard for it: each Win key's lateness as the hook
            // was called and as it was done, and what the recovery decided.
            for note in win_timeline() {
                println!("    {note}");
            }
            clear_timeline();
            println!(
                "{name}: Windows' Start {}, Project Night Sky's {} (wanted Project Night Sky's {}){}{}",
                if windows { "SHOWS" } else { "cloaked" },
                if ours { "open" } else { "closed" },
                if want_ours { "open" } else { "closed" },
                if guarded.is_empty() { String::new() } else { format!("; the guard: {guarded:?}") },
                if ok { "" } else if checked { "  <- WRONG" } else { "  <- as feared" }
            );
            if checked && !ok {
                failures.push(name.to_string());
            }
        };
        shut(&pump);
        // 1, 2 and 3 presses, 600 ms apart.
        for (n, want) in [(1, true), (2, false), (3, true)] {
            press(80);
            pump(900);
            step(&format!("press {n} of 3"), state(), want, true, &mut failures);
        }
        shut(&pump);
        // A double press, 150 ms apart.
        press(40);
        pump(110);
        press(40);
        pump(900);
        step("a double press 150 ms apart", state(), false, true, &mut failures);
        shut(&pump);
        // Windows' Start up first.
        send(&[(VK_CONTROL.0, false), (VK_ESCAPE.0, false), (VK_ESCAPE.0, true), (VK_CONTROL.0, true)], 0);
        pump(900);
        if windows_start_showing() {
            println!("Windows' Start is up (Ctrl+Esc); in front: {}", windows_start_in_front());
            press(80);
            pump(1000);
            step("Win with Windows' Start up", state(), true, true, &mut failures);
        } else {
            println!("Windows' Start didn't come up for Ctrl+Esc: that step wasn't run");
        }
        shut(&pump);
        // Win+S: Project Night Sky's opens ready to search, and Windows' search stays shut.
        press_s();
        pump(900);
        step("Win+S from closed", state(), true, true, &mut failures);
        press_s();
        pump(900);
        step("Win+S with Project Night Sky's open: it stays", state(), true, true, &mut failures);
        press(80);
        pump(900);
        step("then Win alone closes it", state(), false, true, &mut failures);
        shut(&pump);
        // The blind hook: Windows' Start opened with no Win press heard.
        WATCHING.store(true, Ordering::Relaxed);
        // No Win key for 2 s, and no Esc from the guard for 1.5 s.
        pump(2300);
        send(&[(VK_CONTROL.0, false), (VK_ESCAPE.0, false), (VK_ESCAPE.0, true), (VK_CONTROL.0, true)], 0);
        pump(1200);
        step("blind: Windows' Start opened unheard (Ctrl+Esc) is closed, Project Night Sky's opens", state(), true, true, &mut failures);
        shut(&pump);
        pump(2300);
        send(&[(VK_LWIN.0, false), (VK_LWIN.0, true)], 0);
        pump(1200);
        // Here Windows' Start is wanted showing: its own check, not `step`.
        let (windows, ours) = state();
        let replaced = std::mem::take(&mut *REPLACED.lock().unwrap());
        let ok = windows && !ours && replaced.contains(&Err(LeaveIt::Sent));
        clear_timeline();
        println!(
            "blind: a Win press a program sent is left to Windows: Windows' Start {}, Project Night Sky's {} (wanted Windows' showing, Project Night Sky's closed); the watch: {replaced:?}{}",
            if windows { "SHOWS" } else { "cloaked" },
            if ours { "open" } else { "closed" },
            if ok { "" } else { "  <- WRONG" }
        );
        if !ok {
            failures.push("blind: a Win press a program sent".into());
        }
        WATCHING.store(false, Ordering::Relaxed);
        shut(&pump);
        // The experiment: the hook 1.1 s late on each Win coming up, then going down.
        for (name, old, up_late, down_late) in [("02d291d's logic, hook 1.1 s late on Win up", true, 1100, 0), ("today's logic, hook 1.1 s late on Win up", false, 1100, 0), ("today's logic, hook 1.1 s late on Win down", false, 0, 1100)] {
            OLD.store(old, Ordering::Relaxed);
            HOLD_UP_MS.store(up_late, Ordering::Relaxed);
            HOLD_DOWN_MS.store(down_late, Ordering::Relaxed);
            for (n, want) in [(1, true), (2, false), (3, true)] {
                press(80);
                pump(2400);
                // Windows may have dropped a hook it found slow.
                rearm();
                pump(100);
                step(&format!("{name}, press {n} of 3"), state(), want, !old, &mut failures);
            }
            HOLD_UP_MS.store(0, Ordering::Relaxed);
            HOLD_DOWN_MS.store(0, Ordering::Relaxed);
            OLD.store(false, Ordering::Relaxed);
            shut(&pump);
        }
        // As it was found.
        TAGGED_REAL.store(false, Ordering::Relaxed);
        set_win(false, hwnd.0 as isize);
        shut(&pump);
        for vk in [VK_LWIN.0, VK_RWIN.0, VK_CONTROL.0, VK_ESCAPE.0, VK_MENU.0, S, 0xE8] {
            if held(vk) {
                send(&[(vk, true)], 0);
                println!("let go of {vk:#x}");
            }
        }
        pump(200);
        let left = (windows_start_showing(), [VK_LWIN.0, VK_RWIN.0, VK_CONTROL.0, VK_MENU.0].iter().any(|&vk| held(vk)));
        println!("left: Windows' Start {}, a key down: {}", if left.0 { "SHOWS" } else { "cloaked" }, left.1);
        // SAFETY: our own window and WinEvent hook.
        unsafe {
            let _ = UnhookWinEvent(watch);
            let _ = DestroyWindow(hwnd);
        }
        assert!(!left.0 && !left.1, "the desktop as it was found");
        assert!(failures.is_empty(), "wrong: {failures:?}");
    }

    #[test]
    fn only_the_three_volume_keys_count() {
        assert_eq!(volume_press(VK_VOLUME_UP), Some(VOLUME_UP));
        assert_eq!(volume_press(VK_VOLUME_DOWN), Some(VOLUME_DOWN));
        assert_eq!(volume_press(VK_VOLUME_MUTE), Some(VOLUME_MUTE));
        assert_eq!(volume_press(VK_TAB.0), None);
    }
}
