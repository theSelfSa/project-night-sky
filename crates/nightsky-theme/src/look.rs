//! The look as you put it together: a theme, parts of other themes laid over
//! it, and where its colours come from. Project Night Sky and Settings both draw from
//! what [`draw`] gives, so they always agree.

use std::collections::BTreeMap;

use crate::catalog::{Kind, Spec, TOKENS, Theme};
use crate::colour::parse_hex;
use crate::pack::{AccentSource, Mode, Pack, Problem};
use crate::resolve::resolve_for;

/// The parts of a look that can come from another theme, as `(id, label)`.
/// Alt+Tab's and Start's styles are chosen on their own already.
pub const LAYERS: &[(&str, &str)] = &[
    ("colour", "Colours"),
    ("glass", "Glass"),
    ("shape", "Shape"),
    ("motion", "Motion"),
    ("type", "Lettering"),
    ("pointer", "Pointer"),
    ("effects", "Effects"),
];

/// The part a value belongs to; `None` always comes from the theme itself.
fn layer_of(spec: &Spec) -> Option<&'static str> {
    Some(match (spec.kind, spec.group, spec.field) {
        (Kind::Color | Kind::Palette, ..) | (_, _, "plate_lit_mix") => "colour",
        (Kind::Material, ..) | (_, _, "see_through" | "frost_strength" | "plate_opacity" | "hot_opacity" | "screen_opacity" | "panel_opacity" | "island_strength" | "island_sheen" | "dock_strength") => "glass",
        (Kind::Form, ..) | (_, _, "island_doors" | "outline_width" | "dock_border_width") => "shape",
        (Kind::Motion, ..) => "motion",
        (Kind::Font, ..) => "type",
        (Kind::Pointer, ..) => "pointer",
        (_, "Effects" | "Signature", _) => "effects",
        _ => return None,
    })
}

/// Where the colours come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// What the theme says, which for a few is the wallpaper or the cover.
    #[default]
    Theme,
    Follow(AccentSource),
    /// The accent colour chosen in Windows.
    Windows,
    Picked(u32),
}

impl Source {
    /// As `nightsky.toml` has it; anything else is the theme's own.
    pub fn read(text: &str) -> Self {
        match text.trim() {
            "wallpaper" => Self::Follow(AccentSource::Wallpaper),
            "cover" => Self::Follow(AccentSource::Cover),
            "windows" => Self::Windows,
            other => parse_hex(other).map_or(Self::Theme, Self::Picked),
        }
    }
}

/// A look, as asked for.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub theme: &'a str,
    /// Layer id to theme id.
    pub layers: &'a BTreeMap<String, String>,
    pub source: Source,
    /// Every colour follows the source, not only the accent.
    pub all: bool,
    /// Any theme goes as light or dark as asked, even one that comes only the
    /// other way: for Dark, Light, and light and dark with the wallpaper.
    pub turn: bool,
    /// How much of what's behind shows through, 0 (solid) to 1; none: as much
    /// as the theme asks for.
    pub glass: Option<f32>,
}

/// The theme this look comes to. `colour` gives the wallpaper's and Windows'
/// colours; with none to give, the theme keeps its own.
pub fn draw(look: Look, mine: &[Pack], mode: Mode, colour: impl Fn(Source) -> Option<u32>) -> (Theme, Vec<Problem>) {
    let (mut theme, mut problems) = resolve_for(look.theme, mine, mode);
    let mut mixed = false;
    for (layer, _) in LAYERS {
        let Some(id) = look.layers.get(*layer).filter(|id| !id.is_empty() && *id != look.theme) else { continue };
        if crate::builtin(id).is_none() && !mine.iter().any(|p| p.id == *id) {
            problems.push(Problem::note(format!("layers.{layer}"), format!("{id} isn't a theme; left as {}", theme.name)));
            continue;
        }
        let (from, _) = resolve_for(id, mine, mode);
        for spec in TOKENS.iter().filter(|s| layer_of(s) == Some(layer)) {
            theme.take(spec.field, &from);
        }
        if *layer == "colour" {
            theme.accent_from = from.accent_from;
        }
        mixed = true;
    }
    if look.turn {
        theme = theme.turned(mode);
    }
    let source = match (look.source, theme.accent_from) {
        (Source::Theme, Some(from)) => Source::Follow(from),
        (source, _) => source,
    };
    // A song's colour only ever lights the accent: a whole desktop turning
    // with every song is too much.
    theme.accent_all = look.all && !matches!(source, Source::Theme | Source::Follow(AccentSource::Cover));
    theme.accent_from = if let Source::Follow(from) = source { Some(from) } else { None };
    let colour = match source {
        // What plays is the island's to know.
        Source::Theme | Source::Follow(AccentSource::Cover) => None,
        Source::Picked(c) => Some(c),
        other => colour(other),
    };
    if let Some(c) = colour {
        theme = theme.follow(c);
    }
    if mixed {
        theme = theme.settled();
    }
    (theme.glazed(look.glass), problems)
}

impl Theme {
    /// The same in another font: its words and its titles. Numbers and kanji
    /// keep the ones they line up in.
    pub fn lettered(mut self, font: &str) -> Self {
        self.font_ui = font.into();
        self.font_display = font.into();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{builtins, by_id, readability, resolve};

    fn look<'a>(theme: &'a str, layers: &'a BTreeMap<String, String>) -> Look<'a> {
        Look { theme, layers, source: Source::Theme, all: false, turn: false, glass: None }
    }

    #[test]
    fn a_look_that_says_nothing_is_the_theme() {
        let none = BTreeMap::new();
        for pack in builtins() {
            for mode in [Mode::Dark, Mode::Light] {
                let (drawn, problems) = draw(look(&pack.id, &none), &[], mode, |_| panic!("no colour is asked for"));
                assert!(problems.is_empty());
                assert_eq!(drawn, resolve_for(&pack.id, &[], mode).0.glazed(None));
            }
        }
    }

    #[test]
    fn a_layer_brings_its_part_and_nothing_else() {
        for (layer, _) in LAYERS {
            let layers = BTreeMap::from([(layer.to_string(), "bridge".to_string())]);
            let (drawn, problems) = draw(look("sortie", &layers), &[], Mode::Dark, |_| None);
            assert!(problems.is_empty());
            let (base, other) = (by_id("sortie").values(), by_id("bridge").values());
            let mut changed = 0;
            for (i, spec) in TOKENS.iter().enumerate() {
                let now = &drawn.values()[i].1;
                if layer_of(spec) == Some(layer) {
                    changed += usize::from(*now != base[i].1);
                } else if spec.kind != Kind::Color && !spec.field.ends_with("opacity") && !spec.field.ends_with("strength") && spec.field != "island_sheen" {
                    // The last gate may move colours and tints, and nothing else.
                    assert_eq!(*now, base[i].1, "{layer} changed {}", spec.field);
                }
                if matches!(*layer, "motion" | "type" | "pointer" | "effects") && layer_of(spec) == Some(layer) {
                    assert_eq!(*now, other[i].1, "{layer}: {}", spec.field);
                }
            }
            assert!(changed > 0, "{layer} changes nothing");
            assert_eq!((drawn.id.as_str(), drawn.start_style), ("sortie", by_id("sortie").start_style));
        }
    }

    #[test]
    fn every_mix_of_two_themes_reads() {
        let mut bad = Vec::new();
        for base in builtins() {
            for other in builtins() {
                for layer in ["colour", "glass", "shape"] {
                    let layers = BTreeMap::from([(layer.to_string(), other.id.clone())]);
                    for mode in [Mode::Dark, Mode::Light] {
                        let t = draw(look(&base.id, &layers), &[], mode, |_| None).0;
                        bad.extend(readability(&t).iter().filter(|r| !r.passes()).map(|r| format!("{} with {}'s {layer} {mode:?}: {}", base.id, other.id, r.what)));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}\n{}", bad.len(), bad[..bad.len().min(30)].join("\n"));
    }

    #[test]
    fn where_the_colours_come_from_and_how_far_they_go() {
        let none = BTreeMap::new();
        let ask = |source: Source, all: bool| draw(Look { theme: "graphite", layers: &none, source, all, turn: false, glass: None }, &[], Mode::Dark, |s| if s == Source::Windows { Some(0x2F6FD8) } else { Some(0x3E8E41) }).0;
        let base = resolve("graphite", &[], Mode::Dark).0;
        assert_eq!(Source::read("wallpaper"), Source::Follow(AccentSource::Wallpaper));
        assert_eq!((Source::read("#2F6FD8"), Source::read("theme"), Source::read("purple")), (Source::Picked(0x2F6FD8), Source::Theme, Source::Theme));
        assert_eq!(ask(Source::Windows, false).signal, base.with_accent(0x2F6FD8).glazed(None).signal);
        assert_eq!(ask(Source::Windows, false).panel, base.panel, "only the accent");
        assert_ne!(ask(Source::Windows, true).bezel_lit, base.bezel_lit, "all of it");
        let wall = ask(Source::Follow(AccentSource::Wallpaper), true);
        assert_eq!((wall.accent_from, wall.accent_all), (Some(AccentSource::Wallpaper), true));
        assert_eq!(wall.signal, base.with_palette(0x3E8E41).glazed(None).signal);
        // A cover is known only to the island, and lights only the accent.
        let cover = ask(Source::Follow(AccentSource::Cover), true);
        assert_eq!((cover.accent_from, cover.accent_all, cover.signal), (Some(AccentSource::Cover), false, by_id("graphite").signal));
    }

    #[test]
    fn a_look_with_the_wallpaper_goes_light_and_dark_in_its_colours() {
        let none = BTreeMap::new();
        let ask = |turn: bool, mode: Mode| draw(Look { theme: "sortie", layers: &none, source: Source::Follow(AccentSource::Wallpaper), all: true, turn, glass: None }, &[], mode, |_| Some(0xE59AB8)).0;
        assert_eq!(ask(false, Mode::Light).mode(), Mode::Dark, "Sortie comes only dark");
        let (light, dark) = (ask(true, Mode::Light), ask(true, Mode::Dark));
        assert_eq!((light.mode(), dark.mode()), (Mode::Light, Mode::Dark));
        assert_eq!(dark, ask(false, Mode::Dark));
        assert_eq!((light.island_form, light.start_style, light.accent_from), (dark.island_form, dark.start_style, Some(AccentSource::Wallpaper)));
        assert!(readability(&light).iter().all(crate::Reading::passes));
    }

    #[test]
    fn a_theme_that_is_gone_leaves_the_rest() {
        let layers = BTreeMap::from([("motion".to_string(), "nowhere".to_string()), ("weather".to_string(), "washi".to_string())]);
        let (t, problems) = draw(look("graphite", &layers), &[], Mode::Dark, |_| None);
        assert_eq!((t, problems.len()), (by_id("graphite"), 1));
    }
}
