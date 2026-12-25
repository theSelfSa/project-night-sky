//! skwd-paper's wallpaper transitions, drawn with Direct3D 11.
//!
//! Every effect of skwd-paper (https://github.com/liixini/skwd-paper, MIT,
//! Copyright (c) 2025-2026 liixini) is here, translated at build time from the
//! Vulkan GLSL its renderer compiles (see build.rs): the 30 effects "random"
//! picks from, the 9 sand styles, the 5 studio pieces and the built-in fade.
//! Only `drawing` is left out: it needs pen strokes.
//!
//! Drawing follows skwd-paper's renderer (paper-vk `render_effect_to`,
//! `render_sand_to`, `render_fade_to`, `render_video`): the target is cleared to
//! opaque black, progress at or below 0 shows the old picture and at or above 1
//! the new one, effects get progress clamped and linear (each eases itself),
//! textures are sampled linear with clamp, the studio environment nearest. skwd
//! presents with opaque alpha, so alpha is never written: the target keeps the
//! clear's 1 and only RGB carries the picture.
//!
//! Nothing here runs on its own: pipelines are made on first use (or by
//! [`Fx::prepare`]) and kept; a draw is one call.

mod catalog;
mod shaders {
    include!(concat!(env!("OUT_DIR"), "/shaders.rs"));
}

pub use catalog::{
    DEFAULT_MS, EFFECTS, FADE, FAMILIES, MAX_MS, MIN_MS, NAMES, SAND, STUDIO, STUDIO_MS, duration_ms, family,
    pick_random, studio_ms,
};

use std::cell::RefCell;

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct3D::{D3D11_SRV_DIMENSION_TEXTURE2D, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::{Error, Result};

/// One picture of a transition: its texture and the part of it shown, as
/// `[scale_x, scale_y, offset_x, offset_y]` in texture uv.
pub struct Src {
    pub srv: ID3D11ShaderResourceView,
    pub uv: [f32; 4],
}

/// skwd-paper's studio palette (`SAVED_THEME`: surface, surface variant,
/// primary container, secondary container). Only sunlit-arcade reads it.
const PALETTE: [[f32; 4]; 4] = [rgb(0x0c, 0x10, 0x15), rgb(0x1f, 0x25, 0x2c), rgb(0xb5, 0xbf, 0xcb), rgb(0x46, 0x49, 0x4e)];

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}

/// paper-vk's EffectPush (80 bytes), the push constants every effect and sand pass reads.
#[repr(C)]
#[derive(Clone, Copy)]
struct EffectPush {
    res: [f32; 2],
    progress: f32,
    style: i32,
    pid_base: i32,
    fill: i32,
    rgba_a: i32,
    rgba_b: i32,
    uv_a: [f32; 4],
    uv_b: [f32; 4],
    paper: u32,
    ink: u32,
    clock: f32,
    ink_style: i32,
}

/// paper-vk's BlitPush (48 bytes) with skwd's defaults: no blur, no dim, black background.
#[repr(C)]
#[derive(Clone, Copy)]
struct BlitPush {
    uv_scale: [f32; 2],
    uv_off: [f32; 2],
    fill: i32,
    blur: f32,
    dim: f32,
    background_blur: f32,
    background: [f32; 4],
}

impl BlitPush {
    fn of(uv: [f32; 4]) -> Self {
        Self { uv_scale: [uv[0], uv[1]], uv_off: [uv[2], uv[3]], fill: 0, blur: 0.0, dim: 0.0, background_blur: 0.0, background: [0.0, 0.0, 0.0, 1.0] }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Index into the compiled pixel shaders (skwd's EFFECTS minus drawing).
    Effect(usize),
    /// skwd's sand style id.
    Sand(i32),
    Fade,
}

fn kind(effect: &str) -> Result<Kind> {
    if effect == FADE {
        return Ok(Kind::Fade);
    }
    if let Some(i) = SAND.iter().position(|s| *s == effect) {
        return Ok(Kind::Sand(catalog::SAND_STYLE_IDS[i]));
    }
    if let Some(i) = shaders::EFFECT_PS.iter().position(|(name, _, _)| *name == effect) {
        return Ok(Kind::Effect(i));
    }
    Err(Error::new(E_INVALIDARG, format!("no transition named {effect:?}")))
}

/// skwd-paper's transitions on one Direct3D 11 device.
pub struct Fx {
    device: ID3D11Device,
    effect_vs: ID3D11VertexShader,
    fade_vs: ID3D11VertexShader,
    fade_ps: ID3D11PixelShader,
    effect_ps: RefCell<Vec<Option<ID3D11PixelShader>>>,
    sand: RefCell<Option<(ID3D11PixelShader, ID3D11VertexShader, ID3D11PixelShader)>>,
    /// The same two pixel shaders, drawing for a black and a white side at once.
    sand_pair: RefCell<Option<(ID3D11PixelShader, ID3D11PixelShader)>>,
    push: ID3D11Buffer,
    blit_a: ID3D11Buffer,
    blit_b: ID3D11Buffer,
    palette: ID3D11Buffer,
    environment: RefCell<Option<ID3D11ShaderResourceView>>,
    linear: ID3D11SamplerState,
    nearest: ID3D11SamplerState,
    opaque: ID3D11BlendState,
    grains: ID3D11BlendState,
    constant: ID3D11BlendState,
    raster: ID3D11RasterizerState,
}

/// The studio environment map (three.js, MIT; skwd/studio/THREE-LICENSE),
/// 1536×1024 RGBA8, kept zlib-compressed.
const ENVIRONMENT_Z: &[u8] = include_bytes!("../skwd/studio/environment.rgba.z");
const ENVIRONMENT_SIZE: (u32, u32) = (1536, 1024);

impl Fx {
    pub fn new(device: &ID3D11Device) -> Result<Fx> {
        let buffer = |size: u32, holds: Option<&[[f32; 4]; 4]>| -> Result<ID3D11Buffer> {
            let data = holds.map(|h| D3D11_SUBRESOURCE_DATA { pSysMem: h.as_ptr().cast(), ..Default::default() });
            let desc = D3D11_BUFFER_DESC { ByteWidth: size, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            let mut b = None;
            // SAFETY: a plain constant buffer of our size; what it starts with is the palette, 64 bytes for a 64-byte buffer.
            unsafe { device.CreateBuffer(&desc, data.as_ref().map(|d| d as *const _), Some(&mut b))? };
            b.ok_or_else(Error::empty)
        };
        let sampler = |filter: D3D11_FILTER| -> Result<ID3D11SamplerState> {
            let desc = D3D11_SAMPLER_DESC {
                Filter: filter,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MinLOD: 0.0,
                MaxLOD: 0.0,
                ..Default::default()
            };
            let mut s = None;
            // SAFETY: a plain sampler description.
            unsafe { device.CreateSamplerState(&desc, Some(&mut s))? };
            s.ok_or_else(Error::empty)
        };
        let blend = |enable: bool, src: D3D11_BLEND, dst: D3D11_BLEND, src_a: D3D11_BLEND, dst_a: D3D11_BLEND| -> Result<ID3D11BlendState> {
            let mut desc = D3D11_BLEND_DESC::default();
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: enable.into(),
                SrcBlend: src,
                DestBlend: dst,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: src_a,
                DestBlendAlpha: dst_a,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                // skwd presents opaque: alpha stays the clear's 1.
                RenderTargetWriteMask: (D3D11_COLOR_WRITE_ENABLE_RED.0 | D3D11_COLOR_WRITE_ENABLE_GREEN.0 | D3D11_COLOR_WRITE_ENABLE_BLUE.0) as u8,
            };
            let mut b = None;
            // SAFETY: a plain blend description.
            unsafe { device.CreateBlendState(&desc, Some(&mut b))? };
            b.ok_or_else(Error::empty)
        };
        let raster = {
            let desc = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() };
            let mut r = None;
            // SAFETY: a plain rasterizer description.
            unsafe { device.CreateRasterizerState(&desc, Some(&mut r))? };
            r.ok_or_else(Error::empty)?
        };
        Ok(Fx {
            effect_vs: vertex_shader(device, shaders::EFFECT_VS)?,
            fade_vs: vertex_shader(device, shaders::FADE_VS)?,
            fade_ps: pixel_shader(device, shaders::FADE_PS)?,
            effect_ps: RefCell::new(vec![None; shaders::EFFECT_PS.len()]),
            sand: RefCell::new(None),
            sand_pair: RefCell::new(None),
            push: buffer(size_of::<EffectPush>() as u32, None)?,
            blit_a: buffer(size_of::<BlitPush>() as u32, None)?,
            blit_b: buffer(size_of::<BlitPush>() as u32, None)?,
            palette: buffer(64, Some(&PALETTE))?,
            environment: RefCell::new(None),
            linear: sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?,
            nearest: sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?,
            // paper-vk: effects no blend; grains SRC_ALPHA / ONE_MINUS_SRC_ALPHA (alpha ONE /
            // ONE_MINUS_SRC_ALPHA); the fade's second picture CONSTANT_ALPHA / ONE_MINUS_CONSTANT_ALPHA.
            opaque: blend(false, D3D11_BLEND_ONE, D3D11_BLEND_ZERO, D3D11_BLEND_ONE, D3D11_BLEND_ZERO)?,
            grains: blend(true, D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_INV_SRC_ALPHA)?,
            constant: blend(true, D3D11_BLEND_BLEND_FACTOR, D3D11_BLEND_INV_BLEND_FACTOR, D3D11_BLEND_ONE, D3D11_BLEND_ZERO)?,
            raster,
            device: device.clone(),
        })
    }

    /// Makes everything `effect` needs (shaders, the studio environment), so
    /// the first frame of a transition costs no more than the rest.
    pub fn prepare(&self, effect: &str) -> Result<()> {
        match kind(effect)? {
            Kind::Fade => Ok(()),
            Kind::Sand(_) => self.sand_shaders().map(|_| ()),
            Kind::Effect(i) => {
                self.effect_shader(i)?;
                if needs_environment(i) {
                    self.environment()?;
                }
                Ok(())
            }
        }
    }

    /// The state every draw starts from, its targets cleared to opaque black.
    fn begin(&self, ctx: &ID3D11DeviceContext, targets: &[Option<ID3D11RenderTargetView>], (w, h): (u32, u32)) {
        // SAFETY: state and draws on the caller's context, with our own live objects.
        unsafe {
            ctx.OMSetRenderTargets(Some(targets), None);
            ctx.OMSetDepthStencilState(None, 0);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            ctx.RSSetState(&self.raster);
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            for rtv in targets.iter().flatten() {
                ctx.ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 1.0]);
            }
            ctx.PSSetSamplers(0, Some(&[Some(self.linear.clone()), Some(self.linear.clone()), Some(self.linear.clone()), Some(self.linear.clone()), Some(self.nearest.clone())]));
        }
    }

    /// [`Fx::draw`] twice in one go, for a side (`None`) that is a live
    /// picture this can't read: `dark` as if that side were black, `light` as
    /// if it were white, exactly. Only sand at a progress between 0 and 1 has
    /// it (the grains are its cost, and are moved once): false, and nothing
    /// drawn, for anything else.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_pair(&self, ctx: &ID3D11DeviceContext, dark: &ID3D11RenderTargetView, light: &ID3D11RenderTargetView, size: (u32, u32), effect: &str, progress: f32, from: Option<Src>, to: Option<Src>) -> Result<bool> {
        let Kind::Sand(style) = kind(effect)? else { return Ok(false) };
        if !(progress > 0.0 && progress < 1.0) {
            return Ok(false);
        }
        self.begin(ctx, &[Some(dark.clone()), Some(light.clone())], size);
        let side = |s: &Option<Src>| s.as_ref().map_or((2, [1.0, 1.0, 0.0, 0.0], None), |s| (1, s.uv, Some(s.srv.clone())));
        let ((rgba_a, uv_a, a), (rgba_b, uv_b, b)) = (side(&from), side(&to));
        let push = EffectPush { res: [size.0 as f32, size.1 as f32], progress, style, pid_base: 0, fill: 0, rgba_a, rgba_b, uv_a, uv_b, paper: 0, ink: 0, clock: 0.0, ink_style: 0 };
        let result = self.draw_sand(ctx, style, push, &[a.clone(), a, b.clone(), b], true);
        // SAFETY: unbinding the caller's views and both targets.
        unsafe {
            ctx.PSSetShaderResources(0, Some(&[None, None, None, None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
        result.map(|()| true)
    }

    /// Draws `effect` at `progress` (0–1, linear) from `from` to `to` into
    /// `rtv`, a `size` target, replacing everything in it.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, ctx: &ID3D11DeviceContext, rtv: &ID3D11RenderTargetView, size: (u32, u32), effect: &str, progress: f32, from: Src, to: Src) -> Result<()> {
        let kind = kind(effect)?;
        let (w, h) = size;
        self.begin(ctx, &[Some(rtv.clone())], size);
        let result = if progress <= 0.0 || progress >= 1.0 || kind == Kind::Fade {
            // render_video: plain old or new at the ends; the fade mixes by smoothstep.
            let mix = if progress <= 0.0 {
                0.0
            } else if progress >= 1.0 {
                1.0
            } else {
                progress * progress * (3.0 - 2.0 * progress)
            };
            self.draw_fade(ctx, &from, &to, mix);
            Ok(())
        } else {
            let push = EffectPush {
                res: [w as f32, h as f32],
                progress,
                style: 0,
                pid_base: 0,
                fill: 0,
                rgba_a: 1,
                rgba_b: 1,
                uv_a: from.uv,
                uv_b: to.uv,
                paper: 0,
                ink: 0,
                clock: 0.0,
                ink_style: 0,
            };
            // Set 0 and set 1: the RGBA view as both luma and chroma, as paper-vk binds it.
            let views = [Some(from.srv.clone()), Some(from.srv.clone()), Some(to.srv.clone()), Some(to.srv.clone())];
            match kind {
                Kind::Effect(i) => self.draw_effect(ctx, i, push, &views),
                Kind::Sand(style) => self.draw_sand(ctx, style, push, &views, false),
                Kind::Fade => unreachable!(),
            }
        };
        // SAFETY: unbinding our views, so the caller may use the pictures as targets.
        unsafe { ctx.PSSetShaderResources(0, Some(&[None, None, None, None, None])) };
        result
    }

    fn draw_effect(&self, ctx: &ID3D11DeviceContext, i: usize, mut push: EffectPush, views: &[Option<ID3D11ShaderResourceView>; 4]) -> Result<()> {
        let ps = self.effect_shader(i)?;
        push.progress = push.progress.clamp(0.0, 1.0);
        push.style = shaders::EFFECT_PS[i].1;
        let environment = if needs_environment(i) { Some(self.environment()?) } else { None };
        // SAFETY: our shaders, buffers and the caller's views on the caller's context.
        unsafe {
            ctx.UpdateSubresource(&self.push, 0, None, (&raw const push).cast(), 0, 0);
            ctx.VSSetShader(&self.effect_vs, None);
            ctx.PSSetShader(&ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.push.clone()), Some(self.palette.clone())]));
            ctx.PSSetShaderResources(0, Some(views));
            ctx.PSSetShaderResources(4, Some(&[environment]));
            ctx.OMSetBlendState(&self.opaque, None, u32::MAX);
            ctx.Draw(3, 0);
        }
        Ok(())
    }

    fn draw_sand(&self, ctx: &ID3D11DeviceContext, style: i32, mut push: EffectPush, views: &[Option<ID3D11ShaderResourceView>; 4], pair: bool) -> Result<()> {
        let (mut base_ps, grain_vs, mut grain_ps) = self.sand_shaders()?;
        if pair {
            (base_ps, grain_ps) = self.sand_pair_shaders()?;
        }
        let (first, count) = catalog::sand_window(style, push.progress);
        push.style = style;
        push.pid_base = first;
        // SAFETY: our shaders, buffers and the caller's views on the caller's context.
        unsafe {
            ctx.UpdateSubresource(&self.push, 0, None, (&raw const push).cast(), 0, 0);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.push.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.push.clone())]));
            ctx.PSSetShaderResources(0, Some(views));
            // The base pass: a fullscreen triangle, no blending.
            ctx.VSSetShader(&self.effect_vs, None);
            ctx.PSSetShader(&base_ps, None);
            ctx.OMSetBlendState(&self.opaque, None, u32::MAX);
            ctx.Draw(3, 0);
            // The grains: one point each in skwd, here an instanced square.
            ctx.VSSetShader(&grain_vs, None);
            ctx.PSSetShader(&grain_ps, None);
            ctx.OMSetBlendState(&self.grains, None, u32::MAX);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.DrawInstanced(4, count as u32, 0, 0);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        }
        Ok(())
    }

    /// render_fade_to: the old picture, then the new one over it at `mix`.
    fn draw_fade(&self, ctx: &ID3D11DeviceContext, from: &Src, to: &Src, mix: f32) {
        let a = BlitPush::of(from.uv);
        let b = BlitPush::of(to.uv);
        // SAFETY: our shaders and buffers and the caller's views on the caller's context.
        unsafe {
            ctx.VSSetShader(&self.fade_vs, None);
            ctx.PSSetShader(&self.fade_ps, None);
            ctx.UpdateSubresource(&self.blit_a, 0, None, (&raw const a).cast(), 0, 0);
            ctx.UpdateSubresource(&self.blit_b, 0, None, (&raw const b).cast(), 0, 0);
            // With mix 0 the second pass would leave the first unchanged, with 1 replace it: skip it.
            if mix < 1.0 {
                ctx.VSSetConstantBuffers(0, Some(&[Some(self.blit_a.clone())]));
                ctx.PSSetConstantBuffers(0, Some(&[Some(self.blit_a.clone())]));
                ctx.PSSetShaderResources(0, Some(&[Some(from.srv.clone())]));
                ctx.OMSetBlendState(&self.opaque, None, u32::MAX);
                ctx.Draw(3, 0);
            }
            if mix > 0.0 {
                ctx.VSSetConstantBuffers(0, Some(&[Some(self.blit_b.clone())]));
                ctx.PSSetConstantBuffers(0, Some(&[Some(self.blit_b.clone())]));
                ctx.PSSetShaderResources(0, Some(&[Some(to.srv.clone())]));
                if mix < 1.0 {
                    ctx.OMSetBlendState(&self.constant, Some(&[mix; 4]), u32::MAX);
                } else {
                    ctx.OMSetBlendState(&self.opaque, None, u32::MAX);
                }
                ctx.Draw(3, 0);
            }
        }
    }

    fn effect_shader(&self, i: usize) -> Result<ID3D11PixelShader> {
        if let Some(ps) = &self.effect_ps.borrow()[i] {
            return Ok(ps.clone());
        }
        let ps = pixel_shader(&self.device, shaders::EFFECT_PS[i].2)?;
        self.effect_ps.borrow_mut()[i] = Some(ps.clone());
        Ok(ps)
    }

    fn sand_shaders(&self) -> Result<(ID3D11PixelShader, ID3D11VertexShader, ID3D11PixelShader)> {
        if let Some(s) = &*self.sand.borrow() {
            return Ok(s.clone());
        }
        let s = (pixel_shader(&self.device, shaders::SAND_BASE_PS)?, vertex_shader(&self.device, shaders::GRAIN_VS)?, pixel_shader(&self.device, shaders::GRAIN_PS)?);
        *self.sand.borrow_mut() = Some(s.clone());
        Ok(s)
    }

    fn sand_pair_shaders(&self) -> Result<(ID3D11PixelShader, ID3D11PixelShader)> {
        if let Some(s) = &*self.sand_pair.borrow() {
            return Ok(s.clone());
        }
        let s = (pixel_shader(&self.device, shaders::SAND_BASE_PAIR_PS)?, pixel_shader(&self.device, shaders::GRAIN_PAIR_PS)?);
        *self.sand_pair.borrow_mut() = Some(s.clone());
        Ok(s)
    }

    fn environment(&self) -> Result<ID3D11ShaderResourceView> {
        if let Some(v) = &*self.environment.borrow() {
            return Ok(v.clone());
        }
        let (w, h) = ENVIRONMENT_SIZE;
        let rgba = miniz_oxide::inflate::decompress_to_vec_zlib(ENVIRONMENT_Z).map_err(|_| Error::new(E_INVALIDARG, "environment map"))?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: rgba.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 };
        let mut tex = None;
        // SAFETY: `rgba` is w×h×4 bytes and outlives the call.
        unsafe { self.device.CreateTexture2D(&desc, Some(&data), Some(&mut tex))? };
        let tex = tex.ok_or_else(Error::empty)?;
        let view_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } },
        };
        let mut view = None;
        // SAFETY: a view of the texture just made.
        unsafe { self.device.CreateShaderResourceView(&tex, Some(&view_desc), Some(&mut view))? };
        let view = view.ok_or_else(Error::empty)?;
        *self.environment.borrow_mut() = Some(view.clone());
        Ok(view)
    }
}

/// skwd-paper `effect_requires_environment`: slat-turn and sunlit-arcade.
fn needs_environment(i: usize) -> bool {
    matches!(shaders::EFFECT_PS[i].0, "slat-turn" | "sunlit-arcade")
}

fn vertex_shader(device: &ID3D11Device, code: &[u8]) -> Result<ID3D11VertexShader> {
    let mut s = None;
    // SAFETY: bytecode compiled by build.rs.
    unsafe { device.CreateVertexShader(code, None, Some(&mut s))? };
    s.ok_or_else(Error::empty)
}

fn pixel_shader(device: &ID3D11Device, code: &[u8]) -> Result<ID3D11PixelShader> {
    let mut s = None;
    // SAFETY: bytecode compiled by build.rs.
    unsafe { device.CreatePixelShader(code, None, Some(&mut s))? };
    s.ok_or_else(Error::empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_has_a_shader() {
        for name in NAMES {
            assert!(kind(name).is_ok(), "{name}");
        }
        assert!(kind("drawing").is_err());
        assert_eq!(shaders::EFFECT_PS.len(), EFFECTS.len() + STUDIO.len());
        for (i, name) in EFFECTS.iter().enumerate() {
            assert_eq!(shaders::EFFECT_PS[i].0, *name);
            assert_eq!(shaders::EFFECT_PS[i].1, i as i32);
        }
    }

    #[test]
    fn environment_is_skwds() {
        use sha2::Digest;
        let rgba = miniz_oxide::inflate::decompress_to_vec_zlib(ENVIRONMENT_Z).unwrap();
        assert_eq!(rgba.len(), (ENVIRONMENT_SIZE.0 * ENVIRONMENT_SIZE.1 * 4) as usize);
        let hash: String = sha2::Sha256::digest(&rgba).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hash, "a50383269b3993a29dd1a988d3eac67411b1fef17c38eb5cd3b27347fca5f463");
    }

    #[test]
    fn push_sizes_match_paper_vk() {
        assert_eq!(size_of::<EffectPush>(), 80);
        assert_eq!(size_of::<BlitPush>(), 48);
    }
}
