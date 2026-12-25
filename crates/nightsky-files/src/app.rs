//! The program: its windows, and what Windows sends them. Everything runs on
//! one thread, and only when something happens.
//!
//! Many calls to Windows send messages back before they return. So nothing is
//! held while one is made: a message changes a window's contents, which note
//! what Windows is to do, and that's done after, one by one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use nightsky_paint::Look;
use nightsky_win::files::{CLASS, Dial, HOST, OPEN, SELECT, WM_DIAL, WM_LOOK};
use serde_json::json;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, MonitorFromRect, PAINTSTRUCT, ScreenToClient};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::browser::{Ask, Browser, Chosen, Do, Hit, Mods, Tick};
use crate::common::{Common, Event, Post, WM_EVENT};
use crate::data::{Drag, Effect};
use crate::draw::Painter;
use crate::ops::{self, Record};
use crate::peek::Peek;
use crate::pics::Pics;
use crate::place::Rect;
use crate::stage::{Compositor, Stage};
use crate::state::{self, Left};
use crate::tell::{self, Frames};
use crate::text::{self, Edit, Key};
use crate::watch::Watch;
use crate::{bounds, data, menu, shell, side};

/// Something changed in the folder a window shows.
const WM_WATCH: u32 = WM_APP + 2;
const KEYS: PCWSTR = w!("NightSky-files-keys");
/// With no window open the program stays this long, so the next opens at once.
const LINGER: u32 = 5 * 60 * 1000;
const T_LINGER: usize = 1;
/// A window no smaller than this, in DIPs.
const LEAST: (f32, f32) = (420.0, 300.0);
/// Where the top border is held to make the window taller.
const GRIP: f32 = 6.0;

struct Win {
    b: Browser,
    scale: f32,
    stage: Option<Stage>,
    edit: Option<Edit>,
    /// Holds the keyboard, and its name says what it's on.
    keys: HWND,
    watch: Option<Watch>,
    watched: usize,
    /// When the last frame was, while something moves.
    last: Option<Instant>,
    frames: Frames,
    asked: Instant,
    /// A test has heard that the files show, and that their pictures do.
    told: bool,
    whole: bool,
    /// Jobs on files this window asked for, which show their progress over it.
    jobs: usize,
    /// Closed, but for its jobs.
    gone: bool,
    /// The pointer is in it: it's told when it leaves.
    inside: bool,
    /// The button that maximizes is down.
    on_zoom: bool,
}

struct App {
    common: Common,
    painter: Painter,
    compositor: Compositor,
    pics: Pics,
    wins: HashMap<isize, Win>,
    undo: Vec<Record>,
    heard: Receiver<Event>,
    host: HWND,
    peek: Option<Peek>,
    left: Left,
    places_at: Option<Instant>,
    /// Rows a notch of the wheel goes, against the usual three.
    notch: f64,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

/// Changes one window's contents, and does what comes of it.
fn on<R>(window: HWND, f: impl FnOnce(&mut Browser, &mut Common, &mut Vec<Record>) -> R) -> Option<R> {
    let out = with(|a| {
        let App { wins, common, undo, .. } = a;
        wins.get_mut(&key(window)).map(|w| f(&mut w.b, common, undo))
    });
    after(window);
    out.flatten()
}

fn key(window: HWND) -> isize {
    window.0 as isize
}

fn named(name: &str) -> HSTRING {
    // Each test's are its own, and nobody else looks for them.
    HSTRING::from(bounds::boxed().map_or_else(|| name.to_string(), |b| format!("{name}-{}", side::last(b))))
}

/// The unseen window other programs ask, by its class.
pub fn host_class() -> String {
    named(HOST).to_string()
}

/// A test's windows are never in sight, unless it asks for that.
fn unseen() -> bool {
    bounds::boxed().is_some() && std::env::var_os("NIGHTSKY_FILES_BOX_SHOWN").is_none()
}

fn instance() -> windows::Win32::Foundation::HINSTANCE {
    // SAFETY: this program's own handle.
    unsafe { GetModuleHandleW(None) }.unwrap_or_default().into()
}

/// Opens the first window and runs until the program has had none for a while.
pub fn run(path: Option<PathBuf>, select: bool) -> i32 {
    let (to, heard) = channel();
    // SAFETY: window classes of our own, and an unseen window.
    let host = unsafe {
        let at = instance();
        let icon = [1usize, 32512].into_iter().find_map(|n| LoadIconW(Some(at), PCWSTR(n as *const u16)).ok()).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let (class, host) = (named(CLASS), named(HOST));
        RegisterClassW(&WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(window_proc), hInstance: at, hIcon: icon, hCursor: cursor, lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(keys_proc), hInstance: at, lpszClassName: KEYS, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(host_proc), hInstance: at, lpszClassName: PCWSTR(host.as_ptr()), ..Default::default() });
        CreateWindowExW(WINDOW_EX_STYLE(0), &host, w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(at), None)
    };
    let Ok(host) = host else { return 2 };
    let post = Post::new(to, host);
    let mut common = Common::new(post.clone());
    let left = state::load();
    common.habits = left.habits;
    state::look(&mut common.look);
    let Some((painter, compositor)) = Painter::new(&common.look).ok().and_then(|p| Compositor::new(&p).ok().map(|c| (p, c))) else { return 2 };
    let pics = {
        let post = post.clone();
        Pics::new(move |id, pixels| post.send(Event::Picture(id, pixels)))
    };
    let mut lines = 3u32;
    // SAFETY: fills our own number.
    let _ = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some((&raw mut lines).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let notch = if lines == u32::MAX { 6.0 } else { f64::from(lines.clamp(1, 30)) / 3.0 };
    APP.set(Some(App { common, painter, compositor, pics, wins: HashMap::new(), undo: Vec::new(), heard, host, peek: None, left, places_at: None, notch }));
    read_places();
    open(path, select);
    // SAFETY: this thread's own messages.
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if !typed(&m) {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
    let app = APP.take();
    if let Some(mut a) = app {
        a.common.clip.leave();
    }
    0
}

// Windows

/// Shows a folder in a window, or with `select` a file in its folder.
fn open(path: Option<PathBuf>, select: bool) {
    let asked = Instant::now();
    let path = path.filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(side::home);
    let (folder, name) = match path.parent().filter(|_| select) {
        Some(parent) => (parent.to_path_buf(), Some(side::last(&path))),
        None => (path, None),
    };
    // A file to show, in a folder that's open already: there.
    if name.is_some()
        && let Some(h) = with(|a| a.wins.iter().find(|(_, w)| !w.gone && side::same(&w.b.tab().path, &folder)).map(|(h, _)| *h)).flatten()
    {
        let window = HWND(h as *mut _);
        on(window, |b, common, _| b.go(common, folder, name));
        front(window);
        return;
    }
    let Some((left, n)) = with(|a| (a.left, a.wins.values().filter(|w| !w.gone).count())) else { return };
    let at = room_for(&left, n as i32);
    // SAFETY: a window of our own.
    let window = unsafe {
        let ex = if unseen() { WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE } else { WINDOW_EX_STYLE(0) };
        // Its children have a place of their own in it: what's drawn behind
        // them isn't drawn over them.
        CreateWindowExW(ex, &named(CLASS), w!("Night Sky Files"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, at.left, at.top, at.right - at.left, at.bottom - at.top, None, None, Some(instance()), None)
    };
    let Ok(window) = window else { return };
    // SAFETY: as above.
    let keys = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), KEYS, w!(""), WS_CHILD | WS_VISIBLE, -4, -4, 1, 1, Some(window), None, Some(instance()), None) }.unwrap_or_default();
    let scale = scale_of(window);
    let r = text::inside(window);
    let made = with(|a| {
        let b = Browser::new(&mut a.common, folder, name, r.right as f32 / scale, r.bottom as f32 / scale);
        let w = Win { b, scale, stage: None, edit: None, keys, watch: None, watched: 0, last: None, frames: Frames::default(), asked, told: false, whole: false, jobs: 0, gone: false, inside: false, on_zoom: false };
        a.wins.insert(key(window), w);
        colour_frame(window, &a.common.look);
        // SAFETY: a timer of our own.
        let _ = unsafe { KillTimer(Some(a.host), T_LINGER) };
    });
    if made.is_none() {
        return;
    }
    hear();
    after(window);
    let _ = data::accept(window, move |d| dragged(window, d));
    // The first frame is there before the window is.
    paint(window);
    // SAFETY: shows our own window.
    unsafe {
        if unseen() {
            let _ = SetWindowPos(window, None, -30_000, -30_000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        } else {
            let _ = ShowWindow(window, if left.zoomed && n == 0 { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
            front(window);
        }
    }
}

/// Brings it to the front, also when this program isn't there itself.
fn front(window: HWND) {
    if unseen() {
        return;
    }
    // SAFETY: plain calls on our own window.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        if !SetForegroundWindow(window).as_bool() || GetForegroundWindow() != window {
            nightsky_win::focus::bring_forward_now(key(window));
        }
    }
}

fn scale_of(window: HWND) -> f32 {
    // SAFETY: a plain query.
    unsafe { GetDpiForWindow(window) }.max(96) as f32 / 96.0
}

/// Where the next window goes: where the last was left, a step on from those
/// that are open, or in the middle of the screen the pointer is on.
fn room_for(left: &Left, open: i32) -> RECT {
    // SAFETY: plain queries into our own structs.
    unsafe {
        if let Some([l, t, r, b]) = left.at {
            let step = 32 * (open % 8);
            let at = RECT { left: l + step, top: t + step, right: r + step, bottom: b + step };
            // That screen may be gone.
            let head = RECT { bottom: at.top + 40, ..at };
            if !MonitorFromRect(&head, MONITOR_DEFAULTTONULL).is_invalid() {
                return at;
            }
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let screen = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(screen, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(screen, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let s = dx as f32 / 96.0;
        let work = info.rcWork;
        let (w, h) = (((1100.0 * s) as i32).min((work.right - work.left) * 9 / 10), ((700.0 * s) as i32).min((work.bottom - work.top) * 9 / 10));
        let step = 32 * (open % 8);
        let (x, y) = (work.left + (work.right - work.left - w) / 2 + step, work.top + (work.bottom - work.top - h) / 2 + step);
        RECT { left: x, top: y, right: x + w, bottom: y + h }
    }
}

/// The frame Windows draws round it, in the theme's colours.
fn colour_frame(window: HWND, l: &Look) {
    let bgr = |c: u32| COLORREF((c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF);
    let line = bgr(l.line);
    let dark = windows::core::BOOL::from((l.back >> 16 & 0xFF) * 3 + (l.back >> 8 & 0xFF) * 6 + (l.back & 0xFF) < 1280);
    // SAFETY: each attribute is told with its own type.
    unsafe {
        let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, (&raw const line).cast(), 4);
    }
}

/// Closes the window. One whose files are still being copied only goes from
/// sight: their progress is shown over it.
fn close(window: HWND) {
    let known = with(|a| {
        let w = a.wins.get_mut(&key(window))?;
        w.b.end_typing();
        w.b.close_peek();
        Some((w.jobs, w.gone))
    });
    let Some(Some((jobs, _))) = known else { return };
    after(window);
    keep(window);
    data::refuse(window);
    if jobs > 0 {
        with(|a| {
            if let Some(w) = a.wins.get_mut(&key(window)) {
                w.gone = true;
                w.watch = None;
            }
        });
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
        return;
    }
    // SAFETY: as above.
    let _ = unsafe { DestroyWindow(window) };
}

/// Remembers where the window is and how files are shown.
fn keep(window: HWND) {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: plain queries into our own structs.
    let (known, zoomed) = unsafe { (GetWindowPlacement(window, &mut p).is_ok(), IsZoomed(window).as_bool()) };
    let mut r = p.rcNormalPosition;
    // The placement counts from the work area's corner, a window from the screen's.
    // SAFETY: as above.
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            let (dx, dy) = (info.rcWork.left - info.rcMonitor.left, info.rcWork.top - info.rcMonitor.top);
            r = RECT { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy };
        }
    }
    with(|a| {
        if known {
            a.left.at = Some([r.left, r.top, r.right, r.bottom]);
            a.left.zoomed = zoomed;
        }
        a.left.habits = a.common.habits;
        state::save(&a.left);
    });
}

/// The window is gone.
fn destroyed(window: HWND) {
    let w = with(|a| {
        let w = a.wins.remove(&key(window));
        a.pics.want(key(window), Vec::new());
        if a.wins.is_empty() {
            a.pics.forget();
            a.peek = None;
            // SAFETY: a timer of our own.
            unsafe { SetTimer(Some(a.host), T_LINGER, LINGER, None) };
        }
        w
    });
    if let Some(e) = w.flatten().and_then(|mut w| w.edit.take()) {
        text::close(e);
    }
}

// What Windows is to do

/// Does what a window's contents asked for, and has it drawn if it changed.
fn after(window: HWND) {
    loop {
        let next = with(|a| a.wins.get_mut(&key(window)).and_then(|w| (!w.b.todo.is_empty()).then(|| w.b.todo.remove(0))));
        match next.flatten() {
            Some(d) => act(window, d),
            None => break,
        }
    }
    if with(|a| a.wins.get(&key(window)).is_some_and(|w| w.b.dirty)) == Some(true) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(window), None, false) };
        if unseen() {
            paint(window);
        }
    }
}

fn act(window: HWND, what: Do) {
    // SAFETY: plain calls on our own windows, with nothing held.
    unsafe {
        match what {
            Do::Title(name) => drop(SetWindowTextW(window, &HSTRING::from(name))),
            Do::Name(name) => {
                if let Some(keys) = keys_of(window) {
                    let _ = SetWindowTextW(keys, &HSTRING::from(name));
                }
            }
            Do::Type(t) => {
                let Some((look, scale)) = with(|a| a.wins.get(&key(window)).map(|w| (a.common.look.clone(), w.scale))).flatten() else { return };
                let edit = Edit::open(window, &t, &look, scale);
                with(|a| {
                    if let Some(w) = a.wins.get_mut(&key(window)) {
                        w.edit = edit;
                    }
                });
            }
            Do::MoveType(at) => {
                with(|a| {
                    if let Some(e) = a.wins.get(&key(window)).and_then(|w| w.edit.as_ref()) {
                        e.place(at);
                    }
                });
            }
            Do::EndType => {
                let edit = with(|a| a.wins.get_mut(&key(window)).and_then(|w| w.edit.take())).flatten();
                if let Some(e) = edit {
                    let held = windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == e.window;
                    if let (true, Some(keys)) = (held, keys_of(window)) {
                        let _ = SetFocus(Some(keys));
                    }
                    text::close(e);
                }
            }
            Do::Drag(files) => data::drag(window, &files),
            Do::Menu(ask) => show_menu(window, &ask),
            Do::Window(path) => open(Some(path), false),
            Do::Close => drop(PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))),
            Do::Caption(0) => drop(ShowWindow(window, SW_MINIMIZE)),
            Do::Caption(1) => zoom(window),
            Do::Caption(_) => close(window),
            Do::Open(path) => launch(window, path),
            Do::Work(tab, what) => {
                let Some(post) = with(|a| {
                    if let Some(w) = a.wins.get_mut(&key(window)) {
                        w.jobs += 1;
                    }
                    a.common.post.clone()
                }) else {
                    return;
                };
                let from = key(window);
                ops::start(what, window, unseen(), move |done| post.send(Event::Done(from, tab, done)));
            }
            Do::Watch(path) => {
                let n = with(|a| {
                    a.wins.get_mut(&key(window)).map_or(0, |w| {
                        w.watched += 1;
                        w.watch = None;
                        w.watched
                    })
                });
                let watch = Watch::new(window, WM_WATCH, n.unwrap_or(0), &path);
                with(|a| {
                    if let Some(w) = a.wins.get_mut(&key(window)) {
                        w.watch = watch;
                    }
                });
            }
            Do::Timer(t, ms) => drop(SetTimer(Some(window), t as usize, ms, None)),
            Do::NoTimer(t) => drop(KillTimer(Some(window), t as usize)),
            Do::Capture(true) => drop(SetCapture(window)),
            Do::Capture(false) => drop(ReleaseCapture()),
            Do::Peek { path, name, folder, at } => show_peek(window, &path, &name, folder, at),
            Do::PeekClose(at) => {
                let at = at.map(|r| on_screen(window, r));
                with(|a| {
                    if let Some(p) = &mut a.peek {
                        p.close(at);
                    }
                });
            }
        }
    }
}

fn keys_of(window: HWND) -> Option<HWND> {
    with(|a| a.wins.get(&key(window)).map(|w| w.keys)).flatten()
}

fn zoom(window: HWND) {
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(window, if IsZoomed(window).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }) };
}

/// Part of a window, on the screen.
fn on_screen(window: HWND, r: Rect) -> [i32; 4] {
    let s = with(|a| a.wins.get(&key(window)).map(|w| w.scale)).flatten().unwrap_or(1.0);
    let mut p = POINT { x: (r.x * s) as i32, y: (r.y * s) as i32 };
    // SAFETY: changes our own point.
    let _ = unsafe { ClientToScreen(window, &mut p) };
    [p.x, p.y, p.x + (r.w * s) as i32, p.y + (r.h * s) as i32]
}

fn show_peek(window: HWND, path: &Path, name: &str, folder: bool, at: Rect) {
    let at = on_screen(window, at);
    let shown = with(|a| {
        for _ in 0..2 {
            if a.peek.is_none() {
                a.peek = Peek::start(&a.common.look, &a.common.post);
            }
            if a.peek.as_mut().is_some_and(|p| p.show(path, name, folder, at)) {
                return true;
            }
            a.peek = None;
        }
        false
    });
    if shown == Some(false) {
        on(window, |b, _, _| {
            b.peek = false;
            b.say("Quick Look isn't there".into());
        });
    }
}

fn show_menu(window: HWND, ask: &Ask) {
    let r = on_screen(window, Rect::new(ask.at.0, ask.at.1, 1.0, 1.0));
    let has_folder = with(|a| a.wins.get(&key(window)).is_some_and(|w| w.b.folder_chosen())).unwrap_or(false);
    let chosen = if unseen() { Chosen::Nothing } else { menu::show(window, ask, POINT { x: r[0], y: r[1] }, has_folder) };
    on(window, |b, common, _| b.chose(common, ask, chosen));
}

/// Opens a file as Explorer would, with its program, on a thread of its own:
/// a program can take its time to say it's there.
fn launch(window: HWND, path: PathBuf) {
    use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    if bounds::boxed().is_some() {
        tell::say(&json!({ "said": "opened", "name": side::last(&path) }));
        return;
    }
    // A shortcut to a folder is that folder.
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        && let Some(to) = shell::target(&path).filter(|t| t.is_dir())
    {
        on(window, |b, common, _| b.go(common, to, None));
        return;
    }
    let Some(post) = with(|a| a.common.post.clone()) else { return };
    let from = key(window);
    let _ = std::thread::Builder::new().name("nightsky-files-open".into()).spawn(move || {
        let _com = shell::Com::new();
        let (file, dir) = (HSTRING::from(path.as_path()), path.parent().map(HSTRING::from).unwrap_or_default());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: HWND(from as *mut _),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: PCWSTR(dir.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: the strings outlive the call.
        if let Err(e) = unsafe { ShellExecuteExW(&mut info) }
            && e.code() != windows::Win32::Foundation::ERROR_CANCELLED.to_hresult()
        {
            post.send(Event::Say(from, format!("{} didn't open: {}", side::last(&path), e.message().trim())));
        }
    });
}

/// Files are dragged over a window, from this one or any other.
fn dragged(window: HWND, d: Drag) -> Effect {
    let spot = |at: POINT| {
        let mut p = at;
        // SAFETY: changes our own point.
        let _ = unsafe { ScreenToClient(window, &mut p) };
        let s = with(|a| a.wins.get(&key(window)).map(|w| w.scale)).flatten().unwrap_or(1.0);
        (p.x as f32 / s, p.y as f32 / s)
    };
    match d {
        Drag::Over { at, files, ctrl, shift, can } => {
            let at = spot(at);
            on(window, |b, common, _| b.over(common, at, files, Mods { ctrl, shift, alt: false }, can))
        }
        Drag::Drop { at, files, ctrl, shift, can } => {
            let at = spot(at);
            on(window, |b, common, _| b.dropped(common, at, files, Mods { ctrl, shift, alt: false }, can))
        }
        Drag::Finish => {
            finish(window);
            None
        }
        Drag::Left => on(window, |b, _, _| {
            b.away();
            Effect::Nothing
        }),
    }
    .unwrap_or(Effect::Nothing)
}

/// Waits for the window's jobs on files, its messages still heard.
fn finish(window: HWND) {
    while with(|a| a.wins.get(&key(window)).is_some_and(|w| w.jobs > 0)).unwrap_or(false) {
        let mut m = MSG::default();
        // SAFETY: this thread's own messages.
        unsafe {
            if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                // The program is to end: so it does, after this.
                PostQuitMessage(0);
                return;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// An update is to replace this program: its windows close, and it ends once
/// no file is being worked on. Says how many jobs there still are, and one.
fn leave() -> usize {
    let windows = with(|a| a.wins.iter().filter(|(_, w)| !w.gone).map(|(h, _)| *h).collect::<Vec<_>>()).unwrap_or_default();
    windows.into_iter().for_each(|h| close(HWND(h as *mut _)));
    let jobs = with(|a| a.wins.values().map(|w| w.jobs).sum::<usize>()).unwrap_or(1);
    if jobs == 0 {
        // SAFETY: ends this thread's loop.
        unsafe { PostQuitMessage(0) };
    }
    jobs + 1
}

/// Asks the one that runs to end, and waits while it works on files.
pub fn ask_to_leave() {
    let class = named(HOST);
    let mut deaf = 0;
    // SAFETY: a message to the other one's window, answered in time or not.
    unsafe {
        while let Ok(host) = FindWindowExW(Some(HWND_MESSAGE), None, &class, None) {
            let mut said = 0usize;
            SendMessageTimeoutW(host, WM_LEAVE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut said));
            deaf = if said == 0 { deaf + 1 } else { 0 };
            if deaf == 3 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}

// What the threads that help say

fn read_places() {
    if let Some(post) = with(|a| {
        a.places_at = Some(Instant::now());
        a.common.post.clone()
    }) {
        let _ = std::thread::Builder::new().name("nightsky-files-places".into()).spawn(move || {
            let _com = shell::Com::new();
            side::read(|p| post.send(Event::Places(p)));
        });
    }
}

fn hear() {
    let mut all = false;
    while let Some(e) = with(|a| a.heard.try_recv().ok()).flatten() {
        match e {
            Event::Read(r) => {
                with(|a| {
                    let App { wins, common, .. } = a;
                    if let Some(w) = wins.values_mut().find(|w| w.b.tabs.iter().any(|t| t.id == r.tab)) {
                        w.b.heard(common, r);
                    }
                });
                all = true;
            }
            Event::Kinds => {
                with(|a| {
                    let App { wins, common, .. } = a;
                    wins.values_mut().for_each(|w| w.b.kinds(common));
                });
                all = true;
            }
            Event::Picture(id, pixels) => {
                with(|a| {
                    let App { pics, painter, wins, .. } = a;
                    pics.take(&painter.gpu, &painter.dc, id, pixels);
                    wins.values_mut().for_each(|w| w.b.dirty = true);
                });
                all = true;
            }
            Event::Places(p) => {
                with(|a| {
                    a.common.places = p;
                    a.wins.values_mut().for_each(|w| w.b.dirty = true);
                });
                all = true;
            }
            Event::Done(window, tab, done) => worked(HWND(window as *mut _), tab, done),
            Event::Say(window, words) => {
                on(HWND(window as *mut _), |b, _, _| b.say(words));
            }
            Event::PeekGone(id) => {
                with(|a| {
                    if a.peek.as_ref().is_some_and(|p| p.id == id) {
                        a.peek = None;
                        a.wins.values_mut().for_each(|w| w.b.peek = false);
                    }
                });
            }
        }
    }
    if all {
        let windows = with(|a| a.wins.keys().copied().collect::<Vec<_>>()).unwrap_or_default();
        windows.into_iter().for_each(|h| after(HWND(h as *mut _)));
    }
}

/// A job on files has ended.
fn worked(window: HWND, tab: u64, done: ops::Done) {
    tell::say(&json!({ "said": "done", "trouble": done.trouble.is_some(), "made": done.made.len() }));
    let closing = with(|a| {
        let App { wins, common, undo, .. } = a;
        match wins.get_mut(&key(window)) {
            Some(w) => {
                w.jobs = w.jobs.saturating_sub(1);
                w.b.done(common, tab, done, undo);
                w.gone && w.jobs == 0
            }
            None => false,
        }
    });
    if closing == Some(true) {
        // SAFETY: our own window, out of sight already.
        let _ = unsafe { DestroyWindow(window) };
        return;
    }
    after(window);
}

// Drawing

/// Draws the window as it is now. While something moves in it, it asks to be
/// drawn again; at rest nothing runs.
fn paint(window: HWND) {
    let r = text::inside(window);
    let size = (r.right.max(1) as u32, r.bottom.max(1) as u32);
    let moving = with(|a| {
        let App { wins, painter, compositor, pics, common, .. } = a;
        let w = wins.get_mut(&key(window)).filter(|w| !w.gone)?;
        let began = Instant::now();
        if w.b.moving() {
            // After a rest, as if the last frame was one ago.
            let dt = w.last.map_or(1.0 / 60.0, |l| (began - l).as_secs_f32()).min(0.05);
            w.b.advance(dt, common.look.calm);
            w.last = Some(began);
        }
        w.b.dirty = false;
        if w.stage.is_none() {
            w.stage = Stage::new(compositor, painter, window, size).ok();
        }
        let mut wants = Vec::new();
        let mut drawn = Duration::ZERO;
        let (b, scale) = (&mut w.b, w.scale);
        let shown = w.stage.as_mut().map(|s| {
            s.draw(painter, size, |p| {
                wants = p.window(b, common, pics, scale);
                drawn = began.elapsed();
            })
        });
        let none = wants.is_empty();
        pics.want(key(window), wants);
        if !matches!(shown, Some(Ok(()))) {
            return None;
        }
        let moving = w.b.moving();
        if !moving {
            w.last = None;
        }
        if bounds::boxed().is_some() && w.told && !std::mem::replace(&mut w.whole, none && pics.all_here()) && w.whole {
            tell::say(&json!({ "said": "whole", "ms": w.asked.elapsed().as_secs_f64() * 1000.0 }));
        }
        w.frames.add(began, drawn, moving);
        if !w.told && matches!(w.b.tab().state, crate::browser::State::Whole) {
            w.told = true;
            tell::say(&json!({ "said": "open", "files": w.b.tab().shown.len(), "ms": w.asked.elapsed().as_secs_f64() * 1000.0, "age": tell::age(), "window": key(window) }));
        }
        Some(moving)
    });
    match moving.flatten() {
        // SAFETY: our own window.
        Some(true) => drop(unsafe { InvalidateRect(Some(window), None, false) }),
        Some(false) => {}
        None => again(),
    }
    // What moved took the box along.
    let late = with(|a| a.wins.get(&key(window)).is_some_and(|w| !w.b.todo.is_empty()));
    if late == Some(true) {
        after(window);
    }
}

/// The graphics device went (a driver update, another card): a new one, and
/// everything is drawn on it again.
fn again() {
    let windows = with(|a| {
        let there = a.wins.values().all(|w| w.stage.is_some() || w.gone);
        a.wins.values_mut().for_each(|w| w.stage = None);
        if !there {
            // It failed just now as well: not again before something happens.
            return Vec::new();
        }
        let Some((p, c)) = Painter::new(&a.common.look).ok().and_then(|p| Compositor::new(&p).ok().map(|c| (p, c))) else { return Vec::new() };
        a.painter = p;
        a.compositor = c;
        a.pics.forget();
        a.wins.keys().copied().collect::<Vec<_>>()
    });
    for h in windows.unwrap_or_default() {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(HWND(h as *mut _)), None, false) };
    }
}

// Messages

fn mods() -> Mods {
    // SAFETY: plain queries.
    let held = |k: u16| unsafe { GetKeyState(i32::from(k)) } < 0;
    Mods { ctrl: held(VK_CONTROL.0), shift: held(VK_SHIFT.0), alt: held(VK_MENU.0) }
}

/// A point in a message, in DIPs.
fn point(window: HWND, l: LPARAM) -> (f32, f32) {
    let (x, y) = (f32::from(l.0 as i16), f32::from((l.0 >> 16) as i16));
    let s = with(|a| a.wins.get(&key(window)).map(|w| w.scale)).flatten().unwrap_or(1.0);
    (x / s, y / s)
}

/// A message for the box being typed in: some keys in it are for the window.
fn typed(m: &MSG) -> bool {
    let found = with(|a| a.wins.iter().find_map(|(h, w)| w.edit.as_ref().filter(|e| e.window == m.hwnd).map(|e| (*h, e.key(m)))));
    let Some(Some((h, k))) = found else { return false };
    let window = HWND(h as *mut _);
    match k {
        Key::Its => return false,
        Key::Taken => {}
        Key::Enter => {
            let words = text::text(m.hwnd);
            on(window, |b, common, _| b.enter_typed(common, &words, false));
        }
        Key::Leave => {
            on(window, |b, common, _| b.leave_typed(common));
        }
    }
    true
}

fn pressed(window: HWND, k: u16) -> bool {
    let m = mods();
    on(window, |b, common, undo| b.key(common, undo, k, m)).unwrap_or(false)
}

unsafe extern "system" fn keys_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: passes on to our own window, or to Windows.
    unsafe {
        match message {
            WM_KEYDOWN | WM_KEYUP | WM_CHAR | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR => GetParent(window).map_or(LRESULT(0), |p| SendMessageW(p, message, Some(w), Some(l))),
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

unsafe extern "system" fn host_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_EVENT => hear(),
        WM_LOOK => new_look(),
        WM_LEAVE => return LRESULT(leave() as isize),
        WM_TIMER if w.0 == T_LINGER => {
            if with(|a| a.wins.is_empty()) == Some(true) {
                // SAFETY: ends this thread's loop.
                unsafe { PostQuitMessage(0) };
            }
        }
        WM_COPYDATA => {
            // SAFETY: Windows hands over the sender's struct and its bytes
            // for the length of the message.
            let asked = unsafe {
                let d = &*(l.0 as *const COPYDATASTRUCT);
                let known = (d.dwData == OPEN || d.dwData == SELECT) && d.cbData <= 65_536 && d.cbData.is_multiple_of(2);
                known.then(|| {
                    let text = if d.cbData == 0 { &[] } else { std::slice::from_raw_parts(d.lpData.cast::<u8>(), d.cbData as usize) };
                    let units: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    (crate::common::typed(&String::from_utf16_lossy(&units)), d.dwData == SELECT)
                })
            };
            let Some((path, select)) = asked else { return LRESULT(0) };
            // The asker waits for the answer only, not for the window.
            ASKED.with_borrow_mut(|q| q.push((path, select)));
            // SAFETY: a message to this window.
            let _ = unsafe { PostMessageW(Some(window), WM_ASKED, WPARAM(0), LPARAM(0)) };
            return LRESULT(1);
        }
        WM_ASKED => {
            for (path, select) in ASKED.take() {
                open(Some(path), select);
            }
        }
        // SAFETY: not ours: Windows'.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

const WM_ASKED: u32 = WM_APP + 3;
const WM_LEAVE: u32 = WM_APP + 4;

thread_local! {
    static ASKED: RefCell<Vec<(PathBuf, bool)>> = const { RefCell::new(Vec::new()) };
}

/// The theme is another now.
fn new_look() {
    let windows = with(|a| {
        state::look(&mut a.common.look);
        a.painter.set_look(&a.common.look);
        if let Some(p) = &mut a.peek {
            p.set_look(&a.common.look);
        }
        a.wins.values_mut().for_each(|w| w.b.dirty = true);
        a.wins.keys().copied().map(|h| (h, a.common.look.clone())).collect::<Vec<_>>()
    });
    for (h, look) in windows.unwrap_or_default() {
        colour_frame(HWND(h as *mut _), &look);
        after(HWND(h as *mut _));
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(r) = menu::message(message, w, l) {
        return r;
    }
    match handle(window, message, w, l) {
        Some(r) => r,
        // SAFETY: what isn't ours is Windows'.
        None => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

const DONE: Option<LRESULT> = Some(LRESULT(0));

fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    // SAFETY: everything below is a message of our own window, read as
    // Windows says it's to be read, and plain calls on that window.
    unsafe {
        match message {
            WM_NCCALCSIZE if w.0 != 0 => {
                // Windows' own frame, but for its title.
                let params = l.0 as *mut NCCALCSIZE_PARAMS;
                let top = (*params).rgrc[0].top;
                let r = DefWindowProcW(window, message, w, l);
                let zoomed = IsZoomed(window).as_bool();
                (*params).rgrc[0].top = top + if zoomed { frame(window) } else { 0 };
                Some(r)
            }
            WM_NCHITTEST => Some(LRESULT(touched(window, l) as isize)),
            WM_ERASEBKGND => {
                let back = with(|a| a.common.look.back).unwrap_or(0);
                let brush = CreateSolidBrush(COLORREF((back & 0xFF) << 16 | back & 0xFF00 | back >> 16 & 0xFF));
                FillRect(HDC(w.0 as *mut _), &text::inside(window), brush);
                let _ = DeleteObject(brush.into());
                Some(LRESULT(1))
            }
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                BeginPaint(window, &mut p);
                let _ = EndPaint(window, &p);
                paint(window);
                DONE
            }
            WM_SIZE => {
                if w.0 as u32 != SIZE_MINIMIZED {
                    let r = text::inside(window);
                    with(|a| {
                        if let Some(win) = a.wins.get_mut(&key(window)) {
                            win.b.zoomed = w.0 as u32 == SIZE_MAXIMIZED;
                            win.b.resize(r.right as f32 / win.scale, r.bottom as f32 / win.scale);
                        }
                    });
                    after(window);
                    // At once: the window's edge and what's in it go together.
                    paint(window);
                }
                DONE
            }
            WM_GETMINMAXINFO => {
                let s = scale_of(window);
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (LEAST.0 * s) as i32, y: (LEAST.1 * s) as i32 };
                DONE
            }
            WM_DPICHANGED => {
                let r = *(l.0 as *const RECT);
                let s = (w.0 & 0xFFFF) as f32 / 96.0;
                with(|a| {
                    if let Some(win) = a.wins.get_mut(&key(window)) {
                        win.scale = s;
                        win.b.end_typing();
                    }
                });
                after(window);
                let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                DONE
            }
            WM_ACTIVATE => {
                let active = w.0 & 0xFFFF != 0;
                on(window, |b, common, _| {
                    b.active = active;
                    b.dirty = true;
                    if active {
                        common.clip.changed();
                        // What can't be watched: the folder itself renamed,
                        // and some drives on a network.
                        b.reload(common);
                    } else {
                        b.close_peek();
                    }
                });
                if active && with(|a| a.places_at.is_none_or(|t| t.elapsed() > Duration::from_secs(30))) == Some(true) {
                    read_places();
                }
                None
            }
            WM_SETFOCUS => {
                let to = with(|a| a.wins.get(&key(window)).map(|w| w.edit.as_ref().map_or(w.keys, |e| e.window))).flatten();
                if let Some(h) = to {
                    let _ = SetFocus(Some(h));
                }
                DONE
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => pressed(window, w.0 as u16).then_some(LRESULT(0)),
            WM_CHAR => {
                let m = mods();
                // Ctrl and Alt together write letters on many keyboards.
                if m.ctrl == m.alt
                    && let Some(c) = char::from_u32(w.0 as u32)
                {
                    on(window, |b, _, _| b.letter(c));
                }
                DONE
            }
            // Alt and Space open the window's menu; Windows beeps at the rest.
            WM_SYSCHAR if w.0 != 32 => DONE,
            WM_SYSCOMMAND if w.0 as u32 & 0xFFF0 == SC_KEYMENU && l.0 == 0 => DONE,
            WM_COMMAND => {
                let edit = with(|a| a.wins.get(&key(window)).and_then(|w| w.edit.as_ref().map(|e| e.window))).flatten();
                if edit == Some(HWND(l.0 as *mut _)) && l.0 != 0 {
                    let words = text::text(HWND(l.0 as *mut _));
                    match (w.0 >> 16) as u32 {
                        EN_CHANGE => drop(on(window, |b, common, _| b.typed(common, &words))),
                        EN_KILLFOCUS => drop(on(window, |b, common, _| b.enter_typed(common, &words, true))),
                        _ => {}
                    }
                }
                DONE
            }
            WM_CTLCOLOREDIT => with(|a| a.wins.get(&key(window)).and_then(|win| win.edit.as_ref().map(|e| e.colours(HDC(w.0 as *mut _))))).flatten(),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(keys) = keys_of(window) {
                    let _ = SetFocus(Some(keys));
                }
                let (at, m) = (point(window, l), mods());
                on(window, |b, common, _| b.down(common, at.0, at.1, m, message == WM_LBUTTONDBLCLK));
                DONE
            }
            WM_LBUTTONUP => {
                let at = point(window, l);
                on(window, |b, common, _| b.up_at(common, at.0, at.1));
                DONE
            }
            WM_MBUTTONDOWN => {
                let at = point(window, l);
                on(window, |b, common, _| b.middle(common, at.0, at.1));
                DONE
            }
            WM_RBUTTONDOWN => {
                if let Some(keys) = keys_of(window) {
                    let _ = SetFocus(Some(keys));
                }
                DONE
            }
            WM_RBUTTONUP => {
                let at = point(window, l);
                on(window, |b, common, _| b.right(common, at.0, at.1));
                DONE
            }
            WM_XBUTTONUP => {
                on(window, |b, common, _| b.side_button(common, w.0 >> 16 == 2));
                Some(LRESULT(1))
            }
            WM_MOUSEMOVE => {
                let first = with(|a| a.wins.get_mut(&key(window)).is_some_and(|w| !std::mem::replace(&mut w.inside, true)));
                if first == Some(true) {
                    watch_pointer(window, TME_LEAVE);
                }
                let at = point(window, l);
                on(window, |b, common, _| b.moved(common, at.0, at.1));
                DONE
            }
            WM_MOUSELEAVE => {
                with(|a| a.wins.get_mut(&key(window)).map(|w| w.inside = false));
                on(window, |b, _, _| b.left());
                DONE
            }
            // Over the button that maximizes, Windows shows its layouts: so
            // that one is part of the frame, and is hovered and pressed here.
            WM_NCMOUSEMOVE => {
                let hot = w.0 as u32 == HTMAXBUTTON;
                on(window, |b, _, _| {
                    let hit = if hot { Hit::Caption(1) } else { Hit::Nothing };
                    if b.hover != hit {
                        b.hover = hit;
                        b.dirty = true;
                    }
                });
                if hot {
                    watch_pointer(window, TME_LEAVE | TME_NONCLIENT);
                }
                None
            }
            WM_NCMOUSELEAVE => {
                on(window, |b, _, _| b.left());
                None
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w.0 as u32 == HTMAXBUTTON => {
                with(|a| a.wins.get_mut(&key(window)).map(|w| w.on_zoom = true));
                DONE
            }
            WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => {
                if with(|a| a.wins.get_mut(&key(window)).is_some_and(|w| std::mem::take(&mut w.on_zoom))) == Some(true) {
                    zoom(window);
                }
                DONE
            }
            WM_CAPTURECHANGED => {
                on(window, |b, _, _| b.lost());
                DONE
            }
            WM_MOUSEWHEEL => {
                let mut p = POINT { x: i32::from(l.0 as i16), y: i32::from((l.0 >> 16) as i16) };
                let _ = ScreenToClient(window, &mut p);
                let (s, notch) = with(|a| (a.wins.get(&key(window)).map_or(1.0, |w| w.scale), a.notch)).unwrap_or((1.0, 1.0));
                let ctrl = w.0 & 8 != 0;
                let turned = -f64::from((w.0 >> 16) as i16) / 120.0;
                let turned = if ctrl { turned } else { turned * notch };
                on(window, |b, common, _| b.wheel(common, p.x as f32 / s, p.y as f32 / s, turned, ctrl));
                DONE
            }
            WM_TIMER => {
                let t = [Tick::Spring, Tick::Again, Tick::Said, Tick::Slow].into_iter().find(|t| *t as usize == w.0)?;
                on(window, |b, common, _| b.tick(common, t));
                DONE
            }
            WM_WATCH => {
                if with(|a| a.wins.get(&key(window)).is_some_and(|win| win.watched == w.0)) == Some(true) {
                    on(window, |b, _, _| b.changed());
                }
                DONE
            }
            WM_DIAL => {
                if let Some(d) = Dial::read(w.0) {
                    on(window, |b, common, _| b.dial(common, d));
                }
                DONE
            }
            WM_DEVICECHANGE => {
                match w.0 as u32 {
                    // A drive is being taken out: let go of its folder.
                    DBT_DEVICEQUERYREMOVE => {
                        if let Some(watch) = with(|a| a.wins.get_mut(&key(window)).and_then(|w| w.watch.take())).flatten() {
                            watch.end();
                        }
                    }
                    DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE => {
                        read_places();
                        on(window, |b, common, _| b.reload(common));
                    }
                    _ => {}
                }
                Some(LRESULT(1))
            }
            WM_CLOSE => {
                close(window);
                DONE
            }
            WM_ENDSESSION if w.0 != 0 => {
                keep(window);
                DONE
            }
            WM_NCDESTROY => {
                destroyed(window);
                None
            }
            _ => None,
        }
    }
}

fn watch_pointer(window: HWND, what: windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT_FLAGS) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: what, hwndTrack: window, dwHoverTime: 0 };
    // SAFETY: asks to be told once of our own window.
    let _ = unsafe { TrackMouseEvent(&mut t) };
}

/// How thick Windows' frame is, in pixels.
fn frame(window: HWND) -> i32 {
    // SAFETY: plain queries.
    unsafe {
        let dpi = GetDpiForWindow(window);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Which part of a window the pointer is on, as Windows sees them.
fn touched(window: HWND, l: LPARAM) -> u32 {
    let mut p = POINT { x: i32::from(l.0 as i16), y: i32::from((l.0 >> 16) as i16) };
    // SAFETY: plain calls on our own window.
    unsafe {
        let edge = DefWindowProcW(window, WM_NCHITTEST, WPARAM(0), l).0 as u32;
        if edge != HTCLIENT {
            return edge;
        }
        let _ = ScreenToClient(window, &mut p);
        let zoomed = IsZoomed(window).as_bool();
        with(|a| {
            let w = a.wins.get(&key(window))?;
            let (x, y) = (p.x as f32 / w.scale, p.y as f32 / w.scale);
            let hit = w.b.hit(&a.common, x, y);
            Some(match hit {
                _ if !zoomed && y < GRIP => {
                    let side = GRIP * 2.0;
                    if x < side { HTTOPLEFT } else if x > w.b.frame.w - side { HTTOPRIGHT } else { HTTOP }
                }
                Hit::Strip => HTCAPTION,
                Hit::Caption(1) => HTMAXBUTTON,
                _ => HTCLIENT,
            })
        })
        .flatten()
        .unwrap_or(HTCLIENT)
    }
}
