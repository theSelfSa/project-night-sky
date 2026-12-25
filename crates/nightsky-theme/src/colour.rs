//! Colours as `0xRRGGBB`: reading them, mixing them and measuring contrast.

/// `#rrggbb` (or `#rgb`) as `0xRRGGBB`.
pub fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.is_ascii() {
        return None;
    }
    match digits.len() {
        6 => u32::from_str_radix(digits, 16).ok(),
        3 => {
            let n = u32::from_str_radix(digits, 16).ok()?;
            let (r, g, b) = ((n >> 8) & 15, (n >> 4) & 15, n & 15);
            Some((r * 17) << 16 | (g * 17) << 8 | (b * 17))
        }
        _ => None,
    }
}

pub fn hex(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0xFF_FFFF)
}

fn channels(rgb: u32) -> [f32; 3] {
    [(rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255].map(|c| c as f32 / 255.0)
}

/// Relative luminance, 0 to 1 (WCAG).
pub fn luminance(rgb: u32) -> f32 {
    let [r, g, b] = channels(rgb).map(|c| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Contrast ratio, 1 to 21 (WCAG).
pub fn contrast(a: u32, b: u32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `top` at `alpha` over `under`.
pub fn over(top: u32, alpha: f32, under: u32) -> u32 {
    let (t, u) = (channels(top), channels(under));
    let m = |i: usize| ((t[i] * alpha + u[i] * (1.0 - alpha)) * 255.0).round() as u32;
    (m(0) << 16) | (m(1) << 8) | m(2)
}

/// `a` moved `by` (0 to 1) towards `b`.
pub fn mix(a: u32, b: u32, by: f32) -> u32 {
    over(b, by, a)
}

/// Black or white, whichever reads on `background`.
pub fn readable_on(background: u32) -> u32 {
    if contrast(0xFFFFFF, background) >= contrast(0x000000, background) { 0xFFFFFF } else { 0x000000 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_colours() {
        assert_eq!(parse_hex("#FF8000"), Some(0xFF8000));
        assert_eq!(parse_hex("#f80"), Some(0xFF8800));
        assert_eq!(parse_hex("red"), None);
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(hex(0x0A0B0C), "#0A0B0C");
    }

    #[test]
    fn measures_contrast() {
        assert!((contrast(0xFFFFFF, 0x000000) - 21.0).abs() < 0.01);
        assert_eq!(over(0xFFFFFF, 0.5, 0x000000), 0x808080);
        assert_eq!(readable_on(0x101010), 0xFFFFFF);
        assert_eq!(readable_on(0xF0F0F0), 0x000000);
    }
}
