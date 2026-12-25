//! How evenly a change's frames reached the screen: what the wall thread
//! did for each, and what the compositor says it put up (tests only).

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D11::*;

/// One frame of the first screen's paper.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    /// When its drawing began, when the drawing was handed to the card, and
    /// when the present returned: milliseconds on the performance counter.
    pub begun: f64,
    pub drawn: f64,
    pub put: f64,
    /// The compositor still held every buffer: never shown.
    pub skipped: bool,
    /// This present's number, counted by DXGI.
    pub number: u32,
    /// What the compositor put up last: that present's number, and the
    /// refresh it went up at.
    pub seen: Option<(u32, u32)>,
    /// How long the card took to draw it (ms).
    pub card: Option<f64>,
}

static FRAMES: Mutex<Vec<Frame>> = Mutex::new(Vec::new());

pub fn log(f: Frame) {
    FRAMES.lock().unwrap_or_else(|e| e.into_inner()).push(f);
}

pub fn take() -> Vec<Frame> {
    std::mem::take(&mut FRAMES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// One frame's drawing timed by the card: its queries, until they answer.
pub struct Timed {
    number: u32,
    whole: ID3D11Query,
    from: ID3D11Query,
    to: ID3D11Query,
}

thread_local! {
    static WAITING: std::cell::RefCell<Vec<Timed>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Timed {
    pub fn begin(ctx: &ID3D11DeviceContext) -> Option<Self> {
        // SAFETY: queries of our own on the caller's context.
        unsafe {
            let device = ctx.GetDevice().ok()?;
            let make = |query| {
                let mut q = None;
                device.CreateQuery(&D3D11_QUERY_DESC { Query: query, MiscFlags: 0 }, Some(&mut q)).ok()?;
                q
            };
            let t = Self { number: 0, whole: make(D3D11_QUERY_TIMESTAMP_DISJOINT)?, from: make(D3D11_QUERY_TIMESTAMP)?, to: make(D3D11_QUERY_TIMESTAMP)? };
            ctx.Begin(&t.whole);
            ctx.End(&t.from);
            Some(t)
        }
    }

    pub fn end(&self, ctx: &ID3D11DeviceContext) {
        // SAFETY: as above.
        unsafe {
            ctx.End(&self.to);
            ctx.End(&self.whole);
        }
    }

    /// Kept until the card answers; `number` is the frame's present.
    pub fn keep(mut self, number: u32) {
        self.number = number;
        WAITING.with(|w| w.borrow_mut().push(self));
    }

    /// Writes down the answers that have come.
    pub fn collect(ctx: &ID3D11DeviceContext) {
        WAITING.with(|w| {
            w.borrow_mut().retain(|t| {
                let (mut d, mut a, mut b) = (D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default(), u64::MAX, u64::MAX);
                let quiet = D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32;
                // SAFETY: each answer read into a local of its own size.
                unsafe {
                    let _ = ctx.GetData(&t.whole, Some((&raw mut d).cast()), size_of_val(&d) as u32, quiet);
                    let _ = ctx.GetData(&t.from, Some((&raw mut a).cast()), 8, quiet);
                    let _ = ctx.GetData(&t.to, Some((&raw mut b).cast()), 8, quiet);
                }
                if d.Frequency == 0 || a == u64::MAX || b == u64::MAX {
                    return true;
                }
                let ms = b.saturating_sub(a) as f64 * 1000.0 / d.Frequency as f64;
                if !d.Disjoint.as_bool()
                    && let Some(f) = FRAMES.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().rev().find(|f| f.number == t.number && f.card.is_none())
                {
                    f.card = Some(ms);
                }
                false
            });
        });
    }
}

/// Now, in milliseconds on the performance counter.
pub fn now() -> f64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: plain reads of the performance counter.
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    c as f64 * 1000.0 / f.max(1) as f64
}

/// What a change's frames came to.
#[derive(Debug, Default, PartialEq)]
pub struct Pace {
    pub frames: usize,
    pub skipped: usize,
    /// Between two pictures on screen, in refreshes: the middle and the longest.
    pub middle: u32,
    pub longest: u32,
    /// Refreshes of the change that showed the picture before again.
    pub missed: u32,
    /// Refreshes the change was on screen for.
    pub refreshes: u32,
}

/// From the compositor's own count. A reading is of the last present only,
/// so two presents between readings count as the refreshes they share.
pub fn pace(frames: &[Frame]) -> Pace {
    let mut seen: Vec<(u32, u32)> = Vec::new();
    let first = frames.first().map_or(0, |f| f.number);
    for (number, refresh) in frames.iter().filter_map(|f| f.seen) {
        if number >= first && seen.last().is_none_or(|l| number > l.0 && refresh > l.1) {
            seen.push((number, refresh));
        }
    }
    let mut gaps = Vec::new();
    let mut missed = 0;
    for w in seen.windows(2) {
        let (presents, refreshes) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
        missed += refreshes.saturating_sub(presents);
        let each = refreshes.div_ceil(presents.max(1)).max(1);
        gaps.extend(std::iter::repeat_n(each, presents.min(1000) as usize));
    }
    gaps.sort_unstable();
    Pace {
        frames: frames.len(),
        skipped: frames.iter().filter(|f| f.skipped).count(),
        middle: gaps.get(gaps.len() / 2).copied().unwrap_or(0),
        longest: gaps.last().copied().unwrap_or(0),
        missed,
        refreshes: seen.last().map_or(0, |l| l.1) - seen.first().map_or(0, |f| f.1),
    }
}

/// The middle and the greatest of `v`.
pub fn spread(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    (v.get(v.len() / 2).copied().unwrap_or(0.0), v.last().copied().unwrap_or(0.0))
}

/// A change's frames in one line.
pub fn line(name: &str, frames: &[Frame]) -> String {
    let p = pace(frames);
    let between = spread(frames.windows(2).map(|w| w[1].put - w[0].put).collect());
    let draw = spread(frames.iter().skip(1).map(|f| f.drawn - f.begun).collect());
    let card = spread(frames.iter().filter_map(|f| f.card).collect());
    let put = spread(frames.iter().skip(1).map(|f| f.put - f.drawn).collect());
    // Where the longest waits were: the frame, and how far into the change.
    let mut slow: Vec<(f64, usize)> = frames.windows(2).enumerate().map(|(i, w)| (w[1].put - w[0].put, i + 1)).collect();
    slow.sort_by(|a, b| b.0.total_cmp(&a.0));
    let start = frames.first().map_or(0.0, |f| f.put);
    let slow: Vec<String> = slow.iter().take(3).map(|(ms, i)| format!("{ms:.1} ms before frame {i} at {:.0} ms", frames[*i].put - start)).collect();
    let name = format!("{name} (longest waits: {})", slow.join(", "));
    format!(
        "{name}: {} frames in {} refreshes; on screen every {} (longest {}), missed {}; skipped {}; presents {:.2} ms apart (worst {:.2}); drawing {:.2} ms (worst {:.2}), presenting {:.2} (worst {:.2}); the card {:.2} ms a frame (worst {:.2})",
        p.frames, p.refreshes, p.middle, p.longest, p.missed, p.skipped, between.0, between.1, draw.0, draw.1, put.0, put.1, card.0, card.1
    )
}

/// The real picker, open over the desktop on an island thread of the test's
/// own, told what the app would tell it.
pub struct Picker {
    island: crate::island::Island,
    gone: std::sync::Arc<std::sync::atomic::AtomicBool>,
    opening: crate::island::wallpick::Opening,
    items: Vec<crate::island::wallpick::pick::Item>,
    /// All it said, and when.
    said: std::sync::Arc<Mutex<Vec<(std::time::Instant, crate::island::wallpick::WallSaid)>>>,
}

impl Picker {
    pub fn open(pictures: &[String]) -> Self {
        use crate::island::wallpick::{Opening, WallSaid, pick};
        use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
        // SAFETY: as nightskyd's own main does, before any window of this test.
        unsafe {
            use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let mut config = nightsky_engine::Config::defaults();
        // No strip at the top of the screen: only the picker's windows.
        config.island.dashboard = false;
        let island = crate::island::Island::start(crate::app::island_options(&config));
        let gone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hears = gone.clone();
        let all = std::sync::Arc::new(Mutex::new(Vec::new()));
        let keeps = all.clone();
        island.on_wall_pick(move |said| {
            if matches!(said, WallSaid::Closed) {
                hears.store(true, std::sync::atomic::Ordering::Release);
            }
            keeps.lock().unwrap_or_else(|e| e.into_inner()).push((std::time::Instant::now(), said));
        });
        // SAFETY: a plain query.
        let screen = unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        let opening = Opening { screen, current: pictures.first().cloned(), style: nightsky_theme::WallPicker::Strip, transitions: super::effects::offered(), moving: false, close_after: false, hold: None };
        let items = pictures
            .iter()
            .enumerate()
            .map(|(i, p)| pick::Item { path: p.clone(), name: format!("Picture {i}"), folder: "Live test".into(), colour: None, modified: 1000 + i as u64, source: pick::Source::Folders, thumb: None, plays: None })
            .collect();
        let p = Self { island, gone, opening, items, said: all };
        p.show();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        p
    }

    fn tell(&self, w: crate::island::wallpick::WallShow) {
        self.island.show(crate::island::Show::WallPick(w));
    }

    fn show(&self) {
        use crate::island::wallpick::WallShow;
        self.gone.store(false, std::sync::atomic::Ordering::Release);
        self.tell(WallShow::Open(Box::new(self.opening.clone())));
        self.tell(WallShow::Items(self.items.clone()));
    }

    /// Open, or opened again (another window taking the keyboard closes it).
    pub fn still_open(&self) -> bool {
        if !self.gone.load(std::sync::atomic::Ordering::Acquire) {
            return true;
        }
        self.show();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        false
    }

    /// Whether it stayed open since it was last opened.
    pub fn stayed(&self) -> bool {
        !self.gone.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn chosen(&self, id: u64, path: &str) {
        self.tell(crate::island::wallpick::WallShow::Chosen { id, path: path.into() });
    }

    /// As the app passes on what the wall thread says.
    pub fn heard(&self, says: &super::Says) {
        if let super::Says::Landed { path, .. } = says {
            self.tell(crate::island::wallpick::WallShow::Landed { path: path.clone() });
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.tell(crate::island::wallpick::WallShow::Close);
        std::thread::sleep(std::time::Duration::from_millis(600));
    }
}

/// Choosing with `close_after_choosing` on, on the picker's own thread and
/// the real screen (nothing is changed: what it asks for is only heard): the
/// cards fade out, then the change is asked for, then the windows go.
#[test]
#[ignore = "live: opens the picker for two seconds, changing nothing"]
fn live_choosing_clears_the_screen_before_the_change() {
    use crate::island::wallpick::{WallSaid, WallShow};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_KEYDOWN, WM_KEYUP};
    use windows::core::{PCWSTR, w};
    // This process's own window of a class, shown.
    let mine = |class: PCWSTR| -> Option<HWND> {
        let mut after: Option<HWND> = None;
        // SAFETY: looks windows up by class; nothing is changed.
        unsafe {
            while let Ok(h) = FindWindowExW(None, after, class, None) {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid == std::process::id() && IsWindowVisible(h).as_bool() {
                    return Some(h);
                }
                after = Some(h);
            }
        }
        None
    };
    for round in 0..3 {
        let mut p = Picker::open(&["C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg".to_string(), "C:\\Windows\\Web\\Wallpaper\\Windows\\img19.jpg".to_string()]);
        p.tell(WallShow::Close);
        std::thread::sleep(Duration::from_millis(700));
        p.opening.close_after = true;
        p.show();
        std::thread::sleep(Duration::from_millis(900));
        p.said.lock().unwrap().clear();
        let key = mine(w!("NightSky-wallpick-key")).expect("the key window");
        let t = Instant::now();
        // SAFETY: Enter, posted to this process's own window.
        unsafe {
            let _ = PostMessageW(Some(key), WM_KEYDOWN, WPARAM(0x0D), LPARAM(1));
            let _ = PostMessageW(Some(key), WM_KEYUP, WPARAM(0x0D), LPARAM(1));
        }
        let (mut set, mut closed, mut hidden) = (None, None, None);
        while t.elapsed() < Duration::from_millis(1500) {
            for (at, said) in p.said.lock().unwrap().drain(..) {
                match said {
                    WallSaid::Set { .. } => set = set.or(Some(at - t)),
                    WallSaid::Closed => closed = closed.or(Some(at - t)),
                    _ => {}
                }
            }
            if hidden.is_none() && mine(w!("NightSky-wallpick")).is_none() {
                hidden = Some(t.elapsed());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        println!("{round}: from Enter, the change asked for after {set:?}, closed told after {closed:?}, the cards' window gone after {hidden:?}");
        let (set, closed) = (set.expect("the change"), closed.expect("closed"));
        assert!(set >= Duration::from_millis(120) && set <= Duration::from_millis(450) && closed >= set);
        assert!(hidden.is_some_and(|h| h < Duration::from_millis(450)), "nothing left over the desktop");
    }
}

/// How evenly changes between two pictures play, with the picker closed and
/// then open over them: each effect `NIGHTSKY_WALL_RUNS` times (three). Hold
/// the screen lock, set `NIGHTSKY_WALL_LIVE=1`, and run it from a shell with
/// the real AppData. `NIGHTSKY_WALL_EFFECTS` names the effects.
#[test]
#[ignore = "live: changes the real wallpaper and shows the picker for a minute, then puts the wallpaper back"]
fn live_frame_pacing() {
    use std::time::{Duration, Instant};

    use super::machine::Taker;
    use super::{Change, Look, Says, Wall, tests};
    if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
        return;
    }
    // SAFETY: COM for the wallpaper object on this test thread.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(saved) = tests::Saved::take() else { return };
    let dir = std::env::temp_dir().join(format!("nightsky-wall-pace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let m = &nightsky_win::wallpaper::monitors()[0];
    let size = (m.rect.2.max(1) as u32, m.rect.3.max(1) as u32);
    let pictures = [tests::gradient(&dir, "a.png", size, [160, 60, 20], [40, 10, 60]), tests::gradient(&dir, "b.png", size, [30, 120, 160], [10, 40, 20])];
    let names = std::env::var("NIGHTSKY_WALL_EFFECTS").unwrap_or_else(|_| "iris,smoke,sand-galaxy,zoom-blur-pull,paper-heart".into());
    let runs: usize = std::env::var("NIGHTSKY_WALL_RUNS").ok().and_then(|r| r.parse().ok()).unwrap_or(3);
    let look = Look::of(&nightsky_engine::WallpaperSettings { exact: "never".into(), ..Default::default() }, &nightsky_theme::by_id("graphite"), false, true);
    let (tx, rx) = std::sync::mpsc::channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = tx.send(s);
    }));
    std::thread::sleep(Duration::from_millis(1500));
    let mut lines = vec![format!("screen {size:?}")];
    let mut turn = 0;
    let mut played = true;
    for open in [false, true] {
        let picker = open.then(|| Picker::open(&pictures));
        for name in names.split(',') {
            let Some(effect) = super::effects::parse(name) else {
                lines.push(format!("{name}: no such effect"));
                continue;
            };
            for run in 0..runs {
                if let Some(p) = &picker {
                    p.still_open();
                }
                let path = pictures[turn % 2].clone();
                turn += 1;
                let _ = take();
                let id = wall.change(Change { path: path.clone(), taker: Taker::Desktop, quick: false, at: None, effect: Some(effect), screens: None });
                if let Some(p) = &picker {
                    p.chosen(id, &path);
                }
                let until = Instant::now() + Duration::from_secs(15);
                let mut landed = false;
                while !landed && let Some(left) = until.checked_duration_since(Instant::now()) {
                    let Ok(says) = rx.recv_timeout(left) else { break };
                    if let Some(p) = &picker {
                        p.heard(&says);
                    }
                    landed = matches!(says, Says::Landed { id: i, .. } if i == id);
                }
                played &= landed;
                let frames = take();
                let over = picker.as_ref().map_or("no picker", |p| if p.stayed() { "picker open" } else { "picker closed itself" });
                lines.push(line(&format!("{name} {run}, {over}"), &frames));
                std::thread::sleep(Duration::from_millis(900));
            }
        }
    }
    drop(wall);
    let (back, history_back) = saved.restore();
    let _ = std::fs::remove_dir_all(&dir);
    for l in &lines {
        println!("{l}");
    }
    println!("restored {back}, history restored {history_back}");
    assert!(back && history_back, "the user's wallpaper must be back");
    assert!(played, "every change landed");
}

/// A look that goes light or dark and takes its colours from the wallpaper
/// turns once in each change: as it starts, and never back while Windows
/// catches up. Gates as [`live_frame_pacing`].
#[test]
#[ignore = "live: changes the real wallpaper for a few seconds, then puts it back"]
fn live_the_look_turns_once_in_a_change() {
    use std::time::{Duration, Instant};

    use super::machine::Taker;
    use super::{Change, Look, Says, Wall, tests};
    if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
        return;
    }
    // SAFETY: COM of this test.
    let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(saved) = tests::Saved::take() else { return };
    let dir = std::env::temp_dir().join(format!("nightsky-wall-look-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let m = &nightsky_win::wallpaper::monitors()[0];
    let size = (m.rect.2.max(1) as u32, m.rect.3.max(1) as u32);
    let pictures = [tests::gradient(&dir, "light.png", size, [250, 200, 220], [240, 220, 235]), tests::gradient(&dir, "dark.png", size, [10, 30, 70], [20, 20, 40])];
    let look = Look::of(&nightsky_engine::WallpaperSettings { effect: "fade".into(), ..Default::default() }, &nightsky_theme::by_id("graphite"), false, true);
    let config = nightsky_engine::Config::parse("[appearance]\ntheme = \"sortie\"\ncolour = \"wallpaper\"\ncolour_all = true\nmode = \"wallpaper\"\n").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = tx.send(s);
    }));
    std::thread::sleep(Duration::from_millis(1500));
    let mut seen = Vec::new();
    let mut worst = Duration::ZERO;
    for turn in 0..4 {
        let id = wall.change(Change { path: pictures[turn % 2].clone(), taker: Taker::Desktop, quick: false, at: None, effect: None, screens: None });
        let t = Instant::now();
        let (mut started, mut landed, mut turns) = (None, None, Vec::new());
        while landed.is_none_or(|l: Instant| l.elapsed() < Duration::from_secs(4)) && t.elapsed() < Duration::from_secs(15) {
            while let Ok(s) = rx.try_recv() {
                match s {
                    Says::Started { id: i, main, .. } if i == id => {
                        assert!(main);
                        started = Some(t.elapsed());
                    }
                    Says::Landed { id: i, .. } if i == id => landed = Some(Instant::now()),
                    _ => {}
                }
            }
            if started.is_some() {
                let at = Instant::now();
                let theme = crate::paths::theme(&config);
                worst = worst.max(at.elapsed());
                let now = (theme.mode(), theme.signal);
                if turns.last().is_none_or(|(_, last)| *last != now) {
                    turns.push((t.elapsed(), now));
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        seen.push((turn, started, landed.map(|l| l - t), turns));
    }
    drop(wall);
    let (back, history_back) = saved.restore();
    let _ = std::fs::remove_dir_all(&dir);
    for s in &seen {
        println!("{s:?}");
    }
    println!("the theme made in at most {worst:?}; restored {back}, history restored {history_back}");
    assert!(back && history_back, "the user's wallpaper must be back");
    for (turn, _, landed, turns) in &seen {
        let want = if turn % 2 == 0 { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark };
        assert!(landed.is_some() && turns.len() == 1 && turns[0].1.0 == want, "change {turn}: {turns:?}");
    }
}

/// No box round a desktop widget in a change: just inside the corner of its
/// window (outside its rounded plate) shows what's just outside the window,
/// in every frame of a fade. On the real desktop with the widgets on it now
/// (the installed Project Night Sky's); then again with the paper cut out under them as
/// it was, to see that this sees the box. Gates as [`live_frame_pacing`].
#[test]
#[ignore = "live: changes the real wallpaper for a few seconds, then puts it back"]
fn live_no_box_round_a_widget() {
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    use super::machine::Taker;
    use super::{Change, Look, Says, Wall, capture, gpu, tests};
    if std::env::var_os("NIGHTSKY_WALL_LIVE").is_none() {
        return;
    }
    // SAFETY: COM and the DPI awareness of this test.
    let _com = unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED)
    };
    let children = |class: windows::core::PCWSTR| {
        let (mut list, mut last) = (Vec::new(), None);
        // SAFETY: lookups among the desktop's children; nothing is sent.
        while let Ok(h) = unsafe { FindWindowExW(Some(GetShellWindow()), last, class, None) } {
            list.push(h);
            last = Some(h);
        }
        list
    };
    let corners: Vec<(i32, i32)> = children(w!("NightSkyDesk.desk"))
        .into_iter()
        // SAFETY: plain reads of a window.
        .filter(|h| unsafe { IsWindowVisible(*h) }.as_bool())
        .filter_map(|h| {
            let mut r = RECT::default();
            // SAFETY: fills a local.
            unsafe { GetWindowRect(h, &mut r) }.ok().map(|()| (r.left, r.top))
        })
        .filter(|(x, y)| *x >= 10 && *y >= 10)
        .collect();
    if corners.is_empty() {
        println!("not run: no widget on the desktop");
        return;
    }
    let points: Vec<(i32, i32)> = corners.iter().flat_map(|(x, y)| [(x + 5, y + 5), (x - 6, y - 6)]).collect();
    let Some(saved) = tests::Saved::take() else { return };
    let dir = std::env::temp_dir().join(format!("nightsky-wall-box-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let m = &nightsky_win::wallpaper::monitors()[0];
    let size = (m.rect.2.max(1) as u32, m.rect.3.max(1) as u32);
    let pictures = [tests::gradient(&dir, "a.png", size, [200, 60, 20], [200, 60, 20]), tests::gradient(&dir, "b.png", size, [20, 120, 220], [20, 120, 220])];
    let look = Look::of(&nightsky_engine::WallpaperSettings { exact: "never".into(), effect: "fade".into(), ..Default::default() }, &nightsky_theme::by_id("graphite"), false, true);
    let (tx, rx) = std::sync::mpsc::channel();
    let wall = Wall::start(look, Box::new(move |s| {
        let _ = tx.send(s);
    }));
    std::thread::sleep(Duration::from_millis(1500));
    let gpu = gpu::Gpu::new().unwrap();
    let mut worst = Vec::new();
    for (turn, cut) in [false, false, false, true, true].into_iter().enumerate() {
        // SAFETY: the style of this process's own paper, as it was made before.
        for h in children(w!("NightSkyDesk.wall")) {
            unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid == std::process::id() {
                    let (s, bit) = (GetWindowLongPtrW(h, GWL_STYLE), WS_CLIPSIBLINGS.0 as isize);
                    SetWindowLongPtrW(h, GWL_STYLE, if cut { s | bit } else { s & !bit });
                    let _ = SetWindowPos(h, None::<HWND>, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                }
            }
        }
        let mut watch = capture::Watch::start(&gpu).unwrap();
        let id = wall.change(Change { path: pictures[turn % 2].clone(), taker: Taker::Desktop, quick: false, at: None, effect: None, screens: None });
        let until = Instant::now() + Duration::from_secs(10);
        let (mut landed, mut most, mut frames) = (false, 0u8, 0);
        while !landed && Instant::now() < until {
            while let Ok(s) = rx.try_recv() {
                landed |= matches!(s, Says::Landed { id: i, .. } if i == id);
            }
            if let Some((c, true)) = watch.colours(&gpu, &points) {
                frames += 1;
                for pair in c.chunks_exact(2) {
                    most = most.max((0..3).map(|i| pair[0][i].abs_diff(pair[1][i])).max().unwrap_or(0));
                }
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        // The first change comes from your own wallpaper, not a flat picture.
        println!("change {turn}, paper {}: {} widgets, {frames} frames, landed {landed}, most {most} of 255 apart", if cut { "cut out under them, as it was" } else { "as it ships" }, corners.len());
        worst.push((turn, cut, most, frames));
        std::thread::sleep(Duration::from_millis(1200));
    }
    drop(wall);
    let (back, history_back) = saved.restore();
    let _ = std::fs::remove_dir_all(&dir);
    println!("restored {back}, history restored {history_back}");
    assert!(back && history_back, "the user's wallpaper must be back");
    for (turn, cut, most, frames) in worst.into_iter().skip(1) {
        assert!(frames > 5, "change {turn} was seen");
        assert!(if cut { most > 40 } else { most <= 6 }, "change {turn}: {most} apart, cut out {cut}");
    }
}

#[test]
fn a_pace_counts_the_refreshes_without_a_new_picture() {
    let at = |number, seen| Frame { number, seen, ..Default::default() };
    // One a refresh; one shown for three; two between readings.
    let f = [at(10, Some((9, 99))), at(11, Some((10, 100))), at(12, Some((11, 101))), at(13, Some((11, 101))), at(14, Some((12, 104))), at(15, None), at(16, Some((14, 106)))];
    let p = pace(&f);
    assert_eq!((p.frames, p.missed, p.middle, p.longest, p.refreshes), (7, 2, 1, 3, 6));
    assert_eq!(pace(&[]), Pace::default());
}
