//! A key colour from a picture (a cover, the wallpaper), and how a theme takes
//! it on: every surface that carries the accent moves with it, and stays readable.

use crate::catalog::Theme;
use crate::colour::{contrast, mix, readable_on};

/// The picture's most vivid colour family, from premultiplied BGRA pixels.
/// `None` when it has no real colour (a grey picture).
pub fn accent_of(pixels: &[u8], width: u32, height: u32) -> Option<u32> {
    const BINS: usize = 12;
    let mut weight = [0f32; BINS];
    let mut sum = [[0f32; 3]; BINS];
    let stride = (width.max(1) as usize) * 4;
    let rows = height.max(1) as usize;
    let step = ((width as usize * rows) / 4000).max(1);
    for (i, px) in pixels.chunks_exact(4).enumerate() {
        if i % step != 0 || i * 4 >= stride * rows {
            continue;
        }
        let (b, g, r) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        if chroma < 0.12 || max < 0.18 {
            continue;
        }
        let hue = if max == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        let bin = ((hue / 6.0) * BINS as f32) as usize % BINS;
        // Vivid pixels count for much more than muddy ones.
        let w = chroma * chroma;
        weight[bin] += w;
        sum[bin][0] += r * w;
        sum[bin][1] += g * w;
        sum[bin][2] += b * w;
    }
    let (best, w) = weight.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    if *w < 0.5 {
        return None;
    }
    let [r, g, b] = sum[best].map(|c| ((c / w).clamp(0.0, 1.0) * 255.0).round() as u32);
    Some((r << 16) | (g << 8) | b)
}

impl Theme {
    /// This theme with `colour` as its key colour: the chosen plate, the signal
    /// and the markings. Moved only as far as it takes to read on the theme.
    pub fn with_accent(&self, colour: u32) -> Self {
        let mut t = self.clone();
        let toward = readable_on(t.screen);
        let mut signal = colour;
        for _ in 0..24 {
            if contrast(signal, t.screen) >= 4.5 && contrast(signal, t.bezel_lit) >= 3.0 && contrast(signal, t.bezel_shade) >= 3.0 {
                break;
            }
            signal = mix(signal, toward, 0.12);
        }
        let mut hot = colour;
        for _ in 0..24 {
            let shade = mix(hot, 0x000000, 0.3);
            let mid = crate::colour::over(hot, t.plate_lit_mix, shade);
            let ink = readable_on(mid);
            if contrast(ink, shade) >= 4.5 && contrast(ink, mid) >= 4.5 {
                break;
            }
            // Further from the middle tones, whichever way is nearer.
            hot = mix(hot, if crate::colour::luminance(hot) > 0.18 { 0xFFFFFF } else { 0x000000 }, 0.1);
        }
        t.hot_lit = hot;
        t.hot_shade = mix(hot, 0x000000, 0.3);
        t.hot_ink = readable_on(crate::colour::over(t.hot_lit, t.plate_lit_mix, t.hot_shade));
        t.hot_line = mix(t.hot_ink, hot, 0.3);
        t.signal = signal;
        t.accent = signal;
        t.on_accent = readable_on(signal);
        t.worded()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{builtins, by_id, readability};

    fn picture(colours: &[(u8, u8, u8, usize)]) -> (Vec<u8>, u32, u32) {
        let mut px = Vec::new();
        for &(r, g, b, n) in colours {
            for _ in 0..n {
                px.extend_from_slice(&[b, g, r, 255]);
            }
        }
        let n = (px.len() / 4) as u32;
        (px, n, 1)
    }

    #[test]
    fn it_finds_the_vivid_colour_not_the_common_grey() {
        let (px, w, h) = picture(&[(40, 40, 40, 9000), (220, 30, 60, 1000)]);
        let c = accent_of(&px, w, h).unwrap();
        assert!((c >> 16) & 255 > 150 && (c >> 8) & 255 < 90, "{c:06X}");
    }

    #[test]
    fn a_grey_picture_has_no_accent() {
        let (px, w, h) = picture(&[(120, 120, 120, 5000), (30, 30, 30, 5000)]);
        assert_eq!(accent_of(&px, w, h), None);
    }

    #[test]
    fn any_colour_stays_readable_on_any_theme() {
        let mut failures = Vec::new();
        for pack in builtins() {
            let base = by_id(&pack.id);
            for colour in [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0x202020, 0xF0F0F0, 0x884400] {
                for r in readability(&base.with_accent(colour)) {
                    let accent_part = r.what.contains("Chosen") || r.what.contains("Signal") || r.what.contains("Markings") || r.what.contains("on markings");
                    if accent_part && r.ratio < r.least.min(4.5) {
                        failures.push(format!("{} with {colour:06X}: {} is {:.1}", pack.name, r.what, r.ratio));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }
}
