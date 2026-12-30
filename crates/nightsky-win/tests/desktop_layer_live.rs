//! Live tests of the desktop layer against a stand-in desktop: a hidden
//! "Progman" of our own with a `SHELLDLL_DefView` and a `WorkerW` child (the
//! class names are local to this process), owned by a second thread as
//! Explorer's would be. Nothing is shown and Explorer is never touched,
//! except by `real_desktop_place_and_remove`, which puts one hidden window
//! under the real DefView and takes it away again.
//!
//! cargo test -p nightsky-win --test desktop_layer_live -- --ignored --test-threads=1 --nocapture

#![cfg(windows)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nightsky_win::desktop_layer::{Host, Layer, Note, Rect, Wanted};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GW_CHILD, GW_HWNDNEXT, GetClassNameW, GetMessageW, GetParent, GetWindow, MSG,
    PostQuitMessage, PostThreadMessageW, RegisterClassW, SetParent, WM_APP, WM_QUIT, WNDCLASSW, WS_CHILD, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

static PROGMAN: AtomicIsize = AtomicIsize::new(0);

fn hwnd(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

fn fake_finder() -> (isize, isize) {
    let p = PROGMAN.load(Ordering::Acquire);
    if p == 0 {
        return (0, 0);
    }
    // SAFETY: a lookup among our own windows.
    let dv = unsafe { FindWindowExW(Some(hwnd(p)), None, w!("SHELLDLL_DefView"), None).unwrap_or_default() };
    (p, dv.0 as isize)
}

unsafe extern "system" fn plain(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

fn register(name: PCWSTR) {
    // SAFETY: registers a class in this process.
    unsafe {
        let module = GetModuleHandleW(None).unwrap();
        let wc = WNDCLASSW { lpfnWndProc: Some(plain), hInstance: module.into(), lpszClassName: name, ..Default::default() };
        RegisterClassW(&wc);
    }
}

const WM_DIE: u32 = WM_APP + 7;

/// The stand-in "Explorer": a thread owning Progman, DefView and WorkerW.
/// Returns its thread id; post `WM_DIE` to destroy the desktop and end it.
fn fake_explorer() -> u32 {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: our own hidden windows on this thread.
        unsafe {
            // Explorer's desktop thread is per-monitor aware, as ours is.
            let _ = windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            register(w!("Progman"));
            register(w!("SHELLDLL_DefView"));
            register(w!("WorkerW"));
            let module = GetModuleHandleW(None).unwrap();
            let p = CreateWindowExW(WS_EX_TOOLWINDOW, w!("Progman"), w!("Program Manager"), WS_POPUP, 0, 0, 2560, 1600, None, None, Some(module.into()), None).unwrap();
            let dv = CreateWindowExW(Default::default(), w!("SHELLDLL_DefView"), w!(""), WS_CHILD, 0, 0, 2560, 1600, Some(p), None, Some(module.into()), None).unwrap();
            let _ = CreateWindowExW(Default::default(), w!("WorkerW"), w!(""), WS_CHILD, 0, 0, 2560, 1600, Some(p), None, Some(module.into()), None).unwrap();
            let _ = dv;
            PROGMAN.store(p.0 as isize, Ordering::Release);
            tx.send(windows::Win32::System::Threading::GetCurrentThreadId()).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_DIE {
                    PROGMAN.store(0, Ordering::Release);
                    let _ = DestroyWindow(p);
                    PostQuitMessage(0);
                    continue;
                }
                DispatchMessageW(&msg);
            }
        }
    });
    rx.recv().unwrap()
}

fn kill(thread: u32) {
    // SAFETY: posts to our own fake Explorer thread.
    unsafe {
        let _ = PostThreadMessageW(thread, WM_DIE, WPARAM(0), LPARAM(0));
    }
}

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 64];
    // SAFETY: buffer outlives the call.
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// Progman's children as short names, top first.
fn order(progman: isize, ours: &[(isize, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: walks our own windows.
    unsafe {
        let mut c = GetWindow(hwnd(progman), GW_CHILD).unwrap_or_default();
        while !c.0.is_null() {
            let name = ours.iter().find(|(h, _)| *h == c.0 as isize).map(|(_, n)| n.to_string()).unwrap_or_else(|| class_of(c));
            out.push(name);
            c = GetWindow(c, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    out
}

fn wait_for(rx: &mpsc::Receiver<(Instant, Note)>, within: Duration, mut f: impl FnMut(&Note) -> bool) -> Option<(Instant, Note)> {
    let end = Instant::now() + within;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok((t, n)) if f(&n) => return Some((t, n)),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

fn wants() -> Vec<Wanted> {
    vec![
        Wanted { key: 1, rect: Rect { x: 0, y: 0, w: 200, h: 100 }, layer: Layer::BelowIcons, visible: false },
        Wanted { key: 2, rect: Rect { x: 300, y: 0, w: 200, h: 100 }, layer: Layer::AboveIcons, visible: false },
    ]
}

#[test]
#[ignore = "live: makes hidden windows of its own"]
fn places_orders_and_recovers_from_a_restart() {
    let explorer = fake_explorer();
    let (tx, rx) = mpsc::channel();
    let host = Host::start_with("test", fake_finder, move |n| {
        let _ = tx.send((Instant::now(), n));
    })
    .unwrap();
    let t0 = Instant::now();
    host.want(wants());
    let (_, placed) = wait_for(&rx, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 2)).expect("placed");
    println!("placed in {:?}", t0.elapsed());
    let Note::Placed(children) = placed else { unreachable!() };
    let p = PROGMAN.load(Ordering::Acquire);
    let below = children.iter().find(|c| c.key == 1).unwrap();
    let above = children.iter().find(|c| c.key == 2).unwrap();
    // SAFETY: reads our own windows.
    unsafe {
        assert_eq!(GetParent(hwnd(below.hwnd)).unwrap().0 as isize, p);
        assert_eq!(GetParent(hwnd(above.hwnd)).unwrap().0 as isize, p);
    }
    let o = order(p, &[(below.hwnd, "below"), (above.hwnd, "above")]);
    println!("order {o:?}");
    assert_eq!(o, vec!["above", "SHELLDLL_DefView", "below", "WorkerW"]);
    let first_gen = below.generation;

    // "Explorer" restarts: the desktop dies with our windows in it, and a new
    // one comes 260 ms later.
    let lost_at = Instant::now();
    kill(explorer);
    wait_for(&rx, Duration::from_secs(2), |n| matches!(n, Note::Lost)).expect("lost");
    println!("lost noticed after {:?}", lost_at.elapsed());
    std::thread::sleep(Duration::from_millis(260));
    let explorer2 = fake_explorer();
    let (at, placed) = wait_for(&rx, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 2)).expect("placed again");
    println!("re-placed {:?} after the loss", at - lost_at);
    assert!(at - lost_at < Duration::from_millis(1200));
    let Note::Placed(children) = placed else { unreachable!() };
    let p2 = PROGMAN.load(Ordering::Acquire);
    let below = children.iter().find(|c| c.key == 1).unwrap();
    let above = children.iter().find(|c| c.key == 2).unwrap();
    assert!(below.generation != first_gen);
    let o = order(p2, &[(below.hwnd, "below"), (above.hwnd, "above")]);
    assert_eq!(o, vec!["above", "SHELLDLL_DefView", "below", "WorkerW"]);

    // Moving a window keeps it (same generation, same handle).
    let mut moved = wants();
    moved[0].rect.x = 50;
    host.want(moved);
    let (_, placed) = wait_for(&rx, Duration::from_secs(2), |n| matches!(n, Note::Placed(_))).unwrap();
    let Note::Placed(children) = placed else { unreachable!() };
    assert_eq!(children.iter().find(|c| c.key == 1).unwrap().hwnd, below.hwnd);

    // Wanting nothing clears.
    host.want(vec![]);
    std::thread::sleep(Duration::from_millis(100));
    assert!(host.children().is_empty());
    assert_eq!(order(p2, &[]), vec!["SHELLDLL_DefView", "WorkerW"]);
    drop(host);
    kill(explorer2);
}

/// Widgets keep the order they're listed in, over and under the icons, and a
/// wallpaper of another host always goes under those that clicks pass through.
#[test]
#[ignore = "live: makes hidden windows of its own"]
fn windows_keep_the_order_they_are_listed_in() {
    let explorer = fake_explorer();
    let p = PROGMAN.load(Ordering::Acquire);
    let start = |name: &str| {
        let (tx, rx) = mpsc::channel();
        let host = Host::start_with(name, fake_finder, move |n| {
            let _ = tx.send((Instant::now(), n));
        })
        .unwrap();
        (host, rx)
    };
    let one = |key: u64, layer: Layer| Wanted { key, rect: Rect { x: key as i32 * 10, y: 0, w: 60, h: 40 }, layer, visible: false };
    let (widgets, heard) = start("order-widgets");
    let (paper, heard_paper) = start("order-paper");
    let names = |keys: &[u64]| -> Vec<(isize, String)> { widgets.children().iter().filter(|c| keys.contains(&c.key)).map(|c| (c.hwnd, format!("w{}", c.key))).chain(paper.children().iter().map(|c| (c.hwnd, format!("paper{}", c.key)))).collect() };
    let now = |keys: &[u64]| {
        let n = names(keys);
        order(p, &n.iter().map(|(h, s)| (*h, s.as_str())).collect::<Vec<_>>())
    };
    let (a, t) = (Layer::AboveIcons, Layer::Through);
    widgets.want(vec![one(1, a), one(2, t), one(3, a), one(4, t), one(5, a)]);
    wait_for(&heard, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 5)).expect("placed");
    assert_eq!(now(&[1, 2, 3, 4, 5]), ["w5", "w3", "w1", "SHELLDLL_DefView", "w4", "w2", "WorkerW"]);

    // Another order: only the order changes, the windows stay.
    let before = widgets.children();
    widgets.want(vec![one(5, a), one(4, t), one(3, a), one(2, t), one(1, a)]);
    let end = Instant::now() + Duration::from_secs(2);
    while now(&[1, 2, 3, 4, 5]) != ["w1", "w3", "w5", "SHELLDLL_DefView", "w2", "w4", "WorkerW"] {
        assert!(Instant::now() < end, "{:?}", now(&[1, 2, 3, 4, 5]));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(widgets.children(), before);

    // A wallpaper made later, then another over it: under every widget.
    paper.want(vec![one(8, Layer::BelowIcons)]);
    wait_for(&heard_paper, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 1)).expect("placed");
    paper.want(vec![one(8, Layer::BelowIcons), one(9, Layer::BelowIcons)]);
    wait_for(&heard_paper, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 2)).expect("placed");
    assert_eq!(now(&[1, 2, 3, 4, 5]), ["w1", "w3", "w5", "SHELLDLL_DefView", "w2", "w4", "paper9", "paper8", "WorkerW"]);

    // One more widget that clicks pass through, after the wallpaper.
    widgets.want(vec![one(5, a), one(4, t), one(3, a), one(2, t), one(1, a), one(6, t)]);
    wait_for(&heard, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 6)).expect("placed");
    assert_eq!(now(&[1, 2, 3, 4, 5, 6]), ["w1", "w3", "w5", "SHELLDLL_DefView", "w6", "w2", "w4", "paper9", "paper8", "WorkerW"]);
    drop(widgets);
    drop(paper);
    kill(explorer);
}

#[test]
#[ignore = "live: makes hidden windows of its own"]
fn a_stalled_window_thread_is_noticed() {
    let explorer = fake_explorer();
    let (tx, rx) = mpsc::channel();
    let host = Host::start_with("stall", fake_finder, move |n| {
        let _ = tx.send((Instant::now(), n));
    })
    .unwrap();
    // Only windows on show are watched; under a hidden Progman nobody sees these.
    host.want(wants().into_iter().map(|w| Wanted { visible: true, ..w }).collect());
    wait_for(&rx, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 2)).expect("placed");
    // Short hiccups aren't stalls.
    host.stall_for_test(120);
    assert!(wait_for(&rx, Duration::from_millis(600), |n| matches!(n, Note::Stalled { .. })).is_none());
    let t = Instant::now();
    host.stall_for_test(1500);
    let (at, n) = wait_for(&rx, Duration::from_secs(2), |n| matches!(n, Note::Stalled { .. })).expect("stall seen");
    println!("stall seen after {:?}: {n:?}", at - t);
    assert!(at - t < Duration::from_millis(500));
    wait_for(&rx, Duration::from_secs(3), |n| matches!(n, Note::Answering)).expect("answering again");
    // Long untouched, it's looked at once a second, and a stall still shows.
    std::thread::sleep(Duration::from_millis(6500));
    let t = Instant::now();
    host.stall_for_test(3000);
    let (at, n) = wait_for(&rx, Duration::from_secs(3), |n| matches!(n, Note::Stalled { .. })).expect("stall seen at rest");
    println!("at rest, stall seen after {:?}: {n:?}", at - t);
    assert!(at - t < Duration::from_millis(2300));
    wait_for(&rx, Duration::from_secs(4), |n| matches!(n, Note::Answering)).expect("answering again");
    drop(host);
    kill(explorer);
}

/// Research, not a rule: can another thread take a child away from a parent
/// while the child's own thread is stuck? (Decides what a stall can do.)
#[test]
#[ignore = "live: makes hidden windows of its own"]
fn cross_thread_set_parent_against_a_stuck_thread() {
    let explorer = fake_explorer();
    let p = PROGMAN.load(Ordering::Acquire);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: our own windows.
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            register(w!("StuckChild"));
            let module = GetModuleHandleW(None).unwrap();
            let c = CreateWindowExW(Default::default(), w!("StuckChild"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(module.into()), None).unwrap();
            windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(c, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE, WS_CHILD.0 as isize);
            SetParent(c, Some(hwnd(p))).unwrap();
            tx.send(c.0 as isize).unwrap();
            // Stuck: no pumping for 3 s.
            std::thread::sleep(Duration::from_secs(3));
            let mut msg = MSG::default();
            while windows::Win32::UI::WindowsAndMessaging::PeekMessageW(&mut msg, None, 0, 0, windows::Win32::UI::WindowsAndMessaging::PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break;
                }
                DispatchMessageW(&msg);
            }
            let _ = DestroyWindow(c);
        }
    });
    let c = rx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    // SAFETY: our own windows.
    let r = unsafe { SetParent(hwnd(c), None) };
    let took = t.elapsed();
    // SAFETY: reads our own window.
    let parent = unsafe { GetParent(hwnd(c)) }.unwrap_or_default();
    println!("SetParent(NULL) from another thread took {took:?}: ok={} parent now {:?}", r.is_ok(), parent.0);
    // Found 2026-12-11: it waits for the stuck thread (~2.9 s of 3), so a
    // stall can't be undone from another thread; a host process must exit.
    assert!(took > Duration::from_millis(1000));
    std::thread::sleep(Duration::from_secs(3));
    kill(explorer);
}

/// The real desktop, gently: one hidden window under the real DefView, its
/// parent and order checked, then removed. Nothing is shown; Explorer isn't
/// restarted.
#[test]
#[ignore = "live: places one hidden window on the real desktop"]
fn real_desktop_place_and_remove() {
    let (progman, defview) = nightsky_win::desktop_layer::find_shell();
    assert!(progman != 0 && defview != 0, "no raised desktop");
    let (tx, rx) = mpsc::channel();
    let host = Host::start("live-test", move |n| {
        let _ = tx.send((Instant::now(), n));
    })
    .unwrap();
    let t = Instant::now();
    host.want(vec![Wanted { key: 7, rect: Rect { x: 0, y: 0, w: 64, h: 64 }, layer: Layer::BelowIcons, visible: false }]);
    let (at, n) = wait_for(&rx, Duration::from_secs(3), |n| matches!(n, Note::Placed(v) if v.len() == 1)).expect("placed");
    println!("placed on the real desktop in {:?}", at - t);
    let Note::Placed(v) = n else { unreachable!() };
    // SAFETY: reads windows.
    let parent = unsafe { GetParent(hwnd(v[0].hwnd)) }.unwrap_or_default();
    assert_eq!(parent.0 as isize, progman);
    let o = order(progman, &[(v[0].hwnd, "ours")]);
    println!("real order {o:?}");
    let dv = o.iter().position(|s| s == "SHELLDLL_DefView").unwrap();
    let ours = o.iter().position(|s| s == "ours").unwrap();
    assert!(ours > dv);
    if let Some(wk) = o.iter().rposition(|s| s == "WorkerW") {
        assert!(wk > ours);
    }
    host.want(vec![]);
    std::thread::sleep(Duration::from_millis(100));
    let o = order(progman, &[]);
    println!("after removal {o:?}");
    assert!(!o.iter().any(|s| s.starts_with("NightSkyDesk")));
    drop(host);
}
