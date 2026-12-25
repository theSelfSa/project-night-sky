// Adapted from skwd-wall by liixini (MIT), src/rendering/scene/pipeline/{create,
// textures,atlas_resources}.rs at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc
// (its wgpu pipeline, rewritten for Direct3D 11).
//! The cards' draw on Direct3D 11: one instanced draw of six vertices a card
//! from a buffer of [`InstanceRaw`], into any render target (the picker's
//! swap chain's buffer, or the tests' offscreen picture).
//!
//! It runs on whatever device it is given: the island's own (the graphics
//! card, or WARP when there is none) or one of its own for tests.

use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_SRV_DIMENSION_TEXTURE2D, D3D11_SRV_DIMENSION_TEXTURE2DARRAY};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_BOX, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_INSTANCE_DATA, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_RESOURCE_MISC_GENERATE_MIPS,
    D3D11_SAMPLER_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_TEX2D_ARRAY_SRV, D3D11_TEX2D_SRV, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout,
    ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R32G32B32A32_UINT, DXGI_SAMPLE_DESC};
use windows::core::{Result, s};

use super::atlas::{AtlasMap, FAR_H, FAR_SIZE, FAR_W, NEAR_CAP, NEAR_H, NEAR_MIPS, NEAR_W};
use super::instance::{Globals, InstanceRaw};
use super::scene::Frame;
use super::shaders::{ITEM_PS, ITEM_VS};

fn fail() -> windows::core::Error {
    windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
}

/// A texture and the view the shader reads it through.
struct Tex {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

pub struct Pipeline {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    blend: ID3D11BlendState,
    sampler: ID3D11SamplerState,
    globals: ID3D11Buffer,
    instances: Option<(ID3D11Buffer, usize)>,
    /// How much of the next draws shows (the picker fading in and out).
    pub fade: f32,
    /// Near pictures went up since the smaller sizes were last made.
    mips_owed: std::cell::Cell<bool>,
    near: Option<Tex>,
    far: Option<(Tex, u32)>,
    full: Option<(Tex, u32, u32)>,
    /// What a binding without its own texture reads: one clear pixel.
    blank_array: Tex,
    blank: Tex,
}

impl Pipeline {
    /// Whether the device was lost (a driver update or reset, the card
    /// removed): the pipeline must be made again, on WARP if need be.
    pub fn lost(&self) -> bool {
        // SAFETY: a query on our own device.
        unsafe { self.device.GetDeviceRemovedReason().is_err() }
    }

    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self> {
        // SAFETY: COM object creation on `device`; every object is owned here.
        unsafe {
            let (mut vs, mut ps, mut layout) = (None, None, None);
            device.CreateVertexShader(ITEM_VS, None, Some(&mut vs))?;
            device.CreatePixelShader(ITEM_PS, None, Some(&mut ps))?;
            let elements: Vec<D3D11_INPUT_ELEMENT_DESC> = (0..15u32)
                .map(|i| D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("LOC"),
                    SemanticIndex: i,
                    Format: if i == 8 { DXGI_FORMAT_R32G32B32A32_UINT } else { DXGI_FORMAT_R32G32B32A32_FLOAT },
                    InputSlot: 0,
                    AlignedByteOffset: i * 16,
                    InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                    InstanceDataStepRate: 1,
                })
                .collect();
            device.CreateInputLayout(&elements, ITEM_VS, Some(&mut layout))?;
            let target = D3D11_RENDER_TARGET_BLEND_DESC {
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
            device.CreateBlendState(&D3D11_BLEND_DESC { RenderTarget: [target; 8], ..Default::default() }, Some(&mut blend))?;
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
            let mut globals = None;
            device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: size_of::<Globals>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut globals))?;
            Ok(Self {
                device: device.clone(),
                context: context.clone(),
                vs: vs.ok_or_else(fail)?,
                ps: ps.ok_or_else(fail)?,
                layout: layout.ok_or_else(fail)?,
                blend: blend.ok_or_else(fail)?,
                sampler: sampler.ok_or_else(fail)?,
                globals: globals.ok_or_else(fail)?,
                instances: None,
                fade: 1.0,
                mips_owed: std::cell::Cell::new(false),
                near: None,
                far: None,
                full: None,
                blank_array: Self::texture(device, 1, 1, 1, 1, false, true)?,
                blank: Self::texture(device, 1, 1, 1, 1, false, false)?,
            })
        }
    }

    /// A BGRA texture (an array of `layers` when `array`), cleared.
    fn texture(device: &ID3D11Device, w: u32, h: u32, layers: u32, mips: u32, mipmapped: bool, array: bool) -> Result<Tex> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: mips,
            ArraySize: layers,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | if mipmapped { D3D11_BIND_RENDER_TARGET.0 } else { 0 }) as u32,
            CPUAccessFlags: 0,
            MiscFlags: if mipmapped { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
        };
        let view = if array {
            D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2DArray: D3D11_TEX2D_ARRAY_SRV { MostDetailedMip: 0, MipLevels: mips, FirstArraySlice: 0, ArraySize: layers } },
            }
        } else {
            D3D11_SHADER_RESOURCE_VIEW_DESC { Format: DXGI_FORMAT_B8G8R8A8_UNORM, ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D, Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: mips } } }
        };
        // SAFETY: a texture and view of our own.
        unsafe {
            let (mut texture, mut srv) = (None, None);
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or_else(fail)?;
            device.CreateShaderResourceView(&texture, Some(&view), Some(&mut srv))?;
            Ok(Tex { texture, view: srv.ok_or_else(fail)? })
        }
    }

    /// The atlas's textures, made for `map` (the far tier grows by being
    /// made again, empty: its slots are then filled again).
    pub fn ensure_atlas(&mut self, map: &AtlasMap) -> Result<bool> {
        let mut fresh = false;
        if self.near.is_none() {
            self.near = Some(Self::texture(&self.device, NEAR_W, NEAR_H, NEAR_CAP, NEAR_MIPS, true, true)?);
            fresh = true;
        }
        if self.far.as_ref().is_none_or(|(_, layers)| *layers < map.far_layers) {
            self.far = Some((Self::texture(&self.device, FAR_SIZE, FAR_SIZE, map.far_layers, 1, false, true)?, map.far_layers));
            fresh = true;
        }
        Ok(fresh)
    }

    fn put(&self, texture: &ID3D11Texture2D, sub: u32, at: (u32, u32), pixels: &[u8], w: u32, h: u32) {
        if pixels.len() < (w * h * 4) as usize {
            return;
        }
        let area = D3D11_BOX { left: at.0, top: at.1, front: 0, right: at.0 + w, bottom: at.1 + h, back: 1 };
        // SAFETY: `pixels` holds w × h BGRA pixels; the box is inside the subresource.
        unsafe { self.context.UpdateSubresource(texture, sub, Some(&area), pixels.as_ptr().cast(), w * 4, 0) };
    }

    /// Near slot `slot`: `pixels` at NEAR_W × NEAR_H (see `atlas::fit`), and
    /// its mips.
    pub fn upload_near(&self, slot: u32, pixels: &[u8]) {
        let Some(near) = &self.near else { return };
        if slot >= NEAR_CAP {
            return;
        }
        self.put(&near.texture, slot * NEAR_MIPS, (0, 0), pixels, NEAR_W, NEAR_H);
        // Project Night Sky: the smaller sizes are made once before the next draw, not
        // per picture: each time is the whole array's, and an open puts up
        // twenty pictures at once.
        self.mips_owed.set(true);
    }

    /// Far slot `slot`: `pixels` at FAR_W × FAR_H.
    pub fn upload_far(&self, slot: u32, pixels: &[u8]) {
        let Some((far, layers)) = &self.far else { return };
        let (layer, x, y) = AtlasMap::far_px(slot);
        if layer < *layers {
            self.put(&far.texture, layer, (x, y), pixels, FAR_W, FAR_H);
        }
    }

    /// The full-size picture a card shows (`Ctx::full`), any size; 0 × 0
    /// lets it go.
    pub fn set_full(&mut self, pixels: &[u8], w: u32, h: u32) -> Result<()> {
        let mut slot = self.full.take();
        let r = self.fill(&mut slot, pixels, w, h);
        self.full = slot;
        r
    }

    fn fill(&self, slot: &mut Option<(Tex, u32, u32)>, pixels: &[u8], w: u32, h: u32) -> Result<()> {
        if w == 0 || h == 0 {
            *slot = None;
            return Ok(());
        }
        if slot.as_ref().is_none_or(|(_, mw, mh)| (*mw, *mh) != (w, h)) {
            *slot = Some((Self::texture(&self.device, w, h, 1, 1, false, false)?, w, h));
        }
        if let Some((tex, _, _)) = slot.as_ref() {
            self.put(&tex.texture, 0, (0, 0), pixels, w, h);
        }
        Ok(())
    }

    /// Draws `frame` over what `target` holds (`size` its pixels), the
    /// frame laid out in a `res` space (DIPs: `size` over the scale).
    pub fn draw(&mut self, target: &ID3D11RenderTargetView, size: (u32, u32), res: (f32, f32), frame: &Frame, time: f32) -> Result<()> {
        let n = frame.instances.len();
        let globals = Globals { resolution: [res.0, res.1], time, vis: frame.vis * self.fade, clip: frame.clip.unwrap_or([0.0, 0.0, res.0, res.1]) };
        if n == 0 {
            return Ok(());
        }
        if self.instances.as_ref().is_none_or(|(_, cap)| *cap < n) {
            let cap = n.next_power_of_two().max(64);
            let mut buffer = None;
            let desc = D3D11_BUFFER_DESC { ByteWidth: (cap * size_of::<InstanceRaw>()) as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() };
            // SAFETY: a buffer of our own.
            unsafe { self.device.CreateBuffer(&desc, None, Some(&mut buffer))? };
            self.instances = Some((buffer.ok_or_else(fail)?, cap));
        }
        let Some((buffer, _)) = &self.instances else { return Err(fail()) };
        if self.mips_owed.replace(false)
            && let Some(near) = &self.near
        {
            // SAFETY: the view of our own mipmapped texture.
            unsafe { self.context.GenerateMips(&near.view) };
        }
        let near = self.near.as_ref().map_or(&self.blank_array.view, |t| &t.view).clone();
        let far = self.far.as_ref().map_or(&self.blank_array.view, |(t, _)| &t.view).clone();
        let full = self.full.as_ref().map_or(&self.blank.view, |(t, _, _)| &t.view).clone();
        // SAFETY: drawing with our own objects on this context; the mapped
        // buffer holds at least `n` instances and is unmapped before the draw.
        unsafe {
            let c = &self.context;
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))?;
            std::ptr::copy_nonoverlapping(frame.instances.as_ptr(), map.pData.cast::<InstanceRaw>(), n);
            c.Unmap(buffer, 0);
            c.UpdateSubresource(&self.globals, 0, None, (&raw const globals).cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: size.0 as f32, Height: size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.OMSetBlendState(&self.blend, None, u32::MAX);
            // Direct2D draws on the same context, and leaves its own state.
            c.RSSetState(None);
            c.OMSetDepthStencilState(None, 0);
            c.GSSetShader(None, None);
            c.HSSetShader(None, None);
            c.DSSetShader(None, None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.IASetInputLayout(&self.layout);
            let stride = size_of::<InstanceRaw>() as u32;
            c.IASetVertexBuffers(0, 1, Some(&Some(buffer.clone())), Some(&stride), Some(&0));
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.globals.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.globals.clone())]));
            c.PSSetShaderResources(1, Some(&[Some(near), Some(far), None, Some(full)]));
            c.PSSetSamplers(3, Some(&[Some(self.sampler.clone())]));
            c.DrawInstanced(6, n as u32, 0, 0);
            c.PSSetShaderResources(1, Some(&[None, None, None, None]));
            c.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    pub fn device_ref(&self) -> &ID3D11Device {
        &self.device
    }
}
