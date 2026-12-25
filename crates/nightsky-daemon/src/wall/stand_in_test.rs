//! The paper under a widget, on a stand-in desktop of the test's own: a
//! "Progman" with the real one's window styles, its icons and its WorkerW,
//! and the desktop layer's own windows in it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use nightsky_win::desktop_layer::{Host, Layer, Note, Rect, Wanted};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::{capture, gpu};

static PROGMAN: AtomicIsize = AtomicIsize::new(0);
const SIZE: (i32, i32) = (640, 400);

fn hwnd(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

unsafe extern "system" fn plain(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the default procedure.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// The stand-in desktop, behind every other window, made as Explorer's is
/// on build 26300. Explorer's icons are a layered window, which no window is
/// clipped to; a layered child needs a manifest this test hasn't got, so
/// here they are a hidden one, which nothing is clipped to either.
fn desktop() {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // SAFETY: windows of our own on this thread.
        unsafe {
            // Explorer's desktop thread is per-monitor aware, as the layer's is.
            let _ = windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let module = GetModuleHandleW(None).unwrap();
            for name in [w!("StandInProgman"), w!("SHELLDLL_DefView"), w!("WorkerW")] {
                let wc = WNDCLASSW { lpfnWndProc: Some(plain), hInstance: module.into(), lpszClassName: name, ..Default::default() };
                RegisterClassW(&wc);
            }
            let bare = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let p = CreateWindowExW(bare, w!("StandInProgman"), w!(""), WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, SIZE.0, SIZE.1, None, None, Some(module.into()), None).unwrap();
            let child = WS_CHILD | WS_CLIPSIBLINGS | WS_VISIBLE;
            let _ = CreateWindowExW(WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("WorkerW"), w!(""), child, 0, 0, SIZE.0, SIZE.1, Some(p), None, Some(module.into()), None).unwrap();
            let icons = CreateWindowExW(WINDOW_EX_STYLE(0), w!("SHELLDLL_DefView"), w!(""), WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, 0, 0, SIZE.0, SIZE.1, Some(p), None, Some(module.into()), None).unwrap();
            SetWindowPos(icons, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).unwrap();
            SetWindowPos(p, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW).unwrap();
            PROGMAN.store(p.0 as isize, Ordering::Release);
            tx.send(()).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    });
    rx.recv().unwrap();
}

fn finder() -> (isize, isize) {
    let p = PROGMAN.load(Ordering::Acquire);
    // SAFETY: a lookup among our own windows.
    (p, unsafe { FindWindowExW(Some(hwnd(p)), None, w!("SHELLDLL_DefView"), None).unwrap_or_default() }.0 as isize)
}

/// The box round the desktop clock during a change (2026-12-19): the paper
/// was cut out under the whole of the widget's window, so what lies under
/// the paper showed there (Windows' own wallpaper, or Wallpaper Engine's
/// window; nothing at all in this stand-in, so black). Printed both ways;
/// the layer as it ships must show the paper through a see-through widget.
#[test]
#[ignore = "live: shows a small window of its own behind the others"]
fn the_paper_shows_through_a_widget_over_it() {
    desktop();
    let gpu = gpu::Gpu::new().unwrap();
    let solid = |h: isize, at: (i32, i32, i32, i32), rgba: [f32; 4]| {
        let mut c = gpu.cover_on(h, at).unwrap();
        c.wake(&gpu).unwrap();
        // SAFETY: clears our own frame.
        unsafe { gpu.context().ClearRenderTargetView(c.view().unwrap(), &rgba) };
        c.present(true).unwrap();
        c
    };
    let full = (0, 0, SIZE.0, SIZE.1);
    let widget = Rect { x: 50, y: 50, w: 300, h: 150 };
    let (tx, rx) = channel();
    let host = Host::start_with("standin", finder, move |n| drop(tx.send(n))).unwrap();
    host.want(vec![Wanted { key: 1, rect: Rect { x: 0, y: 0, w: SIZE.0, h: SIZE.1 }, layer: Layer::BelowIcons, visible: true }, Wanted { key: 2, rect: widget, layer: Layer::AboveIcons, visible: true }]);
    let children = loop {
        if let Note::Placed(v) = rx.recv_timeout(Duration::from_secs(5)).unwrap()
            && v.len() == 2
        {
            break v;
        }
    };
    let paper = children.iter().find(|c| c.key == 1).unwrap().hwnd;
    let over = children.iter().find(|c| c.key == 2).unwrap().hwnd;
    let _paper = solid(paper, full, [1.0, 0.0, 0.0, 1.0]);
    let _widget = solid(over, (widget.x, widget.y, widget.w, widget.h), [0.0; 4]);
    gpu.flush();
    // Beside the widget, and through it.
    let look = || {
        std::thread::sleep(Duration::from_millis(250));
        let mut watch = capture::Watch::of_window(&gpu, PROGMAN.load(Ordering::Acquire)).unwrap();
        assert!(watch.wait(2000));
        std::thread::sleep(Duration::from_millis(60));
        watch.colours(&gpu, &[(500, 300), (200, 125)]).unwrap().0
    };
    let clip = |on: bool| {
        // SAFETY: our own window's style.
        unsafe {
            let s = GetWindowLongPtrW(hwnd(paper), GWL_STYLE);
            let bit = WS_CLIPSIBLINGS.0 as isize;
            SetWindowLongPtrW(hwnd(paper), GWL_STYLE, if on { s | bit } else { s & !bit });
            SetWindowPos(hwnd(paper), None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED).unwrap();
        }
    };
    let ships = look();
    clip(true);
    let cut = look();
    clip(false);
    let whole = look();
    println!("beside, through (red is the paper): as shipped {ships:02x?}; clipped to its siblings {cut:02x?}; not clipped {whole:02x?}");
    drop(host);
    assert_eq!(cut[0], ships[0], "beside the widget the paper always shows");
    assert_ne!(cut[1], cut[0], "what the box was: the paper cut out under the widget");
    assert_eq!(ships[1], ships[0], "the paper shows through the widget");
}
