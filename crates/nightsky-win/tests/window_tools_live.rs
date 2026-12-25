//! On the real screen, on windows of its own: `cargo test -p nightsky-win
//! --test window_tools_live -- --ignored --test-threads=1`.

use std::time::{Duration, Instant};

use nightsky_win::{pip, window_tools as tools};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, GetDC, GetPixel, ReleaseDC};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

unsafe extern "system" fn plain(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the default for a window of this test's.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

fn pump(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        let mut m = MSG::default();
        // SAFETY: this thread's own messages.
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A magenta window of ours, shown without taking the keyboard.
fn window() -> HWND {
    // SAFETY: a class and window of this thread's, in real pixels.
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW { lpfnWndProc: Some(plain), hbrBackground: CreateSolidBrush(COLORREF(0x00FF00FF)), lpszClassName: w!("NightSky-tools-live"), ..Default::default() };
        RegisterClassW(&class);
        let h = CreateWindowExW(WS_EX_NOACTIVATE, w!("NightSky-tools-live"), w!("Test window"), WS_OVERLAPPEDWINDOW, 300, 200, 800, 500, None, None, None, None).unwrap();
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        h
    }
}

#[test]
#[ignore = "shows windows of its own on the screen"]
fn a_picture_shows_its_window_live_and_goes_with_it() {
    let h = window();
    let id = h.0 as isize;
    pump(400);
    let began = Instant::now();
    // From another thread: a window of this process's answers for its title here.
    let showing = std::thread::spawn(move || pip::show(id, 0x3366FF, false));
    while !showing.is_finished() {
        pump(1);
    }
    showing.join().unwrap().expect("up");
    let up = began.elapsed();
    pump(400);
    let (l, t, r, b) = pip::place().expect("its place");
    println!("up in {up:?}, {}x{}", r - l, b - t);
    assert!(((r - l) as f32 / (b - t) as f32 - 800.0 / 500.0).abs() < 0.06);
    // Only the middle of our own topmost picture is read.
    let (x, y) = ((l + r) / 2, (t + b) / 2);
    // SAFETY: plain queries; the DC goes back.
    let (on_top, colour) = unsafe {
        let there = WindowFromPoint(windows::Win32::Foundation::POINT { x, y });
        assert_eq!(nightsky_win::focus::class(there.0 as isize), "NightSky-pip", "something covers it, so nothing is read");
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        (WindowFromPoint(windows::Win32::Foundation::POINT { x, y }), c)
    };
    assert_eq!(pip::showing(), Some(id));
    assert_ne!(on_top, h);
    assert_eq!(colour, 0x00FF00FF, "the window's own picture: {colour:06x}");
    // Its window changes shape: so does the picture.
    // SAFETY: our own window.
    unsafe { SetWindowPos(h, None, 300, 200, 500, 800, SWP_NOACTIVATE | SWP_NOZORDER) }.unwrap();
    pump(900);
    let (l, t, r, b) = pip::place().expect("still up");
    assert!(r - l < b - t, "{}x{}", r - l, b - t);
    unsafe { DestroyWindow(h) }.unwrap();
    pump(400);
    assert_eq!(pip::showing(), None, "gone with its window");
}

#[test]
#[ignore = "shows a window of its own on the screen"]
fn a_window_on_top_stays_there_and_comes_back() {
    let h = window();
    let id = h.0 as isize;
    pump(200);
    tools::keep_on_top(id, true, 0x3366FF).unwrap();
    let mut slowest = Duration::ZERO;
    for p in (20..100).rev().step_by(5) {
        let t = Instant::now();
        tools::set_opacity(id, p).unwrap();
        slowest = slowest.max(t.elapsed());
        pump(10);
    }
    println!("slowest change {slowest:?}");
    pump(100);
    assert!(tools::on_top(id));
    assert_eq!(tools::restore_all(), 1);
    pump(100);
    assert!(!tools::on_top(id) && tools::opacity(id) == 100);
    // SAFETY: our own window.
    unsafe { DestroyWindow(h) }.unwrap();
}
