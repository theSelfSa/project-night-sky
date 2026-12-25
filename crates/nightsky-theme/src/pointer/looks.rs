//! The eight pointer designs. Each has its own arrow, hand, text bar, resize
//! head and busy animation; the smaller pointers are built from those parts, so
//! a design only has to be drawn once. Colours come from the theme, so a custom
//! theme gets the shapes it picks in its own colours.
//!
//! Every pointer pairs a bright part with a dark one, because it has to stay
//! visible over any window: that is what the rim is for.

use std::f32::consts::TAU;

use super::canvas::Canvas;
use crate::catalog::{PointerStyle, Theme};
use crate::colour::mix;

/// How a design is finished.
struct Ink {
    body: u32,
    facet: u32,
    trim: u32,
    mark: u32,
    rim: u32,
    /// Soft shadow under it. Flat designs go without.
    shadow: bool,
}

fn ink(style: PointerStyle, t: &Theme) -> Ink {
    use PointerStyle::*;
    match style {
        Brush => Ink { body: t.ink, facet: t.soft, trim: t.ink, mark: t.signal, rim: t.panel, shadow: true },
        Blade => Ink { body: t.plate_shade, facet: t.plate_lit, trim: t.ink, mark: t.signal, rim: t.ink, shadow: true },
        Wire => Ink { body: t.screen, facet: t.signal, trim: t.signal, mark: t.accent, rim: t.outline, shadow: false },
        Neon => Ink { body: t.signal, facet: t.hot_line, trim: t.accent, mark: t.accent, rim: t.outline, shadow: true },
        Armour => Ink { body: t.plate_lit, facet: t.plate_shade, trim: t.accent, mark: t.signal, rim: t.outline, shadow: true },
        Launch => Ink { body: t.plate_lit, facet: t.plate_shade, trim: t.accent, mark: t.signal, rim: t.outline, shadow: true },
        Console => Ink { body: t.tone_a, facet: t.tone_b, trim: t.tone_c, mark: t.tone_c, rim: t.screen_contrast(), shadow: false },
        Fin => {
            let (body, facet) = if crate::luminance(t.plate_lit) > crate::luminance(t.hot_lit) { (t.plate_lit, t.hot_lit) } else { (t.hot_lit, t.plate_lit) };
            Ink { body, facet, trim: t.hazard_gold(), mark: t.signal, rim: t.outline, shadow: true }
        }
    }
}

impl Theme {
    /// Console's rim: black round blocks by night, dark ink by day.
    fn screen_contrast(&self) -> u32 {
        self.outline
    }

    /// Mobile Suit's gold.
    fn hazard_gold(&self) -> u32 {
        if crate::luminance(self.hazard) > 0.3 { self.hazard } else { self.accent }
    }
}

/// Grows the rim and lays the shadow. The last step of every pointer.
fn finish(c: &mut Canvas, ink: &Ink) {
    let px = (c.scale().round() as usize).max(1);
    c.rim(px, ink.rim);
    if ink.shadow {
        c.shadow(0.6, 0.9, 1.0, 0.35);
    }
}

// The arrow: tip at (2, 2).

fn arrow(style: PointerStyle, c: &mut Canvas, i: &Ink, t: &Theme) {
    use PointerStyle::*;
    match style {
        Brush => {
            // One stroke of a loaded brush, drying out at the tail.
            let stroke = c.path("M2 2 C3 9 3.2 17 2.2 26 C4.5 22.8 6.8 20.4 9.6 18.8 C12.6 17.6 15.6 17.2 20 17.6 C14 12.4 8 7.4 2 2 Z");
            c.fill(&stroke, i.body);
            let dry = c.stroke("M4.2 22.5 L7.4 18.6", 0.5);
            c.erase(&dry);
            let seal = c.path("M5 13 H8.2 V16.2 H5 Z");
            c.fill(&seal, i.mark);
        }
        Blade => {
            // A chiselled dart: a lit face and a dark one, split down its length.
            let left = c.path("M2 2 V25 L8 19 Z");
            c.fill(&left, i.facet);
            let right = c.path("M2 2 L8 19 H19 Z");
            c.fill(&right, i.body);
            let tick = c.path("M8 19 L6 21 H10.5 L12.5 19 Z");
            c.fill(&tick, i.mark);
        }
        Wire => {
            // Only the wireframe, with the screen showing through.
            let hull = c.path("M2 2 V23 L7 18 H18 Z");
            c.fill_alpha(&hull, i.body, 0.72);
            let wire = c.stroke("M2 2 V23 L7 18 H18 Z M2 2 L18 18", 1.3);
            c.fill(&wire, i.trim);
            for (y, w) in [(9.0f32, 4.0f32), (12.0, 6.5), (15.0, 9.0)] {
                let scan = c.path(&format!("M3.5 {y} h{w} v1 h-{w} Z"));
                c.fill_alpha(&scan, i.trim, 0.45);
            }
            let bracket = c.stroke("M21 22 V25.5 H17.5", 1.3);
            c.fill(&bracket, i.mark);
        }
        Neon => {
            // Thrown forward, with the sign's second colour slipping off behind it.
            let shape = "M2 2 L4.6 25 L10 19 L20.5 17.5 Z";
            c.save();
            c.translate(2.4, 1.6);
            let ghost = c.path(shape);
            c.fill(&ghost, i.trim);
            c.restore();
            let body = c.path(shape);
            c.fill(&body, i.body);
            let glint = c.stroke("M3.7 6 L5.3 20", 1.0);
            c.fill(&glint, i.facet);
            let streaks = c.stroke("M11.5 24.5 L15 28 M16.5 22.5 L22.5 28.5", 1.1);
            c.fill(&streaks, i.trim);
        }
        Armour => {
            // Hot-rod plate with gold along its edges and a small lit reactor.
            let hull = c.path("M2 2 V24 L7.5 19 L11 26.5 L15 24.5 L11.8 18 H19 Z");
            c.fill(&hull, i.body);
            let dark = c.path("M2 2 L11.8 18 H19 Z");
            c.fill(&dark, i.facet);
            let gold = c.stroke("M2.7 4.5 V21.5 M4.5 3.8 L16.8 17.2", 1.1);
            c.fill(&gold, i.trim);
            let lens = c.disc((6.6, 15.2), 2.1);
            c.fill(&lens, mix(t.signal, 0xFFFFFF, 0.7));
            let glow = c.arc((6.6, 15.2), 2.2, 0.0, 360.0, 0.9, 0.9);
            c.fill(&glow, i.mark);
        }
        Launch => {
            // A chamfered armour slab, green on its leading edge, a warning band at its tail.
            let hull = c.path("M2 2 V19 L6 24 L10 20 H15 L20 15 Z");
            c.fill(&hull, i.body);
            let shade = c.path("M2 2 L10 20 H15 L20 15 Z");
            c.fill(&shade, i.facet);
            let edge = c.stroke("M2.8 4.6 L17.8 15.2", 1.5);
            c.fill(&edge, i.trim);
            let side = c.stroke("M2.8 4.6 V15", 1.1);
            c.fill(&side, i.trim);
            let band = c.path("M2 16 L8.5 16 L10.5 20 L6 24 L2 19 Z");
            c.fill(&band, i.mark);
            let cut = c.stroke("M2 18.7 L8 18.7", 0.8);
            c.fill(&cut, t.outline);
        }
        Console => {
            // Three flat blocks of a console, rounded, with the gaps left open.
            let round = |c: &Canvas, d: &str| {
                let mut s = c.path(d);
                s.extend(c.stroke(d, 1.2));
                s
            };
            let head = round(c, "M3 3.5 V11 H10.4 Z");
            c.fill(&head, i.body);
            let mid = round(c, "M3 13.6 H13 L18 18.6 H3 Z");
            c.fill(&mid, i.facet);
            let tail = round(c, "M3 21.2 H6.6 L3 24.8 Z");
            c.fill(&tail, i.trim);
        }
        Fin => {
            // A crest: white armour, a chest block and a gold fin.
            let hull = c.path("M2 2 V25 L9 20 L15.5 25 L13.5 18 H20 Z");
            c.fill(&hull, i.body);
            let chest = c.path("M2 2 L9 20 L13.5 18 Z");
            c.fill(&chest, i.facet);
            let fin = c.path("M2 25 L9 20 L15.5 25 L13 18.8 L9 17.4 L2.8 21.4 Z");
            c.fill(&fin, i.trim);
            let line = c.stroke("M2 2 L9 20", 0.55);
            c.fill(&line, t.outline);
            let sensor = c.stroke("M3.4 11 L3.4 15", 1.1);
            c.fill(&sensor, i.mark);
        }
    }
}

/// The body of the pointing hand, tip of the finger at (11, 2).
fn hand(style: PointerStyle, c: &mut Canvas, i: &Ink, t: &Theme) {
    use PointerStyle::*;
    const GAUNTLET: &str = "M9 3.5 L10.5 2 H12 L13.5 3.5 V12 L17 12.5 L21 13.5 L24.5 15.5 V22 L22 27 H12 L9 25 L4 18.5 V16.5 L5.5 15 L9 18 Z";
    const KNUCKLES: &str = "M17 12.5 V17.5 M21 13.5 V18.5";
    match style {
        Brush => {
            let body = c.path("M9 4 C9 1.4 13.4 1.4 13.4 4 C13.4 7 13.2 10 13.6 12.2 C17 11.6 21 12.6 24 15 C25.4 19 24.6 24 21.6 27.6 C17 28.2 13.4 28 11.2 27 C8.6 24 6.2 21 3.8 17.8 C3.2 15 6.4 14.2 9 18 C9 13 9 8 9 4 Z");
            c.fill(&body, i.body);
            let dry = c.stroke("M17 15 L17.2 19 M20.6 16 L20.8 20", 0.7);
            c.erase(&dry);
            let seal = c.path("M12 21 H15.2 V24.2 H12 Z");
            c.fill(&seal, i.mark);
        }
        Blade => {
            let body = c.path(GAUNTLET);
            c.fill(&body, i.body);
            let lit = c.path("M9 3.5 L10.5 2 H12 V25 L9 25 L4 18.5 V16.5 L5.5 15 L9 18 Z");
            c.fill(&lit, i.facet);
            let lines = c.stroke(KNUCKLES, 0.7);
            c.fill(&lines, i.trim);
            let tick = c.path("M14 23 H21 V25 H14 Z");
            c.fill(&tick, i.mark);
        }
        Wire => {
            let body = c.path(GAUNTLET);
            c.fill_alpha(&body, i.body, 0.72);
            let wire = c.stroke(&format!("{GAUNTLET} {KNUCKLES}"), 1.3);
            c.fill(&wire, i.trim);
            let pip = c.path("M13 21 H19 V23 H13 Z");
            c.fill(&pip, i.mark);
        }
        Neon => {
            c.save();
            c.translate(2.2, 1.4);
            let ghost = c.path(GAUNTLET);
            c.fill(&ghost, i.trim);
            c.restore();
            let body = c.path(GAUNTLET);
            c.fill(&body, i.body);
            let glint = c.stroke("M10.6 4.5 V15", 1.0);
            c.fill(&glint, i.facet);
            let lines = c.stroke(KNUCKLES, 0.7);
            c.fill(&lines, t.outline);
        }
        Armour => {
            let body = c.path(GAUNTLET);
            c.fill(&body, i.body);
            let cuff = c.path("M9.6 25 L12 27 H22 L23.4 24.2 H9.6 Z");
            c.fill(&cuff, i.trim);
            let knuckle = c.path("M13.5 12 L17 12.5 L21 13.5 L24.5 15.5 V18 H13.5 Z");
            c.fill(&knuckle, i.trim);
            let lines = c.stroke(KNUCKLES, 0.7);
            c.fill(&lines, i.facet);
            let lens = c.disc((16.5, 21.0), 2.0);
            c.fill(&lens, mix(t.signal, 0xFFFFFF, 0.6));
        }
        Launch => {
            let body = c.path(GAUNTLET);
            c.fill(&body, i.body);
            let band = c.path("M11 22 H24 L22 27 H12 Z");
            c.fill(&band, i.mark);
            let keyline = c.stroke(GAUNTLET, 0.9);
            c.fill(&keyline, i.trim);
            let tip = c.path("M9 3.5 L10.5 2 H12 L13.5 3.5 V8 H9 Z");
            c.fill(&tip, i.trim);
            let lines = c.stroke(KNUCKLES, 0.8);
            c.fill(&lines, i.trim);
        }
        Console => {
            let finger = c.stroke("M11.2 4 V15", 4.8);
            c.fill(&finger, i.body);
            let knuckles = c.stroke("M17 15.5 V17.5 M21.5 16.5 V18.5", 3.6);
            c.fill(&knuckles, i.trim);
            let palm = c.stroke("M8.5 22 H23", 7.5);
            c.fill(&palm, i.facet);
            let thumb = c.stroke("M4.8 16.6 L8 20", 3.2);
            c.fill(&thumb, i.body);
        }
        Fin => {
            let body = c.path(GAUNTLET);
            c.fill(&body, i.body);
            let wrist = c.path("M9.6 22 H24 L22 27 H12 Z");
            c.fill(&wrist, i.facet);
            let knuckle = c.path("M13.5 12 L17 12.5 L21 13.5 L24.5 15.5 V17 H13.5 Z");
            c.fill(&knuckle, i.trim);
            let lines = c.stroke(KNUCKLES, 0.55);
            c.fill(&lines, t.outline);
            let sensor = c.stroke("M11.2 5 V9", 1.0);
            c.fill(&sensor, i.mark);
        }
    }
}

/// The text bar, centred on (16, 16).
fn beam(style: PointerStyle, c: &mut Canvas, i: &Ink) {
    use PointerStyle::*;
    match style {
        Brush => {
            let bar = c.path("M15.1 4 C15.9 9 15.9 23 15.1 28 C16.1 29.2 16.8 29.2 17.6 28 C16.6 23 16.6 9 17.6 4 C16.8 2.8 16.1 2.8 15.1 4 Z");
            c.fill(&bar, i.body);
            let top = c.stroke("M12 3.6 Q16 5.6 20.4 3.4", 1.1);
            c.fill(&top, i.body);
            let foot = c.stroke("M12 28.4 Q16 26.4 20.4 28.6", 1.1);
            c.fill(&foot, i.body);
        }
        Blade => {
            let bar = c.path("M15 3 H17 V29 H15 Z M11 3 H21 V5 H11 Z M11 27 H21 V29 H11 Z");
            c.fill(&bar, i.body);
            let lit = c.path("M15 7 H16 V25 H15 Z");
            c.fill(&lit, i.facet);
            let tick = c.path("M15 15 H17 V17 H15 Z");
            c.fill(&tick, i.mark);
        }
        Wire => {
            let bar = c.path("M15 7 H17 V25 H15 Z");
            c.fill(&bar, i.trim);
            let br = c.stroke("M11 6.5 V3.5 H21 V6.5 M11 25.5 V28.5 H21 V25.5", 1.3);
            c.fill(&br, i.trim);
            let pip = c.path("M14 15 H18 V17 H14 Z");
            c.fill(&pip, i.mark);
        }
        Neon => {
            let ghost = c.stroke("M18.4 5 L16.4 28 M13.4 5.2 H22.4 M11.4 28.2 H20.4", 1.6);
            c.fill(&ghost, i.trim);
            let bar = c.stroke("M16.4 4 L14.4 27 M11.4 4.2 H20.4 M9.4 27.2 H18.4", 2.0);
            c.fill(&bar, i.body);
        }
        Armour => {
            let bar = c.path("M15 7 H17 V25 H15 Z");
            c.fill(&bar, i.trim);
            let caps = c.path("M11 3 H21 L19 7 H13 Z M13 25 H19 L21 29 H11 Z");
            c.fill(&caps, i.body);
            let lens = c.disc((16.0, 16.0), 1.5);
            c.fill(&lens, i.mark);
        }
        Launch => {
            let bar = c.path("M15 8 H17 V24 H15 Z");
            c.fill(&bar, i.trim);
            let caps = c.path("M13 3 H19 L21.5 5.5 L19 8 H13 L10.5 5.5 Z M13 24 H19 L21.5 26.5 L19 29 H13 L10.5 26.5 Z");
            c.fill(&caps, i.body);
            let dots = c.path("M15 4.5 H17 V6.5 H15 Z M15 25.5 H17 V27.5 H15 Z");
            c.fill(&dots, i.mark);
        }
        Console => {
            let top = c.stroke("M12 4.5 H20", 3.0);
            c.fill(&top, i.body);
            let foot = c.stroke("M12 27.5 H20", 3.0);
            c.fill(&foot, i.facet);
            let bar = c.path("M15 8 H17 V24 H15 Z");
            c.fill(&bar, i.trim);
        }
        Fin => {
            let bar = c.path("M15 8 H17 V24 H15 Z");
            c.fill(&bar, i.body);
            let top = c.path("M10 3 L16 7 L22 3 V6 L16 10 L10 6 Z");
            c.fill(&top, i.trim);
            let foot = c.path("M10 29 L16 25 L22 29 V26 L16 22 L10 26 Z");
            c.fill(&foot, i.facet);
        }
    }
}

/// One arrowhead pointing up, its tip at (16, 3), and half a shaft down to the
/// centre. Resizing and moving are built from these.
fn head(style: PointerStyle, c: &mut Canvas, i: &Ink, shaft: bool) {
    use PointerStyle::*;
    if shaft {
        let bar = c.path("M15 9 H17 V16 H15 Z");
        c.fill(&bar, match style {
            Wire => i.trim,
            Console => i.trim,
            Neon => i.body,
            Armour | Launch => i.trim,
            _ => i.body,
        });
    }
    match style {
        Brush => {
            let barb = c.path("M16 2.5 C17.5 6 20 8.6 22.6 10.6 C20 10.2 18 10.2 16 10.8 C14 10.2 12 10.2 9.4 10.6 C12 8.6 14.5 6 16 2.5 Z");
            c.fill(&barb, i.body);
        }
        Blade => {
            let left = c.path("M16 3 L10 11 H16 Z");
            c.fill(&left, i.facet);
            let right = c.path("M16 3 L22 11 H16 Z");
            c.fill(&right, i.body);
        }
        Wire => {
            let hull = c.path("M16 3 L22 10.5 H10 Z");
            c.fill_alpha(&hull, i.body, 0.72);
            let wire = c.stroke("M16 3 L22 10.5 H10 Z", 1.3);
            c.fill(&wire, i.trim);
        }
        Neon => {
            c.save();
            c.translate(1.6, 1.2);
            let ghost = c.path("M16 3 L22 11 H10 Z");
            c.fill(&ghost, i.trim);
            c.restore();
            let body = c.path("M16 3 L22 11 H10 Z");
            c.fill(&body, i.body);
        }
        Armour => {
            let body = c.path("M16 3 L22.5 11 L16 9.4 L9.5 11 Z");
            c.fill(&body, i.body);
            let gold = c.stroke("M16 4.8 L20.8 10.2 M16 4.8 L11.2 10.2", 0.8);
            c.fill(&gold, i.trim);
        }
        Launch => {
            let body = c.path("M16 3 L22 9 V11.5 H10 V9 Z");
            c.fill(&body, i.body);
            let lip = c.path("M10 9.5 H22 V11.5 H10 Z");
            c.fill(&lip, i.mark);
            let edge = c.stroke("M16 4.4 L10.8 9 M16 4.4 L21.2 9", 0.9);
            c.fill(&edge, i.trim);
        }
        Console => {
            let mut body = c.path("M16 4.5 L20.6 10 H11.4 Z");
            body.extend(c.stroke("M16 4.5 L20.6 10 H11.4 Z", 1.8));
            c.fill(&body, i.body);
        }
        Fin => {
            let body = c.path("M16 3 L23 12 L16 9 L9 12 Z");
            c.fill(&body, i.body);
            let core = c.path("M16 3 L18.5 8 L16 9 L13.5 8 Z");
            c.fill(&core, i.facet);
        }
    }
}

/// Two bars with a gap between them, the arrowheads from [`head`] going out
/// either side: upright to drag sideways, lying down to drag up and down.
fn bars(style: PointerStyle, c: &mut Canvas, i: &Ink, upright: bool) {
    use PointerStyle::*;
    let at = |along: f32, across: f32| if upright { format!("{across} {along}") } else { format!("{along} {across}") };
    let slab = |a0: f32, a1: f32, b0: f32, b1: f32| format!("M{} L{} L{} L{} Z", at(a0, b0), at(a1, b0), at(a1, b1), at(a0, b1));
    for (n, (b0, b1)) in [(13.0f32, 15.0f32), (17.0, 19.0)].into_iter().enumerate() {
        let mid = (b0 + b1) / 2.0;
        let whole = slab(4.0, 28.0, b0, b1);
        match style {
            Brush => {
                // A stroke that lands heavy, one from each end.
                let (from, to) = if n == 0 { (3.6, 28.4) } else { (28.4, 3.6) };
                let near = from + (to - from) * 0.25;
                let far = from + (to - from) * 0.8;
                let bar = c.path(&format!("M{} C{} {} {} C{} {} {} Z", at(from, mid), at(near, b0 - 0.5), at(far, b0 + 0.3), at(to, mid), at(far, b1 - 0.3), at(near, b1 + 0.5), at(from, mid)));
                c.fill(&bar, i.body);
            }
            Blade => {
                let bar = c.path(&whole);
                c.fill(&bar, i.body);
                let lit = c.path(&slab(4.0, 28.0, b0, b0 + 1.0));
                c.fill(&lit, i.facet);
                let tick = c.path(&slab(14.0, 18.0, b0, b1));
                c.fill(&tick, i.mark);
            }
            Wire => {
                let bar = c.path(&whole);
                c.fill_alpha(&bar, i.body, 0.72);
                let wire = c.stroke(&whole, 1.0);
                c.fill(&wire, i.trim);
                let pip = c.path(&slab(15.0, 17.0, b0, b1));
                c.fill(&pip, i.mark);
            }
            Neon => {
                c.save();
                c.translate(1.3, 1.0);
                let ghost = c.path(&whole);
                c.fill(&ghost, i.trim);
                c.restore();
                let bar = c.path(&whole);
                c.fill(&bar, i.body);
            }
            Armour => {
                let bar = c.path(&whole);
                c.fill(&bar, i.body);
                let caps = c.path(&format!("{} {}", slab(4.0, 8.0, b0, b1), slab(24.0, 28.0, b0, b1)));
                c.fill(&caps, i.trim);
                let lens = c.path(&slab(15.0, 17.0, b0, b1));
                c.fill(&lens, i.mark);
            }
            Launch => {
                let bar = c.path(&whole);
                c.fill(&bar, i.body);
                let keel = c.path(&slab(8.0, 24.0, b0, b0 + 1.0));
                c.fill(&keel, i.trim);
                let caps = c.path(&format!("{} {}", slab(4.0, 7.0, b0, b1), slab(25.0, 28.0, b0, b1)));
                c.fill(&caps, i.mark);
            }
            Console => {
                let bar = c.stroke(&format!("M{} L{}", at(5.0, mid), at(27.0, mid)), 2.6);
                c.fill(&bar, if n == 0 { i.body } else { i.facet });
            }
            Fin => {
                let bar = c.path(&format!("M{} L{} L{} L{} L{} L{} Z", at(3.0, mid), at(6.0, b0), at(26.0, b0), at(29.0, mid), at(26.0, b1), at(6.0, b1)));
                c.fill(&bar, i.body);
                let core = c.path(&slab(10.0, 22.0, b0, b1));
                c.fill(&core, i.facet);
                let gold = c.path(&format!("{} {}", slab(7.0, 10.0, b0, b1), slab(22.0, 25.0, b0, b1)));
                c.fill(&gold, i.trim);
            }
        }
    }
}

/// A hand with its fingers out or curled. The two share a palm, a wrist and how
/// each design finishes them, like the pointing hand.
struct Paw {
    outline: &'static str,
    /// The thumb side, up to the first finger.
    lit: &'static str,
    /// Where the fingers part, carried on into the palm.
    lines: &'static str,
    knuckle: &'static str,
    /// Along the first finger.
    index: &'static str,
    /// Console's blocks.
    fingers: &'static str,
    thumb: &'static str,
}

const OPEN: Paw = Paw {
    outline: "M10 21 L5 15 V12 L6.5 11 L8 12 L11 16 V7 L12.5 5.5 L14 7 V14 H15 V4 L16.5 2.5 L18 4 V14 H19 V5 L20.5 3.5 L22 5 V14 H23 V8 L24.5 6.5 L26 8 V20 L24 25 V28 H13 V25 Z",
    lit: "M10 21 L5 15 V12 L6.5 11 L8 12 L11 16 V7 L12.5 5.5 L14 7 V28 H13 V25 Z",
    lines: "M15 14 V18 M19 14 V18 M23 14 V18",
    knuckle: "M11 14 H26 V18 H11 Z",
    index: "M12.5 8 V15",
    fingers: "M12.5 8.5 V13 M16.5 5.5 V13 M20.5 6.5 V13 M24.5 9.5 V13",
    thumb: "M6.5 13.5 L9.5 17.5",
};

const FIST: Paw = Paw {
    outline: "M8 19 V14 L9.5 13 L11 14 V11 L12.5 9.5 L14 11 V13 H15 V9 L16.5 7.5 L18 9 V13 H19 V9.5 L20.5 8 L22 9.5 V13 H23 V11 L24.5 9.5 L26 11 V20 L24 25 V28 H13 V25 Z",
    lit: "M8 19 V14 L9.5 13 L11 14 V11 L12.5 9.5 L14 11 V28 H13 V25 Z",
    lines: "M15 13 V17 M19 13 V17 M23 13 V17",
    knuckle: "M11 13 H26 V17 H11 Z",
    index: "M12.5 11.5 V16",
    fingers: "M12.5 11.5 V13 M16.5 10.5 V13 M20.5 10.5 V13 M24.5 12 V13",
    thumb: "M9.5 15.5 V18",
};

/// The wrist under either hand.
const WRIST: &str = "M12.2 24 H24.4 L24 25 V28 H13 V25 Z";

fn paw(style: PointerStyle, c: &mut Canvas, i: &Ink, t: &Theme, p: &Paw) {
    use PointerStyle::*;
    match style {
        Brush => {
            let mut body = c.path(p.outline);
            body.extend(c.stroke(p.outline, 1.1));
            c.fill(&body, i.body);
            let dry = c.stroke(p.lines, 0.7);
            c.erase(&dry);
            let seal = c.path("M16 21 H19.2 V24.2 H16 Z");
            c.fill(&seal, i.mark);
        }
        Blade => {
            let body = c.path(p.outline);
            c.fill(&body, i.body);
            let lit = c.path(p.lit);
            c.fill(&lit, i.facet);
            let lines = c.stroke(p.lines, 0.7);
            c.fill(&lines, i.trim);
            let tick = c.path("M15 24 H22 V26 H15 Z");
            c.fill(&tick, i.mark);
        }
        Wire => {
            let body = c.path(p.outline);
            c.fill_alpha(&body, i.body, 0.72);
            let wire = c.stroke(&format!("{} {}", p.outline, p.lines), 1.2);
            c.fill(&wire, i.trim);
            let pip = c.path("M15 21 H21 V23 H15 Z");
            c.fill(&pip, i.mark);
        }
        Neon => {
            c.save();
            c.translate(2.2, 1.4);
            let ghost = c.path(p.outline);
            c.fill(&ghost, i.trim);
            c.restore();
            let body = c.path(p.outline);
            c.fill(&body, i.body);
            let glint = c.stroke(p.index, 1.0);
            c.fill(&glint, i.facet);
            let lines = c.stroke(p.lines, 0.7);
            c.fill(&lines, t.outline);
        }
        Armour => {
            let body = c.path(p.outline);
            c.fill(&body, i.body);
            let cuff = c.path(WRIST);
            c.fill(&cuff, i.trim);
            let knuckle = c.path(p.knuckle);
            c.fill(&knuckle, i.trim);
            let lines = c.stroke(p.lines, 0.7);
            c.fill(&lines, i.facet);
            let lens = c.disc((18.5, 20.8), 2.0);
            c.fill(&lens, mix(t.signal, 0xFFFFFF, 0.6));
        }
        Launch => {
            let body = c.path(p.outline);
            c.fill(&body, i.body);
            let band = c.path(WRIST);
            c.fill(&band, i.mark);
            let keyline = c.stroke(p.outline, 0.9);
            c.fill(&keyline, i.trim);
            let lines = c.stroke(p.lines, 0.8);
            c.fill(&lines, i.trim);
        }
        Console => {
            let fingers = c.stroke(p.fingers, 2.8);
            c.fill(&fingers, i.trim);
            let palm = c.stroke("M14 20 H22", 8.5);
            c.fill(&palm, i.facet);
            let thumb = c.stroke(p.thumb, 3.2);
            c.fill(&thumb, i.body);
            let wrist = c.stroke("M15.5 27 H21.5", 1.8);
            c.fill(&wrist, i.body);
        }
        Fin => {
            let body = c.path(p.outline);
            c.fill(&body, i.body);
            let wrist = c.path(WRIST);
            c.fill(&wrist, i.facet);
            let knuckle = c.path(p.knuckle);
            c.fill(&knuckle, i.trim);
            let lines = c.stroke(p.lines, 0.55);
            c.fill(&lines, t.outline);
            let sensor = c.stroke(p.index, 1.0);
            c.fill(&sensor, i.mark);
        }
    }
}

/// A magnifying glass looking at (13, 13). The sign in it is the caller's.
fn lens(style: PointerStyle, c: &mut Canvas, i: &Ink) {
    use PointerStyle::*;
    const CENTRE: (f32, f32) = (13.0, 13.0);
    const GRIP: &str = "M18 20 L20 18 L29 27 L27 29 Z";
    const GRIP_END: &str = "M23.5 25.5 L25.5 23.5 L29 27 L27 29 Z";
    const GRIP_EDGE: &str = "M20 18 L29 27 L28 28 L19 19 Z";
    let glass = c.disc(CENTRE, 8.0);
    c.fill_alpha(&glass, if style == Wire { i.body } else { i.rim }, 0.9);
    match style {
        Brush => {
            // An ensō with a handle pulled off it in one go.
            let ring = c.arc(CENTRE, 8.7, 210.0, 530.0, 4.2, 1.6);
            c.fill(&ring, i.body);
            let grip = c.path("M18.2 20.4 L20.4 18.2 C23 20.6 26 23.6 28.8 27 C29.2 27.8 28 29.2 27 28.8 C23.6 26 20.6 23 18.2 20.4 Z");
            c.fill(&grip, i.body);
        }
        Blade => {
            let ring = c.arc(CENTRE, 8.5, 0.0, 360.0, 3.0, 3.0);
            c.fill(&ring, i.facet);
            let shade = c.arc(CENTRE, 8.5, 45.0, 225.0, 3.0, 3.0);
            c.fill(&shade, i.body);
            let grip = c.path(GRIP);
            c.fill(&grip, i.body);
            let edge = c.path(GRIP_EDGE);
            c.fill(&edge, i.facet);
        }
        Wire => {
            let ring = c.arc(CENTRE, 8.5, 0.0, 360.0, 1.5, 1.5);
            c.fill(&ring, i.trim);
            let grip = c.path(GRIP);
            c.fill_alpha(&grip, i.body, 0.72);
            let wire = c.stroke(GRIP, 1.2);
            c.fill(&wire, i.trim);
        }
        Neon => {
            c.save();
            c.translate(1.8, 1.3);
            let ghost = c.arc(CENTRE, 8.5, 0.0, 360.0, 3.0, 3.0);
            c.fill(&ghost, i.trim);
            c.restore();
            let ring = c.arc(CENTRE, 8.5, 0.0, 360.0, 3.0, 3.0);
            c.fill(&ring, i.body);
            let grip = c.path(GRIP);
            c.fill(&grip, i.body);
        }
        Armour => {
            let ring = c.arc(CENTRE, 8.5, 0.0, 360.0, 3.4, 3.4);
            c.fill(&ring, i.body);
            let gold = c.arc(CENTRE, 8.5, 0.0, 360.0, 0.9, 0.9);
            c.fill(&gold, i.trim);
            let grip = c.path(GRIP);
            c.fill(&grip, i.body);
            let end = c.path(GRIP_END);
            c.fill(&end, i.trim);
        }
        Launch => {
            // The hexagon of its alert, with a warning band round the handle.
            let corner = |n: usize| {
                let a = (n as f32 * 60.0 - 90.0).to_radians();
                (13.0 + 9.2 * a.cos(), 13.0 + 9.2 * a.sin())
            };
            for n in 0..6 {
                let (a, b) = (corner(n), corner(n + 1));
                let side = c.stroke(&format!("M{} {} L{} {}", a.0, a.1, b.0, b.1), 2.8);
                c.fill(&side, if n == 1 { i.trim } else { i.body });
            }
            let grip = c.path(GRIP);
            c.fill(&grip, i.body);
            let end = c.path(GRIP_END);
            c.fill(&end, i.mark);
        }
        Console => {
            let ring = c.arc(CENTRE, 8.5, 0.0, 360.0, 3.4, 3.4);
            c.fill(&ring, i.body);
            let grip = c.stroke("M21 21 L27 27", 3.6);
            c.fill(&grip, i.trim);
        }
        Fin => {
            let ring = c.arc(CENTRE, 8.5, 0.0, 360.0, 3.0, 3.0);
            c.fill(&ring, i.body);
            let crest = c.path("M8 3.6 L13 2 L18 3.6 L13 6.4 Z");
            c.fill(&crest, i.trim);
            let grip = c.path(GRIP);
            c.fill(&grip, i.facet);
            let end = c.path(GRIP_END);
            c.fill(&end, i.trim);
        }
    }
}

/// The thick plus, centred on (16, 16).
fn block(style: PointerStyle, c: &mut Canvas, i: &Ink) {
    use PointerStyle::*;
    const PLUS: &str = "M13 5 H19 V13 H27 V19 H19 V27 H13 V19 H5 V13 H13 Z";
    match style {
        Brush => {
            let across = c.path("M4.6 13.6 C11 12.6 21 12.6 27.4 13 C28 15 28 17.2 27.2 19 C21 19.4 11 19.4 5 18.8 C4.4 17 4.2 15 4.6 13.6 Z");
            c.fill(&across, i.body);
            let down = c.path("M13.6 4.6 C12.6 11 12.6 21 13 27.4 C15 28 17.2 28 19 27.2 C19.4 21 19.4 11 18.8 5 C17 4.4 15 4.2 13.6 4.6 Z");
            c.fill(&down, i.body);
            let seal = c.path("M14.4 14.4 H17.6 V17.6 H14.4 Z");
            c.fill(&seal, i.mark);
        }
        Blade => {
            let body = c.path(PLUS);
            c.fill(&body, i.body);
            let lit = c.path("M13 5 H19 V13 L13 19 H5 V13 H13 Z");
            c.fill(&lit, i.facet);
            let tick = c.path("M15 15 H17 V17 H15 Z");
            c.fill(&tick, i.mark);
        }
        Wire => {
            let body = c.path(PLUS);
            c.fill_alpha(&body, i.body, 0.72);
            let wire = c.stroke(PLUS, 1.3);
            c.fill(&wire, i.trim);
            let pip = c.path("M14 14 H18 V18 H14 Z");
            c.fill(&pip, i.mark);
        }
        Neon => {
            c.save();
            c.translate(1.8, 1.3);
            let ghost = c.path(PLUS);
            c.fill(&ghost, i.trim);
            c.restore();
            let body = c.path(PLUS);
            c.fill(&body, i.body);
            let glint = c.stroke("M14.6 7 V12", 1.0);
            c.fill(&glint, i.facet);
        }
        Armour => {
            let body = c.path(PLUS);
            c.fill(&body, i.body);
            let gold = c.stroke("M14 6 H18 M14 26 H18 M6 14 V18 M26 14 V18", 1.1);
            c.fill(&gold, i.trim);
            let casing = c.disc((16.0, 16.0), 3.4);
            c.fill(&casing, i.facet);
            let core = c.disc((16.0, 16.0), 2.1);
            c.fill(&core, i.mark);
        }
        Launch => {
            let hull = "M14 5 H18 L19 6 V13 H26 L27 14 V18 L26 19 H19 V26 L18 27 H14 L13 26 V19 H6 L5 18 V14 L6 13 H13 V6 Z";
            let body = c.path(hull);
            c.fill(&body, i.body);
            let keyline = c.stroke(hull, 0.9);
            c.fill(&keyline, i.trim);
            let centre = c.path("M14 14 H18 V18 H14 Z");
            c.fill(&centre, i.mark);
        }
        Console => {
            let across = c.stroke("M8 16 H24", 5.6);
            c.fill(&across, i.facet);
            let down = c.stroke("M16 7.6 V10.6 M16 21.4 V24.4", 5.6);
            c.fill(&down, i.body);
        }
        Fin => {
            let body = c.path(PLUS);
            c.fill(&body, i.body);
            let lit = c.path("M19 13 H27 V19 H19 V27 H13 V19 Z");
            c.fill(&lit, i.facet);
            let gold = c.path("M16 11 L21 16 L16 21 L11 16 Z");
            c.fill(&gold, i.trim);
            let eye = c.disc((16.0, 16.0), 1.5);
            c.fill(&eye, i.mark);
        }
    }
}

/// A smaller arrow carrying a dotted box. Its tip stays at (2, 2).
fn carrying(style: PointerStyle, c: &mut Canvas, i: &Ink, t: &Theme) {
    let dots = c.stroke("M16 14 H18.5 M21 14 H23.5 M26 14 H27 V15.5 M27 18 V20.5 M27 23 V25.5 M27 27 H25.5 M23 27 H20.5 M18 27 H15.5 M13 27 H10.5 M8 27 V25.5 M8 23 V20.5", 1.8);
    c.fill(&dots, if i.trim == i.rim { i.body } else { i.trim });
    c.save();
    c.translate(0.6, 0.6);
    c.zoom(0.7);
    arrow(style, c, i, t);
    c.restore();
}

/// What a badge says, round (23.5, 23.5).
const BADGE_PLUS: &str = "M23.5 19.6 V27.4 M19.6 23.5 H27.4";
const BADGE_SHORTCUT: &str = "M19.8 27.4 C19.8 22.8 22.4 20.6 26.8 20.6 M24 17.8 L26.8 20.6 L24 23.4";

/// The busy animation, centred on (16, 16). `t` runs from 0 to 1 round the loop.
fn busy(style: PointerStyle, c: &mut Canvas, i: &Ink, th: &Theme, t: f32) {
    use PointerStyle::*;
    let turn = t * 360.0;
    let centre = (16.0, 16.0);
    match style {
        Brush => {
            // An ensō: a brushed circle, thick where the brush landed.
            let ring = c.arc(centre, 11.0, turn, turn + 318.0, 4.6, 0.6);
            c.fill(&ring, i.body);
            let seal = c.path("M14.4 14.4 H17.6 V17.6 H14.4 Z");
            c.fill(&seal, i.mark);
        }
        Blade => {
            let track = c.arc(centre, 11.0, 0.0, 360.0, 2.6, 2.6);
            c.fill(&track, i.facet);
            let run = c.arc(centre, 11.0, turn, turn + 72.0, 3.4, 3.4);
            c.fill(&run, i.mark);
        }
        Wire => {
            // A sweep of ticks with a fading tail.
            let n = 14;
            for k in 0..n {
                let step = k as f32 / n as f32;
                let behind = (t - step).rem_euclid(1.0);
                let lit = (1.0 - behind * 1.15).max(0.14);
                let a = step * 360.0;
                let tick = c.arc(centre, 11.0, a - 7.5, a + 7.5, 5.0, 5.0);
                c.fill_alpha(&tick, if behind < 0.08 { i.mark } else { i.trim }, lit);
            }
            let pip = c.disc(centre, 1.4);
            c.fill(&pip, i.trim);
        }
        Neon => {
            let outer = c.arc(centre, 12.0, turn, turn + 150.0, 3.2, 3.2);
            c.fill(&outer, i.body);
            let far = c.arc(centre, 12.0, turn + 180.0, turn + 330.0, 3.2, 3.2);
            c.fill(&far, i.body);
            let inner = c.arc(centre, 7.0, -turn, -turn + 200.0, 2.8, 2.8);
            c.fill(&inner, i.trim);
        }
        Armour => {
            // A reactor: coils turning round a bright core.
            let casing = c.arc(centre, 12.0, 0.0, 360.0, 2.0, 2.0);
            c.fill(&casing, i.body);
            for k in 0..8 {
                let a = turn / 4.0 + k as f32 * 45.0;
                let coil = c.arc(centre, 8.4, a - 13.0, a + 13.0, 3.6, 3.6);
                c.fill(&coil, i.trim);
            }
            let core = c.disc(centre, 5.2);
            c.fill(&core, i.mark);
            let pulse = 2.6 + 0.9 * (t * TAU).sin().abs();
            let bright = c.disc(centre, pulse);
            c.fill(&bright, mix(th.signal, 0xFFFFFF, 0.85));
        }
        Launch => {
            // A hexagon alert running round its sides.
            let corner = |n: usize, r: f32| {
                let a = (n as f32 * 60.0 - 90.0).to_radians();
                (16.0 + r * a.cos(), 16.0 + r * a.sin())
            };
            for n in 0..6 {
                let (a, b) = (corner(n, 12.5), corner(n + 1, 12.5));
                let side = c.stroke(&format!("M{} {} L{} {}", a.0, a.1, b.0, b.1), 3.2);
                c.fill(&side, i.body);
                let behind = (t - n as f32 / 6.0).rem_euclid(1.0);
                let lit = (1.0 - behind * 1.6).max(0.0);
                if lit > 0.0 {
                    let run = c.stroke(&format!("M{} {} L{} {}", a.0, a.1, b.0, b.1), 3.2);
                    c.fill_alpha(&run, i.mark, lit);
                }
            }
            let core: String = (0..6).map(|n| {
                let p = corner(n, 5.6);
                format!("{} {} {}", if n == 0 { "M" } else { "L" }, p.0, p.1)
            }).collect::<Vec<_>>().join(" ") + " Z";
            let shape = c.path(&core);
            c.fill(&shape, i.trim);
        }
        Console => {
            // Blocks lighting along a bar.
            let plate = c.stroke("M7 16 H25", 10.0);
            c.fill(&plate, th.screen);
            let tones = [i.body, i.facet, i.trim, i.body];
            for (n, tone) in tones.iter().enumerate() {
                let x = 4.5 + n as f32 * 6.0;
                let block = c.path(&format!("M{x} 12.5 h5 v7 h-5 Z"));
                let on = ((t * 4.0).floor() as usize) == n;
                c.fill_alpha(&block, *tone, if on { 1.0 } else { 0.28 });
            }
        }
        Fin => {
            // A visor with its sensor sweeping behind the slit, under a V crest.
            let crest = c.path("M16 13 L5 3 L9 3 L16 9 L23 3 L27 3 Z");
            c.fill(&crest, i.trim);
            let visor = c.path("M4 14 H28 L25 22 H7 Z");
            c.fill(&visor, th.screen);
            let slit = c.path("M7 16.5 H25 L24 19.5 H8 Z");
            c.fill(&slit, i.facet);
            let x = 16.0 + 7.0 * (t * TAU).sin();
            let eye = c.disc((x, 18.0), 2.6);
            c.fill(&eye, mix(i.mark, 0xFFFFFF, 0.25));
            let chin = c.path("M12 23 H20 L18 27 H14 Z");
            c.fill(&chin, i.body);
        }
    }
}

/// The small round plate a pointer's badge sits on. Its contents are drawn
/// round (23.5, 23.5).
fn badge(c: &mut Canvas, i: &Ink) {
    let plate = c.disc((23.0, 23.0), 7.2);
    c.fill(&plate, i.rim);
}

fn glyph(c: &mut Canvas, i: &Ink, d: &str, width: f32) {
    badge(c, i);
    c.save();
    c.translate(-0.5, -0.5);
    let g = c.stroke(d, width);
    c.fill(&g, i.mark);
    c.restore();
}

/// Draws `role` at loop position `t` (0 for pointers that don't move).
pub fn paint(style: PointerStyle, role: super::Role, c: &mut Canvas, th: &Theme, t: f32) {
    use super::Role::*;
    let i = ink(style, th);
    match role {
        Arrow => arrow(style, c, &i, th),
        Link => hand(style, c, &i, th),
        Text => beam(style, c, &i),
        Busy => busy(style, c, &i, th, t),
        Working => {
            arrow(style, c, &i, th);
            c.save();
            c.translate(13.0, 13.0);
            c.zoom(0.55);
            busy(style, c, &i, th, t);
            c.restore();
        }
        SizeNs | SizeWe | SizeNwse | SizeNesw => {
            let angle = match role {
                SizeWe => 90.0,
                SizeNwse => 135.0,
                SizeNesw => 45.0,
                _ => 0.0,
            };
            c.save();
            c.rotate(angle, 16.0, 16.0);
            head(style, c, &i, true);
            c.rotate(180.0, 16.0, 16.0);
            head(style, c, &i, true);
            c.restore();
        }
        Move | Pan => {
            for k in 0..4 {
                c.save();
                c.rotate(k as f32 * 90.0, 16.0, 16.0);
                head(style, c, &i, false);
                c.restore();
            }
            let pip = c.disc((16.0, 16.0), 3.0);
            c.fill(&pip, i.mark);
        }
        Up => {
            head(style, c, &i, true);
            let shaft = c.path("M15 16 H17 V29 H15 Z");
            c.fill(&shaft, i.body);
        }
        Cross => {
            // Never the rim's own colour, which would leave nothing inside it.
            let ticks = c.stroke("M16 3 V11 M16 21 V29 M3 16 H11 M21 16 H29", 1.8);
            c.fill(&ticks, if i.trim == i.rim { i.body } else { i.trim });
            let pip = c.disc((16.0, 16.0), 1.5);
            c.fill(&pip, i.mark);
        }
        No => {
            let ring = c.arc((16.0, 16.0), 10.5, 0.0, 360.0, 3.6, 3.6);
            c.fill(&ring, i.mark);
            let slash = c.stroke("M8.6 8.6 L23.4 23.4", 3.4);
            c.fill(&slash, i.mark);
        }
        Pen => {
            let nib = c.path("M2 2 L10 5 L27 22 L22 27 L5 10 Z");
            c.fill(&nib, i.body);
            let tip = c.path("M2 2 L10 5 L5 10 Z");
            c.fill(&tip, i.trim);
            let cap = c.path("M23 18 L27 22 L22 27 L18 23 Z");
            c.fill(&cap, i.mark);
        }
        Help => {
            arrow(style, c, &i, th);
            glyph(c, &i, "M20.8 21.4 C20.8 17.6 26.4 17.8 26.4 21.2 C26.4 23.8 23.6 23.4 23.6 26 M23.6 29 V29.1", 1.7);
        }
        Pin => {
            arrow(style, c, &i, th);
            badge(c, &i);
            c.translate(-0.5, -0.5);
            let pin = c.path("M23.5 30 C20.5 26 19.5 24.4 19.5 22.4 C19.5 17.2 27.5 17.2 27.5 22.4 C27.5 24.4 26.5 26 23.5 30 Z");
            c.fill(&pin, i.mark);
            let hole = c.disc((23.5, 22.2), 1.4);
            c.fill(&hole, i.rim);
        }
        Person => {
            arrow(style, c, &i, th);
            badge(c, &i);
            c.translate(-0.5, -0.5);
            let head = c.disc((23.5, 20.8), 2.4);
            c.fill(&head, i.mark);
            let shoulders = c.path("M18.5 28.4 C18.5 22.8 28.5 22.8 28.5 28.4 Z");
            c.fill(&shoulders, i.mark);
        }
        ColResize | RowResize => {
            let first = if role == ColResize { 90.0 } else { 0.0 };
            for turn in [first, first + 180.0] {
                c.save();
                c.rotate(turn, 16.0, 16.0);
                head(style, c, &i, false);
                c.restore();
            }
            bars(style, c, &i, role == ColResize);
        }
        Grab => paw(style, c, &i, th, &OPEN),
        Grabbing => paw(style, c, &i, th, &FIST),
        ZoomIn | ZoomOut => {
            lens(style, c, &i);
            let sign = c.stroke(if role == ZoomIn { "M9 13 H17 M13 9 V17" } else { "M9 13 H17" }, 2.4);
            c.fill(&sign, i.mark);
        }
        Copy => {
            arrow(style, c, &i, th);
            glyph(c, &i, BADGE_PLUS, 2.2);
        }
        Alias => {
            arrow(style, c, &i, th);
            glyph(c, &i, BADGE_SHORTCUT, 1.7);
        }
        Cell => block(style, c, &i),
        VerticalText => {
            c.save();
            c.rotate(90.0, 16.0, 16.0);
            beam(style, c, &i);
            c.restore();
        }
        DragMove => carrying(style, c, &i, th),
        DragCopy => {
            carrying(style, c, &i, th);
            glyph(c, &i, BADGE_PLUS, 2.2);
        }
        DragLink => {
            carrying(style, c, &i, th);
            glyph(c, &i, BADGE_SHORTCUT, 1.7);
        }
    }
    c.reset();
    finish(c, &i);
}
