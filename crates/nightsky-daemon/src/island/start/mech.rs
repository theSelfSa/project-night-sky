//! The machine's parts: gears, rings, pistons, bolts and their clamps, flap
//! cells, needle gauges and the radar's face. Each is drawn here, once, in
//! the theme's metal, and moves only by its look (a turn, a move, a scale, a
//! cut) or a loop, so moving costs nothing to draw.
//!
//! What a part's picture holds never moves within it: a gear is drawn with
//! its teeth where they stand at rest, and a click turns the sprite. So
//! everything that turns is drawn about its sprite's middle: a gear about
//! its centre, a needle about its pivot.
//!
//! Each part has its Calm pose, which is also its rest in Lively: the
//! machine at rest looks as Calm does.

use nightsky_theme::{Theme, contrast, luminance, mix};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;

use super::super::gfx::{Gfx, rect};
use super::parts::Look;
use super::place::Rect;
use super::style::{Type, words};

/// The least contrast a machine part's silhouette has against what's behind it
/// ("a machine you can see"): 4.5:1 on a dark theme, where the gears stand on
/// the dark gaps, and 3:1 on a light one, whose brass reads already.
pub(crate) const SILHOUETTE: f32 = 3.0;
pub(crate) const SILHOUETTE_DARK: f32 = 4.5;

/// How far a dark theme's rims and hubs lean toward its accent (Bridge's amber,
/// Graphite's cool), and its gears' faces toward the metal's highlight, so the
/// machine reads at the sheet's scale on a dark sheet.
const ACCENT_TINT: (f32, f32) = (0.55, 0.35);
const FACE_LIFT: f32 = 0.5;

/// The metal and the rest of the machine's colours, in a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Metal {
    /// Highlight, body, shadow, deep (hub, holes' rims) and the hard edge.
    pub hi: u32,
    pub mid: u32,
    pub lo: u32,
    pub deep: u32,
    pub edge: u32,
    /// The lit rim round a part's silhouette: at least `SILHOUETTE` against
    /// the theme's glass and screens.
    pub rim: u32,
    /// The markings: a tooth's tick, lit tips, a seal, sparks.
    pub accent: u32,
    pub signal: u32,
    /// A bolt's lamp, locked and free.
    pub lock: u32,
    pub free: u32,
    /// Shutter leaves: top and bottom of the face, the panel lines (and how
    /// strong), their edge, and the meeting edge (a seam of `seam_width`, or
    /// hazard stripes of the two colours).
    pub leaf: (u32, u32),
    pub leaf_line: (u32, f32),
    pub leaf_edge: u32,
    pub meeting: Meeting,
    /// The rig's structure (clamp plates, racks): its fill and edge.
    pub rig: (u32, u32),
    /// Washi's paper gear: face, edge, web.
    pub paper: Option<(u32, u32, u32)>,
    /// Ink on the machine (flap digits) and the cells under it.
    pub ink: u32,
    pub cell: u32,
}

/// What a shutter leaf's meeting edge carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Meeting {
    Seam { rgb: u32, width: f32 },
    Hazard { a: u32, b: u32, width: f32 },
}

impl Metal {
    /// The theme's machine: Bridge's gunmetal, Washi's brass and paper and
    /// Sortie's violet gunmetal as the mockup has them; any other theme
    /// takes gunmetal (dark) or brass (light), tinted by its own bezels, its
    /// lamps from its signal and good, its leaves from its blades. The rim
    /// is lifted until the silhouette shows. In colours of another source,
    /// or turned light from a dark theme, every machine is made from the
    /// theme's own bezels.
    pub(crate) fn of(t: &Theme) -> Metal {
        let light = luminance(t.screen) > 0.35 || luminance(t.frost) > 0.35;
        let mocked = !t.accent_all && !(light && t.id == "sortie");
        let m = match if mocked { t.id.as_str() } else { "" } {
            "bridge" => Metal {
                hi: 0xA7A9B2,
                mid: 0x5B5E68,
                lo: 0x34363E,
                deep: 0x1E1F25,
                edge: 0x0B0B0E,
                rim: 0x8D909B,
                accent: t.accent,
                signal: t.signal,
                lock: 0xFF6A3D,
                free: 0x8CE0B0,
                leaf: (0x2A2731, 0x19171E),
                leaf_line: (0xFFE6C9, 0.05),
                leaf_edge: 0x3A3442,
                meeting: Meeting::Seam { rgb: 0xFFCC66, width: 2.0 },
                rig: (0x24212B, 0x3F3846),
                paper: None,
                ink: t.ink,
                cell: 0x3A2C40,
            },
            "washi" => Metal {
                hi: 0xF3DA98,
                mid: 0xC9A24E,
                lo: 0x8E6A26,
                deep: 0x5E4415,
                edge: 0x3F2C0A,
                rim: 0x4A3510,
                accent: t.accent,
                signal: t.signal,
                lock: 0xA8211A,
                free: 0x2E7D4A,
                leaf: (0xE4DAC4, 0xD3C8AF),
                leaf_line: (0x16140F, 0.08),
                leaf_edge: 0xA79D84,
                meeting: Meeting::Hazard { a: 0x16140F, b: 0xF3EEE1, width: 6.0 },
                rig: (0xD8CFB9, 0xA2977D),
                paper: Some((0xF6EFDD, 0x16140F, 0xE4D9BF)),
                ink: t.ink,
                cell: 0xEDE7D8,
            },
            "sortie" => Metal {
                hi: 0xA49DBC,
                mid: 0x574E70,
                lo: 0x332B48,
                deep: 0x1D172B,
                edge: 0x08050F,
                rim: 0x8A80A8,
                accent: t.accent,
                signal: t.signal,
                lock: 0xFF7A1A,
                free: 0x8CFF3A,
                leaf: (0x2A1A44, 0x170D28),
                leaf_line: (0x8CFF3A, 0.06),
                leaf_edge: 0x3A2458,
                meeting: Meeting::Hazard { a: 0xFF7A1A, b: 0x1E1030, width: 6.0 },
                rig: (0x1C1030, 0x3A2458),
                paper: None,
                ink: t.ink,
                cell: 0x2A1A44,
            },
            _ if light => Metal {
                hi: mix(0xF3DA98, t.bezel_lit, 0.15),
                mid: mix(0xC9A24E, t.bezel_lit, 0.15),
                lo: mix(0x8E6A26, t.bezel_shade, 0.15),
                deep: mix(0x5E4415, t.bezel_shade, 0.15),
                edge: 0x3F2C0A,
                rim: 0x4A3510,
                accent: t.accent,
                signal: t.signal,
                lock: t.signal,
                free: t.good,
                leaf: (t.blade_lit, t.blade_shade),
                leaf_line: (t.ink, 0.08),
                leaf_edge: t.line_strong,
                meeting: Meeting::Hazard { a: t.hazard, b: t.accent, width: 6.0 },
                rig: (t.bezel_lit, t.line_strong),
                paper: None,
                ink: t.ink,
                cell: t.bezel_lit,
            },
            _ => Metal {
                hi: mix(0xA7A9B2, t.bezel_lit, 0.2),
                mid: mix(0x5B5E68, t.bezel_lit, 0.2),
                lo: mix(0x34363E, t.bezel_shade, 0.2),
                deep: mix(0x1E1F25, t.bezel_shade, 0.2),
                edge: 0x0B0B0E,
                rim: mix(0x8D909B, t.ink, 0.1),
                accent: t.accent,
                signal: t.signal,
                lock: t.signal,
                free: t.good,
                leaf: (t.blade_lit, t.blade_shade),
                leaf_line: (t.ink, 0.05),
                leaf_edge: t.line_strong,
                meeting: Meeting::Seam { rgb: t.accent, width: 2.0 },
                rig: (t.bezel_shade, t.bezel_lit),
                paper: None,
                ink: t.ink,
                cell: t.bezel_lit,
            },
        };
        // Brass would stand out from a picture's colours: steel, tinted by them.
        let m = if light && t.accent_all {
            let steel = |c: u32| mix(c, t.accent, 0.16);
            Metal { hi: steel(0xDCDFE6), mid: steel(0x979BA6), lo: steel(0x646873), deep: steel(0x3C3F48), edge: steel(0x1B1D22), rim: steel(0x4A4D57), ..m }
        } else {
            m
        };
        if light {
            return Metal { rim: lifted(m.rim, &behind(t), SILHOUETTE), ..m };
        }
        let rim = mix(m.rim, t.accent, ACCENT_TINT.0);
        Metal { rim: lifted(rim, &behind(t), SILHOUETTE_DARK), deep: mix(m.deep, t.accent, ACCENT_TINT.1), mid: mix(m.mid, m.hi, FACE_LIFT), lo: mix(m.lo, m.mid, FACE_LIFT), ..m }
    }

    /// Whether this theme's machine stands on a dark sheet.
    pub(crate) fn dark(t: &Theme) -> bool {
        !(luminance(t.screen) > 0.35 || luminance(t.frost) > 0.35)
    }
}

/// What a machine part stands against on the sheet: the glass's tint (the
/// gaps and the rig) and the screens (a module's face). Never a result's
/// plate: no part stands over one.
pub(crate) fn behind(t: &Theme) -> [u32; 3] {
    // And a desktop of the theme's own darkness showing through the gaps.
    [t.frost, t.screen, if Metal::dark(t) { 0x1C2230 } else { 0xC6CAD2 }]
}

/// `rgb`, moved toward white (on dark) or black (on light) until it stands
/// `least` from each of `backs`.
fn lifted(rgb: u32, backs: &[u32], least: f32) -> u32 {
    let dark = backs.iter().map(|&b| luminance(b)).sum::<f32>() / backs.len() as f32 <= 0.18;
    let toward = if dark { 0xFFFFFF } else { 0x000000 };
    let mut out = rgb;
    for k in 0..=20 {
        out = mix(rgb, toward, k as f32 * 0.05);
        if backs.iter().all(|&b| contrast(out, b) >= least) {
            break;
        }
    }
    out
}

/// A point `r` out from (`cx`, `cy`) at `deg` (clockwise from +x, as the
/// screen has y down).
fn polar(cx: f32, cy: f32, r: f32, deg: f32) -> (f32, f32) {
    let a = deg.to_radians();
    (cx + r * a.cos(), cy + r * a.sin())
}

/// A circle as points, for shapes.
fn ring_points(cx: f32, cy: f32, r: f32, n: usize) -> Vec<(f32, f32)> {
    (0..n).map(|i| polar(cx, cy, r, i as f32 * 360.0 / n as f32)).collect()
}

/// `a` wrapped to -180..180.
fn wrap(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

// ------------------------------------------------------------------ gears

/// A gear: its teeth and module (DIPs of pitch diameter per tooth), its
/// centre on the sheet, its turn at rest (`phase`, degrees: tooth 0's
/// centre line) and how far it turns for each tooth the train advances
/// (`rate`, degrees: one of its own teeth, signed by the way it goes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gear {
    pub teeth: u16,
    pub module: f32,
    pub centre: (f32, f32),
    pub phase: f32,
    pub rate: f32,
}

impl Gear {
    /// The first of a train: turning `rate`'s way (+1 clockwise) one tooth a click.
    pub(crate) fn driver(teeth: u16, module: f32, centre: (f32, f32), phase: f32, clockwise: bool) -> Gear {
        let step = 360.0 / f32::from(teeth);
        Gear { teeth, module, centre, phase, rate: if clockwise { step } else { -step } }
    }

    /// Degrees between one tooth and the next.
    pub(crate) fn step(&self) -> f32 {
        360.0 / f32::from(self.teeth)
    }

    pub(crate) fn pitch(&self) -> f32 {
        self.module * f32::from(self.teeth) / 2.0
    }

    pub(crate) fn tip(&self) -> f32 {
        self.pitch() + 0.95 * self.module
    }

    pub(crate) fn root(&self) -> f32 {
        self.pitch() - 1.2 * self.module
    }

    /// Its turn after the train has advanced `u` teeth.
    #[cfg(test)]
    pub(crate) fn angle(&self, u: f32) -> f32 {
        self.phase + self.rate * u
    }

    /// The look that turns it from rest to `u` teeth on.
    pub(crate) fn look(&self, u: f32) -> Look {
        Look::turned(self.rate * u)
    }

    /// A gear of `teeth` that meshes this one, its centre `towards` degrees
    /// from this one's: at the sum of their pitch radii, turning the other
    /// way one of its own teeth for each of this one's, and set so a tooth
    /// of this one on the line of centres always faces a gap of it (the
    /// mockup's rule: θb = −θa·Na/Nb + φba + 180/Nb + φab·Na/Nb).
    pub(crate) fn meshed(&self, teeth: u16, towards: f32) -> Gear {
        let (na, nb) = (f32::from(self.teeth), f32::from(teeth));
        let (rb, phi_ab) = (self.module * nb / 2.0, towards);
        let phi_ba = phi_ab + 180.0;
        let centre = polar(self.centre.0, self.centre.1, self.pitch() + rb, phi_ab);
        let c = phi_ba + 180.0 / nb + phi_ab * na / nb;
        Gear { teeth, module: self.module, centre, phase: wrap(-self.phase * na / nb + c), rate: -self.rate * na / nb }
    }

    /// The outline's distance from the centre at `deg` on the sheet, with
    /// the gear turned to `angle`: the tip on a tooth, the root in a gap,
    /// straight flanks between (half-widths `TOOTH` of a tooth's angle).
    pub(crate) fn outline_r(&self, deg: f32, angle: f32) -> f32 {
        let s = self.step();
        let x = ((deg - angle) / s + 0.5).rem_euclid(1.0) - 0.5;
        let a = x.abs();
        let (ht, hr) = TOOTH;
        if a <= ht {
            self.tip()
        } else if a >= hr {
            self.root()
        } else {
            self.tip() + (self.root() - self.tip()) * (a - ht) / (hr - ht)
        }
    }

    /// Its sprite's box on the sheet: the tip circle, and a DIP for the rim.
    pub(crate) fn rect(&self) -> Rect {
        let r = self.tip() + 1.5;
        Rect::new(self.centre.0 - r, self.centre.1 - r, 2.0 * r, 2.0 * r)
    }

    /// The outline turned to `angle`, as points.
    fn outline(&self, angle: f32) -> Vec<(f32, f32)> {
        let n = usize::from(self.teeth) * 16;
        (0..n)
            .map(|i| {
                let deg = i as f32 * 360.0 / n as f32;
                polar(self.centre.0, self.centre.1, self.outline_r(deg, angle), deg)
            })
            .collect()
    }

    /// Only its teeth's tips, in the accent: a picture of their own over the
    /// gear, turning with it, lit for the step it's driven ("the tips light"),
    /// so a click redraws nothing.
    pub(crate) fn draw_tips(&self, g: &Gfx, m: &Metal, angle: f32) {
        let (cx, cy) = self.centre;
        let s = self.step();
        let quads: Vec<[(f32, f32); 4]> = (0..self.teeth)
            .map(|k| {
                let c = angle + f32::from(k) * s;
                let (t0, t1) = (self.tip() - 0.7 * self.module, self.tip());
                [polar(cx, cy, t0, c - 0.17 * s), polar(cx, cy, t1, c - 0.15 * s), polar(cx, cy, t1, c + 0.15 * s), polar(cx, cy, t0, c + 0.17 * s)]
            })
            .collect();
        g.fill_quads(&quads, m.accent, 0.95);
    }

    /// Draws it turned to `angle` (at rest: its phase): teeth and body in the
    /// metal with the lit rim round them, the hub and its bolts, lightening
    /// holes on the larger ones, and one marked tooth root to show it turn.
    /// `lit`: the teeth's tips catch the accent (the driven gear, for the
    /// step it moves). `paper`: Washi's paper gear.
    pub(crate) fn draw(&self, g: &Gfx, m: &Metal, angle: f32, lit: bool, paper: bool) {
        let (cx, cy) = self.centre;
        let (face, edge, web) = match (paper, m.paper) {
            (true, Some(p)) => p,
            _ => (m.mid, m.edge, m.lo),
        };
        let r = self.pitch();
        let hub = (0.3 * r).max(3.2);
        let holes = if r >= 13.0 { if self.teeth >= 20 { 5 } else { 4 } } else { 0 };
        let hole_r = (self.root() - hub) * 0.28;
        if let Some(body) = g.polygon(&self.outline(angle)) {
            g.fill(&body, face, 1.0);
            // The web: a darker band inside the root, the teeth's lit face over it.
            g.push_shape(&body);
            g.circle(cx, cy, self.root() - 0.6 * self.module, web, 0.55);
            g.circle(cx, cy, self.root() - 1.4 * self.module, face, 1.0);
            g.pop_shape();
            g.stroke(&body, edge, 1.0, 1.6);
            g.stroke(&body, m.rim, 1.0, 0.9);
        }
        // Lightening holes, sunk (not cut through): the still light laid
        // over a turning gear falls on their floors as on its face.
        for k in 0..holes {
            let (hx, hy) = polar(cx, cy, (hub + self.root()) / 2.0, angle + 45.0 + k as f32 * 360.0 / holes as f32);
            g.circle(hx, hy, hole_r, m.deep, 1.0);
            g.stroke_round(rect(hx - hole_r, hy - hole_r, 2.0 * hole_r, 2.0 * hole_r), hole_r, edge, 0.9, 1.0);
        }
        if lit {
            // The tips catch the accent: each tooth's top 0.6 of a module.
            let s = self.step();
            let quads: Vec<[(f32, f32); 4]> = (0..self.teeth)
                .map(|k| {
                    let c = angle + f32::from(k) * s;
                    let (t0, t1) = (self.tip() - 0.7 * self.module, self.tip());
                    [polar(cx, cy, t0, c - 0.17 * s), polar(cx, cy, t1, c - 0.15 * s), polar(cx, cy, t1, c + 0.15 * s), polar(cx, cy, t0, c + 0.17 * s)]
                })
                .collect();
            g.fill_quads(&quads, m.accent, 0.95);
        }
        g.circle(cx, cy, hub, m.deep, 1.0);
        g.circle(cx, cy, hub * 0.45, m.hi, 0.9);
        for k in 0..3 {
            let (bx, by) = polar(cx, cy, hub + (self.root() - hub) * 0.22, angle + 30.0 + k as f32 * 120.0);
            g.circle(bx, by, (0.09 * r).clamp(1.0, 2.2), m.hi, 1.0);
        }
        // The marked tooth root: turning shows.
        let mark = angle + self.step() / 2.0;
        g.line(polar(cx, cy, self.root() - 2.0, mark), polar(cx, cy, self.root() + 0.4, mark), m.accent, 1.0, 1.4);
    }
}

/// A tooth's half-width, as a share of the angle from one tooth to the
/// next: at the tip and at the root. The mockup's 0.29 at the root left
/// teeth touching a hundredth of a DIP at one shaft angle; 0.27 leaves them
/// clear at every one (the mesh test).
pub(crate) const TOOTH: (f32, f32) = (0.15, 0.27);

/// The room a corner's pair has: what lies over it (the main screen, the wings,
/// the main screen's collars: no gear may be more than half behind them) and
/// where it may not reach at all (the stations, headers and all), and the
/// sheet's width.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Room {
    pub over: Vec<Rect>,
    pub keep_out: Vec<Rect>,
    pub sheet_w: f32,
}

/// How much of a gear may lie behind something: half tucked in at most.
pub(crate) const HIDDEN_MOST: f32 = 0.5;
/// How far a gear keeps from words, lamps and bodies (DIPs).
const CLEAR: f32 = 2.0;

impl Room {
    /// The share of `g`'s tip circle lying behind what's over it, sampled.
    pub(crate) fn hidden(&self, g: &Gear) -> f32 {
        let (mut all, mut under) = (0usize, 0usize);
        let r = g.tip();
        for i in 1..=8 {
            let rr = r * (i as f32 - 0.5) / 8.0;
            // Rings far out hold more of the area: more samples.
            let n = 6 * i;
            for k in 0..n {
                let (x, y) = polar(g.centre.0, g.centre.1, rr, k as f32 * 360.0 / n as f32);
                all += 1;
                if self.over.iter().any(|o| x >= o.x && x <= o.right() && y >= o.y && y <= o.bottom()) {
                    under += 1;
                }
            }
        }
        under as f32 / all.max(1) as f32
    }

    /// Whether `g` stands in this room: on the sheet, clear of what it may
    /// not reach, at most half behind what's over it.
    pub(crate) fn holds(&self, g: &Gear) -> bool {
        let (cx, cy) = g.centre;
        let r = g.tip();
        let reach = |o: &Rect| {
            let (nx, ny) = (cx.clamp(o.x, o.right()), cy.clamp(o.y, o.bottom()));
            ((cx - nx).powi(2) + (cy - ny).powi(2)).sqrt() < r + CLEAR
        };
        cx - r >= 0.0 && cx + r <= self.sheet_w && !self.keep_out.iter().any(reach) && self.hidden(g) <= HIDDEN_MOST
    }
}

/// One corner's pair: C on a pylon (`c`) and I meshed with it at `ai` degrees,
/// of `teeth` and `module`; mirrored (`left` false: the angle reflected across
/// the upright), C's phase the mockup's (0 left, 7 right).
pub(crate) fn corner_train(c: (f32, f32), module: f32, teeth: (u16, u16), ai: f32, left: bool) -> [Gear; 2] {
    let side = |a: f32| if left { a } else { 180.0 - a };
    let cg = Gear::driver(teeth.0, module, c, if left { 0.0 } else { 7.0 }, true);
    [cg, cg.meshed(teeth.1, side(ai))]
}

/// The two corners' pairs ("fewer, better"): of every pair both corners' rooms
/// hold alike (mirrored, so the corners always match), the one showing the most
/// gear (each gear's tip circle less what's behind it), two gears before one.
/// None where even C can't stand.
pub(crate) fn plan_trains(cs: [(f32, f32); 2], rooms: [&Room; 2]) -> Option<[Vec<Gear>; 2]> {
    const MODULES: [f32; 12] = [4.8, 4.5, 4.2, 3.9, 3.6, 3.3, 3.0, 2.8, 2.6, 2.4, 2.2, 2.0];
    const TEETH: [(u16, u16); 5] = [(14, 20), (14, 18), (12, 18), (12, 16), (12, 14)];
    const I_AT: [f32; 14] = [150.0, 160.0, 170.0, 175.0, 180.0, 185.0, 190.0, 195.0, 200.0, 205.0, 210.0, 220.0, 230.0, 240.0];
    let shown = |room: &Room, gears: &[Gear]| gears.iter().map(|g| (1.0 - room.hidden(g)) * g.tip() * g.tip()).sum::<f32>();
    let mut best: Option<(usize, f32, [Vec<Gear>; 2])> = None;
    for &m in &MODULES {
        for &teeth in &TEETH {
            for &ai in &I_AT {
                let trains = [corner_train(cs[0], m, teeth, ai, true), corner_train(cs[1], m, teeth, ai, false)];
                let fit = |n: usize| (0..2).all(|s| trains[s][..n].iter().all(|g| rooms[s].holds(g)));
                for n in [2, 1] {
                    if !fit(n) {
                        continue;
                    }
                    let score = shown(rooms[0], &trains[0][..n]);
                    if best.as_ref().is_none_or(|(bn, bs, _)| n > *bn || (n == *bn && score > *bs)) {
                        best = Some((n, score, [trains[0][..n].to_vec(), trains[1][..n].to_vec()]));
                    }
                    break;
                }
            }
        }
    }
    best.map(|(_, _, t)| t)
}

/// The light on gears that turn under it, as the dock's drive gear is lit: over
/// each one's body inside its root circle, a sheen from the upper left falling
/// to shade at the lower right, and the web's groove with its lit lip. One
/// picture over a corner's pair, never turning.
pub(crate) fn catch_light(g: &Gfx, m: &Metal, gears: &[Gear]) {
    for gear in gears {
        let (cx, cy) = gear.centre;
        let r = gear.root();
        let Some(disc) = g.polygon(&ring_points(cx, cy, r, 64)) else { continue };
        g.push_shape(&disc);
        let (ul, lr) = (polar(cx, cy, r, 225.0), polar(cx, cy, r, 45.0));
        g.fill_linear(rect(cx - r, cy - r, 2.0 * r, 2.0 * r), ul, lr, &[(0.0, mix(m.hi, 0xFFFFFF, 0.35), 0.42), (0.5, m.mid, 0.0), (1.0, 0x000000, 0.32)]);
        g.pop_shape();
        // The web's groove a step inside the teeth, its lip lit at the upper left.
        let web = r - 0.8 * gear.module;
        g.stroke_round(rect(cx - web, cy - web, 2.0 * web, 2.0 * web), web, 0x000000, 0.3, 0.9);
        let lip = web + 0.6;
        let arc: Vec<(f32, f32)> = (0..=12).map(|k| polar(cx, cy, lip, 170.0 + k as f32 * 9.0)).collect();
        for w in arc.windows(2) {
            g.line(w[0], w[1], mix(m.hi, 0xFFFFFF, 0.3), 0.55, 0.8);
        }
    }
}

// ------------------------------------------------------------------ the pawl

// ------------------------------------------------------------------ rings

/// A segmented ring: `segments` dashes round `r`, `width` thick, every other
/// gap as long as a dash, in `rgb`. Turned by a loop in held steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ring {
    pub centre: (f32, f32),
    pub r: f32,
    pub segments: u16,
    pub width: f32,
}

impl Ring {
    pub(crate) fn rect(&self) -> Rect {
        let r = self.r + self.width;
        Rect::new(self.centre.0 - r, self.centre.1 - r, 2.0 * r, 2.0 * r)
    }

    pub(crate) fn draw(&self, g: &Gfx, rgb: u32, alpha: f32) {
        let (cx, cy) = self.centre;
        let each = 360.0 / f32::from(self.segments);
        for k in 0..self.segments {
            let a0 = f32::from(k) * each;
            let n = 6;
            for i in 0..n {
                let (b0, b1) = (a0 + each * 0.6 * i as f32 / n as f32, a0 + each * 0.6 * (i + 1) as f32 / n as f32);
                g.line(polar(cx, cy, self.r, b0), polar(cx, cy, self.r, b1), rgb, alpha, self.width);
            }
        }
    }

    /// Drawn with an index: one segment, at the top, longer and thicker in
    /// `index`, the rest in `rgb` a little dimmer, so a turn shows against the
    /// face's ticks: at rest, in a blip and in its loop.
    pub(crate) fn draw_indexed(&self, g: &Gfx, rgb: u32, alpha: f32, index: u32) {
        let (cx, cy) = self.centre;
        let each = 360.0 / f32::from(self.segments);
        for k in 1..self.segments {
            let a0 = -90.0 + f32::from(k) * each - each * 0.3;
            let n = 6;
            for i in 0..n {
                let (b0, b1) = (a0 + each * 0.6 * i as f32 / n as f32, a0 + each * 0.6 * (i + 1) as f32 / n as f32);
                g.line(polar(cx, cy, self.r, b0), polar(cx, cy, self.r, b1), rgb, alpha * 0.55, self.width);
            }
        }
        // The index: the top segment, 0.9 of its share long, a DIP thicker.
        let n = 8;
        for i in 0..n {
            let (b0, b1) = (-90.0 - each * 0.45 + each * 0.9 * i as f32 / n as f32, -90.0 - each * 0.45 + each * 0.9 * (i + 1) as f32 / n as f32);
            g.line(polar(cx, cy, self.r, b0), polar(cx, cy, self.r, b1), index, alpha, self.width + 1.0);
        }
    }
}

/// A ring's index colour: `accent` taken toward what reads on `ground`
/// until it stands 4.5:1 from it.
pub(crate) fn index_ink(accent: u32, ground: u32) -> u32 {
    let to = nightsky_theme::readable_on(ground);
    let (mut out, mut by) = (accent, 0.0);
    while nightsky_theme::contrast(out, ground) < 4.5 && by < 1.0 {
        by += 0.05;
        out = nightsky_theme::mix(accent, to, by);
    }
    out
}

/// The bezel's face that doesn't turn: 12 ticks round `r` and a hub.
pub(crate) fn bezel_face(g: &Gfx, m: &Metal, centre: (f32, f32), r: f32) {
    let (cx, cy) = centre;
    for k in 0..12 {
        let a = k as f32 * 30.0;
        g.line(polar(cx, cy, r - 2.6, a), polar(cx, cy, r, a), m.rim, 0.8, 1.0);
    }
    g.circle(cx, cy, 2.8, m.deep, 1.0);
    g.circle(cx, cy, 1.2, m.accent, 1.0);
}

// ------------------------------------------------------------------ shutters

// ------------------------------------------------------------------ pistons

/// A two-stage piston from `from` to `to` (DIPs on the sheet), `thick` tall:
/// a barrel at `from`, its stages telescoping out toward `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piston {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub thick: f32,
}

impl Piston {
    /// The box it can reach, fully out, with its eyes.
    pub(crate) fn rect(&self) -> Rect {
        let pad = self.thick / 2.0 + 3.5;
        let (x0, x1) = (self.from.0.min(self.to.0), self.from.0.max(self.to.0));
        let (y0, y1) = (self.from.1.min(self.to.1), self.from.1.max(self.to.1));
        Rect::new(x0 - pad, y0 - pad, x1 - x0 + 2.0 * pad, y1 - y0 + 2.0 * pad)
    }

    /// Drawn `out` of the way extended (0 home, 1 out; more on an overshoot):
    /// the barrel 15 long, stage one 0.56 and stage two 0.36 of its
    /// thickness, sharing the rest 55 / 45, eyes at both ends, and the seal
    /// at the barrel's mouth, brighter while it breathes (`seal` 0.5 at rest).
    pub(crate) fn draw(&self, g: &Gfx, m: &Metal, out: f32, seal: f32) {
        self.draw_breathing(g, m, out, seal, 0.0);
    }

    /// Drawn as `draw` does, its stage joint `joint` DIPs further out (the idle
    /// breath): stage one longer, stage two shorter, both ends where they were.
    pub(crate) fn draw_breathing(&self, g: &Gfx, m: &Metal, out: f32, seal: f32, joint: f32) {
        self.draw_split(g, m, out, seal, joint, (true, true));
    }

    /// Its barrel (with its seal and the eye at its foot) and its rod (both
    /// stages and the eye at its end), either or both (a strut's rod is a
    /// sprite of its own, so it can run out of the barrel).
    pub(crate) fn draw_split(&self, g: &Gfx, m: &Metal, out: f32, seal: f32, joint: f32, (barrel_too, rod_too): (bool, bool)) {
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (ux, uy) = (dx / len, dy / len);
        let at = |d: f32| (self.from.0 + ux * d, self.from.1 + uy * d);
        let barrel = 15.0f32.min(len * 0.5);
        let reach = (len - barrel) * out.max(0.0);
        let one = barrel + reach * 0.55 + joint;
        let two = barrel + reach;
        let bar = |a: f32, b: f32, thick: f32, rgb: u32| {
            let (p, q) = (at(a), at(b));
            g.line(p, q, m.edge, 1.0, thick + 1.4);
            g.line(p, q, rgb, 1.0, thick);
        };
        let eye = |end: (f32, f32)| {
            g.circle(end.0, end.1, 3.0, m.deep, 1.0);
            g.circle(end.0, end.1, 1.4, m.rim, 1.0);
        };
        if rod_too {
            bar(one - 2.0, two, self.thick * 0.36, m.hi);
            bar(barrel - 2.0, one, self.thick * 0.56, m.mid);
        }
        if barrel_too {
            bar(0.0, barrel, self.thick, m.lo);
            // The seal at the barrel's mouth.
            let (p, q) = (at(barrel - 1.6), at(barrel));
            g.line(p, q, m.accent, seal.clamp(0.0, 1.0), self.thick + 0.6);
            eye(at(0.0));
        }
        if rod_too {
            eye(at(two));
        }
    }
}

// ------------------------------------------------------------------ restraints

/// A bolt's lamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Lamp {
    Lock,
    Free,
}

/// A bolt head of radius 4 at `centre`, its slot across: the sprite turns
/// a quarter and shrinks to 0.58 as it lets go (no words: the slot's turn
/// and the lamp's colour say it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bolt {
    pub centre: (f32, f32),
}

/// How far a freed bolt shrinks as it retracts.
pub(crate) const RETRACTED: f32 = 0.58;

impl Bolt {
    pub(crate) fn rect(&self) -> Rect {
        Rect::new(self.centre.0 - 5.5, self.centre.1 - 5.5, 11.0, 11.0)
    }

    pub(crate) fn draw(&self, g: &Gfx, m: &Metal) {
        let (cx, cy) = self.centre;
        if let Some(hex) = g.polygon(&(0..6).map(|k| polar(cx, cy, 4.2, 30.0 + k as f32 * 60.0)).collect::<Vec<_>>()) {
            g.fill(&hex, m.mid, 1.0);
            g.stroke(&hex, m.rim, 1.0, 0.9);
        }
        g.circle(cx, cy, 3.0, m.lo, 1.0);
        g.line((cx - 2.8, cy), (cx + 2.8, cy), m.deep, 1.0, 1.4);
    }

    /// The bolt with its lamp lit in its middle (it turns with the head and
    /// stays where it is): LOCK or FREE in the theme's lamp colours.
    pub(crate) fn draw_lit(&self, g: &Gfx, m: &Metal, lamp: Lamp) {
        self.draw(g, m);
        let rgb = if lamp == Lamp::Lock { m.lock } else { m.free };
        g.circle(self.centre.0, self.centre.1, 1.7, rgb, 1.0);
    }

    /// Its look, `freed` of the way let go (0 locked, 1 free): a quarter turn,
    /// then shrunk as it retracts.
    pub(crate) fn look(freed: f32) -> Look {
        let f = freed.clamp(0.0, 1.0);
        let turn = 90.0 * (f / 0.6).min(1.0);
        let shrink = 1.0 - (1.0 - RETRACTED) * ((f - 0.6) / 0.4).clamp(0.0, 1.0);
        Look { turn, scale: shrink, ..Look::default() }
    }
}

// ------------------------------------------------------------------ flaps and drums

/// Which part of a flap cell is drawn: all of it, or one half (a leaf).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Half {
    Whole,
    Top,
    Bottom,
}

/// The theme's italic read-outs are DirectWrite's oblique: each row of a
/// glyph moves right by `SLANT` for every DIP it stands above the baseline,
/// which lies `BASELINE` × the size below its box's middle (both measured).
pub(crate) const SLANT: f32 = 0.34;
pub(crate) const BASELINE: f32 = 0.36;

/// How far right of upright a cell `at` holding digits `size` tall, slanted
/// by `skew`, stands at `y`, so it leans with its digit.
pub(crate) fn lean_at(at: Rect, size: f32, skew: f32, y: f32) -> f32 {
    skew * (at.y + at.h / 2.0 + BASELINE * size - y)
}

/// The box of rows `y0` to `y1` of that cell, slanted.
pub(crate) fn slanted_box(at: Rect, size: f32, skew: f32, y0: f32, y1: f32) -> Rect {
    let (a, b) = (lean_at(at, size, skew, y0), lean_at(at, size, skew, y1));
    Rect::new(at.x + a.min(b), y0, at.w + (a - b).abs(), y1 - y0)
}

/// A flap cell as [`flap`] draws it, its digit in `ink` (taken toward
/// what reads on the cell until it does). The hinge is a seam between the
/// cell's two leaves, not a line across the digit.
/// With `skew` (an italic face's [`SLANT`]) the cell leans with its digit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn flap_in(g: &Gfx, m: &Metal, at: Rect, text: &str, face: Type, half: Half, ink: u32, skew: f32) {
    let mid = at.y + at.h / 2.0;
    // Its rows, as wide as the lean takes them.
    let (y0, y1) = match half {
        Half::Whole => (at.y, at.bottom()),
        Half::Top => (at.y, mid),
        Half::Bottom => (mid, at.bottom()),
    };
    let reach = skew.abs() * at.h + 1.0;
    g.push_clip(rect(at.x - reach, y0, at.w + 2.0 * reach, y1 - y0));
    let leaf = at.h / 2.0 - SEAM / 2.0;
    if skew == 0.0 {
        g.fill_round(rect(at.x, at.y, at.w, leaf), 2.0, m.cell, 1.0);
        g.fill_round(rect(at.x, mid + SEAM / 2.0, at.w, leaf), 2.0, m.cell, 1.0);
    } else {
        let lean = |y: f32| lean_at(at, face.size, skew, y);
        let quad = |a: f32, b: f32| [(at.x + lean(a), a), (at.right() + lean(a), a), (at.right() + lean(b), b), (at.x + lean(b), b)];
        g.fill_quads(&[quad(at.y, at.y + leaf), quad(mid + SEAM / 2.0, at.bottom())], m.cell, 1.0);
    }
    words(g, text, face, at, on_cell(ink, m.cell), 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    g.pop_clip();
}

/// The seam between a flap cell's leaves, its hinge.
const SEAM: f32 = 1.0;

/// `ink` taken toward what reads on `cell` until it stands 4.5:1 from it
/// (3:1 for large digits, with the haze's share on top). As it was where it
/// already does.
pub(crate) fn on_cell(ink: u32, cell: u32) -> u32 {
    let to = nightsky_theme::readable_on(cell);
    let mut out = ink;
    let mut by = 0.0;
    while contrast(out, cell) < 4.5 && by < 1.0 {
        by += 0.05;
        out = mix(ink, to, by);
    }
    out
}

/// How a row of flap cells is laid out: each digit a cell `cell` wide, a
/// colon (or a sign) `narrow` wide with no cell, `gap` between, `h` tall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cells {
    pub cell: f32,
    pub narrow: f32,
    pub gap: f32,
    pub h: f32,
    /// The digits' size, and how far their cells lean ([`SLANT`] for an
    /// italic face, else 0).
    pub size: f32,
    pub skew: f32,
}

impl Cells {
    /// Cells for digits `size` DIPs tall in a read-out, near the mockup's
    /// (15 in 11 x 21 cells, 50 in 36 x 67): a cell holds its digit's whole
    /// line, and a colon or a sign stands in its own width.
    pub(crate) fn for_digits(size: f32) -> Cells {
        Cells { cell: (size * 0.72).round(), narrow: (size * 0.6).ceil(), gap: if size >= 30.0 { 2.0 } else { 1.0 }, h: (size * 1.34).ceil(), size, skew: 0.0 }
    }

    /// The same cells leaning with an italic face's digits.
    pub(crate) fn slanted(self) -> Cells {
        Cells { skew: SLANT, ..self }
    }

    /// How far a cell's top and its foot stand right of upright.
    fn leans(&self) -> (f32, f32) {
        let at = Rect::new(0.0, 0.0, 1.0, self.h);
        (lean_at(at, self.size, self.skew, 0.0), lean_at(at, self.size, self.skew, self.h))
    }

    /// How wide `text` lays out, its lean included.
    pub(crate) fn width(&self, text: &str) -> f32 {
        let n = text.chars().count() as f32;
        let (top, foot) = self.leans();
        text.chars().map(|c| if c.is_ascii_digit() { self.cell } else { self.narrow }).sum::<f32>() + self.gap * (n - 1.0).max(0.0) + (top - foot).abs()
    }

    /// Each character of `text` and its cell (upright: a slanted cell leans
    /// from it), from `x` (its left; or, with `right`, its right) at `y`:
    /// the row, lean and all, starts (or ends) there.
    pub(crate) fn lay(&self, text: &str, x: f32, y: f32, right: bool) -> Vec<(char, Rect)> {
        let (top, foot) = self.leans();
        // On whole DIPs, inside the room: the cells are whole DIPs wide.
        let mut at = if right { (x - self.width(text) - top.min(foot)).floor() } else { (x - top.min(foot)).ceil() };
        text.chars()
            .map(|c| {
                let w = if c.is_ascii_digit() { self.cell } else { self.narrow };
                let r = Rect::new(at.round(), y, w, self.h);
                at += w + self.gap;
                (c, r)
            })
            .collect()
    }
}

/// A read-out of flap cells: each digit in its cell with its hinge, other
/// characters (a colon, a sign) plain between them, all in `ink`.
pub(crate) fn flap_row(g: &Gfx, m: &Metal, cells: &[(char, Rect)], face: Type, ink: u32, skew: f32) {
    for (c, at) in cells {
        if c.is_ascii_digit() {
            flap_in(g, m, *at, &c.to_string(), face, Half::Whole, ink, skew);
        } else {
            words(g, &c.to_string(), face, *at, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }
}

/// A flip's leaves: the old digit's top half folds down to the hinge (its foot
/// stays on the hinge as it goes), `t` 0 to 1; `h` is the leaf's own height,
/// half its cell's.
pub(crate) fn fall_look(h: f32, t: f32) -> Look {
    let t = t.clamp(0.0, 1.0);
    Look { sy: 1.0 - t, dy: t * h / 2.0, ..Look::default() }
}

/// ...and its bottom half is covered from the hinge down as the new one
/// lands: cut away from its top, `t` 0 to 1.
pub(crate) fn land_look(h: f32, t: f32) -> Look {
    Look { clip: (0.0, h * t.clamp(0.0, 1.0), 0.0, 0.0), ..Look::default() }
}

/// An odometer's roll, `t` 0 to 1, as two cell-sized leaves so no sprite
/// reaches past its cell: the old digit goes up out of its cell, cut at the
/// cell's top as it goes...
pub(crate) fn roll_out_look(h: f32, t: f32) -> Look {
    let t = t.clamp(0.0, 1.0);
    Look { dy: -t * h, clip: (0.0, t * h, 0.0, 0.0), ..Look::default() }
}

/// ...and the new one comes up into it from below, cut at the cell's foot.
pub(crate) fn roll_in_look(h: f32, t: f32) -> Look {
    let t = t.clamp(0.0, 1.0);
    Look { dy: (1.0 - t) * h, clip: (0.0, 0.0, 0.0, (1.0 - t) * h), ..Look::default() }
}

// ------------------------------------------------------------------ instruments

/// A needle gauge: an arc of `r` from −200° to +20° about `centre`, 9 ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gauge {
    pub centre: (f32, f32),
    pub r: f32,
}

/// The gauge's sweep: from, to (degrees).
pub(crate) const GAUGE_ARC: (f32, f32) = (-200.0, 20.0);

impl Gauge {
    /// The face, which doesn't move: drawn into its station's own picture.
    pub(crate) fn face(&self, g: &Gfx, m: &Metal) {
        let (cx, cy) = self.centre;
        let (a0, a1) = GAUGE_ARC;
        let n = 40;
        for i in 0..n {
            let (b0, b1) = (a0 + (a1 - a0) * i as f32 / n as f32, a0 + (a1 - a0) * (i + 1) as f32 / n as f32);
            g.line(polar(cx, cy, self.r, b0), polar(cx, cy, self.r, b1), m.rim, 0.9, 1.2);
        }
        for k in 0..9 {
            let a = a0 + (a1 - a0) * k as f32 / 8.0;
            g.line(polar(cx, cy, self.r - 4.0, a), polar(cx, cy, self.r, a), m.rim, 1.0, 1.0);
        }
    }

    /// The needle's sprite, square about the pivot.
    pub(crate) fn needle_rect(&self) -> Rect {
        let r = self.r - 2.0;
        Rect::new(self.centre.0 - r, self.centre.1 - r, 2.0 * r, 2.0 * r)
    }

    /// The needle, drawn pointing along 0° (its look turns it to its value).
    pub(crate) fn needle(&self, g: &Gfx, m: &Metal) {
        let (cx, cy) = self.centre;
        g.line((cx - 3.0, cy), (cx + self.r - 3.0, cy), m.accent, 1.0, 2.0);
        g.circle(cx, cy, 2.6, m.deep, 1.0);
        g.circle(cx, cy, 1.2, m.accent, 1.0);
    }

    /// The needle's turn for `value` (0 to 1; past it on an overshoot).
    pub(crate) fn needle_turn(value: f32) -> f32 {
        GAUGE_ARC.0 + (GAUGE_ARC.1 - GAUGE_ARC.0) * value
    }
}

/// The radar: rings at 0.66 and 0.33 of `r`, with no blips of its own: what
/// holds it marks the real ones. Its sweep is another sprite (`sweep`), turning
/// once per act and gone at rest.
pub(crate) fn radar_face(g: &Gfx, m: &Metal, centre: (f32, f32), r: f32) {
    for k in [1.0, 0.66, 0.33] {
        Ring { centre, r: r * k, segments: 24, width: 1.0 }.draw(g, m.rim, 0.6);
    }
}

/// The sweep: five wedges of 12° fading behind its leading edge at 0°.
pub(crate) fn sweep(g: &Gfx, m: &Metal, centre: (f32, f32), r: f32) {
    let (cx, cy) = centre;
    for k in 0..5 {
        let (a0, a1) = (-12.0 * (k + 1) as f32, -12.0 * k as f32);
        let wedge = [(cx, cy), polar(cx, cy, r, a0), polar(cx, cy, r, (a0 + a1) / 2.0), polar(cx, cy, r, a1)];
        if let Some(shape) = g.polygon(&wedge) {
            g.fill(&shape, m.accent, 0.5 - 0.09 * k as f32);
        }
    }
}

/// A piston seal's light at rest.
pub(crate) const SEAL: f32 = 0.5;

#[cfg(test)]
mod tests {
    use super::*;

    /// The mockup's left corner train: C (12) at the pylon top, I (16) at
    /// 200° from it, K (24) at 202° from I, module 2.2.
    fn left_train() -> [Gear; 3] {
        let c = Gear::driver(12, 2.2, (340.0, 539.0), 0.0, true);
        let i = c.meshed(16, 200.0);
        let k = i.meshed(24, 202.0);
        [c, i, k]
    }

    /// Degrees from `a`'s centre to `b`'s.
    fn towards(a: &Gear, b: &Gear) -> f32 {
        (b.centre.1 - a.centre.1).atan2(b.centre.0 - a.centre.0).to_degrees()
    }

    #[test]
    fn a_train_stands_where_the_mockup_has_it() {
        let [c, i, k] = left_train();
        let close = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01;
        assert!(close(i.centre, (311.06, 528.47)), "I at {:?}", i.centre);
        assert!(close(k.centre, (270.26, 511.98)), "K at {:?}", k.centre);
        // Pitch radii and tips, as the mockup lists them.
        assert!((c.pitch() - 13.2).abs() < 1e-4 && (c.tip() - 15.29).abs() < 1e-4);
        assert!((i.pitch() - 17.6).abs() < 1e-4 && (k.pitch() - 26.4).abs() < 1e-4);
        // The mockup's phases are the same mesh, a whole number of teeth apart.
        for (gear, theirs) in [(i, -88.75f32), (k, -16.667)] {
            let teeth = (gear.phase - theirs) / gear.step();
            assert!((teeth - teeth.round()).abs() < 1e-3, "{} against the mockup's {theirs}: {teeth} teeth apart", gear.phase);
        }
    }

    #[test]
    fn meshed_gears_sit_at_the_sum_of_their_pitch_radii_and_turn_one_tooth_a_click_opposite_ways() {
        let [c, i, k] = left_train();
        for (a, b) in [(c, i), (i, k)] {
            let d = ((b.centre.0 - a.centre.0).powi(2) + (b.centre.1 - a.centre.1).powi(2)).sqrt();
            assert!((d - (a.pitch() + b.pitch())).abs() < 0.01, "{d}");
            assert!((b.rate.abs() - b.step()).abs() < 1e-4, "one of its own teeth a click");
            assert!(a.rate.signum() != b.rate.signum(), "the other way");
        }
    }

    /// The mesh rule: a tooth of one on the line of centres always faces a
    /// gap of the other (their tooth fractions there add to a half), at
    /// every shaft angle.
    #[test]
    fn a_tooth_on_the_line_of_centres_always_faces_a_gap() {
        let [c, i, k] = left_train();
        let right_c = Gear::driver(12, 2.2, (900.0, 539.0), 7.0, false);
        let right_i = right_c.meshed(16, -20.0);
        let ends = Gear::driver(12, 2.2, (334.0, 690.0), 0.0, true);
        let other_end = ends.meshed(10, 35.0);
        for (a, b) in [(c, i), (i, k), (right_c, right_i), (ends, other_end)] {
            let (ab, ba) = (towards(&a, &b), towards(&b, &a));
            for n in 0..=200 {
                let u = n as f32 * 0.05;
                let fa = ((ab - a.angle(u)) / a.step()).rem_euclid(1.0);
                let fb = ((ba - b.angle(u)) / b.step()).rem_euclid(1.0);
                let sum = (fa + fb).rem_euclid(1.0);
                assert!((sum - 0.5).abs() < 1e-3, "u {u}: {fa} + {fb}");
            }
        }
    }

    /// Teeth never overlap at any shaft angle, and they do engage: some of
    /// one's outline always reaches inside the other's tip circle.
    #[test]
    fn meshed_teeth_never_overlap_and_always_engage() {
        let [c, i, k] = left_train();
        for (a, b) in [(c, i), (i, k)] {
            for n in 0..240 {
                let u = n as f32 / 240.0 * 2.0;
                let (aa, ab) = (a.angle(u), b.angle(u));
                let mut deepest = f32::MAX;
                for j in 0..1440 {
                    let deg = j as f32 * 0.25;
                    let r = a.outline_r(deg, aa);
                    let (x, y) = polar(a.centre.0, a.centre.1, r, deg);
                    let (dx, dy) = (x - b.centre.0, y - b.centre.1);
                    let d = (dx * dx + dy * dy).sqrt();
                    let at_b = dy.atan2(dx).to_degrees();
                    let room = d - b.outline_r(at_b, ab);
                    assert!(room > -0.02, "u {u}: a's outline at {deg}° lies {room} inside b");
                    deepest = deepest.min(d - b.tip());
                }
                assert!(deepest < -0.5 * a.module, "u {u}: engaged ({deepest})");
            }
        }
    }

    #[test]
    fn a_bolt_turns_a_quarter_then_retracts() {
        assert_eq!(Bolt::look(0.0), Look::default());
        assert_eq!(Bolt::look(0.6).turn, 90.0);
        assert_eq!(Bolt::look(0.6).scale, 1.0);
        assert!((Bolt::look(1.0).scale - RETRACTED).abs() < 1e-6);
    }

    #[test]
    fn a_flip_folds_the_old_top_to_the_hinge_and_covers_the_old_bottom() {
        // The top half's foot stays on the hinge (its middle at h/4 over it, scaled).
        for t in [0.0, 0.3, 0.7, 1.0] {
            let l = fall_look(11.0, t);
            let foot = 11.0 / 2.0 + 11.0 / 2.0 * l.sy + l.dy;
            assert!((foot - 11.0).abs() < 1e-4, "t {t}: its foot at {foot}");
        }
        assert_eq!(fall_look(11.0, 1.0).sy, 0.0);
        assert_eq!(land_look(11.0, 1.0).clip.1, 11.0);
        // A roll: the old digit's top edge and the new one's foot keep to the cell.
        for t in [0.0f32, 0.4, 1.0] {
            let (o, n) = (roll_out_look(20.0, t), roll_in_look(20.0, t));
            assert!((o.dy + o.clip.1).abs() < 1e-4 && (20.0 + n.dy - n.clip.3 - 20.0).abs() < 1e-4);
        }
        // Cells: digits in cells, a colon narrow, laid from the right.
        let c = Cells::for_digits(15.0);
        let laid = c.lay("14:32", 100.0, 0.0, true);
        assert_eq!(laid.len(), 5);
        assert!((laid[4].1.right() - 100.0).abs() < 1.0 && laid[2].1.w < laid[0].1.w);
    }

    #[test]
    fn a_needle_sweeps_its_arc() {
        assert_eq!(Gauge::needle_turn(0.0), -200.0);
        assert_eq!(Gauge::needle_turn(1.0), 20.0);
    }

    /// Every built-in theme's machine shows: its rim stands 3:1 or better
    /// against the glass, the screens and the plates in shadow, dark and
    /// light; Bridge, Washi and Sortie keep the mockup's metal.
    #[test]
    fn every_themes_machine_has_a_silhouette_that_shows() {
        let mut failures = Vec::new();
        for pack in nightsky_theme::builtins() {
            let id = pack.id.as_str();
            for &mode in &pack.modes {
                let t = nightsky_theme::resolve_for(id, &[], mode).0;
                let m = Metal::of(&t);
                let least = if Metal::dark(&t) { SILHOUETTE_DARK } else { SILHOUETTE };
                for back in behind(&t) {
                    let c = contrast(m.rim, back);
                    if c < least {
                        failures.push(format!("{id} {mode:?}: rim {:06X} on {back:06X} is {c:.2}", m.rim));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
        let washi = Metal::of(&nightsky_theme::resolve_for("washi", &[], nightsky_theme::Mode::Light).0);
        assert_eq!((washi.mid, washi.paper.map(|p| p.0)), (0xC9A24E, Some(0xF6EFDD)), "Washi keeps brass and paper");
        let bridge = Metal::of(&nightsky_theme::resolve_for("bridge", &[], nightsky_theme::Mode::Dark).0);
        // Bridge: the mockup's gunmetal, its face lifted halfway to its highlight to read on a dark sheet.
        assert_eq!((bridge.mid, bridge.lock, bridge.free), (mix(0x5B5E68, 0xA7A9B2, FACE_LIFT), 0xFF6A3D, 0x8CE0B0));
    }

    /// The pairs' plan: in open room the biggest pair; a station below cuts it
    /// back; mirrored, so the corners match; nothing hides more than half.
    #[test]
    fn the_trains_take_the_largest_room_both_corners_have() {
        let open = Room { over: vec![], keep_out: vec![], sheet_w: 1240.0 };
        let [l, r] = plan_trains([(340.0, 536.0), (900.0, 536.0)], [&open, &open]).unwrap();
        assert_eq!((l.len(), r.len()), (2, 2), "a pair in each corner, never three");
        assert_eq!(l[0].module, 4.8, "in open room, the biggest");
        assert!((l[1].centre.0 - 340.0 + (r[1].centre.0 - 900.0)).abs() < 1e-3, "mirrored");
        // Words just under the band, and the main screen over the top: smaller, still clear and visible.
        let tight = Room { over: vec![Rect::new(250.0, 50.0, 740.0, 468.0)], keep_out: vec![Rect::new(14.0, 554.0, 1212.0, 160.0)], sheet_w: 1240.0 };
        let [l, r] = plan_trains([(340.0, 536.0), (900.0, 536.0)], [&tight, &tight]).unwrap();
        for g in l.iter().chain(&r) {
            assert!(tight.holds(g), "{g:?}");
            assert!(tight.hidden(g) <= HIDDEN_MOST);
        }
        assert!(l[0].module < 4.8, "cut back to the room");
        // No room at all: none.
        let none = Room { over: vec![], keep_out: vec![Rect::new(0.0, 0.0, 1240.0, 720.0)], sheet_w: 1240.0 };
        assert!(plan_trains([(340.0, 536.0), (900.0, 536.0)], [&none, &none]).is_none());
    }
}
