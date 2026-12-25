//! Global shortcuts. Windows keeps these itself, so unlike a keyboard hook they
//! work with an administrator's window in front, and nothing runs on each key.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey};

/// The message a shortcut arrives as, with its id in `wparam`.
pub const MESSAGE: u32 = 0x0312;

/// A key and what's held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    modifiers: u32,
    key: u32,
}

/// The virtual key of a key's name in `nightsky.toml`.
fn key_code(name: &str) -> Option<u32> {
    if let [c] = name.as_bytes() {
        match c {
            b'a'..=b'z' => return Some(u32::from(c.to_ascii_uppercase())),
            b'0'..=b'9' => return Some(u32::from(*c)),
            _ => {}
        }
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x70 + n - 1);
    }
    Some(match name {
        "space" => 0x20,
        "enter" => 0x0D,
        "esc" => 0x1B,
        "tab" => 0x09,
        "backspace" => 0x08,
        "delete" => 0x2E,
        "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        ";" | "semicolon" => 0xBA,
        "=" | "equals" => 0xBB,
        "," | "comma" => 0xBC,
        "-" | "minus" => 0xBD,
        "." | "period" => 0xBE,
        "/" | "slash" => 0xBF,
        "`" | "backtick" => 0xC0,
        "[" | "bracketleft" => 0xDB,
        "\\" | "backslash" => 0xDC,
        "]" | "bracketright" => 0xDD,
        "'" | "quote" => 0xDE,
        "printscreen" => 0x2C,
        _ => return None,
    })
}

impl Hotkey {
    /// From its name in `nightsky.toml`, such as `ctrl+alt+space`. None if it isn't
    /// a key: a mouse button, say.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        // A plus is the separator, so "ctrl++" can't be named: it's "ctrl+=".
        let (held, key) = text.rsplit_once('+').map_or(("", text.as_str()), |(held, key)| (held, key));
        let mut modifiers = 0;
        for name in held.split('+').filter(|name| !name.is_empty()) {
            modifiers |= match name {
                "ctrl" => MOD_CONTROL.0,
                "alt" => MOD_ALT.0,
                "shift" => MOD_SHIFT.0,
                "win" => MOD_WIN.0,
                _ => return None,
            };
        }
        Some(Self { modifiers, key: key_code(key)? })
    }

    /// What this chord types on a layout, if anything. On a layout with AltGr,
    /// Ctrl+Alt is AltGr, and a shortcut on a chord that types would take the
    /// character away from every app. Nothing types with the Windows key.
    pub fn types_on(self, hkl: isize) -> Option<String> {
        if self.modifiers & MOD_WIN.0 != 0 {
            return None;
        }
        let held = crate::layouts::Held { shift: self.modifiers & MOD_SHIFT.0 != 0, ctrl: self.modifiers & MOD_CONTROL.0 != 0, alt: self.modifiers & MOD_ALT.0 != 0 };
        crate::layouts::typed(hkl, self.key, held)
    }

    /// The first of these layouts this chord types on: (its name, what it types).
    pub fn typing(self, layouts: &[crate::layouts::Layout]) -> Option<(String, String)> {
        layouts.iter().find_map(|l| self.types_on(l.hkl).map(|text| (l.name.clone(), text)))
    }

    /// Takes the shortcut. `repeats`: held down, it keeps coming. False if
    /// something else has it, Windows or another app.
    pub fn register(self, window: isize, id: i32, repeats: bool) -> bool {
        let extra = if repeats { 0 } else { MOD_NOREPEAT.0 };
        // SAFETY: a shortcut for our own window.
        unsafe { RegisterHotKey(Some(HWND(window as *mut _)), id, HOT_KEY_MODIFIERS(self.modifiers | extra), self.key) }.is_ok()
    }
}

/// Whether a key can be taken right now, or something else has it. Only for
/// asking: it's given straight back.
pub fn is_free(key: Hotkey) -> bool {
    const ASKING: i32 = 0x7FF0;
    let free = key.register(0, ASKING, false);
    if free {
        unregister(0, ASKING);
    }
    free
}

/// Gives a shortcut back.
pub fn unregister(window: isize, id: i32) {
    // SAFETY: our own window's shortcut.
    let _ = unsafe { UnregisterHotKey(Some(HWND(window as *mut _)), id) };
}

#[cfg(test)]
mod tests {
    use super::Hotkey;
    use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};

    #[test]
    fn it_reads_a_key_and_what_is_held_with_it() {
        let key = Hotkey::parse("ctrl+alt+space").unwrap();
        assert_eq!(key, Hotkey { modifiers: MOD_CONTROL.0 | MOD_ALT.0, key: 0x20 });
        assert_eq!(Hotkey::parse("Shift+Win+K"), Some(Hotkey { modifiers: MOD_SHIFT.0 | MOD_WIN.0, key: 0x4B }));
        assert_eq!(Hotkey::parse("f13"), Some(Hotkey { modifiers: 0, key: 0x7C }));
        assert_eq!(Hotkey::parse("left"), Some(Hotkey { modifiers: 0, key: 0x25 }));
        assert_eq!(Hotkey::parse("ctrl+7"), Some(Hotkey { modifiers: MOD_CONTROL.0, key: 0x37 }));
        assert_eq!(Hotkey::parse("ctrl+="), Some(Hotkey { modifiers: MOD_CONTROL.0, key: 0xBB }));
    }

    #[test]
    fn it_knows_every_key_settings_can_record() {
        // What comboFromEvent in the Settings app writes for each key it records.
        let recorded = [
            "esc", "enter", "tab", "space", "backspace", "delete", "insert", "home", "end", "pageup", "pagedown", "left", "right", "up", "down", "minus", "equals", "comma",
            "period", "slash", "backslash", "semicolon", "quote", "bracketleft", "bracketright", "backtick", "printscreen", "a", "z", "0", "9", "f1", "f12", "f24",
        ];
        for key in recorded {
            assert!(Hotkey::parse(&format!("ctrl+alt+{key}")).is_some(), "{key}");
        }
    }

    #[test]
    fn no_built_in_chord_types_on_the_layouts_installed_here() {
        // What Windows itself says on this PC's layouts (US on the test machines).
        // Other layouts are in layouts::tests, from Windows' own layout files.
        let layouts = crate::layouts::named();
        for key in ["space", "a", "k", "d", "1", "9", "equals", "minus"] {
            let chord = Hotkey::parse(&format!("ctrl+alt+shift+{key}")).unwrap();
            if layouts.iter().all(|l| l.name == "US") {
                assert_eq!(chord.typing(&layouts), None, "{key}");
            }
        }
        assert_eq!(Hotkey::parse("win+a").unwrap().typing(&layouts), None, "never with the Windows key");
        assert!(Hotkey::parse("shift+a").unwrap().typing(&layouts).is_some(), "Shift+A types a capital on every layout");
    }

    #[test]
    fn the_order_they_are_written_in_makes_no_difference() {
        assert_eq!(Hotkey::parse("alt+ctrl+a"), Hotkey::parse("ctrl+alt+a"));
    }

    #[test]
    fn what_is_not_a_key_is_not_a_hotkey() {
        for text in ["mouse4", "ctrl+mouse5", "ctrl+", "hyper+a", "f25", "f0", ""] {
            assert_eq!(Hotkey::parse(text), None, "{text}");
        }
    }
}
