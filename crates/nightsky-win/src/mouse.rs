//! The mouse buttons someone mapped. The hook decides only whether Windows sees
//! an event, and passes everything else straight on: a slow hook would slow the
//! pointer on the whole PC. It runs only while a button is mapped, stands aside for
//! games, and sees nothing with an administrator's window in front.
//!
//! A mapped button is held back rather than lost: a tap goes out again as a normal
//! click, marked so the hook lets it through ([`replay`]).

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, MSG, MSLLHOOKSTRUCT, PostMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_MOUSE_LL, WM_APP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::alt_tab;

/// A button that can be mapped. The left one never can, and the right one opens
/// every menu there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Middle,
    Back,
    Forward,
}

impl Button {
    const ALL: [Self; 3] = [Self::Middle, Self::Back, Self::Forward];

    /// From its name in `nightsky.toml`.
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "mouse3" => Some(Self::Middle),
            "mouse4" => Some(Self::Back),
            "mouse5" => Some(Self::Forward),
            _ => None,
        }
    }

    fn bit(self) -> u32 {
        match self {
            Self::Middle => 1,
            Self::Back => 2,
            Self::Forward => 4,
        }
    }

    fn from_bit(bit: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.bit() == bit)
    }
}

/// What the hook tells the app about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Down(Button),
    Up(Button),
    /// The mouse wheel, 120 a notch, up positive.
    Scroll(i32),
    /// The left button, while something open has the mouse.
    Left,
    /// The right button, the same.
    Right,
}

impl Event {
    fn pack(self) -> (usize, isize) {
        match self {
            Self::Down(button) => (0, button.bit() as isize),
            Self::Up(button) => (1, button.bit() as isize),
            Self::Scroll(far) => (2, far as isize),
            Self::Left => (3, 0),
            Self::Right => (4, 0),
        }
    }

    /// From the message the app got.
    pub fn read(wparam: usize, lparam: isize) -> Option<Self> {
        match wparam {
            0 => Button::from_bit(lparam as u32).map(Self::Down),
            1 => Button::from_bit(lparam as u32).map(Self::Up),
            2 => Some(Self::Scroll(lparam as i32)),
            3 => Some(Self::Left),
            4 => Some(Self::Right),
            _ => None,
        }
    }
}

/// What the mouse did, as far as the hook cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    ButtonDown(Button),
    ButtonUp(Button),
    Scroll(i32),
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
    Other,
}

/// What the hook knows when an event comes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct State {
    /// The mapped buttons.
    watched: u32,
    /// The buttons held back and not yet let go.
    held: u32,
    /// Something open wants the clicks and the scrolling.
    capture: bool,
    /// A game is in front, or the app has stopped answering.
    aside: bool,
}

/// What to do with an event: whether Windows sees it, and what the app hears.
/// Only this decides, so it can be tested without a mouse.
fn decide(seen: Seen, state: &mut State) -> (bool, Option<Event>) {
    if state.aside {
        // A button already held back still has to come up, or it'd stay held.
        if let Seen::ButtonUp(button) = seen {
            if state.held & button.bit() != 0 {
                state.held &= !button.bit();
                return (false, Some(Event::Up(button)));
            }
        }
        return (true, None);
    }
    match seen {
        Seen::ButtonDown(button) if state.watched & button.bit() != 0 => {
            state.held |= button.bit();
            (false, Some(Event::Down(button)))
        }
        Seen::ButtonUp(button) if state.held & button.bit() != 0 => {
            state.held &= !button.bit();
            (false, Some(Event::Up(button)))
        }
        Seen::Scroll(far) if state.held != 0 || state.capture => (false, Some(Event::Scroll(far))),
        Seen::LeftDown if state.capture => (false, Some(Event::Left)),
        Seen::RightDown if state.capture => (false, Some(Event::Right)),
        Seen::LeftUp | Seen::RightUp if state.capture => (false, None),
        _ => (true, None),
    }
}

/// Marks a click this module sent itself. Spells CHKR.
pub(crate) const OURS: usize = 0x4348_4B52;
/// Asks the hook's thread to set the hook again.
const REARM: u32 = WM_APP + 22;

static WATCHED: AtomicU32 = AtomicU32::new(0);
static HELD: AtomicU32 = AtomicU32::new(0);
static CAPTURE: AtomicBool = AtomicBool::new(false);
static ASIDE: AtomicBool = AtomicBool::new(false);
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);

fn seen(message: u32, details: &MSLLHOOKSTRUCT) -> Seen {
    let high = (details.mouseData >> 16) as u16;
    let side = if high == 1 { Button::Back } else { Button::Forward };
    match message {
        WM_MBUTTONDOWN => Seen::ButtonDown(Button::Middle),
        WM_MBUTTONUP => Seen::ButtonUp(Button::Middle),
        WM_XBUTTONDOWN => Seen::ButtonDown(side),
        WM_XBUTTONUP => Seen::ButtonUp(side),
        WM_MOUSEWHEEL => Seen::Scroll(i32::from(high as i16)),
        WM_LBUTTONDOWN => Seen::LeftDown,
        WM_LBUTTONUP => Seen::LeftUp,
        WM_RBUTTONDOWN => Seen::RightDown,
        WM_RBUTTONUP => Seen::RightUp,
        _ => Seen::Other,
    }
}

unsafe extern "system" fn watch(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `lparam` points at the event's details.
        let details = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let what = seen(wparam.0 as u32, details);
        if what != Seen::Other && details.dwExtraInfo != OURS {
            let mut state = State {
                watched: WATCHED.load(Ordering::Relaxed),
                held: HELD.load(Ordering::Relaxed),
                capture: CAPTURE.load(Ordering::Relaxed),
                aside: ASIDE.load(Ordering::Relaxed) || alt_tab::app_stalled(),
            };
            let (pass, event) = decide(what, &mut state);
            HELD.store(state.held, Ordering::Relaxed);
            if let Some(event) = event {
                let (what, how) = event.pack();
                let window = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
                // SAFETY: posting to the app's window; a stale handle only fails.
                let _ = unsafe { PostMessageW(Some(window), MESSAGE.load(Ordering::Relaxed), WPARAM(what), LPARAM(how)) };
            }
            if !pass {
                return LRESULT(1);
            }
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Watches these buttons, telling `window` with `message`. None stops the hook.
pub fn watch_buttons(buttons: &[Button], window: isize, message: u32) {
    TARGET.store(window, Ordering::Relaxed);
    MESSAGE.store(message, Ordering::Relaxed);
    WATCHED.store(buttons.iter().fold(0, |bits, b| bits | b.bit()), Ordering::Relaxed);
    let running = THREAD.load(Ordering::Acquire);
    if buttons.is_empty() {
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
    let (ready, started) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("nightsky-mouse".into()).spawn(move || {
        // SAFETY: the hook lives and ends on this thread, whose message loop runs it.
        unsafe {
            THREAD.store(GetCurrentThreadId(), Ordering::Release);
            let module = GetModuleHandleW(None).ok();
            let Ok(mut hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(watch), module.map(Into::into), 0) else {
                THREAD.store(0, Ordering::Release);
                let _ = ready.send(());
                return;
            };
            let _ = ready.send(());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == REARM {
                    // The new one first: there's never a moment without a hook.
                    if let Ok(fresh) = SetWindowsHookExW(WH_MOUSE_LL, Some(watch), module.map(Into::into), 0) {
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
        let _ = started.recv();
    }
}

/// Windows can drop a hook after a sleep, or one it thinks was too slow.
pub fn rearm() {
    let running = THREAD.load(Ordering::Acquire);
    if running != 0 {
        // SAFETY: a message to the hook's thread.
        let _ = unsafe { PostThreadMessageW(running, REARM, WPARAM(0), LPARAM(0)) };
    }
}

/// Something open wants the scrolling and the clicks, wherever the pointer is.
pub fn capture(on: bool) {
    CAPTURE.store(on, Ordering::Relaxed);
}

/// A game is in front: no input is held back or sent.
pub fn stand_aside(on: bool) {
    ASIDE.store(on, Ordering::Relaxed);
}

/// A button is down now, as far as the hook knows.
pub fn holding() -> bool {
    HELD.load(Ordering::Relaxed) != 0
}

fn send(flags: MOUSE_EVENT_FLAGS, data: u32) {
    let mouse = MOUSEINPUT { mouseData: data, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() };
    let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: mouse } };
    // SAFETY: one input, correctly sized.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

/// A click held back by Win+drag, as it was meant.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn click(right: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // Sent by the button itself; heard by what it does.
    // SAFETY: a plain query.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (down, up) = if right != swapped { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
    send(down, 0);
    send(up, 0);
}

/// The tap that was held back, as the click it was meant to be.
pub fn replay(button: Button) {
    match button {
        Button::Middle => {
            send(MOUSEEVENTF_MIDDLEDOWN, 0);
            send(MOUSEEVENTF_MIDDLEUP, 0);
        }
        Button::Back | Button::Forward => {
            let which = if button == Button::Back { 1 } else { 2 };
            send(MOUSEEVENTF_XDOWN, which);
            send(MOUSEEVENTF_XUP, which);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watching() -> State {
        State { watched: Button::Back.bit(), ..Default::default() }
    }

    #[test]
    fn a_mapped_button_is_held_back_and_the_app_hears_it() {
        let mut state = watching();
        assert_eq!(decide(Seen::ButtonDown(Button::Back), &mut state), (false, Some(Event::Down(Button::Back))));
        assert_eq!(state.held, Button::Back.bit());
        assert_eq!(decide(Seen::ButtonUp(Button::Back), &mut state), (false, Some(Event::Up(Button::Back))));
        assert_eq!(state.held, 0);
    }

    #[test]
    fn everything_else_passes_untouched() {
        let mut state = watching();
        for seen in [Seen::ButtonDown(Button::Forward), Seen::ButtonUp(Button::Forward), Seen::ButtonDown(Button::Middle), Seen::Scroll(120), Seen::LeftDown, Seen::LeftUp, Seen::RightDown, Seen::RightUp, Seen::Other] {
            assert_eq!(decide(seen, &mut state), (true, None), "{seen:?}");
        }
    }

    #[test]
    fn the_left_and_right_buttons_can_only_be_had_while_something_asks() {
        let mut state = State { capture: true, ..watching() };
        assert_eq!(decide(Seen::LeftDown, &mut state), (false, Some(Event::Left)));
        assert_eq!(decide(Seen::LeftUp, &mut state), (false, None));
        assert_eq!(decide(Seen::RightDown, &mut state), (false, Some(Event::Right)));
        assert_eq!(decide(Seen::RightUp, &mut state), (false, None));
    }

    #[test]
    fn scrolling_is_taken_only_with_a_button_held_or_something_open() {
        let mut state = watching();
        assert_eq!(decide(Seen::Scroll(120), &mut state), (true, None));
        decide(Seen::ButtonDown(Button::Back), &mut state);
        assert_eq!(decide(Seen::Scroll(-120), &mut state), (false, Some(Event::Scroll(-120))));
        decide(Seen::ButtonUp(Button::Back), &mut state);
        assert_eq!(decide(Seen::Scroll(120), &mut state), (true, None));
    }

    #[test]
    fn with_a_game_in_front_nothing_is_touched_but_a_held_button_still_comes_up() {
        let mut state = watching();
        decide(Seen::ButtonDown(Button::Back), &mut state);
        state.aside = true;
        // The game gets what happens now.
        assert_eq!(decide(Seen::Scroll(120), &mut state), (true, None));
        assert_eq!(decide(Seen::ButtonDown(Button::Forward), &mut state), (true, None));
        // The one held back from before isn't left stuck.
        assert_eq!(decide(Seen::ButtonUp(Button::Back), &mut state), (false, Some(Event::Up(Button::Back))));
        assert_eq!(decide(Seen::ButtonDown(Button::Back), &mut state), (true, None));
        assert_eq!(decide(Seen::ButtonUp(Button::Back), &mut state), (true, None));
    }

    #[test]
    fn a_button_mapped_after_it_went_down_comes_up_for_whoever_saw_it_go_down() {
        let mut state = State::default();
        assert_eq!(decide(Seen::ButtonDown(Button::Back), &mut state), (true, None));
        state.watched = Button::Back.bit();
        assert_eq!(decide(Seen::ButtonUp(Button::Back), &mut state), (true, None));
    }

    #[test]
    fn events_survive_the_trip_to_the_app() {
        for event in [Event::Down(Button::Middle), Event::Up(Button::Forward), Event::Scroll(-240), Event::Scroll(120), Event::Left, Event::Right] {
            let (what, how) = event.pack();
            assert_eq!(Event::read(what, how), Some(event));
        }
        assert_eq!(Event::read(9, 0), None);
    }

    #[test]
    fn names_in_the_settings_file() {
        assert_eq!(Button::parse("mouse3"), Some(Button::Middle));
        assert_eq!(Button::parse("mouse4"), Some(Button::Back));
        assert_eq!(Button::parse("mouse5"), Some(Button::Forward));
        for name in ["mouse1", "mouse2", "ctrl+alt+a", ""] {
            assert_eq!(Button::parse(name), None, "{name}");
        }
    }
}
