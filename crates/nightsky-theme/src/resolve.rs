//! From packages to a [`Theme`]: the built-in themes, `extends`, references
//! between tokens, and the readability checks every theme can be held to.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::catalog::{Form, GLASS, Material, TOKENS, Theme};
use crate::colour::{contrast, over};
use crate::pack::{Accent, Mode, Pack, Problem, read_pack};

macro_rules! built_in {
    ($($id:literal),* $(,)?) => {
        &[$(($id, include_str!(concat!("../themes/", $id, ".json")))),*]
    };
}

/// The themes that come with Project Night Sky, in the order they are offered.
const BUILT_IN: &[(&str, &str)] = built_in!["washi", "graphite", "section", "neo-tokyo", "arc", "sortie", "bridge", "mobile-suit", "divergence", "rampart", "glitch", "off-world", "lensing", "vanguard", "positron", "grid", "mother", "refinement", "dusk", "drift", "halftone", "spiral", "ledger", "undercity", "wildmetal"];

/// What themes build on but Project Night Sky doesn't offer, and Crystal, which is
/// Graphite's clear glass option rather than a theme of its own. Older themes in
/// `themes/set-aside` are kept whole: a file from there can be imported as is.
const BASES: &[(&str, &str)] = built_in!["ghost", "sumi", "crystal"];

/// The theme everything else starts from.
const ROOT: &str = "ghost";

/// The built-in themes.
pub fn builtins() -> &'static [Pack] {
    static PACKS: OnceLock<Vec<Pack>> = OnceLock::new();
    PACKS.get_or_init(|| BUILT_IN.iter().filter_map(|(id, json)| read_pack(json, id).0).collect())
}

/// A built-in theme by id, offered or a base.
pub fn builtin(id: &str) -> Option<&'static Pack> {
    static HIDDEN: OnceLock<Vec<Pack>> = OnceLock::new();
    let bases = HIDDEN.get_or_init(|| BASES.iter().filter_map(|(id, json)| read_pack(json, id).0).collect());
    builtins().iter().chain(bases).find(|p| p.id == id)
}

/// A theme and everything it extends, root first. Stops at a loop.
fn chain<'a>(id: &str, mine: &'a [Pack], problems: &mut Vec<Problem>) -> Vec<&'a Pack>
where
    'static: 'a,
{
    let find = |id: &str| mine.iter().find(|p| p.id == id).or_else(|| builtin(id));
    let mut out: Vec<&Pack> = Vec::new();
    let mut at = id.to_string();
    loop {
        let Some(pack) = find(&at) else {
            problems.push(Problem::note("extends", format!("{at} isn't a theme; it starts from {ROOT}")));
            break;
        };
        if out.iter().any(|p| p.id == pack.id) {
            problems.push(Problem::note("extends", format!("{at} extends itself; stopped there")));
            break;
        }
        out.push(pack);
        match &pack.extends {
            Some(next) => at = next.clone(),
            None => break,
        }
    }
    out.reverse();
    out
}

/// The theme `id` in `mode`, every value known: built-ins and `mine` (custom
/// themes, which win over a built-in of the same name). Falls back to Ghost
/// when the theme can't be found, so something always draws.
pub fn resolve(id: &str, mine: &[Pack], mode: Mode) -> (Theme, Vec<Problem>) {
    let mut problems = Vec::new();
    let mut raw: BTreeMap<String, String> = TOKENS.iter().map(|t| (t.field.to_string(), t.default.to_string())).collect();
    let packs = chain(id, mine, &mut problems);
    for pack in &packs {
        raw.extend(pack.tokens.clone());
        raw.extend(match mode {
            Mode::Dark => pack.dark.clone(),
            Mode::Light => pack.light.clone(),
        });
    }
    let mut theme = Theme::blank();
    for spec in TOKENS {
        let value = follow(spec.field, &raw).unwrap_or_else(|| {
            problems.push(Problem::note(format!("tokens.{}", spec.name()), "follows itself; its default is used"));
            spec.default.to_string()
        });
        if let Err(why) = theme.set(spec.field, &value) {
            problems.push(Problem::note(format!("tokens.{}", spec.name()), why));
            // Defaults may refer to tokens too.
            let fallback = follow(spec.field, &TOKENS.iter().map(|t| (t.field.to_string(), t.default.to_string())).collect()).unwrap_or_default();
            let _ = theme.set(spec.field, &fallback);
        }
    }
    // The green means the same in every theme, so most leave it be; made for
    // dark screens, it may not read on theirs. One a theme chose is its own.
    let chose = |p: &&Pack| p.tokens.contains_key("good") || if mode == Mode::Dark { p.dark.contains_key("good") } else { p.light.contains_key("good") };
    if !packs.iter().any(chose) {
        let on = theme.island_bottom;
        theme.good = crate::derive::reading(theme.good, crate::colour::readable_on(on), &[on], 4.5);
    }
    let top = packs.last();
    theme.id = top.map_or(ROOT, |p| p.id.as_str()).to_string();
    theme.name = top.map_or("Ghost", |p| p.name.as_str()).to_string();
    theme.accent_from = packs.iter().rev().find_map(|p| match p.accent {
        Accent::From(source) => Some(source),
        Accent::Own => None,
    });
    (theme, problems)
}

/// The theme `id` for someone who prefers `mode`: in that mode if it has one,
/// else in the one it has.
pub fn resolve_for(id: &str, mine: &[Pack], prefers: Mode) -> (Theme, Vec<Problem>) {
    let modes = mine.iter().find(|p| p.id == id).or_else(|| builtin(id)).map_or(&[][..], |p| p.modes.as_slice());
    let mode = if modes.is_empty() || modes.contains(&prefers) { prefers } else { modes[0] };
    resolve(id, mine, mode)
}

/// A token's value after following any `@other`, or `None` in a loop.
fn follow(field: &str, raw: &BTreeMap<String, String>) -> Option<String> {
    let mut at = field;
    for _ in 0..16 {
        let value = raw.get(at)?;
        match value.strip_prefix('@') {
            Some(next) => at = next,
            None => return Some(value.clone()),
        }
    }
    None
}

/// A built-in or default theme by id, in the dark.
pub fn by_id(id: &str) -> Theme {
    resolve(id, &[], Mode::Dark).0
}

/// One text and surface pair of a theme, measured.
#[derive(Clone, Debug)]
pub struct Reading {
    pub what: &'static str,
    /// The token to change to fix it.
    pub token: &'static str,
    pub text: u32,
    pub on: u32,
    pub ratio: f32,
    pub least: f32,
}

impl Reading {
    pub fn passes(&self) -> bool {
        self.ratio >= self.least
    }
}

/// Every text and surface pair a theme has to get right.
pub fn readability(t: &Theme) -> Vec<Reading> {
    let lit = over(t.plate_lit, t.plate_lit_mix, t.plate_shade);
    let hot_lit = over(t.hot_lit, t.plate_lit_mix, t.hot_shade);
    let pairs = [
        ("Names on screens", "ink", t.ink, t.screen, 7.0),
        ("Hints on screens", "soft", t.soft, t.screen, 7.0),
        ("Panel text", "ink", t.ink, t.panel, 7.0),
        ("Panel titles", "soft", t.soft, t.panel, 7.0),
        ("Quiet text", "dim", t.dim, t.screen, 4.5),
        ("Plate text in shadow", "plate-ink", t.plate_ink, t.plate_shade, 4.5),
        ("Plate text in light", "plate-ink", t.plate_ink, lit, 4.5),
        ("Chosen text in shadow", "hot-ink", t.hot_ink, t.hot_shade, 4.5),
        ("Chosen text in light", "hot-ink", t.hot_ink, hot_lit, 4.5),
        ("Kanji on the bezel in shadow", "soft", t.soft, t.bezel_shade, 4.5),
        ("Kanji on the bezel in light", "soft", t.soft, t.bezel_lit, 4.5),
        ("Chosen kanji in shadow", "signal", t.signal, t.bezel_shade, 3.0),
        ("Chosen kanji in light", "signal", t.signal, t.bezel_lit, 3.0),
        ("Signal on screens", "signal", t.signal, t.screen, 4.5),
        ("Markings on screens", "accent", t.accent, t.screen, 4.5),
        ("Text on markings", "on-accent", t.on_accent, t.accent, 7.0),
        ("Text on the lock", "on-cool", t.on_cool, t.cool, 7.0),
        ("The lock on screens", "cool", t.cool, t.screen, 3.0),
        ("Hazard stripes", "hazard", t.hazard, t.accent, 3.0),
        ("Island text", "ink", t.ink, t.island_bottom, 7.0),
        ("Island secondary text", "soft", t.soft, t.island_bottom, 4.5),
        ("Good news on the island", "good", t.good, t.island_bottom, 4.5),
    ];
    let mut out: Vec<Reading> = pairs.iter().map(|&(what, token, text, on, least)| Reading { what, token, text, on, ratio: contrast(text, on), least }).collect();
    // A slot's own colour: a console's labels sit on it; armour wears it as a
    // marking on the plate, which has to show but carries no text.
    for &colour in &t.slot_palette {
        out.push(if t.island_form == Form::Elbow {
            Reading { what: "Plate text on a slot's colour", token: "plate-ink", text: t.plate_ink, on: colour, ratio: contrast(t.plate_ink, colour), least: 4.5 }
        } else {
            Reading { what: "A slot's colour on its plate", token: "slot-palette", text: colour, on: t.plate_shade, ratio: contrast(colour, t.plate_shade), least: 3.0 }
        });
    }
    // The screen behind glass can be anything: hold every see-through surface
    // to the worst it can get, a white page or a black one, blurred.
    let tinted = |material: Material, strength: f32, tint: u32, behind: u32| match material {
        Material::Glass => over(tint, strength * GLASS, behind),
        Material::Frost => over(tint, strength, behind),
        Material::Solid => tint,
        Material::Amoled => 0,
    };
    for (behind, plate_what, plate_lit_what, screen_what, panel_what, island_what) in [
        (0xFFFFFF, "Plate text over a white page", "Lit plate text over a white page", "Names over a white page", "Panel text over a white page", "Island text over a white page"),
        (0x000000, "Plate text over a black page", "Lit plate text over a black page", "Names over a black page", "Panel text over a black page", "Island text over a black page"),
    ] {
        let disc = tinted(t.wheel_material, t.frost_strength, t.frost, behind);
        let plate = over(t.plate_shade, t.plate_opacity, disc);
        let plate_lit = over(t.plate_lit, t.plate_lit_mix, plate);
        let screen = over(t.screen, t.screen_opacity, disc);
        let panel = tinted(t.panel_material, t.panel_opacity, t.panel, behind);
        let island = tinted(t.island_material, t.island_strength + 0.12, t.island_bottom, behind);
        for (what, token, text, on) in [(plate_what, "plate-opacity", t.plate_ink, plate), (plate_lit_what, "plate-opacity", t.plate_ink, plate_lit), (screen_what, "screen-opacity", t.ink, screen), (panel_what, "panel-opacity", t.ink, panel), (island_what, "island-strength", t.ink, island)] {
            out.push(Reading { what, token, text, on, ratio: contrast(text, on), least: 4.5 });
        }
    }
    out
}

/// Changes as little as it can so a theme reads: text moves toward black or
/// white, and see-through surfaces become more solid. Returns tokens to write
/// over the theme's own.
pub fn fix(id: &str, mine: &[Pack], mode: Mode) -> BTreeMap<String, String> {
    let mut tokens: BTreeMap<String, String> = BTreeMap::new();
    let top = mine.iter().find(|p| p.id == id).or_else(|| builtin(id)).cloned().unwrap_or_default();
    for _ in 0..40 {
        let mut pack = top.clone();
        pack.tokens.extend(tokens.iter().map(|(k, v)| (k.replace('-', "_"), v.clone())));
        let mut all: Vec<Pack> = mine.iter().filter(|p| p.id != id).cloned().collect();
        pack.id = id.to_string();
        all.push(pack);
        let (theme, _) = resolve(id, &all, mode);
        let Some(bad) = readability(&theme).into_iter().find(|r| !r.passes()) else { break };
        if bad.token.ends_with("opacity") || bad.token.ends_with("strength") {
            let now = theme.values().into_iter().find(|(k, _)| k == bad.token).and_then(|(_, v)| v.parse::<f32>().ok()).unwrap_or(0.8);
            tokens.insert(bad.token.to_string(), format!("{:.2}", (now + 0.05).min(1.0)));
            if now >= 1.0 {
                break;
            }
        } else if bad.token == "slot-palette" {
            // Only the colour that doesn't show changes; the rest stay.
            let moved = crate::colour::mix(bad.text, crate::colour::readable_on(bad.on), 0.16);
            let palette: Vec<String> = theme.slot_palette.iter().map(|&c| crate::colour::hex(if c == bad.text { moved } else { c })).collect();
            tokens.insert(bad.token.to_string(), palette.join(" "));
        } else {
            tokens.insert(bad.token.to_string(), crate::colour::hex(crate::colour::mix(bad.text, crate::colour::readable_on(bad.on), 0.16)));
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_loads_cleanly() {
        assert_eq!(builtins().len(), BUILT_IN.len());
        for (id, json) in BUILT_IN {
            let (pack, problems) = read_pack(json, id);
            assert!(pack.is_some() && problems.is_empty(), "{id}: {problems:?}");
            let (theme, problems) = resolve(id, &[], Mode::Dark);
            assert!(problems.is_empty(), "{id}: {problems:?}");
            assert_eq!(&theme.id, id);
            assert!(!theme.name.is_empty());
        }
    }

    #[test]
    fn bases_are_there_to_build_on_but_not_offered() {
        for (id, _) in BASES {
            assert!(builtin(id).is_some(), "{id}");
            assert!(builtins().iter().all(|p| p.id != *id), "{id}");
        }
    }

    #[test]
    fn clear_glass_is_graphite_seen_through_and_still_reads() {
        let (solid, glass) = (by_id("graphite"), by_id("crystal"));
        assert_eq!(glass.material, Material::Glass);
        assert_ne!(solid.material, glass.material);
        assert_eq!(solid.signal, glass.signal);
        assert_eq!(solid.switcher_style, glass.switcher_style);
        assert!(readability(&glass).iter().all(|r| r.passes()));
    }

    #[test]
    fn every_theme_set_aside_can_come_back() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("themes/set-aside");
        let mut count = 0;
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            let id = path.file_stem().unwrap().to_str().unwrap().to_string();
            let json = std::fs::read_to_string(&path).unwrap();
            let (pack, problems) = read_pack(&json, &id);
            assert!(pack.is_some() && problems.is_empty(), "{id}: {problems:?}");
            let pack = pack.unwrap();
            let (theme, problems) = resolve_for(&id, std::slice::from_ref(&pack), pack.modes[0]);
            assert!(problems.is_empty(), "{id}: {problems:?}");
            assert_eq!(theme.id, id);
            count += 1;
        }
        assert_eq!(count, 11);
    }

    #[test]
    fn every_built_in_theme_reads_on_every_surface() {
        let mut failures = Vec::new();
        for pack in builtins() {
            for r in pack.modes.iter().flat_map(|m| readability(&resolve(&pack.id, &[], *m).0)) {
                if !r.passes() {
                    failures.push(format!("{}: {} is {:.1}:1, needs {}:1 ({:06X} on {:06X})", pack.name, r.what, r.ratio, r.least, r.text, r.on));
                }
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }

    // Washi by day had the green made for dark screens, at 1.1:1.
    #[test]
    fn good_news_reads_by_day_and_a_green_you_chose_is_only_reported() {
        let washi = |mine: &[Pack], mode| resolve("washi", mine, mode).0;
        let (night, day) = (washi(&[], Mode::Dark), washi(&[], Mode::Light));
        assert_eq!(night.good, 0x7CFF9A, "it read there already");
        assert!(contrast(day.good, day.island_bottom) >= 4.5, "{:06X} on {:06X}", day.good, day.island_bottom);
        let [r, g, b] = [day.good >> 16 & 255, day.good >> 8 & 255, day.good & 255];
        assert!(g > r && g > b, "still a green: {:06X}", day.good);
        // Your own theme on top of it: its green follows, unless you set one.
        let mut mine = Pack { id: "mine".into(), extends: Some("washi".into()), ..Pack::default() };
        assert_eq!(resolve("mine", std::slice::from_ref(&mine), Mode::Light).0.good, day.good);
        mine.tokens.insert("good".into(), "#7CFF9A".into());
        let yours = resolve("mine", std::slice::from_ref(&mine), Mode::Light).0;
        assert_eq!(yours.good, 0x7CFF9A);
        assert!(readability(&yours).iter().any(|r| r.token == "good" && !r.passes()), "reported, with a fix");
        let fixed = fix("mine", std::slice::from_ref(&mine), Mode::Light);
        assert!(fixed.contains_key("good"));
    }

    #[test]
    fn a_consoles_labels_read_on_all_its_blocks_by_day_and_night() {
        for mode in [Mode::Dark, Mode::Light] {
            let t = resolve("bridge", &[], mode).0;
            assert_eq!(t.island_form, crate::Form::Elbow);
            for block in [t.plate_shade, t.tone_a, t.tone_b, t.tone_c] {
                assert!(contrast(t.plate_ink, block) >= 4.5, "{:06X} on {block:06X}", t.plate_ink);
            }
        }
    }

    #[test]
    fn the_new_themes_change_with_the_mode() {
        for id in ["bridge", "mobile-suit"] {
            let (dark, light) = (resolve(id, &[], Mode::Dark).0, resolve(id, &[], Mode::Light).0);
            assert_ne!(dark.screen, light.screen);
            assert_eq!(dark.island_form, light.island_form);
            assert!(crate::luminance(light.screen) > crate::luminance(dark.screen));
        }
    }

    #[test]
    fn the_chosen_plate_stands_out_in_every_built_in_theme() {
        for pack in builtins() {
            let t = by_id(&pack.id);
            let (a, b) = (over(t.plate_lit, t.plate_lit_mix, t.plate_shade), over(t.hot_lit, t.plate_lit_mix, t.hot_shade));
            let d = |s: u32| ((a >> s) & 255) as f32 / 255.0 - ((b >> s) & 255) as f32 / 255.0;
            assert!((d(16).powi(2) + d(8).powi(2) + d(0).powi(2)).sqrt() > 0.25, "{}", pack.name);
        }
    }

    #[test]
    fn a_slot_palette_goes_round_and_without_one_each_surface_keeps_its_colour() {
        let pack = mine(r##"{"extends":"sumi","tokens":{"slot-palette":"#110000, #002200 #000033"}}"##, "team");
        let (t, problems) = resolve("team", &[pack], Mode::Dark);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(t.slot_palette, vec![0x110000, 0x002200, 0x000033]);
        assert_eq!([0, 1, 2, 3, 4].map(|i| t.slot_colour(i, 6, 0xABCDEF)), [0x110000, 0x002200, 0x000033, 0x110000, 0x002200]);
        // Seven slots: the seventh would be red beside the first.
        assert_eq!([5, 6].map(|i| t.slot_colour(i, 7, 0)), [0x000033, 0x002200]);
        let plain = by_id("sumi");
        assert!(plain.slot_palette.is_empty());
        assert_eq!(plain.slot_colour(5, 8, plain.accent), plain.accent);
        let (bad, problems) = read_pack(r##"{"tokens":{"slot-palette":"#110000 red"}}"##, "bad");
        assert!(bad.is_some() && problems.iter().any(|p| p.at == "tokens.slot-palette" && !p.fatal), "{problems:?}");
    }

    #[test]
    fn the_dock_looks_like_the_island_unless_a_theme_says_otherwise() {
        use crate::catalog::{Form, Material};
        // Every built-in theme: the dock drawn exactly as before.
        for pack in builtins() {
            for mode in pack.modes.iter() {
                let t = resolve(&pack.id, &[], *mode).0;
                assert_eq!(t.for_dock(), t, "{} {mode:?}", pack.id);
                assert_eq!((t.dock_indicator, t.dock_indicator_front), (t.signal, t.hot_line));
            }
        }
        let pack = mine(r##"{"extends":"sumi","tokens":{"dock-form":"vee","dock-material":"solid","dock-strength":0.9,"dock-solid":"#102030","dock-border":"#FF0000","dock-border-width":2.5,"dock-indicator":"#00FF00","dock-indicator-front":"#0000FF"}}"##, "docked");
        let (t, problems) = resolve("docked", &[pack], Mode::Dark);
        assert!(problems.is_empty(), "{problems:?}");
        let island = by_id("sumi");
        assert_eq!((t.island_form, t.island_material, t.outline), (island.island_form, island.island_material, island.outline), "the island stays as it was");
        let d = t.for_dock();
        assert_eq!((d.island_form, d.island_material, d.island_strength, d.island_solid, d.outline, d.outline_width), (Form::Vee, Material::Solid, 0.9, 0x102030, 0xFF0000, 2.5));
        assert_eq!((d.dock_indicator, d.dock_indicator_front), (0x00FF00, 0x0000FF));
        assert_eq!(d.ink, t.ink, "and nothing else");
    }

    #[test]
    fn only_vanguard_brings_a_slot_palette_so_the_rest_draw_as_before() {
        for pack in builtins() {
            let t = by_id(&pack.id);
            assert_eq!(!t.slot_palette.is_empty(), pack.id == "vanguard", "{}", pack.name);
        }
    }

    #[test]
    fn a_slot_colour_that_doesnt_show_is_the_only_one_fixed() {
        let pack = mine(r##"{"extends":"vanguard","tokens":{"slot-palette":"#E8B44A #161B25"}}"##, "dim");
        let (t, _) = resolve("dim", std::slice::from_ref(&pack), Mode::Dark);
        assert!(readability(&t).iter().any(|r| r.what == "A slot's colour on its plate" && !r.passes()));
        let fixed = fix("dim", std::slice::from_ref(&pack), Mode::Dark);
        let mut good = pack.clone();
        good.tokens.extend(fixed.iter().map(|(k, v)| (k.replace('-', "_"), v.clone())));
        let (t, _) = resolve("dim", &[good], Mode::Dark);
        assert!(readability(&t).iter().all(Reading::passes));
        assert_eq!(t.slot_palette[0], 0xE8B44A);
    }

    fn mine(json: &str, id: &str) -> Pack {
        read_pack(json, id).0.unwrap()
    }

    #[test]
    fn a_theme_writes_only_what_differs() {
        let pack = mine(r##"{"extends":"sumi","tokens":{"accent":"#123456"}}"##, "mine");
        let (t, problems) = resolve("mine", &[pack], Mode::Dark);
        assert!(problems.is_empty());
        assert_eq!(t.accent, 0x123456);
        assert_eq!(t.hot_lit, by_id("sumi").hot_lit);
    }

    #[test]
    fn new_tokens_follow_what_themes_already_say() {
        // plate-ink, the materials and panel-edge have no value of their own by default.
        let pack = mine(r##"{"tokens":{"ink":"#ABCDEF","material":"glass"}}"##, "mine");
        let (t, _) = resolve("mine", &[pack], Mode::Dark);
        assert_eq!((t.plate_ink, t.panel_edge), (0xABCDEF, 0xABCDEF));
        assert_eq!(t.panel_material, crate::Material::Glass);
        assert_eq!(t.island_material, crate::Material::Glass);
    }

    #[test]
    fn a_form_that_is_gone_falls_back_and_the_rest_of_the_theme_stands() {
        let (pack, problems) = read_pack(r##"{"extends":"sumi","tokens":{"island-form":"pill","accent":"#123456"}}"##, "old");
        assert!(problems.iter().all(|p| !p.fatal) && problems.iter().any(|p| p.at == "tokens.island-form"));
        let (t, _) = resolve("old", &[pack.unwrap()], Mode::Dark);
        assert_eq!(t.island_form, by_id("sumi").island_form);
        assert_eq!(t.accent, 0x123456);
    }

    #[test]
    fn broken_chains_and_loops_still_give_a_theme() {
        let (t, problems) = resolve("nothing", &[], Mode::Dark);
        assert_eq!(t.ink, by_id("ghost").ink);
        assert!(!problems.is_empty());
        let a = mine(r#"{"extends":"b"}"#, "a");
        let b = mine(r#"{"extends":"a"}"#, "b");
        let (_, problems) = resolve("a", &[a, b], Mode::Dark);
        assert!(problems.iter().any(|p| p.message.contains("itself")));
        let lost = mine(r#"{"tokens":{"ink":"@soft","soft":"@ink"}}"#, "lost");
        let (t, problems) = resolve("lost", &[lost], Mode::Dark);
        assert!(!problems.is_empty());
        assert_eq!(t.ink, 0xF6E7D8);
    }

    #[test]
    fn fixing_makes_a_bad_theme_read() {
        let bad = mine(r##"{"tokens":{"ink":"#555555","panel-opacity":0.2,"hot-ink":"#8E1A2C"}}"##, "bad");
        assert!(readability(&resolve("bad", std::slice::from_ref(&bad), Mode::Dark).0).iter().any(|r| !r.passes()));
        let fixed = fix("bad", std::slice::from_ref(&bad), Mode::Dark);
        let mut good = bad.clone();
        good.tokens.extend(fixed.iter().map(|(k, v)| (k.replace('-', "_"), v.clone())));
        let (t, _) = resolve("bad", &[good], Mode::Dark);
        let left: Vec<&str> = readability(&t).iter().filter(|r| !r.passes()).map(|r| r.what).collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_light_only_theme_shows_light_for_everyone() {
        let pack = mine(r##"{"modes":["light"],"light":{"tokens":{"ink":"#222222"}}}"##, "day");
        let (t, _) = resolve_for("day", std::slice::from_ref(&pack), Mode::Dark);
        assert_eq!(t.ink, 0x222222);
    }

    #[test]
    fn modes_change_only_what_they_write() {
        let pack = mine(r##"{"modes":["dark","light"],"tokens":{"soft":"#111111"},"light":{"tokens":{"ink":"#222222"}}}"##, "pair");
        let (dark, _) = resolve("pair", std::slice::from_ref(&pack), Mode::Dark);
        let (light, _) = resolve("pair", std::slice::from_ref(&pack), Mode::Light);
        assert_eq!((dark.soft, light.soft), (0x111111, 0x111111));
        assert_eq!((dark.ink, light.ink), (0xF6E7D8, 0x222222));
    }

    #[test]
    fn every_start_style_has_a_name_and_nothing_else_is_one() {
        use crate::StartStyle;
        for style in StartStyle::ALL {
            assert_eq!(StartStyle::parse(style.id()), Some(style));
            assert!(!style.label().is_empty());
            let theme = resolve("styled", &[mine(&format!(r#"{{"tokens":{{"start-style":"{}"}}}}"#, style.id()), "styled")], Mode::Dark);
            assert!(theme.1.is_empty(), "{:?}", theme.1);
            assert_eq!(theme.0.start_style, style);
            assert!(theme.0.values().contains(&("start-style".to_string(), style.id().to_string())));
        }
        for junk in ["", "Deck", "flight-deck", "flight deck", "armour bay", "folding-screen", "magazine", " deck"] {
            assert_eq!(StartStyle::parse(junk), None, "{junk:?}");
        }
        // A style that isn't one is said when the theme is read, and falls back.
        let (pack, problems) = read_pack(r#"{"extends":"washi","tokens":{"start-style":"tunnel"}}"#, "odd");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].message.contains("tunnel"), "{problems:?}");
        assert_eq!(resolve("odd", &[pack.unwrap()], Mode::Dark).0.start_style, StartStyle::Folding);
    }

    #[test]
    fn every_menu_form_is_some_themes_own_and_a_wrong_one_is_said() {
        use crate::MenuForm;
        for form in MenuForm::ALL {
            assert_eq!(MenuForm::parse(form.id()), Some(*form));
            assert!(builtins().iter().any(|p| by_id(&p.id).menu_form == *form), "{form:?} is no theme's");
        }
        for (id, form) in [("graphite", MenuForm::Blades), ("washi", MenuForm::Ink), ("mobile-suit", MenuForm::Wings), ("neo-tokyo", MenuForm::Trails), ("sortie", MenuForm::Field), ("arc", MenuForm::Reactor), ("section", MenuForm::Scope), ("bridge", MenuForm::Console)] {
            for mode in [Mode::Dark, Mode::Light] {
                assert_eq!(resolve(id, &[], mode).0.menu_form, form, "{id} {mode:?}");
            }
        }
        let (pack, problems) = read_pack(r#"{"extends":"washi","tokens":{"menu-form":"round"}}"#, "odd");
        assert!(problems.len() == 1 && problems[0].message.contains("round"), "{problems:?}");
        assert_eq!(resolve("odd", &[pack.unwrap()], Mode::Dark).0.menu_form, MenuForm::Ink);
    }

    #[test]
    fn every_built_in_theme_brings_its_start_style_by_day_and_night() {
        use crate::StartStyle::*;
        let homes = [
            (Deck, &["graphite", "bridge", "refinement", "divergence"][..]),
            (Schematic, &["mobile-suit", "vanguard"]),
            (Armour, &["rampart", "spiral", "wildmetal"]),
            (Tribunal, &["sortie"]),
            (Hive, &["glitch", "undercity"]),
            (Skyline, &["neo-tokyo"]),
            (Dive, &["section", "grid"]),
            (Orbit, &["positron", "lensing"]),
            (Visor, &["arc", "drift", "off-world"]),
            (Console, &["mother"]),
            (Folding, &["washi", "ledger", "dusk", "halftone"]),
        ];
        let named: Vec<&str> = homes.iter().flat_map(|(_, ids)| ids.iter().copied()).collect();
        for pack in builtins() {
            assert!(named.contains(&pack.id.as_str()), "{} has no home style in the table", pack.id);
        }
        assert_eq!(named.len(), builtins().len());
        for (style, ids) in homes {
            for id in ids {
                for mode in [Mode::Dark, Mode::Light] {
                    let (theme, problems) = resolve(id, &[], mode);
                    assert!(problems.is_empty(), "{id}: {problems:?}");
                    assert_eq!(theme.start_style, style, "{id} {mode:?}");
                }
            }
        }
        // A theme without its own, and the bases, are Flight Deck.
        for id in ["ghost", "sumi", "crystal", "made-up"] {
            assert_eq!(by_id(id).start_style, Deck, "{id}");
        }
        assert_eq!(resolve("plain", &[mine(r#"{"extends":"ghost"}"#, "plain")], Mode::Light).0.start_style, Deck);
    }

    #[test]
    fn the_kept_themes_bring_their_wallpaper_transition_and_picker() {
        use crate::{WallPicker as P, WallTransition as T};
        // The vibe plan's table (2026-12-10), the pickers as the picker plan
        // has them (2026-12-17), by day and by night.
        let table = [
            ("washi", T::InkBleed, P::Cards),
            ("graphite", T::SoftWipe, P::Strip),
            ("section", T::Aperture, P::Flow),
            ("neo-tokyo", T::Slash, P::Slant),
            ("arc", T::ZoomThrough, P::Orbit),
            ("sortie", T::BlastDoors, P::Slant),
            ("bridge", T::Rebuild, P::Strip),
            ("mobile-suit", T::ImpactFrames, P::Tunnel),
            ("mother", T::Crt, P::RadialFan),
        ];
        for (id, transition, picker) in table {
            for mode in [Mode::Dark, Mode::Light] {
                let (theme, problems) = resolve(id, &[], mode);
                assert!(problems.is_empty(), "{id}: {problems:?}");
                assert_eq!((theme.wallpaper_transition, theme.wallpaper_picker), (transition, picker), "{id} {mode:?}");
            }
        }
        // A theme saying nothing gets Graphite's, and a bad name is a problem.
        assert_eq!(by_id("ghost").wallpaper_transition, T::SoftWipe);
        let (pack, problems) = read_pack(r#"{"extends":"washi","tokens":{"wallpaper-transition":"teleport"}}"#, "odd");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].message.contains("teleport"), "{problems:?}");
        assert_eq!(resolve("odd", &[pack.unwrap()], Mode::Dark).0.wallpaper_transition, T::InkBleed);
        // The glow and edge follow the theme's own colours.
        let g = by_id("graphite");
        assert_eq!((g.wallpaper_glow, g.wallpaper_edge), (g.accent, g.signal));
    }

    #[test]
    fn the_start_style_changes_nothing_else_in_any_theme() {
        // Every built-in and base with its start style taken out: each theme
        // must then resolve to exactly what it does now, start style aside.
        let without: Vec<Pack> = builtins()
            .iter()
            .chain(BASES.iter().filter_map(|(id, _)| builtin(id)))
            .cloned()
            .map(|mut p| {
                for tokens in [&mut p.tokens, &mut p.dark, &mut p.light] {
                    tokens.remove("start_style");
                }
                p
            })
            .collect();
        let start = TOKENS.iter().position(|t| t.field == "start_style").unwrap();
        for pack in builtins() {
            for mode in [Mode::Dark, Mode::Light] {
                let (now, _) = resolve(&pack.id, &[], mode);
                let (before, problems) = resolve(&pack.id, &without, mode);
                assert!(problems.is_empty(), "{}: {problems:?}", pack.id);
                assert_eq!(before.start_style, crate::StartStyle::Deck);
                let (mut now_values, mut before_values) = (now.values(), before.values());
                now_values.remove(start);
                before_values.remove(start);
                assert_eq!(now_values, before_values, "{} {mode:?}", pack.id);
                assert_eq!((&now.id, &now.name, now.accent_from), (&before.id, &before.name, before.accent_from));
            }
        }
    }
}
