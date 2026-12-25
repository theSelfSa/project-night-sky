//! The engine drawn offscreen: every view draws its cards and goes still,
//! frame strips to look at, and what a frame costs.
//!
//! - `cargo test --bin nightskyd engine::tests` runs the checks (on WARP).
//! - `... engine_strips -- --ignored --nocapture` writes a PNG per view to
//!   `NIGHTSKY_STRIPS` (or the system's temp folder): six moments of a step.
//! - `... engine_costs -- --ignored --nocapture` prints each view's frame
//!   cost at 2560 × 1600 on the card and on WARP, as `picker_costs` did for
//!   the old picker: the wall time from the frame's start until the card has
//!   drawn it (the scene built, pictures put up, backdrop and cards drawn),
//!   48 frames with the focus moving, the quietest of three runs.

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_QUERY_DESC, D3D11_QUERY_EVENT,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Query, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::Result;

use super::atlas::{AtlasMap, FAR_H, FAR_W, NEAR_H, NEAR_W, fit};
use super::instance::{InstanceRaw, SOURCE_FULL, UNFRAMED_RECT};
use super::layout::{self, CardCorners, ExtraParams, GridParams, HexParams, Mode, SliceParams};
use super::pipeline::Pipeline;
use super::scene::{Card, Ctx, Frame, Scene};

const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const THUMB: (u32, u32) = (384, 240);

/// A test picture: a sky in hue `h` (0 to 1) with a pale sun, BGRA.
fn picture(h: f32, w: u32, ht: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity((w * ht * 4) as usize);
    let hue = |t: f32| -> [f32; 3] {
        let a = std::f32::consts::TAU * (h + t * 0.12);
        [0.5 + 0.4 * a.cos(), 0.5 + 0.4 * (a - 2.1).cos(), 0.5 + 0.4 * (a + 2.1).cos()]
    };
    for y in 0..ht {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / ht as f32);
            let c = hue(v);
            let sun = (1.0 - ((u - 0.7).powi(2) + (v - 0.35).powi(2)).sqrt() / 0.12).clamp(0.0, 1.0);
            let shade = 0.55 + 0.45 * (1.0 - v);
            let rgb = c.map(|k| ((k * shade) * (1.0 - sun) + sun).clamp(0.0, 1.0));
            px.extend_from_slice(&[(rgb[2] * 255.0) as u8, (rgb[1] * 255.0) as u8, (rgb[0] * 255.0) as u8, 255]);
        }
    }
    px
}

fn average(px: &[u8]) -> [f32; 4] {
    let n = (px.len() / 4).max(1) as f32;
    let mut s = [0.0f32; 3];
    for p in px.chunks_exact(4) {
        s[0] += f32::from(p[2]);
        s[1] += f32::from(p[1]);
        s[2] += f32::from(p[0]);
    }
    [s[0] / n / 255.0, s[1] / n / 255.0, s[2] / n / 255.0, 1.0]
}

fn slices() -> SliceParams {
    SliceParams { parallax: false, shadows: true, offset_x: 0.0, offset_y: 0.0, slice_w: 135.0, expanded_w: 924.0, slice_h: 520.0, spacing: -30.0, skew: -28.0, edge_tilt: 0.0, visible_count: 12, corners: CardCorners::round(10.0), wobble: false, wobble_strength: 0.0 }
}

/// Each view with its own defaults: what S1 shows; the twelve styles are
/// presets of these.
fn views() -> Vec<(&'static str, Mode)> {
    vec![("slices", Mode::Slices), ("depth", Mode::Depth), ("hexagons", Mode::Hex), ("grid", Mode::Grid), ("hand", Mode::Hand), ("collection", Mode::Collection)]
}

/// A device of its own: the graphics card, or WARP.
fn device(kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    // SAFETY: COM object creation; both are returned owned.
    unsafe {
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
        Ok((device.ok_or_else(windows::core::Error::empty)?, context.ok_or_else(windows::core::Error::empty)?))
    }
}

/// An offscreen picture to draw cards into.
struct Offscreen {
    texture: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    size: (u32, u32),
}

impl Offscreen {
    fn new(device: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        // SAFETY: a texture and target view of our own.
        unsafe {
            let (mut texture, mut target) = (None, None);
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.ok_or_else(windows::core::Error::empty)?;
            device.CreateRenderTargetView(&texture, None, Some(&mut target))?;
            Ok(Self { texture, target: target.ok_or_else(windows::core::Error::empty)?, size })
        }
    }

    fn clear(&self, context: &ID3D11DeviceContext, rgba: [f32; 4]) {
        // SAFETY: our own target view.
        unsafe { context.ClearRenderTargetView(&self.target, &rgba) };
    }

    /// Its pixels (BGRA, premultiplied), read back.
    fn read(&self, device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Vec<u8>> {
        // SAFETY: a staging texture of our own, read within its row pitch and unmapped.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            self.texture.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging: ID3D11Texture2D = staging.ok_or_else(windows::core::Error::empty)?;
            context.CopyResource(&staging, &self.texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let (w, h) = (desc.Width as usize, desc.Height as usize);
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                out.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), w * 4));
            }
            context.Unmap(&staging, 0);
            Ok(out)
        }
    }
}

struct Bench {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pipe: Pipeline,
    atlas: AtlasMap,
    scene: Scene,
    cards: Vec<Card>,
    thumbs: Vec<Vec<u8>>,
    off: Offscreen,
    backdrop: Frame,
}

impl Bench {
    fn new(kind: D3D_DRIVER_TYPE, size: (u32, u32), mode: Mode, n: usize) -> Self {
        let (device, context) = device(kind).expect("a device");
        let mut pipe = Pipeline::new(&device, &context).expect("the card pipeline");
        let thumbs: Vec<Vec<u8>> = (0..n).map(|i| picture((i % 12) as f32 / 12.0, THUMB.0, THUMB.1)).collect();
        let cards: Vec<Card> = thumbs.iter().enumerate().map(|(i, t)| Card { key: 1000 + i as u64, w: 1920, h: 1200, colour: average(t), live: i % 7 == 3, favourite: i % 5 == 1, ticked: i % 4 == 2 }).collect();
        let atlas = AtlasMap::new(n);
        pipe.ensure_atlas(&atlas).expect("the atlas");
        let back = picture(0.55, size.0, size.1);
        pipe.set_full(&back, size.0, size.1).expect("the backdrop");
        let backdrop = Frame { instances: vec![backdrop(size, 0.82)], vis: 1.0, ..Default::default() };
        let xp = ExtraParams { depth: Default::default(), collection: Default::default(), hand: Default::default() };
        let mut scene = Scene::new(mode, slices(), GridParams::default(), HexParams::default(), &xp);
        scene.set_viewport(size.0 as f32, size.1 as f32);
        scene.loop_around = true;
        scene.reset_to_index(n / 3, n);
        let off = Offscreen::new(&device, size).expect("an offscreen picture");
        Self { device, context, pipe, atlas, scene, cards, thumbs, off, backdrop }
    }

    /// The focus one card on, as a key moves it.
    fn next(&mut self) {
        let n = self.cards.len();
        self.scene.kb_nav = true;
        self.scene.set_current((self.scene.current + 1) % n, n);
    }

    /// One frame's work: springs, the scene, pictures up for what it asked.
    /// True when it built a frame.
    fn step(&mut self, dt: f32) -> bool {
        let built = self.scene.tick(dt, Ctx { cards: &self.cards, atlas: Some(&mut self.atlas), outline: [0.95, 0.75, 0.3, 1.0], full: None }).is_some();
        let frame = self.scene.frame();
        for &(idx, slot) in &frame.near_jobs {
            self.pipe.upload_near(slot, &fit(&self.thumbs[idx], THUMB.0, THUMB.1, NEAR_W, NEAR_H));
            self.atlas.near.mark_ready(self.cards[idx].key);
        }
        for &(idx, slot) in &frame.far_jobs {
            self.pipe.upload_far(slot, &fit(&self.thumbs[idx], THUMB.0, THUMB.1, FAR_W, FAR_H));
            self.atlas.far.mark_ready(self.cards[idx].key);
        }
        if !frame.near_jobs.is_empty() || !frame.far_jobs.is_empty() {
            // The pictures are up: the next frame shows them.
            self.scene.touch();
        }
        built
    }

    fn draw(&mut self) {
        self.off.clear(&self.context, CLEAR);
        let size = self.off.size;
        let res = (size.0 as f32, size.1 as f32);
        self.pipe.draw(&self.off.target, size, res, &self.backdrop, 0.0).expect("the backdrop");
        self.pipe.draw(&self.off.target, size, res, self.scene.frame(), 0.0).expect("the cards");
    }

    /// Until the card has drawn everything asked of it.
    fn finish(&self) {
        let mut q: Option<ID3D11Query> = None;
        // SAFETY: an event query of our own, polled until the card signals it.
        unsafe {
            self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q)).expect("a query");
            let q = q.expect("a query");
            self.context.End(&q);
            self.context.Flush();
            let began = Instant::now();
            let mut done = windows::core::BOOL(0);
            while began.elapsed() < Duration::from_secs(2) {
                if self.context.GetData(&q, Some((&raw mut done).cast()), size_of::<windows::core::BOOL>() as u32, 0).is_ok() && done.as_bool() {
                    break;
                }
            }
        }
    }

    /// Steps until nothing moves (at most `max` frames): how many it took.
    fn settle(&mut self, max: usize) -> usize {
        for k in 0..max {
            self.step(1.0 / 60.0);
            if !self.scene.is_animating() {
                return k + 1;
            }
        }
        max
    }

    fn pixels(&self) -> Vec<u8> {
        self.off.read(&self.device, &self.context).expect("read back")
    }
}

/// The picker's wallpaper behind, sharp, dimmed by `light` (1: not at all).
fn backdrop(size: (u32, u32), light: f32) -> InstanceRaw {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let mut i = InstanceRaw { rect: [w * 0.5, h * 0.5, w * 0.5, h * 0.5], fill: [0.0, 0.0, 0.0, 1.0], params: [0.0, 0.0, 1.0, 1.0], tint: [0.0, 0.0, 0.0, 1.0 - light], ..Default::default() };
    i.misc = [SOURCE_FULL, 0, 0, UNFRAMED_RECT];
    let (co, cs) = layout::cover_crop(w, h, w, h);
    i.crop = [co[0], co[1], cs[0], cs[1]];
    i
}

fn px_at(px: &[u8], w: u32, x: f32, y: f32) -> [u8; 4] {
    let (x, y) = (x.max(0.0) as usize, y.max(0.0) as usize);
    let o = (y * w as usize + x) * 4;
    [px[o], px[o + 1], px[o + 2], px[o + 3]]
}

#[test]
fn every_view_draws_its_cards_and_goes_still() {
    // SAFETY: COM for this test thread (WARP needs none, but the strips' PNG does).
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    for (name, mode) in views() {
        let mut b = Bench::new(D3D_DRIVER_TYPE_WARP, (1280, 800), mode, 40);
        let took = b.settle(240);
        assert!(took < 240, "{name}: still moving after 4 s");
        // Still: nothing more to draw, frame after frame.
        assert!(!b.step(1.0 / 60.0) && !b.step(1.0 / 60.0), "{name}: a frame at rest");
        let frame = b.scene.frame();
        assert!(!frame.instances.is_empty(), "{name}: no cards");
        assert!(frame.instances.iter().any(|i| i.misc[0] == 1 || i.misc[0] == 2), "{name}: no pictures from the atlas");
        let focus = frame.hits.iter().find(|h| h.index == b.scene.current).copied();
        assert!(focus.is_some(), "{name}: the focus isn't drawn");
        b.draw();
        let px = b.pixels();
        let f = focus.unwrap_or_else(|| unreachable!());
        let at = px_at(&px, 1280, f.cx, f.cy);
        let back = px_at(&px, 1280, 4.0, 4.0);
        assert_ne!(at, back, "{name}: the focus looks like the backdrop");
        // A step moves, then settles again.
        b.next();
        assert!(b.step(1.0 / 60.0), "{name}: a step drew nothing");
        assert!(b.settle(240) < 240, "{name}: a step never settled");
    }
}

#[test]
fn a_card_without_its_picture_shows_its_colour() {
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let mut b = Bench::new(D3D_DRIVER_TYPE_WARP, (1280, 800), Mode::Grid, 12);
    // No atlas: every card is its colour, never blank.
    b.scene.tick(1.0 / 60.0, Ctx { cards: &b.cards, atlas: None, outline: [1.0; 4], full: None });
    let frame = b.scene.frame();
    let bodies: Vec<&InstanceRaw> = frame.instances.iter().filter(|i| i.misc[2] == 1).collect();
    assert!(!bodies.is_empty());
    for i in bodies {
        assert_eq!(i.misc[0], 0);
        assert!(i.fill[3] > 0.99 && i.fill[..3].iter().any(|c| *c > 0.05));
    }
}

/// Writes one PNG per view: six moments of a step (0, 40, 80, 130, 200 and
/// 400 ms after it), three across, at half size.
#[test]
#[ignore = "writes frame strips to look at"]
fn engine_strips() {
    // SAFETY: COM for this test thread (WIC writes the PNGs).
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let dir = std::env::var_os("NIGHTSKY_STRIPS").map_or_else(|| std::env::temp_dir().join("nightsky-picker-strips"), std::path::PathBuf::from);
    let _ = std::fs::create_dir_all(&dir);
    let (w, h) = (1280u32, 800u32);
    let (tw, th) = (w / 2, h / 2);
    for (name, mode) in views() {
        let mut b = Bench::new(D3D_DRIVER_TYPE_HARDWARE, (w, h), mode, 40);
        b.settle(240);
        b.next();
        let mut sheet = vec![0u8; (tw * 3 * th * 2 * 4) as usize];
        let mut t = 0.0f32;
        for (k, at) in [0.0f32, 0.04, 0.08, 0.13, 0.2, 0.4].into_iter().enumerate() {
            while t + 1e-4 < at {
                b.step(1.0 / 120.0);
                t += 1.0 / 120.0;
            }
            if k == 0 {
                b.step(1.0 / 120.0);
            }
            b.draw();
            let small = fit(&b.pixels(), w, h, tw, th);
            let (cx, cy) = ((k as u32 % 3) * tw, (k as u32 / 3) * th);
            for y in 0..th {
                let src = (y * tw * 4) as usize;
                let dst = (((cy + y) * tw * 3 + cx) * 4) as usize;
                sheet[dst..dst + (tw * 4) as usize].copy_from_slice(&small[src..src + (tw * 4) as usize]);
            }
        }
        let path = dir.join(format!("{name}.png"));
        nightsky_win::image::save_png(&path, &sheet, tw * 3, th * 2).expect("the strip");
        println!("{}", path.display());
    }
}

/// Each view's frame cost at 2560 × 1600: p50 / p90 ms on the card and on
/// WARP, and the first frame on opening with the atlas kept ready.
#[test]
#[ignore = "measures: prints each view's frame cost"]
fn engine_costs() {
    // SAFETY: COM for this test thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    crate::island::motion::set_feel(nightsky_theme::Motion::Snap, false);
    let size = (2560u32, 1600u32);
    let median = |v: &mut Vec<f64>| -> (f64, f64) {
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v[v.len() * 9 / 10])
    };
    println!("{:<12} {:>16} {:>16} {:>12}", "view", "card ms (p50/p90)", "warp ms (p50/p90)", "open ms card");
    for (name, mode) in views() {
        let mut row = [(0.0, 0.0); 2];
        let mut open = 0.0;
        for (k, kind) in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP].into_iter().enumerate() {
            let mut b = Bench::new(kind, size, mode, 60);
            b.settle(240);
            b.draw();
            b.finish();
            let mut best = (f64::MAX, f64::MAX);
            for _ in 0..3 {
                let mut times = Vec::new();
                for f in 0..48 {
                    if f % 12 == 0 {
                        b.next();
                    }
                    let began = Instant::now();
                    b.step(1.0 / 60.0);
                    b.draw();
                    b.finish();
                    if f >= 8 {
                        times.push(began.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                let m = median(&mut times);
                if m.0 < best.0 {
                    best = m;
                }
            }
            row[k] = best;
            if k == 0 {
                // Opening again with the device and atlas kept: a new scene,
                // its first frame built and drawn.
                let xp = ExtraParams { depth: Default::default(), collection: Default::default(), hand: Default::default() };
                let began = Instant::now();
                let mut scene = Scene::new(mode, slices(), GridParams::default(), HexParams::default(), &xp);
                scene.set_viewport(size.0 as f32, size.1 as f32);
                scene.loop_around = true;
                scene.reset_to_index(20, 60);
                b.scene = scene;
                b.step(1.0 / 60.0);
                b.draw();
                b.finish();
                open = began.elapsed().as_secs_f64() * 1000.0;
            }
        }
        let over = |v: f64, budget: f64| if v > budget { " over" } else { "" };
        println!("{:<12} {:>7.2} / {:>5.2}{} {:>7.2} / {:>5.2} {:>9.2}{}", name, row[0].0, row[0].1, over(row[0].1, 4.0), row[1].0, row[1].1, open, over(open, 16.0));
    }
}

/// Project Night Sky: the open comes in from the focus outward, a place at a time,
/// and every card is fully in at the end.
#[test]
fn the_open_comes_in_from_the_focus_outward() {
    let xp = ExtraParams { depth: Default::default(), collection: Default::default(), hand: Default::default() };
    let mut scene = Scene::new(Mode::Slices, slices(), GridParams::default(), HexParams::default(), &xp);
    scene.reset_to_index(10, 30);
    let at = |e: f32, idx: usize| scene.staggered(e, idx);
    let e = 0.4;
    assert!(at(e, 10) > at(e, 11) && at(e, 11) > at(e, 13) && at(e, 13) > at(e, 16), "nearer first: {} {} {} {}", at(e, 10), at(e, 11), at(e, 13), at(e, 16));
    assert_eq!(at(e, 9), at(e, 11), "both sides alike");
    assert_eq!(at(e, 16), at(e, 29), "past the last step, together");
    assert_eq!(at(0.0, 10), 0.0);
    for idx in 0..30 {
        assert_eq!(at(1.0, idx), 1.0);
    }
    // The furthest begins 12 ms a place after the focus.
    let first_seen = |idx: usize| (0..=180).find(|&ms| at(ms as f32 / 180.0, idx) > 0.0).unwrap_or(999);
    assert_eq!(first_seen(13) - first_seen(10), 36);
}
