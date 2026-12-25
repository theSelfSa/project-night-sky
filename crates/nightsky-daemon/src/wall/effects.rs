//! The transitions the paper plays: skwd-paper's, by name, exactly as it
//! draws, chooses and times them (`nightsky-paperfx`), and Project Night Sky's own as an
//! extra family (`nightsky:<id>`). Themes no longer choose one.
//!
//! skwd-paper's rules, from its source (MIT):
//! - "random" is uniform over its 30 effects and 9 sand styles. Here the
//!   Studio effects are in it too, the last few played are left out, and so
//!   are the two that go through nothing but black ([`BLACK`]); and what
//!   plays never looks like either of the two before it ([`Look`]);
//! - 600 ms unless set, clamped 50 to 10 000 ms; the Studio effects have
//!   preset lengths. Here each has a length of its own unless one is set
//!   ([`own_ms`]): at 600 ms most are over before they're seen;
//! - progress reaches the shaders linear (each eases itself);
//! - reduced motion doesn't turn transitions off; performance mode does
//!   (here: battery saver with "lighter on battery", which plays the fade).
//!
//! [`Skwd`] draws them. They draw opaque, so a side that is a live wallpaper
//! under the paper (Wallpaper Engine) is worked out from two draws: see
//! [`Skwd::draw`].

use nightsky_paperfx::{EFFECTS, FADE, Fx, NAMES, SAND, STUDIO};
use nightsky_theme::WallTransition;
use windows::Win32::Graphics::Direct3D11::*;
use windows::core::Result;

/// The prefix of Project Night Sky's own family.
pub const NIGHTSKY: &str = "nightsky:";

/// The built-in fade.
pub const PLAIN: Effect = Effect::Skwd(FADE);

/// How long `effect` plays, in ms: with none set (0) its own length; a
/// Studio effect's preset with preset timing on; else the setting, clamped
/// as skwd clamps it.
pub fn duration_ms(effect: &str, configured: u32, preset_timing: bool) -> u32 {
    if configured == 0 {
        return own_ms(effect);
    }
    nightsky_paperfx::duration_ms(effect, configured.max(nightsky_engine::EFFECT_MS_MIN), preset_timing)
}

/// The length that shows `effect` well: long enough to see what it does,
/// short enough never to wait for. The grains need the longest.
fn own_ms(effect: &str) -> u32 {
    nightsky_paperfx::studio_ms(effect).unwrap_or(match nightsky_paperfx::family(effect) {
        _ if effect == FADE => 700,
        Some("fade") => 1000,
        Some("wipe") => 1100,
        Some("warp") => 1300,
        Some("break") => 1500,
        Some("sand") => 2200,
        _ => 1000,
    })
}

/// How many of the last random ones aren't picked again.
pub const LATELY: usize = 12;

/// Those with a moment of nothing but black between the two wallpapers: only
/// by name.
const BLACK: [&str; 2] = ["circle-crop", "fadecolor"];

/// What a transition looks like from across the room. skwd's families go by
/// how one is made: by those, sand, a circle and a heart all opening from
/// the middle were three kinds, and played one after another as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// It gathers in, opens from or zooms about the middle.
    Middle,
    /// It goes across the screen.
    Across,
    /// It comes apart, or runs all over.
    Apart,
    /// Little more than a fade.
    Fade,
}

/// How often each look comes up against the others.
const LOOKS: [(Look, u64); 4] = [(Look::Middle, 2), (Look::Across, 2), (Look::Apart, 2), (Look::Fade, 1)];

/// How many changes pass before a look may come up again.
const LOOKS_APART: usize = 2;

fn look(name: &str) -> Look {
    match name {
        "iris" | "circle-crop" | "ink-splash" | "inkwell-drop" | "zoom-blur-pull" | "crosswarp" | "directional-scaled" | "photo-cutout" | "paper-heart" => Look::Middle,
        "directional" | "directional-wipe" | "crosshatch" | "polka-dots-curtain" | "heat-melt" | "slat-turn" | "crop-relay" | "sunlit-arcade" | "sand-murmuration" => Look::Across,
        "voronoi-shatter" | "mosaic-tumble" | "puzzle-right" | "randomsquares" | "perlin" | "plasma-flow" | "smoke" | "glitch-displace" | "chromatic-bloom" => Look::Apart,
        // The rest of the sand all gathers into a shape in the middle.
        _ if SAND.contains(&name) => Look::Middle,
        _ => Look::Fade,
    }
}

/// A random one: first how it looks, never as either of the last two, then
/// one that looks so, but none of `lately` (the newest last).
fn pick(nanos: u64, lately: &[&str]) -> &'static str {
    // The clock counts in hundreds: mixed, so every one can come up.
    let mixed = (nanos ^ (nanos >> 31)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let just: Vec<Look> = lately.iter().rev().take(LOOKS_APART).map(|n| look(n)).collect();
    let looks: Vec<Look> = LOOKS.iter().filter(|(l, _)| !just.contains(l)).flat_map(|&(l, often)| std::iter::repeat_n(l, often as usize)).collect();
    let shows = looks[((mixed >> 48) % looks.len() as u64) as usize];
    let pool: Vec<&'static str> = EFFECTS.iter().chain(&SAND).chain(&STUDIO).copied().filter(|n| look(n) == shows && !BLACK.contains(n) && !lately.contains(n)).collect();
    pool.get((((mixed >> 16) & 0xFFFF_FFFF) % pool.len().max(1) as u64) as usize).copied().unwrap_or(FADE)
}

/// A transition, once chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// One of skwd-paper's, by name.
    Skwd(&'static str),
    /// One of Project Night Sky's own.
    NightSky(WallTransition),
}

impl Effect {
    /// As the settings write it.
    pub fn name(self) -> String {
        match self {
            Self::Skwd(n) => n.to_string(),
            Self::NightSky(t) => format!("{NIGHTSKY}{}", t.id()),
        }
    }

    /// As people read it, the same words as in Settings; Project Night Sky's own says
    /// so where skwd has one of that name too (Settings shows them apart).
    pub fn title(self) -> String {
        let id = match self {
            Self::Skwd(n) => n,
            Self::NightSky(t) => t.id(),
        };
        match (self, id) {
            (Self::Skwd(_), "fadecolor") => "Fade through colour".into(),
            (Self::Skwd(_), "randomsquares") => "Random squares".into(),
            (Self::Skwd(_), "polka-dots-curtain") => "Polka-dot curtain".into(),
            (Self::Skwd(_), "pixelfade-wave") => "Pixel fade wave".into(),
            (Self::Skwd(_), "crosswarp") => "Cross warp".into(),
            (Self::Skwd(_), "sand-mobius") => "Sand Möbius".into(),
            (Self::Skwd(_), "fade") => "Plain fade".into(),
            (Self::NightSky(_), _) if NAMES.contains(&id) => format!("{} (Project Night Sky)", words(id)),
            _ => words(id),
        }
    }
}

/// An id as words: "clock-sweep" is "Clock sweep".
fn words(id: &str) -> String {
    let words = id.replace('-', " ");
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Every transition the picker's T goes through: the plain fade, skwd's
/// effects, sand and Studio, then Project Night Sky's own.
pub fn offered() -> Vec<Effect> {
    let skwd = std::iter::once(FADE).chain(EFFECTS).chain(SAND).chain(STUDIO).map(Effect::Skwd);
    skwd.chain(WallTransition::ALL.iter().copied().filter(|t| super::fx::built(*t)).map(Effect::NightSky)).collect()
}

/// A name as the settings or a picture's own record write it: one of
/// skwd's, or `nightsky:<id>`. None for anything else ("random" included).
pub fn parse(name: &str) -> Option<Effect> {
    let name = name.trim();
    if let Some(id) = name.strip_prefix(NIGHTSKY) {
        return WallTransition::parse(id).map(Effect::NightSky);
    }
    NAMES.iter().find(|n| **n == name).map(|n| Effect::Skwd(n))
}

/// One of Project Night Sky's transitions as named before (a picture's own record, the
/// picker's choice): skwd's of the same name where there is one, else
/// Project Night Sky's own family.
pub fn from_old(t: WallTransition) -> Effect {
    NAMES.iter().find(|n| **n == t.id()).map_or(Effect::NightSky(t), |n| Effect::Skwd(n))
}

/// A name from before or from now: skwd's, `nightsky:<id>`, or one of
/// Project Night Sky's old ids (mapped as [`from_old`]).
pub fn read(name: &str) -> Option<Effect> {
    parse(name).or_else(|| WallTransition::parse(name).map(from_old))
}

/// The transition that plays when `asked` is asked for: "random" (or a name
/// nothing knows) picks any but those of `lately`; performance mode plays
/// the fade.
pub fn choose(asked: &str, nanos: u64, lately: &[&str], performance: bool) -> Effect {
    if performance {
        return PLAIN;
    }
    read(asked).unwrap_or_else(|| Effect::Skwd(pick(nanos, lately)))
}

mod compiled {
    include!(concat!(env!("OUT_DIR"), "/paper_shaders.rs"));
}

/// The uniforms of the paper's own shaders (`shaders/paper/paper.hlsl`).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PaperUniforms {
    head: [f32; 4],
}

/// A texture to draw into and read from.
struct Plate {
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

/// skwd-paper's transitions, drawn on the paper.
pub struct Skwd {
    device: ID3D11Device,
    /// None if they couldn't be made: every name is the fade then.
    fx: Option<Fx>,
    vs: ID3D11VertexShader,
    /// skwd's fade where a side is see-through (its own draws opaque).
    fade: ID3D11PixelShader,
    /// Two opaque draws made one with the live side see-through.
    matte: ID3D11PixelShader,
    uniforms: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    /// One pixel each, in place of a live side.
    clear: ID3D11ShaderResourceView,
    black: ID3D11ShaderResourceView,
    white: ID3D11ShaderResourceView,
    /// The two draws, kept for the length of a transition.
    draws: Option<((u32, u32), Plate, Plate)>,
    /// The new side part of the way to the live one, over black and over
    /// white, while it goes there.
    mixes: Option<((u32, u32), Plate, Plate)>,
    /// The effects the driver has built its programs for, each with whether
    /// for a live side.
    built: Vec<(String, bool)>,
}

/// A screen-size picture, whole (paperfx's uv is scale, then offset).
fn src(srv: &ID3D11ShaderResourceView) -> nightsky_paperfx::Src {
    nightsky_paperfx::Src { srv: srv.clone(), uv: [1.0, 1.0, 0.0, 0.0] }
}

fn fail() -> windows::core::Error {
    windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
}

impl Skwd {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        // SAFETY: COM object creation from bytecode compiled at build time.
        unsafe {
            let (mut vs, mut fade, mut matte, mut uniforms, mut sampler) = (None, None, None, None, None);
            device.CreateVertexShader(compiled::PAPER_VS, None, Some(&mut vs))?;
            device.CreatePixelShader(compiled::PAPER_FADE, None, Some(&mut fade))?;
            device.CreatePixelShader(compiled::PAPER_MATTE, None, Some(&mut matte))?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: size_of::<PaperUniforms>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            device.CreateBuffer(&desc, None, Some(&mut uniforms))?;
            let s = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            device.CreateSamplerState(&s, Some(&mut sampler))?;
            Ok(Self {
                fx: Fx::new(device).inspect_err(|e| crate::log::warn(format!("wallpaper: skwd's transitions couldn't be made ({e}); changes fade"))).ok(),
                vs: vs.ok_or_else(fail)?,
                fade: fade.ok_or_else(fail)?,
                matte: matte.ok_or_else(fail)?,
                uniforms: uniforms.ok_or_else(fail)?,
                sampler: sampler.ok_or_else(fail)?,
                clear: pixel(device, [0; 4])?,
                black: pixel(device, [0, 0, 0, 255])?,
                white: pixel(device, [255; 4])?,
                draws: None,
                mixes: None,
                built: Vec::new(),
                device: device.clone(),
            })
        }
    }

    /// Every transition is there, not only the fade.
    pub fn whole(&self) -> bool {
        self.fx.is_some()
    }

    /// Readies `effect` (its shaders, a map it reads; with a live side, the
    /// plates it needs) before progress 0, so none of it is in the
    /// transition's time.
    ///
    /// The driver builds its own program for a shader at the first draw with
    /// it, and progress 0 draws the old picture plainly: the effect's first
    /// draw was the second frame, with the clock running, and held it for
    /// 28 ms (sand) to 141 ms (paper heart). So each effect is drawn once
    /// here, out of sight, and the card waited for.
    pub fn prepare(&mut self, ctx: &ID3D11DeviceContext, effect: &str, live: Option<(u32, u32)>) -> Result<()> {
        if effect == FADE {
            return Ok(());
        }
        if let Some(size) = live {
            self.plates(size)?;
        }
        let Some(fx) = &self.fx else { return Ok(()) };
        fx.prepare(effect)?;
        let this = (effect.to_string(), live.is_some());
        if self.built.contains(&this) {
            return Ok(());
        }
        const SIZE: (u32, u32) = (64, 64);
        let out = plate(&self.device, SIZE)?;
        if live.is_some() {
            let light = plate(&self.device, SIZE)?;
            self.both(fx, ctx, &out, &light, SIZE, effect, 0.5, None, Some(&self.white))?;
            self.unstate(ctx);
            self.pass(ctx, &out.rtv, SIZE, &self.matte, 0.5, &self.black, &self.white);
        } else {
            fx.draw(ctx, &out.rtv, SIZE, effect, 0.5, src(&self.black), src(&self.white))?;
            self.unstate(ctx);
        }
        self.built.push(this);
        self.finish(ctx)
    }

    /// `effect` with its live side (none) black in `dark`, white in `light`.
    #[allow(clippy::too_many_arguments)]
    fn both(&self, fx: &Fx, ctx: &ID3D11DeviceContext, dark: &Plate, light: &Plate, size: (u32, u32), effect: &str, p: f32, from: Option<&ID3D11ShaderResourceView>, to: Option<&ID3D11ShaderResourceView>) -> Result<()> {
        if fx.draw_pair(ctx, &dark.rtv, &light.rtv, size, effect, p, from.map(src), to.map(src))? {
            return Ok(());
        }
        for (plate, live) in [(dark, &self.black), (light, &self.white)] {
            fx.draw(ctx, &plate.rtv, size, effect, p, src(from.unwrap_or(live)), src(to.unwrap_or(live)))?;
        }
        Ok(())
    }

    /// Waits until the card has drawn everything asked of it (half a second
    /// at most).
    fn finish(&self, ctx: &ID3D11DeviceContext) -> Result<()> {
        let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
        let mut query = None;
        let since = std::time::Instant::now();
        // SAFETY: a query of our own; GetData fills a local of the size an
        // event's answer has (a BOOL).
        unsafe {
            self.device.CreateQuery(&desc, Some(&mut query))?;
            let query = query.ok_or_else(fail)?;
            ctx.End(&query);
            loop {
                let mut done = windows::core::BOOL(0);
                ctx.GetData(&query, Some((&raw mut done).cast()), size_of::<windows::core::BOOL>() as u32, 0)?;
                if done.as_bool() || since.elapsed() > std::time::Duration::from_millis(500) {
                    return Ok(());
                }
                std::thread::sleep(std::time::Duration::from_micros(500));
            }
        }
    }

    /// The plates let go (they are two screens large).
    pub fn rest(&mut self) {
        self.draws = None;
        self.mixes = None;
    }

    /// One frame with the new side `share` of the way (linear; it eases as
    /// the fade does) from its still `to` to the live wallpaper under the
    /// paper.
    ///
    /// As in [`Skwd::draw`], the effect shows `c + k * side`: drawn with a
    /// side of `still * (1 - m)`, then one of `m` more, what is between the
    /// two is `k * m`, how far the live one shows.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_turning(&mut self, ctx: &ID3D11DeviceContext, rtv: &ID3D11RenderTargetView, size: (u32, u32), effect: &str, p: f32, from: &ID3D11ShaderResourceView, to: &ID3D11ShaderResourceView, share: f32) -> Result<()> {
        if self.mixes.as_ref().is_none_or(|(s, ..)| *s != size) {
            self.mixes = None;
            self.mixes = Some((size, plate(&self.device, size)?, plate(&self.device, size)?));
        }
        let Some((_, pale, bright)) = &self.mixes else { return Err(fail()) };
        if effect == FADE || !(p > 0.0 && p < 1.0) || self.fx.is_none() {
            self.pass(ctx, &pale.rtv, size, &self.fade, share, to, &self.clear);
            self.pass(ctx, rtv, size, &self.fade, p, from, &pale.srv);
            return Ok(());
        }
        self.pass(ctx, &pale.rtv, size, &self.fade, share, to, &self.black);
        self.pass(ctx, &bright.rtv, size, &self.fade, share, to, &self.white);
        self.plates(size)?;
        let (Some((_, dark, light)), Some((_, pale, bright)), Some(fx)) = (&self.draws, &self.mixes, &self.fx) else { return Err(fail()) };
        for (out, side) in [(dark, pale), (light, bright)] {
            fx.draw(ctx, &out.rtv, size, effect, p, src(from), src(&side.srv))?;
        }
        self.unstate(ctx);
        self.pass(ctx, rtv, size, &self.matte, p, &dark.srv, &light.srv);
        Ok(())
    }

    fn plates(&mut self, size: (u32, u32)) -> Result<()> {
        if self.draws.as_ref().is_none_or(|(s, ..)| *s != size) {
            self.draws = None;
            self.draws = Some((size, plate(&self.device, size)?, plate(&self.device, size)?));
        }
        Ok(())
    }

    /// One frame of `effect` at linear progress `p`, each side a screen-size
    /// picture, or none for a live wallpaper under the paper: the paper is
    /// see-through there as far as the effect shows that side.
    ///
    /// skwd's effects draw opaque. Every one shows a mix of its two sides,
    /// `out = c + k * live`; drawn with black for the live side that is `c`,
    /// with white `c + k`, so `c` at alpha `1 - k` over the real live side
    /// is the effect with it. (An effect that bends its sides bends only the
    /// picture's: the live one stays in place.)
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ctx: &ID3D11DeviceContext, rtv: &ID3D11RenderTargetView, size: (u32, u32), effect: &str, p: f32, from: Option<&ID3D11ShaderResourceView>, to: Option<&ID3D11ShaderResourceView>) -> Result<()> {
        if let (Some(a), Some(b), Some(fx)) = (from, to, &self.fx) {
            fx.draw(ctx, rtv, size, effect, p, src(a), src(b))?;
            self.unstate(ctx);
            return Ok(());
        }
        let ends = !(p > 0.0 && p < 1.0);
        if effect == FADE || ends || self.fx.is_none() || (from.is_none() && to.is_none()) {
            self.pass(ctx, rtv, size, &self.fade, p, from.unwrap_or(&self.clear), to.unwrap_or(&self.clear));
            return Ok(());
        }
        self.plates(size)?;
        let (Some((_, dark, light)), Some(fx)) = (&self.draws, &self.fx) else { return Err(fail()) };
        self.both(fx, ctx, dark, light, size, effect, p, from, to)?;
        self.unstate(ctx);
        self.pass(ctx, rtv, size, &self.matte, p, &dark.srv, &light.srv);
        Ok(())
    }

    /// The state paperfx leaves set, back to what the other drawing expects.
    fn unstate(&self, ctx: &ID3D11DeviceContext) {
        // SAFETY: state of the caller's context.
        unsafe {
            ctx.RSSetState(None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.OMSetRenderTargets(None, None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(&self, ctx: &ID3D11DeviceContext, rtv: &ID3D11RenderTargetView, size: (u32, u32), ps: &ID3D11PixelShader, p: f32, a: &ID3D11ShaderResourceView, b: &ID3D11ShaderResourceView) {
        use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
        let u = PaperUniforms { head: [p, 0.0, 0.0, 0.0] };
        // SAFETY: drawing with our own objects on the caller's thread and context.
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: size.0 as f32, Height: size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.IASetInputLayout(None);
            ctx.UpdateSubresource(&self.uniforms, 0, None, (&u as *const PaperUniforms).cast(), 0, 0);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.uniforms.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(a.clone()), Some(b.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
    }
}

fn texture(device: &ID3D11Device, size: (u32, u32), bind: D3D11_BIND_FLAG, pixels: Option<&[u8; 4]>) -> Result<ID3D11Texture2D> {
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.0.max(1),
        Height: size.1.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    };
    let data = pixels.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr().cast(), SysMemPitch: 4, SysMemSlicePitch: 0 });
    let mut t = None;
    // SAFETY: a texture of our own; pixels are given only for a 1x1 one.
    unsafe { device.CreateTexture2D(&desc, data.as_ref().map(|d| d as *const _), Some(&mut t))? };
    t.ok_or_else(fail)
}

/// A one-pixel picture (BGRA).
fn pixel(device: &ID3D11Device, bgra: [u8; 4]) -> Result<ID3D11ShaderResourceView> {
    let t = texture(device, (1, 1), D3D11_BIND_SHADER_RESOURCE, Some(&bgra))?;
    let mut srv = None;
    // SAFETY: a view of our own texture.
    unsafe { device.CreateShaderResourceView(&t, None, Some(&mut srv))? };
    srv.ok_or_else(fail)
}

fn plate(device: &ID3D11Device, size: (u32, u32)) -> Result<Plate> {
    let t = texture(device, size, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET, None)?;
    let (mut rtv, mut srv) = (None, None);
    // SAFETY: views of our own texture.
    unsafe {
        device.CreateRenderTargetView(&t, None, Some(&mut rtv))?;
        device.CreateShaderResourceView(&t, None, Some(&mut srv))?;
    }
    Ok(Plate { rtv: rtv.ok_or_else(fail)?, srv: srv.ok_or_else(fail)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_random(e: Effect) -> bool {
        !BLACK.iter().any(|n| Effect::Skwd(n) == e) && EFFECTS.iter().chain(&SAND).chain(&STUDIO).any(|n| Effect::Skwd(n) == e)
    }

    #[test]
    fn every_name_reads_back_and_random_never_repeats_soon() {
        for e in offered() {
            assert_eq!(parse(&e.name()), Some(e));
            assert!(!e.title().is_empty() && !e.title().contains('-') || e.title() == "Polka-dot curtain", "{}", e.title());
        }
        let titles: std::collections::HashSet<String> = offered().into_iter().map(Effect::title).collect();
        assert_eq!(titles.len(), offered().len(), "no two read the same");
        assert!(offered().len() > 45, "skwd's 45 and Project Night Sky's own");
        assert_eq!(parse(" photo-cutout "), Some(Effect::Skwd("photo-cutout")));
        assert_eq!(parse("random"), None);
        assert_eq!(parse("nightsky:ink-bleed"), Some(Effect::NightSky(WallTransition::InkBleed)));
        assert_eq!(parse("nightsky:nonsense"), None);
        assert_eq!(Effect::NightSky(WallTransition::Hanko).name(), "nightsky:hanko");
        assert_eq!(Effect::Skwd("zoom-blur-pull").title(), "Zoom blur pull");
        // Windows' clock steps in 100 ns: every one still comes up.
        let mut lately: Vec<&'static str> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for i in 0..400u64 {
            let e = choose("random", 1_700_000_000_000_000_000 + i * 100, &lately, false);
            let Effect::Skwd(name) = e else { panic!("{e:?}") };
            assert!(in_random(e) && !lately.contains(&name), "{name} after {lately:?}");
            seen.insert(name);
            lately.push(name);
            if lately.len() > LATELY {
                lately.remove(0);
            }
        }
        assert_eq!(seen.len(), EFFECTS.len() + SAND.len() + STUDIO.len() - BLACK.len(), "all but those that go black");
    }

    /// Over thousands of changes none comes up much more than another, each
    /// comes up, no two in three look alike, and the plain fade never plays.
    #[test]
    fn random_is_even_and_never_looks_the_same_twice() {
        let mut lately: Vec<&'static str> = Vec::new();
        let mut times: std::collections::HashMap<&str, u32> = Default::default();
        let (mut now, mut step) = (1_700_000_000_000_000_000u64, 7u64);
        const CHANGES: u32 = 42_000;
        for _ in 0..CHANGES {
            step = step.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            now += 1_000_000_000 + (step >> 40) * 100;
            let name = pick(now, &lately);
            assert!(!lately.contains(&name) && name != FADE, "{name} after {lately:?}");
            assert!(lately.iter().rev().take(LOOKS_APART).all(|n| look(n) != look(name)), "{name} looks like one of {lately:?}");
            *times.entry(name).or_default() += 1;
            lately.push(name);
            if lately.len() > LATELY {
                lately.remove(0);
            }
        }
        let mut times: Vec<(u32, &str)> = times.into_iter().map(|(n, t)| (t, n)).collect();
        times.sort_unstable();
        for (n, name) in &times {
            println!("{name:<20} {:>5.2} % {:?}", f64::from(*n) * 100.0 / f64::from(CHANGES), look(name));
        }
        assert_eq!(times.len(), EFFECTS.len() + SAND.len() + STUDIO.len() - BLACK.len());
        let share = |n: u32| f64::from(n) / f64::from(CHANGES);
        assert!(share(times[0].0) > 0.01 && share(times[times.len() - 1].0) < 0.04, "{:?} to {:?}", times[0], times[times.len() - 1]);
        // What a fresh start picks first is any of them too.
        assert!((0..200u64).map(|i| pick(now + i * 12_345_600, &[])).collect::<std::collections::HashSet<_>>().len() > 30);
    }

    #[test]
    fn without_skwds_every_name_fades() {
        let gpu = super::super::gpu::Gpu::warp().unwrap();
        let mut fx = Skwd::new(&gpu.device).unwrap();
        assert!(fx.whole());
        let size = (8, 8);
        let (a, b) = (gpu.picture(&[200u8, 0, 0, 255].repeat(64), 8, 8).unwrap(), gpu.picture(&[0u8, 100, 0, 255].repeat(64), 8, 8).unwrap());
        let out = gpu.canvas(size).unwrap();
        let rtv = out.target(&gpu).unwrap();
        fx.draw(gpu.context(), &rtv, size, "fade", 0.3, Some(a.view()), Some(b.view())).unwrap();
        let whole = gpu.read(&out).unwrap();
        // Readied once each, with the see-through drawing when one side is live.
        fx.prepare(gpu.context(), "sand-galaxy", None).unwrap();
        fx.prepare(gpu.context(), "sand-galaxy", Some(size)).unwrap();
        fx.prepare(gpu.context(), "fade", Some(size)).unwrap();
        fx.prepare(gpu.context(), "sand-galaxy", None).unwrap();
        assert_eq!(fx.built, [("sand-galaxy".to_string(), false), ("sand-galaxy".to_string(), true)]);
        fx.draw(gpu.context(), &rtv, size, "fade", 0.3, Some(a.view()), Some(b.view())).unwrap();
        assert_eq!(whole, gpu.read(&out).unwrap(), "readying leaves nothing behind");
        fx.fx = None;
        fx.prepare(gpu.context(), "sand-galaxy", None).unwrap();
        fx.draw(gpu.context(), &rtv, size, "sand-galaxy", 0.3, Some(a.view()), Some(b.view())).unwrap();
        let alone = gpu.read(&out).unwrap();
        assert!(whole.iter().zip(&alone).all(|(w, a)| w.abs_diff(*a) <= 1), "{:?} {:?}", &whole[..4], &alone[..4]);
    }

    /// Sand with a live side is drawn once for both its plates: each is what
    /// drawing it alone gives, whichever side is live.
    #[test]
    fn sand_drawn_once_for_two_is_the_same_as_twice() {
        let gpu = super::super::gpu::Gpu::warp().unwrap();
        let fx = Skwd::new(&gpu.device).unwrap();
        let size = (96u32, 60u32);
        let ramp: Vec<u8> = (0..size.0 * size.1).flat_map(|i| [(i % 96 * 2) as u8, (i / 96 * 4) as u8, 90, 255]).collect();
        let picture = gpu.picture(&ramp, size.0, size.1).unwrap();
        let plates = [gpu.canvas(size).unwrap(), gpu.canvas(size).unwrap()];
        let rtvs = [plates[0].target(&gpu).unwrap(), plates[1].target(&gpu).unwrap()];
        let sand = fx.fx.as_ref().unwrap();
        for (effect, p) in [("sand-galaxy", 0.3), ("sand-galaxy", 0.45), ("sand-tornado", 0.6), ("sand-bloom", 0.5)] {
            for live_from in [false, true] {
                let side = |live: bool, l: Option<&ID3D11ShaderResourceView>| if live { l.map(src) } else { Some(src(picture.view())) };
                assert!(sand.draw_pair(gpu.context(), &rtvs[0], &rtvs[1], size, effect, p, side(live_from, None), side(!live_from, None)).unwrap());
                fx.unstate(gpu.context());
                let once = [gpu.read(&plates[0]).unwrap(), gpu.read(&plates[1]).unwrap()];
                assert_ne!(once[0], once[1], "{effect}: the live side shows");
                for (n, level) in [&fx.black, &fx.white].into_iter().enumerate() {
                    sand.draw(gpu.context(), &rtvs[n], size, effect, p, side(live_from, Some(level)).unwrap(), side(!live_from, Some(level)).unwrap()).unwrap();
                    fx.unstate(gpu.context());
                    let alone = gpu.read(&plates[n]).unwrap();
                    let most = alone.iter().zip(&once[n]).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                    assert!(most <= 1, "{effect} at {p}, live from {live_from}, plate {n}: {most} off");
                }
            }
        }
        assert!(!sand.draw_pair(gpu.context(), &rtvs[0], &rtvs[1], size, "smoke", 0.5, None, Some(src(picture.view()))).unwrap());
    }

    /// A live side is see-through just as far as the effect shows it: the
    /// frame laid over a live colour is the effect drawn with that colour.
    #[test]
    fn a_live_side_shows_through_as_the_effect_shows_it() {
        let gpu = super::super::gpu::Gpu::warp().unwrap();
        assert!(gpu.software, "known as Windows' software renderer");
        let mut fx = Skwd::new(&gpu.device).unwrap();
        let size = (160u32, 100u32);
        let picture: Vec<u8> = (0..size.1).flat_map(|y| (0..size.0).flat_map(move |x| [(x * 255 / 160) as u8, (y * 255 / 100) as u8, 90, 255])).collect();
        let picture = gpu.picture(&picture, size.0, size.1).unwrap();
        let live = [200u8, 120, 40, 255];
        let solid = gpu.picture(&live.repeat((size.0 * size.1) as usize), size.0, size.1).unwrap();
        let out = gpu.canvas(size).unwrap();
        let rtv = out.target(&gpu).unwrap();
        let mut off = Vec::new();
        for name in NAMES {
            for (into, p) in [(true, 0.0), (true, 0.5), (true, 1.0), (false, 0.5)] {
                let (a, b) = if into { (Some(picture.view()), None) } else { (None, Some(picture.view())) };
                fx.draw(gpu.context(), &rtv, size, name, p, a, b).unwrap();
                let over = gpu.read(&out).unwrap();
                let (a, b) = if into { (picture.view(), solid.view()) } else { (solid.view(), picture.view()) };
                fx.draw(gpu.context(), &rtv, size, name, p, Some(a), Some(b)).unwrap();
                let real = gpu.read(&out).unwrap();
                let mut sum = 0u64;
                for (o, r) in over.chunks_exact(4).zip(real.chunks_exact(4)) {
                    for c in 0..3 {
                        let shown = u32::from(o[c]) + (u32::from(live[c]) * (255 - u32::from(o[3])) + 127) / 255;
                        sum += u64::from(shown.min(255).abs_diff(u32::from(r[c])));
                    }
                }
                let mean = sum as f64 / f64::from(size.0 * size.1 * 3);
                if p == 0.0 || p == 1.0 {
                    assert!(mean < 0.6, "{name} at {p}: {mean:.2}, its ends are exact");
                    let clear = over.chunks_exact(4).all(|o| o[3] == if p == 0.0 { 255 } else { 0 });
                    assert!(clear, "{name} at {p}: opaque first, see-through last");
                } else {
                    off.push((mean, name, into));
                }
            }
        }
        off.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (mean, name, into) in &off {
            println!("{name:<20} {} {mean:.2}", if *into { "into live " } else { "out of live" });
        }
        let close = off.iter().filter(|o| o.0 < 3.0).count();
        assert!(close * 10 >= off.len() * 8, "{close} of {} within 3 of 255", off.len());
    }

    /// A still turning into the live wallpaper part of the way: laid over a
    /// live side that looks just like the still, nothing of it is seen.
    #[test]
    fn a_still_turning_live_mid_transition_shows_no_seam() {
        let gpu = super::super::gpu::Gpu::warp().unwrap();
        let mut fx = Skwd::new(&gpu.device).unwrap();
        let size = (160u32, 100u32);
        let from: Vec<u8> = (0..size.1).flat_map(|y| (0..size.0).flat_map(move |x| [(x * 255 / 160) as u8, (y * 255 / 100) as u8, 90, 255])).collect();
        let from = gpu.picture(&from, size.0, size.1).unwrap();
        let live = [200u8, 120, 40, 255];
        let still = gpu.picture(&live.repeat((size.0 * size.1) as usize), size.0, size.1).unwrap();
        let out = gpu.canvas(size).unwrap();
        let rtv = out.target(&gpu).unwrap();
        let mut off = Vec::new();
        for name in NAMES {
            for (p, share) in [(0.5, 0.2), (0.5, 0.5), (0.7, 0.8), (1.0, 0.5)] {
                fx.draw_turning(gpu.context(), &rtv, size, name, p, from.view(), still.view(), share).unwrap();
                let over = gpu.read(&out).unwrap();
                fx.draw(gpu.context(), &rtv, size, name, p, Some(from.view()), Some(still.view())).unwrap();
                let real = gpu.read(&out).unwrap();
                let mut sum = 0u64;
                for (o, r) in over.chunks_exact(4).zip(real.chunks_exact(4)) {
                    for c in 0..3 {
                        let shown = u32::from(o[c]) + (u32::from(live[c]) * (255 - u32::from(o[3])) + 127) / 255;
                        sum += u64::from(shown.min(255).abs_diff(u32::from(r[c])));
                    }
                }
                let mean = sum as f64 / f64::from(size.0 * size.1 * 3);
                if p == 1.0 {
                    assert!(mean < 1.0, "{name} over, still turning: {mean:.2}");
                }
                off.push((mean, name, share));
            }
        }
        off.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (mean, name, share) in off.iter().take(12) {
            println!("{name:<20} {share} {mean:.2}");
        }
        let close = off.iter().filter(|o| o.0 < 3.0).count();
        assert!(close * 10 >= off.len() * 8, "{close} of {} within 3 of 255", off.len());
    }

    /// Between two bright wallpapers nothing random picks goes black: how
    /// bright each is at its darkest.
    #[test]
    fn nothing_random_picks_goes_black_between_two_bright_wallpapers() {
        let gpu = super::super::gpu::Gpu::warp().unwrap();
        let mut fx = Skwd::new(&gpu.device).unwrap();
        let size = (320u32, 200u32);
        let bright = |flip: bool| -> Vec<u8> { (0..size.1).flat_map(|y| (0..size.0).flat_map(move |x| { let v = (150 + (x * 80 / 320 + y * 20 / 200)) as u8; if flip { [v, 180, 230, 255] } else { [230, v, 170, 255] } })).collect() };
        let (a, b) = (gpu.picture(&bright(false), size.0, size.1).unwrap(), gpu.picture(&bright(true), size.0, size.1).unwrap());
        let out = gpu.canvas(size).unwrap();
        let rtv = out.target(&gpu).unwrap();
        let mut least = Vec::new();
        for name in EFFECTS.iter().chain(&SAND).chain(&STUDIO) {
            let mut low = (f64::MAX, 0.0);
            for n in 1..20 {
                let p = n as f32 / 20.0;
                fx.draw(gpu.context(), &rtv, size, name, p, Some(a.view()), Some(b.view())).unwrap();
                let px = gpu.read(&out).unwrap();
                let mean = px.chunks_exact(4).map(|c| f64::from(c[0]) + f64::from(c[1]) + f64::from(c[2])).sum::<f64>() / f64::from(size.0 * size.1 * 3);
                if mean < low.0 {
                    low = (mean, p);
                }
            }
            least.push((low.0, low.1, *name));
        }
        least.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (mean, p, name) in &least {
            println!("{name:<20} {mean:>5.0} of 190 at {p:.2}");
        }
        let black: Vec<&str> = least.iter().filter(|l| l.0 < 20.0 && in_random(Effect::Skwd(l.2))).map(|l| l.2).collect();
        assert!(black.is_empty(), "{black:?}");
    }

    #[test]
    fn timing_is_skwds_with_studios_presets() {
        assert_eq!(duration_ms("iris", 600, true), 600);
        assert_eq!(duration_ms("iris", 20, true), 50, "clamped");
        assert_eq!(duration_ms("iris", 60_000, true), 10_000);
        assert_eq!(duration_ms("paper-heart", 600, true), 3900, "its preset");
        assert_eq!(duration_ms("photo-cutout", 600, true), 3400);
        assert_eq!(duration_ms("slat-turn", 600, true), 3400);
        assert_eq!(duration_ms("crop-relay", 600, true), 3000);
        assert_eq!(duration_ms("sunlit-arcade", 600, true), 3100);
        assert_eq!(duration_ms("paper-heart", 800, false), 800, "presets off: the setting");
        // None set: each its own.
        assert_eq!((duration_ms("paper-heart", 0, false), duration_ms("iris", 0, true), duration_ms("sand-galaxy", 0, true)), (3900, 1100, 2200));
        for name in NAMES {
            assert!((700..=3900).contains(&duration_ms(name, 0, true)), "{name}");
        }
    }

    #[test]
    fn older_names_map_to_skwds_where_one_exists() {
        assert_eq!(from_old(WallTransition::Fade), Effect::Skwd("fade"));
        assert_eq!(from_old(WallTransition::Iris), Effect::Skwd("iris"));
        assert_eq!(from_old(WallTransition::Pixelate), Effect::Skwd("pixelate"));
        assert_eq!(from_old(WallTransition::InkBleed), Effect::NightSky(WallTransition::InkBleed), "no skwd one: Project Night Sky's own family");
        assert_eq!(read("ink-bleed"), Some(Effect::NightSky(WallTransition::InkBleed)));
        assert_eq!(read("iris"), Some(Effect::Skwd("iris")));
        assert_eq!(read("sand-helix"), Some(Effect::Skwd("sand-helix")));
        assert_eq!(read("random"), None);
    }

    #[test]
    fn choosing_follows_the_setting_and_performance_mode_fades() {
        assert_eq!(choose("iris", 1, &[], false), Effect::Skwd("iris"));
        assert_eq!(choose("nightsky:hanko", 1, &[], false), Effect::NightSky(WallTransition::Hanko));
        assert!(in_random(choose("random", 7, &[], false)));
        assert!(in_random(choose("what", 7, &[], false)), "a name nothing knows: random");
        assert_eq!(choose("paper-heart", 1, &[], true), Effect::Skwd("fade"), "performance mode");
        assert_eq!(choose("random", 1, &[], true), Effect::Skwd("fade"));
    }
}
