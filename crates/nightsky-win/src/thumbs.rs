//! Pictures of things through the Windows shell: a photo's thumbnail (from the
//! thumbnail cache, so a folder of wallpapers is quick), a program's or a
//! Store app's icon, a game cover. One call for all of them.
//!
//! Needs COM on the calling thread.

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HBITMAP,
    HGDIOBJ,
};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_INCACHEONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY};
use windows::core::HSTRING;

/// (premultiplied BGRA pixels, width, height) of `what` (a path, or a
/// `shell:AppsFolder\<app id>` name), at most `px` on its longer side.
pub fn load(what: &str, px: u32) -> Option<(Vec<u8>, u32, u32)> {
    load_as(what, px, false)
}

/// The same, or with `icon` its icon and never a thumbnail, which for a file
/// that's only online could fetch it.
pub fn load_as(what: &str, px: u32, icon: bool) -> Option<(Vec<u8>, u32, u32)> {
    get(what, px, if icon { SIIGBF_BIGGERSIZEOK | SIIGBF_ICONONLY } else { SIIGBF_BIGGERSIZEOK })
}

/// What's asked for when a window shows many at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only {
    /// The icon, never a thumbnail.
    Icon,
    /// A thumbnail Windows has already made: quick, or nothing.
    Cached,
    /// A thumbnail, made now if need be; nothing for a file that has none.
    Thumbnail,
}

/// The same, in exactly the size asked for, as Windows scales it.
pub fn load_only(what: &str, px: u32, only: Only) -> Option<(Vec<u8>, u32, u32)> {
    let how = match only {
        Only::Icon => SIIGBF_ICONONLY,
        Only::Cached => SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY,
        Only::Thumbnail => SIIGBF_THUMBNAILONLY,
    };
    get(what, px, SIIGBF_RESIZETOFIT | how)
}

fn get(what: &str, px: u32, how: SIIGBF) -> Option<(Vec<u8>, u32, u32)> {
    // SAFETY: shell and GDI calls on this thread; the bitmap is deleted here.
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(what), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: px as i32, cy: px as i32 }, how).ok()?;
        let pixels = pixels_of(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let (mut pixels, w, h) = pixels?;
        fix_alpha(&mut pixels);
        Some(fit(pixels, w, h, px))
    }
}

/// The bitmap's pixels as top-down 32-bit BGRA.
unsafe fn pixels_of(bitmap: HBITMAP) -> Option<(Vec<u8>, u32, u32)> {
    // SAFETY: (for the caller) a live bitmap; the DC is deleted here.
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth.unsigned_abs(), info.bmHeight.unsigned_abs());
        if w == 0 || h == 0 {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h, Some(pixels.as_mut_ptr() as *mut _), &mut header, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        (lines == h as i32).then_some((pixels, w, h))
    }
}

/// Photos come back with no alpha at all (opaque); icons with straight or
/// premultiplied alpha. Makes all of them premultiplied.
pub(crate) fn fix_alpha(pixels: &mut [u8]) {
    if pixels.chunks(4).all(|p| p[3] == 0) {
        pixels.chunks_mut(4).for_each(|p| p[3] = 255);
        return;
    }
    let straight = pixels.chunks(4).any(|p| p[0].max(p[1]).max(p[2]) > p[3]);
    if straight {
        for p in pixels.chunks_mut(4) {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = (*c as u32 * a / 255) as u8;
            }
        }
    }
}

/// Shrinks a picture the shell gave bigger than asked (nearest neighbour is
/// enough: the island scales it again with a good filter).
fn fit(pixels: Vec<u8>, w: u32, h: u32, px: u32) -> (Vec<u8>, u32, u32) {
    let longer = w.max(h);
    if longer <= px {
        return (pixels, w, h);
    }
    let (nw, nh) = ((w * px / longer).max(1), (h * px / longer).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        let sy = y * h / nh;
        for x in 0..nw {
            let i = ((sy * w + x * w / nw) * 4) as usize;
            out.extend_from_slice(&pixels[i..i + 4]);
        }
    }
    (out, nw, nh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_photos_and_straight_icons_become_premultiplied() {
        let mut photo = vec![10, 20, 30, 0, 40, 50, 60, 0];
        fix_alpha(&mut photo);
        assert_eq!(photo, [10, 20, 30, 255, 40, 50, 60, 255]);
        let mut icon = vec![200, 100, 0, 128];
        fix_alpha(&mut icon);
        assert_eq!(icon, [100, 50, 0, 128]);
        let mut already = vec![100, 50, 0, 128];
        fix_alpha(&mut already);
        assert_eq!(already, [100, 50, 0, 128]);
    }

    #[test]
    fn big_pictures_shrink_to_fit() {
        let (p, w, h) = fit(vec![0; 400 * 200 * 4], 400, 200, 100);
        assert_eq!((w, h, p.len()), (100, 50, 100 * 50 * 4));
    }
}
