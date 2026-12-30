//! The right button over Explorer's files or the desktop, which opens Project
//! Night Sky's menu: a click does, or only holding it. Everything else it does
//! there stays Windows': a press is held back only until it's clear what it is,
//! then a drag (or a click that isn't ours) goes out again as it was made,
//! marked as ours.
//!
//! What was learned trying it out: the press must go out again from a thread
//! that isn't the hook's (from the hook's own it waits 300 ms for itself), a
//! second button pressed meanwhile has to wait its turn behind it, and the
//! second press of a double click goes straight through.

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::alt_tab;
use crate::mouse::OURS;

/// How long the button is held before it's the menu.
pub const HOLD_MS: u32 = 280;
/// Moved this far with the button down, it's a drag.
const DRAG_PX: i32 = 9;
/// Asks the hook's thread to set the hook again.
const REARM: u32 = WM_APP + 22;

type At = (i32, i32);

/// What the app hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// It went down, here; which of the next three it is isn't known yet.
    Pressed(i32, i32),
    /// It was a click.
    Tap,
    /// It was neither, and Windows has the press.
    Gone,
    /// It drags something, and Windows has the press.
    Drag,
    /// The button Windows had for a drag came up.
    Dropped,
    /// It's been held, here. [`give_back`] hands it to Windows after all.
    Held(i32, i32),
    /// The button that was held came up.
    Up,
    /// While it's held: the mouse wheel (120 a notch, up positive), and the
    /// other buttons.
    Scroll(i32),
    Left,
    Other,
}

impl Event {
    fn pack(self) -> (usize, isize) {
        let at = |x: i32, y: i32| ((x as u16 as u32) | ((y as u16 as u32) << 16)) as isize;
        match self {
            Self::Held(x, y) => (0, at(x, y)),
            Self::Up => (1, 0),
            Self::Scroll(far) => (2, far as isize),
            Self::Left => (3, 0),
            Self::Other => (4, 0),
            Self::Pressed(x, y) => (5, at(x, y)),
            Self::Tap => (6, 0),
            Self::Gone => (7, 0),
            Self::Dropped => (8, 0),
            Self::Drag => (9, 0),
        }
    }

    /// From the message the app got.
    pub fn read(wparam: usize, lparam: isize) -> Option<Self> {
        let (x, y) = (i32::from(lparam as u16 as i16), i32::from((lparam as u32 >> 16) as u16 as i16));
        Some(match wparam {
            0 => Self::Held(x, y),
            1 => Self::Up,
            2 => Self::Scroll(lparam as i32),
            3 => Self::Left,
            4 => Self::Other,
            5 => Self::Pressed(x, y),
            6 => Self::Tap,
            7 => Self::Gone,
            8 => Self::Dropped,
            9 => Self::Drag,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Left,
    Right,
    Middle,
    X(u16),
}

impl Button {
    fn bit(self) -> u8 {
        match self {
            Self::Left => 1,
            Self::Right => 2,
            Self::Middle => 4,
            Self::X(1) => 8,
            Self::X(_) => 16,
        }
    }
}

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Down(Button),
    Up(Button),
    Move,
    Scroll(i32),
}

/// What goes out again, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Again {
    /// The right button went down here.
    DownAt(At),
    /// It went down and came up here.
    ClickAt(At),
    Down(Button),
    Up(Button),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Now {
    #[default]
    Idle,
    /// The right button is down and Windows hasn't heard.
    Waiting,
    /// What was held back is going out: what comes meanwhile waits behind it.
    Sending,
    /// Windows has the press.
    Passing,
    /// It's the menu's.
    Menu,
    /// The menu is gone with the button still down, as far as anyone knows.
    Over,
}

#[derive(Debug, Default)]
struct State {
    now: Now,
    /// A click opens the menu, not only holding.
    click: bool,
    /// The press that's Windows' is a drag of files.
    drag: bool,
    at: At,
    /// Buttons whose press was taken: their way up is taken too.
    taken: u8,
    queue: Vec<Again>,
    /// When and where the last tap went out, for the second of a double click.
    tapped: Option<(u64, At)>,
    /// The menu's button is already up, or none opened it.
    up: bool,
}

/// What to do with an event.
#[derive(Debug, Default, PartialEq, Eq)]
struct Do {
    /// Windows doesn't see it.
    eat: bool,
    tell: Option<Event>,
    /// Start or stop waiting for the hold.
    wait: Option<bool>,
    /// The queue goes out.
    send: bool,
}

const PASS: Do = Do { eat: false, tell: None, wait: None, send: false };
const EAT: Do = Do { eat: true, tell: None, wait: None, send: false };

fn near(a: At, b: At, px: i32) -> bool {
    (a.0 - b.0).abs() <= px && (a.1 - b.1).abs() <= px
}

impl State {
    /// Only this decides, so it can be tested without a mouse. `ours` says
    /// whether a press here is one to look at, and is asked only for one.
    fn decide(&mut self, seen: Seen, at: At, time: u64, double_ms: u64, ours: impl FnOnce() -> bool) -> Do {
        if let Seen::Up(b) = seen {
            if b != Button::Right && self.taken & b.bit() != 0 && self.now != Now::Sending {
                self.taken &= !b.bit();
                return EAT;
            }
        }
        match (self.now, seen) {
            (Now::Idle | Now::Over, Seen::Down(Button::Right)) => {
                self.now = Now::Idle;
                self.drag = false;
                let second = self.tapped.take().is_some_and(|(t, p)| time.saturating_sub(t) <= double_ms && near(p, at, 4));
                if second || !ours() {
                    return PASS;
                }
                (self.now, self.at, self.up) = (Now::Waiting, at, false);
                Do { wait: Some(true), tell: self.click.then_some(Event::Pressed(at.0, at.1)), ..EAT }
            }
            (Now::Waiting, Seen::Move) if !near(at, self.at, DRAG_PX) => {
                self.drag = true;
                self.out(&[], false)
            }
            (Now::Waiting, Seen::Up(Button::Right)) if self.click => {
                (self.now, self.up) = (Now::Idle, true);
                Do { wait: Some(false), tell: Some(Event::Tap), ..EAT }
            }
            (Now::Waiting, Seen::Up(Button::Right)) => {
                self.tapped = Some((time, self.at));
                self.out(&[Again::Up(Button::Right)], true)
            }
            (Now::Waiting, Seen::Down(b)) => self.out(&[Again::Down(b)], true),
            (Now::Waiting, Seen::Scroll(_)) => self.out(&[], false),
            (Now::Sending, Seen::Down(b)) => {
                self.queue.push(Again::Down(b));
                EAT
            }
            (Now::Sending, Seen::Up(b)) => {
                self.queue.push(Again::Up(b));
                EAT
            }
            (Now::Passing, Seen::Up(Button::Right)) => {
                self.now = Now::Idle;
                Do { tell: std::mem::take(&mut self.drag).then_some(Event::Dropped), ..PASS }
            }
            // Nobody was holding it: its press went to the menu, like any other's.
            (Now::Menu, Seen::Up(Button::Right)) if self.up => {
                self.taken &= !Button::Right.bit();
                EAT
            }
            (Now::Menu, Seen::Up(Button::Right)) => {
                self.up = true;
                self.now = Now::Idle;
                Do { tell: Some(Event::Up), ..EAT }
            }
            // Nothing of it is open any more: only its way up is still ours.
            (Now::Over, Seen::Up(Button::Right)) => {
                self.now = Now::Idle;
                EAT
            }
            (Now::Menu, Seen::Scroll(far)) => Do { tell: Some(Event::Scroll(far)), ..EAT },
            (Now::Menu, Seen::Down(b)) => {
                self.taken |= b.bit();
                Do { tell: Some(if b == Button::Left { Event::Left } else { Event::Other }), ..EAT }
            }
            _ => PASS,
        }
    }

    /// It isn't a hold: the press goes out, then these.
    fn out(&mut self, then: &[Again], eat: bool) -> Do {
        self.now = Now::Sending;
        self.queue.push(Again::DownAt(self.at));
        self.queue.extend_from_slice(then);
        Do { eat, tell: if self.drag { Some(Event::Drag) } else { self.click.then_some(Event::Gone) }, wait: Some(false), send: true }
    }

    /// The menu is up and no button is: the presses are its own until it's over.
    fn take(&mut self) {
        if self.now == Now::Idle {
            (self.now, self.up) = (Now::Menu, true);
        }
    }

    /// It was held long enough.
    fn held(&mut self) -> Option<Event> {
        (self.now == Now::Waiting).then(|| {
            self.now = Now::Menu;
            Event::Held(self.at.0, self.at.1)
        })
    }

    /// The app has no menu for it: Windows gets the press, and the way up if
    /// that's been.
    fn give_back(&mut self) -> bool {
        match self.now {
            // No press was kept from Windows for this one.
            Now::Menu if self.up => {
                self.now = Now::Over;
                return false;
            }
            Now::Menu | Now::Waiting => self.queue.push(Again::DownAt(self.at)),
            Now::Idle if self.up => self.queue.push(Again::ClickAt(self.at)),
            _ => return false,
        }
        self.up = false;
        self.now = Now::Sending;
        true
    }

    /// The next to go out; with none left, the mouse is Windows' again.
    fn next(&mut self, right_down: &mut bool) -> Vec<Again> {
        let out = std::mem::take(&mut self.queue);
        for a in &out {
            match a {
                Again::DownAt(_) | Again::Down(Button::Right) => *right_down = true,
                Again::Up(Button::Right) | Again::ClickAt(_) => *right_down = false,
                _ => {}
            }
        }
        if out.is_empty() {
            self.now = if *right_down { Now::Passing } else { Now::Idle };
        }
        out
    }

    /// The button came up while its press was still going out: what it dragged
    /// is let go of all the same.
    fn flicked(&mut self) -> bool {
        self.now == Now::Idle && std::mem::take(&mut self.drag)
    }
}

static STATE: Mutex<State> = Mutex::new(State { now: Now::Idle, click: false, drag: false, at: (0, 0), taken: 0, queue: Vec::new(), tapped: None, up: false });
static SEND: OnceLock<Mutex<Sender<()>>> = OnceLock::new();
static ASIDE: AtomicBool = AtomicBool::new(false);
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
static TIMER: AtomicUsize = AtomicUsize::new(0);
static DOUBLE_MS: AtomicU32 = AtomicU32::new(500);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

fn class_of(h: HWND) -> ([u16; 32], usize) {
    let mut name = [0u16; 32];
    // SAFETY: fills a local buffer.
    let n = unsafe { GetClassNameW(h, &mut name) };
    (name, n.max(0) as usize)
}

fn is_class(h: HWND, name: &str) -> bool {
    let (class, n) = class_of(h);
    class[..n].iter().copied().eq(name.encode_utf16())
}

/// Whether a click opens the menu, or only holding.
pub fn click_opens(on: bool) {
    state().click = on;
}

/// The menu is up with no button down, and something else would hear the
/// presses: they're told to the app instead, until [`over`].
pub fn take_presses() {
    state().take();
}

/// Whether the files of an Explorer window, or the desktop, are at a point;
/// its top window if so.
pub fn files_at(x: i32, y: i32) -> Option<isize> {
    // SAFETY: plain queries.
    unsafe {
        let h = WindowFromPoint(POINT { x, y });
        if h.is_invalid() {
            return None;
        }
        let view = if is_class(h, "SHELLDLL_DefView") { h } else { GetParent(h).ok().filter(|p| is_class(*p, "SHELLDLL_DefView"))? };
        let top = GetAncestor(view, GA_ROOT);
        ["CabinetWClass", "Progman", "WorkerW"].iter().any(|c| is_class(top, c)).then_some(top.0 as isize)
    }
}

/// A key held with it means something of its own (Shift: the long menu; the
/// Windows key: Project Night Sky resizes), and so does another button.
fn plain() -> bool {
    // SAFETY: plain queries.
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2].iter().all(|k| unsafe { GetAsyncKeyState(i32::from(k.0)) } >= 0)
}

fn seen(message: u32, details: &MSLLHOOKSTRUCT) -> Option<Seen> {
    let high = (details.mouseData >> 16) as u16;
    Some(match message {
        WM_LBUTTONDOWN => Seen::Down(Button::Left),
        WM_LBUTTONUP => Seen::Up(Button::Left),
        WM_RBUTTONDOWN => Seen::Down(Button::Right),
        WM_RBUTTONUP => Seen::Up(Button::Right),
        WM_MBUTTONDOWN => Seen::Down(Button::Middle),
        WM_MBUTTONUP => Seen::Up(Button::Middle),
        WM_XBUTTONDOWN => Seen::Down(Button::X(high)),
        WM_XBUTTONUP => Seen::Up(Button::X(high)),
        WM_MOUSEMOVE => Seen::Move,
        WM_MOUSEWHEEL => Seen::Scroll(i32::from(high as i16)),
        _ => return None,
    })
}

/// A press another program sent is its own, but a test's stands in for a hand's.
fn by_hand(details: &MSLLHOOKSTRUCT) -> bool {
    details.flags & LLMHF_INJECTED == 0 || (TRYING.load(Ordering::Relaxed) && details.dwExtraInfo == TEST)
}

/// Marks what a test sends.
#[doc(hidden)]
pub const TEST: usize = 0x4348_5453;
static TRYING: AtomicBool = AtomicBool::new(false);

/// Only the live tests: their marked presses count as a hand's.
#[doc(hidden)]
pub fn hear_tests() {
    TRYING.store(true, Ordering::Relaxed);
}

unsafe extern "system" fn watch(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `lparam` points at the event's details.
        let details = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if let Some(what) = seen(wparam.0 as u32, details).filter(|_| by_hand(details)) {
            let mut s = state();
            // The pointer only moves, nearly always.
            if !(s.now == Now::Idle && what == Seen::Move) {
                let at = (details.pt.x, details.pt.y);
                let ours = || !ASIDE.load(Ordering::Relaxed) && !alt_tab::app_stalled() && plain() && files_at(at.0, at.1).is_some();
                let todo = s.decide(what, at, u64::from(details.time), u64::from(DOUBLE_MS.load(Ordering::Relaxed)), ours);
                drop(s);
                act(&todo);
                if todo.eat {
                    return LRESULT(1);
                }
            }
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// On the hook's thread.
fn act(todo: &Do) {
    match todo.wait {
        // SAFETY: a timer of this thread's own.
        Some(true) => TIMER.store(unsafe { SetTimer(None, 0, HOLD_MS, None) }, Ordering::Relaxed),
        Some(false) => stop_timer(),
        None => {}
    }
    if let Some(event) = todo.tell {
        tell(event);
    }
    if todo.send {
        send_on();
    }
}

fn stop_timer() {
    let id = TIMER.swap(0, Ordering::Relaxed);
    if id != 0 {
        // SAFETY: this thread's own timer.
        let _ = unsafe { KillTimer(None, id) };
    }
}

fn tell(event: Event) {
    let (what, how) = event.pack();
    let window = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    // SAFETY: posting to the app's window; a stale handle only fails.
    let _ = unsafe { PostMessageW(Some(window), MESSAGE.load(Ordering::Relaxed), WPARAM(what), LPARAM(how)) };
}

/// What was held back goes out, from a thread of its own.
fn send_on() {
    let tx = SEND.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("nightsky-hold-replay".into()).spawn(move || send_all(rx));
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|p| p.into_inner()).send(());
}

fn send_all(rx: Receiver<()>) {
    for () in rx {
        let mut right_down = false;
        loop {
            let out = state().next(&mut right_down);
            if out.is_empty() {
                if state().flicked() {
                    tell(Event::Dropped);
                }
                break;
            }
            let inputs: Vec<INPUT> = out.iter().flat_map(|a| inputs(*a)).collect();
            // SAFETY: inputs of the right size.
            unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        }
    }
}

fn input(flags: MOUSE_EVENT_FLAGS, data: u32, (dx, dy): At) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } }
}

/// A point as a move anywhere on the screens says it: the middle of its pixel.
fn whole(at: At, (left, top, width, height): (i32, i32, i32, i32)) -> At {
    let part = |v: i32, from: i32, size: i32| ((i64::from(v - from) * 65536 + 32768) / i64::from(size).max(1)) as i32;
    (part(at.0, left, width), part(at.1, top, height))
}

fn inputs(a: Again) -> Vec<INPUT> {
    // Sent by the button itself; heard by what it does.
    // SAFETY: plain queries.
    let metric = |m| unsafe { GetSystemMetrics(m) };
    let swapped = metric(SM_SWAPBUTTON) != 0;
    let flags = |b: Button| match b {
        Button::Left if !swapped => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
        Button::Right if swapped => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
        Button::Left | Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
        Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
        Button::X(n) => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, u32::from(n)),
    };
    match a {
        Again::Down(b) => {
            let (down, _, data) = flags(b);
            vec![input(down, data, (0, 0))]
        }
        Again::Up(b) => {
            let (_, up, data) = flags(b);
            vec![input(up, data, (0, 0))]
        }
        Again::DownAt(at) | Again::ClickAt(at) => {
            let click = matches!(a, Again::ClickAt(_));
            let mut now = POINT::default();
            // SAFETY: fills a local point.
            let _ = unsafe { GetCursorPos(&mut now) };
            let (down, up, _) = flags(Button::Right);
            let presses = [input(down, 0, (0, 0)), input(up, 0, (0, 0))].into_iter().take(if click { 2 } else { 1 });
            if (now.x, now.y) == at {
                return presses.collect();
            }
            // Where it went down, then back to where the hand is.
            let screens = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN), metric(SM_CXVIRTUALSCREEN), metric(SM_CYVIRTUALSCREEN));
            let to = |p: At| input(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, 0, whole(p, screens));
            [to(at)].into_iter().chain(presses).chain([to((now.x, now.y))]).collect()
        }
    }
}

/// Watches for the hold, telling `window` with `message`, or stops.
pub fn watch_hold(on: bool, window: isize, message: u32) {
    TARGET.store(window, Ordering::Relaxed);
    MESSAGE.store(message, Ordering::Relaxed);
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
    let (ready, started) = channel();
    let spawned = std::thread::Builder::new().name("nightsky-hold".into()).spawn(move || {
        // SAFETY: the hook lives and ends on this thread, whose message loop runs it.
        unsafe {
            let me = GetCurrentThreadId();
            THREAD.store(me, Ordering::Release);
            DOUBLE_MS.store(GetDoubleClickTime(), Ordering::Relaxed);
            let module = GetModuleHandleW(None).ok();
            let Ok(mut hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(watch), module.map(Into::into), 0) else {
                THREAD.store(0, Ordering::Release);
                let _ = ready.send(());
                return;
            };
            let _ = ready.send(());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                match msg.message {
                    WM_TIMER if msg.wParam.0 == TIMER.load(Ordering::Relaxed) && msg.wParam.0 != 0 => {
                        stop_timer();
                        // With the app stuck it isn't the menu, and letting go is a click.
                        if !alt_tab::app_stalled() {
                            if let Some(event) = state().held() {
                                tell(event);
                            }
                        }
                    }
                    REARM => {
                        // The new one first: there's never a moment without a hook.
                        if let Ok(fresh) = SetWindowsHookExW(WH_MOUSE_LL, Some(watch), module.map(Into::into), 0) {
                            let _ = UnhookWindowsHookEx(hook);
                            hook = fresh;
                        }
                        DOUBLE_MS.store(GetDoubleClickTime(), Ordering::Relaxed);
                    }
                    _ => {
                        DispatchMessageW(&msg);
                    }
                }
            }
            let _ = UnhookWindowsHookEx(hook);
            stop_timer();
        }
        // Never leave a press held back; one whose menu has been is over.
        let held = matches!(state().now, Now::Waiting | Now::Menu);
        if held {
            give_back();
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

/// A game is in front: no press is held back.
pub fn stand_aside(on: bool) {
    ASIDE.store(on, Ordering::Relaxed);
}

/// What was held is over, its way up heard or not (a lock or a security prompt
/// keeps that to itself): the wheel and the other buttons are Windows' again.
pub fn over() {
    let mut s = state();
    if s.now == Now::Menu {
        s.now = Now::Over;
    }
}

/// There's no menu for what was held: Windows gets the press after all, as if
/// nothing had been in its way.
pub fn give_back() {
    let send = state().give_back();
    if send {
        send_on();
    }
}

/// A right click at a point, which Windows answers with its own menu. The
/// pointer goes there and stays.
pub fn right_click(x: i32, y: i32) {
    // SAFETY: moves the pointer.
    let _ = unsafe { SetCursorPos(x, y) };
    let all: Vec<INPUT> = [Again::Down(Button::Right), Again::Up(Button::Right)].into_iter().flat_map(inputs).collect();
    // SAFETY: inputs of the right size.
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: At = (100, 100);

    fn feed(s: &mut State, what: Seen, at: At, time: u64) -> Do {
        s.decide(what, at, time, 500, || true)
    }

    fn down(s: &mut State, time: u64) -> Do {
        feed(s, Seen::Down(Button::Right), HERE, time)
    }

    /// Everything that goes out until nothing is left.
    fn sent(s: &mut State) -> Vec<Again> {
        let (mut all, mut right) = (Vec::new(), false);
        loop {
            let out = s.next(&mut right);
            if out.is_empty() {
                return all;
            }
            all.extend(out);
        }
    }

    const UP: Again = Again::Up(Button::Right);

    #[test]
    fn a_tap_goes_out_as_it_was_made() {
        let mut s = State::default();
        assert_eq!(down(&mut s, 0), Do { wait: Some(true), ..EAT });
        assert_eq!(feed(&mut s, Seen::Move, (104, 97), 50), PASS, "a hand is never still");
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), (104, 97), 90), Do { eat: true, tell: None, wait: Some(false), send: true });
        assert_eq!(sent(&mut s), [Again::DownAt(HERE), UP]);
        assert_eq!(s.now, Now::Idle);
        assert!(s.held().is_none());
    }

    #[test]
    fn a_drag_starts_where_the_button_went_down_and_its_way_up_is_windows() {
        let mut s = State::default();
        down(&mut s, 0);
        assert_eq!(feed(&mut s, Seen::Move, (100, 110), 40), Do { eat: false, tell: Some(Event::Drag), wait: Some(false), send: true });
        assert_eq!(sent(&mut s), [Again::DownAt(HERE)]);
        assert_eq!(s.now, Now::Passing);
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), (200, 110), 400), Do { tell: Some(Event::Dropped), ..PASS });
        assert_eq!(s.now, Now::Idle);
    }

    #[test]
    fn the_way_up_never_overtakes_the_press() {
        let mut s = State::default();
        down(&mut s, 0);
        feed(&mut s, Seen::Move, (150, 100), 40);
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), (150, 100), 41), EAT, "the press is still going out");
        assert_eq!(sent(&mut s), [Again::DownAt(HERE), UP]);
        assert_eq!(s.now, Now::Idle);
        assert!(s.flicked() && !s.flicked(), "and it's let go of, once");
    }

    #[test]
    fn scrolling_or_another_button_is_no_drag() {
        for what in [Seen::Scroll(120), Seen::Down(Button::Left)] {
            let mut s = State { click: true, ..State::default() };
            down(&mut s, 0);
            assert_eq!(feed(&mut s, what, HERE, 40).tell, Some(Event::Gone));
            sent(&mut s);
            assert_eq!(feed(&mut s, Seen::Up(Button::Right), HERE, 90).tell, None);
            assert!(!s.flicked());
        }
    }

    #[test]
    fn a_second_button_waits_behind_the_first() {
        let mut s = State::default();
        down(&mut s, 0);
        assert!(feed(&mut s, Seen::Down(Button::Left), HERE, 60).eat);
        assert_eq!(feed(&mut s, Seen::Up(Button::Left), HERE, 61), EAT);
        assert_eq!(sent(&mut s), [Again::DownAt(HERE), Again::Down(Button::Left), Again::Up(Button::Left)]);
        assert_eq!(s.now, Now::Passing, "the right one is still down");
    }

    /// The lock screen hears the way up, or the menu went away under the button.
    #[test]
    fn with_its_menu_gone_the_wheel_is_windows_again() {
        let mut s = State::default();
        down(&mut s, 0);
        s.held();
        s.now = Now::Over;
        assert_eq!(feed(&mut s, Seen::Scroll(120), HERE, 400), PASS);
        assert_eq!(feed(&mut s, Seen::Down(Button::Left), HERE, 410), PASS);
        assert_eq!(feed(&mut s, Seen::Up(Button::Left), HERE, 420), PASS);
        assert_eq!(down(&mut s, 2000), Do { wait: Some(true), ..EAT }, "the next press is a press like any other");
        s.now = Now::Over;
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), HERE, 2100), EAT, "its own way up, late");
        assert_eq!(s.now, Now::Idle);
    }

    #[test]
    fn the_second_press_of_a_double_click_goes_straight_through() {
        let mut s = State::default();
        down(&mut s, 1000);
        feed(&mut s, Seen::Up(Button::Right), HERE, 1080);
        sent(&mut s);
        assert_eq!(down(&mut s, 1300), PASS);
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), HERE, 1380), PASS);
        assert!(down(&mut s, 1500).eat, "the third is a new one");
        let mut s = State::default();
        down(&mut s, 1000);
        feed(&mut s, Seen::Up(Button::Right), HERE, 1080);
        sent(&mut s);
        assert!(feed(&mut s, Seen::Down(Button::Right), (300, 100), 1300).eat, "somewhere else isn't a double click");
    }

    #[test]
    fn held_it_is_the_menus_until_it_comes_up() {
        let mut s = State::default();
        down(&mut s, 0);
        assert_eq!(s.held(), Some(Event::Held(100, 100)));
        assert_eq!(feed(&mut s, Seen::Move, (300, 100), 300), PASS, "the pointer still moves");
        assert_eq!(feed(&mut s, Seen::Scroll(-120), HERE, 310).tell, Some(Event::Scroll(-120)));
        assert_eq!(feed(&mut s, Seen::Down(Button::Left), HERE, 320).tell, Some(Event::Left));
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), HERE, 330), Do { tell: Some(Event::Up), ..EAT });
        assert_eq!(feed(&mut s, Seen::Up(Button::Left), HERE, 340), EAT, "its press was taken");
        assert_eq!(feed(&mut s, Seen::Down(Button::Left), HERE, 350), PASS);
        assert!(sent(&mut s).is_empty());
    }

    #[test]
    fn with_no_menu_for_it_windows_gets_it_all() {
        let mut s = State::default();
        down(&mut s, 0);
        s.held();
        assert!(s.give_back());
        assert_eq!(sent(&mut s), [Again::DownAt(HERE)]);
        assert_eq!(s.now, Now::Passing, "still held, so letting go is Windows'");

        let mut s = State::default();
        down(&mut s, 0);
        s.held();
        feed(&mut s, Seen::Up(Button::Right), HERE, 400);
        assert!(s.give_back());
        assert_eq!(sent(&mut s), [Again::ClickAt(HERE)]);
        assert!(!s.give_back(), "once");
    }

    #[test]
    fn a_click_is_the_menus_and_windows_can_still_have_it() {
        let mut s = State { click: true, ..State::default() };
        assert_eq!(down(&mut s, 0), Do { wait: Some(true), tell: Some(Event::Pressed(100, 100)), ..EAT });
        assert_eq!(feed(&mut s, Seen::Move, (103, 98), 40), PASS);
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), (103, 98), 80), Do { wait: Some(false), tell: Some(Event::Tap), ..EAT });
        assert!(sent(&mut s).is_empty(), "Windows never heard of it");
        assert!(s.give_back());
        assert_eq!(sent(&mut s), [Again::ClickAt(HERE)], "both where it went down, however far the hand has gone");
        assert!(!s.give_back(), "once");
        assert!(down(&mut s, 200).eat, "and the next is a click of its own");
    }

    #[test]
    fn a_drag_is_told_from_its_start_to_where_its_let_go() {
        for click in [true, false] {
            let mut s = State { click, ..State::default() };
            down(&mut s, 0);
            assert_eq!(feed(&mut s, Seen::Move, (130, 100), 40).tell, Some(Event::Drag));
            assert_eq!(sent(&mut s), [Again::DownAt(HERE)]);
            assert_eq!(feed(&mut s, Seen::Up(Button::Right), (400, 100), 900), Do { tell: Some(Event::Dropped), ..PASS });
            assert_eq!(s.decide(Seen::Down(Button::Right), HERE, 5000, 500, || false), PASS);
            assert_eq!(feed(&mut s, Seen::Up(Button::Right), HERE, 5100), PASS, "a press elsewhere is no drag");
        }
    }

    #[test]
    fn a_menu_with_no_button_down_has_the_presses_until_its_over() {
        let mut s = State::default();
        s.take();
        assert_eq!(feed(&mut s, Seen::Down(Button::Left), HERE, 10).tell, Some(Event::Left));
        assert_eq!(feed(&mut s, Seen::Up(Button::Left), HERE, 20), EAT);
        assert_eq!(feed(&mut s, Seen::Move, (300, 100), 30), PASS);
        // The right button is one of them.
        assert_eq!(feed(&mut s, Seen::Down(Button::Right), HERE, 32).tell, Some(Event::Other));
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), HERE, 34), EAT);
        assert_eq!((s.now, s.taken), (Now::Menu, 0), "the menu is still up");
        s.now = Now::Over;
        assert_eq!(feed(&mut s, Seen::Down(Button::Left), HERE, 40), PASS);
        assert!(down(&mut s, 50).eat, "a right press is looked at again");

        // The hook ends with it up: there's no press to give back.
        let mut s = State { at: (5, 5), ..State::default() };
        s.take();
        assert!(!s.give_back() && sent(&mut s).is_empty());
        assert_eq!(feed(&mut s, Seen::Down(Button::Left), HERE, 60), PASS);
    }

    #[test]
    fn a_press_elsewhere_is_never_held_back() {
        let mut s = State::default();
        assert_eq!(s.decide(Seen::Down(Button::Right), HERE, 0, 500, || false), PASS);
        assert_eq!(feed(&mut s, Seen::Up(Button::Right), HERE, 400), PASS);
        assert!(s.held().is_none() && !s.give_back());
        for what in [Seen::Down(Button::Left), Seen::Up(Button::Left), Seen::Scroll(120), Seen::Move] {
            assert_eq!(s.decide(what, HERE, 500, 500, || panic!("only a right press is looked at")), PASS);
        }
    }

    #[test]
    fn what_the_app_hears_is_what_happened() {
        for e in [Event::Held(-1920, 35), Event::Held(5000, -200), Event::Up, Event::Scroll(-240), Event::Left, Event::Other, Event::Pressed(-7, 9), Event::Tap, Event::Gone, Event::Drag, Event::Dropped] {
            let (w, l) = e.pack();
            assert_eq!(Event::read(w, l), Some(e));
        }
    }

    #[test]
    fn a_point_goes_out_as_a_part_of_all_the_screens() {
        let screens = (-1920, 0, 4480, 1600);
        // And back to the same pixel, as Windows reads it.
        for at in [(-1920, 0), (0, 0), (-1000, 3), (1234, 987), (2559, 1599)] {
            let (x, y) = whole(at, screens);
            assert!((0..65536).contains(&x) && (0..65536).contains(&y));
            assert_eq!(((i64::from(x) * 4480 / 65536) as i32 - 1920, (i64::from(y) * 1600 / 65536) as i32), at);
        }
    }
}

/// The hook itself, over an Explorer window of the test's own.
#[cfg(test)]
mod live {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::RECT;
    use windows::core::BOOL;

    const MESSAGE: u32 = WM_APP + 40;

    fn windows_of(class: &str) -> Vec<isize> {
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
            // SAFETY: `l` is the list below, for the length of the call.
            unsafe { (*(l.0 as *mut Vec<isize>)).push(h.0 as isize) };
            true.into()
        }
        let mut all: Vec<isize> = Vec::new();
        // SAFETY: the callback only runs during the call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
        // SAFETY: a plain query.
        all.retain(|h| is_class(HWND(*h as *mut _), class) && unsafe { IsWindowVisible(HWND(*h as *mut _)) }.as_bool());
        all
    }

    fn pid(h: isize) -> u32 {
        let mut pid = 0;
        // SAFETY: fills a local number.
        unsafe { GetWindowThreadProcessId(HWND(h as *mut _), Some(&mut pid)) };
        pid
    }

    /// Windows' own menus of Explorer's that are up.
    fn menus(explorer: u32) -> Vec<isize> {
        windows_of("#32768").into_iter().filter(|h| pid(*h) == explorer).collect()
    }

    fn wait(ms: u64, mut f: impl FnMut() -> bool) -> Option<f64> {
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(ms) {
            if f() {
                return Some(began.elapsed().as_secs_f64() * 1000.0);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        None
    }

    /// Esc, to the menus themselves: no key goes to what's in front.
    fn close_menus(explorer: u32) {
        for h in menus(explorer) {
            // SAFETY: to a menu the test opened.
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_KEYDOWN, WPARAM(0x1B), LPARAM(0x0001_0001));
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_KEYUP, WPARAM(0x1B), LPARAM(0xC001_0001u32 as i32 as isize));
            }
        }
        assert!(wait(2000, || menus(explorer).is_empty()).is_some(), "the menu closed");
        std::thread::sleep(Duration::from_millis(600));
    }

    /// What a hand does, as the test marks it; how long Windows took over it.
    fn hand(a: Again) -> f64 {
        let mut all = inputs(a);
        for i in &mut all {
            i.Anonymous.mi.dwExtraInfo = TEST;
        }
        let began = Instant::now();
        // SAFETY: inputs of the right size.
        unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
        began.elapsed().as_secs_f64() * 1000.0
    }

    fn heard() -> Vec<Event> {
        let mut msg = MSG::default();
        let mut all = Vec::new();
        // SAFETY: this thread's own messages.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == MESSAGE {
                all.extend(Event::read(msg.wParam.0, msg.lParam.0));
            }
        }
        all
    }

    /// The test's own Explorer window and folder, gone with it however it ends.
    struct Own(isize, std::path::PathBuf);

    impl Drop for Own {
        fn drop(&mut self) {
            // SAFETY: asks the test's own window to close.
            let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            // Explorer holds on to the folder for a moment.
            wait(5000, || std::fs::remove_dir_all(&self.1).is_ok());
        }
    }

    /// Windows lets the program that had the last input bring a window
    /// forward: a move of nothing counts as that.
    fn to_front(own: isize) -> bool {
        wait(5000, || {
            let nothing = [input(MOUSEEVENTF_MOVE, 0, (0, 0))];
            // SAFETY: inputs of the right size.
            unsafe { SendInput(&nothing, size_of::<INPUT>() as i32) };
            crate::focus::bring_forward_now(own);
            std::thread::sleep(Duration::from_millis(100));
            crate::window::front() == Some(own)
        })
        .is_some()
    }

    /// Where the one file in the test's window is.
    fn file_in(own: isize) -> Option<At> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
        use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation, TreeScope_Descendants, UIA_ClassNamePropertyId};
        // SAFETY: reads the test's own window.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let reader: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let root = reader.ElementFromHandle(HWND(own as *mut _)).ok()?;
            let item = reader.CreatePropertyCondition(UIA_ClassNamePropertyId, &windows::Win32::System::Variant::VARIANT::from("UIItem")).ok()?;
            let r = root.FindFirst(TreeScope_Descendants, &item).ok()?.CurrentBoundingRectangle().ok()?;
            Some((r.left + 20, (r.top + r.bottom) / 2))
        }
    }

    #[test]
    #[ignore = "presses the right button over an Explorer window of its own"]
    fn a_hold_is_ours_and_a_click_is_windows() {
        hear_tests();
        const RIGHT: Again = Again::Down(Button::Right);
        const UP: Again = Again::Up(Button::Right);
        // The whole program, as Project Night Sky is: the hook's own thread too.
        // SAFETY: this program's own setting, before it looks at a window.
        let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let dir = std::env::temp_dir().join(format!("nightsky-hold-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "made by a test").unwrap();
        let before = windows_of("CabinetWClass");
        std::process::Command::new("explorer.exe").arg("/n,").arg(&dir).spawn().unwrap();
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let mut own = 0;
        wait(15_000, || {
            own = windows_of("CabinetWClass").into_iter().find(|h| !before.contains(h) && crate::focus::title(*h).starts_with(&name)).unwrap_or(0);
            own != 0
        })
        .expect("the test's Explorer window");
        let _gone = Own(own, dir);
        std::thread::sleep(Duration::from_millis(1500));
        let mut home = POINT::default();
        let mut r = RECT::default();
        // SAFETY: plain queries, and a hidden window of this thread's.
        let me = unsafe {
            let _ = GetCursorPos(&mut home);
            GetWindowRect(HWND(own as *mut _), &mut r).unwrap();
            CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap()
        };
        let at = (r.right - 90, r.bottom - 100);
        let explorer = pid(own);
        assert!(to_front(own), "the test's own window is in front");
        assert_eq!(files_at(at.0, at.1), Some(own), "the test's own window is at the point");
        let go_to = |at: At| {
            assert_eq!(files_at(at.0, at.1), Some(own), "still the test's own window");
            // SAFETY: moves the pointer.
            unsafe { SetCursorPos(at.0, at.1).unwrap() };
        };
        let go = || go_to(at);
        let file = file_in(own).expect("the test's file on screen");
        // The app's loop, which the hook listens for.
        let beating = std::sync::Arc::new(AtomicBool::new(true));
        let beat = beating.clone();
        alt_tab::pump_beat();
        std::thread::spawn(move || {
            while beat.load(Ordering::Relaxed) {
                alt_tab::pump_beat();
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let ms = |n| std::thread::sleep(Duration::from_millis(n));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // As Windows is by itself.
            go();
            hand(RIGHT);
            ms(60);
            hand(UP);
            println!("without the hook: its menu {:?} ms after the click", wait(3000, || !menus(explorer).is_empty()));
            close_menus(explorer);

            watch_hold(true, me.0 as isize, MESSAGE);
            for round in 0..3 {
                go();
                let cost = hand(RIGHT);
                ms(60);
                let up = hand(UP);
                println!("click {round}: its menu {:?} ms after it; the hook's part {cost:.2} and {up:.2} ms", wait(3000, || !menus(explorer).is_empty()));
                assert!(!menus(explorer).is_empty(), "a click is Windows'");
                assert!(state().tapped.take().is_some(), "held back, and sent out again");
                assert!(heard().is_empty());
                close_menus(explorer);
            }

            // Held: ours, and nothing of Windows'.
            go();
            hand(RIGHT);
            ms(u64::from(HOLD_MS) + 60);
            assert_eq!(heard(), [Event::Held(at.0, at.1)]);
            hand(Again::Down(Button::Left));
            hand(Again::Up(Button::Left));
            hand(UP);
            ms(50);
            assert_eq!(heard(), [Event::Left, Event::Up]);
            assert!(wait(600, || !menus(explorer).is_empty()).is_none(), "no menu of Windows' after a hold");

            // Held, with no menu to show: Windows gets it after all.
            go();
            hand(RIGHT);
            ms(u64::from(HOLD_MS) + 60);
            assert_eq!(heard(), [Event::Held(at.0, at.1)]);
            give_back();
            ms(60);
            hand(UP);
            println!("given back while held: its menu {:?} ms after the button", wait(3000, || !menus(explorer).is_empty()));
            assert!(!menus(explorer).is_empty());
            heard();
            close_menus(explorer);

            // And when the button is already up.
            go();
            hand(RIGHT);
            ms(u64::from(HOLD_MS) + 60);
            hand(UP);
            give_back();
            println!("given back after: its menu {:?} ms later", wait(3000, || !menus(explorer).is_empty()));
            assert!(!menus(explorer).is_empty());
            heard();
            close_menus(explorer);

            // A quick double click: one menu, as Windows has it.
            for (hook, what, at) in [(false, "space", at), (true, "space", at), (false, "a file", file), (true, "a file", file), (true, "a file", file)] {
                watch_hold(hook, me.0 as isize, MESSAGE);
                ms(700);
                go_to(at);
                for _ in 0..2 {
                    hand(RIGHT);
                    ms(40);
                    hand(UP);
                    ms(60);
                }
                wait(2000, || !menus(explorer).is_empty());
                ms(400);
                let first = menus(explorer);
                close_menus(explorer);
                let again = wait(1500, || !menus(explorer).is_empty()).is_some();
                println!("double click on {what}, hook {hook}: {} menu, another after it closed: {again}", first.len());
                if again {
                    close_menus(explorer);
                }
            }
        }));
        watch_hold(false, 0, 0);
        beating.store(false, Ordering::Relaxed);
        ms(100);
        if !menus(explorer).is_empty() {
            close_menus(explorer);
        }
        // SAFETY: the pointer back, the test's own window gone.
        unsafe {
            let _ = SetCursorPos(home.x, home.y);
            let _ = DestroyWindow(me);
        }
        outcome.unwrap();
    }
}
