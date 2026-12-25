//! What a window is drawn on: frames handed to the compositor, so a frame is
//! whole or not there, and under the window's children, where the box for
//! typing is.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice1, IDXGIFactory2, IDXGISurface, IDXGISwapChain1};
use windows::core::{Interface, Result};

use crate::draw::Painter;

/// The compositor, for all windows.
pub struct Compositor {
    device: IDCompositionDevice,
    factory: IDXGIFactory2,
}

impl Compositor {
    pub fn new(p: &Painter) -> Result<Compositor> {
        // SAFETY: made from our own graphics device.
        unsafe {
            // One frame ahead at most: what's on screen is what you last did.
            let _ = p.gpu.dxgi.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1);
            Ok(Compositor { device: DCompositionCreateDevice(&p.gpu.dxgi)?, factory: p.gpu.dxgi.GetAdapter()?.GetParent()? })
        }
    }
}

pub struct Stage {
    swap: IDXGISwapChain1,
    target: Option<ID2D1Bitmap1>,
    size: (u32, u32),
    /// The compositor lets go of the picture with these.
    _root: (IDCompositionTarget, IDCompositionVisual),
}

impl Stage {
    pub fn new(c: &Compositor, p: &Painter, window: HWND, size: (u32, u32)) -> Result<Stage> {
        let size = (size.0.max(1), size.1.max(1));
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        // SAFETY: our own window and devices.
        unsafe {
            let swap = c.factory.CreateSwapChainForComposition(&p.gpu.dxgi, &desc, None)?;
            let target = c.device.CreateTargetForHwnd(window, false)?;
            let visual = c.device.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            c.device.Commit()?;
            Ok(Stage { swap, target: None, size, _root: (target, visual) })
        }
    }

    /// Draws a frame of `size` and hands it over. Waits for the screen when
    /// the last one hasn't been shown yet.
    pub fn draw(&mut self, p: &mut Painter, size: (u32, u32), draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let size = (size.0.max(1), size.1.max(1));
        // SAFETY: draws on our own frames; nothing holds one while they change size.
        unsafe {
            if size != self.size {
                p.dc.SetTarget(None);
                self.target = None;
                self.swap.ResizeBuffers(0, size.0, size.1, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                self.size = size;
            }
            let target = match &self.target {
                Some(t) => t.clone(),
                None => {
                    let surface: IDXGISurface = self.swap.GetBuffer(0)?;
                    let props = D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                        ..Default::default()
                    };
                    let t = p.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
                    self.target = Some(t.clone());
                    t
                }
            };
            p.dc.SetTarget(&target);
            p.dc.BeginDraw();
            draw(p);
            let drawn = p.dc.EndDraw(None, None);
            p.dc.SetTarget(None);
            drawn?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}
