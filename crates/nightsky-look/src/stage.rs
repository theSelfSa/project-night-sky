//! The preview on the screen: a panel that grows out of the item it's of and
//! goes back into it. Each page is drawn once and the compositor scales it,
//! so a frame costs next to nothing; only scrolling draws again.
//!
//! Two windows, neither of which ever has the keyboard: one covers the
//! screen's working area and lets every click through, and the panel moves
//! within it; the other, nearly invisible, lies over the panel once it's
//! still, for the wheel.

use std::cell::RefCell;
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1Shadow, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT, D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1DeviceContext,
};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice3, IDCompositionDesktopDevice, IDCompositionRectangleClip, IDCompositionSurface, IDCompositionTarget, IDCompositionVisual, IDCompositionVisual3};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows::Win32::Graphics::Dxgi::IDXGIDevice3;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, MonitorFromWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetForegroundWindow, HWND_TOPMOST, IDC_ARROW, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, ShowWindow, WINDOW_EX_STYLE,
    WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::page::{HEAD, Page, Room};
use crate::paint::{Gpu, Look, brush, colour, rect};

/// The panel's corners, in DIPs.
const ROUND: f32 = 12.0;
/// How far its shadow reaches, in DIPs, and how much smaller it's drawn.
const SHADE: f32 = 56.0;
const COARSE: f32 = 4.0;
/// How far under the panel its shadow's corners go, in DIPs.
const INSET: f32 = 48.0;
/// Its pieces, across and down: the corners, and the sides between them.
const SIDES: [(i32, i32); 8] = [(0, 0), (1, 0), (2, 0), (0, 1), (2, 1), (0, 2), (1, 2), (2, 2)];
/// A notch of the wheel, in DIPs.
const NOTCH: f32 = 110.0;
/// How long one page takes to show over another, in seconds.
const OVER: f32 = 0.13;

thread_local! {
    /// The wheel over the preview, in notches: across and down.
    static WHEEL: RefCell<(f32, f32)> = const { RefCell::new((0.0, 0.0)) };
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let notches = || f32::from((wparam.0 >> 16) as u16 as i16) / 120.0;
    // Shift and the wheel goes across.
    let shift = wparam.0 & 0x4 != 0;
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEWHEEL if !shift => {
            WHEEL.with(|w| w.borrow_mut().1 -= notches());
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            WHEEL.with(|w| w.borrow_mut().0 -= notches());
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            WHEEL.with(|w| w.borrow_mut().0 += notches());
            LRESULT(0)
        }
        // SAFETY: passes the message on unchanged.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Numbers that move to where they should be as if on a spring, each from
/// wherever it is and as fast as it's going.
#[derive(Clone, Copy, Debug)]
pub struct Spring<const N: usize> {
    pub at: [f32; N],
    speed: [f32; N],
    pub to: [f32; N],
    /// How stiff, from the time a swing takes, and how much it's held back (1: no swing).
    stiff: f32,
    held: f32,
}

impl<const N: usize> Spring<N> {
    pub fn new(at: [f32; N]) -> Self {
        Spring { at, speed: [0.0; N], to: at, stiff: 400.0, held: 1.0 }
    }

    pub fn aim(&mut self, to: [f32; N], seconds: f32, held: f32) {
        self.to = to;
        self.stiff = (std::f32::consts::TAU / seconds).powi(2);
        self.held = held;
    }

    pub fn jump(&mut self, to: [f32; N]) {
        self.at = to;
        self.to = to;
        self.speed = [0.0; N];
    }

    pub fn step(&mut self, dt: f32) {
        let pieces = (dt / 0.002).ceil().max(1.0);
        let dt = dt / pieces;
        let drag = 2.0 * self.held * self.stiff.sqrt();
        for _ in 0..pieces as u32 {
            for i in 0..N {
                self.speed[i] += ((self.to[i] - self.at[i]) * self.stiff - self.speed[i] * drag) * dt;
                self.at[i] += self.speed[i] * dt;
            }
        }
    }

    /// Close enough to stop, `near` being as close as can be seen.
    pub fn still(&self, near: f32) -> bool {
        (0..N).all(|i| (self.to[i] - self.at[i]).abs() < near && self.speed[i].abs() < near * 20.0)
    }
}

/// From 0 to 1 as `x` goes from `a` to `b`, soft at both ends.
fn ease(x: f32, a: f32, b: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One page on the panel.
struct Layer {
    visual: IDCompositionVisual3,
    surface: IDCompositionSurface,
    page: Page,
    /// Its size in pixels.
    size: (f32, f32),
    by: (f32, f32),
    by_to: (f32, f32),
    /// How much of it shows over the one before, 0 to 1.
    seen: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Closed,
    Open,
    Closing,
}

pub struct Stage {
    gpu: Gpu,
    dcomp: IDCompositionDesktopDevice,
    window: HWND,
    catcher: HWND,
    _target: IDCompositionTarget,
    shade: IDCompositionVisual3,
    shade_parts: Vec<IDCompositionVisual3>,
    /// The scale it was drawn for.
    shade_for: f32,
    panel: IDCompositionVisual3,
    clip: IDCompositionRectangleClip,
    back: IDCompositionVisual3,
    layers: Vec<Layer>,
    icon: IDCompositionVisual3,
    /// The icon's size in pixels: none until it's come.
    icon_size: Option<(f32, f32)>,
    look: Look,
    /// The working area the window covers, and its pixels to a DIP.
    area: RECT,
    scale: f32,
    /// The panel: left, top, width and height, in the window's pixels.
    rect: Spring<4>,
    /// How far it has grown, 0 to 1.
    grown: Spring<1>,
    /// It fades in its place, and doesn't come from or go to an item.
    fades: bool,
    pub phase: Phase,
    last: Instant,
}

/// The screen a preview opens on: the one its item is on, else the one the
/// window in front is on.
pub fn screen(at: Option<RECT>) -> (RECT, Room) {
    // SAFETY: plain queries into local structs.
    unsafe {
        let m: HMONITOR = at.map_or_else(|| MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST), |r| MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST));
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx as f32 / 96.0;
        let area = info.rcWork;
        let (w, h) = ((area.right - area.left) as f32 / scale, (area.bottom - area.top) as f32 / scale);
        (area, Room { w: (w * 0.76).round(), h: (h * 0.86 - HEAD).round().max(160.0), scale })
    }
}

impl Stage {
    pub fn new(gpu: Gpu) -> Result<Stage> {
        // SAFETY: windows of our own on this thread, and composition objects
        // of our own device.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: w!("NightSky-look"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            RegisterClassW(&class);
            let common: WINDOW_EX_STYLE = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
            let window = CreateWindowExW(common | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP, w!("NightSky-look"), w!("Quick Look"), WS_POPUP, 0, 0, 1, 1, None, None, Some(module.into()), None)?;
            let catcher = CreateWindowExW(common, w!("NightSky-look"), w!("Quick Look"), WS_POPUP, 0, 0, 1, 1, None, None, Some(module.into()), None)?;
            SetLayeredWindowAttributes(catcher, COLORREF(0), 1, LWA_ALPHA)?;
            let dcomp: IDCompositionDesktopDevice = DCompositionCreateDevice3(&gpu.d2d)?;
            let target = dcomp.CreateTargetForHwnd(window, true)?;
            let visual = || -> Result<IDCompositionVisual3> { dcomp.CreateVisual()?.cast() };
            let (root, shade, panel, back, icon) = (visual()?, visual()?, visual()?, visual()?, visual()?);
            let shade_parts = SIDES.iter().map(|_| visual()).collect::<Result<Vec<_>>>()?;
            for v in &shade_parts {
                shade.AddVisual(v, false, None::<&IDCompositionVisual>)?;
            }
            let clip = dcomp.CreateRectangleClip()?;
            clip.SetLeft2(0.0)?;
            clip.SetTop2(0.0)?;
            panel.SetClip(&clip)?;
            panel.AddVisual(&back, false, None::<&IDCompositionVisual>)?;
            let mut under: Option<&IDCompositionVisual> = None;
            for v in [&shade, &panel, &icon] {
                root.AddVisual(v, under.is_some(), under)?;
                under = Some(v);
            }
            target.SetRoot(&root)?;
            let look = Look::default();
            Ok(Stage {
                gpu,
                dcomp,
                window,
                catcher,
                _target: target,
                shade,
                shade_parts,
                shade_for: 0.0,
                panel,
                clip,
                back,
                layers: Vec::new(),
                icon,
                icon_size: None,
                look,
                area: RECT::default(),
                scale: 1.0,
                rect: Spring::new([0.0; 4]),
                grown: Spring::new([0.0]),
                fades: false,
                phase: Phase::Closed,
                last: Instant::now(),
            })
        }
    }

    pub fn set_look(&mut self, look: &Look) {
        if self.look != *look {
            self.look.clone_from(look);
            for i in 0..self.layers.len() {
                let _ = self.draw(i);
            }
        }
    }

    /// Draws onto a new surface of `w` × `h` pixels.
    fn surface(&self, w: f32, h: f32, scale: f32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<IDCompositionSurface> {
        // SAFETY: a surface of our own device.
        let surface = unsafe { self.dcomp.CreateSurface((w.max(1.0)) as u32, (h.max(1.0)) as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)? };
        paint(&surface, scale, draw)?;
        Ok(surface)
    }

    /// Shows `page`: opens with it, growing out of `from`, or puts it in
    /// place of the one that's open.
    pub fn show(&mut self, page: Page, area: RECT, scale: f32, from: Option<RECT>) -> Result<()> {
        let size = ((page.w * scale).round(), ((page.h + page.head()) * scale).round());
        let surface = self.surface(size.0, size.1, scale, |_| Ok(()))?;
        // SAFETY: composition objects of our own device.
        let visual: IDCompositionVisual3 = unsafe { self.dcomp.CreateVisual()?.cast()? };
        // SAFETY: as above.
        unsafe { visual.SetContent(&surface)? };
        self.layers.push(Layer { visual, surface, page, size, by: (0.0, 0.0), by_to: (0.0, 0.0), seen: if self.layers.is_empty() { 1.0 } else { 0.0 } });
        let i = self.layers.len() - 1;
        self.draw(i)?;
        // SAFETY: as above.
        unsafe { self.panel.AddVisual(&self.layers[i].visual, true, i.checked_sub(1).map_or(&self.back, |k| &self.layers[k].visual))? };
        let (aw, ah) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
        let to = [((aw - size.0) / 2.0).round(), ((ah - size.1) / 2.0).round(), size.0, size.1];
        self.shadow(scale)?;
        if self.phase == Phase::Closed || self.area != area {
            self.area = area;
            self.scale = scale;
            // SAFETY: a fill of our own.
            let back = self.surface(8.0, 8.0, 1.0, |dc| unsafe {
                dc.Clear(Some(&colour(self.look.back, 1.0)));
                Ok(())
            })?;
            // SAFETY: as above.
            unsafe { self.back.SetContent(&back)? };
            self.grown.jump([0.0]);
            self.rect.jump(self.small(from, to));
            self.fades = self.look.calm || from.is_none();
            if self.look.calm {
                self.rect.jump(to);
            }
            self.last = Instant::now();
        }
        self.scale = scale;
        let opening = self.phase != Phase::Open;
        self.phase = Phase::Open;
        if self.look.calm {
            self.rect.jump(to);
            self.grown.aim([1.0], 0.2, 1.0);
        } else {
            self.rect.aim(to, if opening { 0.36 } else { 0.3 }, 0.86);
            self.grown.aim([1.0], 0.34, 1.0);
        }
        self.place()?;
        // SAFETY: shows our own windows without giving them the keyboard.
        unsafe {
            self.dcomp.Commit()?;
            SetWindowPos(self.window, Some(HWND_TOPMOST), area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
            SetWindowPos(self.catcher, Some(HWND_TOPMOST), area.left + to[0] as i32, area.top + to[1] as i32, to[2] as i32, to[3] as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
        }
        Ok(())
    }

    /// Where the panel starts from, or goes back to: the item's icon, or a
    /// little smaller where it stands.
    fn small(&self, item: Option<RECT>, to: [f32; 4]) -> [f32; 4] {
        match item.map(crate::shell::icon_in) {
            Some(r) => [(r.left - self.area.left) as f32, (r.top - self.area.top) as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32],
            None => [to[0] + to[2] * 0.02, to[1] + to[3] * 0.02, to[2] * 0.96, to[3] * 0.96],
        }
    }

    /// The item's own picture, carried over as the panel grows.
    pub fn set_icon(&mut self, pixels: &[u8], w: u32, h: u32) -> Result<()> {
        let surface = self.surface(w as f32, h as f32, 1.0, |dc| {
            let b = self.gpu.bitmap(dc, pixels, w, h)?;
            // SAFETY: drawing on a context in use, with our own picture.
            unsafe {
                dc.Clear(None);
                dc.DrawBitmap(&b, None, 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
            }
            Ok(())
        })?;
        // SAFETY: composition objects of our own device.
        unsafe { self.icon.SetContent(&surface)? };
        self.icon_size = Some((w as f32, h as f32));
        Ok(())
    }

    pub fn no_icon(&mut self) {
        self.icon_size = None;
        // SAFETY: takes the picture off our own visual.
        let _ = unsafe { self.icon.SetContent(None::<&windows::core::IUnknown>) };
    }

    /// Closes it: into `to`, or where it stands, fading.
    pub fn close(&mut self, to: Option<RECT>, fades: bool) {
        if self.phase == Phase::Closed {
            return;
        }
        self.phase = Phase::Closing;
        self.fades = fades || self.look.calm || to.is_none();
        if !self.look.calm {
            let end = self.small(to.filter(|_| !self.fades), self.rect.to);
            self.rect.aim(end, 0.3, 1.0);
        }
        self.grown.aim([0.0], if self.fades { 0.18 } else { 0.28 }, 1.0);
        // SAFETY: hides our own window.
        let _ = unsafe { ShowWindow(self.catcher, SW_HIDE) };
    }

    pub fn redraw(&mut self) {
        if let Some(i) = self.layers.len().checked_sub(1) {
            let _ = self.draw(i);
            // SAFETY: shows what was drawn.
            let _ = unsafe { self.dcomp.Commit() };
        }
    }

    fn draw(&self, i: usize) -> Result<()> {
        let l = &self.layers[i];
        let scale = l.size.0 / l.page.w;
        paint(&l.surface, scale, |dc| {
            // SAFETY: drawing on a context in use.
            unsafe {
                dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                l.page.draw(&self.gpu, dc, &self.look, l.by)?;
                let (w, h) = (l.size.0 / scale, l.size.1 / scale);
                let line = 1.0 / scale;
                dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(line / 2.0, line / 2.0, w - line, h - line), radiusX: ROUND, radiusY: ROUND }, &brush(dc, self.look.edge, 0.16)?, line, None);
            }
            Ok(())
        })
    }

    /// The panel's shadow, drawn once for a screen's scale and small, as it's
    /// only a blur: its corners, and its sides, which stretch. Nothing is
    /// under the panel itself.
    fn shadow(&mut self, scale: f32) -> Result<()> {
        if self.shade_for == scale {
            return Ok(());
        }
        let s = scale / COARSE;
        let side = (SHADE + INSET) * s;
        // SAFETY: drawing with objects of our own device.
        let blurred = unsafe {
            let size = D2D_SIZE_U { width: (side * 2.0).ceil() as u32 + 2, height: (side * 2.0).ceil() as u32 + 2 };
            let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
            let dc = self.gpu.context()?;
            let shape = dc.CreateBitmap(size, None, 0, &props)?;
            let blurred = dc.CreateBitmap(size, None, 0, &props)?;
            dc.SetTarget(&shape);
            dc.BeginDraw();
            dc.Clear(None);
            dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(SHADE * s, (SHADE + 10.0) * s, INSET * 2.0 * s, INSET * 2.0 * s), radiusX: ROUND * s, radiusY: ROUND * s }, &brush(&dc, 0, 1.0)?);
            dc.EndDraw(None, None)?;
            dc.SetTarget(&blurred);
            let effect = dc.CreateEffect(&CLSID_D2D1Shadow)?;
            effect.SetInput(0, &shape, true);
            effect.SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &(15.0 * s).to_ne_bytes())?;
            dc.BeginDraw();
            dc.Clear(None);
            dc.DrawImage(&effect.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            dc.EndDraw(None, None)?;
            blurred
        };
        // Each piece's corner of the blurred box, and how much of it.
        let long = side.ceil();
        for (i, (cx, cy)) in SIDES.iter().enumerate() {
            let part = |c: i32| match c {
                0 => (0.0, long),
                1 => (side, 1.0),
                _ => (side * 2.0 - long, long),
            };
            let ((x, w), (y, h)) = (part(*cx), part(*cy));
            let surface = self.surface(w, h, 1.0, |dc| {
                // SAFETY: drawing on a context in use.
                unsafe {
                    dc.Clear(None);
                    dc.DrawImage(&blurred, Some(&Vector2 { X: 0.0, Y: 0.0 }), Some(&rect(x, y, w, h)), D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                }
                Ok(())
            })?;
            // SAFETY: composition objects of our own device.
            unsafe { self.shade_parts[i].SetContent(&surface)? };
        }
        self.shade_for = scale;
        Ok(())
    }

    /// Puts the shadow's pieces round the panel.
    fn place_shadow(&self, x: f32, y: f32, w: f32, h: f32) -> Result<()> {
        let s = self.scale;
        // Round something small it's smaller too, or its corners would meet.
        let k = (w.min(h) / (INSET * 2.0 * s)).min(1.0);
        let (out, side) = (SHADE * s * k, (SHADE + INSET) * s * k);
        let drawn = ((SHADE + INSET) * s / COARSE).ceil();
        for (v, (cx, cy)) in self.shade_parts.iter().zip(SIDES) {
            let part = |c: i32, at: f32, long: f32| match c {
                0 => (at - out, side / drawn),
                1 => (at - out + side, (long + (out - side) * 2.0).max(0.0)),
                _ => (at + long + out - side, side / drawn),
            };
            let ((px, kx), (py, ky)) = (part(cx, x, w), part(cy, y, h));
            scale(v, kx, ky, px, py)?;
        }
        Ok(())
    }

    /// Scrolls by so many notches, across and down.
    pub fn scroll(&mut self, x: f32, y: f32) {
        if let Some(l) = self.layers.last_mut().filter(|_| self.phase == Phase::Open) {
            let most = l.page.most_scroll();
            l.by_to = ((l.by_to.0 + x * NOTCH).clamp(0.0, most.0), (l.by_to.1 + y * NOTCH).clamp(0.0, most.1));
        }
    }

    /// Takes the wheel's turns since last asked.
    pub fn wheel(&mut self) {
        let (x, y) = WHEEL.with(|w| std::mem::take(&mut *w.borrow_mut()));
        if x != 0.0 || y != 0.0 {
            self.scroll(x, y);
        }
    }

    /// Whether anything is moving.
    pub fn moving(&self) -> bool {
        let scrolls = |l: &Layer| (l.by.0 - l.by_to.0).abs() > 0.1 || (l.by.1 - l.by_to.1).abs() > 0.1;
        match self.phase {
            Phase::Closed => false,
            Phase::Closing => true,
            Phase::Open => !self.rect.still(0.3) || !self.grown.still(0.002) || self.layers.len() > 1 || self.layers.iter().any(scrolls),
        }
    }

    /// Moves on to now. True when it has just closed.
    pub fn tick(&mut self) -> bool {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        self.step(dt)
    }

    fn step(&mut self, dt: f32) -> bool {
        self.rect.step(dt);
        self.grown.step(dt);
        if self.phase == Phase::Open {
            if self.rect.still(0.3) {
                self.rect.jump(self.rect.to);
            }
            if self.grown.still(0.002) {
                self.grown.jump([1.0]);
            }
        }
        if self.phase == Phase::Closing && self.grown.at[0] < 0.015 {
            self.gone();
            return true;
        }
        let top = self.layers.len().saturating_sub(1);
        if let Some(l) = self.layers.last_mut() {
            l.seen = (l.seen + dt / OVER).min(1.0);
            let k = 1.0 - (-18.0 * dt).exp();
            let near = |at: f32, to: f32| if (to - at).abs() < 0.4 { to } else { at + (to - at) * k };
            let by = (near(l.by.0, l.by_to.0), near(l.by.1, l.by_to.1));
            if by != l.by {
                l.by = by;
                let _ = self.draw(top);
            }
        }
        if self.layers.last().is_some_and(|l| l.seen >= 1.0) && top > 0 {
            for old in self.layers.drain(..top) {
                // SAFETY: takes our own visual off.
                let _ = unsafe { self.panel.RemoveVisual(&old.visual) };
            }
        }
        let _ = self.place();
        // SAFETY: hands the frame to the compositor.
        let _ = unsafe { self.dcomp.Commit() };
        false
    }

    /// Started moving after a rest: time hasn't passed for it.
    pub fn wake(&mut self) {
        self.last = Instant::now();
    }

    /// Sets every part where it is now.
    fn place(&self) -> Result<()> {
        let [x, y, w, h] = self.rect.at;
        let (w, h) = (w.max(1.0), h.max(1.0));
        let g = self.grown.at[0].clamp(0.0, 1.0);
        let (panel, content, icon) = if self.fades { (g, 1.0, 0.0) } else { (ease(g, 0.0, 0.3), ease(g, 0.12, 0.6), 1.0 - ease(g, 0.2, 0.65)) };
        let round = if self.fades { ROUND } else { 4.0 + (ROUND - 4.0) * g } * self.scale;
        // SAFETY: plain values set on our own composition objects.
        unsafe {
            self.panel.SetOffsetX2(x)?;
            self.panel.SetOffsetY2(y)?;
            self.panel.SetOpacity2(panel)?;
            self.clip.SetRight2(w)?;
            self.clip.SetBottom2(h)?;
            for set in [IDCompositionRectangleClip::SetTopLeftRadiusX2, IDCompositionRectangleClip::SetTopLeftRadiusY2, IDCompositionRectangleClip::SetTopRightRadiusX2, IDCompositionRectangleClip::SetTopRightRadiusY2] {
                set(&self.clip, round)?;
            }
            for set in [IDCompositionRectangleClip::SetBottomLeftRadiusX2, IDCompositionRectangleClip::SetBottomLeftRadiusY2, IDCompositionRectangleClip::SetBottomRightRadiusX2, IDCompositionRectangleClip::SetBottomRightRadiusY2] {
                set(&self.clip, round)?;
            }
            scale(&self.back, w / 8.0, h / 8.0, 0.0, 0.0)?;
            for l in &self.layers {
                // As large as covers the panel, its top in sight: that's where its name is.
                let k = (w / l.size.0).max(h / l.size.1);
                scale(&l.visual, k, k, (w - l.size.0 * k) / 2.0, 0.0)?;
                l.visual.SetOpacity2(content * l.seen)?;
            }
            self.place_shadow(x, y, w, h)?;
            self.shade.SetOpacity2(0.5 * if self.fades { g } else { ease(g, 0.1, 1.0) })?;
            if let Some((iw, ih)) = self.icon_size {
                let k = (w / iw).min(h / ih);
                scale(&self.icon, k, k, x + (w - iw * k) / 2.0, y + (h - ih * k) / 2.0)?;
                self.icon.SetOpacity2(icon)?;
            }
        }
        Ok(())
    }

    fn gone(&mut self) {
        self.phase = Phase::Closed;
        // SAFETY: our own windows and objects; what was drawn is given back.
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
            for l in self.layers.drain(..) {
                let _ = self.panel.RemoveVisual(&l.visual);
            }
            self.no_icon();
            let _ = self.dcomp.Commit();
            self.gpu.d2d.ClearResources(0);
            if let Ok(d) = self.gpu.dxgi.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
}

/// Sets a visual's size and place: `kx` and `ky` times its own, at (x, y).
fn scale(v: &IDCompositionVisual, kx: f32, ky: f32, x: f32, y: f32) -> Result<()> {
    // SAFETY: plain values set on our own composition object.
    unsafe { v.SetTransform2(&Matrix3x2 { M11: kx, M12: 0.0, M21: 0.0, M22: ky, M31: x, M32: y }) }
}

/// Draws on a surface, in DIPs.
fn paint(surface: &IDCompositionSurface, scale: f32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<()> {
    let mut at = POINT::default();
    // SAFETY: begun and ended here; the context draws only between the two.
    unsafe {
        let dc: ID2D1DeviceContext = surface.BeginDraw(None, &mut at)?;
        dc.SetDpi(96.0 * scale, 96.0 * scale);
        dc.SetTransform(&Matrix3x2::translation(at.x as f32 / scale, at.y as f32 / scale));
        let drawn = draw(&dc);
        surface.EndDraw()?;
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_gets_there_and_stays() {
        let mut s = Spring::new([0.0, 100.0]);
        s.aim([200.0, 0.0], 0.34, 0.86);
        let mut most = 0.0f32;
        for _ in 0..60 {
            s.step(1.0 / 60.0);
            most = most.max(s.at[0]);
        }
        assert!(s.still(0.3), "{s:?}");
        assert!(most < 203.0, "hardly past it: {most}");
        // Turned round on its way, it goes on from where it is.
        s.aim([0.0, 0.0], 0.3, 1.0);
        s.step(0.016);
        assert!(s.at[0] < 200.0 && s.at[0] > 150.0);
        // A long stall doesn't throw it.
        s.step(0.05);
        assert!(s.at[0].is_finite() && s.at[0].abs() < 210.0);
    }
}

#[cfg(test)]
#[path = "stage_live.rs"]
mod live;
