//! [C] Live checks of arranging windows by hand, on the checks' own windows
//! only (in front and under the pointer, checked before every press; the
//! pointer goes back): the outline shows where a dragged window would snap
//! and it lands there, edges hidden under other windows don't count, keys
//! stop it, a side dragged near an edge snaps, and Windows' own snapping
//! (an edge of the screen, its Snap bar) always wins.

use std::sync::atomic::Ordering;
use std::time::Instant;

use nightsky_win::window_motion::{self as wm, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_CONTROL, VK_MENU};

use super::{Guard, HELD_BACK, Own, Recorder, aware, button, clean, fly_ready, front, key, pointer_to, pump, put, screen, send, spawn_target, spin, target_in_front, track};

/// The snap outline's window, once it's been made.
fn outline_window() -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    // SAFETY: a plain query for this process's own window.
    unsafe { FindWindowW(windows::core::w!("NightSky-snap-outline"), None) }.ok()
}

/// Where the outline shows now, as the fly thread says, and as its window is.
fn outline_now(fly: &super::super::Fly) -> (Option<Rect>, Option<Rect>) {
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    let s = fly.status_json()["outline"].clone();
    let said = s.as_array().map(|a| Rect::new(a[0].as_i64().unwrap() as i32, a[1].as_i64().unwrap() as i32, a[2].as_i64().unwrap() as i32, a[3].as_i64().unwrap() as i32));
    // SAFETY: a plain query of this process's own window.
    let window = outline_window().filter(|&w| unsafe { IsWindowVisible(w) }.as_bool()).and_then(|w| wm::outer(w.0 as isize));
    (said, window)
}

/// Presses on the check's target at `grab` (where its hit test is `hit`:
/// its title bar, or a side), moves by `steps` `ms_each` apart, holds
/// still a moment and runs `during` while still pressed, then lets go.
/// `key`, if any, is held from before the last step until after it's let go.
fn hold(hwnd: HWND, grab: (i32, i32), hit: u32, steps: &[(i32, i32)], ms_each: f32, key_held: Option<VIRTUAL_KEY>, during: &mut dyn FnMut()) {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, SendMessageW, SetCursorPos, WM_NCHITTEST, WindowFromPoint};
    let mut at = POINT { x: grab.0, y: grab.1 };
    let mut was = POINT::default();
    // SAFETY: reads the pointer.
    unsafe { GetCursorPos(&mut was) }.unwrap();
    let guard = Guard::on(hwnd);
    target_in_front(hwnd);
    // SAFETY: plain queries of the check's own window.
    let (hits, under) = unsafe { (SendMessageW(hwnd, WM_NCHITTEST, None, Some(LPARAM((((at.y as u16) as isize) << 16) | (at.x as u16) as isize))).0, GetAncestor(WindowFromPoint(at), GA_ROOT)) };
    assert!(hits == hit as isize && under == hwnd, "the target's grip ({hits}, not {hit}) is at {at:?}, nothing over it: nothing was sent");
    // SAFETY: the pointer onto the check's own window.
    unsafe { SetCursorPos(at.x, at.y) }.unwrap();
    assert!(front() == hwnd, "the target in front: nothing was sent");
    send(&[button(false)]);
    spin(30.0);
    for (k, &(dx, dy)) in steps.iter().enumerate() {
        if k + 1 == steps.len()
            && let Some(vk) = key_held
        {
            send(&[key(vk, false)]);
            spin(30.0);
        }
        at = POINT { x: at.x + dx, y: at.y + dy };
        send(&[pointer_to(at.x, at.y)]);
        spin(ms_each);
    }
    pump(250);
    during();
    send(&[button(true)]);
    if let Some(vk) = key_held {
        pump(60);
        send(&[key(vk, true)]);
    }
    // SAFETY: the pointer back where it was.
    let _ = unsafe { SetCursorPos(was.x, was.y) };
    drop(guard);
    assert_eq!(HELD_BACK.load(Ordering::SeqCst), 0, "a press the guard held back: something came over the target");
}

/// A target window that's a tool window, in a process of its own: the
/// installed Project Night Sky leaves tool windows alone, so only the check's own fly
/// thread snaps it.
fn spawn_tool(x: i32, y: i32) -> (super::Clean, HWND) {
    let at = format!("{x},{y},480,320");
    let host = super::Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &at), ("NIGHTSKY_FLY_TOOL", "1")]);
    let hwnd = super::target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the target window");
    super::super::ONLY_PROCESS.store(wm::process_of(hwnd.0 as isize), Ordering::Release);
    super::super::TOOLS_FLY.store(true, Ordering::Release);
    pump(300);
    (host, hwnd)
}

/// Where Windows' Snap bar shows, when it's come down (its layouts on the
/// screen and taller than its hint), as UI Automation sees it.
fn bar_down() -> Option<Rect> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;
    let mut shows: Option<Rect> = None;
    // SAFETY: COM on this thread for UI Automation; reads Explorer's bar.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let any = uia.CreateTrueCondition().ok()?;
        let mut after = None;
        while let Ok(w) = FindWindowExW(None, after, windows::core::w!("XamlExplorerHostIslandWindow"), None) {
            after = Some(w);
            let Ok(all) = uia.ElementFromHandle(w).and_then(|e| e.FindAll(TreeScope_Descendants, &any)) else { continue };
            for i in 0..all.Length().unwrap_or(0) {
                let Ok(e) = all.GetElement(i) else { continue };
                if e.CurrentIsOffscreen().is_ok_and(|o| o.as_bool()) || e.CurrentAutomationId().is_ok_and(|a| a != "WindowGroupSuggestionButton" && a != "LayoutGrid") {
                    continue;
                }
                let r = Rect::from(e.CurrentBoundingRectangle().unwrap_or_default());
                if !r.is_empty() {
                    shows = Some(shows.map_or(r, |s| Rect::new(s.left.min(r.left), s.top.min(r.top), s.right.max(r.right), s.bottom.max(r.bottom))));
                }
            }
        }
    }
    shows.filter(|r| r.height() > 20)
}

/// The outline's top left corner as it's drawn for `r` at `scale` (the
/// very pixels its window is given), enlarged, over a dark desktop and a
/// light one: `snap-c-outline-corner.png`.
fn corner_strip(r: Rect, scale: f32) {
    use super::super::super::strips;
    let Some(dir) = strips::dir() else { return };
    let px = super::super::arrange::outline_pixels(r.width(), r.height(), scale);
    let side = (40.0 * scale) as u32;
    let corner = strips::crop(&px, r.width() as u32, (0, 0, side, side));
    let frames: Vec<strips::Frame> = (0..2).map(|_| strips::Frame { pixels: corner.clone(), ms: 0.0, mark: strips::Mark::Still }).collect();
    strips::save(&dir, "snap-c-outline-corner-dark.png", &frames[..1], (side, side), 1, 0.0, 6, strips::backdrop(false));
    strips::save(&dir, "snap-c-outline-corner-light.png", &frames[1..], (side, side), 1, 0.0, 6, strips::backdrop(true));
}

/// The middle of the target's title bar, a little in from its left.
fn title_of(id: isize) -> (i32, i32) {
    let seen = wm::visible(id).unwrap();
    let scale = wm::scale_of(id);
    (seen.left + (120.0 * scale) as i32, seen.top + (14.0 * scale) as i32)
}

/// [C] Live: the outline, landing on it, hidden edges, keys, sizing, and
/// Windows' own snapping winning.
#[test]
#[ignore = "live: drags and sizes a window of its own by real input on the main screen"]
fn a_dragged_window_shows_where_it_snaps_and_lands_there() {
    use windows::Win32::UI::WindowsAndMessaging::{HTCAPTION, HTRIGHT};
    if !clean("island::fly::tests::arranging::a_dragged_window_shows_where_it_snaps_and_lands_there") {
        return;
    }
    aware();
    let (monitor, work) = screen();
    let (fly, _) = fly_ready();
    let neighbour = Own::quartered(work.left + 900, work.top + 300, 400, 300);
    pump(200);
    let n = wm::visible(neighbour.id()).unwrap();
    let (host, hwnd) = spawn_tool(work.right - 1400, work.bottom - 820);
    let id = hwnd.0 as isize;
    let scale = wm::scale_of(id);
    let seen = || wm::visible(id).unwrap();
    let snaps = || fly.status_json()["last_snap"].clone();
    println!("screen {monitor:?}, free area {work:?}, scale {scale}, neighbour {n:?}");

    // 1. Let go 20 px from the neighbour's right side: the outline shows
    // beside it while held, and the window glides there.
    put(hwnd, n.right + 60, n.top);
    let expected = seen().moved(-60, 0);
    let mut held = (None, None);
    let mut strip = None;
    hold(hwnd, title_of(id), HTCAPTION, &[(-10, 0); 4], 25.0, None, &mut || {
        held = outline_now(&fly);
        strip = outline_window().map(|w| Recorder::of(w, Instant::now()));
        pump(120);
    });
    let frames = track(hwnd, 400);
    let outer = wm::outer(id).unwrap();
    let (moved, still, back, landed) = super::judge(&frames, (outer.left, outer.top));
    let recorded = strip.map_or(0, |r| r.save("snap-c-outline.png"));
    println!("1. outline {:?} (its window {:?}) for {expected:?}; landed {:?} after {moved} frames moved, {still} still, {back} back, at {landed:?} ms; {}; {recorded} outline frames", held.0, held.1, seen(), snaps());
    assert_eq!(held.0, Some(expected), "the outline where it will land");
    assert_eq!(held.1, Some(expected), "its window there");
    assert_eq!(seen(), expected, "landed where the outline was");
    assert_eq!(snaps()["kind"], "move");
    assert!(outline_now(&fly) == (None, None), "the outline gone");
    corner_strip(expected, scale);
    pump(200);

    // 2. With Alt held: no outline, and it stays where it's let go.
    put(hwnd, n.right + 60, n.top);
    let mut held = (None, None);
    hold(hwnd, title_of(id), HTCAPTION, &[(-10, 0); 4], 25.0, Some(VK_MENU), &mut || held = outline_now(&fly));
    pump(400);
    println!("2. with Alt: outline {:?}, {} px off", held.0, seen().left - n.right);
    assert_eq!(held, (None, None));
    assert_eq!(seen().left, n.right + 20, "not snapped");

    // 3. Ctrl as the key instead: Alt no longer stops it; Ctrl does.
    let mut ctrl = super::settings();
    ctrl.snap_keys = super::super::arrange::Keys { ctrl: true, ..Default::default() };
    fly.update(ctrl);
    pump(200);
    put(hwnd, n.right + 60, n.top);
    let mut held = (None, None);
    hold(hwnd, title_of(id), HTCAPTION, &[(-10, 0); 4], 25.0, Some(VK_CONTROL), &mut || held = outline_now(&fly));
    pump(400);
    let ctrl_left = seen().left;
    put(hwnd, n.right + 60, n.top);
    let mut alt_held = (None, None);
    hold(hwnd, title_of(id), HTCAPTION, &[(-10, 0); 4], 25.0, Some(VK_MENU), &mut || alt_held = outline_now(&fly));
    pump(400);
    println!("3. Ctrl the key: with Ctrl outline {:?} and {} px off; with Alt outline {:?} and {} px off", held.0, ctrl_left - n.right, alt_held.0, seen().left - n.right);
    assert_eq!((held.0, ctrl_left), (None, n.right + 20), "Ctrl stops it");
    assert!(alt_held.0.is_some() && seen().left == n.right, "Alt doesn't");
    fly.update(super::settings());
    pump(200);

    // 4. The neighbour's right side hidden under another window: it doesn't count.
    let cover = Own::titled("Project Night Sky fly cover", n.right - 50, n.top - 50, 100, n.height() + 100);
    pump(300);
    let c = wm::visible(cover.id()).unwrap();
    put(hwnd, n.right + 60, n.top + 20);
    let mut held = (None, None);
    hold(hwnd, title_of(id), HTCAPTION, &[(-10, 0); 4], 25.0, None, &mut || held = outline_now(&fly));
    pump(400);
    println!("4. under a cover {c:?}: outline {:?}, {} px off the hidden side", held.0, seen().left - n.right);
    assert_eq!(held.0, None, "no outline: the side it's near is hidden");
    assert_eq!(seen().left, n.right + 20, "not snapped to a hidden side");
    drop(cover);
    pump(300);

    // 5. Sized: its right side dragged to 15 px from the neighbour's left:
    // the outline is the window that wide, and it's sized so.
    put(hwnd, work.left + 300, n.top);
    let s = seen();
    let grab = (s.right + 2, s.top + s.height() / 2);
    let pull = n.left - 15 - s.right;
    let expected = Rect::new(s.left, s.top, n.left, s.bottom);
    let mut held = (None, None);
    hold(hwnd, grab, HTRIGHT, &[(pull / 4, 0), (pull / 4, 0), (pull / 4, 0), (pull - 3 * (pull / 4), 0)], 30.0, None, &mut || held = outline_now(&fly));
    pump(400);
    println!("5. sized: outline {:?} for {expected:?}; now {:?}; {}", held.0, seen(), snaps());
    assert_eq!(held.0, Some(expected));
    assert_eq!(seen(), expected, "sized to the neighbour's side");
    assert_eq!(snaps()["kind"], "resize");

    drop(neighbour);
    super::shifts::close(hwnd, host);
    super::super::TOOLS_FLY.store(false, Ordering::Release);
}

/// [C] Live: Windows' own snapping always wins, on a window it snaps (not
/// a tool window): no outline and nothing of Project Night Sky's on the release.
#[test]
#[ignore = "live: drags a window of its own by real input on the main screen"]
fn windows_own_snapping_wins_over_the_outline() {
    use windows::Win32::UI::WindowsAndMessaging::HTCAPTION;
    if !clean("island::fly::tests::arranging::windows_own_snapping_wins_over_the_outline") {
        return;
    }
    aware();
    let (monitor, work) = screen();
    let (fly, _) = fly_ready();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    let scale = wm::scale_of(id);
    let seen = || wm::visible(id).unwrap();
    let snaps = || fly.status_json()["last_snap"].clone();

    // 6. The pointer on the screen's left edge, where the window's left
    // side is also near the free area's edge.
    let before = snaps();
    put(hwnd, work.left + 400, work.top + 300);
    let (gx, gy) = title_of(id);
    let to_edge = monitor.left - 20 - gx;
    let mut held = (None, None);
    hold(hwnd, (gx, gy), HTCAPTION, &[(to_edge / 4, 0), (to_edge / 4, 0), (to_edge / 4, 0), (to_edge - 3 * (to_edge / 4), 0)], 30.0, None, &mut || {
        pump(400);
        held = outline_now(&fly);
    });
    pump(600);
    println!("6. at the screen's edge: outline {:?}; the window now {:?}; last snap {}", held.0, seen(), snaps());
    assert_eq!(held.0, None, "Windows' edge: no outline");
    assert_eq!(snaps(), before, "nothing of Project Night Sky's on the release");
    super::more::restore(hwnd);

    // 7. Windows' Snap bar (in a check of its own process: after the tool
    // window drags of the check before, Windows kept it from coming down).
    snap_bar_check(&fly, hwnd, monitor, work, scale);
    super::shifts::close(hwnd, host);
}

/// Drags the check's target up to Windows' Snap bar and holds it there
/// until the bar comes down: no outline shows.
fn snap_bar_check(fly: &super::super::Fly, hwnd: HWND, monitor: Rect, work: Rect, scale: f32) {
    use windows::Win32::UI::WindowsAndMessaging::HTCAPTION;
    let id = hwnd.0 as isize;
    let seen = || wm::visible(id).unwrap();
    // The title bar dragged up near the bar's hint at the top middle, and
    // held there until the bar comes down.
    put(hwnd, work.left + 1000, work.top + 400);
    let (gx, gy) = title_of(id);
    let top = (monitor.left + monitor.right) / 2;
    let up = monitor.top + (10.0 * scale) as i32 - gy;
    let across = top - gx;
    let (mut held, mut bar, mut came) = ((None, None), None, 0);
    hold(hwnd, (gx, gy), HTCAPTION, &[(across / 3, up / 3), (across / 3, up / 3), (across - 2 * (across / 3), up - 2 * (up / 3))], 40.0, None, &mut || {
        let since = Instant::now();
        while bar.is_none() && since.elapsed().as_millis() < 2500 {
            pump(50);
            bar = bar_down();
        }
        came = since.elapsed().as_millis();
        pump(150);
        held = outline_now(fly);
        // Away from the bar before letting go: nothing is picked on it.
        send(&[pointer_to(gx + across, gy + up + (300.0 * scale) as i32)]);
        pump(500);
    });
    pump(500);
    println!("7. at the top middle: the Snap bar came down at {bar:?} after {came} ms, the outline {:?}; the window now {:?}", held.0, seen());
    assert!(bar.is_some(), "the Snap bar came down");
    assert_eq!(held.0, None, "Windows' Snap bar: no outline");
    super::more::restore(hwnd);
}
