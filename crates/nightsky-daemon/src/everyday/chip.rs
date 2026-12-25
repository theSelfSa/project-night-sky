//! What the island says when the wallpaper changes: a short chip with the
//! wallpaper's name, its set and where it came from.

/// "Name · Set · Source", leaving out what isn't known; the set is left out
/// when it's the whole library.
pub fn label(name: &str, set: &str, source: &str) -> String {
    let set = set.trim();
    let set = if set.eq_ignore_ascii_case(nightsky_engine::wall_config::EVERYTHING) { "" } else { set };
    let name: String = {
        let n = name.trim();
        // Long names are cut: the chip is one short line.
        if n.chars().count() > 36 { format!("{}…", n.chars().take(35).collect::<String>().trim_end()) } else { n.to_string() }
    };
    [name.as_str(), set, source.trim()].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}

/// Whether the chip stays quiet: in Calm, when something has the screen to
/// itself, and while the picker (which says it itself) is open.
pub fn quiet(calm: bool, full_screen: bool, picker_open: bool) -> bool {
    calm || full_screen || picker_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_set_and_source() {
        assert_eq!(label("Sea at dusk", "Calm", "Folders"), "Sea at dusk · Calm · Folders");
        assert_eq!(label("Rain", "", "Wallpaper Engine"), "Rain · Wallpaper Engine");
        assert_eq!(label("Rain", "everything", "Video"), "Rain · Video", "the whole library isn't a set to name");
        assert_eq!(label("", " ", ""), "");
        let long = label(&"x".repeat(50), "S", "F");
        assert!(long.starts_with(&"x".repeat(35)) && long.contains('…') && long.ends_with(" · S · F"));
    }

    #[test]
    fn quiet_when_it_should_be() {
        assert!(!quiet(false, false, false));
        assert!(quiet(true, false, false));
        assert!(quiet(false, true, false));
        assert!(quiet(false, false, true));
    }
}
