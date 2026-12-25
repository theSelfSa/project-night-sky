//! Checks of window motion on the graphics card and on screen, with windows
//! of the checks' own only: nothing of anyone else's is captured or touched.
//!
//! A live check runs again in a process created with Windows' "Microsoft-
//! signed only" policy, so no Windhawk mod is inside it, and starts its test
//! windows the same way. Strips are written only when `NIGHTSKY_PREVIEW_DIR` is
//! set.

use std::time::{Duration, Instant};

use nightsky_win::window_motion::Rect;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateSolidBrush, DIB_RGB_COLORS, EndPaint, PAINTSTRUCT, SetDIBitsToDevice, UpdateWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, IsWindow, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE,
    ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows::core::{Interface, w};

use super::super::dock::DockShow;
use super::super::pacer::Pacer;
use super::super::strips;
use super::flight::{Effect, Flight, Way};
use super::genie;
use super::gpu::{Draw, Frame, Gpu};

mod review;
mod arranging;
mod more;
mod shifts;

/// The four colours a test picture is made of (BGRA): red, green, blue and magenta.
const QUARTERS: [[u8; 4]; 4] = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255], [255, 0, 255, 255]];

/// A made-up app's window, `w` x `h`, light or dark: a header, a side
/// list, lines of "text" and a blue button, for the review's strips.
fn made_up_app(w: u32, h: u32, dark: bool) -> Vec<u8> {
    let (back, head, side, line, faint) = if dark { ([32u8, 32, 32], [44, 44, 44], [38, 38, 38], [96, 96, 96], [66, 66, 66]) } else { ([249, 249, 249], [236, 236, 236], [242, 242, 242], [150, 150, 150], [208, 208, 208]) };
    let accent = [212u8, 120, 0];
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut c = back;
            if y < 44 {
                c = head;
                // A search box in the header.
                if (w / 2 - 110..w / 2 + 110).contains(&x) && (12..32).contains(&y) {
                    c = side;
                }
            } else if x < 120 {
                c = side;
                // The side list's rows.
                if (16..96).contains(&x) && (y - 44) % 28 >= 10 && (y - 44) % 28 < 18 && y < h - 20 {
                    c = faint;
                }
            } else {
                // Lines of text, each its own length, in paragraphs.
                let row = (y - 44) / 18;
                let len = 120 + (row * 7919 % 9) * (w.saturating_sub(280) / 9);
                if (y - 44) % 18 >= 8 && (y - 44) % 18 < 14 && row % 5 != 4 && (140..140 + len).contains(&x) && y < h - 64 {
                    c = if row % 5 == 0 { line } else { faint };
                }
                // A button at the bottom right.
                if (w.saturating_sub(140)..w - 20).contains(&x) && (h - 52..h - 20).contains(&y) {
                    c = accent;
                }
            }
            px.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    px
}

/// The target window's look: 0 the four quarters, 1 a light made-up app, 2 a dark one.
static LOOK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// A picture `w` x `h` in four quarters.
fn quarters(w: u32, h: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&QUARTERS[usize::from(y >= h / 2) * 2 + usize::from(x >= w / 2)]);
        }
    }
    px
}

/// Runs the test `name` again in a process Windhawk can't enter, and checks
/// it passed there. True when this is that process: run the check.
pub(super) fn clean(name: &str) -> bool {
    if std::env::var_os("NIGHTSKY_FLY_CLEAN").is_some() {
        return true;
    }
    let code = Clean::run(name, &[("NIGHTSKY_FLY_CLEAN", "1")]).wait();
    assert_eq!(code, 0, "{name} failed in the clean process");
    false
}

/// A process of the checks' own that Windhawk can't enter: the test exe
/// running one test, with Windows' "Microsoft-signed only" policy.
pub(super) struct Clean(windows::Win32::System::Threading::PROCESS_INFORMATION);

impl Clean {
    /// Runs the test `name` with these variables set.
    pub fn run(name: &str, vars: &[(&str, &str)]) -> Self {
        use windows::Win32::System::Threading::{
            CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
            STARTUPINFOEXW, UpdateProcThreadAttribute,
        };
        let exe = std::env::current_exe().unwrap();
        let line = format!("\"{}\" {name} --exact --ignored --nocapture --test-threads=1", exe.display());
        // SAFETY: a child process of the check's own; its attribute list is
        // let go of before returning, its handles when it's dropped. The
        // variables are set and taken away again on the one test thread.
        unsafe {
            for (k, v) in vars {
                std::env::set_var(k, v);
            }
            let mut size = 0usize;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
            let mut buf = vec![0u8; size];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), 1, None, &mut size).unwrap();
            // PROCESS_CREATION_MITIGATION_POLICY_BLOCK_NON_MICROSOFT_BINARIES_ALWAYS_ON
            let policy: u64 = 1 << 44;
            // PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY
            UpdateProcThreadAttribute(list, 0, 0x20007, Some((&policy as *const u64).cast()), 8, None, None).unwrap();
            let mut info = STARTUPINFOEXW::default();
            info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            info.lpAttributeList = list;
            // Its output comes here.
            use std::os::windows::io::AsRawHandle;
            info.StartupInfo.dwFlags = windows::Win32::System::Threading::STARTF_USESTDHANDLES;
            info.StartupInfo.hStdOutput = windows::Win32::Foundation::HANDLE(std::io::stdout().as_raw_handle());
            info.StartupInfo.hStdError = windows::Win32::Foundation::HANDLE(std::io::stderr().as_raw_handle());
            let mut command: Vec<u16> = line.encode_utf16().chain([0]).collect();
            let mut process = PROCESS_INFORMATION::default();
            CreateProcessW(None, Some(windows::core::PWSTR(command.as_mut_ptr())), None, None, true, EXTENDED_STARTUPINFO_PRESENT, None, None, &info.StartupInfo, &mut process).unwrap();
            DeleteProcThreadAttributeList(list);
            for (k, _) in vars {
                std::env::remove_var(k);
            }
            Self(process)
        }
    }

    /// Waits for it to end, and says how it did (0: passed).
    pub fn wait(&self) -> u32 {
        use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
        let mut code = 1u32;
        // SAFETY: our own child's handle.
        unsafe {
            WaitForSingleObject(self.0.hProcess, INFINITE);
            let _ = GetExitCodeProcess(self.0.hProcess, &mut code);
        }
        code
    }
}

impl Drop for Clean {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        // SAFETY: handles of our own child, closed once; a child still
        // running (a check that failed) is ended, so no window of it stays.
        unsafe {
            let _ = windows::Win32::System::Threading::TerminateProcess(self.0.hProcess, 1);
            let _ = CloseHandle(self.0.hThread);
            let _ = CloseHandle(self.0.hProcess);
        }
    }
}

/// Per-monitor aware, as nightskyd is.
fn aware() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
    // SAFETY: as nightskyd's main does.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// The main screen and its free area.
fn screen() -> (Rect, Rect) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: monitor queries with an initialised out struct.
    unsafe { assert!(GetMonitorInfoW(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), &mut info).as_bool()) };
    (Rect::from(info.rcMonitor), Rect::from(info.rcWork))
}

/// Reads this thread's window messages for `ms`.
fn pump(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        drain();
        if Instant::now() >= until {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn drain() {
    let mut msg = MSG::default();
    // SAFETY: this thread's own queue.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// The target window refuses to close.
static REFUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The target window is an old app's, which doesn't know the screen is
/// scaled: Windows shows it its own smaller coordinates.
static UNAWARE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The target window draws its whole frame itself, as Project Night Sky's own window
/// and many others do: it says "content" wherever it's asked.
static DRAWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What a target that draws its own frame does itself: closes from its own
/// X (the top right) and on Ctrl+W, maximizes from the button beside it, and has a menu of its own that closes it.
fn drawn_frame(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, DestroyMenu, HTCLIENT, MF_STRING, PostMessageW, TPM_RETURNCMD, TrackPopupMenu, WM_CLOSE, WM_KEYDOWN, WM_LBUTTONUP, WM_NCCALCSIZE, WM_NCHITTEST};
    // SAFETY: the check's own window and menu.
    let close = || unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    match message {
        WM_NCCALCSIZE if w.0 != 0 => Some(LRESULT(0)),
        WM_NCHITTEST => Some(LRESULT(HTCLIENT as isize)),
        // SAFETY: a plain query.
        WM_KEYDOWN if w.0 == usize::from(b'W') && unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0 => {
            // It puts its things away first, as real ones do: a window gone
            // within 20 ms of the key goes with no picture to play.
            std::thread::sleep(Duration::from_millis(40));
            close();
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let seen = nightsky_win::window_motion::visible(hwnd.0 as isize)?;
            let scale = nightsky_win::window_motion::scale_of(hwnd.0 as isize);
            let mut at = windows::Win32::Foundation::POINT { x: (l.0 & 0xFFFF) as i16 as i32, y: (l.0 >> 16 & 0xFFFF) as i16 as i32 };
            // SAFETY: as above.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut at);
                if at.y < seen.top + (46.0 * scale) as i32 {
                    if at.x > seen.right - (44.0 * scale) as i32 {
                        close();
                    } else if at.x > seen.right - (88.0 * scale) as i32 {
                        // Its own maximize button.
                        let to = if nightsky_win::window_motion::zoomed(hwnd.0 as isize) { windows::Win32::UI::WindowsAndMessaging::SW_RESTORE } else { windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE };
                        let _ = ShowWindow(hwnd, to);
                    }
                    return Some(LRESULT(0));
                }
                let menu = CreatePopupMenu().unwrap();
                AppendMenuW(menu, MF_STRING, 1, w!("Close this window")).unwrap();
                let picked = TrackPopupMenu(menu, TPM_RETURNCMD, at.x, at.y, None, hwnd, None);
                let _ = DestroyMenu(menu);
                if picked.0 == 1 {
                    close();
                }
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

unsafe extern "system" fn painted(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if DRAWN.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some(done) = drawn_frame(hwnd, message, w, l) {
            return done;
        }
    }
    // SAFETY: painting our own window, and default handling for the rest.
    unsafe {
        match message {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let (cw, ch) = (rc.right.max(1) as u32, rc.bottom.max(1) as u32);
                let px = match LOOK.load(std::sync::atomic::Ordering::Relaxed) {
                    0 => quarters(cw, ch),
                    look => made_up_app(cw, ch, look == 2),
                };
                let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: cw as i32, biHeight: -(ch as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
                SetDIBitsToDevice(dc, 0, 0, cw, ch, 0, 0, 0, ch, px.as_ptr().cast(), &info, DIB_RGB_COLORS);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            // A target that won't close: a "Save?" answered no.
            windows::Win32::UI::WindowsAndMessaging::WM_CLOSE if REFUSE.load(std::sync::atomic::Ordering::Relaxed) => LRESULT(0),
            // Where it was asked, as it sees it, kept for the check to read.
            windows::Win32::UI::WindowsAndMessaging::WM_NCHITTEST if UNAWARE.load(std::sync::atomic::Ordering::Relaxed) => {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetPropW(hwnd, w!("NightSky-asked"), Some(windows::Win32::Foundation::HANDLE((l.0 & 0xFFFF_FFFF) as *mut _)));
                DefWindowProcW(hwnd, message, w, l)
            }
            _ => DefWindowProcW(hwnd, message, w, l),
        }
    }
}

unsafe extern "system" fn plain(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: default handling for the check's own window.
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

/// A window of the check's own, taken down when dropped.
pub(super) struct Own(pub HWND);

impl Own {
    /// An ordinary window whose client area is `w` x `h` in four quarters,
    /// shown without taking the keyboard.
    pub fn quartered(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self::titled("Project Night Sky fly check", x, y, w, h)
    }

    /// The same, with this title.
    pub fn titled(title: &str, x: i32, y: i32, w: i32, h: i32) -> Self {
        Self::made(title, x, y, w, h, true)
    }

    /// The same, shown or not yet.
    pub fn made(title: &str, x: i32, y: i32, w: i32, h: i32, show: bool) -> Self {
        // SAFETY: a window of the check's own, made and shown on this thread.
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("NightSky-fly-check");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(painted), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
            let _ = AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0));
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, &windows::core::HSTRING::from(title), WS_OVERLAPPEDWINDOW, x, y, r.right - r.left, r.bottom - r.top, None, None, Some(instance.into()), None).unwrap();
            if show {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = UpdateWindow(hwnd);
            }
            Self(hwnd)
        }
    }

    /// An orange stage over everything, which never takes the keyboard: the
    /// flights' targets are marks on it, never the real dock.
    pub fn stage(at: Rect) -> Self {
        // SAFETY: a window of the check's own, made and shown on this thread.
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("NightSky-fly-stage");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: class, hbrBackground: CreateSolidBrush(COLORREF(0x0040_90F0)), ..Default::default() });
            let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("Project Night Sky fly stage"), WS_POPUP, at.left, at.top, at.width(), at.height(), None, None, Some(instance.into()), None).unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(hwnd);
            Self(hwnd)
        }
    }

    pub fn id(&self) -> isize {
        self.0.0 as isize
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        // SAFETY: the check's own window.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// The process's private memory, in KB.
pub(super) fn private_kb() -> u64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: reads into a local struct sized as told.
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb);
    }
    counters.PrivateUsage as u64 / 1024
}

/// A colour's share of a picture's pixels (BGRA, within 40 of each channel).
fn share_of(px: &[u8], colour: [u8; 4]) -> f32 {
    let n = px.len() / 4;
    let hits = px.chunks_exact(4).filter(|p| (0..3).all(|c| (i32::from(p[c]) - i32::from(colour[c])).abs() < 40) && p[3] > 200).count();
    hits as f32 / n.max(1) as f32
}

/// Every effect drawn off screen from a picture in four colours, frame by
/// frame: the Genie starts exactly on the window and ends exactly in the icon,
/// both ways; the Dissolve starts whole and is all gone at its time; the Fade
/// too. With `NIGHTSKY_PREVIEW_DIR` set, a strip of each.
#[test]
#[ignore = "live: draws with the graphics card"]
fn every_effect_starts_on_the_window_and_ends_on_its_mark() {
    let gpu = Gpu::new().expect("a graphics device");
    let (pw, ph) = (240u32, 160u32);
    let picture = gpu.picture_of(&quarters(pw, ph), pw, ph).unwrap();
    let size = (420u32, 330u32);
    let window = [20.0, 20.0, 260.0, 180.0];
    let icon = [300.0f32, 290.0, 328.0, 318.0];
    let frame = |opacity: f32, progress: f32| Frame {
        target: [size.0 as f32, size.1 as f32],
        opacity,
        progress,
        picture: [pw as f32, ph as f32],
        corner: 8.0,
        dust: 4.0,
        place: [window[0], window[1], window[2] - window[0], window[3] - window[1]],
        sweep: [1.0, 0.35],
        cols: pw / 4,
        seed: 7,
        drift: [70.0, -130.0],
        rows: ph / 4,
        pad: 0.0,
        look: [0.0; 4],
    };
    let at = |px: &[u8], x: u32, y: u32| px[((y * size.0 + x) * 4) as usize..][..4].to_vec();
    let solid = |p: Vec<u8>, c: [u8; 4]| p[3] > 250 && (0..3).all(|k| (i32::from(p[k]) - i32::from(c[k])).abs() < 8);
    // The Genie, out: on the window at the start, in the icon at the end.
    let start = gpu.draw_off_screen(size, &picture, &frame(1.0, 0.0), Draw::Rows(&genie::rows(window, icon, 0.0, true)), None);
    for (k, (x, y)) in [(80, 60), (200, 60), (80, 140), (200, 140)].into_iter().enumerate() {
        assert!(solid(at(&start, x, y), QUARTERS[k]), "quarter {k} at the start: {:?}", at(&start, x, y));
    }
    assert_eq!(at(&start, 10, 10)[3], 0, "nothing outside the window");
    let end = gpu.draw_off_screen(size, &picture, &frame(1.0, 0.0), Draw::Rows(&genie::rows(window, icon, 1.0, true)), None);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let inside = (x as f32) >= icon[0] - 1.0 && (x as f32) < icon[2] + 1.0 && (y as f32) >= icon[1] - 1.0 && (y as f32) < icon[3] + 1.0;
            if !inside {
                assert_eq!(at(&end, x, y)[3], 0, "({x}, {y}) shows at the end, outside the icon");
            }
        }
    }
    assert!(at(&end, 314, 304)[3] > 200, "the icon holds the picture at the end");
    // The Dissolve: whole at the start, gone at the end.
    let whole = gpu.draw_off_screen(size, &picture, &frame(1.0, 0.0), Draw::Dust, None);
    assert!(solid(at(&whole, 80, 60), QUARTERS[0]) && solid(at(&whole, 200, 140), QUARTERS[3]), "whole at the start");
    let gone = gpu.draw_off_screen(size, &picture, &frame(1.0, 1.0), Draw::Dust, None);
    assert!(gone.chunks_exact(4).all(|p| p[3] == 0), "every speck gone at the end");
    // Rounded corners: the window's very corner is clear.
    assert_eq!(at(&whole, 20, 20)[3], 0, "its corner is rounded off");
    // Strips for review.
    let Some(dir) = strips::dir() else { return };
    let ms = 360.0f32;
    let sheet = |name: &str, frames: Vec<strips::Frame>| strips::save(&dir, name, &frames, size, 6, ms, 1, strips::backdrop(false));
    let mut out = Vec::new();
    let mut back = Vec::new();
    let mut dust = Vec::new();
    let mut fade = Vec::new();
    for t in strips::times(ms as u32) {
        let mark = if t >= ms { strips::Mark::Still } else { strips::Mark::Moving };
        let g = (t / ms).min(1.0);
        out.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &frame(1.0, 0.0), Draw::Rows(&genie::rows(window, icon, g, true)), None), ms: t, mark });
        back.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &frame(1.0, 0.0), Draw::Rows(&genie::rows(window, icon, g, false)), None), ms: t, mark });
        let p = t / ms;
        dust.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &frame(1.0, p), Draw::Dust, None), ms: t, mark });
        let f = super::super::mass::bezier(super::super::mass::LIGHT_CURVE, p);
        fade.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &frame(1.0 - f, 0.0), Draw::Rows(&genie::rows(window, window, 0.0, true)), None), ms: t, mark });
    }
    sheet("fly-genie-out.png", out);
    sheet("fly-genie-in.png", back);
    sheet("fly-dissolve.png", dust);
    sheet("fly-fade.png", fade);
}

/// [B4] The new styles drawn off screen from the four-colour picture: the
/// Shatter starts whole, breaks into triangles that fly out and fall, and
/// is all gone at its time; the television goes to a white line, then a
/// dot, then nothing; the Swell grows 8% over the window, then lands in
/// the icon. With `NIGHTSKY_PREVIEW_DIR` set, a strip of each.
#[test]
#[ignore = "live: draws with the graphics card"]
fn the_shatter_the_television_and_the_swell_start_whole_and_end_gone() {
    use super::flight::{SWELL_PEAK_MS, swell, tv_off};
    let gpu = Gpu::new().expect("a graphics device");
    let (pw, ph) = (240u32, 160u32);
    let picture = gpu.picture_of(&quarters(pw, ph), pw, ph).unwrap();
    let size = (520u32, 520u32);
    let window = [140.0f32, 60.0, 380.0, 220.0];
    let icon = Rect::new(400, 470, 428, 498);
    let win = Rect::new(140, 60, 380, 220);
    let shard = |progress: f32| Frame {
        target: [size.0 as f32, size.1 as f32],
        opacity: 1.0,
        progress,
        picture: [pw as f32, ph as f32],
        corner: 8.0,
        dust: 48.0,
        place: [window[0], window[1], window[2] - window[0], window[3] - window[1]],
        cols: pw.div_ceil(48),
        rows: ph.div_ceil(48),
        seed: 11,
        drift: [0.0, 520.0],
        look: [1.0, 0.0, 0.0, 0.0],
        ..Default::default()
    };
    let plain = |opacity: f32, white: f32| Frame { target: [size.0 as f32, size.1 as f32], opacity, picture: [pw as f32, ph as f32], corner: 8.0, look: [0.0, white, 0.0, 0.0], ..Default::default() };
    let at = |px: &[u8], x: u32, y: u32| px[((y * size.0 + x) * 4) as usize..][..4].to_vec();
    let solid = |p: Vec<u8>, c: [u8; 4]| p[3] > 250 && (0..3).all(|k| (i32::from(p[k]) - i32::from(c[k])).abs() < 8);
    let shown = |px: &[u8]| px.chunks_exact(4).filter(|p| p[3] > 0).count();
    // The Shatter: whole, then gone.
    let whole = gpu.draw_off_screen(size, &picture, &shard(0.0), Draw::Dust, None);
    for (k, (x, y)) in [(200, 100), (320, 100), (200, 180), (320, 180)].into_iter().enumerate() {
        assert!(solid(at(&whole, x, y), QUARTERS[k]), "shatter: quarter {k} whole at the start: {:?}", at(&whole, x, y));
    }
    let half = gpu.draw_off_screen(size, &picture, &shard(0.5), Draw::Dust, None);
    let below = (230..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))).filter(|&(x, y)| at(&half, x, y)[3] > 0).count();
    assert!(below > 0, "shards have fallen below the window half way");
    assert_eq!(shown(&gpu.draw_off_screen(size, &picture, &shard(1.0), Draw::Dust, None)), 0, "every shard gone at the end");
    // The television: a white line, a dot, nothing.
    let rows_of = |r: [f32; 4]| genie::rows(r, r, 0.0, true);
    let (line, white, shows) = tv_off(window, 0.55, 1.0);
    let lit = gpu.draw_off_screen(size, &picture, &plain(shows, white), Draw::Rows(&rows_of(line)), None);
    let mid_y = ((line[1] + line[3]) / 2.0) as u32;
    let p = at(&lit, 260, mid_y);
    assert!(p[3] > 200 && p[0] > 200 && p[1] > 200 && p[2] > 200, "a white line across the middle: {p:?}");
    assert_eq!(at(&lit, 260, mid_y + 6)[3], 0, "only a line");
    let (r, white, shows) = tv_off(window, 1.0, 1.0);
    assert_eq!(shown(&gpu.draw_off_screen(size, &picture, &plain(shows, white), Draw::Rows(&rows_of(r)), None)), 0, "nothing at the end");
    // A square picture (a maximized window's, no corners) is whole, as solid as a rounded one.
    let square = Frame { corner: 0.0, ..plain(1.0, 0.0) };
    let whole = gpu.draw_off_screen(size, &picture, &square, Draw::Rows(&rows_of(window)), None);
    for (k, (x, y)) in [(200, 100), (320, 100), (200, 180), (320, 180)].into_iter().enumerate() {
        assert!(solid(at(&whole, x, y), QUARTERS[k]), "square: quarter {k} solid: {:?}", at(&whole, x, y));
    }
    assert!(at(&whole, 141, 61)[3] > 250, "its very corner too");
    // The Swell's path: on the window, 8% bigger, in the icon.
    assert_eq!(swell(win, icon, 0.0, true, 0.13), window);
    assert_eq!(swell(win, icon, 1.0, true, 0.13), [400.0, 470.0, 428.0, 498.0]);
    let Some(dir) = strips::dir() else { return };
    let ms = 630.0f32;
    let sheet = |name: &str, frames: Vec<strips::Frame>| strips::save(&dir, name, &frames, size, 6, ms, 1, strips::backdrop(false));
    let (mut shatter, mut tv, mut grow) = (Vec::new(), Vec::new(), Vec::new());
    for t in strips::times(ms as u32) {
        let mark = if t >= ms { strips::Mark::Still } else { strips::Mark::Moving };
        let p = (t / ms).min(1.0);
        shatter.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &shard(p), Draw::Dust, None), ms: t, mark });
        let (r, white, shows) = tv_off(window, p, 1.0);
        tv.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &plain(shows, white), Draw::Rows(&rows_of(r)), None), ms: t, mark });
    }
    // The Swell on a minimize's own time (360 ms by default), not a close's.
    let minimize = 360.0f32;
    for t in strips::times(minimize as u32) {
        let mark = if t >= minimize { strips::Mark::Still } else { strips::Mark::Moving };
        let s = swell(win, icon, (t / minimize).min(1.0), true, SWELL_PEAK_MS / minimize);
        grow.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &plain(1.0, 0.0), Draw::Rows(&rows_of(s)), None), ms: t, mark });
    }
    sheet("fly-b4-shatter.png", shatter);
    sheet("fly-b4-tv.png", tv);
    strips::save(&dir, "fly-b4-swell.png", &grow, size, 6, minimize, 1, strips::backdrop(false));
}

/// [Review, item 3] The shadow, drawn off screen under a picture as a flight
/// draws it: under a window it darkens just past its edges (most below it)
/// and is gone a few blurs out, and leaves the picture itself as it was;
/// under the Genie it bends with the shape; let go, there's none. With
/// `NIGHTSKY_PREVIEW_DIR` set, a strip of the Genie going out with it.
#[test]
#[ignore = "live: draws with the graphics card"]
fn the_shadow_sits_under_the_picture_and_bends_with_it() {
    use super::gpu::{Shade, edges_of};
    let gpu = Gpu::new().expect("a graphics device");
    let (pw, ph) = (240u32, 160u32);
    let picture = gpu.picture_of(&quarters(pw, ph), pw, ph).unwrap();
    let size = (420u32, 330u32);
    let window = [60.0, 40.0, 300.0, 200.0];
    let icon = [300.0f32, 290.0, 328.0, 318.0];
    let frame = Frame { target: [size.0 as f32, size.1 as f32], opacity: 1.0, picture: [pw as f32, ph as f32], corner: 8.0, ..Default::default() };
    let at = |px: &[u8], x: u32, y: u32| px[((y * size.0 + x) * 4) as usize..][..4].to_vec();
    let shade = |edges: Vec<[f32; 4]>, dark: f32| Shade { blur: 10.0, dark, down: 4.0, edges };
    let still = Draw::Rows(&genie::rows(window, window, 0.0, true));
    let plain = gpu.draw_off_screen(size, &picture, &frame, still, None);
    let shaded = gpu.draw_off_screen(size, &picture, &frame, still, Some(&shade(edges_of(window), 0.3)));
    // The picture itself is untouched.
    for (x, y) in [(120, 80), (240, 80), (120, 160), (240, 160)] {
        assert_eq!(at(&plain, x, y), at(&shaded, x, y), "the picture at ({x}, {y})");
    }
    let alpha = |x: u32, y: u32| f32::from(at(&shaded, x, y)[3]) / 255.0;
    let (below, beside, above) = (alpha(180, 203), alpha(57, 120), alpha(180, 37));
    println!("shadow 3 px below {below:.3}, 3 px beside {beside:.3}, 3 px above {above:.3}, 30 px below {:.3}, 45 px below {:.3}", alpha(180, 230), alpha(180, 245));
    assert!((0.15..=0.3).contains(&below), "dark just below: {below}");
    assert!(below > beside && beside > above && above > 0.02, "most below, least above: {below} {beside} {above}");
    assert!(alpha(180, 245) < 0.01 && alpha(5, 120) < 0.01, "gone a few blurs out");
    // Let go: nothing.
    let none = gpu.draw_off_screen(size, &picture, &frame, still, Some(&shade(edges_of(window), 0.0)));
    assert_eq!(none, plain, "a shadow let go draws nothing");
    // Under the Genie, halfway: just outside its wall at the neck, shadow;
    // where the window was (and the shape isn't now), little.
    let rows = genie::rows(window, icon, 0.5, true);
    let edges: Vec<[f32; 4]> = rows.iter().map(|r| [r.left.0, r.left.1, r.right.0, r.right.1]).collect();
    let mid = gpu.draw_off_screen(size, &picture, &frame, Draw::Rows(&rows), Some(&shade(edges.clone(), 0.3)));
    let row = rows[genie::ROWS * 3 / 4];
    let (wx, wy) = ((row.left.0 - 3.0) as u32, row.left.1 as u32);
    let near = f32::from(at(&mid, wx, wy)[3]) / 255.0;
    let far = f32::from(at(&mid, 70, 190)[3]) / 255.0;
    println!("Genie halfway: 3 px off its wall {near:.3}, where the window's corner was {far:.3}");
    assert!(near > 0.08, "shadow along the bent wall: {near}");
    assert!(far < near, "none where the shape isn't");
    // A strip for review: going out, the shadow let go over the first quarter.
    let Some(dir) = strips::dir() else { return };
    let ms = 360.0f32;
    let mut out = Vec::new();
    for t in strips::times(ms as u32) {
        let mark = if t >= ms { strips::Mark::Still } else { strips::Mark::Moving };
        let g = (t / ms).min(1.0);
        let level = 1.0 - { let x = (g / 0.25).clamp(0.0, 1.0); x * x * (3.0 - 2.0 * x) };
        let rows = genie::rows(window, icon, g, true);
        let edges: Vec<[f32; 4]> = rows.iter().map(|r| [r.left.0, r.left.1, r.right.0, r.right.1]).collect();
        out.push(strips::Frame { pixels: gpu.draw_off_screen(size, &picture, &frame, Draw::Rows(&rows), Some(&shade(edges, 0.3 * level))), ms: t, mark });
    }
    strips::save(&dir, "fly-genie-out-shadow.png", &out, size, 6, ms, 1, strips::backdrop(true));
}

/// Live, on windows of the check's own: a test window's picture flies to a mark
/// on an orange stage, as Scale (DWM's thumbnail alone, on the overlay) and as
/// the Genie (from the thumbnail, then the captured picture on the graphics
/// card). The first frame is up at once, every frame takes under 8 ms, the
/// thumbnail really shows on the overlay, and the overlay is gone after. Also
/// says what the warm device costs.
#[test]
#[ignore = "live: shows windows of its own on the main screen"]
fn a_window_flies_to_its_mark_on_screen() {
    if !clean("island::fly::tests::a_window_flies_to_its_mark_on_screen") {
        return;
    }
    aware();
    let (screen, work) = screen();
    let stage = Own::stage(Rect::new(work.right - 760, work.bottom - 300, work.right - 40, work.bottom - 20));
    let mark = Rect::new(work.right - 420, work.bottom - 120, work.right - 364, work.bottom - 64);
    let source = Own::quartered(work.right - 1400, work.bottom - 800, 480, 320);
    pump(400);
    let before = private_kb();
    let cold = Instant::now();
    let gpu = Gpu::new().expect("a graphics device");
    let cold_ms = cold.elapsed().as_secs_f32() * 1000.0;
    let warm_kb = private_kb().saturating_sub(before);
    println!("warm device: {cold_ms:.0} ms to make, {warm_kb} KB of private memory");
    let (done, grabs) = std::sync::mpsc::channel();
    let grabber = super::grab::Grabber::start(&gpu.capture, done, || {});
    let from = nightsky_win::window_motion::visible(source.id()).unwrap();
    let outer = nightsky_win::window_motion::outer(source.id()).unwrap();
    let part = RECT { left: from.left - outer.left, top: from.top - outer.top, right: from.right - outer.left, bottom: from.bottom - outer.top };
    let scale = nightsky_win::window_motion::scale_of(source.id());
    let pacer = Pacer::new();
    for effect in [Effect::Scale, Effect::Genie] {
        let ms = 360.0;
        let mut flight = Flight::new(&gpu, source.id(), effect, Way::Out, from, mark, part, ms, scale, screen, 5.0).expect("a flight");
        let overlay = flight.overlay.hwnd;
        let stand_in = super::grab::StandIn::of(source.id(), part).expect("a stand-in");
        if effect == Effect::Genie {
            grabber.ask(1, &stand_in);
        }
        let asked = Instant::now();
        flight.start(&gpu);
        // SAFETY: waits for DWM to put the frame up.
        let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        let first_ms = asked.elapsed().as_secs_f32() * 1000.0;
        let mut seen_thumbnail = None;
        let mut picture_at = None;
        loop {
            drain();
            if let Ok(Ok(grabbed)) = grabs.try_recv() {
                let picture = gpu.picture(&grabbed.texture, grabbed.size.0, grabbed.size.1).unwrap();
                picture_at = Some(asked.elapsed().as_secs_f32() * 1000.0);
                flight.with_picture(picture);
            }
            let now = Instant::now();
            // Halfway through Scale: what the overlay shows, read back from it
            // (a capture of our own overlay window, kept in memory).
            if effect == Effect::Scale && seen_thumbnail.is_none() && flight.time(now) > 0.3 {
                let id = 2;
                let (tell, heard) = std::sync::mpsc::channel();
                let peek = super::grab::Grabber::start(&gpu.capture, tell, || {});
                peek.ask_window(id, overlay.0 as isize);
                if let Ok(Ok(g)) = heard.recv_timeout(Duration::from_millis(500)) {
                    let px = gpu.read_back(&g.texture, g.size.0, g.size.1);
                    seen_thumbnail = Some(QUARTERS.map(|c| share_of(&px, c)));
                }
            }
            if !flight.draw(&gpu, now) {
                break;
            }
            pacer.wait_until(pacer.next(Instant::now(), 0.0));
        }
        let (frames, worst) = (flight.frames, flight.worst_ms);
        drop(flight);
        // SAFETY: a plain query.
        let overlay_gone = !unsafe { IsWindow(Some(overlay)) }.as_bool();
        println!("{effect:?}: first frame up {first_ms:.1} ms after the ask, {frames} frames, worst {worst:.2} ms; picture in at {picture_at:?} ms; overlay gone: {overlay_gone}");
        if let Some(shares) = seen_thumbnail {
            println!("  the overlay halfway showed red {:.1}%, green {:.1}%, blue {:.1}%, magenta {:.1}% of its pixels", shares[0] * 100.0, shares[1] * 100.0, shares[2] * 100.0, shares[3] * 100.0);
            assert!(shares.iter().all(|s| *s > 0.005), "the thumbnail shows on the overlay: {shares:?}");
        }
        assert!(overlay_gone, "the overlay goes with its flight");
        assert!(first_ms < 16.0, "first frame within 16 ms: {first_ms}");
        assert!(worst < 8.0, "every frame under 8 ms: {worst}");
        assert!(frames as f32 >= ms / 1000.0 * 60.0, "drawn at the screen's rate: {frames}");
        if effect == Effect::Genie {
            assert!(picture_at.is_some(), "the picture came for the Genie");
        }
        drop(stand_in);
        pump(100);
    }
    drop(gpu);
    pump(200);
    println!("after the device went: {} KB more than before it", private_kb().saturating_sub(before));
    drop(stage);
}

/// Not a check: the window a live check flies, in a process of its own
/// (window motion leaves Project Night Sky's own windows alone). Runs only when a
/// check starts it, with `NIGHTSKY_FLY_TARGET` = "x,y,w,h", until its window
/// is closed.
#[test]
#[ignore = "live: a check's target window"]
fn target_window() {
    let Some(at) = std::env::var_os("NIGHTSKY_FLY_TARGET") else { return };
    let at: Vec<i32> = at.to_string_lossy().split(',').map(|n| n.parse().unwrap()).collect();
    REFUSE.store(std::env::var_os("NIGHTSKY_FLY_REFUSE").is_some(), std::sync::atomic::Ordering::Relaxed);
    let look = match std::env::var("NIGHTSKY_FLY_LOOK").as_deref() {
        Ok("light") => 1,
        Ok("dark") => 2,
        _ => 0,
    };
    LOOK.store(look, std::sync::atomic::Ordering::Relaxed);
    DRAWN.store(std::env::var_os("NIGHTSKY_FLY_DRAWN").is_some(), std::sync::atomic::Ordering::Relaxed);
    let unaware = std::env::var_os("NIGHTSKY_FLY_UNAWARE").is_some();
    UNAWARE.store(unaware, std::sync::atomic::Ordering::Relaxed);
    if unaware {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_UNAWARE, SetThreadDpiAwarenessContext};
        // SAFETY: this thread's own setting; its window is made after.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) };
    } else {
        aware();
    }
    // More than one (`NIGHTSKY_FLY_COUNT`), as an app with several: the others
    // are "Project Night Sky fly target 2" and on, each a little further down.
    let show_after: Option<u64> = std::env::var("NIGHTSKY_FLY_SHOW_AFTER").ok().and_then(|n| n.parse().ok());
    let count: i32 = std::env::var("NIGHTSKY_FLY_COUNT").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    let owns: Vec<Own> = (0..count)
        .map(|i| {
            let title = match i {
                _ if unaware => "Project Night Sky fly unaware".to_string(),
                0 => "Project Night Sky fly target".to_string(),
                _ => format!("Project Night Sky fly target {}", i + 1),
            };
            Own::made(&title, at[0] + 40 * i, at[1] + 40 * i, at[2], at[3], show_after.is_none())
        })
        .collect();
    // Shown a moment later, as an app opening (`NIGHTSKY_FLY_SHOW_AFTER`, ms).
    if let Some(ms) = show_after {
        pump(ms);
        for own in &owns {
            // SAFETY: this process's own window.
            unsafe {
                let _ = ShowWindow(own.0, SW_SHOWNOACTIVATE);
                let _ = UpdateWindow(own.0);
            }
        }
    }
    // A tool window (`NIGHTSKY_FLY_TOOL`): one the installed Project Night Sky leaves
    // alone, so only the check's own fly thread moves it.
    if std::env::var_os("NIGHTSKY_FLY_TOOL").is_some() {
        use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_EX_TOOLWINDOW};
        for own in &owns {
            // SAFETY: this process's own window.
            unsafe {
                SetWindowLongPtrW(own.0, GWL_EXSTYLE, GetWindowLongPtrW(own.0, GWL_EXSTYLE) | WS_EX_TOOLWINDOW.0 as isize);
                let _ = SetWindowPos(own.0, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
        }
    }
    if std::env::var_os("NIGHTSKY_FLY_TOPMOST").is_some() {
        use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
        for own in &owns {
            // SAFETY: this process's own window.
            let _ = unsafe { SetWindowPos(own.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }
    if look == 2 {
        for own in &owns {
            // A dark title bar for the dark app (DWMWA_USE_IMMERSIVE_DARK_MODE).
            let on = 1u32;
            // SAFETY: the check's own window, a value of the size told.
            let _ = unsafe { windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(own.0, windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(20), (&on as *const u32).cast(), 4) };
        }
    }
    let mut msg = MSG::default();
    // SAFETY: this thread's own queue, until its windows are gone.
    unsafe {
        while owns.iter().any(|own| IsWindow(Some(own.0)).as_bool()) && windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    std::mem::forget(owns);
}

/// The target window of a check, once it's up.
fn target(class: &str, title: &str, ms: u64) -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let (class, title) = (windows::core::HSTRING::from(class), windows::core::HSTRING::from(title));
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        // SAFETY: a plain query.
        if let Ok(hwnd) = unsafe { FindWindowW(&class, &title) } {
            return Some(hwnd);
        }
        pump(10);
    }
    None
}

/// A flight's overlay, while there is one.
fn overlay_now() -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    // SAFETY: a plain query for a window of ours.
    unsafe { FindWindowW(w!("NightSky-fly"), None) }.ok()
}

fn iconic(hwnd: HWND) -> bool {
    // SAFETY: a plain query.
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(hwnd) }.as_bool()
}

/// Waits (taking this thread's messages) until `what` gives something.
fn until<T>(ms: u64, mut what: impl FnMut() -> Option<T>) -> Option<(T, f32)> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        if let Some(t) = what() {
            return Some((t, start.elapsed().as_secs_f32() * 1000.0));
        }
        drain();
        std::thread::yield_now();
    }
    None
}

/// Every frame DWM puts up of one of our windows (a flight's overlay), a
/// third the size, with when it came: for strips. Only ever our own window.
struct Recorder {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    window: std::sync::mpsc::Sender<(isize, Instant)>,
    seen: std::sync::mpsc::Receiver<(Vec<strips::Frame>, (u32, u32))>,
}

impl Recorder {
    fn of(hwnd: HWND, zero: Instant) -> Self {
        let recorder = Self::ready();
        recorder.watch(hwnd, zero);
        recorder
    }

    /// Makes its graphics device and waits for a window to record: making a
    /// device holds up every other device in the process for a frame or so,
    /// so it's made before a flight, not during one.
    fn ready() -> Self {
        use std::sync::atomic::Ordering;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let (window, told) = std::sync::mpsc::channel::<(isize, Instant)>();
        let (made, device) = std::sync::mpsc::channel::<()>();
        let (done, seen) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
            use windows::Graphics::DirectX::DirectXPixelFormat;
            use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
            use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
            use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
            use windows::core::Interface;
            const K: u32 = 3;
            let mut frames = Vec::new();
            let mut size = (0, 0);
            let gpu = Gpu::new().unwrap();
            let _ = made.send(());
            let Ok((id, zero)) = told.recv() else { return };
            let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().unwrap();
            // A window just shown can't be captured for a moment.
            // SAFETY: a window of ours.
            let Some((item, _)) = until(200, || unsafe { interop.CreateForWindow::<GraphicsCaptureItem>(HWND(id as *mut _)) }.ok()) else {
                let _ = done.send((frames, size));
                return;
            };
            // A window gone before its capture starts has no size: nothing to record.
            let pool = item.Size().and_then(|s| Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.capture, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, s));
            let Ok((pool, session)) = pool.and_then(|p| p.CreateCaptureSession(&item).map(|s| (p, s))) else {
                println!("recorder: no capture of the overlay ({:?})", item.Size());
                let _ = done.send((frames, size));
                return;
            };
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetIsCursorCaptureEnabled(false);
            session.StartCapture().unwrap();
            while !stopping.load(Ordering::Acquire) {
                let Ok(frame) = pool.TryGetNextFrame() else {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                };
                let ms = zero.elapsed().as_secs_f32() * 1000.0;
                let content = frame.ContentSize().unwrap();
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface().unwrap().cast().unwrap();
                // SAFETY: asks the surface for its Direct3D side.
                let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.unwrap();
                let (w, h) = (content.Width as u32, content.Height as u32);
                let px = gpu.read_back(&texture, w, h);
                let (sw, sh) = (w / K, h / K);
                let mut small = Vec::with_capacity((sw * sh * 4) as usize);
                for y in 0..sh {
                    for x in 0..sw {
                        let at = (((y * K) * w + x * K) * 4) as usize;
                        small.extend_from_slice(&px[at..at + 4]);
                    }
                }
                if size == (0, 0) {
                    size = (sw, sh);
                }
                if (sw, sh) == size {
                    frames.push(strips::Frame { pixels: small, ms, mark: strips::Mark::Moving });
                }
            }
            let _ = done.send((frames, size));
            // Closing a capture of a window that's gone (the overlay, once its
            // flight lands) can hang this thread: what it saw is already
            // back, and nothing waits on it.
            let _ = session.Close();
            let _ = pool.Close();
        });
        let _ = device.recv_timeout(Duration::from_secs(5));
        Self { stop, window, seen }
    }

    /// Records `hwnd`, a window of ours, timing frames from `zero`.
    fn watch(&self, hwnd: HWND, zero: Instant) {
        let _ = self.window.send((hwnd.0 as isize, zero));
    }

    /// Stops, and writes a strip of what it saw as `name` when strips are asked for.
    fn save(self, name: &str) -> usize {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        let (mut frames, size) = self.seen.recv_timeout(Duration::from_secs(3)).expect("the recorder's frames");
        let n = frames.len();
        if let (Some(dir), Some(last)) = (strips::dir(), frames.last_mut()) {
            last.mark = strips::Mark::Still;
            let end = last.ms;
            strips::save(&dir, name, &frames, size, 8, end, 1, strips::backdrop(false));
        }
        n
    }
}

fn settings() -> super::Settings {
    super::Settings {
        minimize: nightsky_engine::MinimizeEffect::Genie,
        close: nightsky_engine::CloseEffect::Dissolve,
        minimize_ms: 360.0,
        close_ms: 630.0,
        dust: 5.0,
        glide: true,
        snap: 25,
        snap_keys: super::arrange::Keys { alt: true, ..super::arrange::Keys::default() },
        snap_resize: true,
        snap_outline: true,
        slide_snap: true,
        slowdown: super::glide::FRICTION,
        calm: false,
        // Off unless a check is of them: they hide windows.
        morph: false,
        morph_ms: 250.0,
        open: false,
        open_ms: 200.0,
        switch: false,
        switch_ms: 200.0,
        motion: nightsky_theme::Motion::Snap,
    }
}

/// Live, with a test window in a process of its own and a mark on the check's
/// stage as its dock icon: Project Night Sky's minimize covers the window with its picture
/// and flies it into the icon (first frame within 16 ms of the ask, every frame
/// under 8 ms), the icon hears it land, and the overlay goes; Project Night Sky's restore
/// flies it back out and the window comes up as it lands, with no moment where
/// neither shows; the window's own minimize (its menu's command, as its button
/// sends) flies within 33 ms. Nothing of anyone else's flies: only the target's
/// process.
#[test]
#[ignore = "live: windows of its own fly on the main screen, and the target takes the keyboard as it comes back"]
fn a_window_minimizes_into_its_icon_and_comes_back() {
    use nightsky_win::window_motion as wm;
    use std::sync::atomic::Ordering;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_MINIMIZE, WM_CLOSE, WM_SYSCOMMAND};
    if !clean("island::fly::tests::a_window_minimizes_into_its_icon_and_comes_back") {
        return;
    }
    aware();
    super::WINDHAWK_UNSEEN.store(true, Ordering::Release);
    let (_, work) = screen();
    let stage = Own::stage(Rect::new(work.right - 760, work.bottom - 160, work.right - 40, work.bottom - 20));
    let mark = Rect::new(work.right - 420, work.bottom - 120, work.right - 364, work.bottom - 64);
    let (x, y) = (work.right - 1400, work.bottom - 820);
    let host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &format!("{x},{y},480,320"))]);
    let hwnd = target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the target window");
    let id = hwnd.0 as isize;
    super::ONLY_PROCESS.store(wm::process_of(id), Ordering::Release);
    pump(400);
    // The border worked out for a window that isn't showing is the one it has.
    let (seen, outer) = (wm::visible(id).unwrap(), wm::outer(id).unwrap());
    let measured = (seen.left - outer.left, seen.top - outer.top, outer.right - seen.right, outer.bottom - seen.bottom);
    let frame = wm::frame_of(id);
    println!("border: measured {measured:?}, worked out {:?} from a {frame} px frame", wm::border_of(frame));
    assert_eq!(wm::border_of(frame), measured);
    // Maximized, the whole frame hangs off the free area.
    let (_, _, free) = wm::screen_of(id).unwrap();
    // SAFETY: the check's own target window.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE) };
    pump(300);
    let big = wm::outer(id).unwrap();
    println!("maximized: {big:?} on a free area {free:?}");
    assert_eq!(big, Rect::new(free.left - frame, free.top - frame, free.right + frame, free.bottom + frame));
    // SAFETY: the same.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE) };
    pump(300);
    let (hits, heard) = std::sync::mpsc::channel();
    let fly = super::Fly::start_with(settings(), Box::new(move |show| {
        if let DockShow::Hit(key, screen) = show {
            let _ = hits.send((key, screen));
        }
    }));
    until(3000, || (fly.status_json()["ready"] == true).then_some(())).expect("the fly thread ready");
    let monitor = wm::screen_of(id).unwrap().0;
    super::docks::publish(vec![(monitor, super::docks::Placed { middle: mark, icons: vec![super::docks::Icon { key: "check".into(), windows: vec![id], at: mark }] })]);
    let report = |what: &str| {
        let s = landed(&fly);
        println!("{what}: first frame {} ms after, longest frame {} ms; {}", s["first_frame_ms"], s["worst_frame_ms"], s["last_flight"]);
        (s["first_frame_ms"].as_f64().unwrap_or(99.0), s["worst_own_frame_ms"].as_f64().unwrap_or(99.0))
    };

    // Project Night Sky's minimize.
    let recorder = Recorder::ready();
    let asked = Instant::now();
    assert!(nightsky_win::window::minimize(id), "taken over");
    let (overlay, up_ms) = until(200, overlay_now).expect("an overlay");
    recorder.watch(overlay, asked);
    let ((key, screen), _) = until(2000, || heard.try_recv().ok()).expect("it lands in its icon");
    assert_eq!((key.as_str(), screen), ("check", monitor));
    assert!(iconic(hwnd), "minimized");
    let (_, gone_ms) = until(500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    let frames = recorder.save("fly-w2-minimize.png");
    let (first, worst) = report(&format!("Project Night Sky's minimize (overlay up {up_ms:.1} ms, gone {gone_ms:.0} ms after landing, {frames} frames seen)"));
    assert!(first < 16.0 && worst < 8.0);

    // Project Night Sky's restore: never a moment with neither the picture nor the window.
    pump(300);
    let asked = Instant::now();
    assert!(nightsky_win::focus::bring_forward(id), "taken over");
    let mut recorder = None;
    let mut gap_at = None;
    let (_, back_ms) = until(2000, || {
        let (showing, minimized) = (overlay_now(), iconic(hwnd));
        if let Some(o) = showing
            && recorder.is_none()
        {
            recorder = Some(Recorder::of(o, asked));
        }
        if recorder.is_some() && showing.is_none() && minimized && gap_at.is_none() {
            gap_at = Some(asked.elapsed());
        }
        (recorder.is_some() && showing.is_none() && !minimized).then_some(())
    })
    .expect("the window back and the overlay gone");
    let frames = recorder.map_or(0, |r| r.save("fly-w2-restore.png"));
    let (first, worst) = report(&format!("Project Night Sky's restore (back, overlay gone, {back_ms:.0} ms after; {frames} frames seen)"));
    assert_eq!(gap_at, None, "a moment with neither the picture nor the window");
    assert!(!iconic(hwnd));
    assert!(first < 16.0 && worst < 8.0);

    // The window's own minimize.
    pump(300);
    let recorder = Recorder::ready();
    let asked = Instant::now();
    // SAFETY: a message to the check's own target window.
    unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) }.unwrap();
    let mut gone_at = None;
    let (overlay, up_ms) = until(300, || {
        if gone_at.is_none() && iconic(hwnd) {
            gone_at = Some(asked.elapsed().as_secs_f32() * 1000.0);
        }
        overlay_now()
    })
    .expect("an overlay");
    recorder.watch(overlay, asked);
    until(2000, || heard.try_recv().ok()).expect("it lands in its icon");
    until(500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    let frames = recorder.save("fly-w2-own-minimize.png");
    let (_, worst) = report(&format!("the window's own minimize (minimized at {gone_at:?} ms, overlay up at {up_ms:.1} ms; {frames} frames seen)"));
    assert!(up_ms < 33.0, "the first frame within 33 ms of the window's own minimize: {up_ms}");
    assert!(worst < 8.0);

    // SAFETY: closes the check's own target window; its process ends.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    assert_eq!(host.wait(), 0);
    drop(stage);
}

/// A player's play/pause brings its window forward and looks 200 ms later
/// whether it's in front before sending its key. A minimized window brought
/// forward with its flight out of the dock isn't back by then; brought
/// forward at once, it is, and nothing flies.
#[test]
#[ignore = "live: a window of its own minimizes and comes back, taking the keyboard"]
fn a_window_brought_forward_at_once_is_in_front_before_its_key() {
    use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow, WM_CLOSE};
    if !clean("island::fly::tests::a_window_brought_forward_at_once_is_in_front_before_its_key") {
        return;
    }
    aware();
    let (_, work) = screen();
    let (fly, _) = fly_ready();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    let monitor = nightsky_win::window_motion::screen_of(id).unwrap().0;
    let mark = Rect::new(work.right - 420, work.bottom - 120, work.right - 364, work.bottom - 64);
    super::docks::publish(vec![(monitor, super::docks::Placed { middle: mark, icons: vec![super::docks::Icon { key: "check".into(), windows: vec![id], at: mark }] })]);
    let minimize = || {
        // SAFETY: the check's own target window, minimized as it is (no flight).
        let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
        until(1000, || iconic(hwnd).then_some(())).expect("minimized");
        until(1500, || overlay_now().is_none().then_some(())).expect("no overlay");
        pump(300);
    };
    let in_front = || !iconic(hwnd) && front() == hwnd;

    // With its flight: taken over, and not back 200 ms later.
    minimize();
    assert!(nightsky_win::focus::bring_forward(id), "taken over");
    pump(200);
    let flying_back = in_front();
    let (_, flown_ms) = until(2000, || (in_front() && overlay_now().is_none()).then_some(())).expect("back after its flight");
    println!("with its flight: in front 200 ms after: {flying_back}; back {:.0} ms after that", flown_ms);
    assert!(!flying_back, "a flight is still on its way at 200 ms");

    // At once: back and in front within 200 ms, and nothing flies.
    minimize();
    let flights = fly.status_json()["flights"].as_u64().unwrap();
    assert!(nightsky_win::focus::bring_forward_now(id));
    let (_, back_ms) = until(200, || in_front().then_some(())).expect("back and in front within 200 ms");
    println!("at once: in front {back_ms:.1} ms after");
    pump(300);
    assert!(in_front() && overlay_now().is_none(), "it stays, and nothing flies");
    assert_eq!(fly.status_json()["flights"].as_u64().unwrap(), flights);

    // SAFETY: closes the check's own target window; its process ends.
    unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    assert_eq!(host.wait(), 0);
}

/// A target window in a process of its own at (`x`, `y`), 480 x 320; only
/// its process may fly from here on.
fn spawn_target(x: i32, y: i32, refuse: bool) -> (Clean, HWND) {
    spawn_target_as(x, y, if refuse { &[("NIGHTSKY_FLY_REFUSE", "1")] } else { &[] })
}

/// The same, with these set too.
pub(super) fn spawn_target_as(x: i32, y: i32, also: &[(&str, &str)]) -> (Clean, HWND) {
    use std::sync::atomic::Ordering;
    let at = format!("{x},{y},480,320");
    let mut vars = vec![("NIGHTSKY_FLY_TARGET", at.as_str())];
    vars.extend(also);
    let host = Clean::run("island::fly::tests::target_window", &vars);
    let hwnd = target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the target window");
    super::ONLY_PROCESS.store(nightsky_win::window_motion::process_of(hwnd.0 as isize), Ordering::Release);
    // Over whatever is there, without taking the keyboard.
    use windows::Win32::UI::WindowsAndMessaging::{HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
    for order in [HWND_TOPMOST, HWND_NOTOPMOST] {
        // SAFETY: the check's own target window.
        let _ = unsafe { SetWindowPos(hwnd, Some(order), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
    pump(300);
    (host, hwnd)
}

fn alive(hwnd: HWND) -> bool {
    // SAFETY: a plain query.
    unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

/// The fly thread's status once a flight's frames are counted: it says so
/// just after the flight's overlay goes, so a check reading it at once may
/// be a moment early.
fn landed(fly: &super::Fly) -> serde_json::Value {
    until(200, || Some(fly.status_json()).filter(|s| !s["worst_frame_ms"].is_null())).map_or_else(|| fly.status_json(), |(s, _)| s)
}

/// The process's own CPU time so far, in ms.
fn cpu_ms() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut a, mut b, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: reads into local structs.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut kernel, &mut user) };
    let ms = |t: FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 10_000.0;
    ms(kernel) + ms(user)
}

/// Starts the fly thread for a check, with Windhawk out of the way (it
/// can't enter this process), and waits until it's ready.
fn fly_ready() -> (super::Fly, std::sync::mpsc::Receiver<(String, isize)>) {
    super::WINDHAWK_UNSEEN.store(true, std::sync::atomic::Ordering::Release);
    let (hits, heard) = std::sync::mpsc::channel();
    let fly = super::Fly::start_with(settings(), Box::new(move |show| {
        if let DockShow::Hit(key, screen) = show {
            let _ = hits.send((key, screen));
        }
    }));
    until(3000, || (fly.status_json()["ready"] == true).then_some(())).expect("the fly thread ready");
    (fly, heard)
}

/// Live, with target windows in processes of their own: Project Night Sky's own close
/// waits 60 ms at most for the window's picture, and as the window goes its
/// picture dissolves where it was, within a frame of it going; a window that
/// refuses to close (a "Save?" answered no) plays nothing. Also finds out
/// whether DWM keeps a hidden window's last picture in a thumbnail (which would
/// make Alt+F4's early picture unneeded), and what taking a picture costs.
#[test]
#[ignore = "live: windows of its own close on the main screen"]
fn a_closed_window_dissolves_and_a_cancelled_close_plays_nothing() {
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};
    if !clean("island::fly::tests::a_closed_window_dissolves_and_a_cancelled_close_plays_nothing") {
        return;
    }
    aware();
    let (_, work) = screen();
    let (x, y) = (work.right - 1400, work.bottom - 820);
    let (fly, _) = fly_ready();

    // Project Night Sky's own close.
    let (host, hwnd) = spawn_target(x, y, false);
    let recorder = Recorder::ready();
    let asked = Instant::now();
    assert!(nightsky_win::window::close(hwnd.0 as isize));
    let held_ms = asked.elapsed().as_secs_f32() * 1000.0;
    let (_, gone_ms) = until(1000, || (!alive(hwnd)).then_some(())).expect("the window goes");
    let (overlay, up_ms) = until(200, overlay_now).expect("its picture plays");
    recorder.watch(overlay, asked);
    until(1500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    let frames = recorder.save("fly-w3-dissolve.png");
    let s = landed(&fly);
    println!("Project Night Sky's close: held {held_ms:.1} ms for the picture, the window gone {gone_ms:.1} ms later, its dust up {up_ms:.1} ms after that ({} ms after it went by the event), longest frame {} ms, {frames} frames seen", s["first_frame_ms"], s["worst_frame_ms"]);
    // The wait is 60 ms; a busy Windows may wake the waiting thread a few ms late.
    assert!(held_ms < 66.0, "the close waited {held_ms} ms");
    assert!(s["first_frame_ms"].as_f64().unwrap() < 16.0 && s["worst_own_frame_ms"].as_f64().unwrap() < 8.0);
    assert_eq!(host.wait(), 0);

    // A close that's refused plays nothing.
    let (host, hwnd) = spawn_target(x, y, true);
    let flown = fly.status_json()["flights"].as_u64().unwrap();
    let asked = Instant::now();
    nightsky_win::window::close(hwnd.0 as isize);
    let held_ms = asked.elapsed().as_secs_f32() * 1000.0;
    let seen = until(2600, overlay_now);
    println!("a refused close: held {held_ms:.1} ms, an overlay: {}", seen.is_some());
    assert!(seen.is_none() && alive(hwnd), "nothing plays and the window stays");
    assert_eq!(fly.status_json()["flights"].as_u64().unwrap(), flown);
    drop(host);
    pump(200);

    // An app's windows closed together (the dock's Close all): held once,
    // for the first, which plays; the others just go.
    let host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &format!("{x},{y},480,320")), ("NIGHTSKY_FLY_COUNT", "4")]);
    let titles = ["Project Night Sky fly target", "Project Night Sky fly target 2", "Project Night Sky fly target 3", "Project Night Sky fly target 4"];
    let all: Vec<HWND> = titles.iter().map(|t| target("NightSky-fly-check", t, 5000).expect("a target window")).collect();
    super::ONLY_PROCESS.store(nightsky_win::window_motion::process_of(all[0].0 as isize), std::sync::atomic::Ordering::Release);
    pump(300);
    let flown = fly.status_json()["flights"].as_u64().unwrap();
    let ids: Vec<isize> = all.iter().map(|h| h.0 as isize).collect();
    let asked = Instant::now();
    let refused = nightsky_win::window::close_all(&ids);
    let held_ms = asked.elapsed().as_secs_f32() * 1000.0;
    let (_, gone_ms) = until(1000, || all.iter().all(|h| !alive(*h)).then_some(())).expect("they all go");
    until(200, overlay_now).expect("the first one's picture plays");
    until(1500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    let played = fly.status_json()["flights"].as_u64().unwrap() - flown;
    println!("four windows closed together: held {held_ms:.1} ms, all gone {gone_ms:.0} ms later, {played} played");
    assert!(refused.is_empty());
    assert!(held_ms < 66.0, "held once, not for each: {held_ms} ms");
    assert_eq!(played, 1, "the first plays");
    assert_eq!(host.wait(), 0);

    // Does a thumbnail keep a hidden window's last picture? And a picture's cost.
    let (host, hwnd) = spawn_target(x, y, false);
    let id = hwnd.0 as isize;
    let gpu = Gpu::new().unwrap();
    let seen = nightsky_win::window_motion::visible(id).unwrap();
    let outer = nightsky_win::window_motion::outer(id).unwrap();
    let part = RECT { left: seen.left - outer.left, top: seen.top - outer.top, right: seen.right - outer.left, bottom: seen.bottom - outer.top };
    let (done, grabs) = std::sync::mpsc::channel();
    let grabber = super::grab::Grabber::start(&gpu.capture, done, || {});
    let stand_in = super::grab::StandIn::of(id, part).unwrap();
    let (cpu, wall) = (cpu_ms(), Instant::now());
    grabber.ask(1, &stand_in);
    let grabbed = grabs.recv_timeout(Duration::from_secs(1)).unwrap();
    println!("a picture took {:.1} ms and {:.1} ms of CPU", wall.elapsed().as_secs_f32() * 1000.0, cpu_ms() - cpu);
    assert!(grabbed.is_ok());
    drop(grabbed);
    // SAFETY: the check's own target window, hidden.
    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    pump(150);
    let stand_in = super::grab::StandIn::of(id, part).unwrap();
    grabber.ask(2, &stand_in);
    let shares = match grabs.recv_timeout(Duration::from_secs(1)) {
        Ok(Ok(g)) => QUARTERS.map(|c| share_of(&gpu.read_back(&g.texture, g.size.0, g.size.1), c)),
        _ => [0.0; 4],
    };
    println!("a hidden window's thumbnail shows red {:.0}%, green {:.0}%, blue {:.0}%, magenta {:.0}%", shares[0] * 100.0, shares[1] * 100.0, shares[2] * 100.0, shares[3] * 100.0);
    // SAFETY: the same, shown again.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    drop(host);
}

/// Sends input, as one batch.
fn send(inputs: &[windows::Win32::UI::Input::KeyboardAndMouse::INPUT]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, SendInput};
    // SAFETY: input built here, of the size told.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "input sent");
}

fn key(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, up: bool) -> windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP};
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } }
}

fn button(up: bool) -> windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT};
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: if up { MOUSEEVENTF_LEFTUP } else { MOUSEEVENTF_LEFTDOWN }, ..Default::default() } } }
}

fn front() -> HWND {
    // SAFETY: no arguments.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
}

/// A click on the target's bar, if it's the target that's there.
fn click_forward(hwnd: HWND) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, SetCursorPos, WindowFromPoint};
    let Some(seen) = nightsky_win::window_motion::visible(hwnd.0 as isize) else { return };
    let scale = nightsky_win::window_motion::scale_of(hwnd.0 as isize);
    let at = POINT { x: seen.left + (200.0 * scale) as i32, y: seen.top + (18.0 * scale) as i32 };
    let mut was = POINT::default();
    // SAFETY: plain queries, and the pointer onto the check's own window and back.
    unsafe {
        if GetCursorPos(&mut was).is_err() || GetAncestor(WindowFromPoint(at), GA_ROOT) != hwnd || SetCursorPos(at.x, at.y).is_err() {
            return;
        }
        if GetAncestor(WindowFromPoint(at), GA_ROOT) == hwnd {
            send(&[button(false), button(true)]);
        }
        pump(60);
        let _ = SetCursorPos(was.x, was.y);
    }
    // Clear of a double-click with the check's own.
    pump(600);
}

/// Brings the target to the front and checks it's there: nothing is sent
/// to any other window.
fn target_in_front(hwnd: HWND) {
    let asked = nightsky_win::focus::bring_forward_now(hwnd.0 as isize);
    // Windows may refuse the check the front: a click on the target's own
    // bar, with the target under the pointer, gives it.
    if until(150, || (front() == hwnd).then_some(())).is_none() {
        click_forward(hwnd);
    }
    if until(1000, || (front() == hwnd).then_some(())).is_none() {
        let was = front();
        let mut pid = 0u32;
        // SAFETY: plain queries.
        let (thread, hung) = unsafe { (windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(was, Some(&mut pid)), nightsky_win::window::hung(hwnd)) };
        let name = nightsky_win::focus::exe_of(pid).unwrap_or_default();
        panic!("the target in front: nothing was sent (asked {asked}, target hung {hung}; in front {:?} of {name}, thread {thread}, this process {})", was.0, std::process::id());
    }
}

/// The window the check's sent input may reach; 0 for none.
static GUARDED: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// Sent presses the guard held back.
static HELD_BACK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Holds back the check's own sent F4 and clicks unless they'd land on
/// `GUARDED`, decided as Windows routes them: a window that comes to the
/// front between the check and the send is never pressed.
struct Guard(u32, Option<std::thread::JoinHandle<()>>);

impl Guard {
    fn on(hwnd: HWND) -> Self {
        use std::sync::atomic::Ordering;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL};
        GUARDED.store(hwnd.0 as isize, Ordering::SeqCst);
        let (ready, set) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // SAFETY: hooks of this thread, taken off before it ends; its
            // messages pumped so they run.
            unsafe {
                let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(guard_keys), None, 0).expect("the key guard");
                let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(guard_mouse), None, 0).expect("the click guard");
                let _ = ready.send(GetCurrentThreadId());
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
                let _ = UnhookWindowsHookEx(keys);
                let _ = UnhookWindowsHookEx(mouse);
            }
        });
        Self(set.recv().unwrap(), Some(thread))
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        // SAFETY: the guard's own thread.
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.1.take() {
            let _ = thread.join();
        }
        GUARDED.store(0, std::sync::atomic::Ordering::SeqCst);
    }
}

unsafe extern "system" fn guard_keys(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, KBDLLHOOKSTRUCT, LLKHF_INJECTED};
    if code >= 0 {
        // SAFETY: Windows hands a key hook this struct.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if k.flags.contains(LLKHF_INJECTED) && k.vkCode == windows::Win32::UI::Input::KeyboardAndMouse::VK_F4.0 as u32 && front().0 as isize != GUARDED.load(std::sync::atomic::Ordering::SeqCst) {
            HELD_BACK.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            return LRESULT(1);
        }
    }
    // SAFETY: passing it on.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// `hwnd`'s thread is in its move or size loop, holding the pointer for it.
fn in_move_loop(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GUI_INMOVESIZE, GUITHREADINFO, GetAncestor, GetGUIThreadInfo, GetWindowThreadProcessId};
    // SAFETY: plain queries of the check's own window and its thread.
    unsafe {
        let thread = GetWindowThreadProcessId(HWND(hwnd as *mut _), None);
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        thread != 0
            && GetGUIThreadInfo(thread, &mut info).is_ok()
            && info.flags.contains(GUI_INMOVESIZE)
            && GetAncestor(info.hwndCapture, GA_ROOT).0 as isize == hwnd
    }
}

/// A menu the target itself has open is at `at`.
fn own_menu(at: windows::Win32::Foundation::POINT, target: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, WindowFromPoint};
    // SAFETY: plain queries.
    let (under, menu) = unsafe { (WindowFromPoint(at), FindWindowW(w!("#32768"), None)) };
    menu.is_ok_and(|menu| menu == under && nightsky_win::window_motion::process_of(menu.0 as isize) == nightsky_win::window_motion::process_of(target))
}

unsafe extern "system" fn guard_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, GA_ROOT, GetAncestor, LLMHF_INJECTED, MSLLHOOKSTRUCT, WM_LBUTTONDOWN, WM_LBUTTONUP, WindowFromPoint};
    if code >= 0 && (wparam.0 as u32 == WM_LBUTTONDOWN || wparam.0 as u32 == WM_LBUTTONUP) {
        // SAFETY: Windows hands a mouse hook this struct.
        let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        // SAFETY: plain queries.
        let guarded = GUARDED.load(std::sync::atomic::Ordering::SeqCst);
        // Letting go in the target's own move loop goes to the target, which
        // holds the pointer, wherever it is (even hidden as it morphs).
        let moving_it = wparam.0 as u32 == WM_LBUTTONUP && in_move_loop(guarded);
        if m.flags & LLMHF_INJECTED != 0 && !moving_it && !own_menu(m.pt, guarded) && unsafe { GetAncestor(WindowFromPoint(m.pt), GA_ROOT) }.0 as isize != guarded {
            HELD_BACK.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            return LRESULT(1);
        }
    }
    // SAFETY: passing it on.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Live, with real input to the check's own target windows only (the window in
/// front is checked before every press, and the pointer goes back): a press on
/// the X button and Alt+F4 each dissolve the window as it goes.
#[test]
#[ignore = "live: sends a click and Alt+F4 to windows of its own"]
fn the_x_button_and_alt_f4_dissolve_the_window() {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F4, VK_MENU};
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, HTCLOSE, SendMessageW, SetCursorPos, WM_NCHITTEST, WindowFromPoint};
    if !clean("island::fly::tests::the_x_button_and_alt_f4_dissolve_the_window") {
        return;
    }
    aware();
    let (_, work) = screen();
    let (x, y) = (work.right - 1400, work.bottom - 820);
    let (fly, _) = fly_ready();

    // The X button.
    let (host, hwnd) = spawn_target(x, y, false);
    let id = hwnd.0 as isize;
    let seen = nightsky_win::window_motion::visible(id).unwrap();
    let scale = nightsky_win::window_motion::scale_of(id);
    let at = POINT { x: seen.right - (23.0 * scale) as i32, y: seen.top + (15.0 * scale) as i32 };
    // SAFETY: plain queries of the check's own window.
    let (hit, under) = unsafe { (SendMessageW(hwnd, WM_NCHITTEST, None, Some(LPARAM((((at.y as u16) as isize) << 16) | (at.x as u16) as isize))).0, GetAncestor(WindowFromPoint(at), GA_ROOT)) };
    assert!(hit == HTCLOSE as isize && under == hwnd, "the X button of the target is at {at:?}, nothing over it: nothing was sent");
    let mut was = POINT::default();
    // SAFETY: reads the pointer.
    unsafe { GetCursorPos(&mut was) }.unwrap();
    let guard = Guard::on(hwnd);
    target_in_front(hwnd);
    // SAFETY: the pointer onto the target's X button.
    unsafe { SetCursorPos(at.x, at.y) }.unwrap();
    assert!(front() == hwnd, "the target in front: nothing was sent");
    let recorder = Recorder::ready();
    let pressed = Instant::now();
    send(&[button(false)]);
    // A press takes a moment.
    pump(110);
    send(&[button(true)]);
    // SAFETY: the pointer back where it was.
    let _ = unsafe { SetCursorPos(was.x, was.y) };
    drop(guard);
    assert_eq!(HELD_BACK.load(std::sync::atomic::Ordering::SeqCst), 0, "a press the guard held back: something came over the target");
    let (_, gone_ms) = until(1000, || (!alive(hwnd)).then_some(())).expect("the window goes");
    let (overlay, up_ms) = until(200, overlay_now).expect("its picture plays");
    recorder.watch(overlay, pressed);
    until(1500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    let frames = recorder.save("fly-w3-x-button.png");
    let s = landed(&fly);
    println!("the X button: gone {gone_ms:.0} ms after the click ended, its dust up {up_ms:.1} ms later ({} ms after it went by the event), longest frame {} ms, {frames} frames seen", s["first_frame_ms"], s["worst_frame_ms"]);
    assert!(s["first_frame_ms"].as_f64().unwrap() < 16.0 && s["worst_own_frame_ms"].as_f64().unwrap() < 8.0);
    assert_eq!(host.wait(), 0);

    // Alt+F4.
    let (host, hwnd) = spawn_target(x, y, false);
    target_in_front(hwnd);
    let guard = Guard::on(hwnd);
    let recorder = Recorder::ready();
    let pressed = Instant::now();
    send(&[key(VK_MENU, false)]);
    pump(150);
    if front() != hwnd {
        send(&[key(VK_MENU, true)]);
        panic!("the target left the front while Alt was down: F4 was not sent");
    }
    send(&[key(VK_F4, false), key(VK_F4, true), key(VK_MENU, true)]);
    drop(guard);
    assert_eq!(HELD_BACK.load(std::sync::atomic::Ordering::SeqCst), 0, "F4 held back: the target left the front");
    let (_, gone_ms) = until(1000, || (!alive(hwnd)).then_some(())).expect("the window goes");
    let (overlay, up_ms) = until(200, overlay_now).expect("its picture plays");
    recorder.watch(overlay, pressed);
    until(1500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    let frames = recorder.save("fly-w3-alt-f4.png");
    let s = landed(&fly);
    println!("Alt+F4: gone {gone_ms:.0} ms after F4, its dust up {up_ms:.1} ms later ({} ms after it went by the event), longest frame {} ms, {frames} frames seen", s["first_frame_ms"], s["worst_frame_ms"]);
    assert!(s["first_frame_ms"].as_f64().unwrap() < 16.0 && s["worst_own_frame_ms"].as_f64().unwrap() < 8.0);
    assert_eq!(host.wait(), 0);
}

/// Live, with real input to the check's own target windows only: a window
/// that draws its own frame, so Windows can't say where its X is, dissolves
/// like any other from its own X, on Ctrl+W and from a menu; and a press
/// elsewhere on its bar plays nothing.
#[test]
#[ignore = "live: sends clicks and Ctrl+W to windows of its own"]
fn a_window_that_draws_its_own_x_dissolves_too() {
    use std::sync::atomic::Ordering;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_CONTROL};
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};
    if !clean("island::fly::tests::a_window_that_draws_its_own_x_dissolves_too") {
        return;
    }
    aware();
    let (_, work) = screen();
    let (x, y) = (work.right - 1400, work.bottom - 820);
    let (fly, _) = fly_ready();
    let mut missed = Vec::new();
    for way in ["its own X", "Ctrl+W", "its menu"] {
        let (host, hwnd) = spawn_target_as(x, y, &[("NIGHTSKY_FLY_DRAWN", "1")]);
        let seen = nightsky_win::window_motion::visible(hwnd.0 as isize).unwrap();
        let scale = nightsky_win::window_motion::scale_of(hwnd.0 as isize);
        let dip = |n: f32| (n * scale) as i32;
        let before = fly.status_json()["flights"].as_u64().unwrap();
        let mut was = POINT::default();
        // SAFETY: reads the pointer.
        unsafe { GetCursorPos(&mut was) }.unwrap();
        let guard = Guard::on(hwnd);
        target_in_front(hwnd);
        let click = |x: i32, y: i32| {
            assert!(front() == hwnd, "the target in front: nothing was sent");
            // SAFETY: the pointer onto the target, or its menu.
            unsafe { SetCursorPos(x, y) }.unwrap();
            pump(60);
            send(&[button(false)]);
            pump(80);
            send(&[button(true)]);
        };
        match way {
            "its own X" => {
                // Its bar first, well clear of the X: nothing goes.
                click(seen.left + dip(200.0), seen.top + dip(20.0));
                pump(200);
                assert!(alive(hwnd) && overlay_now().is_none(), "a press on its bar plays nothing");
                click(seen.right - dip(22.0), seen.top + dip(22.0));
            }
            "Ctrl+W" => {
                let w = VIRTUAL_KEY(u16::from(b'W'));
                send(&[key(VK_CONTROL, false)]);
                pump(60);
                if front() == hwnd {
                    send(&[key(w, false)]);
                    pump(40);
                    send(&[key(w, true)]);
                }
                send(&[key(VK_CONTROL, true)]);
            }
            _ => {
                let at = (seen.left + dip(120.0), seen.top + dip(120.0));
                click(at.0, at.1);
                pump(350);
                click(at.0 + dip(30.0), at.1 + dip(14.0));
            }
        }
        let gone = until(1000, || (!alive(hwnd)).then_some(()));
        let up = until(200, overlay_now);
        until(1500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
        // SAFETY: the pointer back where it was.
        let _ = unsafe { SetCursorPos(was.x, was.y) };
        drop(guard);
        assert_eq!(HELD_BACK.load(Ordering::SeqCst), 0, "input the guard held back: something came over the target");
        let s = landed(&fly);
        println!("{way}: gone {:?} ms after, its picture up {:?} ms later, first frame {} ms, longest own frame {} ms", gone.as_ref().map(|g| g.1), up.as_ref().map(|u| u.1), s["first_frame_ms"], s["worst_own_frame_ms"]);
        assert!(gone.is_some(), "{way}: the target didn't close");
        assert_eq!(host.wait(), 0);
        if s["flights"].as_u64() != Some(before + 1) {
            missed.push(way);
        }
    }
    assert!(missed.is_empty(), "closed with nothing playing: {missed:?}");
}

/// Where `hwnd` is (the whole window) halfway through each of the
/// screen's frames, for `ms`: well after the frame's move is sent, and well
/// before the next.
fn track(hwnd: HWND, ms: u64) -> Vec<(f32, Rect)> {
    let pacer = Pacer::new();
    let start = Instant::now();
    let mut seen = Vec::new();
    while start.elapsed() < Duration::from_millis(ms) {
        let at = pacer.next(Instant::now(), 0.0) + Duration::from_micros(2000);
        while Instant::now() < at {
            pacer.wait_until(at);
            drain();
        }
        if let Some(r) = nightsky_win::window_motion::outer(hwnd.0 as isize) {
            seen.push((start.elapsed().as_secs_f32() * 1000.0, r));
        }
    }
    seen
}

/// A glide's frames toward `to` (a top left): how many moved, how many
/// stood still between its first move and its landing, how many went back,
/// and when it landed.
fn judge(track: &[(f32, Rect)], to: (i32, i32)) -> (usize, usize, usize, Option<f32>) {
    let off = |r: &Rect| (r.left - to.0).abs() + (r.top - to.1).abs();
    let landed = track.iter().position(|(_, r)| off(r) == 0);
    let first = track.windows(2).position(|p| (p[1].1.left, p[1].1.top) != (p[0].1.left, p[0].1.top));
    let (mut moved, mut still, mut back) = (0, 0, 0);
    if let Some(first) = first {
        let end = landed.unwrap_or(track.len() - 1);
        for p in track[first..=end.max(first)].windows(2) {
            match off(&p[1].1).cmp(&off(&p[0].1)) {
                std::cmp::Ordering::Less => moved += 1,
                std::cmp::Ordering::Equal => still += 1,
                std::cmp::Ordering::Greater => back += 1,
            }
        }
    }
    (moved, still, back, landed.map(|i| track[i].0))
}

/// Puts the check's target window so what you see of it has its top left at `(x, y)`.
fn put(hwnd: HWND, x: i32, y: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos};
    let id = hwnd.0 as isize;
    let (seen, outer) = (nightsky_win::window_motion::visible(id).unwrap(), nightsky_win::window_motion::outer(id).unwrap());
    // SAFETY: the check's own target window.
    unsafe { SetWindowPos(hwnd, None, x - (seen.left - outer.left), y - (seen.top - outer.top), 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE) }.unwrap();
    until(500, || (nightsky_win::window_motion::visible(id).is_some_and(|r| (r.left, r.top) == (x, y))).then_some(())).expect("the target where it was put");
}

/// Live, with a target window in a process of its own and no input: the dial's
/// arrange glides it to the top left quarter, sized at once, moving every frame
/// and landing exactly; then nothing runs at rest.
#[test]
#[ignore = "live: a window of its own glides on the main screen"]
fn an_arranged_window_glides_there() {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    if !clean("island::fly::tests::an_arranged_window_glides_there") {
        return;
    }
    aware();
    let (_, work) = screen();
    let (fly, _) = fly_ready();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    let want = Rect::new(work.left, work.top, work.left + (work.width() as f32 * 0.5).round() as i32, work.top + (work.height() as f32 * 0.5).round() as i32);
    let (seen, outer) = (nightsky_win::window_motion::visible(id).unwrap(), nightsky_win::window_motion::outer(id).unwrap());
    let to = (want.left - (seen.left - outer.left), want.top - (seen.top - outer.top));
    let cpu = cpu_ms();
    assert!(nightsky_win::window::lay_out(id, 9), "Top left");
    let frames = track(hwnd, 600);
    let (moved, still, back, landed) = judge(&frames, to);
    let sized = frames.iter().position(|(_, r)| r.width() != outer.width());
    println!("arranged: {moved} frames moved, {still} still, {back} back, landed at {landed:?} ms, sized from frame {sized:?} of {}; {:.0} ms of CPU", frames.len(), cpu_ms() - cpu);
    assert_eq!(nightsky_win::window_motion::visible(id), Some(want), "it lands exactly on the top left quarter");
    assert!(sized.is_some_and(|i| i <= 2), "sized at once");
    assert!(moved >= 20 && back == 0 && still <= 2, "it glides, frame by frame");
    let _ = fly;
    // At rest.
    let before = cpu_ms();
    std::thread::sleep(Duration::from_secs(3));
    let rest = cpu_ms() - before;
    println!("at rest for 3 s: {rest:.1} ms of CPU");
    assert!(rest < 1.0, "nothing runs at rest");
    // SAFETY: the check's own target window.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    assert_eq!(host.wait(), 0);
}

/// The pointer to `(x, y)` on the screen, as a move.
fn pointer_to(x: i32, y: i32) -> windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
    // SAFETY: plain queries.
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    let nx = (((x - vx) as f64 + 0.5) * 65536.0 / vw as f64) as i32;
    let ny = (((y - vy) as f64 + 0.5) * 65536.0 / vh as f64) as i32;
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: nx, dy: ny, dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, ..Default::default() } } }
}

/// Waits `ms` exactly, without the 15.6 ms steps of a sleep.
fn spin(ms: f32) {
    let until = Instant::now() + Duration::from_secs_f32(ms / 1000.0);
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

/// Drags the check's target by its title bar: down `ms_each` apart through
/// `steps` (each a move from the last), still for `hold` ms, and let go,
/// with Alt held as it's let go if `alt`. Every press goes to the target
/// only (the guard holds back any that wouldn't), and the pointer goes back.
fn drag(hwnd: HWND, steps: &[(i32, i32)], ms_each: f32, hold: f32, alt: bool) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, HTCAPTION, SendMessageW, SetCursorPos, WM_NCHITTEST, WindowFromPoint};
    let id = hwnd.0 as isize;
    let seen = nightsky_win::window_motion::visible(id).unwrap();
    let scale = nightsky_win::window_motion::scale_of(id);
    let mut at = POINT { x: seen.left + (120.0 * scale) as i32, y: seen.top + (14.0 * scale) as i32 };
    let mut was = POINT::default();
    // SAFETY: reads the pointer.
    unsafe { GetCursorPos(&mut was) }.unwrap();
    let guard = Guard::on(hwnd);
    target_in_front(hwnd);
    // SAFETY: plain queries of the check's own window.
    let (hit, under) = unsafe { (SendMessageW(hwnd, WM_NCHITTEST, None, Some(LPARAM((((at.y as u16) as isize) << 16) | (at.x as u16) as isize))).0, GetAncestor(WindowFromPoint(at), GA_ROOT)) };
    assert!(hit == HTCAPTION as isize && under == hwnd, "the target's title bar is at {at:?}, nothing over it: nothing was sent");
    // SAFETY: the pointer onto the target's title bar.
    unsafe { SetCursorPos(at.x, at.y) }.unwrap();
    assert!(front() == hwnd, "the target in front: nothing was sent");
    send(&[button(false)]);
    spin(30.0);
    for &(dx, dy) in steps {
        at = POINT { x: at.x + dx, y: at.y + dy };
        send(&[pointer_to(at.x, at.y)]);
        spin(ms_each);
    }
    spin(hold);
    if alt {
        send(&[key(VK_MENU, false)]);
    }
    send(&[button(true)]);
    if alt {
        pump(60);
        send(&[key(VK_MENU, true)]);
    }
    // SAFETY: the pointer back where it was.
    let _ = unsafe { SetCursorPos(was.x, was.y) };
    drop(guard);
    assert_eq!(HELD_BACK.load(std::sync::atomic::Ordering::SeqCst), 0, "a press the guard held back: something came over the target");
}

/// Live, with real input to the check's own windows only (the window in front
/// and the one under the pointer are checked before every press, and the
/// pointer goes back): let go of 20 px beside another window, a window snaps
/// beside it, and with Alt held it stays; thrown, it slides on and slows to a
/// stop, moving every frame.
#[test]
#[ignore = "live: drags and throws a window of its own"]
fn a_window_let_go_slides_on_and_snaps() {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    if !clean("island::fly::tests::a_window_let_go_slides_on_and_snaps") {
        return;
    }
    aware();
    let (_, work) = screen();
    let (fly, _) = fly_ready();
    let neighbour = Own::quartered(work.left + 300, work.top + 300, 400, 300);
    pump(200);
    let n = nightsky_win::window_motion::visible(neighbour.id()).unwrap();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    let scale = nightsky_win::window_motion::scale_of(id);
    let seen = || nightsky_win::window_motion::visible(id).unwrap();

    // Let go of 20 px from the neighbour's right side: it snaps beside it.
    put(hwnd, n.right + 60, n.top);
    drag(hwnd, &[(-10, 0); 4], 25.0, 150.0, false);
    let frames = track(hwnd, 400);
    let outer = nightsky_win::window_motion::outer(id).unwrap();
    let (moved, still, back, landed) = judge(&frames, (outer.left, outer.top));
    println!("snapped: from {} px off to {} px off, {moved} frames moved, {still} still (under a pixel a frame), {back} back, landed at {landed:?} ms", 20, seen().left - n.right);
    assert_eq!(seen().left, n.right, "beside the neighbour");
    assert_eq!(back, 0);
    pump(100);

    // The same with Alt held: it stays where it's let go.
    put(hwnd, n.right + 60, n.top);
    drag(hwnd, &[(-10, 0); 4], 25.0, 150.0, true);
    pump(400);
    println!("with Alt: {} px off", seen().left - n.right);
    assert_eq!(seen().left, n.right + 20, "not snapped");

    // Thrown to the left: it slides on and stops, slowing every frame.
    let start = (work.left + 1500, work.top + 600);
    put(hwnd, start.0, start.1);
    drag(hwnd, &[(-30, 0); 10], 8.0, 0.0, false);
    let let_go = seen().left;
    let frames = track(hwnd, 700);
    let end = seen().left;
    let steps: Vec<i32> = frames.windows(2).map(|p| p[0].1.left - p[1].1.left).filter(|&d| d != 0).collect();
    // A frame missed shows as a step twice the ones before it (4, 4, 8). A
    // sample a little late reads one step short and the next long (4, 3, 5):
    // that's the sampling, so a step is set against the larger of the two before.
    let doubles = steps.windows(3).filter(|p| p[2] >= 4 && p[2] as f32 > p[0].max(p[1]) as f32 * 1.6).count();
    let outer = nightsky_win::window_motion::outer(id).unwrap();
    let (moved, still, back, landed) = judge(&frames, (outer.left, outer.top));
    println!("thrown at 100% x {scale}: let go at {let_go}, slid {} px to {end} ({moved} frames moved, {still} still, {back} back, {doubles} doubled, landed at {landed:?} ms); steps {steps:?}", let_go - end);
    assert!(let_go - end > 100, "it slides on");
    assert!(back == 0 && doubles == 0, "moving every frame, slowing");
    let _ = fly;
    drop(neighbour);
    // SAFETY: the check's own target window.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    assert_eq!(host.wait(), 0);
}

/// The X button of an old app, one that doesn't know the screen is scaled,
/// is found where it's pressed: the window is asked in its own coordinates.
#[test]
#[ignore = "live: a window of the check's own, in a process of its own"]
fn an_old_apps_x_button_is_found_where_it_is_pressed() {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::HiDpi::PhysicalToLogicalPointForPerMonitorDPI;
    use windows::Win32::UI::WindowsAndMessaging::{GetPropW, GetWindowRect, HTCLIENT, HTCLOSE};
    aware();
    let _host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", "300,300,480,320"), ("NIGHTSKY_FLY_UNAWARE", "1")]);
    let hwnd = target("NightSky-fly-check", "Project Night Sky fly unaware", 5000).expect("the old app's window");
    pump(200);
    let mut r = RECT::default();
    // SAFETY: a plain query of the check's own window.
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    let asked = |at: POINT| {
        let hit = nightsky_win::window_motion::hit_test(hwnd.0 as isize, at);
        // SAFETY: reads a property of the check's own window.
        let got = unsafe { GetPropW(hwnd, w!("NightSky-asked")) }.0 as isize;
        let mut own = at;
        // SAFETY: converts a local point for the check's own window.
        let _ = unsafe { PhysicalToLogicalPointForPerMonitorDPI(Some(hwnd), &mut own) };
        (hit, (got as i16 as i32, (got >> 16) as i16 as i32), (own.x, own.y))
    };
    let centre = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    let (hit, seen, own) = asked(centre);
    println!("window {:?}; asked at ({}, {}): it saw {seen:?}, in its own coordinates {own:?}; answered {hit:?}", (r.left, r.top, r.right, r.bottom), centre.x, centre.y);
    assert_eq!(seen, own, "it's asked in its own coordinates");
    assert_eq!(hit, Some(HTCLIENT as isize));
    // Near the top right corner of what you see: its X button.
    let x = POINT { x: r.right - 30, y: r.top + 12 };
    let (hit, seen, own) = asked(x);
    println!("its X at ({}, {}): it saw {seen:?}, in its own coordinates {own:?}; answered {hit:?}", x.x, x.y);
    assert_eq!(hit, Some(HTCLOSE as isize), "its X button");
}

/// Whether what a flight used is given back once it's over: the card's memory
/// this process holds after pictures taken and let go, and after overlays
/// drawn on and let go, off every screen. `cargo test -p nightsky-daemon --
/// --ignored --nocapture what_flights_leave_on_the_card`.
#[test]
#[ignore = "measures the graphics card's memory, for a person to read"]
fn what_flights_leave_on_the_card() {
    use crate::vram;
    let gpu = Gpu::new().unwrap();
    let card = vram::card(&gpu.device);
    let (w, h) = (2560u32, 1600u32);
    println!("the device alone: {:.0} MB", vram::used(&card));
    let source = gpu.picture_of(&made_up_app(w, h, true), w, h).unwrap();
    println!("one picture: {:.0} MB", vram::used(&card));
    let settle = |what: &str| {
        std::thread::sleep(Duration::from_millis(500));
        println!("{what}: {:.0} MB", vram::used(&card));
    };
    // A picture taken as Alt goes down, or for a close that doesn't come.
    for i in 1..=12 {
        drop(gpu.picture(&source._texture, w, h).unwrap());
        if i % 4 == 0 {
            settle(&format!("{i} pictures taken and let go"));
        }
    }
    let frame = Frame { target: [w as f32, h as f32], ..Default::default() };
    for i in 1..=12 {
        let overlay = gpu.overlay((-30000, -30000, w as i32, h as i32)).unwrap();
        for _ in 0..3 {
            overlay.draw(&gpu, &source, &frame, Draw::Dust, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(overlay);
        if i % 4 == 0 {
            settle(&format!("{i} overlays drawn on and let go"));
        }
    }
    // Windows are of every size, and so are their pictures and flights.
    for i in 1..=20u32 {
        let (pw, ph) = (900 + i * 80, 500 + i * 50);
        let taken = gpu.picture(&source._texture, pw, ph).unwrap();
        let overlay = gpu.overlay((0, 0, 1200 + i as i32 * 64, 700 + i as i32 * 43)).unwrap();
        for _ in 0..6 {
            overlay.draw(&gpu, &taken, &frame, Draw::Dust, None);
        }
        drop((overlay, taken));
        if i % 5 == 0 {
            settle(&format!("{i} flights of other sizes"));
        }
    }
    // On the screen, where the compositor takes each frame, with nothing of
    // it to see: clear, over everything, and never in the way of a click.
    for i in 1..=12 {
        let mut overlay = gpu.overlay((0, 0, w as i32, h as i32)).unwrap();
        for _ in 0..12 {
            overlay.draw(&gpu, &source, &frame, Draw::Dust, None);
            overlay.show();
            std::thread::sleep(Duration::from_millis(8));
        }
        drop(overlay);
        if i % 3 == 0 {
            settle(&format!("{i} overlays shown and let go"));
        }
    }
    // What putting it to rest costs, and the first flight after it.
    let flight = |what: &str| {
        let t = Instant::now();
        let taken = gpu.picture(&source._texture, w, h).unwrap();
        let overlay = gpu.overlay((-30000, -30000, w as i32, h as i32)).unwrap();
        overlay.draw(&gpu, &taken, &frame, Draw::Dust, None);
        println!("{what}: {:.1} ms to its first frame", t.elapsed().as_secs_f32() * 1000.0);
    };
    flight("a flight");
    flight("another");
    let t = Instant::now();
    assert_eq!(gpu.rest_due(Instant::now() + Duration::from_secs(60)), None);
    println!("put to rest in {:.1} ms", t.elapsed().as_secs_f32() * 1000.0);
    settle("at rest");
    flight("the first after a rest");
    flight("the next");
}

/// The card is put to rest a while after the last flight, once.
#[test]
fn the_card_is_put_to_rest_once_after_a_flight() {
    let Ok(gpu) = Gpu::new() else { return };
    assert_eq!(gpu.rest_due(Instant::now()), None, "nothing has flown");
    let overlay = gpu.overlay((-30000, -30000, 64, 64)).unwrap();
    let now = Instant::now();
    let left = gpu.rest_due(now).expect("a flight's leftovers wait");
    assert!(left > Duration::from_secs(4) && left < Duration::from_secs(6), "{left:?}");
    drop(overlay);
    let later = now + Duration::from_secs(7);
    assert_eq!(gpu.rest_due(later), None, "put to rest");
    assert_eq!(gpu.rest_due(now), None, "and nothing left to wake for");
}

/// The same for pictures of a window as a flight takes them, through Windows'
/// capture: a window of the check's own, off every screen.
#[test]
#[ignore = "measures the graphics card's memory, for a person to read"]
fn what_grabs_leave_on_the_card() {
    use super::grab::{Grabber, StandIn};
    use crate::vram;
    let gpu = Gpu::new().unwrap();
    let card = vram::card(&gpu.device);
    let (done, grabs) = std::sync::mpsc::channel();
    let grabber = Grabber::start(&gpu.capture, done, || {});
    let (w, h) = (2560, 1600);
    // SAFETY: a window of our own, off every screen, destroyed below.
    let source = unsafe {
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Static"), w!("Project Night Sky check"), WS_POPUP, -30000, -30000, w, h, None, None, None, None).unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        hwnd
    };
    pump(200);
    println!("before: {:.0} MB, {} threads", vram::used(&card), vram::threads());
    let grab = |id: u64, w: i32, h: i32| {
        let stand_in = StandIn::of(source.0 as isize, RECT { left: 0, top: 0, right: w, bottom: h }).unwrap();
        grabber.ask(id, &stand_in);
        let grabbed = grabs.recv_timeout(Duration::from_secs(2)).unwrap();
        let picture = grabbed.as_ref().ok().map(|g| gpu.picture(&g.texture, g.size.0, g.size.1).unwrap());
        assert!(picture.is_some(), "no frame came");
        drop(grabbed);
        drop(stand_in);
        picture.unwrap()
    };
    let say = |what: &str| {
        pump(400);
        println!("{what}: {:.0} MB, {} threads", vram::used(&card), vram::threads());
    };
    for i in 1..=12u64 {
        drop(grab(i, w, h));
    }
    say("12 grabs of one size");
    // As windows are: each its own size, a picture taken at every press that
    // may change one, most never flown.
    let size = |i: u64| (900 + (i * 379 % 1660) as i32, 560 + (i * 233 % 1040) as i32);
    for i in 1..=32u64 {
        let (w, h) = size(i);
        drop(grab(100 + i, w, h));
        if i % 8 == 0 {
            say(&format!("{i} grabs of many sizes"));
        }
    }
    for i in 1..=24u64 {
        let (w, h) = size(i);
        let picture = grab(200 + i, w, h);
        let overlay = gpu.overlay((-30000, -30000, w + 120, h + 160)).unwrap();
        let frame = Frame { target: [w as f32, h as f32], ..Default::default() };
        for _ in 0..8 {
            overlay.draw(&gpu, &picture, &frame, Draw::Dust, None);
        }
        if i % 6 == 0 {
            say(&format!("{i} flights of many sizes"));
        }
    }
    gpu.rest_due(Instant::now() + Duration::from_secs(60));
    pump(500);
    println!("put to rest: {:.0} MB, {} threads", vram::used(&card), vram::threads());
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(source) };
}

/// The snap outline, at a new size each time as a window is dragged about:
/// what Windows holds for it. Off every screen.
#[test]
#[ignore = "measures the graphics card's memory, for a person to read"]
fn what_outlines_leave_on_the_card() {
    use super::arrange::Outline;
    use crate::vram;
    let gpu = Gpu::new().unwrap();
    let card = vram::card(&gpu.device);
    println!("before: {:.0} MB", vram::used(&card));
    let mut outline = Outline::new().unwrap();
    for i in 1..=80 {
        let (w, h) = (900 + i * 17, 600 + i * 11);
        outline.show(Rect::new(-30000, -30000, -30000 + w, -30000 + h), 1.5);
        pump(30);
        outline.hide();
        if i % 20 == 0 {
            pump(300);
            println!("{i} outlines: {:.0} MB", vram::used(&card));
        }
    }
    gpu.rest_due(Instant::now() + Duration::from_secs(60));
    drop(outline);
    pump(500);
    println!("its window gone: {:.0} MB", vram::used(&card));
}

/// How long window motion's card takes to be ready, as Project Night Sky starts.
#[test]
#[ignore = "measures, for a person to read"]
fn how_long_the_card_takes() {
    for i in 1..=4 {
        let t = Instant::now();
        let gpu = Gpu::new().unwrap();
        println!("{i}: {:.1} ms", t.elapsed().as_secs_f32() * 1000.0);
        drop(gpu);
    }
}

/// What captures that never become a flight leave: every press that may change
/// a window takes one. `NIGHTSKY_GRABS`: `none` (no copy), `copy`, `trim` (and
/// the driver's own given back after each).
#[test]
#[ignore = "measures memory, for a person to read"]
fn what_unflown_grabs_leave() {
    use super::grab::{Grabber, StandIn};
    use crate::vram;
    let how = std::env::var("NIGHTSKY_GRABS").unwrap_or_else(|_| "copy".into());
    let gpu = Gpu::new().unwrap();
    let card = vram::card(&gpu.device);
    let (done, grabs) = std::sync::mpsc::channel();
    let grabber = Grabber::start(&gpu.capture, done, || {});
    // SAFETY: a window of our own, off every screen, destroyed below.
    let source = unsafe {
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Static"), w!("Project Night Sky check"), WS_POPUP, -30000, -30000, 2560, 1600, None, None, None, None).unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        hwnd
    };
    pump(200);
    let mut line = format!("{how}: {:.0}", vram::private());
    for i in 1..=60u64 {
        let (w, h) = (900 + (i * 379 % 1660) as i32, 560 + (i * 233 % 1040) as i32);
        let stand_in = StandIn::of(source.0 as isize, RECT { left: 0, top: 0, right: w, bottom: h }).unwrap();
        grabber.ask(i, &stand_in);
        let Ok(grabbed) = grabs.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!("no frame came") };
        if how != "none" {
            drop(gpu.picture(&grabbed.texture, grabbed.size.0, grabbed.size.1).unwrap());
        }
        drop(grabbed);
        drop(stand_in);
        // SAFETY: our own context, on this thread.
        unsafe {
            if how == "trim" {
                gpu.context.Flush();
                gpu.device.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice3>().unwrap().Trim();
            }
        }
        if i % 10 == 0 {
            pump(200);
            line += &format!(" {:.0}", vram::private());
        }
    }
    let before = vram::used(&card);
    // SAFETY: as above.
    unsafe { gpu.context.Flush() };
    pump(500);
    line += &format!(" | flushed {:.0}", vram::private());
    gpu.rest();
    pump(500);
    println!("{line} | rested {:.0} | card {before:.0} -> {:.0} MB", vram::private(), vram::used(&card));
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(source) };
}

/// 2026-12-23: nightskyd's own memory grew by some 12 MB at every press that took
/// a picture and flew nothing, until a flight. Nothing but the pictures here,
/// on a card of the check's own. It measures the whole program, so
/// `tools/release.ps1` runs it by itself.
#[test]
fn pictures_never_flown_do_not_pile_up() {
    use crate::vram;
    let Ok(gpu) = Gpu::new() else { return };
    let (w, h) = (1600u32, 1000u32);
    let pixels = vec![0x40u8; (w * h * 4) as usize];
    // The frame a capture hands over, another each time, and time for the card
    // to be done with it: a capture takes some 16 ms, and pictures made faster
    // than the card copies them only measure how many wait for it.
    let round = |n: u32| {
        for _ in 0..n {
            let frame = gpu.picture_of(&pixels, w, h).unwrap();
            drop(gpu.picture(&frame._texture, w, h).unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // What the driver keeps ready for the next ones is there after these.
    round(30);
    let had = vram::private();
    round(60);
    let grew = vram::private() - had;
    assert!(grew < 100.0, "60 pictures left {grew:.0} MB");
}
