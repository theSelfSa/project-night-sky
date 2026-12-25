//! Colours as numbers: luminance and contrast as WCAG has them, and hue,
//! saturation and lightness.

use crate::clamp;

/// Red, green and blue, 0 to 255.
pub type Rgb = [f32; 3];

/// Relative luminance, 0 to 1.
pub fn lum(c: Rgb) -> f32 {
    let lin = |v: f32| {
        let v = v / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// Contrast of two luminances, 1 to 21.
pub fn ratio(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    ratio(lum(a), lum(b))
}

/// `a` toward `b` by `k`.
pub fn blend(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k)
}

/// Hue in degrees, saturation and lightness 0 to 1.
pub fn hsl(c: Rgb) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|v| v / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((hi + lo) / 2.0, hi - lo);
    if d <= 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if hi == r {
        ((g - b) / d + 6.0) % 6.0
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

pub fn rgb(h: f32, s: f32, l: f32) -> Rgb {
    let f = |n: f32| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        (255.0 * (l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0))).round()
    };
    [f(0.0), f(8.0), f(4.0)]
}

pub fn hex(c: Rgb) -> String {
    let [r, g, b] = c.map(|v| clamp(v.round(), 0.0, 255.0) as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// `#rgb` or `#rrggbb`.
pub fn unhex(s: &str) -> Option<Rgb> {
    let s = s.strip_prefix('#')?;
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let at = |i: usize, n: usize| u8::from_str_radix(&s[i..i + n], 16).ok().map(f32::from);
    match s.len() {
        6 => Some([at(0, 2)?, at(2, 2)?, at(4, 2)?]),
        3 => Some([at(0, 1)? * 17.0, at(1, 1)? * 17.0, at(2, 1)? * 17.0]),
        _ => None,
    }
}

/// As the painter takes it: 0xRRGGBB.
pub fn packed(c: Rgb) -> u32 {
    let [r, g, b] = c.map(|v| clamp(v.round(), 0.0, 255.0) as u32);
    r << 16 | g << 8 | b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_on_white_is_twenty_one_to_one() {
        assert!((contrast([0.0; 3], [255.0; 3]) - 21.0).abs() < 1e-3);
    }

    #[test]
    fn hue_there_and_back() {
        for c in [[230.0, 80.0, 60.0], [20.0, 200.0, 190.0], [90.0, 70.0, 210.0], [128.0, 128.0, 128.0]] {
            let (h, s, l) = hsl(c);
            let b = rgb(h, s, l);
            assert!((0..3).all(|i| (b[i] - c[i]).abs() <= 1.5), "{c:?} came back {b:?}");
        }
    }

    #[test]
    fn colour_codes() {
        assert_eq!(unhex("#0f8"), Some([0.0, 255.0, 136.0]));
        assert_eq!(unhex("#12ab9F").map(hex).as_deref(), Some("#12ab9f"));
        for bad in ["12ab9f", "#12", "#12ab9", "#zzzzzz", "", "#é1"] {
            assert_eq!(unhex(bad), None, "{bad}");
        }
        assert_eq!(packed([255.0, 128.0, 1.0]), 0xFF8001);
    }
}
