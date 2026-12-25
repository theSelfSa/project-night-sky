//! The user's half: the window above Windows' lock screen. What it does is
//! decided in `flow`; here Windows is asked and told.
//!
//! Any trouble ends the program, and Windows' own lock screen is simply there.

use std::cell::RefCell;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nightsky_lock::behind;
use nightsky_lock::note::{self, note};
use nightsky_lock::pack::{self, Prepared, Told};
use nightsky_lock::place;
use nightsky_lockart::{Battery, Clock, Facts, Ground, Moment, Next, glide};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Security::{TOKEN_QUERY, TokenElevation, TokenUIAccess};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{GetSystemPowerStatus, POWERBROADCAST_SETTING, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTS_CURRENT_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetThreadDesktop, GetUserObjectInformationW, OpenInputDesktop, UOI_IO, UOI_NAME};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::{CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateMutexW, CreateWaitableTimerExW, GetCurrentProcess, GetCurrentThreadId, OpenProcessToken, SetWaitableTimer, TIMER_ALL_ACCESS, WaitForSingleObject};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::{GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_DEVICE_INFO, RID_HEADER, RID_INPUT, RIDEV_INPUTSINK, RIDI_DEVICEINFO, RIM_TYPEHID, RIM_TYPEMOUSE, RegisterRawInputDevices};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DispatchMessageW, EVENT_SYSTEM_DESKTOPSWITCH, GetCursorPos, GetMessageTime, IDC_ARROW, LoadCursorW, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PBT_POWERSETTINGCHANGE,
    PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW, SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, SystemParametersInfoW, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT,
    WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_INPUT, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_POWERBROADCAST, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_WTSSESSION_CHANGE, WM_XBUTTONDOWN, WNDCLASSW, WS_POPUP,
    WTS_CONSOLE_DISCONNECT, WTS_REMOTE_CONNECT, WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK, WTS_SESSION_LOGOFF, WTS_SESSION_UNLOCK,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::ear::{By, Ear, Heard};
use crate::flow::{Do, Flow, OPENING_SPEED, Seen};
use crate::pane::{Card, Pane, Screen, Way, screens, turn};
use crate::{session, start, watchdog};

const CLASS: PCWSTR = w!("NightSky-lock");
/// Input is looked at this often while it's up.
const LISTEN: Duration = Duration::from_millis(20);
/// And Windows' desktop this often while it's out of the way.
const WAIT: Duration = Duration::from_millis(100);
/// With the display off there's nothing to do but be there.
const DARK: Duration = Duration::from_millis(500);
/// "Press any key or click" stays this long after the pointer last moved.
const HINT: Duration = Duration::from_millis(1600);
const HINT_FADES: f32 = 0.3;
/// The live wallpaper comes over its still in this long (seconds).
const COMES: f32 = 0.6;
/// What's on the desktop is looked at this often while it shows.
const PEEK: Duration = Duration::from_millis(100);
/// And the background app's word on it this often while that's waited for.
const ASK: Duration = Duration::from_millis(250);
/// Screens come and go in bursts.
const SETTLE: Duration = Duration::from_millis(250);
/// A design being tried goes by itself after this, whatever happens.
const TRYING: Duration = Duration::from_secs(90);
/// And stays this long on its opening's last picture.
const TRIED: Duration = Duration::from_millis(500);
/// The way in takes no longer step than this: a PC busy with signing in makes
/// it a little slower, and never jump.
const STEP: f32 = 0.034;
/// A graphics device that fails again this soon isn't tried a third time.
const AGAIN: Duration = Duration::from_secs(20);

/// What the program ends with when there's no folder with a picture for it, and
/// so none for its log either. The watchdog's is 3.
pub const NOWHERE: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// Above Windows' lock screen.
    Lock,
    /// On the desktop, over everything: Settings' "Try it".
    Try,
    /// On the desktop, small: for looking at while building it.
    #[cfg(debug_assertions)]
    Small,
    /// As above Windows' lock screen, with nothing locked: a rehearsal, with
    /// another desktop for the PIN page.
    #[cfg(debug_assertions)]
    Stage,
}

impl Where {
    /// Above Windows' lock screen, or as if.
    fn locks(self) -> bool {
        match self {
            Where::Lock => true,
            #[cfg(debug_assertions)]
            Where::Stage => true,
            _ => false,
        }
    }

    fn locked(self) -> Option<bool> {
        if self == Where::Lock { session::locked(WTS_CURRENT_SESSION) } else { Some(true) }
    }
}

// ------------------------------------------------------------- what's heard

/// What Windows' messages said since the last look.
#[derive(Default)]
struct News {
    /// The window itself was pressed, on the desktop.
    press: bool,
    /// What the pointers did: when, and whether something went down.
    pointers: Vec<(By, u32, bool)>,
    /// Windows says another desktop is on the screen.
    switched: bool,
    /// Windows says it's unlocked, or that it locked.
    unlocked: bool,
    locked: bool,
    /// Why it should end.
    end: Option<&'static str>,
    screens: bool,
    dark: Option<bool>,
}

thread_local! {
    static NEWS: RefCell<News> = RefCell::default();
    static ON: std::cell::Cell<Where> = const { std::cell::Cell::new(Where::Lock) };
}

fn tell(f: impl FnOnce(&mut News)) {
    NEWS.with(|n| {
        if let Ok(mut n) = n.try_borrow_mut() {
            f(&mut n);
        }
    });
}

/// The pointers Windows is asked for: page 1, use 2 is the mouse; page 13 has
/// the pen, the touch screen and the touchpad. Never a keyboard.
const POINTERS: [(u16, u16, By); 4] = [(1, 2, By::Mouse), (13, 2, By::Pen), (13, 4, By::Touch), (13, 5, By::Touchpad)];

/// Which pointer raw input is from, and whether something went down. Of the
/// mouse its buttons are read, and of the others nothing at all: a touch screen
/// speaks only when it's touched, and a touchpad's taps come as the mouse's.
fn pointed(lparam: LPARAM) -> Option<(By, bool)> {
    const DOWN: u16 = 0x0001 | 0x0004 | 0x0010 | 0x0040 | 0x0100;
    let input = HRAWINPUT(lparam.0 as *mut _);
    let head = size_of::<RAWINPUTHEADER>() as u32;
    // SAFETY: Windows fills structures of our own, of the sizes given.
    unsafe {
        let mut header = RAWINPUTHEADER::default();
        let mut size = head;
        if GetRawInputData(input, RID_HEADER, Some((&raw mut header).cast()), &mut size, head) == u32::MAX {
            return None;
        }
        if header.dwType == RIM_TYPEMOUSE.0 {
            let mut raw = RAWINPUT::default();
            let mut size = size_of::<RAWINPUT>() as u32;
            if GetRawInputData(input, RID_INPUT, Some((&raw mut raw).cast()), &mut size, head) == u32::MAX {
                return None;
            }
            return Some((By::Mouse, raw.data.mouse.Anonymous.Anonymous.usButtonFlags & DOWN != 0));
        }
        if header.dwType != RIM_TYPEHID.0 {
            return None;
        }
        let mut about = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
        let mut size = about.cbSize;
        let got = GetRawInputDeviceInfoW(Some(header.hDevice), RIDI_DEVICEINFO, Some((&raw mut about).cast()), &mut size);
        if got == u32::MAX || got == 0 || about.dwType != RIM_TYPEHID {
            return None;
        }
        let hid = about.Anonymous.hid;
        let by = POINTERS.iter().find(|p| (p.0, p.1) == (hid.usUsagePage, hid.usUsage))?.2;
        Some((by, by == By::Touch))
    }
}

/// Another desktop came to the screen. The event has no window, and says not
/// which one: that's asked.
unsafe extern "system" fn switched(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    tell(|n| n.switched = true);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_WTSSESSION_CHANGE => {
            match wparam.0 as u32 {
                WTS_SESSION_UNLOCK => tell(|n| (n.unlocked, n.locked) = (true, false)),
                WTS_SESSION_LOCK => tell(|n| n.locked = true),
                WTS_CONSOLE_DISCONNECT | WTS_REMOTE_CONNECT | WTS_REMOTE_DISCONNECT | WTS_SESSION_LOGOFF => tell(|n| n.end = Some("someone else has the screen")),
                _ => {}
            }
            return LRESULT(0);
        }
        WM_INPUT => {
            if let Some((by, down)) = pointed(lparam) {
                // SAFETY: a plain query about the message being handled.
                let time = unsafe { GetMessageTime() } as u32;
                tell(|n| n.pointers.push((by, time, down)));
            }
        }
        // That a key went down, never which: `wparam` isn't looked at.
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
            tell(|n| n.press = true);
            return LRESULT(0);
        }
        WM_KILLFOCUS if !ON.get().locks() => tell(|n| n.end = Some("something else came to the front")),
        WM_MOUSEACTIVATE if ON.get().locks() => return LRESULT(MA_NOACTIVATE as isize),
        WM_POWERBROADCAST if wparam.0 as u32 == PBT_POWERSETTINGCHANGE && lparam.0 != 0 => {
            // SAFETY: Windows points at a setting for the length of this call.
            let (which, state) = unsafe {
                let s = &*(lparam.0 as *const POWERBROADCAST_SETTING);
                (s.PowerSetting, s.Data[0])
            };
            if which == GUID_CONSOLE_DISPLAY_STATE {
                tell(|n| n.dark = Some(state == 0));
            }
            return LRESULT(1);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            tell(|n| n.screens = true);
            return LRESULT(0);
        }
        WM_CLOSE | WM_ENDSESSION => {
            tell(|n| n.end = Some("Windows asked it to close"));
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: everything else is Windows' to do.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn pump() -> News {
    let mut msg = MSG::default();
    // SAFETY: this thread's own queue.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    NEWS.with(|n| n.take())
}

// ----------------------------------------------------------- what Windows says

fn tick() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetTickCount() }
}

/// When anything was last touched.
fn last_input() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: fills a structure of our own.
    let _ = unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

fn pointer() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: fills a structure of our own; refused while the PIN page is up.
    unsafe { GetCursorPos(&mut p) }.ok().map(|()| (p.x, p.y))
}

/// Whether the desktop on the screen is the one this window and Windows' lock
/// screen are on; the PIN page is on another.
fn here() -> bool {
    let mut on = BOOL::default();
    // SAFETY: this thread's own desktop, not ours to close, and a flag of our own.
    let asked = unsafe { GetThreadDesktop(GetCurrentThreadId()).and_then(|d| GetUserObjectInformationW(HANDLE(d.0), UOI_IO, Some((&raw mut on).cast()), size_of::<BOOL>() as u32, None)) };
    if asked.is_ok() { on.as_bool() } else { here_by_name() }
}

/// The same by the name of the one on the screen, if Windows won't say.
fn here_by_name() -> bool {
    let mut name = [0u16; 32];
    // SAFETY: a handle closed here, and a buffer of the size given.
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(DESKTOP_READOBJECTS.0)) else { return false };
        let got = GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size_of_val(&name) as u32, None);
        let _ = CloseDesktop(desktop);
        got.is_ok()
    }
    .then(|| String::from_utf16_lossy(&name))
    .is_some_and(|n| n.trim_end_matches('\0').eq_ignore_ascii_case("default"))
}

fn setting(which: SYSTEM_PARAMETERS_INFO_ACTION) -> Option<bool> {
    let mut on = BOOL::default();
    // SAFETY: fills a flag of our own.
    unsafe { SystemParametersInfoW(which, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.ok().map(|()| on.as_bool())
}

fn power() -> (Option<Battery>, bool) {
    let mut p = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills a structure of our own.
    if unsafe { GetSystemPowerStatus(&mut p) }.is_err() {
        return (None, false);
    }
    let there = p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100;
    (there.then_some(Battery { percent: p.BatteryLifePercent, charging: p.ACLineStatus == 1 }), p.SystemStatusFlag == 1)
}

fn clock() -> Clock {
    // SAFETY: a plain read of the clock.
    let t = unsafe { GetLocalTime() };
    Clock { year: t.wYear, month: t.wMonth as u8, day: t.wDay as u8, weekday: t.wDayOfWeek as u8, hour: t.wHour as u8, minute: t.wMinute as u8, second: t.wSecond as u8, ms: t.wMilliseconds }
}

/// The facts file, read again when it changed.
struct Known {
    told: Told,
    stamp: Option<SystemTime>,
}

impl Known {
    fn read(folder: &Path) -> Known {
        let mut k = Known { told: Told::default(), stamp: None };
        k.again(folder);
        k
    }

    /// True if it says something new.
    fn again(&mut self, folder: &Path) -> bool {
        let stamp = std::fs::metadata(folder.join(pack::FACTS)).and_then(|m| m.modified()).ok();
        if stamp.is_none() || stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        match pack::read_facts(folder) {
            Ok(told) => self.told = told,
            // The time alone is still right.
            Err(why) => note(&format!("the facts were refused: {why}")),
        }
        true
    }

    fn moves(&self) -> bool {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.told.moves.as_ref().is_some_and(|m| m.at(now).is_some())
    }

    fn facts(&self, battery: Option<Battery>) -> Facts {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let t = &self.told;
        Facts {
            now: clock(),
            hour24: t.hour24,
            weather: t.weather.as_ref().and_then(|w| w.at(now)).cloned(),
            song: t.song.as_ref().and_then(|s| s.at(now)).cloned(),
            meeting: t.meeting.as_ref().and_then(|m| m.at(now)).cloned(),
            battery: battery.filter(|_| t.battery),
        }
    }
}

// ------------------------------------------------------------------- the loop

/// How long drawing took, for the log.
#[derive(Default)]
struct Pace {
    frames: u32,
    total: f32,
    slowest: f32,
    /// The longest between two frames meant to follow each other.
    gap: f32,
    last: Option<Instant>,
}

impl Pace {
    fn drew(&mut self, ms: f32, running: bool) {
        self.frames += 1;
        self.total += ms;
        self.slowest = self.slowest.max(ms);
        if let Some(last) = self.last.filter(|_| running) {
            self.gap = self.gap.max(last.elapsed().as_secs_f32() * 1000.0);
        }
        self.last = running.then(Instant::now);
    }

    fn say(&mut self, what: &str) {
        if self.frames > 0 {
            note(&format!("{what}: {} frames, {:.1} ms each, slowest {:.1}, longest between two {:.0} ms", self.frames, self.total / self.frames as f32, self.slowest, self.gap));
        }
        *self = Pace::default();
    }
}

/// Which signals came since the last word on them, for the log.
#[derive(Default)]
struct Signals {
    by: [u32; By::ALL.len()],
    /// The pointer moved with no word from anything.
    moved: u32,
    switches: u32,
}

impl Signals {
    fn count(&mut self, by: By) {
        self.by[by as usize] += 1;
    }

    fn say(&mut self) {
        let each: Vec<String> = By::ALL.iter().map(|b| format!("{} {}", b.say(), self.by[*b as usize])).collect();
        note(&format!("signals: {}; the pointer moved on its own {}; desktop switches {}", each.join(", "), self.moved, self.switches));
        *self = Signals::default();
    }
}

struct Show {
    on: Where,
    born: Instant,
    prepared: Prepared,
    known: Known,
    card: Option<Card>,
    panes: Vec<Pane>,
    /// The PIN page's picture on this desktop while that page is up, and so the
    /// first thing there once you've signed in; then the way in.
    ways: Vec<Way>,
    /// Seconds into the way in, and whether it only fades.
    entering: Option<(f32, bool)>,
    /// When Windows said it's unlocked, and when this desktop came back.
    said: Option<Instant>,
    came: Option<Instant>,
    screens: Vec<Screen>,
    flow: Flow,
    ear: Ear,
    battery: Option<Battery>,
    /// Nothing moves: as told, by what Project Night Sky itself goes by, or on battery saver.
    still: bool,
    saver: bool,
    dark: bool,
    shown: Instant,
    opened: Option<Instant>,
    /// When the press was that opened it, on Windows' clock.
    pressed: Option<u32>,
    signals: Signals,
    /// Whether this desktop is the one on the screen, and when that was asked.
    here: bool,
    looked: Instant,
    /// Why the wallpaper isn't moving, as last found.
    why_still: Option<&'static str>,
    nudge: (f32, f32),
    hint: f32,
    moved: Option<Instant>,
    /// How much of the live wallpaper shows, 0 to 1, and when that was looked at.
    live: f32,
    desktop: Option<HWND>,
    peeked: Instant,
    /// When each picture is due.
    due: Instant,
    stepped: Instant,
    pace: Pace,
}

fn layout(on: Where) -> Vec<Screen> {
    match on {
        #[cfg(debug_assertions)]
        Where::Small => vec![Screen { at: (40, 40, 960, 600), main: true }],
        _ => screens(),
    }
}

impl Show {
    /// The windows for every screen, hidden, on a graphics device of their own.
    fn make(&mut self) -> Result<(), String> {
        self.no_live();
        self.panes.clear();
        self.ways.clear();
        self.screens = layout(self.on);
        if self.screens.is_empty() {
            return Err("there's no screen".into());
        }
        if self.card.is_none() {
            self.card = Some(Card::new().map_err(|e| format!("no graphics: {:08X}", e.code().0))?);
        }
        let card = self.card.as_ref().ok_or("no graphics")?;
        for screen in &self.screens {
            self.panes.push(Pane::new(card, CLASS, screen, self.on.locks(), self.prepared.design, &self.prepared.layers).map_err(|e| format!("a screen couldn't be made: {:08X}", e.code().0))?);
            watchdog::beat();
        }
        Ok(())
    }

    /// The first picture on every screen, then all of them at once.
    fn appear(&mut self) -> Result<(), String> {
        self.shown = Instant::now();
        self.opened = None;
        self.pressed = None;
        self.why_still = None;
        self.hint = 0.0;
        self.moved = None;
        self.nudge = (0.0, 0.0);
        self.ear.forget();
        self.no_live();
        self.picture(true)?;
        self.panes.iter().for_each(Pane::raise);
        if !self.on.locks()
            && let Some(p) = self.panes.first()
        {
            // SAFETY: our own window; on the desktop Settings, in front, started this.
            let _ = unsafe { SetForegroundWindow(p.hwnd()) };
        }
        Ok(())
    }

    fn moment(&self) -> Moment {
        let shown = self.shown.elapsed();
        let on = self.panes.first().map_or(0.0, |p| p.showing_seconds(self.still));
        Moment {
            time: shown.as_secs_f64(),
            shown: if on > 0.0 { (shown.as_secs_f32() / on).min(1.0) } else { 1.0 },
            opening: self.opening_at(),
            nudge: self.nudge,
            hint: self.hint,
            still: self.still,
        }
    }

    /// Seconds into the opening, as fast as openings play.
    fn opening_at(&self) -> Option<f32> {
        self.opened.map(|o| o.elapsed().as_secs_f32() * OPENING_SPEED)
    }

    fn opening_lasts(&self) -> f32 {
        self.panes.first().map_or(0.0, |p| p.opening_seconds(self.still))
    }

    /// How long ago the press was that opened it, and how far the opening got.
    fn how_far(&self) -> String {
        let Some(into) = self.opening_at() else { return "with no press heard".into() };
        let since = self.pressed.map_or(0, |at| (tick().wrapping_sub(at) as i32).max(0));
        let lasts = self.opening_lasts();
        format!("{since} ms after the press, {:.0} % of the opening played", if lasts > 0.0 { (into / lasts).min(1.0) * 100.0 } else { 100.0 })
    }

    /// Draws the design on the main screen, and with `all` its plain dark
    /// background on the others.
    fn picture(&mut self, all: bool) -> Result<(), String> {
        let facts = self.known.facts(self.battery);
        let at = self.moment();
        let plain = Moment { opening: Some(f32::MAX), ..Moment::default() };
        let mut due = Instant::now() + Duration::from_secs(60);
        for p in self.panes.iter_mut().filter(|p| all || p.main) {
            let main = p.main;
            match p.draw(&facts, if main { &at } else { &plain }).map_err(|e| format!("drawing failed: {:08X}", e.code().0))? {
                Some((next, ms)) if main => {
                    self.pace.drew(ms, next == Next::Frame);
                    due = Instant::now() + if let Next::In(d) = next { d } else { Duration::ZERO };
                }
                // Windows wasn't ready: as soon as it is.
                None if main => due = Instant::now(),
                _ => {}
            }
        }
        // The hint and the pointer's pull are this side's, and move by themselves.
        self.due = if self.settling() { Instant::now() } else { due };
        Ok(())
    }

    fn settling(&self) -> bool {
        (self.live < 1.0 && self.desktop.is_some()) || (self.opened.is_none() && (self.nudge != self.pull() || self.hint != self.hinting()))
    }

    /// Where the pointer pulls the picture.
    fn pull(&self) -> (f32, f32) {
        let (x, y, w, h) = self.screens.first().map_or((0, 0, 1, 1), |s| s.at);
        match pointer().filter(|_| !self.still && self.moved.is_some()) {
            Some((px, py)) => (((px - x) as f32 / w as f32 * 2.0 - 1.0).clamp(-1.0, 1.0), ((py - y) as f32 / h as f32 * 2.0 - 1.0).clamp(-1.0, 1.0)),
            None => self.nudge,
        }
    }

    fn hinting(&self) -> f32 {
        if self.moved.is_some_and(|at| at.elapsed() < HINT) { 1.0 } else { 0.0 }
    }

    /// Moves what this side moves, on to now.
    fn step(&mut self) {
        // After a rest, a step like any other.
        let dt = Some(self.stepped.elapsed().as_secs_f32()).filter(|s| *s < 0.1).unwrap_or(1.0 / 60.0);
        self.stepped = Instant::now();
        self.live = if self.desktop.is_some() { (self.live + dt / COMES).min(1.0) } else { 0.0 };
        self.uncover();
        if self.opened.is_some() {
            return;
        }
        self.nudge = glide(self.nudge, self.pull(), dt);
        let (to, most) = (self.hinting(), if self.still { 1.0 } else { dt / HINT_FADES });
        self.hint += (to - self.hint).clamp(-most, most);
    }

    fn hide(&mut self) {
        self.panes.iter().for_each(Pane::hide);
        self.no_live();
    }

    /// Leaves the PIN page's picture on this desktop, above everything. Without
    /// it there's no way in, and nothing else is lost.
    fn hold(&mut self) {
        let began = Instant::now();
        self.ways.clear();
        let Some(card) = &self.card else { return };
        for screen in &self.screens {
            match Way::new(card, CLASS, screen, self.prepared.design, &self.prepared.layers) {
                Ok(way) => self.ways.push(way),
                Err(e) => {
                    note(&format!("no way in, only the end: {:08X}", e.code().0));
                    self.ways.clear();
                    return;
                }
            }
            watchdog::beat();
        }
        self.ways.iter().for_each(Way::raise);
        note(&format!("the way in is ready, after {} ms", began.elapsed().as_millis()));
    }

    /// The next picture of the way in; true once it's over.
    fn enter(&mut self) -> Result<bool, String> {
        let Some((t, still)) = self.entering else { return Ok(true) };
        let mut drew = None;
        for way in &self.ways {
            drew = way.draw(t, still).map_err(|e| format!("drawing the way in failed: {:08X}", e.code().0))?.or(drew);
        }
        let Some(ms) = drew else { return Ok(false) };
        self.pace.drew(ms, true);
        if self.ways.iter().all(|w| t >= w.seconds(still)) {
            return Ok(true);
        }
        let dt = self.stepped.elapsed().as_secs_f32().min(STEP);
        self.stepped = Instant::now();
        self.entering = Some((t + dt, still));
        Ok(false)
    }

    /// Off it goes, from the picture that's there.
    fn go_in(&mut self) {
        self.entering = Some((0.0, self.still));
        self.stepped = Instant::now();
        self.pace = Pace::default();
    }

    fn no_live(&mut self) {
        (self.live, self.desktop) = (0.0, None);
        self.panes.iter_mut().for_each(Pane::no_live);
    }

    /// Shows as much of the live wallpaper as it's time for.
    fn uncover(&mut self) {
        let Some(desktop) = self.desktop else { return };
        let much = self.live * self.live * (3.0 - 2.0 * self.live);
        if self.panes.iter_mut().filter(|p| p.main).any(|p| p.live(desktop, much).is_err()) {
            note("the live wallpaper can't be shown: its still stays");
            self.no_live();
        }
    }

    /// Whether the wallpaper may go on moving behind the design: the background
    /// app says it does, and there's nothing on the desktop but that. On any
    /// doubt it goes at once, and its still is there.
    fn peek(&mut self, folder: &Path) {
        let wait = if self.desktop.is_some() { PEEK } else { ASK };
        if !self.panes.iter().any(Pane::sees_through) || self.peeked.elapsed() < wait {
            return;
        }
        self.peeked = Instant::now();
        if self.known.again(folder) {
            self.due = Instant::now();
        }
        let mut say = behind::Say { up: self.flow.showing(), dark: self.dark, saver: self.saver, told: self.known.moves(), alone: true };
        // The desktop is looked at only when all else is well.
        let desktop = behind::may(say).is_ok().then(behind::only_wallpaper).flatten();
        say.alone = desktop.is_some();
        self.why_still = behind::may(say).err();
        if desktop == self.desktop {
            return;
        }
        match self.why_still {
            None => note(&format!("the wallpaper moves, {} ms after it showed", self.shown.elapsed().as_millis())),
            Some(why) => note(&format!("the wallpaper's still, not itself: {why}")),
        }
        self.no_live();
        self.desktop = desktop;
        self.due = Instant::now();
    }

    /// Once a second: what can change without a word. True if the picture did.
    fn look_around(&mut self, folder: &Path) -> bool {
        let told = self.known.again(folder);
        let (battery, saver) = power();
        let still = self.known.told.still || saver;
        let changed = told || battery != self.battery || still != self.still;
        self.battery = battery;
        self.saver = saver;
        self.still = still;
        changed
    }

    /// Anything that isn't to be shown ends it; the reason comes back.
    fn run(&mut self, folder: &Path) -> Result<&'static str, String> {
        // SAFETY: a timer of our own, for as long as the program runs.
        let timer = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.map_err(|_| "no timer")?;
        let mut locked = Some(true);
        let (mut asked, mut second) = (Instant::now(), Instant::now());
        let mut screens_due: Option<Instant> = None;
        let mut failed: Option<Instant> = None;
        loop {
            watchdog::beat();
            self.wait(timer);
            let news = pump();
            if let Some(why) = news.end {
                return Ok(why);
            }
            if !self.on.locks() && self.born.elapsed() > TRYING {
                return Ok("tried");
            }
            if !self.on.locks() && self.entering.is_none() && self.tried() {
                self.hold();
                // Settings comes to the front again, as it should.
                ON.set(Where::Lock);
                self.hide();
                self.go_in();
            }
            if self.entering.is_some() {
                if self.dark || self.ways.is_empty() || self.enter()? {
                    return Ok(if self.on.locks() { "unlocked" } else { "tried" });
                }
                if !self.on.locks() {
                    continue;
                }
            }
            if let Some(dark) = news.dark
                && dark != self.dark
            {
                self.dark = dark;
                note(if dark { "the display is off" } else { "the display is on" });
                self.ear.forget();
                self.due = Instant::now();
            }
            if news.screens {
                screens_due = Some(Instant::now() + SETTLE);
            }

            // What was pressed. With the display off a key only wakes it, and if
            // Windows goes to its PIN page that's seen for itself.
            let mut pressed = news.press.then(|| (By::Unseen, tick()));
            for (by, time, down) in news.pointers {
                self.signals.count(by);
                match self.ear.told(by, time, down) {
                    Heard::Press(by, at) => pressed = pressed.or(Some((by, at))),
                    Heard::Move => self.moved = Some(Instant::now()),
                }
            }
            match self.ear.look(tick(), last_input(), pointer()) {
                Some(Heard::Press(by, at)) => {
                    self.signals.count(by);
                    pressed = pressed.or(Some((by, at)));
                }
                Some(Heard::Move) => {
                    self.signals.moved += 1;
                    self.moved = Some(Instant::now());
                }
                None => {}
            }
            let now = self.born.elapsed();
            if let Some((by, at)) = pressed
                && !self.dark
                && self.flow.press(now) == Do::Open
            {
                self.pace.say("at rest");
                note(&format!("a press ({}), heard after {} ms: opening", by.say(), (tick().wrapping_sub(at) as i32).max(0)));
                self.opened = Some(Instant::now());
                self.pressed = Some(at);
                self.due = Instant::now();
            }

            if news.unlocked || news.locked {
                self.said = news.unlocked.then(Instant::now);
                let done = if news.unlocked { self.flow.unlocked(now) } else { self.flow.locked() };
                if let Do::End(why) = done {
                    return Ok(why);
                }
            }
            if self.on.locks() && (self.flow.waiting() || asked.elapsed() >= Duration::from_millis(500)) {
                asked = Instant::now();
                locked = self.on.locked();
            }
            let away = !self.flow.showing();
            // Windows says when, and is asked besides, in case it doesn't.
            if news.switched || (self.opened.is_some() && !away) || self.looked.elapsed() >= WAIT {
                self.looked = Instant::now();
                let was = std::mem::replace(&mut self.here, here());
                if self.here && !was {
                    self.came = Some(Instant::now());
                }
            }
            if news.switched {
                self.signals.switches += 1;
                if self.on.locks() {
                    note(&format!("another desktop is on the screen, Windows says: {}, {}", if self.here { "this one" } else { "not this one" }, self.how_far()));
                }
            }
            // On the desktop there's no PIN page to come: `tried` ends it.
            let done = if self.on.locks() { self.flow.look(now, &Seen { locked, here: self.here }) } else { Do::Nothing };
            match done {
                Do::End(why) => return Ok(why),
                Do::Gone => {
                    note(&format!("Windows went to its PIN page, {}", self.how_far()));
                    self.pace.say("the opening");
                    self.sum_up();
                    self.hold();
                    self.hide();
                }
                Do::Enter => {
                    let ago = |at: Option<Instant>| at.map_or("never".into(), |at| format!("{} ms ago", at.elapsed().as_millis()));
                    note(&format!("signed in: the desktop came {}, Windows' word {}", ago(self.came), ago(self.said)));
                    self.go_in();
                }
                Do::Show => {
                    note(if self.opened.is_some() && !away { "no PIN page came: showing again" } else { "Windows is back at its lock screen: showing again" });
                    self.pace.say("the opening");
                    self.signals.say();
                    self.look_around(folder);
                    // Over the same picture, so nothing shows between.
                    self.appear()?;
                    self.ways.clear();
                }
                Do::Open | Do::Nothing => {}
            }

            if second.elapsed() >= Duration::from_secs(1) {
                second = Instant::now();
                if setting(SPI_GETSCREENREADER) == Some(true) {
                    return Ok("a screen reader runs");
                }
                if self.look_around(folder) {
                    self.due = Instant::now();
                }
                if self.flow.showing() && !self.dark && self.on.locks() {
                    self.panes.iter().for_each(Pane::raise);
                }
            }
            if screens_due.is_some_and(|t| t <= Instant::now()) {
                screens_due = None;
                let now = layout(self.on);
                if now.is_empty() {
                    // None at all, for a moment: they come back.
                    screens_due = Some(Instant::now() + SETTLE);
                } else if now != self.screens {
                    note("the screens changed");
                    self.make()?;
                    if self.flow.showing() {
                        self.anew()?;
                    } else {
                        self.hold();
                    }
                }
            }
            self.peek(folder);
            if self.settling() {
                self.due = Instant::now();
            }
            if self.flow.showing() && !self.dark && self.due <= Instant::now() {
                self.step();
                if let Err(why) = self.picture(false) {
                    // A graphics driver that started again, as after sleep.
                    if failed.is_some_and(|t| t.elapsed() < AGAIN) {
                        return Err(why);
                    }
                    failed = Some(Instant::now());
                    note(&format!("{why}: trying again"));
                    self.card = None;
                    self.make()?;
                    self.anew()?;
                }
            }
        }
    }

    /// What stood behind the design, if it was to move and never did, and the
    /// signals that came.
    fn sum_up(&mut self) {
        if let Some(why) = self.why_still.filter(|_| self.desktop.is_none() && self.panes.iter().any(Pane::sees_through)) {
            note(&format!("at the end the wallpaper's still was there: {why}"));
        }
        self.signals.say();
    }

    /// A design being tried: its opening is over.
    fn tried(&self) -> bool {
        self.opening_at().is_some_and(|t| t >= self.opening_lasts() + TRIED.as_secs_f32() * OPENING_SPEED)
    }

    /// New windows take the old ones' place, where they were in time.
    fn anew(&mut self) -> Result<(), String> {
        self.picture(true)?;
        self.panes.iter().for_each(Pane::raise);
        Ok(())
    }

    /// Waits for a message, for the next picture, or for the next look at the
    /// input, and always less than the watchdog's patience.
    fn wait(&self, timer: HANDLE) {
        if self.entering.is_some() {
            turn(LISTEN);
            return;
        }
        let most = match () {
            () if self.dark => DARK,
            () if self.flow.showing() || self.flow.waiting() => LISTEN,
            () => WAIT,
        };
        let left = self.due.saturating_duration_since(Instant::now());
        let drawing = self.flow.showing() && !self.dark;
        let wait = if drawing { most.min(left) } else { most };
        if drawing && left.is_zero() {
            turn(most);
            return;
        }
        // SAFETY: handles of our own that outlive the call.
        unsafe {
            let at = -((wait.as_nanos() / 100).max(1) as i64);
            if SetWaitableTimer(timer, &at, 0, None, None, false).is_ok() {
                MsgWaitForMultipleObjectsEx(Some(&[timer]), most.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            } else {
                MsgWaitForMultipleObjectsEx(None, wait.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
}

// ------------------------------------------------------------- from the start

/// Whether Windows gave this program the right to stand above its lock screen,
/// and nothing more than the user's ordinary rights besides.
fn allowed() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: our own token, closed here.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let yes = start::flag(token, TokenUIAccess).is_ok_and(|f| f != 0) && start::flag(token, TokenElevation).is_ok_and(|f| f == 0);
        let _ = CloseHandle(token);
        yes
    }
}

/// Only one at a time: an older one that's leaving gets a moment to.
fn alone() -> bool {
    // SAFETY: a mutex held for as long as the program runs.
    unsafe {
        let Ok(mutex) = CreateMutexW(None, false, w!("Local\\NightSky-lock-window")) else { return false };
        matches!(WaitForSingleObject(mutex, 1000), WAIT_OBJECT_0 | WAIT_ABANDONED)
    }
}

/// A window that's never shown, for what Windows sends: the session, the
/// display, the screens, the mouse.
fn listen() -> Result<HWND, String> {
    // SAFETY: a window of our own, alive for as long as the program runs.
    unsafe {
        let module = GetModuleHandleW(None).map_err(|_| "no module")?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        if RegisterClassW(&class) == 0 {
            return Err("no window class".into());
        }
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("Project Night Sky lock screen"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None).map_err(|_| "no window")?;
        // Without these the state itself is asked, twice a second.
        if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION).is_err() {
            note("Windows won't say when it unlocks: asking it instead");
        }
        let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        // Each by itself, so that one Windows refuses doesn't cost the rest.
        for (page, usage, by) in POINTERS {
            let device = RAWINPUTDEVICE { usUsagePage: page, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
            if RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32).is_err() {
                note(&format!("no word from this pointer: {}", by.say()));
            }
        }
        // Kept until the program ends.
        if SetWinEventHook(EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH, None, Some(switched), 0, 0, WINEVENT_OUTOFCONTEXT).is_invalid() {
            note("Windows won't say when the desktop switches: asking it instead");
        }
        Ok(hwnd)
    }
}

fn shown(on: Where, folder: &Path, born: Instant) -> Result<&'static str, String> {
    if on == Where::Lock {
        if !allowed() {
            return Err("not started by Windows' own task".into());
        }
        if session::locked(WTS_CURRENT_SESSION) != Some(true) {
            return Ok("Windows says it isn't locked");
        }
        if setting(SPI_GETSCREENREADER) == Some(true) {
            return Ok("a screen reader runs");
        }
    }
    if !alone() {
        return Ok("another one is there already");
    }
    watchdog::beat();
    // The picture is read while the graphics get ready.
    let from = folder.to_path_buf();
    let reading = std::thread::Builder::new().spawn(move || pack::read_scene(&from)).map_err(|_| "no thread")?;
    listen()?;
    let card = Card::new().map_err(|e| format!("no graphics: {:08X}", e.code().0))?;
    watchdog::beat();
    let prepared = reading.join().map_err(|_| "reading the picture broke off")?.map_err(|why| format!("the picture was refused: {why}"))?;
    watchdog::beat();
    let now = Instant::now();
    let mut show = Show {
        on,
        born,
        known: Known::read(folder),
        prepared,
        card: Some(card),
        panes: Vec::new(),
        ways: Vec::new(),
        entering: None,
        said: None,
        came: None,
        screens: Vec::new(),
        flow: Flow::new(born.elapsed()),
        ear: Ear::default(),
        battery: None,
        still: false,
        saver: false,
        dark: false,
        shown: now,
        opened: None,
        pressed: None,
        signals: Signals::default(),
        here: true,
        looked: now,
        why_still: None,
        nudge: (0.0, 0.0),
        hint: 0.0,
        moved: None,
        live: 0.0,
        desktop: None,
        peeked: now,
        due: now,
        stepped: now,
        pace: Pace::default(),
    };
    show.look_around(folder);
    show.make()?;
    show.flow = Flow::new(born.elapsed());
    show.appear()?;
    let stands = match show.prepared.layers.ground {
        Ground::Own if show.prepared.design.shows_wallpaper() => "the wallpaper's still",
        Ground::Own => "its own scene",
        Ground::Wallpaper => "the wallpaper, which doesn't move",
        Ground::Clear => "the wallpaper's still, until it may move",
    };
    note(&format!("the first picture, {} ms after this program began: {} over {stands}, {} screens", born.elapsed().as_millis(), show.prepared.design.id(), show.panes.len()));
    let why = show.run(folder);
    show.pace.say(if show.entering.is_some() { "the way in" } else { "at the end" });
    if show.flow.showing() {
        show.sum_up();
    }
    why
}

/// Shows it until there's a reason not to; the program's exit code.
pub fn show(on: Where, folder: &Path, log: &Path, born: Instant) -> u32 {
    note::to(log.to_path_buf());
    ON.set(on);
    // SAFETY: made once, before any window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if !watchdog::start() {
        note("no watchdog, so no window");
        return 1;
    }
    match shown(on, folder, born) {
        Ok(why) => {
            note(&format!("ended: {why}"));
            0
        }
        Err(why) => {
            note(&format!("ended, with trouble: {why}"));
            1
        }
    }
}

/// Settings' "Try it" and the lock screen itself, from where they're prepared.
pub fn from_prepared(on: Where, born: Instant) -> u32 {
    let Some(folder) = place::prepared_folder().filter(|f| f.is_dir()) else { return NOWHERE };
    let from = if on == Where::Lock { folder.clone() } else { folder.join(place::TRY) };
    show(on, &from, &folder.join(place::SEEN), born)
}

#[cfg(test)]
mod tests {
    /// On whichever desktop the tests run, both ways of asking agree.
    #[test]
    fn the_desktop_on_the_screen_is_told_the_same_both_ways() {
        assert_eq!(super::here(), super::here_by_name());
    }

    #[test]
    fn no_keyboard_is_ever_asked_for() {
        assert!(super::POINTERS.iter().all(|p| (p.0, p.1) != (1, 6) && (p.0, p.1) != (1, 7) && p.0 != 7));
    }
}
