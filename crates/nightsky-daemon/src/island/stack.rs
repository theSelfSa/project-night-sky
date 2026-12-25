//! Alt+Tab as a stack of live windows, in real perspective. Windows hands us
//! each window's picture through its capture API; we tilt it, and the armour
//! round it, with the graphics card, which only wakes while the stack is up. A
//! theme picks the style: the Magazine, a rack in the manner of Flip 3D; the
//! Bulkhead, hangar bays rising behind each other; the Drum, windows round you
//! that the dial turns; the Ink Stack, a pile of manga pages; or a film-inspired
//! style with its own moving backdrop, the Reactor, Rider, Dive or Sortie. It's
//! a compact unit over the blurred screen, not a takeover of it.
//!
//! The framed styles, Cascade, Riffle, Fan and Tunnel, are the windows themselves
//! at their true shape, each in a fine frame of the theme's armour with a soft
//! shadow, and a quiet title below. Flip 3D is one of them too: Windows Vista's
//! own stack, the windows turned on their sides one behind the other, up and
//! away, the front one dropping out and going round to the back.
//!
//! Flip 3D's weakness was the front window hiding the others, so every style
//! keeps each window's name in view: on its spine, its tab or a rack list.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use nightsky_theme::{SwitchStyle, Theme};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
use windows::Win32::Graphics::Dwm::{DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::Interface;

use super::Art;
use super::form;
use super::fx;
use super::gfx::{Bitmaps, Gfx, Mat, rect};
use super::kit::{BLACK, brackets, by_turns, clamp01, fingerprint, fitted, lit_part, lock_tab, size, slanted, tab_lamp};
use super::mass::Class;
use super::motion;
use super::spring::Spring;
use super::switcher::{ABOVE_US, DIM, SwitchHit, SwitchItem, SwitchLook, SwitchShow, X_IN, draw_x, hit_of};
use nightsky_engine::SwitchBackground;

/// The design's own size: everything scales from it.
const DESIGN_W: f32 = 1440.0;
const DESIGN_H: f32 = 900.0;
/// How much of the design's size it takes: the screen stays yours.
const COMPACT: f32 = 0.6;
/// Where its middle sits, down the screen.
const MIDDLE: f32 = 0.45;
const CARD: (f32, f32) = (720.0, 450.0);
/// Room round a card's armour for brackets and the LOCK ON tab.
const MARGIN: f32 = 44.0;
/// The caption plate under the stack, in DIPs.
const CAPTION: (f32, f32) = (560.0, 35.0);
/// Windows captured at once, nearest the chosen one first.
const CAPTURED: usize = 9;
/// Pictures a capture keeps of its window: the one on screen and the next.
const CAPTURE_BUFFERS: u64 = 2;
/// What captures may hold on the graphics card between them. Nine large windows
/// would take over 250 MB; past this a card shows its armour and icon instead.
const CAPTURE_BYTES: u64 = 160 * 1024 * 1024;
/// Cards shown behind the chosen one; past that they've faded away.
const SHOWN: f32 = 5.0;
/// A card's cut corners. Never more than the picture's inset at a corner, so a
/// window's picture can't poke out past its armour.
const CUT: f32 = 16.0;

/// How many of these window sizes, in pixels, can be captured at once, going from
/// the first. The first always can: it's the chosen one.
fn within_budget(sizes: impl Iterator<Item = (i32, i32)>) -> usize {
    let mut spent = 0;
    sizes
        .take(CAPTURED)
        .enumerate()
        .take_while(|(i, (w, h))| {
            spent += u64::from(w.unsigned_abs()) * u64::from(h.unsigned_abs()) * 4 * CAPTURE_BUFFERS;
            *i == 0 || spent <= CAPTURE_BYTES
        })
        .count()
}

/// Asks Windows not to draw its yellow border round captures, once.
pub(super) fn ask_for_no_border() {
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        let _ = std::thread::Builder::new().name("nightsky-capture".into()).spawn(|| {
            use windows::Graphics::Capture::{GraphicsCaptureAccess, GraphicsCaptureAccessKind};
            let _ = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless).and_then(|a| a.join());
        });
    });
}

/// Just the windows, with no armour round them.
fn bare(style: SwitchStyle) -> bool {
    matches!(style, SwitchStyle::Cascade | SwitchStyle::Riffle | SwitchStyle::Fan | SwitchStyle::Tunnel | SwitchStyle::Flip)
}

/// A framed window's edge of armour, in design units.
const FRAME: f32 = 4.0;
/// Room round a framed window for its brackets and LOCK ON tab, in DIPs.
const FRAME_ROOM: f32 = 30.0;

/// The design's scale on a `vw` by `vh` screen. Bare windows take more of it:
/// with no armour they're all there is to see.
fn unit(style: SwitchStyle, vw: f32, vh: f32) -> f32 {
    (vw / DESIGN_W).min(vh / DESIGN_H) * if bare(style) { 0.82 } else { COMPACT }
}

/// Cards shown behind the chosen one in `style`.
fn shown(style: SwitchStyle) -> f32 {
    if bare(style) { 7.0 } else { SHOWN }
}

/// Where a card sits, as in CSS: y down, z toward you.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    x: f32,
    y: f32,
    z: f32,
    rx: f32,
    ry: f32,
    rz: f32,
    /// Out along its own axis before it turns: a drum's radius.
    arm: f32,
}

impl Pose {
    fn mix(self, b: Pose, t: f32) -> Pose {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Pose { x: m(self.x, b.x), y: m(self.y, b.y), z: m(self.z, b.z), rx: m(self.rx, b.rx), ry: m(self.ry, b.ry), rz: m(self.rz, b.rz), arm: m(self.arm, b.arm) }
    }
}

/// How a style sees its stage.
struct Lens {
    perspective: f32,
    origin: (f32, f32),
    stage: (f32, f32, f32),
}

fn lens(style: SwitchStyle) -> Lens {
    match style {
        SwitchStyle::Bulkhead => Lens { perspective: 1300.0, origin: (0.5, 0.62), stage: (0.0, 0.0, 0.0) },
        SwitchStyle::Drum => Lens { perspective: 1050.0, origin: (0.5, 0.48), stage: (0.0, 0.0, 700.0) },
        SwitchStyle::Ink => Lens { perspective: 5200.0, origin: (0.5, 0.5), stage: (70.0, 0.0, 0.0) },
        SwitchStyle::Reactor => Lens { perspective: 1500.0, origin: (0.5, 0.5), stage: (0.0, 0.0, 1400.0) },
        SwitchStyle::Rider => Lens { perspective: 1400.0, origin: (0.5, 0.5), stage: (-60.0, 0.0, 0.0) },
        SwitchStyle::Dive => Lens { perspective: 1100.0, origin: (0.5, 0.5), stage: (0.0, 0.0, 0.0) },
        SwitchStyle::Sortie => Lens { perspective: 1300.0, origin: (0.5, 0.6), stage: (0.0, 0.0, 0.0) },
        SwitchStyle::Cascade => Lens { perspective: 1500.0, origin: (0.5, 0.5), stage: (170.0, 30.0, 0.0) },
        SwitchStyle::Riffle => Lens { perspective: 1500.0, origin: (0.5, 0.5), stage: (-170.0, 30.0, 0.0) },
        SwitchStyle::Fan => Lens { perspective: 2200.0, origin: (0.5, 0.6), stage: (90.0, -30.0, 0.0) },
        SwitchStyle::Tunnel => Lens { perspective: 1200.0, origin: (0.5, 0.2), stage: (0.0, 70.0, 0.0) },
        SwitchStyle::Flip => Lens { perspective: 1400.0, origin: (0.42, 0.5), stage: (-150.0, 60.0, 0.0) },
        _ => Lens { perspective: 1500.0, origin: (0.4, 0.42), stage: (-90.0, 0.0, 0.0) },
    }
}

/// A card's pose `off` places behind the chosen one.
fn pose(style: SwitchStyle, off: f32, signed: f32) -> Pose {
    let d = Pose::default();
    match style {
        SwitchStyle::Bulkhead if off < 0.5 => Pose { y: 40.0, z: 200.0, ..d },
        SwitchStyle::Bulkhead => Pose { y: 22.0 - off * 76.0, z: -off * 250.0, rx: 9.0, ..d },
        SwitchStyle::Drum => Pose { ry: signed * 30.0, arm: -900.0, ..d },
        SwitchStyle::Ink if off < 0.5 => Pose { x: -250.0, y: 16.0, z: 300.0, rz: -2.0, ry: 9.0, ..d },
        SwitchStyle::Ink => Pose { x: 150.0 + off * 54.0, y: 40.0 - off * 44.0, z: -off * 16.0, rx: 54.0, rz: -34.0, ..d },
        SwitchStyle::Reactor => Pose { ry: signed * 12.5, arm: -1500.0, ..d },
        SwitchStyle::Rider if off < 0.5 => Pose { x: -130.0, y: 26.0, z: 130.0, rz: -5.0, ry: 14.0, ..d },
        SwitchStyle::Rider => Pose { x: 120.0 + off * 170.0, y: 30.0 - off * 26.0, z: -off * 150.0, rz: -5.0, ry: 30.0, ..d },
        SwitchStyle::Dive if off < 0.5 => Pose { z: 220.0, ..d },
        SwitchStyle::Dive => Pose { x: if (off as i32) % 2 == 0 { off * 110.0 } else { -off * 110.0 }, y: -off * 26.0, z: -off * 420.0, ..d },
        SwitchStyle::Sortie if off < 0.5 => Pose { y: 34.0, z: 190.0, ..d },
        SwitchStyle::Sortie => Pose { y: 16.0 - off * 66.0, z: -off * 240.0, rx: 7.0, ..d },
        SwitchStyle::Cascade => Pose { x: -off * 118.0, y: -off * 18.0, z: -off * 170.0, ry: 26.0, ..d },
        SwitchStyle::Riffle => Pose { x: off * 118.0, y: -off * 18.0, z: -off * 170.0, ry: -26.0, ..d },
        SwitchStyle::Fan => {
            // Round a point under the hand, so the bottoms stay together.
            let turn = (off * 7.0).to_radians();
            Pose { x: -430.0 * turn.sin(), y: 430.0 * (1.0 - turn.cos()), z: -off * 50.0, rz: -off * 7.0, ry: 10.0, ..d }
        }
        SwitchStyle::Tunnel => Pose { y: -off * 58.0, z: -off * 250.0, ..d },
        // Turned on their sides, each further up, right and back.
        SwitchStyle::Flip => Pose { x: off * 190.0, y: -off * 58.0, z: -off * 240.0, ry: -34.0, rx: 4.0, ..d },
        _ if off < 0.5 => Pose { x: -70.0, y: 44.0, z: 180.0, ry: 24.0, ..d },
        _ => Pose { x: 40.0 + off * 128.0, y: 20.0 - off * 40.0, z: -off * 300.0, ry: 36.0, ..d },
    }
}

/// Where the card leaving the front goes, on its way round to the back.
fn exit(style: SwitchStyle) -> Pose {
    let front = pose(style, 0.0, 0.0);
    match style {
        SwitchStyle::Bulkhead | SwitchStyle::Sortie => Pose { y: front.y + 170.0, ..front },
        SwitchStyle::Dive => Pose { z: front.z + 150.0, ..front },
        SwitchStyle::Cascade => Pose { x: front.x + 250.0, z: front.z + 90.0, ..front },
        SwitchStyle::Riffle => Pose { y: front.y - 150.0, z: front.z + 110.0, rx: 10.0, ..front },
        SwitchStyle::Fan => Pose { x: front.x + 240.0, y: front.y + 60.0, rz: 16.0, ..front },
        SwitchStyle::Tunnel => Pose { z: front.z + 300.0, ..front },
        // As Vista's did: it drops forward and out of the bottom.
        SwitchStyle::Flip => Pose { y: front.y + 120.0, z: front.z + 80.0, rx: -10.0, ..front },
        SwitchStyle::Rider => Pose { x: front.x - 240.0, y: front.y + 40.0, ..front },
        _ => Pose { x: front.x - 260.0, z: front.z + 30.0, ..front },
    }
}

/// How far from the middle a round style's cards still show.
fn reach(style: SwitchStyle) -> f32 {
    if style == SwitchStyle::Drum { 1.4 } else { 2.2 }
}

/// A card this moment: where it is, how solid, and what's drawn over what.
#[derive(Clone, Copy, Debug)]
struct Seat {
    pose: Pose,
    alpha: f32,
    /// Further back is drawn first.
    depth: f32,
    /// 1 when it's the chosen one.
    near: f32,
}

/// The card `off` places behind the chosen one, of `n`.
///
/// Stepping on, the front card has to get from the front of the stack to the
/// back. It stays on top and slides off the front, then comes up from behind, so
/// no card ever passes through another.
fn seat(style: SwitchStyle, off: f32, n: usize) -> Seat {
    let all = n as f32;
    if matches!(style, SwitchStyle::Drum | SwitchStyle::Reactor) {
        // Two windows just swap; with more, the far side of the ring is hidden.
        let (side, seam) = match n {
            0..=2 => (off.min(all - off), 1.0),
            _ => {
                let signed = if off <= all / 2.0 { off } else { off - all };
                (signed, clamp01((all / 2.0 - signed.abs()) * 3.0))
            }
        };
        let s = side.abs();
        return Seat { pose: pose(style, s, side), alpha: seam * clamp01((reach(style) - s) / 0.4), depth: s, near: clamp01(1.0 - s) };
    }
    let front = pose(style, 0.0, 0.0);
    if n <= 1 {
        return Seat { pose: front, alpha: 1.0, depth: 0.0, near: 1.0 };
    }
    let from = off.floor();
    if off < all - 1.0 {
        let pose = pose(style, from, from).mix(pose(style, from + 1.0, from + 1.0), off - from);
        return Seat { pose, alpha: clamp01(shown(style) + 1.0 - off), depth: off, near: clamp01(1.0 - off) };
    }
    let round = off - (all - 1.0);
    let smooth = |e: f32| e * e * (3.0 - 2.0 * e);
    if round >= 0.5 {
        let e = smooth((1.0 - round) * 2.0);
        Seat { pose: front.mix(exit(style), e), alpha: 1.0 - e, depth: -1.0, near: 1.0 - e }
    } else {
        let e = smooth(round * 2.0);
        let last = pose(style, all - 1.0, all - 1.0);
        let beyond = pose(style, all, all);
        Seat { pose: last.mix(beyond, e), alpha: (1.0 - e) * clamp01(shown(style) + 1.0 - (all - 1.0)), depth: all, near: 0.0 }
    }
}

/// From a card's own corner to the screen, in DIPs.
fn matrix(style: SwitchStyle, p: Pose, u: f32, vw: f32, vh: f32) -> Mat {
    let l = lens(style);
    let (cw, ch) = (CARD.0 * u, CARD.1 * u);
    let centre = (vw / 2.0, vh * MIDDLE);
    let (ox, oy) = (centre.0 + (l.origin.0 - 0.5) * DESIGN_W * u, centre.1 + (l.origin.1 - 0.5) * DESIGN_H * u);
    Mat::translation(-cw / 2.0, -ch / 2.0, 0.0)
        .then(Mat::translation(0.0, 0.0, p.arm * u))
        .then(Mat::rotation_y(p.ry))
        .then(Mat::rotation_z(p.rz))
        .then(Mat::rotation_x(p.rx))
        .then(Mat::translation(p.x * u, p.y * u, p.z * u))
        .then(Mat::translation(l.stage.0 * u, l.stage.1 * u, l.stage.2 * u))
        .then(Mat::translation(centre.0 - ox, centre.1 - oy, 0.0))
        .then(Mat::perspective(l.perspective * u))
        .then(Mat::translation(ox, oy, 0.0))
}

/// From a card's own corner to where its window really is, `at` on the screen
/// whose top left is `origin`, both in pixels. Screens needn't start at (0, 0).
fn flat(at: (i32, i32, i32, i32), origin: (i32, i32), scale: f32, u: f32) -> Mat {
    let (left, top) = ((at.0 - origin.0) as f32 / scale, (at.1 - origin.1) as f32 / scale);
    Mat::scale(((at.2 - at.0) as f32 / scale) / (CARD.0 * u), ((at.3 - at.1) as f32 / scale) / (CARD.1 * u)).then(Mat::translation(left, top, 0.0))
}

/// Where the card's window picture goes inside it, in card DIPs.
fn well(style: SwitchStyle, u: f32) -> D2D_RECT_F {
    let (l, t, r, b) = match style {
        s if bare(s) => (0.0, 0.0, 0.0, 0.0),
        SwitchStyle::Bulkhead | SwitchStyle::Sortie => (8.0, 42.0, 8.0, 8.0),
        SwitchStyle::Drum | SwitchStyle::Reactor | SwitchStyle::Dive => (8.0, 8.0, 8.0, 38.0),
        SwitchStyle::Ink => (40.0, 8.0, 8.0, 8.0),
        _ => (8.0, 8.0, 50.0, 8.0),
    };
    rect(l * u, t * u, (CARD.0 - l - r) * u, (CARD.1 - t - b) * u)
}

/// A minimised window can't be captured, but Windows keeps its last picture for
/// taskbar previews. That goes on a window of our own, off every screen, and
/// the stand-in is captured instead.
struct StandIn {
    hwnd: HWND,
    thumb: isize,
}

/// The widest a stand-in gets: a card never needs more.
const STAND_IN_W: f32 = 1280.0;

impl StandIn {
    fn of(source: isize) -> Option<Self> {
        use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP};
        unsafe extern "system" fn proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: passing on a message for our own window.
            unsafe { DefWindowProcW(hwnd, message, w, l) }
        }
        let class = windows::core::w!("NightSky-stand-in");
        // SAFETY: window creation on this thread; every handle is kept by the
        // stand-in, which lets go of them in `drop`.
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() };
            RegisterClassW(&wc);
            let ex: WINDOW_EX_STYLE = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(ex, class, windows::core::w!("Project Night Sky"), WS_POPUP, -20000, -20000, 16, 16, None, None, Some(instance.into()), None).ok()?;
            let mut stand_in = Self { hwnd, thumb: 0 };
            stand_in.thumb = DwmRegisterThumbnail(hwnd, HWND(source as *mut _)).ok()?;
            let size = DwmQueryThumbnailSourceSize(stand_in.thumb).ok()?;
            if size.cx <= 0 || size.cy <= 0 {
                return None;
            }
            let fit = (STAND_IN_W / size.cx as f32).min(1.0);
            let (w, h) = ((size.cx as f32 * fit) as i32, (size.cy as f32 * fit) as i32);
            SetWindowPos(hwnd, None, -20000, -20000, w, h, SWP_NOACTIVATE | SWP_NOZORDER).ok()?;
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT { left: 0, top: 0, right: w, bottom: h },
                opacity: 255,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            DwmUpdateThumbnailProperties(stand_in.thumb, &props).ok()?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(stand_in)
        }
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        // SAFETY: handles made in `of`.
        unsafe {
            if self.thumb != 0 {
                let _ = DwmUnregisterThumbnail(self.thumb);
            }
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.hwnd);
        }
    }
}

/// A window being captured.
struct Live {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// Held so the picture stays valid while it's drawn.
    frame: Option<windows::Graphics::Capture::Direct3D11CaptureFrame>,
    bitmap: Option<ID2D1Bitmap1>,
    /// The part of the bitmap that's the window.
    content: (f32, f32),
    pool_size: (i32, i32),
    /// What's captured in place of a minimised window.
    _stand_in: Option<StandIn>,
}

impl Live {
    /// Captures `hwnd`, or its stand-in if it's minimised.
    fn of(device: &IDirect3DDevice, hwnd: isize, minimized: bool) -> Option<Self> {
        if !minimized {
            return Self::start(device, hwnd);
        }
        let stand_in = StandIn::of(hwnd)?;
        let mut live = Self::start(device, stand_in.hwnd.0 as isize)?;
        live._stand_in = Some(stand_in);
        Some(live)
    }

    fn start(device: &IDirect3DDevice, hwnd: isize) -> Option<Self> {
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().ok()?;
        // SAFETY: a window handle; one that closed just fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(HWND(hwnd as *mut _)) }.ok()?;
        let size = item.Size().ok()?;
        if size.Width <= 0 || size.Height <= 0 {
            return None;
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).ok()?;
        let session = pool.CreateCaptureSession(&item).ok()?;
        // Both are optional: older builds lack them.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().ok()?;
        Some(Self { pool, session, frame: None, bitmap: None, content: (size.Width as f32, size.Height as f32), pool_size: (size.Width, size.Height), _stand_in: None })
    }

    /// Takes the newest picture, if there is one.
    fn poll(&mut self, g: &Gfx, device: &IDirect3DDevice) {
        let mut latest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            latest = Some(frame);
        }
        let Some(frame) = latest else { return };
        let Some((surface, w, h)) = (|| {
            let content = frame.ContentSize().ok()?;
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface().ok()?.cast().ok()?;
            // SAFETY: asks the surface for its DXGI side.
            let surface: IDXGISurface = unsafe { access.GetInterface() }.ok()?;
            Some((surface, content.Width, content.Height))
        })() else {
            return;
        };
        // A window that changed size needs a pool to match.
        if (w, h) != self.pool_size && w > 0 && h > 0 {
            let _ = self.pool.Recreate(device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, SizeInt32 { Width: w, Height: h });
            self.pool_size = (w, h);
        }
        if let Some(bitmap) = g.bitmap_from_surface(&surface) {
            self.bitmap = Some(bitmap);
            self.content = (w as f32, h as f32);
            self.frame = Some(frame);
        }
    }

    fn stop(&self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// What's drawn once per card and then tilted.
struct Armour {
    plain: ID2D1Bitmap1,
    chosen: ID2D1Bitmap1,
    /// The name on it: a window that retitles itself gets new armour.
    title: String,
    /// The window's shape it was cut for, in a framed style.
    size: (f32, f32),
}

pub struct Stack {
    items: Vec<SwitchItem>,
    index: usize,
    open: Spring,
    pos: Spring,
    closing: bool,
    picked: bool,
    /// When it opened, for the moving backdrops.
    born: std::time::Instant,
    live: HashMap<isize, Live>,
    /// Windows that wouldn't be captured, not to be asked again this time.
    refused: HashSet<isize>,
    armour: HashMap<isize, Armour>,
    /// What the armour was drawn for: the theme's fingerprint, the scale and the
    /// design's size, as bits. A window's move to another screen changes those.
    armour_for: (u64, u32, u32),
    /// The theme that fingerprint is of, to work it out only when it changes.
    armour_theme: Option<Arc<Theme>>,
    icons: Bitmaps<String>,
    /// A card's shape in black, for dimming the ones further back.
    shade: Option<ID2D1Bitmap1>,
    /// A bare window's soft shadow.
    soft: Option<ID2D1Bitmap1>,
    /// The line that sweeps a window as it locks on.
    scan: Option<ID2D1Bitmap1>,
    device: Option<IDirect3DDevice>,
    /// Whether the blur is cut to the screen yet.
    blurred: bool,
    /// Frames since it opened, for sharing out the slower work.
    frame: u32,
    pub calm: bool,
    /// A window closed from the stack leaves a gap at `gap_at` that closes
    /// up: the cards from there on stand this many places further back.
    gap: Spring,
    gap_at: usize,
    look: SwitchLook,
    /// The card under the pointer.
    hover: Option<usize>,
    /// The cards as last drawn on the screen, front last, and the X if one was.
    drawn: Vec<(usize, Vec<(f32, f32)>)>,
    x_at: Option<(usize, f32, f32)>,
}

impl Stack {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            index: 0,
            open: Spring::heavy(0.0),
            pos: Spring::mass(0.0, Class::Detent),
            closing: false,
            picked: false,
            born: std::time::Instant::now(),
            live: HashMap::new(),
            refused: HashSet::new(),
            armour: HashMap::new(),
            armour_for: (0, 0, 0),
            armour_theme: None,
            icons: Bitmaps::new(usize::MAX),
            shade: None,
            soft: None,
            scan: None,
            device: None,
            blurred: false,
            frame: 0,
            calm: false,
            gap: Spring::mass(0.0, Class::Detent),
            gap_at: 0,
            look: SwitchLook::default(),
            hover: None,
            drawn: Vec::new(),
            x_at: None,
        }
    }

    pub fn set_look(&mut self, look: SwitchLook) {
        self.look = look;
    }

    /// Marks the card under the pointer; true if that changed.
    pub fn hover(&mut self, hover: Option<usize>) -> bool {
        let hover = hover.filter(|i| *i < self.items.len() && !self.closing);
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// What's at `(x, y)` on the stack's screen, in DIPs, as last drawn.
    pub fn hit(&self, x: f32, y: f32) -> Option<SwitchHit> {
        if !self.active() || self.closing {
            return None;
        }
        hit_of(&self.drawn, self.x_at, x, y)
    }

    /// The window at `i` in the list.
    pub fn hwnd(&self, i: usize) -> Option<isize> {
        self.items.get(i).map(|i| i.hwnd)
    }

    /// How far round card `i` stands, the gap a closed window left counted.
    fn along(&self, i: usize) -> f32 {
        i as f32 + if i >= self.gap_at { self.gap.value } else { 0.0 }
    }

    /// How far behind the chosen one card `i` stands, and how many cards
    /// the stack counts: while a closed window's gap closes up, the ring is
    /// as long as it was, so no card jumps round it.
    fn offset(&self, i: usize) -> (f32, usize) {
        let gap = self.gap.value.max(0.0);
        let all = self.items.len() as f32 + gap;
        ((self.along(i) - self.pos.value).rem_euclid(all), self.items.len() + gap.ceil() as usize)
    }

    pub fn apply(&mut self, show: SwitchShow) {
        match show {
            // All windows at once is never the stack's.
            SwitchShow::Overview(_) | SwitchShow::Refused(_) => {}
            SwitchShow::Open { items, index } => {
                self.stop();
                self.items = items;
                self.index = index.min(self.items.len().saturating_sub(1));
                self.pos.snap(self.index as f32);
                self.open.snap(0.0);
                self.open.to(1.0);
                self.closing = false;
                self.picked = false;
                self.born = std::time::Instant::now();
                self.frame = 0;
                self.blurred = false;
                self.gap.snap(0.0);
                self.hover = None;
                self.drawn.clear();
                self.x_at = None;
                // Windows that have gone don't need their armour any more.
                let items = &self.items;
                self.armour.retain(|hwnd, _| items.iter().any(|i| i.hwnd == *hwnd));
            }
            SwitchShow::Move(index) => {
                let n = self.items.len().max(1) as f32;
                let index = index.min(self.items.len().saturating_sub(1));
                // The short way round.
                let mut step = index as f32 - self.index as f32;
                if step > n / 2.0 {
                    step -= n;
                } else if step < -n / 2.0 {
                    step += n;
                }
                self.index = index;
                self.pos.to(self.pos.target + step);
            }
            SwitchShow::Close { picked } => {
                self.closing = true;
                self.picked = picked;
                self.hover = None;
                self.open.to(0.0);
            }
            SwitchShow::Remove { hwnd, index } => {
                let Some(at) = self.items.iter().position(|i| i.hwnd == hwnd) else { return };
                // Its place as the chosen card's own number, so the count can
                // change under it without the stack turning.
                let n = self.items.len() as f32;
                let old = self.index;
                let laps = ((self.pos.target - old as f32) / n).round();
                self.pos.rebase(-laps * n);
                self.items.remove(at);
                if let Some(live) = self.live.remove(&hwnd) {
                    live.stop();
                }
                self.armour.remove(&hwnd);
                self.refused.remove(&hwnd);
                self.hover = None;
                self.drawn.clear();
                self.x_at = None;
                if self.items.is_empty() {
                    return;
                }
                self.index = index.min(self.items.len() - 1);
                // The cards past it stay where they were and close up, as the
                // stack moves on to the chosen one in step with them.
                self.gap_at = at;
                self.gap.snap(1.0);
                self.gap.to(0.0);
                self.pos.to(self.index as f32);
            }
        }
    }

    pub fn active(&self) -> bool {
        !self.items.is_empty()
    }

    /// Open and not moving: only the windows' own pictures can change.
    pub fn still(&self) -> bool {
        self.active() && !self.closing && self.open.settled() && self.pos.settled() && self.gap.settled()
    }

    /// Off at once, with no closing move.
    pub fn cut(&mut self) {
        self.stop();
        self.items.clear();
        self.closing = false;
    }

    /// Hands what it was showing to another switcher.
    pub fn take(&mut self) -> Option<SwitchShow> {
        self.stop();
        let items = std::mem::take(&mut self.items);
        (!items.is_empty()).then_some(SwitchShow::Open { items, index: self.index })
    }

    pub fn wanted(&self) -> Vec<String> {
        self.items.iter().map(|i| i.icon.clone()).collect()
    }

    pub fn step(&mut self, dt: f32) {
        if !self.active() {
            return;
        }
        self.open.step(dt);
        self.pos.step(dt);
        self.gap.step(dt);
        // Gone once the Heavy close has fallen shut.
        if self.closing && self.open.settled() {
            self.stop();
            self.items.clear();
        }
    }

    fn stop(&mut self) {
        for (_, live) in self.live.drain() {
            live.stop();
        }
        self.refused.clear();
    }

    /// Lets go of the pictures, keeping the way to the graphics card.
    pub fn rest(&mut self) {
        self.stop();
        self.armour.clear();
        self.icons.clear();
        self.shade = None;
        self.soft = None;
        self.scan = None;
        self.armour_for = (0, 0, 0);
        self.armour_theme = None;
    }

    /// Lets go of everything tied to the graphics card.
    pub fn forget(&mut self) {
        self.rest();
        self.device = None;
    }

    /// The windows from the chosen one outward, both ways, nearest first.
    fn nearest(&self) -> impl Iterator<Item = usize> + use<> {
        let (n, index) = (self.items.len(), self.index);
        (0..n).map(move |k| (index + if k % 2 == 0 { k / 2 } else { n - k.div_ceil(2) }) % n)
    }

    /// Starts one capture a frame, nearest the chosen window first: a window's
    /// picture takes a moment to ask for, and the stack must keep moving.
    fn capture(&mut self, g: &Gfx) {
        if self.device.is_none() {
            self.device = g.capture_device();
        }
        let Some(device) = self.device.clone() else { return };
        let mut wanted: Vec<usize> = self.nearest().take(CAPTURED).collect();
        wanted.truncate(within_budget(wanted.iter().map(|i| {
            let at = self.items[*i].at;
            (at.2 - at.0, at.3 - at.1)
        })));
        // Moving along the list, what's now too far goes before more comes.
        let near: HashSet<isize> = wanted.iter().map(|i| self.items[*i].hwnd).collect();
        self.live.retain(|hwnd, live| {
            let kept = near.contains(hwnd);
            if !kept {
                live.stop();
            }
            kept
        });
        for i in wanted {
            let item = &self.items[i];
            if !self.live.contains_key(&item.hwnd) && !self.refused.contains(&item.hwnd) {
                match Live::of(&device, item.hwnd, item.minimized) {
                    Some(live) => drop(self.live.insert(item.hwnd, live)),
                    None => drop(self.refused.insert(item.hwnd)),
                }
                break;
            }
        }
        // The chosen window stays live; the rest take turns.
        let chosen = self.items.get(self.index).map(|i| i.hwnd);
        let turn = self.frame % 3;
        for (k, (hwnd, live)) in self.live.iter_mut().enumerate() {
            if Some(*hwnd) == chosen || live.bitmap.is_none() || (k as u32) % 3 == turn {
                live.poll(g, &device);
            }
        }
        self.frame = self.frame.wrapping_add(1);
    }

    fn icon(&mut self, g: &Gfx, key: &str, art: Option<Arc<Art>>) -> Option<(ID2D1Bitmap1, u32, u32)> {
        match self.icons.get(g, key) {
            Some(icon) => Some(icon.clone()),
            None => self.icons.picture(g, key, &*art?),
        }
    }

    /// Draws one card's armour; false if it had nothing to do.
    fn armour_for(&mut self, g: &Gfx, i: usize, style: SwitchStyle, u: f32, art: Option<Arc<Art>>) -> bool {
        let item = self.items[i].clone();
        let size = if bare(style) { self.bare_size(&item, u) } else { (0.0, 0.0) };
        let same = |a: &Armour| a.title == item.title && (a.size.0 - size.0).abs() < 2.0 && (a.size.1 - size.1).abs() < 2.0;
        if self.armour.get(&item.hwnd).is_some_and(same) {
            return false;
        }
        // Worth waiting for the icon: the armour is only drawn once.
        let Some(icon) = self.icon(g, &item.icon, art).map(Some).or(if item.icon.is_empty() { Some(None) } else { None }) else { return false };
        let (w, h) = if bare(style) { (size.0 + FRAME_ROOM * 2.0, size.1 + FRAME_ROOM * 2.0) } else { ((CARD.0 + MARGIN * 2.0) * u, (CARD.1 + MARGIN * 2.0) * u) };
        let make = |chosen: bool| g.offscreen(w, h, |g| if bare(style) { frame(g, &item, size, u, chosen, icon.as_ref()) } else { card(g, &item, style, u, chosen, icon.as_ref()) });
        if let (Some(plain), Some(chosen)) = (make(false), make(true)) {
            self.armour.insert(item.hwnd, Armour { plain, chosen, title: item.title.clone(), size });
            return true;
        }
        false
    }

    /// Its window took a new size: the blur is cut again.
    pub fn resized(&mut self) {
        self.blurred = false;
    }

    /// Draws the frame. `origin` is the top left of the screen it's on, in
    /// pixels, and `art` finds an app's icon.
    pub fn draw(&mut self, g: &Gfx, origin: (i32, i32), art: &dyn Fn(&str) -> Option<Arc<Art>>) {
        if !self.active() {
            return;
        }
        let tk = g.theme.clone();
        let style = tk.switcher_style;
        let (vw, vh) = size(g);
        let u = unit(style, vw, vh);
        self.capture(g);
        if !self.armour_theme.as_ref().is_some_and(|known| Arc::ptr_eq(known, &tk)) {
            self.armour_for.0 = fingerprint(&tk);
            self.armour_theme = Some(tk.clone());
        }
        let drawn_for = (self.armour_for.0, g.scale.to_bits(), u.to_bits());
        if self.armour_for != drawn_for {
            self.armour_for = drawn_for;
            self.armour.clear();
            self.shade = None;
            self.soft = None;
            self.scan = None;
        }
        if self.scan.is_none() {
            self.scan = g.offscreen(4.0, 4.0, |g| g.fill_round(rect(0.0, 0.0, 4.0, 4.0), 0.0, tk.signal, 1.0));
        }
        if self.shade.is_none() {
            if bare(style) {
                let (w, h) = (CARD.0 * u, CARD.1 * u);
                let corner = 8.0;
                self.shade = g.offscreen(w, h, |g| g.fill_round(rect(0.0, 0.0, w, h), corner, BLACK, 1.0));
                self.soft = g.offscreen(240.0, 160.0, |g| {
                    // Layers of nothing much, which add up to a soft edge.
                    for k in 0..16 {
                        let grow = k as f32 * 2.0;
                        g.fill_round(rect(grow, grow, 240.0 - grow * 2.0, 160.0 - grow * 2.0), 34.0 - grow, BLACK, 0.06);
                    }
                });
            } else {
                let m = MARGIN * u;
                let r = rect(m, m, CARD.0 * u, CARD.1 * u);
                self.shade = g.offscreen(r.right + m, r.bottom + m, |g| {
                    if let Some(shape) = g.polygon(&outline(style, r, CUT * u)) {
                        g.fill(&shape, BLACK, 1.0);
                    }
                });
            }
        }
        // Two cards' armour a frame, the ones you can see first.
        let mut drawn = 0;
        for i in self.nearest().collect::<Vec<_>>() {
            let key = self.items[i].icon.clone();
            drawn += self.armour_for(g, i, style, u, art(&key)) as u32;
            if drawn == 2 {
                break;
            }
        }

        g.begin();
        let open = clamp01(self.open.value);
        let t = if self.calm { 1.0 } else { open };
        // The screen stays, blurred and a little quieter (each style's own),
        // or only dimmed, or just as it is.
        let back = self.look.background;
        let blur = matches!(back, SwitchBackground::Style | SwitchBackground::Blur);
        if let Some(glass) = &g.glass {
            if blur && !self.blurred {
                let s = g.scale;
                glass.shape(&[(0.0, 0.0), (vw * s, 0.0), (vw * s, vh * s), (0.0, vh * s)], open);
                self.blurred = true;
            }
            glass.fade(if blur { open } else { 0.0 });
        }
        match back {
            SwitchBackground::Style | SwitchBackground::Blur => g.fill_round(rect(0.0, 0.0, vw, vh), 0.0, tk.panel, if bare(style) { 0.16 } else { 0.34 } * open),
            SwitchBackground::Dim => g.fill_round(rect(0.0, 0.0, vw, vh), 0.0, BLACK, DIM * open),
            SwitchBackground::Nothing => {}
        }
        // With reduced motion the backdrop is a picture: nothing runs by itself.
        // Its running time is the feel's, as every other moving part's.
        let running = motion::feel().ms(self.born.elapsed().as_secs_f32() * 1000.0) / 1000.0;
        let (speed, running) = if self.calm { (0.0, 0.0) } else { (self.pos.velocity, running) };
        fx::behind(g, &tk, style, vw / 2.0, vh * MIDDLE, u, open, self.pos.value, speed, running);

        let n = self.items.len();
        let all = n as f32 + self.gap.value.max(0.0);
        // Furthest first, each card over the ones behind it.
        let mut order: Vec<(usize, f32, Seat)> = (0..n)
            .map(|i| {
                let (off, count) = self.offset(i);
                (i, off, seat(style, off, count))
            })
            .collect();
        order.sort_by(|a, b| b.2.depth.total_cmp(&a.2.depth));

        let outer = rect(-MARGIN * u, -MARGIN * u, (CARD.0 + MARGIN * 2.0) * u, (CARD.1 + MARGIN * 2.0) * u);
        self.drawn.clear();
        for (i, off, seat) in order {
            let chosen_home = self.closing && self.picked && i == self.index;
            let alpha = seat.alpha * if self.closing && !chosen_home { open } else { 1.0 };
            if alpha <= 0.01 {
                continue;
            }
            let away = off.min(all - off);
            let item = &self.items[i];
            let staggered = clamp01(t * 1.3 - away * 0.05);
            let flat = flat(item.at, origin, g.scale, u);
            let there = matrix(style, seat.pose, u, vw, vh);
            let m = if item.minimized || self.calm { there } else { flat.mix(there, if chosen_home { t } else { staggered }) };
            // The chosen card lands as the Heavy open's body: a device pixel
            // on past its seat, the way it flew in, for the impact's frames.
            let m = match self.open.impact_px() {
                px if px > 0.0 && i == self.index && !item.minimized => {
                    let ((fx, fy), (tx, ty)) = (flat.apply(CARD.0 * u / 2.0, CARD.1 * u / 2.0), there.apply(CARD.0 * u / 2.0, CARD.1 * u / 2.0));
                    let len = (tx - fx).hypot(ty - fy).max(1.0);
                    m.then(Mat::translation((tx - fx) / len * px / g.scale, (ty - fy) / len * px / g.scale, 0.0))
                }
                _ => m,
            };

            // Where it is on the screen, for the pointer: the window itself.
            if alpha > 0.3 {
                let (cw, ch) = (CARD.0 * u, CARD.1 * u);
                let r = if bare(style) {
                    let (w, h) = self.bare_size(item, u);
                    rect((cw - w) / 2.0, (ch - h) / 2.0, w, h)
                } else {
                    rect(0.0, 0.0, cw, ch)
                };
                let corners = [(r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom)];
                self.drawn.push((i, corners.iter().map(|(x, y)| m.apply(*x, *y)).collect()));
            }
            if bare(style) {
                self.bare_card(g, item, u, alpha, away, seat.near, m);
                continue;
            }

            // Until its icon has loaded it shows a plain plate, not nothing.
            let Some(armour) = self.armour.get(&item.hwnd) else {
                if let Some(shade) = &self.shade {
                    g.draw_tilted(shade, outer, None, 0.6 * alpha, m);
                }
                continue;
            };
            // The chosen look comes over the plain one, so nothing behind
            // shows through a card while it changes.
            g.draw_tilted(&armour.plain, outer, None, alpha, m);
            g.draw_tilted(&armour.chosen, outer, None, alpha * seat.near, m);
            let spot = well(style, u);
            if let Some(live) = self.live.get(&item.hwnd) {
                if let Some(bitmap) = &live.bitmap {
                    let (cw, ch) = live.content;
                    let (fw, fh) = (spot.right - spot.left, spot.bottom - spot.top);
                    let fit = (fw / cw).min(fh / ch);
                    let (w, h) = (cw * fit, ch * fit);
                    let place = rect(spot.left + (fw - w) / 2.0, spot.top + (fh - h) / 2.0, w, h);
                    g.draw_tilted(bitmap, place, Some(rect(0.0, 0.0, cw, ch)), alpha, m);
                }
            }
            if i == self.index {
                self.lock_scan(g, spot, alpha, m);
            }
            let dim = (if style == SwitchStyle::Ink { 0.1 + away * 0.07 } else { 0.18 + away * 0.11 }).min(0.72) * (1.0 - seat.near);
            if let (Some(shade), true) = (&self.shade, dim > 0.01) {
                g.draw_tilted(shade, outer, None, dim * alpha, m);
            }
        }
        self.pointed(g, &tk, open);
        self.hud(g, &tk, style, u, vw, vh, open);
    }

    /// The card under the pointer: an outline in the theme's accent, and the
    /// X that closes its window, in from its top right corner.
    fn pointed(&mut self, g: &Gfx, tk: &Theme, open: f32) {
        self.x_at = None;
        let Some((i, pts)) = self.hover.filter(|_| !self.closing).and_then(|h| self.drawn.iter().find(|(i, _)| *i == h)).cloned() else { return };
        let a = clamp01(open * 1.6 - 0.6);
        if let Some(shape) = g.polygon(&pts) {
            g.stroke(&shape, tk.accent, a, 2.0);
        }
        if self.look.x() {
            let (cx, cy) = x_spot(&pts);
            draw_x(g, tk, cx, cy, a);
            self.x_at = Some((i, cx, cy));
        }
    }

    /// A framed window's true size on its card.
    fn bare_size(&self, item: &SwitchItem, u: f32) -> (f32, f32) {
        let (cw, ch) = (CARD.0 * u, CARD.1 * u);
        let picture = self.live.get(&item.hwnd).filter(|l| l.bitmap.is_some()).map(|l| l.content);
        // Until its picture comes, the shape it's going to be.
        let known = ((item.at.2 - item.at.0) as f32, (item.at.3 - item.at.1) as f32);
        let (pw, ph) = picture.unwrap_or(if item.minimized || known.0 <= 0.0 || known.1 <= 0.0 { CARD } else { known });
        let fit = (cw / pw).min(ch / ph);
        (pw * fit, ph * fit)
    }

    /// A window as itself: its true shape, in a fine frame of the theme's
    /// armour that turns to the chosen look as it comes to the front.
    #[allow(clippy::too_many_arguments)]
    fn bare_card(&self, g: &Gfx, item: &SwitchItem, u: f32, alpha: f32, away: f32, near: f32, m: Mat) {
        let (cw, ch) = (CARD.0 * u, CARD.1 * u);
        let (w, h) = self.bare_size(item, u);
        let place = rect((cw - w) / 2.0, (ch - h) / 2.0, w, h);
        if let Some(soft) = &self.soft {
            let grow = 30.0 * u;
            g.draw_tilted(soft, rect(place.left - grow, place.top - grow * 0.6, w + grow * 2.0, h + grow * 2.0), None, 0.8 * alpha, m);
        }
        // Further back it sinks into the blur.
        let dim = (away * 0.085).min(0.62) * (1.0 - near);
        if let Some(armour) = self.armour.get(&item.hwnd) {
            let outer = rect(place.left - FRAME_ROOM, place.top - FRAME_ROOM, w + FRAME_ROOM * 2.0, h + FRAME_ROOM * 2.0);
            g.draw_tilted(&armour.plain, outer, None, alpha * (1.0 - dim), m);
            g.draw_tilted(&armour.chosen, outer, None, alpha * near, m);
        }
        if let Some((bitmap, (pw, ph))) = self.live.get(&item.hwnd).and_then(|l| l.bitmap.as_ref().map(|b| (b, l.content))) {
            g.draw_tilted(bitmap, place, Some(rect(0.0, 0.0, pw, ph)), alpha, m);
        }
        if let (Some(shade), true) = (&self.shade, dim > 0.01) {
            g.draw_tilted(shade, place, None, dim * alpha, m);
        }
        if self.items.get(self.index).is_some_and(|i| i.hwnd == item.hwnd) {
            self.lock_scan(g, place, alpha, m);
        }
    }

    /// A line runs down the window as it comes to the front, and stops as it locks.
    fn lock_scan(&self, g: &Gfx, spot: D2D_RECT_F, alpha: f32, m: Mat) {
        let left = clamp01((self.pos.value - self.pos.target).abs()).max(1.0 - clamp01(self.open.value));
        if let (Some(scan), true) = (&self.scan, left > 0.02 && !self.closing && !self.calm) {
            let y = spot.top + (spot.bottom - spot.top) * (1.0 - left);
            g.draw_tilted(scan, rect(spot.left, y - 1.5, spot.right - spot.left, 3.0), None, 0.85 * left * alpha, m);
        }
    }

    /// What's chosen, on the island's own plate.
    #[allow(clippy::too_many_arguments)]
    fn hud(&self, g: &Gfx, tk: &Theme, style: SwitchStyle, u: f32, vw: f32, vh: f32, a: f32) {
        let Some(item) = self.items.get(self.index) else { return };
        let a = clamp01(a * 1.6 - 0.6) * if self.closing { a } else { 1.0 };
        // Clear of the cards, wherever this style holds them.
        let n = if bare(style) { self.items.len().min(shown(style) as usize + 1) } else { 1 };
        let bottom = (0..n.max(1)).map(|k| matrix(style, pose(style, k as f32, k as f32), u, vw, vh)).map(|m| m.apply(0.0, CARD.1 * u).1.max(m.apply(CARD.0 * u, CARD.1 * u).1)).fold(0.0, f32::max);
        let (w, h) = CAPTION;
        let (x, top) = ((vw - w) / 2.0, (bottom + 12.0 * u + 18.0).min(vh - h - 12.0));
        let r = rect(x, top, w, h);
        let shape = tk.island_form;
        form::plate(g, shape, r, a);
        if item.above_us {
            g.center(ABOVE_US, &g.fonts.tiny, rect(x, (top + h + 4.0).min(vh - 16.0), w, 16.0), tk.signal, a);
        }
        let well = form::well_rect(shape, r);
        let (wx, wh) = (well.left, well.bottom - well.top);
        let cy = well.top + wh / 2.0;
        // The name settles in as the cards do.
        let words = a * (1.0 - 0.7 * clamp01((self.pos.value - self.pos.target).abs()));
        let tag_w = form::tag_width(wh);
        form::tag(g, wx + 6.0, well.top, tag_w - 4.0, wh, "SWITCH", "切替", a);
        let ix = wx + tag_w + 6.0;
        if let Some((icon, iw, ih)) = self.icons.get(g, &item.icon) {
            fitted(g, icon, *iw, *ih, rect(ix, cy - 10.0, 20.0, 20.0), words);
        }
        let count_w = 60.0;
        g.left(&item.title, &g.fonts.label, rect(ix + 28.0, well.top, well.right - ix - 28.0 - count_w - 8.0, wh), tk.ink, words);
        let count = format!("{:02}/{:02}", self.index + 1, self.items.len());
        g.text(&count, &g.fonts.mono, rect(well.right - count_w - 8.0, well.top, count_w, wh), tk.signal, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        if style == SwitchStyle::Ink {
            let seal = rect(x + w + 10.0, top, h, h);
            g.fill_round(seal, 0.0, tk.signal, a);
            g.center("選", &g.fonts.unit.kanji, seal, tk.on_accent, a);
        }
        if matches!(style, SwitchStyle::Magazine | SwitchStyle::Ink) {
            let left = (vw / 2.0 - 620.0 * u - 212.0).max(16.0);
            self.rack(g, tk, left, vh * MIDDLE - 90.0, a);
        }
    }

    /// Every window by name: nothing's lost behind the front one.
    fn rack(&self, g: &Gfx, tk: &Theme, x: f32, y: f32, a: f32) {
        let w = 212.0;
        g.left("RACK", &g.fonts.tag, rect(x + 8.0, y - 22.0, 90.0, 18.0), tk.soft, a);
        if tk.kanji {
            g.text("装填", &g.fonts.kana, rect(x, y - 22.0, w - 8.0, 18.0), tk.soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        g.line((x, y - 2.0), (x + w, y - 2.0), tk.line_strong, a, 1.0);
        // Twelve rows, with the chosen one always among them.
        let first = self.index.saturating_sub(11);
        for (at, (i, item)) in self.items.iter().enumerate().skip(first).take(12).enumerate() {
            let row = rect(x, y + at as f32 * 27.0, w, 25.0);
            let chosen = i == self.index;
            if chosen {
                g.fill_round(row, 0.0, tk.accent, a);
            }
            let ink = if chosen { tk.on_accent } else { tk.soft };
            g.left(&format!("{:02}", i + 1), &g.fonts.tag, rect(row.left + 8.0, row.top, 24.0, 25.0), ink, a);
            g.left(&item.title, &g.fonts.tiny, rect(row.left + 34.0, row.top, w - 40.0, 25.0), ink, a);
        }
    }
}

/// Where a card's X goes: in from its top right corner (the second of its
/// four, on the screen) toward its middle, whatever its tilt.
fn x_spot(pts: &[(f32, f32)]) -> (f32, f32) {
    let n = pts.len().max(1) as f32;
    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f32>() / n, pts.iter().map(|p| p.1).sum::<f32>() / n);
    let (tx, ty) = pts.get(1).copied().unwrap_or((mx, my));
    let len = (mx - tx).hypot(my - ty).max(1.0);
    let reach = (X_IN * std::f32::consts::SQRT_2).min(len * 0.5);
    (tx + (mx - tx) / len * reach, ty + (my - ty) / len * reach)
}

/// On a card with no window showing, in place of a picture Windows may refuse.
const ADMIN: &str = "ADMIN WINDOW";

/// The theme's armour round a window `size` big, drawn once: a fine plate cut as
/// the island's body is, with a dark face and the app's icon until the picture
/// comes. Chosen, it takes the theme's hot look, brackets and LOCK ON tab.
fn frame(g: &Gfx, item: &SwitchItem, size: (f32, f32), u: f32, chosen: bool, icon: Option<&(ID2D1Bitmap1, u32, u32)>) {
    let tk = &*g.theme;
    let (w, h) = size;
    let m = FRAME_ROOM;
    let t = FRAME * u;
    let place = rect(m, m, w, h);
    let r = rect(m - t, m - t, w + t * 2.0, h + t * 2.0);
    // Never more than the frame's width twice over, so the window's corners
    // can't poke past the cut.
    let c = t * 2.0;
    let pts = match tk.island_form {
        nightsky_theme::Form::Clamp => vec![(r.left, r.top), (r.right, r.top), (r.right, r.bottom - c), (r.right - c, r.bottom), (r.left + c, r.bottom), (r.left, r.bottom - c)],
        nightsky_theme::Form::Shutter => vec![(r.left + c, r.top), (r.right, r.top), (r.right, r.bottom - c), (r.right - c, r.bottom), (r.left, r.bottom), (r.left, r.top + c)],
        nightsky_theme::Form::Elbow => form::rounded_left(rect(r.left - t * 2.0, r.top, r.right - r.left + t * 2.0, r.bottom - r.top), 22.0 * u, 3.0),
        nightsky_theme::Form::Vee => {
            let (cx, half) = ((r.left + r.right) / 2.0, (r.right - r.left) * 0.16);
            vec![(r.left, r.top), (r.right, r.top), (r.right, r.bottom - c), (r.right - c, r.bottom), (cx + half + t, r.bottom), (cx + half, r.bottom + t), (cx - half, r.bottom + t), (cx - half - t, r.bottom), (r.left + c, r.bottom), (r.left, r.bottom - c)]
        }
    };
    let Some(shape) = g.polygon(&pts) else { return };
    g.fill(&shape, if chosen { tk.hot_shade } else { tk.plate_shade }, 1.0);
    if let Some(lit) = g.polygon(&lit_part(&pts)) {
        g.fill(&lit, if chosen { tk.hot_lit } else { tk.plate_lit }, if chosen { 0.9 } else { tk.plate_lit_mix });
    }
    g.fill_round(place, 0.0, tk.screen, 1.0);
    let (cx, cy) = (m + w / 2.0, m + h / 2.0);
    match icon {
        Some((icon, iw, ih)) => fitted(g, icon, *iw, *ih, rect(cx - 56.0 * u, cy - 56.0 * u, 112.0 * u, 112.0 * u), 1.0),
        None => g.icon("window", cx, cy, 26.0, tk.dim, 1.0),
    }
    if item.above_us {
        g.center(ADMIN, &g.fonts.tag, rect(place.left, cy + 60.0 * u, w, 18.0), tk.dim, 1.0);
    }
    g.stroke(&shape, if chosen { tk.hot_line } else { tk.line_strong }, 1.0, 1.0);
    if tk.hazard_stripes {
        let run = (w * 0.3).min(160.0);
        by_turns(g, slanted(r.left + c + 6.0, r.bottom - t + 1.0, run, t - 2.0, 14.0), (tk.accent, 1.0), (tk.hazard, 1.0));
    }
    // A tab with the window's name, so none is lost behind the front one.
    let name_w = (g.width_of(&item.title, &g.fonts.tiny) + 34.0).clamp(90.0, (w * 0.5).max(90.0));
    let tab = rect(r.left + c + 6.0, r.top - 17.0, name_w, 17.0);
    if let Some(plate) = g.polygon(&super::dock::cut_box(tab)) {
        g.fill(&plate, if chosen { tk.accent } else { tk.plate_shade }, 1.0);
        g.stroke(&plate, if chosen { tk.hot_line } else { tk.line_strong }, 1.0, 1.0);
    }
    if let Some((icon, iw, ih)) = icon {
        fitted(g, icon, *iw, *ih, rect(tab.left + 5.0, tab.top + 2.5, 12.0, 12.0), 1.0);
    }
    g.left(&item.title, &g.fonts.tiny, rect(tab.left + 21.0, tab.top, name_w - 27.0, 17.0), if chosen { tk.on_accent } else { tk.plate_ink }, 1.0);
    if tk.island_form == nightsky_theme::Form::Elbow {
        if chosen {
            let tab = rect(r.right - 70.0 - 26.0 * u, r.top - 20.0, 70.0, 16.0);
            g.fill_round(tab, 8.0, tk.tone_b, 1.0);
            g.center("ACTIVE", &g.fonts.tag, tab, tk.plate_ink, 1.0);
        }
    } else if chosen {
        brackets(g, r, 7.0, 22.0 * u, tk.accent, 1.0, 2.5);
        tab_lamp(g, lock_tab(g, r.right - 26.0 * u, r.top - 5.0, tk.accent, tk.on_accent, 1.0), 1.0);
    }
}

/// A card's shape for its style.
fn outline(style: SwitchStyle, r: D2D_RECT_F, c: f32) -> Vec<(f32, f32)> {
    match style {
        SwitchStyle::Bulkhead | SwitchStyle::Sortie | SwitchStyle::Rider => vec![(r.left + c, r.top), (r.right, r.top), (r.right, r.bottom - c), (r.right - c, r.bottom), (r.left, r.bottom), (r.left, r.top + c)],
        SwitchStyle::Reactor | SwitchStyle::Dive => vec![(r.left + c, r.top), (r.right - c, r.top), (r.right, r.top + c), (r.right, r.bottom - c), (r.right - c, r.bottom), (r.left + c, r.bottom), (r.left, r.bottom - c), (r.left, r.top + c)],
        SwitchStyle::Magazine => vec![(r.left, r.top), (r.right - c, r.top), (r.right, r.top + c), (r.right, r.bottom), (r.left + c, r.bottom), (r.left, r.bottom - c)],
        _ => vec![(r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom)],
    }
}

/// A card's armour, flat, drawn once: its plate, its name, and when chosen the
/// brackets and LOCK ON tab. Type stays its own size whatever the card's scale.
fn card(g: &Gfx, item: &SwitchItem, style: SwitchStyle, u: f32, chosen: bool, icon: Option<&(ID2D1Bitmap1, u32, u32)>) {
    let tk = &*g.theme;
    let (m, cw, ch) = (MARGIN * u, CARD.0 * u, CARD.1 * u);
    let r = rect(m, m, cw, ch);
    let pts = outline(style, r, CUT * u);
    if style == SwitchStyle::Ink {
        // A hard shadow, printed rather than cast.
        let shifted: Vec<(f32, f32)> = pts.iter().map(|p| (p.0 + 14.0 * u, p.1 + 14.0 * u)).collect();
        if let Some(shadow) = g.polygon(&shifted) {
            g.fill(&shadow, BLACK, 0.55);
        }
    }
    let Some(shape) = g.polygon(&pts) else { return };
    g.fill(&shape, if chosen { tk.hot_shade } else { tk.plate_shade }, 1.0);
    if let Some(lit) = g.polygon(&lit_part(&pts)) {
        g.fill(&lit, if chosen { tk.hot_lit } else { tk.plate_lit }, if chosen { 0.9 } else { tk.plate_lit_mix });
    }
    let spot = well(style, u);
    let spot = rect(spot.left + m, spot.top + m, spot.right - spot.left, spot.bottom - spot.top);
    if let Some(face) = g.polygon(&[(spot.left, spot.top), (spot.right, spot.top), (spot.right, spot.bottom), (spot.left, spot.bottom)]) {
        g.fill(&face, tk.screen, 1.0);
        g.stroke(&face, tk.outline, 1.0, 1.0);
    }
    // What shows until the first picture arrives, or for a minimised window.
    let (mx, my) = ((spot.left + spot.right) / 2.0, (spot.top + spot.bottom) / 2.0);
    if let Some((icon, w, h)) = icon {
        fitted(g, icon, *w, *h, rect(mx - 48.0 * u, my - 48.0 * u, 96.0 * u, 96.0 * u), 1.0);
    } else {
        g.icon("window", mx, my, 26.0, tk.dim, 1.0);
    }
    if item.minimized {
        g.center("MINIMISED", &g.fonts.tag, rect(spot.left, my + 44.0 * u, spot.right - spot.left, 18.0), tk.dim, 1.0);
    } else if item.above_us {
        g.center(ADMIN, &g.fonts.tag, rect(spot.left, my + 44.0 * u, spot.right - spot.left, 18.0), tk.dim, 1.0);
    }
    g.stroke(&shape, tk.outline, 1.0, tk.outline_width + 0.6);

    // The name, by the app's own small icon.
    let ink = if chosen { tk.hot_ink } else { tk.plate_ink };
    const MARK: f32 = 16.0;
    let mark = |x: f32, y: f32| {
        if let Some((icon, w, h)) = icon {
            fitted(g, icon, *w, *h, rect(x, y, MARK, MARK), 1.0);
        }
    };
    let name_across = |top: f32, height: f32| {
        let y = top + height / 2.0;
        mark(r.left + 20.0 * u, y - MARK / 2.0);
        let x = r.left + 20.0 * u + MARK + 8.0;
        g.left(&item.title, &g.fonts.small, rect(x, y - 11.0, r.right - 20.0 * u - x, 22.0), ink, 1.0);
    };
    match style {
        SwitchStyle::Bulkhead | SwitchStyle::Sortie => name_across(r.top, 42.0 * u),
        SwitchStyle::Drum | SwitchStyle::Reactor | SwitchStyle::Dive => name_across(r.bottom - 38.0 * u, 38.0 * u),
        _ => {
            // Down the spine: the only part of a card always in view.
            let spine = if style == SwitchStyle::Ink { r.left + 20.0 * u } else { r.right - 25.0 * u };
            mark(spine - MARK / 2.0, r.top + 14.0 * u);
            let start = r.top + 14.0 * u + MARK + 8.0;
            let base = windows_numerics::Matrix3x2 { M11: 0.0, M12: 1.0, M21: -1.0, M22: 0.0, M31: spine, M32: start };
            g.transform(base);
            g.left(&item.title, &g.fonts.small, rect(0.0, -11.0, r.bottom - 16.0 * u - start, 22.0), ink, 1.0);
            g.transform(windows_numerics::Matrix3x2::identity());
        }
    }
    if chosen {
        brackets(g, r, 10.0 * u, 24.0 * u, tk.accent, 1.0, 3.0);
        tab_lamp(g, lock_tab(g, r.right - 12.0 * u, r.top - 5.0, tk.accent, tk.on_accent, 1.0), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLES: [SwitchStyle; 13] = [SwitchStyle::Magazine, SwitchStyle::Bulkhead, SwitchStyle::Drum, SwitchStyle::Ink, SwitchStyle::Reactor, SwitchStyle::Rider, SwitchStyle::Dive, SwitchStyle::Sortie, SwitchStyle::Cascade, SwitchStyle::Riffle, SwitchStyle::Fan, SwitchStyle::Tunnel, SwitchStyle::Flip];

    fn window(n: isize) -> SwitchItem {
        SwitchItem { hwnd: n, title: format!("Window {n}"), app: "App".into(), icon: String::new(), at: (100, 100, 900, 700), minimized: false, above_us: false }
    }

    #[test]
    fn the_chosen_card_is_on_screen_and_in_front_in_every_style() {
        for style in STYLES {
            let (vw, vh) = (1920.0, 1200.0);
            let u = unit(style, vw, vh);
            let front = matrix(style, pose(style, 0.0, 0.0), u, vw, vh);
            let (cw, ch) = (CARD.0 * u, CARD.1 * u);
            for (x, y) in [(0.0, 0.0), (cw, 0.0), (0.0, ch), (cw, ch)] {
                let (sx, sy) = front.apply(x, y);
                assert!(sx > -40.0 && sx < vw + 40.0 && sy > -40.0 && sy < vh, "{style:?} corner at {sx}, {sy}");
            }
            // Further back, cards get smaller; the drum wraps round you instead.
            if matches!(style, SwitchStyle::Drum | SwitchStyle::Reactor) {
                continue;
            }
            let back = matrix(style, pose(style, 1.0, 1.0), u, vw, vh);
            let width = |m: &Mat| (m.apply(cw, ch / 2.0).0 - m.apply(0.0, ch / 2.0).0).abs();
            assert!(width(&back) < width(&front) + 1.0, "{style:?}");
        }
    }

    #[test]
    fn a_closed_window_leaves_a_gap_that_closes_without_a_card_jumping() {
        let settle = |s: &mut Stack| (0..600).for_each(|_| s.step(1.0 / 120.0));
        for (index, gone) in [(2usize, 1isize), (2, 3), (2, 5), (4, 5), (0, 1)] {
            let mut s = Stack::new();
            s.apply(SwitchShow::Open { items: (1..=5).map(window).collect(), index });
            settle(&mut s);
            // Go round once, so the stack's place is laps past the list.
            for _ in 0..5 {
                s.apply(SwitchShow::Move((s.index + 1) % 5));
                settle(&mut s);
            }
            let before: Vec<(isize, f32)> = (0..5).map(|i| (s.items[i].hwnd, s.offset(i).0)).collect();
            let at = before.iter().position(|(h, _)| *h == gone).unwrap_or(0);
            let next = if index > at || (index == at && index == 4) { index - 1 } else { index };
            s.apply(SwitchShow::Remove { hwnd: s.items[at].hwnd, index: next });
            for (i, item) in s.items.iter().enumerate() {
                let was = before.iter().find(|(h, _)| *h == item.hwnd).map(|b| b.1).unwrap_or(f32::NAN);
                assert!((s.offset(i).0 - was).abs() < 1e-3, "window {} moved from {was} to {}", item.hwnd, s.offset(i).0);
            }
            settle(&mut s);
            assert_eq!(s.offset(s.index).0, 0.0, "the chosen one in front");
            assert_eq!(s.offset(s.index).1, 4);
        }
    }

    #[test]
    fn nothing_leaves_the_screen_at_any_moment_in_any_style() {
        for style in STYLES {
            for (vw, vh) in [(1920.0, 1200.0), (1920.0, 1080.0), (1707.0, 960.0), (3440.0, 1440.0), (1440.0, 900.0)] {
                let u = unit(style, vw, vh);
                let (cw, ch) = (CARD.0 * u, CARD.1 * u);
                for n in [1, 2, 3, 4, 5, 6, 9, 14] {
                    for step in 0..n * 40 {
                        let off = step as f32 / 40.0;
                        let s = seat(style, off, n);
                        if s.alpha <= 0.01 {
                            continue;
                        }
                        let m = matrix(style, s.pose, u, vw, vh);
                        for (x, y) in [(0.0, 0.0), (cw, 0.0), (0.0, ch), (cw, ch)] {
                            let (sx, sy) = m.apply(x, y);
                            assert!(sx >= 0.0 && sx <= vw && sy >= 0.0 && sy <= vh, "{style:?} n={n} off={off} {vw}x{vh}: corner at {sx}, {sy}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_card_never_jumps() {
        for style in STYLES {
            for n in [2, 3, 4, 6, 9] {
                let step = 1.0 / 400.0;
                let mut off = 0.0;
                while off < n as f32 {
                    let (a, b) = (seat(style, off, n), seat(style, (off + step) % n as f32, n));
                    assert!((a.alpha - b.alpha).abs() < 0.08, "{style:?} n={n} off={off}: {} to {}", a.alpha, b.alpha);
                    // Moving is only a jump if you can see it.
                    if a.alpha.min(b.alpha) > 0.02 {
                        let far = (a.pose.x - b.pose.x).abs().max((a.pose.y - b.pose.y).abs()).max((a.pose.z - b.pose.z).abs()).max((a.pose.ry - b.pose.ry).abs() * 4.0);
                        assert!(far < 12.0, "{style:?} n={n} off={off}: moved {far}");
                    }
                    off += step;
                }
            }
        }
    }

    #[test]
    fn the_card_leaving_the_front_stays_on_top() {
        for style in [SwitchStyle::Magazine, SwitchStyle::Bulkhead, SwitchStyle::Ink, SwitchStyle::Rider, SwitchStyle::Dive, SwitchStyle::Sortie, SwitchStyle::Cascade, SwitchStyle::Riffle, SwitchStyle::Fan, SwitchStyle::Tunnel, SwitchStyle::Flip] {
            let leaving = seat(style, 4.9, 5);
            let next = seat(style, 0.9, 5);
            assert!(leaving.depth < next.depth, "{style:?}");
        }
    }

    #[test]
    fn a_window_flies_in_from_where_it_is_on_a_screen_left_of_the_main_one() {
        let u = unit(SwitchStyle::Magazine, 1920.0, 1080.0);
        // On a screen starting at (-1920, -200): 100 by 50 in from its corner.
        let m = flat((-1820, -150, -1020, 450), (-1920, -200), 1.0, u);
        let (x, y) = m.apply(0.0, 0.0);
        assert!((x - 100.0).abs() < 0.01 && (y - 50.0).abs() < 0.01, "{x}, {y}");
        let (right, bottom) = m.apply(CARD.0 * u, CARD.1 * u);
        assert!((right - 900.0).abs() < 0.01 && (bottom - 650.0).abs() < 0.01, "{right}, {bottom}");
    }

    #[test]
    fn captures_stay_within_what_the_graphics_card_can_spare() {
        // Nine maximised windows on a large screen would be 265 MB.
        assert_eq!(within_budget(std::iter::repeat_n((2560, 1440), 9)), 5);
        assert!(within_budget(std::iter::repeat_n((2560, 1440), 9)) as u64 * 2560 * 1440 * 4 * CAPTURE_BUFFERS <= CAPTURE_BYTES);
        // Small ones all fit, up to the most there ever are.
        assert_eq!(within_budget(std::iter::repeat_n((800, 600), 20)), CAPTURED);
        // The chosen window is captured however large it is.
        assert_eq!(within_budget([(7680, 4320), (800, 600)].into_iter()), 1);
        assert_eq!(within_budget(std::iter::empty()), 0);
    }

    #[test]
    fn the_nearest_windows_come_first() {
        let mut s = Stack::new();
        s.apply(SwitchShow::Open { items: (1..=5).map(window).collect(), index: 2 });
        assert_eq!(s.nearest().collect::<Vec<_>>(), [2, 1, 3, 0, 4]);
    }

    #[test]
    fn moving_takes_the_short_way_round() {
        let mut s = Stack::new();
        s.apply(SwitchShow::Open { items: (1..=6).map(window).collect(), index: 0 });
        s.apply(SwitchShow::Move(5));
        assert_eq!(s.pos.target, -1.0);
        s.apply(SwitchShow::Move(0));
        assert_eq!(s.pos.target, 0.0);
    }

    /// The stack as mass: it opens as a Heavy open, landing with its impact; a
    /// new choice turns it as a Detent (8% past and back, on its time), the
    /// short way round; it closes as a Heavy close, gone on its time.
    #[test]
    fn the_stack_opens_heavy_turns_as_a_detent_and_closes_on_time() {
        use super::super::mass::{Class, Move};
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let (heavy, detent, close) = (Move::new(Class::HeavyOpen), Move::new(Class::Detent), Move::new(Class::HeavyClose));
        let run = |s: &mut Stack, ms: f32| (0..ms.round() as u32).for_each(|_| s.step(0.001));
        let mut s = Stack::new();
        s.apply(SwitchShow::Open { items: (1..=6).map(window).collect(), index: 0 });
        run(&mut s, heavy.ms.ceil() + 1.0);
        assert_eq!((s.open.value, s.open.impact_px()), (1.0, 1.0), "landed, with its impact");
        run(&mut s, 34.0);
        assert!(s.still(), "and stands");
        s.apply(SwitchShow::Move(5));
        let mut least = 0.0f32;
        for _ in 0..detent.ms.floor() as u32 {
            s.step(0.001);
            least = least.min(s.pos.value);
        }
        run(&mut s, 2.0);
        assert_eq!(s.pos.value, -1.0, "one back, on its time");
        assert!((least + 1.08).abs() < 0.005, "8% past: {least}");
        assert!(s.still());
        s.apply(SwitchShow::Close { picked: true });
        run(&mut s, close.ms - 2.0);
        assert!(s.active(), "still falling shut");
        run(&mut s, 3.0);
        assert!(!s.active(), "gone on its time");
    }

    /// Strips of the stack opening (a Heavy open) and turning to the next
    /// window (a Detent), written to `NIGHTSKY_PREVIEW_DIR` when it's set, at
    /// 100%, a frame every 8 ms, in Graphite and Washi with each theme's own
    /// stack (`stack-{theme}-{style}-{what}-every8ms.png`). The windows are
    /// made up and nothing is captured: the cards show their armour only.
    #[test]
    fn m3_stack_strips() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::mass::{Class, Move};
        use super::super::strips::{self, Frame, Mark};
        let Some(dir) = strips::dir() else { return };
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let (pw, ph) = (768u32, 480u32);
        let (heavy, detent) = (Move::new(Class::HeavyOpen), Move::new(Class::Detent));
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let mut theme = in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0);
            if theme.switcher_style == SwitchStyle::Rail {
                theme.switcher_style = SwitchStyle::Magazine;
            }
            let style = format!("{:?}", theme.switcher_style).to_lowercase();
            let t = Arc::new(theme);
            let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
            let mut stage = Offscreen::new(pw, ph, 1.0).unwrap();
            stage.set_theme(t.clone());
            let mut s = Stack::new();
            s.apply(SwitchShow::Open { items: (1..=5).map(window).collect(), index: 1 });
            // Made-up windows: none is ever captured.
            s.refused = s.items.iter().map(|i| i.hwnd).collect();
            // Its armour is drawn two cards a frame: all of it before the strip starts.
            for _ in 0..4 {
                stage.render(|g| s.draw(g, (0, 0), &|_| None)).unwrap();
            }
            s.open.snap(0.0);
            s.open.to(1.0);
            let run = |stage: &mut Offscreen, s: &mut Stack, last: u32, mark: &dyn Fn(f32) -> Mark| {
                let mut frames = Vec::new();
                for ms in strips::times(last) {
                    if ms > 0.0 {
                        s.step(strips::EVERY as f32 / 1000.0);
                    }
                    frames.push(Frame { pixels: stage.render(|g| s.draw(g, (0, 0), &|_| None)).unwrap(), ms, mark: mark(ms) });
                }
                frames
            };
            let frames = run(&mut stage, &mut s, 304, &|ms| if ms >= heavy.still_ms() { Mark::Still } else if ms >= heavy.ms { Mark::Landing } else { Mark::Moving });
            strips::save(&dir, &format!("stack-{id}-{style}-open-every8ms.png"), &frames, (pw, ph), 5, 304.0, 1, back);
            s.apply(SwitchShow::Move(2));
            let frames = run(&mut stage, &mut s, 160, &|ms| if ms >= detent.ms { Mark::Still } else { Mark::Moving });
            strips::save(&dir, &format!("stack-{id}-{style}-select-every8ms.png"), &frames, (pw, ph), 5, 160.0, 1, back);
        }
    }

    /// A made-up desktop: a wash and three windows in the theme's colours,
    /// for the backgrounds to show over.
    fn made_up_desk(stage: &mut super::super::gfx::Offscreen, t: &Theme, vw: f32, vh: f32) -> Vec<u8> {
        stage
            .render(|g| {
                g.begin();
                g.fill_round(rect(0.0, 0.0, vw, vh), 0.0, t.cool, 0.55);
                for (k, colour) in [t.accent, t.signal, t.good].into_iter().enumerate() {
                    let (x, y) = (40.0 + 150.0 * k as f32, 30.0 + 60.0 * k as f32);
                    g.fill_round(rect(x, y, vw * 0.42, vh * 0.5), 6.0, t.panel, 1.0);
                    g.fill_round(rect(x, y, vw * 0.42, 18.0), 6.0, colour, 0.9);
                    for line in 0..6 {
                        g.fill_round(rect(x + 14.0, y + 34.0 + 18.0 * line as f32, vw * 0.3 - 20.0 * (line % 3) as f32, 6.0), 3.0, t.ink, 0.45);
                    }
                }
            })
            .unwrap()
    }

    /// `top` (premultiplied) over `under`, which is opaque.
    fn over(top: &[u8], under: &[u8]) -> Vec<u8> {
        top.chunks(4)
            .zip(under.chunks(4))
            .flat_map(|(t, u)| {
                let a = u32::from(t[3]);
                let mix = |c: usize| (u32::from(t[c]) + u32::from(u[c]) * (255 - a) / 255).min(255) as u8;
                [mix(0), mix(1), mix(2), 255]
            })
            .collect()
    }

    /// Strips of every stack style, Flip 3D among them, written to
    /// `NIGHTSKY_PREVIEW_DIR` when it's set, in Graphite and Washi
    /// (`phase-f-stack-{theme}-{style}.png`): opening (0, 48, 96, 160, 304 ms),
    /// turning to the next window (40, 80, 160 ms), the pointer on a card with its
    /// X, then that window closed and the stack closing up (0, 40, 80, 160 ms).
    /// Then each background over a made-up desktop, at rest with the pointer on a
    /// card (`phase-f-backgrounds-{theme}-{style}.png`: the style's own, blur,
    /// dim, none). Blur is Windows' glass behind the window, which an offscreen
    /// picture hasn't: there it shows as its tint. The windows are made up and
    /// nothing is captured; they fit the stage, as a real screen's windows do, so
    /// the open shows each card lifting off where its window is.
    #[test]
    fn phase_f_stack_strips() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::strips::{self, Frame, Mark};
        let Some(dir) = strips::dir() else { return };
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let (pw, ph) = (640u32, 400u32);
        let ms = |s: &mut Stack, from: &mut f32, to: f32| {
            while *from < to {
                s.step(0.001);
                *from += 1.0;
            }
        };
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
            for style in STYLES {
                let mut theme = in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0);
                theme.switcher_style = style;
                let t = Arc::new(theme);
                let name = format!("{style:?}").to_lowercase();
                let mut stage = Offscreen::new(pw, ph, 1.0).unwrap();
                stage.set_theme(t.clone());
                // Overlapping windows, each a little further right and down, all on the stage.
                let on_stage = |n: i32| SwitchItem { at: (24 + 44 * n, 20 + 26 * n, 24 + 44 * n + 360, 20 + 26 * n + 230), ..window(n as isize) };
                let start = |s: &mut Stack, stage: &mut Offscreen| {
                    s.apply(SwitchShow::Open { items: (1..=5).map(on_stage).collect(), index: 1 });
                    s.refused = s.items.iter().map(|i| i.hwnd).collect();
                    for _ in 0..4 {
                        stage.render(|g| s.draw(g, (0, 0), &|_| None)).unwrap();
                    }
                    s.open.snap(0.0);
                    s.open.to(1.0);
                };
                let mut frames = Vec::new();
                let mut s = Stack::new();
                start(&mut s, &mut stage);
                let mut shoot = |s: &mut Stack, stage: &mut Offscreen, at: f32, mark: Mark| {
                    frames.push(Frame { pixels: stage.render(|g| s.draw(g, (0, 0), &|_| None)).unwrap(), ms: at, mark });
                };
                let mut now = 0.0;
                for at in [0.0, 48.0, 96.0, 160.0, 304.0] {
                    ms(&mut s, &mut now, at);
                    shoot(&mut s, &mut stage, at, if at >= 300.0 { Mark::Still } else { Mark::Moving });
                }
                s.apply(SwitchShow::Move(2));
                now = 0.0;
                for at in [40.0, 80.0, 160.0] {
                    ms(&mut s, &mut now, at);
                    shoot(&mut s, &mut stage, at, if at >= 160.0 { Mark::Still } else { Mark::Moving });
                }
                // The pointer on the chosen card: its outline and its X.
                s.hover(Some(2));
                shoot(&mut s, &mut stage, 160.0, Mark::Still);
                s.apply(SwitchShow::Remove { hwnd: 3, index: 2 });
                now = 0.0;
                for at in [0.0, 40.0, 80.0, 160.0] {
                    ms(&mut s, &mut now, at);
                    shoot(&mut s, &mut stage, at, if at >= 160.0 { Mark::Still } else { Mark::Moving });
                }
                strips::save(&dir, &format!("phase-f-stack-{id}-{name}.png"), &frames, (pw, ph), 5, 304.0, 1, back);

                if !matches!(style, SwitchStyle::Flip | SwitchStyle::Cascade | SwitchStyle::Magazine) {
                    continue;
                }
                let desk = made_up_desk(&mut stage, &t, pw as f32, ph as f32);
                let mut frames = Vec::new();
                for background in [SwitchBackground::Style, SwitchBackground::Blur, SwitchBackground::Dim, SwitchBackground::Nothing] {
                    let mut s = Stack::new();
                    s.set_look(SwitchLook { background, ..SwitchLook::default() });
                    start(&mut s, &mut stage);
                    (0..400).for_each(|_| s.step(0.001));
                    stage.render(|g| s.draw(g, (0, 0), &|_| None)).unwrap();
                    s.hover(Some(1));
                    let top = stage.render(|g| s.draw(g, (0, 0), &|_| None)).unwrap();
                    frames.push(Frame { pixels: over(&top, &desk), ms: 400.0, mark: Mark::Still });
                }
                strips::save(&dir, &format!("phase-f-backgrounds-{id}-{name}.png"), &frames, (pw, ph), 4, 400.0, 1, back);
            }
        }
    }

    #[test]
    fn it_shuts_clean() {
        let mut s = Stack::new();
        s.apply(SwitchShow::Open { items: (1..=3).map(window).collect(), index: 1 });
        for _ in 0..120 {
            s.step(1.0 / 120.0);
        }
        s.apply(SwitchShow::Close { picked: true });
        for _ in 0..240 {
            s.step(1.0 / 120.0);
        }
        assert!(!s.active());
    }
}
