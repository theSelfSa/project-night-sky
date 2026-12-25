//! Decodes a picture (PNG, JPEG…) into small premultiplied BGRA pixels with
//! Windows Imaging Component, for album art on the island.

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

/// (pixels, width, height): the picture's centre as a square of at most
/// `size` × `size`, so wide video thumbnails and tall photos fill a cover
/// without being squashed. Black letterbox bars are trimmed first.
pub fn decode(bytes: &[u8], size: u32) -> Option<(Vec<u8>, u32, u32)> {
    // SAFETY: WIC objects on the calling (COM-initialised) thread; the stream
    // reads from `bytes`, which outlives every call here.
    let (pixels, w, h) = unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        // The shorter side becomes `size`: the square cut from it stays sharp.
        let scale = (size as f32 / w.min(h) as f32).min(1.0);
        let (tw, th) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let mut pixels = vec![0u8; (tw * th * 4) as usize];
        converter.CopyPixels(std::ptr::null(), tw * 4, &mut pixels).ok()?;
        (pixels, tw, th)
    };
    Some(square(&pixels, w, h))
}

/// Writes BGRA `pixels` to a PNG file, on a COM-initialised thread.
pub fn save_png(path: &std::path::Path, pixels: &[u8], width: u32, height: u32) -> windows::core::Result<()> {
    // SAFETY: WIC objects on the calling thread; `pixels` outlives every call.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&windows::core::HSTRING::from(path.as_os_str()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(height, width * 4, pixels)?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// All of a picture, uncropped, as premultiplied BGRA: at its own size, or
/// at most this wide and high. A picture past 64 million pixels is refused.
pub fn decode_whole(bytes: &[u8], within: Option<(u32, u32)>) -> Option<(Vec<u8>, u32, u32)> {
    // SAFETY: WIC objects on the calling (COM-initialised) thread; the stream
    // reads from `bytes`, which outlives every call here.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let frame = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 64_000_000 {
            return None;
        }
        let scale = within.map_or(1.0, |(mw, mh)| (mw as f32 / w as f32).min(mh as f32 / h as f32).min(1.0));
        let (tw, th) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
        let converter = factory.CreateFormatConverter().ok()?;
        if (tw, th) == (w, h) {
            converter.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        } else {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
            converter.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        }
        let mut pixels = vec![0u8; (tw * th * 4) as usize];
        converter.CopyPixels(std::ptr::null(), tw * 4, &mut pixels).ok()?;
        Some((pixels, tw, th))
    }
}

/// A PNG in memory, made by what `fill` gives its one frame.
fn png_with(fill: impl FnOnce(&IWICImagingFactory, &windows::Win32::Graphics::Imaging::IWICBitmapFrameEncode) -> windows::core::Result<()>) -> Option<Vec<u8>> {
    use windows::Win32::System::Com::{STATFLAG_NONAME, STREAM_SEEK_SET};
    // SAFETY: WIC and a memory stream on the calling (COM-initialised)
    // thread; the stream is read back only as far as it's long.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = windows::Win32::UI::Shell::SHCreateMemStream(None)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).ok()?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).ok()?;
        let frame = frame?;
        frame.Initialize(None).ok()?;
        fill(&factory, &frame).ok()?;
        frame.Commit().ok()?;
        encoder.Commit().ok()?;
        let mut about = Default::default();
        stream.Stat(&mut about, STATFLAG_NONAME).ok()?;
        let mut png = vec![0u8; usize::try_from(about.cbSize).ok()?];
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut read = 0;
        stream.Read(png.as_mut_ptr().cast(), png.len() as u32, Some(&mut read)).ok().ok()?;
        (read as usize == png.len()).then_some(png)
    }
}

/// Packs a picture file of any kind (a BMP off the clipboard) into a PNG.
pub fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    png_with(|factory, frame| {
        // SAFETY: as in `png_with`; `bytes` outlives the call.
        unsafe {
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let from = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            frame.WriteSource(&from, std::ptr::null())
        }
    })
}

/// BGRA `pixels` as a PNG.
pub fn png_of(pixels: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    png_with(|_, frame| {
        // SAFETY: as in `png_with`; `pixels` outlives the call.
        unsafe {
            frame.SetSize(width, height)?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format)?;
            frame.WritePixels(height, width * 4, pixels)
        }
    })
}

/// The centred square of BGRA `pixels`, after trimming black bars (as
/// [`decode`] cuts it): how the theme reads a picture's key colour.
pub fn centre_square(pixels: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    square(pixels, w, h)
}

fn square(pixels: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (left, top, right, bottom) = content(pixels, w, h);
    let side = (right - left).min(bottom - top);
    let x0 = left + (right - left - side) / 2;
    let y0 = top + (bottom - top - side) / 2;
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in y0..y0 + side {
        let start = ((y * w + x0) * 4) as usize;
        out.extend_from_slice(&pixels[start..start + (side * 4) as usize]);
    }
    (out, side, side)
}

/// The part of the picture inside black letterbox / pillarbox bars (a 4:3
/// video thumbnail around a 16:9 frame); the whole picture when there are none.
fn content(pixels: &[u8], w: u32, h: u32) -> (u32, u32, u32, u32) {
    let dark = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        pixels[i].max(pixels[i + 1]).max(pixels[i + 2]) < 24
    };
    let row = |y: u32| (0..w).all(|x| dark(x, y));
    let column = |x: u32| (0..h).all(|y| dark(x, y));
    let (mut top, mut bottom) = (0, h);
    while top < bottom && row(top) {
        top += 1;
    }
    while bottom > top && row(bottom - 1) {
        bottom -= 1;
    }
    let (mut left, mut right) = (0, w);
    while left < right && column(left) {
        left += 1;
    }
    while right > left && column(right - 1) {
        right -= 1;
    }
    // Bars on one side only, or a mostly dark picture: keep it whole.
    let even = |a: u32, b: u32, n: u32| a.abs_diff(b) <= n / 20 + 1;
    let bars_v = top > 0 && even(top, h - bottom, h) && bottom - top >= h / 2;
    let bars_h = left > 0 && even(left, w - right, w) && right - left >= w / 2;
    (
        if bars_h { left } else { 0 },
        if bars_v { top } else { 0 },
        if bars_h { right } else { w },
        if bars_v { bottom } else { h },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A w×h picture: grey inside `inner` (left, top, right, bottom), black outside.
    fn picture(w: u32, h: u32, inner: (u32, u32, u32, u32)) -> Vec<u8> {
        let mut p = vec![0u8; (w * h * 4) as usize];
        for y in inner.1..inner.3 {
            for x in inner.0..inner.2 {
                let i = ((y * w + x) * 4) as usize;
                p[i..i + 4].copy_from_slice(&[(x % 200 + 40) as u8, 128, 128, 255]);
            }
        }
        p
    }

    #[test]
    fn wide_pictures_give_their_centre() {
        let p = picture(160, 90, (0, 0, 160, 90));
        let (out, w, h) = square(&p, 160, 90);
        assert_eq!((w, h), (90, 90));
        // The first pixel of the square is column 35 of the original.
        assert_eq!(out[0], 35 + 40);
    }

    #[test]
    fn letterbox_bars_are_trimmed_before_cropping() {
        // 4:3 thumbnail with a 16:9 frame inside (bars of 15 rows top and bottom).
        let p = picture(160, 120, (0, 15, 160, 105));
        let (out, w, h) = square(&p, 160, 120);
        assert_eq!((w, h), (90, 90));
        assert!(out.chunks(4).all(|px| px[1] == 128), "no black left in the cover");
    }

    #[test]
    fn dark_pictures_and_one_sided_borders_stay_whole() {
        let all_dark = picture(100, 100, (0, 0, 0, 0));
        assert_eq!(content(&all_dark, 100, 100), (0, 0, 100, 100));
        let bottom_only = picture(100, 100, (0, 0, 100, 80));
        assert_eq!(content(&bottom_only, 100, 100), (0, 0, 100, 100));
        let square_art = picture(64, 64, (0, 0, 64, 64));
        assert_eq!(square(&square_art, 64, 64).1, 64);
    }
}
