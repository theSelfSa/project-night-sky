//! Which picture goes on which screen: one for all, one each, or one spanned,
//! and per virtual desktop × per screen. Windows' own per-desktop wallpaper
//! is one path for every screen, so Project Night Sky keeps its own map and applies it
//! when a desktop comes to the front.

use nightsky_engine::wall_config::{ScreenMode, WallpaperSources};
use nightsky_win::wallpaper::same_screen;

/// What to set.
#[derive(Clone, Debug, PartialEq)]
pub enum Apply {
    /// The same picture on every screen.
    Same(String),
    /// One picture across every screen.
    Span(String),
    /// (screen id, picture) for each screen that has one.
    Each(Vec<(String, String)>),
}

/// The entry for a screen in a map keyed by device path ("*" for all).
fn for_screen<'a>(map: &'a std::collections::BTreeMap<String, String>, screen: &str) -> Option<&'a String> {
    map.iter().find(|(k, _)| k.as_str() != "*" && same_screen(k, screen)).map(|(_, v)| v)
}

/// The plan for these attached screens (device paths) on this desktop (its
/// id as `{…}`), or nothing when the settings say nothing for them.
pub fn plan(src: &WallpaperSources, screens: &[String], desktop: Option<&str>) -> Option<Apply> {
    let desk = desktop.and_then(|d| src.desktop.iter().find(|(k, _)| k.eq_ignore_ascii_case(d)).map(|(_, v)| v));
    let map = desk.unwrap_or(&src.screen);
    let star = map.get("*").filter(|p| !p.is_empty());
    let each: Vec<(String, String)> = screens.iter().filter_map(|s| for_screen(map, s).or(star).filter(|p| !p.is_empty()).map(|p| (s.clone(), p.clone()))).collect();
    let per_screen = screens.iter().any(|s| for_screen(map, s).is_some());
    match (src.screens, star, per_screen) {
        (ScreenMode::Span, Some(p), _) => Some(Apply::Span(p.clone())),
        (ScreenMode::Each, _, _) | (_, _, true) if !each.is_empty() => {
            // All the same after all: one call, and Windows keeps one path.
            if each.len() == screens.len() && each.iter().all(|(_, p)| *p == each[0].1) { Some(Apply::Same(each[0].1.clone())) } else { Some(Apply::Each(each)) }
        }
        (_, Some(p), _) => Some(Apply::Same(p.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const A: &str = r"\\?\DISPLAY#AAA#1#{e6f07b5f}";
    const B: &str = r"\\?\DISPLAY#BBB#2#{e6f07b5f}";

    fn src(mode: ScreenMode, screen: &[(&str, &str)]) -> WallpaperSources {
        WallpaperSources { screens: mode, screen: screen.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Default::default() }
    }

    fn screens() -> Vec<String> {
        vec![A.to_string(), B.to_string()]
    }

    #[test]
    fn nothing_set_is_nothing_done() {
        assert_eq!(plan(&WallpaperSources::default(), &screens(), None), None);
    }

    #[test]
    fn each_screen_its_own_matched_across_slash_styles() {
        let s = src(ScreenMode::Each, &[("//?/DISPLAY#AAA#1#{E6F07B5F}", "a.jpg"), (B, "b.jpg")]);
        assert_eq!(plan(&s, &screens(), None), Some(Apply::Each(vec![(A.into(), "a.jpg".into()), (B.into(), "b.jpg".into())])));
    }

    #[test]
    fn an_unknown_screen_takes_the_all_screens_picture() {
        let s = src(ScreenMode::Each, &[(A, "a.jpg"), ("*", "all.jpg")]);
        assert_eq!(plan(&s, &screens(), None), Some(Apply::Each(vec![(A.into(), "a.jpg".into()), (B.into(), "all.jpg".into())])));
        // A screen with nothing and no "*" is left alone.
        let s = src(ScreenMode::Each, &[(A, "a.jpg")]);
        assert_eq!(plan(&s, &screens(), None), Some(Apply::Each(vec![(A.into(), "a.jpg".into())])));
    }

    #[test]
    fn the_same_picture_everywhere_is_one_call() {
        let s = src(ScreenMode::Each, &[(A, "x.jpg"), (B, "x.jpg")]);
        assert_eq!(plan(&s, &screens(), None), Some(Apply::Same("x.jpg".into())));
        let s = src(ScreenMode::Same, &[("*", "x.jpg")]);
        assert_eq!(plan(&s, &screens(), None), Some(Apply::Same("x.jpg".into())));
    }

    #[test]
    fn span_uses_the_all_screens_picture() {
        let s = src(ScreenMode::Span, &[("*", "wide.jpg"), (A, "ignored.jpg")]);
        assert_eq!(plan(&s, &screens(), None), Some(Apply::Span("wide.jpg".into())));
    }

    #[test]
    fn a_desktop_map_wins_on_its_desktop() {
        let mut s = src(ScreenMode::Same, &[("*", "main.jpg")]);
        let mut d = BTreeMap::new();
        d.insert("*".to_string(), "work.jpg".to_string());
        d.insert(B.to_string(), "work-b.jpg".to_string());
        s.desktop.insert("{1111-AAAA}".into(), d);
        assert_eq!(plan(&s, &screens(), Some("{1111-aaaa}")), Some(Apply::Each(vec![(A.into(), "work.jpg".into()), (B.into(), "work-b.jpg".into())])));
        // Another desktop falls back to the screens' own settings.
        assert_eq!(plan(&s, &screens(), Some("{2222}")), Some(Apply::Same("main.jpg".into())));
    }
}
