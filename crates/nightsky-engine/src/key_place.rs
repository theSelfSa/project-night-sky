//! A key by where it is on the keyboard, not by the letter on it: the one
//! above Tab types ` in the US, ² in France and ^ in Germany. Settings name
//! it as browsers do (`KeyboardEvent.code`, the US keyboard's names); the
//! keyboard hook knows it by its scan code.

/// Rows of the main block, left to right, from the first one's scan code.
const RUNS: [(u32, &[&str]); 5] = [
    (0x02, &["Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus", "Equal"]),
    (0x10, &["KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "BracketLeft", "BracketRight"]),
    (0x1E, &["KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote", "Backquote"]),
    (0x2B, &["Backslash", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB", "KeyN", "KeyM", "Comma", "Period", "Slash"]),
    (0x56, &["IntlBackslash"]),
];

/// The scan code of the key a place's name stands for; none for a name that
/// isn't one of the typing keys (Tab, Esc, Enter and the arrows have work of
/// their own with Alt held).
pub fn scan_code(place: &str) -> Option<u32> {
    let place = place.trim();
    RUNS.iter().find_map(|(from, names)| names.iter().position(|n| n.eq_ignore_ascii_case(place)).map(|i| from + i as u32))
}

#[cfg(test)]
mod tests {
    use super::scan_code;

    #[test]
    fn places_are_the_scan_codes_windows_has_for_them() {
        for (place, scan) in [("Backquote", 0x29), ("backquote", 0x29), ("Digit1", 0x02), ("Equal", 0x0D), ("KeyQ", 0x10), ("BracketRight", 0x1B), ("KeyA", 0x1E), ("Quote", 0x28), ("Backslash", 0x2B), ("KeyZ", 0x2C), ("Slash", 0x35), ("IntlBackslash", 0x56)] {
            assert_eq!(scan_code(place), Some(scan), "{place}");
        }
        for other in ["", "Tab", "Escape", "Space", "Enter", "F4", "ArrowLeft", "`"] {
            assert_eq!(scan_code(other), None, "{other}");
        }
    }
}
