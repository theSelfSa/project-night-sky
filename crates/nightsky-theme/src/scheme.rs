//! The theme as a terminal's sixteen colours, for other apps. The names keep
//! their meaning (red is red, whatever the theme), leaned a little toward the
//! theme's own hue, and every one reads on the background.

use crate::catalog::Theme;
use crate::colour::{contrast, mix, readable_on};
use crate::hct::Hct;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub background: u32,
    pub foreground: u32,
    pub cursor: u32,
    pub selection: u32,
    /// Black, red, green, yellow, blue, purple, cyan, white, then each bright.
    pub colours: [u32; 16],
}

const HUES: [f64; 6] = [25.0, 145.0, 92.0, 262.0, 325.0, 205.0];
/// How far a hue leans toward the theme's, at most.
const LEAN: f64 = 12.0;

impl Theme {
    pub fn scheme(&self) -> Scheme {
        let (background, foreground) = (self.panel, self.ink);
        let dark = readable_on(background) == 0xFFFFFF;
        let reads = |mut c: u32| {
            for _ in 0..30 {
                if contrast(c, background) >= 4.5 {
                    break;
                }
                c = mix(c, readable_on(background), 0.1);
            }
            c
        };
        let own = Hct::of(self.signal);
        let named = |hue: f64, tone: f64| {
            let away = (own.hue - hue + 540.0).rem_euclid(360.0) - 180.0;
            let lean = if own.chroma < 12.0 { 0.0 } else { (away / 2.0).clamp(-LEAN, LEAN) };
            reads(Hct { hue: (hue + lean).rem_euclid(360.0), chroma: 52.0, tone }.rgb())
        };
        let mut colours = [0; 16];
        let (usual, bright) = if dark { (70.0, 82.0) } else { (42.0, 32.0) };
        for (i, hue) in HUES.into_iter().enumerate() {
            colours[i + 1] = named(hue, usual);
            colours[i + 9] = named(hue, bright);
        }
        let grey = reads(mix(foreground, background, 0.5));
        let toward = |by: f32| mix(foreground, background, by);
        (colours[0], colours[8], colours[7], colours[15]) = if dark { (toward(0.86), grey, toward(0.12), foreground) } else { (foreground, toward(0.25), grey, grey) };
        Scheme { background, foreground, cursor: reads(self.signal), selection: mix(self.signal, background, 0.7), colours }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, builtins, resolve};

    #[test]
    fn every_themes_terminal_reads() {
        for pack in builtins() {
            for mode in [Mode::Dark, Mode::Light] {
                let t = resolve(&pack.id, &[], mode).0;
                for t in [t.clone(), t.with_palette(0x3E8E41)] {
                    let s = t.scheme();
                    let dark = readable_on(s.background) == 0xFFFFFF;
                    assert!(contrast(s.foreground, s.background) >= 7.0 && contrast(s.cursor, s.background) >= 4.5);
                    assert!(contrast(s.foreground, s.selection) >= 3.0, "{} {mode:?}", pack.id);
                    for (i, c) in s.colours.iter().enumerate().filter(|(i, _)| !(dark && *i == 0)) {
                        assert!(contrast(*c, s.background) >= 4.5, "{} {mode:?}: colour {i} {c:06X} on {:06X}", pack.id, s.background);
                    }
                    // Red stays red and green green.
                    let hue = |i: usize| Hct::of(s.colours[i]).hue;
                    assert!(hue(1) < 45.0 || hue(1) > 350.0, "{}: {}", pack.id, hue(1));
                    assert!((115.0..175.0).contains(&hue(2)), "{}: {}", pack.id, hue(2));
                }
            }
        }
    }
}
