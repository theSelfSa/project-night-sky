//! Plays a design in a window, and says how long its frames take.
//!
//! `cargo run --release -p nightsky-lockart --example play -- dial [--size 1280x800] [--calm]`
//!
//! A key or a click opens it; one more brings it back. Escape leaves. The
//! pointer nudges the picture and shows the hint.
//!
//! `play <design|all> --measure [--size 2560x1600] [--ground wallpaper|clear]`
//! shows no window: it draws into a picture as fast as it can and waits for
//! the graphics card after every frame. It also counts what Rust allocates.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use nightsky_lockart::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, Result, w};

/// Counts what is asked for while it is told to.
struct Counting;
static COUNTS: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicU64 = AtomicU64::new(0);

// SAFETY: passes everything on to the system's own allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if COUNTS.load(Relaxed) {
            ASKED.fetch_add(1, Relaxed);
        }
        // SAFETY: the caller's promise is passed on.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

fn facts() -> Facts {
    // SAFETY: a plain call.
    let t = unsafe { GetLocalTime() };
    Facts {
        now: Clock { year: t.wYear, month: t.wMonth as u8, day: t.wDay as u8, weekday: t.wDayOfWeek as u8, hour: t.wHour as u8, minute: t.wMinute as u8, second: t.wSecond as u8, ms: t.wMilliseconds },
        hour24: false,
        weather: Some(Weather { degrees: 14, sky: "Clear".into() }),
        song: Some(Song { title: "Song title".into(), artist: "Artist".into() }),
        meeting: Some("11:00".into()),
        battery: Some(Battery { percent: 82, charging: false }),
    }
}

fn target(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: options, ..Default::default() }
}

/// Times in milliseconds: the middle one, the 99th of a hundred, the longest
/// and which it was.
fn told(mut ms: Vec<f64>) -> String {
    let longest = (0..ms.len()).max_by(|a, b| ms[*a].total_cmp(&ms[*b])).unwrap_or(0);
    ms.sort_by(f64::total_cmp);
    let at = |p: f64| ms[((ms.len() - 1) as f64 * p) as usize];
    format!("{:.2} / {:.2} / {:.2} (#{longest})", at(0.5), at(0.99), at(1.0))
}

fn measure(designs: &[Design], px: (u32, u32), ground: Ground) -> Result<()> {
    let gpu = nightsky_paint::Gpu::new()?;
    // SAFETY: our own device, pictures and queries.
    unsafe {
        println!("{} at {}x{}, {ground:?}. ms a frame, card included: middle / 99% / longest", String::from_utf16_lossy(&gpu.dxgi.GetAdapter()?.GetDesc()?.Description).trim_end_matches('\0'), px.0, px.1);
        println!("{:8} {:>9} {:>9} {:>28} {:>28} {:>16}  next", "", "making", "first", "resting", "opening", "asked for");
        let device: ID3D11Device = gpu.dxgi.cast()?;
        let context = device.GetImmediateContext()?;
        let mut query = None;
        device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut query))?;
        let query = query.unwrap();
        let layers = Layers { ground, ..Layers::default() };
        for d in designs {
            let dc = gpu.context()?;
            let bmp = dc.CreateBitmap(D2D_SIZE_U { width: px.0, height: px.1 }, None, 0, &target(D2D1_BITMAP_OPTIONS_TARGET))?;
            dc.SetTarget(&bmp);
            let began = Instant::now();
            let mut scene = Scene::new(&dc, *d, px, &layers)?;
            let made = began.elapsed().as_secs_f64() * 1000.0;
            let mut f = facts();
            f.now.second = 10;
            let minute = std::cell::Cell::new(f.now.minute);
            let mut frame = |at: &Moment| -> Result<(f64, Next, u64)> {
                f.now.minute = minute.get();
                let began = Instant::now();
                ASKED.store(0, Relaxed);
                COUNTS.store(true, Relaxed);
                dc.BeginDraw();
                let next = scene.draw(&dc, &f, at);
                COUNTS.store(false, Relaxed);
                dc.EndDraw(None, None)?;
                context.End(&query);
                context.Flush();
                let mut done = BOOL(0);
                while context.GetData(&query, Some((&raw mut done).cast()), 4, 0).is_err() || !done.as_bool() {
                    std::hint::spin_loop();
                }
                Ok((began.elapsed().as_secs_f64() * 1000.0, next?, ASKED.load(Relaxed)))
            };
            let first = frame(&Moment::default())?.0;
            for i in 0..20 {
                frame(&Moment { time: i as f64 / 60.0, ..Moment::default() })?;
            }
            let (mut rest, mut open, mut asked, mut next) = (Vec::new(), Vec::new(), (0, 0), Next::Frame);
            for i in 0..400 {
                let (ms, n, a) = frame(&Moment { time: 1.0 + i as f64 / 30.0, nudge: ((i as f32 / 40.0).sin(), 0.3), ..Moment::default() })?;
                rest.push(ms);
                (asked.0, next) = (asked.0.max(a), n);
            }
            for i in 0..400 {
                let t = (i % 100) as f32 / 100.0;
                let (ms, _, a) = frame(&Moment { time: 20.0 + t as f64, opening: Some(t), ..Moment::default() })?;
                open.push(ms);
                asked.1 = asked.1.max(a);
            }
            // A new minute writes everything that says something anew.
            let mut turns = Vec::new();
            for m in 0..20 {
                minute.set(m);
                turns.push(frame(&Moment { time: 40.0, ..Moment::default() })?.0);
            }
            println!("{:8} {made:>9.0} {first:>9.1} {:>28} {:>28} {:>16}  {next:?}; a new minute {}", d.id(), told(rest), told(open), format!("{} / {}", asked.0, asked.1), told(turns));
        }
    }
    Ok(())
}

#[derive(Default)]
struct Hand {
    pressed: bool,
    leave: bool,
    at: (f32, f32),
    moved: Option<Instant>,
}

thread_local! {
    static HAND: std::cell::RefCell<Hand> = std::cell::RefCell::default();
}

extern "system" fn told_by_windows(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    HAND.with_borrow_mut(|hand| match m {
        WM_KEYDOWN if wp.0 == 27 => hand.leave = true,
        WM_CLOSE => hand.leave = true,
        WM_KEYDOWN | WM_LBUTTONDOWN => hand.pressed = true,
        WM_MOUSEMOVE => {
            let mut r = RECT::default();
            // SAFETY: fills our own local.
            let _ = unsafe { GetClientRect(h, &mut r) };
            let part = |v: isize, of: i32| ((v & 0xFFFF) as i16 as f32 / of.max(1) as f32 * 2.0 - 1.0).clamp(-1.0, 1.0);
            hand.at = (part(lp.0, r.right), part(lp.0 >> 16, r.bottom));
            hand.moved = Some(Instant::now());
        }
        _ => {}
    });
    // SAFETY: closing is ours, the rest is Windows'.
    if m == WM_CLOSE { LRESULT(0) } else { unsafe { DefWindowProcW(h, m, wp, lp) } }
}

fn play(design: Design, px: (u32, u32), calm: bool, secs: Option<f32>) -> Result<()> {
    // SAFETY: our own window, devices and frames, on one thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let me = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(told_by_windows), hInstance: me.into(), lpszClassName: w!("NightSkyLockArt"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&class);
        let mut r = RECT { left: 0, top: 0, right: px.0 as i32, bottom: px.1 as i32 };
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        AdjustWindowRect(&mut r, style, false)?;
        // Timed runs are on top, to be paced by the screen, but never take the keys.
        let (ex, show) = if secs.is_some() { (WS_EX_NOACTIVATE | WS_EX_TOPMOST, SW_SHOWNOACTIVATE) } else { (WINDOW_EX_STYLE(0), SW_SHOW) };
        let h = CreateWindowExW(ex, class.lpszClassName, w!("Project Night Sky lock screen design"), style, 40, 40, r.right - r.left, r.bottom - r.top, None, None, Some(me.into()), None)?;
        let gpu = nightsky_paint::Gpu::new()?;
        let factory: IDXGIFactory2 = gpu.dxgi.GetAdapter()?.GetParent()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: px.0,
            Height: px.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        let _ = gpu.dxgi.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1);
        let swap = factory.CreateSwapChainForHwnd(&gpu.dxgi, h, &desc, None, None)?;
        let dc = gpu.context()?;
        let surface: IDXGISurface = swap.GetBuffer(0)?;
        dc.SetTarget(&dc.CreateBitmapFromDxgiSurface(&surface, Some(&target(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?);
        let mut scene = Scene::new(&dc, design, px, &Layers::default())?;
        let _ = ShowWindow(h, show);
        let (began, mut shown, mut opened, mut last) = (Instant::now(), Instant::now(), None::<Instant>, Instant::now());
        let (mut nudge, mut hint, mut wake, mut running) = ((0.0, 0.0), 0.0f32, Instant::now(), false);
        let (mut drawing, mut gaps, mut turns, mut hidden) = (Vec::new(), Vec::new(), 0u32, 0);
        loop {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let (leave, pressed, to, moved) = HAND.with_borrow_mut(|h| (h.leave, std::mem::take(&mut h.pressed), h.at, h.moved));
            // A timed run opens and comes back by itself, every second and a half.
            let turn = (began.elapsed().as_secs_f32() / 1.5) as u32;
            let pressed = pressed || secs.is_some() && turn > turns;
            turns = turn;
            if leave || secs.is_some_and(|s| began.elapsed().as_secs_f32() > s) {
                break;
            }
            if pressed {
                (opened, shown) = if opened.is_some() { (None, Instant::now()) } else { (Some(Instant::now()), shown) };
                wake = Instant::now();
            }
            let hinting = moved.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
            let moving = nudge != to || hint != hinting as u8 as f32;
            if !moving && Instant::now() < wake {
                let left = wake.saturating_duration_since(Instant::now()).as_millis() as u32;
                MsgWaitForMultipleObjects(None, false, left.clamp(1, 200), QS_ALLINPUT);
                continue;
            }
            let dt = last.elapsed().as_secs_f32().min(0.1);
            // Between two moving frames only: a rest isn't a late frame.
            if running {
                gaps.push(last.elapsed().as_secs_f64() * 1000.0);
            }
            last = Instant::now();
            nudge = glide(nudge, to, dt);
            hint = (hint + if hinting { dt / 0.3 } else { -dt / 0.3 }).clamp(0.0, 1.0);
            let at = Moment { time: began.elapsed().as_secs_f64(), shown: (shown.elapsed().as_secs_f32() / scene.showing_seconds(calm)).min(1.0), opening: opened.map(|t| t.elapsed().as_secs_f32()), nudge, hint, still: calm };
            dc.BeginDraw();
            let next = scene.draw(&dc, &facts(), &at);
            dc.EndDraw(None, None)?;
            drawing.push(last.elapsed().as_secs_f64() * 1000.0);
            // Presenting doesn't wait for the screen on every PC; this does.
            let gave = swap.Present(0, DXGI_PRESENT(0));
            gave.ok()?;
            hidden += (gave == DXGI_STATUS_OCCLUDED) as u32;
            let _ = DwmFlush();
            let next = next?;
            running = next == Next::Frame;
            wake = match next {
                Next::Frame => Instant::now(),
                Next::In(d) => last + d,
            };
        }
        DestroyWindow(h)?;
        println!("{}: {} frames in {:.1} s, {hidden} unseen; drawing {} ms, between moving frames {} ms (middle / 99% / longest)", design.id(), drawing.len(), began.elapsed().as_secs_f32(), told(drawing), told(gaps));
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let designs = match args.first().map(String::as_str) {
        Some("all") => Design::ALL.to_vec(),
        Some(d) => vec![Design::of_id(d).expect("no such design")],
        None => panic!("play <design|all> [options]; the top of play.rs lists them"),
    };
    let value = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].as_str());
    let has = |name: &str| args.iter().any(|a| a == name);
    let size = value("--size").map(|s| s.split_once('x').map(|(w, h)| (w.parse().expect("a number"), h.parse().expect("a number"))).expect("WxH"));
    let ground = match value("--ground") {
        Some("clear") => Ground::Clear,
        Some(_) => Ground::Wallpaper,
        None => Ground::Own,
    };
    if has("--measure") {
        return measure(&designs, size.unwrap_or((2560, 1600)), ground);
    }
    for d in designs {
        play(d, size.unwrap_or((1280, 800)), has("--calm"), value("--secs").map(|s| s.parse().expect("seconds")))?;
    }
    Ok(())
}
