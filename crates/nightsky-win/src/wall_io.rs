//! The picture work the wallpaper sources need: a picture's frames at full
//! size (a HEIC dynamic set holds many) and JPEG writing. The screens and
//! setting pictures on them are `wallpaper.rs`'s, the one path for both the
//! switcher and the sources.
//!
//! Needs COM on the calling thread.

use std::path::Path;

use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, IWICMetadataQueryReader,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2, PROPVARIANT, PropVariantClear, PropVariantToUInt32};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{HSTRING, PWSTR};

fn factory() -> windows::core::Result<IWICImagingFactory> {
    // SAFETY: creates the imaging factory on this thread.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// How many pictures a file holds (a HEIC dynamic set holds many), or
/// `None` when Windows can't open it (a missing codec says so this way).
pub fn frame_count(path: &Path) -> Option<u32> {
    let f = factory().ok()?;
    // SAFETY: WIC calls on this thread; the path outlives them.
    unsafe {
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        d.GetFrameCount().ok()
    }
}

/// One frame of a picture as straight BGRA, scaled down (never up) to fit
/// within `most` pixels on its longer side (0: full size).
pub fn decode_frame(path: &Path, frame: u32, most: u32) -> Option<(Vec<u8>, u32, u32)> {
    let f = factory().ok()?;
    // SAFETY: WIC calls on this thread; buffers outlive them.
    unsafe {
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let fr = d.GetFrame(frame).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        fr.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let scale = if most == 0 { 1.0 } else { (most as f64 / w.max(h) as f64).min(1.0) };
        let (tw, th) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));
        let scaler = f.CreateBitmapScaler().ok()?;
        scaler.Initialize(&fr, tw, th, WICBitmapInterpolationModeHighQualityCubic).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let mut px = vec![0u8; (tw * th * 4) as usize];
        conv.CopyPixels(std::ptr::null(), tw * 4, &mut px).ok()?;
        Some((px, tw, th))
    }
}

/// One frame of an animation, whole (drawn over the ones before as the
/// file says), premultiplied BGRA, and how long it shows.
pub struct Animated {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub delay_ms: u32,
}

/// A number from a frame's or a file's metadata (`/imgdesc/Left`...).
fn meta(q: &IWICMetadataQueryReader, name: &str) -> Option<u32> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut v = PROPVARIANT::default();
    // SAFETY: WIC fills the variant, read and cleared here.
    unsafe {
        q.GetMetadataByName(windows::core::PCWSTR(wide.as_ptr()), &mut v).ok()?;
        let n = PropVariantToUInt32(&v).ok();
        let _ = PropVariantClear(&mut v);
        n
    }
}

/// Builds an animation's whole frames from its parts, as a GIF draws them:
/// each part over the canvas at its place, then put away as it says (left,
/// cleared to nothing, or the canvas put back as it was before it).
pub struct Composer {
    width: u32,
    height: u32,
    canvas: Vec<u8>,
}

impl Composer {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, canvas: vec![0; (width * height * 4) as usize] }
    }

    /// Draws a part (premultiplied BGRA, `w` × `h`, at `left`, `top`) and
    /// gives the whole frame; `disposal` 2 clears its place after, 3 puts
    /// the canvas back.
    pub fn draw(&mut self, part: &[u8], w: u32, h: u32, left: u32, top: u32, disposal: u32) -> Vec<u8> {
        let before = (disposal == 3).then(|| self.canvas.clone());
        let (cw, ch) = (self.width, self.height);
        for y in 0..h.min(ch.saturating_sub(top)) {
            for x in 0..w.min(cw.saturating_sub(left)) {
                let s = ((y * w + x) * 4) as usize;
                let d = (((top + y) * cw + left + x) * 4) as usize;
                let a = u32::from(part[s + 3]);
                if a == 255 {
                    self.canvas[d..d + 4].copy_from_slice(&part[s..s + 4]);
                } else if a > 0 {
                    for k in 0..4 {
                        let under = u32::from(self.canvas[d + k]) * (255 - a) / 255;
                        self.canvas[d + k] = (u32::from(part[s + k]) + under).min(255) as u8;
                    }
                }
            }
        }
        let whole = self.canvas.clone();
        match (disposal, before) {
            (3, Some(b)) => self.canvas = b,
            (2, _) => {
                for y in top..(top + h).min(ch) {
                    let from = ((y * cw + left.min(cw)) * 4) as usize;
                    let to = ((y * cw + (left + w).min(cw)) * 4) as usize;
                    self.canvas[from..to].fill(0);
                }
            }
            _ => {}
        }
        whole
    }
}

/// How long an animation's frame shows, from its delay in hundredths of a
/// second: as browsers do, a delay under 20 ms is taken as 100 ms; never
/// quicker than 33 ms (30 a second).
pub fn frame_delay_ms(hundredths: Option<u32>) -> u32 {
    match hundredths.map(|d| d * 10) {
        Some(ms) if ms >= 20 => ms.max(33),
        _ => 100,
    }
}

/// An animated picture's frames (a GIF: Wallpaper Engine's previews), at
/// most `most_frames`, each whole and scaled down (never up) to fit within
/// `most` pixels on its longer side. A still picture gives one frame.
pub fn animation(path: &Path, most: u32, most_frames: u32) -> Option<Vec<Animated>> {
    let f = factory().ok()?;
    // SAFETY: WIC calls on this thread; buffers outlive them.
    unsafe {
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let count = d.GetFrameCount().ok()?.min(most_frames.max(1));
        let first = d.GetFrame(0).ok()?;
        let (mut fw, mut fh) = (0u32, 0u32);
        first.GetSize(&mut fw, &mut fh).ok()?;
        let screen = d.GetMetadataQueryReader().ok();
        let sw = screen.as_ref().and_then(|q| meta(q, "/logscrdesc/Width")).filter(|&w| w > 0).unwrap_or(fw);
        let sh = screen.as_ref().and_then(|q| meta(q, "/logscrdesc/Height")).filter(|&h| h > 0).unwrap_or(fh);
        if sw == 0 || sh == 0 {
            return None;
        }
        let scale = if most == 0 { 1.0 } else { (most as f64 / sw.max(sh) as f64).min(1.0) };
        let (tw, th) = (((sw as f64 * scale).round() as u32).max(1), ((sh as f64 * scale).round() as u32).max(1));
        let mut composer = Composer::new(sw, sh);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let Ok(fr) = d.GetFrame(i) else { break };
            let (mut w, mut h) = (0u32, 0u32);
            if fr.GetSize(&mut w, &mut h).is_err() || w == 0 || h == 0 {
                break;
            }
            let q = fr.GetMetadataQueryReader().ok();
            let at = |name: &str| q.as_ref().and_then(|q| meta(q, name));
            let conv = f.CreateFormatConverter().ok()?;
            conv.Initialize(&fr, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
            let mut part = vec![0u8; (w * h * 4) as usize];
            conv.CopyPixels(std::ptr::null(), w * 4, &mut part).ok()?;
            let whole = composer.draw(&part, w, h, at("/imgdesc/Left").unwrap_or(0), at("/imgdesc/Top").unwrap_or(0), at("/grctlext/Disposal").unwrap_or(0));
            let delay_ms = frame_delay_ms(at("/grctlext/Delay"));
            let pixels = if (tw, th) == (sw, sh) {
                whole
            } else {
                let bitmap = f.CreateBitmapFromMemory(sw, sh, &GUID_WICPixelFormat32bppPBGRA, sw * 4, &whole).ok()?;
                let scaler = f.CreateBitmapScaler().ok()?;
                scaler.Initialize(&bitmap, tw, th, WICBitmapInterpolationModeFant).ok()?;
                let mut px = vec![0u8; (tw * th * 4) as usize];
                scaler.CopyPixels(std::ptr::null(), tw * 4, &mut px).ok()?;
                px
            };
            out.push(Animated { pixels, width: tw, height: th, delay_ms });
        }
        (!out.is_empty()).then_some(out)
    }
}

/// Writes straight BGRA pixels as a JPEG (`quality` 0–1), through a temporary
/// file renamed into place, so a reader never sees half a picture.
pub fn save_jpg(path: &Path, pixels: &[u8], width: u32, height: u32, quality: f32) -> windows::core::Result<()> {
    let tmp = path.with_extension("tmp");
    // Alpha dropped: JPEG has none, and WIC's JPEG encoder wants 24-bit.
    let mut bgr = Vec::with_capacity((width * height * 3) as usize);
    for p in pixels.chunks_exact(4) {
        bgr.extend_from_slice(&p[..3]);
    }
    let f = factory()?;
    // SAFETY: WIC calls on this thread; buffers outlive them.
    unsafe {
        let stream = f.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(tmp.as_os_str()), GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut bag: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        if let Some(bag) = &bag {
            let name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let opt = PROPBAG2 { pstrName: PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
            let value = VARIANT::from(quality.clamp(0.0, 1.0));
            let _ = bag.Write(1, &opt, &value);
        }
        frame.Initialize(bag.as_ref())?;
        frame.SetSize(width, height)?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WritePixels(height, width * 3, &bgr)?;
        frame.Commit()?;
        enc.Commit()?;
        drop(stream);
    }
    std::fs::rename(&tmp, path).map_err(|_| windows::core::Error::empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_animation_draws_each_part_over_the_last_and_puts_it_away_as_told() {
        let red = [0u8, 0, 255, 255];
        let blue = [255u8, 0, 0, 255];
        let mut c = Composer::new(2, 2);
        // A red frame over all of it, kept.
        let whole = c.draw(&red.repeat(4), 2, 2, 0, 0, 1);
        assert_eq!(whole, red.repeat(4));
        // A blue pixel at the bottom right, over the red; then cleared.
        let whole = c.draw(&blue, 1, 1, 1, 1, 2);
        assert_eq!(&whole[12..16], &blue);
        assert_eq!(&whole[..4], &red, "the rest still red");
        // Cleared: a see-through part shows nothing there now.
        let whole = c.draw(&[0, 0, 0, 0], 1, 1, 0, 0, 0);
        assert_eq!(&whole[12..16], &[0, 0, 0, 0]);
        // Restore-previous: the canvas goes back after it is shown.
        let shown = c.draw(&blue, 1, 1, 0, 0, 3);
        assert_eq!(&shown[..4], &blue);
        let after = c.draw(&[0, 0, 0, 0], 1, 1, 0, 0, 0);
        assert_eq!(&after[..4], &red, "put back as before the blue");
        // A part hanging off the edge is cut, not a crash.
        let _ = c.draw(&blue.repeat(4), 2, 2, 1, 1, 0);
        assert_eq!((frame_delay_ms(Some(0)), frame_delay_ms(Some(1)), frame_delay_ms(Some(2)), frame_delay_ms(Some(5)), frame_delay_ms(None)), (100, 100, 33, 50, 100));
    }

    /// Writes a JPEG of our own and reads it back: frame count 1, same size.
    #[test]
    fn a_jpeg_round_trip() {
        // SAFETY: COM for this test thread.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let dir = std::env::temp_dir().join(format!("nightsky-wallio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("g.jpg");
        let (w, h) = (64u32, 32u32);
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                px.extend_from_slice(&[(x * 4) as u8, (y * 8) as u8, 128, 255]);
            }
        }
        save_jpg(&path, &px, w, h, 0.9).unwrap();
        assert_eq!(frame_count(&path), Some(1));
        let (back, bw, bh) = decode_frame(&path, 0, 0).unwrap();
        assert_eq!((bw, bh), (w, h));
        // JPEG is lossy: close, not equal.
        let i = ((10 * w + 20) * 4) as usize;
        assert!(back[i].abs_diff(80) < 12 && back[i + 1].abs_diff(80) < 12);
        let (_, sw, sh) = decode_frame(&path, 0, 16).unwrap();
        assert_eq!((sw, sh), (16, 8));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
