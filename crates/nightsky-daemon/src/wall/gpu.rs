//! The wallpaper's graphics: a Direct3D device on the graphics card, Project Night Sky's
//! own transitions' pixel shaders compiled when Project Night Sky was built (one per
//! transition, made ready the first time each plays), and the paper's frames
//! on each screen's desktop-layer window, through DirectComposition.
//!
//! Frames never run on the software renderer: a full-screen transition costs
//! 57–266 ms a frame there. Without a graphics card the picture changes at
//! once. Tests use the software renderer (WARP) for exactness.

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_BUFFER_DESC, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIEWPORT, D3D11CreateDevice, ID3D11Buffer,
    ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_ERROR_WAS_STILL_DRAWING, DXGI_PRESENT_DO_NOT_WAIT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::{Interface, Result};

use super::mask::{Mask, Subject};
use super::shaders;

fn fail() -> windows::core::Error {
    windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
}

/// What every transition is told, laid out as the prelude's `Uniforms`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Uniforms {
    /// progress, screen width / height, seed, seconds since the start
    pub head: [f32; 4],
    pub from_place: [f32; 4],
    pub to_place: [f32; 4],
    pub from_fill: [f32; 4],
    pub to_fill: [f32; 4],
    pub screen: [f32; 4],
    /// canvas width, height (pixels), judder (pixels), island form
    pub canvas: [f32; 4],
    /// origin (canvas fractions), axis
    pub origin: [f32; 4],
    pub tint: [f32; 4],
    pub edge: [f32; 4],
    pub flash: [f32; 4],
    /// own_from, own_to, opacity, tiles (1 from, 2 to)
    pub own: [f32; 4],
    /// grain, scanlines, outline width, glitch
    pub look: [f32; 4],
    /// the old and new pictures have a subject mask (1) or not (0)
    pub masks: [f32; 4],
    /// the new picture's subject: centre (canvas fractions), spread (canvas heights), 1 when known
    pub subject: [f32; 4],
}

impl Uniforms {
    /// A screen of `size` that is the whole canvas, both pictures ours and
    /// filling it, at `progress`.
    pub fn whole(size: (u32, u32), progress: f32) -> Self {
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        Self {
            head: [progress, w / h, 0.37, 0.0],
            from_place: [0.0, 0.0, 1.0, 1.0],
            to_place: [0.0, 0.0, 1.0, 1.0],
            from_fill: [0.0, 0.0, 0.0, 1.0],
            to_fill: [0.0, 0.0, 0.0, 1.0],
            screen: [0.0, 0.0, 1.0, 1.0],
            canvas: [w, h, 0.0, 0.0],
            origin: [0.5, 0.5, 1.0, 0.0],
            tint: [1.0, 0.7, 0.3, 1.0],
            edge: [1.0, 1.0, 1.0, 1.0],
            flash: [1.0, 1.0, 1.0, 1.0],
            own: [1.0, 1.0, 1.0, 0.0],
            look: [0.0, 0.0, 1.4, 0.0],
            masks: [0.0; 4],
            subject: [0.0; 4],
        }
    }
}

/// A picture on the graphics card, and its subject when it has one. A clone
/// is another reference to the same texture.
#[derive(Clone)]
pub struct Picture {
    view: ID3D11ShaderResourceView,
    texture: ID3D11Texture2D,
    pub size: (u32, u32),
    mask: Option<ID3D11ShaderResourceView>,
    subject: Option<Subject>,
}

/// The uniforms with what the pictures bring: whether each has a mask, and
/// where the new one's subject is on the canvas (placed as its picture is).
pub fn with_masks(u: &Uniforms, from: Option<&Picture>, to: Option<&Picture>) -> Uniforms {
    masked(u, from.is_some_and(|p| p.mask.is_some()), to.and_then(|p| p.mask.as_ref().and(p.subject)))
}

fn masked(u: &Uniforms, from_mask: bool, to_subject: Option<Subject>) -> Uniforms {
    let mut u = *u;
    let has_to = to_subject.is_some() && u.own[1] > 0.5;
    u.masks = [if from_mask && u.own[0] > 0.5 { 1.0 } else { 0.0 }, if has_to { 1.0 } else { 0.0 }, 0.0, 0.0];
    u.subject = match to_subject.filter(|_| has_to) {
        Some(s) => {
            // Picture fractions, to this screen, to the canvas.
            let (sx, sy) = (u.to_place[0] + s.x * u.to_place[2], u.to_place[1] + s.y * u.to_place[3]);
            let (cx, cy) = (u.screen[0] + sx * u.screen[2], u.screen[1] + sy * u.screen[3]);
            [cx, cy, s.r * u.to_place[3] * u.screen[3], 1.0]
        }
        None => [0.0; 4],
    };
    u
}

/// The device and what every transition draws with.
pub struct Gpu {
    pub device: ID3D11Device,
    /// Windows' software renderer, not a graphics card.
    pub software: bool,
    context: ID3D11DeviceContext,
    dcomp: Option<IDCompositionDevice>,
    factory: IDXGIFactory2,
    vs: ID3D11VertexShader,
    shaders: HashMap<&'static str, ID3D11PixelShader>,
    uniforms: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    /// A 1 × 1 clear picture for a side that has none.
    blank: Picture,
    /// A 1 × 1 empty mask for a picture that has none.
    no_mask: ID3D11ShaderResourceView,
}

impl Gpu {
    /// On the graphics card.
    pub fn new() -> Result<Self> {
        Self::on(D3D_DRIVER_TYPE_HARDWARE, true)
    }

    /// On the software renderer, for exact checks (no paper).
    #[cfg(test)]
    pub fn warp() -> Result<Self> {
        Self::on(windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP, false)
    }

    /// The same with a paper.
    #[cfg(test)]
    pub fn warp_with_paper() -> Result<Self> {
        Self::on(windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP, true)
    }

    fn on(kind: D3D_DRIVER_TYPE, covers: bool) -> Result<Self> {
        // SAFETY: COM object creation; every interface is owned by the struct.
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let device: ID3D11Device = device.ok_or_else(fail)?;
            let context = context.ok_or_else(fail)?;
            let dxgi: IDXGIDevice = device.cast()?;
            let dcomp: Option<IDCompositionDevice> = if covers { Some(DCompositionCreateDevice(&dxgi)?) } else { None };
            // Microsoft's Basic Render Driver: what Windows gives as the
            // "hardware" one where there is no graphics card.
            let software = dxgi.GetAdapter().and_then(|a| a.GetDesc()).is_ok_and(|d| d.VendorId == 0x1414 && d.DeviceId == 0x8C);
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let mut vs = None;
            device.CreateVertexShader(shaders::VS, None, Some(&mut vs))?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: size_of::<Uniforms>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            let mut uniforms = None;
            device.CreateBuffer(&desc, None, Some(&mut uniforms))?;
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
            let blank = Self::upload(&device, &[0, 0, 0, 0], 1, 1)?;
            let no_mask = Self::upload_mask(&device, &[0], 1, 1)?;
            Ok(Self {
                device,
                software,
                context,
                dcomp,
                factory,
                vs: vs.ok_or_else(fail)?,
                shaders: HashMap::new(),
                uniforms: uniforms.ok_or_else(fail)?,
                sampler: sampler.ok_or_else(fail)?,
                blank,
                no_mask,
            })
        }
    }

    fn upload(device: &ID3D11Device, pixels: &[u8], w: u32, h: u32) -> Result<Picture> {
        // SAFETY: a texture of our own, filled from `pixels` (w × h × 4 bytes).
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                ..Default::default()
            };
            let data = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const c_void, SysMemPitch: w * 4, SysMemSlicePitch: 0 };
            let mut texture = None;
            device.CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or_else(fail)?;
            let mut view = None;
            device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Picture { view: view.ok_or_else(fail)?, texture, size: (w, h), mask: None, subject: None })
        }
    }

    fn upload_mask(device: &ID3D11Device, alpha: &[u8], w: u32, h: u32) -> Result<ID3D11ShaderResourceView> {
        // SAFETY: a one-channel texture of our own, filled from `alpha` (w × h bytes).
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let data = D3D11_SUBRESOURCE_DATA { pSysMem: alpha.as_ptr() as *const c_void, SysMemPitch: w, SysMemSlicePitch: 0 };
            let mut texture = None;
            device.CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or_else(fail)?;
            let mut view = None;
            device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            view.ok_or_else(fail)
        }
    }

    /// Gives `picture` its subject mask (one that isn't usable is left off).
    pub fn give_mask(&self, picture: &mut Picture, mask: &Mask) {
        Self::masked_with(&self.device, picture, mask);
    }

    fn masked_with(device: &ID3D11Device, picture: &mut Picture, mask: &Mask) {
        let Some(subject) = mask.subject() else { return };
        if !mask.usable() {
            return;
        }
        if let Ok(view) = Self::upload_mask(device, &mask.alpha, mask.width, mask.height) {
            picture.mask = Some(view);
            picture.subject = Some(subject);
        }
    }

    /// At rest: the driver gives back what it holds for this process (an
    /// upload's staging memory stays until it is asked to, about the size of
    /// each picture). Every draw sets its own state again.
    pub fn trim(&self) {
        // SAFETY: our own context and device, on this thread.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(d) = self.device.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice3>() {
                d.Trim();
            }
        }
    }

    /// The device can't draw any more (a driver update or reset): everything
    /// on it must be made again on a new one.
    pub fn lost(&self) -> bool {
        // SAFETY: a plain query on our own device.
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    /// A picture from premultiplied BGRA pixels.
    pub fn picture(&self, pixels: &[u8], w: u32, h: u32) -> Result<Picture> {
        if w == 0 || h == 0 || pixels.len() < (w * h * 4) as usize {
            return Err(fail());
        }
        Self::upload(&self.device, pixels, w, h)
    }

    /// An empty picture of `size` to draw into (a frozen frame, a bake).
    pub fn canvas(&self, size: (u32, u32)) -> Result<Picture> {
        let (w, h) = (size.0.max(1), size.1.max(1));
        // SAFETY: a texture of our own.
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                ..Default::default()
            };
            let mut texture = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or_else(fail)?;
            let mut view = None;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Picture { view: view.ok_or_else(fail)?, texture, size: (w, h), mask: None, subject: None })
        }
    }

    fn shader(&mut self, id: &str) -> Result<ID3D11PixelShader> {
        let found = shaders::find(id).or_else(|| shaders::find("fade")).ok_or_else(fail)?;
        if let Some(s) = self.shaders.get(found.id) {
            return Ok(s.clone());
        }
        let mut ps = None;
        // SAFETY: bytecode compiled at build time for this device's shader model.
        unsafe { self.device.CreatePixelShader(found.ps, None, Some(&mut ps))? };
        let ps = ps.ok_or_else(fail)?;
        self.shaders.insert(found.id, ps.clone());
        Ok(ps)
    }

    /// Draws transition `id` into `target` (`size` pixels).
    pub fn draw(&mut self, target: &ID3D11RenderTargetView, size: (u32, u32), id: &str, u: &Uniforms, from: Option<&Picture>, to: Option<&Picture>) -> Result<()> {
        let ps = self.shader(id)?;
        // SAFETY: drawing with our own objects on this thread's context.
        unsafe {
            let c = &self.context;
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: size.0 as f32, Height: size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.OMSetBlendState(None, None, u32::MAX);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.IASetInputLayout(None);
            let u = with_masks(u, from, to);
            c.UpdateSubresource(&self.uniforms, 0, None, (&u as *const Uniforms).cast(), 0, 0);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&ps, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.uniforms.clone())]));
            c.PSSetSamplers(1, Some(&[Some(self.sampler.clone())]));
            let f = from.unwrap_or(&self.blank).view.clone();
            let t = to.unwrap_or(&self.blank).view.clone();
            let fm = from.and_then(|p| p.mask.clone()).unwrap_or_else(|| self.no_mask.clone());
            let tm = to.and_then(|p| p.mask.clone()).unwrap_or_else(|| self.no_mask.clone());
            c.PSSetShaderResources(2, Some(&[Some(f), Some(t), Some(fm), Some(tm)]));
            c.Draw(3, 0);
            // Unbind, so a picture drawn into can be read next.
            c.PSSetShaderResources(2, Some(&[None, None, None, None]));
            c.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Draws into a picture of its own (a frozen frame or a bake).
    pub fn draw_into(&mut self, into: &Picture, id: &str, u: &Uniforms, from: Option<&Picture>, to: Option<&Picture>) -> Result<()> {
        let mut view = None;
        // SAFETY: a render-target view of our own texture.
        unsafe { self.device.CreateRenderTargetView(&into.texture, None, Some(&mut view))? };
        self.draw(&view.ok_or_else(fail)?, into.size, id, u, from, to)
    }

    /// A picture's pixels (BGRA, premultiplied), read back.
    pub fn read(&self, p: &Picture) -> Result<Vec<u8>> {
        // SAFETY: a staging texture of our own, read within its row pitch and unmapped.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            p.texture.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging: ID3D11Texture2D = staging.ok_or_else(fail)?;
            self.context.CopyResource(&staging, &p.texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let (w, h) = (desc.Width as usize, desc.Height as usize);
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                out.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), w * 4));
            }
            self.context.Unmap(&staging, 0);
            Ok(out)
        }
    }

    /// A part of another texture of the same format (a captured frame), as a
    /// picture of its own: `part` is x, y, w, h in the source's pixels.
    pub fn picture_from(&self, source: &ID3D11Texture2D, part: (u32, u32, u32, u32)) -> Result<Picture> {
        let p = self.canvas((part.2, part.3))?;
        let b = D3D11_BOX { left: part.0, top: part.1, front: 0, right: part.0 + part.2, bottom: part.1 + part.3, back: 1 };
        // SAFETY: copies between textures on this thread's context; the box is the caller's, inside the source.
        unsafe { self.context.CopySubresourceRegion(&p.texture, 0, 0, 0, 0, source, 0, Some(&b)) };
        Ok(p)
    }

    /// Small see-through holes in a frame drawn on `target` (the probes the
    /// paper keeps over Wallpaper Engine while it opens an item underneath).
    pub fn holes(&self, target: &ID3D11RenderTargetView, rects: &[(i32, i32, i32, i32)]) -> Result<()> {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Direct3D11::{ID3D11DeviceContext1, ID3D11View};
        let ctx: ID3D11DeviceContext1 = self.context.cast()?;
        let view: ID3D11View = target.cast()?;
        let rects: Vec<RECT> = rects.iter().map(|&(x, y, w, h)| RECT { left: x, top: y, right: x + w, bottom: y + h }).collect();
        // SAFETY: clears parts of our own target on this thread's context.
        unsafe { ctx.ClearView(&view, &[0.0; 4], Some(&rects)) };
        Ok(())
    }

    /// Reads small squares of a texture (the probes of a captured frame):
    /// the average colour of each, RGB.
    pub fn sample(&self, source: &ID3D11Texture2D, squares: &[(u32, u32)], side: u32) -> Result<Vec<[u8; 3]>> {
        if squares.is_empty() {
            return Ok(Vec::new());
        }
        // SAFETY: a staging texture of our own, filled by copies on this
        // thread's context and read within its row pitch.
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: side * squares.len() as u32,
                Height: side,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging: ID3D11Texture2D = staging.ok_or_else(fail)?;
            for (i, &(x, y)) in squares.iter().enumerate() {
                let b = D3D11_BOX { left: x, top: y, front: 0, right: x + side, bottom: y + side, back: 1 };
                self.context.CopySubresourceRegion(&staging, 0, side * i as u32, 0, 0, source, 0, Some(&b));
            }
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut out = Vec::with_capacity(squares.len());
            for i in 0..squares.len() {
                let mut sum = [0u32; 3];
                for y in 0..side as usize {
                    let row = std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize + i * side as usize * 4), side as usize * 4);
                    for px in row.chunks_exact(4) {
                        sum[0] += u32::from(px[2]);
                        sum[1] += u32::from(px[1]);
                        sum[2] += u32::from(px[0]);
                    }
                }
                let n = (side * side).max(1);
                out.push([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]);
            }
            self.context.Unmap(&staging, 0);
            Ok(out)
        }
    }

    /// The paper's frames in a desktop-layer window (under the icons). The
    /// layer shows, moves and destroys the window. [`Cover::wake`] makes its
    /// frames.
    pub fn cover_on(&self, hwnd: isize, at: (i32, i32, i32, i32)) -> Result<Cover> {
        let hwnd = HWND(hwnd as *mut core::ffi::c_void);
        let dcomp = self.dcomp.as_ref().ok_or_else(fail)?;
        // SAFETY: COM object creation on this thread; all owned by the cover.
        let (target, visual) = unsafe {
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = dcomp.CreateVisual()?;
            target.SetRoot(&visual)?;
            (target, visual)
        };
        Ok(Cover { at, swapchain: None, view: None, dcomp: dcomp.clone(), _target: target, visual, skipped: 0 })
    }

    /// The device's context, for a drawer of its own (the paper's effects).
    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    /// Waits until DirectComposition has taken the last commit, then until
    /// the compositor has drawn every surface update outstanding (frames
    /// presented before are on screen once this returns).
    pub fn flush(&self) {
        if let Some(d) = &self.dcomp {
            // SAFETY: plain calls on our own device; each returns within a frame.
            unsafe {
                let _ = d.Commit();
                let _ = d.WaitForCommitCompletion();
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
        }
    }
}

impl Picture {
    /// What a shader reads it through.
    pub fn view(&self) -> &ID3D11ShaderResourceView {
        &self.view
    }

    /// A render target on it, to draw into.
    pub fn target(&self, gpu: &Gpu) -> Result<ID3D11RenderTargetView> {
        let mut view = None;
        // SAFETY: a render-target view of our own texture.
        unsafe { gpu.device.CreateRenderTargetView(&self.texture, None, Some(&mut view))? };
        view.ok_or_else(fail)
    }
}

/// One screen's paper: Project Night Sky's frames in its desktop-layer window.
pub struct Cover {
    pub at: (i32, i32, i32, i32),
    /// Its frames: two screen-sized buffers, kept while the paper shows
    /// something (the last frame presented stays on screen).
    swapchain: Option<IDXGISwapChain1>,
    view: Option<ID3D11RenderTargetView>,
    dcomp: IDCompositionDevice,
    /// A window's composition target can be made only once: kept with it.
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    /// Frames not put up because the compositor still held every buffer.
    pub skipped: u32,
}

impl Cover {
    pub fn size(&self) -> (u32, u32) {
        (self.at.2.max(1) as u32, self.at.3.max(1) as u32)
    }

    /// Where its next frame is drawn.
    pub fn view(&self) -> Option<&ID3D11RenderTargetView> {
        self.view.as_ref()
    }

    /// Puts the frame drawn up. A moving frame never waits (one the
    /// compositor can't take yet is skipped: the next draws where the motion
    /// is then); a still waits, so it is never lost.
    pub fn present(&mut self, wait: bool) -> Result<()> {
        let Some(swapchain) = self.swapchain.as_ref() else { return Err(fail()) };
        // SAFETY: our own swapchain.
        let put = unsafe { swapchain.Present(0, if wait { windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0) } else { DXGI_PRESENT_DO_NOT_WAIT }) };
        if put == DXGI_ERROR_WAS_STILL_DRAWING {
            self.skipped += 1;
            return Ok(());
        }
        put.ok()
    }

    /// What the compositor put up last: that present's number, and the refresh.
    #[cfg(test)]
    pub fn seen(&self) -> Option<(u32, u32)> {
        let mut s = windows::Win32::Graphics::Dxgi::DXGI_FRAME_STATISTICS::default();
        // SAFETY: our own swapchain; fills a local.
        unsafe { self.swapchain.as_ref()?.GetFrameStatistics(&mut s) }.ok()?;
        Some((s.PresentCount, s.PresentRefreshCount))
    }

    /// The last present's number.
    #[cfg(test)]
    pub fn number(&self) -> u32 {
        // SAFETY: our own swapchain.
        self.swapchain.as_ref().and_then(|s| unsafe { s.GetLastPresentCount() }.ok()).unwrap_or(0)
    }

    /// Lets go of its frames (hidden, there's nothing to keep them for); the
    /// next change wakes it.
    pub fn sleep(&mut self) {
        if self.swapchain.is_none() {
            return;
        }
        // SAFETY: our own visual; it stops showing the frames before they go.
        unsafe {
            let _ = self.visual.SetContent(None);
            let _ = self.dcomp.Commit();
        }
        self.view = None;
        self.swapchain = None;
    }

    /// Its frames made again, for a change (on `gpu`, the device it was made on).
    pub fn wake(&mut self, gpu: &Gpu) -> Result<()> {
        if self.swapchain.is_some() {
            return Ok(());
        }
        let (w, h) = self.size();
        // SAFETY: COM object creation on this thread; all owned by the cover.
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swapchain = gpu.factory.CreateSwapChainForComposition(&gpu.device, &desc, None)?;
            let buffer: ID3D11Texture2D = swapchain.GetBuffer(0)?;
            let mut view = None;
            gpu.device.CreateRenderTargetView(&buffer, None, Some(&mut view))?;
            self.visual.SetContent(&swapchain)?;
            self.dcomp.Commit()?;
            self.view = Some(view.ok_or_else(fail)?);
            self.swapchain = Some(swapchain);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pictures that differ everywhere: a horizontal and a vertical ramp.
    fn pair(w: u32, h: u32) -> (Vec<u8>, Vec<u8>) {
        let mut a = vec![0u8; (w * h * 4) as usize];
        let mut b = a.clone();
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                a[i..i + 4].copy_from_slice(&[(x * 255 / w) as u8, 40, 200, 255]);
                b[i..i + 4].copy_from_slice(&[230, (y * 255 / h) as u8, 20, 255]);
            }
        }
        (a, b)
    }

    fn max_diff(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
    }

    /// Every transition: progress 0 is exactly the old picture and 1 exactly
    /// the new; near the ends it is close to them (no jump); every frame
    /// between is premultiplied and finite; and each ownership (a live old
    /// or new picture underneath) gives valid alpha.
    #[test]
    fn every_transition_keeps_the_contract_on_warp() {
        let (w, h) = (128u32, 80u32);
        let mut gpu = Gpu::warp().expect("WARP");
        let (a, b) = pair(w, h);
        let from = gpu.picture(&a, w, h).unwrap();
        let to = gpu.picture(&b, w, h).unwrap();
        let out = gpu.canvas((w, h)).unwrap();
        for s in shaders::ALL {
            let draw = |gpu: &mut Gpu, u: &Uniforms| {
                gpu.draw_into(&out, s.id, u, Some(&from), Some(&to)).unwrap();
                gpu.read(&out).unwrap()
            };
            assert_eq!(max_diff(&draw(&mut gpu, &Uniforms::whole((w, h), 0.0)), &a), 0, "{} at 0", s.id);
            assert_eq!(max_diff(&draw(&mut gpu, &Uniforms::whole((w, h), 1.0)), &b), 0, "{} at 1", s.id);
            for p in [0.1f32, 0.25, 0.5, 0.75, 0.9] {
                let px = draw(&mut gpu, &Uniforms::whole((w, h), p));
                assert!(px.chunks(4).all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]), "{} at {p}: not premultiplied", s.id);
            }
            for (own_from, own_to) in [(0.0, 1.0), (1.0, 0.0)] {
                for p in [0.0f32, 0.5, 1.0] {
                    let mut u = Uniforms::whole((w, h), p);
                    u.own[0] = own_from;
                    u.own[1] = own_to;
                    let px = draw(&mut gpu, &u);
                    if p == 0.0 && own_from == 0.0 {
                        // The live old picture shows: nothing of ours.
                        assert!(px.chunks(4).all(|c| c[3] == 0), "{} hides the live picture at 0", s.id);
                    }
                    if p == 1.0 && own_to == 0.0 {
                        assert!(px.chunks(4).all(|c| c[3] == 0), "{} hides the live picture at 1", s.id);
                    }
                }
            }
            // No jump at the ends: the ends themselves are exact; just after
            // the start most of the screen is still the old picture.
            let near = draw(&mut gpu, &Uniforms::whole((w, h), 0.002));
            let close = near.chunks(4).zip(a.chunks(4)).filter(|(x, y)| max_diff(x, y) <= 24).count();
            assert!(close * 10 >= (w * h) as usize * 7, "{} jumps at the start: {close}", s.id);
            let near = draw(&mut gpu, &Uniforms::whole((w, h), 0.998));
            let close = near.chunks(4).zip(b.chunks(4)).filter(|(x, y)| max_diff(x, y) <= 24).count();
            assert!(close * 10 >= (w * h) as usize * 7, "{} jumps at the end: {close}", s.id);
        }
    }

    /// Two made-up pictures that read at a glance: a warm sunset and a cool
    /// night with stripes.
    fn scenes(w: u32, h: u32) -> (Vec<u8>, Vec<u8>) {
        let mut a = vec![0u8; (w * h * 4) as usize];
        let mut b = a.clone();
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                let i = ((y * w + x) * 4) as usize;
                let sun = ((fx - 0.3).powi(2) + (fy - 0.45).powi(2)).sqrt() < 0.12;
                let sea = fy > 0.6;
                let (r, g, bl) = if sun { (255.0, 230.0, 140.0) } else if sea { (60.0, 40.0 + 60.0 * fy, 90.0) } else { (250.0, 120.0 + 100.0 * fy, 60.0 + 40.0 * fx) };
                a[i..i + 4].copy_from_slice(&[bl as u8, g as u8, r as u8, 255]);
                let moon = ((fx - 0.72).powi(2) + (fy - 0.3).powi(2)).sqrt() < 0.08;
                let stripe = ((fx + fy) * 12.0).fract() < 0.5;
                let (r, g, bl) = if moon { (235.0, 240.0, 255.0) } else if stripe { (20.0, 50.0, 110.0) } else { (40.0, 90.0, 160.0) };
                b[i..i + 4].copy_from_slice(&[bl as u8, g as u8, r as u8, 255]);
            }
        }
        (a, b)
    }

    /// What each transition costs on the graphics card, at 2560 × 1600, timed
    /// by the card itself, and on WARP at 560 × 350 (the small preview's
    /// size): printed with each one's tier and its budget (light 0.5 ms,
    /// medium 1.5 ms, heavy 4 ms on the card). `cargo test --bin nightskyd
    /// wall::gpu::tests::costs -- --ignored --nocapture`
    #[test]
    #[ignore = "measures: prints each transition's cost"]
    fn costs() {
        use windows::Win32::Graphics::Direct3D11::{D3D11_QUERY_DATA_TIMESTAMP_DISJOINT, D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, ID3D11Query};
        use std::time::{Duration, Instant};

        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        /// A transition's frames, timed: (median, 90th) in ms.
        fn timed(gpu: &mut Gpu, id: &str, from: &Picture, to: &Picture, out: &Picture) -> (f64, f64) {
            let device = gpu.device.clone();
            let query = |kind| -> ID3D11Query {
                let mut q = None;
                // SAFETY: a query of our own.
                unsafe { device.CreateQuery(&D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 }, Some(&mut q)).unwrap() };
                q.unwrap()
            };
            let mut times = Vec::new();
            for f in 0..40 {
                let p = 0.05 + 0.9 * (f % 20) as f32 / 19.0;
                let (disjoint, start, end) = (query(D3D11_QUERY_TIMESTAMP_DISJOINT), query(D3D11_QUERY_TIMESTAMP), query(D3D11_QUERY_TIMESTAMP));
                let mut u = Uniforms::whole(out.size, p);
                u.origin = [0.5, 0.5, 1.0, 0.0];
                // SAFETY: queries around one draw on this thread's context.
                unsafe {
                    gpu.context.Begin(&disjoint);
                    gpu.context.End(&start);
                }
                gpu.draw_into(out, id, &u, Some(from), Some(to)).unwrap();
                // SAFETY: as above; the data is polled until the card fills it.
                unsafe {
                    gpu.context.End(&end);
                    gpu.context.End(&disjoint);
                    gpu.context.Flush();
                    let mut dj = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
                    let (mut a, mut b) = (0u64, 0u64);
                    let began = Instant::now();
                    while (dj.Frequency == 0 || a == 0 || b == 0) && began.elapsed() < Duration::from_secs(2) {
                        let _ = gpu.context.GetData(&disjoint, Some((&raw mut dj).cast()), size_of::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>() as u32, 0);
                        let _ = gpu.context.GetData(&start, Some((&raw mut a).cast()), 8, 0);
                        let _ = gpu.context.GetData(&end, Some((&raw mut b).cast()), 8, 0);
                    }
                    if f >= 4 && dj.Frequency > 0 && !dj.Disjoint.as_bool() && b >= a {
                        times.push((b - a) as f64 * 1000.0 / dj.Frequency as f64);
                    }
                }
            }
            times.sort_by(f64::total_cmp);
            if times.is_empty() { (f64::NAN, f64::NAN) } else { (times[times.len() / 2], times[times.len() * 9 / 10]) }
        }
        let only = std::env::var("NIGHTSKY_WALL_ONLY").ok();
        let mut card = Gpu::on(D3D_DRIVER_TYPE_HARDWARE, false).expect("the graphics card");
        let mut warp = Gpu::on(D3D_DRIVER_TYPE_WARP, false).expect("WARP");
        // SAFETY: reads the adapter's name.
        let adapter = unsafe { card.device.cast::<IDXGIDevice>().and_then(|d| d.GetAdapter()).and_then(|a| a.GetDesc()) }.map(|d| String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string()).unwrap_or_default();
        println!("card: {adapter}");
        let sides = |gpu: &mut Gpu, w: u32, h: u32, masks: bool| {
            let (a, b) = scenes(w, h);
            let (mut from, mut to) = (gpu.picture(&a, w, h).unwrap(), gpu.picture(&b, w, h).unwrap());
            if masks {
                gpu.give_mask(&mut from, &super::super::mask::tests::disc(w, h, 0.3, 0.45, 0.12));
                gpu.give_mask(&mut to, &super::super::mask::tests::disc(w, h, 0.72, 0.3, 0.08));
            }
            (from, to, gpu.canvas((w, h)).unwrap())
        };
        let big = sides(&mut card, 2560, 1600, false);
        let big_masked = sides(&mut card, 2560, 1600, true);
        let small = sides(&mut warp, 560, 350, false);
        println!("{:<16} {:<6} {:>18} {:>18}", "transition", "tier", "card ms (p50/p90)", "warp ms (p50/p90)");
        for s in shaders::ALL {
            if only.as_deref().is_some_and(|o| !o.split(',').any(|x| x == s.id)) {
                continue;
            }
            let Some(t) = nightsky_theme::WallTransition::ALL.iter().find(|t| t.id() == s.id) else { continue };
            let tier = super::super::fx::entry(*t).cost;
            let budget = match tier {
                super::super::fx::Cost::Light => 0.5,
                super::super::fx::Cost::Medium => 1.5,
                super::super::fx::Cost::Heavy => 4.0,
            };
            let c = timed(&mut card, s.id, &big.0, &big.1, &big.2);
            let w = timed(&mut warp, s.id, &small.0, &small.1, &small.2);
            println!("{:<16} {:<6} {:>8.3} / {:>7.3}{} {:>8.2} / {:>6.2}", s.id, format!("{tier:?}"), c.0, c.1, if c.0 > budget { " OVER" } else { "" }, w.0, w.1);
            if matches!(s.id, "ink-bleed" | "dust" | "burn") {
                let m = timed(&mut card, s.id, &big_masked.0, &big_masked.1, &big_masked.2);
                println!("{:<16} {:<6} {:>8.3} / {:>7.3}{}", format!("{} +mask", s.id), "", m.0, m.1, if m.0 > budget { " OVER" } else { "" });
            }
        }
    }

    /// Frame strips for looking at by eye: each transition at nine moments
    /// in a 3 × 3 sheet. `NIGHTSKY_WALL_STRIPS=<dir> cargo test -p nightsky-daemon
    /// --bin nightskyd strips -- --ignored`
    #[test]
    #[ignore]
    fn strips() {
        let Some(dir) = std::env::var_os("NIGHTSKY_WALL_STRIPS").map(std::path::PathBuf::from) else { return };
        // SAFETY: COM for WIC on this test thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        std::fs::create_dir_all(&dir).unwrap();
        let only = std::env::var("NIGHTSKY_WALL_ONLY").ok();
        let (w, h) = (400u32, 250u32);
        let mut gpu = Gpu::warp().expect("WARP");
        let (a, b) = scenes(w, h);
        let mut from = gpu.picture(&a, w, h).unwrap();
        let mut to = gpu.picture(&b, w, h).unwrap();
        let out = gpu.canvas((w, h)).unwrap();
        let moments = [0.08f32, 0.18, 0.3, 0.4, 0.5, 0.6, 0.7, 0.82, 0.92];
        // NIGHTSKY_WALL_VARIANT: "mask" (the sun and the moon are subjects),
        // "live-from" or "live-to" (that picture is live underneath: black here).
        let variant = std::env::var("NIGHTSKY_WALL_VARIANT").unwrap_or_default();
        if variant == "mask" {
            gpu.give_mask(&mut from, &super::super::mask::tests::disc(w, h, 0.3, 0.45, 0.12));
            gpu.give_mask(&mut to, &super::super::mask::tests::disc(w, h, 0.72, 0.3, 0.08));
        }
        for s in shaders::ALL {
            if only.as_deref().is_some_and(|o| !o.split(',').any(|x| x == s.id)) {
                continue;
            }
            let (sw, sh) = (w * 3 + 8, h * 3 + 8);
            let mut sheet = vec![40u8; (sw * sh * 4) as usize];
            for (k, p) in moments.iter().enumerate() {
                let mut u = Uniforms::whole((w, h), *p);
                u.origin = [0.5, 0.5, 1.0, 0.0];
                u.tint = [1.0, 0.72, 0.2, 1.0];
                u.edge = [1.0, 0.98, 0.94, 1.0];
                u.flash = [1.0, 1.0, 1.0, 1.0];
                u.head[3] = p * 0.9;
                if variant == "live-from" {
                    u.own[0] = 0.0;
                } else if variant == "live-to" {
                    u.own[1] = 0.0;
                }
                gpu.draw_into(&out, s.id, &u, Some(&from), Some(&to)).unwrap();
                let px = gpu.read(&out).unwrap();
                let (ox, oy) = ((k as u32 % 3) * (w + 4), (k as u32 / 3) * (h + 4));
                for y in 0..h {
                    let src = (y * w * 4) as usize;
                    let dst = (((oy + y) * sw + ox) * 4) as usize;
                    sheet[dst..dst + (w * 4) as usize].copy_from_slice(&px[src..src + (w * 4) as usize]);
                }
            }
            for c in sheet.chunks_mut(4) {
                c[3] = 255;
            }
            let name = if variant.is_empty() { s.id.to_string() } else { format!("{}-{variant}", s.id) };
            nightsky_win::image::save_png(&dir.join(format!("{name}.png")), &sheet, sw, sh).unwrap();
        }
    }

    /// The five quick takes with a real cutout: a transparent PNG of each
    /// picture's subject (the sun, the moon) kept through `desk::cutout` and
    /// read back as the wall's mask, then each take drawn offscreen with and
    /// without it. Printed for each: when the old subject, the new subject
    /// and the rest have half turned to the new picture (progress, of 40
    /// frames), and for Whip pan how sharp the frame is mid-flight (its edges,
    /// against the plain take's). `cargo test --bin nightskyd wall::gpu::tests::cutout_takes --
    /// --ignored --nocapture`
    #[test]
    #[ignore = "measures: prints how each quick take goes round a cutout"]
    fn cutout_takes() {
        // SAFETY: COM for WIC on this test thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let (w, h) = (1280u32, 800u32);
        let (a, b) = scenes(w, h);
        let dir = std::env::temp_dir().join(format!("nightsky-cutout-takes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sun = |x: u32, y: u32| ((x as f32 / w as f32 - 0.3).powi(2) + (y as f32 / h as f32 - 0.45).powi(2)).sqrt() < 0.12;
        let moon = |x: u32, y: u32| ((x as f32 / w as f32 - 0.72).powi(2) + (y as f32 / h as f32 - 0.3).powi(2)).sqrt() < 0.08;
        // A cutout as people make them: the subject's own pixels, clear elsewhere.
        let cutout = |name: &str, pixels: &[u8], inside: &dyn Fn(u32, u32) -> bool| {
            let mut px = vec![0u8; pixels.len()];
            for y in 0..h {
                for x in 0..w {
                    if inside(x, y) {
                        let i = ((y * w + x) * 4) as usize;
                        px[i..i + 4].copy_from_slice(&pixels[i..i + 4]);
                    }
                }
            }
            let png = dir.join(format!("{name}.png"));
            nightsky_win::image::save_png(&png, &px, w, h).unwrap();
            crate::desk::cutout::choose_in(&dir, name, (w, h), &png).expect("a cutout kept");
            crate::desk::cutout::mask_in(&dir, name).expect("its mask")
        };
        let (old_mask, new_mask) = (cutout("old", &a, &sun), cutout("new", &b, &moon));
        let _ = std::fs::remove_dir_all(&dir);
        let gpu = Gpu::on(D3D_DRIVER_TYPE_HARDWARE, false).expect("the graphics card");
        let plain = (gpu.picture(&a, w, h).unwrap(), gpu.picture(&b, w, h).unwrap());
        let mut masked = (gpu.picture(&a, w, h).unwrap(), gpu.picture(&b, w, h).unwrap());
        gpu.give_mask(&mut masked.0, &old_mask);
        gpu.give_mask(&mut masked.1, &new_mask);
        let out = gpu.canvas((w, h)).unwrap();
        // Which region each pixel is in: 0 the old subject, 1 the new, 2 the rest.
        let region: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| if sun(x, y) { 0 } else if moon(x, y) { 1 } else { 2 }).collect();
        // How far each region is from the new picture, against how far the old is.
        let far = |px: &[u8]| -> [f64; 3] {
            let (mut d, mut full) = ([0f64; 3], [0f64; 3]);
            for (i, r) in region.iter().enumerate() {
                let k = i * 4;
                for c in 0..3 {
                    d[*r as usize] += (px[k + c] as f64 - b[k + c] as f64).abs();
                    full[*r as usize] += (a[k + c] as f64 - b[k + c] as f64).abs();
                }
            }
            [d[0] / full[0].max(1.0), d[1] / full[1].max(1.0), d[2] / full[2].max(1.0)]
        };
        let mut gpu = gpu;
        println!("{:<12} {:>22} {:>22} {:>22}", "take", "old subject plain/cut", "new subject plain/cut", "the rest plain/cut");
        for id in ["burn", "freeze", "breathe", "glitch-tear", "whip-pan"] {
            let mut half = [[None::<f32>; 3]; 2];
            let mut edges = [[0f64; 3]; 2];
            for (v, (from, to)) in [&plain, &masked].into_iter().enumerate() {
                for f in 0..=40 {
                    let p = f as f32 / 40.0;
                    let mut u = Uniforms::whole((w, h), p);
                    u.origin = [0.5, 0.5, 1.0, 0.0];
                    gpu.draw_into(&out, id, &u, Some(from), Some(to)).unwrap();
                    let px = gpu.read(&out).unwrap();
                    let d = far(&px);
                    for r in 0..3 {
                        if half[v][r].is_none() && d[r] < 0.5 {
                            half[v][r] = Some(p);
                        }
                    }
                    if let Some(k) = [16, 18, 20].iter().position(|g| *g == f) {
                        let mut e = 0f64;
                        for y in 0..h as usize - 1 {
                            for x in 0..w as usize - 1 {
                                let i = (y * w as usize + x) * 4 + 1;
                                e += (px[i] as f64 - px[i + 4] as f64).abs() + (px[i] as f64 - px[i + w as usize * 4] as f64).abs();
                            }
                        }
                        edges[v][k] = e;
                    }
                }
            }
            let show = |r: usize| format!("{} / {}", half[0][r].map_or("-".into(), |p| format!("{p:.3}")), half[1][r].map_or("-".into(), |p| format!("{p:.3}")));
            println!("{id:<12} {:>22} {:>22} {:>22}", show(0), show(1), show(2));
            if id == "whip-pan" {
                println!("{:<12} edges mid-flight, cut against plain, at 0.40, 0.45, 0.50: {:+.1} %, {:+.1} %, {:+.1} %", "", (edges[1][0] / edges[0][0] - 1.0) * 100.0, (edges[1][1] / edges[0][1] - 1.0) * 100.0, (edges[1][2] / edges[0][2] - 1.0) * 100.0);
            }
        }
    }

    /// A subject found on the picture lands where the picture is drawn: on
    /// its screen, at its place there, its spread scaled with it; and only a
    /// picture of ours (not a live one underneath) brings its mask.
    #[test]
    fn a_subject_lands_where_its_picture_is_placed() {
        let s = Subject { x: 0.5, y: 0.25, r: 0.1 };
        let mut u = Uniforms::whole((200, 100), 0.5);
        // The right-hand screen of two, the picture fitted into its lower half.
        u.screen = [0.5, 0.0, 0.5, 1.0];
        u.to_place = [0.0, 0.5, 1.0, 0.5];
        let m = masked(&u, true, Some(s));
        assert_eq!(m.masks, [1.0, 1.0, 0.0, 0.0]);
        let want = [0.75, 0.625, 0.05, 1.0];
        assert!(m.subject.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{:?}", m.subject);
        // Live pictures underneath: neither mask counts.
        u.own = [0.0, 0.0, 1.0, 0.0];
        let m = masked(&u, true, Some(s));
        assert_eq!((m.masks, m.subject), ([0.0; 4], [0.0; 4]));
        // No mask on the new picture: no subject, the old one's mask still counts.
        let m = masked(&Uniforms::whole((200, 100), 0.5), true, None);
        assert_eq!((m.masks, m.subject), ([1.0, 0.0, 0.0, 0.0], [0.0; 4]));
    }

    #[test]
    fn a_picture_is_placed_as_windows_fits_it() {
        // A 64 × 32 picture fitted (not filled) onto a 64 × 64 screen: bars
        // of the fill colour above and below.
        let mut gpu = Gpu::warp().expect("WARP");
        let px = vec![255u8; 64 * 32 * 4];
        let pic = gpu.picture(&px, 64, 32).unwrap();
        let out = gpu.canvas((64, 64)).unwrap();
        let mut u = Uniforms::whole((64, 64), 0.0);
        u.from_place = [0.0, 0.25, 1.0, 0.5];
        u.from_fill = [0.0, 0.0, 0.0, 1.0];
        gpu.draw_into(&out, "fade", &u, Some(&pic), None).unwrap();
        let read = gpu.read(&out).unwrap();
        let at = |x: usize, y: usize| &read[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(at(10, 5), &[0, 0, 0, 255]);
        assert_eq!(at(10, 32), &[255, 255, 255, 255]);
        assert_eq!(at(10, 60), &[0, 0, 0, 255]);
    }
}
