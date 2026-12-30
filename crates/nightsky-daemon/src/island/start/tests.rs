use nightsky_theme::{Form, Motion};

use super::super::motion::{SLIDE, set_feel};
use super::place::{Rect, TUCK, sample_dock, sheet_box};
use super::*;

const FORMS: [Form; 4] = [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee];
/// The screens it's checked on, in DIPs, with their scales.
const SCREENS: [(f32, f32, f32); 9] = [
    (1366.0, 768.0, 1.0),
    (1536.0, 864.0, 1.25),
    (1920.0, 1080.0, 1.0),
    (1707.0, 960.0, 1.5),
    (2048.0, 1152.0, 1.25),
    (2560.0, 1440.0, 1.0),
    (3440.0, 1440.0, 1.0),
    (1080.0, 1920.0, 1.0),
    (960.0, 1707.0, 1.5),
];

/// Start open on a laptop's sheet with the sample view, in Calm or not,
/// without a window: for the Run tests.
fn open_for_a_run(calm: bool) -> Start {
    let mut theme = nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0;
    theme.start_style = nightsky_theme::StartStyle::Deck;
    set_feel(theme.motion, calm);
    let form = theme.island_form;
    let mut start = Start::new(Arc::new(theme));
    start.calm = calm;
    let s = Rect::new(0.0, 0.0, 2048.0, 1280.0);
    let b = sheet_box(s, 1.25, Some(sample_dock(s, form)), form);
    start.sheet = Some(b);
    start.view = View { lively: !calm, ..sample_view() };
    start.lay = start.style().layout(&b, &start.view);
    start.machine.open(calm);
    start
}

// Run, as timing: for the hit-stop's two frames no cue advances (a dial click's
// cues stand still), then they go on; a close asked for during the Run waits,
// and begins once the row has been thrown, 170 ms in (under 300); the impact
// shows for one frame after the hit-stop, the throw follows it (x = 24·u² over
// 95 ms) and the speed lines fade by 240. In Calm: one flash, the close at 50
// ms, nothing thrown.
#[test]
fn run_holds_its_cues_then_throws_and_closes_in_time() {
    use std::time::Duration;
    use style::deck::{RUN_IMPACT, RUN_LINES, RUN_TILE, THROW, run_looks};
    let centre = Spot { group: Group::Centre, at: 0 };
    // The cues' looks now, as Start places them.
    let looks = |start: &Start| {
        let b = start.sheet.expect("its sheet");
        let mut l: Vec<(PartId, Look)> = start.moments.looks(start.style(), &b, &start.view, &start.parts, false, Life::default(), true).into_iter().filter(|(id, _)| matches!(id, PartId::Mech(_) | PartId::Own(_))).collect();
        l.sort_by_key(|(id, _)| format!("{id:?}"));
        l
    };
    // Lively.
    let mut start = open_for_a_run(false);
    let b = start.sheet.expect("its sheet");
    let cues = start.style().click(1, &b, &start.view, &start.lay);
    assert!(!cues.is_empty(), "a click moves the machine");
    start.moments.play(false, cues);
    start.step(0.016);
    let before = looks(&start);
    start.run(centre);
    let ran = start.ran_at.expect("the Run started");
    assert_eq!(start.view.run, Some(centre), "the row is thrown");
    for _ in 0..3 {
        start.step(0.016);
        assert_eq!(looks(&start), before, "the hit-stop holds every cue");
    }
    start.close(Leave::Away);
    assert!(start.closing_at.is_none() && start.is_open(), "the close waits for the Run");
    while ran.elapsed() < Duration::from_millis(40) {
        std::thread::sleep(Duration::from_millis(2));
    }
    // A step long enough to pass a held frame on twos.
    start.step(0.1);
    assert_ne!(looks(&start), before, "after the hit-stop the cues go on");
    while start.closing_at.is_none() && ran.elapsed() < Duration::from_millis(400) {
        start.step(0.016);
        std::thread::sleep(Duration::from_millis(4));
    }
    let at = start.closing_at.expect("the close began").duration_since(ran).as_secs_f32() * 1000.0;
    assert!((RUN_CLOSE_MS..300.0).contains(&at), "the close begins {at:.0} ms after Run");
    // The order of its moments.
    let look = |ms: f32, id: PartId| run_looks(ms, false, THROW).into_iter().find(|(p, _)| *p == id).map(|(_, l)| l).expect("its look");
    for ms in [0.0, 16.0, 32.0] {
        assert_eq!((look(ms, RUN_IMPACT).opacity, look(ms, RUN_TILE).dx, look(ms, RUN_LINES[0]).opacity), (0.0, 0.0, 0.0), "{ms}: the hit-stop holds the row where it was");
    }
    for ms in [33.0, 49.0] {
        assert_eq!(look(ms, RUN_IMPACT).opacity, 1.0, "{ms}: the impact");
        assert_eq!(look(ms, RUN_TILE).dx, 0.0, "{ms}: not thrown yet");
    }
    assert_eq!(look(50.0, RUN_IMPACT).opacity, 0.0, "the impact is one frame");
    assert_eq!(look(50.0, RUN_LINES[0]).opacity, 1.0, "the speed lines with the throw");
    assert!((look(97.5, RUN_TILE).dx - THROW * 0.25).abs() < 1e-3, "x = 24·u²");
    assert_eq!(look(145.0, RUN_TILE).dx, THROW, "thrown 24 DIPs by 145 ms");
    assert!(look(192.5, RUN_LINES[0]).opacity > 0.4 && look(192.5, RUN_LINES[0]).opacity < 0.6, "the lines fade");
    assert_eq!(look(RUN_DONE_MS, RUN_LINES[0]).opacity, 0.0, "gone by 240 ms");
    // Calm: a flash, then gone.
    let mut start = open_for_a_run(true);
    start.run(centre);
    let ran = start.ran_at.expect("the Run started");
    start.close(Leave::Away);
    assert!(start.is_open(), "Calm: the flash shows first");
    while start.is_open() && ran.elapsed() < Duration::from_millis(400) {
        start.step(0.016);
        std::thread::sleep(Duration::from_millis(4));
    }
    let at = start.closing_at.expect("Calm: the close began").duration_since(ran).as_secs_f32() * 1000.0;
    assert!((RUN_FLASH_MS..RUN_CLOSE_MS).contains(&at), "Calm: gone {at:.0} ms after Run");
    let calm = |ms: f32, id: PartId| run_looks(ms, true, THROW).into_iter().find(|(p, _)| *p == id).map(|(_, l)| l).expect("its look");
    assert_eq!((calm(0.0, RUN_IMPACT).opacity, calm(60.0, RUN_IMPACT).opacity), (1.0, 0.0), "Calm: the flash");
    assert!([0.0, 100.0].iter().all(|&ms| calm(ms, RUN_TILE).dx == 0.0 && calm(ms, RUN_LINES[0]).opacity == 0.0), "Calm: nothing thrown");
    set_feel(Motion::Snap, false);
}

// Start's conductor plays the machine's acts as it plays the rest, two minutes
// of them on the real conduct: an act that lends parts names itself in the view
// (so they're drawn) from its start, and once it's over the view names none (so
// they go back); the tooth turns the shaft one tooth, as a dial click does (the
// dock's drive gear follows the shaft).
#[test]
fn the_conductor_lends_an_acts_parts_and_takes_them_back() {
    use std::collections::HashSet;
    use std::time::Duration;
    let mut start = open_for_a_run(false);
    start.saver = false;
    for _ in 0..240 {
        start.machine.step(1.0 / 120.0);
    }
    assert_eq!(start.machine.stage(), Stage::Open);
    start.has_acts = true;
    let b = start.sheet.expect("its sheet");
    let acts = start.style().acts(&b, &start.view, &start.lay);
    let opened = start.opened_at;
    let (mut lent, mut ticked, mut plays) = (HashSet::new(), 0, 0);
    let mut t = 0.0f32;
    while t < 120.0 {
        let (shaft, before) = (start.view.shaft, start.played.len());
        start.conduct(opened + Duration::from_secs_f32(t));
        if start.played.len() > before {
            plays += 1;
            let i = start.played[before].1;
            assert_eq!(start.view.act, acts[i].lends, "{t:.2} s: act {i} names what it lends");
            lent.extend(acts[i].lends);
            if acts[i].shaft != 0 {
                assert_eq!(start.view.shaft, shaft + 1, "the tooth turns the shaft");
                ticked += 1;
            } else {
                assert_eq!(start.view.shaft, shaft, "only the tooth turns it");
            }
        }
        if !start.conductor.playing(t) {
            assert_eq!(start.view.act, None, "{t:.2} s: no act plays, nothing is lent");
        }
        t += 0.01;
    }
    assert!(plays > 20, "{plays} acts in two minutes");
    assert_eq!(lent, HashSet::from([style::deck::ACT_RADAR, style::deck::ACT_PISTON]), "each act that lends played");
    assert!(ticked > 0, "the tooth played");
    set_feel(Motion::Snap, false);
}

/// The window is the sheet with its margin above and beside it, and room under
/// its foot: the sheet's foot is still the foot line, 6 DIPs behind the dock's
/// top edge, and the power-on's cut reaches the window's edges and no further.
#[test]
fn the_window_is_the_sheet_with_its_margin_and_room_under_its_foot() {
    for (sw, sh, scale) in SCREENS {
        for form in FORMS {
            let s = Rect::new(0.0, 0.0, sw, sh);
            let dock = sample_dock(s, form);
            let b = sheet_box(s, scale, Some(dock), form);
            let (x, y, w, h) = window_rect(&b);
            let (sx, sy, swp, shp) = b.pixels();
            let m = (MARGIN * scale).round() as i32;
            assert_eq!((x, y), (sx - m, sy - m), "{sw}x{sh}@{scale}");
            let f = (FOOT * scale).round() as u32;
            assert_eq!((w, h), (swp + 2 * m as u32, shp + m as u32 + f), "{sw}x{sh}@{scale}");
            // The sheet's foot is the foot line, 6 DIPs behind the dock's top edge.
            let foot = y + h as i32 - f as i32;
            assert_eq!(foot, ((dock.y + TUCK) * scale).round() as i32, "{sw}x{sh}@{scale}");
            // The cut's reach is the window, in the sheet's own DIPs.
            let (top, bottom) = boot::reach(&b);
            assert_eq!((top, bottom), (-MARGIN, b.sheet.h + FOOT), "{sw}x{sh}@{scale}");
            assert!(((bottom - top) * scale - h as f32).abs() <= 1.0, "{sw}x{sh}@{scale}");
        }
    }
}

/// It stands at once (it never rises from the dock) and powers on where it
/// stands, for 233 ms and no more (locked on at 200, its impact back 33 ms
/// later); closed, it powers off where it stands (never lower) in 130, and
/// opened while it powers off it stands again, powering on from the start.
#[test]
fn it_stands_at_once_powers_on_and_off_where_it_stands_and_stands_again_when_opened() {
    set_feel(Motion::Snap, false);
    let mut m = Machine::new();
    assert_eq!((m.stage(), m.up()), (Stage::Closed, 0.0));
    m.close(false);
    assert_eq!(m.stage(), Stage::Closed, "closing what's closed does nothing");
    m.open(false);
    assert_eq!((m.stage(), m.up(), m.on()), (Stage::Open, 1.0, 0.0), "it stands from the first frame");
    assert!(m.moving(), "it powers on");
    let steps = |m: &mut Machine, ms: f32| {
        for _ in 0..(ms / 4.0).round() as u32 {
            m.step(0.004);
        }
    };
    steps(&mut m, 232.0);
    assert!(m.moving(), "still locking on at {}: the impact not yet back", m.on());
    steps(&mut m, 4.0);
    assert!(!m.moving(), "locked on, the impact back, by 236 ms: {}", m.on());
    m.open(false);
    assert_eq!(m.stage(), Stage::Open, "opening what's open does nothing");
    m.close(false);
    assert_eq!(m.stage(), Stage::Sinking);
    steps(&mut m, 16.0);
    assert_eq!(m.up(), 1.0, "powered off where it stands");
    assert!((m.away_ms() - 16.0).abs() < 0.01, "{}", m.away_ms());
    // Opened while it powers off: it stands again, powering on from the start.
    m.open(false);
    assert_eq!((m.stage(), m.up(), m.away_ms(), m.on()), (Stage::Open, 1.0, 0.0, 0.0));
    m.close(false);
    steps(&mut m, 128.0);
    assert_eq!(m.stage(), Stage::Sinking, "still going at 128 ms");
    steps(&mut m, 4.0);
    assert_eq!((m.stage(), m.up()), (Stage::Closed, 0.0), "gone by 132 ms");
}

#[test]
fn calm_is_up_at_once_and_gone_at_once() {
    set_feel(Motion::Snap, true);
    let mut m = Machine::new();
    m.open(true);
    assert_eq!((m.stage(), m.up()), (Stage::Open, 1.0));
    assert!(!m.moving(), "no power-on: it's on");
    assert_eq!(m.lit(true, (100.0, 140.0), 120.0, (-28.0, 600.0), 1.25), boot::Lit::whole(), "all of it, no beam");
    m.close(true);
    assert_eq!((m.stage(), m.up()), (Stage::Closed, 0.0));
    set_feel(Motion::Snap, false);
}

/// The sheet stands where it's laid out, at its full width, from the first
/// frame of an open: no rise from the dock and no dock-wide start.
#[test]
fn it_stands_where_it_is_at_its_full_width() {
    let s = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    let b = sheet_box(s, 1.0, Some(sample_dock(s, Form::Clamp)), Form::Clamp);
    let st = stand(&b);
    assert_eq!((st.x, st.y, st.wide, st.sy, st.opacity), (MARGIN, MARGIN, 1.0, 1.0, 1.0));
    assert_eq!(st.width, b.sheet.w);
}

#[test]
fn the_window_class_registers_and_the_window_may_take_the_keyboard() {
    use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetWindowLongPtrW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP};
    let hwnd = start_window(w!("NightSky-start-test")).expect("Start's window");
    // SAFETY: reads of our own window, then it's taken down.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let wanted = (WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0;
        assert_eq!(ex & wanted, wanted, "{ex:#x}");
        assert_eq!(ex & WS_EX_NOACTIVATE.0, 0, "the one Project Night Sky window that may take the keyboard");
        assert_eq!(style & WS_POPUP.0, WS_POPUP.0);
        let mut name = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut name) as usize;
        assert_eq!(String::from_utf16_lossy(&name[..n]), "NightSky-start-test");
        let _ = DestroyWindow(hwnd);
    }
}

/// The live check (run by hand: `cargo test --release live_ -- --ignored`).
/// It makes Start's window, its graphics and a plain window of its own in this
/// process, on this thread as the island's, and posts messages only to them. It
/// puts the keyboard back where it found it.
mod live {
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, MSG, PM_REMOVE, PeekMessageW, PostMessageW, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE, WM_CHAR, WNDCLASSW,
        WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    use windows::core::w;

    use super::super::parts::PartId;
    use super::super::place::{Rect, TUCK};
    use super::super::{Ask, Leave, Stage, Start};

    unsafe extern "system" fn plain(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> windows::Win32::Foundation::LRESULT {
        // SAFETY: default handling for the test's own window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// Runs the island's side of things for `ms`: messages, Start's turn and its frames.
    fn run_for(start: &mut Start, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        let mut last = Instant::now();
        while Instant::now() < end {
            let mut msg = MSG::default();
            // SAFETY: the usual message pump, on this thread.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let now = Instant::now();
            start.turn(now);
            start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
            last = now;
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn front() -> isize {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() }.0 as isize
    }

    #[test]
    #[ignore = "live: shows Start on the main screen and moves the keyboard for a second"]
    fn live_start_takes_the_keyboard_and_gives_it_back() {
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        // SAFETY: a plain window of the test's own, made and taken down here.
        let before = unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("NightSky-start-live-before");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Night Sky Start live check"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 160, 160, 520, 320, None, None, Some(instance.into()), None).unwrap()
        };
        let theme = std::sync::Arc::new(nightsky_theme::by_id("graphite"));
        let mut start = Start::new(theme.clone());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert!(nightsky_win::focus::bring_forward(before.0 as isize), "the test's own window should come to the front");
            run_for(&mut start, 150);
            assert_eq!(front(), before.0 as isize, "the test's window has the keyboard");
            // SAFETY: a plain query.
            let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
            start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            let hwnd = start.hwnd().expect("Start's window");
            // The handover runs on a thread of its own, so the first frame
            // never waits on the window in front: the keyboard is Start's a
            // few milliseconds later, and it's never shown as refused.
            assert!(!start.view.refused);
            let asked = Instant::now();
            while front() != hwnd.0 as isize && asked.elapsed() < Duration::from_millis(250) {
                let mut msg = MSG::default();
                // SAFETY: the usual message pump, on this thread.
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                start.turn(Instant::now());
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(front(), hwnd.0 as isize, "Start has the keyboard within 250 ms of the open");
            println!("the keyboard was Start's {:.1} ms after open() returned", asked.elapsed().as_secs_f64() * 1000.0);
            start.turn(Instant::now());
            assert!(!start.view.refused);
            // Typed while it rises: in the line on the next turn.
            for c in "hi".chars() {
                // SAFETY: posting to Start's own window.
                unsafe { PostMessageW(Some(hwnd), WM_CHAR, WPARAM(c as usize), LPARAM(0)).unwrap() };
            }
            run_for(&mut start, 600);
            assert_eq!(start.view.line, "hi");
            assert_eq!(start.machine.stage(), Stage::Open);
            assert_eq!(front(), hwnd.0 as isize);
            start.close(Leave::Back);
            assert_eq!(front(), before.0 as isize, "the keyboard goes back as it closes");
            run_for(&mut start, 300);
            assert_eq!(start.machine.stage(), Stage::Closed);
            assert_eq!(front(), before.0 as isize);
            // Opened again, and another window comes to the front (a click
            // outside, Alt+Tab): Start closes and that window keeps the keyboard.
            start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            run_for(&mut start, 200);
            assert_eq!(front(), hwnd.0 as isize);
            assert!(start.view.line.is_empty(), "a new open starts with an empty line");
            assert!(nightsky_win::focus::bring_forward(before.0 as isize));
            run_for(&mut start, 300);
            assert_eq!(start.machine.stage(), Stage::Closed);
            assert_eq!(front(), before.0 as isize);
            // Put away at once, the handover still on its way: the keyboard
            // ends where it was, never on the hidden Start.
            start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            start.close_now(Leave::Back);
            run_for(&mut start, 300);
            assert_eq!(start.machine.stage(), Stage::Closed);
            assert_eq!(front(), before.0 as isize, "a handover that finds Start shut gives the keyboard back");
        }));
        start.lose();
        // SAFETY: the test's own window.
        unsafe {
            let _ = DestroyWindow(before);
        }
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
        if let Err(e) = outcome {
            std::panic::resume_unwind(e);
        }
    }

    /// How long from asking Start to open to the first frame Windows' compositor
    /// composes of it, on a real open of the real window, after the screen has
    /// stood still a while (when the first frame may come late). The rise and
    /// the boot are timed from that frame, not from the ask, so this is what a
    /// late first frame would cost if they weren't. Five opens, 1.5 s apart. Run
    /// by hand, with the user warned: Start takes the keyboard.
    #[test]
    #[ignore = "live: shows Start on the main screen five times and moves the keyboard each time"]
    fn live_start_open_to_its_first_composed_frame() {
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        let theme = std::sync::Arc::new(nightsky_theme::by_id("graphite"));
        let mut start = Start::new(theme.clone());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: a plain query.
            let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
            let mut gaps = Vec::new();
            for round in 0..5 {
                // The screen still: nothing of ours moving.
                let rest = Instant::now() + Duration::from_millis(1500);
                while Instant::now() < rest {
                    run_for(&mut start, 50);
                }
                start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
                let asked = Instant::now();
                while start.first_frame.is_none() && asked.elapsed() < Duration::from_millis(600) {
                    run_for(&mut start, 4);
                }
                println!("open {round}: first composed frame {:?} ms after the open was asked for", start.first_frame);
                gaps.push(start.first_frame);
                run_for(&mut start, 500);
                start.close(Leave::Back);
                run_for(&mut start, 300);
            }
            println!("OPEN TO FIRST COMPOSED FRAME (ms): {gaps:.1?}");
            assert!(gaps.iter().all(Option::is_some), "every open's first frame was composed");
            // Counted from the request, on a frame aimed after its commit: never before it.
            assert!(gaps.iter().flatten().all(|ms| *ms > 0.0), "a frame composed before the open was counted: {gaps:?}");
        }));
        start.lose();
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
        if let Err(e) = outcome {
            std::panic::resume_unwind(e);
        }
    }

    /// A cold, lively open, as the dial's is: its first frame is drawn on the
    /// shared renderer without waiting for the graphics card, and the card,
    /// made once it has closed (not while it's open), draws the next open.
    #[test]
    #[ignore = "live: shows Start on the main screen and moves the keyboard for a second"]
    fn live_a_cold_open_draws_its_first_frame_without_the_card() {
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        let theme = std::sync::Arc::new(nightsky_theme::by_id("graphite"));
        let mut start = Start::new(theme.clone());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: a plain query.
            let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
            // The shared renderer is up long before, in Project Night Sky: the dock and the island use it.
            let _shared = super::super::super::gfx::Offscreen::new(8, 8, 1.0);
            let asked = Instant::now();
            start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            let first = asked.elapsed();
            assert!(start.is_open() && start.parts_for.is_some(), "the first frame is drawn");
            let card = start.card.as_ref();
            assert!(card.is_none_or(|c| !start.gfx.as_ref().unwrap().on_card(c)), "drawn without the card");
            println!("cold open to first frame: {first:?}");
            run_for(&mut start, 500);
            assert!(start.card_due.is_none() && start.card.is_none(), "no card made while it's open (R11): it stalled the power-on");
            start.close(Leave::Back);
            run_for(&mut start, 300);
            assert!(start.card_due.is_none(), "nor through its power-off");
            // The first card in a process loads its driver too, which can take a while.
            let t = Instant::now();
            while start.card.is_none() && !start.card_failed && t.elapsed() < Duration::from_secs(3) {
                run_for(&mut start, 50);
            }
            println!("the card came {:?} after the close", t.elapsed());
            assert!(start.card.is_some() || start.card_failed, "the card came once it had closed, or this PC has none");
            start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            if let Some(card) = start.card.as_ref() {
                assert!(start.gfx.as_ref().unwrap().on_card(card), "the next open draws on the card");
            }
            start.close(Leave::Back);
            run_for(&mut start, 300);
        }));
        start.lose();
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
        if let Err(e) = outcome {
            std::panic::resume_unwind(e);
        }
    }

    /// Keys and clicks posted to Start's own window, as Windows would send
    /// them, reach the line and the highlight; a click in the margin puts it away.
    #[test]
    #[ignore = "live: shows Start on the main screen and moves the keyboard for a second"]
    fn live_keys_and_the_pointer_reach_start() {
        use windows::Win32::UI::WindowsAndMessaging::{WM_KEYDOWN, WM_LBUTTONUP};
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        let theme = std::sync::Arc::new(nightsky_theme::by_id("graphite"));
        let mut start = Start::new(theme.clone());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: a plain query.
            let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
            start.open(screen, Ask { theme: &theme, calm: true, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            let hwnd = start.hwnd().expect("Start's window");
            let post = |msg: u32, w: usize, l: isize| {
                // SAFETY: posting to Start's own window.
                unsafe { PostMessageW(Some(hwnd), msg, WPARAM(w), LPARAM(l)).unwrap() };
            };
            for c in "notes x".chars() {
                post(WM_CHAR, c as usize, 0);
            }
            // Ctrl+Backspace's character takes the last word.
            post(WM_CHAR, 0x7F, 0);
            run_for(&mut start, 150);
            assert_eq!(start.view.line, "notes ");
            // Down arrives as a press and moves nothing with no rows.
            post(WM_KEYDOWN, 0x28, 0);
            run_for(&mut start, 50);
            assert!(start.take_chosen().is_empty());
            // Esc clears, a click in the margin above the sheet closes.
            post(WM_CHAR, 0x1B, 0);
            run_for(&mut start, 50);
            assert!(start.is_open() && start.view.line.is_empty());
            post(WM_LBUTTONUP, 0, (4 << 16) | 4);
            run_for(&mut start, 100);
            assert_eq!(start.machine.stage(), Stage::Closed);
        }));
        start.lose();
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
        if let Err(e) = outcome {
            std::panic::resume_unwind(e);
        }
    }

    /// Typing reaches the app as queries, what the app finds is on the sheet
    /// on the next turn, and Enter asks the app to run the top row. The test
    /// answers in the app's place, with the same search, from made-up entries.
    #[test]
    #[ignore = "live: shows Start on the main screen and moves the keyboard for a second"]
    fn live_typing_finds_and_enter_runs() {
        use super::super::data::{Row, Sent, StartCommand};
        use nightsky_search::{Entry, Index, Kind};
        use windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN;
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        let index = Index::build(vec![
            Entry::new(Kind::App, "Windows Terminal", "app:terminal"),
            Entry::new(Kind::App, "Notepad", "app:notepad"),
            Entry::new(Kind::File, "terminal-notes.md", "file:E:\\Notes\\terminal-notes.md"),
        ]);
        let mut said = Vec::new();
        let answer = |start: &mut Start, said: &mut Vec<Sent>| {
            for s in start.said() {
                if let Sent::Start(StartCommand::Query(line)) = &s {
                    let rows = index.query(line, 8).iter().map(|h| Row { kind: h.kind, title: h.title.clone(), subtitle: h.subtitle.clone(), icon: None }).collect();
                    start.results(line, rows);
                }
                said.push(s);
            }
        };
        let theme = std::sync::Arc::new(nightsky_theme::by_id("graphite"));
        let mut start = Start::new(theme.clone());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: a plain query.
            let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
            start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            let hwnd = start.hwnd().expect("Start's window");
            let typed = Instant::now();
            for c in "ter".chars() {
                // SAFETY: posting to Start's own window.
                unsafe { PostMessageW(Some(hwnd), WM_CHAR, WPARAM(c as usize), LPARAM(0)).unwrap() };
            }
            let mut found = None;
            while typed.elapsed() < Duration::from_millis(300) {
                run_for(&mut start, 8);
                answer(&mut start, &mut said);
                if start.view.rows.first().is_some_and(|r| r.title == "Windows Terminal") && start.view.line == "ter" {
                    found = Some(typed.elapsed());
                    break;
                }
            }
            let found = found.expect("what's found for \"ter\" on the sheet within 300 ms");
            println!("Start: \"ter\" typed to its rows on the sheet in {found:?}");
            assert!(start.view.rows.iter().any(|r| r.title == "terminal-notes.md"));
            assert_eq!(start.view.rows.last().map(|r| r.kind), Some(Kind::Web), "the web line comes last");
            assert_eq!(start.view.selected, Some(0), "the top hit is lit");
            // Enter runs the lit row: the app is told which, for which line.
            // SAFETY: posting to Start's own window.
            unsafe { PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x0D), LPARAM(0)).unwrap() };
            run_for(&mut start, 50);
            answer(&mut start, &mut said);
            assert!(said.contains(&Sent::Start(StartCommand::Run { line: "ter".into(), row: 0, admin: false })), "{said:?}");
            // While the run plays, the close waits for its moment.
            start.close(Leave::Back);
            for _ in 0..30 {
                answer(&mut start, &mut said);
                if said.contains(&Sent::Start(StartCommand::Closed)) {
                    break;
                }
                run_for(&mut start, 100);
            }
            assert!(said.contains(&Sent::Start(StartCommand::Closed)), "the app hears that it closed");
            run_for(&mut start, 300);
        }));
        start.lose();
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
        if let Err(e) = outcome {
            std::panic::resume_unwind(e);
        }
    }

    /// A backdrop of fine black and white stripes, 2 pixels each: sharp where
    /// nothing blurs it, an even grey through blurred glass.
    unsafe extern "system" fn stripes(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> windows::Win32::Foundation::LRESULT {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, BeginPaint, EndPaint, FillRect, GetStockObject, HBRUSH, PAINTSTRUCT, WHITE_BRUSH};
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_PAINT {
            // SAFETY: painting the test's own window between BeginPaint and EndPaint.
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let (white, black) = (HBRUSH(GetStockObject(WHITE_BRUSH).0), HBRUSH(GetStockObject(BLACK_BRUSH).0));
                let r = ps.rcPaint;
                let mut x = r.left - r.left % 4;
                while x < r.right {
                    FillRect(dc, &RECT { left: x, top: r.top, right: x + 2, bottom: r.bottom }, white);
                    FillRect(dc, &RECT { left: x + 2, top: r.top, right: x + 4, bottom: r.bottom }, black);
                    x += 4;
                }
                let _ = EndPaint(hwnd, &ps);
            }
            return windows::Win32::Foundation::LRESULT(0);
        }
        // SAFETY: default handling for the test's own window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// How much the stripes show along `len` pixels of row `y` from `x` of a
    /// grab `w` across: the mean difference between neighbouring stripes.
    fn stripes_seen(shot: &[u8], w: i32, x: i32, y: i32, len: i32) -> f32 {
        let lum = |x: i32| {
            let i = ((y * w + x) * 4) as usize;
            (shot[i] as f32 + shot[i + 1] as f32 + shot[i + 2] as f32) / 3.0
        };
        (x..x + len).map(|x| (lum(x) - lum(x + 2)).abs()).sum::<f32>() / len as f32
    }

    /// What's on the screen in `(x, y, w, h)` (pixels), as BGRA rows.
    pub(super) fn grab(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
        use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject};
        let mut out = vec![0u8; (w * h * 4) as usize];
        // SAFETY: a copy of the screen into a bitmap of our own, read back and let go.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(dc, bitmap.into());
            let _ = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            GetDIBits(dc, bitmap, 0, h as u32, Some(out.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
        }
        for px in out.chunks_exact_mut(4) {
            px[3] = 255;
        }
        out
    }

    /// On the real main screen at its own scale, per-monitor aware as nightskyd
    /// is: the window stands where the size rule says, centred over where the
    /// dock is with its foot 6 DIPs behind the dock's top edge, the sheet
    /// stands at the margin in it, and every part lies inside the body, drawn
    /// to the full size of its sprite. Every check before this one ran in a
    /// process Windows tells 96 DPI, so nothing ever met a real 125% screen.
    /// `NIGHTSKY_LIVE_SHOT=<dir>` also saves what the screen shows there.
    #[test]
    #[ignore = "live: shows Start on the main screen and moves the keyboard for a second"]
    fn live_start_stands_on_the_dock_at_the_screens_own_scale() {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SW_SHOWNOACTIVATE, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP};
        // SAFETY: as nightskyd's main does, before any window; and this thread too,
        // in case another test made the process's setting first.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        let theme = std::sync::Arc::new(nightsky_theme::resolve("sortie", &[], nightsky_theme::Mode::Dark).0);
        let mut start = Start::new(theme.clone());
        let backdrop = std::cell::Cell::new(None::<HWND>);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: plain queries with an initialised out struct.
            let (screen, monitor, dpi) = unsafe {
                let screen = MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                assert!(GetMonitorInfoW(HMONITOR(screen.0), &mut info).as_bool());
                let (mut dx, mut dy) = (0, 0);
                GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).unwrap();
                (screen.0 as isize, info.rcMonitor, dx)
            };
            let scale = dpi as f32 / 96.0;
            let (mw, mh) = ((monitor.right - monitor.left) as f32, (monitor.bottom - monitor.top) as f32);
            println!("main screen: {mw}x{mh} pixels at {dpi} DPI (scale {scale})");
            // The installed Project Night Sky's dock, as it stands; else where an empty
            // dock would stand, found as the overlay finds it.
            let real = real_dock(scale);
            let dock = real.map_or_else(|| super::super::super::overlay::start_dock_rect(&super::super::super::dock::Dock::new(), theme.island_form, &super::super::super::place::dock_place(1.0)), |d| d.0);
            println!("the dock, in DIPs: {dock:?}");
            // The size rule on this screen, worked out here from the screen alone.
            let area = Rect::new(monitor.left as f32 / scale, monitor.top as f32 / scale, mw / scale, mh / scale);
            let want = super::super::place::sheet_box(area, scale, Some(dock), theme.island_form);
            let (x, y, w, h) = super::super::window_rect(&want);
            // Fine stripes of the test's own behind it, in place of the desktop.
            // SAFETY: a plain window of the test's own, made here and taken down below.
            backdrop.set(Some(unsafe {
                let instance = GetModuleHandleW(None).unwrap();
                let class = w!("NightSky-start-live-stripes");
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(stripes), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
                // Over everything but Start, shown at once with no fade, and painted now.
                let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, class, w!("Night Sky Start live backdrop"), WS_POPUP, x, y, w as i32, h as i32, None, None, Some(instance.into()), None).unwrap();
                let off = windows::core::BOOL(1);
                let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWA_TRANSITIONS_FORCEDISABLED, (&off as *const windows::core::BOOL).cast(), size_of::<windows::core::BOOL>() as u32);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
                hwnd
            }));
            run_for(&mut start, 100);
            start.open(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: Some((dock, None)), close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            if let Some((_, d)) = real {
                under(&start, d, backdrop.get());
            }
            run_for(&mut start, 700);
            assert_eq!(start.machine.stage(), Stage::Open);
            let hwnd = start.hwnd().expect("Start's window");
            let b = start.sheet.expect("the sheet");
            println!("the sheet, in DIPs: {:?} at scale {}", b.sheet, b.scale);
            assert_eq!(b.scale, scale, "the sheet has the screen's own scale");
            assert_eq!(b.sheet, want.sheet);
            assert!(b.sheet.w <= 1240.0 && b.sheet.h <= 720.0, "{:?}", b.sheet);
            let mut rect = RECT::default();
            // SAFETY: our own window and a local rect.
            unsafe { GetWindowRect(hwnd, &mut rect).unwrap() };
            println!("window: asked {x},{y} {w}x{h}; on screen {},{} {}x{}", rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top);
            assert_eq!((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top), (x, y, w as i32, h as i32), "the window is where it was put");
            // Standing on the dock: centred over it, the foot 6 DIPs behind its top edge.
            let m = (super::super::MARGIN * scale).round() as i32;
            let (left, right, foot) = (rect.left + m, rect.right - m, rect.bottom);
            let dock_px = ((dock.x * scale).round() as i32, ((dock.x + dock.w) * scale).round() as i32, (dock.y * scale).round() as i32);
            assert!(((left + right) - (dock_px.0 + dock_px.1)).abs() <= 2, "centred over the dock: sheet {left}..{right}, dock {}..{}", dock_px.0, dock_px.1);
            assert!((foot - (dock_px.2 + (TUCK * scale).round() as i32)).abs() <= 1, "foot {foot}, dock top {}", dock_px.2);
            let g = start.gfx.as_ref().expect("graphics");
            let glass = g.glass.as_ref().expect("a window of parts");
            let (sx, sy, wide) = glass.sheet_placed().expect("the sheet's visual");
            println!("the sheet in its window: {sx},{sy} wide {wide}");
            assert!((sx - m as f32).abs() <= 0.5 && (sy - m as f32).abs() <= 0.5 && (wide - 1.0).abs() < 0.001, "at rest, at the margin");
            // Start's window and the dock under it, down to the screen's foot.
            let (gx, gy, gw, gh) = (rect.left.min(dock_px.0), rect.top, (rect.right.max(dock_px.1) - rect.left.min(dock_px.0)), monitor.bottom - rect.top);
            let shot = grab(gx, gy, gw, gh);
            if let Some(dir) = std::env::var_os("NIGHTSKY_LIVE_SHOT") {
                let path = std::path::Path::new(&dir).join(format!("live-start-{}x{}@{}.png", mw, mh, (scale * 100.0).round()));
                nightsky_win::image::save_png(&path, &shot, gw as u32, gh as u32).unwrap();
                println!("saved {} ({gx},{gy} {gw}x{gh})", path.display());
            }
            // The glass: where the theme blurs, the blurred pane is cut to the
            // body, and the stripes behind it are smoothed away; in the margin
            // above the sheet they stay sharp.
            let body_px = ((b.sheet.w * scale).ceil(), ((b.sheet.h + super::super::body::RUN_ON) * scale).ceil());
            let pane = glass.pane_extent(0, (w as f32, h as f32));
            println!("the blurred pane: {pane:?}, the body {body_px:?}, blur {}", glass.blur);
            let (ox, oy) = (rect.left - gx, rect.top - gy);
            let sharp = stripes_seen(&shot, gw, ox + m + 200, oy + m / 2, 200);
            let mut inside: Vec<f32> = (1..10).flat_map(|k| (1..4).map(move |j| (k, j))).map(|(k, j)| stripes_seen(&shot, gw, ox + m + (b.sheet.w * scale * j as f32 / 4.0) as i32, oy + m + (b.sheet.h * scale * k as f32 / 10.0) as i32, 60)).collect();
            inside.sort_by(f32::total_cmp);
            println!("stripes seen: {sharp:.1} in the margin, {inside:?} inside the body");
            assert!(sharp > 100.0, "the stripes behind show in the margin: {sharp}");
            if glass.blur && super::super::super::kit::surface(g, theme.island_material, theme.island_solid, theme.island_strength).blurred {
                assert!(pane.0 >= body_px.0 && pane.1 >= b.sheet.h * scale, "the blurred pane covers the body: {pane:?} for {body_px:?}");
                // Most of the body: a style's own lines and words show in a few places.
                assert!(inside[inside.len() / 2] < 1.0, "the stripes are blurred away under the body: {inside:?}");
            }
            // Every part is placed at the screen's scale, inside the body, and
            // drawn to the full size of its sprite at that scale.
            let placed = start.parts.placed();
            let body = placed.iter().find(|p| p.0 == PartId::Body).expect("the body");
            let (_, (bw, _)) = body.3;
            for (id, at, look, ((px, py), (pw, ph)), picture) in &placed {
                println!("{id:?}: at {at:?}, moved {},{}; sprite {px},{py} {pw}x{ph}", look.dx, look.dy);
                // Where it stands, plus how far its look moves it this frame (a scan band, a pulse).
                assert!((px - (at.x + look.dx) * scale).abs() <= 0.5 && (py - (at.y + look.dy) * scale).abs() <= 0.5, "{id:?} is placed at the screen's scale");
                assert!((pw - (at.w * scale).ceil()).abs() <= 0.5 && (ph - (at.h * scale).ceil()).abs() <= 0.5, "{id:?} is sized at the screen's scale");
                // A tilted picture's box may stand a little past the edge it leans on.
                let slack = 4.0 * scale;
                assert!(*px >= -slack && px + pw <= bw + slack, "{id:?} lies inside the body ({px}..{} of {bw})", px + pw);
                if *id == PartId::Body {
                    // The body fills its picture: its plate reaches the right edge and
                    // the foot (not drawn at a smaller scale in one corner of it).
                    let (w, h, pixels) = g.read(picture.as_ref().expect("the body's picture")).expect("read back");
                    let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
                    assert!(alpha(w - 3, h / 2) > 0, "the body reaches its right edge ({w}x{h})");
                    assert!(alpha(w / 2, h - 3) > 0, "the body reaches its foot ({w}x{h})");
                }
            }
            start.close(Leave::Back);
            run_for(&mut start, 300);
        }));
        start.lose();
        if let Some(hwnd) = backdrop.take() {
            // SAFETY: the test's own window.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
        if let Err(e) = outcome {
            std::panic::resume_unwind(e);
        }
    }

    /// The installed Project Night Sky's dock on the main screen, as it stands, read and
    /// never touched: its window, and the bar in DIPs at `scale`. The bar's
    /// ends come from the window's region (where it takes the pointer: the bar
    /// and 12 DIPs each side), its top from the bar's height at the window's
    /// foot. None when no dock is up.
    fn real_dock(scale: f32) -> Option<(Rect, HWND)> {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{GDI_REGION_TYPE, GetWindowRgnBox, NULLREGION, RGN_ERROR};
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect, IsWindowVisible};
        // SAFETY: plain queries about another program's window, with local out structs.
        unsafe {
            let hwnd = FindWindowW(w!("NightSky-dock"), None).ok()?;
            if !IsWindowVisible(hwnd).as_bool() {
                return None;
            }
            let (mut window, mut region) = (RECT::default(), RECT::default());
            GetWindowRect(hwnd, &mut window).ok()?;
            let kind: GDI_REGION_TYPE = GetWindowRgnBox(hwnd, &mut region);
            if kind == RGN_ERROR || kind == NULLREGION || region.right - region.left < 100 {
                return None;
            }
            // The region is the bar and 12 DIPs each side at rest, but 72 while
            // the dock has the pointer (room for its labels), and then it also
            // reaches HEAD over the bar instead of 8: its height says which.
            let head = (region.bottom - region.top) as f32 / scale - super::super::super::dock::BAR - 8.0;
            let grow = if head > 30.0 { 72.0 } else { 12.0 } * scale;
            println!("the installed dock's region: {} DIPs over the bar, so {} DIPs each side of it", head.round(), grow / scale);
            let (left, right) = ((window.left + region.left) as f32 + grow, (window.left + region.right) as f32 - grow);
            let top = window.bottom as f32 - super::super::super::dock::BAR * scale;
            Some((Rect::new((left / scale).round(), (top / scale).round(), ((right - left) / scale).round(), super::super::super::dock::BAR), hwnd))
        }
    }

    /// Puts Start's window just under `dock` in the order, as nightskyd puts the
    /// dock over Start's foot, without touching the dock; and the striped
    /// backdrop under Start.
    fn under(start: &Start, dock: HWND, backdrop: Option<HWND>) {
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
        if let Some(hwnd) = start.hwnd() {
            // SAFETY: our own windows; only their places in the order change.
            unsafe {
                let _ = SetWindowPos(hwnd, Some(dock), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                if let Some(b) = backdrop {
                    let _ = SetWindowPos(b, Some(hwnd), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
    }

    /// Drops the pointer's moves Start's window heard: whatever the user's own
    /// resting pointer lies over would light, so pictures of the highlight show
    /// what the keys did.
    fn without_pointer() {
        super::super::super::windows::START_KEYS.with(|k| k.borrow_mut().retain(|key| !matches!(key, super::super::super::windows::StartKey::Pointer { .. })));
    }

    /// As [`run_for`], with the pointer's moves dropped.
    fn run_still(start: &mut Start, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        let mut last = Instant::now();
        while Instant::now() < end {
            let mut msg = MSG::default();
            // SAFETY: the usual message pump, on this thread.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            without_pointer();
            let now = Instant::now();
            start.turn(now);
            start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
            last = now;
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// Runs Start for `ms` of its own time from now, stepping its springs
    /// 1/120 s a frame whatever the clock on the wall says, and grabs the
    /// screen at each of `at` (ms) as it passes: frames of a rise or a sink
    /// as they are at those moments, however long a grab takes.
    fn frames(start: &mut Start, ms: u64, at: &[u64], mut shoot: impl FnMut(u64)) {
        const FRAME: f32 = 1.0 / 120.0;
        let mut t = 0.0;
        let mut next = 0;
        while t < ms as f32 {
            let mut msg = MSG::default();
            // SAFETY: the usual message pump, on this thread.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            without_pointer();
            start.turn(Instant::now());
            start.step(FRAME);
            t += FRAME * 1000.0;
            if next < at.len() && t >= at[next] as f32 {
                // The compositor shows what was handed over a frame later.
                std::thread::sleep(Duration::from_millis(17));
                shoot(at[next]);
                next += 1;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// The real window, opened with its rows ready and the pointer's messages
    /// kept, as nightskyd has them: wherever the user's pointer rests, the top
    /// hit is still lit a second later (unless the pointer really moved, which
    /// it says). `NIGHTSKY_LIVE_SHOT=<dir>` saves the screen.
    #[test]
    #[ignore = "live: shows Start on the main screen and moves the keyboard for a second"]
    fn live_a_resting_pointer_lights_nothing() {
        use super::super::data::sample_data;
        use super::super::input::{Group, Spot};
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
        // SAFETY: as nightskyd's main does, and this thread too.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        let theme = std::sync::Arc::new(nightsky_theme::resolve("sortie", &[], nightsky_theme::Mode::Dark).0);
        let mut start = Start::new(theme.clone());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: a plain query.
            let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
            let place = super::super::super::place::dock_place(1.0);
            let dock = real_dock(place.scale).map(|d| d.0);
            start.set_data(sample_data());
            start.results("", super::super::data::sample_rows());
            let before = super::super::super::place::cursor();
            start.open(screen, Ask { theme: &theme, calm: true, ui: 1.0, dock: dock.map(|d| (d, None)), close_after: super::super::IDLE_CLOSE, lively_on_battery: false });
            run_for(&mut start, 1000);
            let moved = super::super::super::place::cursor() != before;
            println!("the pointer rested at {before:?} over the window: {:?}; the highlight is on {:?}", start.rested, start.view.spot);
            if let Some(dir) = std::env::var_os("NIGHTSKY_LIVE_SHOT") {
                let hwnd = start.hwnd().expect("Start's window");
                let mut rect = windows::Win32::Foundation::RECT::default();
                // SAFETY: our own window and a local rect.
                unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect).unwrap() };
                let shot = grab(rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top);
                nightsky_win::image::save_png(&std::path::Path::new(&dir).join("live-resting-pointer.png"), &shot, (rect.right - rect.left) as u32, (rect.bottom - rect.top) as u32).unwrap();
            }
            if moved {
                println!("the pointer moved during the check: nothing to say about a resting one");
            } else {
                assert_eq!(start.view.spot, Spot { group: Group::Centre, at: 0 }, "a resting pointer lit something");
            }
            start.close(Leave::Back);
            run_for(&mut start, 300);
        }));
        start.lose();
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
        if let Err(e) = outcome {
            std::panic::resume_unwind(e);
        }
    }

    /// Pictures of the real window on the main screen, for looking at: three
    /// themes (Sortie dark, Washi light with its shutter, Bridge dark with
    /// its elbow) and Sortie calm. In each: frames of the rise, the empty
    /// sheet of a quiet PC with nothing typed, a busy one with "ter" typed,
    /// the highlight moved down and into a side, and frames of the sink.
    /// Run by hand with `NIGHTSKY_LIVE_SHOT=<dir>`; made-up data only, over a
    /// striped backdrop of its own, standing on the installed Project Night Sky's dock
    /// (read, never touched; the previews' sample dock when none is up).
    #[test]
    #[ignore = "live: shows Start on the main screen and moves the keyboard for a few seconds"]
    fn live_start_pictures_in_three_forms() {
        use super::super::data::{Row, sample_data, sample_rows};
        use nightsky_search::Kind;
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SW_SHOWNOACTIVATE, ShowWindow, WM_KEYDOWN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP};
        let Some(dir) = std::env::var_os("NIGHTSKY_LIVE_SHOT") else { return };
        let dir = std::path::PathBuf::from(dir);
        // SAFETY: as nightskyd's main does, and this thread too.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let _queue = super::super::super::gfx::dispatcher_queue();
        let users = front();
        // SAFETY: plain queries with an initialised out struct.
        let (screen, monitor) = unsafe {
            let screen = MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            assert!(GetMonitorInfoW(HMONITOR(screen.0), &mut info).as_bool());
            (screen.0 as isize, info.rcMonitor)
        };
        let quiet = || {
            let row = |kind, title: &str, subtitle: &str| Row { kind, title: title.into(), subtitle: subtitle.into(), icon: None };
            vec![
                row(Kind::App, "File Explorer", "Pinned app"),
                row(Kind::App, "Zen Browser", "Pinned app"),
                row(Kind::App, "Visual Studio Code", "App"),
                row(Kind::File, "garden-plan.pdf", "Downloads · Reader"),
                row(Kind::File, "reading-list.md", r"Documents\Notes · Notepad"),
                row(Kind::Folder, "Photos 2026", r"Pictures · File Explorer"),
            ]
        };
        for (id, mode, calm) in [("sortie", nightsky_theme::Mode::Dark, false), ("washi", nightsky_theme::Mode::Light, false), ("bridge", nightsky_theme::Mode::Dark, false), ("sortie", nightsky_theme::Mode::Dark, true)] {
            let theme = std::sync::Arc::new(super::super::super::gfx::in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
            let name = format!("{id}-{}{}", if mode == nightsky_theme::Mode::Light { "light" } else { "dark" }, if calm { "-calm" } else { "" });
            super::super::super::motion::set_feel(theme.motion, calm);
            let mut start = Start::new(theme.clone());
            let backdrop = std::cell::Cell::new(None::<HWND>);
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // The installed Project Night Sky's own dock, as it stands; the previews'
                // sample dock only when none is up.
                let place = super::super::super::place::dock_place(1.0);
                let real = real_dock(place.scale);
                let dock_rect = match real {
                    Some((r, _)) => r,
                    None => {
                        let mut dock = super::super::super::dock::Dock::new();
                        dock.set_look(&super::super::super::dock::Look { wallpaper: false, ..Default::default() });
                        dock.apply(super::super::super::dock::DockShow::Items(super::super::super::tools::sample_apps()));
                        dock.apply(super::super::super::dock::DockShow::Status(Box::new(super::super::super::tools::sample_status())));
                        super::super::super::overlay::start_dock_rect(&dock, theme.island_form, &place)
                    }
                };
                println!("{name}: standing on {} {dock_rect:?}", if real.is_some() { "the installed dock" } else { "the sample dock" });
                let area = Rect::new(monitor.left as f32 / place.scale, monitor.top as f32 / place.scale, (monitor.right - monitor.left) as f32 / place.scale, (monitor.bottom - monitor.top) as f32 / place.scale);
                let (x, y, w, h) = super::super::window_rect(&super::super::place::sheet_box(area, place.scale, Some(dock_rect), theme.island_form));
                // What's grabbed: the window, 40 pixels round it, down to the screen's foot.
                let (gx, gy, gw, gh) = (x - 40, y - 40, w as i32 + 80, monitor.bottom - y + 40);
                // SAFETY: a plain window of the test's own, taken down below.
                backdrop.set(Some(unsafe {
                    let instance = GetModuleHandleW(None).unwrap();
                    let class = w!("NightSky-start-live-stripes");
                    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(stripes), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
                    let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, class, w!("Night Sky Start live backdrop"), WS_POPUP, gx, gy, gw, (y + h as i32) - gy, None, None, Some(instance.into()), None).unwrap();
                    let off = windows::core::BOOL(1);
                    let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWA_TRANSITIONS_FORCEDISABLED, (&off as *const windows::core::BOOL).cast(), size_of::<windows::core::BOOL>() as u32);
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
                    hwnd
                }));
                // As nightskyd has it at an open: what nothing typed found, sent as
                // Start last closed, and the side data with the dock's pins, kept.
                // A quiet PC: nothing needs you, nothing plays, nothing typed.
                start.set_data(super::super::data::StartData { pins: sample_data().pins, ..Default::default() });
                start.results("", quiet());
                run_still(&mut start, 100);
                let shoot = |what: &str| {
                    let shot = grab(gx, gy, gw, gh);
                    nightsky_win::image::save_png(&dir.join(format!("live-{name}-{what}.png")), &shot, gw as u32, gh as u32).unwrap();
                };
                // Timed first, with nothing grabbed (a grab stalls the frames):
                // the open's first frame, the sheet 90% up, the line and top
                // hit fully shown, and the sink gone, in wall-clock ms.
                let ask = || Ask { theme: &theme, calm, ui: 1.0, dock: Some((dock_rect, None)), close_after: super::super::IDLE_CLOSE, lively_on_battery: true };
                for round in ["first", "again"] {
                    let t = Instant::now();
                    start.open(screen, ask());
                    if let Some((_, d)) = real {
                        under(&start, d, backdrop.get());
                    }
                    let first = t.elapsed().as_secs_f32() * 1000.0;
                    let (mut up, mut shown) = (None, None);
                    let mut last = Instant::now();
                    while t.elapsed() < Duration::from_millis(600) {
                        let now = Instant::now();
                        start.turn(now);
                        start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
                        last = now;
                        let ms = t.elapsed().as_secs_f32() * 1000.0;
                        if up.is_none() && start.machine.up() >= 0.9 {
                            up = Some(ms);
                        }
                        let full = |id| start.parts.placed().iter().find(|p| p.0 == id).is_some_and(|p| p.2.opacity >= 0.95 && p.2.dy.abs() <= 2.0 && p.2.sy >= 0.95 && p.2.clip == (0.0, 0.0, 0.0, 0.0));
                        if shown.is_none() && start.machine.up() >= 0.9 && full(PartId::Line) {
                            shown = Some(ms);
                        }
                        std::thread::sleep(Duration::from_millis(4));
                    }
                    let t = Instant::now();
                    start.close(Leave::Back);
                    let mut gone = None;
                    let mut last = Instant::now();
                    while t.elapsed() < Duration::from_millis(400) && gone.is_none() {
                        let now = Instant::now();
                        start.turn(now);
                        start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
                        last = now;
                        if start.machine.stage() == Stage::Closed {
                            gone = Some(t.elapsed().as_secs_f32() * 1000.0);
                        }
                        std::thread::sleep(Duration::from_millis(4));
                    }
                    println!("{name} {round} open: first frame {first:.0} ms, 90% up {up:?} ms, the line fully shown {shown:?} ms, gone {gone:?} ms after close");
                    run_still(&mut start, 200);
                }
                start.open(screen, ask());
                if let Some((_, d)) = real {
                    under(&start, d, backdrop.get());
                }
                let hwnd = start.hwnd().expect("Start's window");
                let mut rect = RECT::default();
                // SAFETY: our own window and a local rect.
                unsafe { GetWindowRect(hwnd, &mut rect).unwrap() };
                assert_eq!((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top), (x, y, w as i32, h as i32), "{name}");
                frames(&mut start, 700, if calm { &[30] } else { &[30, 60, 100, 160, 250] }, |ms| shoot(&format!("rise-{ms:03}ms")));
                // The app's fresh answer, the same.
                start.results("", quiet());
                run_still(&mut start, 300);
                shoot("quiet");
                // Checkpoint 1's install, made up: four dock pins, a desktop with
                // a Store app on it (named as the app names it from its app id),
                // the dial not linked, nothing typed.
                {
                    use super::super::data::{Desk, Dial, Network, Power, StartData};
                    let mut pins = sample_data().pins;
                    pins.truncate(4);
                    start.set_data(StartData {
                        pins,
                        desktops: vec![Desk { id: 1, name: "Desktop 1".into(), apps: vec!["Sample Chat".into(), "Zen".into(), "File Explorer".into()], current: true }, Desk { id: 2, name: "Desktop 2".into(), apps: Vec::new(), current: false }],
                        dial: Some(Dial { linked: false, battery: None, profile: "Work".into() }),
                        power: Some(Power { percent: 77, charging: false, minutes: None }),
                        network: Some(Network { name: "Home 5G".into(), bars: 4 }),
                        ..Default::default()
                    });
                    run_still(&mut start, 300);
                    shoot("install");
                }
                // A busy one: the sample side data, and "ter" typed.
                start.set_data(sample_data());
                for c in "ter".chars() {
                    // SAFETY: posting to Start's own window.
                    unsafe { PostMessageW(Some(hwnd), WM_CHAR, WPARAM(c as usize), LPARAM(0)).unwrap() };
                }
                run_still(&mut start, 60);
                start.results("ter", sample_rows());
                run_still(&mut start, 500);
                shoot("busy");
                // At rest, lively: the scan band passes down the main screen, every 7 s.
                for k in 0..4 {
                    run_still(&mut start, 500);
                    shoot(&format!("rest-{k}"));
                }
                for (key, what) in [(0x28usize, "down"), (0x28, "down-twice"), (0x09, "side")] {
                    // SAFETY: posting to Start's own window.
                    unsafe { PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key), LPARAM(0)).unwrap() };
                    run_still(&mut start, 400);
                    shoot(&format!("lit-{what}"));
                }
                start.close(Leave::Back);
                frames(&mut start, 300, if calm { &[20] } else { &[20, 50, 90, 140] }, |ms| shoot(&format!("sink-{ms:03}ms")));
            }));
            start.lose();
            // Each round's Start goes with its window, and the keyboard goes
            // back, so the next round's open hands back to the user's window
            // and hears nothing meant for this one (nightskyd has one Start).
            for hwnd in [backdrop.take(), start.hwnd()].into_iter().flatten() {
                // SAFETY: the test's own windows.
                let _ = unsafe { DestroyWindow(hwnd) };
            }
            if users != 0 {
                nightsky_win::focus::bring_forward(users);
            }
            run_for(&mut Start::new(theme.clone()), 100);
            if let Err(e) = outcome {
                std::panic::resume_unwind(e);
            }
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
        if users != 0 {
            nightsky_win::focus::bring_forward(users);
        }
    }
}

/// Milliseconds, stepping at 120 frames a second, for the sheet to stand
/// `to` of the way, for its power-on to lock on, and for a power-off from
/// rest to be gone.
fn timings(feel: Motion, to: f32) -> (f32, f32, f32) {
    set_feel(feel, false);
    let mut m = Machine::new();
    m.open(false);
    let mut t = 0.0;
    while m.up() < to {
        m.step(1.0 / 120.0);
        t += 1000.0 / 120.0;
        assert!(t < 2000.0);
    }
    let mut on = t;
    while m.moving() {
        m.step(1.0 / 120.0);
        on += 1000.0 / 120.0;
        assert!(on < 2000.0);
    }
    m.close(false);
    let mut gone = 0.0;
    while m.stage() != Stage::Closed {
        m.step(1.0 / 120.0);
        gone += 1000.0 / 120.0;
        assert!(gone < 2000.0);
    }
    set_feel(Motion::Snap, false);
    (t, on, gone)
}

/// It stands at once, stands still by 240 ms (locked on at 200, its impact back
/// at 233), and is gone within 140 ms, quicker than it opened, in every feel:
/// both keep real time.
#[test]
fn it_stands_at_once_stands_still_by_240_and_is_gone_within_140_ms_in_every_feel() {
    for feel in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
        let (stands, on, gone) = timings(feel, 1.0);
        assert_eq!(stands, 0.0, "{feel:?}: it stands from the first frame");
        assert!(on <= 240.0, "{feel:?}: still by 240 ms, not {on}");
        assert!(gone <= 140.0, "{feel:?}: gone within 140 ms, not {gone}");
        assert!(gone < on, "{feel:?}: the close is quicker than the open");
    }
}

/// The power-off only ever closes: the cut shuts toward the search line from
/// both edges, eased in, on whole pixels, each frame a little more, its beams
/// on its edges; then the one line shrinks to its middle and goes out. The
/// sheet never moves or sinks.
#[test]
fn the_power_off_only_ever_closes() {
    let (b, _) = sheet_on(2048.0, 1280.0, 1.25, Form::Clamp);
    let lay = style::of(nightsky_theme::StartStyle::Deck).layout(&b, &View::default());
    let line = boot::line_y(&lay);
    for feel in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
        set_feel(feel, false);
        let mut m = Machine::new();
        m.open(true);
        m.close(false);
        let reach = boot::reach(&b);
        // The line it closes to, as it lands: on a whole pixel.
        let line = boot::closing(boot::CLOSE_MS, line, reach, b.scale).cut.unwrap().0;
        assert!((((MARGIN + line) * b.scale) - ((MARGIN + line) * b.scale).round()).abs() < 1e-3, "the line on a pixel: {line}");
        let lit = |m: &Machine| m.lit(false, (0.0, 0.0), line, reach, b.scale);
        let mut last = lit(&m);
        assert_eq!(last.cut, Some(reach), "{feel:?}: it starts from all of it");
        let mut frames = Vec::new();
        while m.stage() != Stage::Closed {
            m.step(1.0 / 120.0);
            if m.stage() == Stage::Closed {
                // Hidden now.
                break;
            }
            assert_eq!(m.up(), 1.0, "{feel:?}: never sinks");
            assert_eq!(stand(&b), stand(&b), "{feel:?}: never moves");
            let now = lit(&m);
            let ((t0, z0), (t1, z1)) = (last.cut.unwrap(), now.cut.unwrap());
            assert!(t1 >= t0 && z1 <= z0 && t1 <= line && z1 >= line, "{feel:?}: {last:?} then {now:?}");
            for edge in [t1, z1].into_iter().filter(|e| *e != line) {
                let px = (MARGIN + edge) * b.scale;
                assert!((px - px.round()).abs() < 1e-3, "{feel:?}: the edge at {edge} is on a pixel");
            }
            if m.away_ms() < boot::SHUT_MS {
                assert_eq!(now.beams.map(|beam| beam.y), [t1, z1], "{feel:?}: the beams ride the edges");
            } else {
                assert_eq!((t1, z1), (line, line), "{feel:?}: shut at {}", m.away_ms());
                assert!(now.beams[0].wide <= last.beams[0].wide && now.beams[0].opacity <= last.beams[0].opacity, "{feel:?}: the line goes out");
            }
            frames.push((m.away_ms(), now));
            last = now;
        }
        // Eased in: halfway through the shutting, under half of it has shut.
        let (_, half) = frames.iter().find(|(ms, _)| *ms >= boot::SHUT_MS / 2.0).copied().unwrap();
        let (t, z) = half.cut.unwrap();
        assert!(z - t > 0.5 * (reach.1 - reach.0), "{feel:?}: eased in, {half:?}");
    }
    set_feel(Motion::Snap, false);
}

/// A sheet on one of the checked screens, and the screen.
fn sheet_on(sw: f32, sh: f32, scale: f32, form: Form) -> (SheetBox, Rect) {
    let s = Rect::new(0.0, 0.0, sw, sh);
    (sheet_box(s, scale, Some(sample_dock(s, form)), form), s)
}

/// The pool of short-lived parts' sprites: what's handed back is lent again
/// before anything new is made, and never more than its cap are out.
#[test]
fn the_pool_lends_hands_back_and_never_holds_more_than_its_cap() {
    use super::parts::Pool;
    let made = std::cell::Cell::new(0);
    let mut pool = Pool::new(3);
    let make = || {
        made.set(made.get() + 1);
        Some(made.get())
    };
    let a = pool.lend(make).unwrap();
    let b = pool.lend(make).unwrap();
    assert_eq!(pool.counts(), (2, 2, 2), "two out, two made");
    pool.give_back(a);
    assert_eq!(pool.counts(), (1, 2, 2), "one back and kept");
    let again = pool.lend(make).unwrap();
    assert_eq!(again, a, "the one handed back is lent again, nothing new made");
    let c = pool.lend(make).unwrap();
    assert_eq!(pool.counts(), (3, 3, 3));
    assert_eq!(pool.lend(make), None, "at its cap: nothing more");
    assert_eq!(made.get(), 3);
    for one in [b, c, again] {
        pool.give_back(one);
    }
    assert_eq!(pool.counts(), (0, 3, 3), "all back: none out, the peak three, three kept");
    // A move after another: the same three, round and round.
    for _ in 0..10 {
        let lent: Vec<_> = (0..3).map(|_| pool.lend(make).unwrap()).collect();
        lent.into_iter().for_each(|one| pool.give_back(one));
    }
    assert_eq!((made.get(), pool.counts()), (3, (0, 3, 3)));
    // One that can't be made isn't counted out.
    let mut none = Pool::<u8>::new(2);
    assert_eq!(none.lend(|| None), None);
    assert_eq!(none.counts(), (0, 0, 0));
}

/// A turn mixes like the rest of a look, adds when looks are laid over each
/// other, and is nothing in a light-only look.
#[test]
fn a_turn_mixes_adds_and_is_no_light() {
    use super::parts::Look;
    assert_eq!(Look::default().turn, 0.0);
    assert_eq!(Look::turned(0.0).mix(Look::turned(90.0), 0.5).turn, 45.0);
    assert_eq!(Look::turned(15.0).then(Look::turned(7.5)).turn, 22.5);
    assert_eq!(Look::turned(30.0).light_only().turn, 0.0);
}

/// Off screen a turned part is laid down turned about its middle, by its look,
/// by its turn loop and by both together, as the compositor turns a sprite: a
/// bar lying across stands upright at 90°.
#[test]
fn a_turned_part_is_composed_turned_about_its_middle() {
    use super::super::gfx::{Offscreen, rect};
    use super::parts::{Channel, Look, Loop, PartId, Parts, Stand};
    let mut off = Offscreen::new(100, 100, 1.0).unwrap();
    let bar = PartId::Own(200);
    let at = Rect::new(10.0, 45.0, 80.0, 10.0);
    // Where it shows: across, or upright.
    let shown = |off: &mut Offscreen, parts: &Parts| {
        let px = off
            .render(|g| {
                g.begin();
                parts.compose(g, Stand { x: 0.0, y: 0.0, wide: 1.0, sy: 1.0, width: 100.0, opacity: 1.0 });
            })
            .unwrap();
        let lit = |x: u32, y: u32| px[((y * 100 + x) * 4 + 3) as usize] > 200;
        let across = lit(15, 50) && lit(85, 50) && !lit(50, 15) && !lit(50, 85);
        let upright = lit(50, 15) && lit(50, 85) && !lit(15, 50) && !lit(85, 50);
        (across, upright)
    };
    let mut parts = Parts::default();
    parts.begin();
    parts.set(off.gfx(), bar, at, 1, |g| g.fill_round(rect(at.x, at.y, at.w, at.h), 0.0, 0xFFFFFF, 1.0));
    parts.end();
    assert_eq!(shown(&mut off, &parts), (true, false), "as drawn: across");
    parts.look(bar, Look::turned(90.0));
    assert_eq!(shown(&mut off, &parts), (false, true), "turned 90° by its look: upright, about its middle");
    parts.look(bar, Look::default());
    parts.set_loop(bar, Some(Loop { channel: Channel::Turn, from: 0.0, to: 360.0, period: 4.0, phase: 0.0, key: 1, steps: 0 }));
    parts.set_clock(1.0);
    assert_eq!(shown(&mut off, &parts), (false, true), "a quarter of the way round its loop");
    parts.set_clock(2.0);
    assert_eq!(shown(&mut off, &parts), (true, false), "half way round: across again");
    parts.look(bar, Look::turned(-90.0));
    assert_eq!(shown(&mut off, &parts), (false, true), "its look and its loop add");
    // In held steps: four a turn, so 1.9 s in (171°) it still stands at 90°.
    parts.look(bar, Look::default());
    parts.set_loop(bar, Some(Loop { channel: Channel::Turn, from: 0.0, to: 360.0, period: 4.0, phase: 0.0, key: 2, steps: 4 }));
    parts.set_clock(1.9);
    assert_eq!(shown(&mut off, &parts), (false, true), "held at its step");
}

/// Words never turn: in each built style, through the boot and every idle act,
/// Lively, no part with words on it has a turn in its look or a loop that turns
/// it, and no module turns. The machine's flap leaves carry words and are held
/// to it too. The check itself catches one that does.
#[test]
fn words_never_turn() {
    use std::collections::{HashMap, HashSet};

    use super::super::gfx::Offscreen;
    use super::parts::{Channel, Look, PartId, Parts};
    use super::style::{self, Life, heard, listen};
    let turning = |words: &HashSet<PartId>, parts: &Parts, looks: &HashMap<PartId, Look>| -> Vec<String> {
        let mut out = Vec::new();
        for (id, l) in looks {
            if l.turn != 0.0 && (words.contains(id) || matches!(id, PartId::Module(_))) {
                out.push(format!("{id:?} turned {}", l.turn));
            }
        }
        for id in words {
            if parts.loop_of(*id).is_some_and(|l| l.channel == Channel::Turn) {
                out.push(format!("{id:?} has a turning loop"));
            }
        }
        out
    };
    for &id in style::BUILT.iter() {
        let st = style::of(id);
        let home = if id == nightsky_theme::StartStyle::Tribunal { "sortie" } else { "graphite" };
        let mut t = nightsky_theme::resolve_for(home, &[], nightsky_theme::Mode::Dark).0;
        t.start_style = id;
        let t = std::sync::Arc::new(t);
        set_feel(t.motion, false);
        for (sw, sh, scale) in [(2048.0, 1280.0, 1.25), (1366.0, 768.0, 1.0)] {
            let (b, _) = sheet_on(sw, sh, scale, t.island_form);
            let mut off = Offscreen::new(64, 64, b.scale).unwrap();
            off.set_theme(t.clone());
            let mut view = sample_view();
            view.lively = true;
            let lay = st.layout(&b, &view);
            let mut parts = Parts::default();
            listen();
            draw_sheet(st, &mut parts, off.gfx(), &b, &view, &lay);
            // A machine part with words on it, a flap's leaf from the pool, counts too.
            let leaf = PartId::Brief(0);
            let cell = Rect::new(20.0, 20.0, 12.0, 22.0);
            let m = super::mech::Metal::of(&t);
            parts.set(off.gfx(), leaf, cell, 1, |g| super::mech::flap_in(g, &m, cell, "7", super::style::Type::mono(15.0), super::mech::Half::Top, m.ink, 0.0));
            let words: HashSet<PartId> = heard().into_iter().filter_map(|r| r.part).collect();
            assert!(words.len() > 5 && words.contains(&leaf), "{id:?}: the parts with words were found: {words:?}");
            // The check catches a part with words turned, the flap's leaf among them.
            let any = *words.iter().find(|&&w| w != leaf).unwrap();
            assert_eq!(turning(&words, &parts, &HashMap::from([(any, Look::turned(7.5))])).len(), 1);
            assert_eq!(turning(&words, &parts, &HashMap::from([(leaf, Look::turned(7.5))])).len(), 1);
            let mut failures = Vec::new();
            let mut m = Moments::default();
            m.open(false, st.open(&b, &view, &lay));
            for k in 0..120 {
                m.step(1.0 / 60.0);
                failures.extend(turning(&words, &parts, &m.looks(st, &b, &view, &parts, false, Life { open: k as f32 / 60.0, alert: None, click: None, level: None, run: None }, true)));
            }
            for act in st.acts(&b, &view, &lay) {
                let mut played = Moments::default();
                played.play(false, act.cues.clone());
                for k in 0..((act.ms / 1000.0 * 60.0) as usize + 10) {
                    played.step(1.0 / 60.0);
                    failures.extend(turning(&words, &parts, &played.looks(st, &b, &view, &parts, false, Life { open: 3.0 + k as f32 / 60.0, alert: None, click: None, level: None, run: None }, true)));
                }
            }
            failures.sort();
            failures.dedup();
            assert!(failures.is_empty(), "{id:?} at {sw}x{sh}: words turned: {failures:?}");
        }
    }
    set_feel(Motion::Snap, false);
}

#[test]
fn every_screen_renders_by_its_preview_name_in_every_form() {
    use super::super::tools::{START_SCREENS, StartShot, start_picture};
    // A theme of each form: clamp, shutter, elbow and vee.
    for (theme, light) in [("graphite", false), ("washi", true), ("bridge", true), ("mobile-suit", false)] {
        let mode = if light { "light" } else { "dark" };
        for (screen, (id, ..)) in START_SCREENS.iter().enumerate() {
            let moments: &[Option<u32>] = if screen == 0 { &[None, Some(0), Some(120)] } else { &[None] };
            for &at in moments {
                let name = format!("start-deck-{theme}-{mode}-{id}{}", at.map(|ms| format!("@{ms}")).unwrap_or_default());
                let shot = StartShot::parse(&name).unwrap_or_else(|| panic!("{name}"));
                assert_eq!((shot.name(), shot.screen, shot.at), (name.clone(), screen, at));
                let p = start_picture(&shot).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(p.pixels.len(), (p.w * p.h * 4) as usize);
                // Over half way up the sheet, in the middle: drawn on by 120 ms
                // (revealed by 200). At 0 ms only the line's band is lit: some
                // of the middle column, not all of it.
                let s = START_SCREENS[screen].3;
                let x = ((p.sheet.sheet.x + p.sheet.sheet.w / 2.0) * s) as u32;
                let backdrop = if light { [0xD2, 0xCA, 0xC6] } else { [0x30, 0x22, 0x1C] };
                let px = |y: u32| { let i = ((y * p.w + x) * 4) as usize; [p.pixels[i], p.pixels[i + 1], p.pixels[i + 2]] };
                if at == Some(0) {
                    let rows = ((p.sheet.sheet.y * s) as u32..((p.sheet.sheet.y + p.sheet.sheet.h) * s) as u32).filter(|&y| y < p.h);
                    let (lit, dark) = rows.fold((0, 0), |(l, d), y| if px(y) == backdrop { (l, d + 1) } else { (l + 1, d) });
                    assert!(lit > 0 && dark > 0, "{name}: the band lit, the rest still dark: {lit} lit, {dark} dark");
                } else {
                    let y = ((p.sheet.sheet.y + p.sheet.sheet.h * 0.6) * s) as u32;
                    assert_ne!(px(y), backdrop, "{name}: {:?}", px(y));
                }
                assert!(!p.sheet.narrow || *id == "portrait@150", "{name}");
            }
        }
    }
}

#[test]
fn a_preview_name_says_its_style_theme_look_screen_and_moment() {
    use super::super::tools::StartShot;
    use nightsky_theme::StartStyle;
    let shot = |name: &str| StartShot::parse(name).map(|s| (s.style, s.theme, s.light, super::super::tools::START_SCREENS[s.screen].0, s.at));
    assert_eq!(shot("start-deck-graphite-dark-1366"), Some((StartStyle::Deck, "graphite".into(), false, "1366", None)));
    assert_eq!(shot("start-orbit-mobile-suit-light-1920@125@200.png"), Some((StartStyle::Orbit, "mobile-suit".into(), true, "1920@125", Some(200))));
    // A number after a screen with no scale of that name is a moment.
    assert_eq!(shot("start-hive-glitch-dark-1920@200"), Some((StartStyle::Hive, "glitch".into(), false, "1920", Some(200))));
    assert_eq!(shot("start-folding-off-world-light-portrait@150"), Some((StartStyle::Folding, "off-world".into(), true, "portrait@150", None)));
    assert_eq!(shot("start-tribunal-sortie-dark-2560x1600@125@90"), Some((StartStyle::Tribunal, "sortie".into(), false, "2560x1600@125", Some(90))));
    for junk in ["deck-graphite-dark-1366", "start-nope-graphite-dark-1366", "start-deck-graphite-dim-1366", "start-deck-graphite-dark-1024", "start-deck--dark-1366", "start-deck-graphite-dark-1366@soon"] {
        assert_eq!(shot(junk), None, "{junk}");
    }
}

#[test]
fn each_part_is_drawn_once_and_again_only_when_what_it_shows_changes() {
    use super::super::gfx::Offscreen;
    let off = Offscreen::new(64, 64, 1.0).unwrap();
    let (b, _) = sheet_on(1920.0, 1080.0, 1.0, Form::Clamp);
    let mut parts = Parts::default();
    let mut view = sample_view();
    let draw_parts = |parts: &mut Parts, g: &super::super::gfx::Gfx, b: &SheetBox, view: &View| draw_sheet(&style::Placeholder, parts, g, b, view, &style::Placeholder.layout(b, view));
    assert!(draw_parts(&mut parts, off.gfx(), &b, &view));
    assert_eq!(parts.drawn, 8, "the body, crown, line, caret, results, now, clock and around");
    assert!(!draw_parts(&mut parts, off.gfx(), &b, &view), "nothing changed, nothing drawn");
    assert_eq!(parts.drawn, 8);
    view.seconds = 8;
    assert!(draw_parts(&mut parts, off.gfx(), &b, &view));
    assert_eq!(parts.drawn, 9, "a second later only the clock");
    view.line.push('t');
    draw_parts(&mut parts, off.gfx(), &b, &view);
    assert_eq!(parts.drawn, 11, "typing draws the line and moves the caret");
    view.rows.truncate(2);
    draw_parts(&mut parts, off.gfx(), &b, &view);
    assert_eq!(parts.drawn, 12, "what's found for it is drawn when it comes");
    let mut side = view.side.data.as_ref().clone();
    side.weather = Some("12° Fog".into());
    view.side.take(side);
    draw_parts(&mut parts, off.gfx(), &b, &view);
    assert_eq!(parts.drawn, 14, "new side data draws the two sides");
    // On a narrow sheet the sides go.
    let (narrow, _) = sheet_on(960.0, 1707.0, 1.5, Form::Clamp);
    parts.clear();
    draw_parts(&mut parts, off.gfx(), &narrow, &view);
    assert!(!parts.has(PartId::Now) && !parts.has(PartId::Around) && parts.has(PartId::Line));
}

#[test]
fn lively_draws_on_the_card_and_calm_or_a_failed_card_on_the_shared_renderer() {
    use super::super::surface::{Device, start_device};
    assert!(start_device(false, false) == Device::Card);
    assert!(start_device(true, false) == Device::Shared);
    assert!(start_device(false, true) == Device::Shared);
    assert!(start_device(true, true) == Device::Shared);
}

/// The sheet at 1366 x 768 as a picture in Graphite, `at` ms into opening
/// (none: at rest) in the feel set now, with the caret on or off.
pub(crate) fn picture(style: &dyn Style, b: &SheetBox, screen: Rect, view: &View, at: Option<f32>, caret: bool) -> Vec<u8> {
    use super::super::gfx::Offscreen;
    let mut off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
    off.set_theme(std::sync::Arc::new(super::super::gfx::in_our_fonts(nightsky_theme::by_id("graphite"))));
    render(&mut off, style, b, screen, view, at, caret, 0x1C2230).unwrap()
}

/// The smallest box holding every pixel that differs, as (left, top, right, bottom).
pub(crate) fn differs(a: &[u8], b: &[u8], w: u32) -> Option<(u32, u32, u32, u32)> {
    let mut out: Option<(u32, u32, u32, u32)> = None;
    for (i, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate() {
        if p != q {
            let (x, y) = (i as u32 % w, i as u32 / w);
            out = Some(out.map_or((x, y, x, y), |(l, t, r, bt)| (l.min(x), t.min(y), r.max(x), bt.max(y))));
        }
    }
    out
}

#[test]
fn calm_draws_no_motion_only_the_clock_ticks() {
    set_feel(Motion::Glide, true);
    let (b, screen) = sheet_on(1366.0, 768.0, 1.0, Form::Clamp);
    let mut m = Machine::new();
    m.open(true);
    let opened = std::time::Instant::now();
    let mut view = sample_view();
    let mut frames = Vec::new();
    let mut last = 0.0;
    for at in [0.0, 16.0, 300.0, 1000.0] {
        m.step((at - last) / 1000.0);
        last = at;
        assert!(!m.moving(), "calm: nothing moves, so no frames are asked for");
        view.seconds = if at >= 1000.0 { 8 } else { 7 };
        let now = opened + std::time::Duration::from_millis(at as u64);
        frames.push(picture(&style::Placeholder, &b, screen, &view, Some(at), caret_shown(false, opened, now)));
        // Nothing wakes it between the clock's ticks.
        assert_eq!(blink_turns(false, opened, now), None);
    }
    set_feel(Motion::Snap, false);
    assert!(frames[0] == frames[1] && frames[1] == frames[2], "complete and still from the first frame");
    let (l, t, r, bt) = differs(&frames[2], &frames[3], 1366).expect("the clock ticked");
    let clock = body::clock_rect(&b).unwrap();
    let inside = |x: u32, y: u32| (x as f32) >= b.sheet.x + clock.x - 1.0 && (x as f32) <= b.sheet.x + clock.right() + 1.0 && (y as f32) >= b.sheet.y + clock.y - 1.0 && (y as f32) <= b.sheet.y + clock.bottom() + 1.0;
    assert!(inside(l, t) && inside(r, bt), "only the clock changed: {:?} against {clock:?} on the sheet at ({}, {})", (l, t, r, bt), b.sheet.x, b.sheet.y);
}

#[test]
fn lively_at_rest_looks_just_as_calm_does() {
    let (b, screen) = sheet_on(1366.0, 768.0, 1.0, Form::Shutter);
    set_feel(Motion::Heavy, false);
    let mut lively = Machine::new();
    lively.open(false);
    while lively.moving() {
        lively.step(1.0 / 120.0);
    }
    set_feel(Motion::Heavy, true);
    let mut calm = Machine::new();
    calm.open(true);
    set_feel(Motion::Snap, false);
    assert_eq!(lively.up(), calm.up());
    let view = sample_view();
    set_feel(Motion::Heavy, false);
    let lively = picture(&style::Placeholder, &b, screen, &view, None, true);
    set_feel(Motion::Heavy, true);
    let calm = picture(&style::Placeholder, &b, screen, &view, None, true);
    set_feel(Motion::Snap, false);
    assert!(lively == calm);
}

#[test]
fn idle_life_rests_on_battery_saver_unless_settings_keeps_it_going() {
    // (calm, battery saver, lively on battery) -> idle life
    for (calm, saver, kept, lives) in [
        (false, false, false, true),
        (false, true, false, false),
        (false, true, true, true),
        (false, false, true, true),
        (true, false, false, false),
        (true, true, true, false),
    ] {
        assert_eq!(idle_life(calm, saver, kept), lives, "calm {calm}, saver {saver}, kept {kept}");
    }
    // And the open Start reads it: on battery saver the caret holds still,
    // unless Settings keeps it lively.
    let mut start = opened();
    start.calm = false;
    start.saver = true;
    assert!(!start.idle_life());
    assert_eq!(blink_turns(start.idle_life(), start.typed_at, Instant::now()), None);
    start.lively_on_battery = true;
    assert!(start.idle_life());
}

#[test]
fn the_caret_blinks_only_with_idle_life_and_from_the_last_key() {
    let t0 = std::time::Instant::now();
    let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
    // Idle life: shown, hidden, shown again, each for its blink.
    assert!(caret_shown(true, t0, at(0)) && caret_shown(true, t0, at(500)));
    assert!(!caret_shown(true, t0, at(600)) && caret_shown(true, t0, at(1100)));
    assert_eq!(blink_turns(true, t0, at(100)), Some(at(530)));
    assert_eq!(blink_turns(true, t0, at(600)), Some(at(1060)));
    // Calm or battery saver: steady, and nothing to wake for.
    assert!(caret_shown(false, t0, at(600)));
    assert_eq!(blink_turns(false, t0, at(600)), None);
}

/// Start opened as far as its keys, pointer and dial go: no window, no
/// graphics, standing on a 1920 × 1080 screen's dock.
fn opened() -> Start {
    let mut start = Start::new(std::sync::Arc::new(nightsky_theme::by_id("graphite")));
    let s = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    start.sheet = Some(sheet_box(s, 1.25, Some(sample_dock(s, Form::Clamp)), Form::Clamp));
    start.calm = true;
    start.machine.open(true);
    start.heard = Instant::now();
    start.refresh_rows();
    START_KEYS.with(|k| k.borrow_mut().clear());
    start
}

fn post(keys: &[StartKey]) {
    START_KEYS.with(|k| k.borrow_mut().extend_from_slice(keys));
}

#[test]
fn keys_that_came_before_a_frame_are_in_the_line_that_frame_draws() {
    let mut start = opened();
    // Typed while it rose, before its turn came: taken first, then drawn.
    post(&[StartKey::Char('s'), StartKey::Char('t'), StartKey::Char('e'), StartKey::Char('\u{8}'), StartKey::Char('e')]);
    assert!(start.turn(Instant::now()), "the line changed");
    assert_eq!((start.view.line.as_str(), start.input.line.as_str()), ("ste", "ste"));
    // Esc twice: cleared, then closed.
    post(&[StartKey::Char('\u{1b}')]);
    start.turn(Instant::now());
    assert!(start.is_open() && start.view.line.is_empty());
    post(&[StartKey::Char('\u{1b}')]);
    start.turn(Instant::now());
    assert!(!start.is_open());
}

#[test]
fn enter_a_click_and_the_menu_are_handed_on_to_be_carried_out() {
    let mut start = opened();
    start.rows = input::Counts([2, 6, 0]).into();
    post(&[StartKey::Down { vk: 0x28, ctrl: false, shift: false }, StartKey::Down { vk: 0x0D, ctrl: true, shift: true }, StartKey::Down { vk: 0x5D, ctrl: false, shift: false }]);
    start.turn(Instant::now());
    let second = Spot { group: input::Group::Centre, at: 1 };
    assert_eq!(start.take_chosen(), [Did::Run(second, true), Did::Menu(second)]);
    assert!(start.take_chosen().is_empty(), "once");
}

#[test]
fn the_dial_drives_it_and_back_clears_then_closes() {
    let mut start = opened();
    start.rows = input::Counts([3, 5, 2]).into();
    assert!(start.nav(Nav::Turn(true)));
    assert!(start.nav(Nav::Panel(true)));
    assert_eq!(start.input.spot, Spot { group: input::Group::Around, at: 0 });
    assert!(!start.nav(Nav::Click), "a run draws nothing itself");
    assert_eq!(start.take_chosen(), [Did::Run(Spot { group: input::Group::Around, at: 0 }, false)]);
    post(&[StartKey::Char('a')]);
    start.turn(Instant::now());
    assert!(start.nav(Nav::Back));
    assert!(start.is_open() && start.view.line.is_empty(), "the line is cleared first");
    start.nav(Nav::Back);
    assert!(!start.is_open(), "then it closes");
    assert!(!start.nav(Nav::Turn(true)), "closed, it hears nothing");
}

#[test]
fn left_alone_for_45_seconds_it_closes() {
    assert_eq!(IDLE_CLOSE, Duration::from_secs(45));
    let mut start = opened();
    let now = Instant::now();
    start.heard = now - Duration::from_secs(44);
    start.turn(now);
    assert!(start.is_open(), "not yet");
    assert!(start.wake_at().is_some_and(|at| at <= now + Duration::from_secs(1)), "it wakes for it");
    // Anything heard starts the wait again: a key, the pointer, the dial.
    for heard in [StartKey::Char('a'), StartKey::Pointer { x: 400, y: 300 }] {
        start.heard = now - Duration::from_secs(44);
        post(&[heard]);
        start.turn(now);
        assert!(start.heard > now - Duration::from_secs(1), "{heard:?}");
    }
    start.heard = now - Duration::from_secs(44);
    start.nav(Nav::Turn(true));
    assert!(start.heard > now - Duration::from_secs(1), "the dial");
    start.heard = now - Duration::from_secs(45);
    start.turn(now);
    assert!(!start.is_open(), "45 s with nothing: gone");
}

/// Closed halfway through a flip or while music plays, it leaves no time
/// behind: nothing looks at them while it's shut, so the island's thread had
/// something overdue, and never slept, until the next open.
#[test]
fn closing_leaves_nothing_overdue() {
    for calm in [true, false] {
        for at_once in [true, false] {
            let mut start = opened();
            start.flips.push((1, "12".into(), Instant::now()));
            start.level = Some((0.5, Instant::now()));
            start.calm = calm;
            if at_once {
                start.close_now(Leave::Back);
            } else {
                start.close(Leave::Back);
                assert!(start.flips.is_empty() || start.wake_at().is_none_or(|at| at > Instant::now() + LEVEL_EVERY), "sinking, neither wakes it");
            }
            let asked = Instant::now();
            while start.moving() && asked.elapsed() < Duration::from_secs(5) {
                start.turn(Instant::now());
                start.step(0.016);
            }
            assert!(!start.is_open() && !start.moving(), "shut");
            std::thread::sleep(LEVEL_EVERY + Duration::from_secs_f32(FLIP_MS / 1000.0) * 2);
            start.turn(Instant::now());
            assert!(start.wake_at().is_none_or(|at| at > Instant::now()), "nothing overdue (calm {calm}, at once {at_once})");
        }
    }
}

#[test]
fn the_pointer_is_read_where_the_sheet_stands_in_its_window() {
    let mut start = opened();
    let b = start.sheet.unwrap();
    let px = |x: f32, y: f32| ((x * b.scale) as i32, (y * b.scale) as i32);
    // The window's pixels: the sheet starts a margin in.
    let line = start.lay.line;
    let (lx, ly) = px(MARGIN + line.x + 20.0, MARGIN + line.y + 10.0);
    assert_eq!(start.point(lx, ly), Point::Line);
    let (mx, my) = px(MARGIN / 2.0, MARGIN / 2.0);
    assert_eq!(start.point(mx, my), Point::Outside, "the margin round the sheet");
    let (sx, sy) = px(MARGIN + 30.0, MARGIN + b.sheet.h - 30.0);
    assert_eq!(start.point(sx, sy), Point::Sheet);
    // A row is found under the pointer: hovering highlights it.
    let row = Spot { group: input::Group::Centre, at: 1 };
    let r = Rect::new(line.x, line.bottom() + 50.0, line.w, 36.0);
    start.set_rows(input::Counts([0, 4, 0]), vec![(row, r)]);
    let (rx, ry) = px(MARGIN + r.x + 5.0, MARGIN + r.y + 5.0);
    post(&[StartKey::Pointer { x: rx, y: ry }]);
    assert!(start.turn(Instant::now()));
    assert_eq!(start.input.spot, row);
    // A click on it runs it; a click in the margin puts Start away.
    post(&[StartKey::Press { x: rx, y: ry, right: false }]);
    start.turn(Instant::now());
    assert_eq!(start.take_chosen(), [Did::Run(row, false)]);
    post(&[StartKey::Press { x: mx, y: my, right: false }]);
    start.turn(Instant::now());
    // Running the row plays its Run: the close waits for it.
    let asked = Instant::now();
    while start.is_open() && asked.elapsed() < std::time::Duration::from_millis(400) {
        start.turn(Instant::now());
        start.step(0.016);
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    assert!(!start.is_open() || start.closing_at.is_some(), "put away once the Run lets it");
}

/// The pointer resting on Start asks for the card, and no open may follow:
/// it's kept from then on as after a close, and goes as it does. Long closed,
/// it was let go again at once and made anew at every move; never closed, it
/// never went.
#[test]
fn a_card_made_for_a_hover_stays_a_while_and_goes() {
    let Ok(card) = super::super::gfx::CardDue::start().wait() else { return };
    let mut start = Start::new(std::sync::Arc::new(nightsky_theme::by_id("graphite")));
    start.card = Some(card);
    // Times ahead, not back: a PC just started has no time six minutes ago.
    let began = Instant::now();
    let now = began + CARD_AFTER * 2;
    for closed in [Some(began), None] {
        start.closed_at = closed;
        start.warmed_at = None;
        start.warm();
        assert!(start.warmed_at.is_some(), "the hover counts");
        start.warmed_at = Some(now);
        start.turn(now);
        assert!(start.card.is_some(), "there for the open the hover announces");
        assert!(start.wake_at().is_some_and(|at| at > now + CARD_AFTER - Duration::from_secs(5)), "the loop sleeps till it goes");
    }
    // Open, it stays however long that is.
    let mut open = opened();
    std::mem::swap(&mut open.card, &mut start.card);
    open.warmed_at = start.warmed_at;
    assert!(open.card_goes_at().is_none());
    std::mem::swap(&mut open.card, &mut start.card);
    start.turn(now + CARD_AFTER);
    assert!(start.card.is_none() && start.wake_at().is_none(), "gone, and nothing left to wake for");
}

/// Start got ready and never opened: its graphics go after two minutes and
/// its card after six, with nothing left holding the card's renderer.
/// Prints what the driver still has. `cargo test -p nightsky-daemon --
/// --ignored --nocapture the_card_goes_with_nothing_holding_it`.
#[test]
#[ignore = "makes a hidden window and a graphics device; prints what's left"]
fn the_card_goes_with_nothing_holding_it() {
    use crate::vram;
    let _queue = super::super::gfx::dispatcher_queue();
    let theme = std::sync::Arc::new(nightsky_theme::by_id("graphite"));
    // SAFETY: a plain query.
    let screen = unsafe { windows::Win32::Graphics::Gdi::MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
    let _shared = super::super::gfx::Offscreen::new(8, 8, 1.0);
    // The two devices Project Night Sky has besides: window motion's and the wallpaper's.
    let others: Vec<_> = (0..std::env::var("NIGHTSKY_OTHERS").ok().and_then(|n| n.parse().ok()).unwrap_or(0)).map(|_| super::super::gfx::CardDue::start().wait().unwrap()).collect();
    let mut start = Start::new(theme.clone());
    println!("before: {} threads, {} other devices", vram::threads(), others.len());
    let ask = || Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: IDLE_CLOSE, lively_on_battery: false };
    let t = Instant::now();
    while !start.prepare(screen, ask()) && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    while start.preparing() {
        start.turn(Instant::now());
    }
    let (holders, card) = {
        let (holders, device) = start.card.as_ref().expect("a graphics card").holders();
        (holders, vram::card(device))
    };
    println!("ready: {} hold it, {:.0} MB, {} threads", holders(), vram::used(&card), vram::threads());
    // As if closed that long ago.
    let now = Instant::now();
    start.closed_at = now.checked_sub(RELEASE_AFTER);
    start.turn(now);
    println!("its graphics gone: {} hold it, {:.0} MB, {} threads", holders(), vram::used(&card), vram::threads());
    start.closed_at = now.checked_sub(CARD_AFTER);
    start.warmed_at = start.closed_at;
    start.turn(now);
    std::thread::sleep(Duration::from_secs(2));
    println!("the card gone: {} hold it, {:.0} MB, {} threads", holders(), vram::used(&card), vram::threads());
    assert_eq!(holders(), 0);
}

/// The dial's open is a cold one: nothing warmed the graphics card first. It
/// must not wait the 50 to 150 ms the card takes to start, so it gets no card
/// at once (it draws on the shared renderer). Nor is the card made while it's
/// open (that stalled the power-on): it's made for the next open once this one
/// has been closed [`CARD_LATER`].
#[test]
fn a_cold_open_never_waits_for_the_graphics_card() {
    let mut start = Start::new(std::sync::Arc::new(nightsky_theme::by_id("graphite")));
    start.calm = false;
    let asked = Instant::now();
    let card = start.card_for_open().is_some();
    let took = asked.elapsed();
    assert!(!card, "no card yet: the first frame is drawn without it");
    assert!(took < Duration::from_millis(20), "asking for the card waits for nothing: {took:?}");
    assert!(start.card_due.is_none() && start.card_later, "not made while it's open, but later");
    // Closed a moment ago: not yet. Closed long enough: it's made, and wakes the loop for it.
    let now = Instant::now();
    start.closed_at = Some(now);
    start.turn(now);
    assert!(start.card_due.is_none(), "not through the power-off");
    assert!(start.wake_at().is_some_and(|at| at <= now + CARD_LATER), "the loop wakes for it");
    start.closed_at = now.checked_sub(CARD_LATER);
    start.turn(now);
    assert!(!start.card_later, "asked for once");
    let due = start.card_due.take().expect("the card is being made once it has closed");
    // Made, it's there for the next open (or, with no card in this PC, never asked for again).
    match due.wait() {
        Ok(card) => {
            start.card = Some(card);
            assert!(start.card_for_open().is_some(), "the next open draws on the card");
        }
        Err(_) => {
            start.card_failed = true;
            assert!(start.card_for_open().is_none());
            assert!(start.card_due.is_none(), "a PC with no card doesn't ask again");
        }
    }
    // Calm never asks for one.
    let mut calm = Start::new(std::sync::Arc::new(nightsky_theme::by_id("graphite")));
    calm.calm = true;
    assert!(calm.card_for_open().is_none() && calm.card_due.is_none());
}

#[test]
fn chosen_rows_and_side_items_go_where_they_are_carried_out() {
    use super::super::{DockCommand, MediaCommand};
    use data::{Sent, StartCommand};
    use input::Group;
    let mut start = opened();
    start.set_data(data::sample_data());
    // What plays comes from what the island hears, not from the app.
    assert!(start.view.side.data.playing.is_none());
    let np = super::super::NowPlaying { title: "Song".into(), artist: "Band".into(), app: "Player".into(), playing: true, position: None, duration: None, art: None };
    start.hear(&super::super::Show::Media(Some(np)));
    assert_eq!(start.view.side.data.playing.as_ref().map(|p| p.title.as_str()), Some("Song"));
    // Typing asks the app; what it finds fills the centre, the top hit lit.
    post(&[StartKey::Char('t')]);
    start.turn(Instant::now());
    assert_eq!(start.said(), [Sent::Start(StartCommand::Query("t".into()))]);
    start.results("t", data::sample_rows());
    assert_eq!(start.view.selected, Some(0));
    let (now, around) = (start.view.side.data.now_actions(), start.view.side.data.around_actions());
    assert_eq!(start.rows.counts, [now.len(), 5 + start.lay.pins, around.len()], "the groups hold what's found, the pins and the sides' items");
    start.results("old", Vec::new());
    assert_eq!(start.view.rows.len(), 5, "rows for an older line are left");
    // Ctrl+Shift+Enter on the second row; the dial into NOW; a press there.
    post(&[StartKey::Down { vk: 0x28, ctrl: false, shift: false }, StartKey::Down { vk: 0x0D, ctrl: true, shift: true }]);
    start.turn(Instant::now());
    let at = |list: &[(String, data::SideAct)], want: &str| list.iter().position(|(label, _)| label == want).unwrap_or_else(|| panic!("{want} in {list:?}"));
    let spot = |group, at| Spot { group, at };
    start.chosen.push(Did::Run(spot(Group::Now, at(&now, "Sam is calling: Decline")), false));
    start.chosen.push(Did::Run(spot(Group::Now, at(&now, "Pause")), false));
    start.chosen.push(Did::Run(spot(Group::Around, at(&around, "Join Stand-up")), false));
    start.chosen.push(Did::Run(spot(Group::Around, 999), false));
    start.chosen.push(Did::Menu(spot(Group::Centre, 0)));
    assert_eq!(
        start.said(),
        [
            Sent::Start(StartCommand::Run { line: "t".into(), row: 1, admin: true }),
            Sent::Dock(DockCommand::Act("call:sample".into(), 1)),
            Sent::Media(MediaCommand::Toggle),
            Sent::Start(StartCommand::Open("https://example.com/standup".into())),
        ]
    );
    // On a side, no row of what's found is lit.
    assert!(start.nav(Nav::Panel(false)));
    assert_eq!(start.view.selected, None);
}

/// The dock's pins in the pinned row run as the dock runs them: by their
/// spot after the rows shown (the dial, the pointer, Enter), and by Alt and
/// their number.
#[test]
fn a_pin_runs_from_its_place_in_the_row_and_from_alt_and_its_number() {
    use data::{Sent, StartCommand};
    use input::Group;
    let mut start = opened();
    let mut d = data::sample_data();
    d.needs.clear();
    start.set_data(d);
    assert_eq!(start.lay.pins, 8, "a tall sheet shows the dock's first 8 pins");
    let from = start.lay.spots.iter().filter(|(s, _)| s.group == Group::Centre).count() - start.lay.pins;
    let (now, around) = (start.view.side.data.now_actions().len(), start.view.side.data.around_actions().len());
    assert_eq!(start.rows.counts, [now, from + 8, around], "the centre is the rows shown, then the pins");
    start.chosen.push(Did::Run(Spot { group: Group::Centre, at: from + 2 }, false));
    assert_eq!(start.said(), [Sent::Start(StartCommand::Pin("files".into()))]);
    // Alt+1 runs the first; Alt+9 is no pin.
    post(&[StartKey::Alt(0x31), StartKey::Alt(0x39)]);
    start.turn(Instant::now());
    assert_eq!(start.said(), [Sent::Start(StartCommand::Pin("zen".into()))]);
}

/// An open has what nothing typed shows, and the dock's pins, from its first
/// frame, and its power-on reveals them with the rest (they stand drawn from
/// the first frame, and no cue of their own hides them): they don't pop in when
/// the app's answer comes, a moment after the main screen opened. The app sends
/// what nothing typed finds as Start closes, and Start keeps it.
#[test]
fn an_open_has_its_rows_and_pins_from_its_first_frame() {
    use data::Row;
    use nightsky_search::Kind;
    let row = |title: &str| Row { kind: Kind::App, title: title.into(), subtitle: "Pinned app".into(), icon: None };
    let mut start = opened();
    let mut d = data::sample_data();
    d.needs.clear();
    start.set_data(d);
    start.results("", vec![row("Old"), row("Older")]);
    start.close_now(Leave::Back);
    // Closed, it hears what nothing typed finds now, and keeps it.
    let now = vec![row("File Explorer"), row("Zen Browser"), row("Code"), row("Notes"), row("Mail")];
    start.results("", now.clone());
    start.ready_to_open();
    assert_eq!(start.view.rows, now, "the rows are there as it opens");
    assert_eq!(start.lay.pins, 8, "and the pins");
    let b = start.sheet.unwrap();
    let cues = start.style().open(&b, &start.view, &start.lay);
    // As modules, each stands with the module holding it (the main screen),
    // and the one cut reveals it by 180 ms.
    let mods = start.style().modules(&b, &start.view, &start.lay);
    for (part, what) in [(PartId::Own(105), "the tiles"), (PartId::Own(107), "the pinned row")] {
        let by = mods.iter().find(|m| !m.is_whole() && m.parts.contains(&part)).map(|m| PartId::Module(m.id));
        assert!(by.is_some(), "{what} in a module");
        assert!(!cues.iter().any(|c| (c.part == part || Some(c.part) == by) && c.from.opacity < 1.0), "nothing fades {what} in");
        assert!(!cues.iter().any(|c| (c.part == part || Some(c.part) == by) && (c.from.dx, c.from.dy) != (c.to.dx, c.to.dy)), "nothing moves {what} in");
    }
    let band = boot::band(&start.lay, &start.view);
    assert!(boot::opening(boot::REVEAL_MS, band, boot::reach(&b), b.scale).cut.is_none(), "all of it revealed by 180 ms");
}

/// A pointer resting where Start opens lights nothing: Windows says it moved
/// there as the window appears under it, but it never moved. The highlight
/// opens on the top hit; a real move over an item lights it, and a click
/// works wherever it lands.
#[test]
fn a_pointer_resting_where_start_opens_lights_nothing_until_it_moves() {
    use input::Group;
    let mut start = opened();
    start.set_data(data::sample_data());
    start.results("", data::sample_rows());
    assert_eq!(start.view.spot, Spot { group: Group::Centre, at: 0 }, "the top hit is lit");
    // Over a side item, in the window's pixels (the sheet is all the way up).
    let b = start.sheet.unwrap();
    let (spot, r) = *start.lay.spots.iter().rev().find(|(s, _)| s.group == Group::Now).expect("a side item");
    let at = (((r.x + r.w / 2.0 + MARGIN) * b.scale) as i32, ((r.y + r.h / 2.0 + MARGIN) * b.scale) as i32);
    start.rest_pointer(Some(at));
    post(&[StartKey::Pointer { x: at.0, y: at.1 }]);
    start.turn(Instant::now());
    assert_eq!(start.view.spot, Spot { group: Group::Centre, at: 0 }, "a pointer resting as it opens lights nothing");
    post(&[StartKey::Pointer { x: at.0 + 2, y: at.1 }]);
    start.turn(Instant::now());
    assert_eq!(start.view.spot, spot, "a real move over the item lights it");
}

/// Nor does it hush idle life: Windows saying the pointer is where it rested,
/// or saying again where it already was, isn't input, so the acts still come as
/// timed. A real move is.
#[test]
fn a_pointer_resting_where_start_opens_is_not_input() {
    let mut start = opened();
    let b = start.sheet.unwrap();
    let at = (((b.sheet.w / 2.0 + MARGIN) * b.scale) as i32, ((40.0 + MARGIN) * b.scale) as i32);
    start.rest_pointer(Some(at));
    let quiet = start.heard;
    post(&[StartKey::Pointer { x: at.0, y: at.1 }]);
    start.turn(Instant::now());
    assert_eq!(start.heard, quiet, "a pointer resting as it opens isn't heard");
    post(&[StartKey::Pointer { x: at.0 + 2, y: at.1 }]);
    start.turn(Instant::now());
    assert!(start.heard > quiet, "a real move is");
    // Windows says it again, unmoved, as what's under it changes: not input either.
    let moved = start.heard;
    std::thread::sleep(std::time::Duration::from_millis(5));
    post(&[StartKey::Pointer { x: at.0 + 2, y: at.1 }]);
    start.turn(Instant::now());
    assert_eq!(start.heard, moved, "the pointer said again where it is isn't heard");
}

/// What Windows' compositor can do for Start: the facts the module engine is built on,
/// measured. Each check opens one window of its own, which never takes the keyboard, for a
/// few seconds, and captures only that window. Run by hand, one at a time: `cargo test -p
/// nightsky-daemon --release spike -- --ignored --nocapture --test-threads=1`, with
/// `NIGHTSKY_SPIKE_SHOT=<dir>` to keep the perspective pictures.
mod spike {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use windows::Foundation::TimeSpan;
    use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::UI::Composition::{
        AnimationIterationBehavior, CompositionBrush, CompositionEasingFunction, CompositionPathGeometry, Compositor, ScalarKeyFrameAnimation, SpriteVisual, Vector3KeyFrameAnimation,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::DirectComposition::{COMPOSITION_FRAME_ID_COMPLETED, COMPOSITION_FRAME_STATS, COMPOSITION_TARGET_ID, DCompositionGetFrameId, DCompositionGetStatistics, DCompositionGetTargetStatistics};
    use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DWMWA_TRANSITIONS_FORCEDISABLED, DwmGetCompositionTimingInfo, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Dxgi::IDXGISurface;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, QueryPerformanceFrequency,
    };
    use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WNDCLASSW,
        WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::{HSTRING, Interface, w};
    use windows_numerics::{Matrix4x4, Vector3};

    use super::super::super::gfx::{CardDue, Gfx, Glass, Mat, Sprite, dispatcher_queue, rect};
    use super::super::super::pacer::Pacer;

    /// One check at a time: two windows measured at once would measure each other.
    static ONE: Mutex<()> = Mutex::new(());

    unsafe extern "system" fn plain(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: default handling for the test's own window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// A window of the test's own, composed as Start's is and over everything,
    /// that never takes the keyboard, shown at once with no fade. Taken down
    /// when dropped.
    struct Own(HWND);

    impl Own {
        fn at(x: i32, y: i32, w: i32, h: i32) -> Self {
            // SAFETY: a window of the test's own, made and shown on this thread.
            unsafe {
                let instance = GetModuleHandleW(None).unwrap();
                let class = w!("NightSky-compositor-spike");
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
                let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, class, w!("Project Night Sky compositor spike"), WS_POPUP, x, y, w, h, None, None, Some(instance.into()), None).unwrap();
                let off = windows::core::BOOL(1);
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&off as *const windows::core::BOOL).cast(), size_of::<windows::core::BOOL>() as u32);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                Self(hwnd)
            }
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            // SAFETY: the test's own window.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    /// Per-monitor aware as nightskyd is: the main screen in pixels, and its scale.
    fn screen() -> (RECT, f32) {
        // SAFETY: as nightskyd's main does, then plain queries with initialised out structs.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
            let (mut dx, mut dy) = (0, 0);
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).unwrap();
            (info.rcMonitor, dx as f32 / 96.0)
        }
    }

    fn front() -> isize {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() }.0 as isize
    }

    /// Says whether the window in front is still the one that was there.
    fn focus_kept(before: isize) {
        let now = front();
        println!("the window in front: {} ({before:#x} before, {now:#x} after)", if now == before { "unchanged" } else { "CHANGED (the user may have switched)" });
    }

    /// Drawing for `own` on the graphics card, as a lively Start has it.
    fn parts(own: &Own, w: u32, h: u32, scale: f32) -> Gfx {
        let card = CardDue::start().wait().expect("the graphics card");
        Gfx::for_parts(own.0, w, h, scale, Some(&card)).expect("a window of parts")
    }

    fn pump() {
        let mut msg = MSG::default();
        // SAFETY: the usual message pump, on this thread.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn pump_for(ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            pump();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A part `w` × `h` pixels filled with one colour, at (`x`, `y`).
    fn solid(g: &Gfx, x: f32, y: f32, w: u32, h: u32, rgb: u32) -> Sprite {
        drawn(g, x, y, w, h, |g, dw, dh| g.fill_round(rect(0.0, 0.0, dw, dh), 0.0, rgb, 1.0))
    }

    /// A part `w` × `h` pixels at (`x`, `y`), drawn by `draw` (given its size in DIPs).
    fn drawn(g: &Gfx, x: f32, y: f32, w: u32, h: u32, draw: impl FnOnce(&Gfx, f32, f32)) -> Sprite {
        let sprite = g.glass.as_ref().expect("glass").sprite(w, h).unwrap();
        let (dw, dh) = (w as f32 / g.scale, h as f32 / g.scale);
        let picture = g.offscreen(dw, dh, |g| draw(g, dw, dh)).expect("a picture");
        g.paint(&sprite, &picture).unwrap();
        sprite.look(x, y, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        sprite
    }

    /// A frame of the test's own window, from Windows' capture API: when it was
    /// composed (seconds on the system's clock) and its pixels (BGRA rows).
    struct Shot {
        at: f64,
        w: u32,
        h: u32,
        stride: u32,
        px: Vec<u8>,
    }

    impl Shot {
        /// Blue: white's brightness times its opacity, over the window's clear background.
        fn b(&self, x: u32, y: u32) -> u8 {
            self.px[((y * self.stride + x) * 4) as usize]
        }

        fn lum(&self, x: u32, y: u32) -> f32 {
            let i = ((y * self.stride + x) * 4) as usize;
            0.0722 * self.px[i] as f32 + 0.7152 * self.px[i + 1] as f32 + 0.2126 * self.px[i + 2] as f32
        }

        /// Pixels (`x`, `y`, `w`, `h`) as BGRA rows, opaque.
        fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for row in y..y + h {
                let i = ((row * self.stride + x) * 4) as usize;
                out.extend_from_slice(&self.px[i..i + (w * 4) as usize]);
            }
            for px in out.chunks_exact_mut(4) {
                px[3] = 255;
            }
            out
        }
    }

    /// Windows' capture of the test's own window, and nothing else.
    struct Capture {
        pool: Direct3D11CaptureFramePool,
        session: GraphicsCaptureSession,
    }

    impl Capture {
        fn of(g: &Gfx, own: &Own) -> Self {
            let device = g.capture_device().expect("the capture's device");
            let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().unwrap();
            // SAFETY: the test's own window.
            let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(own.0) }.unwrap();
            let size = item.Size().unwrap();
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, size).unwrap();
            let session = pool.CreateCaptureSession(&item).unwrap();
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);
            // As often as the compositor makes frames (from Windows 11 24H2; else its default).
            let _ = session.SetMinUpdateInterval(span(1));
            session.StartCapture().unwrap();
            Self { pool, session }
        }

        /// Every frame since last asked, oldest first.
        fn take(&self, g: &Gfx) -> Vec<Shot> {
            let mut out = Vec::new();
            while let Ok(frame) = self.pool.TryGetNextFrame() {
                let at = frame.SystemRelativeTime().map_or(0.0, |t| t.Duration as f64 / 1e7);
                let content = frame.ContentSize().unwrap();
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface().unwrap().cast().unwrap();
                // SAFETY: asks the frame's surface for its DXGI side.
                let surface: IDXGISurface = unsafe { access.GetInterface() }.unwrap();
                if let Some((stride, _, px)) = g.read_surface(&surface) {
                    out.push(Shot { at, w: content.Width as u32, h: content.Height as u32, stride, px });
                }
                let _ = frame.Close();
            }
            out
        }

        /// The newest frame after `ms` more of the message pump.
        fn latest(&self, g: &Gfx, ms: u64) -> Shot {
            let end = Instant::now() + Duration::from_millis(ms);
            let mut last = None;
            while Instant::now() < end || last.is_none() {
                pump();
                if let Some(shot) = self.take(g).pop() {
                    last = Some(shot);
                }
                std::thread::sleep(Duration::from_millis(2));
                assert!(Instant::now() < end + Duration::from_secs(2), "no frame came from the capture");
            }
            last.unwrap()
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            let _ = self.session.Close();
            let _ = self.pool.Close();
        }
    }

    fn span(ms: u64) -> TimeSpan {
        TimeSpan { Duration: ms as i64 * 10_000 }
    }

    fn linear(c: &Compositor) -> CompositionEasingFunction {
        c.CreateLinearEasingFunction().unwrap().cast().unwrap()
    }

    /// A key-frame loop of one number, linear between keys, forever.
    fn scalar_loop(c: &Compositor, keys: &[(f32, f32)], ms: u64) -> ScalarKeyFrameAnimation {
        let a = c.CreateScalarKeyFrameAnimation().unwrap();
        for (at, v) in keys {
            a.InsertKeyFrameWithEasingFunction(*at, *v, &linear(c)).unwrap();
        }
        a.SetDuration(span(ms)).unwrap();
        a.SetIterationBehavior(AnimationIterationBehavior::Forever).unwrap();
        a
    }

    /// A key-frame loop of a place, linear between keys, forever.
    fn offset_loop(c: &Compositor, keys: &[(f32, (f32, f32))], ms: u64) -> Vector3KeyFrameAnimation {
        let a = c.CreateVector3KeyFrameAnimation().unwrap();
        for (at, (x, y)) in keys {
            a.InsertKeyFrameWithEasingFunction(*at, Vector3 { X: *x, Y: *y, Z: 0.0 }, &linear(c)).unwrap();
        }
        a.SetDuration(span(ms)).unwrap();
        a.SetIterationBehavior(AnimationIterationBehavior::Forever).unwrap();
        a
    }

    /// `DwmGetCompositionTimingInfo`'s frame and refresh counts over ten calls
    /// in a row (well under a refresh) and 100 ms of quiet: on Windows 11 build
    /// 26300 they count the calls, not frames, and its compose and vertical
    /// blank times stand still, so they can't say whether a window is smooth.
    fn dwm_counts() -> String {
        let read = || {
            let mut info = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
            // SAFETY: fills a local (a null window: the whole desktop's compositor).
            unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }.ok()?;
            Some(({ info.cFrame }, { info.cRefresh }, { info.qpcVBlank }))
        };
        let (Some(a), began) = (read(), Instant::now()) else { return "unavailable".into() };
        for _ in 0..9 {
            read();
        }
        let b = read().unwrap_or(a);
        let quick = began.elapsed();
        std::thread::sleep(Duration::from_millis(100));
        let c = read().unwrap_or(b);
        format!(
            "frames +{} and refreshes +{} over ten calls in {:.3} ms; then +{} and +{} over 100 ms with one call; vertical blank time moved {:.3} ms",
            b.0 - a.0,
            b.1 - a.1,
            quick.as_secs_f64() * 1000.0,
            c.0 - b.0,
            c.1 - b.1,
            c.2.saturating_sub(a.2) as f64 * 1000.0 / ticks_per_second()
        )
    }

    fn ticks_per_second() -> f64 {
        let mut rate = 0i64;
        // SAFETY: fills a local.
        let _ = unsafe { QueryPerformanceFrequency(&mut rate) };
        rate as f64
    }

    /// A frame Windows' compositor finished, from DirectComposition's frame
    /// statistics: the refresh it was composed for (performance counter
    /// ticks), the refresh period, and the main display's refresh count.
    #[derive(Clone, Copy, Debug)]
    struct Frame {
        target: u64,
        period: u64,
        refreshes: Option<u64>,
    }

    /// The newest frame the compositor finished.
    fn completed() -> u64 {
        // SAFETY: no arguments but the kind of id.
        unsafe { DCompositionGetFrameId(COMPOSITION_FRAME_ID_COMPLETED) }.unwrap_or(0)
    }

    fn frame(id: u64) -> Option<Frame> {
        let mut stats = COMPOSITION_FRAME_STATS::default();
        let mut targets = [COMPOSITION_TARGET_ID::default(); 4];
        let mut n = 0u32;
        // SAFETY: fills locals: the stats and up to four display targets.
        unsafe { DCompositionGetStatistics(id, &mut stats, targets.len() as u32, Some(targets.as_mut_ptr()), Some(&mut n)) }.ok()?;
        // SAFETY: a target the call above gave.
        let refreshes = if n > 0 { unsafe { DCompositionGetTargetStatistics(id, &targets[0]) }.ok().map(|t| u64::from(t.presentedStats.refreshCount)) } else { None };
        Some(Frame { target: stats.targetTime, period: stats.framePeriod, refreshes })
    }

    /// The refresh period in seconds, as the compositor's newest frame has it.
    fn refresh_period() -> f64 {
        frame(completed()).map_or(1.0 / 60.0, |f| f.period as f64 / ticks_per_second())
    }

    /// Windows' compositor watched while something runs, polled about every
    /// millisecond: every frame it finished, from DirectComposition's own
    /// frame ids and statistics.
    struct Watch {
        last: u64,
        frames: Vec<Frame>,
        /// Frames whose statistics were gone before they were asked for.
        lost: usize,
        /// Time spent in the message pump, where the compositor's changes are handed over.
        pumped: Duration,
        /// The longest single call of each kind while waiting: reading the
        /// statistics, the message pump, a sleep, and the wait the pacer asked for.
        worst: [Duration; 4],
    }

    /// What a watch saw.
    #[derive(Debug)]
    struct Smooth {
        hz: f64,
        seconds: f64,
        /// Refreshes from the first frame's to the last's.
        refreshes: f64,
        /// The display's own count over the same frames.
        counted: Option<u64>,
        /// Frames composed after the first.
        frames: usize,
        /// Frames composed a refresh: 1 when something on screen changes every refresh and nothing is missed.
        ratio: f64,
        /// Gaps between composed frames, in refreshes: 1, 2, 3, 4 or more.
        gaps: [usize; 4],
        longest: f64,
        /// After how many composed frames the longest gap came.
        longest_at: usize,
        /// How long the daemon's own loop ran, by its clock (s), when it was paced.
        ran: f64,
        lost: usize,
        /// The longest statistics read, message pump, sleep and asked-for wait, ms.
        worst: [f64; 4],
        /// Milliseconds in the message pump in all.
        pumped: f64,
    }

    impl Watch {
        fn new() -> Self {
            Self { last: completed(), frames: Vec::new(), lost: 0, pumped: Duration::ZERO, worst: [Duration::ZERO; 4] }
        }

        fn poll(&mut self) {
            let now = completed();
            for id in self.last + 1..=now {
                match frame(id) {
                    Some(f) => self.frames.push(f),
                    None => self.lost += 1,
                }
            }
            self.last = self.last.max(now);
        }

        fn smooth(&self) -> Smooth {
            let f = &self.frames;
            let mut gaps = [0; 4];
            let pumped = self.pumped.as_secs_f64() * 1000.0;
            let worst = self.worst.map(|d| d.as_secs_f64() * 1000.0);
            if f.len() < 2 {
                return Smooth { hz: 0.0, seconds: 0.0, refreshes: 0.0, counted: None, frames: 0, ratio: 0.0, gaps, longest: 0.0, longest_at: 0, ran: 0.0, lost: self.lost, pumped, worst };
            }
            let (a, b) = (f[0], f[f.len() - 1]);
            let period = b.period.max(1) as f64;
            let (mut longest, mut longest_at): (f64, usize) = (0.0, 0);
            for (i, pair) in f.windows(2).enumerate() {
                let n = pair[1].target.saturating_sub(pair[0].target) as f64 / period;
                if n > longest {
                    (longest, longest_at) = (n, i);
                }
                gaps[(n.round().max(1.0) as usize - 1).min(3)] += 1;
            }
            let refreshes = (b.target.saturating_sub(a.target) as f64 / period).round();
            Smooth {
                hz: ticks_per_second() / period,
                seconds: b.target.saturating_sub(a.target) as f64 / ticks_per_second(),
                refreshes,
                counted: a.refreshes.zip(b.refreshes).map(|(a, b)| b.saturating_sub(a)),
                frames: f.len() - 1,
                ratio: (f.len() - 1) as f64 / refreshes.max(1.0),
                gaps,
                longest,
                longest_at,
                ran: 0.0,
                lost: self.lost,
                pumped,
                worst,
            }
        }
    }

    /// How busy the graphics card's 3D engines are, as Task Manager's GPU
    /// column has it: Windows' "GPU Engine" counters, read without changing
    /// anything. Between a start and `since`, the average over that time.
    struct Gpu {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    }

    impl Gpu {
        fn start() -> Option<Self> {
            let mut query = PDH_HQUERY::default();
            // SAFETY: a query of our own, closed when dropped; plain out handles.
            unsafe {
                if PdhOpenQueryW(None, 0, &mut query) != 0 {
                    return None;
                }
                let mut gpu = Self { query, counter: PDH_HCOUNTER::default() };
                if PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut gpu.counter) != 0 || PdhCollectQueryData(query) != 0 {
                    return None;
                }
                Some(gpu)
            }
        }

        /// The 3D engines' use since the start, in percent: the whole PC's, and this process's.
        fn since(&self) -> Option<(f64, f64)> {
            let ours = format!("pid_{}_", std::process::id());
            // SAFETY: our own query and counter; the buffer is sized as PDH asks and read within its count.
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return None;
                }
                let (mut size, mut count) = (0u32, 0u32);
                let first = PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
                if first != PDH_MORE_DATA {
                    return None;
                }
                let items = (size as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
                let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); items];
                if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(buffer.as_mut_ptr())) != 0 {
                    return None;
                }
                let (mut all, mut mine) = (0.0, 0.0);
                for item in &buffer[..count as usize] {
                    let name = item.szName.to_string().unwrap_or_default();
                    if name.ends_with("engtype_3D") && item.FmtValue.CStatus == 0 {
                        let v = item.FmtValue.Anonymous.doubleValue;
                        all += v;
                        if name.starts_with(&ours) {
                            mine += v;
                        }
                    }
                }
                Some((all, mine))
            }
        }
    }

    impl Drop for Gpu {
        fn drop(&mut self) {
            // SAFETY: our own query.
            let _ = unsafe { PdhCloseQuery(self.query) };
        }
    }

    /// Keeps the message pump going and the compositor watched until `until`.
    fn wait_watching(until: Instant, watch: &mut Watch) {
        loop {
            let t = Instant::now();
            watch.poll();
            watch.worst[0] = watch.worst[0].max(t.elapsed());
            let t = Instant::now();
            pump();
            let pumped = t.elapsed();
            watch.pumped += pumped;
            watch.worst[1] = watch.worst[1].max(pumped);
            if Instant::now() >= until {
                break;
            }
            let t = Instant::now();
            std::thread::sleep(Duration::from_micros(500));
            watch.worst[2] = watch.worst[2].max(t.elapsed());
        }
    }

    /// Runs `frame` once a refresh, `n` times, paced as Start's loop is, with
    /// the compositor watched all along: what each frame's work took (ms), and
    /// what the compositor did.
    fn paced(n: usize, frame: impl FnMut(f64)) -> (Vec<f64>, Smooth) {
        paced_every(n, refresh_period(), frame)
    }

    /// As [`paced`], a frame every `every` seconds (a whole number of refreshes).
    fn paced_every(n: usize, every: f64, mut frame: impl FnMut(f64)) -> (Vec<f64>, Smooth) {
        let pacer = Pacer::new();
        let period = every;
        let mut watch = Watch::new();
        let began = Instant::now();
        let mut took = Vec::with_capacity(n);
        for _ in 0..n {
            let t0 = Instant::now();
            frame(t0.duration_since(began).as_secs_f64());
            took.push(t0.elapsed().as_secs_f64() * 1000.0);
            let next = pacer.next(Instant::now(), period);
            watch.worst[3] = watch.worst[3].max(next.saturating_duration_since(Instant::now()));
            wait_watching(next, &mut watch);
        }
        (took, Smooth { ran: began.elapsed().as_secs_f64(), ..watch.smooth() })
    }

    /// Only watches, for `ms`.
    fn watched(ms: u64) -> Smooth {
        let mut watch = Watch::new();
        wait_watching(Instant::now() + Duration::from_millis(ms), &mut watch);
        watch.smooth()
    }

    /// Median, 95th percentile and worst.
    fn spread(v: &[f64]) -> (f64, f64, f64) {
        let mut v = v.to_vec();
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        (at(0.5), at(0.95), v[v.len() - 1])
    }

    fn say(label: &str, s: &Smooth) {
        println!(
            "  {label}: {:.0} Hz, {:.2} s, {} refreshes (the display counted {:?}), {} frames composed ({:.3} a refresh); gaps of 1/2/3/4+ refreshes {:?}, longest {:.2} after frame {}; the loop ran {:.2} s; statistics lost {}; {:.1} ms in the message pump ({:.3} a frame composed); longest statistics read, pump, sleep and asked-for wait {:.1?} ms",
            s.hz, s.seconds, s.refreshes, s.counted, s.frames, s.ratio, s.gaps, s.longest, s.longest_at, s.ran, s.lost, s.pumped, s.pumped / s.frames.max(1) as f64, s.worst
        );
    }

    fn say_took(label: &str, took: &[f64]) {
        let (median, p95, worst) = spread(took);
        println!("  {label}: {} frames, median {median:.3} ms, 95th {p95:.3} ms, worst {worst:.3} ms, first {:.3} ms", took.len(), took[0]);
    }

    /// The window for the big checks: about Start's own size at this screen's
    /// scale (the sheet is 1240 × 720 DIPs at most), centred low on the main screen.
    fn big_window(mon: RECT, scale: f32) -> (Own, u32, u32) {
        let (w, h) = (((1240.0 + 40.0) * scale).ceil() as u32, ((720.0 + 48.0) * scale).ceil() as u32);
        let x = (mon.left + mon.right - w as i32) / 2;
        let y = mon.bottom - h as i32 - (60.0 * scale) as i32;
        (Own::at(x, y, w as i32, h as i32), w, h)
    }

    /// Windows' live blur comes through as the theme's glass says it does,
    /// read back over colours of the test's own: white, black, grey, orange
    /// and fine stripes (an even grey, blurred).
    #[test]
    #[ignore = "live: shows a small window of its own for a second, never taking the keyboard"]
    fn live_glass_bends_what_it_blurs() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, _) = screen();
        let _queue = dispatcher_queue();
        let (w, h, band) = (1200u32, 260u32, 240u32);
        let (x, y) = (mon.left + 40, mon.bottom - 700);
        let under = Own::at(x, y, w as i32, h as i32);
        let ug = parts(&under, w, h, 1.0);
        let colours = [0xFFFFFF, 0x000000, 0x808080, 0xE67828];
        let mut held: Vec<_> = colours.iter().enumerate().map(|(i, c)| solid(&ug, (i as u32 * band) as f32, 0.0, band, h, *c)).collect();
        held.push(drawn(&ug, (4 * band) as f32, 0.0, band, h, |g, dw, dh| {
            g.fill_round(rect(0.0, 0.0, dw, dh), 0.0, 0, 1.0);
            (0..dw as i32 / 4).for_each(|k| g.fill_round(rect(k as f32 * 4.0, 0.0, 2.0, dh), 0.0, 0xFFFFFF, 1.0));
        }));
        ug.commit();
        let over = Own::at(x, y, w as i32, h as i32);
        let mut g = parts(&over, w, h, 1.0);
        assert!(g.glassy(), "Windows' transparency effects are off");
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("mobile-suit", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            g.set_theme(std::sync::Arc::new(nightsky_theme::resolve(id, &[], mode).0.glazed(None)));
            let pane = g.theme.glass.expect("glass");
            for deep in [false, true] {
                let glass = g.glass.as_ref().unwrap();
                let all = vec![(0.0, 0.0), (w as f32, 0.0), (w as f32, h as f32), (0.0, h as f32)];
                glass.tier(0, 0.0, std::slice::from_ref(&all), if deep { 0.0 } else { 1.0 });
                glass.tier(1, 20.0, &[all], if deep { 1.0 } else { 0.0 });
                g.commit();
                pump_for(180);
                let shot = super::live::grab(x, y, w as i32, h as i32);
                for (i, behind) in colours.into_iter().chain([0x808080]).enumerate() {
                    let p = ((h / 2 * w + i as u32 * band + band / 2) * 4) as usize;
                    let (seen, says) = ([shot[p + 2], shot[p + 1], shot[p]], pane.through(behind));
                    let far = (0..3).map(|c| (seen[c] as i32 - (says >> (16 - 8 * c) & 255) as i32).abs()).max().unwrap();
                    assert!(far <= 4, "{id}, more blurred {deep}, band {i}: {seen:?} on the screen, {says:06X} worked out");
                }
            }
        }
        drop(held);
    }

    /// What Windows' compositor spends on glass of Start's size: none, the
    /// blur alone (as it was in the early builds) and with the theme's curve, over
    /// something that keeps still and something that moves.
    #[test]
    #[ignore = "live: shows windows of its own for a minute, never taking the keyboard"]
    fn live_what_glass_costs_the_compositor() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, _) = screen();
        let _queue = dispatcher_queue();
        let (w, h) = (1600u32, 960u32);
        let (x, y) = (mon.left + 480, mon.top + 320);
        let under = Own::at(x, y, w as i32, h as i32);
        let ug = parts(&under, w, h, 1.0);
        let stripes = drawn(&ug, -200.0, 0.0, w + 200, h, |g, dw, dh| {
            g.fill_round(rect(0.0, 0.0, dw, dh), 0.0, 0x203050, 1.0);
            (0..dw as i32 / 80).for_each(|k| g.fill_round(rect(k as f32 * 80.0, 0.0, 40.0, dh), 0.0, 0xE67828, 1.0));
        });
        ug.commit();
        let over = Own::at(x, y, w as i32, h as i32);
        let mut g = parts(&over, w, h, 1.0);
        assert!(g.glassy(), "Windows' transparency effects are off");
        let c = ug.glass.as_ref().unwrap().compositor();
        let spent = || {
            let script = "$p=(Get-Process dwm).Id; $s=(Get-Counter '\\GPU Engine(*)\\Utilization Percentage' -MaxSamples 5 -SampleInterval 1 -EA Ignore).CounterSamples | ? InstanceName -like \"pid_$($p)_*engtype_3d\"; '{0:n2}' -f (($s | measure CookedValue -Sum).Sum/5)";
            let child = std::process::Command::new("powershell").args(["-NoProfile", "-Command", script]).stdout(std::process::Stdio::piped()).spawn().unwrap();
            let done = std::thread::spawn(move || String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout).trim().to_string());
            while !done.is_finished() {
                pump_for(30);
            }
            done.join().unwrap()
        };
        let all = vec![(0.0, 0.0), (w as f32, 0.0), (w as f32, h as f32), (0.0, h as f32)];
        for moving in [false, true] {
            if moving {
                stripes.visual().StartAnimation(&HSTRING::from("Offset"), &offset_loop(c, &[(0.0, (-200.0, 0.0)), (1.0, (-40.0, 0.0))], 2000)).unwrap();
            }
            for (name, see) in [("no glass", None), ("the blur alone", Some(0.0)), ("frosted", Some(nightsky_theme::FROSTED)), ("clear", Some(nightsky_theme::CLEAR))] {
                g.set_theme(std::sync::Arc::new(nightsky_theme::resolve("graphite", &[], nightsky_theme::Mode::Dark).0.glazed(see)));
                let glass = g.glass.as_ref().unwrap();
                glass.tier(0, 0.0, std::slice::from_ref(&all), if see.is_some() { 1.0 } else { 0.0 });
                g.commit();
                pump_for(400);
                println!("{} {name}: {} % of the graphics' 3D engine", if moving { "moving," } else { "still, " }, spent());
            }
        }
    }

    /// Flight Deck's eight modules in pixels at `scale`, from the sheet's
    /// corner: crown, main, two wings, four stations.
    fn modules(scale: f32) -> [(f32, f32, f32, f32); 8] {
        let s = |v: f32| v * scale;
        let mut out = [(0.0, 0.0, 0.0, 0.0); 8];
        out[0] = (s(460.0), s(0.0), s(320.0), s(56.0));
        out[1] = (s(320.0), s(72.0), s(600.0), s(304.0));
        out[2] = (s(0.0), s(72.0), s(304.0), s(304.0));
        out[3] = (s(936.0), s(72.0), s(304.0), s(304.0));
        for (k, station) in out[4..].iter_mut().enumerate() {
            *station = (s(k as f32 * 314.0), s(392.0), s(296.0), s(240.0));
        }
        out
    }

    /// A module's outline with its corners cut (`c` pixels), through 8 points.
    fn chamfer((x, y, w, h): (f32, f32, f32, f32), c: f32) -> Vec<(f32, f32)> {
        vec![(x + c, y), (x + w - c, y), (x + w, y + c), (x + w, y + h - c), (x + w - c, y + h), (x + c, y + h), (x, y + h - c), (x, y + c)]
    }

    /// How far module `k` stands from its place `t` seconds in: rising and
    /// settling, each a little after the one before.
    fn lift(k: usize, t: f64, scale: f32) -> f32 {
        (14.0 * scale) * ((t / 0.9 + k as f64 / 8.0) * std::f64::consts::TAU).sin() as f32
    }

    /// Question 1. A forever `ScalarKeyFrameAnimation` on a sprite's opacity,
    /// a `Vector3KeyFrameAnimation` on another's place and a loop of a third's
    /// `Scale.X`: do they advance with Windows' animation effects as they are
    /// (off on the build PC)? Read from captures of the window itself. Then:
    /// what a look does to a property that's looping, and that a stopped loop
    /// gives the property back.
    #[test]
    #[ignore = "live: shows a small window of its own for about four seconds, never taking the keyboard"]
    fn live_spike_compositor_loops_with_windows_animations_off() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let animates = super::super::super::windows_animates();
        println!("Windows' animation effects (SPI_GETCLIENTAREAANIMATION): {}", if animates { "ON" } else { "off" });
        let users = front();
        let (w, h) = (520u32, 300u32);
        let own = Own::at(mon.left + 40, mon.top + 40, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let c = glass.compositor();
        let fade = solid(&g, 20.0, 20.0, 100, 60, 0xffffff);
        let slide = solid(&g, 20.0, 110.0, 20, 60, 0xffffff);
        let stretch = solid(&g, 20.0, 200.0, 400, 60, 0xffffff);
        g.commit();
        pump_for(100);
        let capture = Capture::of(&g, &own);
        let still = capture.latest(&g, 200);
        println!("still: the fading part reads {}, window {}x{}", still.b(70, 50), still.w, still.h);

        fade.visual().StartAnimation(&HSTRING::from("Opacity"), &scalar_loop(c, &[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)], 1000)).unwrap();
        slide.visual().StartAnimation(&HSTRING::from("Offset"), &offset_loop(c, &[(0.0, (20.0, 110.0)), (1.0, (420.0, 110.0))], 1200)).unwrap();
        stretch.visual().StartAnimation(&HSTRING::from("Scale.X"), &scalar_loop(c, &[(0.0, 0.25), (0.5, 1.0), (1.0, 0.25)], 1600)).unwrap();
        let base = Instant::now();
        // Each frame: when it was composed, the fading part's opacity, the
        // sliding part's left edge, the stretching part's width, and when the
        // test took it by its own clock.
        let sample = |ms: u64| -> Vec<(f64, f32, Option<u32>, u32, f64)> {
            let end = Instant::now() + Duration::from_millis(ms);
            let mut out = Vec::new();
            while Instant::now() < end {
                pump();
                for shot in capture.take(&g) {
                    let x = (0..w).find(|&x| shot.b(x, 140) > 128);
                    let wide = (0..w).filter(|&x| shot.b(x, 230) > 128).count() as u32;
                    out.push((shot.at, shot.b(70, 50) as f32 / 255.0, x, wide, base.elapsed().as_secs_f64()));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            out
        };
        let looping = sample(2600);
        assert!(looping.len() >= 2, "frames from the capture: {}", looping.len());
        let seconds = looping[looping.len() - 1].0 - looping[0].0;
        let (lo, hi) = looping.iter().fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s.1), b.max(s.1)));
        let levels = {
            let mut q: Vec<i32> = looping.iter().map(|s| (s.1 * 255.0).round() as i32).collect();
            q.sort_unstable();
            q.dedup();
            q.len()
        };
        // The slide's laps: where it jumps back to the start.
        let wraps: Vec<f64> = looping
            .windows(2)
            .filter_map(|p| match (p[0].2, p[1].2) {
                (Some(a), Some(b)) if a > b + 200 => Some(p[1].0),
                _ => None,
            })
            .collect();
        let lap = if wraps.len() >= 2 { (wraps[wraps.len() - 1] - wraps[0]) / (wraps.len() - 1) as f64 } else { f64::NAN };
        let (wide_lo, wide_hi) = looping.iter().fold((u32::MAX, 0), |(a, b), s| (a.min(s.3), b.max(s.3)));
        println!("{} frames captured over {seconds:.2} s ({:.0} a second):", looping.len(), (looping.len() - 1) as f64 / seconds.max(1e-6));
        println!("  opacity loop (0 to 1 and back, 1.0 s): read {lo:.3} to {hi:.3}, {levels} distinct levels");
        println!("  place loop (x 20 to 420, 1.2 s laps): {} laps seen, a lap every {lap:.3} s", wraps.len());
        println!("  Scale.X loop (0.25 to 1, 1.6 s): width {wide_lo} to {wide_hi} pixels (100 to 400 expected)");
        // The slide's speed between laps, by the frames' times and the test's own clock.
        let (mut dx, mut by_frames, mut by_test) = (0.0, 0.0, 0.0);
        for p in looping.windows(2) {
            if let (Some(a), Some(b)) = (p[0].2, p[1].2)
                && b >= a
            {
                dx += (b - a) as f64;
                by_frames += p[1].0 - p[0].0;
                by_test += p[1].4 - p[0].4;
            }
        }
        println!("  the place loop's speed: {:.1} pixels a second by the frames' times, {:.1} by the test's clock (set: 333.3)", dx / by_frames, dx / by_test);
        for s in looping.iter().step_by((looping.len() / 12).max(1)) {
            println!("    t {:.3}: opacity {:.3}, x {:?}, width {}", s.0 - looping[0].0, s.1, s.2, s.3);
        }

        // Setting properties while loops run, one at a time, the stretch's loop
        // keeping frames coming: the stretch's place alone (its loop is on
        // Scale.X); a full look on the fading part at its own values (opacity
        // 1 among them); a look putting the sliding part at x 200.
        let ranges = |v: &[(f64, f32, Option<u32>, u32, f64)]| {
            let f = v.iter().fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s.1), b.max(s.1)));
            let x = v.iter().filter_map(|s| s.2).fold((u32::MAX, 0), |(a, b), x| (a.min(x), b.max(x)));
            let wide = v.iter().fold((u32::MAX, 0), |(a, b), s| (a.min(s.3), b.max(s.3)));
            format!("{} frames; opacity {:.3} to {:.3}, x {} to {}, width {} to {}", v.len(), f.0, f.1, x.0, x.1, wide.0, wide.1)
        };
        // Frames from before a change are let go: the pool holds a few, and a
        // change shows a frame or two after it's handed over.
        let settled = || {
            g.commit();
            pump_for(60);
            capture.take(&g);
            sample(500)
        };
        stretch.visual().SetOffset(Vector3 { X: 20.0, Y: 200.0, Z: 0.0 }).unwrap();
        println!("after setting only the stretching part's Offset: {}", ranges(&settled()));
        fade.look(20.0, 20.0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        println!("after a look on the fading part (opacity 1): {}", ranges(&settled()));
        slide.look(200.0, 110.0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        println!("after a look putting the sliding part at x 200: {}", ranges(&settled()));
        fade.visual().SetOpacity(0.7).unwrap();
        println!("after setting only the fading part's Opacity to 0.7: {}", ranges(&settled()));

        // Stopped, each property is the look's again.
        fade.visual().StopAnimation(&HSTRING::from("Opacity")).unwrap();
        slide.visual().StopAnimation(&HSTRING::from("Offset")).unwrap();
        stretch.visual().StopAnimation(&HSTRING::from("Scale.X")).unwrap();
        fade.look(20.0, 20.0, (1.0, 1.0), 0.0, 0.0, 0.5, (0.0, 0.0, 0.0, 0.0));
        slide.look(200.0, 110.0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        stretch.look(20.0, 200.0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        g.commit();
        let after = capture.latest(&g, 250);
        let after_fade = after.b(70, 50) as f32 / 255.0;
        let after_x = (0..w).find(|&x| after.b(x, 140) > 128);
        let after_wide = (0..w).filter(|&x| after.b(x, 230) > 128).count();
        println!("after StopAnimation and a look: opacity {after_fade:.3} (0.5 set), x {after_x:?} (200 set), width {after_wide} (400 set)");
        drop(capture);
        drop((fade, slide, stretch));
        drop(g);
        drop(own);
        focus_kept(users);

        let runs = hi - lo > 0.8 && levels > 20 && wraps.len() >= 2 && (lap - 1.2).abs() < 0.06 && wide_hi - wide_lo > 250;
        println!("ANSWER 1: compositor loops {} with Windows' animation effects {}", if runs { "ADVANCE" } else { "do NOT advance" }, if animates { "on" } else { "off" });
        assert!(runs, "the loops advanced");
        assert!((after_fade - 0.5).abs() < 0.02 && after_x == Some(200) && after_wide == 400, "a stopped loop gives its property back to the look");
    }

    /// Question 2. Pane 0 cut to Flight Deck's eight module outlines, every one
    /// moving, for 120 frames: the daemon's time a frame (`Glass::shapes` and
    /// the commit that builds the path and hands it over), against today's
    /// single rounded pane moved the same way; and whether the compositor
    /// still composes every refresh while it's re-cut.
    #[test]
    #[ignore = "live: shows a Start-sized window of its own for about three seconds, never taking the keyboard"]
    fn live_spike_recutting_pane_zero_to_eight_moving_outlines() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (own, w, h) = big_window(mon, scale);
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        println!("window {w}x{h} at scale {scale}; blur (transparency effects) {}", glass.blur);
        let (ox, oy) = (20.0 * scale, 24.0 * scale);
        let mods = modules(scale);
        let cut = 10.0 * scale;
        glass.place(ox, oy, 1240.0 * scale, 632.0 * scale, 12.0 * scale, 1.0);
        g.commit();
        pump_for(150);
        let (round, round_seen) = paced(120, |t| {
            glass.place(ox, oy + lift(0, t, scale), 1240.0 * scale, 632.0 * scale, 12.0 * scale, 1.0);
            g.commit();
        });
        let (cuts, cuts_seen) = paced(120, |t| {
            let outlines: Vec<Vec<(f32, f32)>> = mods.iter().enumerate().map(|(k, m)| chamfer((ox + m.0, oy + m.1 + lift(k, t, scale), m.2, m.3), cut)).collect();
            glass.shapes(&outlines, 1.0);
            g.commit();
        });
        // The same eight outlines standing still: only the first frame cuts.
        let still: Vec<Vec<(f32, f32)>> = mods.iter().map(|m| chamfer((ox + m.0, oy + m.1, m.2, m.3), cut)).collect();
        let (resting, _) = paced(120, |_| {
            glass.shapes(&still, 1.0);
            g.commit();
        });
        glass.clear();
        g.commit();
        pump_for(50);
        drop(g);
        drop(own);
        focus_kept(users);
        println!("the daemon's time a frame:");
        say_took("one rounded pane, moving", &round);
        say_took("pane 0 cut to 8 moving outlines", &cuts);
        say_took("pane 0 cut to 8 still outlines (cut once)", &resting);
        println!("Windows' compositor meanwhile:");
        say("one rounded pane, moving", &round_seen);
        say("8 moving outlines", &cuts_seen);
        let (median, p95, worst) = spread(&cuts);
        let cheap = median <= 0.5 && p95 <= 1.0;
        let smooth = cuts_seen.ratio >= round_seen.ratio - 0.03;
        println!(
            "ANSWER 2: re-cutting to 8 moving outlines costs median {median:.3} ms, 95th {p95:.3} ms, worst {worst:.3} ms a frame: {}; composed {:.3} a refresh against {:.3} for the rounded pane: {}",
            if cheap { "CHEAP" } else { "NOT cheap" },
            cuts_seen.ratio,
            round_seen.ratio,
            if smooth { "no worse" } else { "WORSE" }
        );
    }

    /// Question 3. Flight Deck's visual budget on screen at once: 8 faces, 8
    /// shadow sprites, 12 rig pieces and 6 tracers, over pane 0 cut to the 8
    /// outlines. Watched with the compositor's own frame counts: at rest; one
    /// small compositor loop (the reference for smooth); all 34 parts looping
    /// in the compositor; and a boot-like run where the daemon moves all 34 and
    /// re-cuts the pane every frame, as Start's own loop would.
    #[test]
    #[ignore = "live: shows a Start-sized window of its own for about ten seconds, never taking the keyboard"]
    fn live_spike_the_visual_budget_stays_smooth() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (own, w, h) = big_window(mon, scale);
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let c = glass.compositor();
        println!("window {w}x{h} at scale {scale}; blur (transparency effects) {}", glass.blur);
        let (ox, oy) = (20.0 * scale, 24.0 * scale);
        let mods = modules(scale);
        let cut = 10.0 * scale;
        let made = Instant::now();
        let pad = (28.0 * scale).round();
        let px = |v: f32| v.ceil() as u32;
        // Shadows first (under), the rig, the faces, then the tracers over them.
        let shadows: Vec<Sprite> = mods
            .iter()
            .map(|m| {
                drawn(&g, ox + m.0 - pad, oy + m.1 - pad + 6.0 * scale, px(m.2 + 2.0 * pad), px(m.3 + 2.0 * pad), |g, dw, dh| {
                    let p = pad / g.scale;
                    for k in 0..8 {
                        let grow = p * (1.0 - k as f32 / 8.0);
                        g.fill_round(rect(p - grow, p - grow, dw - 2.0 * (p - grow), dh - 2.0 * (p - grow)), 10.0 + grow, 0x000000, 0.06);
                    }
                })
            })
            .collect();
        let rig: Vec<Sprite> = (0..12)
            .map(|k| {
                let (x, y, bw, bh) = match k % 4 {
                    0 => (ox + (k as f32 * 100.0) * scale, oy + 384.0 * scale, 300.0 * scale, 3.0 * scale),
                    1 => (ox + (310.0 + k as f32 * 52.0) * scale, oy + 60.0 * scale, 3.0 * scale, 330.0 * scale),
                    2 => (ox + (k as f32 * 96.0) * scale, oy + 640.0 * scale, 220.0 * scale, 5.0 * scale),
                    _ => (ox + (200.0 + k as f32 * 70.0) * scale, oy + 20.0 * scale, 4.0 * scale, 50.0 * scale),
                };
                drawn(&g, x, y, px(bw), px(bh), |g, dw, dh| g.fill_round(rect(0.0, 0.0, dw, dh), 0.0, 0x7fa6c9, 0.7))
            })
            .collect();
        let label = g.format("Segoe UI", "Segoe UI", 600, false, 14.0, 0.0).unwrap();
        let faces: Vec<Sprite> = mods
            .iter()
            .enumerate()
            .map(|(k, m)| {
                drawn(&g, ox + m.0, oy + m.1, px(m.2), px(m.3), |g, dw, dh| {
                    g.fill_round(rect(0.0, 0.0, dw, dh), 10.0, 0x16202c, 0.86);
                    g.stroke_round(rect(0.5, 0.5, dw - 1.0, dh - 1.0), 10.0, 0x9cc3e6, 0.5, 1.0);
                    for line in 0..((dh / 28.0) as usize).min(8) {
                        g.left(&format!("Station 0{k}  line {line}  14:32"), &label, rect(14.0, 10.0 + line as f32 * 26.0, dw - 28.0, 22.0), 0xe8eef5, 0.9);
                    }
                })
            })
            .collect();
        let tracers: Vec<Sprite> = (0..6)
            .map(|k| {
                drawn(&g, ox + (40.0 + k as f32 * 190.0) * scale, oy + 384.0 * scale, px(48.0 * scale), px(6.0 * scale), |g, dw, dh| {
                    g.fill_linear(rect(0.0, 0.0, dw, dh), (0.0, 0.0), (dw, 0.0), &[(0.0, 0x9cc3e6, 0.0), (1.0, 0x9cc3e6, 1.0)]);
                })
            })
            .collect();
        let still: Vec<Vec<(f32, f32)>> = mods.iter().map(|m| chamfer((ox + m.0, oy + m.1, m.2, m.3), cut)).collect();
        glass.shapes(&still, 1.0);
        g.commit();
        println!("34 parts drawn and painted in {:.1} ms", made.elapsed().as_secs_f64() * 1000.0);
        let sprites = shadows.len() + rig.len() + faces.len() + tracers.len();
        // The root, the sheet, five panes and the parts.
        println!("visuals: {} ({sprites} parts, 5 panes, the sheet and the root)", sprites + 7);
        pump_for(300);

        println!("DwmGetCompositionTimingInfo: {}", dwm_counts());
        let gpu = Gpu::start();
        let rest = watched(2000);
        let rest_gpu = gpu.as_ref().and_then(Gpu::since);
        // One small loop: a window that changes every refresh, and nothing else.
        let one = offset_loop(c, &[(0.0, (ox + 40.0 * scale, oy + 384.0 * scale)), (1.0, (ox + 1100.0 * scale, oy + 384.0 * scale))], 1500);
        tracers[0].visual().StartAnimation(&HSTRING::from("Offset"), &one).unwrap();
        pump_for(100);
        let gpu = Gpu::start();
        let light = watched(3000);
        let light_gpu = gpu.as_ref().and_then(Gpu::since);
        tracers[0].visual().StopAnimation(&HSTRING::from("Offset")).unwrap();
        // The same small part stepped by the daemon 30 times a second instead
        // (what the crawl and the minute line would fall back to).
        let ((x0, y0), _) = tracers[0].placed();
        let gpu = Gpu::start();
        let (stepped_one_took, stepped_one) = paced_every(90, 1.0 / 30.0, |t| {
            let x = x0 + ((t / 1.5).fract() as f32) * 1060.0 * scale;
            tracers[0].look(x, y0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
            g.commit();
        });
        let stepped_one_gpu = gpu.as_ref().and_then(Gpu::since);
        tracers[0].look(x0, y0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        // Every part looping in the compositor, each with its own period.
        let all: Vec<&Sprite> = shadows.iter().chain(&rig).chain(&faces).chain(&tracers).collect();
        let homes: Vec<(f32, f32)> = all.iter().map(|s| s.placed().0).collect();
        for (k, (s, (x, y))) in all.iter().zip(&homes).enumerate() {
            let rise = (6.0 + (k % 5) as f32 * 3.0) * scale;
            s.visual().StartAnimation(&HSTRING::from("Offset"), &offset_loop(c, &[(0.0, (*x, *y)), (0.5, (*x, *y - rise)), (1.0, (*x, *y))], 800 + (k as u64 % 7) * 110)).unwrap();
            s.visual().StartAnimation(&HSTRING::from("Opacity"), &scalar_loop(c, &[(0.0, 1.0), (0.5, 0.8), (1.0, 1.0)], 1300 + (k as u64 % 5) * 90)).unwrap();
        }
        pump_for(100);
        let gpu = Gpu::start();
        let looping = watched(3000);
        let looping_gpu = gpu.as_ref().and_then(Gpu::since);
        for s in &all {
            s.visual().StopAnimation(&HSTRING::from("Offset")).unwrap();
            s.visual().StopAnimation(&HSTRING::from("Opacity")).unwrap();
        }
        // A boot-like run: the daemon moves every part and re-cuts the pane each frame.
        let gpu = Gpu::start();
        let (took, stepped) = paced(360, |t| {
            for (k, (s, (x, y))) in all.iter().zip(&homes).enumerate() {
                let dy = lift(k % 8, t, scale);
                let a = 0.85 + 0.15 * ((t * 3.0 + k as f64 * 0.3).sin() as f32);
                let grow = 1.0 + 0.01 * ((t * 4.0 + k as f64).sin() as f32);
                s.look(*x, *y + dy, (grow, grow), 0.0, 0.0, a, (0.0, 0.0, 0.0, 0.0));
            }
            let outlines: Vec<Vec<(f32, f32)>> = mods.iter().enumerate().map(|(k, m)| chamfer((ox + m.0, oy + m.1 + lift(k, t, scale), m.2, m.3), cut)).collect();
            glass.shapes(&outlines, 1.0);
            g.commit();
        });
        let stepped_gpu = gpu.as_ref().and_then(Gpu::since);
        glass.clear();
        g.commit();
        pump_for(50);
        drop(all);
        drop((shadows, rig, faces, tracers));
        drop(g);
        drop(own);
        focus_kept(users);
        println!("Windows' compositor:");
        say("at rest (nothing of ours moving)", &rest);
        say("one small compositor loop", &light);
        say("one small part stepped by the daemon 30 times a second", &stepped_one);
        say("all 34 parts looping in the compositor", &looping);
        say("the daemon moving all 34 and re-cutting pane 0 each frame", &stepped);
        say_took("the daemon's time a frame for one small part at 30 a second", &stepped_one_took);
        say_took("the daemon's time a frame for all 34 and the re-cut", &took);
        let pct = |v: Option<(f64, f64)>| v.map_or("unavailable".into(), |(all, ours)| format!("{all:.1}% (this test's own process {ours:.1}%)"));
        println!("the graphics card's 3D engines, the whole PC (Task Manager's GPU column):");
        println!("  at rest {}", pct(rest_gpu));
        println!("  one small compositor loop {}", pct(light_gpu));
        println!("  one small part stepped 30 a second {}", pct(stepped_one_gpu));
        println!("  all 34 looping in the compositor {}", pct(looping_gpu));
        println!("  the daemon moving all 34 with the re-cut {}", pct(stepped_gpu));
        let (median, _, worst) = spread(&took);
        let smooth = looping.ratio >= light.ratio - 0.03 && stepped.ratio >= light.ratio - 0.05 && looping.longest < 3.0;
        println!(
            "ANSWER 3: {} visuals; composed {:.3} a refresh with all looping and {:.3} with the daemon moving them, against {:.3} for one small loop; longest gaps {:.2} and {:.2} refreshes; daemon median {median:.3} ms, worst {worst:.3} ms a frame: {}",
            sprites + 7,
            looping.ratio,
            stepped.ratio,
            light.ratio,
            looping.longest,
            stepped.longest,
            if smooth { "SMOOTH" } else { "NOT smooth" }
        );
    }

    /// Luminance of a crop, row by row.
    fn lums(shot: &Shot, x: u32, y: u32, w: u32, h: u32) -> Vec<f32> {
        (y..y + h).flat_map(|r| (x..x + w).map(move |c| (c, r))).map(|(c, r)| shot.lum(c, r)).collect()
    }

    /// How sharp the words in a crop are, on a plain background `bg` with
    /// words in `fg` (luminance levels): the mean of the strongest 2% of edges
    /// (Sobel), the share of the ink that's half-tone (a quarter to three
    /// quarters of the way to the words' colour: soft edges have more), and how
    /// much ink there is (the same words should have about the same).
    fn sharpness(l: &[f32], w: usize, h: usize, bg: f32, fg: f32) -> (f64, f64, f64) {
        let at = |x: usize, y: usize| l[y * w + x];
        let mut edges = Vec::with_capacity(w * h);
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let gx = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x - 1, y) + at(x - 1, y + 1));
                let gy = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x, y - 1) + at(x + 1, y - 1));
                edges.push((gx * gx + gy * gy).sqrt() as f64 / 4.0);
            }
        }
        edges.sort_by(|a, b| b.total_cmp(a));
        let top = (edges.len() / 50).max(1);
        let strong = edges[..top].iter().sum::<f64>() / top as f64;
        let (mut ink, mut inked, mut half) = (0.0, 0usize, 0usize);
        for v in l {
            let t = (v - bg) / (fg - bg);
            if t > 0.1 {
                inked += 1;
                ink += t as f64;
                if (0.25..=0.75).contains(&t) {
                    half += 1;
                }
            }
        }
        (strong, half as f64 / inked.max(1) as f64, ink)
    }

    /// The box around everything in `(x, y, w, h)` of a shot that isn't the background.
    fn inked(shot: &Shot, (x, y, w, h): (u32, u32, u32, u32), bg: f32) -> (u32, u32, u32, u32) {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for r in y..y + h {
            for c in x..x + w {
                if (shot.lum(c, r) - bg).abs() > 12.0 {
                    (x0, y0, x1, y1) = (x0.min(c), y0.min(r), x1.max(c), y1.max(r));
                }
            }
        }
        (x0, y0, x1 + 1 - x0, y1 + 1 - y0)
    }

    /// Question 4. Words on a slab turned 20° (Tribunal's lean, turning in about
    /// its right edge as Flight Deck's stations do): by the compositor, the flat
    /// picture rotated about Y under a parent with perspective
    /// (`TransformMatrix`), against the same flat picture pre-tilted by Direct2D
    /// into a picture of its own, as a picture drawn leaning would be. Both from
    /// one capture of the window; the flat slab beside them for reference.
    #[test]
    #[ignore = "live: shows a window of its own for about a second, never taking the keyboard"]
    fn live_spike_perspective_text_against_a_pre_tilted_picture() {
        const TURN: f32 = 20.0;
        const DISTANCE: f32 = 1200.0;
        const BG: u32 = 0x10141a;
        const FG: u32 = 0xe8eef5;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let s = scale;
        let (w, h) = ((1320.0 * s / 1.25) as u32, (300.0 * s / 1.25) as u32);
        let own = Own::at(mon.left + 40, mon.top + 40, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let c = glass.compositor();
        let ground = solid(&g, 0.0, 0.0, w, h, BG);
        // The slab, flat, in DIPs.
        let (sw, sh) = (300.0f32, 150.0f32);
        let title = g.format("Segoe UI", "Segoe UI", 600, false, 22.0, 0.0).unwrap();
        let body = g.format("Segoe UI", "Segoe UI", 400, false, 14.0, 0.0).unwrap();
        let small = g.format("Segoe UI", "Segoe UI", 400, false, 11.0, 0.0).unwrap();
        let slab = |g: &Gfx| {
            g.fill_round(rect(0.0, 0.0, sw, sh), 0.0, BG, 1.0);
            g.left("AROUND  NEEDS YOU", &title, rect(14.0, 10.0, sw - 28.0, 30.0), FG, 1.0);
            g.fill_round(rect(14.0, 44.0, sw - 28.0, 1.0), 0.0, FG, 1.0);
            g.left("Standup with the design team in 14 min", &body, rect(14.0, 52.0, sw - 28.0, 22.0), FG, 1.0);
            g.left("Mail 3  ·  Build green  ·  21°C  ·  Battery 64%", &body, rect(14.0, 76.0, sw - 28.0, 22.0), FG, 1.0);
            g.left("02  NOW  14:32:07   VOTE 2 OF 3   SORTIE", &small, rect(14.0, 104.0, sw - 28.0, 16.0), FG, 1.0);
            g.left("next in 00:41  ·  queue 5  ·  dock 1", &small, rect(14.0, 122.0, sw - 28.0, 16.0), FG, 1.0);
        };
        let flat = g.offscreen(sw, sh, slab).unwrap();
        let (fw, fh) = ((sw * s).ceil() as u32, (sh * s).ceil() as u32);
        let y = 40.0f32;
        // Reference: flat.
        let plain = glass.sprite(fw, fh).unwrap();
        g.paint(&plain, &flat).unwrap();
        plain.look(20.0, y, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        // The turn about the right edge, as `deck::tilt` makes it.
        let m = Mat::translation(-sw, -sh / 2.0, 0.0).then(Mat::rotation_y(TURN)).then(Mat::perspective(DISTANCE)).then(Mat::translation(sw, sh / 2.0, 0.0));
        let pts = [m.apply(0.0, 0.0), m.apply(sw, 0.0), m.apply(sw, sh), m.apply(0.0, sh)];
        let (x0, y0) = pts.iter().fold((f32::MAX, f32::MAX), |(a, b), p| (a.min(p.0), b.min(p.1)));
        let (x1, y1) = pts.iter().fold((f32::MIN, f32::MIN), |(a, b), p| (a.max(p.0), b.max(p.1)));
        // Its picture's corner on a whole pixel, so both slabs land on the same pixels.
        let (ax, ay) = ((x0 * s).floor() / s, (y0 * s).floor() / s);
        let (pw, ph) = (((x1 - ax) * s).ceil() as u32 + 1, ((y1 - ay) * s).ceil() as u32 + 1);
        let into = m.then(Mat::translation(-ax, -ay, 0.0));
        let tilted = g
            .offscreen(pw as f32 / s, ph as f32 / s, |g| {
                g.transform(windows_numerics::Matrix3x2::identity());
                g.draw_tilted(&flat, rect(0.0, 0.0, sw, sh), None, 1.0, into);
            })
            .unwrap();
        let pre_x = (fw + 80) as f32;
        let pre = glass.sprite(pw, ph).unwrap();
        g.paint(&pre, &tilted).unwrap();
        pre.look(pre_x, y + ay * s, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        // The compositor's: the flat picture turned about Y on its right edge,
        // under a parent whose transform is the perspective about that edge.
        let comp_x = pre_x + (pw + 80) as f32;
        let turned = glass.sprite(fw, fh).unwrap();
        g.paint(&turned, &flat).unwrap();
        turned.look(0.0, 0.0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
        let pivot = Vector3 { X: sw * s, Y: sh * s / 2.0, Z: 0.0 };
        let v = turned.visual();
        v.SetCenterPoint(pivot).unwrap();
        v.SetRotationAxis(Vector3 { X: 0.0, Y: 1.0, Z: 0.0 }).unwrap();
        v.SetRotationAngleInDegrees(TURN).unwrap();
        let parent = c.CreateContainerVisual().unwrap();
        let p = Mat::translation(-pivot.X, -pivot.Y, 0.0).then(Mat::perspective(DISTANCE * s)).then(Mat::translation(pivot.X, pivot.Y, 0.0)).0;
        parent
            .SetTransformMatrix(Matrix4x4 {
                M11: p[0][0], M12: p[0][1], M13: p[0][2], M14: p[0][3],
                M21: p[1][0], M22: p[1][1], M23: p[1][2], M24: p[1][3],
                M31: p[2][0], M32: p[2][1], M33: p[2][2], M34: p[2][3],
                M41: p[3][0], M42: p[3][1], M43: p[3][2], M44: p[3][3],
            })
            .unwrap();
        parent.SetOffset(Vector3 { X: comp_x - ax * s, Y: y, Z: 0.0 }).unwrap();
        let sheet = glass.sheet_visual().unwrap();
        sheet.Children().unwrap().Remove(v).unwrap();
        parent.Children().unwrap().InsertAtTop(v).unwrap();
        sheet.Children().unwrap().InsertAtTop(&parent).unwrap();
        g.commit();
        pump_for(150);
        let capture = Capture::of(&g, &own);
        let shot = capture.latest(&g, 300);
        drop(capture);
        let bg = shot.lum(2, 2);
        let fg = 0.0722 * (FG & 0xff) as f32 + 0.7152 * ((FG >> 8) & 0xff) as f32 + 0.2126 * (FG >> 16) as f32;
        let region = |x: f32, wide: u32| (x as u32 - 10, 4, wide + 20, h - 8);
        let boxes = [inked(&shot, region(20.0, fw), bg), inked(&shot, region(pre_x, pw), bg), inked(&shot, region(comp_x, pw), bg)];
        println!("window {w}x{h} at scale {s}; background {bg:.1}, words {fg:.1}");
        println!("ink boxes (x, y, w, h): flat {:?}, pre-tilted {:?}, compositor {:?}", boxes[0], boxes[1], boxes[2]);
        let (pre_box, comp_box) = (boxes[1], boxes[2]);
        let shift = (comp_box.0 as i64 - comp_x as i64 - (pre_box.0 as i64 - pre_x as i64), comp_box.1 as i64 - pre_box.1 as i64);
        let size_gap = (comp_box.2 as i64 - pre_box.2 as i64, comp_box.3 as i64 - pre_box.3 as i64);
        println!("the compositor's slab against the pre-tilted one: moved {shift:?} pixels, its size differs by {size_gap:?}");
        // One crop size for both tilted slabs, from each one's own corner.
        let (cw, ch) = (pre_box.2.max(comp_box.2) + 4, pre_box.3.max(comp_box.3) + 4);
        let crops = [(boxes[0].0 - 2, boxes[0].1 - 2, boxes[0].2 + 4, boxes[0].3 + 4), (pre_box.0 - 2, pre_box.1 - 2, cw, ch), (comp_box.0 - 2, comp_box.1 - 2, cw, ch)];
        let names = ["flat", "pre-tilted (Direct2D)", "compositor perspective"];
        let mut results = Vec::new();
        for (name, (x, y, cw, ch)) in names.iter().zip(crops) {
            let l = lums(&shot, x, y, cw, ch);
            let (strong, half, ink) = sharpness(&l, cw as usize, ch as usize, bg, fg);
            println!("  {name}: strongest edges {strong:.1} levels, half-tone share of ink {:.1}%, ink {ink:.0}", half * 100.0);
            results.push((strong, half, ink));
        }
        let (a, b) = (lums(&shot, crops[1].0, crops[1].1, cw, ch), lums(&shot, crops[2].0, crops[2].1, cw, ch));
        let diff = a.iter().zip(&b).map(|(p, q)| (p - q).abs() as f64).sum::<f64>() / a.len() as f64;
        let worst = a.iter().zip(&b).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max);
        println!("  pre-tilted against compositor, pixel by pixel: mean difference {diff:.2} levels, worst {worst:.0}");
        if let Some(dir) = std::env::var_os("NIGHTSKY_SPIKE_SHOT") {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir).unwrap();
            for (file, (x, y, cw, ch)) in ["spike-lean-flat.png", "spike-lean-pre-tilted.png", "spike-lean-compositor.png"].iter().zip(crops) {
                let path = dir.join(file);
                nightsky_win::image::save_png(&path, &shot.crop(x, y, cw, ch), cw, ch).unwrap();
                println!("saved {}", path.display());
            }
            let path = dir.join("spike-lean-window.png");
            nightsky_win::image::save_png(&path, &shot.crop(0, 0, shot.w, shot.h), shot.w, shot.h).unwrap();
            println!("saved {}", path.display());
        }
        drop((plain, pre, turned, ground, parent));
        drop(g);
        drop(own);
        focus_kept(users);
        let (pre_r, comp_r) = (results[1], results[2]);
        let sharp = comp_r.0 >= pre_r.0 * 0.95 && comp_r.1 <= pre_r.1 * 1.05 + 0.005;
        println!(
            "ANSWER 4: strongest edges {:.1} (compositor) against {:.1} (pre-tilted), {:.1} flat; half-tone share {:.1}% against {:.1}%, {:.1}% flat: the compositor's lean is {}",
            comp_r.0,
            pre_r.0,
            results[0].0,
            comp_r.1 * 100.0,
            pre_r.1 * 100.0,
            results[0].1 * 100.0,
            if sharp { "AS SHARP" } else { "SOFTER" }
        );
        assert!(shift.0.abs() <= 2 && shift.1.abs() <= 2 && size_gap.0.abs() <= 2 && size_gap.1.abs() <= 2, "both slabs stand the same way, so the comparison is fair");
    }

    /// What's behind the window, blurred by Windows (the brush pane 0 has),
    /// and with `extra` pixels more of Gaussian blur over it when given.
    fn backdrop(c: &Compositor, extra: Option<f32>) -> CompositionBrush {
        super::super::super::gfx::backdrop_brush(c, extra, None).unwrap()
    }

    /// A blurred pane of the test's own, under every part, cut to outlines.
    struct Pane {
        visual: SpriteVisual,
        shape: CompositionPathGeometry,
    }

    impl Pane {
        fn under(glass: &Glass, brush: &CompositionBrush) -> Self {
            let c = glass.compositor();
            let visual = c.CreateSpriteVisual().unwrap();
            visual.SetBrush(brush).unwrap();
            visual.SetRelativeSizeAdjustment(windows_numerics::Vector2 { X: 1.0, Y: 1.0 }).unwrap();
            let shape = c.CreatePathGeometry().unwrap();
            visual.SetClip(&c.CreateGeometricClipWithGeometry(&shape).unwrap()).unwrap();
            glass.sheet_visual().unwrap().Children().unwrap().InsertAtBottom(&visual).unwrap();
            Self { visual, shape }
        }

        fn cut(&self, glass: &Glass, outlines: &[Vec<(f32, f32)>]) {
            if let Some(path) = glass.outline_path(outlines) {
                self.shape.SetPath(&path).unwrap();
            }
        }
    }

    impl Drop for Pane {
        fn drop(&mut self) {
            if let Ok(parent) = self.visual.Parent() {
                let _ = parent.Children().and_then(|c| c.Remove(&self.visual));
            }
        }
    }

    /// The tiers of Flight Deck's modules: the main screen (the crown and the main
    /// module), the wings, the stations; and the blur each asks for (DIPs).
    const TIERS: [(&[usize], f32); 3] = [(&[0, 1], 18.0), (&[2, 3], 28.0), (&[4, 5, 6, 7], 36.0)];

    /// The left edge of the bands' pattern in the bands window, and how wide a band is.
    static BANDS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    const BAND: i32 = 400;

    /// Black and white bands `BAND` pixels wide, the first black one starting at `BANDS`.
    unsafe extern "system" fn bands(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, BeginPaint, EndPaint, FillRect, GetStockObject, HBRUSH, PAINTSTRUCT, WHITE_BRUSH};
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_PAINT {
            // SAFETY: painting the test's own window between BeginPaint and EndPaint.
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let (white, black) = (HBRUSH(GetStockObject(WHITE_BRUSH).0), HBRUSH(GetStockObject(BLACK_BRUSH).0));
                let r = ps.rcPaint;
                let first = BANDS.load(std::sync::atomic::Ordering::Relaxed);
                let mut k = (r.left - first).div_euclid(BAND);
                while first + k * BAND < r.right {
                    let x = first + k * BAND;
                    FillRect(dc, &RECT { left: x, top: r.top, right: x + BAND, bottom: r.bottom }, if k.rem_euclid(2) == 0 { black } else { white });
                    k += 1;
                }
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        // SAFETY: default handling for the test's own window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// How blurred a step from one band to the next is along `len` pixels of
    /// row `y` from `x` (the step in the middle): its Gaussian sigma from the
    /// 10% to 90% width (2.563 sigmas), and the contrast left of the full step.
    fn step(shot: &Shot, x: u32, y: u32, len: u32) -> (f64, f64) {
        let l: Vec<f64> = (x..x + len).map(|c| shot.lum(c, y) as f64).collect();
        let ends = 24;
        let a = l[..ends].iter().sum::<f64>() / ends as f64;
        let b = l[l.len() - ends..].iter().sum::<f64>() / ends as f64;
        let at = |frac: f64| -> f64 {
            let level = a + (b - a) * frac;
            for i in 1..l.len() {
                let (p, q) = (l[i - 1] - level, l[i] - level);
                if p == 0.0 || p.signum() != q.signum() {
                    return (i - 1) as f64 + if p == q { 0.0 } else { p / (p - q) };
                }
            }
            f64::NAN
        };
        ((at(0.9) - at(0.1)).abs() / 2.563, (b - a).abs() / 255.0)
    }

    /// Question 5, first part: can the blur differ per pane? Five panes side by
    /// side over black and white bands of the test's own (a window behind it,
    /// so nothing of the desktop is under them), each centred on a step from
    /// one band to the next: Windows' host backdrop as pane 0 has it; the same
    /// with 18, 28 and 36 DIPs more of Gaussian blur as an effect over it; and
    /// the same with a frosted overlay instead (white at 16%). Each step's blur
    /// read from a capture of the test's window.
    #[test]
    #[ignore = "live: shows two windows of its own for about a second, never taking the keyboard"]
    fn live_spike_blur_per_pane() {
        use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let n = 5u32;
        let (w, h) = (n * BAND as u32, 240u32);
        let (x, y) = ((mon.left + mon.right - w as i32) / 2, mon.top + 200);
        let margin = 160;
        // The bands, wider than the window by the margin, edges under the panes' middles.
        BANDS.store(margin - BAND / 2, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: a window of the test's own, made, shown and painted on this thread.
        let under = unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("NightSky-compositor-spike-bands");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(bands), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, class, w!("Project Night Sky compositor spike bands"), WS_POPUP, x - margin, y - margin, w as i32 + 2 * margin, h as i32 + 2 * margin, None, None, Some(instance.into()), None).unwrap();
            let off = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&off as *const windows::core::BOOL).cast(), size_of::<windows::core::BOOL>() as u32);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
            Own(hwnd)
        };
        let own = Own::at(x, y, w as i32, h as i32);
        // SAFETY: our own windows; only the order changes.
        unsafe {
            let _ = SetWindowPos(own.0, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let c = glass.compositor();
        println!("window {w}x{h} at scale {scale}; transparency effects {}", glass.blur);
        let extras = [None, Some(18.0 * scale), Some(28.0 * scale), Some(36.0 * scale), None];
        let panes: Vec<Pane> = extras.iter().map(|e| Pane::under(glass, &backdrop(c, *e))).collect();
        for (k, pane) in panes.iter().enumerate() {
            let x0 = (k as u32 * BAND as u32) as f32;
            pane.cut(glass, &[vec![(x0, 0.0), (x0 + BAND as f32, 0.0), (x0 + BAND as f32, h as f32), (x0, h as f32)]]);
        }
        let frost = solid(&g, (4 * BAND) as f32, 0.0, BAND as u32, h, 0xffffff);
        frost.look((4 * BAND) as f32, 0.0, (1.0, 1.0), 0.0, 0.0, 0.16, (0.0, 0.0, 0.0, 0.0));
        g.commit();
        pump_for(300);
        let capture = Capture::of(&g, &own);
        let shot = capture.latest(&g, 300);
        drop(capture);
        let names = ["host backdrop (pane 0's brush)", "+ Gaussian 18 DIP", "+ Gaussian 28 DIP", "+ Gaussian 36 DIP", "host backdrop + frost 16%"];
        let mut sigmas = Vec::new();
        for (k, name) in names.iter().enumerate() {
            let (sigma, contrast) = step(&shot, k as u32 * BAND as u32 + 8, h / 2, BAND as u32 - 16);
            println!("  {name}: blur sigma {sigma:.1} pixels ({:.1} DIPs), contrast left {:.0}%", sigma / scale as f64, contrast * 100.0);
            sigmas.push((sigma, contrast));
        }
        if let Some(dir) = std::env::var_os("NIGHTSKY_SPIKE_SHOT") {
            let path = std::path::Path::new(&dir).join("spike-blur-per-pane.png");
            nightsky_win::image::save_png(&path, &shot.crop(0, 0, shot.w, shot.h), shot.w, shot.h).unwrap();
            println!("saved {}", path.display());
        }
        drop((panes, frost));
        drop(g);
        drop(own);
        drop(under);
        focus_kept(users);
        let base = sigmas[0].0;
        let differs = sigmas[1].0 > base * 1.15 && sigmas[3].0 > sigmas[2].0 && sigmas[2].0 > sigmas[1].0;
        println!(
            "ANSWER 5 (blur): the host backdrop alone blurs sigma {base:.1} pixels; an effect over it gives {:.1}, {:.1} and {:.1}: the blur {} per pane",
            sigmas[1].0,
            sigmas[2].0,
            sigmas[3].0,
            if differs { "CAN differ" } else { "can NOT differ" }
        );
    }

    /// Question 5, second part: what blurred panes per tier cost. A Start-sized
    /// window with Flight Deck's eight faces over (a) one blurred pane cut to
    /// all eight outlines, (b) three, one per tier, each cut to its own
    /// modules, (c) eight, one per module, and (d) three per tier each with the
    /// tier's own extra blur as an effect. Each standing still for 2 s, then
    /// with every outline moving and every pane re-cut each frame for 240
    /// frames; watched as in question 3.
    #[test]
    #[ignore = "live: shows a Start-sized window of its own for about fifteen seconds, never taking the keyboard"]
    fn live_spike_blurred_panes_per_tier() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (own, w, h) = big_window(mon, scale);
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let c = glass.compositor();
        println!("window {w}x{h} at scale {scale}; blur (transparency effects) {}", glass.blur);
        let (ox, oy) = (20.0 * scale, 24.0 * scale);
        let mods = modules(scale);
        let cut = 10.0 * scale;
        let px = |v: f32| v.ceil() as u32;
        let label = g.format("Segoe UI", "Segoe UI", 600, false, 14.0, 0.0).unwrap();
        let faces: Vec<Sprite> = mods
            .iter()
            .enumerate()
            .map(|(k, m)| {
                drawn(&g, ox + m.0, oy + m.1, px(m.2), px(m.3), |g, dw, dh| {
                    g.fill_round(rect(0.0, 0.0, dw, dh), 10.0, 0x16202c, 0.55);
                    g.stroke_round(rect(0.5, 0.5, dw - 1.0, dh - 1.0), 10.0, 0x9cc3e6, 0.5, 1.0);
                    for line in 0..((dh / 28.0) as usize).min(8) {
                        g.left(&format!("Station 0{k}  line {line}  14:32"), &label, rect(14.0, 10.0 + line as f32 * 26.0, dw - 28.0, 22.0), 0xe8eef5, 0.9);
                    }
                })
            })
            .collect();
        g.commit();
        let outline = |k: usize, t: f64| chamfer((ox + mods[k].0, oy + mods[k].1 + lift(k, t, scale), mods[k].2, mods[k].3), cut);
        // Which modules each pane holds, and the extra blur it has.
        let all: Vec<usize> = (0..8).collect();
        let setups: [(&str, Vec<(Vec<usize>, Option<f32>)>); 5] = [
            ("(a) one pane, 8 outlines", vec![(all.clone(), None)]),
            ("(b) three panes, one per tier", TIERS.iter().map(|(m, _)| (m.to_vec(), None)).collect()),
            ("(c) eight panes, one per module", (0..8).map(|k| (vec![k], None)).collect()),
            ("(d) three panes per tier, each with its own extra blur", TIERS.iter().map(|(m, b)| (m.to_vec(), Some(b * scale))).collect()),
            ("(e) no blurred pane, the faces alone", Vec::new()),
        ];
        let mut rows = Vec::new();
        for (name, setup) in setups.iter() {
            let panes: Vec<(Pane, &Vec<usize>)> = setup.iter().map(|(m, extra)| (Pane::under(glass, &backdrop(c, *extra)), m)).collect();
            for (pane, m) in &panes {
                pane.cut(glass, &m.iter().map(|&k| outline(k, 0.0)).collect::<Vec<_>>());
            }
            g.commit();
            pump_for(200);
            let gpu = Gpu::start();
            let still = watched(2000);
            let still_gpu = gpu.as_ref().and_then(Gpu::since);
            // Every outline moving, every pane re-cut each frame; twice, with a
            // second at rest between, to see what's paid once and what each time.
            let run = |sample: bool| {
                let gpu = if sample { Gpu::start() } else { None };
                let (took, moving) = paced(240, |t| {
                    for (pane, m) in &panes {
                        pane.cut(glass, &m.iter().map(|&k| outline(k, t)).collect::<Vec<_>>());
                    }
                    for (k, face) in faces.iter().enumerate() {
                        face.look(ox + mods[k].0, oy + mods[k].1 + lift(k, t, scale), (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
                    }
                    g.commit();
                });
                let moving_gpu = gpu.as_ref().and_then(Gpu::since);
                for (pane, m) in &panes {
                    pane.cut(glass, &m.iter().map(|&k| outline(k, 0.0)).collect::<Vec<_>>());
                }
                for (k, face) in faces.iter().enumerate() {
                    face.look(ox + mods[k].0, oy + mods[k].1, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
                }
                g.commit();
                (took, moving, moving_gpu)
            };
            let first = run(true);
            pump_for(1000);
            let again = run(false);
            let straight = run(false);
            drop(panes);
            g.commit();
            pump_for(100);
            rows.push((name, still, still_gpu, first, again, straight));
        }
        drop(faces);
        drop(g);
        drop(own);
        focus_kept(users);
        let pct = |v: &Option<(f64, f64)>| v.map_or("unavailable".into(), |(all, _)| format!("{all:.1}%"));
        for (name, still, still_gpu, first, again, straight) in &rows {
            println!("{name}:");
            println!("  standing still: {} frames composed in 2 s, GPU {}", still.frames, pct(still_gpu));
            for (label, (took, moving, gpu)) in [("first moving run (GPU sampled)", first), ("again, a second later (no GPU sampling)", again), ("straight after, no rest (no GPU sampling)", straight)] {
                say(&format!("  {label}, every pane re-cut each frame"), moving);
                say_took("    the daemon's time a frame (re-cuts, 8 looks)", took);
                println!("    GPU while moving {}", pct(gpu));
            }
        }
        // The longest gap in each setup's three runs, in refreshes.
        for (name, _, _, first, again, straight) in &rows {
            println!("ANSWER 5 (cost) {name}: longest gaps {:.1} after a rest, {:.1} after a rest without GPU sampling, {:.1} straight after", first.1.longest, again.1.longest, straight.1.longest);
        }
    }

    /// Question 5, third part: what stalls the compositor when a blurred pane
    /// starts to change after the screen has stood still. One pane cut to the
    /// eight outlines under the eight faces; four ways of moving, each after
    /// 1.2 s at rest, three rounds: the pane re-cut each frame; the pane still
    /// and the faces moving; the pane moved whole by its `Offset`; the pane
    /// fading in (0 to 1 over 0.4 s), as the plan's fallback has the glass;
    /// and, for comparison, the pane hidden and the faces moving.
    #[test]
    #[ignore = "live: shows a Start-sized window of its own for about twenty seconds, never taking the keyboard"]
    fn live_spike_a_blurred_pane_after_a_rest() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (own, w, h) = big_window(mon, scale);
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let c = glass.compositor();
        let (ox, oy) = (20.0 * scale, 24.0 * scale);
        let mods = modules(scale);
        let cut = 10.0 * scale;
        let px = |v: f32| v.ceil() as u32;
        let faces: Vec<Sprite> = mods.iter().map(|m| drawn(&g, ox + m.0, oy + m.1, px(m.2), px(m.3), |g, dw, dh| g.fill_round(rect(0.0, 0.0, dw, dh), 10.0, 0x16202c, 0.55))).collect();
        let outline = |k: usize, t: f64| chamfer((ox + mods[k].0, oy + mods[k].1 + lift(k, t, scale), mods[k].2, mods[k].3), cut);
        let still: Vec<Vec<(f32, f32)>> = (0..8).map(|k| outline(k, 0.0)).collect();
        let pane = Pane::under(glass, &backdrop(c, None));
        pane.cut(glass, &still);
        g.commit();
        let place = |t: Option<f64>| {
            for (k, face) in faces.iter().enumerate() {
                let dy = t.map_or(0.0, |t| lift(k, t, scale));
                face.look(ox + mods[k].0, oy + mods[k].1 + dy, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
            }
        };
        let ways = ["the pane re-cut each frame", "the pane still, the faces moving", "the pane moved whole by its Offset", "the pane fading in", "no blurred pane (hidden), the faces moving"];
        let mut gaps = vec![Vec::new(); ways.len()];
        for _ in 0..3 {
            for (way, seen) in gaps.iter_mut().enumerate() {
                pane.visual.SetOpacity(if way == 4 { 0.0 } else { 1.0 }).unwrap();
                g.commit();
                pump_for(1200);
                let (_, s) = paced(120, |t| {
                    match way {
                        0 => pane.cut(glass, &(0..8).map(|k| outline(k, t)).collect::<Vec<_>>()),
                        2 => pane.visual.SetOffset(Vector3 { X: 0.0, Y: lift(0, t, scale), Z: 0.0 }).unwrap(),
                        3 => pane.visual.SetOpacity((t / 0.4).min(1.0) as f32).unwrap(),
                        _ => {}
                    }
                    place(Some(t));
                    g.commit();
                });
                seen.push(s.longest);
                pane.cut(glass, &still);
                pane.visual.SetOffset(Vector3 { X: 0.0, Y: 0.0, Z: 0.0 }).unwrap();
                pane.visual.SetOpacity(1.0).unwrap();
                place(None);
                g.commit();
            }
        }
        drop(pane);
        drop(faces);
        drop(g);
        drop(own);
        focus_kept(users);
        for (way, seen) in ways.iter().zip(&gaps) {
            println!("ANSWER 5 (after a rest) {way}: longest gaps {:.1?} refreshes", seen);
        }
    }

    /// Whether Windows may slow this process down to save power (its default
    /// for a process without the window in front), or never: this process's
    /// own power throttling, not a Windows setting.
    fn throttling(allowed: bool) {
        use windows::Win32::System::Threading::{GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation};
        let control = if allowed { 0 } else { PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION };
        let state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: control, StateMask: 0 };
        // SAFETY: this process's own setting, from a local struct of the size given.
        unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&state as *const PROCESS_POWER_THROTTLING_STATE).cast(), size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32) }.unwrap();
    }

    /// Question 5, last part: the first frames of motion after the screen
    /// stood still for 1.2 s, with one blurred pane under the faces, in rounds
    /// that take turns: Windows free to power-throttle this process (as it is
    /// for these windows, which never come to the front), and the process
    /// opted out of it.
    #[test]
    #[ignore = "live: shows a Start-sized window of its own for about fifteen seconds, never taking the keyboard"]
    fn live_spike_the_first_frame_after_a_rest() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (own, w, h) = big_window(mon, scale);
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let (ox, oy) = (20.0 * scale, 24.0 * scale);
        let mods = modules(scale);
        let cut = 10.0 * scale;
        let px = |v: f32| v.ceil() as u32;
        let faces: Vec<Sprite> = mods.iter().map(|m| drawn(&g, ox + m.0, oy + m.1, px(m.2), px(m.3), |g, dw, dh| g.fill_round(rect(0.0, 0.0, dw, dh), 10.0, 0x16202c, 0.55))).collect();
        let outline = |k: usize, t: f64| chamfer((ox + mods[k].0, oy + mods[k].1 + lift(k, t, scale), mods[k].2, mods[k].3), cut);
        let pane = Pane::under(glass, &backdrop(glass.compositor(), None));
        pane.cut(glass, &(0..8).map(|k| outline(k, 0.0)).collect::<Vec<_>>());
        g.commit();
        let (mut throttled, mut free) = (Vec::new(), Vec::new());
        for round in 0..8 {
            let allowed = round % 2 == 0;
            throttling(allowed);
            pump_for(1200);
            let (_, s) = paced(60, |t| {
                pane.cut(glass, &(0..8).map(|k| outline(k, t)).collect::<Vec<_>>());
                for (k, face) in faces.iter().enumerate() {
                    face.look(ox + mods[k].0, oy + mods[k].1 + lift(k, t, scale), (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
                }
                g.commit();
            });
            if allowed { &mut throttled } else { &mut free }.push(s.longest);
        }
        throttling(true);
        drop(pane);
        drop(faces);
        drop(g);
        drop(own);
        focus_kept(users);
        println!("ANSWER 5 (first frame after a rest): longest gaps {throttled:.1?} refreshes with power throttling allowed, {free:.1?} with this process opted out");
    }

    /// As [`live_spike_the_first_frame_after_a_rest`], power throttling left as
    /// Windows has it, with the parts drawn on the graphics card (lively
    /// Start's) and then on the shared software renderer (calm Start's), a
    /// window each.
    #[test]
    #[ignore = "live: shows a Start-sized window of its own twice for about ten seconds each, never taking the keyboard"]
    fn live_spike_the_first_frame_after_a_rest_by_renderer() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        for on_card in [true, false] {
            let (own, w, h) = big_window(mon, scale);
            let g = if on_card { parts(&own, w, h, scale) } else { Gfx::for_parts(own.0, w, h, scale, None).expect("a window of parts") };
            let glass = g.glass.as_ref().unwrap();
            let (ox, oy) = (20.0 * scale, 24.0 * scale);
            let mods = modules(scale);
            let cut = 10.0 * scale;
            let px = |v: f32| v.ceil() as u32;
            let faces: Vec<Sprite> = mods.iter().map(|m| drawn(&g, ox + m.0, oy + m.1, px(m.2), px(m.3), |g, dw, dh| g.fill_round(rect(0.0, 0.0, dw, dh), 10.0, 0x16202c, 0.55))).collect();
            let outline = |k: usize, t: f64| chamfer((ox + mods[k].0, oy + mods[k].1 + lift(k, t, scale), mods[k].2, mods[k].3), cut);
            let pane = Pane::under(glass, &backdrop(glass.compositor(), None));
            pane.cut(glass, &(0..8).map(|k| outline(k, 0.0)).collect::<Vec<_>>());
            g.commit();
            let mut gaps = Vec::new();
            for _ in 0..6 {
                pump_for(1200);
                let (_, s) = paced(60, |t| {
                    pane.cut(glass, &(0..8).map(|k| outline(k, t)).collect::<Vec<_>>());
                    for (k, face) in faces.iter().enumerate() {
                        face.look(ox + mods[k].0, oy + mods[k].1 + lift(k, t, scale), (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
                    }
                    g.commit();
                });
                gaps.push(s.longest);
            }
            drop(pane);
            drop(faces);
            drop(g);
            drop(own);
            println!("ANSWER 5 (first frame after a rest) on {}: longest gaps {gaps:.1?} refreshes", if on_card { "the graphics card" } else { "the software renderer" });
        }
        focus_kept(users);
    }

    /// The seconds on the performance counter: the clock frame statistics and
    /// capture frames are timed by.
    fn qpc() -> f64 {
        let mut t = 0i64;
        // SAFETY: fills a local.
        let _ = unsafe { windows::Win32::System::Performance::QueryPerformanceCounter(&mut t) };
        t as f64 / ticks_per_second()
    }

    /// The main screen's display mode as Windows reports it now: its refresh rate (Hz).
    fn mode_hz() -> u32 {
        use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, MONITORINFOEXW};
        // SAFETY: plain queries filling local structs.
        unsafe {
            let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
                return 0;
            }
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if !EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool() {
                return 0;
            }
            mode.dmDisplayFrequency
        }
    }

    /// The newest finished frame's vertical blank as the display target has it
    /// (seconds), and the target's presented refresh count.
    fn vblank() -> Option<(f64, u64)> {
        let id = completed();
        let mut stats = COMPOSITION_FRAME_STATS::default();
        let mut targets = [COMPOSITION_TARGET_ID::default(); 4];
        let mut n = 0u32;
        // SAFETY: fills locals, as `frame` does.
        unsafe { DCompositionGetStatistics(id, &mut stats, targets.len() as u32, Some(targets.as_mut_ptr()), Some(&mut n)) }.ok()?;
        if n == 0 {
            return None;
        }
        // SAFETY: a target the call above gave.
        let t = unsafe { DCompositionGetTargetStatistics(id, &targets[0]) }.ok()?;
        Some((t.vblankDuration as f64 / ticks_per_second(), u64::from(t.presentedStats.refreshCount)))
    }

    /// How late does the first change after a rest reach the screen, and why? A
    /// small white mark in a window of the test's own stands still for a rest
    /// (0.3 to 3 s), then moves once. Measured from the moment the move is
    /// handed over to the compositor: the capture frame of the test's window
    /// that first shows the mark moved (its time on the same clock), and the
    /// first frame the compositor finishes after it. At rest, read without
    /// changing anything: the display mode's refresh rate, the compositor's
    /// vertical blank and how fast the display's refresh count climbs. Then the
    /// same with a keep-alive: a 1-pixel part changing every refresh through
    /// the rest, so the compositor never stands still.
    #[test]
    #[ignore = "live: shows a small window of its own for about forty seconds, never taking the keyboard"]
    fn live_probe_the_first_frame_after_a_rest() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (w, h) = (400u32, 160u32);
        let own = Own::at(mon.left + 60, mon.top + 200, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let mark = solid(&g, 20.0, 40.0, 40, 40, 0xFFFFFF);
        let pulse = solid(&g, 0.0, 0.0, 1, 1, 0x808080);
        pulse.look(0.0, 0.0, (1.0, 1.0), 0.0, 0.0, 0.0, (0.0, 0.0, 0.0, 0.0));
        g.commit();
        pump_for(500);
        let capture = Capture::of(&g, &own);
        let _ = capture.latest(&g, 200);
        println!("display mode now {} Hz; the compositor's period {:.3} ms", mode_hz(), refresh_period() * 1000.0);
        let mut rows = Vec::new();
        let mut x = 20.0;
        for keep_alive in [false, true] {
            for rest in [0.3, 0.6, 1.2, 2.0, 3.0, 0.3, 0.6, 1.2, 2.0, 3.0] {
                // The rest: nothing of ours changes (or only the keep-alive pixel).
                let began = Instant::now();
                let (mut modes, mut vblanks) = (Vec::new(), Vec::new());
                let first = vblank();
                let mut flip = false;
                while began.elapsed().as_secs_f64() < rest {
                    if keep_alive {
                        flip = !flip;
                        pulse.look(0.0, 0.0, (1.0, 1.0), 0.0, 0.0, if flip { 0.02 } else { 0.03 }, (0.0, 0.0, 0.0, 0.0));
                        g.commit();
                    }
                    pump();
                    std::thread::sleep(Duration::from_millis(4));
                    if modes.len() < 64 && began.elapsed().as_millis() % 100 < 5 {
                        modes.push(mode_hz());
                        vblanks.extend(vblank().map(|v| v.0 * 1000.0));
                    }
                }
                let last = vblank();
                let idle_rate = first.zip(last).map(|(a, b)| (b.1.saturating_sub(a.1)) as f64 / rest);
                let _ = capture.take(&g);
                // The move, handed over now.
                x = if x < 100.0 { 220.0 } else { 20.0 };
                let before = completed();
                let t0 = qpc();
                mark.look(x * scale, 40.0 * scale, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
                g.commit();
                pump();
                // The first capture frame with the mark where it moved to, and the first frame finished.
                let (mx, my) = ((x * scale + 20.0 * scale) as u32, (60.0 * scale) as u32);
                let (mut shown, mut finished) = (None, None);
                let end = Instant::now() + Duration::from_millis(1500);
                while Instant::now() < end && (shown.is_none() || finished.is_none()) {
                    pump();
                    for shot in capture.take(&g) {
                        if shown.is_none() && mx < shot.w && my < shot.h && shot.b(mx, my) > 200 {
                            shown = Some(shot.at);
                        }
                    }
                    if finished.is_none() {
                        let now = completed();
                        if let Some(f) = (before + 1..=now).filter_map(frame).find(|f| f.target as f64 / ticks_per_second() >= t0) {
                            finished = Some(f.target as f64 / ticks_per_second());
                        }
                    }
                    std::thread::sleep(Duration::from_micros(500));
                }
                let period = refresh_period();
                let late = |t: Option<f64>| t.map(|t| (t - t0) * 1000.0);
                let row = (keep_alive, rest, late(shown), late(finished), period * 1000.0, modes.iter().copied().min(), modes.iter().copied().max(), vblanks.iter().copied().fold(f64::NAN, f64::max), idle_rate);
                println!("keep-alive {keep_alive}, rest {rest:.1} s: shown {:?} ms, a frame finished {:?} ms after the move; period {:.3} ms; mode {:?}-{:?} Hz at rest; longest vblank at rest {:.3} ms; refresh count climbed {:?} a second at rest", row.2, row.3, row.4, row.5, row.6, row.7, row.8);
                rows.push(row);
            }
        }
        drop(capture);
        drop((mark, pulse));
        drop(g);
        drop(own);
        focus_kept(users);
        for keep_alive in [false, true] {
            let mut gaps: Vec<f64> = rows.iter().filter(|r| r.0 == keep_alive).filter_map(|r| r.2).collect();
            gaps.sort_by(f64::total_cmp);
            println!("PROBE keep-alive {keep_alive}: shown after the move, ms, sorted: {gaps:.1?}");
        }
    }

    /// The same, second part: motion every refresh after a rest, measured two
    /// ways at once. The mark moves 2 pixels a frame for 60 frames, paced as
    /// Start paces them. Each capture frame of the test's window says which
    /// frame's position it shows, so each is tied to the moment that frame was
    /// handed over: how late each frame reached the screen, and the longest gap
    /// between frames shown. Alongside, A0's own measure: the longest gap
    /// between frames the whole desktop's compositor finished.
    #[test]
    #[ignore = "live: shows a small window of its own for about thirty seconds, never taking the keyboard"]
    fn live_probe_motion_after_a_rest() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (w, h) = (600u32, 120u32);
        let own = Own::at(mon.left + 60, mon.top + 200, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let mark = solid(&g, 10.0, 40.0, 8, 40, 0xFFFFFF);
        g.commit();
        pump_for(500);
        let capture = Capture::of(&g, &own);
        let _ = capture.latest(&g, 200);
        let mut summary = Vec::new();
        for rest in [1.2, 2.0, 1.2, 2.0, 1.2, 2.0, 1.2, 2.0] {
            mark.look(10.0, 40.0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
            g.commit();
            pump_for(150);
            let _ = capture.take(&g);
            pump_for((rest * 1000.0) as u64);
            let _ = capture.take(&g);
            // Frame k puts the mark's left edge at 10 + 2k + 2 pixels.
            // The newest frame the whole desktop's compositor says it finished, as motion starts.
            let newest = frame(completed()).map(|f| f.target as f64 / ticks_per_second());
            let mut handed = Vec::new();
            let mut shots = Vec::new();
            let mut k = 0usize;
            let (_, smooth) = paced(60, |_| {
                // Drained every frame: the capture keeps only three.
                shots.extend(capture.take(&g));
                k += 1;
                mark.look(10.0 + 2.0 * k as f32, 40.0, (1.0, 1.0), 0.0, 0.0, 1.0, (0.0, 0.0, 0.0, 0.0));
                handed.push(qpc());
                g.commit();
            });
            let end = Instant::now() + Duration::from_millis(200);
            while Instant::now() < end {
                pump();
                shots.extend(capture.take(&g));
                std::thread::sleep(Duration::from_millis(1));
            }
            // Which frame each capture shows: the mark's left edge.
            let mut seen: Vec<(usize, f64)> = Vec::new();
            for s in &shots {
                let Some(edge) = (0..s.w.min(w)).find(|&x| s.b(x, (60.0 * scale) as u32) > 200) else { continue };
                let k = ((edge as f64 - 10.0) / 2.0).round();
                if k >= 1.0 && (k as usize) <= handed.len() && seen.last().is_none_or(|l| l.0 < k as usize) {
                    seen.push((k as usize, s.at));
                }
            }
            let period = refresh_period();
            let late: Vec<f64> = seen.iter().map(|(k, at)| (at - handed[k - 1]) * 1000.0).collect();
            let first = late.first().copied();
            let worst = late.iter().copied().fold(0.0, f64::max);
            let gaps = seen.windows(2).map(|p| (p[1].1 - p[0].1) / period).fold(0.0, f64::max);
            let stale = newest.zip(handed.first()).map(|(n, h)| (h - n) * 1000.0);
            println!("  as motion started, the newest finished frame was composed {stale:.1?} ms before the first frame was handed over");
            println!(
                "rest {rest:.1} s: {} of 60 frames shown; the first shown (frame {:?}) {first:.1?} ms after it was handed over; the latest frame {worst:.1} ms late; the longest gap between frames shown {gaps:.1} refreshes; A0's measure (whole desktop) longest gap {:.1} refreshes at frame {}",
                seen.len(),
                seen.first().map(|s| s.0),
                smooth.longest,
                smooth.longest_at
            );
            summary.push((first, worst, gaps, smooth.longest));
        }
        drop(capture);
        drop(mark);
        drop(g);
        drop(own);
        focus_kept(users);
        println!("PROBE motion after a rest (first shown ms, latest ms, longest gap shown, A0's longest gap): {summary:.1?}");
    }

    /// A compositor loop on a part's transform matrix runs on its own and no
    /// look ends it. A bar 200 pixels wide in a window of the test's own fills
    /// from its left edge over 0.5 s and round again, while its look is set
    /// every frame, as Start's parts are; read from captures of the window.
    /// Then held still at half.
    #[test]
    #[ignore = "live: shows a small window of its own for about two seconds, never taking the keyboard"]
    fn live_a_loop_runs_and_a_look_never_stops_it() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (w, h) = (260u32, 60u32);
        let own = Own::at(mon.left + 60, mon.top + 200, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let bar = solid(&g, 20.0, 20.0, 200, 20, 0xFFFFFF);
        bar.run_loop("TransformMatrix._11", 0.0, 1.0, 0.5, 0.0, 0);
        g.commit();
        pump_for(200);
        let capture = Capture::of(&g, &own);
        let _ = capture.latest(&g, 100);
        let mut widths = Vec::new();
        let end = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < end {
            // A look every frame, as the parts get theirs.
            bar.look(20.0, 20.0, (1.0, 1.0), 100.0, 10.0, 1.0, (0.0, 0.0, 0.0, 0.0));
            g.commit();
            pump();
            for s in capture.take(&g) {
                widths.push((20..w.min(s.w)).filter(|&x| s.b(x, 30) > 200).count() as u32);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        bar.run_loop("TransformMatrix._11", 0.0, 1.0, 0.0, 0.5, 0);
        g.commit();
        let held = capture.latest(&g, 300);
        let still = (20..w.min(held.w)).filter(|&x| held.b(x, 30) > 200).count();
        drop(capture);
        drop(bar);
        drop(g);
        drop(own);
        focus_kept(users);
        let (least, most) = (widths.iter().copied().min().unwrap_or(0), widths.iter().copied().max().unwrap_or(0));
        let distinct = widths.iter().collect::<std::collections::HashSet<_>>().len();
        println!("LOOP: {} frames, widths {least} to {most} pixels, {distinct} distinct, with a look every frame; held at {still}", widths.len());
        assert!(widths.len() > 50 && least < 40 && most > 160 && distinct > 30, "the loop ran through the looks");
        assert!((90..=110).contains(&still), "held at half: {still}");
    }

    /// How often a style's idle life wants a frame on `b` while nothing else moves.
    fn idle_every(style: &dyn super::super::style::Style, b: &super::super::place::SheetBox) -> Option<f32> {
        style.idle_frame(b)
    }

    /// What each built style costs on the compositor, on the test's own
    /// no-activate window, through the path Start's frames take: step the
    /// moments, lay parallax over them, hand every part and module its look, cut
    /// the glass, commit. At 2560 x 1600 at 125% and 1920 x 1080 at 100%, in four
    /// parts: the boot (0.9 s, a frame every 1/120 s), at rest (1.5 s; a frame
    /// only when the style asks for one), one act and the pointer's throw across
    /// the sheet. Each frame's work on this thread is timed; the graphics card's
    /// 3D engines are read for each part (the whole PC, and this process).
    /// Visuals and blurred panes are counted against the budget: `VISUALS` (128),
    /// 3 blurred panes, blurred area no more than the sheet's.
    #[test]
    #[ignore = "live: shows a window of its own for about 20 seconds, never taking the keyboard"]
    fn live_cost_of_each_style_on_the_compositor() {
        // As Start has it: the drive trains planned off the way to a frame.
        super::super::style::deck::plan_later(true);
        use std::collections::HashMap;

        use super::super::parts::{Look, PartId, Parts};
        use super::super::place::{Rect, sample_dock, sheet_box};
        use super::super::style::{self, Life};
        use super::super::{MARGIN, Machine, Moments, depth, draw_sheet, put_looks, sample_view, stand};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, _) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let median = |v: &[f64]| {
            let mut v = v.to_vec();
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied().unwrap_or(0.0)
        };
        let worst = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
        let pct = |g: Option<(f64, f64)>| g.map_or("n/a".to_string(), |(all, ours)| format!("{all:.1}% (ours {ours:.1}%)"));
        let mut rows = Vec::new();
        for &id in style::BUILT.iter() {
            let style = style::of(id);
            let home = if id == nightsky_theme::StartStyle::Tribunal { "sortie" } else { "graphite" };
            let mut theme = nightsky_theme::resolve_for(home, &[], nightsky_theme::Mode::Dark).0;
            theme.start_style = id;
            let theme = std::sync::Arc::new(theme);
            for (name, sw, sh, scale) in [("2560x1600@125", 2048.0f32, 1280.0f32, 1.25f32), ("1920x1080@100", 1920.0, 1080.0, 1.0)] {
                let screen_r = Rect::new(0.0, 0.0, sw, sh);
                let b = sheet_box(screen_r, scale, Some(sample_dock(screen_r, theme.island_form)), theme.island_form);
                let (w, h) = (((b.sheet.w + 2.0 * MARGIN) * scale).round() as u32, ((b.sheet.h + MARGIN) * scale).round() as u32);
                let own = Own::at(mon.left + 20, mon.top + 20, w as i32, h as i32);
                let mut g = parts(&own, w, h, scale);
                g.set_theme(theme.clone());
                super::super::super::motion::set_feel(theme.motion, false);
                let mut view = sample_view();
                view.lively = true;
                let lay = style.layout(&b, &view);
                let mut sheet = Parts::default();
                draw_sheet(style, &mut sheet, &g, &b, &view, &lay);
                let glass = g.glass.as_ref().unwrap();
                // One frame as Start makes it: the moments' looks, parallax,
                // every look handed out, the sheet where it stands, the glass cut.
                let frame = |m: &Moments, sheet: &mut Parts, throw: (f32, f32), landed: bool, open: f32| {
                    let at = Instant::now();
                    let mut looks = m.looks(style, &b, &view, sheet, false, Life { open, alert: None, click: None, level: None, run: None }, true);
                    depth(&mut looks, style, &b, &view, &lay, sheet, throw, landed, scale);
                    put_looks(sheet, &looks, true);
                    let st = stand(&b);
                    glass.sheet(st.x * scale, st.y * scale, st.wide, 1.0, b.sheet.w * scale / 2.0, 0.0, st.opacity);
                    sheet.show(Some(glass), scale);
                    g.commit();
                    at.elapsed().as_secs_f64() * 1000.0
                };
                let run = |ms: u64, step: &mut dyn FnMut(f32) -> Option<f64>| {
                    let mut took = Vec::new();
                    let gpu = Gpu::start();
                    let end = Instant::now() + Duration::from_millis(ms);
                    let mut t = 0.0f32;
                    while Instant::now() < end {
                        if let Some(ms) = step(t) {
                            took.push(ms);
                        }
                        pump();
                        std::thread::sleep(Duration::from_micros(8333));
                        t += 1.0 / 120.0;
                    }
                    (took, gpu.as_ref().and_then(Gpu::since))
                };
                // The boot.
                let (mut machine, mut m) = (Machine::new(), Moments::default());
                machine.open(false);
                m.open(false, style.open(&b, &view, &lay));
                let (boot, boot_gpu) = run(900, &mut |t| {
                    machine.step(1.0 / 120.0);
                    m.step(1.0 / 120.0);
                    Some(frame(&m, &mut sheet, (0.0, 0.0), true, t))
                });
                // At rest: a frame only as often as the style's idle life asks.
                let every = idle_every(style, &b);
                let mut due = 0.0f32;
                let (rest, rest_gpu) = run(1500, &mut |t| {
                    let e = every?;
                    if t < due {
                        return None;
                    }
                    due = t + e;
                    Some(frame(&m, &mut sheet, (0.0, 0.0), true, 1.0 + t))
                });
                // Counted at rest: every visual on the sheet, and the panes of blurred glass.
                fn count(v: &windows::UI::Composition::Visual) -> usize {
                    1 + Glass::children(v).iter().map(count).sum::<usize>()
                }
                let visuals = glass.sheet_visual().and_then(|s| windows::core::Interface::cast(s).ok()).map_or(0, |v: windows::UI::Composition::Visual| count(&v));
                let cuts = sheet.cuts();
                let held = !sheet.held_modules().is_empty();
                let panes = if held { cuts.iter().filter(|(o, a)| !o.is_empty() && *a > 0.0).count() } else { 1 };
                let area = |o: &[(f32, f32)]| (0..o.len()).map(|i| o[i].0 * o[(i + 1) % o.len()].1 - o[(i + 1) % o.len()].0 * o[i].1).sum::<f32>().abs() / 2.0;
                let blurred: f32 = if held { cuts.iter().flat_map(|(o, _)| o.iter()).map(|o| area(o)).sum() } else { b.sheet.w * b.sheet.h };
                let share = blurred / (b.sheet.w * b.sheet.h);
                // One act: the first the style has, played as the conductor plays it.
                let acts = style.acts(&b, &view, &lay);
                let (act, act_gpu, act_name) = match acts.first() {
                    Some(a) => {
                        let mut played = Moments::default();
                        played.play(false, a.cues.clone());
                        let ms = (a.ms + 150.0) as u64;
                        let (took, gpu) = run(ms, &mut |t| {
                            played.step(1.0 / 120.0);
                            Some(frame(&played, &mut sheet, (0.0, 0.0), true, 2.5 + t))
                        });
                        (took, gpu, format!("{:?}", a.cues.first().map(|c| c.part).unwrap_or(PartId::Body)))
                    }
                    None => (Vec::new(), None, "none".to_string()),
                };
                // The pointer thrown across the sheet, top left to bottom right, over 0.6 s.
                let rested = Moments::default();
                let (par, par_gpu) = run(700, &mut |t| {
                    let f = (t / 0.6).min(1.0);
                    let throw = (-1.0 + 2.0 * f, -1.0 + 2.0 * f);
                    Some(frame(&rested, &mut sheet, throw, f >= 1.0, 3.0 + t))
                });
                let rest_second = (rest.iter().sum::<f64>() / 1.5).abs();
                rows.push(format!(
                    "| {id:?} | {name} | {visuals} visuals, {panes} blurred panes, blurred area {share:.2} of the sheet | boot {} frames: median {:.3} ms, worst {:.3} ms; GPU {} | rest: {} frames, {:.1} ms a second; GPU {} | act {act_name}: {} frames, median {:.3} ms, worst {:.3} ms; GPU {} | parallax: {} frames, median {:.3} ms, worst {:.3} ms; GPU {} |",
                    boot.len(),
                    median(&boot),
                    worst(&boot),
                    pct(boot_gpu),
                    rest.len(),
                    rest_second,
                    pct(rest_gpu),
                    act.len(),
                    median(&act),
                    worst(&act),
                    pct(act_gpu),
                    par.len(),
                    median(&par),
                    worst(&par),
                    pct(par_gpu)
                ));
                drop(sheet);
                drop(g);
                drop(own);
                let _ = HashMap::<PartId, Look>::new();
                let budget = visuals <= super::super::parts::VISUALS && panes <= 3 && share <= 1.0;
                println!("{}", rows.last().unwrap());
                assert!(budget, "{id:?} {name}: over the visual budget: {visuals} visuals, {panes} panes, {share:.2}");
                assert!(median(&boot) <= 4.0 && worst(&boot) <= 8.0, "{id:?} {name}: the boot's frames");
                assert!(rest_second <= 100.0, "{id:?} {name}: at rest");
            }
        }
        focus_kept(users);
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
        println!("COST:");
        for r in rows {
            println!("{r}");
        }
    }

    /// A gear for these checks: teeth round a body, a dark hub and four bolt
    /// heads, `r` DIPs out from (`cx`, `cy`).
    fn spike_gear(g: &Gfx, cx: f32, cy: f32, r: f32, teeth: usize, rgb: u32) {
        let (r0, r1) = (r * 0.8, r);
        let step = std::f32::consts::TAU / teeth as f32;
        let (base, tip) = (step * 0.28, step * 0.17);
        let at = |rad: f32, a: f32| (cx + rad * a.cos(), cy + rad * a.sin());
        let quads: Vec<[(f32, f32); 4]> = (0..teeth).map(|i| {
            let a = i as f32 * step;
            [at(r0, a - base), at(r1, a - tip), at(r1, a + tip), at(r0, a + base)]
        }).collect();
        g.fill_quads(&quads, rgb, 1.0);
        let body = r * 0.84;
        g.fill_round(rect(cx - body, cy - body, 2.0 * body, 2.0 * body), body, rgb, 1.0);
        let hub = r * 0.28;
        g.fill_round(rect(cx - hub, cy - hub, 2.0 * hub, 2.0 * hub), hub, 0x1A1E26, 1.0);
        for k in 0..4 {
            let (x, y) = at(r * 0.56, std::f32::consts::FRAC_PI_4 + k as f32 * std::f32::consts::FRAC_PI_2);
            let bolt = (r * 0.07).max(1.5);
            g.fill_round(rect(x - bolt, y - bolt, 2.0 * bolt, 2.0 * bolt), bolt, 0xC9D0DC, 1.0);
        }
    }

    /// Short-lived parts on the real compositor: their sprites are lent from
    /// the sheet's pool and handed back as they go, so however many moves come
    /// and go the sheet never holds more than the pool's cap of them; a part
    /// over the cap has no sprite until one comes back.
    #[test]
    #[ignore = "live: shows a window of its own for under a second, never taking the keyboard"]
    fn live_short_lived_parts_borrow_sprites_and_hand_them_back() {
        use super::super::parts::{BRIEF_SPRITES, PartId, Parts};
        use super::super::place::Rect;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, _) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let own = Own::at(mon.left + 20, mon.top + 20, 400, 200);
        let g = parts(&own, 400, 200, 1.0);
        let sheet_count = || {
            let v: windows::UI::Composition::Visual = g.glass.as_ref().unwrap().sheet_visual().unwrap().cast().unwrap();
            Glass::children(&v).len()
        };
        // What the sheet holds of its own (its panes), before any part.
        let own_visuals = sheet_count();
        let mut sheet = Parts::default();
        let round = |sheet: &mut Parts, ids: std::ops::Range<u8>| {
            sheet.begin();
            for k in ids {
                let at = Rect::new(f32::from(k % 20) * 18.0, f32::from(k / 20) * 18.0 + 10.0, 14.0, 14.0);
                sheet.set(&g, PartId::Brief(k), at, 1, |g| g.fill_round(rect(at.x, at.y, at.w, at.h), 0.0, 0xFFFFFF, 1.0));
            }
            sheet.end();
            sheet.show(g.glass.as_ref(), 1.0);
            g.commit();
            pump();
        };
        // More than the pool holds at once: only its cap get sprites.
        round(&mut sheet, 0..(BRIEF_SPRITES as u8 + 4));
        let first = (sheet.brief_counts(), sheet_count() - own_visuals);
        // Most go: their sprites are kept, unseen, for the next.
        round(&mut sheet, 0..2);
        let fewer = (sheet.brief_counts(), sheet_count() - own_visuals);
        // Moves come and go: the same sprites, lent again.
        for k in 0..20u8 {
            round(&mut sheet, (k * 3)..(k * 3 + 5));
        }
        let after = (sheet.brief_counts(), sheet_count() - own_visuals);
        drop(sheet);
        drop(g);
        drop(own);
        focus_kept(users);
        println!("POOL: at most {BRIEF_SPRITES}; (out, peak, in all), sprites on the sheet: first {first:?}, fewer {fewer:?}, after twenty moves {after:?}");
        assert_eq!(first, ((BRIEF_SPRITES, BRIEF_SPRITES, BRIEF_SPRITES), BRIEF_SPRITES), "no more than the cap at once");
        assert_eq!(fewer, ((2, BRIEF_SPRITES, BRIEF_SPRITES), BRIEF_SPRITES), "the rest handed back and kept, unseen");
        assert_eq!(after, ((5, BRIEF_SPRITES, BRIEF_SPRITES), BRIEF_SPRITES), "lent again: nothing new made");
    }

    /// The machine's cost: Flight Deck, Lively, on the build PC's 2560 x 1600
    /// at 125%, as Start's frames take it (the cost test's path), alone and
    /// then with 30 gears more: turning on the compositor (a turn loop each),
    /// and turned by their looks on twos (12 steps a second) through the boot.
    /// For each: the visuals on the sheet, the boot's frames and the graphics
    /// card's 3D engines while it opens (three boots) and at rest (2 s). With
    /// \`NIGHTSKY_SPIKE_SHOT\` set, pictures of the test's own window cropped to
    /// the sheet, and the gears close up.
    #[test]
    #[ignore = "live: shows a window of its own for about 15 seconds, never taking the keyboard"]
    fn live_spike_the_machine_on_the_compositor() {
        use super::super::parts::{Channel, Look, Loop, PartId, Parts};
        use super::super::place::{Rect, sample_dock, sheet_box};
        use super::super::style::{self, Life};
        use super::super::{MARGIN, Machine, Moments, depth, draw_sheet, put_looks, sample_view, stand};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, _) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let median = |v: &[f64]| {
            let mut v = v.to_vec();
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied().unwrap_or(0.0)
        };
        let worst = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
        let mean = |v: &[(f64, f64)]| (v.iter().map(|g| g.0).sum::<f64>() / v.len().max(1) as f64, v.iter().map(|g| g.1).sum::<f64>() / v.len().max(1) as f64);
        let shots = std::env::var_os("NIGHTSKY_SPIKE_SHOT").map(std::path::PathBuf::from);
        let id = nightsky_theme::StartStyle::Deck;
        let st = style::of(id);
        let mut theme = nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0;
        theme.start_style = id;
        let theme = std::sync::Arc::new(theme);
        let (sw, sh, scale) = (2048.0f32, 1280.0f32, 1.25f32);
        let screen_r = Rect::new(0.0, 0.0, sw, sh);
        let b = sheet_box(screen_r, scale, Some(sample_dock(screen_r, theme.island_form)), theme.island_form);
        let (w, h) = (((b.sheet.w + 2.0 * MARGIN) * scale).round() as u32, ((b.sheet.h + MARGIN) * scale).round() as u32);
        // The gears: three rows of ten across the sheet's lower half, 28 to 64 DIPs across.
        let gears: Vec<(PartId, Rect, usize, f32)> = (0..30u8)
            .map(|k| {
                let d = 28.0 + f32::from(k % 7) * 6.0;
                let (col, row) = (f32::from(k % 10), f32::from(k / 10));
                let x = 60.0 + col * (b.sheet.w - 120.0) / 10.0;
                let y = b.sheet.h * 0.52 + row * 76.0;
                (PartId::Own(160 + k), Rect::new(x.round(), y.round(), d, d), 10 + usize::from(k % 4) * 4, if k % 2 == 0 { 1.0 } else { -1.0 })
            })
            .collect();
        #[derive(Clone, Copy, PartialEq)]
        enum Gears {
            None,
            /// This many turning on the compositor, the rest still.
            Looping(usize),
            Stepped,
            /// This many turning on the compositor in held steps, 12 a second
            /// (a key-frame loop with step easing), the rest still.
            LoopStepped(usize),
        }
        let mut rows = Vec::new();
        for mode in [Gears::None, Gears::Looping(30), Gears::Looping(4), Gears::Looping(1), Gears::Stepped, Gears::LoopStepped(30), Gears::LoopStepped(2)] {
            let own = Own::at(mon.left + 20, mon.top + 20, w as i32, h as i32);
            let mut g = parts(&own, w, h, scale);
            g.set_theme(theme.clone());
            super::super::super::motion::set_feel(theme.motion, false);
            let mut view = sample_view();
            view.lively = true;
            let lay = st.layout(&b, &view);
            let mut sheet = Parts::default();
            draw_sheet(st, &mut sheet, &g, &b, &view, &lay);
            if mode != Gears::None {
                for (k, &(gid, at, teeth, dir)) in gears.iter().enumerate() {
                    sheet.set(&g, gid, at, 1, |g| spike_gear(g, at.x + at.w / 2.0, at.y + at.h / 2.0, at.w / 2.0, teeth, 0x8A93A6));
                    if matches!(mode, Gears::Looping(n) if k < n) {
                        let period = 6.0 + (k % 5) as f32 * 3.0;
                        sheet.set_loop(gid, Some(Loop { channel: Channel::Turn, from: 0.0, to: 360.0 * dir, period, phase: (k as f32 * 0.13).fract(), key: 1, steps: 0 }));
                    }
                    // A tooth's worth (7.5°) a step, 12 steps a second: 48 steps round in 4 s.
                    if matches!(mode, Gears::LoopStepped(n) if k < n) {
                        sheet.set_loop(gid, Some(Loop { channel: Channel::Turn, from: 0.0, to: 360.0 * dir, period: 4.0, phase: (k as f32 * 0.13).fract(), key: 1, steps: 48 }));
                    }
                }
            }
            let glass = g.glass.as_ref().unwrap();
            let frame = |m: &Moments, sheet: &mut Parts, open: f32| {
                let at = Instant::now();
                let mut looks = m.looks(st, &b, &view, sheet, false, Life { open, alert: None, click: None, level: None, run: None }, true);
                depth(&mut looks, st, &b, &view, &lay, sheet, (0.0, 0.0), true, scale);
                put_looks(sheet, &looks, true);
                if mode == Gears::Stepped {
                    // On twos: a tooth's worth (7.5°) twelve times a second.
                    let steps = (open * 12.0).floor();
                    for &(gid, _, _, dir) in &gears {
                        sheet.look(gid, Look::turned(steps * 7.5 * dir));
                    }
                }
                let s = stand(&b);
                glass.sheet(s.x * scale, s.y * scale, s.wide, 1.0, b.sheet.w * scale / 2.0, 0.0, s.opacity);
                sheet.show(Some(glass), scale);
                g.commit();
                at.elapsed().as_secs_f64() * 1000.0
            };
            let run = |ms: u64, step: &mut dyn FnMut(f32) -> Option<f64>| {
                let mut took = Vec::new();
                let gpu = Gpu::start();
                let end = Instant::now() + Duration::from_millis(ms);
                let mut t = 0.0f32;
                while Instant::now() < end {
                    if let Some(ms) = step(t) {
                        took.push(ms);
                    }
                    pump();
                    std::thread::sleep(Duration::from_micros(8333));
                    t += 1.0 / 120.0;
                }
                (took, gpu.as_ref().and_then(Gpu::since))
            };
            let (mut boot, mut boot_gpu) = (Vec::new(), Vec::new());
            let mut m = Moments::default();
            for _ in 0..3 {
                let mut machine = Machine::new();
                m = Moments::default();
                machine.open(false);
                m.open(false, st.open(&b, &view, &lay));
                let (took, gpu) = run(900, &mut |t| {
                    machine.step(1.0 / 120.0);
                    m.step(1.0 / 120.0);
                    Some(frame(&m, &mut sheet, t))
                });
                boot.extend(took);
                boot_gpu.extend(gpu);
                pump_for(300);
            }
            // At rest: a frame only as often as the style's idle life asks; the gears stand still or loop.
            let every = st.idle_frame(&b);
            let mut due = 0.0f32;
            let (rest, rest_gpu) = run(2000, &mut |t| {
                let e = every?;
                if t < due {
                    return None;
                }
                due = t + e;
                Some(frame(&m, &mut sheet, 1.0 + t))
            });
            fn count(v: &windows::UI::Composition::Visual) -> usize {
                1 + Glass::children(v).iter().map(count).sum::<usize>()
            }
            let visuals = glass.sheet_visual().and_then(|s| windows::core::Interface::cast(s).ok()).map_or(0, |v: windows::UI::Composition::Visual| count(&v));
            let name = match mode {
                Gears::None => "Flight Deck alone".to_string(),
                Gears::Looping(n) => format!("with 30 gears, {n} turning on the compositor"),
                Gears::Stepped => "with 30 gears turned by looks on twos".to_string(),
                Gears::LoopStepped(n) => format!("with 30 gears, {n} turning in held steps on the compositor"),
            };
            // The gears stepped on twos at rest, as the dial turning on and on would.
            let stepping = (mode == Gears::Stepped).then(|| {
                let mut next = 0.0f32;
                run(2000, &mut |t| {
                    if t < next {
                        return None;
                    }
                    next = t + 1.0 / 12.0;
                    Some(frame(&m, &mut sheet, 1.0 + t))
                })
            });
            let (all, ours) = mean(&boot_gpu);
            let rest_pct = rest_gpu.map_or("n/a".to_string(), |(a, o)| format!("{a:.1}% (ours {o:.1}%)"));
            rows.push(format!(
                "| {name} | {visuals} visuals | boot, three: {} frames, median {:.3} ms, worst {:.3} ms; GPU {all:.1}% (ours {ours:.1}%) | rest 2 s: {} frames, {:.1} ms; GPU {rest_pct} |",
                boot.len(),
                median(&boot),
                worst(&boot),
                rest.len(),
                rest.iter().sum::<f64>()
            ));
            if let Some((took, gpu)) = &stepping {
                let pct = gpu.map_or("n/a".to_string(), |(a, o)| format!("{a:.1}% (ours {o:.1}%)"));
                rows.push(format!("| ... stepping all 30 on twos at rest | | {} frames, median {:.3} ms, worst {:.3} ms | GPU {pct} |", took.len(), median(took), worst(took)));
            }
            println!("{}", rows.last().unwrap());
            if let (Some(dir), true) = (&shots, matches!(mode, Gears::Looping(30) | Gears::Stepped)) {
                std::fs::create_dir_all(dir).unwrap();
                let capture = Capture::of(&g, &own);
                // The capture under way before the sheet changes, so the change makes a frame.
                pump_for(200);
                if mode == Gears::Stepped {
                    // Each gear held a step further than the last: 0, 3.75, 7.5 ... degrees.
                    for (k, &(gid, ..)) in gears.iter().enumerate() {
                        sheet.look(gid, Look::turned(k as f32 * 3.75));
                    }
                    sheet.show(Some(glass), scale);
                    g.commit();
                }
                // A window that stands still makes no frames: the first gear
                // nudged by a hair until one comes.
                let mut shot = None;
                for k in 0..40 {
                    if mode == Gears::Stepped {
                        sheet.look(gears[0].0, Look::turned(k as f32 * 1.0e-3));
                        sheet.show(Some(glass), scale);
                        g.commit();
                    }
                    pump_for(50);
                    if let Some(s) = capture.take(&g).pop() {
                        shot = Some(s);
                        break;
                    }
                }
                let shot = shot.expect("a frame from the capture");
                drop(capture);
                let s = stand(&b);
                let (x, y) = ((s.x * scale).round() as u32, (s.y * scale).round() as u32);
                let (cw, ch) = (((b.sheet.w * scale) as u32).min(shot.w - x), ((b.sheet.h * scale) as u32).min(shot.h - y));
                let tag = if mode == Gears::Stepped { "stepped" } else { "looping" };
                let path = dir.join(format!("m0-deck-graphite-2560x1600@125-gears-{tag}.png"));
                nightsky_win::image::save_png(&path, &shot.crop(x, y, cw, ch), cw, ch).unwrap();
                println!("saved {}", path.display());
                // Close up: the first row's gears, as drawn on screen.
                let row = gears[0].1;
                let last = gears[9].1;
                let (gx, gy) = (x + (row.x * scale) as u32 - 8, y + (row.y * scale) as u32 - 8);
                let (gw, gh) = ((((last.right() - row.x) * scale) as u32 + 16).min(shot.w - gx), ((64.0 * scale) as u32 + 16).min(shot.h - gy));
                let path = dir.join(format!("m0-gears-close-{tag}.png"));
                nightsky_win::image::save_png(&path, &shot.crop(gx, gy, gw, gh), gw, gh).unwrap();
                println!("saved {}", path.display());
            }
            drop(sheet);
            drop(g);
            drop(own);
            pump_for(300);
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
        focus_kept(users);
        println!("MACHINE:");
        for r in rows {
            println!("{r}");
        }
    }

    /// What the crown's crawl costs at rest: Flight Deck, Lively, on the build
    /// PC's 2560 x 1600 at 125%, standing still with its crawl running on the
    /// compositor, then rested (as after a minute untouched), then running and
    /// rested again; 3 s of the graphics card's 3D engines each, nothing else
    /// moving.
    #[test]
    #[ignore = "live: shows a window of its own for about 14 seconds, never taking the keyboard"]
    fn live_the_crawl_costs_what_rest_costs() {
        use super::super::parts::Parts;
        use super::super::place::{Rect, sample_dock, sheet_box};
        use super::super::style;
        use super::super::{MARGIN, draw_sheet, sample_view, stand};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, _) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let id = nightsky_theme::StartStyle::Deck;
        let st = style::of(id);
        let mut theme = nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0;
        theme.start_style = id;
        let theme = std::sync::Arc::new(theme);
        let (sw, sh, scale) = (2048.0f32, 1280.0f32, 1.25f32);
        let screen_r = Rect::new(0.0, 0.0, sw, sh);
        let b = sheet_box(screen_r, scale, Some(sample_dock(screen_r, theme.island_form)), theme.island_form);
        let (w, h) = (((b.sheet.w + 2.0 * MARGIN) * scale).round() as u32, ((b.sheet.h + MARGIN) * scale).round() as u32);
        let own = Own::at(mon.left + 20, mon.top + 20, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let mut sheet = Parts::default();
        let glass = g.glass.as_ref().unwrap();
        let mut rows = Vec::new();
        for resting in [false, true, false, true] {
            let mut view = sample_view();
            view.lively = true;
            view.resting = resting;
            let lay = st.layout(&b, &view);
            draw_sheet(st, &mut sheet, &g, &b, &view, &lay);
            let s = stand(&b);
            glass.sheet(s.x * scale, s.y * scale, s.wide, 1.0, b.sheet.w * scale / 2.0, 0.0, s.opacity);
            sheet.show(Some(glass), scale);
            g.commit();
            pump_for(500);
            let gpu = Gpu::start();
            pump_for(3000);
            let got = gpu.as_ref().and_then(Gpu::since);
            rows.push((resting, got));
            println!("CRAWL {}: GPU {}", if resting { "rested" } else { "running" }, got.map_or("n/a".to_string(), |(a, o)| format!("{a:.2}% (ours {o:.2}%)")));
        }
        drop(sheet);
        drop(g);
        drop(own);
        focus_kept(users);
        let mean = |r: bool| {
            let v: Vec<f64> = rows.iter().filter(|x| x.0 == r).filter_map(|x| x.1.map(|g| g.0)).collect();
            v.iter().sum::<f64>() / v.len().max(1) as f64
        };
        println!("CRAWL: running {:.2}%, rested {:.2}%: the crawl costs {:.2}% at rest", mean(false), mean(true), mean(false) - mean(true));
    }

    /// What the first frame of an open costs on the graphics card, step by
    /// step, as `Start::open` makes it (the parts empty, as on the first
    /// open after a change of screen), after the daemon's own warm-up (the
    /// process's first words and effects, drawn in idle time as
    /// `Start::prepare` does): on the test's own no-activate window, never
    /// taking the keyboard. Each built style on the build PC's 2560 x 1600 at
    /// 125%, three times; the last two counted. Printed by step: the layout,
    /// the modules, what lands on each, the shadows, the glows, the rig, the
    /// style's own parts, and the show and commit.
    #[test]
    #[ignore = "live: shows a window of its own for about two seconds, never taking the keyboard"]
    fn live_an_opens_first_draw_holds_its_budget() {
        use super::super::place::{Rect, sample_dock, sheet_box};
        use super::super::style;
        use super::super::{MARGIN, put_looks, sample_view};
        use super::super::parts::Parts;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        // As Start has it: a slow plan (the drive trains) is made on a thread
        // of its own, never on the way to a frame. Cold: nothing warmed first.
        style::deck::plan_later(true);
        let (mon, _) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        for &id in style::BUILT.iter() {
            let st = style::of(id);
            let mut t = nightsky_theme::resolve_for("divergence", &[], nightsky_theme::Mode::Dark).0;
            t.start_style = id;
            let t = std::sync::Arc::new(t);
            let (scale, sr) = (1.25f32, Rect::new(0.0, 0.0, 2048.0, 1280.0));
            let b = sheet_box(sr, scale, Some(sample_dock(sr, t.island_form)), t.island_form);
            let (w, h) = (((b.sheet.w + 2.0 * MARGIN) * scale).round() as u32, ((b.sheet.h + MARGIN) * scale).round() as u32);
            let own = Own::at(mon.left + 20, mon.top + 20, w as i32, h as i32);
            let mut g = parts(&own, w, h, scale);
            g.set_theme(t.clone());
            // The daemon's warm-up, a few seconds after it starts (as
            // `Start::prepare` draws the sheet, hidden): the process's first
            // words and effects are drawn there, never on an open.
            {
                let view = super::super::View { lively: true, ..sample_view() };
                let lay = st.layout(&b, &view);
                let at = Instant::now();
                let mut warm = Parts::default();
                super::super::draw_sheet(st, &mut warm, &g, &b, &view, &lay);
                g.commit();
                println!("WARM-UP {id:?}: {:.1} ms (idle, a few seconds after the daemon starts)", at.elapsed().as_secs_f64() * 1000.0);
            }
            let mut runs: Vec<Vec<(&str, f64)>> = Vec::new();
            let mut after: Vec<f64> = Vec::new();
            for _ in 0..3 {
                let mut view = sample_view();
                view.lively = true;
                let mut steps = Vec::new();
                let mut at = Instant::now();
                let mut lap = |name: &'static str, steps: &mut Vec<(&str, f64)>| {
                    steps.push((name, at.elapsed().as_secs_f64() * 1000.0));
                    at = Instant::now();
                };
                let lay = st.layout(&b, &view);
                lap("layout", &mut steps);
                let mods = st.modules(&b, &view, &lay);
                let mut sheet = Parts::default();
                // As a Lively open draws: what's lit at once first, the rest one a frame.
                let (first, later) = super::super::first_modules(&mods, &b, super::super::boot::band(&lay, &view));
                sheet.let_in(first.clone());
                sheet.hold(&mods, true);
                sheet.begin();
                lap("modules", &mut steps);
                if super::super::module::whole(&mods) {
                    super::super::draw_sheet(st, &mut sheet, &g, &b, &view, &lay);
                    lap("the slab, all of it", &mut steps);
                } else {
                    // As `draw_sheet` draws it: all of it as one batch.
                    g.batch();
                    super::super::tier::landed(&mut sheet, &g, &b, &mods);
                    lap("what lands", &mut steps);
                    super::super::tier::shadows(&mut sheet, &g, &b, &mods);
                    lap("shadows", &mut steps);
                    super::super::tier::glows(&mut sheet, &g, &b, &mods);
                    lap("glows", &mut steps);
                    super::super::rig::draw(&mut sheet, &g, &b, &st.rig(&b, &view, &lay), &mods);
                    lap("rig", &mut steps);
                    st.draw(&mut sheet, &g, &b, &view, &lay);
                    lap("the style's parts", &mut steps);
                    g.batch_end().unwrap();
                    lap("the batch drawn and painted", &mut steps);
                    sheet.end();
                }
                put_looks(&mut sheet, &std::collections::HashMap::new(), true);
                sheet.show(g.glass.as_ref(), scale);
                g.commit();
                lap("show and commit", &mut steps);
                let _ = view.seconds;
                runs.push(steps);
                // The frames after: one module each.
                let mut so_far = first.unwrap_or_default();
                for m in later {
                    so_far.push(m);
                    sheet.let_in(Some(so_far.clone()));
                    let at = Instant::now();
                    super::super::draw_sheet(st, &mut sheet, &g, &b, &view, &lay);
                    sheet.show(g.glass.as_ref(), scale);
                    g.commit();
                    after.push(at.elapsed().as_secs_f64() * 1000.0);
                }
            }
            drop(g);
            drop(own);
            for steps in &runs {
                let total: f64 = steps.iter().map(|(_, ms)| ms).sum();
                println!("FIRST {id:?}: {total:.1} ms: {}", steps.iter().map(|(n, ms)| format!("{n} {ms:.1}")).collect::<Vec<_>>().join(", "));
            }
            let first_ms = runs.iter().map(|s| s.iter().map(|(_, ms)| ms).sum::<f64>()).fold(0.0, f64::max);
            let worst_after = after.iter().copied().fold(0.0, f64::max);
            println!("FIRST {id:?}: worst first draw {first_ms:.1} ms; each later frame's module: worst {worst_after:.1} ms over {} frames", after.len());
            // The open's own draw with every part to draw again: the cold path,
            // an open after its graphics were let go (two minutes closed) or on
            // another screen. It draws every module the first frame's band
            // crosses (Deck 3, not 1), as one batch (a flush to the card for
            // the batch and each blur, not one a part): 15 ms, with margin,
            // well inside the 50 ms the open has; each frame after inside a
            // frame's 8.
            assert!(first_ms <= 15.0, "{id:?}: the first draw took {first_ms:.1} ms");
            assert!(worst_after <= 8.0, "{id:?}: a later module took {worst_after:.1} ms");
        }
        focus_kept(users);
    }

    /// A little after the daemon starts, Start gets ready for its first open
    /// without showing anything (C1): its window made but hidden, its graphics
    /// on the card once made, every part drawn. What an open then draws for
    /// the same view: nothing. Start's window stays hidden and the window in
    /// front keeps the keyboard.
    #[test]
    #[ignore = "live: makes Start's window, hidden, and its graphics; never shows it or takes the keyboard"]
    fn live_start_gets_ready_for_its_first_open_without_showing() {
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

        use super::super::{Ask, IDLE_CLOSE, Start, draw_sheet};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _queue = dispatcher_queue();
        let users = front();
        let theme = std::sync::Arc::new(nightsky_theme::by_id("graphite"));
        let mut start = Start::new(theme.clone());
        assert!(!start.prepare_due(Instant::now()), "not unless asked");
        start.prepare_after(Duration::ZERO);
        assert!(start.prepare_due(Instant::now()) && start.wake_at().is_some(), "due, and the loop wakes for it");
        // SAFETY: a plain query.
        let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        let began = Instant::now();
        let mut tries = 0;
        let mut ready = false;
        while !ready && began.elapsed() < Duration::from_secs(3) {
            tries += 1;
            ready = start.prepare(screen, Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: IDLE_CLOSE, lively_on_battery: false });
            if !ready {
                pump_for(20);
            }
        }
        // Then a slice an idle turn, as the island's loop wakes for them.
        let mut slices = 0;
        while start.preparing() && began.elapsed() < Duration::from_secs(3) {
            assert!(start.wake_at().is_some(), "the loop wakes for the next slice");
            start.turn(Instant::now());
            slices += 1;
            pump_for(16);
        }
        println!("READY: {slices} slices after the first");
        let took = began.elapsed();
        let hwnd = start.hwnd.expect("its window");
        // SAFETY: a plain query of Start's own window.
        let shown = unsafe { IsWindowVisible(hwnd) }.as_bool();
        let on_card = start.card.as_ref().is_some_and(|c| start.gfx.as_ref().unwrap().on_card(c));
        let parts = start.parts.ids().count();
        let b = start.parts_for.expect("drawn for a sheet");
        let lay = start.style().layout(&b, &start.view);
        let again = draw_sheet(start.style(), &mut start.parts, start.gfx.as_ref().unwrap(), &b, &start.view, &lay);
        println!("READY: in {took:?} over {tries} tries; on the card {on_card}; {parts} parts drawn; drawn again for the same view: {again}; shown {shown}");
        start.lose();
        focus_kept(users);
        assert!(ready && !start.prepare_due(Instant::now()), "ready, once");
        assert!(!shown, "nothing shown");
        assert!(on_card, "on the card");
        assert!(parts > 20, "every part drawn");
        assert!(!again, "an open draws nothing more for the same view");
    }

    /// Idle life on the real Start, never taking the keyboard: Flight Deck
    /// opened Lively on the main screen, shown no-activate and never brought in
    /// front, run through its own turns for about 9 s. The first act comes 1.1
    /// s after the open; input heard at 3.5 s holds every act for 2 s; the next
    /// comes within the longest wait after that; acts come one at a time; and
    /// while one runs, its parts show. Prints the timeline.
    #[test]
    #[ignore = "live: shows Start no-activate over the screen's foot for about 9 seconds, never taking the keyboard"]
    fn live_idle_life_plays_without_the_keyboard() {
        use super::super::parts::PartId;
        use super::super::style::Life;
        use super::super::{Ask, IDLE_CLOSE, NO_KEYBOARD, Start};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        // Per-monitor aware, as nightskyd is.
        let _ = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let mut theme = nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0;
        theme.start_style = nightsky_theme::StartStyle::Deck;
        let theme = std::sync::Arc::new(theme);
        let mut start = Start::new(theme.clone());
        // SAFETY: a plain query.
        let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        let ask = || Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: IDLE_CLOSE, lively_on_battery: true };
        // Warm first, as the daemon is a few seconds after it starts.
        let began = Instant::now();
        while !start.prepare(screen, ask()) && began.elapsed() < Duration::from_secs(3) {
            pump_for(20);
        }
        NO_KEYBOARD.with(|k| k.set(true));
        start.open(screen, ask());
        NO_KEYBOARD.with(|k| k.set(false));
        let hwnd = start.hwnd.expect("its window");
        let opened = Instant::now();
        let mut heard_at = None;
        let mut shown_in_acts = 0usize;
        let mut frames = 0usize;
        let mut last = Instant::now();
        while opened.elapsed() < Duration::from_secs(9) {
            let now = Instant::now();
            if heard_at.is_none() && opened.elapsed() >= Duration::from_millis(3500) {
                start.hush();
                heard_at = Some(start.opened_at.elapsed().as_secs_f32());
            }
            start.turn(now);
            start.step(now.duration_since(last).as_secs_f32());
            last = now;
            frames += 1;
            // While an act runs, its parts show (the sheet's own, and the parts
            // the machine's lend), or move (the machine's own).
            if let Some(b) = start.sheet {
                let looks = start.moments.looks(start.style(), &b, &start.view, &start.parts, false, Life::default(), true);
                let shown = looks.iter().any(|(id, l)| matches!(id, PartId::Act(_) | PartId::Beneath(_) | PartId::Brief(_)) && l.opacity > 0.05);
                let t = now.saturating_duration_since(start.opened_at).as_secs_f32();
                if shown || start.conductor.playing(t) && start.moments.moving() {
                    shown_in_acts += 1;
                }
            }
            pump();
            std::thread::sleep(Duration::from_millis(8));
        }
        // SAFETY: a plain query of Start's own window.
        let in_front = front() == hwnd.0 as isize;
        let played = start.played.clone();
        let acts = start.style().acts(&start.sheet.unwrap(), &start.view, &start.lay);
        start.lose();
        focus_kept(users);
        let heard = heard_at.expect("input heard");
        println!("IDLE: {frames} turns; input heard at {heard:.2} s; acts started (s since the open, which, how long):");
        for (t, i) in &played {
            println!("  {t:.2} s: act {i}, {:.0} ms", acts[*i].ms);
        }
        println!("frames with an act's parts showing or moving: {shown_in_acts}");
        assert!(!in_front, "Start never came in front");
        let first = played.first().expect("an act").0;
        assert!((1.05..=1.4).contains(&first), "the first act at {first:.2} s");
        for (t, _) in &played {
            assert!(!(heard..heard + 2.0 - 0.02).contains(t), "an act at {t:.2} s, within 2 s of input at {heard:.2} s");
        }
        assert!(played.iter().any(|(t, _)| *t >= heard + 2.0 && *t <= heard + 2.0 + 4.2 + 2.3), "an act soon after the quiet: {played:?}");
        for w in played.windows(2) {
            assert!(w[1].0 - w[0].0 >= 2.8 - 0.05 || w[1].0 >= heard + 2.0 - 0.02, "two acts too close: {w:?}");
        }
        assert!(shown_in_acts > 10, "the acts' parts show or move while they run");
    }

    /// The drive train on the real Start, never taking the keyboard: Flight
    /// Deck opened Lively on the main screen, shown no-activate and never
    /// brought in front, given rows to step through, and turned three clicks by
    /// the dial from code (as the dial's own messages arrive), 700 ms apart.
    /// The shaft counts them; C's turn, as handed to its sprite each frame,
    /// steps in held steps (several frames each) and lands a tooth on; a
    /// click's own work (the dial's step through to its cues) stays under 0.5
    /// ms, and the frames it plays stay cheap.
    #[test]
    #[ignore = "live: shows Start no-activate over the screen's foot for about 4 seconds, never taking the keyboard"]
    fn live_the_dial_turns_the_drive_train_smoothly() {
        use super::super::super::nav::Nav;
        use super::super::style::deck;
        use super::super::{Ask, IDLE_CLOSE, NO_KEYBOARD, Start, sample_view};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let mut theme = nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0;
        theme.start_style = nightsky_theme::StartStyle::Deck;
        let theme = std::sync::Arc::new(theme);
        let mut start = Start::new(theme.clone());
        // SAFETY: a plain query.
        let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        let ask = || Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: IDLE_CLOSE, lively_on_battery: true };
        let began = Instant::now();
        while !start.prepare(screen, ask()) && began.elapsed() < Duration::from_secs(3) {
            pump_for(20);
        }
        NO_KEYBOARD.with(|k| k.set(true));
        start.open(screen, ask());
        NO_KEYBOARD.with(|k| k.set(false));
        let hwnd = start.hwnd.expect("its window");
        start.results("", sample_view().rows);
        let c = deck::TRAIN[0][0];
        let opened = Instant::now();
        let mut last = Instant::now();
        let (mut clicks, mut turns, mut frames_in_click, mut boot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut clicked_at: Option<Instant> = None;
        while opened.elapsed() < Duration::from_millis(1500 + 3 * 700) {
            let now = Instant::now();
            let due = opened.elapsed() >= Duration::from_millis(1500 + clicks.len() as u64 * 700) && clicks.len() < 3;
            if due {
                let at = Instant::now();
                start.nav(Nav::Turn(true));
                clicks.push(at.elapsed().as_secs_f64() * 1000.0);
                clicked_at = Some(Instant::now());
            }
            let at = Instant::now();
            start.turn(now);
            start.step(now.duration_since(last).as_secs_f32());
            let took = at.elapsed().as_secs_f64() * 1000.0;
            last = now;
            if clicked_at.is_none() && opened.elapsed() < Duration::from_millis(900) {
                boot.push(took);
            }
            if let Some(t) = clicked_at.filter(|t| t.elapsed() < Duration::from_millis(600)) {
                frames_in_click.push(took);
                turns.push((clicks.len(), t.elapsed().as_secs_f32() * 1000.0, start.parts.look_of(c).map_or(f32::NAN, |l| l.turn)));
            }
            pump();
            std::thread::sleep(Duration::from_millis(8));
        }
        let in_front = front() == hwnd.0 as isize;
        let shaft = start.shaft();
        let rate = deck::trains_on(&start.sheet.unwrap())[0].1[0].rate;
        start.lose();
        focus_kept(users);
        let mut sorted = frames_in_click.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        let worst = sorted.last().copied().unwrap_or(0.0);
        boot.sort_by(f64::total_cmp);
        let boot_median = boot.get(boot.len() / 2).copied().unwrap_or(0.0);
        println!("TRAIN: shaft {shaft}; clicks took {clicks:.3?} ms; frames during the clicks: {}, median {median:.3} ms, worst {worst:.3} ms; the boot's frames for comparison: {}, median {boot_median:.3} ms", frames_in_click.len(), boot.len());
        for n in 1..=3 {
            let seen: Vec<(f32, f32)> = turns.iter().filter(|t| t.0 == n).map(|t| (t.1, t.2)).collect();
            let mut steps = seen.iter().map(|t| t.1).collect::<Vec<_>>();
            steps.dedup();
            println!("  click {n}: {} frames, {} values: {:?}", seen.len(), steps.len(), steps.iter().map(|v| (v / rate * 100.0).round() / 100.0).collect::<Vec<_>>());
            // Every frame a new value while it turns, none held on twos.
            let moving = seen.iter().take_while(|t| t.0 < 120.0).count();
            assert!(steps.len() * 3 >= moving * 2 && steps.len() >= 6, "click {n}: smooth, a new value most frames while it turns");
            let end = seen.last().map_or(0.0, |t| t.1);
            // The ignition spun the drive three teeth before the first click.
            assert!((end - rate * (3 + n) as f32).abs() < 0.05 * rate.abs(), "click {n}: a tooth on, at {end}");
        }
        assert!(!in_front, "Start never came in front");
        assert_eq!(shaft, 6, "the ignition's three teeth, then three clicks");
        assert!(clicks.iter().all(|&ms| ms < 0.5), "a click's own work under 0.5 ms: {clicks:?}");
        // A frame while the click plays costs what any moving frame does (every
        // part's look, the glass, the commit): within the opening's budget.
        assert!(median <= 4.0 && worst <= 8.0, "the frames a click plays: median {median:.3} ms, worst {worst:.3} ms");
    }

    /// The machine's peak, on the real Start (never taking the keyboard):
    /// Flight Deck opened Lively on the main screen, every visual on its sheet
    /// counted each frame through the ignition, a dial click, each idle act,
    /// Run and the close; and Tribunal (Sortie) the same. Never more than
    /// \`VISUALS\` (128) at once: the shutters' leaves come from the pool and
    /// go back as each opens.
    #[test]
    #[ignore = "live: shows Start no-activate over the screen's foot for about 20 seconds, never taking the keyboard"]
    fn live_the_machine_never_passes_its_visual_cap() {
        machine_cap("graphite", nightsky_theme::StartStyle::Deck);
        machine_cap("sortie", nightsky_theme::StartStyle::Tribunal);
    }

    fn machine_cap(id: &str, kind: nightsky_theme::StartStyle) {
        use super::super::super::nav::Nav;
        use super::super::super::windows::StartKey;
        use super::super::parts::VISUALS;
        use super::super::{Ask, IDLE_CLOSE, Leave, NO_KEYBOARD, Start, sample_view};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let mut theme = nightsky_theme::resolve_for(id, &[], nightsky_theme::Mode::Dark).0;
        theme.start_style = kind;
        let theme = std::sync::Arc::new(theme);
        let mut start = Start::new(theme.clone());
        // SAFETY: a plain query.
        let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        let ask = || Ask { theme: &theme, calm: false, ui: 1.0, dock: None, close_after: IDLE_CLOSE, lively_on_battery: true };
        let began = Instant::now();
        while !start.prepare(screen, ask()) && began.elapsed() < Duration::from_secs(3) {
            pump_for(20);
        }
        fn count(v: &windows::UI::Composition::Visual) -> usize {
            1 + Glass::children(v).iter().map(count).sum::<usize>()
        }
        let visuals = |start: &Start| {
            start.gfx.as_ref().and_then(|g| g.glass.as_ref()).and_then(|glass| glass.sheet_visual()).and_then(|s| windows::core::Interface::cast(s).ok()).map_or(0, |v: windows::UI::Composition::Visual| count(&v))
        };
        NO_KEYBOARD.with(|k| k.set(true));
        start.open(screen, ask());
        NO_KEYBOARD.with(|k| k.set(false));
        let hwnd = start.hwnd.expect("its window");
        start.results("", sample_view().rows);
        // A line typed, so the result count shows as flap cells.
        start.key(StartKey::Char('t'));
        start.results("t", sample_view().rows);
        let mut peaks: Vec<(&str, usize, usize)> = Vec::new();
        let mut last = Instant::now();
        let mut run = |start: &mut Start, what: &'static str, ms: u64| {
            let (mut most, mut frames) = (0usize, 0usize);
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                let now = Instant::now();
                start.turn(now);
                start.step(now.duration_since(last).as_secs_f32());
                last = now;
                most = most.max(visuals(start));
                frames += 1;
                pump();
                std::thread::sleep(Duration::from_millis(8));
            }
            peaks.push((what, most, frames));
        };
        run(&mut start, "ignition", 400);
        // A read-out flips mid-ignition: the result count changes (its leaves
        // come from the pool while every boot part is out), and the clock ticks
        // over a second within it.
        if kind == nightsky_theme::StartStyle::Deck {
            let rows = sample_view().rows;
            let fewer = rows[..rows.len().min(10) - 1].to_vec();
            assert_eq!(fewer.len().to_string().len(), rows.len().to_string().len(), "the count keeps its cells");
            start.results("t", fewer);
            assert!(start.view.flips.iter().any(|(id, _)| *id == super::super::style::deck::FLAP_COUNT), "the count flips: {:?}", start.view.flips);
        }
        run(&mut start, "ignition with a flip", 1100);
        start.nav(Nav::Turn(true));
        run(&mut start, "a dial click", 600);
        // Each idle act, as the conductor plays it (its parts lent while it
        // plays), with the clock's flips going on.
        let acts = start.style().acts(&start.sheet.expect("its sheet"), &start.view, &start.lay);
        assert!(kind != nightsky_theme::StartStyle::Deck || acts.iter().any(|a| a.lends.is_some()), "acts that lend parts");
        for act in &acts {
            start.hush();
            start.play_act(act);
            run(&mut start, "an idle act", (act.ms + 150.0) as u64);
        }
        start.key(StartKey::Down { vk: 0x0D, ctrl: false, shift: false });
        assert_eq!(start.view.run.map(|s| s.group), Some(super::super::input::Group::Centre), "Enter runs the top hit");
        run(&mut start, "Run", 300);
        start.close(Leave::Back);
        run(&mut start, "the close", 400);
        let in_front = front() == hwnd.0 as isize;
        start.lose();
        focus_kept(users);
        println!("PEAK {id} (cap {VISUALS}): {}", peaks.iter().map(|(w, n, f)| format!("{w}: {n} visuals at most over {f} frames")).collect::<Vec<_>>().join("; "));
        assert!(!in_front, "Start never came in front");
        for (what, most, _) in &peaks {
            assert!(*most <= VISUALS, "{what}: {most} visuals, over the cap of {VISUALS}");
        }
        assert!(peaks[0].1 > 40, "the ignition was counted: {peaks:?}");
        assert!(peaks[1].1 > peaks[0].1.saturating_sub(40), "the flip was counted with the boot: {peaks:?}");
    }

    /// The real-screen review's pictures, captured by hand after warning the user: `R6_CAPTURE_DIR=<a folder of your own> cargo test -p nightsky-daemon
    /// --release -- --ignored live_r6_real_screen_review --nocapture --test-threads=1`.
    ///
    /// For Bridge, Washi, Graphite (Flight Deck) and Sortie (Tribunal),
    /// Lively, on the main screen, opened in this process, shown without
    /// taking the keyboard, with the sample rows. Pictures at 0, 60, 120, 200,
    /// 300, 450, 650 and 900 ms into the open and at rest (1.5 s); a dial step
    /// (in-process `Nav::Turn`, no keys) at +0, +40, +83 and +170 ms; an idle
    /// act halfway through; then the close. And Bridge in Calm: at 0, 120 ms
    /// and at rest, which should be the same picture.
    ///
    /// Only Start's own sheet is captured: its window's bounds (GetWindowRect)
    /// cut to the sheet in it, never the whole screen. What shows through the
    /// glass may be private, so the pictures go only to `R6_CAPTURE_DIR`, and
    /// it won't run without it. Nothing is run from Start (no app opens), no
    /// key is pressed, and Start is closed and let go at the end.
    #[test]
    #[ignore = "live: shows Start no-activate on the main screen for about 30 seconds and saves pictures of it to R6_CAPTURE_DIR; never takes the keyboard"]
    fn live_r6_real_screen_review() {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

        use super::super::super::nav::Nav;
        use super::super::style::tribunal::WAVES;
        use super::super::{Ask, IDLE_CLOSE, Leave, MARGIN, NO_KEYBOARD, Start, sample_view};
        let Some(dir) = std::env::var_os("R6_CAPTURE_DIR").map(std::path::PathBuf::from) else {
            panic!("set R6_CAPTURE_DIR to a folder of your own: what shows through Start's glass may be private, so the pictures go nowhere else");
        };
        std::fs::create_dir_all(&dir).expect("R6_CAPTURE_DIR");
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (_, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        // SAFETY: a plain query.
        let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        let mut saved = 0;
        for (id, mode, style, calm) in [
            ("bridge", nightsky_theme::Mode::Dark, nightsky_theme::StartStyle::Deck, false),
            ("washi", nightsky_theme::Mode::Light, nightsky_theme::StartStyle::Deck, false),
            ("graphite", nightsky_theme::Mode::Dark, nightsky_theme::StartStyle::Deck, false),
            ("sortie", nightsky_theme::Mode::Dark, nightsky_theme::StartStyle::Tribunal, false),
            ("bridge", nightsky_theme::Mode::Dark, nightsky_theme::StartStyle::Deck, true),
        ] {
            let name = if calm { format!("{id}-calm") } else { id.to_string() };
            let mut theme = nightsky_theme::resolve_for(id, &[], mode).0;
            theme.start_style = style;
            let theme = std::sync::Arc::new(theme);
            let mut start = Start::new(theme.clone());
            let ask = || Ask { theme: &theme, calm, ui: 1.0, dock: None, close_after: IDLE_CLOSE, lively_on_battery: true };
            let began = Instant::now();
            while !start.prepare(monitor, ask()) && began.elapsed() < Duration::from_secs(3) {
                pump_for(20);
            }
            NO_KEYBOARD.with(|k| k.set(true));
            start.open(monitor, ask());
            NO_KEYBOARD.with(|k| k.set(false));
            let opened = Instant::now();
            let hwnd = start.hwnd.expect("its window");
            start.results("", sample_view().rows);
            let mut last = Instant::now();
            // Start's turn and its frames until `until` after `from`.
            let mut run_until = |start: &mut Start, from: Instant, until: u64| {
                while from.elapsed() < Duration::from_millis(until) {
                    let now = Instant::now();
                    start.turn(now);
                    start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
                    last = now;
                    pump();
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
            // Start's sheet on the screen, in pixels: its window's bounds,
            // less the margin over and beside the sheet.
            let shoot = |what: &str, saved: &mut usize| {
                let mut r = RECT::default();
                // SAFETY: a plain query of Start's own window.
                if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
                    println!("{name} {what}: no window to capture");
                    return;
                }
                let m = (MARGIN * scale).round() as i32;
                let (x, y, w, h) = (r.left + m, r.top + m, r.right - r.left - 2 * m, r.bottom - r.top - m);
                if w <= 0 || h <= 0 {
                    return;
                }
                let px = super::live::grab(x, y, w, h);
                let path = dir.join(format!("r6-{name}-{what}.png"));
                nightsky_win::image::save_png(&path, &px, w as u32, h as u32).expect("the picture");
                *saved += 1;
            };
            let times: &[u64] = if calm { &[0, 120] } else { &[0, 60, 120, 200, 300, 450, 650, 900] };
            for &ms in times {
                run_until(&mut start, opened, ms);
                shoot(&format!("open-{ms:04}"), &mut saved);
            }
            run_until(&mut start, opened, 1500);
            shoot("rest", &mut saved);
            if !calm {
                // A dial step, in this process: no key.
                let stepped = Instant::now();
                start.nav(Nav::Turn(true));
                for ms in [0u64, 40, 83, 170] {
                    run_until(&mut start, stepped, ms);
                    shoot(&format!("dial-{ms:03}"), &mut saved);
                }
                run_until(&mut start, stepped, 700);
                // An idle act, halfway: a machine one where the style has it.
                let acts = start.style().acts(&start.sheet.expect("its sheet"), &start.view, &start.lay);
                let act = acts.iter().find(|a| a.shaft == 1 || a.cues.iter().any(|c| c.part == WAVES[0])).or(acts.first()).cloned();
                if let Some(act) = act {
                    start.hush();
                    start.play_act(&act);
                    let played = Instant::now();
                    run_until(&mut start, played, (act.ms / 2.0) as u64);
                    shoot("act-mid", &mut saved);
                    run_until(&mut start, played, act.ms as u64 + 200);
                }
            }
            start.close(Leave::Back);
            run_until(&mut start, Instant::now(), 400);
            println!("{name}: captured; closed: {}", !start.is_open());
            start.lose();
        }
        focus_kept(users);
        println!("saved {saved} pictures to {}", dir.display());
        assert!(saved > 40, "pictures saved: {saved}");
    }

    /// Start's stage on the real screen: as Start opens (Bridge, Lively, no
    /// keyboard), a window the size of the main screen comes up under Start's
    /// own, never taking the keyboard, blurring what's behind whenever Windows'
    /// transparency effects are on, and fades in on Start's frames, only ever
    /// coming. Closed, Start powers off within 140 ms of real time, the stage
    /// fading only ever out, and both windows are hidden. A press on the stage
    /// (a message to its own window: no input) puts Start away. In Calm the
    /// stage is there at once and gone at once. Prints the fade, frame by
    /// frame. No module fades: none is ever laid in a layer of its own; the
    /// sheet's cut opens only ever wider, to none at rest.
    #[test]
    #[ignore = "live: shows Start and its stage no-activate on the main screen for about four seconds; never takes the keyboard"]
    fn live_the_stage_dims_and_blurs_behind_start_and_the_power_off_is_quick() {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDNEXT, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, SendMessageW, WM_LBUTTONDOWN};

        use super::super::{Ask, IDLE_CLOSE, Leave, NO_KEYBOARD, Stage, Start};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (rc, _) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        // SAFETY: a plain query.
        let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        let theme = std::sync::Arc::new(nightsky_theme::resolve_for("bridge", &[], nightsky_theme::Mode::Dark).0);
        for calm in [false, true] {
            let mut start = Start::new(theme.clone());
            let ask = || Ask { theme: &theme, calm, ui: 1.0, dock: None, close_after: IDLE_CLOSE, lively_on_battery: true };
            let began = Instant::now();
            while !start.prepare(monitor, ask()) && began.elapsed() < Duration::from_secs(3) {
                pump_for(20);
            }
            NO_KEYBOARD.with(|k| k.set(true));
            start.open(monitor, ask());
            NO_KEYBOARD.with(|k| k.set(false));
            let (win, stage) = (start.hwnd.expect("its window"), start.stage_hwnd().expect("its stage"));
            let bd = start.backdrop.as_ref().expect("its stage");
            // The size of the screen, under Start's window, never taking the keyboard.
            let mut r = RECT::default();
            // SAFETY: plain queries of our own windows.
            unsafe {
                assert!(IsWindowVisible(stage).as_bool() && GetWindowRect(stage, &mut r).is_ok());
                assert_eq!((r.left, r.top, r.right, r.bottom), (rc.left, rc.top, rc.right, rc.bottom), "the stage covers the screen");
                let ex = GetWindowLongPtrW(stage, GWL_EXSTYLE) as u32;
                assert_ne!(ex & WS_EX_NOACTIVATE.0, 0, "the stage never takes the keyboard");
                let mut under = GetWindow(win, GW_HWNDNEXT).ok();
                let mut steps = 0;
                while under.is_some_and(|h| h != stage) && steps < 400 {
                    under = under.and_then(|h| GetWindow(h, GW_HWNDNEXT).ok());
                    steps += 1;
                }
                assert_eq!(under, Some(stage), "the stage lies under Start's window");
            }
            assert_eq!(bd.blurs(), nightsky_win::system::see_through(), "it blurs while transparency effects are on");
            if calm {
                assert_eq!(bd.opacity(), 1.0, "Calm: the stage is there at once");
            }
            // The open, frame by frame: the stage only ever comes in, no
            // module is laid in a layer (none fades), and the cut only opens.
            let opened = Instant::now();
            let mut last = Instant::now();
            let mut fade = Vec::new();
            let mut layered = 0;
            let mut cut: Option<(f32, f32)> = Some((f32::MAX, f32::MIN));
            while opened.elapsed() < Duration::from_millis(600) {
                let now = Instant::now();
                start.turn(now);
                start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
                last = now;
                pump();
                let o = start.backdrop.as_ref().map_or(0.0, |b| b.opacity());
                if fade.last().is_none_or(|&(_, p)| p != o) {
                    fade.push((opened.elapsed().as_micros() as f32 / 1000.0, o));
                }
                for (id, opacity, in_layer) in start.parts.groups() {
                    assert_eq!(in_layer, opacity < 1.0, "{id:?} at opacity {opacity}: in a layer while it fades, and only then");
                    layered += usize::from(in_layer);
                }
                let now_cut = start.gfx.as_ref().and_then(|g| g.glass.as_ref()).and_then(|g| g.sheet_cut());
                if let (Some((t0, z0)), Some((t1, z1))) = (cut, now_cut) {
                    assert!(t1 <= t0 && z1 >= z0, "the cut only opens: {cut:?} then {now_cut:?}");
                }
                assert!(cut.is_some() || now_cut.is_none(), "once whole, it stays whole");
                cut = now_cut;
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(layered, 0, "no module fades");
            assert_eq!(cut, None, "uncut at rest");
            println!("{}: the stage coming in (ms, opacity): {fade:.2?}", if calm { "calm" } else { "lively" });
            assert!(fade.windows(2).all(|w| w[1].1 >= w[0].1), "it only ever comes in");
            assert_eq!(fade.last().map(|f| f.1), Some(1.0), "all the way in");
            // The close: powered off within 140 ms, the stage only ever going.
            start.close(Leave::Back);
            let closed = Instant::now();
            let mut out = vec![(0.0, start.backdrop.as_ref().map_or(0.0, |b| b.opacity()))];
            let mut gone = None;
            while closed.elapsed() < Duration::from_millis(400) {
                let now = Instant::now();
                start.turn(now);
                start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
                last = now;
                pump();
                let o = start.backdrop.as_ref().map_or(0.0, |b| b.opacity());
                out.push((closed.elapsed().as_micros() as f32 / 1000.0, o));
                if gone.is_none() && start.machine.stage() == Stage::Closed {
                    gone = Some(closed.elapsed().as_micros() as f32 / 1000.0);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let gone = gone.expect("put away");
            println!("{}: put away in {gone:.1} ms; the stage going: {:.2?}", if calm { "calm" } else { "lively" }, out.iter().step_by(4).collect::<Vec<_>>());
            assert!(gone <= 140.0 + 8.0, "powered off within 140 ms (and its last frame), not {gone}");
            assert!(out.windows(2).all(|w| w[1].1 <= w[0].1), "the stage only ever goes");
            // SAFETY: plain queries of our own windows.
            unsafe {
                assert!(!IsWindowVisible(win).as_bool() && !IsWindowVisible(stage).as_bool(), "both hidden");
            }
            // A press on the stage puts Start away.
            NO_KEYBOARD.with(|k| k.set(true));
            start.open(monitor, ask());
            NO_KEYBOARD.with(|k| k.set(false));
            pump_for(150);
            // SAFETY: a message to our own window.
            unsafe { SendMessageW(stage, WM_LBUTTONDOWN, None, None) };
            let pressed = Instant::now();
            while start.is_open() && pressed.elapsed() < Duration::from_millis(300) {
                let now = Instant::now();
                start.turn(now);
                start.step(now.duration_since(last).as_secs_f32().min(1.0 / 30.0));
                last = now;
                pump();
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(!start.is_open(), "a press on the stage puts Start away");
            pump_for(250);
            start.lose();
        }
        focus_kept(users);
    }

    /// A leaning module on screen: one module turned 20° about its right edge,
    /// its face a white card, on the test's own window and off screen. Column
    /// by column, the card's top and foot as the compositor turns it match the
    /// off-screen compose to within two pixels, and its outer edge stands
    /// taller than its inner one.
    #[test]
    #[ignore = "live: shows a window of its own for about a second, never taking the keyboard"]
    fn live_a_leaning_module_turns_as_its_picture_does() {
        use std::collections::HashMap;

        use super::super::module::{Material, ModId, Module, Tier};
        use super::super::parts::{PartId, Parts, Stand};
        use super::super::place::Rect;
        use super::super::put_looks;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (w, h) = (640u32, 480u32);
        let own = Own::at(mon.left + 80, mon.top + 160, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let d = |px: f32| px / scale;
        let card = Rect::new(d(120.0), d(60.0), d(360.0), d(360.0));
        let id = ModId(0);
        let mods = vec![Module::new(0, card, Tier::Main, Material::Screen).leaning(20.0)];
        let face = |sheet: &mut Parts, g: &Gfx| {
            sheet.hold(&mods, false);
            sheet.begin();
            sheet.set(g, PartId::Face(id), card, 1, |g| g.fill_round(rect(card.x, card.y, card.w, card.h), 0.0, 0xFFFFFF, 1.0));
            sheet.end();
            put_looks(sheet, &HashMap::new(), true);
        };
        let mut live = Parts::default();
        face(&mut live, &g);
        live.show(g.glass.as_ref(), scale);
        g.commit();
        pump_for(300);
        let capture = Capture::of(&g, &own);
        let shot = capture.latest(&g, 300);
        drop(capture);
        // The same, composed off screen.
        let mut off = super::super::super::gfx::Offscreen::new(w, h, scale).unwrap();
        let mut still = Parts::default();
        face(&mut still, off.gfx());
        let pixels = off
            .render(|g: &Gfx| {
                g.begin();
                still.compose(g, Stand { x: 0.0, y: 0.0, wide: 1.0, sy: 1.0, width: d(w as f32), opacity: 1.0 });
            })
            .unwrap();
        drop(live);
        drop(g);
        drop(own);
        focus_kept(users);
        // Each column's white run, top and foot, in pixels.
        let run = |at: &dyn Fn(u32, u32) -> (u8, f32), x: u32| {
            let white: Vec<u32> = (0..h).filter(|&y| at(x, y).0 > 200 && at(x, y).1 > 240.0).collect();
            white.first().copied().zip(white.last().copied())
        };
        let on_screen = |x: u32, y: u32| (shot.px[((y * shot.stride + x) * 4 + 3) as usize], shot.lum(x, y));
        let composed = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            (pixels[i + 3], 0.0722 * f32::from(pixels[i]) + 0.7152 * f32::from(pixels[i + 1]) + 0.2126 * f32::from(pixels[i + 2]))
        };
        let mut worst = 0i32;
        let mut columns = Vec::new();
        for x in (150..470).step_by(20) {
            let (a, b) = (run(&on_screen, x), run(&composed, x));
            columns.push((x, a, b));
            if let (Some(a), Some(b)) = (a, b) {
                worst = worst.max((a.0 as i32 - b.0 as i32).abs()).max((a.1 as i32 - b.1 as i32).abs());
            }
        }
        println!("LEAN: columns (x, on screen, composed): {columns:?}; worst {worst} px");
        let tall = |c: Option<(u32, u32)>| c.map_or(0, |(t, f)| f - t);
        let (outer, inner) = (columns.first().and_then(|c| c.1), columns.last().and_then(|c| c.1));
        assert!(columns.iter().all(|c| c.1.is_some() == c.2.is_some()), "the card covers the same columns");
        assert!(worst <= 2, "the compositor's lean matches the compose to two pixels: {worst}");
        assert!(tall(outer) >= tall(inner) + 15, "the outer edge stands taller: {outer:?} against {inner:?}");
    }

    /// A scroll (the crawl's loop) on the test's own part, read back from a
    /// capture of its own window: a white block 40 pixels wide at the left
    /// of a 200 pixel picture, cut to its first 100 by its clip, scrolled
    /// 0 to 120 pixels right every half second with a look every frame. The
    /// block runs across, and nothing ever shows past the clip.
    #[test]
    #[ignore = "live: shows a window of its own for about a second, never taking the keyboard"]
    fn live_a_scroll_moves_the_picture_and_never_its_clip() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (w, h) = (260u32, 60u32);
        let own = Own::at(mon.left + 60, mon.top + 200, w as i32, h as i32);
        let g = parts(&own, w, h, scale);
        let strip = drawn(&g, 20.0, 20.0, 200, 20, |g, _, dh| g.fill_round(rect(0.0, 0.0, 40.0 / g.scale, dh), 0.0, 0xFFFFFF, 1.0));
        let cut = (0.0, 0.0, 100.0, 0.0);
        strip.look(20.0, 20.0, (1.0, 1.0), 100.0, 10.0, 1.0, cut);
        strip.run_loop("Offset.X", 0.0, 120.0, 0.5, 0.0, 0);
        g.commit();
        pump_for(200);
        let capture = Capture::of(&g, &own);
        let _ = capture.latest(&g, 100);
        let (mut lefts, mut past) = (Vec::new(), 0);
        let end = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < end {
            strip.look(20.0, 20.0, (1.0, 1.0), 100.0, 10.0, 1.0, cut);
            g.commit();
            pump();
            for s in capture.take(&g) {
                lefts.extend((20..120.min(s.w)).find(|&x| s.b(x, 30) > 200));
                past += (122..w.min(s.w)).filter(|&x| s.b(x, 30) > 60).count();
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        strip.run_loop("Offset.X", 0.0, 120.0, 0.0, 0.5, 0);
        g.commit();
        let held = capture.latest(&g, 300);
        let still = (20..120.min(held.w)).find(|&x| held.b(x, 30) > 200);
        drop(capture);
        drop(strip);
        drop(g);
        drop(own);
        focus_kept(users);
        let distinct = lefts.iter().collect::<std::collections::HashSet<_>>().len();
        println!("SCROLL: {} frames with the block, {distinct} places, {past} pixels past the clip; held at {still:?}", lefts.len());
        assert!(lefts.len() > 30 && distinct > 20, "the scroll ran through the looks");
        assert_eq!(past, 0, "nothing past the clip");
        assert!(still.is_some_and(|x| (76..=84).contains(&x)), "held at half: {still:?}");
    }

    /// Modules on screen: three modules side by side over black and white bands
    /// of the test's own, each over one step from black to white, with a gap of
    /// 400 pixels between the wing and the main screen over another. The
    /// modules' tier glass, as `Parts` cuts it, read from a capture of the
    /// test's window: each tier blurs by its own amount (main 23.7, wing 28,
    /// stations 36 DIPs), and nothing of the window is in the gap, so the
    /// desktop shows there as it is. Then a look on the main screen moves its
    /// face and its glass together.
    #[test]
    #[ignore = "live: shows two windows of its own for about a second, never taking the keyboard"]
    fn live_modules_glass_blurs_by_tier_and_leaves_the_gaps_clear() {
        use std::collections::HashMap;

        use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};

        use super::super::module::{Material, ModId, Module, Tier};
        use super::super::parts::{Look, PartId, Parts};
        use super::super::place::Rect;
        use super::super::put_looks;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mon, scale) = screen();
        let _queue = dispatcher_queue();
        let users = front();
        let (w, h) = (5 * BAND as u32, 480u32);
        let (x, y) = ((mon.left + mon.right - w as i32) / 2, mon.top + 160);
        let margin = 160;
        BANDS.store(margin - BAND / 2, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: a window of the test's own, made, shown and painted on this thread.
        let under = unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("NightSky-modules-bands");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(bands), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, class, w!("Project Night Sky modules bands"), WS_POPUP, x - margin, y - margin, w as i32 + 2 * margin, h as i32 + 2 * margin, None, None, Some(instance.into()), None).unwrap();
            let off = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&off as *const windows::core::BOOL).cast(), size_of::<windows::core::BOOL>() as u32);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
            Own(hwnd)
        };
        let own = Own::at(x, y, w as i32, h as i32);
        // SAFETY: our own windows; only the order changes.
        unsafe {
            let _ = SetWindowPos(own.0, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let g = parts(&own, w, h, scale);
        let glass = g.glass.as_ref().unwrap();
        let blurred = glass.blur;
        println!("window {w}x{h} at scale {scale}; transparency effects {blurred}");
        // In DIPs: the wing over the step at 200 pixels, a gap over 600, the
        // main screen over 1000 and the stations over 1400.
        let d = |px: f32| px / scale;
        let full = d(h as f32);
        let (main_id, wing_id, st_id) = (ModId(2), ModId(1), ModId(0));
        let main = Rect::new(d(800.0), 0.0, d(400.0), full);
        let mods = vec![
            Module::new(st_id.0, Rect::new(d(1200.0), 0.0, d(400.0), full), Tier::Station, Material::Console),
            Module::new(wing_id.0, Rect::new(0.0, 0.0, d(400.0), full), Tier::Wing, Material::Frost),
            Module::new(main_id.0, main, Tier::Main, Material::Screen),
        ];
        let mut sheet = Parts::default();
        sheet.hold(&mods, true);
        // A small white mark as the main screen's face, top left, clear of the row measured.
        let mark = Rect::new(main.x + 8.0, 8.0, 32.0, 32.0);
        sheet.begin();
        sheet.set(&g, PartId::Face(main_id), mark, 1, |g| g.fill_round(rect(mark.x, mark.y, mark.w, mark.h), 0.0, 0xFFFFFF, 1.0));
        sheet.end();
        put_looks(&mut sheet, &HashMap::new(), true);
        sheet.show(Some(glass), scale);
        g.commit();
        pump_for(300);
        let capture = Capture::of(&g, &own);
        let shot = capture.latest(&g, 300);
        let blur = |shot: &Shot, k: u32| step(shot, k * BAND as u32 + 8, h / 2, BAND as u32 - 16).0 / scale as f64;
        let (wing_s, main_s, st_s) = (blur(&shot, 0), blur(&shot, 2), blur(&shot, 3));
        // The gap: nothing of the window at all, so the desktop shows as it is.
        let clear = (BAND as u32 + 8..2 * BAND as u32 - 8).step_by(4).flat_map(|x| (8..h - 8).step_by(8).map(move |y| (x, y))).all(|(x, y)| shot.px[((y * shot.stride + x) * 4 + 3) as usize] == 0);
        let covered = shot.px[(((h / 2) * shot.stride + 1000) * 4 + 3) as usize];
        // From the main screen's left edge, where the band behind is black.
        let mark_at = |shot: &Shot| (790..w).find(|&x| shot.lum(x, (20.0 * scale) as u32) > 250.0);
        let before = mark_at(&shot);
        // The main screen moves 40 DIPs right: its face and its glass go together.
        let mut looks = HashMap::new();
        looks.insert(PartId::Module(main_id), Look::moved(40.0, 0.0));
        put_looks(&mut sheet, &looks, true);
        sheet.show(Some(glass), scale);
        g.commit();
        let moved = capture.latest(&g, 300);
        let after = mark_at(&moved);
        let told = glass.told(0).map(|(o, _, _)| o);
        let group = sheet.group_placed(main_id);
        if let Some(dir) = std::env::var_os("NIGHTSKY_SPIKE_SHOT") {
            for (name, s) in [("modules-glass.png", &shot), ("modules-glass-moved.png", &moved)] {
                let path = std::path::Path::new(&dir).join(name);
                nightsky_win::image::save_png(&path, &s.crop(0, 0, s.w, s.h), s.w, s.h).unwrap();
                println!("saved {}", path.display());
            }
        }
        drop(capture);
        drop(sheet);
        drop(g);
        drop(own);
        drop(under);
        focus_kept(users);
        println!("blur sigma in DIPs: main {main_s:.1}, wing {wing_s:.1}, stations {st_s:.1}; the gap clear of the window: {clear}; a module's alpha {covered}");
        println!("the main screen's mark at x {before:?} then {after:?} pixels; its group {group:?}; pane 0 told {:?}", told.as_ref().and_then(|o| o.first()).map(|o| o[0]));
        assert!(clear, "nothing of the window lies in the gap");
        assert_eq!(after.zip(before).map(|(a, b)| a as i32 - b as i32), Some((40.0 * scale).round() as i32), "the face moved with its module");
        assert_eq!(group.map(|g| g.0), Some(40.0 * scale));
        assert_eq!(told.and_then(|o| o.first().map(|o| o[0])), Some((800.0 + 40.0 * scale, 0.0)), "and its glass with it");
        if blurred {
            assert_eq!(covered, 255, "the glass covers a module");
            assert!((21.0..27.0).contains(&main_s), "main {main_s}");
            assert!((25.0..31.0).contains(&wing_s), "wing {wing_s}");
            assert!((32.5..39.5).contains(&st_s), "stations {st_s}");
        } else {
            println!("transparency effects are off: the blur can't be measured");
        }
    }
}

/// The previews the "draws exactly as before" check runs over: every built
/// style in every built-in theme and look on the smallest screen at rest,
/// and for the first theme of each form, the build PC's screen and the
/// narrow portrait one, at rest and 120 ms into the rise.
fn before_modules_shots(of: nightsky_theme::StartStyle) -> Vec<super::super::tools::StartShot> {
    use super::super::tools::StartShot;
    let mut shots = Vec::new();
    let mut forms = Vec::new();
    for &style in style::BUILT.iter().filter(|s| **s == of) {
        for pack in nightsky_theme::builtins() {
            for &mode in &pack.modes {
                let light = mode == nightsky_theme::Mode::Light;
                shots.push(StartShot { style, theme: pack.id.clone(), light, screen: 0, at: None });
                let form = nightsky_theme::resolve_for(&pack.id, &[], mode).0.island_form;
                if !forms.contains(&form) {
                    forms.push(form);
                    for screen in [5, 8] {
                        for at in [None, Some(120)] {
                            shots.push(StartShot { style, theme: pack.id.clone(), light, screen, at });
                        }
                    }
                }
            }
        }
    }
    shots
}

/// FNV-1a over a picture's bytes: a fingerprint that stays the same from one
/// build of the compiler to the next, and from one processor to the next while
/// nothing in the picture is turned in perspective (see `UPRIGHT`).
fn fingerprint(pixels: &[u8]) -> u64 {
    pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// Each preview's fingerprint as recorded: Flight Deck's as the build before
/// modules drew it (1dd5134), and again where it changed on purpose; the
/// placeholder's (a style without modules) as it was before there were modules;
/// Tribunal's as first drawn, its leaning modules upright. Set `NIGHTSKY_FINGERPRINTS=print` to print the
/// table again, only when a style's look changes on purpose.
const BEFORE_MODULES: &[(&str, u64)] = &[
    ("start-deck-washi-dark-1366", 0xcdf6f5f8e6717ead),
    ("start-deck-washi-dark-2560x1600@125", 0x2fdb6e24e7d6f15b),
    ("start-deck-washi-dark-2560x1600@125@120", 0x61265badcb6bf08f),
    ("start-deck-washi-dark-portrait@150", 0x8a333e40ccaa679e),
    ("start-deck-washi-dark-portrait@150@120", 0xf7645e85d6f5bf0f),
    ("start-deck-washi-light-1366", 0x9532ac02475c5c53),
    ("start-deck-graphite-dark-1366", 0x781d46a35f3bd694),
    ("start-deck-graphite-dark-2560x1600@125", 0x8aa4eaf4ebb91e5a),
    ("start-deck-graphite-dark-2560x1600@125@120", 0x0cf9943902ab9bf9),
    ("start-deck-graphite-dark-portrait@150", 0x659f5a63b3615fbe),
    ("start-deck-graphite-dark-portrait@150@120", 0x3b484ec97119c2bc),
    ("start-deck-section-dark-1366", 0x7ab37392831111e1),
    ("start-deck-neo-tokyo-dark-1366", 0xacb8b4a9bdb6df54),
    ("start-deck-arc-dark-1366", 0x742ba0e310907dc5),
    ("start-deck-sortie-dark-1366", 0x8141165edc700b0e),
    ("start-deck-bridge-dark-1366", 0x165271a17a276243),
    ("start-deck-bridge-dark-2560x1600@125", 0x9f4149537047af70),
    ("start-deck-bridge-dark-2560x1600@125@120", 0x6c4ad27147b507ee),
    ("start-deck-bridge-dark-portrait@150", 0xce42b3c421c1112a),
    ("start-deck-bridge-dark-portrait@150@120", 0x11326d0fbef63c9a),
    ("start-deck-bridge-light-1366", 0xdbdd1be49529608b),
    ("start-deck-mobile-suit-dark-1366", 0x5b291d4d5a63f9d8),
    ("start-deck-mobile-suit-dark-2560x1600@125", 0x1cfd87e4798399c3),
    ("start-deck-mobile-suit-dark-2560x1600@125@120", 0x6db443a608585545),
    ("start-deck-mobile-suit-dark-portrait@150", 0xcd36c74fa37eb00d),
    ("start-deck-mobile-suit-dark-portrait@150@120", 0x68ccbdca2bfa0d0c),
    ("start-deck-mobile-suit-light-1366", 0xc5d2b6d59d9f65f6),
    ("start-deck-divergence-dark-1366", 0x080f2ce8448af047),
    ("start-deck-rampart-dark-1366", 0x39d53cb30f46b0cf),
    ("start-deck-rampart-light-1366", 0xd9e0405eab058401),
    ("start-deck-glitch-dark-1366", 0x37706d1acebd41aa),
    ("start-deck-off-world-dark-1366", 0x2a1657ce0b36846f),
    ("start-deck-lensing-dark-1366", 0xb8971659b6fed2d2),
    ("start-deck-lensing-light-1366", 0xf0109b7b8909260b),
    ("start-deck-vanguard-dark-1366", 0x84b60f649e342b36),
    ("start-deck-positron-light-1366", 0x33af8c66a18f6684),
    ("start-deck-grid-dark-1366", 0x3bf6ad902e4060bc),
    ("start-deck-mother-dark-1366", 0x7d4d4fc82cafb61b),
    ("start-deck-refinement-light-1366", 0xa389596b9d51cc46),
    ("start-deck-dusk-light-1366", 0x0825878df9486923),
    ("start-deck-drift-dark-1366", 0xfbd9e97637c12f29),
    ("start-deck-halftone-dark-1366", 0xcb970e1602d08ce6),
    ("start-deck-halftone-light-1366", 0x8a7d6fc0d73b2313),
    ("start-deck-spiral-dark-1366", 0x305b287778dff5f6),
    ("start-deck-ledger-dark-1366", 0x56dea1998f886686),
    ("start-deck-undercity-dark-1366", 0x6f0d143aef283b9a),
    ("start-deck-wildmetal-dark-1366", 0x1a029a503c6db675),
    ("start-deck-wildmetal-light-1366", 0x0f5c247d8edfe189),
    ("start-placeholder-washi-dark-1366", 0x746bf4b9b3c42263),
    ("start-placeholder-washi-dark-2560x1600@125", 0x8e91b2dcfe334a95),
    ("start-placeholder-washi-dark-2560x1600@125@120", 0x88e8bee8e05507f2),
    ("start-placeholder-washi-dark-portrait@150", 0x1312f41068ab7017),
    ("start-placeholder-washi-dark-portrait@150@120", 0xdcee70f3493e7484),
    ("start-placeholder-washi-light-1366", 0x2888cc589e0ef0ad),
    ("start-placeholder-graphite-dark-1366", 0xd5d3182a3cd857ae),
    ("start-placeholder-graphite-dark-2560x1600@125", 0x1973ff1fe9d482bf),
    ("start-placeholder-graphite-dark-2560x1600@125@120", 0x8cfcf070618f0f7b),
    ("start-placeholder-graphite-dark-portrait@150", 0x2a0e97dcdbc06898),
    ("start-placeholder-graphite-dark-portrait@150@120", 0x6a26628388a8ab15),
    ("start-placeholder-section-dark-1366", 0x06a7cb6161fa5fce),
    ("start-placeholder-neo-tokyo-dark-1366", 0x64c7b7d49c6b3569),
    ("start-placeholder-arc-dark-1366", 0xd9a118813ee414e3),
    ("start-placeholder-sortie-dark-1366", 0x567873d0e7284621),
    ("start-placeholder-bridge-dark-1366", 0x21dcdc3670deaa32),
    ("start-placeholder-bridge-dark-2560x1600@125", 0xf623d2766352ba19),
    ("start-placeholder-bridge-dark-2560x1600@125@120", 0xc6b039f2c7cb1b76),
    ("start-placeholder-bridge-dark-portrait@150", 0x9212ad1b64395591),
    ("start-placeholder-bridge-dark-portrait@150@120", 0xc2b1c008110757e2),
    ("start-placeholder-bridge-light-1366", 0x8a25cfcaa080beae),
    ("start-placeholder-mobile-suit-dark-1366", 0xca10f6c1e56022dc),
    ("start-placeholder-mobile-suit-dark-2560x1600@125", 0x878f397e032e3f2a),
    ("start-placeholder-mobile-suit-dark-2560x1600@125@120", 0x3ff201b7ca6b2615),
    ("start-placeholder-mobile-suit-dark-portrait@150", 0x3177ed77f544ad03),
    ("start-placeholder-mobile-suit-dark-portrait@150@120", 0xccaea1583d2f3fd5),
    ("start-placeholder-mobile-suit-light-1366", 0xa4bd3c9b174d3c0c),
    ("start-placeholder-divergence-dark-1366", 0x7d9d69864b506bcf),
    ("start-placeholder-rampart-dark-1366", 0x3c76b702e4744bab),
    ("start-placeholder-rampart-light-1366", 0x7fcbcdf420e7f726),
    ("start-placeholder-glitch-dark-1366", 0x71063b26d9090771),
    ("start-placeholder-off-world-dark-1366", 0xb9f0338155f8c486),
    ("start-placeholder-lensing-dark-1366", 0x5b04923ff28475b9),
    ("start-placeholder-lensing-light-1366", 0x477fdebcaa88e19b),
    ("start-placeholder-vanguard-dark-1366", 0xf4fa7adad8515614),
    ("start-placeholder-positron-light-1366", 0x15a41b4e7825f026),
    ("start-placeholder-grid-dark-1366", 0x46ce3aa5038c4ee4),
    ("start-placeholder-mother-dark-1366", 0x8111961e0cab3bd7),
    ("start-placeholder-refinement-light-1366", 0x88e84ab9c5464236),
    ("start-placeholder-dusk-light-1366", 0x0aaa2cfba2fd658c),
    ("start-placeholder-drift-dark-1366", 0xc30272a732a9e912),
    ("start-placeholder-halftone-dark-1366", 0xec30a48f75cfd6c8),
    ("start-placeholder-halftone-light-1366", 0x38190783963b864a),
    ("start-placeholder-spiral-dark-1366", 0x73922022e53e08ea),
    ("start-placeholder-ledger-dark-1366", 0x267dc0699ae2246b),
    ("start-placeholder-undercity-dark-1366", 0x2a975ab15634d5c9),
    ("start-placeholder-wildmetal-dark-1366", 0x06481ffc98ddd5b0),
    ("start-placeholder-wildmetal-light-1366", 0xf2732aabe2e367f3),
    ("start-tribunal-washi-dark-1366", 0x0664ddae179fa81a),
    ("start-tribunal-washi-dark-2560x1600@125", 0x7df2114cbc22f8a0),
    ("start-tribunal-washi-dark-2560x1600@125@120", 0xce4e818449540b71),
    ("start-tribunal-washi-dark-portrait@150", 0x66f621fc66c51c9f),
    ("start-tribunal-washi-dark-portrait@150@120", 0xd45be9893006f9bd),
    ("start-tribunal-washi-light-1366", 0xc8cb327e14c95ce9),
    ("start-tribunal-graphite-dark-1366", 0x99f23cc6f0c04f99),
    ("start-tribunal-graphite-dark-2560x1600@125", 0x0584fa00f7c03097),
    ("start-tribunal-graphite-dark-2560x1600@125@120", 0x71bc3fa71d488210),
    ("start-tribunal-graphite-dark-portrait@150", 0x63a8c5d62990220c),
    ("start-tribunal-graphite-dark-portrait@150@120", 0x3518c8a52526ee35),
    ("start-tribunal-section-dark-1366", 0x36af02a07a2a5b82),
    ("start-tribunal-neo-tokyo-dark-1366", 0xe6c8788ce6baa02d),
    ("start-tribunal-arc-dark-1366", 0xa9c14a56827569c8),
    ("start-tribunal-sortie-dark-1366", 0xcccd76020aaa07c6),
    ("start-tribunal-bridge-dark-1366", 0xd9437e2cf3baec1f),
    ("start-tribunal-bridge-dark-2560x1600@125", 0x1318cac62f435dab),
    ("start-tribunal-bridge-dark-2560x1600@125@120", 0x44a287a20afacf62),
    ("start-tribunal-bridge-dark-portrait@150", 0xbce883e2f0da0fb4),
    ("start-tribunal-bridge-dark-portrait@150@120", 0xd0d6ebd6bf1407e2),
    ("start-tribunal-bridge-light-1366", 0x0cc33f51bf69f3a5),
    ("start-tribunal-mobile-suit-dark-1366", 0xc02fa2ce482bd4ea),
    ("start-tribunal-mobile-suit-dark-2560x1600@125", 0x8a88fd3f00255b9d),
    ("start-tribunal-mobile-suit-dark-2560x1600@125@120", 0xcdbb02da398e0eaf),
    ("start-tribunal-mobile-suit-dark-portrait@150", 0xba67e813a53f1b9f),
    ("start-tribunal-mobile-suit-dark-portrait@150@120", 0xaf9ff967f0dcbfa2),
    ("start-tribunal-mobile-suit-light-1366", 0xfa2c253afb550d21),
    ("start-tribunal-divergence-dark-1366", 0xdc87e3849f0d78ed),
    ("start-tribunal-rampart-dark-1366", 0x2775535bca4e4c1a),
    ("start-tribunal-rampart-light-1366", 0x02b7e7baddd7d8a8),
    ("start-tribunal-glitch-dark-1366", 0x631afb9cce23aace),
    ("start-tribunal-off-world-dark-1366", 0xfa4d3dbc4c9a1b8e),
    ("start-tribunal-lensing-dark-1366", 0x10e5e53e188ce527),
    ("start-tribunal-lensing-light-1366", 0xf15834ec79434c39),
    ("start-tribunal-vanguard-dark-1366", 0xef82c9997ef6d62d),
    ("start-tribunal-positron-light-1366", 0x843c4ba3cc92ae9c),
    ("start-tribunal-grid-dark-1366", 0x3d7e9e2974f9a91f),
    ("start-tribunal-mother-dark-1366", 0xe2afadd412ced9e8),
    ("start-tribunal-refinement-light-1366", 0xa8b9b4204f90f0f0),
    ("start-tribunal-dusk-light-1366", 0x959680a66ea486c3),
    ("start-tribunal-drift-dark-1366", 0xd073d92151c4578b),
    ("start-tribunal-halftone-dark-1366", 0x6bc23d5426aa9373),
    ("start-tribunal-halftone-light-1366", 0xb9912d2d8f306db1),
    ("start-tribunal-spiral-dark-1366", 0xc0079c98816075ff),
    ("start-tribunal-ledger-dark-1366", 0xf70d5aefe47d93d3),
    ("start-tribunal-undercity-dark-1366", 0x6427fb3a92c5257f),
    ("start-tribunal-wildmetal-dark-1366", 0x1b9b2a63e185851f),
    ("start-tribunal-wildmetal-light-1366", 0xcfb2dd5c7bd8b38d),
];

/// Every preview `style` (named `id`) draws over the shots, against the
/// table: what differs, each saved for a look. Prints the table instead
/// with `NIGHTSKY_FINGERPRINTS=print`.
fn as_recorded(id: &str, style: &dyn Style, shots: nightsky_theme::StartStyle) {
    use super::super::tools::start_picture_in;
    let print = std::env::var("NIGHTSKY_FINGERPRINTS").is_ok_and(|v| v == "print");
    let mut wrong = Vec::new();
    // The lean itself: `tribunals_side_slabs_are_drawn_at_their_lean`.
    UPRIGHT.with(|u| u.set(true));
    for shot in before_modules_shots(shots) {
        let name = shot.name().replacen(&format!("start-{}-", shots.id()), &format!("start-{id}-"), 1);
        // Without the dock: it shows the minute.
        let mut p = start_picture_in(&shot, style, false).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut now = fingerprint(&p.pixels);
        // A picture drawn while other tests draw on other threads now and then
        // comes out a little different (some 1366 sheets: never on its own):
        // one that differs is drawn again, up to twice, before it counts as
        // changed. A real change differs every time.
        let recorded = BEFORE_MODULES.iter().find(|(n, _)| *n == name).map(|(_, f)| *f);
        for _ in 0..2 {
            if print || recorded.is_none_or(|f| f == now) {
                break;
            }
            p = start_picture_in(&shot, style, false).unwrap_or_else(|e| panic!("{name}: {e}"));
            now = fingerprint(&p.pixels);
        }
        if print {
            println!("    (\"{name}\", {now:#018x}),");
            continue;
        }
        match BEFORE_MODULES.iter().find(|(n, _)| *n == name) {
            Some(&(_, before)) if before == now => {}
            found => {
                // Kept for a look at what changed.
                // SAFETY: COM for this test thread, for writing the picture.
                let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
                let path = std::env::temp_dir().join(format!("{name}.png"));
                let _ = nightsky_win::image::save_png(&path, &p.pixels, p.w, p.h);
                wrong.push(format!("{name}: {} (now {now:#018x}, saved to {})", if found.is_some() { "differs" } else { "has no fingerprint" }, path.display()));
            }
        }
    }
    UPRIGHT.with(|u| u.set(false));
    set_feel(Motion::Snap, false);
    assert!(print || wrong.is_empty(), "{} previews changed:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_style_without_modules_draws_exactly_as_before() {
    as_recorded("placeholder", &style::Placeholder, nightsky_theme::StartStyle::Deck);
}

#[test]
fn flight_deck_draws_as_recorded() {
    as_recorded("deck", &style::deck::Deck, nightsky_theme::StartStyle::Deck);
}

#[test]
fn tribunal_draws_as_recorded() {
    as_recorded("tribunal", &style::tribunal::Tribunal, nightsky_theme::StartStyle::Tribunal);
}

/// NOW and AROUND, drawn leaning, show what they show upright, each spot where
/// their turn puts it: compared in small averages, so a processor's rounding
/// doesn't count, and nowhere near a turn half as far, the other way or none.
#[test]
fn tribunals_side_slabs_are_drawn_at_their_lean() {
    use super::super::tools::{START_SCREENS, StartShot, start_picture_in};
    use style::tribunal::{self, Tribunal};
    // The build PC's screen: a smaller one's slabs are too few pixels across to tell 4° apart.
    let screen = 5;
    for (theme, light) in [("washi", false), ("washi", true), ("mobile-suit", false)] {
        let shot = StartShot { style: nightsky_theme::StartStyle::Tribunal, theme: theme.into(), light, screen, at: None };
        let draw = |upright: bool| {
            UPRIGHT.with(|u| u.set(upright));
            let p = start_picture_in(&shot, &Tribunal, false).unwrap();
            UPRIGHT.with(|u| u.set(false));
            p
        };
        let (upright, leaning) = (draw(true), draw(false));
        let scale = START_SCREENS[screen].3;
        // The mean of the 5 × 5 pixels round a spot on the screen (DIPs).
        let near = |p: &super::super::tools::StartPicture, (x, y): (f32, f32)| {
            let (px, py) = ((x * scale - 2.5).round() as usize, (y * scale - 2.5).round() as usize);
            let mut sum = [0.0f32; 3];
            for (dy, dx) in (0..5).flat_map(|dy| (0..5).map(move |dx| (dy, dx))) {
                let at = ((py + dy) * p.w as usize + px + dx) * 4;
                for (c, sum) in sum.iter_mut().enumerate() {
                    *sum += f32::from(p.pixels[at + c]) / 25.0;
                }
            }
            sum
        };
        let b = upright.sheet;
        let mods = tribunal::mods(&b, &sample_view());
        let mut leaned = 0;
        for m in mods.iter().filter(|m| m.lean != 0.0) {
            leaned += 1;
            let r = m.rect;
            let spots: Vec<(f32, f32)> = (8..(r.h - 8.0) as usize).step_by(5).flat_map(|y| (8..(r.w - 8.0) as usize).step_by(5).map(move |x| (r.x + x as f32, r.y + y as f32))).collect();
            let shown = |(x, y): (f32, f32)| (b.sheet.x + x, b.sheet.y + y - m.stance.lift().0);
            // How far apart the two are, on average, had it turned `degrees`.
            let apart = |degrees: f32| {
                let turn = module::lean_mat(r, degrees, 1.0);
                spots.iter().map(|&s| near(&upright, shown(s)).iter().zip(near(&leaning, shown(turn.apply(s.0, s.1)))).map(|(a, b)| (a - b).abs()).sum::<f32>() / 3.0).sum::<f32>() / spots.len() as f32
            };
            let (right, others) = (apart(m.lean), [0.0, m.lean / 2.0, m.lean - 4.0_f32.copysign(m.lean), m.lean + 4.0_f32.copysign(m.lean), -m.lean].map(apart));
            let said = format!("{} {:?} leaning {}: {right:.2} levels apart; at none, half, 4° less, 4° more and the other way {others:.2?}", shot.name(), m.id, m.lean);
            println!("{said}");
            assert!(right < 3.0 && others.iter().all(|o| right * 2.0 < *o), "{said}");
        }
        assert_eq!(leaned, 2, "{}", shot.name());
    }
    set_feel(Motion::Snap, false);
}

/// A Lively open draws only what its first frame lights (the line's module, and
/// any module sharing its rows) for that frame; the rest come one module a
/// frame, each drawn before the reveal reaches it (at 120 frames a second), and
/// nothing is lost.
#[test]
fn a_lively_open_draws_its_line_first_and_each_module_before_its_turn() {
    use super::super::gfx::Offscreen;
    for &id in &style::BUILT {
        let st = style::of(id);
        let t = nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0;
        let s = Rect::new(0.0, 0.0, 2048.0, 1280.0);
        let b = place::sheet_box(s, 1.25, Some(place::sample_dock(s, t.island_form)), t.island_form);
        let mut off = Offscreen::new(64, 64, 1.25).unwrap();
        off.set_theme(std::sync::Arc::new(t));
        let view = sample_view();
        let lay = st.layout(&b, &view);
        let mods = st.modules(&b, &view, &lay);
        let band = boot::band(&lay, &view);
        let (first, later) = first_modules(&mods, &b, band);
        let first = first.expect("modules");
        let line = boot::line_module(&mods).map(|m| m.id).expect("the line's module");
        let lit = boot::opening(0.0, band, boot::reach(&b), b.scale).cut.expect("a cut");
        let sharing: Vec<ModId> = mods.iter().filter(|m| m.rect.y < lit.1 && m.rect.bottom() > lit.0).map(|m| m.id).collect();
        assert!(first.contains(&line), "{id:?}: the line's module first");
        assert_eq!(first, sharing, "{id:?}: with what shares its rows, and nothing else");
        let mut parts = Parts::default();
        parts.let_in(Some(first.clone()));
        draw_sheet(st, &mut parts, off.gfx(), &b, &view, &lay);
        let owner = |p: PartId| match p {
            PartId::Rig(r) => Some(r.at),
            p => parts.held_by(p),
        };
        let drawn: Vec<PartId> = parts.ids().collect();
        assert!(drawn.iter().all(|p| owner(*p).is_none_or(|m| first.contains(&m))), "{id:?}: only what's lit in the first frame: {drawn:?}");
        assert!(drawn.contains(&PartId::Line) && drawn.contains(&PartId::Results), "{id:?}: the line and the top hit from the first frame");
        // Then one a frame, each before the cut reaches it.
        let mut so_far = first.clone();
        for (k, m) in later.iter().enumerate() {
            so_far.push(*m);
            parts.let_in(Some(so_far.clone()));
            draw_sheet(st, &mut parts, off.gfx(), &b, &view, &lay);
            let at = (k + 1) as f32 * 1000.0 / 120.0;
            let due = boot::reached(&b, band, mods.iter().find(|x| x.id == *m).unwrap());
            assert!(at < due, "{id:?}: {m:?} drawn at {at} ms, after the cut reaches it at {due}");
            assert!(parts.ids().any(|p| parts.held_by(p) == Some(*m)), "{id:?}: {m:?} drawn");
        }
        // And everything, as a full draw has it.
        parts.let_in(None);
        draw_sheet(st, &mut parts, off.gfx(), &b, &view, &lay);
        let mut all = Parts::default();
        draw_sheet(st, &mut all, off.gfx(), &b, &view, &lay);
        let (mut a, mut z): (Vec<PartId>, Vec<PartId>) = (parts.ids().collect(), all.ids().collect());
        a.sort_by_key(|p| format!("{p:?}"));
        z.sort_by_key(|p| format!("{p:?}"));
        assert_eq!(a, z, "{id:?}: nothing lost");
    }
}

/// What a first frame costs on the shared renderer (WARP: what Calm and a
/// cold open draw on), step by step, every part drawn: each built style on
/// the build PC's 2560 x 1600 at 125%, three times. Run by hand with
/// --nocapture.
#[test]
#[ignore = "measures: run by hand with --nocapture"]
fn the_first_frame_on_the_shared_renderer_step_by_step() {
    use super::super::gfx::Offscreen;
    use std::time::Instant;
    for &id in &style::BUILT {
        let st = style::of(id);
        let mut t = nightsky_theme::resolve_for("divergence", &[], nightsky_theme::Mode::Dark).0;
        t.start_style = id;
        let s = Rect::new(0.0, 0.0, 2048.0, 1280.0);
        let b = place::sheet_box(s, 1.25, Some(place::sample_dock(s, t.island_form)), t.island_form);
        let mut off = Offscreen::new(64, 64, 1.25).unwrap();
        off.set_theme(std::sync::Arc::new(t));
        for run in 0..3 {
            let view = sample_view();
            let lay = st.layout(&b, &view);
            let mods = st.modules(&b, &view, &lay);
            let mut parts = Parts::default();
            parts.hold(&mods, true);
            parts.begin();
            let mut at = Instant::now();
            let mut steps: Vec<(&str, f64)> = Vec::new();
            // Each step flushed, so WARP's batched work lands on the step that asked for it.
            let mut lap = |n: &'static str, steps: &mut Vec<(&str, f64)>, off: &mut Offscreen| {
                off.render(|g| g.begin()).unwrap();
                steps.push((n, at.elapsed().as_secs_f64() * 1000.0));
                at = Instant::now();
            };
            if module::whole(&mods) {
                draw_sheet(st, &mut parts, off.gfx(), &b, &view, &lay);
                lap("the slab", &mut steps, &mut off);
            } else {
                tier::landed(&mut parts, off.gfx(), &b, &mods);
                lap("what lands", &mut steps, &mut off);
                tier::shadows(&mut parts, off.gfx(), &b, &mods);
                lap("shadows", &mut steps, &mut off);
                tier::glows(&mut parts, off.gfx(), &b, &mods);
                lap("glows", &mut steps, &mut off);
                rig::draw(&mut parts, off.gfx(), &b, &st.rig(&b, &view, &lay), &mods);
                lap("rig", &mut steps, &mut off);
                st.draw(&mut parts, off.gfx(), &b, &view, &lay);
                lap("parts", &mut steps, &mut off);
            }
            let total: f64 = steps.iter().map(|(_, ms)| ms).sum();
            println!("WARP {id:?} run {run}: {total:.1} ms: {}", steps.iter().map(|(n, ms)| format!("{n} {ms:.1}")).collect::<Vec<_>>().join(", "));
        }
    }
}

/// A style whose opening has one cue of travel (the line drops in) and one
/// of light (what's found fades to half, and would drop 12 DIPs too).
struct Lit;

impl Style for Lit {
    fn open(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = (b, view, lay);
        vec![
            Cue::new(PartId::Line, Look { dy: 30.0, opacity: 0.0, ..Look::default() }, Look::default(), SLIDE),
            Cue::new(PartId::Results, Look::default(), Look { dy: 12.0, opacity: 0.5, ..Look::default() }, SLIDE).after(40.0).light(),
        ]
    }
}

#[test]
fn calm_moves_nothing_but_lets_light_change() {
    use super::super::gfx::Offscreen;
    let (b, _) = sheet_on(1366.0, 768.0, 1.0, Form::Clamp);
    let off = Offscreen::new(64, 64, 1.0).unwrap();
    let view = sample_view();
    // Where a part stands and how it's cut, but not its light.
    let place = |l: Option<&Look>| l.map_or((0.0, 0.0, 1.0, 1.0, (0.0, 0.0, 0.0, 0.0)), |l| (l.dx, l.dy, l.scale, l.sy, l.clip));
    for style in [&Lit as &dyn Style, &style::Placeholder, style::of(nightsky_theme::StartStyle::Deck)] {
        let lay = style.layout(&b, &view);
        let mut parts = Parts::default();
        draw_sheet(style, &mut parts, off.gfx(), &b, &view, &lay);
        for feel in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            set_feel(feel, true);
            let (_, rest) = moment(style, &b, &view, &lay, &parts, true, false, None);
            for at in [0.0, 16.0, 300.0, 1000.0] {
                let (up, looks) = moment(style, &b, &view, &lay, &parts, true, false, Some(at));
                assert_eq!(up, 1.0, "{feel:?} at {at} ms: up from the first frame");
                for id in looks.keys().chain(rest.keys()) {
                    assert_eq!(place(looks.get(id)), place(rest.get(id)), "{feel:?} at {at} ms: {id:?} stands as at rest");
                }
            }
        }
    }
    // The light cue lands at once, on its end look's fade alone.
    let lay = Lit.layout(&b, &view);
    let mut parts = Parts::default();
    draw_sheet(&Lit, &mut parts, off.gfx(), &b, &view, &lay);
    set_feel(Motion::Glide, true);
    for at in [0.0, 16.0, 1000.0] {
        let (_, looks) = moment(&Lit, &b, &view, &lay, &parts, true, false, Some(at));
        assert_eq!(looks.get(&PartId::Results), Some(&Look::faded(0.5)), "at {at} ms");
        assert_eq!(looks.get(&PartId::Line), None, "at {at} ms: the travel is dropped");
    }
    // Moments played later too (a move of the highlight, a call): light lands, travel goes.
    let mut moments = Moments::default();
    moments.open(true, Vec::new());
    moments.play(true, Lit.open(&b, &view, &lay));
    assert!(!moments.moving(), "calm: nothing asks for frames");
    let looks = moments.looks(&Lit, &b, &view, &parts, false, Life::default(), false);
    assert_eq!((looks.get(&PartId::Results), looks.get(&PartId::Line)), (Some(&Look::faded(0.5)), None));
    // Lively, both play as before.
    set_feel(Motion::Glide, false);
    let (_, looks) = moment(&Lit, &b, &view, &lay, &parts, false, true, Some(16.0));
    assert!(looks.get(&PartId::Line).is_some_and(|l| l.dy > 0.0), "lively, the line still drops in");
    set_feel(Motion::Snap, false);
}

/// Parts made out of rank order lie on screen exactly as the previews lay
/// them. Flight Deck draws its search line and caret before the top hit, the
/// tiles and the pins, which rank under them, and a call's band and call box
/// are made only when the call comes, after everything else. On screen the
/// compositor holds each part where its rank says, as the off-screen compose
/// lays them; and the three-module style's groups too. Read from Windows'
/// compositor, for a window of the test's own that is never shown.
#[test]
fn on_screen_parts_lie_in_the_previews_order_whenever_they_are_made() {
    use super::super::gfx::{Glass, dispatcher_queue};
    use super::data::Section;
    let _queue = dispatcher_queue();
    let hwnd = start_window(w!("NightSky-start-stack-test")).expect("a window of the test's own");
    let (b, _) = sheet_on(1920.0, 1080.0, 1.0, Form::Clamp);
    let (_, _, w, h) = window_rect(&b);
    let mut g = Gfx::for_parts(hwnd, w, h, 1.0, None).expect("a window of parts");
    g.set_theme(std::sync::Arc::new(nightsky_theme::by_id("graphite")));
    let sheet = g.glass.as_ref().and_then(Glass::sheet_visual).map(|s| windows::core::Interface::cast(s).unwrap()).expect("the sheet");
    let mut quiet = sample_view();
    let mut data = quiet.side.data.as_ref().clone();
    data.hide(&[Section::Needs]);
    quiet.side.take(data);
    let calling = sample_view();
    for (style, name) in [(style::of(nightsky_theme::StartStyle::Deck), "Flight Deck"), (&trio::Trio as &dyn Style, "the three modules")] {
        let mut parts = Parts::default();
        for (view, when) in [(&quiet, "before a call"), (&calling, "once a call comes")] {
            let lay = style.layout(&b, view);
            draw_sheet(style, &mut parts, &g, &b, view, &lay);
            let (screen, preview) = (parts.screen_order(&sheet), parts.preview_order());
            assert!(screen.len() > 3, "{name}: {screen:?}");
            assert_eq!(screen, preview, "{name}, {when}: on screen against the previews");
        }
        if name == "Flight Deck" {
            let at = |id: PartId| parts.preview_order().iter().position(|p| *p == id).unwrap();
            assert!(at(PartId::Results) < at(PartId::Line) && at(PartId::Line) < at(PartId::Caret), "the caret over the line, the line over the top hit");
            assert!(at(PartId::Own(50)) < at(PartId::Line), "the call's band, made last, under the line");
        }
    }
    drop(g);
    // SAFETY: the test's own window.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd) };
}

/// Start opened lively on a 1920 x 1080 screen's dock at 125%, the pointer
/// moved to (`x`, `y`) of its window (pixels), stepped until its depth has
/// landed: where the pointer throws it, and whether it landed.
fn thrown(calm: bool, pointer: Option<(i32, i32)>) -> ((f32, f32), bool) {
    let mut start = opened();
    start.calm = calm;
    start.machine.open(true);
    if let Some((x, y)) = pointer {
        post(&[StartKey::Pointer { x, y }]);
        start.turn(Instant::now());
    }
    for _ in 0..600 {
        start.step(1.0 / 120.0);
    }
    start.throw()
}

#[test]
fn parallax_lands_on_whole_pixels() {
    let start = opened();
    let b = start.sheet.unwrap();
    let (x, y) = (((MARGIN + 30.0) * b.scale) as i32, ((MARGIN + b.sheet.h - 40.0) * b.scale) as i32);
    let ((tx, ty), landed) = thrown(false, Some((x, y)));
    assert!(landed, "the springs land");
    assert!(tx < -0.9 && ty > 0.8, "thrown to the bottom left: {tx}, {ty}");
    // Landed, every tier's offset is whole pixels at the screen's scale.
    for tier in [module::Tier::Rig, module::Tier::Station, module::Tier::Wing, module::Tier::Main, module::Tier::Crown] {
        let (ox, oy) = parallax::offset(tier, (tx, ty), landed, b.scale);
        let whole = |v: f32| ((v * b.scale) - (v * b.scale).round()).abs() < 1e-4;
        assert!(whole(ox) && whole(oy), "{tier:?}: {ox}, {oy}");
    }
}

#[test]
fn no_parallax_in_calm_or_without_the_pointer() {
    let start = opened();
    let b = start.sheet.unwrap();
    let corner = (((MARGIN + 30.0) * b.scale) as i32, (MARGIN * b.scale + 10.0) as i32);
    assert_eq!(thrown(true, Some(corner)), ((0.0, 0.0), true), "Calm: the pointer moves nothing");
    assert_eq!(thrown(false, None), ((0.0, 0.0), true), "without the pointer, the keys and the dial move nothing");
    assert_ne!(thrown(false, Some(corner)).0, (0.0, 0.0), "lively, with the pointer, it follows");
}

// --- input that matches the dial ----------------------------------------

/// Start open in `style` on a 1920 × 1080 screen, with `d` on its sides,
/// without a window.
fn opened_in(style: nightsky_theme::StartStyle, d: data::StartData) -> Start {
    let mut theme = nightsky_theme::by_id("graphite");
    theme.start_style = style;
    let mut start = Start::new(Arc::new(theme));
    let s = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    start.sheet = Some(sheet_box(s, 1.25, Some(sample_dock(s, Form::Clamp)), Form::Clamp));
    start.calm = true;
    start.machine.open(true);
    start.heard = Instant::now();
    start.set_data(d);
    START_KEYS.with(|k| k.borrow_mut().clear());
    start
}

/// The sample's sides with only what plays and the desktops in NOW: room
/// for the sound's rows in Tribunal, and no timer in Flight Deck's focus wing.
fn quiet_now() -> data::StartData {
    let mut d = data::sample_data();
    d.timers.clear();
    d.running.clear();
    d.needs.clear();
    d
}


// Turning a value changes it and never moves the cursor: the volume goes to the
// app a step at a time (and shows it), the focus length stays in Start until a
// press starts it; the highlight and the machine stand.
#[test]
fn turning_a_value_changes_it_and_never_moves_the_cursor() {
    use data::{FOCUS_FIRST, Sent, SideAct, StartCommand};
    use input::Group;
    use nightsky_theme::StartStyle;
    // The volume, in Tribunal's NOW.
    let mut start = opened_in(StartStyle::Tribunal, quiet_now());
    let d = start.view.side.data.clone();
    let volume = Spot { group: Group::Now, at: d.now_at(&SideAct::Volume(0)).unwrap() };
    assert!(start.rows.drawn.contains(&volume) && start.rows.values.contains(&volume), "Tribunal draws the volume, a value");
    start.input.spot = volume;
    start.lit_moved();
    let shaft = start.view.shaft;
    assert!(start.nav(Nav::Click) && start.view.locked, "a press locks on");
    assert!(start.said().is_empty(), "locking says nothing");
    for right in [true, true, true, false] {
        start.nav(Nav::Turn(right));
    }
    assert_eq!(start.input.spot, volume, "the cursor stays");
    assert_eq!(start.view.shaft, shaft, "and the machine doesn't step");
    let up = Sent::Start(StartCommand::Volume(2));
    assert_eq!(start.said(), [up.clone(), up.clone(), up, Sent::Start(StartCommand::Volume(-2))]);
    assert_eq!(start.view.side.data.sound.as_ref().map(|s| s.percent), Some(46), "shown at once, until the app says");
    // The focus length, on Flight Deck's focus line, while none runs.
    let mut start = opened_in(StartStyle::Deck, quiet_now());
    let focus = Spot { group: Group::Now, at: start.view.side.data.now_at(&SideAct::StartFocus(FOCUS_FIRST)).unwrap() };
    assert!(start.rows.drawn.contains(&focus) && start.rows.values.contains(&focus), "Flight Deck draws the focus start, a value");
    start.input.spot = focus;
    start.lit_moved();
    start.nav(Nav::Click);
    start.nav(Nav::Turn(true));
    start.nav(Nav::Turn(true));
    assert_eq!((start.input.spot, start.view.focus_minutes()), (focus, FOCUS_FIRST + 10));
    assert!(start.said().is_empty(), "turning the length sends nothing");
    // The press lets go, and starts it.
    assert!(start.nav(Nav::Click));
    assert!(!start.view.locked);
    assert_eq!(start.said(), [Sent::Start(StartCommand::Focus(FOCUS_FIRST + 10))]);
    // Never shorter than 5 or longer than 90 minutes.
    start.nav(Nav::Click);
    for _ in 0..30 {
        start.nav(Nav::Turn(true));
    }
    assert_eq!(start.view.focus_minutes(), data::FOCUS_MOST);
}

// Press locks; a pause of 1.5 s lets go (it wakes for it), and the dial moves
// the highlight again.
#[test]
fn press_locks_and_a_pause_of_1_5_s_lets_go() {
    use data::SideAct;
    use input::Group;
    let mut start = opened_in(nightsky_theme::StartStyle::Tribunal, quiet_now());
    let volume = Spot { group: Group::Now, at: start.view.side.data.now_at(&SideAct::Volume(0)).unwrap() };
    start.input.spot = volume;
    start.lit_moved();
    start.nav(Nav::Click);
    assert!(start.input.locked && start.view.locked);
    let now = Instant::now();
    start.heard = now - Duration::from_millis(1400);
    assert!(start.wake_at().is_some_and(|at| at <= now + Duration::from_millis(150)), "it wakes for the pause");
    start.turn(now);
    assert!(start.input.locked, "1.4 s: still held");
    start.heard = now - Duration::from_millis(1500);
    assert!(start.turn(now), "letting go is drawn");
    assert!(!start.input.locked && !start.view.locked, "1.5 s: let go");
    assert!(start.said().is_empty(), "a pause lets go of the volume as it stands");
    start.nav(Nav::Turn(false));
    assert_ne!(start.input.spot, volume, "the dial moves the highlight again");
    // Back lets go too, and leaves Start open.
    start.input.spot = volume;
    start.nav(Nav::Click);
    start.nav(Nav::Back);
    assert!(!start.input.locked && start.is_open());
}

// Menu on a result opens its menu: the dial moves through its lines and a press
// runs one, as administrator or onto the dock; Back closes it; and a menu on a
// side item sends that item's other actions.
#[test]
fn menu_on_a_result_runs_its_lines_and_back_closes_it() {
    use data::{Sent, StartCommand};
    use input::Group;
    let mut start = opened_in(nightsky_theme::StartStyle::Deck, data::sample_data());
    post(&[StartKey::Char('t'), StartKey::Char('e'), StartKey::Char('r')]);
    start.turn(Instant::now());
    start.said();
    start.results("ter", data::sample_rows());
    let top = Spot { group: Group::Centre, at: 0 };
    assert!(start.nav(Nav::Menu));
    let m = start.view.menu.clone().expect("a menu");
    assert_eq!((m.spot, m.lines.len(), m.at), (top, 5, 0));
    // Down one, a press: run as administrator; the menu closes.
    start.nav(Nav::Turn(true));
    assert_eq!(start.input.spot, top, "the dial moves the menu, not the highlight");
    start.nav(Nav::Click);
    assert!(start.view.menu.is_none());
    assert_eq!(start.said(), [Sent::Start(StartCommand::Run { line: "ter".into(), row: 0, admin: true })]);
    // The last line puts it on the dock.
    start.nav(Nav::Menu);
    for _ in 0..9 {
        start.nav(Nav::Turn(true));
    }
    assert_eq!(start.view.menu.as_ref().map(|m| m.at), Some(4), "it stops at its end");
    start.nav(Nav::Click);
    assert_eq!(start.said(), [Sent::Start(StartCommand::PinRow { line: "ter".into(), row: 0 })]);
    // The keys too: Apps opens it, Down and Enter run, Esc closes.
    post(&[StartKey::Down { vk: input::vk::APPS, ctrl: false, shift: false }, StartKey::Down { vk: input::vk::DOWN, ctrl: false, shift: false }, StartKey::Down { vk: input::vk::DOWN, ctrl: false, shift: false }, StartKey::Down { vk: input::vk::RETURN, ctrl: false, shift: false }]);
    start.turn(Instant::now());
    assert_eq!(start.said(), [Sent::Start(StartCommand::Folder { line: "ter".into(), row: 0 })]);
    start.nav(Nav::Menu);
    assert!(start.nav(Nav::Back) && start.view.menu.is_none() && start.is_open(), "Back closes the menu, not Start");
    // A new desktop's tile: the menu makes one.
    let new = Spot { group: Group::Now, at: start.view.side.data.now_at(&data::SideAct::NewDesktop).unwrap() };
    start.input.spot = new;
    start.lit_moved();
    start.nav(Nav::Menu);
    start.nav(Nav::Click);
    assert_eq!(start.said(), [Sent::Dock(super::super::DockCommand::Desk(super::super::DeskAsk::New))]);
}

// The dial never reaches a spot that isn't drawn: on every screen, in both
// styles, busy and empty, turning through each group and round them stands only
// on what's drawn, and reaches all of it.
#[test]
fn the_dial_never_reaches_a_spot_that_isnt_drawn() {
    use input::Group;
    for &style in &style::BUILT {
        for (sw, sh, scale) in SCREENS {
            for busy in [true, false] {
                let mut theme = nightsky_theme::by_id("graphite");
                theme.start_style = style;
                let mut start = Start::new(Arc::new(theme));
                let s = Rect::new(0.0, 0.0, sw, sh);
                start.sheet = Some(sheet_box(s, scale, Some(sample_dock(s, Form::Clamp)), Form::Clamp));
                start.calm = true;
                start.machine.open(true);
                start.heard = Instant::now();
                if busy {
                    start.view.line = "ter".into();
                    start.input.line = "ter".into();
                    start.view.rows = data::sample_rows();
                    start.set_data(data::sample_data());
                } else {
                    start.set_data(data::StartData::default());
                }
                start.refresh_rows();
                let drawn: Vec<Spot> = start.lay.spots.iter().map(|(s, _)| *s).collect();
                let centre_drawn = drawn.iter().any(|s| s.group == Group::Centre);
                let mut walk = Vec::new();
                for _ in 0..3 {
                    walk.extend([Nav::Turn(true); 30]);
                    walk.extend([Nav::Turn(false); 30]);
                    walk.push(Nav::Panel(true));
                }
                walk.extend([Nav::Panel(false), Nav::Panel(false), Nav::Turn(true), Nav::Turn(true)]);
                let mut seen = vec![start.input.spot];
                for nav in walk {
                    start.nav(nav);
                    let at = start.input.spot;
                    let fine = drawn.contains(&at) || (at.group == Group::Centre && !centre_drawn);
                    assert!(fine, "{style:?} {sw}x{sh} busy {busy}: the dial stood on {at:?}, which isn't drawn");
                    seen.push(at);
                }
                for spot in &drawn {
                    assert!(seen.contains(spot), "{style:?} {sw}x{sh} busy {busy}: {spot:?} is drawn but never reached");
                }
            }
        }
    }
}

/// A sheet drawn cold as one batch (`draw_sheet`: one flush to the card for
/// all its parts) is drawn exactly as part by part, every picture to the
/// byte: its shadows, glows and what lands on each face too, each a blur.
#[test]
fn a_sheet_drawn_as_one_batch_is_drawn_as_part_by_part() {
    use super::super::gfx::Offscreen;
    for &id in &style::BUILT {
        let st = style::of(id);
        let t = nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0;
        let s = Rect::new(0.0, 0.0, 2048.0, 1280.0);
        let b = place::sheet_box(s, 1.25, Some(place::sample_dock(s, t.island_form)), t.island_form);
        let mut off = Offscreen::new(64, 64, 1.25).unwrap();
        off.set_theme(std::sync::Arc::new(t));
        let view = sample_view();
        let lay = st.layout(&b, &view);
        let draw = |batch: bool| {
            BATCH.with(|c| c.set(batch));
            let mut parts = Parts::default();
            draw_sheet(st, &mut parts, off.gfx(), &b, &view, &lay);
            BATCH.with(|c| c.set(true));
            parts
        };
        let (one, each) = (draw(true), draw(false));
        let ids: Vec<PartId> = each.ids().collect();
        assert!(ids.len() > 20, "{id:?}: a whole sheet");
        assert_eq!(one.ids().count(), ids.len(), "{id:?}: the same parts");
        let read = |parts: &Parts, p: PartId| parts.picture(p).and_then(|x| off.gfx().read(&x));
        let unlike: Vec<PartId> = ids.into_iter().filter(|&p| read(&one, p) != read(&each, p)).collect();
        assert!(unlike.is_empty(), "{id:?}: drawn otherwise in the batch: {unlike:?}");
    }
}
