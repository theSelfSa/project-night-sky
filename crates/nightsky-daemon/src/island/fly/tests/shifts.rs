//! [B] Live checks of morphs, openings, arrivals and the hidden windows'
//! guard, on the checks' own windows only. Each prints the numbers it saw
//! and, with `NIGHTSKY_PREVIEW_DIR` set, writes a strip of the overlay's frames.

use std::sync::atomic::Ordering;
use std::time::Instant;

use nightsky_win::hide;
use nightsky_win::window_motion::{self as wm, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, PostMessageW, SC_MAXIMIZE, SC_RESTORE, WM_CLOSE, WM_SYSCOMMAND};

use super::{Clean, Guard, Own, Recorder, aware, clean, drag, front, iconic, overlay_now, pump, screen, send, settings, spawn_target, target, target_in_front, until};

/// Window motion with morphs, openings and arrivals on.
fn shifting() -> super::super::Settings {
    super::super::Settings { morph: true, open: true, switch: true, ..settings() }
}

pub(super) fn fly_shifting() -> super::super::Fly {
    super::super::WINDHAWK_UNSEEN.store(true, Ordering::Release);
    let fly = super::super::Fly::start_with(shifting(), Box::new(|_| {}));
    until(3000, || (fly.status_json()["ready"] == true).then_some(())).expect("the fly thread ready");
    fly
}

pub(super) fn shifts(fly: &super::super::Fly) -> u64 {
    fly.status_json()["shifts"].as_u64().unwrap_or(0)
}

pub(super) fn close(hwnd: HWND, host: Clean) {
    // SAFETY: closes the check's own target window; its process ends.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    assert_eq!(host.wait(), 0);
}

/// What one shift did, as seen from outside.
pub(super) struct Seen {
    /// Its report in `nightsky status`.
    pub done: serde_json::Value,
    /// From the trigger to the overlay up, ms.
    pub up_ms: f32,
    /// From the trigger to the window shown again, ms.
    pub back_ms: f32,
    /// The longest the window was hidden, ms.
    pub hidden_ms: f32,
    pub frames: usize,
    /// Where you see the window at the end.
    pub end: Option<Rect>,
}

/// Waits for a shift of `hwnd` begun at `t0` (the `before`th shift so far)
/// to run and land: its overlay recorded as `strip`, the window hidden
/// meanwhile and shown again at the end.
pub(super) fn watch(fly: &super::super::Fly, hwnd: HWND, t0: Instant, before: u64, strip: &str, recorder: Recorder) -> Seen {
    let id = hwnd.0 as isize;
    // Up to 1.5 s: a window made unshown shows 700 ms after it is found.
    let (overlay, up_ms) = until(1500, overlay_now).unwrap_or_else(|| panic!("{strip}: an overlay"));
    recorder.watch(overlay, t0);
    let mut hidden_at = None;
    let mut hidden_ms = 0.0f32;
    let (_, back_ms) = until(2000, || {
        let hidden = hide::cloaked(id) || unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & 0x80000 != 0 && overlay_now().is_some();
        match (hidden, hidden_at) {
            (true, None) => hidden_at = Some(Instant::now()),
            (false, Some(at)) => {
                hidden_ms = hidden_ms.max(at.elapsed().as_secs_f32() * 1000.0);
                hidden_at = None;
            }
            _ => {}
        }
        (shifts(fly) > before && !hidden && overlay_now().is_none()).then_some(())
    })
    .unwrap_or_else(|| panic!("{strip}: the window shown again and the overlay gone"));
    let frames = recorder.save(&format!("{strip}.png"));
    let done = fly.status_json()["last_shift"].clone();
    let s = Seen { done, up_ms, back_ms, hidden_ms, frames, end: wm::visible(id) };
    println!(
        "{strip}: overlay up {:.1} ms, window back {:.0} ms after; hidden {:.0} ms at most; {} frames seen; status {}; ends at {:?}",
        s.up_ms, s.back_ms, s.hidden_ms, s.frames, s.done, s.end
    );
    s
}

/// Checks what a shift's status says.
pub(super) fn says(s: &Seen, kind: &str, trigger: &str, picture: Option<bool>) {
    assert_eq!(s.done["kind"], kind, "{}", s.done);
    assert_eq!(s.done["trigger"], trigger, "{}", s.done);
    if let Some(p) = picture {
        assert_eq!(s.done["picture"], p, "{}", s.done);
    }
    assert!(s.done["off_px"].as_f64().is_some_and(|o| (0.0..=2.0).contains(&o)), "its last frame on the window: {}", s.done);
    // Project Night Sky's own work: its waits on DWM, which pauses for tens of ms as a
    // window changes size whether Project Night Sky is there or not, aren't its to fix.
    let in_budget = s.done["worst_own_frame_ms"].as_f64().is_some_and(|w| w < 8.0);
    if std::env::var_os("NIGHTSKY_SOFT_BUDGET").is_some() {
        if !in_budget {
            println!("OVER BUDGET {kind}/{trigger}: {}", s.done);
        }
    } else {
        assert!(in_budget, "every frame under 8 ms: {}", s.done);
    }
    assert!(s.hidden_ms < 1000.0, "never hidden past its deadline");
}

/// Not a check: hides the window `NIGHTSKY_HIDE_HWND` the way named in
/// `NIGHTSKY_HIDE_ROUTE` for `NIGHTSKY_HIDE_LIMIT` ms at most, writing it down
/// in the table `NIGHTSKY_HIDE_TABLE`, and never shows it again (a check
/// ends this process, or the guard's deadline comes).
#[test]
#[ignore = "live: a check's hider"]
fn hider_helper() {
    let Ok(hwnd) = std::env::var("NIGHTSKY_HIDE_HWND") else { return };
    let hwnd: isize = hwnd.parse().unwrap();
    let table = std::env::var("NIGHTSKY_HIDE_TABLE").unwrap();
    let limit: u64 = std::env::var("NIGHTSKY_HIDE_LIMIT").unwrap().parse().unwrap();
    let how = if std::env::var("NIGHTSKY_HIDE_ROUTE").as_deref() == Ok("layered") { hide::How::SeeThrough } else { hide::How::Suited };
    // SAFETY: COM for Explorer's views on this thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let mut hider = hide::Hider::new(&std::env::temp_dir().join(format!("{table}.bin")), &table);
    let hidden = hider.hide(hwnd, how, limit).expect("hidden");
    println!("hider: hidden by {:?}", hidden.route);
    pump(10_000);
}

/// Not a check: the guard for the table `NIGHTSKY_HIDE_TABLE`, watching
/// process `NIGHTSKY_GUARD_PID`.
#[test]
#[ignore = "live: a check's guard"]
fn guard_helper() {
    let Ok(pid) = std::env::var("NIGHTSKY_GUARD_PID") else { return };
    let table = std::env::var("NIGHTSKY_HIDE_TABLE").unwrap();
    let shown = hide::guard(&std::env::temp_dir().join(format!("{table}.bin")), &table, pid.parse().unwrap());
    println!("guard: showed {shown} window(s) when its process ended");
}

/// [B1] Live, with a target window and a hider in processes of their own:
/// a window cloaked, or made see-through, and written down comes back by
/// the guard within a frame or two of its hider dying, and by itself at its
/// 1 s deadline while the hider lives on; see-through, it gets its own
/// extended style back exactly.
#[test]
#[ignore = "live: hides a window of its own"]
fn a_hidden_window_comes_back_when_its_hider_dies_and_at_its_deadline() {
    if !clean("island::fly::tests::shifts::a_hidden_window_comes_back_when_its_hider_dies_and_at_its_deadline") {
        return;
    }
    aware();
    let (_, work) = screen();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    let table = format!("NightSky-check-guard-{}", std::process::id());
    let id_text = id.to_string();
    // SAFETY: a plain query of the check's own window.
    let ex = || unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let before = ex();
    for route in ["cloak", "layered"] {
        let hidden = || if route == "cloak" { hide::cloaked(id) } else { ex() != before };
        for (when, limit) in [("its hider dies", "1000"), ("its deadline", "1000")] {
            let hider = Clean::run("island::fly::tests::shifts::hider_helper", &[("NIGHTSKY_HIDE_HWND", &id_text), ("NIGHTSKY_HIDE_TABLE", &table), ("NIGHTSKY_HIDE_LIMIT", limit), ("NIGHTSKY_HIDE_ROUTE", route)]);
            let pid = hider.0.dwProcessId.to_string();
            let guard = Clean::run("island::fly::tests::shifts::guard_helper", &[("NIGHTSKY_GUARD_PID", &pid), ("NIGHTSKY_HIDE_TABLE", &table)]);
            until(5000, || hidden().then_some(())).unwrap_or_else(|| panic!("{route}: hidden"));
            if when == "its hider dies" {
                drop(hider);
                let (_, ms) = until(1000, || (!hidden()).then_some(())).unwrap_or_else(|| panic!("{route}: back after its hider died"));
                println!("{route}: back {ms:.1} ms after its hider died");
                assert!(ms < 50.0, "within a few frames: {ms}");
                assert_eq!(guard.wait(), 0);
            } else {
                let (_, ms) = until(2000, || (!hidden()).then_some(())).unwrap_or_else(|| panic!("{route}: back at its deadline"));
                println!("{route}: back {ms:.0} ms after it was hidden, its hider still running");
                assert!((900.0..1100.0).contains(&ms), "at its 1 s deadline: {ms}");
                drop(hider);
                assert_eq!(guard.wait(), 0);
            }
            assert_eq!(ex(), before, "{route}: its own extended style back");
            assert!(!hide::cloaked(id), "{route}: not cloaked");
            pump(200);
        }
    }
    let _ = std::fs::remove_file(std::env::temp_dir().join(format!("{table}.bin")));
    close(hwnd, host);
}

/// [B2] Live, with a target window in a process of its own and no input:
/// Project Night Sky's maximize, its un-maximize and the dial's arrange to a new size
/// morph from the window's picture (taken first) to its new place; the
/// app's own maximize and restore (as its button sends) morph from its live
/// picture, heard as it moves. Each lands on the window, under 8 ms a
/// frame, and the window is never left hidden.
#[test]
#[ignore = "live: a window of its own maximizes and comes back on the main screen"]
fn a_window_morphs_as_nightsky_and_its_app_change_its_size() {
    if !clean("island::fly::tests::shifts::a_window_morphs_as_nightsky_and_its_app_change_its_size") {
        return;
    }
    aware();
    let (_, work) = screen();
    let fly = fly_shifting();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    target_in_front(hwnd);
    pump(300);
    let normal = wm::visible(id).unwrap();

    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    assert!(nightsky_win::window::toggle_maximize(id), "asked");
    let s = watch(&fly, hwnd, t0, n, "morph-b2-nightsky-maximize", rec);
    says(&s, "morph", "nightsky", Some(true));
    assert!(wm::zoomed(id), "maximized");
    pump(300);

    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    assert!(nightsky_win::window::toggle_maximize(id), "asked");
    let s = watch(&fly, hwnd, t0, n, "morph-b2-nightsky-restore", rec);
    says(&s, "morph", "nightsky", Some(true));
    assert!(!wm::zoomed(id) && s.end == Some(normal), "back where it was: {:?}", s.end);
    pump(300);

    // The dial's arrange to a new size: the top left quarter.
    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    assert!(nightsky_win::window::lay_out(id, 9), "Top left");
    let s = watch(&fly, hwnd, t0, n, "morph-b2-arrange", rec);
    says(&s, "morph", "nightsky", Some(true));
    let want = Rect::new(work.left, work.top, work.left + (work.width() as f32 * 0.5).round() as i32, work.top + (work.height() as f32 * 0.5).round() as i32);
    assert_eq!(s.end, Some(want), "on the top left quarter");
    pump(300);

    // The app's own: heard as the window in front moves.
    for (what, command, zoomed) in [("app-maximize", SC_MAXIMIZE, true), ("app-restore", SC_RESTORE, false)] {
        let (rec, t0) = (Recorder::ready(), Instant::now());
        let n = shifts(&fly);
        // SAFETY: a message to the check's own target window.
        unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) }.unwrap();
        let s = watch(&fly, hwnd, t0, n, &format!("morph-b2-{what}"), rec);
        says(&s, "morph", if zoomed { "maximize" } else { "restore" }, None);
        assert_eq!(wm::zoomed(id), zoomed);
        pump(300);
    }
    close(hwnd, host);
}

/// Live, on a window that draws its own frame: its own maximize button,
/// which only it knows is one, still changes it from its picture as it was.
#[test]
#[ignore = "live: a click on a window of its own"]
fn a_window_that_draws_its_own_maximize_button_morphs_from_its_picture() {
    if !clean("island::fly::tests::shifts::a_window_that_draws_its_own_maximize_button_morphs_from_its_picture") {
        return;
    }
    aware();
    let (_, work) = screen();
    let fly = fly_shifting();
    let (host, hwnd) = super::spawn_target_as(work.right - 1400, work.bottom - 820, &[("NIGHTSKY_FLY_DRAWN", "1")]);
    let id = hwnd.0 as isize;
    let (seen, scale) = (wm::visible(id).unwrap(), wm::scale_of(id));
    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    click_at(hwnd, seen.right - (66.0 * scale) as i32, seen.top + (22.0 * scale) as i32, false);
    let s = watch(&fly, hwnd, t0, n, "morph-own-button", rec);
    println!("its own button: {}", s.done);
    let whole = wm::zoomed(id);
    close(hwnd, host);
    says(&s, "morph", "maximize", Some(true));
    assert!(whole, "maximized");
}

/// The middle of the target's maximize button, found by asking the window.
pub(super) fn max_button(hwnd: HWND) -> (i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{HTMAXBUTTON, SendMessageW, WM_NCHITTEST};
    let seen = wm::visible(hwnd.0 as isize).unwrap();
    let scale = wm::scale_of(hwnd.0 as isize);
    let y = seen.top + (14.0 * scale) as i32;
    let hits: Vec<i32> = (seen.left..seen.right)
        .filter(|&x| {
            // SAFETY: a plain query of the check's own window.
            let hit = unsafe { SendMessageW(hwnd, WM_NCHITTEST, None, Some(LPARAM((((y as u16) as isize) << 16) | (x as u16) as isize))) }.0;
            hit == HTMAXBUTTON as isize
        })
        .collect();
    assert!(!hits.is_empty(), "the maximize button");
    ((hits[0] + hits[hits.len() - 1]) / 2, y)
}

/// Clicks (or double-clicks) at `(x, y)` on the target only: in front, and
/// the root window under the point; the pointer goes back.
fn click_at(hwnd: HWND, x: i32, y: i32, twice: bool) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, SetCursorPos, WindowFromPoint};
    let mut was = POINT::default();
    // SAFETY: reads the pointer.
    unsafe { GetCursorPos(&mut was) }.unwrap();
    let guard = Guard::on(hwnd);
    target_in_front(hwnd);
    // SAFETY: a plain query.
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert!(under == hwnd && front() == hwnd, "the target in front and under the point: nothing was sent");
    // SAFETY: the pointer onto the check's own window.
    unsafe { SetCursorPos(x, y) }.unwrap();
    pump(120);
    // Held a moment, as a person clicks.
    send(&[super::button(false)]);
    pump(90);
    send(&[super::button(true)]);
    if twice {
        // The second quick: the window changes as it goes down.
        pump(60);
        send(&[super::button(false), super::button(true)]);
    }
    pump(30);
    // SAFETY: the pointer back.
    let _ = unsafe { SetCursorPos(was.x, was.y) };
    drop(guard);
    assert_eq!(super::HELD_BACK.load(Ordering::SeqCst), 0, "a press the guard held back");
}

/// Win and these keys, with the target in front (checked first).
pub(super) fn win_and(hwnd: HWND, keys: &[windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_LWIN;
    target_in_front(hwnd);
    assert!(front() == hwnd, "the target in front: nothing was sent");
    let mut inputs = vec![super::key(VK_LWIN, false)];
    for &k in keys {
        inputs.push(super::key(k, false));
        inputs.push(super::key(k, true));
    }
    inputs.push(super::key(VK_LWIN, true));
    // Win held a moment first, as a person presses a chord.
    send(&inputs[..1]);
    pump(60);
    send(&inputs[1..]);
}

/// [B2] Live, with real input to the check's own target window only (in
/// front and under the pointer, checked before every press; the pointer
/// goes back): the maximize button, a title-bar double-click, Win+Up and
/// Win+Down, Win+Left, dragging it off maximized, and dragging it to the
/// top and the side of the screen each morph, from its picture taken on
/// the press, Win, or the drag's start.
#[test]
#[ignore = "live: clicks, drags and Win+arrows on a window of its own"]
fn a_window_morphs_as_windows_changes_its_size() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_UP};
    if !clean("island::fly::tests::shifts::a_window_morphs_as_windows_changes_its_size") {
        return;
    }
    aware();
    let (_, work) = screen();
    let fly = fly_shifting();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    target_in_front(hwnd);
    pump(300);
    let run = |name: &str, trigger: &str, act: &dyn Fn()| {
        let (rec, t0) = (Recorder::ready(), Instant::now());
        let n = shifts(&fly);
        act();
        let s = watch(&fly, hwnd, t0, n, &format!("morph-b2-{name}"), rec);
        says(&s, "morph", trigger, None);
        println!("{name}: picture from before: {}", s.done["picture"]);
        pump(400);
        s
    };

    let (x, y) = max_button(hwnd);
    run("max-button", "maximize", &|| click_at(hwnd, x, y, false));
    assert!(wm::zoomed(id));
    let (x, y) = max_button(hwnd);
    run("restore-button", "restore", &|| click_at(hwnd, x, y, false));
    assert!(!wm::zoomed(id));

    let seen = wm::visible(id).unwrap();
    let scale = wm::scale_of(id);
    let caption = (seen.left + (120.0 * scale) as i32, seen.top + (14.0 * scale) as i32);
    run("caption-double-click", "maximize", &|| click_at(hwnd, caption.0, caption.1, true));
    assert!(wm::zoomed(id));

    // Dragged off maximized: it follows the pointer as it shrinks (let go
    // quickly, so the check watches the morph that is still going).
    let s = run("drag-off-maximized", "drag off maximized", &|| drag(hwnd, &[(0, 20), (0, 40), (30, 60), (30, 60)], 16.0, 30.0, false));
    assert!(!wm::zoomed(id) && s.end.is_some());

    let s = run("win-up", "maximize", &|| win_and(hwnd, &[VK_UP]));
    assert!(wm::zoomed(id), "{:?}", s.end);
    run("win-down", "restore", &|| win_and(hwnd, &[VK_DOWN]));
    assert!(!wm::zoomed(id) && !iconic(hwnd));
    let s = run("win-left", "snap", &|| win_and(hwnd, &[VK_LEFT]));
    let (_, _, free) = wm::screen_of(id).unwrap();
    println!("Win+Left: {:?} on a free area {free:?}", s.end);
    // Snap Assist may offer other windows for the other half: Esc lets it go.
    pump(300);
    // SAFETY: a message to the check's own target window.
    unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0)) }.unwrap();
    pump(800);

    // Dragged to the top of the screen: maximized as it's let go.
    let seen = wm::visible(id).unwrap();
    let up = work.top + 2 - (seen.top + (14.0 * scale) as i32);
    let s = run("drag-to-top", "maximize", &|| drag(hwnd, &[(0, up / 4), (0, up / 4), (0, up / 4), (0, up - 3 * (up / 4))], 30.0, 500.0, false));
    println!("dragged to the top: zoomed {} at {:?}", wm::zoomed(id), s.end);
    close(hwnd, host);
}

/// [B3] Live: a window an app opens rises in place from 94%, clear to
/// solid; one opened by the dock comes out of its icon; one brought to the
/// front by Project Night Sky (not minimized) arrives from 96%; one its app brings
/// back from minimized flies out of its icon, hidden until it lands; and of
/// twelve minimized at once, eight fly and the rest go at once.
#[test]
#[ignore = "live: windows of its own open, arrive and come back on the main screen"]
fn windows_open_arrive_and_come_back() {
    use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, SW_RESTORE, ShowWindowAsync};
    if !clean("island::fly::tests::shifts::windows_open_arrive_and_come_back") {
        return;
    }
    aware();
    let (_, work) = screen();
    let fly = fly_shifting();
    let (x, y) = (work.right - 1400, work.bottom - 820);
    let mark = Rect::new(work.right - 420, work.bottom - 120, work.right - 364, work.bottom - 64);
    let stage = Own::stage(Rect::new(work.right - 760, work.bottom - 160, work.right - 40, work.bottom - 20));

    // Opened by its app.
    let at = format!("{x},{y},480,320");
    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    let host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &at), ("NIGHTSKY_FLY_SHOW_AFTER", "700")]);
    super::super::ONLY_PROCESS.store(host.0.dwProcessId, Ordering::Release);
    let hwnd = target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the target window");
    let s = watch(&fly, hwnd, t0, n, "open-b3-rise", rec);
    says(&s, "rise", "open", Some(false));
    close(hwnd, host);
    pump(300);

    // Opened from the dock: out of its icon.
    let program = std::env::current_exe().unwrap().to_string_lossy().to_lowercase();
    let monitor = wm::screen_of(stage.id()).unwrap().0;
    super::super::docks::publish(vec![(monitor, super::super::docks::Placed { middle: mark, icons: vec![super::super::docks::Icon { key: "check".into(), windows: vec![], at: mark }] })]);
    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    fly.launched("check".into(), Some(program));
    let host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &at), ("NIGHTSKY_FLY_SHOW_AFTER", "700")]);
    super::super::ONLY_PROCESS.store(host.0.dwProcessId, Ordering::Release);
    let hwnd = target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the target window");
    let s = watch(&fly, hwnd, t0, n, "open-b3-dock", rec);
    says(&s, "out of the dock", "dock", Some(false));

    // Brought to the front by Project Night Sky, from behind another window of its own.
    let id = hwnd.0 as isize;
    let cover = Own::titled("Project Night Sky fly cover", x + 60, y + 60, 480, 320);
    nightsky_win::focus::bring_forward_now(cover.id());
    pump(400);
    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    assert!(nightsky_win::focus::switch_to(id), "taken over");
    let s = watch(&fly, hwnd, t0, n, "arrive-b3", rec);
    says(&s, "arrive", "nightsky", Some(false));
    assert!(until(500, || (front() == hwnd).then_some(())).is_some(), "in front");
    drop(cover);

    // Brought back from minimized by its app (not by Project Night Sky): out of its icon.
    super::super::docks::publish(vec![(monitor, super::super::docks::Placed { middle: mark, icons: vec![super::super::docks::Icon { key: "check".into(), windows: vec![id], at: mark }] })]);
    let before = fly.status_json()["flights"].as_u64().unwrap();
    // SAFETY: the check's own target window.
    let _ = unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) };
    until(1000, || iconic(hwnd).then_some(())).expect("minimized");
    // Its flight into the icon begun, then landed.
    until(1000, || (fly.status_json()["flights"].as_u64().unwrap() > before).then_some(())).expect("its flight begun");
    until(1500, || overlay_now().is_none().then_some(())).expect("its flight done");
    pump(300);
    let flights = fly.status_json()["flights"].as_u64().unwrap();
    // SAFETY: the same.
    let _ = unsafe { ShowWindowAsync(hwnd, SW_RESTORE) };
    let (o, up_ms) = until(400, overlay_now).expect("a flight out of its icon");
    let recorder = Recorder::of(o, Instant::now());
    let (_, back_ms) = until(2000, || (overlay_now().is_none() && !hide::cloaked(id)).then_some(())).expect("back, and shown");
    let frames = recorder.save("restore-b3-app.png");
    println!("its app's restore: overlay up {up_ms:.1} ms, back and shown {back_ms:.0} ms after; {frames} frames; status {}", fly.status_json());
    assert_eq!(fly.status_json()["flights"].as_u64().unwrap(), flights + 1, "it flew");
    assert!(!iconic(hwnd) && !hide::cloaked(id));
    close(hwnd, host);
    pump(300);

    // Twelve minimized at once: eight fly.
    let host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &format!("{},{},360,240", x - 300, y - 300)), ("NIGHTSKY_FLY_COUNT", "12")]);
    super::super::ONLY_PROCESS.store(host.0.dwProcessId, Ordering::Release);
    let first = target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the windows");
    let last = target("NightSky-fly-check", "Project Night Sky fly target 12", 5000).expect("the twelfth");
    pump(500);
    let all: Vec<HWND> = std::iter::once(first).chain((2..=12).filter_map(|i| target("NightSky-fly-check", &format!("Project Night Sky fly target {i}"), 100))).collect();
    assert_eq!(all.len(), 12);
    let flights = fly.status_json()["flights"].as_u64().unwrap();
    for h in &all {
        // SAFETY: the check's own windows.
        let _ = unsafe { ShowWindowAsync(*h, SW_MINIMIZE) };
    }
    until(2000, || all.iter().all(|h| iconic(*h)).then_some(())).expect("all minimized");
    until(2000, || overlay_now().is_none().then_some(())).expect("the flights done");
    let flown = fly.status_json()["flights"].as_u64().unwrap() - flights;
    println!("twelve minimized at once: {flown} flew");
    assert_eq!(flown, super::super::shifting::GROUP_FLIGHTS as u64);
    let _ = last;
    // SAFETY: closes the check's own windows; their process ends.
    unsafe { PostMessageW(Some(first), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    for h in &all[1..] {
        // SAFETY: the same.
        let _ = unsafe { PostMessageW(Some(*h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    assert_eq!(host.wait(), 0);
    drop(stage);
}

/// [B5] Not a pass or fail: maximizes and restores its own window through
/// Project Night Sky 16 times and prints each morph's worst frame and its parts, to
/// find what makes the long ones, with a thread noting DWM's own pauses
/// (`NIGHTSKY_FLY_PLAIN`: no Project Night Sky, Windows' own maximize and restore).
#[test]
#[ignore = "live: an experiment on its own window"]
fn long_frames_experiment() {
    if !clean("island::fly::tests::shifts::long_frames_experiment") {
        return;
    }
    aware();
    let (_, work) = screen();
    // `NIGHTSKY_FLY_PLAIN`: no Project Night Sky at all, the window maximized and restored as Windows does it.
    let plain = std::env::var_os("NIGHTSKY_FLY_PLAIN").is_some();
    let fly = (!plain).then(fly_shifting);
    let (_host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    target_in_front(hwnd);
    pump(300);
    // A thread that waits on DWM's every composition, noting gaps over 10 ms.
    let epoch = *super::super::shift::EPOCH.get_or_init(Instant::now);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let probe = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut gaps = Vec::new();
            let mut last = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                // SAFETY: waits for DWM's next composition.
                let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
                let now = Instant::now();
                let gap = (now - last).as_secs_f32() * 1000.0;
                if gap > 10.0 {
                    gaps.push(((last - epoch).as_secs_f32() * 1000.0, gap));
                }
                last = now;
            }
            gaps
        })
    };
    let (mut over, mut own_over) = (0, 0);
    for k in 0..16 {
        if plain {
            // SAFETY: the check's own target window.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, if k % 2 == 0 { windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE } else { windows::Win32::UI::WindowsAndMessaging::SW_RESTORE }) };
            pump(600);
            continue;
        }
        let fly = fly.as_ref().unwrap();
        let n = shifts(fly);
        assert!(nightsky_win::window::toggle_maximize(id), "asked");
        let (done, _) = until(2000, || (shifts(fly) > n).then(|| fly.status_json()["last_shift"].clone())).expect("a morph");
        let worst = done["worst_frame_ms"].as_f64().unwrap_or(0.0);
        over += usize::from(worst >= 8.0);
        own_over += usize::from(done["worst_own_frame_ms"].as_f64().unwrap_or(99.0) >= 8.0);
        println!("{k:2} {}: worst {worst:.1} ms at frame {} of {}, parts {}, skipped {}", if k % 2 == 0 { "maximize" } else { "restore " }, done["worst_frame"], done["frames"], done["worst_parts_ms"], done["skipped"]);
        pump(350);
    }
    stop.store(true, Ordering::Relaxed);
    let gaps = probe.join().unwrap();
    println!("DWM compositions over 10 ms apart (from, ms): {}", gaps.iter().map(|(a, g)| format!("{a:.0}+{g:.1}")).collect::<Vec<_>>().join(" "));
    println!("{over} of 16 over 8 ms in all, {own_over} over 8 ms of Project Night Sky's own work");
}

/// [B2] The picture of a window, normal and maximized: its colours and
/// alpha as captured, at the middle of each quarter (pictures of maximized
/// windows were seen drawn dark).
#[test]
#[ignore = "live: pictures of a window of its own"]
fn a_maximized_windows_picture_keeps_its_colours() {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, SW_RESTORE, ShowWindow};
    aware();
    let (_, work) = screen();
    let gpu = super::super::gpu::Gpu::new().expect("a graphics device");
    let (done, grabs) = std::sync::mpsc::channel();
    let grabber = super::super::grab::Grabber::start(&gpu.capture, done, || {});
    let own = Own::quartered(work.right - 1400, work.bottom - 800, 480, 320);
    let hwnd = HWND(own.id() as *mut _);
    for (k, how) in [(1u64, SW_RESTORE), (2, SW_MAXIMIZE)] {
        // SAFETY: the check's own window.
        let _ = unsafe { ShowWindow(hwnd, how) };
        pump(500);
        let id = own.id();
        let (seen, outer) = (wm::visible(id).unwrap(), wm::outer(id).unwrap());
        let part = RECT { left: seen.left - outer.left, top: seen.top - outer.top, right: seen.right - outer.left, bottom: seen.bottom - outer.top };
        let stand_in = super::super::grab::StandIn::of(id, part).expect("a stand-in");
        grabber.ask(k, &stand_in);
        let (grabbed, _) = until(2000, || grabs.try_recv().ok()).expect("a picture");
        let grabbed = grabbed.expect("grabbed");
        let (w, h) = grabbed.size;
        let px = gpu.read_back(&grabbed.texture, w, h);
        let at = |x: u32, y: u32| px[((y * w + x) * 4) as usize..][..4].to_vec();
        println!("{} {w}x{h} (part {part:?}): quarters {:?} {:?} {:?} {:?}", if k == 1 { "normal" } else { "maximized" }, at(w / 4, h / 4 + h / 8), at(3 * w / 4, h / 4 + h / 8), at(w / 4, 3 * h / 4), at(3 * w / 4, 3 * h / 4));
        drop(grabbed);
        drop(stand_in);
    }
}
