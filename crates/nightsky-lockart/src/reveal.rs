//! The way in: once you've signed in, the picture that stood behind the PIN
//! page opens onto the desktop, each design's in its own way.
//!
//! It's that one picture throughout, cut up and moved, so that it begins as
//! exactly what was on the screen and says nothing the PIN page didn't. What
//! has gone is see-through, and at the end all of it has.

use windows::Win32::Graphics::Direct2D::{ID2D1BitmapBrush1, ID2D1DeviceContext, ID2D1PathGeometry1, ID2D1StrokeStyle1};
use windows::core::Result;
use windows_numerics::Matrix3x2;

use crate::design::{self, parts::{Rnd, at}};
use crate::ease::{Curve, EASE, LINEAR, OUT, mix};
use crate::kit::{Kit, Pen, Plate};
use crate::path::Step;
use crate::{Design, FADE, Layers, ending};

/// Off at once, for nobody waits to see it begin, and home softly.
const GO: Curve = Curve(0.45, 0.0, 0.2, 1.0);
/// What falls or flies away gets faster.
const FLY: Curve = Curve(0.5, 0.0, 0.85, 0.6);

enum How {
    /// Nearer, and gone.
    Fade,
    /// The hatch's two doors, and the line they meet in.
    Doors([ID2D1PathGeometry1; 2], ID2D1PathGeometry1),
    /// A hole from a place on, its edge a ring.
    Hole { from: (f32, f32), far: f32, dashes: Option<ID2D1StrokeStyle1> },
    /// Two halves to the sides.
    Sides,
    /// The six plates of an iris, and how far they fly.
    Iris([ID2D1PathGeometry1; 6], f32),
    /// Columns that fall, each at a time of its own.
    Rain(Vec<(f32, f32, f32)>),
    /// Through the tunnel: its end, the shape of that, and how large it gets.
    Tunnel { from: (f32, f32), end: ID2D1PathGeometry1, far: f32 },
    /// The frame's bars leave by the edges they are at.
    Frame,
    /// A wall of flaps that turn over: columns and rows.
    Flaps(usize, usize),
    /// Down, below the horizon.
    Set,
}

pub struct Reveal {
    kit: Kit,
    /// The picture, and the same as a brush to fill its pieces with.
    all: Plate,
    skin: ID2D1BitmapBrush1,
    how: How,
}

/// How far `t` seconds are into a part that begins at `from` and takes `secs`.
fn part(t: f32, from: f32, secs: f32, by: Curve) -> f32 {
    by.at((t - from) / secs)
}

impl Reveal {
    /// `layers` as the design's own scene got them. A wallpaper that moved is
    /// its still by now, as it was behind the PIN page.
    pub fn new(dc: &ID2D1DeviceContext, design: Design, px: (u32, u32), layers: &Layers) -> Result<Reveal> {
        let (kit, all) = ending(dc, design, px, layers)?;
        let v = kit.view;
        let (cx, cy) = (v.cx(), v.cy());
        // To the furthest corner from a place, and a little more.
        let furthest = |(x, y): (f32, f32)| x.max(v.w - x).hypot(y.max(v.h - y)) * 1.03;
        let how = match design {
            Design::Depth | Design::Quiet => How::Fade,
            Design::Hatch => {
                let (w, a, b) = (v.w, cx - 39.0, cx + 39.0);
                let (l, r) = (cy + 39.0, cy - 39.0);
                How::Doors([kit.path(&format!("M0 -9H{w}V{r}H{b}L{a} {l}H0z"))?, kit.path(&format!("M0 {}H{w}V{r}H{b}L{a} {l}H0z", v.h + 9.0))?], kit.path(&format!("M0 {l}H{a}L{b} {r}H{w}"))?)
            }
            Design::Dial => {
                let from = design::dial_at(v);
                How::Hole { from, far: furthest(from), dashes: Some(kit.dashes(&[0.6, 5.4])?) }
            }
            Design::Paper => {
                let from = design::paper_sun(v);
                How::Hole { from, far: furthest(from), dashes: None }
            }
            Design::Neon => How::Sides,
            Design::Reactor => {
                let far = cx.hypot(cy) * 1.05;
                let one = |i: usize| {
                    let mid = i as f32 * 60.0 + 30.0;
                    // A little over its neighbour's edge, or a line shows there.
                    let ((x, y), (p, q)) = (at(far * 1.2, mid - 30.2), at(far * 1.2, mid + 30.2));
                    kit.shape(&[Step::Move(cx, cy), Step::Line(cx + x, cy + y), Step::Line(cx + p, cy + q), Step::Close])
                };
                How::Iris([one(0)?, one(1)?, one(2)?, one(3)?, one(4)?, one(5)?], far)
            }
            Design::Dive => {
                // Whole pixels wide, for no line to show between two; and in no
                // order the eye finds, so no two neighbours fall together.
                let mut r = Rnd(7);
                let n = (v.w / 32.0).round().max(8.0) as usize;
                let edge = |i: usize| (v.w * v.u * i as f32 / n as f32).round() / v.u;
                How::Rain((0..n).map(|i| (edge(i), edge(i + 1) - edge(i), (i % 3) as f32 / 3.0 + r.next() / 3.0)).collect())
            }
            Design::Launch => {
                let (from, end) = design::launch_end(&kit)?;
                How::Tunnel { from, end, far: 7.0 * (v.w / 1280.0).max(v.h / 800.0) }
            }
            Design::Bridge => How::Frame,
            Design::Flip => if v.upright() { How::Flaps(5, 8) } else { How::Flaps(8, 5) },
            Design::Horizon => How::Set,
        };
        let skin = kit.skin(&all)?;
        Ok(Reveal { kit, all, skin, how })
    }

    /// How long it lasts; with no motion, how long the fade does.
    pub fn seconds(&self, still: bool) -> f32 {
        match self.how {
            _ if still => FADE,
            How::Fade | How::Frame => 0.5,
            How::Sides | How::Doors(..) | How::Set | How::Hole { .. } => 0.6,
            How::Iris(..) | How::Rain(_) | How::Tunnel { .. } | How::Flaps(..) => 0.65,
        }
    }

    /// Draws it `t` seconds in, onto a target the caller cleared: the picture
    /// itself at 0, and nothing at all from [`Reveal::seconds`] on.
    pub fn draw(&self, dc: &ID2D1DeviceContext, t: f32, still: bool) {
        let mut base = Matrix3x2::identity();
        // SAFETY: reads and later puts back the caller's transform.
        unsafe { dc.GetTransform(&mut base) };
        self.paint(&self.kit.pen(dc, base), t, still);
        // SAFETY: as above.
        unsafe { dc.SetTransform(&base) };
    }

    fn paint(&self, pen: &Pen, t: f32, still: bool) {
        let lasts = self.seconds(still);
        if t >= lasts {
            return;
        }
        if t <= 0.0 {
            pen.plate(&self.all);
        } else if still {
            pen.faded(1.0 - t / lasts).plate(&self.all);
        } else {
            self.open(pen, t, lasts);
        }
    }

    fn open(&self, p: &Pen, t: f32, lasts: f32) {
        let v = self.kit.view;
        let (cx, cy) = (v.cx(), v.cy());
        let go = part(t, 0.0, lasts, GO);
        // Lines of light come at once and are gone before the last piece is.
        let lit = p.faded(part(t, 0.0, 0.06, LINEAR) * (1.0 - part(t, lasts * 0.7, lasts * 0.3, LINEAR)));
        match &self.how {
            How::Fade => p.scaled(1.0 + 0.16 * part(t, 0.0, lasts, OUT), cx, cy).faded(1.0 - part(t, 0.0, lasts, EASE)).plate(&self.all),
            How::Doors(doors, line) => {
                let ways = [-(cy + 60.0) * go, (v.h - cy + 60.0) * go];
                for (door, way) in doors.iter().zip(ways) {
                    p.shift(0.0, way).fill(door, &**self.skin);
                    lit.shift(0.0, way).stroke(line, 3.0, 0xFF9D8A);
                }
                lit.shift(0.0, ways[0]).rect(cx - 280.0, cy + 24.0, 200.0, 7.0, 0xF2C14E);
                lit.shift(0.0, ways[1]).rect(cx + 80.0, cy - 30.0, 200.0, 7.0, 0xF2C14E);
            }
            How::Hole { from: (x, y), far, dashes } => {
                p.plate(&self.all);
                let r = far * go;
                if dashes.is_some() {
                    // Its fine edge: what the hole leaves of this. As a line, one
                    // larger than the screen takes 10 ms and more to draw.
                    lit.circle(*x, *y, r + 2.0, 0x8D9299);
                }
                p.clear_circle(*x, *y, r);
                match dashes {
                    // The dial's marks run round the edge, and its pointer.
                    Some(d) => {
                        lit.turned(-60.0 * go, *x, *y).ring(*x, *y, r + 14.0, 20.0, Some(d), 0xF2F3F5);
                        lit.circle(x + r + 32.0, *y, 9.0, 0xFF4A5C);
                    }
                    // The brush's own ring goes on outwards.
                    None => {
                        lit.ring(*x, *y, r + 9.0, 18.0, None, 0x16140F);
                        lit.ring(*x, *y, r + 13.0, 5.0, None, (0x8F8876, 0.9));
                        lit.ring(*x, *y, r + 22.0, 2.0, None, (0x8F8876, 0.6));
                    }
                }
            }
            How::Sides => {
                for (left, way, ink) in [(true, -1.0, 0x39C6FF), (false, 1.0, 0xFF4A3D)] {
                    let half = p.shift(way * (cx + 40.0) * go, 0.0);
                    half.rect(if left { 0.0 } else { cx }, 0.0, cx, v.h, &**self.skin);
                    let edge = lit.shift(way * (cx + 40.0) * go, 0.0);
                    for (wide, a) in [(26.0, 0.12), (12.0, 0.25), (4.0, 1.0)] {
                        edge.rect(cx - wide * 0.5, 0.0, wide, v.h, (ink, a));
                    }
                }
            }
            How::Iris(plates, far) => {
                let out = part(t, 0.04, lasts - 0.04, FLY);
                for (i, plate) in plates.iter().enumerate() {
                    let mid = i as f32 * 60.0 + 30.0;
                    let (x, y) = at(far * out, mid);
                    let (own, edge) = (p.shift(x, y).turned(24.0 * out, cx, cy), lit.shift(x, y).turned(24.0 * out, cx, cy));
                    own.fill(plate, &**self.skin);
                    edge.stroke(plate, 3.0, if i % 2 == 0 { 0xFFC24A } else { 0x46D8FF });
                }
                p.clear_circle(cx, cy, 182.0 * part(t, 0.0, 0.16, OUT));
            }
            How::Rain(columns) => {
                for (x, w, wait) in columns {
                    let y = v.h * 1.02 * part(t, wait * lasts * 0.38, lasts * 0.62, FLY);
                    if y < v.h {
                        p.shift(0.0, y).rect(*x, 0.0, *w, v.h, &**self.skin);
                    }
                    if y > 0.0 {
                        // Each leaves its brightest letter's light at the top.
                        lit.rect(*x, y - 1.5, *w, 3.0, 0xB8FF4A);
                        lit.rect(*x, y - 26.0, *w, 26.0, (0x2CFF9A, 0.16));
                    }
                }
            }
            How::Tunnel { from: (x, y), end, far } => {
                let near = p.scaled(mix(1.0, *far, part(t, 0.0, lasts, Curve(0.5, 0.0, 0.7, 0.75))), *x, *y);
                near.plate(&self.all);
                // Its end opens first, and then comes past.
                let hole = near.shift(*x, *y).scaled(part(t, 0.0, 0.22, OUT), 0.0, 0.0);
                hole.clear(end);
                Pen { a: lit.a, ..hole }.stroke(end, 3.0, 0x8CFF3A);
            }
            How::Frame => {
                let (top, low, left) = (164.0, v.h - 164.0, 228.0);
                let bar = |x: f32, y: f32, w: f32, h: f32, dx: f32, dy: f32| p.shift(dx * go, dy * go).rect(x, y, w, h, &**self.skin);
                p.faded(1.0 - part(t, 0.0, lasts * 0.6, EASE)).rect(left, top, v.w - left, low - top, &**self.skin);
                bar(0.0, 0.0, v.w, top, 0.0, -top - 4.0);
                bar(0.0, low, v.w, v.h - low, 0.0, v.h - low + 4.0);
                bar(0.0, top, left, low - top, -left - 4.0, 0.0);
            }
            How::Flaps(columns, rows) => {
                let edge = |i: usize, n: usize, size: f32| (size * v.u * i as f32 / n as f32).round() / v.u;
                let last = (columns + rows - 2) as f32;
                for (c, r) in (0..*rows).flat_map(|r| (0..*columns).map(move |c| (c, r))) {
                    let (x, y) = (edge(c, *columns, v.w), edge(r, *rows, v.h));
                    let (w, h) = (edge(c + 1, *columns, v.w) - x, edge(r + 1, *rows, v.h) - y);
                    let turned = part(t, (c + r) as f32 / last * lasts * 0.5, lasts * 0.5, GO);
                    let tall = (turned * 90.0).to_radians().cos();
                    if turned < 1.0 {
                        p.plate_part(&self.all, (x, y, w, h), tall);
                        if turned > 0.0 {
                            for y in [y + h * (1.0 - tall) * 0.5, y + h * (1.0 + tall) * 0.5 - 2.0] {
                                p.rect(x, y, w, 2.0, (0xFFC400, (turned * 4.0).min(1.0) * 0.8));
                            }
                        }
                    }
                }
            }
            How::Set => {
                let soft = v.h * 0.4 * part(t, 0.0, 0.12, LINEAR);
                let down = v.h * 1.02 * go;
                if let Ok(mask) = self.kit.linear((0.0, 0.0), (0.0, soft.max(1.0)), &[(0.0, 0, 0.0), (1.0, 0, 1.0)]) {
                    p.shift(0.0, down).masked(0.0, 0.0, v.w, v.h, &mask, || p.shift(0.0, down).plate(&self.all));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Pixels, still};

    /// None may stutter: each picture in far less than a screen's own turn.
    #[test]
    #[ignore = "measures: run it by itself, with --nocapture"]
    fn how_long_each_picture_takes() {
        let gpu = nightsky_paint::Gpu::new().unwrap();
        for d in Design::ALL {
            let way = Reveal::new(&gpu.context().unwrap(), d, (2560, 1600), &Layers::default()).unwrap();
            let v = way.kit.view;
            let ms: Vec<f32> = (0..40)
                .map(|i| {
                    let began = std::time::Instant::now();
                    way.kit.plate((0.0, 0.0, v.w, v.h), |pen| {
                        way.paint(pen, way.seconds(false) * i as f32 / 40.0, false);
                        Ok(())
                    })
                    .unwrap();
                    began.elapsed().as_secs_f32() * 1000.0
                })
                .collect();
            println!("{:8} {:5.1} ms each, slowest {:5.1}", d.id(), ms.iter().sum::<f32>() / 40.0, ms.iter().copied().fold(0.0, f32::max));
        }
    }

    /// It begins as the PIN page's own picture, to the pixel; from then on it
    /// only opens, a good part of it in the middle; and nothing's left after.
    #[test]
    fn every_way_in_goes_from_the_pin_pages_picture_to_nothing() {
        let gpu = nightsky_paint::Gpu::new().unwrap();
        for (d, px) in Design::ALL.into_iter().flat_map(|d| [(d, (640, 400)), (d, (400, 640))]) {
            let way = Reveal::new(&gpu.context().unwrap(), d, px, &Layers::default()).unwrap();
            let v = way.kit.view;
            let frame = |t: f32, calm: bool| -> Pixels {
                let p = way.kit.plate((0.0, 0.0, v.w, v.h), |pen| {
                    way.paint(pen, t, calm);
                    Ok(())
                });
                way.kit.read(&p.unwrap()).unwrap()
            };
            let there = |p: &Pixels| p.bgra.chunks_exact(4).map(|c| c[3] as f32 / 255.0).sum::<f32>() / (px.0 * px.1) as f32;
            let first = frame(0.0, false);
            let page = still(d, px, &Layers::default()).unwrap();
            let worst = first.bgra.iter().zip(&page.bgra).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(1), "{} begins as another picture than the PIN page's: {worst:?} apart", d.id());
            for calm in [false, true] {
                let lasts = way.seconds(calm);
                assert!(lasts <= 0.7, "{} keeps you waiting: {lasts} s", d.id());
                let left: Vec<f32> = (0..=20).map(|i| there(&frame(lasts * i as f32 / 20.0, calm))).collect();
                assert!(left.windows(2).all(|w| w[1] <= w[0] + 0.02), "{} closes again: {left:?}", d.id());
                assert!(left[1] > 0.8, "{} jumps open: {left:?}", d.id());
                assert!(left[14] < 0.5, "{} is hardly open near its end: {left:?}", d.id());
                assert!(left[19] < 0.12, "{} ends with a jump: {left:?}", d.id());
                assert_eq!(left[20], 0.0, "{} leaves something over the desktop", d.id());
            }
        }
    }
}
