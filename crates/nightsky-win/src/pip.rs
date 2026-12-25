//! One window's live picture, small and above the others: picture in picture
//! for any app. Windows draws the picture itself (a DWM thumbnail), so it
//! costs next to nothing, and plays on while its window is covered or on
//! another desktop.
//!
//! Drag it and it springs to the nearest corner, thrown ones further; the
//! wheel sizes it; a click brings its window to the front, a double click
//! puts the picture away too. With the pointer on it, a thin bar at the top
//! has its name and a cross.

use std::cell::RefCell;
use std::sync::Mutex;
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmFlush, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FONT_CLIP_PRECISION,
    FONT_OUTPUT_PRECISION, FONT_QUALITY, FW_NORMAL, FillRect, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, GetCursorPos, GetMessageW, GetWindowRect, HWND_TOPMOST, IDC_ARROW,
    IsWindow, LoadCursorW, MA_NOACTIVATE, MSG, OBJID_WINDOW, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
    ShowWindow, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_QUIT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// Its window went, or the picture is to go.
const WM_AWAY: u32 = WM_APP + 1;
/// Its window changed its size.
const WM_SIZED: u32 = WM_APP + 2;

/// Room between the picture and the screen's edges, in DIPs.
const EDGE: f32 = 20.0;
/// The bar over it, in DIPs.
const BAR: f32 = 30.0;
/// Its longer side, in DIPs: the least, and the most as a part of the screen.
const LEAST: f32 = 180.0;
const MOST: f32 = 0.6;
const FIRST: f32 = 440.0;
/// How far a press may move and still be a click, in DIPs.
const CLICK: f32 = 5.0;

/// The picture up now: its window, and the window it shows.
static UP: Mutex<Option<(isize, isize)>> = Mutex::new(None);

/// The window whose picture is up.
pub fn showing() -> Option<isize> {
    UP.lock().unwrap_or_else(|p| p.into_inner()).map(|(_, source)| source)
}

/// Puts the picture away, if one is up.
pub fn close() -> bool {
    let up = *UP.lock().unwrap_or_else(|p| p.into_inner());
    // SAFETY: a post to a window of ours; one that has gone refuses it.
    up.is_some_and(|(own, _)| unsafe { PostMessageW(Some(HWND(own as *mut _)), WM_AWAY, WPARAM(0), LPARAM(0)) }.is_ok())
}

/// Shows `source` as a small live picture in the corner nearest to it, its
/// edge in `edge` (0xRRGGBB); the one up before goes. `still`: no springs.
pub fn show(source: isize, edge: u32, still: bool) -> Result<(), String> {
    close();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("nightsky-pip".into())
        .spawn(move || run(source, edge, still, &tell))
        .map_err(|e| e.to_string())?;
    told.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or_else(|_| Err("It didn't come up".into()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Box2 {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// The size of a picture `long` on its longer side, in the source's shape,
/// within `room`.
fn sized(source: (f32, f32), long: f32, room: (f32, f32)) -> (f32, f32) {
    let (sw, sh) = (source.0.max(1.0), source.1.max(1.0));
    let k = (long / sw.max(sh)).min(room.0 / sw).min(room.1 / sh);
    ((sw * k).round().max(1.0), (sh * k).round().max(1.0))
}

/// Where a picture let go at `at` with speed `v` (pixels a second) comes to
/// rest: the corner of `work` nearest to where it was heading.
fn corner(at: (f32, f32), v: (f32, f32), size: (f32, f32), work: Box2, edge: f32) -> (f32, f32) {
    // As far as it would glide, slowing down evenly.
    const GLIDE: f32 = 0.18;
    let mid = (at.0 + v.0 * GLIDE + size.0 / 2.0, at.1 + v.1 * GLIDE + size.1 / 2.0);
    let x = if mid.0 < work.x + work.w / 2.0 { work.x + edge } else { work.x + work.w - edge - size.0 };
    let y = if mid.1 < work.y + work.h / 2.0 { work.y + edge } else { work.y + work.h - edge - size.1 };
    (x, y)
}

/// One coordinate on a spring that lands without overshoot, whatever the time
/// between frames.
#[derive(Clone, Copy, Debug, Default)]
struct Glide {
    x: f32,
    v: f32,
    to: f32,
}

impl Glide {
    const W: f32 = 16.0;

    fn step(&mut self, dt: f32) {
        let (d, e) = (self.x - self.to, (-Self::W * dt).exp());
        let c = self.v + Self::W * d;
        self.x = self.to + (d + c * dt) * e;
        self.v = (self.v - Self::W * c * dt) * e;
        if self.rests() {
            (self.x, self.v) = (self.to, 0.0);
        }
    }

    fn rests(&self) -> bool {
        (self.x - self.to).abs() < 0.4 && self.v.abs() < 12.0
    }
}

/// Held: where on the picture, where the press was, and whether it moved.
type Held = ((i32, i32), (i32, i32), bool);

struct Pip {
    hwnd: HWND,
    source: isize,
    thumb: isize,
    still: bool,
    /// Its longer side, in DIPs.
    long: f32,
    x: Glide,
    y: Glide,
    size: (f32, f32),
    held: Option<Held>,
    /// The pointer's last places while held, to throw it.
    trail: Vec<(Instant, (i32, i32))>,
    over: bool,
    title: Vec<u16>,
}

thread_local! {
    static PIP: RefCell<Option<Pip>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Pip) -> R) -> Option<R> {
    PIP.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

fn run(source: isize, edge: u32, still: bool, tell: &std::sync::mpsc::Sender<Result<(), String>>) {
    // SAFETY: a window of this thread's own, its loop, and hooks and a
    // thumbnail let go before the thread ends.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (hwnd, thumb) = match open(source, edge) {
            Ok(made) => made,
            Err(why) => {
                let _ = tell.send(Err(why));
                return;
            }
        };
        let title = crate::focus::title(source).encode_utf16().collect();
        PIP.with(|p| *p.borrow_mut() = Some(Pip { hwnd, source, thumb, still, long: FIRST, x: Glide::default(), y: Glide::default(), size: (1.0, 1.0), held: None, trail: Vec::new(), over: false, title }));
        let _ = with(Pip::first_place);
        *UP.lock().unwrap_or_else(|p| p.into_inner()) = Some((hwnd.0 as isize, source));
        let pid = crate::window::process_id(source);
        let hooks = [EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE].map(|e| SetWinEventHook(e, e, None, Some(heard), pid, 0, WINEVENT_OUTOFCONTEXT));
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = tell.send(Ok(()));
        let mut last = Instant::now();
        let mut msg = MSG::default();
        loop {
            if with(|p| p.moving()).unwrap_or(false) {
                let mut quit = false;
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    DispatchMessageW(&msg);
                }
                if quit {
                    break;
                }
                let _ = DwmFlush();
                let dt = last.elapsed().as_secs_f32().min(0.05);
                last = Instant::now();
                let _ = with(|p| p.step(dt));
            } else {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    break;
                }
                last = Instant::now();
                DispatchMessageW(&msg);
            }
        }
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        let _ = DwmUnregisterThumbnail(thumb);
        PIP.with(|p| *p.borrow_mut() = None);
        let mut up = UP.lock().unwrap_or_else(|p| p.into_inner());
        if up.is_some_and(|(own, _)| own == hwnd.0 as isize) {
            *up = None;
        }
    }
}

unsafe fn open(source: isize, edge: u32) -> Result<(HWND, isize), String> {
    let text = |e: windows::core::Error| e.message();
    // SAFETY: (for the caller) on the thread that runs the window's loop.
    unsafe {
        let source = HWND(source as *mut _);
        if !IsWindow(Some(source)).as_bool() {
            return Err("There's no window in front".into());
        }
        let module = GetModuleHandleW(None).map_err(text)?;
        let class = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: module.into(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("NightSky-pip"), ..Default::default() };
        // Registered once; again it fails, and the first stands.
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("NightSky-pip"), w!("Project Night Sky picture in picture"), WS_POPUP, 0, 0, 10, 10, None, None, Some(module.into()), None).map_err(text)?;
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), 4);
        let edge = COLORREF((edge & 0xFF) << 16 | edge & 0xFF00 | (edge >> 16) & 0xFF);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&raw const edge).cast(), 4);
        match DwmRegisterThumbnail(hwnd, source) {
            Ok(t) => Ok((hwnd, t)),
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                Err(text(e))
            }
        }
    }
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    let _ = with(|p| {
        if p.source == hwnd.0 as isize {
            // SAFETY: a post to our own window.
            let _ = unsafe { PostMessageW(Some(p.hwnd), if event == EVENT_OBJECT_DESTROY { WM_AWAY } else { WM_SIZED }, WPARAM(0), LPARAM(0)) };
        }
    });
}

impl Pip {
    fn scale(&self) -> f32 {
        // SAFETY: a plain query.
        unsafe { GetDpiForWindow(self.hwnd) }.max(48) as f32 / 96.0
    }

    /// The free part of the screen the picture (or at first its source) is on.
    fn work(&self, of: HWND) -> Box2 {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: fills a local.
        unsafe {
            let _ = GetMonitorInfoW(MonitorFromWindow(of, MONITOR_DEFAULTTONEAREST), &mut info);
        }
        let r = info.rcWork;
        Box2 { x: r.left as f32, y: r.top as f32, w: (r.right - r.left) as f32, h: (r.bottom - r.top) as f32 }
    }

    fn source_size(&self) -> (f32, f32) {
        // SAFETY: a plain query on our own thumbnail.
        let s = unsafe { DwmQueryThumbnailSourceSize(self.thumb) }.unwrap_or(SIZE { cx: 16, cy: 9 });
        (s.cx as f32, s.cy as f32)
    }

    fn fit(&mut self, work: Box2) {
        let s = self.scale();
        self.size = sized(self.source_size(), self.long * s, (work.w * MOST, work.h * MOST));
    }

    fn first_place(&mut self) {
        let source = HWND(self.source as *mut _);
        let work = self.work(source);
        // On the source's screen first, so its scale is that screen's.
        // SAFETY: our own window, not shown yet.
        let _ = unsafe { SetWindowPos(self.hwnd, None, work.x as i32, work.y as i32, 10, 10, SWP_NOACTIVATE | SWP_NOZORDER) };
        self.fit(work);
        // Bottom right, where nothing of the app's own usually is.
        let at = corner((work.x + work.w, work.y + work.h), (0.0, 0.0), self.size, work, EDGE * self.scale());
        self.x = Glide { x: at.0, v: 0.0, to: at.0 };
        self.y = Glide { x: at.1, v: 0.0, to: at.1 };
        self.place();
    }

    /// To its corner again, for a new size or a screen that changed.
    fn settle(&mut self, v: (f32, f32)) {
        let work = self.work(self.hwnd);
        let was = self.size;
        self.fit(work);
        let at = (self.x.x + (was.0 - self.size.0) / 2.0, self.y.x + (was.1 - self.size.1) / 2.0);
        let to = corner(at, v, self.size, work, EDGE * self.scale());
        (self.x.to, self.y.to) = to;
        if was != self.size {
            // Sized in place: it keeps the corner it's in, not its top left.
            (self.x.x, self.y.x) = (if to.0 > work.x + work.w / 2.0 - self.size.0 / 2.0 { self.x.x + was.0 - self.size.0 } else { self.x.x }, if to.1 > work.y + work.h / 2.0 - self.size.1 / 2.0 { self.y.x + was.1 - self.size.1 } else { self.y.x });
        }
        (self.x.v, self.y.v) = v;
        if self.still {
            (self.x.x, self.y.x, self.x.v, self.y.v) = (to.0, to.1, 0.0, 0.0);
        }
        self.place();
    }

    fn moving(&self) -> bool {
        self.held.is_none() && !(self.x.rests() && self.y.rests())
    }

    fn step(&mut self, dt: f32) {
        if self.moving() {
            self.x.step(dt);
            self.y.step(dt);
            self.place();
        }
    }

    fn place(&self) {
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        // SAFETY: our own window.
        let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), self.x.x.round() as i32, self.y.x.round() as i32, w, h, SWP_NOACTIVATE) };
        self.picture();
    }

    fn bar(&self) -> i32 {
        if self.over { (BAR * self.scale()).round() as i32 } else { 0 }
    }

    /// The live picture filling the window, under the bar while that's up:
    /// what the bar covers is cut off it, so nothing is squeezed.
    fn picture(&self) {
        let (w, h, bar) = (self.size.0 as i32, self.size.1 as i32, self.bar());
        let (sw, sh) = self.source_size();
        let cut = (sh * bar as f32 / self.size.1.max(1.0)).round() as i32;
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT { left: 0, top: bar, right: w, bottom: h },
            rcSource: RECT { left: 0, top: cut, right: sw as i32, bottom: sh as i32 },
            opacity: 255,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
        };
        // SAFETY: our own thumbnail, live while this is.
        let _ = unsafe { DwmUpdateThumbnailProperties(self.thumb, &props) };
    }

    fn hover(&mut self, over: bool) {
        if self.over != over {
            self.over = over;
            self.picture();
            // SAFETY: our own window.
            let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
        }
    }

    /// The cross at the end of the bar.
    fn on_cross(&self, x: i32, y: i32) -> bool {
        let bar = self.bar();
        bar > 0 && y < bar && x >= self.size.0 as i32 - bar * 5 / 4
    }

    fn paint(&self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: between BeginPaint and EndPaint on our own window; what's
        // made here is deleted here.
        unsafe {
            let dc = BeginPaint(self.hwnd, &mut ps);
            let whole = RECT { left: 0, top: 0, right: self.size.0 as i32, bottom: self.size.1 as i32 };
            let dark = CreateSolidBrush(COLORREF(0x0016_0B08));
            FillRect(dc, &whole, dark);
            let _ = DeleteObject(dark.into());
            let bar = self.bar();
            if bar > 0 {
                let font = CreateFontW(-(13.0 * self.scale()) as i32, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET, FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0, w!("Segoe UI"));
                let before = SelectObject(dc, font.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0x00FA_F5F3));
                let pad = bar / 3;
                let mut name = RECT { left: pad, top: 0, right: whole.right - bar * 5 / 4, bottom: bar };
                DrawTextW(dc, &mut self.title.clone(), &mut name, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let mut cross = RECT { left: whole.right - bar * 5 / 4, top: 0, right: whole.right, bottom: bar };
                DrawTextW(dc, &mut [0x2715u16], &mut cross, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                SelectObject(dc, before);
                let _ = DeleteObject(font.into());
            }
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

/// How fast the pointer went over its last moments, in pixels a second.
fn thrown(trail: &[(Instant, (i32, i32))], now: Instant) -> (f32, f32) {
    const LAST: f32 = 0.08;
    let recent: Vec<_> = trail.iter().filter(|(t, _)| now.saturating_duration_since(*t).as_secs_f32() <= LAST).collect();
    let (Some(a), Some(b)) = (recent.first(), recent.last()) else { return (0.0, 0.0) };
    let dt = b.0.saturating_duration_since(a.0).as_secs_f32();
    if dt < 0.004 { (0.0, 0.0) } else { ((b.1.0 - a.1.0) as f32 / dt, (b.1.1 - a.1.1) as f32 / dt) }
}

fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: fills a local.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

fn at(l: LPARAM) -> (i32, i32) {
    (i32::from(l.0 as i16), i32::from((l.0 >> 16) as i16))
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the window procedure of our own class, on its own thread.
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT if with(|p| p.paint()).is_some() => return LRESULT(0),
            WM_LBUTTONDOWN => {
                let on = with(|p| {
                    if p.on_cross(at(lp).0, at(lp).1) {
                        return true;
                    }
                    let now = pointer();
                    p.held = Some((at(lp), now, false));
                    p.trail = vec![(Instant::now(), now)];
                    false
                });
                if on == Some(true) {
                    let _ = DestroyWindow(hwnd);
                } else {
                    SetCapture(hwnd);
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let _ = with(|p| {
                    if !p.over {
                        let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                        let _ = TrackMouseEvent(&mut t);
                        p.hover(true);
                    }
                    let Some((grip, from, moved)) = p.held else { return };
                    let now = pointer();
                    let far = CLICK * p.scale();
                    if !moved && ((now.0 - from.0) as f32).hypot((now.1 - from.1) as f32) < far {
                        return;
                    }
                    p.held = Some((grip, from, true));
                    p.trail.push((Instant::now(), now));
                    if p.trail.len() > 32 {
                        p.trail.remove(0);
                    }
                    let to = ((now.0 - grip.0) as f32, (now.1 - grip.1) as f32);
                    p.x = Glide { x: to.0, v: 0.0, to: to.0 };
                    p.y = Glide { x: to.1, v: 0.0, to: to.1 };
                    p.place();
                });
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let clicked = with(|p| {
                    let held = p.held.take();
                    match held {
                        Some((_, _, true)) => {
                            let v = thrown(&p.trail, Instant::now());
                            p.settle(v);
                            None
                        }
                        Some(_) => Some(p.source),
                        None => None,
                    }
                })
                .flatten();
                let _ = ReleaseCapture();
                if let Some(source) = clicked {
                    crate::focus::bring_forward(source);
                }
                return LRESULT(0);
            }
            WM_CAPTURECHANGED => {
                // Taken away mid-drag: it goes to its corner from there.
                let _ = with(|p| {
                    if p.held.take().is_some_and(|h| h.2) {
                        p.settle((0.0, 0.0));
                    }
                });
                return LRESULT(0);
            }
            WM_LBUTTONDBLCLK | WM_MBUTTONUP | WM_AWAY => {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                let _ = with(|p| p.hover(false));
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let notches = f32::from((wp.0 >> 16) as i16) / 120.0;
                let _ = with(|p| {
                    let work = p.work(p.hwnd);
                    let most = work.w.max(work.h) * MOST / p.scale();
                    p.long = (p.long * 1.1f32.powf(notches)).clamp(LEAST, most.max(LEAST));
                    p.settle((0.0, 0.0));
                    let _ = InvalidateRect(Some(hwnd), None, false);
                });
                return LRESULT(0);
            }
            WM_SIZED | WM_DISPLAYCHANGE => {
                let _ = with(|p| {
                    let was = p.size;
                    let work = p.work(p.hwnd);
                    let now = sized(p.source_size(), p.long * p.scale(), (work.w * MOST, work.h * MOST));
                    if (now != was || msg == WM_DISPLAYCHANGE) && p.held.is_none() {
                        p.settle((0.0, 0.0));
                    }
                });
                return LRESULT(0);
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// Where the picture is on the screen (for tests).
pub fn place() -> Option<(i32, i32, i32, i32)> {
    let own = UP.lock().unwrap_or_else(|p| p.into_inner()).map(|(own, _)| own)?;
    let mut r = RECT::default();
    // SAFETY: fills a local.
    unsafe { GetWindowRect(HWND(own as *mut _), &mut r) }.ok()?;
    Some((r.left, r.top, r.right, r.bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Box2 = Box2 { x: 100.0, y: 0.0, w: 1600.0, h: 1000.0 };

    #[test]
    fn it_keeps_the_windows_shape() {
        assert_eq!(sized((1600.0, 900.0), 400.0, (900.0, 600.0)), (400.0, 225.0));
        assert_eq!(sized((500.0, 1000.0), 400.0, (900.0, 600.0)), (200.0, 400.0));
        let (w, h) = sized((3000.0, 300.0), 4000.0, (900.0, 600.0));
        assert!(w <= 900.0 && h == 90.0, "within the screen: {w} {h}");
        assert_eq!(sized((0.0, 0.0), 400.0, (900.0, 600.0)), (400.0, 400.0), "a window with no size yet");
    }

    #[test]
    fn it_rests_in_the_corner_it_was_heading_for() {
        let size = (400.0, 200.0);
        let go = |at, v| corner(at, v, size, WORK, 20.0);
        assert_eq!(go((200.0, 100.0), (0.0, 0.0)), (120.0, 20.0));
        assert_eq!(go((1200.0, 700.0), (0.0, 0.0)), (1280.0, 780.0));
        // Let go on the left, thrown to the right.
        assert_eq!(go((200.0, 100.0), (6000.0, 0.0)), (1280.0, 20.0));
        assert_eq!(go((200.0, 100.0), (900.0, 0.0)), (120.0, 20.0), "a slow push isn't a throw");
    }

    #[test]
    fn it_lands_without_going_past_at_any_frame_rate() {
        for hz in [30.0, 60.0, 240.0] {
            let mut g = Glide { x: 0.0, v: 0.0, to: 800.0 };
            let mut last = 0.0;
            let mut frames = 0;
            while !g.rests() {
                g.step(1.0 / hz);
                assert!(g.x >= last && g.x <= 800.0, "{hz}: {}", g.x);
                last = g.x;
                frames += 1;
                assert!(frames < 400);
            }
            assert_eq!(g.x, 800.0);
            assert!((0.2..0.8).contains(&(frames as f32 / hz)), "{hz}: {frames}");
        }
    }

    #[test]
    fn a_throw_is_the_pointers_last_speed() {
        let t = Instant::now();
        let ms = |n: u64| t + std::time::Duration::from_millis(n);
        let trail = [(ms(0), (0, 0)), (ms(500), (10, 0)), (ms(520), (50, 20)), (ms(540), (90, 40))];
        let v = thrown(&trail, ms(545));
        assert!((v.0 - 2000.0).abs() < 1.0 && (v.1 - 1000.0).abs() < 1.0, "{v:?}");
        assert_eq!(thrown(&trail, ms(900)), (0.0, 0.0), "held still before letting go");
        assert_eq!(thrown(&[], t), (0.0, 0.0));
    }
}
