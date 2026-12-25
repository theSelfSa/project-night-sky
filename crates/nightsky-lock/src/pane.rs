//! One screen of it: a window, what Direct2D draws into, and the design; and,
//! where the wallpaper goes on moving, a second window under it with that.

use std::time::{Duration, Instant};

use nightsky_lockart::{Design, Facts, Ground, Layers, Moment, Next, Pixels, Reveal, Scene};
use nightsky_paint::Gpu;
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, HWND, LPARAM, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, ID2D1DeviceContext};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, DCompositionWaitForCompositorClock, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dwm::{DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISurface, IDXGISwapChain2};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowRect, HWND_TOPMOST, MONITORINFOF_PRIMARY, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, Interface, PCWSTR, Result};

/// A screen, in real pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// x, y, width, height.
    pub at: (i32, i32, i32, i32),
    pub main: bool,
}

/// Every screen, the main one first.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: `out` is the list below, alive for the whole call.
        unsafe {
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let r = info.rcMonitor;
                (*(out.0 as *mut Vec<Screen>)).push(Screen { at: (r.left, r.top, r.right - r.left, r.bottom - r.top), main: info.dwFlags & MONITORINFOF_PRIMARY != 0 });
            }
        }
        true.into()
    }
    let mut out: Vec<Screen> = Vec::new();
    // SAFETY: the list outlives the call, which runs `each` on this thread.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut out as isize)) };
    out.retain(|s| s.at.2 > 0 && s.at.3 > 0);
    out.sort_by_key(|s| !s.main);
    out
}

/// The graphics device and what puts pictures into windows.
pub struct Card {
    gpu: Gpu,
    dcomp: IDCompositionDevice,
}

/// Waits until the screens are about to be drawn again, or for `most` when
/// nothing is, as with the display off. The swap chain's own handle can't tell:
/// on one laptop's graphics card it let 5,000 pictures a second through.
pub fn turn(most: Duration) {
    // SAFETY: a wait on nothing else.
    let ended = unsafe { DCompositionWaitForCompositorClock(None, most.as_millis() as u32) };
    if ended != WAIT_OBJECT_0.0 && ended != WAIT_TIMEOUT.0 {
        // Windows couldn't: a little under a 60 Hz screen's own time.
        std::thread::sleep(Duration::from_millis(15));
    }
}

impl Card {
    pub fn new() -> Result<Card> {
        let gpu = Gpu::new()?;
        // SAFETY: a device of our own.
        let dcomp = unsafe { DCompositionCreateDevice(&gpu.dxgi) }?;
        Ok(Card { gpu, dcomp })
    }
}

/// A window of our own, gone when this is.
struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made on this thread, destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct Waiter(HANDLE);

impl Drop for Waiter {
    fn drop(&mut self) {
        // SAFETY: the swap chain gave us this handle to close.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Window {
    /// Hidden. `through`: every key, click and touch goes to Windows, as if it
    /// weren't there.
    fn new(class: PCWSTR, (x, y, w, h): (i32, i32, i32, i32), through: bool) -> Result<Window> {
        let through = if through { WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE } else { WINDOW_EX_STYLE(0) };
        // SAFETY: a window made on this thread and owned here.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | through;
            CreateWindowExW(style, class, windows::core::w!("Project Night Sky lock screen"), WS_POPUP, x, y, w, h, None, None, Some(module.into()), None).map(Window)
        }
    }

    /// On the screen, above everything.
    fn raise(&self) {
        // SAFETY: our own window.
        let _ = unsafe { SetWindowPos(self.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    }

    fn hide(&self) {
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }
}

/// What Direct2D draws into, in a window.
struct Surface {
    dc: ID2D1DeviceContext,
    _visual: IDCompositionVisual,
    _target: IDCompositionTarget,
    swap: IDXGISwapChain2,
    ready: Waiter,
    see_through: bool,
}

impl Surface {
    fn new(card: &Card, window: &Window, (w, h): (u32, u32), see_through: bool) -> Result<Surface> {
        let (swap_alpha, alpha) = if see_through { (DXGI_ALPHA_MODE_PREMULTIPLIED, D2D1_ALPHA_MODE_PREMULTIPLIED) } else { (DXGI_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_IGNORE) };
        // SAFETY: COM objects made on this thread and owned here.
        unsafe {
            let factory: IDXGIFactory2 = card.gpu.dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: swap_alpha,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let swap: IDXGISwapChain2 = factory.CreateSwapChainForComposition(&card.gpu.dxgi, &desc, None)?.cast()?;
            swap.SetMaximumFrameLatency(1)?;
            let ready = Waiter(swap.GetFrameLatencyWaitableObject());
            let dc = card.gpu.context()?;
            let surface: IDXGISurface = swap.GetBuffer(0)?;
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha };
            let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, ..Default::default() };
            let into = dc.CreateBitmapFromDxgiSurface(&surface, Some(&how))?;
            dc.SetTarget(&into);
            dc.SetDpi(96.0, 96.0);
            let target = card.dcomp.CreateTargetForHwnd(window.0, true)?;
            let visual = card.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            card.dcomp.Commit()?;
            Ok(Surface { dc, _visual: visual, _target: target, swap, ready, see_through })
        }
    }

    /// Draws a picture and shows it; none when Windows isn't ready for another.
    fn draw<T>(&self, with: impl FnOnce(&ID2D1DeviceContext) -> Result<T>) -> Result<Option<T>> {
        // SAFETY: our own objects on this thread.
        unsafe {
            if WaitForSingleObject(self.ready.0, 0) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            self.dc.BeginDraw();
            if self.see_through {
                self.dc.Clear(None);
            }
            let drawn = with(&self.dc);
            self.dc.EndDraw(None, None)?;
            let drawn = drawn?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()?;
            Ok(Some(drawn))
        }
    }
}

/// The user's wallpaper under the design: its still, and over that Windows'
/// own live picture of the desktop, while that may be seen. Taking the live
/// picture away is all it ever needs to fall back.
struct Behind {
    // In the order they must go: the picture before the window it's in.
    _still: Surface,
    live: Option<isize>,
    seen: u8,
    window: Window,
    size: (i32, i32),
    /// The screen's place in the desktop, which is all screens'.
    from: (i32, i32, i32, i32),
}

impl Drop for Behind {
    fn drop(&mut self) {
        self.let_go();
    }
}

impl Behind {
    fn new(card: &Card, class: PCWSTR, screen: &Screen, through: bool, still: &Pixels) -> Result<Behind> {
        let window = Window::new(class, screen.at, through)?;
        let (w, h) = (screen.at.2, screen.at.3);
        let surface = Surface::new(card, &window, (w as u32, h as u32), false)?;
        surface.draw(|dc| {
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE };
            let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
            // Over the whole screen from its middle, as the designs lay it.
            let k = (w as f32 / still.w as f32).max(h as f32 / still.h as f32);
            let (pw, ph) = (still.w as f32 * k, still.h as f32 * k);
            let (x, y) = ((w as f32 - pw) * 0.5, (h as f32 - ph) * 0.5);
            // SAFETY: the pixels were checked to be as many as the size says.
            unsafe {
                let bmp = dc.CreateBitmap(D2D_SIZE_U { width: still.w, height: still.h }, Some(still.bgra.as_ptr().cast()), still.w * 4, &how)?;
                dc.DrawBitmap(&bmp, Some(&D2D_RECT_F { left: x, top: y, right: x + pw, bottom: y + ph }), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
            }
            Ok(())
        })?;
        let from = if through { screen.at } else { screens().first().map_or(screen.at, |s| s.at) };
        Ok(Behind { _still: surface, live: None, seen: 0, window, size: (w, h), from })
    }

    /// How much of the live picture shows, 0 to 1.
    fn show(&mut self, desktop: HWND, much: f32) -> Result<()> {
        let much = (much.clamp(0.0, 1.0) * 255.0).round() as u8;
        if much == 0 {
            self.let_go();
            return Ok(());
        }
        if self.live.is_some() && much == self.seen {
            return Ok(());
        }
        // SAFETY: Windows' picture of its desktop in a window of our own.
        unsafe {
            let live = match self.live {
                Some(l) => l,
                None => {
                    let l = DwmRegisterThumbnail(self.window.0, desktop)?;
                    self.live = Some(l);
                    l
                }
            };
            let mut all = RECT::default();
            GetWindowRect(desktop, &mut all)?;
            let (x, y, w, h) = (self.from.0 - all.left, self.from.1 - all.top, self.from.2, self.from.3);
            if x < 0 || y < 0 || x + w > all.right - all.left || y + h > all.bottom - all.top {
                self.let_go();
                return Err(E_FAIL.into());
            }
            let how = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT { left: 0, top: 0, right: self.size.0, bottom: self.size.1 },
                rcSource: RECT { left: x, top: y, right: x + w, bottom: y + h },
                opacity: much,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
            };
            DwmUpdateThumbnailProperties(live, &how)?;
        }
        self.seen = much;
        Ok(())
    }

    fn let_go(&mut self) {
        if let Some(l) = self.live.take() {
            // SAFETY: registered here, let go once.
            let _ = unsafe { DwmUnregisterThumbnail(l) };
        }
        self.seen = 0;
    }
}

pub struct Pane {
    pub main: bool,
    // In the order they must go: the picture before the window it's in.
    scene: Scene,
    surface: Surface,
    window: Window,
    behind: Option<Behind>,
}

impl Pane {
    /// Made hidden: it shows once it has a picture. `through`: every key, click
    /// and touch goes to Windows, as if it weren't there.
    pub fn new(card: &Card, class: PCWSTR, screen: &Screen, through: bool, design: Design, layers: &Layers) -> Result<Pane> {
        let size = (screen.at.2 as u32, screen.at.3 as u32);
        let still = layers.back.as_ref().filter(|p| layers.ground == Ground::Clear && screen.main && p.sound());
        let behind = still.map(|p| Behind::new(card, class, screen, through, p)).transpose()?;
        let window = Window::new(class, screen.at, through)?;
        let surface = Surface::new(card, &window, size, behind.is_some())?;
        // Only the main screen has a window under it to see through to.
        let solid;
        let layers = if layers.ground == Ground::Clear && behind.is_none() {
            solid = Layers { ground: Ground::Wallpaper, ..layers.clone() };
            &solid
        } else {
            layers
        };
        let scene = Scene::new(&surface.dc, design, size, layers)?;
        Ok(Pane { main: screen.main, scene, surface, window, behind })
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }

    pub fn opening_seconds(&self, still: bool) -> f32 {
        self.scene.opening_seconds(still)
    }

    pub fn showing_seconds(&self, still: bool) -> f32 {
        self.scene.showing_seconds(still)
    }

    /// Draws and shows a picture: when the next is due, and how long this one
    /// took. None when Windows isn't ready for another, which never waits.
    pub fn draw(&mut self, facts: &Facts, at: &Moment) -> Result<Option<(Next, f32)>> {
        let began = Instant::now();
        let scene = &mut self.scene;
        let next = self.surface.draw(|dc| scene.draw(dc, facts, at))?;
        Ok(next.map(|n| (n, began.elapsed().as_secs_f32() * 1000.0)))
    }

    /// Whether the wallpaper can go on moving behind this one.
    pub fn sees_through(&self) -> bool {
        self.behind.is_some()
    }

    /// How much of the desktop's live picture shows behind it, 0 to 1.
    pub fn live(&mut self, desktop: HWND, much: f32) -> Result<()> {
        self.behind.as_mut().map_or(Ok(()), |b| b.show(desktop, much))
    }

    /// The live picture goes, at once.
    pub fn no_live(&mut self) {
        if let Some(b) = &mut self.behind {
            b.let_go();
        }
    }

    /// On the screen, above everything.
    pub fn raise(&self) {
        if let Some(b) = &self.behind {
            b.window.raise();
        }
        self.window.raise();
    }

    pub fn hide(&self) {
        self.window.hide();
        if let Some(b) = &self.behind {
            b.window.hide();
        }
    }
}

/// One screen of the way in: a see-through window with the PIN page's picture,
/// which opens onto the desktop. Never in the way of a click.
pub struct Way {
    // In the order they must go: the picture before the window it's in.
    reveal: Reveal,
    surface: Surface,
    window: Window,
}

impl Way {
    /// Made hidden, with its first picture drawn.
    pub fn new(card: &Card, class: PCWSTR, screen: &Screen, design: Design, layers: &Layers) -> Result<Way> {
        let size = (screen.at.2 as u32, screen.at.3 as u32);
        let window = Window::new(class, screen.at, true)?;
        let surface = Surface::new(card, &window, size, true)?;
        let reveal = Reveal::new(&surface.dc, design, size, layers)?;
        let way = Way { reveal, surface, window };
        // A picture Windows wasn't ready for would leave the desktop bare.
        if way.draw(0.0, false)?.is_none() { Err(E_FAIL.into()) } else { Ok(way) }
    }

    pub fn seconds(&self, still: bool) -> f32 {
        self.reveal.seconds(still)
    }

    /// `t` seconds in; how long it took to draw, or none when Windows isn't
    /// ready for another.
    pub fn draw(&self, t: f32, still: bool) -> Result<Option<f32>> {
        let began = Instant::now();
        let drawn = self.surface.draw(|dc| {
            self.reveal.draw(dc, t, still);
            Ok(())
        })?;
        Ok(drawn.map(|()| began.elapsed().as_secs_f32() * 1000.0))
    }

    pub fn raise(&self) {
        self.window.raise();
    }
}
