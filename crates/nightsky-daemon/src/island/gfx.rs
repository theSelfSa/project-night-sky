//! Drawing for the island: Direct2D on a Direct3D device, a composition
//! swapchain with real per-pixel alpha, and Windows composition to put it on
//! screen (with the blur behind it, which Windows draws). The island loop paces
//! frames itself: presenting does not wait for the screen.
//!
//! The device is WARP, Windows' software renderer: the island draws a few
//! shapes, text and a cover, and WARP starts in ~25 ms with ~20 MB, where a
//! graphics driver (a laptop's discrete GPU) takes ~230 ms, ~70 MB and ~25
//! threads, which would stall the first island after a pause.
//!
//! Created when the island first shows and dropped after a while at rest, so
//! an idle Project Night Sky holds none of it. Every window on the thread shares one
//! device, factory and font set: a window costs its buffers, not a renderer.
//! The two that don't are the stack, on the graphics card, and the wheel, whose
//! window fills the screen and moves: it has software of its own that draws on
//! every core, only while it's in use (see `device_flags`).

use std::borrow::Borrow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use nightsky_theme::Theme;
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG, D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11Texture2D,
};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionGraphicsDevice, CompositionPath, CompositionPathGeometry, CompositionRoundedRectangleGeometry, Compositor, ContainerVisual, SpriteVisual, Visual,
};
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_CONDENSED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteFactory5, IDWriteFontCollection, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_PRESENT_PARAMETERS, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIDevice3, IDXGIFactory2,
    IDXGISurface, IDXGISwapChain1,
};
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::Art;
use super::motion::PICTURE_MS;

static CHAKRA_PETCH: &[u8] = include_bytes!("../../../../assets/fonts/chakra_petch_semibold.ttf");
static CHAKRA_PETCH_REGULAR: &[u8] = include_bytes!("../../../../assets/fonts/chakra_petch_regular.ttf");
static JETBRAINS_MONO: &[u8] = include_bytes!("../../../../assets/fonts/jetbrains_mono.ttf");
static SHIPPORI: &[u8] = include_bytes!("../../../../assets/fonts/shippori_mincho_b1_extrabold.ttf");

/// The typing word's size, and how far apart its (monospaced) letters sit.
pub const WORD_SIZE: f32 = 28.0;
pub const WORD_ADVANCE: f32 = WORD_SIZE * 0.6;

pub fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

pub struct Fonts {
    pub title: IDWriteTextFormat,
    pub label: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub tiny: IDWriteTextFormat,
    pub mono: IDWriteTextFormat,
    /// Stencilled labels on armour, and the kana under them.
    pub tag: IDWriteTextFormat,
    pub kana: IDWriteTextFormat,
    /// The word being typed: large, and monospaced so each letter has its place.
    pub word: IDWriteTextFormat,
    pub clock: IDWriteTextFormat,
    pub icon: IDWriteTextFormat,
    pub icon_large: IDWriteTextFormat,
    /// The Unit wheel's type, in its own design units (drawn scaled).
    pub unit: UnitFonts,
}

pub struct UnitFonts {
    pub small: IDWriteTextFormat,
    pub stencil: IDWriteTextFormat,
    pub clock: IDWriteTextFormat,
    /// The chosen item's name on the screen: the Ghost display face.
    pub title: IDWriteTextFormat,
    /// Kanji: Windows' Yu Gothic, which has them all (the bundled Mincho has few).
    pub kanji: IDWriteTextFormat,
    pub kanji_big: IDWriteTextFormat,
    pub icon: IDWriteTextFormat,
}

pub struct Gfx {
    pub dc: ID2D1DeviceContext,
    pub factory: ID2D1Factory1,
    pub fonts: Fonts,
    /// What everything is drawn in.
    pub theme: Arc<Theme>,
    brush: ID2D1SolidColorBrush,
    /// None when drawing off screen (design previews).
    swapchain: Option<IDXGISwapChain1>,
    shared: Rc<Shared>,
    /// On screen: the composition tree (None when drawing off screen).
    pub glass: Option<Glass>,
    target_bitmap: Option<ID2D1Bitmap1>,
    /// Pictures drawn together, while a batch is open ([`Gfx::batch`]).
    batch: RefCell<Option<Batch>>,
    /// A frame is being drawn that makes pictures as it goes ([`Gfx::nested`]).
    nested: Cell<bool>,
    /// What's in the window's buffers, for a frame that changes only a part.
    frames: Cell<Frames>,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// What a window's two buffers hold, for a frame that draws only a part of
/// the window ([`Gfx::begin_in`]). The one drawn into next was shown two
/// frames ago: it's behind by what the last frame changed.
#[derive(Clone, Copy, Debug, Default)]
struct Frames {
    /// A whole frame was drawn and shown.
    whole: bool,
    /// The frame being drawn changes only this, in pixels.
    part: Option<RECT>,
    /// What the last one shown changed: all of it, or only this.
    last: Option<RECT>,
}

/// Pictures drawn as one ([`Gfx::batch`]): one BeginDraw and one EndDraw
/// for all of them, the target switched from each to the next; each
/// sprite's picture painted onto it once they're all drawn.
#[derive(Default)]
struct Batch {
    /// Begun on the device: the target and scale it found there, put back
    /// at its end.
    begun: Option<(Option<windows::Win32::Graphics::Direct2D::ID2D1Image>, (f32, f32))>,
    /// How deep in pictures drawn inside pictures it is now.
    depth: u32,
    /// The last picture drawn: the target the batch ends on.
    last: Option<ID2D1Bitmap1>,
    /// What to paint onto which sprite's surface once drawn.
    paints: Vec<(windows::UI::Composition::CompositionDrawingSurface, u32, u32, ID2D1Bitmap1)>,
}

/// A 4 × 4 transform for tilting pictures, in Direct2D's row-vector order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat(pub [[f32; 4]; 4]);

impl Mat {
    pub fn identity() -> Self {
        Self([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]])
    }

    pub fn translation(x: f32, y: f32, z: f32) -> Self {
        let mut m = Self::identity();
        m.0[3] = [x, y, z, 1.0];
        m
    }

    pub fn scale(x: f32, y: f32) -> Self {
        let mut m = Self::identity();
        m.0[0][0] = x;
        m.0[1][1] = y;
        m
    }

    pub fn rotation_x(degrees: f32) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        let mut m = Self::identity();
        m.0[1] = [0.0, c, s, 0.0];
        m.0[2] = [0.0, -s, c, 0.0];
        m
    }

    pub fn rotation_y(degrees: f32) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        let mut m = Self::identity();
        m.0[0] = [c, 0.0, -s, 0.0];
        m.0[2] = [s, 0.0, c, 0.0];
        m
    }

    pub fn rotation_z(degrees: f32) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        let mut m = Self::identity();
        m.0[0] = [c, s, 0.0, 0.0];
        m.0[1] = [-s, c, 0.0, 0.0];
        m
    }

    /// Looking from `distance` in front of the z = 0 plane: nearer is larger.
    pub fn perspective(distance: f32) -> Self {
        let mut m = Self::identity();
        m.0[2][3] = -1.0 / distance;
        m
    }

    /// This, then `next`.
    pub fn then(self, next: Self) -> Self {
        let mut out = [[0.0; 4]; 4];
        for (r, row) in out.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = (0..4).map(|k| self.0[r][k] * next.0[k][c]).sum();
            }
        }
        Self(out)
    }

    /// Between this and `other`.
    pub fn mix(self, other: Self, t: f32) -> Self {
        let mut out = self.0;
        for (r, row) in out.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell += (other.0[r][c] - *cell) * t;
            }
        }
        Self(out)
    }

    /// Where a point on the z = 0 plane lands.
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let m = &self.0;
        let w = x * m[0][3] + y * m[1][3] + m[3][3];
        ((x * m[0][0] + y * m[1][0] + m[3][0]) / w, (x * m[0][1] + y * m[1][1] + m[3][1]) / w)
    }
}

/// A window's renderer kept after the window lets go of it, to draw the
/// next one with (the picker, opening again soon, skips making a device).
#[derive(Clone)]
pub struct Kept(Rc<Shared>);

/// What all the windows on a thread draw with. Kept only while one uses it.
struct Shared {
    /// Which renderer this is: what was made on another can't be drawn here.
    id: u64,
    device: ID3D11Device,
    factory: ID2D1Factory1,
    d2d: windows::Win32::Graphics::Direct2D::ID2D1Device,
    write: IDWriteFactory,
    /// Project Night Sky's own typefaces, the thread's one copy.
    ours: Option<IDWriteFontCollection>,
    layouts: RefCell<Layouts>,
    /// Formats made for any face, weight and size ([`Gfx::format`]), and how
    /// far apart each sets its letters.
    formats: RefCell<HashMap<FormatKey, IDWriteTextFormat>>,
    tracking: RefCell<HashMap<usize, f32>>,
    /// Words set for widgets ([`Gfx::set`]).
    set: RefCell<HashMap<u64, SetWords>>,
}

/// Words, how they're set, and laid out.
type SetWords = (Box<str>, IDWriteTextFormat, Laid);

/// Holding this many formats, the next new one starts them over: a size or
/// spacing being dragged makes one for each step.
const FORMATS: usize = 512;

/// How wide words may run ([`Gfx::set`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Run {
    /// As wide as they are.
    Free,
    /// One line, cut short with dots at this width.
    Cut(f32),
    /// On to the next line at this width.
    Wrap(f32),
}

/// Words set in lines of one height, ready to draw, and their size in DIPs.
#[derive(Clone)]
pub struct Laid {
    layout: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
}

/// A format by its face, size, weight, slant and letter spacing (the floats as bits).
type FormatKey = (Box<str>, u32, u16, bool, u32);

/// Text already laid out, by what it is and how it was set. Laying text out is
/// the slow part of drawing it, and most text on screen is the same every frame.
#[derive(Default)]
struct Layouts {
    held: HashMap<u64, Layout>,
}

/// Holding the format keeps its address from being used again while it's a key.
struct Layout {
    text: Box<str>,
    _format: IDWriteTextFormat,
    layout: IDWriteTextLayout,
}

/// Holding this many, the next new one starts it over.
const LAYOUTS: usize = 2048;

/// What makes two pieces of text lay out the same.
fn layout_key(text: &str, format: &IDWriteTextFormat, w: f32, h: f32, align: DWRITE_TEXT_ALIGNMENT, wrap: bool) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let parts = [format.as_raw() as usize as u64, u64::from(w.to_bits()), u64::from(h.to_bits()), align.0 as u64, u64::from(wrap)];
    for byte in text.bytes().chain(parts.iter().flat_map(|p| p.to_le_bytes())) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

impl Shared {
    /// `text` laid out in a box this big, from memory if it's been seen.
    fn layout(&self, text: &str, format: &IDWriteTextFormat, w: f32, h: f32, align: DWRITE_TEXT_ALIGNMENT) -> Option<IDWriteTextLayout> {
        self.laid(text, format, w, h, align, false)
    }

    /// The same, running on over as many lines as it takes when `wrap` says to.
    fn laid(&self, text: &str, format: &IDWriteTextFormat, w: f32, h: f32, align: DWRITE_TEXT_ALIGNMENT, wrap: bool) -> Option<IDWriteTextLayout> {
        let key = layout_key(text, format, w, h, align, wrap);
        let mut layouts = self.layouts.borrow_mut();
        if let Some(known) = layouts.held.get(&key).filter(|known| &*known.text == text) {
            return Some(known.layout.clone());
        }
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the format lays out what's passed to it and nothing else keeps a pointer.
        let layout = unsafe {
            format.SetTextAlignment(align).ok()?;
            let layout = self.write.CreateTextLayout(&utf16, format, w, h).ok()?;
            if wrap {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
                layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR).ok()?;
            }
            if let Some(&spacing) = self.tracking.borrow().get(&(format.as_raw() as usize)) {
                use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_RANGE, IDWriteTextLayout1};
                let range = DWRITE_TEXT_RANGE { startPosition: 0, length: utf16.len() as u32 };
                if let Ok(spaced) = layout.cast::<IDWriteTextLayout1>() {
                    let _ = spaced.SetCharacterSpacing(0.0, spacing, 0.0, range);
                }
            }
            layout
        };
        if layouts.held.len() >= LAYOUTS {
            layouts.held.clear();
        }
        layouts.held.insert(key, Layout { text: text.into(), _format: format.clone(), layout: layout.clone() });
        Some(layout)
    }
}

thread_local! {
    static SHARED: RefCell<Weak<Shared>> = const { RefCell::new(Weak::new()) };
    /// Project Night Sky's own typefaces, loaded once for the thread. Each load registers a
    /// loader DirectWrite keeps for good, with its own copy of the fonts, so one
    /// a renderer would add up over every device lost or let go.
    static GHOST_FONTS: OnceCell<Option<IDWriteFontCollection>> = const { OnceCell::new() };
}

static RENDERERS: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// Fonts from the user's fonts folder, used on this thread without
    /// installing them ([`set_user_fonts`]).
    static USER_FONTS: RefCell<Option<IDWriteFontCollection>> = const { RefCell::new(None) };
}

/// Makes the font files at `paths` usable by name on this thread, without
/// installing them: a face [`Gfx::format`] is asked for that one of them has
/// comes from them. Gives the family names found; a file DirectWrite can't
/// read is skipped.
pub fn set_user_fonts(paths: &[std::path::PathBuf]) -> Vec<String> {
    let made = user_fonts(paths);
    let names = made.as_ref().map(families).unwrap_or_default();
    USER_FONTS.with(|u| *u.borrow_mut() = made);
    // Formats made before name the old fonts.
    if let Some(shared) = SHARED.with(|s| s.borrow().upgrade()) {
        shared.formats.borrow_mut().clear();
        shared.layouts.borrow_mut().held.clear();
        shared.set.borrow_mut().clear();
    }
    names
}

fn user_fonts(paths: &[std::path::PathBuf]) -> Option<IDWriteFontCollection> {
    if paths.is_empty() {
        return None;
    }
    // SAFETY: DirectWrite reading font files by path into a set of our own.
    unsafe {
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let factory: IDWriteFactory5 = write.cast().ok()?;
        let builder = factory.CreateFontSetBuilder().ok()?;
        let mut any = false;
        for path in paths {
            let Ok(file) = factory.CreateFontFileReference(&HSTRING::from(path.as_os_str()), None) else { continue };
            any |= builder.AddFontFile(&file).is_ok();
        }
        if !any {
            return None;
        }
        let set = builder.CreateFontSet().ok()?;
        factory.CreateFontCollectionFromFontSet(&set).ok()?.cast().ok()
    }
}

fn has_family(c: &IDWriteFontCollection, face: &str) -> bool {
    let (mut index, mut exists) = (0u32, windows::core::BOOL(0));
    // SAFETY: out pointers to locals.
    unsafe { c.FindFamilyName(&HSTRING::from(face), &mut index, &mut exists).is_ok() && exists.as_bool() }
}

fn families(c: &IDWriteFontCollection) -> Vec<String> {
    let mut names = Vec::new();
    // SAFETY: reading names from a collection of our own.
    unsafe {
        for i in 0..c.GetFontFamilyCount() {
            let Ok(family) = c.GetFontFamily(i) else { continue };
            let Ok(list) = family.GetFamilyNames() else { continue };
            let mut buf = [0u16; 128];
            if list.GetString(0, &mut buf).is_ok() {
                let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                names.push(String::from_utf16_lossy(&buf[..len]));
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// The names of the fonts installed on this PC.
pub fn system_fonts() -> Vec<String> {
    // SAFETY: COM object creation; the collection is DirectWrite's own.
    unsafe {
        let made = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).and_then(|f| {
            let mut c = None;
            f.GetSystemFontCollection(&mut c, false)?;
            Ok(c)
        });
        made.ok().flatten().as_ref().map(families).unwrap_or_default()
    }
}

/// The renderer on this thread is finished (its device went away): whatever
/// asks next gets a new one, even while something still holds the old one.
pub fn poison() {
    SHARED.with(|s| *s.borrow_mut() = Weak::new());
}

impl Shared {
    fn get() -> Result<Rc<Self>> {
        if let Some(shared) = SHARED.with(|s| s.borrow().upgrade()) {
            return Ok(shared);
        }
        // WARP first: see the module notes.
        let shared = Rc::new(Self::on(d3d_device(D3D_DRIVER_TYPE_WARP).or_else(|_| d3d_device(D3D_DRIVER_TYPE_HARDWARE))?)?);
        SHARED.with(|s| *s.borrow_mut() = Rc::downgrade(&shared));
        Ok(shared)
    }

    fn on(device: ID3D11Device) -> Result<Self> {
        // SAFETY: COM object creation on this thread; each is owned by the struct.
        unsafe {
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&D2D1_FACTORY_OPTIONS::default()))?;
            let d2d = factory.CreateDevice(&dxgi)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let ours = GHOST_FONTS.with(|ours| ours.get_or_init(|| ghost_fonts(&write).ok()).clone());
            Ok(Self {
                id: RENDERERS.fetch_add(1, Ordering::Relaxed),
                device,
                factory,
                d2d,
                write,
                ours,
                layouts: RefCell::default(),
                formats: RefCell::default(),
                tracking: RefCell::default(),
                set: RefCell::default(),
            })
        }
    }
}

/// WARP left to itself starts a worker for each core and keeps them for as long
/// as the device lasts, which with the dock would be for good: 30 threads on a
/// 32-core PC, that spin between frames. Without them it draws on the island's
/// thread, which is plenty for what's small. A full-screen wheel in motion is not
/// small: 12 ms a frame at 2560 by 1600 that way rather than 5. So the one renderer
/// shared by every window goes without, and the wheel's window has a renderer of
/// its own with them (`workers`), made as a wheel opens and let go soon after.
fn device_flags(kind: D3D_DRIVER_TYPE, workers: bool) -> D3D11_CREATE_DEVICE_FLAG {
    if kind == D3D_DRIVER_TYPE_WARP && !workers { D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS } else { D3D11_CREATE_DEVICE_BGRA_SUPPORT }
}

/// A device on the graphics card, for checks to ask the card with.
#[cfg(test)]
pub(super) fn card_for_checks() -> ID3D11Device {
    d3d_device(D3D_DRIVER_TYPE_HARDWARE).unwrap()
}

fn d3d_device(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    make_device(kind, false)
}

fn make_device(kind: D3D_DRIVER_TYPE, workers: bool) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: out pointer to a local.
    unsafe {
        D3D11CreateDevice(None, kind, HMODULE::default(), device_flags(kind, workers), None, D3D11_SDK_VERSION, Some(&mut device), None, None)?;
    }
    device.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

fn swapchain_desc(width: u32, height: u32) -> DXGI_SWAP_CHAIN_DESC1 {
    DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        ..Default::default()
    }
}

impl Gfx {
    /// Sets up drawing for `hwnd` at `width` × `height` physical pixels.
    pub fn new(hwnd: HWND, width: u32, height: u32, scale: f32) -> Result<Self> {
        Self::on(Shared::get()?, hwnd, width, height, scale)
    }

    /// The same on the graphics card, for moving live pictures of windows.
    /// It's slower to start and holds more, so nothing else uses it.
    pub fn on_graphics_card(hwnd: HWND, width: u32, height: u32, scale: f32) -> Result<Self> {
        let device = d3d_device(D3D_DRIVER_TYPE_HARDWARE)?;
        Self::on(Rc::new(Shared::on(device)?), hwnd, width, height, scale)
    }

    /// The same with software that has every core to draw with, for a window
    /// that fills the screen and moves. Worth having only while it's in use.
    pub fn for_motion(hwnd: HWND, width: u32, height: u32, scale: f32) -> Result<Self> {
        let device = make_device(D3D_DRIVER_TYPE_WARP, true)?;
        Self::on(Rc::new(Shared::on(device)?), hwnd, width, height, scale)
    }

    /// Drawing for a window whose composition its owner makes (a desktop
    /// child, through classic DirectComposition: see [`Gfx::swapchain`]): a
    /// composition swapchain on the thread's shared renderer, no tree of its own.
    /// `motion` gives it software of its own that draws on every core, for
    /// a window that fills its screen (see `device_flags`).
    pub fn for_composition(width: u32, height: u32, scale: f32, motion: bool) -> Result<Self> {
        let shared = if motion { Rc::new(Shared::on(make_device(D3D_DRIVER_TYPE_WARP, true)?)?) } else { Shared::get()? };
        // SAFETY: COM object creation; the swapchain is owned by the struct.
        unsafe {
            let dxgi: IDXGIDevice = shared.device.cast()?;
            let factory2: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let swapchain = factory2.CreateSwapChainForComposition(&dxgi, &swapchain_desc(width, height), None)?;
            let mut gfx = Self::with_device(shared, Some(swapchain), None, width, height, scale)?;
            gfx.bind()?;
            Ok(gfx)
        }
    }

    /// The swapchain drawn into, for a composition visual's content.
    pub fn swapchain(&self) -> Option<&IDXGISwapChain1> {
        self.swapchain.as_ref()
    }

    /// The device drawn with, for a composition device of the caller's.
    pub fn dxgi_device(&self) -> Result<IDXGIDevice> {
        self.shared.device.cast()
    }

    fn on(shared: Rc<Shared>, hwnd: HWND, width: u32, height: u32, scale: f32) -> Result<Self> {
        // SAFETY: COM object creation; every interface is owned by the struct.
        unsafe {
            let dxgi: IDXGIDevice = shared.device.cast()?;
            let factory2: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let swapchain = factory2.CreateSwapChainForComposition(&dxgi, &swapchain_desc(width, height), None)?;
            let glass = Glass::new(hwnd, &swapchain, shared.factory.clone())?;
            let mut gfx = Self::with_device(shared, Some(swapchain), Some(glass), width, height, scale)?;
            gfx.bind()?;
            Ok(gfx)
        }
    }

    fn with_device(
        shared: Rc<Shared>,
        swapchain: Option<IDXGISwapChain1>,
        glass: Option<Glass>,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<Self> {
        // SAFETY: COM object creation; every interface is owned by the struct.
        unsafe {
            let factory = shared.factory.clone();
            let dc = shared.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let brush = dc.CreateSolidColorBrush(&color(0xFFFFFF, 1.0), None)?;
            let theme = Arc::new(nightsky_theme::by_id("ghost"));
            let fonts = fonts(&shared.write, &shared.ours, &theme)?;
            Ok(Self { dc, factory, fonts, theme, brush, swapchain, shared, glass, target_bitmap: None, batch: RefCell::new(None),
                nested: Cell::new(false), frames: Cell::default(), width, height, scale })
        }
    }

    /// Draws in `theme` from now on, remaking the fonts when it changes them.
    pub fn set_theme(&mut self, theme: Arc<Theme>) {
        let same = |a: &Theme, b: &Theme| (&a.font_ui, &a.font_display, &a.font_mono, &a.font_kanji) == (&b.font_ui, &b.font_display, &b.font_mono, &b.font_kanji);
        if !same(&self.theme, &theme) {
            match fonts(&self.shared.write, &self.shared.ours, &theme) {
                Ok(fonts) => self.fonts = fonts,
                Err(e) => crate::log::warn(format!("theme fonts unavailable: {e}")),
            }
        }
        // Where nothing behind can be blurred after all, all of it is solid.
        self.theme = if theme.glass.is_some() && !self.glassy() { Arc::new((*theme).clone().opaque()) } else { theme };
        if let Some(glass) = &self.glass {
            glass.dress(self.theme.glass);
        }
    }

    fn bind(&mut self) -> Result<()> {
        self.frames.set(Frames::default());
        let Some(swapchain) = &self.swapchain else { return Ok(()) };
        // SAFETY: the swapchain's first buffer as the drawing target.
        unsafe {
            let surface: IDXGISurface = swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * self.scale,
                dpiY: 96.0 * self.scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.dc.SetTarget(&bitmap);
            self.dc.SetDpi(96.0 * self.scale, 96.0 * self.scale);
            self.target_bitmap = Some(bitmap);
        }
        Ok(())
    }

    /// New pixel size or scale (the island moved to another monitor).
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) -> Result<()> {
        if (width, height, scale) == (self.width, self.height, self.scale) {
            return Ok(());
        }
        let Some(swapchain) = &self.swapchain else {
            // A window of parts has no buffers: its pictures are made at the new scale.
            if self.glass.is_some() {
                (self.width, self.height, self.scale) = (width, height, scale);
            }
            return Ok(());
        };
        // SAFETY: the target is released before the buffers are resized.
        unsafe {
            self.dc.SetTarget(None);
            self.target_bitmap = None;
            // Direct3D lets go of what it's told to late, and the buffers can't
            // be resized while anything still holds them.
            if let Ok(context) = self.shared.device.GetImmediateContext() {
                context.ClearState();
                context.Flush();
            }
            swapchain.ResizeBuffers(0, width, height, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        (self.width, self.height, self.scale) = (width, height, scale);
        self.bind()
    }

    /// Has the driver give back what it's holding on to for later.
    pub fn trim(&self) {
        // SAFETY: plain calls on our own device, between frames.
        unsafe {
            if let Ok(context) = self.shared.device.GetImmediateContext() {
                context.ClearState();
                context.Flush();
            }
            if let Ok(dxgi) = self.shared.device.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
    }

    /// Which renderer this draws with.
    pub fn renderer(&self) -> u64 {
        self.shared.id
    }

    /// Its renderer, to keep for a later window.
    pub fn kept(&self) -> Kept {
        Kept(self.shared.clone())
    }

    /// Drawing for `hwnd` with a kept renderer.
    pub fn on_kept(kept: &Kept, hwnd: HWND, width: u32, height: u32, scale: f32) -> Result<Self> {
        Self::on(kept.0.clone(), hwnd, width, height, scale)
    }

    pub fn begin(&self) {
        self.frames.set(Frames { whole: true, part: None, ..self.frames.get() });
        // SAFETY: paired with `end`.
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(0, 0.0)));
        }
    }

    /// Starts a frame that changes only what's in `r` (grown to whole
    /// pixels): the rest stays as last shown, and drawing outside `r` does
    /// nothing. False, with nothing begun, when no whole frame has been
    /// shown for it to go on.
    pub fn begin_in(&self, r: D2D_RECT_F) -> bool {
        let frames = self.frames.get();
        let px = |v: f32, most: u32| v.clamp(0.0, most as f32) as i32;
        let part = RECT { left: px((r.left * self.scale).floor(), self.width), top: px((r.top * self.scale).floor(), self.height), right: px((r.right * self.scale).ceil(), self.width), bottom: px((r.bottom * self.scale).ceil(), self.height) };
        if !frames.whole || part.right <= part.left || part.bottom <= part.top {
            return false;
        }
        // The buffer to draw into is the one before last: where the last
        // frame changed anything outside `r`, it takes that one's picture.
        let caught_up = frames.last.is_some_and(|l| l.left >= part.left && l.top >= part.top && l.right <= part.right && l.bottom <= part.bottom);
        if !caught_up && self.swapchain.as_ref().is_some_and(|s| self.catch_up(s).is_err()) {
            return false;
        }
        self.frames.set(Frames { part: Some(part), ..frames });
        self.begin_over();
        let dip = |v: i32| v as f32 / self.scale;
        self.push_pixels(D2D_RECT_F { left: dip(part.left), top: dip(part.top), right: dip(part.right), bottom: dip(part.bottom) });
        self.clear();
        true
    }

    /// What's on show in the window's swapchain: its pixels, as BGRA rows.
    #[cfg(test)]
    pub fn shown(&self) -> Vec<u8> {
        use windows::Win32::Graphics::Direct3D11::{D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING};
        // SAFETY: a copy of the buffer into a texture of our own, read row by row.
        unsafe {
            let context = self.shared.device.GetImmediateContext().unwrap();
            let front: ID3D11Texture2D = self.swapchain.as_ref().unwrap().GetBuffer(1).unwrap();
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            front.GetDesc(&mut desc);
            let desc = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..desc };
            let mut copy = None;
            self.shared.device.CreateTexture2D(&desc, None, Some(&mut copy)).unwrap();
            let copy = copy.unwrap();
            context.CopyResource(&copy, &front);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let rows = (0..self.height).flat_map(|y| std::slice::from_raw_parts(map.pData.cast::<u8>().add((y * map.RowPitch) as usize), self.width as usize * 4).to_vec()).collect();
            context.Unmap(&copy, 0);
            rows
        }
    }

    /// Brings the buffer drawn into next up to the one on show.
    fn catch_up(&self, swapchain: &IDXGISwapChain1) -> Result<()> {
        // SAFETY: both buffers are the swapchain's own, of one size; the one
        // on show is only read.
        unsafe {
            let (next, shown): (ID3D11Texture2D, ID3D11Texture2D) = (swapchain.GetBuffer(0)?, swapchain.GetBuffer(1)?);
            self.shared.device.GetImmediateContext()?.CopyResource(&next, &shown);
        }
        Ok(())
    }

    /// Starts a frame over what's already in the window.
    pub fn begin_over(&self) {
        // SAFETY: paired with `end`.
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
        }
    }

    /// Takes everything inside the clip away.
    pub fn clear(&self) {
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.Clear(Some(&color(0, 0.0))) };
    }

    /// Ends the frame and presents it at the next refresh.
    pub fn end(&self) -> Result<()> {
        self.end_waiting(1)
    }

    /// Ends a frame for a window that isn't up yet. The last frame it had is
    /// never taken while it's hidden, and a frame that waits its turn after
    /// that one waits about a refresh; this one takes its place.
    pub fn end_hidden(&self) -> Result<()> {
        self.end_waiting(0)
    }

    fn end_waiting(&self, refreshes: u32) -> Result<()> {
        if let Some(glass) = &self.glass {
            glass.flush();
        }
        let frames = self.frames.get();
        // Until it's shown, there's nothing for a part to go on.
        self.frames.set(Frames::default());
        // SAFETY: paired with `begin`; the rectangle outlives the call.
        unsafe {
            if frames.part.is_some() {
                self.dc.PopAxisAlignedClip();
            }
            self.dc.EndDraw(None, None)?;
            match (&self.swapchain, frames.part) {
                (Some(s), Some(mut part)) => s.Present1(refreshes, DXGI_PRESENT(0), &DXGI_PRESENT_PARAMETERS { DirtyRectsCount: 1, pDirtyRects: &mut part, ..Default::default() }).ok()?,
                (Some(s), None) => s.Present(refreshes, DXGI_PRESENT(0)).ok()?,
                (None, _) => {}
            }
        }
        self.frames.set(Frames { whole: frames.whole, part: None, last: frames.part });
        Ok(())
    }

    pub fn brush(&self, rgb: u32, alpha: f32) -> &ID2D1SolidColorBrush {
        // SAFETY: plain brush update.
        unsafe { self.brush.SetColor(&color(rgb, alpha)) };
        &self.brush
    }

    pub fn fill_round(&self, r: D2D_RECT_F, radius: f32, rgb: u32, alpha: f32) {
        let shape = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.FillRoundedRectangle(&shape, self.brush(rgb, alpha)) };
    }

    pub fn stroke_round(&self, r: D2D_RECT_F, radius: f32, rgb: u32, alpha: f32, width: f32) {
        let shape = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.DrawRoundedRectangle(&shape, self.brush(rgb, alpha), width, None) };
    }

    /// Glass under the island: the blurred desktop is on (or, off screen, imagined).
    pub fn glassy(&self) -> bool {
        self.glass.as_ref().is_none_or(|g| g.blur)
    }

    pub fn circle(&self, x: f32, y: f32, radius: f32, rgb: u32, alpha: f32) {
        self.fill_round(rect(x - radius, y - radius, radius * 2.0, radius * 2.0), radius, rgb, alpha);
    }

    pub fn line(&self, from: (f32, f32), to: (f32, f32), rgb: u32, alpha: f32, width: f32) {
        #[cfg(test)]
        super::start::style::note_line(from, to, width);
        // SAFETY: drawing between begin and end.
        unsafe {
            self.dc.DrawLine(
                Vector2 { X: from.0, Y: from.1 },
                Vector2 { X: to.0, Y: to.1 },
                self.brush(rgb, alpha),
                width,
                None,
            )
        };
    }

    pub fn text(&self, text: &str, format: &IDWriteTextFormat, area: D2D_RECT_F, rgb: u32, alpha: f32, align: DWRITE_TEXT_ALIGNMENT) {
        if text.is_empty() || alpha <= 0.0 {
            return;
        }
        let options = D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        // SAFETY: drawing between begin and end.
        unsafe {
            match self.shared.layout(text, format, area.right - area.left, area.bottom - area.top, align) {
                Some(layout) => self.dc.DrawTextLayout(Vector2 { X: area.left, Y: area.top }, &layout, self.brush(rgb, alpha), options),
                None => {
                    let utf16: Vec<u16> = text.encode_utf16().collect();
                    let _ = format.SetTextAlignment(align);
                    self.dc.DrawText(&utf16, format, &area, self.brush(rgb, alpha), options, DWRITE_MEASURING_MODE_NATURAL);
                }
            }
        }
    }

    /// Text that runs on over as many lines as `area` has, from its top left.
    pub fn wrapped(&self, text: &str, format: &IDWriteTextFormat, area: D2D_RECT_F, rgb: u32, alpha: f32) {
        if text.is_empty() || alpha <= 0.0 {
            return;
        }
        let options = D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        if let Some(layout) = self.shared.laid(text, format, area.right - area.left, area.bottom - area.top, DWRITE_TEXT_ALIGNMENT_LEADING, true) {
            // SAFETY: drawing between begin and end.
            unsafe { self.dc.DrawTextLayout(Vector2 { X: area.left, Y: area.top }, &layout, self.brush(rgb, alpha), options) };
        }
    }

    pub fn left(&self, text: &str, format: &IDWriteTextFormat, area: D2D_RECT_F, rgb: u32, alpha: f32) {
        self.text(text, format, area, rgb, alpha, DWRITE_TEXT_ALIGNMENT_LEADING);
    }

    /// A format in any of the theme's faces at any size: `face` is a font's
    /// name (one of Project Night Sky's own, or a Windows font, else `fallback`), its
    /// weight 100 to 900, slanted or not, with letters `tracking` DIPs further
    /// apart. Made once a renderer; words set in it measure and draw as any
    /// other format's.
    pub fn format(&self, face: &str, fallback: &str, weight: u16, italic: bool, size: f32, tracking: f32) -> Option<IDWriteTextFormat> {
        use windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STYLE_ITALIC;
        let key = (Box::<str>::from(face), size.to_bits(), weight, italic, tracking.to_bits());
        if let Some(known) = self.shared.formats.borrow().get(&key) {
            return Some(known.clone());
        }
        let users = USER_FONTS.with(|u| u.borrow().clone()).filter(|c| has_family(c, face));
        // Loaded on the first thread that asks for one: only widgets do.
        let widgets = WIDGET_FACES.contains(&face).then(|| WIDGET_FONTS.with(|c| c.get_or_init(|| fonts_from_memory(&self.shared.write, &WIDGET_FILES).ok()).clone()));
        if self.shared.formats.borrow().len() >= FORMATS {
            self.shared.formats.borrow_mut().clear();
            self.shared.tracking.borrow_mut().clear();
            self.shared.set.borrow_mut().clear();
        }
        let (name, collection) = match (&self.shared.ours, OURS.contains(&face)) {
            (Some(c), true) => (face, Some(c)),
            (None, true) => (fallback, None),
            (_, false) => match &widgets {
                Some(Some(c)) => (face, Some(c)),
                Some(None) => (fallback, None),
                None => (face, users.as_ref()),
            },
        };
        let style = if italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
        // SAFETY: DirectWrite calls making a format this renderer owns.
        let format = unsafe {
            // DirectWrite knows it as the narrow Barlow.
            let (name, stretch) = if name == "Barlow Condensed" { ("Barlow", DWRITE_FONT_STRETCH_CONDENSED) } else { (name, DWRITE_FONT_STRETCH_NORMAL) };
            let format = self.shared.write.CreateTextFormat(&HSTRING::from(name), collection, DWRITE_FONT_WEIGHT(i32::from(weight)), style, stretch, size, w!("en-us")).ok()?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).ok()?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            let sign = self.shared.write.CreateEllipsisTrimmingSign(&format).ok();
            let _ = format.SetTrimming(&trimming, sign.as_ref());
            format
        };
        if tracking != 0.0 {
            self.shared.tracking.borrow_mut().insert(format.as_raw() as usize, tracking);
        }
        self.shared.formats.borrow_mut().insert(key, format.clone());
        Some(format)
    }

    /// How big words are in a format on one line, in DIPs: (width, height),
    /// as DirectWrite measures them.
    pub fn size_of(&self, text: &str, format: &IDWriteTextFormat) -> (f32, f32) {
        let mut metrics = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
        match self.shared.layout(text, format, MEASURE_W, MEASURE_H, DWRITE_TEXT_ALIGNMENT_LEADING) {
            // SAFETY: fills a local struct.
            Some(layout) if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() => (metrics.widthIncludingTrailingWhitespace, metrics.height),
            _ => (0.0, 0.0),
        }
    }

    /// Words set as a widget has them: lines exactly `line` DIPs apart
    /// with their letters in the middle, figures all as wide as each other so
    /// a clock holds still, and lines short of the longest to `align`.
    pub fn set(&self, text: &str, format: &IDWriteTextFormat, line: f32, run: Run, align: DWRITE_TEXT_ALIGNMENT) -> Option<Laid> {
        use windows::Win32::Graphics::DirectWrite::{
            DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_KERNING, DWRITE_FONT_FEATURE_TAG_LINING_FIGURES, DWRITE_FONT_FEATURE_TAG_STANDARD_LIGATURES, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_LINE_METRICS,
            DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, IDWriteTextLayout1,
        };
        let (most, wrap) = match run {
            Run::Free => (1.0e5, false),
            Run::Cut(w) => (w, false),
            Run::Wrap(w) => (w, true),
        };
        let key = layout_key(text, format, most, line, align, wrap);
        if let Some((_, _, known)) = self.shared.set.borrow().get(&key).filter(|(t, ..)| &**t == text) {
            return Some(known.clone());
        }
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: utf16.len() as u32 };
        // SAFETY: DirectWrite calls on a layout of our own; out structs are locals.
        let laid = unsafe {
            let layout = self.shared.write.CreateTextLayout(&utf16, format, most, 1.0e5).ok()?;
            layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING).ok()?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR).ok()?;
            if wrap {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
            }
            let features = self.shared.write.CreateTypography().ok()?;
            for tag in [DWRITE_FONT_FEATURE_TAG_KERNING, DWRITE_FONT_FEATURE_TAG_STANDARD_LIGATURES, DWRITE_FONT_FEATURE_TAG_LINING_FIGURES, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES] {
                features.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: tag, parameter: 1 }).ok()?;
            }
            layout.SetTypography(&features, all).ok()?;
            if let Some(&spacing) = self.shared.tracking.borrow().get(&(format.as_raw() as usize))
                && let Ok(spaced) = layout.cast::<IDWriteTextLayout1>()
            {
                let _ = spaced.SetCharacterSpacing(0.0, spacing, 0.0, all);
            }
            let mut n = 0;
            let mut first = [DWRITE_LINE_METRICS::default(); 32];
            // More lines than there's room for still says how many.
            let _ = layout.GetLineMetrics(Some(&mut first), &mut n);
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, (line - first[0].height) / 2.0 + first[0].baseline).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let w = m.width.min(most);
            if align != DWRITE_TEXT_ALIGNMENT_LEADING && !matches!(run, Run::Cut(_)) {
                // A hair wider than measured, so nothing wraps anew.
                layout.SetMaxWidth(w + 0.01).ok()?;
                layout.SetTextAlignment(align).ok()?;
            }
            Laid { layout, w, h: line * m.lineCount.max(1) as f32 }
        };
        let mut set = self.shared.set.borrow_mut();
        if set.len() >= LAYOUTS {
            set.clear();
        }
        set.insert(key, (text.into(), format.clone(), laid.clone()));
        Some(laid)
    }

    /// Draws words set by [`Gfx::set`] with their top left at (x, y).
    pub fn say(&self, laid: &Laid, x: f32, y: f32, rgb: u32, alpha: f32) {
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.DrawTextLayout(Vector2 { X: x, Y: y }, &laid.layout, self.brush(rgb, alpha), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
    }

    /// Fills `r` with a straight blend from `from` to `to` (DIPs), through
    /// `stops`: (where 0 to 1, colour, alpha).
    pub fn fill_linear(&self, r: D2D_RECT_F, from: (f32, f32), to: (f32, f32), stops: &[(f32, u32, f32)]) {
        if let Some(brush) = self.linear(from, to, stops) {
            // SAFETY: drawing between begin and end.
            unsafe { self.dc.FillRectangle(&r, &brush) };
        }
    }

    fn linear(&self, from: (f32, f32), to: (f32, f32), stops: &[(f32, u32, f32)]) -> Option<windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush> {
        use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;
        use windows::Win32::Graphics::Direct2D::{D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, ID2D1RenderTarget};
        let stops: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|&(at, rgb, alpha)| D2D1_GRADIENT_STOP { position: at, color: color(rgb, alpha) }).collect();
        // SAFETY: plain resource creation for this draw.
        unsafe {
            let target: &ID2D1RenderTarget = &self.dc;
            let collection = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: from.0, Y: from.1 }, endPoint: Vector2 { X: to.0, Y: to.1 } };
            self.dc.CreateLinearGradientBrush(&props, None, &collection).ok()
        }
    }

    /// How wide words are in a format, in DIPs, on one line.
    pub fn width_of(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        self.shared.layout(text, format, MEASURE_W, MEASURE_H, DWRITE_TEXT_ALIGNMENT_LEADING).map_or(0.0, |layout| width_of(&layout))
    }

    pub fn center(&self, text: &str, format: &IDWriteTextFormat, area: D2D_RECT_F, rgb: u32, alpha: f32) {
        self.text(text, format, area, rgb, alpha, DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    /// An icon by name, centred on (x, y).
    pub fn icon(&self, name: &str, x: f32, y: f32, size: f32, rgb: u32, alpha: f32) {
        let format = if size > 24.0 { &self.fonts.icon_large } else { &self.fonts.icon };
        let glyph = super::icons::glyph(name);
        self.center(&glyph.to_string(), format, rect(x - size, y - size, size * 2.0, size * 2.0), rgb, alpha);
    }

    /// Draws everything after this inside `r`, until `pop_clip`. This takes no
    /// layer, so it's cheap, and it works only under an upright transform.
    pub fn push_clip(&self, r: D2D_RECT_F) {
        // SAFETY: paired with `pop_clip`.
        unsafe { self.dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    /// The same on whole pixels, for redrawing part of a frame exactly.
    pub fn push_pixels(&self, r: D2D_RECT_F) {
        // SAFETY: paired with `pop_clip`.
        unsafe { self.dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn pop_clip(&self) {
        // SAFETY: paired with `push_clip`.
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    /// Draws everything after this inside `shape`, until `pop_shape`.
    pub fn push_shape(&self, shape: &Geometry) {
        // SAFETY: paired with `pop_shape`; the geometry outlives the call.
        unsafe {
            let Ok(bounds) = shape.0.GetBounds(None) else { return };
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: bounds,
                geometricMask: std::mem::ManuallyDrop::new(Some(shape.0.clone())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&params, None);
            std::mem::ManuallyDrop::into_inner(params.geometricMask);
        }
    }

    /// A closed outline through `points` (a plate, a blade, a panel).
    pub fn polygon(&self, points: &[(f32, f32)]) -> Option<Geometry> {
        use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
        let (first, rest) = points.split_first()?;
        let rest: Vec<Vector2> = rest.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
        // SAFETY: a new path geometry, filled through its sink and closed.
        unsafe {
            let path = self.factory.CreatePathGeometry().ok()?;
            let sink = path.Open().ok()?;
            sink.BeginFigure(Vector2 { X: first.0, Y: first.1 }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().ok()?;
            Some(Geometry(path.cast().ok()?))
        }
    }

    /// The hard shadow `cast` of the body `by`: round the body only where the
    /// body is glass, which would show it through.
    pub fn shadow(&self, cast: &[(f32, f32)], by: &[(f32, f32)], rgb: u32, alpha: f32) {
        use windows::Win32::Graphics::Direct2D::D2D1_COMBINE_MODE_EXCLUDE;
        let Some(cast) = self.polygon(cast) else { return };
        if self.theme.glass.is_none() {
            return self.fill(&cast, rgb, alpha);
        }
        let Some(by) = self.polygon(by) else { return };
        // SAFETY: a new path of the one outline without the other, closed before it's drawn.
        let round = unsafe {
            (|| -> Result<Geometry> {
                let path = self.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                cast.0.CombineWithGeometry(&by.0, D2D1_COMBINE_MODE_EXCLUDE, None, 0.25, &sink)?;
                sink.Close()?;
                Ok(Geometry(path.cast()?))
            })()
        };
        if let Ok(round) = round {
            self.fill(&round, rgb, alpha);
        }
    }

    /// Draws into a new picture of `w` × `h` DIPs instead of the window, at
    /// this scale whatever scale the drawing was at before (a window of parts
    /// has no target of its own to have set it).
    pub fn offscreen(&self, w: f32, h: f32, draw: impl FnOnce(&Gfx)) -> Option<ID2D1Bitmap1> {
        self.offscreen_at(self.scale, w, h, draw)
    }

    /// As [`Gfx::offscreen`], at `scale` pixels to a DIP instead of the
    /// screen's: the same picture, as many pixels as it needs.
    pub fn offscreen_at(&self, scale: f32, w: f32, h: f32, draw: impl FnOnce(&Gfx)) -> Option<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            ..Default::default()
        };
        let size = D2D_SIZE_U { width: (w * scale).ceil().max(1.0) as u32, height: (h * scale).ceil().max(1.0) as u32 };
        // SAFETY: paired Begin and End on a target put back afterwards.
        unsafe {
            let picture = self.dc.CreateBitmap(size, None, 0, &props).ok()?;
            let before = self.dc.GetTarget().ok();
            let (mut dpi_x, mut dpi_y) = (96.0, 96.0);
            self.dc.GetDpi(&mut dpi_x, &mut dpi_y);
            if self.nested.get() {
                let mut held = Matrix3x2::default();
                self.dc.GetTransform(&mut held);
                self.dc.SetTarget(&picture);
                self.dc.SetDpi(96.0 * scale, 96.0 * scale);
                self.dc.SetTransform(&Matrix3x2::identity());
                self.dc.Clear(Some(&color(0, 0.0)));
                draw(self);
                self.dc.SetTarget(before.as_ref());
                self.dc.SetDpi(dpi_x, dpi_y);
                self.dc.SetTransform(&held);
                return Some(picture);
            }
            if self.batch.borrow().is_some() {
                return self.batched(picture, before, (dpi_x, dpi_y), scale, draw);
            }
            self.dc.SetTarget(&picture);
            // The target doesn't set the scale: a DIP is `scale` pixels only
            // when the drawing is told so.
            self.dc.SetDpi(96.0 * scale, 96.0 * scale);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(0, 0.0)));
            // One made as this one is drawn is part of this drawing.
            self.nested(draw);
            let done = self.dc.EndDraw(None, None);
            self.dc.SetTarget(before.as_ref());
            self.dc.SetDpi(dpi_x, dpi_y);
            done.ok()?;
            Some(picture)
        }
    }

    /// While `draw` draws into a frame already begun, pictures
    /// ([`Gfx::offscreen`], [`Gfx::blurred`]) can be made as it goes. Never
    /// inside a shape or a fade: those belong to the frame.
    pub fn nested(&self, draw: impl FnOnce(&Gfx)) {
        self.nested.set(true);
        draw(self);
        self.nested.set(false);
    }

    /// Pictures drawn from now until [`Gfx::batch_end`] are drawn as one:
    /// on one BeginDraw and one EndDraw, not one each, and each sprite's
    /// picture is painted onto it after that EndDraw (a blur alone is drawn
    /// through as it's made: [`Gfx::blurred`]). A sheet of forty parts
    /// drawn cold made forty flushes to the graphics card, half its time.
    pub fn batch(&self) {
        let mut batch = self.batch.borrow_mut();
        if batch.is_none() {
            *batch = Some(Batch::default());
        }
    }

    /// Ends the batch: its one EndDraw, then each picture painted onto its
    /// sprite. An error is the EndDraw's (the pictures aren't to be trusted
    /// then); a sprite that can't be painted is told of and passed over.
    pub fn batch_end(&self) -> Result<()> {
        let Some(batch) = self.batch.borrow_mut().take() else { return Ok(()) };
        if let Some((before, (dpi_x, dpi_y))) = batch.begun {
            // SAFETY: ends the BeginDraw the batch's first picture began, on
            // a picture of its own, then puts back the target it found.
            unsafe {
                if let Some(last) = &batch.last {
                    self.dc.SetTarget(last);
                }
                let done = self.dc.EndDraw(None, None);
                self.dc.SetTarget(before.as_ref());
                self.dc.SetDpi(dpi_x, dpi_y);
                done?;
            }
        }
        for (surface, w, h, picture) in &batch.paints {
            if let Err(e) = self.paint_into(surface, *w, *h, picture) {
                crate::log::warn(format!("a part of Start: {e}"));
            }
        }
        Ok(())
    }

    /// Draws `picture` in the open batch: the target switched to it (the
    /// batch begun on it if it's the first), drawn, and the target put back
    /// only for a picture inside another's drawing (`before` and `dpi`:
    /// the target and scale `offscreen_at` found).
    fn batched(&self, picture: ID2D1Bitmap1, before: Option<windows::Win32::Graphics::Direct2D::ID2D1Image>, dpi: (f32, f32), scale: f32, draw: impl FnOnce(&Gfx)) -> Option<ID2D1Bitmap1> {
        // SAFETY: the batch's one BeginDraw, begun on its first picture and
        // ended by `batch_end`; the target put back for one drawn inside another.
        unsafe {
            let mut held = Matrix3x2::default();
            self.dc.GetTransform(&mut held);
            self.dc.SetTarget(&picture);
            self.dc.SetDpi(96.0 * scale, 96.0 * scale);
            let first = {
                let mut batch = self.batch.borrow_mut();
                let batch = batch.as_mut()?;
                batch.depth += 1;
                batch.last = Some(picture.clone());
                let first = batch.begun.is_none();
                if first {
                    batch.begun = Some((before.clone(), dpi));
                }
                first
            };
            if first {
                self.dc.BeginDraw();
            }
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(0, 0.0)));
            draw(self);
            let inside = {
                let mut batch = self.batch.borrow_mut();
                let batch = batch.as_mut()?;
                batch.depth -= 1;
                batch.depth > 0
            };
            if inside {
                // Back to the picture it was drawn inside.
                self.dc.SetTarget(before.as_ref());
            }
            self.dc.SetDpi(dpi.0, dpi.1);
            self.dc.SetTransform(&held);
            Some(picture)
        }
    }

    /// A picture `w` × `h` DIPs of what `draw` draws, then blurred by `sigma`
    /// DIPs (Direct2D's Gaussian blur): drawn once, laid like any picture.
    pub fn blurred(&self, w: f32, h: f32, sigma: f32, draw: impl FnOnce(&Gfx)) -> Option<ID2D1Bitmap1> {
        use windows::Win32::Graphics::Direct2D::Common::D2D1_COMPOSITE_MODE_SOURCE_OVER;
        use windows::Win32::Graphics::Direct2D::{CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_PROPERTY_TYPE_FLOAT};
        if sigma <= 0.0 {
            return self.offscreen(w, h, draw);
        }
        // A blur keeps no detail finer than itself: made at about 8 pixels to
        // its sigma (half the screen's pixels at the least), it's
        // the same picture in a fraction of the pixels, drawn back at its
        // size. The blur is far the dearest thing a module draws, most of all
        // on the shared renderer.
        let scale = (8.0 / sigma).clamp(0.5, 1.0) * self.scale;
        let sharp = self.offscreen_at(scale, w, h, draw)?;
        self.offscreen_at(scale, w, h, |g| {
            // SAFETY: an effect made, fed and drawn on this context while it draws.
            unsafe {
                let Ok(effect) = g.dc.CreateEffect(&CLSID_D2D1GaussianBlur) else { return };
                effect.SetInput(0, &sharp, true);
                let _ = effect.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &sigma.to_le_bytes());
                if let Ok(out) = effect.GetOutput() {
                    g.dc.DrawImage(&out, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                }
                // In a batch the blur is drawn through now: left until the
                // batch's EndDraw, a second blur in it came out blank.
                if g.batch.borrow().is_some() || g.nested.get() {
                    let _ = g.dc.Flush(None, None);
                }
            }
        })
    }

    /// A picture of a window from the capture API.
    pub fn bitmap_from_surface(&self, surface: &IDXGISurface) -> Option<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: a live surface; the caller keeps its frame while the bitmap is used.
        unsafe { self.dc.CreateBitmapFromDxgiSurface(surface, Some(&props)) }.ok()
    }

    /// Draws `bitmap` over `dest` through a tilt.
    pub fn draw_tilted(&self, bitmap: &ID2D1Bitmap1, dest: D2D_RECT_F, source: Option<D2D_RECT_F>, alpha: f32, m: Mat) {
        use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;
        if alpha <= 0.003 {
            return;
        }
        let v = m.0;
        let matrix = windows_numerics::Matrix4x4 {
            M11: v[0][0], M12: v[0][1], M13: v[0][2], M14: v[0][3],
            M21: v[1][0], M22: v[1][1], M23: v[1][2], M24: v[1][3],
            M31: v[2][0], M32: v[2][1], M33: v[2][2], M34: v[2][3],
            M41: v[3][0], M42: v[3][1], M43: v[3][2], M44: v[3][3],
        };
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.DrawBitmap(bitmap, Some(&dest), alpha, D2D1_INTERPOLATION_MODE_LINEAR, source.as_ref().map(|s| s as *const _), Some(&matrix)) };
    }

    /// The device as Windows' capture API wants it.
    pub fn capture_device(&self) -> Option<windows::Graphics::DirectX::Direct3D11::IDirect3DDevice> {
        use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
        let dxgi: IDXGIDevice = self.shared.device.cast().ok()?;
        // SAFETY: wraps our own live device.
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.ok()?.cast().ok()
    }

    /// One shape from several outlines: where they overlap there's a hole.
    pub fn polygons(&self, outlines: &[Vec<(f32, f32)>]) -> Option<Geometry> {
        // SAFETY: a new path geometry, filled through its sink and closed.
        let path = unsafe { figures(&self.factory, outlines, false)? };
        Some(Geometry(path.cast().ok()?))
    }

    /// Many four-sided blocks in one path: a meter costs one fill, not one a block.
    pub fn fill_quads(&self, quads: &[[(f32, f32); 4]], rgb: u32, alpha: f32) {
        use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
        if quads.is_empty() || alpha <= 0.0 {
            return;
        }
        // SAFETY: a new path, filled through its sink, closed and drawn at once.
        unsafe {
            let Ok(path) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = path.Open() else { return };
            for q in quads {
                sink.BeginFigure(Vector2 { X: q[0].0, Y: q[0].1 }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&[Vector2 { X: q[1].0, Y: q[1].1 }, Vector2 { X: q[2].0, Y: q[2].1 }, Vector2 { X: q[3].0, Y: q[3].1 }]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            if sink.Close().is_ok() {
                self.dc.FillGeometry(&path, self.brush(rgb, alpha), None);
            }
        }
    }

    pub fn fill(&self, shape: &Geometry, rgb: u32, alpha: f32) {
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.FillGeometry(&shape.0, self.brush(rgb, alpha), None) };
    }

    pub fn stroke(&self, shape: &Geometry, rgb: u32, alpha: f32, width: f32) {
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.DrawGeometry(&shape.0, self.brush(rgb, alpha), width, None) };
    }

    pub fn pop_shape(&self) {
        // SAFETY: paired with `push_shape`.
        unsafe { self.dc.PopLayer() };
    }

    /// What's drawn until `pop_shape` is laid together first, then faded as
    /// one, as the compositor fades a group.
    pub fn push_faded(&self, opacity: f32) {
        self.push_faded_in(opacity, rect(-1.0e6, -1.0e6, 2.0e6, 2.0e6));
    }

    /// [`Gfx::push_faded`], drawing only inside `bounds` (in the transform's
    /// space now), so a small group fades on a small layer.
    pub fn push_faded_in(&self, opacity: f32, bounds: D2D_RECT_F) {
        // SAFETY: paired with `pop_shape`.
        unsafe {
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: bounds,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: opacity.clamp(0.0, 1.0),
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&params, None);
        }
    }

    pub fn transform(&self, m: Matrix3x2) {
        // SAFETY: plain state change.
        unsafe { self.dc.SetTransform(&m) };
    }

    /// A bitmap from premultiplied BGRA pixels (album art).
    pub fn bitmap(&self, pixels: &[u8], width: u32, height: u32) -> Option<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        if (pixels.len() as u64) < u64::from(width) * u64::from(height) * 4 {
            return None;
        }
        // SAFETY: `pixels` holds width * height * 4 bytes, as checked.
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width, height }, Some(pixels.as_ptr().cast()), width * 4, &props).ok() }
    }
}

/// A box wider and taller than anything that's measured.
const MEASURE_W: f32 = 4096.0;
const MEASURE_H: f32 = 128.0;

fn width_of(layout: &IDWriteTextLayout) -> f32 {
    let mut metrics = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
    // SAFETY: fills a local struct.
    if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() { metrics.widthIncludingTrailingWhitespace } else { 0.0 }
}

/// Which of the type a state's words are set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Label,
    Small,
    Mono,
}

/// How many words' widths are kept.
const RULED: usize = 512;

/// How wide words are, without a window or a renderer: a state's size is worked
/// out as it's asked for, which can be with no graphics up at all. The type comes
/// from the theme and DirectWrite, made when it's first wanted, and each width is
/// measured once. Should DirectWrite not be there, it goes by the letters.
#[derive(Default)]
pub struct Ruler {
    theme: Option<Theme>,
    fonts: OnceCell<Option<(IDWriteFactory, Fonts)>>,
    known: RefCell<HashMap<(Face, String), f32>>,
}

impl Ruler {
    /// Measures in a theme's type from now on.
    pub fn set_theme(&mut self, theme: &Theme) {
        let names = |t: &Theme| (t.font_ui.clone(), t.font_mono.clone());
        if self.theme.as_ref().map(names) != Some(names(theme)) {
            self.fonts = OnceCell::new();
            self.known.borrow_mut().clear();
        }
        self.theme = Some(theme.clone());
    }

    fn fonts(&self) -> Option<&(IDWriteFactory, Fonts)> {
        self.fonts
            .get_or_init(|| {
                // SAFETY: a shared factory, owned here.
                let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
                let ours = GHOST_FONTS.with(|ours| ours.get_or_init(|| ghost_fonts(&write).ok()).clone());
                let fallback;
                let theme = match &self.theme {
                    Some(theme) => theme,
                    None => {
                        fallback = nightsky_theme::by_id("ghost");
                        &fallback
                    }
                };
                let fonts = fonts(&write, &ours, theme).ok()?;
                Some((write, fonts))
            })
            .as_ref()
    }

    fn measure(&self, face: Face, text: &str) -> Option<f32> {
        let (write, fonts) = self.fonts()?;
        let format = match face {
            Face::Label => &fonts.label,
            Face::Small => &fonts.small,
            Face::Mono => &fonts.mono,
        };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the layout is made from what's passed and read straight away.
        let layout = unsafe { write.CreateTextLayout(&utf16, format, MEASURE_W, MEASURE_H) }.ok()?;
        Some(width_of(&layout))
    }

    /// How wide words are in a face, in DIPs.
    pub fn width(&self, face: Face, text: &str) -> f32 {
        let key = (face, text.to_string());
        if let Some(width) = self.known.borrow().get(&key) {
            return *width;
        }
        let width = self.measure(face, text).unwrap_or(text.chars().count() as f32 * 7.6);
        let mut known = self.known.borrow_mut();
        if known.len() >= RULED {
            known.clear();
        }
        known.insert(key, width);
        width
    }
}

/// A bitmap and its size in pixels.
pub type Picture = (ID2D1Bitmap1, u32, u32);
/// The same, and how far in it has faded, 0 to 1.
pub type Shown = (ID2D1Bitmap1, u32, u32, f32);

/// The copies made on one renderer: a bitmap only draws on its own.
struct Copies<K> {
    renderer: u64,
    /// With when each was made: a picture fades in from there.
    held: HashMap<K, (Picture, Instant)>,
    /// What's known by its address, held so that the address stays its own: let
    /// go of, another app's picture could land there and get this one's bitmap.
    known: Vec<Arc<Art>>,
}

/// How many renderers a cache keeps copies for. The dock and the wheel's window
/// draw the same icons on two; a third is a new one after the old was lost.
const RENDERERS_KEPT: usize = 2;

/// GPU copies of pictures, made as they're first drawn. Each renderer has its
/// own, so that two windows on two renderers don't undo each other every frame.
/// A bitmap holds on to its device, so a renderer that's let go has to be
/// forgotten here too (`forget_renderer`).
pub struct Bitmaps<K> {
    copies: Vec<Copies<K>>,
    /// Holding this many on a renderer, the next new one starts it over.
    most: usize,
    /// When the last new one was made.
    newest: Option<Instant>,
    /// How many have been made, ever.
    made: u64,
}

impl<K: Eq + Hash> Bitmaps<K> {
    pub fn new(most: usize) -> Self {
        Self { copies: Vec::new(), most, newest: None, made: 0 }
    }

    /// How many copies have been made so far: it changes whenever one is.
    pub fn made(&self) -> u64 {
        self.made
    }

    /// A picture is still fading in, so it wants drawing again.
    pub fn fading(&self) -> bool {
        self.newest.is_some_and(|at| super::motion::feel().ms(at.elapsed().as_secs_f32() * 1000.0) < PICTURE_MS)
    }

    /// For what draws only when it's told: a frame is wanted for a picture
    /// that fades, and one more once it's all there. Told by the pictures and
    /// not by a frame seen while they faded, as one slow frame can outlast it.
    pub fn fade_frame(&mut self) -> bool {
        self.fading() || self.newest.take().is_some()
    }

    /// How far in the copy of this picture has faded, 0 to 1.
    pub fn fade<Q: Eq + Hash + ?Sized>(&self, g: &Gfx, key: &Q) -> f32
    where
        K: Borrow<Q>,
    {
        let made = self.copies.iter().find(|c| c.renderer == g.renderer()).and_then(|c| c.held.get(key)).map(|(_, at)| *at);
        made.map_or(1.0, |at| (super::motion::feel().ms(at.elapsed().as_secs_f32() * 1000.0) / PICTURE_MS).min(1.0))
    }

    /// The copies for this renderer, starting them if they're new.
    fn on(&mut self, renderer: u64) -> &mut Copies<K> {
        if let Some(at) = self.copies.iter().position(|c| c.renderer == renderer) {
            return &mut self.copies[at];
        }
        if self.copies.len() >= RENDERERS_KEPT {
            self.copies.remove(0);
        }
        self.copies.push(Copies { renderer, held: HashMap::new(), known: Vec::new() });
        self.copies.last_mut().expect("just pushed")
    }

    pub fn get<Q: Eq + Hash + ?Sized>(&self, g: &Gfx, key: &Q) -> Option<&Picture>
    where
        K: Borrow<Q>,
    {
        self.copies.iter().find(|c| c.renderer == g.renderer())?.held.get(key).map(|(picture, _)| picture)
    }

    /// The copy of `art`, made now if it's new.
    pub fn picture<Q>(&mut self, g: &Gfx, key: &Q, art: &Art) -> Option<Picture>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ToOwned<Owned = K> + ?Sized,
    {
        let most = self.most;
        let copies = self.on(g.renderer());
        if let Some((picture, _)) = copies.held.get(key) {
            return Some(picture.clone());
        }
        if copies.held.len() >= most {
            copies.held.clear();
            copies.known.clear();
        }
        let picture = (g.bitmap(&art.pixels, art.width, art.height)?, art.width, art.height);
        let now = Instant::now();
        copies.held.insert(key.to_owned(), (picture.clone(), now));
        self.newest = Some(now);
        self.made += 1;
        Some(picture)
    }

    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
    {
        for copies in &mut self.copies {
            copies.held.remove(key);
        }
    }

    pub fn clear(&mut self) {
        self.copies.clear();
    }

    /// Lets go of what's on a renderer that's going away.
    pub fn forget_renderer(&mut self, renderer: u64) {
        self.copies.retain(|c| c.renderer != renderer);
    }
}

impl<K: Eq + Hash> Bitmaps<K> {
    /// The copy of `art`, made now at no more than `side` pixels if it's new.
    pub fn small<Q>(&mut self, g: &Gfx, key: &Q, art: &Art, side: u32) -> Option<Picture>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ToOwned<Owned = K> + ?Sized,
    {
        if self.get(g, key).is_some() || art.width.max(art.height) <= side {
            return self.picture(g, key, art);
        }
        self.picture(g, key, &art.shrunk(side))
    }
}

impl Bitmaps<usize> {
    /// The copy of `art`, known by which `Art` it is.
    pub fn of(&mut self, g: &Gfx, art: &Arc<Art>) -> Option<ID2D1Bitmap1> {
        let key = Arc::as_ptr(art) as usize;
        let new = self.get(g, &key).is_none();
        let picture = self.picture(g, &key, art)?.0;
        if new {
            self.on(g.renderer()).known.push(art.clone());
        }
        Some(picture)
    }

    /// How far in the copy of `art` has faded, 0 to 1.
    pub fn fade_of(&self, g: &Gfx, art: &Arc<Art>) -> f32 {
        self.fade(g, &(Arc::as_ptr(art) as usize))
    }
}

/// Blurred panes in one window: the disc or body and four corner panels.
const PANES: usize = 5;

/// The island on screen through Windows' compositor: under the swapchain, a
/// layer showing the desktop behind it, blurred by Windows (the same material
/// as acrylic), cut to the body's outline and moved with it every
/// frame. Without transparency effects it stays clear and the body is solid.
pub struct Glass {
    compositor: Compositor,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    /// The swapchain's picture; none for a window of parts.
    _content: Option<SpriteVisual>,
    /// A window of parts (Start): the sheet that holds the blurred panes and
    /// the parts, moved as one, and what the parts' surfaces are made with.
    layer: Option<(ContainerVisual, CompositionGraphicsDevice)>,
    /// A window of parts: what the sheet is cut to (the power-on's reveal, in
    /// the sheet's pixels), and what stands over the sheet uncut (the beams).
    cut: Option<windows::UI::Composition::CompositionRectangleGeometry>,
    over: Option<ContainerVisual>,
    factory: ID2D1Factory1,
    /// Blurred panes: the island's body or the wheel's disc, then the corner panels.
    panes: Vec<(SpriteVisual, CompositionRoundedRectangleGeometry)>,
    /// What each pane should be this frame, and what it was told last. Only what
    /// differs goes to Windows, when the frame ends.
    wanted: RefCell<[PaneState; PANES]>,
    told: RefCell<[PaneState; PANES]>,
    /// Pane 0 cut to any outline, when a body isn't a rounded rectangle.
    outlined: (CompositionPathGeometry, windows::UI::Composition::CompositionGeometricClip, windows::UI::Composition::CompositionGeometricClip),
    /// The panes further back than pane 0 (Start's modules of tiers 1 and
    /// 2), each blurred more; made the first time each shows.
    deep: RefCell<[Deep; DEEP_PANES]>,
    /// The desktop shows through, blurred.
    pub blur: bool,
    /// What the glass does to it; none: just that.
    through: Cell<Option<nightsky_theme::Pane>>,
}

/// Blurred panes after pane 0 that a window of parts can have, one per tier
/// further back (measured).
pub const DEEP_PANES: usize = 2;

/// A blurred pane further back: the desktop as Windows blurs it, with more
/// Gaussian blur over that, cut to outlines.
#[derive(Default)]
struct Deep {
    made: Option<(SpriteVisual, CompositionPathGeometry)>,
    /// What it should be this frame, and what Windows was told last.
    wanted: DeepState,
    told: DeepState,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct DeepState {
    /// Physical pixels on the sheet; where they overlap there's a hole.
    outlines: Vec<Vec<(f32, f32)>>,
    /// Blur over Windows' own, in pixels.
    extra: f32,
    opacity: f32,
}

/// How a pane is cut, in physical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
enum Cut {
    #[default]
    None,
    Round { x: f32, y: f32, w: f32, h: f32, radius: f32 },
    /// Pane 0 only: outlines through these points; where they overlap there's
    /// a hole, unless they're one shape (a sheet's modules).
    Outlines(Vec<Vec<(f32, f32)>>, bool),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PaneState {
    cut: Cut,
    opacity: f32,
}

impl PaneState {
    /// Whether the cut and the opacity have to be set to get here from `told`.
    /// A pane nobody can see needn't be cut yet: that waits until it shows.
    fn changes(&self, told: &Self) -> (bool, bool) {
        (self.opacity > 0.0 && self.cut != told.cut, self.opacity != told.opacity)
    }
}

impl Glass {
    fn new(hwnd: HWND, swapchain: &IDXGISwapChain1, factory: ID2D1Factory1) -> Result<Self> {
        Self::build(hwnd, Some(swapchain), factory, None)
    }

    /// For a window of parts: no swapchain, a sheet that holds the blurred
    /// panes and the parts, and surfaces made on `d2d`.
    fn for_parts(hwnd: HWND, factory: ID2D1Factory1, d2d: &windows::Win32::Graphics::Direct2D::ID2D1Device) -> Result<Self> {
        Self::build(hwnd, None, factory, Some(d2d))
    }

    fn build(hwnd: HWND, swapchain: Option<&IDXGISwapChain1>, factory: ID2D1Factory1, parts: Option<&windows::Win32::Graphics::Direct2D::ID2D1Device>) -> Result<Self> {
        use windows_numerics::Vector2 as V2;
        let compositor = Compositor::new()?;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: the island's own window, on the thread that owns it.
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, true)? };
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 })?;
        let interop: ICompositorInterop = compositor.cast()?;
        let layer = match parts {
            Some(d2d) => {
                let sheet = compositor.CreateContainerVisual()?;
                // The window's size, as the root has it: a blurred pane cut to
                // an outline takes its parent's size, and a container has none
                // of its own.
                sheet.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 })?;
                root.Children()?.InsertAtTop(&sheet)?;
                // SAFETY: the device outlives every surface made on it (both held here).
                let device = unsafe { interop.CreateGraphicsDevice(d2d)? };
                Some((sheet, device))
            }
            None => None,
        };
        // The sheet's cut, at first reaching far out on every edge; and over
        // it, uncut, what rides the cut's edges.
        let (cut, over) = match &layer {
            Some((sheet, _)) => {
                let shape = compositor.CreateRectangleGeometry()?;
                sheet.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
                let over = compositor.CreateContainerVisual()?;
                over.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 })?;
                root.Children()?.InsertAtTop(&over)?;
                (Some(shape), Some(over))
            }
            None => (None, None),
        };

        let blur = nightsky_win::system::see_through();
        if blur {
            use windows::core::BOOL;
            use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
            // A desktop window has to ask Windows for the blurred backdrop.
            let on = BOOL(1);
            // SAFETY: sets one attribute of our own window from a local value.
            let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&on as *const BOOL).cast(), size_of::<BOOL>() as u32) };
        }
        let children = match &layer {
            Some((sheet, _)) => sheet.Children()?,
            None => root.Children()?,
        };
        if let Some(shape) = &cut {
            uncut(shape);
        }
        let mut panes = Vec::with_capacity(PANES);
        for _ in 0..PANES {
            let pane = compositor.CreateSpriteVisual()?;
            let brush: CompositionBrush = if blur {
                compositor.CreateHostBackdropBrush()?.cast()?
            } else {
                compositor.CreateColorBrushWithColor(windows::UI::Color { A: 0, R: 0, G: 0, B: 0 })?.cast()?
            };
            pane.SetBrush(&brush)?;
            let shape = compositor.CreateRoundedRectangleGeometry()?;
            pane.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
            pane.SetOpacity(0.0)?;
            children.InsertAtTop(&pane)?;
            panes.push((pane, shape));
        }

        let path = compositor.CreatePathGeometry()?;
        let path_clip = compositor.CreateGeometricClipWithGeometry(&path)?;
        let round_clip = panes[0].0.Clip()?.cast()?;
        let outlined = (path, path_clip, round_clip);

        let content = match swapchain {
            Some(swapchain) => {
                // SAFETY: the swapchain outlives the surface (both owned by Gfx).
                let surface = unsafe { interop.CreateCompositionSurfaceForSwapChain(swapchain)? };
                let content = compositor.CreateSpriteVisual()?;
                content.SetBrush(&compositor.CreateSurfaceBrushWithSurface(&surface)?)?;
                content.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 })?;
                children.InsertAtTop(&content)?;
                Some(content)
            }
            None => None,
        };
        target.SetRoot(&root)?;
        Ok(Self { compositor, _target: target, _root: root, _content: content, layer, cut, over, factory, panes, wanted: RefCell::default(), told: RefCell::default(), outlined, deep: RefCell::default(), blur, through: Cell::new(None) })
    }

    /// A new part on the sheet, `w` × `h` pixels, over every part before it.
    #[cfg(test)]
    pub fn sprite(&self, w: u32, h: u32) -> Result<Sprite> {
        self.sprite_in(None, w, h, None)
    }

    /// A new part `w` × `h` pixels in `group` (else on the sheet itself),
    /// just under `below` (one of the same group's), else over everything there.
    pub fn sprite_in(&self, group: Option<&Group>, w: u32, h: u32, below: Option<&Visual>) -> Result<Sprite> {
        use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
        use windows::Graphics::SizeInt32;
        let Some((sheet, device)) = &self.layer else { return Err(windows::core::Error::from(windows::Win32::Foundation::E_UNEXPECTED)) };
        let size = SizeInt32 { Width: w.max(1) as i32, Height: h.max(1) as i32 };
        let surface = device.CreateDrawingSurface2(size, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied)?;
        let visual = self.compositor.CreateSpriteVisual()?;
        let brush = self.compositor.CreateSurfaceBrushWithSurface(&surface)?;
        visual.SetBrush(&brush)?;
        visual.SetSize(windows_numerics::Vector2 { X: w as f32, Y: h as f32 })?;
        let clip = self.compositor.CreateInsetClip()?;
        visual.SetClip(&clip)?;
        let parent = group.map_or_else(|| sheet.clone(), |g| g.inner.clone().unwrap_or_else(|| g.content.clone()));
        put(&parent, &visual.cast()?, below)?;
        Ok(Sprite { visual, surface, brush, clip, sheet: parent, w, h })
    }

    /// A new part over the sheet, uncut by its cut (the power-on's beams), `w`
    /// × `h` pixels, placed in the sheet's pixels as the sheet's own are.
    pub fn over_sprite(&self, w: u32, h: u32) -> Result<Sprite> {
        use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
        use windows::Graphics::SizeInt32;
        let (Some((_, device)), Some(over)) = (&self.layer, &self.over) else { return Err(windows::core::Error::from(windows::Win32::Foundation::E_UNEXPECTED)) };
        let size = SizeInt32 { Width: w.max(1) as i32, Height: h.max(1) as i32 };
        let surface = device.CreateDrawingSurface2(size, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied)?;
        let visual = self.compositor.CreateSpriteVisual()?;
        let brush = self.compositor.CreateSurfaceBrushWithSurface(&surface)?;
        visual.SetBrush(&brush)?;
        visual.SetSize(windows_numerics::Vector2 { X: w as f32, Y: h as f32 })?;
        let clip = self.compositor.CreateInsetClip()?;
        visual.SetClip(&clip)?;
        visual.SetOpacity(0.0)?;
        put(over, &visual.cast()?, None)?;
        Ok(Sprite { visual, surface, brush, clip, sheet: over.clone(), w, h })
    }

    /// Cuts the whole sheet to the rows from `top` to `bottom` (its own
    /// pixels), its blurred panes with it; none: uncut.
    pub fn cut(&self, rows: Option<(f32, f32)>) {
        use windows_numerics::Vector2 as V2;
        let Some(shape) = &self.cut else { return };
        match rows {
            Some((top, bottom)) => {
                const FAR: f32 = 1.0e5;
                let _ = shape.SetOffset(V2 { X: -FAR, Y: top });
                let _ = shape.SetSize(V2 { X: 2.0 * FAR, Y: (bottom - top).max(0.0) });
            }
            None => uncut(shape),
        }
    }

    /// What the sheet is cut to now (its pixels: top, bottom), if it is.
    #[cfg(test)]
    pub fn sheet_cut(&self) -> Option<(f32, f32)> {
        let shape = self.cut.as_ref()?;
        let (o, s) = (shape.Offset().ok()?, shape.Size().ok()?);
        (o.Y > -1.0e4).then_some((o.Y, o.Y + s.Y))
    }

    /// Puts `sprite` again just under `below` (one of its own container's),
    /// else over everything there: a sprite lent again lies where its new
    /// part does.
    pub fn reput(&self, sprite: &Sprite, below: Option<&Visual>) -> Result<()> {
        let visual: Visual = sprite.visual.cast()?;
        sprite.sheet.Children()?.Remove(&visual)?;
        put(&sprite.sheet, &visual, below)
    }

    /// A new group on the sheet (a module of Start's): parts made in it move,
    /// scale, fade and cut with it. Just under `below` (one of the sheet's
    /// own), else over everything on the sheet.
    pub fn group(&self, below: Option<&Visual>, turns: bool) -> Result<Group> {
        let Some((sheet, _)) = &self.layer else { return Err(windows::core::Error::from(windows::Win32::Foundation::E_UNEXPECTED)) };
        let visual = self.compositor.CreateContainerVisual()?;
        // The size of the sheet's window: a layer made for a fade is as big.
        visual.SetRelativeSizeAdjustment(windows_numerics::Vector2 { X: 1.0, Y: 1.0 })?;
        // Cut to a rectangle in the sheet's pixels, which reaches far out on
        // every edge that isn't cut.
        let shape = self.compositor.CreateRectangleGeometry()?;
        visual.SetClip(&self.compositor.CreateGeometricClipWithGeometry(&shape)?)?;
        let content = self.compositor.CreateContainerVisual()?;
        visual.Children()?.InsertAtTop(&content)?;
        let inner = if turns {
            let inner = self.compositor.CreateContainerVisual()?;
            content.Children()?.InsertAtTop(&inner)?;
            Some(inner)
        } else {
            None
        };
        let mut group = Group { visual, content, inner, layer: None, compositor: self.compositor.clone(), shape, sheet: sheet.clone() };
        group.look(0.0, 0.0, (1.0, 1.0), 0.0, 0.0, 1.0, None, None);
        put(sheet, &group.visual.cast()?, below)?;
        Ok(group)
    }

    /// The brush for a pane `extra` pixels more blurred than Windows' own
    /// backdrop (none: just that), or clear without transparency effects.
    fn backdrop(&self, extra: Option<f32>) -> Result<CompositionBrush> {
        if self.blur { backdrop_brush(&self.compositor, extra, self.through.get()) } else { self.compositor.CreateColorBrushWithColor(windows::UI::Color { A: 0, R: 0, G: 0, B: 0 })?.cast() }
    }

    /// A deep pane, over the other panes and under every part, `extra`
    /// pixels more blurred than pane 0.
    fn deep_pane(&self, extra: f32) -> Result<(SpriteVisual, CompositionPathGeometry)> {
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&self.backdrop(Some(extra))?)?;
        visual.SetRelativeSizeAdjustment(windows_numerics::Vector2 { X: 1.0, Y: 1.0 })?;
        let shape = self.compositor.CreatePathGeometry()?;
        visual.SetClip(&self.compositor.CreateGeometricClipWithGeometry(&shape)?)?;
        visual.SetOpacity(0.0)?;
        let last = &self.panes[PANES - 1].0;
        last.Parent()?.Children()?.InsertAbove(&visual, last)?;
        Ok((visual, shape))
    }

    /// What's blurred comes through as `pane` has it from now on.
    pub fn dress(&self, pane: Option<nightsky_theme::Pane>) {
        // Glass that's going is left as it is: it fades out.
        if pane.is_none() || self.through.replace(pane) == pane || !self.blur {
            return;
        }
        let made = (|| -> Result<()> {
            let brush = self.backdrop(None)?;
            self.panes.iter().try_for_each(|(p, _)| p.SetBrush(&brush))?;
            for d in self.deep.borrow().iter() {
                if let Some((p, _)) = &d.made {
                    p.SetBrush(&self.backdrop(Some(d.told.extra))?)?;
                }
            }
            Ok(())
        })();
        if let Err(e) = made {
            crate::log::warn(format!("the glass can't take the theme's colours: {e}"));
        }
    }

    /// Moves the whole sheet (physical pixels in the window): its top left at
    /// (`x`, `y`), scaled by `sx` × `sy` about (`cx`, `cy`) of its own, and faded.
    #[allow(clippy::too_many_arguments)]
    pub fn sheet(&self, x: f32, y: f32, sx: f32, sy: f32, cx: f32, cy: f32, opacity: f32) {
        use windows_numerics::Vector3 as V3;
        if let Some((sheet, _)) = &self.layer {
            let _ = sheet.SetOffset(V3 { X: x, Y: y, Z: 0.0 });
            let _ = sheet.SetCenterPoint(V3 { X: cx, Y: cy, Z: 0.0 });
            let _ = sheet.SetScale(V3 { X: sx, Y: sy, Z: 1.0 });
            let _ = sheet.SetOpacity(opacity.clamp(0.0, 1.0));
        }
        if let Some(over) = &self.over {
            let _ = over.SetOffset(V3 { X: x, Y: y, Z: 0.0 });
        }
    }

    /// How big blurred pane `i` really is in a window `window` pixels across,
    /// its own size added to its share of each parent's (the compositor's rule).
    #[cfg(test)]
    pub fn pane_extent(&self, i: usize, window: (f32, f32)) -> (f32, f32) {
        let of = |size: windows_numerics::Vector2, share: windows_numerics::Vector2, parent: (f32, f32)| (size.X + share.X * parent.0, size.Y + share.Y * parent.1);
        let root = of(self._root.Size().unwrap_or_default(), self._root.RelativeSizeAdjustment().unwrap_or_default(), window);
        let parent = match &self.layer {
            Some((sheet, _)) => of(sheet.Size().unwrap_or_default(), sheet.RelativeSizeAdjustment().unwrap_or_default(), root),
            None => root,
        };
        let pane = &self.panes[i].0;
        of(pane.Size().unwrap_or_default(), pane.RelativeSizeAdjustment().unwrap_or_default(), parent)
    }

    /// Where the sheet is in the window (pixels) and how wide it's scaled: (x, y, sx).
    #[cfg(test)]
    pub fn sheet_placed(&self) -> Option<(f32, f32, f32)> {
        let (sheet, _) = self.layer.as_ref()?;
        let (o, s) = (sheet.Offset().ok()?, sheet.Scale().ok()?);
        Some((o.X, o.Y, s.X))
    }

    /// Passes on what changed in the deep panes this frame: a pane is made
    /// the first time it shows, and cut only while it shows.
    fn flush_deep(&self) {
        for d in self.deep.borrow_mut().iter_mut() {
            if d.wanted == d.told || d.made.is_none() && d.wanted.opacity <= 0.0 {
                continue;
            }
            if d.made.is_none() {
                match self.deep_pane(d.wanted.extra) {
                    Ok(made) => d.made = Some(made),
                    Err(e) => {
                        crate::log::warn(format!("a blurred pane: {e}"));
                        // Not tried again until it's asked for something else.
                        d.told = d.wanted.clone();
                        continue;
                    }
                }
                d.told = DeepState { extra: d.wanted.extra, ..DeepState::default() };
            }
            let Some((pane, shape)) = &d.made else { continue };
            if d.wanted.extra != d.told.extra {
                if let Ok(brush) = self.backdrop(Some(d.wanted.extra)) {
                    let _ = pane.SetBrush(&brush);
                }
            }
            if d.wanted.opacity > 0.0 && d.wanted.outlines != d.told.outlines {
                if let Some(path) = path_through(&self.factory, &d.wanted.outlines, true) {
                    let _ = shape.SetPath(&path);
                }
            }
            if d.wanted.opacity != d.told.opacity {
                let _ = pane.SetOpacity(d.wanted.opacity);
            }
            // A pane not shown keeps the cut it was last given.
            let outlines = if d.wanted.opacity > 0.0 { d.wanted.outlines.clone() } else { std::mem::take(&mut d.told.outlines) };
            d.told = DeepState { outlines, ..d.wanted.clone() };
        }
    }

    /// Passes on what changed this frame.
    fn flush(&self) {
        use windows_numerics::{Vector2 as V2, Vector3 as V3};
        self.flush_deep();
        let (wanted, mut told) = (self.wanted.borrow(), self.told.borrow_mut());
        for (i, ((pane, shape), (wanted, told))) in self.panes.iter().zip(wanted.iter().zip(told.iter_mut())).enumerate() {
            let (cut, fade) = wanted.changes(told);
            if cut {
                match &wanted.cut {
                    Cut::None => {}
                    Cut::Round { x, y, w, h, radius } => {
                        if i == 0 {
                            let _ = pane.SetClip(&self.outlined.2);
                            let _ = pane.SetRelativeSizeAdjustment(V2 { X: 0.0, Y: 0.0 });
                        }
                        let _ = pane.SetOffset(V3 { X: *x, Y: *y, Z: 0.0 });
                        let _ = pane.SetSize(V2 { X: *w, Y: *h });
                        let _ = shape.SetSize(V2 { X: *w, Y: *h });
                        let _ = shape.SetCornerRadius(V2 { X: *radius, Y: *radius });
                    }
                    Cut::Outlines(outlines, union) => {
                        if let Some(path) = path_through(&self.factory, outlines, *union) {
                            let _ = self.outlined.0.SetPath(&path);
                            let _ = pane.SetClip(&self.outlined.1);
                            let _ = pane.SetOffset(V3 { X: 0.0, Y: 0.0, Z: 0.0 });
                            let _ = pane.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 });
                        }
                    }
                }
                told.cut = wanted.cut.clone();
            }
            if fade {
                let _ = pane.SetOpacity(wanted.opacity);
                told.opacity = wanted.opacity;
            }
        }
    }

    /// Moves the first blurred pane (physical pixels).
    pub fn place(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, opacity: f32) {
        self.pane(0, x, y, w, h, radius, opacity);
    }

    /// Cuts pane 0 to the outline through `points` (physical pixels).
    pub fn shape(&self, points: &[(f32, f32)], opacity: f32) {
        self.shapes(std::slice::from_ref(&points.to_vec()), opacity);
    }

    /// Cuts pane 0 to several outlines; where they overlap there's a hole.
    pub fn shapes(&self, outlines: &[Vec<(f32, f32)>], opacity: f32) {
        self.wanted.borrow_mut()[0] = PaneState { cut: Cut::Outlines(outlines.to_vec(), false), opacity: opacity.clamp(0.0, 1.0) };
    }

    /// Fades pane 0 without touching its shape.
    pub fn fade(&self, opacity: f32) {
        self.wanted.borrow_mut()[0].opacity = opacity.clamp(0.0, 1.0);
    }

    /// Moves blurred pane `i` (physical pixels).
    #[allow(clippy::too_many_arguments)]
    pub fn pane(&self, i: usize, x: f32, y: f32, w: f32, h: f32, radius: f32, opacity: f32) {
        if let Some(state) = self.wanted.borrow_mut().get_mut(i) {
            *state = PaneState { cut: Cut::Round { x, y, w, h, radius }, opacity: opacity.clamp(0.0, 1.0) };
        }
    }

    /// Cuts the pane of depth `tier` to `outlines` (physical pixels): 0 is
    /// pane 0, the desktop as Windows blurs it; 1 and up are the deep panes,
    /// with `extra` pixels more Gaussian blur over that. Only what differs
    /// from the last frame goes to Windows.
    pub fn tier(&self, tier: usize, extra: f32, outlines: &[Vec<(f32, f32)>], opacity: f32) {
        if tier == 0 {
            // Modules never punch holes in each other's glass.
            self.wanted.borrow_mut()[0] = PaneState { cut: Cut::Outlines(outlines.to_vec(), true), opacity: opacity.clamp(0.0, 1.0) };
            return;
        }
        if let Some(d) = self.deep.borrow_mut().get_mut(tier - 1) {
            d.wanted = DeepState { outlines: outlines.to_vec(), extra, opacity: opacity.clamp(0.0, 1.0) };
        }
    }

    /// Hides every blurred pane.
    pub fn clear(&self) {
        for state in self.wanted.borrow_mut().iter_mut() {
            state.opacity = 0.0;
        }
        for d in self.deep.borrow_mut().iter_mut() {
            d.wanted.opacity = 0.0;
        }
    }
}

/// Puts `visual` in `parent` just under `below`, else over all the rest.
/// A sheet's cut reaching far out on every edge: nothing cut.
fn uncut(shape: &windows::UI::Composition::CompositionRectangleGeometry) {
    use windows_numerics::Vector2 as V2;
    const FAR: f32 = 1.0e5;
    let _ = shape.SetOffset(V2 { X: -FAR, Y: -FAR });
    let _ = shape.SetSize(V2 { X: 2.0 * FAR, Y: 2.0 * FAR });
}

fn put(parent: &ContainerVisual, visual: &Visual, below: Option<&Visual>) -> Result<()> {
    let children = parent.Children()?;
    match below {
        Some(below) => children.InsertBelow(visual, below),
        None => children.InsertAtTop(visual),
    }
}

/// What's behind the window as Windows blurs it (the brush pane 0 has), with
/// `extra` pixels more Gaussian blur over it when given, through
/// the theme's glass.
pub fn backdrop_brush(c: &Compositor, extra: Option<f32>, pane: Option<nightsky_theme::Pane>) -> Result<CompositionBrush> {
    use windows::Graphics::Effects::IGraphicsEffect;
    use windows::UI::Composition::CompositionEffectSourceParameter;
    use windows::Win32::Graphics::Direct2D::{CLSID_D2D1ColorMatrix, CLSID_D2D1GammaTransfer, CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED, Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BORDER_MODE_HARD}};
    let host = c.CreateHostBackdropBrush()?;
    let extra = extra.filter(|s| *s > 0.0);
    if extra.is_none() && pane.is_none() {
        return host.cast();
    }
    let mut source: windows::Graphics::Effects::IGraphicsEffectSource = CompositionEffectSourceParameter::Create(&HSTRING::from("backdrop"))?.cast()?;
    let mut last: Option<IGraphicsEffect> = None;
    let mut then = |id, props| -> Result<()> {
        let effect: IGraphicsEffect = Effect { id, props, source: source.clone() }.into();
        source = effect.cast()?;
        last = Some(effect);
        Ok(())
    };
    if let Some(sigma) = extra {
        then(CLSID_D2D1GaussianBlur, vec![Prop::Number(sigma), Prop::Word(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32), Prop::Word(D2D1_BORDER_MODE_HARD.0 as u32)])?;
    }
    if let Some(p) = pane {
        // Away from grey by `colour`: more of the channel, less of the brightness.
        let (r, g, b) = (0.2126 * (1.0 - p.colour), 0.7152 * (1.0 - p.colour), 0.0722 * (1.0 - p.colour));
        let k = p.colour;
        #[rustfmt::skip]
        let matrix = vec![r + k, r, r, 0.0, g, g + k, g, 0.0, b, b, b + k, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
        then(CLSID_D2D1ColorMatrix, vec![Prop::Numbers(matrix), Prop::Word(D2D1_ALPHA_MODE_PREMULTIPLIED.0 as u32), Prop::Flag(true)])?;
        let mut all: Vec<Prop> = (0..3).flat_map(|i| [Prop::Number(p.amount[i]), Prop::Number(p.bend), Prop::Number(p.floor[i]), Prop::Flag(false)]).collect();
        all.extend([Prop::Number(1.0), Prop::Number(1.0), Prop::Number(0.0), Prop::Flag(true), Prop::Flag(true)]);
        then(CLSID_D2D1GammaTransfer, all)?;
    }
    let brush = c.CreateEffectFactory(&last.expect("one of the two"))?.CreateBrush()?;
    brush.SetSourceParameter(&HSTRING::from("backdrop"), &host)?;
    brush.cast()
}

/// One of an effect's settings, in Direct2D's own order.
enum Prop {
    Number(f32),
    Numbers(Vec<f32>),
    Word(u32),
    Flag(bool),
}

/// One of Direct2D's effects as Windows' compositor takes it, over `source`.
#[windows::core::implement(windows::Graphics::Effects::IGraphicsEffect, windows::Graphics::Effects::IGraphicsEffectSource, windows::Win32::System::WinRT::Graphics::Direct2D::IGraphicsEffectD2D1Interop)]
struct Effect {
    id: windows::core::GUID,
    props: Vec<Prop>,
    source: windows::Graphics::Effects::IGraphicsEffectSource,
}

impl windows::Graphics::Effects::IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }
    fn SetName(&self, _name: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl windows::Graphics::Effects::IGraphicsEffectSource_Impl for Effect_Impl {}

impl windows::Win32::System::WinRT::Graphics::Direct2D::IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<windows::core::GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(&self, _name: &windows::core::PCWSTR, _index: *mut u32, _mapping: *mut windows::Win32::System::WinRT::Graphics::Direct2D::GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        Err(windows::Win32::Foundation::E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.props.len() as u32)
    }
    fn GetProperty(&self, index: u32) -> Result<windows::Foundation::IPropertyValue> {
        use windows::Foundation::PropertyValue;
        match self.props.get(index as usize) {
            Some(Prop::Number(v)) => PropertyValue::CreateSingle(*v)?.cast(),
            Some(Prop::Numbers(v)) => PropertyValue::CreateSingleArray(v)?.cast(),
            Some(Prop::Word(v)) => PropertyValue::CreateUInt32(*v)?.cast(),
            Some(Prop::Flag(v)) => PropertyValue::CreateBoolean(*v)?.cast(),
            None => Err(windows::Win32::Foundation::E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, index: u32) -> Result<windows::Graphics::Effects::IGraphicsEffectSource> {
        if index == 0 { Ok(self.source.clone()) } else { Err(windows::Win32::Foundation::E_INVALIDARG.into()) }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/// A group of parts on a window of parts (a module of Start's): what's in it
/// moves, scales, fades and is cut with it. Taken off the sheet when dropped.
pub struct Group {
    visual: ContainerVisual,
    /// What its parts are made in: in the group itself at rest, and in `layer`
    /// while it fades.
    content: ContainerVisual,
    /// Inside that, for a module that leans, what its parts are made in:
    /// turned in perspective under the group's own place, scale and cut.
    /// None for one that doesn't: its parts go in `content`, one visual fewer.
    inner: Option<ContainerVisual>,
    /// While it fades, its content is laid together in this first and then
    /// faded as one picture, so no part of it shows through another (a
    /// face's rows through its glass). At rest, out of the way: a layer
    /// costs a surface of its own.
    layer: Option<windows::UI::Composition::LayerVisual>,
    compositor: Compositor,
    /// What it's cut to, in the sheet's pixels.
    shape: windows::UI::Composition::CompositionRectangleGeometry,
    sheet: ContainerVisual,
}

impl Group {
    /// How it stands (physical pixels on the sheet): moved by (`x`, `y`),
    /// scaled by `scale` (across, upright) about (`cx`, `cy`), faded, and cut
    /// to `cut` (left, top, right, bottom) when given.
    /// `turn` is its lean (a 4 × 4 matrix in the sheet's pixels, rows), if it leans.
    #[allow(clippy::too_many_arguments)]
    pub fn look(&mut self, x: f32, y: f32, scale: (f32, f32), cx: f32, cy: f32, opacity: f32, cut: Option<(f32, f32, f32, f32)>, turn: Option<[[f32; 4]; 4]>) {
        use windows_numerics::{Vector2 as V2, Vector3 as V3};
        self.layered(opacity < 1.0);
        if let Some(inner) = &self.inner {
            let t = turn.unwrap_or(Mat::identity().0);
            let _ = inner.SetTransformMatrix(windows_numerics::Matrix4x4 {
                M11: t[0][0], M12: t[0][1], M13: t[0][2], M14: t[0][3],
                M21: t[1][0], M22: t[1][1], M23: t[1][2], M24: t[1][3],
                M31: t[2][0], M32: t[2][1], M33: t[2][2], M34: t[2][3],
                M41: t[3][0], M42: t[3][1], M43: t[3][2], M44: t[3][3],
            });
        }
        const FAR: f32 = 1.0e5;
        let _ = self.visual.SetOffset(V3 { X: x, Y: y, Z: 0.0 });
        let _ = self.visual.SetCenterPoint(V3 { X: cx, Y: cy, Z: 0.0 });
        let _ = self.visual.SetScale(V3 { X: scale.0, Y: scale.1, Z: 1.0 });
        let _ = self.visual.SetOpacity(opacity.clamp(0.0, 1.0));
        let (l, t, r, b) = cut.unwrap_or((-FAR, -FAR, FAR, FAR));
        let _ = self.shape.SetOffset(V2 { X: l, Y: t });
        let _ = self.shape.SetSize(V2 { X: (r - l).max(0.0), Y: (b - t).max(0.0) });
    }

    /// Its visual, to place parts and other groups by.
    pub fn handle(&self) -> Option<Visual> {
        self.visual.cast().ok()
    }

    /// Its content laid together in a layer of its own (`on`, while it
    /// fades), or straight in the group again. A layer reaches this far past
    /// the window's edges, so a shadow over the margin isn't cut.
    fn layered(&mut self, on: bool) {
        use windows_numerics::{Vector2 as V2, Vector3 as V3};
        const OVER: f32 = 256.0;
        if on == self.layer.is_some() {
            return;
        }
        let moved = (|| -> Result<()> {
            if on {
                let layer = self.compositor.CreateLayerVisual()?;
                layer.SetOffset(V3 { X: -OVER, Y: -OVER, Z: 0.0 })?;
                layer.SetSize(V2 { X: 2.0 * OVER, Y: 2.0 * OVER })?;
                layer.SetRelativeSizeAdjustment(V2 { X: 1.0, Y: 1.0 })?;
                self.visual.Children()?.Remove(&self.content)?;
                self.content.SetOffset(V3 { X: OVER, Y: OVER, Z: 0.0 })?;
                layer.Children()?.InsertAtTop(&self.content)?;
                self.visual.Children()?.InsertAtTop(&layer)?;
                self.layer = Some(layer);
            } else if let Some(layer) = self.layer.take() {
                layer.Children()?.Remove(&self.content)?;
                self.visual.Children()?.Remove(&layer)?;
                self.content.SetOffset(V3 { X: 0.0, Y: 0.0, Z: 0.0 })?;
                self.visual.Children()?.InsertAtTop(&self.content)?;
            }
            Ok(())
        })();
        if let Err(e) = moved {
            crate::log::warn(format!("a module's layer: {e}"));
        }
    }

    /// It's laid together in a layer of its own now (a fade).
    #[cfg(test)]
    pub fn is_layered(&self) -> bool {
        self.layer.is_some()
    }

    /// How the compositor has it: (offset x, y, scale x, y, opacity).
    #[cfg(test)]
    pub fn placed(&self) -> (f32, f32, f32, f32, f32) {
        let (o, s) = (self.visual.Offset().unwrap_or_default(), self.visual.Scale().unwrap_or_default());
        (o.X, o.Y, s.X, s.Y, self.visual.Opacity().unwrap_or_default())
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if let Ok(children) = self.sheet.Children() {
            let _ = children.Remove(&self.visual);
        }
    }
}

/// One part of a window of parts: a picture of its own that Windows' compositor
/// moves, scales, fades and cuts each frame, drawn again only when what it
/// shows changes. Taken off the sheet when it's dropped.
pub struct Sprite {
    visual: SpriteVisual,
    surface: windows::UI::Composition::CompositionDrawingSurface,
    /// What paints its picture into it: a scroll moves the picture on it.
    brush: windows::UI::Composition::CompositionSurfaceBrush,
    clip: windows::UI::Composition::InsetClip,
    sheet: ContainerVisual,
    pub w: u32,
    pub h: u32,
}

impl Sprite {
    /// Where it is on the sheet and how it looks (physical pixels): its top
    /// left at (`x`, `y`), scaled by `scale` (across, upright) about (`cx`,
    /// `cy`) of its own, faded, and cut in by `clip` (left, top, right,
    /// bottom) from its own edges.
    #[allow(clippy::too_many_arguments)]
    pub fn look(&self, x: f32, y: f32, scale: (f32, f32), cx: f32, cy: f32, opacity: f32, clip: (f32, f32, f32, f32)) {
        use windows_numerics::Vector3 as V3;
        let _ = self.visual.SetOffset(V3 { X: x, Y: y, Z: 0.0 });
        let _ = self.visual.SetCenterPoint(V3 { X: cx, Y: cy, Z: 0.0 });
        let _ = self.visual.SetScale(V3 { X: scale.0, Y: scale.1, Z: 1.0 });
        let _ = self.visual.SetOpacity(opacity.clamp(0.0, 1.0));
        let _ = self.clip.SetLeftInset(clip.0);
        let _ = self.clip.SetTopInset(clip.1);
        let _ = self.clip.SetRightInset(clip.2);
        let _ = self.clip.SetBottomInset(clip.3);
    }

    /// Turned `degrees` clockwise about (`cx`, `cy`) of its own (pixels), on
    /// its transform matrix, after its scale. A loop turning it
    /// (`"RotationAngleInDegrees"`) turns it further.
    pub fn turn(&self, degrees: f32, cx: f32, cy: f32) {
        let m = Mat::translation(-cx, -cy, 0.0).then(Mat::rotation_z(degrees)).then(Mat::translation(cx, cy, 0.0)).0;
        let _ = self.visual.SetTransformMatrix(windows_numerics::Matrix4x4 {
            M11: m[0][0],
            M12: m[0][1],
            M13: m[0][2],
            M14: m[0][3],
            M21: m[1][0],
            M22: m[1][1],
            M23: m[1][2],
            M24: m[1][3],
            M31: m[2][0],
            M32: m[2][1],
            M33: m[2][2],
            M34: m[2][3],
            M41: m[3][0],
            M42: m[3][1],
            M43: m[3][2],
            M44: m[3][3],
        });
    }

    /// Its visual, to place other parts by.
    pub fn handle(&self) -> Option<Visual> {
        self.visual.cast().ok()
    }

    /// Runs a loop in the compositor on one channel, which no look ever
    /// sets, so a look never ends it: `"TransformMatrix._11"`, its width's
    /// scale from its left edge, `"Offset.X"`, its picture's place across
    /// inside it in pixels, on its brush, so it scrolls under its own place
    /// and clip, which stay, or `"RotationAngleInDegrees"`, a turn about its
    /// centre point (its middle, as a look sets it). From `from` to `to` over `period` seconds and
    /// round again, forever, starting `phase` (0 to 1) of the way. A period
    /// of 0 holds it still there. With `steps`, in that many held steps a
    /// period (its phase taken to the step it's in), else smoothly.
    #[allow(clippy::too_many_arguments)]
    pub fn run_loop(&self, channel: &str, from: f32, to: f32, period: f32, phase: f32, steps: u16) {
        let value = |f: f32| from + (to - from) * f;
        let p = phase.rem_euclid(1.0);
        let p = if steps > 0 { (p * f32::from(steps)).floor() / f32::from(steps) } else { p };
        let scroll = channel == "Offset.X";
        let still = |s: &Self| {
            if scroll {
                let _ = s.brush.StopAnimation(&HSTRING::from(channel));
                let _ = s.brush.SetOffset(Vector2 { X: value(p), Y: 0.0 });
                return;
            }
            let _ = s.visual.StopAnimation(&HSTRING::from(channel));
            if channel == "RotationAngleInDegrees" {
                let _ = s.visual.SetRotationAngleInDegrees(value(p));
                return;
            }
            let mut m = s.visual.TransformMatrix().unwrap_or(windows_numerics::Matrix4x4::translation(0.0, 0.0, 0.0));
            m.M11 = value(p);
            let _ = s.visual.SetTransformMatrix(m);
        };
        if period <= 0.0 {
            return still(self);
        }
        let run = || -> Result<()> {
            let c = self.visual.Compositor()?;
            let linear: windows::UI::Composition::CompositionEasingFunction = c.CreateLinearEasingFunction()?.cast()?;
            // Held steps: each stretch of the sawtooth in as many steps as its share of the period.
            let ease = |share: f32| -> Result<windows::UI::Composition::CompositionEasingFunction> {
                if steps == 0 {
                    return Ok(linear.clone());
                }
                c.CreateStepEasingFunctionWithStepCount(((share * f32::from(steps)).round() as i32).max(1))?.cast()
            };
            let a = c.CreateScalarKeyFrameAnimation()?;
            // A sawtooth begun part of the way: on to its end, back to its start, on to where it began.
            a.InsertKeyFrameWithEasingFunction(0.0, value(p), &linear)?;
            if p > 0.0 {
                a.InsertKeyFrameWithEasingFunction(1.0 - p, to, &ease(1.0 - p)?)?;
                a.InsertKeyFrameWithEasingFunction((1.0 - p + 1.0e-4).min(1.0), from, &linear)?;
                a.InsertKeyFrameWithEasingFunction(1.0, value(p), &ease(p)?)?;
            } else {
                a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(1.0)?)?;
            }
            a.SetDuration(windows::Foundation::TimeSpan { Duration: (f64::from(period) * 1.0e7) as i64 })?;
            a.SetIterationBehavior(windows::UI::Composition::AnimationIterationBehavior::Forever)?;
            if scroll { self.brush.StartAnimation(&HSTRING::from(channel), &a) } else { self.visual.StartAnimation(&HSTRING::from(channel), &a) }
        };
        if let Err(e) = run() {
            crate::log::warn(format!("a loop on a part of Start: {e}"));
            still(self);
        }
    }

    /// Where the compositor has it on the sheet and how big, in pixels: ((x, y), (w, h)).
    #[cfg(test)]
    pub fn placed(&self) -> ((f32, f32), (f32, f32)) {
        let (o, s) = (self.visual.Offset().unwrap_or_default(), self.visual.Size().unwrap_or_default());
        ((o.X, o.Y), (s.X, s.Y))
    }

    /// A new size in pixels; what it showed has to be drawn again.
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        if (w, h) == (self.w, self.h) {
            return Ok(());
        }
        let size = windows::Graphics::SizeInt32 { Width: w.max(1) as i32, Height: h.max(1) as i32 };
        self.surface.Resize(size)?;
        self.visual.SetSize(windows_numerics::Vector2 { X: w as f32, Y: h as f32 })?;
        (self.w, self.h) = (w, h);
        Ok(())
    }
}

/// What Start's live compositor tests reach past the sprite layer for:
/// animations of its own, groups and 3D transforms.
#[cfg(test)]
impl Glass {
    pub fn compositor(&self) -> &Compositor {
        &self.compositor
    }

    /// The sheet a window of parts holds its parts on.
    pub fn sheet_visual(&self) -> Option<&ContainerVisual> {
        self.layer.as_ref().map(|(sheet, _)| sheet)
    }

    /// The visuals directly in `container` (a sheet or a group), bottom to
    /// top, as the compositor has them.
    pub fn children(container: &Visual) -> Vec<Visual> {
        let Ok(c) = container.cast::<ContainerVisual>() else { return Vec::new() };
        let Ok(kids) = c.Children() else { return Vec::new() };
        let mut out = Vec::new();
        if let Ok(it) = kids.First() {
            while it.HasCurrent().unwrap_or(false) {
                if let Ok(v) = it.Current() {
                    out.push(v);
                }
                if !it.MoveNext().unwrap_or(false) {
                    break;
                }
            }
        }
        out
    }

    /// Outlines as the compositor's path, as pane 0 is cut (physical pixels).
    pub fn outline_path(&self, outlines: &[Vec<(f32, f32)>]) -> Option<CompositionPath> {
        path_through(&self.factory, outlines, false)
    }

    /// What the pane of depth `tier` was last told: its outlines (pixels),
    /// extra blur and opacity; none for a deep pane not made yet.
    pub fn told(&self, tier: usize) -> Option<(Vec<Vec<(f32, f32)>>, f32, f32)> {
        if tier == 0 {
            let told = self.told.borrow();
            let Cut::Outlines(outlines, _) = &told[0].cut else { return Some((Vec::new(), 0.0, told[0].opacity)) };
            return Some((outlines.clone(), 0.0, told[0].opacity));
        }
        let deep = self.deep.borrow();
        let d = deep.get(tier - 1)?;
        d.made.as_ref().map(|_| (d.told.outlines.clone(), d.told.extra, d.told.opacity))
    }
}

#[cfg(test)]
impl Sprite {
    pub fn visual(&self) -> &SpriteVisual {
        &self.visual
    }
}

#[cfg(test)]
impl Gfx {
    /// A captured frame's pixels, for a capture made on this renderer's
    /// device: (width, height, BGRA rows).
    pub fn read_surface(&self, surface: &IDXGISurface) -> Option<(u32, u32, Vec<u8>)> {
        self.read(&self.bitmap_from_surface(surface)?)
    }
}

impl Drop for Sprite {
    fn drop(&mut self) {
        if let Ok(children) = self.sheet.Children() {
            let _ = children.Remove(&self.visual);
        }
    }
}

/// A device on the graphics card, kept warm between uses of a window of parts:
/// it's slow to make (50 to 150 ms), and the window's parts are made on it.
pub struct Card(Rc<Shared>);

#[cfg(test)]
impl Card {
    /// How many still hold this renderer, once this one's let go too; and
    /// its device, to ask the driver.
    pub fn holders(&self) -> (impl Fn() -> usize + use<>, &ID3D11Device) {
        let weak = Rc::downgrade(&self.0);
        (move || weak.strong_count(), &self.0.device)
    }
}

impl Card {
    /// Has the driver give back what it's holding on to for later.
    pub fn trim(&self) {
        // SAFETY: plain calls on our own device, between frames.
        unsafe {
            if let Ok(context) = self.0.device.GetImmediateContext() {
                context.ClearState();
                context.Flush();
            }
            if let Ok(dxgi) = self.0.device.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
    }
}

/// The graphics card on its way. Making its device takes 50 to 150 ms, so it's
/// made on a thread of its own while the shared renderer draws, and taken up on
/// this thread once it's there.
pub struct CardDue(std::sync::mpsc::Receiver<std::result::Result<Made, windows::core::HRESULT>>);

/// A device made on the card's own thread.
pub struct Made(ID3D11Device);

// SAFETY: Direct3D 11 devices are free-threaded: one made on a thread may be
// used, and let go, on another.
unsafe impl Send for Made {}

impl CardDue {
    pub fn start() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        // A thread that couldn't start drops its sender, which says so.
        let _ = std::thread::Builder::new().name("nightsky-card".into()).spawn(move || {
            let _ = tx.send(d3d_device(D3D_DRIVER_TYPE_HARDWARE).map(Made).map_err(|e| e.code()));
        });
        Self(rx)
    }

    /// The card once its device is made; none while it isn't yet.
    pub fn take(&self) -> Option<Result<Card>> {
        use std::sync::mpsc::TryRecvError;
        match self.0.try_recv() {
            Ok(made) => Some(Self::card(made)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(windows::Win32::Foundation::E_FAIL.into())),
        }
    }

    /// Waits for it.
    #[cfg(test)]
    pub fn wait(&self) -> Result<Card> {
        self.0.recv().map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL)).and_then(Self::card)
    }

    fn card(made: std::result::Result<Made, windows::core::HRESULT>) -> Result<Card> {
        Ok(Card(Rc::new(Shared::on(made?.0)?)))
    }
}

impl Gfx {
    /// Drawing for a window of parts (`hwnd`), whose parts the compositor
    /// moves: on `card` when it's given, else on the renderer the thread
    /// shares. There is no frame to begin or end; parts are drawn into
    /// pictures and painted onto their sprites, and `commit` hands over what
    /// changed.
    pub fn for_parts(hwnd: HWND, width: u32, height: u32, scale: f32, card: Option<&Card>) -> Result<Self> {
        let shared = match card {
            Some(card) => card.0.clone(),
            None => Shared::get()?,
        };
        let glass = Glass::for_parts(hwnd, shared.factory.clone(), &shared.d2d)?;
        Self::with_device(shared, None, Some(glass), width, height, scale)
    }

    /// Whether this draws on `card`.
    pub fn on_card(&self, card: &Card) -> bool {
        Rc::ptr_eq(&self.shared, &card.0)
    }

    /// Draws a picture over `dest`, faded to `alpha`, through the transform as it is.
    pub fn picture(&self, bitmap: &ID2D1Bitmap1, dest: D2D_RECT_F, alpha: f32) {
        use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;
        if alpha <= 0.003 {
            return;
        }
        // SAFETY: drawing between begin and end.
        unsafe { self.dc.DrawBitmap(bitmap, Some(&dest), alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
    }

    /// Paints `picture` (made by `offscreen` at this scale) onto `sprite`, in
    /// place of what it showed.
    pub fn paint(&self, sprite: &Sprite, picture: &ID2D1Bitmap1) -> Result<()> {
        self.paint_into(&sprite.surface, sprite.w, sprite.h, picture)
    }

    /// As [`Gfx::paint`], or once the open batch has ended ([`Gfx::batch`]).
    pub fn paint_soon(&self, sprite: &Sprite, picture: &ID2D1Bitmap1) -> Result<()> {
        if let Some(batch) = self.batch.borrow_mut().as_mut() {
            batch.paints.push((sprite.surface.clone(), sprite.w, sprite.h, picture.clone()));
            return Ok(());
        }
        self.paint(sprite, picture)
    }

    /// Paints `picture` onto a sprite's `surface`, `w` × `h` pixels.
    fn paint_into(&self, surface: &windows::UI::Composition::CompositionDrawingSurface, w: u32, h: u32, picture: &ID2D1Bitmap1) -> Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR;
        use windows::Win32::System::WinRT::Composition::ICompositionDrawingSurfaceInterop;
        let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
        let mut offset = POINT::default();
        // SAFETY: the surface hands out a context already drawing at `offset`,
        // in pixels, until EndDraw; only our area of it is touched.
        unsafe {
            let dc: ID2D1DeviceContext = interop.BeginDraw(None, &mut offset)?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTransform(&Matrix3x2::identity());
            let (x, y) = (offset.x as f32, offset.y as f32);
            let area = D2D_RECT_F { left: x, top: y, right: x + w as f32, bottom: y + h as f32 };
            dc.PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            dc.Clear(Some(&color(0, 0.0)));
            let size = picture.GetPixelSize();
            let shown = D2D_RECT_F { left: x, top: y, right: x + size.width.min(w) as f32, bottom: y + size.height.min(h) as f32 };
            let source = D2D_RECT_F { left: 0.0, top: 0.0, right: (shown.right - x) / self.scale, bottom: (shown.bottom - y) / self.scale };
            dc.DrawBitmap(picture, Some(&shown), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, Some(&source), None);
            dc.PopAxisAlignedClip();
            interop.EndDraw()
        }
    }

    /// A picture's pixels, read back: (width, height, BGRA rows).
    #[cfg(test)]
    pub fn read(&self, picture: &ID2D1Bitmap1) -> Option<(u32, u32, Vec<u8>)> {
        use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_MAP_OPTIONS_READ};
        // SAFETY: a CPU copy of our own picture, mapped and read row by row, then unmapped.
        unsafe {
            let size = picture.GetPixelSize();
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let copy = self.dc.CreateBitmap(size, None, 0, &props).ok()?;
            copy.CopyFromBitmap(None, picture, None).ok()?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ).ok()?;
            let mut out = Vec::with_capacity((size.width * size.height * 4) as usize);
            for row in 0..size.height {
                out.extend_from_slice(std::slice::from_raw_parts(map.bits.add((row * map.pitch) as usize), (size.width * 4) as usize));
            }
            copy.Unmap().ok()?;
            Some((size.width, size.height, out))
        }
    }

    /// Hands what changed in the blurred panes to Windows (a window of parts
    /// has no frame to end).
    pub fn commit(&self) {
        if let Some(glass) = &self.glass {
            glass.flush();
        }
    }
}

/// A Direct2D outline as Windows' compositor takes it.
#[windows::core::implement(windows::Graphics::IGeometrySource2D, windows::Win32::System::WinRT::Graphics::Direct2D::IGeometrySource2DInterop)]
struct Outline(windows::Win32::Graphics::Direct2D::ID2D1Geometry);

impl windows::Graphics::IGeometrySource2D_Impl for Outline_Impl {}

impl windows::Win32::System::WinRT::Graphics::Direct2D::IGeometrySource2DInterop_Impl for Outline_Impl {
    fn GetGeometry(&self) -> Result<windows::Win32::Graphics::Direct2D::ID2D1Geometry> {
        Ok(self.0.clone())
    }
    fn TryGetGeometryUsingFactory(&self, _factory: windows::core::Ref<'_, windows::Win32::Graphics::Direct2D::ID2D1Factory>) -> Result<windows::Win32::Graphics::Direct2D::ID2D1Geometry> {
        Ok(self.0.clone())
    }
}

/// A path of closed outlines, filled the even-odd way, or as one shape
/// where they overlap (`union`, for outlines that all run the same way round).
unsafe fn figures(factory: &ID2D1Factory1, outlines: &[Vec<(f32, f32)>], union: bool) -> Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1> {
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
    // SAFETY: (for the caller) plain resource creation; the sink is closed here.
    unsafe {
        let path = factory.CreatePathGeometry().ok()?;
        let sink = path.Open().ok()?;
        if union {
            sink.SetFillMode(windows::Win32::Graphics::Direct2D::Common::D2D1_FILL_MODE_WINDING);
        }
        for points in outlines {
            let Some((first, rest)) = points.split_first() else { continue };
            let rest: Vec<Vector2> = rest.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
            sink.BeginFigure(Vector2 { X: first.0, Y: first.1 }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
        sink.Close().ok()?;
        Some(path)
    }
}

fn path_through(factory: &ID2D1Factory1, outlines: &[Vec<(f32, f32)>], union: bool) -> Option<CompositionPath> {
    // SAFETY: plain resource creation on this thread.
    let path = unsafe { figures(factory, outlines, union)? };
    let source: windows::Graphics::IGeometrySource2D = Outline(path.cast().ok()?).into();
    CompositionPath::Create(&source).ok()
}

/// The newest frame Windows' compositor has finished, for the whole desktop.
pub fn composed() -> u64 {
    use windows::Win32::Graphics::DirectComposition::{COMPOSITION_FRAME_ID_COMPLETED, DCompositionGetFrameId};
    // SAFETY: no arguments but the kind of id.
    unsafe { DCompositionGetFrameId(COMPOSITION_FRAME_ID_COMPLETED) }.unwrap_or(0)
}

/// When (seconds on the performance counter) the compositor composed the
/// first frame it finished after frame `since` aimed at `not_before` or
/// later, if it has finished one: a frame already on its way when `since`
/// was read, aimed earlier, doesn't hold what was committed since.
pub fn composed_after(since: u64, not_before: f64) -> Option<f64> {
    use windows::Win32::Graphics::DirectComposition::{COMPOSITION_FRAME_STATS, DCompositionGetStatistics};
    let now = composed();
    first_aimed((since + 1..=now).filter_map(|id| {
        let mut stats = COMPOSITION_FRAME_STATS::default();
        // SAFETY: fills a local; no display targets asked for.
        unsafe { DCompositionGetStatistics(id, &mut stats, 0, None, None) }.ok()?;
        Some(stats.targetTime as f64 / ticks_per_second())
    }), not_before)
}

/// The first of `frames` (each the time it was aimed at) aimed at
/// `not_before` or later.
fn first_aimed(frames: impl IntoIterator<Item = f64>, not_before: f64) -> Option<f64> {
    frames.into_iter().find(|&t| t >= not_before)
}

/// Now, in seconds on the performance counter: the clock the compositor times frames by.
pub fn counter_now() -> f64 {
    let mut t = 0i64;
    // SAFETY: fills a local.
    let _ = unsafe { windows::Win32::System::Performance::QueryPerformanceCounter(&mut t) };
    t as f64 / ticks_per_second()
}

fn ticks_per_second() -> f64 {
    let mut rate = 0i64;
    // SAFETY: fills a local.
    let _ = unsafe { windows::Win32::System::Performance::QueryPerformanceFrequency(&mut rate) };
    rate.max(1) as f64
}

/// Windows' compositor needs a dispatcher queue on the thread that uses it.
/// Made once for the island thread and kept for its life.
pub fn dispatcher_queue() -> Option<windows::System::DispatcherQueueController> {
    use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
    let options = DispatcherQueueOptions {
        dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_STA,
    };
    // SAFETY: plain options struct for the calling thread.
    unsafe { CreateDispatcherQueueController(options).ok() }
}

/// Drawing into memory, read back as BGRA pixels (design previews).
pub struct Offscreen {
    gfx: Gfx,
    readback: ID2D1Bitmap1,
}

impl Offscreen {
    pub fn set_theme(&mut self, theme: Arc<Theme>) {
        self.gfx.set_theme(theme);
    }

    /// What it draws with, for pictures made before a frame.
    pub fn gfx(&self) -> &Gfx {
        &self.gfx
    }

    pub fn scale(&self) -> f32 {
        self.gfx.scale
    }

    pub fn new(width: u32, height: u32, scale: f32) -> Result<Self> {
        Self::with(Shared::get()?, width, height, scale)
    }

    /// On the graphics card, as a window drawn there (the picker's first choice).
    #[cfg(test)]
    pub fn on_card(width: u32, height: u32, scale: f32) -> Result<Self> {
        Self::with(Rc::new(Shared::on(d3d_device(D3D_DRIVER_TYPE_HARDWARE)?)?), width, height, scale)
    }

    /// On a renderer like the wheel's window has.
    pub fn for_motion(width: u32, height: u32, scale: f32) -> Result<Self> {
        Self::with(Rc::new(Shared::on(make_device(D3D_DRIVER_TYPE_WARP, true)?)?), width, height, scale)
    }

    fn with(shared: Rc<Shared>, width: u32, height: u32, scale: f32) -> Result<Self> {
        use windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS_CPU_READ;
        let gfx = Gfx::with_device(shared, None, None, width, height, scale)?;
        let props = |options| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            bitmapOptions: options,
            ..Default::default()
        };
        // SAFETY: bitmaps owned by this struct.
        unsafe {
            let target = gfx.dc.CreateBitmap(D2D_SIZE_U { width, height }, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
            gfx.dc.SetTarget(&target);
            gfx.dc.SetDpi(96.0 * scale, 96.0 * scale);
            let readback = gfx.dc.CreateBitmap(D2D_SIZE_U { width, height }, None, 0, &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
            let mut gfx = gfx;
            gfx.target_bitmap = Some(target);
            Ok(Self { gfx, readback })
        }
    }

    /// Draws a frame with `draw` (which begins it) and waits for it to be
    /// finished, reading back one pixel rather than all of them: for timing.
    pub fn finish(&mut self, draw: impl FnOnce(&Gfx)) -> Result<()> {
        use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2U, D2D_RECT_U};
        use windows::Win32::Graphics::Direct2D::D2D1_MAP_OPTIONS_READ;
        draw(&self.gfx);
        self.gfx.end()?;
        // SAFETY: the copy comes after the frame's drawing, so mapping it waits for both.
        unsafe {
            let target = self.gfx.target_bitmap.as_ref().expect("offscreen target");
            self.readback.CopyFromBitmap(Some(&D2D_POINT_2U { x: 0, y: 0 }), target, Some(&D2D_RECT_U { left: 0, top: 0, right: 1, bottom: 1 }))?;
            self.readback.Map(D2D1_MAP_OPTIONS_READ)?;
            self.readback.Unmap()
        }
    }

    /// Draws a frame with `draw` (which begins it) and returns its pixels.
    pub fn render(&mut self, draw: impl FnOnce(&Gfx)) -> Result<Vec<u8>> {
        use windows::Win32::Graphics::Direct2D::D2D1_MAP_OPTIONS_READ;
        draw(&self.gfx);
        self.gfx.end()?;
        let (w, h) = (self.gfx.width, self.gfx.height);
        // SAFETY: copies the target into the CPU bitmap, then reads it row by row.
        unsafe {
            let target = self.gfx.target_bitmap.as_ref().expect("offscreen target");
            self.readback.CopyFromBitmap(None, target, None)?;
            let map = self.readback.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h {
                let line = std::slice::from_raw_parts(map.bits.add((row * map.pitch) as usize), (w * 4) as usize);
                out.extend_from_slice(line);
            }
            self.readback.Unmap()?;
            Ok(out)
        }
    }
}

/// A shape to fill, outline or clip to.
pub struct Geometry(windows::Win32::Graphics::Direct2D::ID2D1Geometry);

impl Geometry {
    pub fn raw(&self) -> &windows::Win32::Graphics::Direct2D::ID2D1Geometry {
        &self.0
    }
}

/// Scale by (sx, sy), then rotate by `degrees`, then move to (x, y).
pub fn place(sx: f32, sy: f32, degrees: f32, x: f32, y: f32) -> Matrix3x2 {
    let (s, c) = degrees.to_radians().sin_cos();
    Matrix3x2 { M11: sx * c, M12: sx * s, M21: -sy * s, M22: sy * c, M31: x, M32: y }
}

/// `first`, then `then` (Direct2D's row-vector order).
pub fn then(first: Matrix3x2, then: Matrix3x2) -> Matrix3x2 {
    let (a, b) = (first, then);
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}

/// The typefaces Project Night Sky carries; any other name is looked up in Windows.
const OURS: [&str; 3] = ["Chakra Petch", "JetBrains Mono", "Shippori Mincho B1"];

/// The theme with its text set in the typefaces Project Night Sky carries, for tests
/// that set two drawings side by side.
///
/// Text in a Windows font comes out a little differently for its first part of
/// a second on a machine that hasn't drawn it since it started: on a new CI
/// runner, Rampart's "Lock" in Palatino Linotype drew two pixels of its k up to
/// 12 levels apart for its first four wheels, then the same as ever after, in
/// that process and every later one. Ours load from memory and draw the same
/// from the first, so only what a test looks for can tell its two drawings apart.
#[cfg(test)]
pub(crate) fn in_our_fonts(mut theme: Theme) -> Theme {
    let [ui, mono, display] = OURS;
    theme.font_ui = ui.into();
    theme.font_display = display.into();
    theme.font_mono = mono.into();
    theme.font_kanji = display.into();
    theme
}

fn fonts(factory: &IDWriteFactory, ghost: &Option<IDWriteFontCollection>, theme: &Theme) -> Result<Fonts> {
    // SAFETY: DirectWrite calls; font bytes are 'static.
    unsafe {
        let make = |family: &str, fallback: &str, weight: DWRITE_FONT_WEIGHT, size: f32| -> Result<IDWriteTextFormat> {
            let (name, collection) = match (ghost, OURS.contains(&family)) {
                (Some(c), true) => (family, Some(c)),
                // One of ours that didn't load falls back; a Windows font is used by name.
                (None, true) => (fallback, None),
                (_, false) => (family, None),
            };
            let format = factory.CreateTextFormat(&HSTRING::from(name), collection, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            let sign = factory.CreateEllipsisTrimmingSign(&format).ok();
            let _ = format.SetTrimming(&trimming, sign.as_ref());
            Ok(format)
        };
        let icons = |size: f32| -> Result<IDWriteTextFormat> {
            // Windows 11's icon font; Windows 10 has the same glyphs in MDL2.
            let format = factory
                .CreateTextFormat(w!("Segoe Fluent Icons"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))
                .or_else(|_| factory.CreateTextFormat(w!("Segoe MDL2 Assets"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us")))?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(format)
        };
        Ok(Fonts {
            title: make(&theme.font_ui, "Segoe UI Variable Display", DWRITE_FONT_WEIGHT_SEMI_BOLD, 16.0)?,
            label: make(&theme.font_ui, "Segoe UI Variable Text", DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.0)?,
            small: make(&theme.font_ui, "Segoe UI Variable Text", DWRITE_FONT_WEIGHT_NORMAL, 13.0)?,
            tiny: make(&theme.font_ui, "Segoe UI Variable Text", DWRITE_FONT_WEIGHT_NORMAL, 11.0)?,
            mono: make(&theme.font_mono, "Cascadia Mono", DWRITE_FONT_WEIGHT_NORMAL, 13.0)?,
            tag: make(&theme.font_mono, "Cascadia Mono", DWRITE_FONT_WEIGHT_SEMI_BOLD, 10.5)?,
            kana: make(&theme.font_kanji, "Yu Gothic UI", windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_BOLD, 10.0)?,
            word: make(&theme.font_mono, "Cascadia Mono", DWRITE_FONT_WEIGHT_NORMAL, WORD_SIZE)?,
            clock: make(&theme.font_display, "Segoe UI Variable Display", windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_EXTRA_BOLD, 38.0)?,
            icon: icons(17.0)?,
            icon_large: icons(26.0)?,
            unit: UnitFonts {
                small: make(&theme.font_ui, "Segoe UI Variable Text", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0)?,
                stencil: make(&theme.font_mono, "Cascadia Mono", DWRITE_FONT_WEIGHT_NORMAL, 9.0)?,
                clock: make(&theme.font_mono, "Cascadia Mono", DWRITE_FONT_WEIGHT_NORMAL, 20.0)?,
                title: make(&theme.font_display, "Segoe UI Variable Display", windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_EXTRA_BOLD, 40.0)?,
                kanji: make(&theme.font_kanji, "Yu Gothic UI", windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_BOLD, 13.0)?,
                kanji_big: make(&theme.font_kanji, "Yu Gothic UI", windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_BOLD, 22.0)?,
                icon: icons(24.0)?,
            },
        })
    }
}

fn ghost_fonts(factory: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    fonts_from_memory(factory, &[CHAKRA_PETCH, CHAKRA_PETCH_REGULAR, JETBRAINS_MONO, SHIPPORI])
}

/// The typefaces only widgets are set in.
const WIDGET_FACES: [&str; 4] = ["Outfit", "Newsreader", "Barlow Condensed", "Nunito"];
static WIDGET_FILES: [&[u8]; 6] = [
    include_bytes!("../../../../assets/fonts/outfit.ttf"),
    include_bytes!("../../../../assets/fonts/newsreader.ttf"),
    include_bytes!("../../../../assets/fonts/barlow_condensed_medium.ttf"),
    include_bytes!("../../../../assets/fonts/barlow_condensed_semibold.ttf"),
    include_bytes!("../../../../assets/fonts/barlow_condensed_bold.ttf"),
    include_bytes!("../../../../assets/fonts/nunito.ttf"),
];

thread_local! {
    static WIDGET_FONTS: OnceCell<Option<IDWriteFontCollection>> = const { OnceCell::new() };
}

fn fonts_from_memory(factory: &IDWriteFactory, files: &[&[u8]]) -> Result<IDWriteFontCollection> {
    // SAFETY: the in-memory loader copies each font's bytes.
    unsafe {
        let factory: IDWriteFactory5 = factory.cast()?;
        let loader = factory.CreateInMemoryFontFileLoader()?;
        factory.RegisterFontFileLoader(&loader)?;
        let builder = factory.CreateFontSetBuilder()?;
        for data in files {
            let file = loader.CreateInMemoryFontFileReference(&factory, data.as_ptr().cast(), data.len() as u32, None)?;
            builder.AddFontFile(&file)?;
        }
        let set = builder.CreateFontSet()?;
        factory.CreateFontCollectionFromFontSet(&set)?.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each of the widgets' typefaces is found by its name, in thin and in
    /// heavy, and its figures are all as wide as each other.
    #[test]
    fn widget_typefaces_are_there_with_even_figures() {
        let o = Offscreen::new(8, 8, 1.0).unwrap();
        let g = o.gfx();
        for face in WIDGET_FACES {
            let c = WIDGET_FONTS.with(|c| c.get_or_init(|| fonts_from_memory(&g.shared.write, &WIDGET_FILES).ok()).clone()).unwrap();
            assert!(has_family(&c, face.trim_end_matches(" Condensed")), "{face} is not among {:?}", families(&c));
            let wide = |w: u16, t: &str| g.set(t, &g.format(face, "Segoe UI", w, false, 100.0, 0.0).unwrap(), 100.0, Run::Free, DWRITE_TEXT_ALIGNMENT_LEADING).unwrap().w;
            assert!(wide(300, "mmm") != wide(800, "mmm"), "{face} has one weight");
            assert!((wide(500, "11:11") - wide(500, "08:40")).abs() < 0.5, "{face}: {} and {}", wide(500, "11:11"), wide(500, "08:40"));
        }
    }

    /// A frame already on its way when an open read the compositor's count,
    /// aimed before its commit, isn't its first: the first aimed after is.
    #[test]
    fn the_first_frame_counted_is_aimed_after_the_commit() {
        assert_eq!(first_aimed([10.0, 10.016, 10.033], 10.01), Some(10.016));
        assert_eq!(first_aimed([10.0], 10.01), None, "only a stale frame so far");
        assert_eq!(first_aimed([10.02, 10.0], 10.01), Some(10.02));
    }

    /// A frame that draws only a part, through a window's two buffers: what's
    /// on show is always the last whole frame with every part drawn since on
    /// it, though the buffer drawn into was shown two frames before.
    #[test]
    fn a_part_goes_on_the_frame_on_show_whichever_buffer_its_in() {
        let (w, h) = (120u32, 60u32);
        let g = Gfx::for_composition(w, h, 1.25, false).expect("a swapchain");
        let mut expected = vec![0u32; (w * h) as usize];
        let paint = |g: &Gfx, rgb: u32| g.fill_round(rect(0.0, 0.0, 500.0, 500.0), 0.0, rgb, 1.0);
        let on_show = |g: &Gfx| g.shown().chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], 0])).collect::<Vec<u32>>();
        assert!(!g.begin_in(rect(0.0, 0.0, 10.0, 10.0)), "nothing shown yet to go on");
        let whole = |expected: &mut Vec<u32>, rgb: u32| {
            g.begin();
            paint(&g, rgb);
            g.end().unwrap();
            expected.fill(rgb);
        };
        // Each paints far past its part: only the part may change. In DIPs
        // that aren't whole pixels: it takes the pixels it touches.
        let part = |expected: &mut Vec<u32>, r: (f32, f32, f32, f32), rgb: u32| {
            assert!(g.begin_in(D2D_RECT_F { left: r.0, top: r.1, right: r.2, bottom: r.3 }));
            paint(&g, rgb);
            g.end().unwrap();
            let px = |v: f32, up: bool| if up { (v * 1.25).ceil() as u32 } else { (v * 1.25).floor() as u32 };
            for y in px(r.1, false)..px(r.3, true).min(h) {
                for x in px(r.0, false)..px(r.2, true).min(w) {
                    expected[(y * w + x) as usize] = rgb;
                }
            }
        };
        let (a, b, inside_a) = ((3.3, 4.1, 30.2, 20.0), (50.0, 10.0, 400.0, 30.7), (8.0, 8.0, 12.0, 12.0));
        whole(&mut expected, 0x10_20_30);
        whole(&mut expected, 0x40_50_60);
        for (n, (r, rgb)) in [(a, 0xff_00_00u32), (a, 0x00_ff_00), (inside_a, 0x12_34_56), (b, 0x00_00_ff), (a, 0xff_ff_00), (a, 0x77_00_77), (b, 0x01_02_03)].into_iter().enumerate() {
            part(&mut expected, r, rgb);
            assert!(on_show(&g) == expected, "part {n}");
        }
        whole(&mut expected, 0x99_88_77);
        part(&mut expected, inside_a, 0x00_12_00);
        assert!(on_show(&g) == expected, "after another whole one");
        assert!(!g.begin_in(rect(500.0, 0.0, 10.0, 10.0)), "off the window: nothing to draw");
        // New buffers hold nothing.
        let mut g = g;
        g.resize(140, 60, 1.25).unwrap();
        assert!(!g.begin_in(rect(0.0, 0.0, 10.0, 10.0)));
    }

    /// Pictures drawn as one batch (a sheet's parts, `Gfx::batch`) come out
    /// as each drawn on its own: a plain one, a blur laid in a picture, a
    /// second blur after it (left to the batch's end, it came out blank), and
    /// one drawn inside another's drawing.
    #[test]
    fn a_batch_draws_the_same_pictures_as_one_at_a_time() {
        let g = Gfx::with_device(Shared::get().unwrap(), None, None, 8, 8, 1.25).unwrap();
        let dot = |g: &Gfx| g.offscreen(20.0, 20.0, |g| g.fill_round(rect(0.0, 0.0, 20.0, 20.0), 10.0, 0xff_ff_ff, 1.0)).expect("a dot");
        let plate = |g: &Gfx, dot: &ID2D1Bitmap1| {
            g.offscreen(60.0, 60.0, |g| {
                g.fill_round(rect(0.0, 0.0, 60.0, 60.0), 0.0, 0x10_20_30, 0.5);
                g.picture(dot, rect(20.0, 20.0, 20.0, 20.0), 1.0);
            })
            .expect("a plate")
        };
        let plain = |g: &Gfx| g.offscreen(80.0, 40.0, |g| g.fill_round(rect(4.0, 4.0, 60.0, 30.0), 6.0, 0x40_80_c0, 1.0)).expect("a picture");
        let blur = |g: &Gfx| {
            let b = g.blurred(50.0, 50.0, 6.0, |g| {
                g.transform(Matrix3x2::translation(-5.0, -5.0));
                g.fill_round(rect(10.0, 10.0, 30.0, 30.0), 4.0, 0x80_ff_80, 1.0);
            })
            .expect("a blur");
            g.offscreen(50.0, 50.0, |g| g.picture(&b, rect(0.0, 0.0, 50.0, 50.0), 1.0)).expect("the blur laid")
        };
        // One at a time, the dot made before the plate it's drawn on.
        let alone = [plain(&g), blur(&g), blur(&g), plate(&g, &dot(&g))];
        g.batch();
        // As one, the dot made inside the plate's drawing.
        let together = [
            plain(&g),
            blur(&g),
            blur(&g),
            g.offscreen(60.0, 60.0, |g| {
                let dot = dot(g);
                g.fill_round(rect(0.0, 0.0, 60.0, 60.0), 0.0, 0x10_20_30, 0.5);
                g.picture(&dot, rect(20.0, 20.0, 20.0, 20.0), 1.0);
            })
            .expect("a plate"),
        ];
        g.batch_end().expect("the batch ends");
        for (n, (a, b)) in alone.iter().zip(&together).enumerate() {
            let (a, b) = (g.read(a).expect("read back"), g.read(b).expect("read back"));
            assert!(a.2.iter().any(|&p| p != 0), "picture {n} has something in it");
            assert_eq!(a, b, "picture {n}");
        }
        // Drawn on the window's own target after: put back as it was.
        assert!(g.offscreen(10.0, 10.0, |_| ()).is_some());
    }

    /// A picture fills its pixels at the drawing's scale however that drawing
    /// was made. Start's window of parts has no target to set its scale: at
    /// 125% every part was drawn 1240 DIPs to 1240 pixels into a picture 1550
    /// across, so the body stopped short of the dock and the right column
    /// stood off its edge.
    #[test]
    fn a_picture_is_drawn_at_the_scale_of_its_pixels_in_every_kind_of_drawing() {
        let fill = |g: &Gfx| g.offscreen(80.0, 40.0, |g| g.fill_round(rect(0.0, 0.0, 80.0, 40.0), 0.0, u32::MAX >> 8, 1.0)).expect("a picture");
        let window_of_parts = Gfx::with_device(Shared::get().unwrap(), None, None, 8, 8, 1.25).unwrap();
        let preview = Offscreen::new(8, 8, 1.25).unwrap();
        for (name, g) in [("a window of parts", &window_of_parts), ("a preview", preview.gfx())] {
            let (w, h, pixels) = g.read(&fill(g)).expect("read back");
            assert_eq!((w, h), (100, 50), "{name}");
            let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
            for (x, y) in [(1, 1), (98, 1), (1, 48), (98, 48), (50, 25)] {
                assert_eq!(alpha(x, y), 255, "{name}: filled at ({x}, {y}) of {w}x{h}");
            }
        }
    }

    #[test]
    fn a_picture_known_by_its_address_keeps_that_address() {
        let shelf = Offscreen::new(8, 8, 1.0).unwrap();
        let mut cache: Bitmaps<usize> = Bitmaps::new(4);
        let art = Arc::new(Art { pixels: vec![255; 4], width: 1, height: 1 });
        assert!(cache.of(&shelf.gfx, &art).is_some());
        assert!(cache.of(&shelf.gfx, &art).is_some());
        // Held once, by the cache, whoever else lets go of it.
        assert_eq!(Arc::strong_count(&art), 2);
        cache.clear();
        assert_eq!(Arc::strong_count(&art), 1);
    }

    #[test]
    fn at_the_first_sofa_size_nothing_is_under_the_size_it_has_to_be() {
        let shelf = Offscreen::new(8, 8, 1.0).unwrap();
        let f = &shelf.gfx.fonts;
        // SAFETY: plain reads of each format's size.
        let size = |format: &IDWriteTextFormat| unsafe { format.GetFontSize() } * 1.5;
        for body in [&f.title, &f.label, &f.small, &f.tiny, &f.mono, &f.unit.small] {
            assert!(size(body) >= 16.0, "{}", size(body));
        }
        for label in [&f.tag, &f.kana, &f.unit.stencil] {
            assert!(size(label) >= 13.0, "{}", size(label));
        }
    }

    #[test]
    fn text_is_laid_out_once_however_often_it_is_drawn() {
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
        let shelf = Offscreen::new(8, 8, 1.0).unwrap();
        let g = &shelf.gfx;
        let tiny = &g.fonts.tiny;
        let left = DWRITE_TEXT_ALIGNMENT_LEADING;
        let first = g.shared.layout("Volume", tiny, 100.0, 20.0, left).unwrap();
        let again = g.shared.layout("Volume", tiny, 100.0, 20.0, left).unwrap();
        assert_eq!(first.as_raw(), again.as_raw());
        for different in [
            g.shared.layout("Volumes", tiny, 100.0, 20.0, left).unwrap(),
            g.shared.layout("Volume", &g.fonts.small, 100.0, 20.0, left).unwrap(),
            g.shared.layout("Volume", tiny, 120.0, 20.0, left).unwrap(),
            g.shared.layout("Volume", tiny, 100.0, 20.0, DWRITE_TEXT_ALIGNMENT_CENTER).unwrap(),
        ] {
            assert_ne!(first.as_raw(), different.as_raw());
        }
    }

    #[test]
    fn a_new_picture_fades_in_and_then_stops_asking_for_frames() {
        let art = Art { pixels: vec![255; 4], width: 1, height: 1 };
        let shelf = Offscreen::new(8, 8, 1.0).unwrap();
        let mut cache: Bitmaps<String> = Bitmaps::new(4);
        assert_eq!(cache.fade(&shelf.gfx, "a"), 1.0, "nothing to fade");
        assert!(!cache.fading());
        cache.picture(&shelf.gfx, "a", &art);
        assert!(cache.fade(&shelf.gfx, "a") < 1.0);
        assert!(cache.fading());
        std::thread::sleep(std::time::Duration::from_millis(PICTURE_MS as u64 + 5));
        assert_eq!(cache.fade(&shelf.gfx, "a"), 1.0);
        assert!(!cache.fading());
        // Used again, it's what it was.
        cache.picture(&shelf.gfx, "a", &art);
        assert!(!cache.fading());
    }

    /// 2026-12-23: the last frame of a fade came just before its end, and
    /// nothing asked for the one with the picture all there.
    #[test]
    fn a_picture_that_faded_in_is_drawn_once_more_all_there() {
        let art = Art { pixels: vec![255; 4], width: 1, height: 1 };
        let shelf = Offscreen::new(8, 8, 1.0).unwrap();
        let mut cache: Bitmaps<String> = Bitmaps::new(4);
        assert!(!cache.fade_frame(), "nothing to draw");
        for seen_fading in [true, false] {
            cache.clear();
            cache.picture(&shelf.gfx, "a", &art);
            // The second time a slow frame outlasts the whole fade.
            assert!(!seen_fading || cache.fade_frame());
            std::thread::sleep(std::time::Duration::from_millis(PICTURE_MS as u64 + 5));
            assert!(cache.fade_frame(), "one more");
            assert_eq!(cache.fade(&shelf.gfx, "a"), 1.0, "with it all there");
            assert!(!cache.fade_frame(), "and no more");
        }
    }

    #[test]
    fn only_the_renderer_for_motion_keeps_workers() {
        let prevented = |flags: D3D11_CREATE_DEVICE_FLAG| flags & D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS == D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
        assert!(prevented(device_flags(D3D_DRIVER_TYPE_WARP, false)));
        assert!(!prevented(device_flags(D3D_DRIVER_TYPE_WARP, true)));
        assert!(!prevented(device_flags(D3D_DRIVER_TYPE_HARDWARE, false)));
    }

    #[test]
    fn a_renderer_for_motion_stands_apart_and_keeps_its_own_copies() {
        let art = Art { pixels: vec![255; 16], width: 2, height: 2 };
        let (shelf, motion) = (Offscreen::new(8, 8, 1.0).unwrap(), Offscreen::for_motion(8, 8, 1.0).unwrap());
        assert_ne!(shelf.gfx.renderer(), motion.gfx.renderer());
        let mut cache: Bitmaps<String> = Bitmaps::new(4);
        let first = cache.picture(&shelf.gfx, "a", &art).unwrap();
        let other = cache.picture(&motion.gfx, "a", &art).unwrap();
        assert_ne!(first.0.as_raw(), other.0.as_raw());
        // Back and forth, each frame, nothing is made again.
        assert_eq!(cache.picture(&shelf.gfx, "a", &art).unwrap().0.as_raw(), first.0.as_raw());
        assert_eq!(cache.picture(&motion.gfx, "a", &art).unwrap().0.as_raw(), other.0.as_raw());
        // Let go of a renderer, nothing of it stays to hold its device.
        cache.forget_renderer(motion.gfx.renderer());
        assert!(cache.get(&motion.gfx, "a").is_none());
        assert!(cache.get(&shelf.gfx, "a").is_some());
        cache.remove("a");
        assert!(cache.get(&shelf.gfx, "a").is_none());
    }

    #[test]
    fn a_pane_only_hears_what_changed() {
        let round = |x| Cut::Round { x, y: 0.0, w: 10.0, h: 10.0, radius: 2.0 };
        let told = PaneState { cut: round(1.0), opacity: 1.0 };
        assert_eq!(told.clone().changes(&told), (false, false));
        assert_eq!(PaneState { opacity: 0.5, ..told.clone() }.changes(&told), (false, true));
        assert_eq!(PaneState { cut: round(2.0), opacity: 1.0 }.changes(&told), (true, false));
        // Moved where nobody can see: it can wait until it shows.
        assert_eq!(PaneState { cut: round(2.0), opacity: 0.0 }.changes(&told), (false, true));
        // The same outline again is no work at all.
        let outline = || Cut::Outlines(vec![vec![(0.0, 0.0), (9.0, 0.0), (9.0, 9.0)]], false);
        assert_eq!(PaneState { cut: outline(), opacity: 1.0 }.changes(&PaneState { cut: outline(), opacity: 1.0 }), (false, false));
    }

    #[test]
    fn every_renderer_on_a_thread_uses_the_same_fonts() {
        let shared = || Shared::on(d3d_device(D3D_DRIVER_TYPE_WARP).unwrap()).unwrap();
        let (first, second) = (shared(), shared());
        assert_ne!(first.id, second.id);
        assert!(first.ours.is_some());
        assert_eq!(first.ours.as_ref().map(Interface::as_raw), second.ours.as_ref().map(Interface::as_raw));
    }

    #[test]
    fn a_poisoned_renderer_is_not_handed_out_again_and_its_bitmaps_stay_with_it() {
        let art = Art { pixels: vec![255; 16], width: 2, height: 2 };
        let first = Offscreen::new(8, 8, 1.0).unwrap();
        let mut cache: Bitmaps<String> = Bitmaps::new(4);
        assert!(cache.picture(&first.gfx, "a", &art).is_some());
        assert!(cache.get(&first.gfx, "a").is_some());
        poison();
        let second = Offscreen::new(8, 8, 1.0).unwrap();
        assert_ne!(first.gfx.renderer(), second.gfx.renderer());
        assert!(cache.get(&second.gfx, "a").is_none());
        // A new copy on the new renderer, which draws.
        assert!(cache.picture(&second.gfx, "a", &art).is_some());
        assert!(cache.get(&second.gfx, "a").is_some());
    }
}
