//! [Review] Strips and numbers of every window effect, for a look before
//! an installer goes out: contact sheets in `NIGHTSKY_REVIEW_DIR/strips` and
//! the numbers in `NIGHTSKY_REVIEW_DIR/geometry.md`. Only the checks' own
//! windows are captured: each flight's overlay, by window capture. A glide
//! has no overlay: its sheet is drawn from where the window was each frame.
//!
//! Each sheet frame is labelled with its number and its time from the ask
//! (ms); cyan outlines where it starts, yellow where it's meant to land.
//! Run it optimized (`cargo test --release`): every frame is measured at
//! full size as it comes.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use nightsky_win::window_motion::{self as wm, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

use super::super::{Fly, ONLY_PROCESS, Settings, WINDHAWK_UNSEEN, glide};
use super::*;

const CYAN: [u8; 3] = [255, 230, 0];
const YELLOW: [u8; 3] = [0, 220, 255];
const WHITE: [u8; 3] = [255, 255, 255];
const GREY: [u8; 3] = [120, 120, 120];

/// Rows of a 5 x 7 font, the left pixel the top bit of five.
const GLYPHS: [(char, [u8; 7]); 16] = [
    ('0', [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E]),
    ('1', [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E]),
    ('2', [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F]),
    ('3', [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E]),
    ('4', [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02]),
    ('5', [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E]),
    ('6', [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E]),
    ('7', [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08]),
    ('8', [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E]),
    ('9', [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C]),
    ('#', [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A]),
    ('.', [0, 0, 0, 0, 0, 0x0C, 0x0C]),
    ('m', [0, 0, 0x1A, 0x15, 0x15, 0x11, 0x11]),
    ('s', [0, 0, 0x0E, 0x10, 0x0E, 0x01, 0x1E]),
    ('-', [0, 0, 0, 0x1F, 0, 0, 0]),
    (' ', [0; 7]),
];

/// Writes `s` into `px` (`pw` wide) at (`x`, `y`), each font pixel `k` x `k`.
fn text(px: &mut [u8], pw: u32, ph: u32, x: u32, y: u32, s: &str, k: u32, bgr: [u8; 3]) {
    for (n, ch) in s.chars().enumerate() {
        let Some((_, rows)) = GLYPHS.iter().find(|(c, _)| *c == ch) else { continue };
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5u32 {
                if bits & (0x10 >> rx) == 0 {
                    continue;
                }
                for dy in 0..k {
                    for dx in 0..k {
                        let (px_x, px_y) = (x + (n as u32 * 6 + rx) * k + dx, y + ry as u32 * k + dy);
                        if px_x < pw && px_y < ph {
                            let at = ((px_y * pw + px_x) * 4) as usize;
                            px[at..at + 3].copy_from_slice(&bgr);
                        }
                    }
                }
            }
        }
    }
}

/// A rectangle's outline into `px` (`pw` x `ph`), clipped.
fn outline(px: &mut [u8], pw: u32, ph: u32, r: [f32; 4], bgr: [u8; 3]) {
    let (l, t, rr, b) = (r[0].round() as i32, r[1].round() as i32, r[2].round() as i32 - 1, r[3].round() as i32 - 1);
    let mut dot = |x: i32, y: i32| {
        if x >= 0 && y >= 0 && (x as u32) < pw && (y as u32) < ph {
            let at = ((y as u32 * pw + x as u32) * 4) as usize;
            px[at..at + 3].copy_from_slice(&bgr);
        }
    };
    for x in l..=rr {
        dot(x, t);
        dot(x, b);
    }
    for y in t..=b {
        dot(l, y);
        dot(rr, y);
    }
}

/// One cell of a sheet: a frame (premultiplied BGRA, `w` x `h`), its
/// number and time, and outlines in its own pixels.
struct Cell {
    px: Vec<u8>,
    w: u32,
    h: u32,
    n: usize,
    ms: f32,
    lines: Vec<([f32; 4], [u8; 3])>,
}

/// Writes `cells` as one sheet over `back`, as many to a row as fit 2400 px.
fn sheet(path: &Path, cells: &[Cell], back: [u8; 3]) {
    let Some(first) = cells.first() else { return };
    let (fw, fh) = (cells.iter().map(|c| c.w).max().unwrap().max(96), first.h);
    let (cw, ch) = (fw + 6, fh + 22);
    let cols = (2400 / cw).clamp(1, cells.len() as u32);
    let rows = (cells.len() as u32).div_ceil(cols);
    let (sw, sh) = (cw * cols, ch * rows);
    let mut out: Vec<u8> = [0x26, 0x26, 0x26, 0xFF].repeat((sw * sh) as usize);
    for (i, c) in cells.iter().enumerate() {
        let (x0, y0) = ((i as u32 % cols) * cw + 3, (i as u32 / cols) * ch + 18);
        let mut frame = Vec::with_capacity((c.w * c.h * 4) as usize);
        for p in c.px.chunks_exact(4) {
            let a = u32::from(p[3]);
            for (k, b) in back.iter().enumerate() {
                frame.push((u32::from(p[k]) + u32::from(*b) * (255 - a) / 255).min(255) as u8);
            }
            frame.push(255);
        }
        for (r, bgr) in &c.lines {
            outline(&mut frame, c.w, c.h, *r, *bgr);
        }
        for y in 0..c.h.min(fh) {
            let src = &frame[(y * c.w * 4) as usize..((y + 1) * c.w * 4) as usize];
            let at = (((y0 + y) * sw + x0) * 4) as usize;
            out[at..at + src.len()].copy_from_slice(src);
        }
        text(&mut out, sw, sh, x0, y0 - 16, &format!("#{} {:.1}ms", c.n, c.ms), 2, WHITE);
    }
    nightsky_win::image::save_png(path, &out, sw, sh).unwrap();
}

/// A frame of an overlay, as captured: when, what of it shows on screen
/// (every pixel at least a tenth opaque, full size), and the frame made
/// smaller; some kept full size too, for close looks.
struct Seen {
    ms: f32,
    bbox: Option<Rect>,
    small: Vec<u8>,
    full: Option<Vec<u8>>,
}

struct Captured {
    frames: Vec<Seen>,
    k: u32,
    small: (u32, u32),
    full: (u32, u32),
    origin: (i32, i32),
}

/// Window capture of a flight's overlay, every frame DWM puts up.
struct Capture {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    window: std::sync::mpsc::Sender<(isize, Instant, (i32, i32))>,
    seen: std::sync::mpsc::Receiver<Captured>,
}

impl Capture {
    /// Its device is made first: making one during a flight would hold the
    /// flight's up.
    fn ready() -> Self {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let (window, told) = std::sync::mpsc::channel::<(isize, Instant, (i32, i32))>();
        let (made, device) = std::sync::mpsc::channel::<()>();
        let (done, seen) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
            use windows::Graphics::DirectX::DirectXPixelFormat;
            use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
            use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
            use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
            use windows::core::Interface;
            let gpu = Gpu::new().unwrap();
            let _ = made.send(());
            let Ok((id, zero, origin)) = told.recv() else { return };
            let mut got = Captured { frames: Vec::new(), k: 1, small: (0, 0), full: (0, 0), origin };
            let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().unwrap();
            // SAFETY: a window of ours.
            let Some((item, _)) = until(200, || unsafe { interop.CreateForWindow::<GraphicsCaptureItem>(HWND(id as *mut _)) }.ok()) else {
                let _ = done.send(got);
                return;
            };
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.capture, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, item.Size().unwrap()).unwrap();
            let session = pool.CreateCaptureSession(&item).unwrap();
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetIsCursorCaptureEnabled(false);
            session.StartCapture().unwrap();
            while !stopping.load(Ordering::Acquire) {
                let Ok(frame) = pool.TryGetNextFrame() else {
                    std::thread::sleep(Duration::from_micros(500));
                    continue;
                };
                let ms = zero.elapsed().as_secs_f32() * 1000.0;
                let content = frame.ContentSize().unwrap();
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface().unwrap().cast().unwrap();
                // SAFETY: asks the surface for its Direct3D side.
                let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.unwrap();
                let (w, h) = (content.Width as u32, content.Height as u32);
                if got.full == (0, 0) {
                    got.full = (w, h);
                    got.k = (w.max(h) as f32 / 440.0).ceil().max(1.0) as u32;
                    got.small = (w / got.k, h / got.k);
                }
                if (w, h) != got.full {
                    continue;
                }
                let px = gpu.read_back(&texture, w, h);
                // What shows, at full size.
                let (mut l, mut t, mut r, mut b) = (u32::MAX, u32::MAX, 0, 0);
                for y in 0..h {
                    let row = &px[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
                    let mut x = 0;
                    while x < w {
                        if row[(x * 4 + 3) as usize] >= 26 {
                            l = l.min(x);
                            r = r.max(x + 1);
                            t = t.min(y);
                            b = b.max(y + 1);
                        }
                        x += 1;
                    }
                }
                let bbox = (r > l).then(|| Rect::new(origin.0 + l as i32, origin.1 + t as i32, origin.0 + r as i32, origin.1 + b as i32));
                // Smaller: each pixel the mean of a k x k block.
                let (k, (sw, sh)) = (got.k, got.small);
                let mut small = Vec::with_capacity((sw * sh * 4) as usize);
                for y in 0..sh {
                    for x in 0..sw {
                        let mut sum = [0u32; 4];
                        for dy in 0..k {
                            let at = (((y * k + dy) * w + x * k) * 4) as usize;
                            for p in px[at..at + (k * 4) as usize].chunks_exact(4) {
                                for c in 0..4 {
                                    sum[c] += u32::from(p[c]);
                                }
                            }
                        }
                        small.extend(sum.map(|s| (s / (k * k)) as u8));
                    }
                }
                let keep = got.frames.len().is_multiple_of(3);
                got.frames.push(Seen { ms, bbox, small, full: keep.then_some(px) });
            }
            let _ = done.send(got);
            // Closing a capture of a window that's gone can hang this
            // thread: what it saw is already back, and nothing waits on it.
            let _ = session.Close();
            let _ = pool.Close();
        });
        let _ = device.recv_timeout(Duration::from_secs(5));
        Self { stop, window, seen }
    }

    fn watch(&self, overlay: HWND, zero: Instant) {
        let at = wm::outer(overlay.0 as isize).map_or((0, 0), |r| (r.left, r.top));
        let _ = self.window.send((overlay.0 as isize, zero, at));
    }

    fn finish(self) -> Captured {
        self.stop.store(true, Ordering::Release);
        self.seen.recv_timeout(Duration::from_secs(5)).expect("the capture's frames")
    }
}

/// `r` (on screen) in a captured overlay's smaller pixels.
fn in_small(c: &Captured, r: Rect) -> [f32; 4] {
    let k = c.k as f32;
    [(r.left - c.origin.0) as f32 / k, (r.top - c.origin.1) as f32 / k, (r.right - c.origin.0) as f32 / k, (r.bottom - c.origin.1) as f32 / k]
}

fn fmt(r: Rect) -> String {
    format!("({}, {}, {}, {}) {}x{}", r.left, r.top, r.right, r.bottom, r.width(), r.height())
}

/// Each edge of `got` less `want` (left, top, right, bottom), and the worst.
fn error(got: Rect, want: Rect) -> String {
    let d = [got.left - want.left, got.top - want.top, got.right - want.right, got.bottom - want.bottom];
    format!("{d:?}, worst {}", d.iter().map(|v| v.abs()).max().unwrap())
}

/// The sheets and the numbers.
struct Review {
    dir: PathBuf,
    geometry: String,
    sheets: usize,
}

impl Review {
    /// A sheet of `c`'s frames (every frame, or every second past 60) with
    /// `start` and `to` outlined, and its close look: three frames full size.
    fn sheet(&mut self, name: &str, c: &Captured, start: Option<Rect>, to: Option<Rect>, back: [u8; 3]) {
        self.sheets += 1;
        let every = if c.frames.len() > 60 { 2 } else { 1 };
        let lines = |r: Option<Rect>, bgr| r.map(|r| (in_small(c, r), bgr));
        let cells: Vec<Cell> = c
            .frames
            .iter()
            .enumerate()
            .filter(|(i, _)| i % every == 0 || *i == c.frames.len() - 1)
            .map(|(n, f)| Cell { px: f.small.clone(), w: c.small.0, h: c.small.1, n, ms: f.ms, lines: [lines(start, CYAN), lines(to, YELLOW)].into_iter().flatten().collect() })
            .collect();
        sheet(&self.dir.join("strips").join(format!("{:02}-{name}.png", self.sheets)), &cells, back);
        // Close looks: frames a quarter, half and three quarters through, full size.
        let kept: Vec<(usize, &Seen)> = c.frames.iter().enumerate().filter(|(_, f)| f.full.is_some() && f.bbox.is_some()).collect();
        if kept.len() >= 3 {
            let picks = [kept.len() / 4, kept.len() / 2, kept.len() * 3 / 4];
            let cells: Vec<Cell> = picks
                .iter()
                .map(|&i| {
                    let (n, f) = kept[i];
                    let b = f.bbox.unwrap();
                    let (x, y) = ((b.left - c.origin.0).max(0) as u32, (b.top - c.origin.1).max(0) as u32);
                    let (w, h) = ((b.width() as u32).min(c.full.0 - x).min(900), (b.height() as u32).min(c.full.1 - y).min(700));
                    let px = strips::crop(f.full.as_ref().unwrap(), c.full.0, (x, y, w, h));
                    Cell { px, w, h, n, ms: f.ms, lines: Vec::new() }
                })
                .collect();
            // One height for the sheet: the tallest, the rest padded.
            let tall = cells.iter().map(|c| c.h).max().unwrap();
            let cells: Vec<Cell> = cells
                .into_iter()
                .map(|mut c| {
                    c.px.resize((c.w * tall * 4) as usize, 0);
                    c.h = tall;
                    c
                })
                .collect();
            sheet(&self.dir.join("strips").join(format!("{:02}-{name}-close-look.png", self.sheets)), &cells, back);
        }
    }

    /// A glide's sheet: the screen an eighth the size, the window where it
    /// was each frame (white), where it started (cyan), where it's meant to
    /// land (yellow), and anything else (grey).
    fn glide_sheet(&mut self, name: &str, screen: Rect, track: &[(f32, Rect)], start: Rect, to: Rect, others: &[Rect]) {
        self.sheets += 1;
        let k = 8.0;
        let (w, h) = ((screen.width() as f32 / k) as u32, (screen.height() as f32 / k) as u32);
        let at = |r: Rect| [(r.left - screen.left) as f32 / k, (r.top - screen.top) as f32 / k, (r.right - screen.left) as f32 / k, (r.bottom - screen.top) as f32 / k];
        let cells: Vec<Cell> = track
            .iter()
            .enumerate()
            .map(|(n, (ms, r))| {
                let mut px = vec![0u8; (w * h * 4) as usize];
                // The window, filled half see-through.
                let q = at(*r);
                for y in (q[1].max(0.0) as u32)..(q[3].min(h as f32) as u32) {
                    for x in (q[0].max(0.0) as u32)..(q[2].min(w as f32) as u32) {
                        let i = ((y * w + x) * 4) as usize;
                        px[i..i + 4].copy_from_slice(&[110, 110, 110, 128]);
                    }
                }
                let mut lines: Vec<([f32; 4], [u8; 3])> = others.iter().map(|o| (at(*o), GREY)).collect();
                lines.extend([(at(start), CYAN), (at(to), YELLOW), (q, WHITE)]);
                Cell { px, w, h, n, ms: *ms, lines }
            })
            .collect();
        sheet(&self.dir.join("strips").join(format!("{:02}-{name}.png", self.sheets)), &cells, strips::backdrop(false));
    }

    /// A line of numbers for an effect.
    fn row(&mut self, effect: &str, start: Option<Rect>, c: Option<&Captured>, to: Option<Rect>, note: &str) {
        let first = c.and_then(|c| c.frames.iter().find_map(|f| f.bbox.map(|b| (f.ms, b))));
        let last = c.and_then(|c| c.frames.iter().rev().find_map(|f| f.bbox.map(|b| (f.ms, b))));
        let show = |r: Option<Rect>| r.map_or("-".to_string(), fmt);
        let at = |f: Option<(f32, Rect)>| f.map_or("-".to_string(), |(ms, b)| format!("{} at {ms:.1} ms", fmt(b)));
        let start_err = match (first, start) {
            (Some((_, b)), Some(s)) => error(b, s),
            _ => "-".into(),
        };
        let end_err = match (last, to) {
            (Some((_, b)), Some(t)) => error(b, t),
            _ => "-".into(),
        };
        let frames = c.map_or(0, |c| c.frames.len());
        let _ = writeln!(self.geometry, "| {effect} | {} | {} | {} | {} | {start_err} | {end_err} | {frames} | {note} |", show(start), at(first), at(last), show(to));
    }
}

/// A made-up app in a process of its own (`look` light or dark) whose
/// client area is `w` x `h` at (`x`, `y`); only its process may fly.
fn app(look: &str, x: i32, y: i32, w: i32, h: i32) -> (Clean, HWND) {
    let at = format!("{x},{y},{w},{h}");
    let host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &at), ("NIGHTSKY_FLY_LOOK", look)]);
    let hwnd = target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the made-up app's window");
    ONLY_PROCESS.store(wm::process_of(hwnd.0 as isize), Ordering::Release);
    pump(400);
    (host, hwnd)
}

fn close_app(host: Clean, hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    if alive(hwnd) {
        // SAFETY: closes the check's own window; its process ends.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    assert_eq!(host.wait(), 0);
    pump(200);
}

/// Something done to a window that flies: its overlay captured from when
/// it's up until it goes, timed from the ask.
fn shoot(what: impl FnOnce()) -> (Captured, Instant) {
    let capture = Capture::ready();
    let asked = Instant::now();
    what();
    let (overlay, _) = until(400, overlay_now).expect("an overlay");
    capture.watch(overlay, asked);
    until(3000, || overlay_now().is_none().then_some(())).expect("the overlay goes");
    (capture.finish(), asked)
}

/// Back at once, with no flight, for the next shot.
fn back(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{SW_RESTORE, ShowWindow};
    // SAFETY: the check's own window.
    let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    until(1000, || (!iconic(hwnd)).then_some(())).expect("back");
    pump(400);
}

/// A dock mark, as the dock's real icon is at 125% (35 px, 11 px above the
/// screen's bottom): in the middle, or near the left or right end.
fn mark(screen: Rect, at: i32) -> Rect {
    let x = match at {
        0 => (screen.left + screen.right) / 2 - 17,
        a if a < 0 => screen.left + 40,
        _ => screen.right - 75,
    };
    Rect::new(x, screen.bottom - 46, x + 35, screen.bottom - 11)
}

/// What the docks were told since `asked`: lifted and hit, when.
/// The middle of the dock's bar as the real dock has it at 125% (a 16 DIP
/// square), for a window whose app has no icon there.
fn middle(screen: Rect) -> Rect {
    let (cx, cy) = ((screen.left + screen.right) / 2, screen.bottom - 31);
    Rect::new(cx - 10, cy - 10, cx + 10, cy + 10)
}

fn hits(heard: &std::sync::mpsc::Receiver<(DockShow, Instant)>, asked: Instant) -> String {
    let at: Vec<String> = heard
        .try_iter()
        .filter(|(_, at)| *at >= asked)
        .map(|(show, at)| {
            let ms = at.duration_since(asked).as_secs_f32() * 1000.0;
            match show {
                DockShow::Lift(..) => format!("dock lifted at {ms:.1} ms"),
                DockShow::Hit(..) => format!("icon hit at {ms:.1} ms"),
                _ => String::new(),
            }
        })
        .collect();
    if at.is_empty() { "no dock told".into() } else { at.join(", ") }
}

/// [Review] Every effect shot and measured, for review. Live: made-up apps
/// of the check's own minimize, come back, close and glide on the main
/// screen, and the last one is thrown along a recorded drag (no input).
#[test]
#[ignore = "live: windows of its own fly, close and are thrown (no input)"]
fn the_review_shoot() {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_MINIMIZE, SW_MAXIMIZE, ShowWindow, WM_SYSCOMMAND};
    let Some(dir) = std::env::var_os("NIGHTSKY_REVIEW_DIR").map(PathBuf::from) else { return };
    if !clean("island::fly::tests::review::the_review_shoot") {
        return;
    }
    std::fs::create_dir_all(dir.join("strips")).unwrap();
    // SAFETY: COM for this thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    aware();
    WINDHAWK_UNSEEN.store(true, Ordering::Release);
    let (screen_r, work) = screen();
    let (hit_tx, heard) = std::sync::mpsc::channel();
    let fly = Fly::start_with(settings(), Box::new(move |show| {
        let _ = hit_tx.send((show, Instant::now()));
    }));
    until(3000, || (fly.status_json()["ready"] == true).then_some(())).expect("the fly thread ready");
    let with = |minimize, close| Settings { minimize, close, ..settings() };
    let mut review = Review { dir: dir.clone(), geometry: String::new(), sheets: 0 };
    let refresh = {
        use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
        let mut info = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
        // SAFETY: fills a local.
        let _ = unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) };
        let rate = info.rateRefresh;
        let (n, d) = (rate.uiNumerator, rate.uiDenominator);
        n as f32 / d.max(1) as f32
    };
    let _ = writeln!(review.geometry, "# Window effects: geometry\n\nScreen {} (free area {}), DWM refreshing at {refresh:.0} Hz. Rects are (left, top, right, bottom) in screen pixels. \"First\" and \"last\" are what shows of the overlay (every pixel at least a tenth opaque) in the first and last frame window capture saw, timed from the ask; capture starts a frame or two after the overlay does. Errors are each edge (left, top, right, bottom) of what shows less where it should be.\n", fmt(screen_r), fmt(work));
    let _ = writeln!(review.geometry, "| Effect | Window at the start | First frame | Last frame | Meant to land on | Start error | End error | Frames | Notes |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
    let publish = |hwnd: HWND, at: Rect| {
        let id = hwnd.0 as isize;
        super::super::docks::publish(vec![(wm::screen_of(id).unwrap().0, super::super::docks::Placed { middle: middle(screen_r), icons: vec![super::super::docks::Icon { key: "review".into(), windows: vec![id], at }] })]);
    };
    let (x, y) = (work.left + 1040, work.top + 700);
    let light = strips::backdrop(false);

    // 1. The Genie into a mark in the middle, at the left end and the right end.
    let (host, hwnd) = app("light", x, y, 480, 320);
    let id = hwnd.0 as isize;
    for (name, at) in [("genie-minimize-middle", 0), ("genie-minimize-left-end", -1), ("genie-minimize-right-end", 1)] {
        let to = mark(screen_r, at);
        publish(hwnd, to);
        let start = wm::visible(id).unwrap();
        let (c, asked) = shoot(|| assert!(nightsky_win::window::minimize(id)));
        let hit = hits(&heard, asked);
        review.sheet(name, &c, Some(start), Some(to), light);
        review.row(name, Some(start), Some(&c), Some(to), &hit);
        back(hwnd);
    }

    // 3a. Back out of the mark, the Genie: the window shows under its last frame.
    let to = mark(screen_r, 0);
    publish(hwnd, to);
    let restored = wm::visible(id).unwrap();
    let _ = shoot(|| assert!(nightsky_win::window::minimize(id)));
    let _ = heard.try_iter().count();
    pump(300);
    let capture = Capture::ready();
    let asked = Instant::now();
    assert!(nightsky_win::focus::bring_forward(id));
    let (overlay, _) = until(400, overlay_now).expect("an overlay");
    capture.watch(overlay, asked);
    let (mut shown, mut gone) = (None, None);
    until(3000, || {
        let ms = asked.elapsed().as_secs_f32() * 1000.0;
        if shown.is_none() && !iconic(hwnd) {
            shown = Some(ms);
        }
        if gone.is_none() && overlay_now().is_none() {
            gone = Some(ms);
        }
        (shown.is_some() && gone.is_some()).then_some(())
    })
    .expect("back, and the overlay gone");
    let c = capture.finish();
    let real = wm::visible(id).unwrap();
    let note = format!("window restored to {}; it shows (no longer minimized) at {:.1} ms, the overlay goes at {:.1} ms: {}; last frame vs the real window {}", fmt(real), shown.unwrap(), gone.unwrap(), if shown < gone { "the window is up under the picture before it goes, no gap" } else { "GAP: the picture went first" }, c.frames.iter().rev().find_map(|f| f.bbox).map_or("-".into(), |b| error(b, real)));
    review.sheet("genie-restore", &c, Some(to), Some(restored), light);
    review.row("genie-restore", Some(to), Some(&c), Some(restored), &note);
    pump(300);

    // 5. Its icon moved while it was down: it comes out of where the icon is now.
    let moved = mark(screen_r, 1);
    let _ = shoot(|| assert!(nightsky_win::window::minimize(id)));
    let _ = heard.try_iter().count();
    publish(hwnd, moved);
    pump(300);
    let (c, asked) = shoot(|| assert!(nightsky_win::focus::bring_forward(id)));
    let told = hits(&heard, asked);
    let real = wm::visible(id).unwrap();
    let note = format!("went into the middle mark, the icon moved to the right end while it was down; {told}; last frame vs the real window {}", c.frames.iter().rev().find_map(|f| f.bbox).map_or("-".into(), |b| error(b, real)));
    review.sheet("genie-restore-icon-moved", &c, Some(moved), Some(real), light);
    review.row("genie-restore-icon-moved", Some(moved), Some(&c), Some(real), &note);
    pump(300);

    // Item 3. With Windows' window shadows on (they're off on this machine,
    // and not ours to turn on, so the flight is told they're on): the
    // shadow goes over the first quarter of the minimize, and comes on over
    // the last quarter of the restore. What shows here includes the shadow.
    super::super::flight::SHADOWS.store(2, Ordering::Relaxed);
    let to = mark(screen_r, 0);
    publish(hwnd, to);
    let start = wm::visible(id).unwrap();
    let (c, asked) = shoot(|| assert!(nightsky_win::window::minimize(id)));
    let _ = hits(&heard, asked);
    review.sheet("genie-minimize-shadow", &c, Some(start), Some(to), strips::backdrop(true));
    review.row("genie-minimize-shadow", Some(start), Some(&c), Some(to), "shadows forced on; the first frame's box takes in the shadow (most below), so its errors are the shadow's reach, not the picture's");
    pump(300);
    let (c, asked) = shoot(|| assert!(nightsky_win::focus::bring_forward(id)));
    let _ = hits(&heard, asked);
    let real = wm::visible(id).unwrap();
    review.sheet("genie-restore-shadow", &c, Some(to), Some(real), strips::backdrop(true));
    review.row("genie-restore-shadow", Some(to), Some(&c), Some(real), "shadows forced on; the last frame's box takes in the shadow, as above");
    super::super::flight::SHADOWS.store(0, Ordering::Relaxed);
    pump(300);

    // 3. Its app has no icon on the dock: Scale into the middle of the bar.
    let mid = middle(screen_r);
    super::super::docks::publish(vec![(wm::screen_of(id).unwrap().0, super::super::docks::Placed { middle: mid, icons: Vec::new() })]);
    let start = wm::visible(id).unwrap();
    let (c, asked) = shoot(|| assert!(nightsky_win::window::minimize(id)));
    let told = hits(&heard, asked);
    review.sheet("no-icon-into-dock-middle", &c, Some(start), Some(mid), light);
    review.row("no-icon-into-dock-middle (Scale)", Some(start), Some(&c), Some(mid), &format!("{told}; no hit: no icon"));
    let (c, _) = shoot(|| assert!(nightsky_win::focus::bring_forward(id)));
    let real = wm::visible(id).unwrap();
    review.sheet("no-icon-restore", &c, Some(mid), Some(real), light);
    review.row("no-icon-restore (Scale)", Some(mid), Some(&c), Some(real), &format!("last frame vs the real window {}", c.frames.iter().rev().find_map(|f| f.bbox).map_or("-".into(), |b| error(b, real))));
    pump(300);

    // Decision 2/4: a screen with no dock on (it keeps Windows' taskbar, or the dock is off): its bottom middle.
    super::super::docks::publish(Vec::new());
    let (_, _, work_of) = wm::screen_of(id).unwrap();
    let bottom = super::super::docks::no_icon(work_of, wm::scale_of(id));
    let start = wm::visible(id).unwrap();
    let (c, asked) = shoot(|| assert!(nightsky_win::window::minimize(id)));
    let told = hits(&heard, asked);
    review.sheet("no-dock-into-bottom-middle", &c, Some(start), Some(bottom), light);
    review.row("no-dock-into-bottom-middle (Scale)", Some(start), Some(&c), Some(bottom), &told);
    back(hwnd);
    publish(hwnd, to);

    // 4. The window's own minimize (its button sends this).
    let start = wm::visible(id).unwrap();
    // SAFETY: a message to the check's own window.
    let (c, asked) = shoot(|| unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) }.unwrap());
    let hit = hits(&heard, asked);
    review.sheet("own-minimize", &c, Some(start), Some(to), light);
    review.row("own-minimize (its button)", Some(start), Some(&c), Some(to), &hit);
    back(hwnd);

    // 2 and 3b. Scale, minimize and back.
    fly.update(with(nightsky_engine::MinimizeEffect::Scale, nightsky_engine::CloseEffect::Dissolve));
    pump(300);
    let start = wm::visible(id).unwrap();
    let (c, asked) = shoot(|| assert!(nightsky_win::window::minimize(id)));
    let hit = hits(&heard, asked);
    review.sheet("scale-minimize", &c, Some(start), Some(to), light);
    review.row("scale-minimize", Some(start), Some(&c), Some(to), &hit);
    pump(300);
    let (c, _) = shoot(|| assert!(nightsky_win::focus::bring_forward(id)));
    let real = wm::visible(id).unwrap();
    let note = format!("last frame vs the real window {}", c.frames.iter().rev().find_map(|f| f.bbox).map_or("-".into(), |b| error(b, real)));
    review.sheet("scale-restore", &c, Some(to), Some(real), light);
    review.row("scale-restore", Some(to), Some(&c), Some(real), &note);
    pump(300);

    // 5. The Dissolve, light and dark.
    fly.update(settings());
    pump(300);
    let start = wm::visible(id).unwrap();
    let (c, _) = shoot(|| assert!(nightsky_win::window::close(id)));
    review.sheet("dissolve-close-light", &c, Some(start), None, light);
    review.row("dissolve-close-light", Some(start), Some(&c), None, "dust drifts up and right, every speck gone at the end");
    close_app(host, hwnd);
    let (host, hwnd) = app("dark", x, y, 480, 320);
    let id = hwnd.0 as isize;
    let start = wm::visible(id).unwrap();
    let (c, _) = shoot(|| assert!(nightsky_win::window::close(id)));
    review.sheet("dissolve-close-dark", &c, Some(start), None, strips::backdrop(true));
    review.row("dissolve-close-dark", Some(start), Some(&c), None, "on a light desktop");
    close_app(host, hwnd);

    // 6. The Fade: it fades and shrinks 5% about its middle.
    fly.update(with(nightsky_engine::MinimizeEffect::Genie, nightsky_engine::CloseEffect::Fade));
    pump(300);
    let (host, hwnd) = app("light", x, y, 480, 320);
    let id = hwnd.0 as isize;
    let start = wm::visible(id).unwrap();
    let (c, _) = shoot(|| assert!(nightsky_win::window::close(id)));
    let (dx, dy) = ((start.width() as f32 * 0.025).round() as i32, (start.height() as f32 * 0.025).round() as i32);
    let small = Rect::new(start.left + dx, start.top + dy, start.right - dx, start.bottom - dy);
    review.sheet("fade-close", &c, Some(start), Some(small), light);
    review.row("fade-close", Some(start), Some(&c), Some(small), "meant to land: 95% about its middle, at no opacity (the last frame that shows is a little short of it)");
    close_app(host, hwnd);

    // 7. A maximized window: minimized into the middle mark, back, and closed.
    fly.update(settings());
    pump(300);
    let (host, hwnd) = app("light", x, y, 480, 320);
    let id = hwnd.0 as isize;
    // SAFETY: the check's own window.
    let _ = unsafe { ShowWindow(hwnd, SW_MAXIMIZE) };
    pump(500);
    let to = mark(screen_r, 0);
    publish(hwnd, to);
    let start = wm::visible(id).unwrap();
    let (c, asked) = shoot(|| assert!(nightsky_win::window::minimize(id)));
    let hit = hits(&heard, asked);
    review.sheet("maximized-genie-minimize", &c, Some(start), Some(to), light);
    review.row("maximized-genie-minimize", Some(start), Some(&c), Some(to), &hit);
    back(hwnd);
    let start = wm::visible(id).unwrap();
    let (c, _) = shoot(|| assert!(nightsky_win::window::close(id)));
    review.sheet("maximized-dissolve-close", &c, Some(start), None, light);
    review.row("maximized-dissolve-close", Some(start), Some(&c), None, "");
    close_app(host, hwnd);

    // 8. The arrange glide to the top left quarter.
    let (host, hwnd) = app("light", x, y, 480, 320);
    let id = hwnd.0 as isize;
    let start = wm::visible(id).unwrap();
    let want = Rect::new(work.left, work.top, work.left + (work.width() as f32 * 0.5).round() as i32, work.top + (work.height() as f32 * 0.5).round() as i32);
    assert!(nightsky_win::window::lay_out(id, 9), "Top left");
    let seen = track_seen(hwnd, 400);
    let landed = wm::visible(id).unwrap();
    review.glide_sheet("arrange-glide", screen_r, &seen, start, want, &[]);
    let moved = seen.iter().position(|(_, r)| *r != start).map_or(0.0, |i| seen[i].0);
    let still = seen.iter().position(|(_, r)| *r == landed).map_or(0.0, |i| seen[i].0);
    let _ = writeln!(review.geometry, "| arrange-glide | {} | first move at {moved:.1} ms | landed at {still:.1} ms: {} | {} | - | {} | {} | sampled 2 ms after each refresh; size set on the first frame |", fmt(start), fmt(landed), fmt(want), error(landed, want), seen.len());

    // Kept so far, whatever the throw does.
    std::fs::write(dir.join("geometry.md"), review.geometry.as_bytes()).unwrap();

    // 9. Thrown toward a window of the check's own: it slides on and snaps
    // beside it. No input and no foreground: the window is moved along a
    // recorded drag (30 px left every 8 ms, 300 px in all), and the fly
    // thread is told of its release with those places and times, as a
    // real drag's end tells it. A throw snaps where it comes to rest, so
    // the other window is put with its side 15 px from where this throw
    // rests (found by one throw first, with Alt held and nothing near).
    let neighbour = Own::quartered(work.left + 300, work.top + 760, 400, 300);
    pump(300);
    let n = wm::visible(neighbour.id()).unwrap();
    // Out of the way while the first throw finds its rest.
    put(neighbour.0, work.left + 40, work.bottom - n.height() - 40);
    pump(200);
    let throw = |alt: bool, sx: i32, sy: i32| -> (Rect, Vec<(f32, Rect)>, Rect, Vec<(f32, f32, f32)>) {
        put(hwnd, sx, sy);
        pump(200);
        let before = wm::visible(id).unwrap();
        let started = Instant::now();
        let mut samples = Vec::new();
        for k in 0..=10 {
            let due = Duration::from_secs_f32(k as f32 * 0.008);
            while started.elapsed() < due {
                std::hint::spin_loop();
            }
            put(hwnd, sx - 30 * k, sy);
            let outer = wm::outer(id).unwrap();
            samples.push((started.elapsed().as_secs_f32() * 1000.0, outer.left as f32, outer.top as f32));
        }
        fly.released(id, samples.clone(), alt);
        let seen = track_seen(hwnd, 800);
        (before, seen, wm::visible(id).unwrap(), samples)
    };
    let pace = |s: &[(f32, f32, f32)]| s.iter().map(|(ms, x, _)| format!("{ms:.0} ms {x:.0}")).collect::<Vec<_>>().join(", ");
    let (sx, sy) = (work.left + 1130, work.top + 760);
    let (_, _, rest, _) = throw(true, sx, sy);
    put(neighbour.0, rest.left + 15 - n.width(), sy);
    pump(300);
    let n = wm::visible(neighbour.id()).unwrap();
    let (before, seen, landed, samples) = throw(false, sx, sy);
    let want = Rect::new(n.right, landed.top, n.right + landed.width(), landed.bottom);
    review.glide_sheet("throw-snap", screen_r, &seen, before, want, &[n]);
    let speed = glide::release_speed(&samples);
    let _ = writeln!(review.geometry, "| throw-snap | {} (moved 300 px left in {:.0} ms: {}) | first frame {} | landed {} | {} (beside the other window) | - | {} | {} | let go at {:.0} px/s, no Alt: thrown on, snapped beside a window of the check's own |", fmt(before), samples.last().map_or(0.0, |s| s.0), pace(&samples), seen.first().map_or("-".into(), |f| fmt(f.1)), fmt(landed), fmt(want), error(landed, want), seen.len(), speed.0.hypot(speed.1));
    // 10. The same throw with Alt held: no snap. It slides on to where the
    // throw alone takes it (no other windows, no reach).
    let (before, seen, landed, samples) = throw(true, sx, sy);
    let speed = glide::release_speed(&samples);
    let scale = wm::scale_of(id);
    let at_let_go = before.moved(-300, 0);
    let want = glide::landing(at_let_go, speed, scale, glide::Feel::default(), &[], &[], work, 0).map_or(at_let_go, |(r, _)| r);
    review.glide_sheet("throw-alt-no-snap", screen_r, &seen, before, want, &[n]);
    let _ = writeln!(review.geometry, "| throw-alt-no-snap | {} (the same drag) | first frame {} | landed {} | {} (where the throw alone goes; beside the other window, 15 px off, would be left {}) | - | {} | {} | let go at {:.0} px/s with Alt held: thrown on, not snapped |", fmt(before), seen.first().map_or("-".into(), |f| fmt(f.1)), fmt(landed), fmt(want), n.right, error(landed, want), seen.len(), speed.0.hypot(speed.1));
    assert_ne!(landed.left, n.right, "with Alt held, it doesn't snap");
    drop(neighbour);
    close_app(host, hwnd);

    let _ = writeln!(review.geometry, "\nCyan outlines on the sheets: where it starts. Yellow: where it's meant to land.");
    std::fs::write(dir.join("geometry.md"), review.geometry.as_bytes()).unwrap();
    println!("{}", review.geometry);
}

/// Where what you see of the window is, every refresh for `ms` (2 ms after
/// each, as `track` samples).
fn track_seen(hwnd: HWND, ms: u64) -> Vec<(f32, Rect)> {
    let id = hwnd.0 as isize;
    track(hwnd, ms).into_iter().map(|(t, outer)| {
        let (seen, now) = (wm::visible(id).unwrap_or(outer), wm::outer(id).unwrap_or(outer));
        // Shifted by the border it has now.
        (t, Rect::new(outer.left + (seen.left - now.left), outer.top + (seen.top - now.top), outer.right - (now.right - seen.right), outer.bottom - (now.bottom - seen.bottom)))
    }).collect()
}

/// The real dock, drawn off screen at 2560 x 1600 and 125% in real time, slid
/// away under a maximized window: a 360 ms flight lifts it, the window lands
/// (the hit) at 360 ms, and it goes after its linger. Every second frame at 120
/// Hz; the icon's top measured each frame.
#[test]
#[ignore = "writes the review's strips"]
fn the_dock_rises_for_a_flight() {
    use super::super::super::dock::{Cover, Dock, DockItem, HEAD};
    use super::super::super::gfx::Offscreen;
    use std::sync::Arc;
    let Some(dir) = std::env::var_os("NIGHTSKY_REVIEW_DIR").map(PathBuf::from) else { return };
    // SAFETY: COM for this thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    std::fs::create_dir_all(dir.join("strips")).unwrap();
    let scale = 1.25f32;
    let (pw, ph) = (2560u32, ((HEAD + 72.0) * scale) as u32);
    let item = |key: &str| DockItem { key: key.into(), name: key.into(), icon: key.into(), windows: vec![(1, "A window".into())], active: false, pinned: true, flashing: false, progress: None, elsewhere: false };
    let t = Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
    let mut off = Offscreen::new(pw, ph, scale).unwrap();
    off.set_theme(t.clone());
    let mut dock = Dock::new();
    dock.apply(DockShow::Items(vec![item("a"), item("b"), item("c")]));
    dock.apply(DockShow::Hidden(Cover::Maximized));
    for _ in 0..240 {
        dock.step(1.0 / 120.0);
    }
    let colour = |key: &str| -> Option<[u8; 3]> {
        match key {
            "a" => Some([200, 120, 40]),
            "b" => Some([0, 200, 0]),
            "c" => Some([40, 80, 220]),
            _ => None,
        }
    };
    let crop = (1040u32, 0u32, 480u32, ph);
    let rest = 1555 - (1600 - ph as i32);
    let mut cells = Vec::new();
    let mut tops = Vec::new();
    let mut bars = Vec::new();
    let start = Instant::now();
    dock.apply(DockShow::Lift(0, Duration::from_millis(360)));
    let (mut hit, mut last, mut n) = (false, start, 0usize);
    while start.elapsed() < Duration::from_millis(1300) {
        let now = Instant::now();
        dock.step(now.duration_since(last).as_secs_f32());
        last = now;
        let ms = start.elapsed().as_secs_f32() * 1000.0;
        if !hit && ms >= 360.0 {
            dock.apply(DockShow::Hit("b".into(), 0));
            hit = true;
        }
        let px = off
            .render(|g| {
                dock.draw(g, &mut |g, key| {
                    let bgr = colour(key)?;
                    let px: Vec<u8> = (0..48 * 48).flat_map(|_| [bgr[0], bgr[1], bgr[2], 255]).collect();
                    g.bitmap(&px, 48, 48).map(|b| (b, 48, 48, 1.0))
                })
            })
            .unwrap();
        // The middle icon's top: its first row with its green.
        let top = (0..ph).find(|&y| (1150..1210).any(|x| {
            let at = ((y * pw + x) * 4) as usize;
            px[at] < 60 && px[at + 1] > 150 && px[at + 2] < 60
        }));
        // Anything of the bar at all.
        let bar = px.chunks_exact(4).any(|p| p[3] > 26);
        tops.push((ms, top));
        bars.push((ms, bar));
        if n % 2 == 0 {
            let mut lines = vec![([0.0, rest as f32, crop.2 as f32, rest as f32 + 1.0], YELLOW)];
            if hit {
                lines.push(([0.0, 0.0, 4.0, 4.0], WHITE));
            }
            cells.push(Cell { px: strips::crop(&px, pw, crop), w: crop.2, h: crop.3, n, ms, lines });
        }
        n += 1;
        let next = start + Duration::from_secs_f32(n as f32 / 120.0);
        while Instant::now() < next {
            std::hint::spin_loop();
        }
    }
    sheet(&dir.join("strips").join("00-dock-rises-for-a-flight.png"), &cells, [30, 30, 30]);
    let first_up = tops.iter().find(|(_, t)| t.is_some()).map(|(ms, _)| *ms);
    let bar_up = bars.iter().find(|(_, b)| *b).map(|(ms, _)| *ms);
    let at_rest = tops.iter().find(|(_, t)| *t == Some(rest as u32)).map(|(ms, _)| *ms);
    // Past the hit's press (sunk 2 DIPs and back): going down.
    let sunk = (2.0 * scale).ceil() as u32 + 1;
    let leaves = tops.iter().skip_while(|(ms, _)| *ms < 360.0).find(|(_, t)| t.is_none_or(|t| t > rest as u32 + sunk)).map(|(ms, _)| *ms);
    let pressed = tops.iter().skip_while(|(ms, _)| *ms < 360.0).find(|(_, t)| t.is_some_and(|t| t > rest as u32)).map(|(ms, _)| *ms);
    let gone = tops.iter().skip_while(|(ms, _)| *ms < 360.0).find(|(_, t)| t.is_none()).map(|(ms, _)| *ms);
    let text = format!(
        "
## The dock slid away, rising for a flight (decision 2)

The real dock drawn off screen (2560 x 1600 at 125%), slid away under a maximized window, told `Lift` at 0 ms for a 360 ms flight and `Hit` at 360 ms, stepped and drawn in real time at 120 Hz (sheet `00-dock-rises-for-a-flight.png`, every second frame; the yellow line is the icon's top at rest, y {rest} in the dock window). The bar: first in view at {bar_up:?} ms (the first frame drawn after the lift). The middle icon's top: first in view at {first_up:?} ms, at rest from {at_rest:?} ms, so it's in place before the picture lands at 360 ms; the icon sinks for the hit at {pressed:?} ms; the dock starts down at {leaves:?} ms (the hit plus the {} ms linger) and is out of view at {gone:?} ms.
",
        600
    );
    println!("{text}");
    let path = dir.join("geometry.md");
    let mut all = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some(at) = all.find("
## The dock slid away") {
        all.truncate(at);
    }
    all.push_str(&text);
    std::fs::write(&path, all).unwrap();
    assert!(at_rest.is_some_and(|ms| ms < 360.0), "in place before the landing");
    assert!(bar_up.is_some_and(|ms| ms < 10.0), "moving from its first frame");
    assert!(leaves.is_some_and(|ms| ms > 900.0), "it lingers after the hit");
    assert!(gone.is_some(), "and goes");
}

/// [Review, item 3] DWM's own window shadow, measured: a made-up app of the
/// check's own over an orange stage of its own, both topmost. A grid of
/// WindowFromPoint first confirms every point of the region around the app
/// is one of the two (else nothing is captured); then only that region is
/// read. The shadow's opacity, outward from each edge, is how much it
/// darkens the stage.
#[test]
#[ignore = "live: reads the screen in a region only the check's own windows cover"]
fn dwm_shadow_measured() {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject};
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
    let Some(dir) = std::env::var_os("NIGHTSKY_REVIEW_DIR").map(PathBuf::from) else { return };
    if !clean("island::fly::tests::review::dwm_shadow_measured") {
        return;
    }
    // SAFETY: COM for this thread, for writing the picture.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    aware();
    let (_, work) = screen();
    let reach = 96;
    // The first of a few places where nothing but the check's own windows is
    // anywhere in the region: a stage of its own, and over it a made-up app
    // that makes itself topmost.
    let mut placed = None;
    for (x, y) in [(1040, 600), (300, 300), (1700, 300), (300, 900), (1700, 900), (1040, 200)] {
        let (x, y) = (work.left + x, work.top + y);
        let stage = Own::stage(Rect::new(x - 340, y - 250, x + 820, y + 650));
        pump(200);
        let at = format!("{x},{y},480,320");
        let host = Clean::run("island::fly::tests::target_window", &[("NIGHTSKY_FLY_TARGET", &at), ("NIGHTSKY_FLY_LOOK", "light"), ("NIGHTSKY_FLY_TOPMOST", "1")]);
        let hwnd = target("NightSky-fly-check", "Project Night Sky fly target", 5000).expect("the made-up app's window");
        pump(500);
        let seen = wm::visible(hwnd.0 as isize).unwrap();
        let region = Rect::new(seen.left - reach, seen.top - reach, seen.right + reach, seen.bottom + reach);
        let mut ours = true;
        'grid: for gy in (region.top..region.bottom).step_by(4) {
            for gx in (region.left..region.right).step_by(4) {
                // SAFETY: plain queries.
                let under = unsafe { GetAncestor(WindowFromPoint(POINT { x: gx, y: gy }), GA_ROOT) };
                if under != stage.0 && under != hwnd {
                    ours = false;
                    break 'grid;
                }
            }
        }
        if ours {
            placed = Some((stage, host, hwnd));
            break;
        }
        close_app(host, hwnd);
    }
    let Some((stage, host, hwnd)) = placed else {
        std::fs::write(dir.join("dwm-shadow.md"), "# DWM's window shadow\n\nUNPROVEN: no place on the screen was free of other windows, so nothing was read.\n").unwrap();
        return;
    };
    let id = hwnd.0 as isize;
    let mut on = windows::core::BOOL(0);
    // SAFETY: a plain query of the "Show shadows under windows" setting into a BOOL of our own.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(windows::Win32::UI::WindowsAndMessaging::SPI_GETDROPSHADOW, 0, Some((&mut on as *mut windows::core::BOOL).cast()), Default::default()) };
    let mut out = format!("# DWM's window shadow, measured\n\nShow shadows under windows (SPI_GETDROPSHADOW): {}.\n\n", on.as_bool());
    for active in [false, true] {
        if active {
            nightsky_win::focus::bring_forward_now(id);
            if until(1500, || (front() == hwnd).then_some(())).is_none() {
                let _ = writeln!(out, "## Active\n\nUNPROVEN: Windows kept another window in front, so the active shadow wasn't measured.\n");
                continue;
            }
        }
        pump(1500);
        let seen = wm::visible(id).unwrap();
        let region = Rect::new(seen.left - reach, seen.top - reach, seen.right + reach, seen.bottom + reach);
        // Every 4 px: the stage or the app, nothing else.
        let ours = [stage.0, hwnd];
        for y in (region.top..region.bottom).step_by(4) {
            for x in (region.left..region.right).step_by(4) {
                // SAFETY: plain queries.
                let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
                if !ours.contains(&under) {
                    let mut class = [0u16; 64];
                    // SAFETY: plain queries of the window's class and process.
                    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(under, &mut class) };
                    let mine = wm::process_of(under.0 as isize) == std::process::id();
                    panic!("({x}, {y}) is another window's ({}, this process: {mine}): nothing was read", String::from_utf16_lossy(&class[..n as usize]));
                }
            }
        }
        let (w, h) = (region.width(), region.height());
        let read = || {
            let mut px = vec![0u8; (w * h * 4) as usize];
            // SAFETY: a screen read of the checked region into a bitmap of our own, all released.
            unsafe {
                let screen = GetDC(None);
                let dc = CreateCompatibleDC(Some(screen));
                let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
                let mut bits = std::ptr::null_mut();
                let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                let old = SelectObject(dc, bmp.into());
                BitBlt(dc, 0, 0, w, h, Some(screen), region.left, region.top, SRCCOPY | CAPTUREBLT).unwrap();
                std::ptr::copy_nonoverlapping(bits as *const u8, px.as_mut_ptr(), px.len());
                SelectObject(dc, old);
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(dc);
                ReleaseDC(None, screen);
            }
            for p in px.chunks_exact_mut(4) {
                p[3] = 255;
            }
            px
        };
        // Read until the app itself is in the picture (the screen can lag
        // a window just put in front).
        let at = |px: &[u8], x: i32, y: i32| { let i = ((y * w + x) * 4) as usize; (px[i + 2], px[i + 1], px[i]) };
        let Some((px, _)) = until(3000, || { let px = read(); (at(&px, w / 2, h / 2) != at(&px, 2, 2)).then_some(px) }) else {
            let _ = writeln!(out, "## {}

UNPROVEN: the app never showed in the screen's picture.
", if active { "Active" } else { "Inactive" });
            continue;
        };
        let name = if active { "dwm-shadow-active.png" } else { "dwm-shadow-inactive.png" };
        nightsky_win::image::save_png(&dir.join("strips").join(name), &px, w as u32, h as u32).unwrap();
        // The stage's own red, far from the window.
        let red = |x: i32, y: i32| f32::from(px[((y * w + x) * 4 + 2) as usize]);
        let back = red(2, 2).max(red(w - 3, h - 3));
        let alpha = |x: i32, y: i32| (1.0 - red(x, y) / back).max(0.0);
        let (cx, cy) = (w / 2, h / 2);
        let profile = |f: &dyn Fn(i32) -> (i32, i32)| -> Vec<f32> { (1..=reach).map(|d| { let (x, y) = f(d); alpha(x, y) }).collect() };
        let right = profile(&|d| (reach + seen.width() - 1 + d, cy));
        let left = profile(&|d| (reach - d, cy));
        let top = profile(&|d| (cx, reach - d));
        let bottom = profile(&|d| (cx, reach + seen.height() - 1 + d));
        let corner = profile(&|d| (reach + seen.width() - 1 + d * 7 / 10, reach + seen.height() - 1 + d * 7 / 10));
        let show = |v: &[f32]| v.iter().map(|a| format!("{a:.3}")).collect::<Vec<_>>().join(" ");
        let _ = writeln!(out, "## {}\n\nWindow {} at {}% (scale {}), stage red {back}. Opacity of the shadow at 1, 2, ... {reach} px out:\n", if active { "Active" } else { "Inactive" }, fmt(seen), (wm::scale_of(id) * 100.0).round(), wm::scale_of(id));
        for (side, v) in [("right", &right), ("left", &left), ("top", &top), ("bottom", &bottom), ("corner (diagonal, per 0.7 px each way)", &corner)] {
            let _ = writeln!(out, "- {side}: {}\n", show(v));
        }
    }
    std::fs::write(dir.join("dwm-shadow.md"), &out).unwrap();
    println!("{out}");
    close_app(host, hwnd);
    drop(stage);
}
