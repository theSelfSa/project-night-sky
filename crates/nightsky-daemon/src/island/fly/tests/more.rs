//! Live checks: snapping to either side (Win+Right and drags), Snap Layouts, a
//! real UWP app's frame by the see-through route, and the Swell, Shatter and TV
//! off on live windows. Only the checks' own windows, and a Calculator the
//! check starts itself.

use std::sync::atomic::Ordering;
use std::time::Instant;

use nightsky_win::hide;
use nightsky_win::window_motion::{self as wm, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, PostMessageW, SC_RESTORE, WM_CLOSE, WM_SYSCOMMAND};

use super::shifts::{close, fly_shifting, says, shifts, watch, win_and};
use super::{DockShow, Own, Recorder, aware, clean, drag, front, iconic, overlay_now, pump, screen, settings, spawn_target, target_in_front, until};

/// Puts the check's own target back as it was, and waits for its morph.
pub(super) fn restore(hwnd: HWND) {
    // SAFETY: a message to the check's own target window.
    unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0)) }.unwrap();
    pump(900);
}

/// [B review 1] Live: Win+Right, and the title bar dragged to the left and
/// the right side of the screen, each morph the window into that half.
#[test]
#[ignore = "live: Win+Right and drags to the sides on a window of its own"]
fn a_window_morphs_as_it_snaps_to_either_side() {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT;
    if !clean("island::fly::tests::more::a_window_morphs_as_it_snaps_to_either_side") {
        return;
    }
    aware();
    let (monitor, work) = screen();
    let fly = fly_shifting();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    let id = hwnd.0 as isize;
    target_in_front(hwnd);
    pump(300);
    let half = (work.right - work.left) / 2;
    let run = |name: &str, act: &dyn Fn()| {
        let (rec, t0) = (Recorder::ready(), Instant::now());
        let n = shifts(&fly);
        act();
        let s = watch(&fly, hwnd, t0, n, &format!("morph-b2-{name}"), rec);
        says(&s, "morph", "snap", None);
        println!("{name}: picture from before: {}, ends at {:?} (free area {work:?})", s.done["picture"], s.end);
        s
    };

    let s = run("win-right", &|| win_and(hwnd, &[VK_RIGHT]));
    let end = s.end.unwrap();
    assert!((end.left - (work.left + half)).abs() <= 8 && (end.right - work.right).abs() <= 8, "the right half: {end:?}");
    pump(300);
    restore(hwnd);

    // The title bar to the left edge of the screen, held there, let go.
    let to_side = |right: bool| {
        let seen = wm::visible(id).unwrap();
        let x = seen.left + (120.0 * wm::scale_of(id)) as i32;
        let dx = if right { monitor.right + 20 - x } else { monitor.left - 20 - x };
        let step = dx / 4;
        drag(hwnd, &[(step, 0), (step, 0), (step, 0), (dx - 3 * step, 0)], 30.0, 600.0, false);
    };
    let s = run("drag-to-left", &|| to_side(false));
    let end = s.end.unwrap();
    assert!((end.left - work.left).abs() <= 8 && (end.right - (work.left + half)).abs() <= 8, "the left half: {end:?}");
    pump(300);
    restore(hwnd);
    let s = run("drag-to-right", &|| to_side(true));
    let end = s.end.unwrap();
    assert!((end.left - (work.left + half)).abs() <= 8 && (end.right - work.right).abs() <= 8, "the right half: {end:?}");
    pump(300);
    restore(hwnd);
    close(hwnd, host);
}

/// The visible top-level windows now.
pub(super) fn shown_windows() -> Vec<isize> {
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible};
    unsafe extern "system" fn each(hwnd: HWND, all: LPARAM) -> windows::core::BOOL {
        // SAFETY: the Vec handed in below, alive for the call.
        let all = unsafe { &mut *(all.0 as *mut Vec<isize>) };
        // SAFETY: a plain query.
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            all.push(hwnd.0 as isize);
        }
        true.into()
    }
    let mut all: Vec<isize> = Vec::new();
    // SAFETY: the callback writes only into `all`.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all
}

/// [B review 2] Live: the pointer rests on the check's own window's
/// maximize button, Windows' Snap Layouts flyout opens, and a zone of it is
/// picked (through UI Automation, no click): the window morphs into it.
/// Only the window's own zone is picked; the other windows Snap Assist then
/// offers are left alone.
#[test]
#[ignore = "live: hovers a window of its own and picks a Snap Layouts zone for it"]
fn a_window_morphs_as_snap_layouts_places_it() {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, TreeScope_Descendants, UIA_InvokePatternId};
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, SetCursorPos, WindowFromPoint};
    if !clean("island::fly::tests::more::a_window_morphs_as_snap_layouts_places_it") {
        return;
    }
    aware();
    let (_, work) = screen();
    let fly = fly_shifting();
    let (host, hwnd) = spawn_target(work.right - 1400, work.bottom - 820, false);
    target_in_front(hwnd);
    pump(300);
    let before = shown_windows();
    let (x, y) = super::shifts::max_button(hwnd);
    let mut was = POINT::default();
    // SAFETY: reads the pointer.
    unsafe { GetCursorPos(&mut was) }.unwrap();
    // SAFETY: a plain query.
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert!(under == hwnd && front() == hwnd, "the target in front and under the point: nothing done");
    // The pointer moved onto the check's own window's maximize button as a
    // person's is (a jump with SetCursorPos isn't a hover), and rests there.
    for k in (0..6).rev() {
        super::send(&[super::pointer_to(x - 6 * k, y + 2 * k)]);
        pump(25);
    }
    // Snap Layouts opens after the pointer rests a moment, under the button.
    let below = POINT { x, y: y + (60.0 * wm::scale_of(hwnd.0 as isize)) as i32 };
    let flyout = until(3000, || {
        pump(50);
        // SAFETY: a plain query.
        let there = unsafe { GetAncestor(WindowFromPoint(below), GA_ROOT) }.0 as isize;
        shown_windows().into_iter().find(|w| !before.contains(w) && *w != hwnd.0 as isize).or((there != hwnd.0 as isize && there != 0).then_some(there))
    });
    let Some((flyout, open_ms)) = flyout else {
        // SAFETY: the pointer back.
        let _ = unsafe { SetCursorPos(was.x, was.y) };
        close(hwnd, host);
        panic!("no Snap Layouts flyout opened");
    };
    println!("flyout {flyout:#x} ({}) at {:?} after {open_ms:.0} ms", nightsky_win::focus::class(flyout), wm::outer(flyout));
    pump(400);
    // SAFETY: COM on this thread for UI Automation; reads Windows' flyout.
    let zone = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let root = uia.ElementFromHandle(HWND(flyout as *mut _)).unwrap();
        let all = root.FindAll(TreeScope_Descendants, &uia.CreateTrueCondition().unwrap()).unwrap();
        let mut zones = Vec::new();
        for i in 0..all.Length().unwrap_or(0) {
            let Ok(e) = all.GetElement(i) else { continue };
            let name = e.CurrentName().map(|b| b.to_string()).unwrap_or_default();
            let class = e.CurrentClassName().map(|b| b.to_string()).unwrap_or_default();
            let r = e.CurrentBoundingRectangle().unwrap_or_default();
            let invoke = e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).ok();
            // A suggested layout names the other windows it would place too: not printed, never picked.
            if name.contains(" layout,") {
                continue;
            }
            println!("  {i}: '{name}' {class} ({},{} {}x{}) {}", r.left, r.top, r.right - r.left, r.bottom - r.top, if invoke.is_some() { "invokable" } else { "" });
            if let Some(invoke) = invoke {
                zones.push((name, r, invoke));
            }
        }
        zones
    };
    // A zone only for this window: the left two thirds.
    let picked = zones_pick(&zone);
    let Some(k) = picked else {
        // SAFETY: the pointer back.
        let _ = unsafe { SetCursorPos(was.x, was.y) };
        close(hwnd, host);
        panic!("no zone to pick");
    };
    let (rec, t0) = (Recorder::ready(), Instant::now());
    let n = shifts(&fly);
    println!("picking '{}'", zone[k].0);
    // SAFETY: invokes the flyout's zone button for the check's own window.
    unsafe { zone[k].2.Invoke() }.unwrap();
    // SAFETY: the pointer back.
    let _ = unsafe { SetCursorPos(was.x, was.y) };
    let s = watch(&fly, hwnd, t0, n, "morph-b2-snap-layouts", rec);
    says(&s, "morph", "snap", None);
    println!("Snap Layouts: picture from before: {}, ends at {:?} (free area {work:?})", s.done["picture"], s.end);
    let end = s.end.unwrap();
    assert!((end.left - work.left).abs() <= 8 && (end.width() - work.width() * 2 / 3).abs() <= 16, "in the left two thirds: {end:?}");
    pump(300);
    target_in_front(hwnd);
    restore(hwnd);
    close(hwnd, host);
}

/// The zone to pick: the left two thirds, a zone of one window alone.
fn zones_pick<T>(zones: &[(String, windows::Win32::Foundation::RECT, T)]) -> Option<usize> {
    zones.iter().position(|(n, _, _)| n.starts_with("Left two thirds"))
}

/// [B review 3] Live: a Calculator the check starts itself (none running
/// before) maximizes and comes back by Project Night Sky, morphing, its frame hidden
/// by the see-through route; then it's closed.
#[test]
#[ignore = "live: starts a Calculator of its own, maximizes, restores and closes it"]
fn a_uwp_frame_morphs_by_the_see_through_route() {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    if !clean("island::fly::tests::more::a_uwp_frame_morphs_by_the_see_through_route") {
        return;
    }
    aware();
    let running = std::process::Command::new("tasklist").args(["/FI", "IMAGENAME eq CalculatorApp.exe", "/NH"]).output().unwrap();
    assert!(!String::from_utf8_lossy(&running.stdout).contains("CalculatorApp.exe"), "a Calculator is running already: left alone, nothing done");
    let title = |h: isize| {
        let mut t = [0u16; 128];
        // SAFETY: a plain query into a local buffer.
        let n = unsafe { GetWindowTextW(HWND(h as *mut _), &mut t) } as usize;
        String::from_utf16_lossy(&t[..n])
    };
    let before = shown_windows();
    std::process::Command::new("calc.exe").spawn().unwrap();
    let (frame, _) = until(8000, || {
        pump(50);
        shown_windows().into_iter().find(|w| !before.contains(w) && nightsky_win::focus::class(*w) == "ApplicationFrameWindow" && title(*w) == "Calculator")
    })
    .expect("the Calculator's frame");
    pump(1200);
    let hwnd = HWND(frame as *mut _);
    super::super::ONLY_PROCESS.store(wm::process_of(frame), Ordering::Release);
    super::super::ONLY_WINDOW.store(frame, Ordering::Release);
    println!("Calculator frame {frame:#x} at {:?}, a UWP frame: {}", wm::visible(frame), hide::is_frame(frame));
    assert!(hide::is_frame(frame));
    let fly = fly_shifting();
    let normal = wm::visible(frame).unwrap();
    for (name, zoomed) in [("uwp-maximize", true), ("uwp-restore", false)] {
        let (rec, t0) = (Recorder::ready(), Instant::now());
        let n = shifts(&fly);
        assert!(nightsky_win::window::toggle_maximize(frame), "asked");
        // The route seen as it goes: layered (see-through) or cloaked.
        let (overlay, _) = until(1500, overlay_now).expect("an overlay");
        rec.watch(overlay, t0);
        let (mut layered, mut cloaked) = (false, false);
        until(2000, || {
            // SAFETY: a plain query of the Calculator's frame.
            layered |= unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & 0x80000 != 0;
            cloaked |= hide::cloaked(frame);
            (shifts(&fly) > n && overlay_now().is_none()).then_some(())
        })
        .expect("the morph done");
        let frames = rec.save(&format!("morph-b2-{name}.png"));
        let done = fly.status_json()["last_shift"].clone();
        // SAFETY: the same.
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        println!("{name}: {done}; see-through seen {layered}, cloaked seen {cloaked}; layered after: {}; {frames} frames; ends at {:?}", ex & 0x80000 != 0, wm::visible(frame));
        assert_eq!(done["kind"], "morph");
        assert_eq!(done["picture"], true, "a UWP frame morphs only from its picture");
        assert!(layered && !cloaked, "hidden by the see-through route");
        assert_eq!(ex & 0x80000, 0, "its own extended style back");
        assert_eq!(wm::zoomed(frame), zoomed);
        pump(500);
    }
    assert_eq!(wm::visible(frame), Some(normal), "back where it was");
    // SAFETY: closes the Calculator the check started.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    until(5000, || (!super::alive(hwnd)).then_some(())).expect("the Calculator closed");
    super::super::ONLY_WINDOW.store(0, Ordering::Release);
}

/// [B review 4] Live, on the check's own windows: Project Night Sky's minimize with
/// the Swell into a mark on the stage (and back out), and its close with
/// the Shatter and with the TV off.
#[test]
#[ignore = "live: windows of its own minimize and close on the main screen"]
fn the_swell_the_shatter_and_the_tv_play_on_live_windows() {
    use nightsky_engine::{CloseEffect, MinimizeEffect};
    if !clean("island::fly::tests::more::the_swell_the_shatter_and_the_tv_play_on_live_windows") {
        return;
    }
    aware();
    super::super::WINDHAWK_UNSEEN.store(true, Ordering::Release);
    let (_, work) = screen();
    let (x, y) = (work.right - 1400, work.bottom - 820);
    let stage = Own::stage(Rect::new(work.right - 760, work.bottom - 160, work.right - 40, work.bottom - 20));
    let mark = Rect::new(work.right - 420, work.bottom - 120, work.right - 364, work.bottom - 64);
    let (hits, heard) = std::sync::mpsc::channel();
    let base = super::super::Settings { minimize: MinimizeEffect::Swell, close: CloseEffect::Shatter, ..settings() };
    let fly = super::super::Fly::start_with(base.clone(), Box::new(move |show| {
        if let DockShow::Hit(key, screen) = show {
            let _ = hits.send((key, screen));
        }
    }));
    until(3000, || (fly.status_json()["ready"] == true).then_some(())).expect("the fly thread ready");
    let flight = || {
        let s = super::landed(&fly);
        println!("  {}", s["last_flight"]);
        s
    };

    // The Swell, into the mark and back out.
    let (host, hwnd) = spawn_target(x, y, false);
    let id = hwnd.0 as isize;
    let monitor = wm::screen_of(id).unwrap().0;
    super::super::docks::publish(vec![(monitor, super::super::docks::Placed { middle: mark, icons: vec![super::super::docks::Icon { key: "check".into(), windows: vec![id], at: mark }] })]);
    let rec = Recorder::ready();
    let asked = Instant::now();
    assert!(nightsky_win::window::minimize(id), "taken over");
    let (overlay, up_ms) = until(200, overlay_now).expect("an overlay");
    rec.watch(overlay, asked);
    until(2000, || heard.try_recv().ok()).expect("it lands in its icon");
    until(500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    let frames = rec.save("fly-b4-live-swell.png");
    println!("Swell minimize: overlay up {up_ms:.1} ms, {frames} frames");
    let s = flight();
    assert_eq!(s["last_flight"]["effect"], "swell");
    assert!(iconic(hwnd) && s["last_flight"]["off_px"].as_f64().is_some_and(|o| o <= 2.0));
    assert!(s["worst_own_frame_ms"].as_f64().unwrap_or(99.0) < 8.0);
    pump(300);
    let asked = Instant::now();
    assert!(nightsky_win::focus::bring_forward(id), "taken over");
    let (overlay, _) = until(300, overlay_now).expect("an overlay back");
    let rec = Recorder::of(overlay, asked);
    until(2000, || (overlay_now().is_none() && !iconic(hwnd)).then_some(())).expect("back");
    let frames = rec.save("fly-b4-live-swell-back.png");
    println!("Swell back: {frames} frames");
    assert_eq!(flight()["last_flight"]["effect"], "swell");
    close(hwnd, host);
    pump(300);

    // The Shatter and the TV off, each on a close by Project Night Sky.
    for (effect, name) in [(CloseEffect::Shatter, "shatter"), (CloseEffect::Tv, "tv"), (CloseEffect::Shatter, "shatter"), (CloseEffect::Tv, "tv")] {
        fly.update(super::super::Settings { close: effect, ..base.clone() });
        pump(200);
        let (host, hwnd) = spawn_target(x, y, false);
        let rec = Recorder::ready();
        let asked = Instant::now();
        assert!(nightsky_win::window::close(hwnd.0 as isize));
        until(1000, || (!super::alive(hwnd)).then_some(())).expect("the window goes");
        let (overlay, up_ms) = until(300, overlay_now).expect("its picture plays");
        rec.watch(overlay, asked);
        until(1500, || overlay_now().is_none().then_some(())).expect("the overlay goes");
        let frames = rec.save(&format!("fly-b4-live-{name}.png"));
        println!("{name} close: up {up_ms:.1} ms after it went, {frames} frames");
        let s = flight();
        assert_eq!(s["last_flight"]["effect"], name);
        assert!(s["worst_own_frame_ms"].as_f64().unwrap_or(99.0) < 8.0);
        assert_eq!(host.wait(), 0);
        pump(300);
    }
    drop(stage);
}
