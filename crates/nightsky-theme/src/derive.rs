//! A whole theme from a few choices (the Studio's Simple tab). Every surface
//! comes from the background, the armour colour and the two accents at
//! different strengths; text moves toward white or black only as far as it
//! needs to read on everything it sits on.

use std::collections::BTreeMap;

use crate::catalog::Material;
use crate::colour::{contrast, hex, luminance, mix, over, readable_on};
use crate::pack::{Mode, Pack};
use crate::resolve::{Reading, readability, resolve};

/// The few choices a theme can be made from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Simple {
    pub background: u32,
    pub armour: u32,
    pub chosen: u32,
    pub signal: u32,
    pub accent: u32,
    pub text: u32,
    pub material: Material,
}

/// Mixes `c` toward `to` until it reads at `least` on every surface.
pub(crate) fn reading(mut c: u32, to: u32, on: &[u32], least: f32) -> u32 {
    for _ in 0..24 {
        if on.iter().all(|s| contrast(c, *s) >= least) {
            break;
        }
        c = mix(c, to, 0.14);
    }
    c
}

/// The tokens for `s`, as a `theme.json` writes them.
pub fn derive(s: Simple) -> BTreeMap<String, String> {
    let bg = s.background;
    let light = luminance(bg) > 0.4;
    let toward = if light { 0x000000 } else { 0xFFFFFF };
    let away = if light { 0xFFFFFF } else { 0x000000 };
    // Dark parts sit deeper than the background; light ones brighter.
    let deep = mix(bg, away, 0.3);
    let panel = mix(bg, away, 0.45);
    let bezel_shade = mix(bg, toward, 0.04);
    let bezel_lit = mix(bg, toward, 0.12);
    let plate_shade = mix(s.armour, bg, 0.82);
    let plate_lit = s.armour;
    let lit = over(plate_lit, 0.5, plate_shade);
    let hot_shade = mix(s.chosen, 0x000000, 0.3);
    let hot_lit = s.chosen;
    let hot_mid = over(hot_lit, 0.5, hot_shade);
    let hot_ink = reading(readable_on(hot_mid), readable_on(hot_mid), &[hot_shade, hot_mid], 4.5);
    let surfaces = [deep, panel, bg];
    let ink = reading(s.text, toward, &surfaces, 7.0);
    let plate_ink = reading(ink, if luminance(lit) > 0.4 { 0x000000 } else { 0xFFFFFF }, &[plate_shade, lit], 4.5);
    let soft = reading(mix(ink, bg, 0.3), toward, &[deep, panel, bezel_shade, bezel_lit], 7.0);
    let dim = reading(mix(ink, bg, 0.48), toward, &[deep], 4.5);
    let signal = reading(s.signal, toward, &[deep, bezel_shade, bezel_lit], 4.5);
    let mut accent = reading(s.accent, toward, &[deep], 4.5);
    // Its label has to read too, and that may ask for a clearer accent.
    for _ in 0..12 {
        if contrast(readable_on(accent), accent) >= 7.0 {
            break;
        }
        accent = mix(accent, toward, 0.12);
    }
    let on_accent = readable_on(accent);
    // The same goes for the cool tone, which starts from a clear blue.
    let mut cool = reading(0x62D0FF, toward, &[deep], 3.0);
    for _ in 0..12 {
        if contrast(readable_on(cool), cool) >= 7.0 {
            break;
        }
        cool = mix(cool, toward, 0.12);
    }

    let mut out = BTreeMap::new();
    let mut put = |name: &str, value: String| {
        out.insert(name.to_string(), value);
    };
    let material = match s.material {
        Material::Glass => "glass",
        Material::Frost => "frost",
        Material::Solid => "solid",
        Material::Amoled => "amoled",
    };
    put("material", material.to_string());
    for (name, value) in [
        ("ink", ink),
        ("soft", soft),
        ("dim", dim),
        ("signal", signal),
        ("accent", accent),
        ("on-accent", on_accent),
        ("cool", cool),
        ("on-cool", readable_on(cool)),
        ("hazard", on_accent),
        ("raise", bezel_shade),
        ("line", bezel_lit),
        ("line-strong", mix(bezel_lit, toward, 0.1)),
        ("outline", if light { mix(bg, 0x000000, 0.8) } else { 0x000000 }),
        ("frost", bg),
        ("plate-shade", plate_shade),
        ("plate-lit", plate_lit),
        ("plate-ink", plate_ink),
        ("hot-shade", hot_shade),
        ("hot-lit", hot_lit),
        ("hot-ink", hot_ink),
        ("hot-line", mix(hot_ink, hot_lit, 0.3)),
        ("bezel-shade", bezel_shade),
        ("bezel-lit", bezel_lit),
        ("machine", deep),
        ("bolt", mix(bezel_lit, toward, 0.12)),
        ("screen", deep),
        ("blade-shade", mix(bg, toward, 0.08)),
        ("blade-lit", mix(bg, toward, 0.14)),
        ("panel", panel),
        ("island-top", bg),
        ("island-bottom", panel),
    ] {
        put(name, hex(value));
    }
    solid_enough(out)
}

/// Raises the tints until text reads over the worst screens, white and black.
/// Clear glass goes as far as it can, then its island and panels turn to frost.
fn solid_enough(mut tokens: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let reads = |tokens: &BTreeMap<String, String>| {
        let pack = Pack { id: "derived".into(), tokens: tokens.iter().map(|(k, v)| (k.replace('-', "_"), v.clone())).collect(), ..Pack::default() };
        let (theme, _) = resolve("derived", &[pack], Mode::Dark);
        readability(&theme).iter().all(Reading::passes)
    };
    for frosted in [false, true] {
        if frosted {
            tokens.insert("island-material".to_string(), "frost".to_string());
            tokens.insert("panel-material".to_string(), "frost".to_string());
        }
        for step in 0..12 {
            let up = step as f32 * 0.04;
            for (name, base) in [("frost-strength", 0.5), ("plate-opacity", 0.82), ("screen-opacity", 0.86), ("panel-opacity", 0.72), ("island-strength", 0.56)] {
                tokens.insert(name.to_string(), format!("{:.2}", (base + up).min(0.98)));
            }
            if reads(&tokens) {
                return tokens;
            }
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Theme, TOKENS};

    fn theme_of(s: Simple) -> Theme {
        let pack = Pack { id: "made".into(), tokens: derive(s).into_iter().map(|(k, v)| (k.replace('-', "_"), v)).collect(), ..Pack::default() };
        let (t, problems) = resolve("made", &[pack], Mode::Dark);
        assert!(problems.is_empty(), "{problems:?}");
        t
    }

    #[test]
    fn it_writes_only_real_tokens() {
        let s = Simple { background: 0x101014, armour: 0x445566, chosen: 0xAA2233, signal: 0xFF4455, accent: 0xFFB000, text: 0xEEEEEE, material: Material::Frost };
        for name in derive(s).keys() {
            assert!(TOKENS.iter().any(|t| t.name() == *name), "{name}");
        }
    }

    #[test]
    fn any_few_colours_make_a_theme_that_reads() {
        // Awkward choices on purpose: grey text on grey, a dark accent, a pale chosen plate.
        let cases = [
            Simple { background: 0x202020, armour: 0x505050, chosen: 0xD0D0D0, signal: 0x800000, accent: 0x303000, text: 0x707070, material: Material::Frost },
            Simple { background: 0x0A1A2A, armour: 0x204060, chosen: 0x00C0A0, signal: 0x00FF88, accent: 0xFFFF00, text: 0xFFFFFF, material: Material::Glass },
            Simple { background: 0xE8E8EC, armour: 0xFFFFFF, chosen: 0xCC2233, signal: 0xCC2233, accent: 0x3355AA, text: 0x202028, material: Material::Solid },
            Simple { background: 0x000000, armour: 0x101010, chosen: 0x000080, signal: 0x0000FF, accent: 0x000000, text: 0x000000, material: Material::Amoled },
        ];
        for (i, s) in cases.into_iter().enumerate() {
            let failures: Vec<String> = readability(&theme_of(s)).iter().filter(|r| !r.passes()).map(|r| format!("{}: {:.1}", r.what, r.ratio)).collect();
            assert!(failures.is_empty(), "case {i}: {failures:?}");
        }
    }
}
