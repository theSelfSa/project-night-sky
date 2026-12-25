//! A whole theme in a picture's colours. Every colour keeps its tone, so what
//! read before still reads; only hue and chroma move. Surfaces, lines and
//! text all take the picture's own hue, as a tonal palette has them; marks
//! that stood apart from the signal still do, though never far from the
//! picture.

use crate::catalog::{Form, Theme};
use crate::colour::{contrast, hex, mix, readable_on};
use crate::hct::Hct;
use crate::resolve::readability;

/// Below this a colour is a grey: it has no hue to turn, and gives none.
const GREY: f64 = 12.0;
/// The most a grey takes of the new hue.
const HINT: f64 = 8.0;
/// These mean something whatever the theme: good news, a flash, a shadow.
const KEPT: &[&str] = &["good", "impact", "start_shadow"];
/// Surfaces, lines and text: the picture's hue, whatever theirs was.
const SURFACES: &[&str] = &[
    "ink", "soft", "dim", "hazard", "raise", "line", "line_strong", "outline", "frost", "plate_shade", "plate_lit", "plate_ink", "bezel_shade", "bezel_lit", "machine", "bolt", "screen", "blade_shade", "blade_lit", "panel", "panel_edge", "island_top", "island_bottom", "island_rim", "island_solid", "dock_solid", "dock_border", "widget_ink", "widget_ink_dark", "widget_tint", "start_rim",
];
/// How colourful a surface may be.
const SURFACE: f64 = 26.0;
/// How far round from the picture's hue any other colour may sit, and how
/// colourful it may be beside a muted picture.
const APART: f64 = 60.0;
const MARK: f64 = 44.0;
/// The accent is the picture's own hue too: it fills whole tiles.
const OWN_HUE: &[&str] = &["accent", "on_accent"];
/// Marks that show what the signal or the chosen plate does: they go on
/// matching it where they did.
const MARKS: &[&str] = &["dock_indicator", "dock_indicator_front", "widget_accent", "wallpaper_glow", "wallpaper_edge"];

impl Theme {
    /// This theme as it follows `colour`: its accent, or all of it.
    pub fn follow(&self, colour: u32) -> Self {
        if self.accent_all { self.with_palette(colour) } else { self.with_accent(colour) }
    }

    /// This theme with every colour drawn from `seed`.
    pub fn with_palette(&self, seed: u32) -> Self {
        let s = Hct::of(seed);
        let own = [self.signal, self.accent].map(Hct::of).into_iter().find(|h| h.chroma >= GREY);
        let hint = if s.chroma >= GREY { (s.chroma * 0.14).min(HINT) } else { 0.0 };
        let mut accented = self.with_accent(seed);
        accented.signal = self.signal_in(s);
        let mut t = self.clone();
        // One answer for each colour: themes use few, many times over.
        let mut known: Vec<(u32, bool, u32)> = Vec::new();
        t.each_colour(|field, c| {
            if KEPT.contains(&field) {
                return;
            }
            if MARKS.contains(&field) && (*c == self.signal || *c == self.hot_line) {
                *c = if *c == self.signal { accented.signal } else { accented.hot_line };
                return;
            }
            let surface = SURFACES.contains(&field);
            let own_hue = surface || OWN_HUE.contains(&field) || *c == self.accent;
            if let Some((.., to)) = known.iter().find(|(from, s, _)| from == c && *s == surface) {
                *c = *to;
                return;
            }
            let was = *c;
            let h = Hct::of(was);
            let chroma = if h.chroma >= GREY { if s.chroma >= GREY { h.chroma } else { h.chroma * 0.15 } } else { h.chroma.max(hint) };
            let chroma = chroma.min(if surface { SURFACE } else { s.chroma.max(MARK) });
            let hue = match own {
                Some(o) if !own_hue && h.chroma >= GREY && s.chroma >= GREY => s.hue + ((h.hue - o.hue + 540.0).rem_euclid(360.0) - 180.0).clamp(-APART, APART),
                _ => s.hue,
            };
            let hue = hue.rem_euclid(360.0);
            *c = Hct { hue, chroma, tone: h.tone }.rgb();
            known.push((was, surface, *c));
        });
        (t.signal, t.hot_lit, t.hot_shade, t.hot_ink, t.hot_line) = (accented.signal, accented.hot_lit, accented.hot_shade, accented.hot_ink, accented.hot_line);
        t.on_accent = if contrast(t.on_accent, t.accent) >= 7.0 { t.on_accent } else { readable_on(t.accent) };
        t.settled()
    }

    /// The signal in the picture's hue: as colourful as it was or more, its
    /// tone moved until it shows on every surface it sits on.
    fn signal_in(&self, s: Hct) -> u32 {
        let up = if readable_on(self.screen) == 0xFFFFFF { 2.0 } else { -2.0 };
        let mut h = Hct { chroma: if s.chroma >= GREY { s.chroma.max(MARK) } else { s.chroma }, ..s };
        let shows = |c: u32| contrast(c, self.screen) >= 4.5 && contrast(c, self.bezel_lit) >= 3.0 && contrast(c, self.bezel_shade) >= 3.0;
        for _ in 0..50 {
            if shows(h.rgb()) {
                break;
            }
            h.tone = (h.tone + up).clamp(0.0, 100.0);
        }
        h.rgb()
    }

    /// The last gate on a look put together from parts: every pair
    /// [`readability`] lists moved, as little as it takes, until it reads.
    pub(crate) fn settled(mut self) -> Self {
        for _ in 0..80 {
            self.clear_blocks();
            let Some(bad) = readability(&self).into_iter().find(|r| !r.passes()) else { break };
            let field = bad.token.replace('-', "_");
            if field.ends_with("opacity") || field.ends_with("strength") {
                let now = self.values().into_iter().find(|(k, _)| k == bad.token).and_then(|(_, v)| v.parse::<f32>().ok()).unwrap_or(1.0);
                if now >= 1.0 {
                    break;
                }
                let _ = self.set(&field, &(now + 0.05).min(1.0).to_string());
            } else if field == "slot_palette" {
                let moved = mix(bad.text, readable_on(bad.on), 0.16);
                self.slot_palette.iter_mut().filter(|c| **c == bad.text).for_each(|c| *c = moved);
            } else if contrast(readable_on(bad.on), bad.on) < bad.least && matches!(field.as_str(), "on_accent" | "on_cool") {
                // No label reads on it: the mark itself moves.
                let mark = if field == "on_accent" { &mut self.accent } else { &mut self.cool };
                *mark = mix(*mark, readable_on(bad.text), 0.06);
            } else {
                let _ = self.set(&field, &hex(mix(bad.text, readable_on(bad.on), 0.16)));
            }
        }
        self
    }

    /// A console's labels sit on its blocks in the plates' ink, whatever theme
    /// the shape or the colours came from: a block too near the ink moves away.
    fn clear_blocks(&mut self) {
        if self.island_form != Form::Elbow && self.dock_form != Form::Elbow {
            return;
        }
        let (ink, away) = (self.plate_ink, readable_on(self.plate_ink));
        for block in [&mut self.tone_a, &mut self.tone_b, &mut self.tone_c].into_iter().chain(&mut self.slot_palette) {
            for _ in 0..16 {
                if contrast(ink, *block) >= 4.5 {
                    break;
                }
                *block = mix(*block, away, 0.16);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, builtins, resolve};

    const SEEDS: [u32; 8] = [0x2F6FD8, 0xC23B22, 0x3E8E41, 0xE0B040, 0x7A3FB0, 0x101828, 0xF4E9D8, 0x808080];

    #[test]
    fn every_theme_in_any_colour_still_reads() {
        let mut bad = Vec::new();
        for pack in builtins() {
            for mode in &pack.modes {
                let base = resolve(&pack.id, &[], *mode).0;
                for seed in SEEDS {
                    for r in readability(&base.with_palette(seed)).iter().filter(|r| !r.passes()) {
                        bad.push(format!("{} {mode:?} {seed:06X}: {} {:.2} of {}", pack.id, r.what, r.ratio, r.least));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}\n{}", bad.len(), bad.join("\n"));
    }

    #[test]
    fn the_whole_theme_turns_and_its_tones_stay() {
        let base = resolve("graphite", &[], Mode::Dark).0;
        let blue = base.with_palette(0x2F6FD8);
        let hue = |c: u32| Hct::of(c).hue;
        let near = |a: f64, b: f64| ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs();
        assert!(near(hue(blue.signal), hue(0x2F6FD8)) < 12.0, "{:06X}", blue.signal);
        assert!(near(hue(blue.plate_lit), hue(0x2F6FD8)) < 25.0, "{:06X}", blue.plate_lit);
        for (a, b) in [(base.plate_lit, blue.plate_lit), (base.soft, blue.soft), (base.bezel_lit, blue.bezel_lit)] {
            assert!((Hct::of(a).tone - Hct::of(b).tone).abs() < 3.0, "{a:06X} {b:06X}");
        }
        assert_eq!((blue.good, blue.island_form, &blue.font_ui), (base.good, base.island_form, &base.font_ui));
    }

    #[test]
    fn a_grey_gives_no_colour() {
        let t = resolve("sortie", &[], Mode::Dark).0.with_palette(0x808080);
        assert!(Hct::of(t.plate_lit).chroma < GREY && Hct::of(t.signal).chroma < GREY, "{:06X} {:06X}", t.plate_lit, t.signal);
    }

    #[test]
    fn between_two_themes_colours_are_halfway_and_the_rest_has_arrived() {
        let (a, b) = (crate::by_id("graphite"), crate::by_id("washi"));
        assert_eq!(Theme::between(&a, &b, 1.0), b);
        let start = Theme::between(&a, &b, 0.0);
        assert_eq!((start.screen, start.signal, start.grain), (a.screen, a.signal, a.grain));
        assert_eq!((start.island_form, &start.font_ui, &start.id), (b.island_form, &b.font_ui, &b.id));
        let half = Theme::between(&a, &b, 0.5);
        assert_eq!(half.ink, mix(b.ink, a.ink, 0.5));
    }

    /// `cargo test --release -p nightsky-theme palette_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn palette_cost() {
        let base = crate::by_id("sortie");
        let mut ms: Vec<f64> = (0..200u32)
            .map(|i| {
                let at = std::time::Instant::now();
                std::hint::black_box(base.with_palette(0x2F6FD8 + i * 977));
                at.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        println!("with_palette: p50 {:.2} ms, p95 {:.2} ms", ms[100], ms[190]);
    }
}
