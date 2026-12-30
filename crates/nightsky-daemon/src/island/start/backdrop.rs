//! Start's stage: a window the size of the screen behind Start's own, over the
//! apps and under the dock and the island, that dims what's behind in the
//! theme's tint and, with Windows' transparency effects on, blurs it. So every
//! gap between Start's modules, and every frame of its open and close, sits on
//! one quiet stage, not over the words of the app in front.
//!
//! It never takes the keyboard; a click on it puts Start away, as a click
//! anywhere outside Start always has. It fades in as Start opens and out as
//! it closes, on Start's own frames; in Calm it's simply there, or gone.

use nightsky_theme::{Theme, luminance};
use windows::Win32::Foundation::HWND;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionColorBrush, Compositor, ContainerVisual, SpriteVisual};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::core::{Interface, w};

use super::super::kit::{ease_in, ease_out};
use super::super::motion::{BACKDROP_IN_MS, BACKDROP_OUT_MS};
use super::super::surface::hide_window;

/// How strong the dim is over a dark theme's stage, and over a light one's.
const DIM_DARK: f32 = 0.60;
const DIM_LIGHT: f32 = 0.45;
const DIM_GLASS: f32 = 0.35;

/// The tint the stage dims with in `theme`, and how strongly: the colour
/// its screens show text on, at 60% (45% for a light theme's paper), and
/// about a third of that under glass.
pub(crate) fn tint(theme: &Theme) -> (u32, f32) {
    let c = theme.screen;
    let dim = if luminance(c) > 0.5 { DIM_LIGHT } else { DIM_DARK };
    // Glass over it does its own holding back.
    (c, if theme.glass.is_some() { dim * DIM_GLASS } else { dim })
}

/// How far in the stage is `ms` (real time) after Start began to open, or
/// (`closing`) to close: eased out as it comes, eased in as it goes.
pub(crate) fn shown(ms: f32, closing: bool) -> f32 {
    if closing { 1.0 - ease_in(ms / BACKDROP_OUT_MS) } else { ease_out(ms / BACKDROP_IN_MS) }
}

/// The stage's window and what Windows' compositor shows in it.
pub(crate) struct Backdrop {
    hwnd: HWND,
    compositor: Compositor,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    /// The desktop as Windows blurs it, while transparency effects are on.
    blur: Option<SpriteVisual>,
    dim: CompositionColorBrush,
    /// What it was last told: its opacity, and whether it shows.
    opacity: f32,
    pub(crate) shown: bool,
}

impl Backdrop {
    /// Made hidden, the first time Start opens.
    pub(crate) fn new() -> windows::core::Result<Self> {
        use windows_numerics::Vector2 as V2;
        let hwnd = super::super::windows::backdrop_window(w!("NightSky-start-stage"))?;
        let compositor = Compositor::new()?;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: our own window, on the thread that owns it.
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, true)? };
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 })?;
        root.SetOpacity(0.0)?;
        let dim = compositor.CreateColorBrushWithColor(windows::UI::Color { A: 0, R: 0, G: 0, B: 0 })?;
        let face = compositor.CreateSpriteVisual()?;
        face.SetBrush(&dim)?;
        face.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 })?;
        root.Children()?.InsertAtTop(&face)?;
        target.SetRoot(&root)?;
        let mut made = Self { hwnd, compositor, _target: target, root, blur: None, dim, opacity: 0.0, shown: false };
        made.blurred(nightsky_win::system::see_through());
        Ok(made)
    }

    /// The stage blurs what's behind it, or stops, as Windows' transparency
    /// effects are now.
    fn blurred(&mut self, on: bool) {
        if on == self.blur.is_some() {
            return;
        }
        if !on {
            if let (Some(b), Ok(children)) = (self.blur.take(), self.root.Children()) {
                let _ = children.Remove(&b);
            }
            return;
        }
        let made = (|| -> windows::core::Result<SpriteVisual> {
            use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
            let yes = windows::core::BOOL(1);
            // SAFETY: sets one attribute of our own window from a local value.
            let _ = unsafe { DwmSetWindowAttribute(self.hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&yes as *const windows::core::BOOL).cast(), size_of::<windows::core::BOOL>() as u32) };
            let blur = self.compositor.CreateSpriteVisual()?;
            blur.SetBrush(&self.compositor.CreateHostBackdropBrush()?)?;
            blur.SetRelativeSizeAdjustment(windows_numerics::Vector2 { X: 1.0, Y: 1.0 })?;
            self.root.Children()?.InsertAtBottom(&blur)?;
            Ok(blur)
        })();
        match made {
            Ok(b) => self.blur = Some(b),
            Err(e) => crate::log::warn(format!("Start's stage can't blur: {e}")),
        }
    }

    /// Shown over `(x, y, w, h)` (the screen, in pixels), unseen until it's
    /// faded in, just under `under` (the island) where there is one, so the
    /// island and the dock stay over it; dimmed in `theme`'s tint.
    pub(crate) fn show(&mut self, (x, y, w, h): (i32, i32, i32, i32), under: Option<HWND>, theme: &Theme) {
        use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow};
        self.blurred(nightsky_win::system::see_through());
        let (c, a) = tint(theme);
        let _ = self.dim.SetColor(windows::UI::Color { A: (a * 255.0).round() as u8, R: (c >> 16) as u8, G: (c >> 8) as u8, B: c as u8 });
        self.fade(0.0);
        // SAFETY: our own window; only its place, size and order change.
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            if let Some(island) = under {
                let _ = SetWindowPos(self.hwnd, Some(island), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.shown = true;
    }

    /// How far it has faded in, 0 to 1.
    pub(crate) fn fade(&mut self, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity != self.opacity {
            self.opacity = opacity;
            let _ = self.root.SetOpacity(opacity);
        }
    }

    #[cfg(test)]
    pub(crate) fn opacity(&self) -> f32 {
        self.opacity
    }

    /// It blurs what's behind it.
    #[cfg(test)]
    pub(crate) fn blurs(&self) -> bool {
        self.blur.is_some()
    }

    pub(crate) fn hide(&mut self) {
        if self.shown {
            self.fade(0.0);
            hide_window(self.hwnd);
            self.shown = false;
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        // SAFETY: our own window.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.hwnd) };
    }
}
