//! Light or dark by a picture, and any theme in either: one that comes only
//! dark is turned light with every colour's hue kept and its tone turned
//! over, and the other way round.

use crate::catalog::Theme;
use crate::colour::{luminance, readable_on};
use crate::hct::Hct;
use crate::pack::Mode;

/// Not turned over: they mean the same in the light, sit on colours of their
/// own, or are chosen by what's behind them.
const KEPT: &[&str] = &["impact", "outline", "dock_border", "start_shadow", "hot_shade", "hot_lit", "hot_ink", "hot_line", "dock_indicator_front", "widget_ink", "widget_ink_dark"];

/// Whether a picture asks for a light or a dark look, from premultiplied
/// BGRA pixels: what most of it is, or else its average. The rule and its
/// numbers are skwd-deck's (MIT, see THIRD-PARTY-NOTICES.md).
pub fn mode_of(pixels: &[u8]) -> Option<Mode> {
    let step = (pixels.len() / 4 / 16_000).max(1);
    let (mut n, mut sum, mut dim, mut bright) = (0u32, 0u64, 0u32, 0u32);
    for px in pixels.chunks_exact(4).step_by(step) {
        let (max, min) = (px[0].max(px[1]).max(px[2]), px[0].min(px[1]).min(px[2]));
        // Lightness as HSL has it, doubled.
        let light = u32::from(max) + u32::from(min);
        n += 1;
        sum += u64::from(light);
        dim += u32::from(light < 204);
        bright += u32::from(light > 306);
    }
    if n == 0 {
        return None;
    }
    let part = |k: u32| k as f32 / n as f32;
    let dark = part(dim) > 0.52 || (part(bright) <= 0.52 && (sum as f32 / n as f32) < 255.0);
    Some(if dark { Mode::Dark } else { Mode::Light })
}

/// This colourful, and it's a mark rather than a surface or text: it goes to
/// a tone where it still shows its colour and a label reads on it.
const MARK: f64 = 36.0;

/// A tone on the other side: dark surfaces become paper, close together as
/// they were, and light text becomes ink.
fn over_tone(t: f64, to: Mode) -> f64 {
    match to {
        Mode::Light if t <= 40.0 => 97.0 - 0.45 * t,
        Mode::Light if t < 60.0 => 79.0 - 1.95 * (t - 40.0),
        Mode::Light => 40.0 - 0.8 * (t - 60.0),
        Mode::Dark if t >= 60.0 => 4.0 + 0.5 * (100.0 - t),
        Mode::Dark if t > 40.0 => 24.0 + 2.0 * (60.0 - t),
        Mode::Dark => 64.0 + 0.8 * (40.0 - t),
    }
}

impl Theme {
    /// Whether it's a light or a dark one, by its panels.
    pub fn mode(&self) -> Mode {
        if luminance(self.panel) > 0.18 { Mode::Light } else { Mode::Dark }
    }

    /// This theme light or dark as asked, even when it comes only the other way.
    pub fn turned(&self, to: Mode) -> Self {
        if self.mode() == to {
            return self.clone();
        }
        let mut t = self.clone();
        t.each_colour(|field, c| {
            if !KEPT.contains(&field) {
                let h = Hct::of(*c);
                let tone = match to {
                    Mode::Light if h.chroma >= MARK && h.tone >= 60.0 => 36.0,
                    Mode::Dark if h.chroma >= MARK && h.tone <= 50.0 => 78.0,
                    _ => over_tone(h.tone, to),
                };
                *c = Hct { tone, ..h }.rgb();
            }
        });
        (t.on_accent, t.on_cool) = (readable_on(t.accent), readable_on(t.cool));
        t.settled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{builtins, readability, resolve};

    fn greys(of: &[(u8, usize)]) -> Vec<u8> {
        of.iter().flat_map(|&(v, n)| std::iter::repeat_n([v, v, v, 255], n)).flatten().collect()
    }

    #[test]
    fn a_picture_is_what_most_of_it_is() {
        assert_eq!(mode_of(&greys(&[(20, 60), (255, 40)])), Some(Mode::Dark), "mostly night, with bright lights");
        assert_eq!(mode_of(&greys(&[(0, 40), (230, 60)])), Some(Mode::Light), "mostly sky");
        assert_eq!(mode_of(&greys(&[(120, 100)])), Some(Mode::Dark), "between: by its average");
        assert_eq!(mode_of(&greys(&[(135, 100)])), Some(Mode::Light));
        assert_eq!(mode_of(&[]), None);
    }

    #[test]
    fn every_theme_goes_both_ways_in_any_colour_and_still_reads() {
        let mut bad = Vec::new();
        for pack in builtins() {
            for from in &pack.modes {
                let base = resolve(&pack.id, &[], *from).0;
                assert_eq!(base.mode(), *from, "{}: its own stays as it was drawn", pack.id);
                for to in [Mode::Dark, Mode::Light] {
                    let turned = base.turned(to);
                    assert_eq!(turned.mode(), to, "{} {to:?}", pack.id);
                    for (seed, t) in [None, Some(0x2F6FD8), Some(0xC23B22), Some(0x3E8E41), Some(0xE0B040), Some(0xF0B8D0), Some(0x101828), Some(0x808080)].map(|s| (s, s.map_or(turned.clone(), |s| turned.with_palette(s)))) {
                        assert_eq!(t.mode(), to, "{} {to:?} {seed:X?}", pack.id);
                        bad.extend(readability(&t).iter().filter(|r| !r.passes()).map(|r| format!("{} {to:?} {seed:X?}: {} {:.2} of {}", pack.id, r.what, r.ratio, r.least)));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}\n{}", bad.len(), bad[..bad.len().min(40)].join("\n"));
    }

    #[test]
    fn turned_surfaces_keep_their_order_and_hue() {
        let dark = crate::by_id("sortie");
        let light = dark.turned(Mode::Light);
        let tone = |c: u32| Hct::of(c).tone;
        assert!(tone(light.screen) > tone(light.bezel_lit) && tone(light.bezel_lit) > tone(light.plate_lit), "what was raised still stands apart");
        assert!(tone(light.ink) < 25.0 && tone(light.panel) > 90.0);
        let turn = (Hct::of(dark.plate_lit).hue - Hct::of(light.plate_lit).hue).abs();
        assert!(turn < 12.0, "violet stays violet: {turn}");
        assert_eq!((light.widget_ink, light.impact, light.island_form), (dark.widget_ink, dark.impact, dark.island_form));
        assert_eq!(dark.turned(Mode::Dark), dark);
    }
}
