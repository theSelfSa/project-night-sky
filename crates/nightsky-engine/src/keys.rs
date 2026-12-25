//! Key names used in profiles, mapped to Windows virtual-key codes.

/// Virtual-key code for a key name (lower case), or `None` if unknown.
pub fn vk(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if let [c] = n.as_bytes() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            return Some(c.to_ascii_uppercase() as u16);
        }
    }
    if let Some(num) = n.strip_prefix('f').and_then(|d| d.parse::<u16>().ok()) {
        return (1..=24).contains(&num).then_some(0x6F + num);
    }
    Some(match n.as_str() {
        "ctrl" | "control" => 0xA2,
        "shift" => 0xA0,
        "alt" => 0xA4,
        "win" | "super" => 0x5B,
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "tab" => 0x09,
        "space" => 0x20,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "minus" | "-" => 0xBD,
        "equals" | "plus" | "=" => 0xBB,
        "comma" | "," => 0xBC,
        "period" | "." => 0xBE,
        "slash" | "/" => 0xBF,
        "backslash" | "\\" => 0xDC,
        "semicolon" | ";" => 0xBA,
        "quote" | "'" => 0xDE,
        "bracketleft" | "[" => 0xDB,
        "bracketright" | "]" => 0xDD,
        "backtick" | "`" => 0xC0,
        "printscreen" => 0x2C,
        "capslock" => 0x14,
        "volume_up" => 0xAF,
        "volume_down" => 0xAE,
        "volume_mute" => 0xAD,
        "media_next" => 0xB0,
        "media_previous" => 0xB1,
        "media_stop" => 0xB2,
        "media_play_pause" => 0xB3,
        "browser_back" => 0xA6,
        "browser_forward" => 0xA7,
        _ => return None,
    })
}

/// How a virtual key reads in the overlay, e.g. `Ctrl`, `F8`, `PgUp`.
pub fn display(vk: u16) -> String {
    match vk {
        0x41..=0x5A | 0x30..=0x39 => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0xA2 | 0xA3 | 0x11 => "Ctrl".into(),
        0xA0 | 0xA1 | 0x10 => "Shift".into(),
        0xA4 | 0xA5 | 0x12 => "Alt".into(),
        0x5B | 0x5C => "Win".into(),
        0x0D => "Enter".into(),
        0x1B => "Esc".into(),
        0x09 => "Tab".into(),
        0x20 => "Space".into(),
        0x08 => "Backspace".into(),
        0x2E => "Del".into(),
        0x2D => "Ins".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PgUp".into(),
        0x22 => "PgDn".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xBD => "-".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xDC => "\\".into(),
        0xBA => ";".into(),
        0xDE => "'".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        0xC0 => "`".into(),
        0x2C => "PrtSc".into(),
        _ => format!("key {vk:#04x}"),
    }
}

/// Parses a shortcut such as `ctrl+shift+s` into virtual-key codes, in press order.
pub fn parse_combo(combo: &str) -> Result<Vec<u16>, String> {
    let parts: Vec<&str> = if combo.trim() == "+" { vec!["plus"] } else { combo.split('+').collect() };
    parts
        .iter()
        .map(|p| vk(p).ok_or_else(|| format!("unknown key \"{p}\" in \"{combo}\"")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_keys() {
        assert_eq!(vk("a"), Some(0x41));
        assert_eq!(vk("7"), Some(0x37));
        assert_eq!(vk("F13"), Some(0x7C));
        assert_eq!(vk("f24"), Some(0x87));
        assert_eq!(vk("f25"), None);
        assert_eq!(vk("Win"), Some(0x5B));
    }

    #[test]
    fn parses_combos() {
        assert_eq!(parse_combo("ctrl+shift+s").unwrap(), vec![0xA2, 0xA0, 0x53]);
        assert_eq!(parse_combo("win+ctrl+left").unwrap(), vec![0x5B, 0xA2, 0x25]);
        assert!(parse_combo("ctrl+banana").unwrap_err().contains("banana"));
    }
}
