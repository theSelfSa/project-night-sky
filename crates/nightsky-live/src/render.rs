//! The drawing: one Direct3D 11 device, a DirectComposition target and a
//! composition swapchain per screen window, and the scenes as pixel shaders.
//!
//! Runs on its own thread, never the window thread (a window thread that blocks
//! would hold up Explorer's desktop). Frames are paced by the compositor clock;
//! when no screen runs, the thread sleeps on its event and wakes for nothing
//! else.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_FAIL, HANDLE, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIEWPORT, D3D11CreateDevice, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, DCompositionWaitForCompositorClock, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice,
    IDXGIDevice1, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::core::{Interface, PCSTR, Result, s};

use crate::proto::VideoLook;
use crate::scenes::{self, Frame};
use crate::video::{self, Player};

/// Frames presented since the start (for checks).
pub static PRESENTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What one screen window should show.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub key: u64,
    pub hwnd: isize,
    /// The screen's size in pixels.
    pub w: u32,
    pub h: u32,
    pub scene: String,
    /// Frames a second; 0 holds the last frame.
    pub fps: u32,
    /// Render scale, 0.25–1.
    pub scale: f32,
    pub seed: f32,
}

pub enum Cmd {
    /// Every screen window as it should be now.
    Place(Vec<Spec>),
    /// Everything the frame constants carry but time and size.
    Constants(Frame),
    /// Draw one full-size frame of a scene and write it as a JPEG (a
    /// video's: its current frame).
    Still { key: u64, w: u32, h: u32, scene: String, seed: f32, path: PathBuf },
    /// How videos play.
    Video(VideoLook),
    Quit,
}

pub enum Said {
    FirstFrame(u64),
    Still { key: u64, path: PathBuf, ok: bool },
    Trouble(String),
    /// The graphics card was reset: nothing more can be drawn.
    Lost,
}

/// The render thread's handle: commands go in, and its event wakes it.
pub struct Renderer {
    tx: Sender<Cmd>,
    wake: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Renderer {
    pub fn start(said: impl Fn(Said) + Send + 'static) -> Option<Renderer> {
        // SAFETY: an unnamed auto-reset event, closed with the process.
        let wake = unsafe { CreateEventW(None, false, false, None).ok()? };
        let wake_raw = wake.0 as isize;
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("nightsky-live-render".into())
            .spawn(move || {
                // SAFETY: COM for WIC (stills) on this thread.
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                match Gpu::new(D3D_DRIVER_TYPE_HARDWARE) {
                    Ok(gpu) => run(gpu, rx, HANDLE(wake_raw as *mut c_void), &said),
                    Err(e) => said(Said::Trouble(format!("no graphics device: {e}"))),
                }
            })
            .ok()?;
        Some(Renderer { tx, wake: wake_raw, thread: Some(thread) })
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
        // SAFETY: our own event.
        unsafe {
            let _ = SetEvent(HANDLE(self.wake as *mut c_void));
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    dcomp: Option<IDCompositionDevice>,
    vs: ID3D11VertexShader,
    scenes: HashMap<&'static str, ID3D11PixelShader>,
    cb: ID3D11Buffer,
}

impl Gpu {
    /// The device can't draw any more (a driver update or reset).
    fn lost(&self) -> bool {
        // SAFETY: a plain query on our own device.
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }
}

fn fail() -> windows::core::Error {
    windows::core::Error::from(E_FAIL)
}

/// Compiled shader bytes, kept on disk by the source's hash so later starts
/// skip the compiler.
fn compile(entry: &str, target: &str) -> Result<Vec<u8>> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (scenes::SOURCE, entry, target).hash(&mut h);
    let cache = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Project Night Sky").join("live").join("shaders").join(format!("{:016x}.cso", h.finish())));
    if let Some(bytes) = cache.as_ref().and_then(|c| std::fs::read(c).ok()).filter(|b| !b.is_empty()) {
        return Ok(bytes);
    }
    let (mut code, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
    let entry_z = format!("{entry}\0");
    let target_z = format!("{target}\0");
    // SAFETY: compiles our own source; the blobs are read while held.
    let bytes = unsafe {
        let made = D3DCompile(
            scenes::SOURCE.as_ptr() as *const c_void,
            scenes::SOURCE.len(),
            s!("live"),
            None,
            None,
            PCSTR(entry_z.as_ptr()),
            PCSTR(target_z.as_ptr()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Err(e) = made {
            if let Some(errors) = errors {
                let text = std::slice::from_raw_parts(errors.GetBufferPointer() as *const u8, errors.GetBufferSize());
                return Err(windows::core::Error::new(e.code(), String::from_utf8_lossy(text)));
            }
            return Err(e);
        }
        let code = code.ok_or_else(fail)?;
        std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize()).to_vec()
    };
    if let Some(c) = cache {
        let _ = std::fs::create_dir_all(c.parent().unwrap_or(&c));
        let tmp = c.with_extension("part");
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &c);
        }
    }
    Ok(bytes)
}

impl Gpu {
    /// A device (hardware, or WARP for checks) with every scene compiled.
    pub fn new(kind: D3D_DRIVER_TYPE) -> Result<Gpu> {
        // SAFETY: COM object creation; everything is owned by the Gpu.
        unsafe {
            let (mut device, mut context) = (None, None);
            // Video support for the media engine's frames; without it (no
            // decoder on this device) scenes still draw.
            if D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))
                .is_err()
            {
                D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            }
            let device: ID3D11Device = device.ok_or_else(fail)?;
            let context = context.ok_or_else(fail)?;
            // The media engine uses the device from its own threads.
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let dxgi: IDXGIDevice = device.cast()?;
            // One frame in flight: a wallpaper never needs more, and it keeps memory low.
            if let Ok(d1) = dxgi.cast::<IDXGIDevice1>() {
                let _ = d1.SetMaximumFrameLatency(1);
            }
            let dcomp = if kind == D3D_DRIVER_TYPE_HARDWARE { Some(DCompositionCreateDevice(&dxgi)?) } else { None };
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let mut vs = None;
            device.CreateVertexShader(&compile("vs", "vs_5_0")?, None, Some(&mut vs))?;
            let mut map = HashMap::new();
            for (_, _, entry) in scenes::SCENES {
                let mut ps = None;
                device.CreatePixelShader(&compile(entry, "ps_5_0")?, None, Some(&mut ps))?;
                map.insert(entry, ps.ok_or_else(fail)?);
            }
            let desc = D3D11_BUFFER_DESC { ByteWidth: size_of::<Frame>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            let mut cb = None;
            device.CreateBuffer(&desc, None, Some(&mut cb))?;
            Ok(Gpu { device, context, factory, dcomp, vs: vs.ok_or_else(fail)?, scenes: map, cb: cb.ok_or_else(fail)? })
        }
    }

    /// Draws one frame of `scene` into `target` (`w` x `h`).
    pub fn draw(&self, target: &ID3D11RenderTargetView, w: u32, h: u32, scene: &str, frame: &Frame) -> Result<()> {
        let ps = scenes::entry(scene).and_then(|e| self.scenes.get(e)).ok_or_else(fail)?;
        let mut f = *frame;
        f.size = [w as f32, h as f32];
        // SAFETY: our own device, resources and constants.
        unsafe {
            self.context.UpdateSubresource(&self.cb, 0, None, &f as *const Frame as *const c_void, 0, 0);
            self.context.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            self.context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.IASetInputLayout(None);
            self.context.VSSetShader(&self.vs, None);
            self.context.PSSetShader(ps, None);
            self.context.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            self.context.Draw(3, 0);
        }
        Ok(())
    }

    /// One frame drawn off screen at full size and read back as BGRA.
    pub fn draw_pixels(&self, w: u32, h: u32, scene: &str, frame: &Frame) -> Result<Vec<u8>> {
        // SAFETY: textures of our own; the mapped rows are read within their pitch.
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let mut tex = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let tex: ID3D11Texture2D = tex.ok_or_else(fail)?;
            let mut rtv = None;
            self.device.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
            self.draw(&rtv.ok_or_else(fail)?, w, h, scene, frame)?;
            self.read_back(&tex, w, h)
        }
    }

    /// A video's current frame at `w` x `h`, as BGRA.
    pub fn video_pixels(&self, player: &Player, w: u32, h: u32) -> Result<Vec<u8>> {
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
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let mut tex = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let tex: ID3D11Texture2D = tex.ok_or_else(fail)?;
            player.copy_to(&tex, w, h)?;
            self.read_back(&tex, w, h)
        }
    }

    /// A texture's pixels, read back through a staging copy.
    fn read_back(&self, tex: &ID3D11Texture2D, w: u32, h: u32) -> Result<Vec<u8>> {
        // SAFETY: the mapped rows are read within their pitch.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging: ID3D11Texture2D = staging.ok_or_else(fail)?;
            self.context.CopyResource(&staging, tex);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut px = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h as usize {
                let p = (map.pData as *const u8).add(row * map.RowPitch as usize);
                px.extend_from_slice(std::slice::from_raw_parts(p, w as usize * 4));
            }
            self.context.Unmap(&staging, 0);
            Ok(px)
        }
    }
}

/// A screen window being drawn.
struct Surface {
    spec: Spec,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    chain: IDXGISwapChain1,
    rtv: ID3D11RenderTargetView,
    /// The back buffer (buffer 0 always is, in the flip model).
    back: ID3D11Texture2D,
    bw: u32,
    bh: u32,
    last: Option<Instant>,
    shown: bool,
}

fn buffer_size(spec: &Spec) -> (u32, u32) {
    let s = spec.scale.clamp(0.25, 1.0);
    (((spec.w as f32 * s).round() as u32).max(1), ((spec.h as f32 * s).round() as u32).max(1))
}

impl Gpu {
    fn surface(&self, spec: Spec) -> Result<Surface> {
        let dcomp = self.dcomp.as_ref().ok_or_else(fail)?;
        let (bw, bh) = buffer_size(&spec);
        // SAFETY: COM object creation for a window of ours (any thread may make
        // a target for it).
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: bw,
                Height: bh,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let chain = self.factory.CreateSwapChainForComposition(&self.device, &desc, None)?;
            let target = dcomp.CreateTargetForHwnd(HWND(spec.hwnd as *mut c_void), true)?;
            let visual = dcomp.CreateVisual()?;
            visual.SetContent(&chain)?;
            if (bw, bh) != (spec.w, spec.h) {
                // A smaller buffer stretched to the screen.
                let m = windows_numerics::Matrix3x2 { M11: spec.w as f32 / bw as f32, M12: 0.0, M21: 0.0, M22: spec.h as f32 / bh as f32, M31: 0.0, M32: 0.0 };
                visual.SetTransform2(&m)?;
            }
            target.SetRoot(&visual)?;
            dcomp.Commit()?;
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut rtv = None;
            self.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            Ok(Surface { spec, _target: target, _visual: visual, chain, rtv: rtv.ok_or_else(fail)?, back, bw, bh, last: None, shown: false })
        }
    }
}

/// Seconds as scenes see them: held in twelfths when the theme snaps.
pub fn scene_time(since: Duration, snap: bool) -> f32 {
    let t = since.as_secs_f64() % 86_400.0;
    (if snap { (t * 12.0).floor() / 12.0 } else { t }) as f32
}

/// Whether a screen at `fps` is due a frame, `since` its last one, on a
/// clock ticking every `tick` (a frame may come up to half a tick early).
pub fn due(fps: u32, since: Option<Duration>, tick: Duration) -> bool {
    if fps == 0 {
        return false;
    }
    match since {
        None => true,
        Some(s) => s + tick / 2 >= Duration::from_secs_f64(1.0 / fps as f64),
    }
}

/// When a frame drawn at `now` counts as drawn: on its schedule, so 30 a
/// second averages 30 on any screen's clock; after a gap, from now.
pub fn drawn_at(last: Option<Instant>, now: Instant, fps: u32) -> Instant {
    let period = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
    match last {
        Some(l) if now.saturating_duration_since(l) < period * 2 => l + period,
        _ => now,
    }
}

/// The compositor clock's beat, learnt from its wakes: screens tick at 60,
/// 144 or 240 a second, and a frame may come only half of the real tick
/// early (a fixed 60 Hz tick let 30 fps run at 37 on a 240 Hz screen).
pub struct Beat {
    tick: Duration,
    last: Option<Instant>,
}

impl Beat {
    pub fn new() -> Self {
        Self { tick: Duration::from_micros(16_667), last: None }
    }

    /// A wake from the clock at `now`; the tick as it stands.
    pub fn woke(&mut self, now: Instant) -> Duration {
        if let Some(gap) = self.last.map(|l| now - l)
            // A wait, or a skipped beat, says nothing of the tick.
            && gap >= Duration::from_millis(2)
            && gap <= Duration::from_millis(50)
        {
            self.tick = (self.tick * 7 + gap) / 8;
        }
        self.last = Some(now);
        self.tick
    }

    /// Woken by something else, or after sleeping: the next wake starts afresh.
    pub fn broke(&mut self) {
        self.last = None;
    }
}

/// Opens a player for each video file a screen shows, drops those none
/// shows, and plays each while any of its screens runs.
fn sync_players(gpu: &Gpu, surfaces: &HashMap<u64, Surface>, players: &mut HashMap<String, Player>, look: &VideoLook, said: &dyn Fn(Said)) {
    let mut want: HashMap<&str, bool> = HashMap::new();
    for s in surfaces.values() {
        if let Some(p) = video::path_of(&s.spec.scene) {
            *want.entry(p).or_default() |= s.spec.fps > 0;
        }
    }
    players.retain(|p, _| want.contains_key(p.as_str()));
    for (p, play) in want {
        if !players.contains_key(p) {
            match Player::open(&gpu.device, p, look) {
                Ok(pl) => {
                    players.insert(p.to_string(), pl);
                }
                Err(e) => said(Said::Trouble(format!("a video can't open: {p}: {e}"))),
            }
        }
        if let Some(pl) = players.get_mut(p) {
            pl.set(play, look);
        }
    }
}

fn run(gpu: Gpu, rx: Receiver<Cmd>, wake: HANDLE, said: &dyn Fn(Said)) {
    let start = Instant::now();
    let mut frame = Frame::default();
    let mut surfaces: HashMap<u64, Surface> = HashMap::new();
    // Declared after the surfaces: dropped first, before the device goes.
    let mut players: HashMap<String, Player> = HashMap::new();
    let mut look = VideoLook::default();
    let mut beat = Beat::new();
    // A frame that doesn't come is said once, until one does.
    let mut told = false;
    loop {
        // Everything asked so far.
        let mut placed = false;
        while let Ok(c) = rx.try_recv() {
            match c {
                Cmd::Quit => return,
                Cmd::Constants(f) => frame = f,
                Cmd::Video(v) => {
                    look = v;
                    placed = true;
                    // A new fit redraws what shows.
                    for s in surfaces.values_mut() {
                        if video::path_of(&s.spec.scene).is_some() {
                            s.last = None;
                        }
                    }
                }
                Cmd::Place(specs) => {
                    placed = true;
                    surfaces.retain(|k, s| specs.iter().any(|n| n.key == *k && n.hwnd == s.spec.hwnd && buffer_size(n) == (s.bw, s.bh)));
                    for spec in specs {
                        match surfaces.get_mut(&spec.key) {
                            Some(s) => {
                                if s.spec.scene != spec.scene {
                                    s.shown = false;
                                }
                                s.spec = spec;
                            }
                            None => match gpu.surface(spec.clone()) {
                                Ok(s) => {
                                    surfaces.insert(spec.key, s);
                                }
                                Err(e) => said(Said::Trouble(format!("a screen can't be drawn: {e}"))),
                            },
                        }
                    }
                }
                Cmd::Still { key, w, h, scene, seed, path } => {
                    let px = match video::path_of(&scene) {
                        Some(p) => players.get(p).filter(|pl| pl.has_frame).ok_or_else(fail).and_then(|pl| gpu.video_pixels(pl, w, h)),
                        None => {
                            let mut f = frame;
                            f.time = scene_time(start.elapsed(), frame.snap > 0.5);
                            f.seed = seed;
                            gpu.draw_pixels(w, h, &scene, &f)
                        }
                    };
                    let ok = px.ok().is_some_and(|px| nightsky_win::wall_io::save_jpg(&path, &px, w, h, 0.92).is_ok());
                    said(Said::Still { key, path, ok });
                }
            }
        }
        if placed {
            sync_players(&gpu, &surfaces, &mut players, &look, said);
        }
        let running = surfaces.values().any(|s| s.spec.fps > 0 || !s.shown);
        if !running {
            // Nothing to draw: sleep until asked.
            // SAFETY: our own event.
            unsafe { WaitForSingleObject(wake, INFINITE) };
            beat.broke();
            continue;
        }
        // SAFETY: waits on the compositor's clock or our event.
        let woke = unsafe { DCompositionWaitForCompositorClock(Some(&[wake]), 100) };
        if woke == WAIT_OBJECT_0.0 {
            beat.broke();
            continue;
        }
        let now = Instant::now();
        let tick = beat.woke(now);
        let t = scene_time(now - start, frame.snap > 0.5);
        // Videos with a new frame this tick.
        let mut fresh: Vec<String> = Vec::new();
        let mut missed = false;
        for (p, pl) in players.iter_mut() {
            if pl.tick() {
                fresh.push(p.clone());
            }
            missed |= pl.failed().is_some();
            if let Some(e) = pl.failed()
                && !pl.told
            {
                pl.told = true;
                said(Said::Trouble(format!("a video can't play: {p} ({e:#010x})")));
            }
        }
        for s in surfaces.values_mut() {
            if let Some(p) = video::path_of(&s.spec.scene) {
                // A video draws when it has a new frame, or a screen hasn't
                // shown it yet, or its look changed.
                let Some(pl) = players.get(p).filter(|pl| pl.has_frame) else { continue };
                if s.shown && s.last.is_some() && !fresh.iter().any(|f| f == p) {
                    continue;
                }
                if look.fit == crate::proto::Fit::Fit {
                    // SAFETY: our own target.
                    unsafe { gpu.context.ClearRenderTargetView(&s.rtv, &[0.0, 0.0, 0.0, 1.0]) };
                }
                if pl.copy_to(&s.back, s.bw, s.bh).is_err() {
                    missed = true;
                    continue;
                }
            } else {
                if s.shown && !due(s.spec.fps, s.last.map(|l| now.saturating_duration_since(l)), tick) {
                    continue;
                }
                let mut f = frame;
                f.time = t;
                f.seed = s.spec.seed;
                if gpu.draw(&s.rtv, s.bw, s.bh, &s.spec.scene, &f).is_err() {
                    missed = true;
                    continue;
                }
            }
            // SAFETY: our own swapchain.
            let hr = unsafe { s.chain.Present(0, DXGI_PRESENT(0)) };
            if hr.is_err() {
                missed = true;
                // At its own rate again, not at every tick.
                s.last = Some(now);
                if !std::mem::replace(&mut told, true) && !gpu.lost() {
                    said(Said::Trouble(format!("present failed: {hr:?}")));
                }
                continue;
            }
            told = false;
            s.last = Some(if s.spec.fps > 0 { drawn_at(s.last, now, s.spec.fps) } else { now });
            PRESENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if !s.shown {
                s.shown = true;
                said(Said::FirstFrame(s.spec.key));
            }
        }
        if missed && gpu.lost() {
            said(Said::Lost);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    #[test]
    fn pacing() {
        let tick = Duration::from_micros(16_667);
        assert!(due(30, None, tick));
        assert!(!due(0, None, tick), "held");
        assert!(!due(30, Some(Duration::from_millis(17)), tick));
        assert!(due(30, Some(Duration::from_micros(33_300)), tick), "every second tick at 30");
        assert!(due(60, Some(Duration::from_micros(16_000)), tick));
        assert!(!due(12, Some(Duration::from_millis(66)), tick));
        assert!(due(12, Some(Duration::from_millis(75)), tick), "about every fifth tick at 12");
        // On the clock of a 60, 144, 165 or 240 Hz screen, with a little
        // jitter: 30 a second is 30, not more.
        for hz in [60.0, 144.0, 165.0, 240.0] {
            let period = Duration::from_secs_f64(1.0 / hz);
            let mut beat = Beat::new();
            let t0 = Instant::now();
            let mut last: Option<Instant> = None;
            let mut frames = 0;
            for i in 0..(hz as usize * 3) {
                let jitter = Duration::from_micros(((i * 7919) % 400) as u64);
                let now = t0 + period * i as u32 + jitter;
                let tick = beat.woke(now);
                if due(30, last.map(|l| now.saturating_duration_since(l)), tick) {
                    last = Some(drawn_at(last, now, 30));
                    if i >= hz as usize {
                        frames += 1;
                    }
                }
            }
            let per_s = frames as f64 / 2.0;
            assert!((29.5..=30.5).contains(&per_s), "{hz} Hz: {per_s} a second");
        }
        assert_eq!(scene_time(Duration::from_millis(1_049), true), 1.0);
        assert!((scene_time(Duration::from_millis(1_049), false) - 1.049).abs() < 1e-4);
    }

    /// Writes each scene as a JPEG into `NIGHTSKY_LIVE_PREVIEW` (a folder), to look at.
    #[test]
    #[ignore = "writes pictures for review"]
    fn previews() {
        let Some(dir) = std::env::var_os("NIGHTSKY_LIVE_PREVIEW").map(PathBuf::from) else { return };
        // SAFETY: COM for WIC on this test thread.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP).unwrap();
        let alt: f32 = std::env::var("NIGHTSKY_LIVE_SUN").ok().and_then(|v| v.parse().ok()).unwrap_or(20.0);
        let f = Frame {
            time: 12.5,
            knob: 0.5,
            screen: scenes::colour("#09060B").unwrap(),
            ink: scenes::colour("#F6E7D8").unwrap(),
            accent: scenes::colour("#FFB347").unwrap(),
            signal: scenes::colour("#FF3A4C").unwrap(),
            cool: scenes::colour("#62D0FF").unwrap(),
            grain: 0.12,
            sun_alt: alt,
            sun_az: 150.0,
            cpu: 0.4,
            battery: 0.7,
            hours: 13.0,
            minutes: 37.0,
            seconds: 12.0,
            seed: 0.3,
            ..Default::default()
        };
        for (id, _, _) in scenes::SCENES {
            let px = gpu.draw_pixels(800, 500, id, &f).unwrap();
            nightsky_win::wall_io::save_jpg(&dir.join(format!("{id}.jpg")), &px, 800, 500, 0.9).unwrap();
        }
    }

    /// A video plays through the media engine, held or not, and its first
    /// frame matches the still Windows is given for it (no seam when the
    /// live window takes over).
    #[test]
    fn a_video_plays_and_its_first_frame_matches_the_still() {
        // SAFETY: COM for the media engine on this test thread.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let dir = std::env::temp_dir().join(format!("nightsky-live-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");
        let (w, h) = (320u32, 180u32);
        nightsky_win::video::write_test_clip(&path, w, h, 30, 30).unwrap();
        let gpu = Gpu::new(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Gpu::new(D3D_DRIVER_TYPE_WARP)).unwrap();
        let look = VideoLook::default();
        for play in [false, true] {
            let mut pl = Player::open(&gpu.device, path.to_str().unwrap(), &look).unwrap();
            pl.set(play, &look);
            let until = Instant::now() + Duration::from_secs(10);
            while !pl.tick() {
                assert!(pl.failed().is_none(), "engine error {:#010x}", pl.failed().unwrap());
                assert!(Instant::now() < until, "no frame in 10 s");
                std::thread::sleep(Duration::from_millis(5));
            }
            let px = gpu.video_pixels(&pl, w, h).unwrap();
            let still = nightsky_win::video::first_frame(&path, 0).unwrap();
            assert_eq!((still.width, still.height), (w, h));
            // Away from the moving bar (the left sixteenth at the start).
            let mut diff = 0u64;
            let mut n = 0u64;
            for y in 0..h as usize {
                for x in (w as usize / 8)..w as usize {
                    let i = (y * w as usize + x) * 4;
                    for c in 0..3 {
                        diff += (px[i + c] as i32 - still.pixels[i + c] as i32).unsigned_abs() as u64;
                        n += 1;
                    }
                }
            }
            let mean = diff as f64 / n as f64;
            println!("play={play}: mean difference from the still {mean:.2}");
            assert!(mean < 4.0, "the first frame and the still differ by {mean}");
            // The top-left quarter is the clip's red-ish one.
            let i = ((h as usize / 4) * w as usize + w as usize / 4) * 4;
            assert!(px[i + 2] > 150 && px[i] < 90, "{:?}", &px[i..i + 3]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every scene compiles and draws a sane frame on the software renderer.
    #[test]
    fn every_scene_draws_on_warp() {
        let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP).expect("WARP and the scenes compile");
        let mut f = Frame {
            time: 12.5,
            knob: 0.5,
            screen: scenes::colour("#09060B").unwrap(),
            ink: scenes::colour("#F6E7D8").unwrap(),
            accent: scenes::colour("#FFB347").unwrap(),
            signal: scenes::colour("#FF3A4C").unwrap(),
            cool: scenes::colour("#62D0FF").unwrap(),
            grain: 0.12,
            sun_alt: 20.0,
            sun_az: 150.0,
            cpu: 0.4,
            battery: 0.7,
            hours: 13.0,
            minutes: 37.0,
            seconds: 12.0,
            ..Default::default()
        };
        for (id, _, _) in scenes::SCENES {
            for snap in [0.0, 1.0] {
                f.snap = snap;
                let px = gpu.draw_pixels(96, 60, id, &f).unwrap();
                assert_eq!(px.len(), 96 * 60 * 4);
                let distinct: std::collections::HashSet<[u8; 3]> = px.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
                assert!(distinct.len() > 20, "{id}: a flat frame ({} colours)", distinct.len());
                let mean = px.chunks_exact(4).map(|p| (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3).sum::<u32>() / (96 * 60);
                // A wallpaper under icons: neither black nor blinding.
                assert!((2..200).contains(&mean), "{id}: mean {mean}");
            }
        }
    }
}
