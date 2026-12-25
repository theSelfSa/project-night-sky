//! Keyboard layouts, and what a key held with Ctrl, Alt and Shift types on them.
//!
//! On a layout with AltGr, Windows sends AltGr as Ctrl+Alt and takes Ctrl+Alt
//! for AltGr, so Ctrl+Alt+Shift+A is AltGr+Shift+A: on Polish (Programmers)
//! that's Ą. A global shortcut on that chord gets the key before the app turns
//! it into the letter, and the letter is never typed. Nothing here loads,
//! switches or installs a layout: it asks about the ones you have.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL, MAPVK_VK_TO_VSC, MapVirtualKeyExW, ToUnicodeEx};

/// The virtual keys of Shift, Ctrl and Alt, the either-side ones first.
const SHIFT: [usize; 2] = [0x10, 0xA0];
const CTRL: [usize; 2] = [0x11, 0xA2];
const ALT: [usize; 2] = [0x12, 0xA4];
/// ToUnicodeEx: leave the keyboard's state (a dead key waiting) as it is.
const KEEP_STATE: u32 = 0x4;

/// A layout you have, and its name as Windows shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub hkl: isize,
    pub name: String,
}

/// Which of Shift, Ctrl and Alt are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// Every layout you have installed, by handle, in the order Windows lists them.
pub fn installed() -> Vec<isize> {
    // SAFETY: asks for the count, then fills a buffer of that size.
    unsafe {
        let count = GetKeyboardLayoutList(None).max(0) as usize;
        let mut list = vec![HKL::default(); count];
        let got = GetKeyboardLayoutList(Some(&mut list)).max(0) as usize;
        list.truncate(got);
        list.into_iter().map(|h| h.0 as isize).collect()
    }
}

/// The installed layouts with their names.
pub fn named() -> Vec<Layout> {
    installed().into_iter().map(|hkl| Layout { hkl, name: name(hkl) }).collect()
}

/// What a key types on a layout with these held: the text, or None for nothing.
/// A dead key (an accent waiting for its letter) counts, as what it shows.
/// Control characters (Ctrl+A is 0x01 to a terminal) don't: they aren't typed.
pub fn typed(hkl: isize, vk: u32, held: Held) -> Option<String> {
    let mut state = [0u8; 256];
    for (on, keys) in [(held.shift, SHIFT), (held.ctrl, CTRL), (held.alt, ALT)] {
        if on {
            keys.into_iter().for_each(|k| state[k] = 0x80);
        }
    }
    let layout = HKL(hkl as *mut _);
    let mut text = [0u16; 8];
    // SAFETY: plain queries with local buffers; KEEP_STATE leaves the keyboard as it was.
    let n = unsafe {
        let scan = MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC, Some(layout));
        ToUnicodeEx(vk, scan, &state, &mut text, KEEP_STATE, Some(layout))
    };
    let len = (n.unsigned_abs() as usize).min(text.len());
    printable(&String::from_utf16_lossy(&text[..len]))
}

/// The text, if any of it is something you'd see typed.
fn printable(text: &str) -> Option<String> {
    let shown: String = text.chars().filter(|c| !c.is_control()).collect();
    (!shown.trim().is_empty()).then_some(shown)
}

/// A layout's id as the registry names it ("00000415"): the low word of the
/// handle is the language, the high word the layout. 0xFnnn in the high word is
/// a variant, found by its Layout Id; 0xEnnn is an input method, named whole.
fn klid(hkl: isize) -> Option<String> {
    let (high, low) = (((hkl as usize) >> 16) & 0xFFFF, (hkl as usize) & 0xFFFF);
    match high & 0xF000 {
        0xF000 => variant(high & 0x0FFF),
        0xE000 => Some(format!("{high:04X}{low:04X}")),
        _ => Some(format!("0000{high:04X}")),
    }
}

const LAYOUTS: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";

/// The id of the layout whose Layout Id is `id`.
fn variant(id: usize) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW};
    let want = format!("{id:04x}");
    let mut key = HKEY::default();
    // SAFETY: opens, walks and closes a key of our own; names go into a local buffer.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &windows::core::HSTRING::from(LAYOUTS), None, KEY_READ, &mut key).is_err() {
            return None;
        }
        let mut found = None;
        for i in 0.. {
            let mut name = [0u16; 32];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(key, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            let klid = String::from_utf16_lossy(&name[..len as usize]);
            if machine_text(&format!(r"{LAYOUTS}\{klid}"), "Layout Id").is_some_and(|v| v.eq_ignore_ascii_case(&want)) {
                found = Some(klid);
                break;
            }
        }
        let _ = RegCloseKey(key);
        found
    }
}

/// A layout's name, as Windows shows it in your language when it can say.
pub fn name(hkl: isize) -> String {
    let named = klid(hkl).and_then(|klid| {
        let key = format!(r"{LAYOUTS}\{klid}");
        machine_text(&key, "Layout Display Name").and_then(|s| indirect(&s)).or_else(|| machine_text(&key, "Layout Text"))
    });
    named.unwrap_or_else(|| format!("layout {:08X}", hkl as usize as u32))
}

/// A text value under `HKLM\<key>`.
fn machine_text(key: &str, name: &str) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let mut buf = [0u16; 260];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: reads at most `size` bytes into the buffer.
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &windows::core::HSTRING::from(key), &windows::core::HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

/// "@%SystemRoot%\system32\input.dll,-5000" as the words it stands for.
fn indirect(source: &str) -> Option<String> {
    use windows::Win32::UI::Shell::SHLoadIndirectString;
    let mut out = [0u16; 260];
    // SAFETY: the output buffer's length goes with it.
    unsafe { SHLoadIndirectString(&windows::core::HSTRING::from(source), &mut out, None) }.ok()?;
    let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    let text = String::from_utf16_lossy(&out[..len]);
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
pub(crate) mod tables {
    //! Windows' own layout files, read the way Windows reads them: each
    //! `kbd*.dll` in System32 hands out its tables from `KbdLayerDescriptor`.
    //! Loading one as a plain library in a test changes nothing for anyone (it
    //! isn't LoadKeyboardLayout, which adds a layout to your list).

    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows::core::{HSTRING, s};

    /// Modifier bits in the tables: KBDSHIFT, KBDCTRL, KBDALT.
    pub const SHIFT: u8 = 1;
    pub const CTRL: u8 = 2;
    pub const ALT: u8 = 4;
    const SHFT_INVALID: u8 = 0x0F;
    const WCH_NONE: u16 = 0xF000;
    const WCH_DEAD: u16 = 0xF001;
    const WCH_LGTR: u16 = 0xF002;

    /// What `vk` types with `mods` held on the layout in `dll`: None when it
    /// types nothing, Some(None) when the file isn't there.
    pub fn typed(dll: &str, vk: u8, mods: u8) -> Option<Option<String>> {
        // SAFETY: a layout file from System32 holds only tables and the one
        // function that returns them; everything read is inside the loaded
        // image, which stays loaded until the reading is done.
        unsafe {
            let module = LoadLibraryExW(&HSTRING::from(dll), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let found = GetProcAddress(module, s!("KbdLayerDescriptor")).map(|f| {
                let descriptor: extern "system" fn() -> *const u8 = std::mem::transmute(f);
                read(descriptor(), vk, mods)
            });
            let _ = FreeLibrary(module);
            found
        }
    }

    /// KBDTABLES on 64-bit: pointers are 8 bytes.
    unsafe fn read(tables: *const u8, vk: u8, mods: u8) -> Option<String> {
        unsafe {
            let ptr = |at: *const u8| (at as *const *const u8).read_unaligned();
            let modifiers = ptr(tables);
            let max_bits = (modifiers.add(8) as *const u16).read_unaligned();
            if u16::from(mods) > max_bits {
                return None;
            }
            let column = *modifiers.add(10 + usize::from(mods));
            if column == SHFT_INVALID {
                return None;
            }
            // VK_TO_WCHAR_TABLE: (rows, columns, row size), ended by a null.
            let mut table = ptr(tables.add(8));
            loop {
                let rows = ptr(table);
                if rows.is_null() {
                    return None;
                }
                let (columns, size) = (*table.add(8), usize::from(*table.add(9)));
                if column < columns {
                    let mut row = rows;
                    while *row != 0 {
                        if *row == vk {
                            let wch = |r: *const u8| (r.add(2 + 2 * usize::from(column)) as *const u16).read_unaligned();
                            return match wch(row) {
                                WCH_NONE => None,
                                // The accent itself is on the row after.
                                WCH_DEAD => char::from_u32(u32::from(wch(row.add(size)))).map(String::from),
                                WCH_LGTR => Some("ligature".into()),
                                c => char::from_u32(u32::from(c)).map(String::from),
                            };
                        }
                        row = row.add(size);
                    }
                }
                table = table.add(16);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_THREE: u8 = tables::SHIFT | tables::CTRL | tables::ALT;

    fn ctrl_alt_shift(dll: &str, vk: u8) -> Option<String> {
        tables::typed(dll, vk, ALL_THREE).unwrap_or_else(|| panic!("{dll} isn't in System32"))
    }

    #[test]
    fn windows_own_layout_files_read_as_windows_types_them() {
        // Plain letters and Shift, which every layout has: the reader works.
        assert_eq!(tables::typed("kbdus.dll", b'A', 0).flatten().as_deref(), Some("a"));
        assert_eq!(tables::typed("kbdus.dll", b'A', tables::SHIFT).flatten().as_deref(), Some("A"));
        assert_eq!(tables::typed("kbdus.dll", b'1', tables::SHIFT).flatten().as_deref(), Some("!"));
        assert_eq!(tables::typed("kbdgr.dll", b'Q', tables::CTRL | tables::ALT).flatten().as_deref(), Some("@"), "German AltGr+Q");
        assert_eq!(tables::typed("kbdgr.dll", b'Z', 0).flatten().as_deref(), Some("z"));
    }

    #[test]
    fn what_ctrl_alt_shift_types_on_layouts_with_altgr() {
        // US: nothing, so every chord is free.
        for vk in [b'A', b'K', b'D', b' ', b'1', b'9', 0xBB, 0xBD] {
            assert_eq!(ctrl_alt_shift("kbdus.dll", vk), None, "US {vk:#x}");
        }
        // US-International: AltGr+Shift has a capital or a sign on many keys.
        assert_eq!(ctrl_alt_shift("kbdusx.dll", b'A').as_deref(), Some("Á"));
        assert_eq!(ctrl_alt_shift("kbdusx.dll", b'D').as_deref(), Some("Ð"));
        assert_eq!(ctrl_alt_shift("kbdusx.dll", b'1').as_deref(), Some("¹"));
        assert_eq!(ctrl_alt_shift("kbdusx.dll", 0xBB).as_deref(), Some("÷"));
        // Polish (Programmers): the capitals with a tail or an accent.
        assert_eq!(ctrl_alt_shift("kbdpl1.dll", b'A').as_deref(), Some("Ą"));
        assert_eq!(ctrl_alt_shift("kbdpl1.dll", b'K'), None);
        // German and French have no AltGr+Shift row: Ctrl+Alt+Shift is free there.
        for dll in ["kbdgr.dll", "kbdfr.dll"] {
            for vk in [b'A', b'K', b'D', b' ', b'1', b'5', b'9', 0xBB, 0xBD] {
                assert_eq!(ctrl_alt_shift(dll, vk), None, "{dll} {vk:#x}");
            }
        }
    }

    #[test]
    fn asking_windows_about_an_installed_layout_agrees_with_its_file() {
        // The layouts installed here, whatever they are: Shift+A is a capital
        // on all of them, which proves the question is asked the right way.
        let layouts = installed();
        assert!(!layouts.is_empty(), "Windows always has one");
        for hkl in layouts {
            let shifted = typed(hkl, u32::from(b'A'), Held { shift: true, ..Held::default() });
            assert!(shifted.is_some(), "{}: Shift+A types nothing?", name(hkl));
            // Ctrl alone gives control characters, which nobody sees typed.
            assert_eq!(typed(hkl, u32::from(b'A'), Held { ctrl: true, ..Held::default() }), None);
        }
    }

    #[test]
    fn a_layout_is_named_by_its_id() {
        assert_eq!(klid(0x0409_0409).as_deref(), Some("00000409"));
        assert_eq!(klid(0x0809_0409).as_deref(), Some("00000809"), "UK layout under English (US)");
        assert_eq!(klid(0xE001_0411_u32 as isize).as_deref(), Some("E0010411"));
        assert_eq!(name(0x0409_0409), "US");
    }

    #[test]
    fn only_what_shows_counts_as_typed() {
        assert_eq!(printable("\u{1}"), None);
        assert_eq!(printable(" "), None);
        assert_eq!(printable("Ą").as_deref(), Some("Ą"));
    }
}
