//! What was just copied, for the island. Respects the formats password
//! managers set to keep secrets out of clipboard viewers.

pub mod history;
pub mod whole;

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::{HSTRING, PCWSTR, w};

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
/// As much of a copied text as anyone will see.
const MOST_CHARACTERS: usize = 400;
/// A picture larger than this isn't shown.
const MOST_PICTURE_BYTES: usize = 64 * 1024 * 1024;

pub enum Copied {
    Text(String),
    /// A picture as a DIB: [`bmp_of`] makes a file of it.
    Image(Vec<u8>),
}

/// Sends WM_CLIPBOARDUPDATE to `hwnd` after every copy.
pub fn listen(hwnd: isize) -> bool {
    // SAFETY: registers our own window.
    unsafe { AddClipboardFormatListener(HWND(hwnd as *mut _)).is_ok() }
}

/// The formats a program copies along with what it wants left alone, as
/// password managers do. The first two say so by being there; the last says
/// with a number whether a history may keep the copy, 0 for no and 1 for yes.
const LEFT_ALONE: [&str; 2] = ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"];
const MAY_BE_KEPT: &str = "CanIncludeInClipboardHistory";

/// Whether the program that copied wants it left alone, by the formats the
/// copy `has` and what the last of them says (`may_be_kept`): one that's there
/// and can't be read counts as no. The one rule for the clipboard as it is and
/// for Windows' history.
fn left_alone(has: impl Fn(&str) -> bool, may_be_kept: impl FnOnce() -> Option<bool>) -> bool {
    LEFT_ALONE.iter().any(|f| has(f)) || (has(MAY_BE_KEPT) && may_be_kept() != Some(true))
}

/// [`left_alone`] for what's on the clipboard now, which is open.
fn private() -> bool {
    let id = |name: &str| format(PCWSTR(HSTRING::from(name).as_ptr()));
    // SAFETY: an availability check, and a block read while the clipboard is open.
    let has = |name: &str| unsafe { id(name) != 0 && IsClipboardFormatAvailable(id(name)).is_ok() };
    // SAFETY: as above.
    left_alone(has, || unsafe { GetClipboardData(id(MAY_BE_KEPT)).ok().and_then(|h| with_block(h, says_yes)) })
}

fn says_yes(bytes: &[u8]) -> bool {
    bytes.get(..4).is_some_and(|b| b != [0; 4])
}

/// Gives `read` the bytes of a clipboard block, in place.
unsafe fn with_block<T>(handle: HANDLE, read: impl FnOnce(&[u8]) -> T) -> Option<T> {
    let global = HGLOBAL(handle.0);
    // SAFETY: (for the caller) a block from an open clipboard; it stays locked
    // for as long as `read` looks at it.
    unsafe {
        let ptr = GlobalLock(global);
        if ptr.is_null() {
            return None;
        }
        let out = read(std::slice::from_raw_parts(ptr as *const u8, GlobalSize(global)));
        let _ = GlobalUnlock(global);
        Some(out)
    }
}

/// The start of a text as far as it's shown, however long it is.
fn text_of(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).take(MOST_CHARACTERS).collect();
    String::from_utf16_lossy(&units)
}

/// Reads the clipboard; None when empty, private, or busy. Asks the app that
/// copied, which can take its time, so not for the UI thread.
pub fn read() -> Option<Copied> {
    // SAFETY: the clipboard is opened and closed here; nothing outlives it.
    unsafe {
        OpenClipboard(None).ok()?;
        let result = (|| {
            if private() {
                return None;
            }
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
                let text = with_block(GetClipboardData(CF_UNICODETEXT).ok()?, text_of)?;
                return (!text.trim().is_empty()).then_some(Copied::Text(text));
            }
            if IsClipboardFormatAvailable(CF_DIB).is_ok() {
                let dib = with_block(GetClipboardData(CF_DIB).ok()?, |dib| (dib.len() <= MOST_PICTURE_BYTES).then(|| dib.to_vec()))??;
                return Some(Copied::Image(dib));
            }
            None
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Puts `text` on the clipboard, as Ctrl+C would; false when it's busy.
pub fn set_text(text: &str) -> bool {
    use windows::Win32::System::DataExchange::{EmptyClipboard, SetClipboardData};
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the block is sized for the text and its end, written while
    // locked, and handed to the clipboard, which owns it from then on; it's
    // freed here only when the clipboard didn't take it.
    unsafe {
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) else { return false };
        let at = GlobalLock(block).cast::<u16>();
        if at.is_null() {
            let _ = GlobalFree(Some(block));
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), at, units.len());
        let _ = GlobalUnlock(block);
        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(Some(block));
            return false;
        }
        let set = EmptyClipboard().is_ok() && SetClipboardData(CF_UNICODETEXT, Some(HANDLE(block.0))).is_ok();
        let _ = CloseClipboard();
        if !set {
            let _ = GlobalFree(Some(block));
        }
        set
    }
}

/// Project Night Sky's own mark on a secret it copied, to know it again.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Mark(u64);

const MARK: windows::core::PCWSTR = w!("Project Night Sky secret");

/// A block of the clipboard's with these bytes in it.
unsafe fn block_of(bytes: &[u8]) -> Option<HGLOBAL> {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
    // SAFETY: sized for the bytes and written while locked.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).ok()?;
        let at = GlobalLock(block).cast::<u8>();
        if at.is_null() {
            let _ = GlobalFree(Some(block));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
        let _ = GlobalUnlock(block);
        Some(block)
    }
}

/// Puts these formats on the clipboard in place of what's there, all or none
/// that matter: false when it's busy or the first didn't go on.
pub(crate) fn set_formats(formats: &[(u32, Vec<u8>)]) -> bool {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::DataExchange::{EmptyClipboard, SetClipboardData};
    if formats.is_empty() || formats.iter().any(|(f, _)| *f == 0) {
        return false;
    }
    // SAFETY: each block is the clipboard's once it takes it, and freed here
    // when it doesn't; the clipboard is closed again on every way out.
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let mut set = EmptyClipboard().is_ok();
        for (format, bytes) in formats {
            if !set {
                break;
            }
            let Some(block) = block_of(bytes) else {
                set = false;
                break;
            };
            if SetClipboardData(*format, Some(HANDLE(block.0))).is_err() {
                let _ = GlobalFree(Some(block));
                set = false;
            }
        }
        if !set {
            // Half of it is worse than none: a secret without its flags.
            let _ = EmptyClipboard();
        }
        let _ = CloseClipboard();
        set
    }
}

fn format(name: PCWSTR) -> u32 {
    // SAFETY: registers or finds a format by its name.
    unsafe { RegisterClipboardFormatW(name) }
}

/// A text as the clipboard keeps it.
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect()
}

/// Copies a secret: with the formats that keep it out of Windows' clipboard
/// history, its cloud and other programs' histories, and a mark to take it
/// off again by. None when the clipboard is busy.
pub fn set_secret(text: &str) -> Option<Mark> {
    use std::hash::{BuildHasher, Hasher};
    let mark = std::collections::hash_map::RandomState::new().build_hasher().finish();
    let no = 0u32.to_le_bytes().to_vec();
    let formats = [
        // The flags first: whoever looks sees them whatever comes after.
        (format(w!("ExcludeClipboardContentFromMonitorProcessing")), vec![0]),
        (format(w!("CanIncludeInClipboardHistory")), no.clone()),
        (format(w!("CanUploadToCloudClipboard")), no),
        (format(MARK), mark.to_le_bytes().to_vec()),
        (CF_UNICODETEXT, wide(text)),
    ];
    set_formats(&formats).then_some(Mark(mark))
}

/// Takes a secret off the clipboard if it's still what's there. False when
/// the clipboard is busy: try again. What else is there isn't looked at.
pub fn clear_secret(mark: &Mark) -> bool {
    // SAFETY: the clipboard is opened and closed here; nothing outlives it.
    unsafe {
        let ours = format(MARK);
        if IsClipboardFormatAvailable(ours).is_err() {
            return true;
        }
        if OpenClipboard(None).is_err() {
            return false;
        }
        let same = GetClipboardData(ours).ok().and_then(|h| with_block(h, |b| b.get(..8) == Some(&mark.0.to_le_bytes()[..]))).unwrap_or(false);
        let cleared = !same || windows::Win32::System::DataExchange::EmptyClipboard().is_ok();
        let _ = CloseClipboard();
        cleared
    }
}

/// A BMP file: the DIB with a 14-byte file header in front. `None` when the
/// DIB's header can't be true: any program can put anything on the clipboard.
pub fn bmp_of(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);
    let colors = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);
    let bit_count = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let masks = if compression == 3 && header_size == 40 { 12 } else { 0 };
    let colors = if bit_count <= 8 && colors == 0 { 1 << bit_count } else { colors };
    let offset = colors.checked_mul(4)?.checked_add(header_size)?.checked_add(14 + masks)?;
    let size = u32::try_from(14 + dib.len()).ok()?;
    if header_size < 40 || offset > size {
        return None;
    }
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&size.to_le_bytes());
    bmp.extend_from_slice(&[0, 0, 0, 0]);
    bmp.extend_from_slice(&offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

/// A clipboard of the tests' own: a window station has its own clipboard, so
/// one nobody sees keeps the person's out of it. It holds for the whole
/// program, so each such test runs itself again in a program of its own.
/// Windows gives them all the same unseen station, so they take turns.
#[cfg(test)]
pub(crate) mod apart {
    use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, SetProcessWindowStation, SetThreadDesktop};
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    use windows::core::{PCWSTR, w};

    const MARK: &str = "NIGHTSKY_CLIPBOARD_APART";

    /// Runs `test` (the calling test, by its full name) with a clipboard apart.
    pub fn run(name: &str, test: impl FnOnce()) {
        if std::env::var(MARK).is_ok_and(|n| n == name) {
            const ALL: u32 = 0x1000_0000;
            // SAFETY: a station and a desktop of this program's own, set before
            // anything here has a window; both end with it.
            unsafe {
                let station = CreateWindowStationW(PCWSTR::null(), 0, ALL, None).expect("a station");
                SetProcessWindowStation(station).expect("the station is this program's");
                let desk = CreateDesktopW(w!("apart"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), ALL, None).expect("a desktop");
                SetThreadDesktop(desk).expect("the desktop is this thread's");
                // Held until this program ends.
                let turn = CreateMutexW(None, false, w!("Local\\NightSky clipboard tests")).expect("a turn");
                WaitForSingleObject(turn, 60_000);
                super::OpenClipboard(None).expect("the clipboard apart");
                let _ = windows::Win32::System::DataExchange::EmptyClipboard();
                let _ = super::CloseClipboard();
            }
            test();
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args([name, "--exact", "--nocapture", "--include-ignored"]).env(MARK, name).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&out.stderr));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_copied_with_its_flags_and_cleared_only_while_its_there() {
        apart::run("clipboard::tests::a_secret_is_copied_with_its_flags_and_cleared_only_while_its_there", || {
            assert!(read().is_none(), "the clipboard apart is empty");
            let mark = set_secret("482910").expect("it's copied");
            assert!(private(), "viewers are told to leave it");
            assert!(read().is_none(), "and Project Night Sky's own does");
            // SAFETY: this program's own clipboard, opened and closed here.
            unsafe {
                OpenClipboard(None).unwrap();
                assert_eq!(with_block(GetClipboardData(CF_UNICODETEXT).unwrap(), text_of).as_deref(), Some("482910"));
                for name in [w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
                    assert_eq!(with_block(GetClipboardData(format(name)).unwrap(), |b| b[..4].to_vec()), Some(vec![0; 4]));
                }
                CloseClipboard().unwrap();
            }
            assert!(clear_secret(&mark));
            // SAFETY: a plain query.
            assert!(unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.is_err(), "gone after its minute");
            // Copied over: what's there now stays.
            let mark = set_secret("482910").unwrap();
            assert!(set_text("made-up words"));
            assert!(clear_secret(&mark));
            assert!(matches!(read(), Some(Copied::Text(t)) if t == "made-up words"));
            // A newer secret isn't the older one's to clear.
            let old = set_secret("111111").unwrap();
            let new = set_secret("222222").unwrap();
            assert!(clear_secret(&old) && private(), "the newer is still there");
            assert!(clear_secret(&new) && !private());
        });
    }

    #[test]
    fn a_text_stops_at_its_end_or_at_the_cut() {
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        assert_eq!(text_of(&wide("hello\0world")), "hello");
        assert_eq!(text_of(&wide(&"x".repeat(MOST_CHARACTERS * 2))).len(), MOST_CHARACTERS);
    }

    #[test]
    fn a_bmp_is_the_dib_behind_a_header_that_finds_its_pixels() {
        let mut dib = vec![0u8; 44];
        dib[0] = 40;
        dib[14] = 32;
        let bmp = bmp_of(&dib).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(u32::from_le_bytes([bmp[2], bmp[3], bmp[4], bmp[5]]), 58);
        assert_eq!(u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]), 54);
        assert_eq!(bmp_of(&[0; 39]), None);
    }

    #[test]
    fn a_text_of_nothing_or_of_half_a_character_is_empty() {
        assert_eq!(text_of(&[]), "");
        assert_eq!(text_of(&[0x41]), "");
        assert_eq!(text_of(&[0, 0, 0x41, 0]), "");
    }

    #[test]
    fn a_text_with_no_end_or_a_broken_character_still_reads() {
        assert_eq!(text_of(&[0x41, 0, 0x42, 0, 0x43]), "AB");
        assert_eq!(text_of(&[0x00, 0xD8, 0x41, 0]), "\u{FFFD}A");
    }

    /// A DIB of `len` bytes with these header fields, and no other.
    fn dib(header_size: u32, bits: u16, compression: u32, colors: u32, len: usize) -> Vec<u8> {
        let mut dib = vec![0u8; len];
        dib[..4].copy_from_slice(&header_size.to_le_bytes());
        dib[14..16].copy_from_slice(&bits.to_le_bytes());
        dib[16..20].copy_from_slice(&compression.to_le_bytes());
        dib[32..36].copy_from_slice(&colors.to_le_bytes());
        dib
    }

    /// Where the file says its pixels start.
    fn pixels_at(dib: &[u8]) -> Option<u32> {
        let bmp = bmp_of(dib)?;
        assert_eq!(bmp[14..], *dib);
        Some(u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]))
    }

    #[test]
    fn the_pixels_are_found_past_masks_and_palettes() {
        // Colour masks follow a plain header.
        assert_eq!(pixels_at(&dib(40, 32, 3, 0, 60)), Some(14 + 40 + 12));
        // A later header holds them itself.
        assert_eq!(pixels_at(&dib(124, 32, 3, 0, 128)), Some(14 + 124));
        // A full palette, or as much of one as is in use.
        assert_eq!(pixels_at(&dib(40, 8, 0, 0, 40 + 1024)), Some(14 + 40 + 1024));
        assert_eq!(pixels_at(&dib(40, 8, 0, 2, 48)), Some(14 + 40 + 8));
        assert_eq!(pixels_at(&dib(40, 1, 0, 0, 48)), Some(14 + 40 + 8));
        // True colour with a few colours listed for old screens.
        assert_eq!(pixels_at(&dib(40, 24, 0, 3, 52)), Some(14 + 40 + 12));
    }

    #[test]
    fn a_header_too_small_to_be_one_is_refused() {
        assert_eq!(bmp_of(&dib(0, 32, 0, 0, 44)), None);
        assert_eq!(bmp_of(&dib(12, 32, 0, 0, 44)), None);
        assert_eq!(bmp_of(&dib(39, 32, 0, 0, 44)), None);
    }

    #[test]
    fn sizes_that_run_past_the_end_are_refused() {
        assert_eq!(bmp_of(&dib(45, 32, 0, 0, 44)), None);
        assert_eq!(bmp_of(&dib(40, 32, 3, 0, 44)), None);
        assert_eq!(bmp_of(&dib(40, 8, 0, 0, 44)), None);
        assert_eq!(bmp_of(&dib(40, 24, 0, 2, 44)), None);
    }

    #[test]
    fn sizes_too_big_to_add_up_are_refused() {
        assert_eq!(bmp_of(&dib(u32::MAX, 32, 0, 0, 44)), None);
        assert_eq!(bmp_of(&dib(u32::MAX - 13, 32, 0, 0, 44)), None);
        assert_eq!(bmp_of(&dib(40, 24, 0, u32::MAX, 44)), None);
        assert_eq!(bmp_of(&dib(40, 8, 0, 0x4000_0000, 44)), None);
        assert_eq!(bmp_of(&dib(40, 32, 3, 0x3FFF_FFF0, 44)), None);
    }

    #[test]
    fn an_exact_fit_with_no_pixels_left_is_still_whole() {
        assert_eq!(pixels_at(&dib(40, 32, 0, 0, 40)), Some(14 + 40));
    }
}
