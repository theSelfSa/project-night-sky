//! Glass: how much of what's behind a surface shows through it, and what that
//! takes for words to read on it whatever is behind. All of it is worked out
//! here once, for every part: what comes out is a theme whose tints, curve
//! and small words are ready to draw with.

use crate::catalog::{Material, Theme};
use crate::colour::{contrast, luminance, over, readable_on};
use crate::derive::reading;
use crate::palette::MARKS;

/// How much shows through frosted glass, and through clear.
pub const FROSTED: f32 = 0.55;
pub const CLEAR: f32 = 0.88;
/// Past this there's no glass left to see.
const MOST: f32 = 0.95;

/// What glass does to the blurred picture behind it: richer colours, and only
/// the brightest held back (where words are light) or the darkest (where
/// they're dark), in the theme's own colour. Each channel comes out as
/// `amount` × itself to the `bend` + `floor`, the colours first moved away
/// from grey by `colour`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub colour: f32,
    pub amount: [f32; 3],
    pub bend: f32,
    pub floor: [f32; 3],
}

impl Pane {
    /// `behind` as it comes through.
    pub fn through(&self, behind: u32) -> u32 {
        let c = parts(behind);
        let grey = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let v = [0, 1, 2].map(|i| {
            let v = (grey + (c[i] - grey) * self.colour).clamp(0.0, 1.0);
            (self.amount[i] * v.powf(self.bend) + self.floor[i]).clamp(0.0, 1.0)
        });
        v.iter().fold(0, |all, v| all << 8 | (v * 255.0).round() as u32)
    }

    fn of(t: &Theme) -> Self {
        // The theme's own colour: what its plates are where light falls.
        let body = parts(over(t.plate_lit, t.plate_lit_mix, t.plate_shade));
        let most = body.iter().fold(0.02f32, |m, v| m.max(*v));
        let tint = |k: f32| body.map(|v| 1.0 - k * (1.0 - v / most));
        if luminance(t.screen) > 0.4 {
            let tint = tint(0.35);
            return Self { colour: 2.3, amount: tint.map(|v| v * 0.42), bend: 0.8, floor: tint.map(|v| v * 0.58) };
        }
        let tint = tint(0.6);
        // A strong colour is darker than white is: half of that is given back.
        let light: f32 = [0.2126, 0.7152, 0.0722].iter().zip(tint).map(|(w, v)| w * v.powf(2.2)).sum();
        Self { colour: 1.6, amount: tint.map(|v| v * 0.48 * light.max(0.05).powf(-0.23)), bend: 0.7, floor: [0.0; 3] }
    }
}

/// `c` made lighter (or darker) until it reads at `least` on all of `on`,
/// its hue kept and as much of its strength as a screen can show: mixed
/// towards white, a red goes pink.
fn vivid(c: u32, lighter: bool, on: &[u32], least: f32) -> u32 {
    let (l, a, b) = lab(c);
    (0..=40)
        .map(|k| {
            let l = if lighter { l + (1.0 - l) * k as f32 / 40.0 } else { l * (1.0 - k as f32 / 40.0) };
            // Its strength gives way only where no screen has that colour.
            (0..=20).rev().find_map(|s| rgb(l, a * s as f32 / 20.0, b * s as f32 / 20.0)).unwrap_or(if lighter { 0xFFFFFF } else { 0 })
        })
        .enumerate()
        .map(|(k, seen)| if k == 0 { c } else { seen })
        .find(|c| on.iter().all(|s| contrast(*c, *s) >= least))
        .unwrap_or(if lighter { 0xFFFFFF } else { 0 })
}

/// A colour in OKLab, where equal steps look equal.
fn lab(c: u32) -> (f32, f32, f32) {
    let [r, g, b] = parts(c).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let l = (0.412_221_5 * r + 0.536_332_5 * g + 0.051_446 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_397 * b).cbrt();
    let s = (0.088_302_5 * r + 0.281_718_8 * g + 0.629_978_7 * b).cbrt();
    (0.210_454_3 * l + 0.793_617_8 * m - 0.004_072 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904 * l + 0.782_771_8 * m - 0.808_675_8 * s)
}

/// That colour again, if a screen has it.
fn rgb(l: f32, a: f32, b: f32) -> Option<u32> {
    let (x, y, z) = ((l + 0.396_337_8 * a + 0.215_803_8 * b).powi(3), (l - 0.105_561_3 * a - 0.063_854_2 * b).powi(3), (l - 0.089_484_2 * a - 1.291_485_5 * b).powi(3));
    let all = [4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_9 * z, -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z, -0.004_196_1 * x - 0.703_418_6 * y + 1.707_614_7 * z];
    if all.iter().any(|v| !(-0.002..=1.002).contains(v)) {
        return None;
    }
    let v = all.map(|v| v.clamp(0.0, 1.0)).map(|v| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 });
    Some(v.iter().fold(0, |all, v| all << 8 | (v * 255.0).round() as u32))
}

fn parts(rgb: u32) -> [f32; 3] {
    [16, 8, 0].map(|by| (rgb >> by & 255) as f32 / 255.0)
}

fn shows(m: Material) -> bool {
    matches!(m, Material::Glass | Material::Frost)
}

/// What words sit on: over a white page and over a black one.
struct Under {
    plates: Vec<u32>,
    screens: Vec<u32>,
    panels: Vec<u32>,
    discs: Vec<u32>,
    hot: Vec<u32>,
}

impl Theme {
    /// Whether a surface of `material` shows what's behind it.
    pub fn sees_through(&self, material: Material) -> bool {
        self.glass.is_some() && shows(material)
    }

    /// How solid a face is that words sit on right over the blur, with no
    /// plate under it: as solid as a plate and a screen together.
    pub fn face(&self) -> f32 {
        if self.glass.is_some() { 1.0 - (1.0 - self.plate_opacity) * (1.0 - self.screen_opacity) } else { 1.0 }
    }

    /// The signal for what's printed on paper: glass is no reason to change it.
    pub fn stamp(&self) -> u32 {
        self.own_signal.unwrap_or(self.signal)
    }

    /// How strong the light on plates is: on glass, a hint of it.
    pub fn plate_light(&self) -> f32 {
        let part = 1.0 - self.see_through.sqrt();
        self.plate_lit_mix * if self.glass.is_some() { part * (0.8 + 0.2 * part) } else { 1.0 }
    }

    /// How much shows through where nothing else was asked for.
    pub fn own_glass(&self) -> f32 {
        let any = [self.material, self.wheel_material, self.island_material, self.panel_material, self.dock_material].into_iter().any(shows);
        if any { self.see_through.clamp(0.0, MOST) } else { 0.0 }
    }

    /// The theme with `see` of what's behind it showing through (0: solid), or
    /// as much as it asks for itself.
    pub fn glazed(mut self, see: Option<f32>) -> Self {
        let asked = see.is_some();
        let see = see.map_or_else(|| self.own_glass(), |s| s.clamp(0.0, MOST));
        self.see_through = see;
        self.glass = None;
        if see < 0.01 {
            return self;
        }
        if asked {
            for m in [&mut self.material, &mut self.wheel_material, &mut self.island_material, &mut self.panel_material, &mut self.dock_material] {
                *m = Material::Frost;
            }
        }
        self.glass = Some(Pane::of(&self));
        let part = 1.0 - see.sqrt();
        (self.plate_opacity, self.screen_opacity) = (part, part);
        (self.frost_strength, self.panel_opacity, self.island_strength, self.dock_strength) = (1.0 - see, 1.0 - see, 1.0 - see, 1.0 - see);
        self.island_sheen = self.island_sheen.max(0.2);
        // Only as solid as it takes for its words to read.
        for _ in 0..25 {
            let u = self.under();
            let reads = |ink: u32, on: &[u32]| on.iter().all(|s| contrast(ink, *s) >= 4.5);
            let more = [reads(self.plate_ink, &u.plates), reads(self.ink, &u.screens), reads(self.ink, &u.panels), reads(self.ink, &u.discs), reads(self.hot_ink, &u.hot)];
            if more == [true; 5] {
                break;
            }
            for (fine, v) in more.into_iter().zip([&mut self.plate_opacity, &mut self.screen_opacity, &mut self.panel_opacity, &mut self.frost_strength, &mut self.hot_opacity]) {
                if !fine {
                    *v = (*v + 0.04).min(1.0);
                }
            }
        }
        self.worded()
    }

    /// Nothing behind it can be blurred here after all: all of it solid.
    pub fn opaque(mut self) -> Self {
        self = self.glazed(Some(0.0));
        (self.plate_opacity, self.screen_opacity, self.panel_opacity, self.frost_strength, self.hot_opacity) = (1.0, 1.0, 1.0, 1.0, 1.0);
        self
    }

    /// Small words and marks made strong enough for what they sit on.
    pub(crate) fn worded(mut self) -> Self {
        if self.glass.is_none() {
            return self;
        }
        let u = self.under();
        let to = readable_on(self.screen);
        let on: Vec<u32> = u.screens.iter().chain(&u.panels).copied().collect();
        self.dim = reading(self.dim, to, &on, 3.0);
        self.soft = reading(self.soft, to, &on, 3.7);
        // What goes with the signal or the accent goes on doing so. The signal
        // is in large marks: it stays the colour it is before anything else.
        let light = to == 0xFFFFFF;
        let own = self.own_signal.filter(|own| vivid(*own, light, &on, 2.2) == self.signal).unwrap_or(self.signal);
        self.own_signal = Some(own);
        let marks = [(self.signal, 2.2), (self.accent, 3.0), (self.cool, 3.0), (self.good, 3.0)].map(|(c, least)| (c, vivid(c, light, &on, least)));
        self.each_colour(|field, c| {
            if let Some((_, now)) = marks.iter().find(|(was, _)| was == c && (matches!(field, "signal" | "accent" | "cool" | "good") || MARKS.contains(&field))) {
                *c = *now;
            }
        });
        self
    }

    fn under(&self) -> Under {
        let mut u = Under { plates: vec![], screens: vec![], panels: vec![], discs: vec![], hot: vec![] };
        for behind in [0xFFFFFF, 0x000000] {
            let glass = self.glass.map_or(behind, |p| p.through(behind));
            let seen = |m: Material, tint: u32, strength: f32| match m {
                Material::Amoled => 0,
                m if self.sees_through(m) => over(tint, strength, glass),
                _ => tint,
            };
            let disc = seen(self.wheel_material, self.frost, self.frost_strength);
            // The island's and the dock's plates lie on the blur, the wheel's on its disc.
            for (m, under) in [(self.island_material, glass), (self.wheel_material, disc)] {
                let solid = |v: f32| if self.sees_through(m) { v } else { 1.0 };
                let plate = over(self.plate_shade, solid(self.plate_opacity), under);
                let lit = over(self.plate_lit, self.plate_light(), plate);
                u.plates.extend([plate, lit]);
                u.screens.extend([plate, lit].map(|p| over(self.screen, solid(self.screen_opacity), p)));
                let hot = over(self.hot_shade, self.hot_opacity, plate);
                u.hot.extend([hot, over(self.hot_lit, self.plate_lit_mix, hot)]);
            }
            u.panels.push(seen(self.panel_material, self.panel, self.panel_opacity));
            u.discs.push(disc);
        }
        u
    }

    /// `(what, token, text, on)` for the words on glass, over a white page and
    /// over a black one.
    pub(crate) fn words_on_glass(&self) -> Vec<(&'static str, &'static str, u32, u32, f32)> {
        let u = self.under();
        let mut out = Vec::new();
        for (what, token, text, on, least) in [
            ("Plate text over any page", "plate-ink", self.plate_ink, &u.plates, 4.5),
            ("Names over any page", "ink", self.ink, &u.screens, 4.5),
            ("Panel text over any page", "ink", self.ink, &u.panels, 4.5),
            ("Wheel text over any page", "ink", self.ink, &u.discs, 4.5),
            ("Hints over any page", "soft", self.soft, &u.screens, 3.0),
            ("Quiet text over any page", "dim", self.dim, &u.screens, 3.0),
            ("Quiet text on panels over any page", "dim", self.dim, &u.panels, 3.0),
        ] {
            // The one it's hardest to read on speaks for the rest.
            let worst = on.iter().copied().min_by(|a, b| contrast(text, *a).total_cmp(&contrast(text, *b)));
            out.extend(worst.map(|on| (what, token, text, on, least)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, builtins, resolve};

    fn raw(id: &str, mode: Mode) -> Theme {
        resolve(id, &[], mode).0
    }

    #[test]
    fn a_red_stays_red_as_it_gets_lighter() {
        let hue = |c: u32| { let (_, a, b) = lab(c); b.atan2(a).to_degrees() };
        for c in [0xE5484D, 0xFF3B5C, 0x3DA9FC, 0xF2C14E] {
            assert_eq!(rgb(lab(c).0, lab(c).1, lab(c).2).map(|v| (0..3).all(|k| ((v >> (8 * k) & 255) as i32 - (c >> (8 * k) & 255) as i32).abs() <= 1)), Some(true), "{c:06X} there and back");
            let on = [0x5A5A5A];
            let v = vivid(c, true, &on, 3.0);
            assert!(contrast(v, on[0]) >= 3.0 && (hue(v) - hue(c)).abs() < 3.0, "{c:06X} became {v:06X}");
        }
        for (id, mode) in [("washi", Mode::Dark), ("mobile-suit", Mode::Dark), ("neo-tokyo", Mode::Dark)] {
            let t = raw(id, mode);
            let g = t.clone().glazed(Some(CLEAR));
            println!("{id}: signal {:06X} is {:06X} on clear, {:06X} on frosted; accent {:06X} {:06X}", t.signal, g.signal, t.clone().glazed(Some(FROSTED)).signal, t.accent, g.accent);
            assert_eq!(g.stamp(), t.signal, "{id}'s ink");
            let (_, a, b) = lab(g.signal);
            assert!((hue(g.signal) - hue(t.signal)).abs() < 4.0 && a.hypot(b) > 0.11, "{id}: {:06X} became {:06X}", t.signal, g.signal);
        }
    }

    #[test]
    fn every_theme_reads_on_glass_at_every_step() {
        let mut bad = Vec::new();
        for pack in builtins() {
            for mode in &pack.modes {
                for see in [None, Some(0.0), Some(0.1), Some(0.3), Some(FROSTED), Some(0.7), Some(CLEAR), Some(1.0)] {
                    let t = raw(&pack.id, *mode).glazed(see);
                    bad.extend(t.words_on_glass().into_iter().filter(|w| contrast(w.2, w.3) < w.4).map(|w| format!("{} {mode:?} {see:?}: {} {:06X} on {:06X} {:.2} of {}", pack.id, w.0, w.2, w.3, contrast(w.2, w.3), w.4)));
                }
            }
        }
        assert!(bad.is_empty(), "{}\n{}", bad.len(), bad.join("\n"));
    }

    #[test]
    fn frosted_lets_much_of_it_through_and_clear_lets_more() {
        for pack in builtins().iter().filter(|p| p.id != "bridge") {
            for mode in &pack.modes {
                let through = |see| {
                    let t = raw(&pack.id, *mode).glazed(see);
                    1.0 - t.face()
                };
                let (own, frosted, clear) = (through(None), through(Some(FROSTED)), through(Some(CLEAR)));
                assert_eq!(own, frosted, "{}", pack.id);
                assert!(frosted > 0.3 && clear > frosted + 0.1, "{} {mode:?}: {frosted:.2} {clear:.2}", pack.id);
            }
        }
    }

    #[test]
    fn solid_is_the_theme_as_it_is_and_bridge_is_solid_until_asked() {
        for id in ["graphite", "washi", "bridge"] {
            let (was, t) = (raw(id, Mode::Dark), raw(id, Mode::Dark).glazed(Some(0.0)));
            assert_eq!((t.glass, t.plate_opacity, t.plate_light(), t.soft, t.screen, t.island_sheen), (None, was.plate_opacity, was.plate_lit_mix, was.soft, was.screen, was.island_sheen), "{id}");
            assert_eq!(t.face(), 1.0);
        }
        assert!(raw("bridge", Mode::Dark).glazed(None).glass.is_none());
        assert!(raw("bridge", Mode::Dark).glazed(Some(FROSTED)).sees_through(Material::Frost));
    }

    #[test]
    fn glass_keeps_the_themes_colour() {
        let red = raw("mobile-suit", Mode::Dark).glazed(None).glass.unwrap();
        let c = parts(red.through(0x808080));
        assert!(c[0] > c[1] * 1.4 && c[0] > c[2] * 1.4, "{c:?}");
        let grey = parts(raw("graphite", Mode::Dark).glazed(None).glass.unwrap().through(0x808080));
        assert!((grey[0] - grey[2]).abs() < 0.06, "{grey:?}");
    }

    #[test]
    fn the_curve_is_what_the_screen_showed() {
        // As a test on the real screen read it back: white, grey and orange.
        let p = Pane { colour: 1.6, amount: [0.48; 3], bend: 0.7, floor: [0.0; 3] };
        assert_eq!([0xFFFFFF, 0x000000, 0x808080].map(|c| p.through(c)), [0x7A7A7A, 0, 0x4C4C4C]);
    }
}
