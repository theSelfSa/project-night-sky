//! A widget's colours from the wallpaper under it: text that can be read on
//! the lightest and the darkest of it, a highlight from the picture's own
//! colours, and only as much shade as the text needs.

use crate::colour::{Rgb, blend, contrast, hsl, lum, ratio, rgb};
use crate::options::{Back, Border, Look, Pick};
use crate::picture::{Picture, Swatch};
use crate::{Rect, clamp};

/// What automatic text must reach against the worst of what it's on.
pub const ENOUGH: f32 = 3.0;
/// Over a wallpaper that moves only a still was read, so ask for more.
pub const ENOUGH_LIVE: f32 = 4.5;
/// The shade behind text is drawn this much thinner at its edge than in the
/// middle; what is reckoned with is the middle's.
const SHADE: f32 = 0.85;

/// The wallpaper under a spot: near its darkest and lightest, its darkest and
/// lightest, and its mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub lo: Rgb,
    pub hi: Rgb,
    ends: (Rgb, Rgb),
    mean: Rgb,
}

impl Under {
    pub fn of(p: &Picture, r: &Rect, size: (f32, f32)) -> Self {
        let mut ids: Vec<usize> = Picture::cells(r, size).collect();
        let n = ids.len();
        let mut sum = [0.0f32; 3];
        for i in &ids {
            for (s, c) in sum.iter_mut().zip(p.colour[*i]) {
                *s += c;
            }
        }
        let by = |a: &usize, b: &usize| p.light[*a].total_cmp(&p.light[*b]);
        let (a, b) = ((n as f32 * 0.06) as usize, ((n as f32 * 0.94) as usize).min(n - 1));
        let lo = *ids.select_nth_unstable_by(a, by).1;
        let hi = *ids.select_nth_unstable_by(b, by).1;
        let first = ids.iter().copied().min_by(by).unwrap_or(0);
        let last = ids.iter().copied().max_by(by).unwrap_or(0);
        Self { lo: p.colour[lo], hi: p.colour[hi], ends: (p.colour[first], p.colour[last]), mean: sum.map(|v| v / n as f32) }
    }
}

/// Light or dark text for one spot, before anyone's own choices.
#[derive(Clone, Copy, Debug)]
struct Match {
    ink: Rgb,
    shade: Rgb,
    hot: Rgb,
    /// How much shade it would take to read well.
    need: f32,
    /// Its contrast against the worst of the bare wallpaper.
    c: f32,
}

fn matched(p: &Picture, u: &Under, big: bool, light: bool, accent: Option<Swatch>) -> Match {
    let (h, s, _) = hsl(u.mean);
    let ink = if light { rgb(h, s.min(0.5) * 0.7, 0.965) } else { rgb(h, (s + 0.1).min(0.6), 0.115) };
    let shade = if light { rgb(h, (s + 0.1).min(0.6), 0.055) } else { rgb(h, s.min(0.7), 0.955) };
    let worst = if light { u.hi } else { u.lo };
    let want = if big { 3.4 } else { 4.8 };
    let mut need = 0.0;
    while need < 0.9 && contrast(ink, blend(worst, shade, need)) < want {
        need += 0.03;
    }
    let ground = lum(blend(worst, shade, need));
    let mut hot = ink;
    if accent.is_some() || (!p.dull && need < 0.45) {
        for c in steps(p, accent, light) {
            hot = c;
            if ratio(lum(c), ground) >= 3.2 {
                break;
            }
        }
    }
    if accent.is_none() && contrast(hot, u.ends.0).min(contrast(hot, u.ends.1)) < 2.2 {
        hot = ink;
    }
    Match { ink, shade, hot, need, c: contrast(ink, worst) }
}

/// The picture's main colour (or one of its strong ones), lighter and
/// lighter for light text, darker and darker for dark.
fn steps(p: &Picture, accent: Option<Swatch>, light: bool) -> impl Iterator<Item = Rgb> + use<> {
    let (h, s) = accent.map_or((p.hue, clamp(p.sat * 1.05, 0.35, 0.9)), |a| (a.hue, a.sat));
    let (from, by) = if light { (0.62, 0.022) } else { (0.44, -0.022) };
    (0..16).map(move |i| rgb(h, s, clamp(from + by * i as f32, 0.08, 0.95)))
}

/// Light and dark, both ways.
fn both(p: &Picture, u: &Under, big: bool, accent: Option<Swatch>) -> [Match; 2] {
    [matched(p, u, big, true, accent), matched(p, u, big, false, accent)]
}

/// How hard a spot is to read on with light text, and with dark.
pub fn lacks(p: &Picture, r: &Rect, size: (f32, f32)) -> (f32, f32) {
    let u = Under::of(p, r, size);
    let (h, s, _) = hsl(u.mean);
    let light = contrast(rgb(h, s.min(0.5) * 0.7, 0.965), u.hi);
    let dark = contrast(rgb(h, (s + 0.1).min(0.6), 0.115), u.lo);
    let lack = |c: f32| (4.0 - c).max(0.0) / 3.0;
    (lack(light), lack(dark))
}

/// The lightest and darkest of a picture of one's own, for a panel filled
/// with it.
pub type Own = (Rgb, Rgb);

/// Everything one widget is drawn in.
#[derive(Clone, Debug, PartialEq)]
pub struct Tone {
    pub ink: Rgb,
    pub hot: Rgb,
    pub shade: Rgb,
    /// Shade behind the text, 0 to 1.
    pub back: f32,
    /// A soft edge of shade round the letters, 0 to 1.
    pub halo: f32,
    /// How strong the quieter text is.
    pub soft: f32,
    pub fill: Rgb,
    pub fill2: Rgb,
    pub border: Rgb,
    pub opacity: f32,
    /// What it is read against, worst and best.
    pub ground: Vec<Rgb>,
    /// The text's contrast against the worst of that, and the highlight's
    /// where someone chose it.
    pub contrast: f32,
    pub hot_contrast: Option<f32>,
}

impl Tone {
    /// From here to `to`, `k` of the way.
    pub fn toward(&self, to: &Tone, k: f32) -> Tone {
        let n = |a: f32, b: f32| a + (b - a) * k;
        Tone {
            ink: blend(self.ink, to.ink, k),
            hot: blend(self.hot, to.hot, k),
            shade: blend(self.shade, to.shade, k),
            back: n(self.back, to.back),
            halo: n(self.halo, to.halo),
            soft: n(self.soft, to.soft),
            fill: blend(self.fill, to.fill, k),
            fill2: blend(self.fill2, to.fill2, k),
            border: blend(self.border, to.border, k),
            opacity: n(self.opacity, to.opacity),
            ..to.clone()
        }
    }
}

/// What `look`'s own background makes of the ground.
fn ground(look: &Look, shade: Rgb, fill: Rgb, fill2: Rgb, base: &[Rgb], own: Option<Own>) -> Vec<Rgb> {
    let op = 1.0 - look.clear;
    let mut g = base.to_vec();
    if look.back == Back::Shade {
        return g.into_iter().map(|c| blend(c, shade, shaded(look.strength) * SHADE * op)).collect();
    }
    if !look.filled() {
        return g;
    }
    if look.back == Back::Glass {
        let mid = blend(g[0], g[g.len() - 1], 0.5);
        let k = (look.blur * 1.4).min(0.75) * op;
        g.iter_mut().for_each(|c| *c = blend(*c, mid, k));
    }
    if let (Back::Picture, Some((lo, hi))) = (look.back, own) {
        g = vec![blend(g[0], lo, op), blend(g[g.len() - 1], hi, op)];
    }
    let fills: &[Rgb] = if look.back == Back::Two { &[fill, fill2] } else { &[fill] };
    fills.iter().flat_map(|f| g.iter().map(|c| blend(*c, *f, look.strength * op)).collect::<Vec<_>>()).collect()
}

/// A soft shade's strength as drawn, from its slider.
pub fn shaded(strength: f32) -> f32 {
    0.12 + strength * 0.85
}

/// How well `c` reads on the worst of `ground` at `opacity`.
fn see(ground: &[Rgb], c: Rgb, opacity: f32) -> f32 {
    ground.iter().map(|g| contrast(blend(*g, c, opacity), *g)).fold(f32::INFINITY, f32::min)
}

/// What a widget stands on.
#[derive(Clone, Copy)]
pub struct Stand<'a> {
    pub picture: &'a Picture,
    /// Where, in a scene of `size`.
    pub at: Rect,
    pub size: (f32, f32),
    /// The ground of the panel it lies on.
    pub host: Option<&'a [Rgb]>,
    /// The picture its own panel is filled with.
    pub own: Option<Own>,
}

/// The colours of a widget. `big`: large type; `light`: what the rest of the
/// desktop agreed on.
pub fn tone(on: &Stand, big: bool, look: &Look, light: bool) -> Tone {
    let Stand { picture: p, host, own, .. } = *on;
    let u = Under::of(p, &on.at, on.size);
    let accent = match look.hot {
        Pick::Of(i) if !p.swatches.is_empty() => Some(p.swatches[i % p.swatches.len()]),
        _ => None,
    };
    let flat = host.is_some() || look.filled();
    let op = 1.0 - look.clear;
    let base = host.map_or_else(|| vec![u.lo, u.hi], <[Rgb]>::to_vec);
    let ready = |m: &Match| {
        let fill = look.fill.own().unwrap_or(m.shade);
        let fill2 = look.fill2.own().unwrap_or_else(|| blend(m.shade, m.hot, 0.4));
        (fill, fill2, ground(look, m.shade, fill, fill2, &base, own))
    };
    let [a, b] = both(p, &u, big, accent);
    let (mut m, set) = match look.ink {
        Pick::Own(c) => (if lum(c) > 0.2 { a } else { b }, Some(c)),
        Pick::Light => (a, None),
        Pick::Dark => (b, None),
        _ => {
            let (first, other) = if light { (a, b) } else { (b, a) };
            let mut m = if first.c < 2.6 && other.c > first.c + 0.6 { other } else { first };
            // On a background of its own the wallpaper is only half the story.
            if flat && (host.is_some() || look.fill != Pick::Auto || look.back == Back::Picture || see(&ready(&m).2, m.ink, op) < 4.0) {
                m = if see(&ready(&a).2, a.ink, op) >= see(&ready(&b).2, b.ink, op) { a } else { b };
            }
            (m, None)
        }
    };
    if let Some(c) = set {
        m.ink = c;
    }
    let (fill, fill2, mut g) = ready(&m);
    let up = lum(m.ink) > 0.2;
    match look.hot {
        Pick::Text => m.hot = m.ink,
        Pick::Own(c) => m.hot = c,
        // Against the background it has, not the wallpaper.
        _ if flat && (accent.is_some() || !p.dull) => m.hot = steps(p, accent, up).find(|c| see(&g, *c, op) >= 2.8).unwrap_or(m.ink),
        _ => {}
    }
    let auto = look.back == Back::Auto && !flat;
    let need = if flat { 0.0 } else { m.need };
    let mut back = match look.back {
        Back::Shade => shaded(look.strength),
        _ if auto => (need * 0.25).min(0.1),
        _ => 0.0,
    };
    let halo = if auto { clamp(need * 1.5, 0.0, 0.95) } else { 0.0 };
    let mut c = see(&g, m.ink, op);
    let enough = if p.live { ENOUGH_LIVE } else { ENOUGH };
    // Just enough shade behind the text, whatever it stands on; none where
    // someone chose the text's colour, no background, or the shade itself.
    let helped = !matches!(look.back, Back::None | Back::Shade) && !matches!(look.ink, Pick::Own(_) | Pick::Light | Pick::Dark);
    if helped && c < enough {
        let bare = g.clone();
        let mut k = 0.1;
        while k <= 0.85 && c < enough {
            back = k;
            g = bare.iter().map(|b| blend(*b, m.shade, k * SHADE * op)).collect();
            c = see(&g, m.ink, op);
            k += 0.05;
        }
    }
    let border = match look.border_colour {
        Pick::Own(c) => c,
        Pick::Hot => m.hot,
        _ if look.border == Border::Light => [255.0; 3],
        _ => m.ink,
    };
    let hot_contrast = (look.hot != Pick::Auto).then(|| see(&g, m.hot, op));
    Tone { ink: m.ink, hot: m.hot, shade: m.shade, back, halo, soft: (0.8 + need * 0.45).min(1.0), fill, fill2, border, opacity: op, contrast: c, hot_contrast, ground: g }
}

/// Which text most of the desktop is better off with: (how far light text
/// falls short, how far dark does), each spot by its weight.
pub fn agree(spots: impl Iterator<Item = (f32, f32, f32)>) -> bool {
    let (l, d) = spots.fold((0.0, 0.0), |s, (l, d, k)| (s.0 + l * k, s.1 + d * k));
    l <= d * 1.1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Own as Options, PRESETS, preset};
    use crate::picture::{COLS, ROWS};

    const SIZE: (f32, f32) = (1600.0, 1000.0);

    fn on(picture: &Picture, at: Rect) -> Stand<'_> {
        Stand { picture, at, size: SIZE, host: None, own: None }
    }

    fn pictures() -> Vec<Picture> {
        let make = |k: &str, f: &dyn Fn(usize, usize) -> Rgb| Picture::read(k, (0..COLS * ROWS).map(|i| f(i % COLS, i / COLS)).collect());
        let noise = |x: usize, y: usize| ((x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B)) >> 7 & 0xFF) as f32;
        vec![
            make("dark", &|_, y| [14.0, 18.0, 30.0 + y as f32 * 0.4]),
            make("light", &|_, y| [235.0, 228.0 - y as f32 * 0.2, 214.0]),
            make("mid", &|x, _| [120.0 + x as f32 * 0.1, 118.0, 122.0]),
            make("busy", &|x, y| [noise(x, y), noise(x + 9, y), noise(x, y + 5)]),
            make("checks", &|x, y| if (x / 2 + y / 2) % 2 == 0 { [0.0; 3] } else { [255.0; 3] }),
            make("half", &|x, _| if x < COLS / 2 { [10.0, 20.0, 60.0] } else { [250.0, 200.0, 90.0] }),
        ]
    }

    #[test]
    fn automatic_text_reads_on_every_wallpaper_and_ready_made_background() {
        for p in pictures() {
            for name in PRESETS {
                let look = Look::of(&Options::new(), &preset(name).unwrap(), false);
                for r in [Rect::new(80.0, 80.0, 400.0, 160.0), Rect::new(700.0, 420.0, 500.0, 220.0), Rect::new(1500.0, 940.0, 90.0, 50.0)] {
                    for light in [true, false] {
                        let t = tone(&on(&p, r), false, &look, light);
                        // Someone who wants no background gets none, so only its
                        // automatic colours are checked there.
                        let bare = look.back == Back::None;
                        let choice = if bare { 1.0 } else { ENOUGH };
                        assert!(t.contrast >= choice, "{name} on {} at {r:?}: {}", p.key, t.contrast);
                    }
                }
            }
        }
    }

    #[test]
    fn a_moving_wallpaper_gets_more_shade() {
        let mut p = pictures().remove(2);
        let look = Look::of(&Options::new(), &Options::new(), false);
        let r = Rect::new(80.0, 80.0, 400.0, 160.0);
        let still = tone(&on(&p, r), true, &look, true);
        p.live = true;
        let live = tone(&on(&p, r), true, &look, true);
        assert!(live.contrast >= ENOUGH_LIVE && live.back >= still.back, "{} then {}", still.contrast, live.contrast);
    }

    #[test]
    fn someones_own_colours_are_kept() {
        let own = serde_json::json!({"ink": "#ff0000", "hot": "#00ff00", "fill": "#0000ff", "back": "solid"}).as_object().cloned().unwrap();
        let look = Look::of(&Options::new(), &own, false);
        for p in pictures() {
            let t = tone(&on(&p, Rect::new(0.0, 0.0, 300.0, 300.0)), true, &look, true);
            assert_eq!((t.ink, t.hot, t.fill), ([255.0, 0.0, 0.0], [0.0, 255.0, 0.0], [0.0, 0.0, 255.0]));
            assert!(t.hot_contrast.is_some());
        }
    }

    #[test]
    fn text_on_a_panel_is_read_against_the_panel() {
        let p = pictures().remove(0);
        let look = Look::of(&Options::new(), &Options::new(), false);
        let t = tone(&Stand { host: Some(&[[250.0; 3], [240.0; 3]]), ..on(&p, Rect::new(0.0, 0.0, 300.0, 300.0)) }, false, &look, true);
        assert!(lum(t.ink) < 0.2 && t.contrast > 7.0, "dark text on a white panel over a dark wallpaper: {t:?}");
    }
}
