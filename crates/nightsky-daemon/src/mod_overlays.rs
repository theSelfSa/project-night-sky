//! Mods' overlays: Project Night Sky draws what a mod describes (`nightsky.overlay`), in
//! layered windows of its own that never take focus, on a thread of their
//! own that starts with the first overlay. A mod never gets a window handle.
//!
//! An overlay over a window follows it through a WinEvent hook scoped to that
//! window's process, and hides while it's minimized or gone. Every overlay
//! hides while Quiet is on or a full-screen app or game is in front.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use nightsky_theme::Theme;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    ReleaseDC, SelectObject,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GW_HWNDPREV, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindow, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE, MSG, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WINEVENT_OUTOFCONTEXT, WM_APP, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::island::gfx::{Gfx, Offscreen, rect};
use crate::log;
use crate::mods::overlay::{Align, Anchor, Colour, Key, Order, Place, Prim, Region, Screen, Spec, Token};

enum Msg {
    Order(Order),
    Theme(Arc<Theme>),
    Hush(bool),
}

const WM_WAKE: u32 = WM_APP + 1;

/// The host's way in, once it runs, and its thread's id (to wake it).
static HOST: Mutex<Option<(Sender<Msg>, u32)>> = Mutex::new(None);
/// The theme overlays draw in, kept for a host that starts later.
static THEME: Mutex<Option<Arc<Theme>>> = Mutex::new(None);
static HUSHED: Mutex<bool> = Mutex::new(false);

/// What a mod asked for. The host starts with the first overlay opened.
pub fn order(o: Order) {
    send(Msg::Order(o));
}

/// The theme changed: overlays drawn in its colours are drawn again.
pub fn set_theme(theme: Arc<Theme>) {
    *THEME.lock().unwrap_or_else(|p| p.into_inner()) = Some(theme.clone());
    send(Msg::Theme(theme));
}

/// Quiet, or something full screen in front: every overlay hides until it ends.
pub fn hush(on: bool) {
    let mut hushed = HUSHED.lock().unwrap_or_else(|p| p.into_inner());
    if *hushed != on {
        *hushed = on;
        drop(hushed);
        send(Msg::Hush(on));
    }
}

fn send(m: Msg) {
    let mut host = HOST.lock().unwrap_or_else(|p| p.into_inner());
    if host.is_none() {
        if !matches!(m, Msg::Order(Order::Open { .. })) {
            return;
        }
        *host = start();
    }
    if let Some((tx, thread)) = host.as_ref() {
        if tx.send(m).is_err() {
            *host = None;
            return;
        }
        // SAFETY: wakes our own thread's message loop.
        let _ = unsafe { PostThreadMessageW(*thread, WM_WAKE, WPARAM(0), LPARAM(0)) };
    }
}

fn start() -> Option<(Sender<Msg>, u32)> {
    let (tx, rx) = channel();
    let (ready_tx, ready) = channel();
    let spawned = std::thread::Builder::new().name("nightsky-mod-overlays".into()).spawn(move || {
        // SAFETY: makes this thread's message queue before its id is handed out.
        unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let _ = ready_tx.send(windows::Win32::System::Threading::GetCurrentThreadId());
        }
        run(rx);
    });
    if let Err(e) = spawned {
        log::warn(format!("mod overlays unavailable: {e}"));
        return None;
    }
    let thread = ready.recv().ok()?;
    Some((tx, thread))
}

struct Overlay {
    hwnd: HWND,
    spec: Spec,
    shapes: Vec<Prim>,
    regions: Vec<Region>,
    /// The mod's wish; hidden anyway while hushed or its window is away.
    shown: bool,
    opacity: f32,
    /// Where it is on screen, in pixels, and its scale.
    at: Option<(i32, i32, i32, i32, f32)>,
    /// Drawn already for this size and scale.
    drawn: Option<(Offscreen, (i32, i32, u32))>,
}

#[derive(Default)]
struct Host {
    overlays: HashMap<Key, Overlay>,
    theme: Option<Arc<Theme>>,
    hushed: bool,
    /// Hooks on the processes of windows overlays follow.
    hooks: HashMap<u32, HWINEVENTHOOK>,
    foreground: Option<HWINEVENTHOOK>,
}

thread_local! {
    static STATE: RefCell<Host> = RefCell::new(Host::default());
}

fn run(rx: Receiver<Msg>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.theme = THEME.lock().unwrap_or_else(|p| p.into_inner()).clone();
        s.hushed = *HUSHED.lock().unwrap_or_else(|p| p.into_inner());
    });
    // SAFETY: one window class of ours, registered once on this thread.
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default().into(), lpszClassName: w!("NightSkyModOverlay"), ..Default::default() };
        RegisterClassW(&class);
    }
    let mut msg = MSG::default();
    // SAFETY: this thread's own message loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        if msg.hwnd.is_invalid() && msg.message == WM_WAKE {
            for m in rx.try_iter() {
                STATE.with(|s| s.borrow_mut().take(m));
            }
            continue;
        }
        // SAFETY: dispatching to our own windows.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

impl Host {
    fn take(&mut self, m: Msg) {
        match m {
            Msg::Theme(theme) => {
                self.theme = Some(theme);
                let keys: Vec<Key> = self.overlays.keys().cloned().collect();
                for key in keys {
                    if let Some(o) = self.overlays.get_mut(&key) {
                        o.drawn = None;
                    }
                    self.update(&key);
                }
            }
            Msg::Hush(on) => {
                self.hushed = on;
                let keys: Vec<Key> = self.overlays.keys().cloned().collect();
                for key in keys {
                    self.update(&key);
                }
            }
            Msg::Order(o) => self.order(o),
        }
    }

    fn order(&mut self, o: Order) {
        match o {
            Order::Open { key, spec } => {
                let Some(hwnd) = make_window(spec.clickable) else { return };
                self.overlays.insert(key.clone(), Overlay { hwnd, spec, shapes: Vec::new(), regions: Vec::new(), shown: true, opacity: 1.0, at: None, drawn: None });
                self.follow();
            }
            Order::Move { key, spec } => {
                if let Some(o) = self.overlays.get_mut(&key) {
                    o.spec = spec;
                }
                self.follow();
                self.update(&key);
            }
            Order::Present { key, shapes, regions } => {
                if let Some(o) = self.overlays.get_mut(&key) {
                    o.shapes = shapes;
                    o.regions = regions;
                    o.drawn = None;
                }
                self.update(&key);
            }
            Order::Show { key, on } => {
                if let Some(o) = self.overlays.get_mut(&key) {
                    o.shown = on;
                }
                self.update(&key);
            }
            Order::Opacity { key, opacity } => {
                if let Some(o) = self.overlays.get_mut(&key) {
                    o.opacity = opacity;
                    o.drawn = None;
                }
                self.update(&key);
            }
            Order::Close { key } => {
                if let Some(o) = self.overlays.remove(&key) {
                    // SAFETY: our own window.
                    let _ = unsafe { DestroyWindow(o.hwnd) };
                }
                self.follow();
            }
            Order::CloseAll { id } => {
                let keys: Vec<Key> = self.overlays.keys().filter(|(m, _)| *m == id).cloned().collect();
                for key in keys {
                    self.order(Order::Close { key });
                }
            }
        }
    }

    /// Hooks on exactly the processes whose windows overlays follow.
    fn follow(&mut self) {
        let wanted: Vec<u32> = self
            .overlays
            .values()
            .filter_map(|o| match o.spec.place {
                Place::Window { id, .. } => Some(nightsky_win::window::process_id(id)),
                _ => None,
            })
            .filter(|pid| *pid != 0)
            .collect();
        self.hooks.retain(|pid, hook| {
            let keep = wanted.contains(pid);
            if !keep {
                // SAFETY: a hook of ours.
                let _ = unsafe { UnhookWinEvent(*hook) };
            }
            keep
        });
        for pid in &wanted {
            if !self.hooks.contains_key(pid) {
                // SAFETY: an out-of-context hook on one process, called back on this thread.
                let hook = unsafe { SetWinEventHook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_window_event), *pid, 0, WINEVENT_OUTOFCONTEXT) };
                if !hook.is_invalid() {
                    self.hooks.insert(*pid, hook);
                }
            }
        }
        match (wanted.is_empty(), self.foreground) {
            (true, Some(hook)) => {
                // SAFETY: a hook of ours.
                let _ = unsafe { UnhookWinEvent(hook) };
                self.foreground = None;
            }
            (false, None) => {
                // SAFETY: as above; the window in front changing restacks window overlays.
                let hook = unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_window_event), 0, 0, WINEVENT_OUTOFCONTEXT) };
                self.foreground = (!hook.is_invalid()).then_some(hook);
            }
            _ => {}
        }
    }

    fn window_moved(&mut self, hwnd: isize, gone: bool) {
        let keys: Vec<Key> = self.overlays.iter().filter(|(_, o)| matches!(o.spec.place, Place::Window { id, .. } if id == hwnd || hwnd == 0)).map(|(k, _)| k.clone()).collect();
        for key in keys {
            if gone && let Some(o) = self.overlays.get_mut(&key) {
                o.shown = false;
            }
            self.update(&key);
        }
    }

    /// Puts an overlay where it belongs now, drawn, or hides it.
    fn update(&mut self, key: &Key) {
        let hushed = self.hushed || crate::fullscreen::busy();
        let Some(theme) = self.theme.clone() else { return };
        let Some(o) = self.overlays.get_mut(key) else { return };
        let place = if o.shown && !hushed { place(&o.spec) } else { None };
        let Some((x, y, w, h, scale)) = place else {
            if o.at.take().is_some() {
                // SAFETY: our own window.
                let _ = unsafe { ShowWindow(o.hwnd, SW_HIDE) };
            }
            return;
        };
        let size = (w, h, (scale * 100.0).round() as u32);
        if o.drawn.as_ref().map(|(_, s)| *s) != Some(size) || o.at.map(|a| (a.2, a.3)) != Some((w, h)) {
            o.drawn = None;
        }
        let first = o.at.is_none();
        if o.drawn.is_none() {
            let Ok(mut off) = Offscreen::new(w as u32, h as u32, scale) else { return };
            off.set_theme(theme.clone());
            let Ok(pixels) = off.render(|g| paint(g, &theme, &o.shapes)) else { return };
            if !put(o.hwnd, (x, y, w, h), &pixels, o.opacity) {
                return;
            }
            o.drawn = Some((off, size));
        } else if o.at.map(|a| (a.0, a.1)) != Some((x, y)) {
            // SAFETY: our own window, moved.
            let _ = unsafe { SetWindowPos(o.hwnd, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE) };
        }
        o.at = Some((x, y, w, h, scale));
        // A window's overlay sits just above that window; others above everything.
        let after = match o.spec.place {
            // SAFETY: plain queries.
            Place::Window { id, .. } => unsafe { GetWindow(HWND(id as _), GW_HWNDPREV) }.ok().filter(|above| *above != o.hwnd).unwrap_or(HWND_TOPMOST),
            _ => HWND_TOPMOST,
        };
        // SAFETY: our own window, shown without taking focus.
        unsafe {
            if first {
                let _ = ShowWindow(o.hwnd, SW_SHOWNOACTIVATE);
            }
            let _ = SetWindowPos(o.hwnd, Some(after), 0, 0, 0, 0, SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE);
        }
    }

    fn click(&self, hwnd: HWND, at: (i32, i32)) -> Option<(Key, String, f32, f32)> {
        let (key, o) = self.overlays.iter().find(|(_, o)| o.hwnd == hwnd)?;
        let (_, _, _, _, scale) = o.at?;
        let (x, y) = (at.0 as f32 / scale, at.1 as f32 / scale);
        let r = o.regions.iter().rev().find(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)?;
        Some((key.clone(), r.name.clone(), x - r.x, y - r.y))
    }
}

unsafe extern "system" fn on_window_event(_hook: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    if event == EVENT_SYSTEM_FOREGROUND {
        let _ = STATE.try_with(|s| {
            if let Ok(mut s) = s.try_borrow_mut() {
                s.window_moved(0, false);
            }
        });
        return;
    }
    // The window itself (OBJID_WINDOW, CHILDID_SELF), not a part of it.
    if object != 0 || child != 0 {
        return;
    }
    let _ = STATE.try_with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.window_moved(hwnd.0 as isize, event == EVENT_OBJECT_DESTROY);
        }
    });
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            // Only inside a region is the click ours; elsewhere it's for what's under.
            let (sx, sy) = ((l.0 & 0xFFFF) as u16 as i16 as i32, ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
            // Asked while the host is busy with this window: not ours this time.
            let inside = STATE.with(|s| {
                let Ok(s) = s.try_borrow() else { return false };
                s.overlays.values().find(|o| o.hwnd == hwnd).and_then(|o| o.at).is_some_and(|(x, y, ..)| s.click(hwnd, (sx - x, sy - y)).is_some())
            });
            LRESULT(if inside { HTCLIENT as isize } else { HTTRANSPARENT as isize })
        }
        WM_LBUTTONUP => {
            let at = ((l.0 & 0xFFFF) as u16 as i16 as i32, ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
            if let Some(((to, overlay), region, x, y)) = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.click(hwnd, at))) {
                crate::mods::tell(crate::mods::Event::OverlayClick { to, overlay, region, x, y });
            }
            LRESULT(0)
        }
        // SAFETY: the rest as Windows does it.
        _ => unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
}

fn make_window(clickable: bool) -> Option<HWND> {
    let mut ex = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
    if !clickable {
        ex |= WS_EX_TRANSPARENT;
    }
    // SAFETY: a window of our own class, on this thread.
    unsafe { CreateWindowExW(ex, w!("NightSkyModOverlay"), w!("Project Night Sky mod overlay"), WS_POPUP, 0, 0, 1, 1, None, None, None, None) }.ok()
}

/// Puts BGRA pixels on a layered window at `r`.
fn put(hwnd: HWND, r: (i32, i32, i32, i32), pixels: &[u8], opacity: f32) -> bool {
    let (x, y, w, h) = r;
    if pixels.len() < (w * h * 4) as usize {
        return false;
    }
    // SAFETY: a bitmap of our own filled within its size, put on our own
    // layered window; every GDI object let go of after.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            return false;
        };
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), (w * h * 4) as usize);
        let old = SelectObject(dc, bitmap.into());
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let ok = UpdateLayeredWindow(hwnd, Some(screen), Some(&POINT { x, y }), Some(&SIZE { cx: w, cy: h }), Some(dc), Some(&POINT::default()), windows::Win32::Foundation::COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        ok
    }
}

/// A screen's work area in pixels and its scale.
fn screen(which: Screen) -> Option<(RECT, f32)> {
    // SAFETY: plain queries.
    unsafe {
        let monitor: HMONITOR = match which {
            Screen::Primary => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
            Screen::Focus => MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY),
            Screen::Pointer => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
            }
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some((info.rcWork, dx.max(48) as f32 / 96.0))
    }
}

/// Where an overlay goes, in pixels, and the scale it's drawn at.
fn place(spec: &Spec) -> Option<(i32, i32, i32, i32, f32)> {
    match spec.place {
        Place::Window { id, inset } => {
            if !nightsky_win::window::exists(id) || nightsky_win::window::minimized(id) {
                return None;
            }
            let scale = nightsky_win::window_motion::scale_of(id);
            let (l, t, r, b) = nightsky_win::window::frame(id);
            let i = (inset * scale).round() as i32;
            let (w, h) = (r - l - 2 * i, b - t - 2 * i);
            (w > 0 && h > 0).then_some((l + i, t + i, w.min(8192), h.min(8192), scale))
        }
        Place::At { x, y, screen: which } => {
            let (work, scale) = screen(which)?;
            let (w, h) = sized(spec, &work, scale);
            Some((work.left + (x * scale).round() as i32, work.top + (y * scale).round() as i32, w, h, scale))
        }
        Place::Anchored { anchor, margin, screen: which } => {
            let (work, scale) = screen(which)?;
            let (w, h) = sized(spec, &work, scale);
            let m = (margin * scale).round() as i32;
            let (left, right) = (work.left + m, work.right - m - w);
            let (top, bottom) = (work.top + m, work.bottom - m - h);
            let mid_x = work.left + (work.right - work.left - w) / 2;
            let mid_y = work.top + (work.bottom - work.top - h) / 2;
            let (x, y) = match anchor {
                Anchor::TopLeft => (left, top),
                Anchor::Top => (mid_x, top),
                Anchor::TopRight => (right, top),
                Anchor::Left => (left, mid_y),
                Anchor::Centre => (mid_x, mid_y),
                Anchor::Right => (right, mid_y),
                Anchor::BottomLeft => (left, bottom),
                Anchor::Bottom => (mid_x, bottom),
                Anchor::BottomRight => (right, bottom),
            };
            Some((x, y, w, h, scale))
        }
    }
}

/// Its size in pixels, at most the screen's.
fn sized(spec: &Spec, work: &RECT, scale: f32) -> (i32, i32) {
    let w = ((spec.w * scale).round() as i32).clamp(1, (work.right - work.left).max(1));
    let h = ((spec.h * scale).round() as i32).clamp(1, (work.bottom - work.top).max(1));
    (w, h)
}

/// A colour as the theme has it now.
pub fn colour(theme: &Theme, c: Colour) -> (u32, f32) {
    match c {
        Colour::Rgb(rgb, alpha) => (rgb, alpha),
        Colour::Token(t) => match t {
            Token::Ink => (theme.ink, 1.0),
            Token::Ink2 => (theme.soft, 1.0),
            Token::Surface => (theme.screen, theme.screen_opacity.clamp(0.86, 1.0)),
            Token::Line => (theme.line_strong, 1.0),
            Token::Accent | Token::Warn => (theme.accent, 1.0),
            Token::Good => (theme.good, 1.0),
            Token::Signal => (theme.signal, 1.0),
        },
    }
}

/// Draws an overlay's shapes, in order. Also what the pictures in tests use.
pub fn paint(g: &Gfx, theme: &Theme, shapes: &[Prim]) {
    use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};
    g.begin();
    for p in shapes {
        match p {
            Prim::Rect { x, y, w, h, radius, fill, stroke, width } => {
                if let Some(c) = fill {
                    let (rgb, a) = colour(theme, *c);
                    g.fill_round(rect(*x, *y, *w, *h), *radius, rgb, a);
                }
                if let Some(c) = stroke {
                    let (rgb, a) = colour(theme, *c);
                    let half = width / 2.0;
                    g.stroke_round(rect(x + half, y + half, (w - width).max(0.0), (h - width).max(0.0)), (radius - half).max(0.0), rgb, a, *width);
                }
            }
            Prim::Line { x1, y1, x2, y2, colour: c, width } => {
                let (rgb, a) = colour(theme, *c);
                g.line((*x1, *y1), (*x2, *y2), rgb, a, *width);
            }
            Prim::Text { x, y, text, size, weight, mono, align, max_w, colour: c } => {
                let face = if *mono { &theme.font_mono } else { &theme.font_ui };
                let Some(format) = g.format(face, if *mono { "Consolas" } else { "Segoe UI" }, *weight, false, *size, 0.0) else { continue };
                let (rgb, a) = colour(theme, *c);
                let w = max_w.unwrap_or(4096.0);
                let (left, how) = match align {
                    Align::Left => (*x, DWRITE_TEXT_ALIGNMENT_LEADING),
                    Align::Centre => (x - w / 2.0, DWRITE_TEXT_ALIGNMENT_CENTER),
                    Align::Right => (x - w, DWRITE_TEXT_ALIGNMENT_TRAILING),
                };
                g.text(text, &format, rect(left, *y, w, size * 1.6), rgb, a, how);
            }
            Prim::Icon { x, y, name, size, colour: c } => {
                let (rgb, a) = colour(theme, *c);
                // `icon` centres on its point; a mod gives the top left.
                g.icon(name, x + size / 2.0, y + size / 2.0, *size, rgb, a);
            }
            Prim::Ring { x, y, radius, value, width, colour: c, track } => {
                if let Some(t) = track {
                    let (rgb, a) = colour(theme, *t);
                    arc(g, (*x, *y), *radius, 1.0, *width, rgb, a);
                }
                let (rgb, a) = colour(theme, *c);
                arc(g, (*x, *y), *radius, value.clamp(0.0, 1.0), *width, rgb, a);
            }
        }
    }
}

/// An arc from the top, clockwise, `part` of the way round, in short lines.
fn arc(g: &Gfx, centre: (f32, f32), radius: f32, part: f32, width: f32, rgb: u32, alpha: f32) {
    if part <= 0.0 {
        return;
    }
    let steps = ((96.0 * part).ceil() as usize).max(2);
    let at = |i: usize| {
        let angle = std::f32::consts::TAU * part * i as f32 / steps as f32 - std::f32::consts::FRAC_PI_2;
        (centre.0 + radius * angle.cos(), centre.1 + radius * angle.sin())
    };
    for i in 0..steps {
        g.line(at(i), at(i + 1), rgb, alpha, width);
    }
}
