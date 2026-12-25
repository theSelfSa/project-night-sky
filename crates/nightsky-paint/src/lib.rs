//! What a program with a window of its own (Quick Look, Files) is drawn with:
//! one graphics device for the window and the threads that help it, the
//! theme's colours, and its fonts.

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_MULTI_THREADED, D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1DeviceContext5, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11Multithread};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteFactory5,
    IDWriteFontCollection, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::Matrix3x2;

/// The fonts Project Night Sky brings, for a theme that names them.
static UI: &[u8] = include_bytes!("../../../assets/fonts/chakra_petch_semibold.ttf");
pub static UI_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/chakra_petch_regular.ttf");
static MONO: &[u8] = include_bytes!("../../../assets/fonts/jetbrains_mono.ttf");
const OURS: [&str; 2] = ["Chakra Petch", "JetBrains Mono"];

/// The theme, as far as these windows need it: colours as 0xRRGGBB.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub back: u32,
    pub raise: u32,
    pub line: u32,
    pub edge: u32,
    pub ink: u32,
    pub soft: u32,
    pub dim: u32,
    pub accent: u32,
    pub signal: u32,
    pub cool: u32,
    pub good: u32,
    pub ui: String,
    pub mono: String,
    /// Nothing moves: what would, fades.
    pub calm: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look { back: 0x0F0B10, raise: 0x17101A, line: 0x3A2730, edge: 0xF6E7D8, ink: 0xF6E7D8, soft: 0xB9ADB5, dim: 0x8A7F88, accent: 0xFFB347, signal: 0xFF3A4C, cool: 0x62D0FF, good: 0x7CFF9A, ui: OURS[0].into(), mono: OURS[1].into(), calm: false }
    }
}

impl Look {
    /// The theme from the app's line; what it doesn't say stays as it was.
    pub fn read(&mut self, v: &serde_json::Value) {
        let colour = |name: &str, to: &mut u32| {
            if let Some(n) = v[name].as_u64() {
                *to = n as u32 & 0xFF_FFFF;
            }
        };
        colour("back", &mut self.back);
        colour("raise", &mut self.raise);
        colour("line", &mut self.line);
        colour("edge", &mut self.edge);
        colour("ink", &mut self.ink);
        colour("soft", &mut self.soft);
        colour("dim", &mut self.dim);
        colour("accent", &mut self.accent);
        colour("signal", &mut self.signal);
        colour("cool", &mut self.cool);
        colour("good", &mut self.good);
        if let Some(f) = v["ui"].as_str() {
            self.ui = f.into();
        }
        if let Some(f) = v["mono"].as_str() {
            self.mono = f.into();
        }
        if let Some(c) = v["calm"].as_bool() {
            self.calm = c;
        }
    }
}

pub fn colour(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let part = |n: u32| ((rgb >> n) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a }
}

/// The graphics device, shared by the window's thread and the ones that make
/// pages: Direct2D's factory takes turns by itself, and so does Direct3D's
/// device once it's told to.
#[derive(Clone)]
pub struct Gpu {
    pub dxgi: IDXGIDevice,
    pub d2d: ID2D1Device,
    pub factory: ID2D1Factory1,
    pub write: IDWriteFactory,
    ours: Option<IDWriteFontCollection>,
}

// SAFETY: as said above: every object in it takes calls from any thread.
unsafe impl Send for Gpu {}
// SAFETY: as above.
unsafe impl Sync for Gpu {}

impl Gpu {
    pub fn new() -> Result<Gpu> {
        // SAFETY: creates devices; every pointer is to a local.
        unsafe {
            let mut d3d: Option<ID3D11Device> = None;
            let made = [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP].into_iter().any(|kind| D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d3d), None, None).is_ok());
            let d3d = d3d.filter(|_| made).ok_or_else(windows::core::Error::from_thread)?;
            let _ = d3d.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
            let d2d = factory.CreateDevice(&dxgi)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let ours = ours(&write).ok();
            Ok(Gpu { dxgi, d2d, factory, write, ours })
        }
    }

    pub fn context(&self) -> Result<ID2D1DeviceContext> {
        // SAFETY: a context of our own device.
        unsafe { self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }
    }

    /// A one-line font; `family` falls back to Windows' own by itself.
    pub fn font(&self, family: &str, weight: i32, size: f32) -> Result<IDWriteTextFormat> {
        let collection = self.ours.as_ref().filter(|_| OURS.contains(&family));
        // SAFETY: plain calls with our own strings.
        unsafe {
            let f = self.write.CreateTextFormat(&HSTRING::from(family), collection, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(f)
        }
    }

    /// The same, ending in "…" where there's no room.
    pub fn cut_font(&self, family: &str, weight: i32, size: f32) -> Result<IDWriteTextFormat> {
        let f = self.font(family, weight, size)?;
        // SAFETY: as above.
        unsafe {
            let sign = self.write.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &sign)?;
        }
        Ok(f)
    }

    pub fn layout(&self, text: &str, font: &IDWriteTextFormat, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the letters outlive the call, which copies them.
        unsafe { self.write.CreateTextLayout(&units, font, w.max(0.0), h.max(0.0)) }
    }

    /// How wide and tall a line of text is.
    pub fn measure(&self, text: &str, font: &IDWriteTextFormat) -> (f32, f32) {
        let m = self.layout(text, font, 100_000.0, 1_000.0).map(|l| metrics(&l)).unwrap_or_default();
        (m.widthIncludingTrailingWhitespace, m.height)
    }

    /// An SVG of `size` (its own units) drawn `scale` times as large.
    pub fn svg(&self, bytes: &[u8], size: (f32, f32), scale: f32) -> Result<ID2D1Bitmap1> {
        let dc: ID2D1DeviceContext5 = self.context()?.cast()?;
        let (w, h) = ((size.0 * scale).round().max(1.0), (size.1 * scale).round().max(1.0));
        let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
        // SAFETY: draws into our own picture; the stream has a copy of the bytes.
        unsafe {
            let stream = SHCreateMemStream(Some(bytes)).ok_or_else(windows::core::Error::empty)?;
            let doc = dc.CreateSvgDocument(&stream, D2D_SIZE_F { width: size.0, height: size.1 })?;
            // Its view box goes by the size given here, not by the one written in it.
            if let Ok(root) = doc.GetRoot() {
                let _ = root.RemoveAttribute(w!("width"));
                let _ = root.RemoveAttribute(w!("height"));
            }
            let target = dc.CreateBitmap(D2D_SIZE_U { width: w as u32, height: h as u32 }, None, 0, &props)?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.Clear(None);
            dc.SetTransform(&Matrix3x2::scale(scale, scale));
            dc.DrawSvgDocument(&doc);
            dc.EndDraw(None, None)?;
            dc.SetTarget(None);
            Ok(target)
        }
    }

    /// Premultiplied BGRA pixels as a picture to draw.
    pub fn bitmap(&self, dc: &ID2D1DeviceContext, pixels: &[u8], w: u32, h: u32) -> Result<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_NONE, ..Default::default() };
        debug_assert!(pixels.len() >= (w * h * 4) as usize);
        // SAFETY: `pixels` holds `h` rows of `w` four-byte pixels.
        unsafe { dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(pixels.as_ptr().cast()), w * 4, &props) }
    }
}

pub fn brush(dc: &ID2D1DeviceContext, rgb: u32, a: f32) -> Result<ID2D1SolidColorBrush> {
    // SAFETY: a brush of this context's device.
    unsafe { dc.CreateSolidColorBrush(&colour(rgb, a), None) }
}

pub fn metrics(l: &IDWriteTextLayout) -> DWRITE_TEXT_METRICS {
    let mut m = DWRITE_TEXT_METRICS::default();
    // SAFETY: fills our own struct.
    let _ = unsafe { l.GetMetrics(&mut m) };
    m
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

/// (w, h) made to fit in (mw, mh), never larger than it is.
pub fn fit(w: f32, h: f32, mw: f32, mh: f32) -> (f32, f32) {
    let s = (mw / w.max(1.0)).min(mh / h.max(1.0)).min(1.0);
    (w * s, h * s)
}

fn ours(write: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    // SAFETY: the font bytes are there as long as the program.
    unsafe {
        let write: IDWriteFactory5 = write.cast()?;
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let set = write.CreateFontSetBuilder()?;
        for data in [UI, UI_REGULAR, MONO] {
            set.AddFontFile(&loader.CreateInMemoryFontFileReference(&write, data.as_ptr().cast(), data.len() as u32, None)?)?;
        }
        write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_takes_what_its_told() {
        let mut l = Look::default();
        l.read(&serde_json::json!({ "ink": 0x112233, "ui": "Segoe UI", "calm": true }));
        assert_eq!((l.ink, l.ui.as_str(), l.calm, l.back), (0x112233, "Segoe UI", true, Look::default().back));
    }

    #[test]
    fn things_fit() {
        assert_eq!(fit(200.0, 100.0, 100.0, 100.0), (100.0, 50.0));
        assert_eq!(fit(20.0, 10.0, 100.0, 100.0), (20.0, 10.0));
    }
}
