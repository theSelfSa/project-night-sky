//! Wallpapers at full size: decoded with Windows Imaging Component at the
//! size they'll be shown, turned upright by their EXIF orientation, and in
//! sRGB, as premultiplied BGRA. Also what is known of a file before decoding
//! (its upright size, whether it is turned or carries a colour profile), and
//! a JPEG writer for generated stills.
//!
//! Needs COM on the calling thread.

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode, IWICBitmapSource, IWICBitmapSourceTransform, IWICColorContext,
    IWICImagingFactory, IWICPixelFormatInfo, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapInterpolationModeHighQualityCubic, WICBitmapTransformRotate0, WICBitmapPaletteTypeMedianCut, WICColorContextExifColorSpace,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VT_UI2;
use windows::core::{HSTRING, Interface};

/// What is known of a picture without decoding its pixels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Upright (after its orientation).
    pub width: u32,
    pub height: u32,
    /// EXIF orientation, 1 to 8 (1 is upright).
    pub orientation: u16,
    /// It carries a colour profile other than sRGB.
    pub profile: bool,
}

/// A decoded picture: premultiplied BGRA, upright, in sRGB.
pub struct Decoded {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub facts: Facts,
}

fn factory() -> Result<IWICImagingFactory, String> {
    // SAFETY: creates WIC's factory on this (COM-initialised) thread.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.map_err(|e| format!("Windows can't decode pictures here ({e})"))
}

/// Why a file won't open, in words: a missing codec is named.
fn why(path: &str, e: &windows::core::Error) -> String {
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    // WINCODEC_ERR_COMPONENTNOTFOUND: no decoder for this kind of file.
    if e.code().0 as u32 == 0x8898_2F50 {
        let needs = match ext.as_str() {
            "heic" | "heif" => "the HEIF Image Extension",
            "avif" => "the AV1 Video Extension",
            "jxl" => "the JPEG XL Image Extension",
            "webp" => "the WebP Image Extension",
            "jxr" | "wdp" | "hdp" => "the JPEG XR codec",
            _ => "a codec Windows doesn't have",
        };
        return format!("Couldn't open {name}: needs {needs}");
    }
    if e.code().0 as u32 == 0x8007_0002 || e.code().0 as u32 == 0x8007_0003 {
        return format!("Couldn't open {name}: it isn't there any more");
    }
    format!("Couldn't open {name}")
}

/// The orientation, from the photo's metadata (any format WIC reads).
fn orientation_of(frame: &IWICBitmapFrameDecode) -> u16 {
    // SAFETY: a metadata read on our own frame; the PROPVARIANT is read by its type.
    unsafe {
        let Ok(reader) = frame.GetMetadataQueryReader() else { return 1 };
        for query in ["System.Photo.Orientation", "/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"] {
            let mut value = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::default();
            if reader.GetMetadataByName(&HSTRING::from(query), &mut value).is_ok() && value.vt() == VT_UI2 {
                let o = value.Anonymous.Anonymous.Anonymous.uiVal;
                if (1..=8).contains(&o) {
                    return o;
                }
            }
        }
        1
    }
}

/// The frame's colour profile, when it isn't plain sRGB.
fn profile_of(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<IWICColorContext> {
    // SAFETY: colour contexts of our own frame, read into buffers we own.
    unsafe {
        let mut count = 0u32;
        frame.GetColorContexts(&mut [], &mut count).ok()?;
        if count == 0 {
            return None;
        }
        let contexts: Vec<Option<IWICColorContext>> = (0..count).map(|_| factory.CreateColorContext().ok()).collect();
        let mut raw: Vec<Option<IWICColorContext>> = contexts.clone();
        frame.GetColorContexts(&mut raw, &mut count).ok()?;
        let c = raw.into_iter().flatten().next()?;
        let kind = c.GetType().ok()?;
        if kind == WICColorContextExifColorSpace {
            // 1 is sRGB; 0xFFFF "uncalibrated" is treated as sRGB too.
            let space = c.GetExifColorSpace().unwrap_or(1);
            return (space != 1 && space != 0xFFFF).then_some(c);
        }
        let mut size = 0u32;
        c.GetProfileBytes(&mut [], &mut size).ok()?;
        let mut bytes = vec![0u8; size as usize];
        c.GetProfileBytes(&mut bytes, &mut size).ok()?;
        // An sRGB profile names itself in its description.
        let head = &bytes[..bytes.len().min(1024)];
        let srgb = head.windows(4).any(|w| w == b"sRGB") || head.windows(8).any(|w| w == b"s\0R\0G\0B\0");
        (!srgb).then_some(c)
    }
}

/// Upright size from stored size and orientation.
pub fn upright(width: u32, height: u32, orientation: u16) -> (u32, u32) {
    if (5..=8).contains(&orientation) { (height, width) } else { (width, height) }
}

fn open(path: &str) -> Result<(IWICImagingFactory, IWICBitmapFrameDecode, Facts, (u32, u32)), String> {
    let factory = factory()?;
    // SAFETY: WIC calls on this thread; the path outlives them.
    unsafe {
        let decoder = factory
            .CreateDecoderFromFilename(&HSTRING::from(path), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(|e| why(path, &e))?;
        let frame = decoder.GetFrame(0).map_err(|e| why(path, &e))?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).map_err(|e| why(path, &e))?;
        if w == 0 || h == 0 {
            return Err(why(path, &windows::core::Error::empty()));
        }
        let orientation = orientation_of(&frame);
        let profile = profile_of(&factory, &frame).is_some();
        let (uw, uh) = upright(w, h, orientation);
        Ok((factory, frame, Facts { width: uw, height: uh, orientation, profile }, (w, h)))
    }
}

/// What is known of `path` without decoding it.
pub fn facts(path: &str) -> Result<Facts, String> {
    open(path).map(|(_, _, f, _)| f)
}

/// How a picture is scaled to the size it is shown at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// HighQualityCubic: the exact copy Windows is given.
    Exact,
    /// Quick, for a transition's few hundred milliseconds: a JPEG is first
    /// scaled in its own DCT (to the smallest of 1/2, 1/4, 1/8 still as
    /// large as asked), then the rest of the way with Fant.
    Fast,
}

/// The JPEG's own scaling that keeps at least `want` (stored orientation):
/// its pixels in the format it gives most cheaply, when one helps.
fn dct_scaled(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, stored: (u32, u32), want: (u32, u32)) -> Option<IWICBitmapSource> {
    let t: IWICBitmapSourceTransform = frame.cast().ok()?;
    for f in [8u32, 4, 2] {
        let (mut w, mut h) = (stored.0.div_ceil(f), stored.1.div_ceil(f));
        if w < want.0 || h < want.1 {
            continue;
        }
        // SAFETY: queries and a copy on our own frame's transform, into a
        // buffer of exactly stride × height bytes that outlives the copy.
        unsafe {
            if t.GetClosestSize(&mut w, &mut h).is_err() || w < want.0 || h < want.1 || w >= stored.0 {
                continue;
            }
            let mut format = GUID_WICPixelFormat32bppPBGRA;
            t.GetClosestPixelFormat(&mut format).ok()?;
            let info: IWICPixelFormatInfo = factory.CreateComponentInfo(&format).ok()?.cast().ok()?;
            let bits = info.GetBitsPerPixel().ok()?;
            let stride = (w * bits).div_ceil(32) * 4;
            let mut buf = vec![0u8; (stride * h) as usize];
            t.CopyPixels(std::ptr::null(), w, h, &format, WICBitmapTransformRotate0, stride, &mut buf).ok()?;
            let bitmap = factory.CreateBitmapFromMemory(w, h, &format, stride, &buf).ok()?;
            return bitmap.cast().ok();
        }
    }
    None
}

/// Decodes `path` at the upright size `size` chooses from its upright size
/// (never larger than the picture; at least a pixel), with HighQualityCubic.
pub fn decode(path: &str, size: impl FnOnce(u32, u32) -> (u32, u32)) -> Result<Decoded, String> {
    decode_as(path, Quality::Exact, size)
}

/// Decodes `path` as [`decode`] does, scaled as `quality` says.
pub fn decode_as(path: &str, quality: Quality, size: impl FnOnce(u32, u32) -> (u32, u32)) -> Result<Decoded, String> {
    let (factory, frame, facts, stored) = open(path)?;
    let (tw, th) = size(facts.width, facts.height);
    let (tw, th) = (tw.clamp(1, facts.width.min(16384)), th.clamp(1, facts.height.min(16384)));
    // Scale in the stored orientation, then turn.
    let (sw, sh) = upright(tw, th, facts.orientation);
    // SAFETY: WIC calls on this thread; every object is owned here and `pixels` outlives the copy.
    let pixels = unsafe {
        let mut source: IWICBitmapSource = frame.cast().map_err(|e| why(path, &e))?;
        let mut mode = WICBitmapInterpolationModeHighQualityCubic;
        if quality == Quality::Fast {
            mode = WICBitmapInterpolationModeFant;
            if let Some(scaled) = dct_scaled(&factory, &frame, stored, (sw, sh)) {
                source = scaled;
            }
        }
        if let Some(from) = profile_of(&factory, &frame) {
            let to = factory.CreateColorContext().map_err(|e| why(path, &e))?;
            to.InitializeFromExifColorSpace(1).map_err(|e| why(path, &e))?;
            let t = factory.CreateColorTransformer().map_err(|e| why(path, &e))?;
            if t.Initialize(&source, &from, &to, &GUID_WICPixelFormat32bppPBGRA).is_ok() {
                source = t.cast().map_err(|e| why(path, &e))?;
            }
        }
        let (mut cw, mut ch) = (0, 0);
        source.GetSize(&mut cw, &mut ch).map_err(|e| why(path, &e))?;
        let scaled: IWICBitmapSource = if (cw, ch) == (sw, sh) {
            source
        } else {
            let scaler = factory.CreateBitmapScaler().map_err(|e| why(path, &e))?;
            scaler.Initialize(&source, sw, sh, mode).map_err(|e| why(path, &e))?;
            scaler.cast().map_err(|e| why(path, &e))?
        };
        let converter = factory.CreateFormatConverter().map_err(|e| why(path, &e))?;
        converter
            .Initialize(&scaled, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)
            .map_err(|e| why(path, &e))?;
        let mut pixels = vec![0u8; (sw as usize) * (sh as usize) * 4];
        converter.CopyPixels(std::ptr::null(), sw * 4, &mut pixels).map_err(|e| why(path, &e))?;
        pixels
    };
    let (pixels, width, height) = if (2..=8).contains(&facts.orientation) { orient(&pixels, sw, sh, facts.orientation) } else { (pixels, sw, sh) };
    Ok(Decoded { pixels, width, height, facts })
}

/// A picture as a small JPEG, at most `longer` on its longer side, for a
/// window that shows many. From any thread.
pub fn small_jpg(path: &str, longer: u32) -> Result<Vec<u8>, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // SAFETY: joins or makes this thread's apartment; WIC works in either.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let small = decode_as(path, Quality::Fast, |w, h| {
        let most = w.max(h).max(longer) as u64;
        let to = |n: u32| ((n as u64 * longer as u64 / most) as u32).max(1);
        (to(w), to(h))
    })?;
    let file = std::env::temp_dir().join(format!("nightsky-small-{}-{}.jpg", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let bytes = save_jpg(&file, &small.pixels, small.width, small.height, 0.82).map_err(|e| e.to_string()).and_then(|()| std::fs::read(&file).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&file);
    bytes
}

/// Turns stored BGRA pixels upright by their EXIF orientation (1–8).
pub fn orient(pixels: &[u8], w: u32, h: u32, orientation: u16) -> (Vec<u8>, u32, u32) {
    if orientation <= 1 || orientation > 8 {
        return (pixels.to_vec(), w, h);
    }
    let (ow, oh) = upright(w, h, orientation);
    let mut out = vec![0u8; pixels.len()];
    let (w, h) = (w as usize, h as usize);
    for y in 0..h {
        for x in 0..w {
            // Where stored pixel (x, y) lands when shown upright.
            let (nx, ny) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (h - 1 - y, x),
                7 => (h - 1 - y, w - 1 - x),
                _ => (y, w - 1 - x),
            };
            let from = (y * w + x) * 4;
            let to = (ny * ow as usize + nx) * 4;
            out[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
        }
    }
    (out, ow, oh)
}

/// Writes opaque BGRA `pixels` as a JPEG (quality 0 to 1).
pub fn save_jpg(path: &std::path::Path, pixels: &[u8], width: u32, height: u32, quality: f32) -> windows::core::Result<()> {
    use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
    use windows::Win32::System::Variant::VARIANT;
    // Drop the alpha: JPEG has none.
    let mut bgr = Vec::with_capacity((width * height * 3) as usize);
    for p in pixels.chunks_exact(4) {
        bgr.extend_from_slice(&p[..3]);
    }
    let factory = factory().map_err(|_| windows::core::Error::empty())?;
    // SAFETY: WIC objects on this thread; `bgr` outlives every call.
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut bag: Option<IPropertyBag2> = None;
        encoder.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        if let Some(bag) = &bag {
            let name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let option = PROPBAG2 { pstrName: windows::core::PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
            let value = VARIANT::from(quality.clamp(0.0, 1.0));
            let _ = bag.Write(1, &option, &value);
        }
        frame.Initialize(bag.as_ref())?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(height, width * 3, &bgr)?;
        frame.Commit()?;
        encoder.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3 × 2 picture whose pixels are numbered, stored for `orientation`
    /// so that shown upright it reads 0 1 2 / 3 4 5.
    fn stored_for(orientation: u16) -> (Vec<u8>, u32, u32) {
        // The EXIF definitions: where row 0 / column 0 of the stored picture sit.
        let upright: [[u8; 3]; 2] = [[0, 1, 2], [3, 4, 5]];
        let (w, h) = if (5..=8).contains(&orientation) { (2u32, 3u32) } else { (3, 2) };
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                // The upright pixel that stored (x, y) shows (inverse of `orient`).
                let (ux, uy) = match orientation {
                    1 => (x, y),
                    2 => (2 - x, y),
                    3 => (2 - x, 1 - y),
                    4 => (x, 1 - y),
                    5 => (y, x),
                    6 => (2 - y, x),
                    7 => (2 - y, 1 - x),
                    _ => (y, 1 - x),
                };
                px[(y * w as usize + x) * 4] = upright[uy][ux];
            }
        }
        (px, w, h)
    }

    #[test]
    fn every_orientation_comes_out_upright() {
        for o in 1..=8u16 {
            let (px, w, h) = stored_for(o);
            let (out, ow, oh) = orient(&px, w, h, o);
            assert_eq!((ow, oh), (3, 2), "{o}");
            let firsts: Vec<u8> = out.chunks(4).map(|p| p[0]).collect();
            assert_eq!(firsts, vec![0, 1, 2, 3, 4, 5], "orientation {o}");
        }
    }

    #[test]
    fn upright_sizes_swap_for_quarter_turns() {
        assert_eq!(upright(4000, 3000, 1), (4000, 3000));
        assert_eq!(upright(4000, 3000, 6), (3000, 4000));
        assert_eq!(upright(4000, 3000, 3), (4000, 3000));
    }

    #[test]
    fn a_missing_file_says_so() {
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let e = decode("Z:\\nowhere\\at-all.jpg", |w, h| (w, h)).err().unwrap();
        assert!(e.starts_with("Couldn't open at-all.jpg"), "{e}");
    }

    #[test]
    fn a_written_jpg_decodes_at_the_size_asked() {
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("nightsky-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gradient.jpg");
        let (w, h) = (320u32, 200u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = (x * 255 / w) as u8;
                px[i + 1] = (y * 255 / h) as u8;
                px[i + 2] = 128;
            }
        }
        save_jpg(&path, &px, w, h, 0.95).unwrap();
        let f = facts(path.to_str().unwrap()).unwrap();
        assert_eq!((f.width, f.height, f.orientation, f.profile), (320, 200, 1, false));
        let d = decode(path.to_str().unwrap(), |w, h| (w / 2, h / 2)).unwrap();
        assert_eq!((d.width, d.height), (160, 100));
        assert_eq!(d.pixels.len(), 160 * 100 * 4);
        // Opaque, and roughly the gradient.
        assert!(d.pixels.chunks(4).all(|p| p[3] == 255));
        let mid = ((50 * 160 + 80) * 4) as usize;
        assert!((d.pixels[mid] as i32 - 127).abs() < 12, "{}", d.pixels[mid]);
        // Never larger than the picture.
        let big = decode(path.to_str().unwrap(), |w, h| (w * 3, h * 3)).unwrap();
        assert_eq!((big.width, big.height), (320, 200));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A gradient JPEG of `w` × `h` in `dir`.
    fn ramp(dir: &std::path::Path, w: u32, h: u32) -> String {
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = (x * 255 / w) as u8;
                px[i + 1] = (y * 255 / h) as u8;
                px[i + 2] = 128;
            }
        }
        let path = dir.join(format!("ramp-{w}x{h}.jpg"));
        save_jpg(&path, &px, w, h, 0.9).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_fast_decode_matches_the_exact_one() {
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("nightsky-picture-fast-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = ramp(&dir, 1600, 1000);
        // A quarter: the JPEG's own scaling gives it whole; a third: scaled the rest of the way.
        for (w, h) in [(400u32, 250u32), (533, 333), (1600, 1000)] {
            let fast = decode_as(&path, Quality::Fast, |_, _| (w, h)).unwrap();
            let exact = decode_as(&path, Quality::Exact, |_, _| (w, h)).unwrap();
            assert_eq!((fast.width, fast.height), (w, h));
            assert_eq!(fast.pixels.len(), exact.pixels.len());
            assert!(fast.pixels.chunks(4).all(|p| p[3] == 255));
            let off = fast.pixels.iter().zip(&exact.pixels).map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>() as f64 / fast.pixels.len() as f64;
            assert!(off < 3.0, "{w}×{h}: off by {off:.2} on average");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How long each way takes for a large photo at a screen's size:
    /// `cargo test -p nightsky-win --release decode_costs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn decode_costs() {
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("nightsky-picture-costs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (sw, sh) in [(4000u32, 2667u32), (6000, 4000)] {
            let path = ramp(&dir, sw, sh);
            for (tw, th) in [(2560u32, 1707u32), (1920, 1280)] {
                for q in [Quality::Exact, Quality::Fast] {
                    let mut best = f64::MAX;
                    for _ in 0..4 {
                        let at = std::time::Instant::now();
                        let d = decode_as(&path, q, |_, _| (tw, th)).unwrap();
                        assert_eq!((d.width, d.height), (tw, th));
                        best = best.min(at.elapsed().as_secs_f64() * 1000.0);
                    }
                    println!("{sw}×{sh} → {tw}×{th} {q:?}: {best:.1} ms");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_big_picture_comes_back_small_and_a_small_one_as_it_is() {
        let file = std::env::temp_dir().join(format!("nightsky-small-test-{}.jpg", std::process::id()));
        for ((w, h), want) in [((1600, 1000), (400, 250)), ((200, 120), (200, 120))] {
            // SAFETY: this thread's own apartment, for the file made here.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            save_jpg(&file, &vec![120; (w * h * 4) as usize], w, h, 0.9).unwrap();
            let small = small_jpg(&file.display().to_string(), 400).unwrap();
            std::fs::write(&file, small).unwrap();
            let f = facts(&file.display().to_string()).unwrap();
            assert_eq!((f.width, f.height), want);
        }
        let _ = std::fs::remove_file(&file);
    }
}
