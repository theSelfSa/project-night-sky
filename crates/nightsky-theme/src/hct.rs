//! Hue, chroma and tone (HCT): hue and chroma as the CAM16 colour model sees
//! them, tone as CIE L*. Two colours of one tone have one luminance, so a
//! colour that moves with its tone kept reads exactly as well as before.
//! Worked out from the published CAM16 equations (Li and others, 2017), at
//! the viewing conditions Material's HCT uses, so the numbers agree with it.

/// One colour as hue (degrees), chroma and tone (0 to 100).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hct {
    pub hue: f64,
    pub chroma: f64,
    pub tone: f64,
}

/// CAM16's numbers for an sRGB screen in a grey room, worked out once.
struct Room {
    n: f64,
    aw: f64,
    nbb: f64,
    z: f64,
    fl: f64,
    d: [f64; 3],
}

const SURROUND: f64 = 0.69;
const WHITE: [f64; 3] = [95.047, 100.0, 108.883];

fn room() -> &'static Room {
    static ROOM: std::sync::OnceLock<Room> = std::sync::OnceLock::new();
    ROOM.get_or_init(|| {
        let grey = y_of(50.0);
        let la = 200.0 / std::f64::consts::PI * grey / 100.0;
        let w = cones(WHITE);
        let see = (1.0 - (1.0 / 3.6) * ((-la - 42.0) / 92.0).exp()).clamp(0.0, 1.0);
        let d = w.map(|c| see * (100.0 / c) + 1.0 - see);
        let k4 = (1.0 / (5.0 * la + 1.0)).powi(4);
        let fl = k4 * la + 0.1 * (1.0 - k4).powi(2) * (5.0 * la).cbrt();
        let n = grey / WHITE[1];
        let nbb = 0.725 / n.powf(0.2);
        let a = [0, 1, 2].map(|i| squash(fl * d[i] * w[i] / 100.0));
        Room { n, aw: (2.0 * a[0] + a[1] + 0.05 * a[2]) * nbb, nbb, z: 1.48 + n.sqrt(), fl, d }
    })
}

/// The eye's response flattening out.
fn squash(x: f64) -> f64 {
    let f = x.abs().powf(0.42);
    x.signum() * 400.0 * f / (f + 27.13)
}

fn cones([x, y, z]: [f64; 3]) -> [f64; 3] {
    [0.401288 * x + 0.650173 * y - 0.051461 * z, -0.250268 * x + 1.204414 * y + 0.045854 * z, -0.002079 * x + 0.048952 * y + 0.953127 * z]
}

/// Luminance (0 to 100) of a tone, and back.
fn y_of(tone: f64) -> f64 {
    if tone > 8.0 { 100.0 * ((tone + 16.0) / 116.0).powi(3) } else { 100.0 * tone / (24389.0 / 27.0) }
}

fn tone_of(y: f64) -> f64 {
    let y = y / 100.0;
    if y > 216.0 / 24389.0 { 116.0 * y.cbrt() - 16.0 } else { y * 24389.0 / 27.0 }
}

fn to_xyz(rgb: u32) -> [f64; 3] {
    let [r, g, b] = [16, 8, 0].map(|s| {
        let c = f64::from((rgb >> s) & 255) / 255.0;
        100.0 * if c <= 0.040449936 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    });
    [0.41233895 * r + 0.35762064 * g + 0.18051042 * b, 0.2126 * r + 0.7152 * g + 0.0722 * b, 0.01932141 * r + 0.11916382 * g + 0.95034478 * b]
}

/// Linear red, green and blue, 0 to 100 when a screen can show it.
fn linear([x, y, z]: [f64; 3]) -> [f64; 3] {
    [3.2413774792388685 * x - 1.5376652402851851 * y - 0.49885366846268053 * z, -0.9691452513005321 * x + 1.8758853451067872 * y + 0.04156585616912061 * z, 0.05562093689691305 * x - 0.20395524564742123 * y + 1.0571799111220335 * z]
}

fn packed(linear: [f64; 3]) -> u32 {
    linear.iter().fold(0, |out, c| {
        let c = (c / 100.0).clamp(0.0, 1.0);
        let c = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (out << 8) | (c * 255.0).round() as u32
    })
}

impl Hct {
    pub fn of(rgb: u32) -> Self {
        let r = room();
        let xyz = to_xyz(rgb);
        let c = cones(xyz);
        let [ra, ga, ba] = [0, 1, 2].map(|i| squash(r.fl * r.d[i] * c[i] / 100.0));
        let a = (11.0 * ra - 12.0 * ga + ba) / 11.0;
        let b = (ra + ga - 2.0 * ba) / 9.0;
        let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
        let j = 100.0 * ((2.0 * ra + ga + 0.05 * ba) * r.nbb / r.aw).max(0.0).powf(SURROUND * r.z);
        let t = p1(hue) * a.hypot(b) / ((20.0 * ra + 20.0 * ga + 21.0 * ba) / 20.0 + 0.305);
        Self { hue, chroma: t.powf(0.9) * chroma_scale() * (j / 100.0).sqrt(), tone: tone_of(xyz[1]) }
    }

    /// This colour on a screen. Tone always holds; a chroma no screen can
    /// show at that tone comes down until one can.
    pub fn rgb(self) -> u32 {
        let y = y_of(self.tone.clamp(0.0, 100.0));
        if self.tone <= 0.01 || self.tone >= 99.99 || self.chroma < 0.5 {
            return packed([y; 3]);
        }
        if let Some(rgb) = at(self.hue, self.chroma, y) {
            return packed(rgb);
        }
        let (mut low, mut high, mut best) = (0.0, self.chroma, [y; 3]);
        for _ in 0..9 {
            let mid = (low + high) / 2.0;
            match at(self.hue, mid, y) {
                Some(rgb) => (low, best) = (mid, rgb),
                None => high = mid,
            }
        }
        packed(best)
    }
}

/// How much each hue's chroma counts.
fn p1(hue: f64) -> f64 {
    let wrapped = if hue < 20.14 { hue + 360.0 } else { hue };
    50_000.0 / 13.0 * 0.25 * ((wrapped.to_radians() + 2.0).cos() + 3.8) * room().nbb
}

fn chroma_scale() -> f64 {
    (1.64 - 0.29f64.powf(room().n)).powf(0.73)
}

/// The colour of this hue and chroma whose luminance is `y`, when a screen can show it.
fn at(hue: f64, chroma: f64, y: f64) -> Option<[f64; 3]> {
    let r = room();
    let (p1, scale) = (p1(hue), chroma_scale());
    let (sin, cos) = hue.to_radians().sin_cos();
    let xyz = |j: f64| {
        let t = (chroma / (j / 100.0).sqrt() / scale).powf(1.0 / 0.9);
        let p2 = r.aw * (j / 100.0).powf(1.0 / SURROUND / r.z) / r.nbb;
        let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * cos + 108.0 * t * sin);
        let (a, b) = (gamma * cos, gamma * sin);
        let seen = [460.0 * p2 + 451.0 * a + 288.0 * b, 460.0 * p2 - 891.0 * a - 261.0 * b, 460.0 * p2 - 220.0 * a - 6300.0 * b];
        let c = [0, 1, 2].map(|i| {
            let v = seen[i] / 1403.0;
            v.signum() * 100.0 / r.fl * (27.13 * v.abs() / (400.0 - v.abs()).max(1e-6)).powf(1.0 / 0.42) / r.d[i]
        });
        [1.8620678 * c[0] - 1.0112547 * c[1] + 0.14918678 * c[2], 0.38752654 * c[0] + 0.62144744 * c[1] - 0.00897398 * c[2], -0.0158415 * c[0] - 0.03412294 * c[1] + 1.0499644 * c[2]]
    };
    // Luminance rises with CAM16's lightness: halve toward the one that fits.
    let (mut low, mut high) = (0.0, 100.0);
    for _ in 0..22 {
        let mid = (low + high) / 2.0;
        if xyz(mid)[1] < y { low = mid } else { high = mid }
    }
    let rgb = linear(xyz((low + high) / 2.0));
    rgb.iter().all(|c| (-0.06..=100.06).contains(c)).then_some(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_agrees_with_materials_numbers() {
        // Chroma and tone of the kept themes' colours, as material-colors 0.5.0
        // gave them (read from the library itself).
        for (rgb, c, t) in [(0xE8392E, 87.0, 52.0), (0xFF4A5C, 84.0, 59.0), (0x2CFF9A, 75.0, 89.0), (0x39C6FF, 54.0, 75.0), (0xFF7A1A, 69.0, 66.0), (0x8CFF3A, 89.0, 91.0), (0x1E4FB8, 59.0, 37.0), (0x5B4390, 45.0, 35.0), (0xE6E8EB, 5.0, 92.0)] {
            let h = Hct::of(rgb);
            assert!((h.chroma - c).abs() <= 1.0 && (h.tone - t).abs() <= 1.0, "{rgb:06X}: {h:?}");
        }
        assert!((Hct::of(0xFF0000).hue - 27.4).abs() < 0.2 && (Hct::of(0x0000FF).hue - 282.8).abs() < 0.2);
    }

    #[test]
    fn a_colour_comes_back_as_it_was() {
        for rgb in (0..0x100_0000u32).step_by(69_697) {
            let back = Hct::of(rgb).rgb();
            for s in [16, 8, 0] {
                let (a, b) = ((rgb >> s) & 255, (back >> s) & 255);
                assert!(a.abs_diff(b) <= 2, "{rgb:06X} came back {back:06X}");
            }
        }
    }

    #[test]
    fn one_tone_is_one_luminance_in_every_hue() {
        for tone in [6.0, 20.0, 50.0, 80.0, 95.0] {
            for hue in (0..360).step_by(30) {
                let got = Hct::of(Hct { hue: f64::from(hue), chroma: 60.0, tone }.rgb()).tone;
                assert!((got - tone).abs() < 0.7, "hue {hue} at {tone}: {got}");
            }
        }
    }
}
