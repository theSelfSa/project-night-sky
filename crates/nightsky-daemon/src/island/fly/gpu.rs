//! The flights' graphics: a Direct3D device on the graphics card, two small
//! shaders compiled once with Windows' own compiler, and an overlay window
//! per flight, shown through DirectComposition.
//!
//! The device and shaders are kept while a window effect is on: a cold
//! device takes ~230 ms, longer than a flight lasts. They hold memory on
//! the card and nothing on the processor. The overlay and its buffers live
//! only as long as their flight.

use std::cell::Cell;
use std::time::{Duration, Instant};

use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BOX,
    D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_VIEWPORT, D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DWMWA_TRANSITIONS_FORCEDISABLED,
    DwmRegisterThumbnail, DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT_DO_NOT_WAIT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOPMOST, LWA_ALPHA, RegisterClassW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos,
    WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Interface, Result, w};

use super::genie::{ROWS, Row};

/// The shaders (`shaders/fly/fly.hlsl`), compiled by `build.rs`.
mod code {
    include!(concat!(env!("OUT_DIR"), "/fly_shaders.rs"));
}

/// What every draw is told, as the shader's `Frame` lays it out.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub target: [f32; 2],
    pub opacity: f32,
    pub progress: f32,
    pub picture: [f32; 2],
    pub corner: f32,
    pub dust: f32,
    pub place: [f32; 4],
    pub sweep: [f32; 2],
    pub cols: u32,
    pub seed: u32,
    pub drift: [f32; 2],
    pub rows: u32,
    pub pad: f32,
    /// What else the shaders do: x, the specks are shards (1: two
    /// triangles a cell, thrown out, spinning, falling); y, how far the
    /// picture is lit white (a television going off).
    pub look: [f32; 4],
}

/// A soft shadow under the picture, along the shape's rows.
#[derive(Clone, Debug)]
pub struct Shade {
    /// Its blur (pixels; it reaches three times that).
    pub blur: f32,
    /// How dark it is at most, 0 to 1.
    pub dark: f32,
    /// How far below the shape it sits (pixels).
    pub down: f32,
    /// The shape's rows, top to bottom (two at least, `ROWS` at most):
    /// each its left and right ends, in the overlay's pixels.
    pub edges: Vec<[f32; 4]>,
}

/// The rows of a plain rectangle, for its shadow.
pub fn edges_of(r: [f32; 4]) -> Vec<[f32; 4]> {
    vec![[r[0], r[1], r[2], r[1]], [r[0], r[3], r[2], r[3]]]
}

/// The device, its shaders and what they draw with.
pub struct Gpu {
    pub device: ID3D11Device,
    pub(super) context: ID3D11DeviceContext,
    /// The same device for Windows' capture.
    pub capture: IDirect3DDevice,
    dcomp: IDCompositionDevice,
    factory: IDXGIFactory2,
    genie_vs: ID3D11VertexShader,
    dust_vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    shadow_vs: ID3D11VertexShader,
    shadow_ps: ID3D11PixelShader,
    frame_cb: ID3D11Buffer,
    rows_cb: ID3D11Buffer,
    shade_cb: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    /// When a picture or an overlay was last made, until the card is put to rest.
    used: Cell<Option<Instant>>,
}

/// How long after the last picture or overlay the card is put to rest: a run
/// of flights isn't held up by it.
const REST_AFTER: Duration = Duration::from_secs(5);

impl Gpu {
    /// The device can't draw any more (a driver update or reset).
    pub fn lost(&self) -> bool {
        // SAFETY: a plain query on our own device.
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    /// The device on the graphics card, and everything drawn with it.
    pub fn new() -> Result<Self> {
        use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
        // SAFETY: COM object creation; every interface is owned by the struct.
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let device: ID3D11Device = device.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let context = context.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let dxgi: IDXGIDevice = device.cast()?;
            let capture: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let (mut genie_vs, mut dust_vs, mut ps) = (None, None, None);
            device.CreateVertexShader(code::GENIE_VS, None, Some(&mut genie_vs))?;
            device.CreateVertexShader(code::DUST_VS, None, Some(&mut dust_vs))?;
            device.CreatePixelShader(code::PS, None, Some(&mut ps))?;
            let (mut shadow_vs, mut shadow_ps) = (None, None);
            device.CreateVertexShader(code::SHADOW_VS, None, Some(&mut shadow_vs))?;
            device.CreatePixelShader(code::SHADOW_PS, None, Some(&mut shadow_ps))?;
            let buffer = |size: usize| -> Result<ID3D11Buffer> {
                let desc = D3D11_BUFFER_DESC { ByteWidth: size as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
                let mut made = None;
                device.CreateBuffer(&desc, None, Some(&mut made))?;
                made.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
            };
            let frame_cb = buffer(size_of::<Frame>())?;
            let rows_cb = buffer(ROWS * 2 * 16)?;
            let shade_cb = buffer(16 + ROWS * 16)?;
            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;
            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
            let raster_desc = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() };
            let mut raster = None;
            device.CreateRasterizerState(&raster_desc, Some(&mut raster))?;
            let fail = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
            Ok(Self {
                device,
                context,
                capture,
                dcomp,
                factory,
                genie_vs: genie_vs.ok_or_else(fail)?,
                dust_vs: dust_vs.ok_or_else(fail)?,
                ps: ps.ok_or_else(fail)?,
                shadow_vs: shadow_vs.ok_or_else(fail)?,
                shadow_ps: shadow_ps.ok_or_else(fail)?,
                frame_cb,
                rows_cb,
                shade_cb,
                sampler: sampler.ok_or_else(fail)?,
                blend: blend.ok_or_else(fail)?,
                raster: raster.ok_or_else(fail)?,
                used: Cell::new(None),
            })
        }
    }

    /// At rest: what the last flights used is given back. Direct3D only lets
    /// go of a texture or an overlay's frames once the context is flushed, and
    /// keeps what's still set on it; the driver keeps memory of its own until
    /// it's asked for. Every draw sets its own state again.
    pub(super) fn rest(&self) {
        self.used.set(None);
        // SAFETY: our own context and device, on this thread.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(d) = self.device.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice3>() {
                d.Trim();
            }
        }
    }

    /// Puts the card to rest once that's due; else how long until it is.
    pub fn rest_due(&self, now: Instant) -> Option<Duration> {
        let left = (self.used.get()? + REST_AFTER).saturating_duration_since(now);
        if left.is_zero() {
            self.rest();
            return None;
        }
        Some(left)
    }

    /// A picture of `w` x `h` copied out of a captured frame (which may be
    /// larger than what it holds), for drawing from.
    pub fn picture(&self, from: &ID3D11Texture2D, w: u32, h: u32) -> Result<Picture> {
        self.used.set(Some(Instant::now()));
        // SAFETY: a texture of our own, filled on the GPU from the frame.
        unsafe {
            let mut held = D3D11_TEXTURE2D_DESC::default();
            from.GetDesc(&mut held);
            let (w, h) = (w.min(held.Width).max(1), h.min(held.Height).max(1));
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let mut texture = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let area = D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
            self.context.CopySubresourceRegion(&texture, 0, 0, 0, 0, from, 0, Some(&area));
            // Sent now: most pictures are taken at a press and never flown, and
            // until something is sent Direct3D keeps the copy, the frame it's
            // from and the picture, some 12 MB each time (2026-12-23).
            self.context.Flush();
            let mut view = None;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Picture { view: view.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?, size: (w, h), _texture: texture })
        }
    }

    /// A picture from BGRA pixels (for checks and strips).
    #[cfg(test)]
    pub fn picture_of(&self, pixels: &[u8], w: u32, h: u32) -> Result<Picture> {
        use windows::Win32::Graphics::Direct3D11::D3D11_SUBRESOURCE_DATA;
        // SAFETY: a texture of our own, filled from `pixels`, which hold w x h x 4 bytes.
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let data = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const _, SysMemPitch: w * 4, SysMemSlicePitch: 0 };
            let mut texture = None;
            self.device.CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let mut view = None;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Picture { view: view.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?, size: (w, h), _texture: texture })
        }
    }

    /// An overlay window at `at` (screen pixels: x, y, width, height), over
    /// everything, that never takes a click or the keyboard.
    pub fn overlay(&self, at: (i32, i32, i32, i32)) -> Result<Overlay> {
        self.used.set(Some(Instant::now()));
        let (w, h) = (at.2.max(1) as u32, at.3.max(1) as u32);
        // SAFETY: window and COM object creation on this thread; all owned by the overlay.
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = w!("NightSky-fly");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(see_through), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
            let hwnd = CreateWindowExW(ex, class, w!("Project Night Sky"), WS_POPUP, at.0, at.1, w as i32, h as i32, None, None, Some(instance.into()), None)?;
            let overlay = Overlay::made(hwnd, at, self, w, h);
            if overlay.is_err() {
                let _ = DestroyWindow(hwnd);
            }
            overlay
        }
    }

    /// Clears `view` and sets up for drawing into it.
    fn begin(&self, view: &ID3D11RenderTargetView, size: (u32, u32), frame: &Frame) {
        // SAFETY: drawing with our own objects on this thread's context.
        unsafe {
            let c = &self.context;
            c.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            c.ClearRenderTargetView(view, &[0.0, 0.0, 0.0, 0.0]);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: size.0 as f32, Height: size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.RSSetState(&self.raster);
            c.OMSetBlendState(&self.blend, None, u32::MAX);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.UpdateSubresource(&self.frame_cb, 0, None, (frame as *const Frame).cast(), 0, 0);
            let buffers = [Some(self.frame_cb.clone()), Some(self.rows_cb.clone()), Some(self.shade_cb.clone())];
            c.VSSetConstantBuffers(0, Some(&buffers));
            c.PSSetConstantBuffers(0, Some(&buffers));
        }
    }

    /// Draws `shade`, if any of it shows.
    fn shadow(&self, shade: Option<&Shade>) {
        let Some(shade) = shade.filter(|s| s.dark > 0.0 && s.blur > 0.0 && s.edges.len() >= 2) else { return };
        let n = shade.edges.len().min(ROWS);
        let mut data = [[0.0f32; 4]; ROWS + 1];
        data[0] = [shade.blur, shade.dark, shade.down, n as f32];
        data[1..=n].copy_from_slice(&shade.edges[..n]);
        // SAFETY: drawing with our own objects on this thread's context.
        unsafe {
            let c = &self.context;
            c.UpdateSubresource(&self.shade_cb, 0, None, data.as_ptr().cast(), 0, 0);
            c.VSSetShader(&self.shadow_vs, None);
            c.PSSetShader(&self.shadow_ps, None);
            c.Draw(((n + 1) * 3 * 6) as u32, 0);
        }
    }

    /// Draws one frame into `target`: cleared, the shadow if there's one,
    /// then the Genie's rows or the Dissolve's specks of `picture`.
    pub fn draw(&self, view: &ID3D11RenderTargetView, size: (u32, u32), picture: &Picture, frame: &Frame, how: Draw, shade: Option<&Shade>) {
        self.begin(view, size, frame);
        self.shadow(shade);
        // SAFETY: drawing with our own objects on this thread's context.
        unsafe {
            let c = &self.context;
            c.PSSetShader(&self.ps, None);
            c.PSSetShaderResources(0, Some(&[Some(picture.view.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            match how {
                Draw::Rows(rows) => {
                    let mut lines = [[0.0f32; 4]; ROWS * 2];
                    for (i, r) in rows.iter().enumerate() {
                        lines[i * 2] = [r.left.0, r.left.1, r.right.0, r.right.1];
                        lines[i * 2 + 1] = [r.left_uv.0, r.left_uv.1, r.right_uv.0, r.right_uv.1];
                    }
                    c.UpdateSubresource(&self.rows_cb, 0, None, lines.as_ptr().cast(), 0, 0);
                    c.VSSetShader(&self.genie_vs, None);
                    c.Draw(((ROWS - 1) * 6) as u32, 0);
                }
                Draw::Dust => {
                    c.VSSetShader(&self.dust_vs, None);
                    let each = if frame.look[0] > 0.5 { 2 } else { 1 };
                    c.DrawInstanced(6, frame.cols * frame.rows * each, 0, 0);
                }
            }
        }
    }

    /// A captured texture's pixels, `w` x `h` of it (for checks).
    #[cfg(test)]
    pub fn read_back(&self, from: &ID3D11Texture2D, w: u32, h: u32) -> Vec<u8> {
        use windows::Win32::Graphics::Direct3D11::{D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING};
        // SAFETY: a staging texture of our own, read within its row pitch and unmapped.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            from.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging)).unwrap();
            let staging: ID3D11Texture2D = staging.unwrap();
            self.context.CopyResource(&staging, from);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let (w, h) = (w.min(desc.Width), h.min(desc.Height));
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), w as usize * 4));
            }
            self.context.Unmap(&staging, 0);
            out
        }
    }

    /// Draws into an off-screen picture and reads it back (for checks and strips).
    #[cfg(test)]
    pub fn draw_off_screen(&self, size: (u32, u32), picture: &Picture, frame: &Frame, how: Draw, shade: Option<&Shade>) -> Vec<u8> {
        use windows::Win32::Graphics::Direct3D11::{D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING};
        // SAFETY: textures of our own; the mapped one is read within its row pitch and unmapped.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: windows::Win32::Graphics::Direct3D11::D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let mut target = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut target)).unwrap();
            let target: ID3D11Texture2D = target.unwrap();
            let mut view = None;
            self.device.CreateRenderTargetView(&target, None, Some(&mut view)).unwrap();
            self.draw(&view.unwrap(), size, picture, frame, how, shade);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging)).unwrap();
            let staging: ID3D11Texture2D = staging.unwrap();
            self.context.CopyResource(&staging, &target);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let mut out = Vec::with_capacity((size.0 * size.1 * 4) as usize);
            for y in 0..size.1 as usize {
                out.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), size.0 as usize * 4));
            }
            self.context.Unmap(&staging, 0);
            out
        }
    }
}

/// What a frame draws.
#[derive(Clone, Copy)]
pub enum Draw<'a> {
    Rows(&'a [Row; ROWS]),
    Dust,
}

/// A window's picture on the graphics card.
pub struct Picture {
    view: ID3D11ShaderResourceView,
    pub size: (u32, u32),
    pub(super) _texture: ID3D11Texture2D,
}

unsafe extern "system" fn see_through(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    // SAFETY: passing on a message for our own window.
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

/// A flight's own window, over everything: a swapchain for the Genie and
/// the Dissolve, and a DWM thumbnail of the window for the first frames.
pub struct Overlay {
    pub hwnd: HWND,
    /// Where it is on screen, and its size.
    pub at: (i32, i32, i32, i32),
    swapchain: IDXGISwapChain1,
    view: ID3D11RenderTargetView,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    thumb: isize,
    shown: bool,
    /// How long the last frame took to draw, to put up, and to place the
    /// thumbnail, in ms.
    pub took: std::cell::Cell<[f32; 3]>,
    /// Frames not put up because DWM still held every buffer.
    pub skipped: std::cell::Cell<u32>,
}

impl Overlay {
    fn made(hwnd: HWND, at: (i32, i32, i32, i32), gpu: &Gpu, w: u32, h: u32) -> Result<Self> {
        // SAFETY: COM objects for our own window; all owned by the overlay.
        unsafe {
            SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 255, LWA_ALPHA)?;
            let off = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&off as *const windows::core::BOOL).cast(), size_of::<windows::core::BOOL>() as u32);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                // Three, so one is free to draw in while DWM holds the one up and
                // the one queued.
                BufferCount: 3,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swapchain = gpu.factory.CreateSwapChainForComposition(&gpu.device, &desc, None)?;
            let buffer: ID3D11Texture2D = swapchain.GetBuffer(0)?;
            let mut view = None;
            gpu.device.CreateRenderTargetView(&buffer, None, Some(&mut view))?;
            let target = gpu.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = gpu.dcomp.CreateVisual()?;
            visual.SetContent(&swapchain)?;
            target.SetRoot(&visual)?;
            gpu.dcomp.Commit()?;
            Ok(Self { hwnd, at, swapchain, view: view.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?, _target: target, _visual: visual, thumb: 0, shown: false, took: Default::default(), skipped: Default::default() })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.at.2.max(1) as u32, self.at.3.max(1) as u32)
    }

    /// Shows it, over everything, without taking anything from the window in front.
    pub fn show(&mut self) {
        if self.shown {
            return;
        }
        // SAFETY: our own window.
        let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), self.at.0, self.at.1, self.at.2, self.at.3, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        self.shown = true;
    }

    /// Puts a DWM thumbnail of `source` on it: DWM draws it, so it shows at
    /// once, with no picture taken.
    pub fn thumbnail(&mut self, source: isize) -> bool {
        if self.thumb != 0 {
            return true;
        }
        // SAFETY: a thumbnail of another window onto our own; unregistered on drop.
        match unsafe { DwmRegisterThumbnail(self.hwnd, HWND(source as *mut _)) } {
            Ok(thumb) => {
                self.thumb = thumb;
                true
            }
            Err(_) => false,
        }
    }

    /// Where the thumbnail shows (overlay pixels), which part of the source
    /// window it shows (the source's own pixels, from its top left), and how
    /// much of it shows; none hides it.
    pub fn place_thumbnail(&self, at: Option<(RECT, RECT, f32)>) {
        if self.thumb == 0 {
            return;
        }
        let props = match at {
            Some((dest, source, opacity)) => DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: dest,
                rcSource: source,
                opacity: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
            },
            None => DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: false.into(), ..Default::default() },
        };
        let t = std::time::Instant::now();
        // SAFETY: our own thumbnail.
        let _ = unsafe { DwmUpdateThumbnailProperties(self.thumb, &props) };
        self.note(2, t);
    }

    /// Draws a frame and puts it up.
    pub fn draw(&self, gpu: &Gpu, picture: &Picture, frame: &Frame, how: Draw, shade: Option<&Shade>) {
        let t = std::time::Instant::now();
        gpu.draw(&self.view, self.size(), picture, frame, how, shade);
        self.note(0, t);
        self.present();
    }

    /// Puts up only a shadow (under the thumbnail, which DWM draws over it).
    pub fn draw_shadow(&self, gpu: &Gpu, shade: &Shade) {
        let size = self.size();
        let frame = Frame { target: [size.0 as f32, size.1 as f32], ..Default::default() };
        let t = std::time::Instant::now();
        gpu.begin(&self.view, size, &frame);
        gpu.shadow(Some(shade));
        self.note(0, t);
        self.present();
    }

    /// Puts the frame drawn up, never waiting: when DWM is behind (it misses
    /// a refresh composing a whole screen of overlay and thumbnail) and
    /// holds every buffer, a wait here held the thread for a refresh or two,
    /// the long frames seen; this frame is skipped instead, and the next
    /// draws where the motion is by then.
    fn present(&self) {
        let t = std::time::Instant::now();
        // SAFETY: our own swapchain.
        let put = unsafe { self.swapchain.Present(0, DXGI_PRESENT_DO_NOT_WAIT) };
        if put == windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING {
            self.skipped.set(self.skipped.get() + 1);
        }
        self.note(1, t);
    }

    fn note(&self, part: usize, since: std::time::Instant) {
        let mut took = self.took.get();
        took[part] = since.elapsed().as_secs_f32() * 1000.0;
        self.took.set(took);
    }

}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: our own thumbnail and window.
        unsafe {
            if self.thumb != 0 {
                let _ = DwmUnregisterThumbnail(self.thumb);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
