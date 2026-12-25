//! The idle screen: left alone for a while, the windows dissolve into the
//! live wallpaper and one large clock comes up in the theme's style, with the
//! weather and what plays. Any key, click, push of the pointer or turn of the
//! dial puts it away. It comes a little before Windows would put the display
//! out, and never over a video, a call, a presentation or a full-screen app.
//!
//! The wallpaper is Windows' own live picture of the desktop (a DWM
//! thumbnail), so Wallpaper Engine plays on in it and it costs next to
//! nothing. The clock is drawn once a minute; between, nothing runs but a
//! look at the input a few times a second, and only while it's up.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionTarget, IDCompositionVisual3};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE, DwmFlush, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetWindowRect, HWND_TOPMOST, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetCursor, SetPropW, SetWindowPos, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Interface, w};

use nightsky_theme::{ClockStyle, Theme};

use super::{Desk, clock, feed};
use crate::island::gfx::{Gfx, rect};

/// How it comes and goes, in ms.
const COMES: f32 = 900.0;
const GOES: f32 = 220.0;
/// How dark the wallpaper is under the clock.
const DIM: f32 = 0.42;
/// With nothing set and a display that never goes out.
const ALONE: Duration = Duration::from_secs(600);
/// How long before the display goes out.
const BEFORE: u32 = 60;
/// Something in the way: looked at again this much later.
const AGAIN: Duration = Duration::from_secs(20);
/// A knock on the desk moves the pointer a little; more than this wakes it.
const KNOCK: i32 = 8;

#[derive(Clone)]
pub struct Settings {
    pub on: bool,
    /// Minutes left alone; 0: a minute before the display goes out.
    pub after: u32,
    pub theme: Arc<Theme>,
    /// The desktop clock's style, over the theme's.
    pub style: Option<ClockStyle>,
    pub hour24: Option<bool>,
    /// Shown and gone at once, with no fade.
    pub calm: bool,
}

enum Tell {
    Settings(Box<Settings>),
    /// Now, whatever else (the action): again puts it away.
    Turn,
    Away,
}

/// What stands in its way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub locked: bool,
    pub dark: bool,
    pub remote: bool,
    /// An app has the screen to itself, or a presentation runs.
    pub taken: bool,
    /// A program keeps the display on: a video, a call.
    pub display_wanted: bool,
    /// Keep awake is on (which may leave the display to Windows).
    pub kept_awake: bool,
    pub mic: bool,
    pub camera: bool,
}

pub fn may_show(f: &Facts) -> bool {
    !(f.locked || f.dark || f.remote || f.taken || f.display_wanted || f.kept_awake || f.mic || f.camera)
}

/// How long to be left alone: `minutes` as set (0: none), and after how many
/// seconds the display goes out. Never so late that it wouldn't be seen.
pub fn wait_for(minutes: u32, display_out: Option<u32>) -> Duration {
    let seen = display_out.map(|s| Duration::from_secs(u64::from(s.saturating_sub(BEFORE).max(s / 2))));
    let set = (minutes > 0).then(|| Duration::from_secs(u64::from(minutes) * 60));
    match (set, seen) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => ALONE,
    }
}

static DARK: AtomicBool = AtomicBool::new(false);
static TOLD: Mutex<Option<Sender<Tell>>> = Mutex::new(None);
/// When the dial was last touched: it isn't input to Windows.
static DIAL: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn tell(t: Tell) {
    if let Some(tx) = TOLD.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        let _ = tx.send(t);
    }
}

/// Tells it the settings; the first time, its thread starts.
pub fn set(settings: Settings, desk: &Desk) {
    let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(tx) = told.as_ref() {
        let _ = tx.send(Tell::Settings(Box::new(settings)));
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let desk = desk.clone();
    if std::thread::Builder::new().name("nightsky-idle".into()).spawn(move || run(settings, &rx, &|on| desk.step_aside(super::Aside::Idle, on))).is_ok() {
        *told = Some(tx);
    }
}

/// Shows it now, or puts it away.
pub fn turn() {
    tell(Tell::Turn);
}

/// The session locked: it goes at once.
pub fn away() {
    tell(Tell::Away);
}

/// The display went out, or came back.
pub fn dark(on: bool) {
    if DARK.swap(on, Ordering::Relaxed) != on && on {
        tell(Tell::Away);
    }
}

/// Whether the display is off, as last heard.
pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// The dial was turned or pressed.
pub fn touched() {
    DIAL.store(now_ms(), Ordering::Relaxed);
}

/// How long you've been away from the keyboard, the pointer and the dial.
fn alone_for() -> Duration {
    let dial = now_ms().saturating_sub(DIAL.load(Ordering::Relaxed));
    Duration::from_millis(u64::from(nightsky_win::input::idle_ms()).min(dial))
}

fn facts() -> Facts {
    let heard = nightsky_win::privacy::read();
    Facts {
        locked: nightsky_win::power::session_locked(),
        dark: DARK.load(Ordering::Relaxed),
        remote: nightsky_win::idle::remote(),
        taken: crate::fullscreen::taken(nightsky_win::window::front()),
        display_wanted: nightsky_win::idle::display_wanted(),
        kept_awake: crate::app::awake::on(),
        mic: heard.mic,
        camera: heard.camera,
    }
}

/// Away this long, nobody sees the widgets step aside.
const QUIET: Duration = Duration::from_secs(60);

fn run(mut s: Settings, rx: &Receiver<Tell>, aside: &dyn Fn(bool)) {
    nightsky_win::window::real_pixels();
    // For the shell's wallpaper object, which names the screens.
    // SAFETY: this thread is ours and lives as long as the program.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    // Counted from now, not from before the dial was ever touched.
    touched();
    let mut looked = false;
    loop {
        let wait = wait_for(s.after, nightsky_win::idle::display_out_after());
        let alone = alone_for();
        // A minute away, once: a live item that has only its small preview
        // for a still gets a full one, with the widgets aside for a moment.
        looked &= alone >= QUIET;
        if s.on && !looked && alone >= QUIET && may_show(&facts()) {
            looked = true;
            let blurred = crate::wallpaper::engine_still::blurred();
            if !blurred.is_empty() {
                aside(true);
                std::thread::sleep(Duration::from_millis(120));
                crate::wallpaper::engine_still::sharpen(&blurred);
                aside(false);
            }
            // The rest of the library poses, until you're back.
            crate::wallpaper::pose::ask_library(usize::MAX, Some(std::sync::Arc::new(|| alone_for() >= QUIET)));
        }
        let left = wait.saturating_sub(alone).min(if looked { wait } else { QUIET.saturating_sub(alone) });
        let next = if !s.on {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else if alone >= wait {
            if may_show(&facts()) {
                show(&mut s, rx, aside);
                // The same stillness doesn't bring it back, nor try again at
                // once when it couldn't come up: only a new one does.
                touched();
                continue;
            }
            rx.recv_timeout(AGAIN)
        } else {
            rx.recv_timeout(left.max(Duration::from_secs(1)))
        };
        match next {
            Ok(Tell::Settings(new)) => s = *new,
            Ok(Tell::Turn) => {
                show(&mut s, rx, aside);
                touched();
            }
            Ok(Tell::Away) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// One screen of it.
struct Page {
    /// The clock and the dimming, over `back`: Windows lays a live picture
    /// over everything else in its window.
    hwnd: HWND,
    /// The live picture of the desktop.
    back: HWND,
    thumb: Option<isize>,
    size: (i32, i32),
    /// The part of the desktop's picture that's this screen.
    from: RECT,
    /// The main screen's has the clock; the others are dimmed only.
    clock: bool,
    gfx: Gfx,
    dcomp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual3,
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: our own picture and window, on the thread that made them.
        unsafe {
            if let Some(t) = self.thumb {
                let _ = DwmUnregisterThumbnail(t);
            }
            let _ = DestroyWindow(self.hwnd);
            let _ = DestroyWindow(self.back);
        }
    }
}

/// Up until something touches it.
fn show(s: &mut Settings, rx: &Receiver<Tell>, aside: &dyn Fn(bool)) {
    let pages = match pages() {
        Ok(p) if !p.is_empty() => p,
        Ok(_) => return,
        Err(e) => {
            crate::log::warn(format!("idle: it didn't come up ({e})"));
            return;
        }
    };
    let mut pages = pages;
    let mut drawn = draw_all(&mut pages, s, None);
    if drawn.is_none() {
        return;
    }
    crate::log::info("idle: up");
    // The desktop's own widgets step aside for the one clock.
    aside(true);
    WOKEN.with(|w| w.set(false));
    let mut at = POINT::default();
    // SAFETY: a plain query.
    let _ = unsafe { GetCursorPos(&mut at) };
    nightsky_win::idle::guard(true);
    nightsky_win::alt_tab::set_idle(true);
    let came = Instant::now();
    let dial = DIAL.load(Ordering::Relaxed);
    let mut opacity = 0.0f32;
    let mut lasting = true;
    for p in &pages {
        p.place();
    }
    while lasting {
        pump();
        let t = if s.calm { 1.0 } else { (came.elapsed().as_secs_f32() * 1000.0 / COMES).min(1.0) };
        let to = t * t * (3.0 - 2.0 * t);
        if to != opacity {
            opacity = to;
            pages.iter().for_each(|p| p.fade(opacity));
            // SAFETY: waits for the next frame.
            let _ = unsafe { DwmFlush() };
        } else {
            // SAFETY: waits for a message of ours, or a moment.
            unsafe { MsgWaitForMultipleObjectsEx(None, 120, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            drawn = draw_all(&mut pages, s, drawn);
            lasting = drawn.is_some();
        }
        while let Ok(t) = rx.try_recv() {
            match t {
                Tell::Settings(new) => {
                    // Switched off while it's up: it goes.
                    lasting &= new.on || !s.on;
                    *s = *new;
                    drawn = Some(Said::default());
                }
                Tell::Turn | Tell::Away => lasting = false,
            }
        }
        lasting &= !DARK.load(Ordering::Relaxed) && !woken(at, came, dial);
    }
    nightsky_win::idle::guard(false);
    aside(false);
    if !s.calm && !DARK.load(Ordering::Relaxed) && !nightsky_win::power::session_locked() {
        let (from, goes) = (opacity, Instant::now());
        while opacity > 0.0 {
            pump();
            opacity = from * (1.0 - (goes.elapsed().as_secs_f32() * 1000.0 / GOES).min(1.0));
            pages.iter().for_each(|p| p.fade(opacity));
            // SAFETY: waits for the next frame.
            let _ = unsafe { DwmFlush() };
        }
    }
    nightsky_win::alt_tab::set_idle(false);
    drop(pages);
    pump();
    crate::log::info("idle: gone");
}

thread_local! {
    static WOKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Something touched it since it came up: a click or the wheel on it, a key,
/// the dial, or the pointer pushed further than a knock.
fn woken(at: POINT, came: Instant, dial: u64) -> bool {
    if WOKEN.with(std::cell::Cell::get) || nightsky_win::idle::key_heard() || DIAL.load(Ordering::Relaxed) != dial {
        return true;
    }
    let mut now = POINT::default();
    // SAFETY: a plain query.
    let _ = unsafe { GetCursorPos(&mut now) };
    let moved = (now.x - at.x).abs().max((now.y - at.y).abs());
    // An admin window in front keeps its keys from the hook: input with the
    // pointer exactly where it was is one of them.
    let since = Duration::from_millis(u64::from(nightsky_win::input::idle_ms()));
    moved > KNOCK || (moved == 0 && since + Duration::from_millis(40) < came.elapsed())
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: this thread's own queue.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => WOKEN.with(|w| w.set(true)),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            // SAFETY: no pointer over the clock.
            unsafe { SetCursor(None) };
            return LRESULT(1);
        }
        _ => {}
    }
    // SAFETY: our own window.
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

fn pages() -> windows::core::Result<Vec<Page>> {
    // SAFETY: plain queries, and windows of this thread's own.
    unsafe {
        let desktop = FindWindowW(w!("Progman"), None)?;
        let mut whole = RECT::default();
        GetWindowRect(desktop, &mut whole)?;
        let main = nightsky_win::window::main_screen();
        let mut out = Vec::new();
        for screen in nightsky_win::window::screens() {
            let Some((r, scale)) = nightsky_win::window::screen_at(screen) else { continue };
            out.push(page(desktop, whole, r, screen == main, scale)?);
        }
        Ok(out)
    }
}

/// # Safety
/// On the thread that runs the window's loop.
unsafe fn page(desktop: HWND, whole: RECT, r: RECT, clock: bool, scale: f32) -> windows::core::Result<Page> {
    let (cx, cy) = (r.right - r.left, r.bottom - r.top);
    // SAFETY: our own class, window and composition.
    unsafe {
        let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: w!("NightSky-idle"), ..Default::default() };
        // Registered once; again it fails, and the first stands.
        RegisterClassW(&class);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window = || {
            let hwnd = CreateWindowExW(ex, w!("NightSky-idle"), w!("Project Night Sky idle screen"), WS_POPUP, r.left, r.top, cx, cy, None, None, Some(module.into()), None)?;
            // It isn't a full-screen app: the taskbar and Wallpaper Engine carry on.
            let _ = SetPropW(hwnd, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
            Ok::<HWND, windows::core::Error>(hwnd)
        };
        let back = window()?;
        let hwnd = match window() {
            Ok(h) => h,
            Err(e) => {
                let _ = DestroyWindow(back);
                return Err(e);
            }
        };
        let made = (|| {
            let gfx = Gfx::for_composition(cx.max(1) as u32, cy.max(1) as u32, scale, false)?;
            let dcomp: IDCompositionDesktopDevice = DCompositionCreateDevice2(&gfx.dxgi_device()?)?;
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual: IDCompositionVisual3 = dcomp.CreateVisual()?.cast()?;
            let chain = gfx.swapchain().ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            visual.SetContent(chain)?;
            visual.SetOpacity2(0.0)?;
            target.SetRoot(&visual)?;
            dcomp.Commit()?;
            Ok((gfx, dcomp, target, visual))
        })();
        let (gfx, dcomp, target, visual) = match made {
            Ok(m) => m,
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                let _ = DestroyWindow(back);
                return Err(e);
            }
        };
        let from = RECT { left: r.left - whole.left, top: r.top - whole.top, right: r.right - whole.left, bottom: r.bottom - whole.top };
        Ok(Page { hwnd, back, thumb: DwmRegisterThumbnail(back, desktop).ok(), size: (cx, cy), from, clock, gfx, dcomp, _target: target, visual })
    }
}

/// The words last drawn: drawn again only when they change.
#[derive(Clone, Debug, Default, PartialEq)]
struct Said {
    clock: clock::Words,
    /// What's under them: the weather, and what plays.
    lines: Vec<(&'static str, String)>,
}

fn said(s: &Settings) -> Said {
    let local = nightsky_win::locale::now();
    let h24 = s.hour24.unwrap_or_else(nightsky_win::locale::hour24);
    let feed = feed::now();
    let mut lines = Vec::new();
    if let Some((f, at)) = feed.sky.shown()
        && at.elapsed() < Duration::from_secs(6 * 3600)
    {
        lines.push((f.icon, format!("{}° · {}", f.temp_c, f.text)));
    }
    if let Some(p) = feed.playing.filter(|p| p.playing) {
        lines.push(("music", if p.artist.is_empty() { p.title } else { format!("{} · {}", p.title, p.artist) }));
    }
    Said { clock: clock::words(&local, h24, false), lines }
}

/// Draws every page whose words changed since `last`; none when it couldn't.
fn draw_all(pages: &mut [Page], s: &Settings, last: Option<Said>) -> Option<Said> {
    let now = said(s);
    if last.as_ref() == Some(&now) {
        return last;
    }
    for p in pages.iter_mut().filter(|p| p.clock || last.is_none()) {
        p.gfx.set_theme(s.theme.clone());
        let size = (p.size.0 as f32 / p.gfx.scale, p.size.1 as f32 / p.gfx.scale);
        p.gfx.begin();
        paint(&p.gfx, s, p.clock.then_some(&now), size);
        if let Err(e) = p.gfx.end() {
            crate::log::warn(format!("idle: it wasn't drawn ({e})"));
            return None;
        }
    }
    Some(now)
}

/// Where the clock goes on a screen of `size`: bottom left, as large as a
/// wall clock, a few pixels elsewhere each minute so nothing burns in.
fn clock_box(style: ClockStyle, size: (f32, f32), minute: u16) -> (f32, f32, f32, f32) {
    let (w, h) = clock::natural(style, false);
    let k = (size.0 * 0.36 / w).min(size.1 * 0.4 / h).max(0.4);
    let drift = (f32::from(minute % 5) - 2.0) * 3.0;
    (size.0 * 0.055 + drift, size.1 * 0.93 - h * k + drift * 0.5, w * k, h * k)
}

fn paint(g: &Gfx, s: &Settings, said: Option<&Said>, (w, h): (f32, f32)) {
    g.fill_round(rect(0.0, 0.0, w, h), 0.0, 0x000000, DIM);
    let Some(said) = said else { return };
    let style = s.style.unwrap_or(s.theme.clock_style);
    let minute = said.clock.minutes.parse().unwrap_or(0);
    let area = clock_box(style, (w, h), minute);
    let ink = 0xFFFFFF;
    let accent = accent_on(s.theme.widget_accent, ink, 0.08);
    clock::draw(g, style, &s.theme, &said.clock, area, &clock::Paint { ink, shadow: 0.6, accent, alpha: 1.0 });
    let size = (h * 0.021).clamp(13.0, 26.0);
    let Some(f) = g.format(&s.theme.font_ui, "Segoe UI Variable Text", 500, false, size, 0.0) else { return };
    let row = size * 2.1;
    let most = w * 0.36;
    for (i, (icon, line)) in said.lines.iter().rev().enumerate() {
        let y = area.1 + area.3 - row * (i as f32 + 1.0);
        let line = ellipsized(g, line, &f, most);
        let tw = g.width_of(&line, &f);
        let x = w * 0.945 - tw;
        g.left(&line, &f, rect(x + 1.0, y + 1.0, tw + 8.0, row), 0x000000, 0.5);
        g.left(&line, &f, rect(x, y, tw + 8.0, row), ink, 0.92);
        g.icon(icon, x - size * 1.1, y + row / 2.0, size * 1.15, accent, 1.0);
    }
}

impl Page {
    fn place(&self) {
        // The clock's last, so it's the upper one.
        for h in [self.back, self.hwnd] {
            // SAFETY: our own windows.
            let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE) };
        }
    }

    fn fade(&self, opacity: f32) {
        // SAFETY: our own picture and composition.
        unsafe {
            if let Some(t) = self.thumb {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE,
                    rcDestination: RECT { left: 0, top: 0, right: self.size.0, bottom: self.size.1 },
                    rcSource: self.from,
                    opacity: (opacity * 255.0).round() as u8,
                    fVisible: true.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(t, &props);
            }
            let _ = self.visual.SetOpacity2(opacity);
            let _ = self.dcomp.Commit();
        }
    }
}

/// The accent where it reads on `ground` (large type: 3:1), else moved
/// toward the ink until it does.
fn accent_on(accent: u32, ink: u32, ground: f32) -> u32 {
    for k in 0..=10 {
        let c = super::glide::mix(accent, ink, k as f32 / 10.0);
        if (nightsky_theme::luminance(c).max(ground) + 0.05) / (nightsky_theme::luminance(c).min(ground) + 0.05) >= 3.0 {
            return c;
        }
    }
    ink
}

/// `text`, cut with an ellipsis where it's still too wide.
fn ellipsized(g: &Gfx, text: &str, f: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat, w: f32) -> String {
    if g.size_of(text, f).0 <= w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect::<String>() + "…";
        if g.size_of(&s, f).0 <= w { lo = mid } else { hi = mid - 1 }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_string() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_before_the_display_goes_out_and_never_after() {
        let secs = |m, d| wait_for(m, d).as_secs();
        assert_eq!(secs(0, None), 600, "a display that never goes out");
        assert_eq!(secs(0, Some(300)), 240, "a minute before");
        assert_eq!(secs(0, Some(60)), 30, "a short one: half way");
        assert_eq!(secs(3, Some(600)), 180, "as set");
        assert_eq!(secs(20, Some(600)), 540, "set too late to be seen");
        assert_eq!(secs(20, None), 1200);
    }

    /// On the real screen, for a few seconds: up, its picture (Project Night Sky's own
    /// window, the whole screen) into `NIGHTSKY_PREVIEW_DIR`, and gone as it's
    /// told. Run by hand, with nobody at the keyboard.
    #[test]
    #[ignore = "live: covers the screen for a few seconds"]
    fn live_it_comes_up_and_goes() {
        use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject};
        use windows::Win32::UI::WindowsAndMessaging::WindowFromPoint;
        // Only with nobody at the keyboard.
        let asked = Instant::now();
        while nightsky_win::input::idle_ms() < 90_000 {
            assert!(asked.elapsed().as_secs() < 400, "somebody is at the keyboard");
            std::thread::sleep(Duration::from_secs(2));
        }
        nightsky_win::window::real_pixels();
        let theme = Arc::new(nightsky_theme::by_id(&std::env::var("NIGHTSKY_THEME").unwrap_or("graphite".into())));
        let style = std::env::var("NIGHTSKY_CLOCK").ok().and_then(|s| ClockStyle::parse(&s));
        feed::set_playing(Some(feed::Playing { title: "Night drive".into(), artist: "Somebody".into(), app: "App".into(), app_id: "a".into(), playing: true, position: None, duration: None, read: Instant::now(), art: None }));
        let (tx, rx) = std::sync::mpsc::channel();
        let up = std::thread::spawn(move || {
            nightsky_win::window::real_pixels();
            let mut s = Settings { on: true, after: 0, theme, style, hour24: None, calm: false };
            let asides = std::cell::RefCell::new(Vec::new());
            let began = Instant::now();
            show(&mut s, &rx, &|on| asides.borrow_mut().push(on));
            (began.elapsed(), asides.into_inner())
        });
        std::thread::sleep(Duration::from_millis(2200));
        let (r, _) = nightsky_win::window::screen_at(nightsky_win::window::main_screen()).unwrap();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        // SAFETY: reads the screen where only our own window is, into locals.
        let seen = unsafe {
            let own = |x, y| nightsky_win::focus::class(WindowFromPoint(POINT { x, y }).0 as isize) == "NightSky-idle";
            let spots: Vec<bool> = (0..20).flat_map(|i| (0..12).map(move |j| (i, j))).map(|(i, j)| own(r.left + w * (2 * i + 1) / 40, r.top + h * (2 * j + 1) / 24)).collect();
            let all = spots.iter().all(|o| *o);
            println!("ours at {} of {} spots", spots.iter().filter(|o| **o).count(), spots.len());
            all.then(|| {
                let screen = GetDC(None);
                let (dc, bitmap) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
                let was = SelectObject(dc, bitmap.into());
                BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).unwrap();
                SelectObject(dc, was);
                let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                let mut pixels = vec![0u8; (w * h * 4) as usize];
                GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                ReleaseDC(None, screen);
                pixels
            })
        };
        tx.send(Tell::Away).unwrap();
        let (lasted, asides) = up.join().unwrap();
        println!("up {} ms; the widgets stepped aside and back: {asides:?}", lasted.as_millis());
        if let (Some(dir), Some(mut pixels)) = (crate::island::strips::dir(), seen) {
            pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            crate::island::strips::save(&dir, "idle.png", &[crate::island::strips::Frame { pixels, ms: 0.0, mark: crate::island::strips::Mark::Still }], (w as u32, h as u32), 1, 1.0, 1, [0, 0, 0]);
        }
        assert_eq!(asides, [true, false]);
    }

    #[test]
    fn anything_going_on_keeps_it_away() {
        assert!(may_show(&Facts::default()));
        let f = Facts::default();
        for busy in [
            Facts { locked: true, ..f },
            Facts { dark: true, ..f },
            Facts { remote: true, ..f },
            Facts { taken: true, ..f },
            Facts { display_wanted: true, ..f },
            Facts { kept_awake: true, ..f },
            Facts { mic: true, ..f },
            Facts { camera: true, ..f },
        ] {
            assert!(!may_show(&busy), "{busy:?}");
        }
    }

    #[test]
    fn every_clock_fits_every_screen_and_moves_a_little() {
        for size in [(2048.0, 1280.0), (1280.0, 720.0), (1080.0, 1920.0), (3440.0, 1440.0)] {
            for style in ClockStyle::ALL {
                for minute in 0..5 {
                    let (x, y, w, h) = clock_box(style, size, minute);
                    assert!(x > 0.0 && y > 0.0 && x + w < size.0 && y + h < size.1, "{style:?} {size:?}");
                }
                assert_ne!(clock_box(style, size, 0), clock_box(style, size, 1));
            }
        }
    }
}
