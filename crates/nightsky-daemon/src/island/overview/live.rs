//! All windows at once on the real screen, over opaque windows of the test's
//! own: nothing of the user's is listed, shown, moved or clicked. The island's
//! real thread draws it; keys and clicks are posted to its own windows, never
//! sent as input. Won't start unless nobody has been at the PC for 5 minutes.
//!
//! Hold the screen lock, then
//! `OVER_LIVE=<a folder> OVER_THEME=graphite cargo test -p nightsky-daemon --release -- --ignored live_all_windows_at_once --nocapture --test-threads=1`.
//! Pictures go to the folder with `OVER_SHOTS=1`; without, only timings.

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::super::gfx::counter_now;
use super::super::overlay::STAGE_FRAMES;
use super::super::{Island, Show};
use super::super::strips::{Frame, Mark};
use super::*;
use crate::island::switcher::SwitchShow;

/// When it came up: it goes at once if somebody comes back.
static UP: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        if UP.get().is_some_and(|up| idle() + Duration::from_secs(1) < up.elapsed()) {
            println!("somebody is back: stopped");
            // Its windows go with it.
            std::process::exit(0);
        }
        let mut msg = MSG::default();
        // SAFETY: the usual message pump, on this thread.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if Instant::now() >= end {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn idle() -> Duration {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: fills a local of the size it's told.
    unsafe {
        let _ = GetLastInputInfo(&mut l);
        Duration::from_millis(GetTickCount().wrapping_sub(l.dwTime).into())
    }
}

unsafe extern "system" fn plain(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: default handling for the test's own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn window_of(class: &str, colour: u32, title: &str, style: WINDOW_STYLE, (x, y, w, h): (i32, i32, i32, i32)) -> HWND {
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;
    let class = HSTRING::from(class);
    // SAFETY: a window of the test's own, in one plain colour.
    unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: PCWSTR(class.as_ptr()), hbrBackground: CreateSolidBrush(COLORREF(colour)), ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, &class, &HSTRING::from(title), style, x, y, w, h, None, None, None, None).unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        hwnd
    }
}

/// The screen as it is, `(w, h)`, which the test's windows cover, at half its size.
fn shot((w, h): (i32, i32)) -> Vec<u8> {
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HALFTONE, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt};
    let (ow, oh) = (w / 2, h / 2);
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    // SAFETY: a copy of the test's own windows into a bitmap of our own.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, ow, oh);
        let old = SelectObject(dc, bitmap.into());
        SetStretchBltMode(dc, HALFTONE);
        let _ = StretchBlt(dc, 0, 0, ow, oh, Some(screen), 0, 0, w, h, SRCCOPY);
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: ow, biHeight: -oh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        GetDIBits(dc, bitmap, 0, oh as u32, Some(out.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
    out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    out
}

fn ours(class: PCWSTR) -> HWND {
    let mut at = None;
    // SAFETY: looks windows up by class, and keeps the one of this process.
    unsafe {
        while let Ok(h) = FindWindowExW(None, at, class, None) {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == std::process::id() {
                return h;
            }
            at = Some(h);
        }
    }
    panic!("no window of our own of that class");
}

#[test]
#[ignore = "live: covers the main screen with windows of its own for about 15 seconds and takes the keyboard meanwhile, with nobody at the PC"]
fn live_all_windows_at_once() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    let Some(dir) = std::env::var_os("OVER_LIVE").map(std::path::PathBuf::from) else { return };
    if idle() < Duration::from_secs(300) {
        println!("somebody is at the PC: not now");
        return;
    }
    // SAFETY: COM for the pictures, on this test's thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let shots = std::env::var_os("OVER_SHOTS").is_some();
    let id = std::env::var("OVER_THEME").unwrap_or_else(|_| "graphite".into());
    let light = std::env::var_os("OVER_LIGHT").is_some();
    let many: usize = std::env::var("OVER_MANY").ok().and_then(|n| n.parse().ok()).unwrap_or(30);
    // SAFETY: as the app's main does, before any window.
    let (front, sw, sh) = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        (GetForegroundWindow(), GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    if super::super::place::screen_place(1.0).x != 0 {
        println!("the window in front is on another screen: not now");
        return;
    }
    let _ = UP.set(Instant::now());
    let see = (sw, sh);
    let cover = window_of("over-live-cover", 0x3A2A20, "Cover", WS_POPUP, (0, 0, sw, sh));
    let colours = [0x7A4A2A, 0x2F6B45, 0x35358A, 0x8A7030, 0x5A3A70, 0x3A6A8A];
    let made: Vec<HWND> = (0..many)
        .map(|i| {
            let k = i as i32;
            let (w, h) = ([1200, 900, 700][i % 3], [800, 620, 900][(i * 2) % 3]);
            window_of(&format!("over-live-{}", i % 6), colours[i % 6], &format!("Test window {}", i + 1), WS_OVERLAPPEDWINDOW, (40 + (k * 211) % (sw - 1300).max(1), 40 + (k * 97) % (sh - 1000).max(1), w, h))
        })
        .collect();
    pump(700);
    let told = made.iter().filter(|h| {
        // SAFETY: a live picture of a window of ours, in another of ours, let go at once.
        unsafe {
            let id = DwmRegisterThumbnail(cover, **h).unwrap();
            let s = DwmQueryThumbnailSourceSize(id).unwrap();
            let _ = DwmUnregisterThumbnail(id);
            nightsky_win::window::picture_size(h.0 as isize) == Some((s.cx, s.cy))
        }
    });
    println!("pictures as big as was worked out: {} of {many}", told.count());
    // One is minimized, and shown as it was before that.
    // SAFETY: a window of the test's own.
    let _ = unsafe { ShowWindow(made[2], SW_SHOWMINNOACTIVE) };
    pump(300);
    let mut items: Vec<SwitchItem> = made
        .iter()
        .rev()
        .enumerate()
        .map(|(i, h)| SwitchItem { hwnd: h.0 as isize, title: format!("Test window {}", many - i), app: "Test".into(), icon: String::new(), at: nightsky_win::window::frame(h.0 as isize), minimized: false, above_us: true })
        .collect();
    if let Some((r, _)) = nightsky_win::window_motion::minimized_place(made[2].0 as isize) {
        println!("the minimized one: Windows says {:?}, it was at {r:?}", items[many - 3].at);
        (items[many - 3].at, items[many - 3].minimized) = ((r.left, r.top, r.right, r.bottom), true);
    }
    let mini = |i: &SwitchItem| Mini { hwnd: i.hwnd, at: i.at, minimized: i.minimized };
    let mut desks = vec![OverDesk { id: 1, name: "Desktop 1".into(), windows: items.iter().rev().map(mini).collect() }, OverDesk { id: 2, name: "Work".into(), windows: items[many - 2..].iter().map(mini).collect() }, OverDesk { id: 3, name: "Desktop 3".into(), windows: vec![] }];
    let card = {
        crate::vram::card(&super::super::gfx::card_for_checks())
    };
    let mode = if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark };
    let config = nightsky_engine::Config::parse("[island]\ndashboard = false\nshelf = false\n").unwrap();
    let options = super::super::Options { looks: super::super::looks::Looks::alike(std::sync::Arc::new(super::super::gfx::in_our_fonts(nightsky_theme::resolve_for(&id, &[], mode).0))), dashboard: false, shelf: false, calm: false, ..crate::app::island_options(&config) };
    let island = Island::start(options);
    let (tx, rx) = channel();
    island.on_overview(move |said| {
        let _ = tx.send(said);
    });
    pump(700);
    let state = |items: &[SwitchItem], desks: &[OverDesk], text: &str| OverState { items: items.to_vec(), spot: Spot::Window(1.min(items.len().saturating_sub(1))), text: text.into(), desks: desks.to_vec(), current: 0, moves: true, note: None };
    let show = |s: OverState| island.show(Show::Switcher(SwitchShow::Overview(Box::new(s))));
    let tell = |what: &str, asked: f64| {
        let frames = std::mem::take(&mut *STAGE_FRAMES.lock().unwrap());
        if frames.len() < 3 {
            return println!("{what:<9} {} frames", frames.len());
        }
        let mut gaps: Vec<f64> = frames.windows(2).map(|w| (w[1][0] - w[0][0]) * 1000.0).filter(|g| *g < 200.0).collect();
        let mut draws: Vec<f64> = frames.iter().map(|f| (f[3] - f[0]) * 1000.0).collect();
        gaps.sort_by(f64::total_cmp);
        draws.sort_by(f64::total_cmp);
        let at = |v: &[f64], q: f64| v[((v.len() - 1) as f64 * q) as usize];
        println!("{what:<9} first frame drawn {:5.1} ms after; {:3} frames; from one to the next: middle {:4.1}, 95% {:4.1}, longest {:4.1} ms; drawing: middle {:4.1}, 95% {:4.1}, longest {:4.1} ms", (frames[0][3] - asked) * 1000.0, frames.len(), at(&gaps, 0.5), at(&gaps, 0.95), at(&gaps, 1.0), at(&draws, 0.5), at(&draws, 0.95), at(&draws, 1.0));
        let parts = |f: &[f64; 4]| format!("{:.0}+{:.0}+{:.0}", (f[1] - f[0]) * 1000.0, (f[2] - f[1]) * 1000.0, (f[3] - f[2]) * 1000.0);
        println!("          begun {:.1} ms after; pictures+drawing+handing over: {}", (frames[0][0] - asked) * 1000.0, frames.iter().take(9).map(parts).collect::<Vec<_>>().join(" "));
    };
    let save = |what: &str, frames: Vec<Frame>, ms: f32| super::super::strips::save(&dir, &format!("live-{id}-{what}.png"), &frames, (sw as u32 / 2, sh as u32 / 2), 3.min(frames.len() as u32), ms, 1, [0; 3]);
    let film = |what: &str, ms: u64| {
        if !shots {
            return pump(ms);
        }
        let from = Instant::now();
        let mut frames = Vec::new();
        while from.elapsed() < Duration::from_millis(ms) {
            let ms = from.elapsed().as_secs_f32() * 1000.0;
            if frames.len() < 12 {
                frames.push(Frame { pixels: shot(see), ms, mark: Mark::Moving });
            }
            pump(2);
        }
        save(what, frames, ms as f32);
    };
    let memory = |what: &str| println!("memory, {what}: graphics card {:.0} MB, this process {:.0} MB", crate::vram::used(&card), crate::vram::private());
    println!("{sw}x{sh}, {many} windows, {id}");
    memory("before");
    if !shots {
        pump(9000);
        memory("9 s on, nothing shown yet");
    }
    if shots {
        save("0-before", vec![Frame { pixels: shot(see), ms: 1.0, mark: Mark::Still }], 1.0);
    }
    for round in 0..if shots { 1 } else { 3 } {
        STAGE_FRAMES.lock().unwrap().clear();
        let asked = counter_now();
        show(state(&items, &desks, ""));
        film("1-open", 700);
        tell("opening", asked);
        if round == 0 {
            memory("open");
        }
        while rx.try_recv().is_ok() {}
        // Carried onto the empty desktop, by clicks posted to our own window.
        let previews = ours(w!("NightSky-previews"));
        let key = ours(w!("NightSky-overview-keys"));
        let (scale, from, to) = {
            let p = {
                let p = super::super::place::screen_place(1.0);
                (p.w, p.h, p.scale)
            };
            let (vw, vh) = (p.0 as f32 / p.2, p.1 as f32 / p.2);
            let mut o = Overview::new();
            o.show(state(&items, &desks, ""));
            o.lay(vw, vh, p.2, (0, 0));
            (p.2, centre(o.tiles[3].edges.target()), centre(o.cards[2].edges.target()))
        };
        let post = |hwnd: HWND, msg: u32, w: usize, l: isize| {
            // SAFETY: a message to a window of this process.
            let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(w), LPARAM(l)) };
        };
        let at = |p: (f32, f32)| (((p.1 * scale) as isize) << 16) | (p.0 * scale) as isize & 0xFFFF;
        let mut old = windows::Win32::Foundation::POINT::default();
        // SAFETY: the pointer is put back where it was.
        unsafe {
            let _ = GetCursorPos(&mut old);
            let _ = SetCursorPos((from.0 * scale) as i32, (from.1 * scale) as i32);
        }
        pump(60);
        post(previews, WM_LBUTTONDOWN, 1, at(from));
        let asked = counter_now();
        let mut drag = Vec::new();
        for k in 1..=30 {
            let k = k as f32 / 30.0;
            let p = (from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k);
            // SAFETY: over our own windows, which cover the screen.
            let _ = unsafe { SetCursorPos((p.0 * scale) as i32, (p.1 * scale) as i32) };
            post(previews, WM_MOUSEMOVE, 1, at(p));
            if shots && (k * 30.0) as i32 % 5 == 0 {
                drag.push(Frame { pixels: shot(see), ms: k, mark: Mark::Moving });
            }
            pump(12);
        }
        pump(150);
        tell("dragging", asked);
        if shots {
            save("2-drag", drag, 1.0);
        }
        post(previews, WM_LBUTTONUP, 0, at(to));
        let asked = counter_now();
        let mut dropped = None;
        for _ in 0..50 {
            pump(4);
            if let Some(OverSaid::Drop { hwnd, to }) = rx.try_iter().find(|s| matches!(s, OverSaid::Drop { .. })) {
                dropped = Some((hwnd, to));
                break;
            }
        }
        println!("dropped: {}", dropped == Some((items[3].hwnd, DropTo::Desk(3))));
        let (was_items, was_desks) = (items.clone(), desks.clone());
        let moved = items.remove(3);
        desks[0].windows.retain(|w| w.hwnd != moved.hwnd);
        desks[2].windows.push(mini(&moved));
        show(state(&items, &desks, ""));
        film("3-drop", 500);
        tell("dropping", asked);
        // SAFETY: back where it was.
        let _ = unsafe { SetCursorPos(old.x, old.y) };
        // Typed, as the key window hears it.
        // SAFETY: a plain query.
        println!("it has the keyboard: {}", unsafe { GetForegroundWindow() } == key);
        post(key, WM_CHAR, '2' as usize, 0);
        let asked = counter_now();
        pump(20);
        println!("typed: {}", rx.try_iter().any(|s| s == OverSaid::Typed('2')));
        let few: Vec<SwitchItem> = items.iter().filter(|i| i.title.contains('2')).cloned().collect();
        show(state(&few, &desks, "2"));
        film("4-type", 500);
        tell("typing", asked);
        post(key, WM_KEYDOWN, 0x1B, 0);
        pump(20);
        println!("escape: {}", rx.try_iter().any(|s| matches!(s, OverSaid::Key { vk: 0x1B, .. })));
        (items, desks) = (was_items, was_desks);
        show(state(&items, &desks, ""));
        pump(400);
        STAGE_FRAMES.lock().unwrap().clear();
        let asked = counter_now();
        island.show(Show::Switcher(SwitchShow::Close { picked: false }));
        film("5-close", 300);
        tell("closing", asked);
        if shots {
            save("6-after", vec![Frame { pixels: shot(see), ms: 1.0, mark: Mark::Still }], 1.0);
        }
    }
    pump(2500);
    memory("2.5 s after closing");
    let before = STAGE_FRAMES.lock().unwrap().len();
    pump(1000);
    println!("frames in a second at rest: {}", STAGE_FRAMES.lock().unwrap().len() - before);
    if !shots {
        pump(20_000);
        memory("24 s after closing");
        STAGE_FRAMES.lock().unwrap().clear();
        let asked = counter_now();
        show(state(&items, &desks, ""));
        pump(700);
        tell("cold", asked);
        island.show(Show::Switcher(SwitchShow::Close { picked: false }));
        pump(400);
    }
    // SAFETY: our own windows, and the keyboard back to where it was.
    unsafe {
        for h in made.into_iter().chain([cover]) {
            let _ = DestroyWindow(h);
        }
        if GetForegroundWindow() != front {
            let _ = SetForegroundWindow(front);
        }
    }
    pump(100);
}

/// What a first frame costs with 30 windows, on windows that are never shown:
/// `cargo test -p nightsky-daemon --release -- --ignored what_a_cold_open_costs --nocapture`.
#[test]
#[ignore = "timings, for a person to read; its windows are never shown"]
fn what_a_cold_open_costs() {
    use super::super::gfx::Offscreen;
    let ms = |from: f64| (counter_now() - from) * 1000.0;
    let hidden = |title: &str| {
        let class = HSTRING::from("over-cost");
        // SAFETY: a window of the test's own, never shown.
        unsafe {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() });
            CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, &class, &HSTRING::from(title), WS_OVERLAPPEDWINDOW, 0, 0, 900, 600, None, None, None, None).unwrap()
        }
    };
    let target = hidden("target");
    let made: Vec<HWND> = (0..30).map(|i| hidden(&format!("Test window {}", i + 1))).collect();
    let items: Vec<SwitchItem> = made.iter().enumerate().map(|(i, h)| SwitchItem { hwnd: h.0 as isize, title: format!("Test window {}", i + 1), app: "Test".into(), icon: String::new(), at: (40 + i as i32 * 30, 40 + i as i32 * 20, 940 + i as i32 * 30, 640 + i as i32 * 20), minimized: false, above_us: false }).collect();
    let desks = vec![OverDesk { id: 1, name: "Desktop 1".into(), windows: items.iter().map(|i| Mini { hwnd: i.hwnd, at: i.at, minimized: false }).collect() }, OverDesk { id: 2, name: "Work".into(), windows: vec![] }];
    let theme = std::sync::Arc::new(super::super::gfx::in_our_fonts(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0));
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    for round in 0..3 {
        let t = counter_now();
        let mut stage = Offscreen::for_motion(2560, 1600, 1.5).unwrap();
        stage.set_theme(theme.clone());
        println!("round {round}: a renderer {:.1} ms", ms(t));
        let mut o = Overview::new();
        o.show(OverState { items: items.clone(), spot: Spot::Window(1), text: String::new(), desks: desks.clone(), current: 0, moves: true, note: None });
        for frame in 0..14 {
            let t = counter_now();
            o.lay(2560.0 / 1.5, 1600.0 / 1.5, 1.5, (0, 0));
            let lay = ms(t);
            let part = super::super::wallpick::backdrop::source_rect(o.screen, wallpaper_origin());
            let t = counter_now();
            o.place_wall(target, part);
            let wall = ms(t);
            let t = counter_now();
            o.place_tiles(target, 1.5);
            let tiles = ms(t);
            let t = counter_now();
            o.place_minis(target, 1.5, part);
            let minis = ms(t);
            let t = counter_now();
            let mut draw = 0.0;
            stage
                .finish(|g| {
                    g.begin();
                    o.draw(&Draw { g, p: &theme, base: windows_numerics::Matrix3x2::identity() }, 1.5, (0, 0), &mut |_, _| None);
                    draw = ms(t);
                })
                .unwrap();
            println!("  frame {frame}: laid out {lay:.1}, wallpaper {wall:.2}, windows {tiles:.1}, desktops {minis:.1}, drawn {draw:.1}, finished {:.1} ms", ms(t));
            o.step(0.0167);
        }
        let t = counter_now();
        drop(o);
        println!("  let go {:.1} ms", ms(t));
    }
    // SAFETY: the test's own windows.
    unsafe {
        made.into_iter().chain([target]).for_each(|h| drop(DestroyWindow(h)));
    }
}
