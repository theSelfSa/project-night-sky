//! skwd-paper's transition catalogue: names, order, families, timing and the
//! random rule.
//!
//! Ported from skwd-paper (https://github.com/liixini/skwd-paper), commit
//! ab6d71d6abaeb0f519003c11ff968c9dc296ed11 (crates/paper-shaders/src/effects/catalog.rs,
//! crates/paper-shaders/src/sand.rs, crates/paper-control/src/transitions.rs), and
//! from skwd-deck (crates/wall-proto/src/transitions.rs, the families).
//! Copyright (c) 2025-2026 liixini, MIT License: see skwd/LICENSE.

/// The 30 effects "random" picks from, in skwd-paper's EFFECTS order.
pub const EFFECTS: [&str; 30] = [
    "pixelate",
    "iris",
    "glitch",
    "voronoi-shatter",
    "heat-melt",
    "plasma-flow",
    "ink-splash",
    "smoke",
    "chromatic-bloom",
    "inkwell-drop",
    "pixelfade-wave",
    "soft-warp-fade",
    "zoom-blur-pull",
    "mosaic-tumble",
    "crosswarp",
    "morph",
    "circle-crop",
    "colour-distance",
    "crossfade",
    "directional",
    "directional-scaled",
    "glitch-displace",
    "polka-dots-curtain",
    "puzzle-right",
    "crosshatch",
    "directional-wipe",
    "fadecolor",
    "parametric-glitch",
    "perlin",
    "randomsquares",
];

/// The studio pieces, chosen by name only (never by "random").
pub const STUDIO: [&str; 5] = ["photo-cutout", "slat-turn", "crop-relay", "sunlit-arcade", "paper-heart"];

/// The sand styles, in skwd-paper's order.
pub const SAND: [&str; 9] = [
    "sand-bloom",
    "sand-maelstrom",
    "sand-murmuration",
    "sand-donut",
    "sand-globe",
    "sand-helix",
    "sand-galaxy",
    "sand-mobius",
    "sand-tornado",
];

/// The style id each sand style pushes as `u_style`.
pub(crate) const SAND_STYLE_IDS: [i32; 9] = [0, 4, 7, 8, 10, 11, 12, 13, 14];

/// The built-in fade (smoothstep of progress), skwd-paper's default effect.
pub const FADE: &str = "fade";

/// Every transition this crate draws: the 30 effects, the 5 studio pieces, the
/// 9 sand styles and the fade. skwd-paper's `drawing` is not here: it needs pen
/// strokes, which Project Night Sky has no source for.
pub const NAMES: [&str; 45] = [
    "pixelate",
    "iris",
    "glitch",
    "voronoi-shatter",
    "heat-melt",
    "plasma-flow",
    "ink-splash",
    "smoke",
    "chromatic-bloom",
    "inkwell-drop",
    "pixelfade-wave",
    "soft-warp-fade",
    "zoom-blur-pull",
    "mosaic-tumble",
    "crosswarp",
    "morph",
    "circle-crop",
    "colour-distance",
    "crossfade",
    "directional",
    "directional-scaled",
    "glitch-displace",
    "polka-dots-curtain",
    "puzzle-right",
    "crosshatch",
    "directional-wipe",
    "fadecolor",
    "parametric-glitch",
    "perlin",
    "randomsquares",
    "photo-cutout",
    "slat-turn",
    "crop-relay",
    "sunlit-arcade",
    "paper-heart",
    "sand-bloom",
    "sand-maelstrom",
    "sand-murmuration",
    "sand-donut",
    "sand-globe",
    "sand-helix",
    "sand-galaxy",
    "sand-mobius",
    "sand-tornado",
    "fade",
];

/// skwd-paper's default length, and the range it accepts.
pub const DEFAULT_MS: u32 = 600;
pub const MIN_MS: u32 = 50;
pub const MAX_MS: u32 = 10_000;

/// The studio pieces' own lengths (skwd-paper STUDIO_TRANSITIONS).
pub const STUDIO_MS: [(&str, u32); 5] =
    [("photo-cutout", 3400), ("slat-turn", 3400), ("crop-relay", 3000), ("sunlit-arcade", 3100), ("paper-heart", 3900)];

/// skwd-deck's families: (key, label, description), "random" first.
pub const FAMILIES: [(&str, &str, &str); 7] = [
    ("random", "Random", "A different transition every time."),
    ("fade", "Fade", "Dissolves and blends, no geometry."),
    ("wipe", "Wipe", "A shape or edge sweeps across the screen."),
    ("warp", "Warp", "The image bends, stretches or ripples."),
    ("break", "Break up", "The image shatters, pixelates or smears."),
    ("sand", "Sand", "Every pixel becomes a grain and flies into a shape."),
    ("studio", "Studio", "Cut, folded and staged transitions."),
];

/// skwd-paper's "random": `nanos % (9 + 30)` over the sand styles, then the
/// 30 effects. No rule against repeats; studio and drawing are never picked.
/// skwd passes the sub-second nanoseconds of the clock.
pub fn pick_random(nanos: u32) -> &'static str {
    let pick = nanos as usize % (SAND.len() + EFFECTS.len());
    if pick < SAND.len() { SAND[pick] } else { EFFECTS[pick - SAND.len()] }
}

/// A studio piece's own length.
pub fn studio_ms(effect: &str) -> Option<u32> {
    STUDIO_MS.iter().find(|(name, _)| *name == effect).map(|(_, ms)| *ms)
}

/// How long a transition runs. `configured_ms` 0 means none set, and then, as
/// skwd-paper, a studio piece takes its own length and everything else 600 ms.
/// With `preset_timing`, a studio piece always takes its own length. Anything
/// else is held to skwd's 50–10 000 ms.
pub fn duration_ms(effect: &str, configured_ms: u32, preset_timing: bool) -> u32 {
    if (preset_timing || configured_ms == 0)
        && let Some(ms) = studio_ms(effect)
    {
        return ms;
    }
    let ms = if configured_ms == 0 { DEFAULT_MS } else { configured_ms };
    ms.clamp(MIN_MS, MAX_MS)
}

/// The family key of a transition (skwd-deck's grouping); "fade" (the built-in
/// one, which skwd-deck does not list) is put with the fades.
pub fn family(name: &str) -> Option<&'static str> {
    Some(match name {
        "random" => "random",
        "colour-distance" | "crossfade" | "fadecolor" | "perlin" | "pixelfade-wave" | "soft-warp-fade" | "fade" => "fade",
        "circle-crop" | "crosshatch" | "directional" | "directional-scaled" | "directional-wipe" | "iris"
        | "polka-dots-curtain" | "puzzle-right" | "randomsquares" => "wipe",
        "crosswarp" | "heat-melt" | "morph" | "zoom-blur-pull" => "warp",
        "chromatic-bloom" | "glitch" | "glitch-displace" | "ink-splash" | "inkwell-drop" | "mosaic-tumble"
        | "parametric-glitch" | "pixelate" | "plasma-flow" | "smoke" | "voronoi-shatter" => "break",
        _ if SAND.contains(&name) => "sand",
        _ if STUDIO.contains(&name) => "studio",
        _ => return None,
    })
}

/// skwd-paper `sand_window`: the first grain id and how many grains are drawn.
/// Each picture has GW×GH grains; the first half are the old picture's.
pub(crate) const SAND_GRAINS: i32 = 1920 * 1080 * 2;

pub(crate) fn sand_window(style: i32, progress: f32) -> (i32, i32) {
    let half = SAND_GRAINS / 2;
    if style >= 8 || progress < 0.37 {
        (0, half)
    } else if progress >= 0.54 {
        (half, half)
    } else {
        (0, SAND_GRAINS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_effects_studio_sand_fade() {
        let joined: Vec<&str> = EFFECTS.iter().chain(&STUDIO).chain(&SAND).copied().chain([FADE]).collect();
        assert_eq!(joined, NAMES);
        for name in NAMES {
            assert!(family(name).is_some(), "{name} has no family");
        }
    }

    #[test]
    fn random_is_skwds_rule() {
        assert_eq!(pick_random(0), "sand-bloom");
        assert_eq!(pick_random(8), "sand-tornado");
        assert_eq!(pick_random(9), "pixelate");
        assert_eq!(pick_random(38), "randomsquares");
        assert_eq!(pick_random(39), "sand-bloom");
        let mut seen = std::collections::HashSet::new();
        for n in 0..39 {
            seen.insert(pick_random(n));
        }
        assert_eq!(seen.len(), 39);
        assert!(STUDIO.iter().all(|s| !seen.contains(s)) && !seen.contains(FADE));
    }

    #[test]
    fn durations() {
        assert_eq!(duration_ms("crosswarp", 0, false), 600);
        assert_eq!(duration_ms("crosswarp", 10, true), 50);
        assert_eq!(duration_ms("crosswarp", 99_999, false), 10_000);
        assert_eq!(duration_ms("paper-heart", 0, false), 3900);
        assert_eq!(duration_ms("paper-heart", 800, false), 800);
        assert_eq!(duration_ms("paper-heart", 800, true), 3900);
        assert_eq!(duration_ms("crop-relay", 0, true), 3000);
    }

    #[test]
    fn sand_windows() {
        assert_eq!(sand_window(0, 0.2), (0, 2_073_600));
        assert_eq!(sand_window(0, 0.4), (0, 4_147_200));
        assert_eq!(sand_window(0, 0.6), (2_073_600, 2_073_600));
        assert_eq!(sand_window(8, 0.6), (0, 2_073_600));
    }
}
