//! A whole copy, for the clipboard panel: the words with their formatting, or
//! a picture as a PNG, and putting one back to paste it.
//!
//! What a program marks as private is never read, nor what a password manager
//! copied. Copied files aren't kept: only their paths would be.

use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, GetClipboardOwner, IsClipboardFormatAvailable, OpenClipboard};
use windows::core::w;

use super::{CF_DIB, CF_UNICODETEXT, Copied, MOST_CHARACTERS, MOST_PICTURE_BYTES, bmp_of, format, history, private, set_formats, wide, with_block};
use crate::image;

/// A text longer than this isn't kept, in bytes of UTF-16: half of one would
/// be worse than none.
const MOST_TEXT_BYTES: usize = 2 * 1024 * 1024;
/// Formatting bigger than this is left out; the words stay.
const MOST_FORMAT_BYTES: usize = 512 * 1024;
/// A picture whose PNG is bigger than this isn't kept.
pub const MOST_PNG_BYTES: usize = 8 * 1024 * 1024;
/// Nor one with more pixels than this (8K has 33 million): it takes four bytes
/// for each to put back, however small it's packed.
const MOST_PIXELS: u64 = 40_000_000;
const CF_HDROP: u32 = 15;

/// Project Night Sky's own mark on a copy it put back.
const AGAIN: windows::core::PCWSTR = w!("Project Night Sky clip");

#[derive(Clone, PartialEq, Eq)]
pub enum Whole {
    Text { text: String, html: Option<Vec<u8>>, rtf: Option<Vec<u8>> },
    /// A picture as a PNG.
    Picture(Vec<u8>),
}

/// What's copied is the user's own: a log gets its size only.
impl std::fmt::Debug for Whole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text { text, .. } => write!(f, "Text({} bytes)", text.len()),
            Self::Picture(png) => write!(f, "Picture({} bytes)", png.len()),
        }
    }
}

impl Whole {
    /// The bytes it takes.
    pub fn size(&self) -> usize {
        match self {
            Self::Text { text, html, rtf } => text.len() + html.as_ref().map_or(0, Vec::len) + rtf.as_ref().map_or(0, Vec::len),
            Self::Picture(png) => png.len(),
        }
    }
}

/// What a look at the clipboard found.
pub enum Taken {
    /// One Project Night Sky put back itself, by its number.
    Again(u64),
    New {
        /// What the island shows of it.
        shown: Copied,
        /// All of it, when it may be kept.
        whole: Option<Whole>,
        /// The program that copied it (`chrome.exe`), if Windows knows.
        from: String,
    },
}

fn has(format: u32) -> bool {
    // SAFETY: a plain query.
    format != 0 && unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// A block's bytes, up to `most`.
unsafe fn bytes(format: u32, most: usize) -> Option<Vec<u8>> {
    // SAFETY: (for the caller) the clipboard is open.
    unsafe { with_block(GetClipboardData(format).ok()?, |b| (b.len() <= most).then(|| b.to_vec()))? }
}

/// Formatting ends at its zero: a block can be longer than what's in it.
fn ended(mut bytes: Vec<u8>) -> Vec<u8> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    bytes.truncate(end);
    bytes
}

/// Whether a program by this file name is a password manager.
pub fn keeps_secrets(exe: &str) -> bool {
    let squashed: String = exe.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    history::PASSWORD_MANAGERS.iter().any(|p| squashed.contains(p))
}

/// Opens the clipboard, waiting a little for whoever has it.
fn opened() -> bool {
    for wait in [0, 10, 20, 40, 80] {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        // SAFETY: closed by the caller.
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
    }
    false
}

enum Raw {
    Text(String, bool, Option<Vec<u8>>, Option<Vec<u8>>),
    Dib(Vec<u8>, Option<Vec<u8>>),
}

/// A DIB's width and height, by its header: nothing is unpacked. Its height is
/// negative when it goes from the top down.
pub fn dib_size(dib: &[u8]) -> Option<(u32, u32)> {
    let int = |at: usize| Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?).unsigned_abs());
    Some((int(4)?, int(8)?))
}

/// A PNG's, by the header it has to start with.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let int = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    (png.starts_with(b"\x89PNG\r\n\x1a\n") && png.get(12..16)? == b"IHDR").then_some(())?;
    Some((int(16)?, int(20)?))
}

/// Whether a picture that says it's this big is worth unpacking: a few bytes
/// can claim to be any size.
pub fn fits(size: Option<(u32, u32)>) -> bool {
    size.is_some_and(|(w, h)| w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MOST_PIXELS)
}

/// Reads the clipboard once, for the island and, when `keep`, for the panel.
/// None when it's empty, private or busy. Asks the program that copied, and
/// packs a picture, so not for the UI thread; that thread has COM.
pub fn take(keep: bool) -> Option<Taken> {
    if !opened() {
        return None;
    }
    // SAFETY: the clipboard is open here and closed on every way out; nothing
    // of it outlives that.
    let (raw, from) = unsafe {
        let found = (|| {
            if private() {
                return None;
            }
            if let Some(id) = Some(format(AGAIN)).filter(|f| has(*f)).and_then(|f| bytes(f, 64)) {
                return Some(Err(u64::from_le_bytes(id.get(..8)?.try_into().ok()?)));
            }
            let from = GetClipboardOwner().ok().map(|h| crate::focus::exe_of_window(h.0 as isize)).unwrap_or_default();
            let keep = keep && !keeps_secrets(&from);
            let formatted = |name| keep.then(|| bytes(format(name), MOST_FORMAT_BYTES)).flatten().map(ended).filter(|b| !b.is_empty());
            if has(CF_UNICODETEXT) {
                let (text, all) = with_block(GetClipboardData(CF_UNICODETEXT).ok()?, |b| {
                    let all = keep && b.len() <= MOST_TEXT_BYTES;
                    let units = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0);
                    let units: Vec<u16> = if all { units.collect() } else { units.take(MOST_CHARACTERS).collect() };
                    (String::from_utf16_lossy(&units), all)
                })?;
                if text.trim().is_empty() {
                    return None;
                }
                let (html, rtf) = if all && !has(CF_HDROP) { (formatted(w!("HTML Format")), formatted(w!("Rich Text Format"))) } else { (None, None) };
                return Some(Ok((Raw::Text(text, all, html, rtf), from)));
            }
            if has(CF_DIB) {
                let dib = bytes(CF_DIB, MOST_PICTURE_BYTES)?;
                let png = keep.then(|| bytes(format(w!("PNG")), MOST_PNG_BYTES)).flatten().filter(|b| fits(png_size(b)));
                return Some(Ok((Raw::Dib(dib, png), from)));
            }
            None
        })();
        let _ = CloseClipboard();
        match found? {
            Err(id) => return Some(Taken::Again(id)),
            Ok(found) => found,
        }
    };
    Some(match raw {
        Raw::Text(text, all, html, rtf) => {
            let shown = Copied::Text(text.chars().take(MOST_CHARACTERS).collect());
            Taken::New { shown, whole: all.then_some(Whole::Text { text, html, rtf }), from }
        }
        Raw::Dib(dib, png) => {
            let keep = keep && !keeps_secrets(&from) && fits(dib_size(&dib));
            let png = png.or_else(|| keep.then(|| image::to_png(&bmp_of(&dib)?)).flatten()).filter(|p| p.len() <= MOST_PNG_BYTES);
            Taken::New { shown: Copied::Image(dib), whole: png.map(Whole::Picture), from }
        }
    })
}

/// A picture as every program takes one: a DIB, what's clear in it on white.
fn dib_of(png: &[u8]) -> Option<Vec<u8>> {
    let (pixels, w, h) = image::decode_whole(png, None)?;
    let mut dib = Vec::with_capacity(40 + pixels.len());
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(w as i32).to_le_bytes());
    dib.extend_from_slice(&(h as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
    dib.extend_from_slice(&[0; 16]);
    // From the foot up, as a DIB is.
    for row in pixels.chunks_exact(w as usize * 4).rev() {
        for px in row.chunks_exact(4) {
            let white = 255 - px[3];
            dib.extend_from_slice(&[px[0].saturating_add(white), px[1].saturating_add(white), px[2].saturating_add(white), 255]);
        }
    }
    Some(dib)
}

/// Puts a copy back on the clipboard; `plain`: only its words. `id` is what
/// [`take`] then knows it by. False when the clipboard stays busy.
pub fn put(whole: &Whole, plain: bool, id: u64) -> bool {
    let mut formats = vec![(format(AGAIN), id.to_le_bytes().to_vec())];
    match whole {
        Whole::Text { text, html, rtf } => {
            formats.push((CF_UNICODETEXT, wide(text)));
            for (name, bytes) in [(w!("HTML Format"), html), (w!("Rich Text Format"), rtf)] {
                if let Some(bytes) = bytes.as_ref().filter(|_| !plain) {
                    formats.push((format(name), bytes.iter().copied().chain([0]).collect()));
                }
            }
        }
        Whole::Picture(png) => {
            let Some(dib) = dib_of(png) else { return false };
            formats.push((format(w!("PNG")), png.clone()));
            formats.push((CF_DIB, dib));
        }
    }
    [0, 15, 40, 100].into_iter().any(|wait| {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        set_formats(&formats)
    })
}

#[cfg(test)]
mod tests {
    use super::super::{apart, set_secret, set_text};
    use super::*;

    fn com() {
        // SAFETY: COM for this test's thread, as the worker has.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    }

    fn whole(t: Option<Taken>) -> Option<Whole> {
        match t {
            Some(Taken::New { whole, .. }) => whole,
            _ => None,
        }
    }

    #[test]
    fn words_keep_their_formatting_and_go_back_with_or_without_it() {
        apart::run("clipboard::whole::tests::words_keep_their_formatting_and_go_back_with_or_without_it", || {
            let (html, rtf) = (format(w!("HTML Format")), format(w!("Rich Text Format")));
            assert!(set_formats(&[(CF_UNICODETEXT, wide("made-up words")), (html, b"<b>made-up</b> words\0\0\0".to_vec()), (rtf, b"{\\rtf1 made-up}\0".to_vec())]));
            let copy = whole(take(true)).expect("it's kept");
            assert_eq!(copy, Whole::Text { text: "made-up words".into(), html: Some(b"<b>made-up</b> words".to_vec()), rtf: Some(b"{\\rtf1 made-up}".to_vec()) });
            assert_eq!(whole(take(false)), None, "nothing is kept when nothing is to be");
            assert!(put(&copy, false, 7));
            assert!(matches!(take(true), Some(Taken::Again(7))), "Project Night Sky knows its own");
            assert!(has(html) && has(rtf) && has(CF_UNICODETEXT));
            assert!(put(&copy, true, 8));
            assert!(!has(html) && !has(rtf) && has(CF_UNICODETEXT), "plain is the words alone");
        });
    }

    #[test]
    fn a_small_file_that_says_its_huge_is_never_unpacked() {
        let dib = |w: i32, h: i32| [40i32.to_le_bytes(), w.to_le_bytes(), h.to_le_bytes()].concat();
        assert_eq!(dib_size(&dib(3840, -2160)), Some((3840, 2160)), "from the top down");
        assert!(fits(dib_size(&dib(7680, 4320))), "8K");
        assert!(!fits(dib_size(&dib(60_000, 60_000))) && !fits(dib_size(&dib(i32::MIN, i32::MIN))) && !fits(dib_size(&dib(0, 9))));
        assert!(!fits(dib_size(&[40, 0, 0])));
        let png = |w: u32, h: u32| [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &w.to_be_bytes(), &h.to_be_bytes()].concat();
        assert_eq!(png_size(&png(640, 480)), Some((640, 480)));
        assert!(!fits(png_size(&png(100_000, 100_000))) && png_size(&png(640, 480)[..20]).is_none() && png_size(&dib(640, 480)).is_none());
        com();
        let real = image::png_of(&[7; 4 * 5 * 4], 5, 4).unwrap();
        assert_eq!(png_size(&real), Some((5, 4)), "as Windows writes one");
        assert_eq!(dib_size(&dib_of(&real).unwrap()), Some((5, 4)));
    }

    #[test]
    fn a_private_copy_is_never_read_and_a_long_one_isnt_cut() {
        apart::run("clipboard::whole::tests::a_private_copy_is_never_read_and_a_long_one_isnt_cut", || {
            for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore"), w!("CanIncludeInClipboardHistory")] {
                assert!(set_formats(&[(format(name), vec![0; 4]), (CF_UNICODETEXT, wide("a made-up secret"))]));
                assert!(take(true).is_none());
            }
            // One that says it may be in a history isn't private; one that
            // says nothing that can be read is.
            let may = format(w!("CanIncludeInClipboardHistory"));
            assert!(set_formats(&[(may, 1u32.to_le_bytes().to_vec()), (CF_UNICODETEXT, wide("made-up words"))]));
            assert!(whole(take(true)).is_some());
            assert!(set_formats(&[(may, 1u32.to_le_bytes().to_vec()), (format(w!("Clipboard Viewer Ignore")), vec![0]), (CF_UNICODETEXT, wide("a made-up secret"))]));
            assert!(take(true).is_none());
            assert!(set_secret("482910").is_some());
            assert!(take(true).is_none());
            assert!(set_text(&"x".repeat(100_000)));
            assert!(matches!(whole(take(true)), Some(Whole::Text { text, .. }) if text.len() == 100_000));
            assert!(set_text(&"x".repeat(MOST_TEXT_BYTES / 2 + 10)));
            let taken = take(true);
            assert!(matches!(&taken, Some(Taken::New { shown: Copied::Text(t), whole: None, .. }) if t.len() == MOST_CHARACTERS), "shown, not half kept");
            assert!(set_text("   \r\n"));
            assert!(take(true).is_none());
        });
        for exe in ["1Password.exe", "Bitwarden.exe", "KeePassXC.exe", "Proton Pass.exe"] {
            assert!(keeps_secrets(exe), "{exe}");
        }
        assert!(!keeps_secrets("chrome.exe") && !keeps_secrets(""));
    }

    #[test]
    fn a_picture_is_kept_small_and_goes_back_as_it_was() {
        apart::run("clipboard::whole::tests::a_picture_is_kept_small_and_goes_back_as_it_was", || {
            com();
            // Two rows of three: red, green, blue over white, grey, black.
            let pixels: Vec<u8> = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255], [128, 128, 128], [0, 0, 0]].iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect();
            let png = image::png_of(&pixels, 3, 2).unwrap();
            let dib = dib_of(&png).unwrap();
            assert!(set_formats(&[(CF_DIB, dib.clone())]));
            let Some(Whole::Picture(kept)) = whole(take(true)) else { panic!("it's kept") };
            assert_eq!(image::decode_whole(&kept, None).unwrap(), (pixels, 3, 2));
            assert!(put(&Whole::Picture(kept), false, 3));
            assert!(has(format(w!("PNG"))) && has(CF_DIB));
            // SAFETY: this program's own clipboard, opened and closed here.
            unsafe {
                OpenClipboard(None).unwrap();
                assert_eq!(bytes(CF_DIB, MOST_PICTURE_BYTES).unwrap(), dib);
                CloseClipboard().unwrap();
            }
            // Whatever else is copied with it, garbage is no picture.
            assert!(set_formats(&[(CF_DIB, vec![9; 100])]));
            assert_eq!(whole(take(true)), None);
        });
    }

    /// What a 4K picture costs to keep and to put back.
    #[test]
    #[ignore = "measures"]
    fn what_a_big_picture_costs() {
        com();
        let (w, h) = (3840u32, 2160u32);
        // A page of made-up text on grey: what a screenshot is mostly.
        let pixels: Vec<u8> = (0..w * h).flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let ink = y % 24 < 14 && (x.wrapping_mul(2_654_435_761) ^ (y * 40_503)) % 7 < 2 && x % 900 < 700;
            let v = if ink { (x % 90) as u8 } else { 238 };
            [v, v, v.saturating_add((y / 40) as u8 % 9), 255]
        }).collect();
        let png = image::png_of(&pixels, w, h).unwrap();
        let bmp = bmp_of(&dib_of(&png).unwrap()).unwrap();
        for _ in 0..3 {
            let began = std::time::Instant::now();
            let packed = image::to_png(&bmp).unwrap();
            let pack = began.elapsed();
            let began = std::time::Instant::now();
            let small = image::decode_whole(&packed, Some((176, 112))).unwrap();
            let thumb = began.elapsed();
            let began = std::time::Instant::now();
            let dib = dib_of(&packed).unwrap();
            println!("4K: {:.1} MB copied, {:.2} MB kept, packed in {pack:?}, small picture {}x{} in {thumb:?}, back in {:?}", dib.len() as f64 / 1e6, packed.len() as f64 / 1e6, small.1, small.2, began.elapsed());
        }
    }
}
