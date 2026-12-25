//! A whole widget: what it stands on, the soft edge or effect round its
//! letters, its content, and the picture's subject over it when it's behind
//! that. The same code draws on the desktop, in the editor and in the
//! gallery.

use nightsky_widgets::kinds::Kind;
use nightsky_widgets::options::{Align, Back, Effect, Look};
use nightsky_widgets::tone::Tone;
use nightsky_widgets::{Measure, colour::packed};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows_numerics::Matrix3x2;

use super::pen::{self, Colours, Hit, Node, Pen, Type, around};
use super::show::{Facts, content};
use super::skin::{self, Box2, Glass, Under};
use crate::island::gfx::{Gfx, place, rect, then};

/// One widget, in DIPs.
pub struct Whole<'a> {
    pub kind: &'static Kind,
    pub look: &'a Look,
    pub tone: &'a Tone,
    pub side: Align,
    /// DIPs to one of the widget's own units.
    pub unit: f32,
    /// The content and the space round it, before any tilt.
    pub inner: (f32, f32),
    pub pad: (f32, f32),
}

/// What it's drawn over.
#[derive(Default)]
pub struct Ground<'a> {
    pub glass: Option<Glass<'a>>,
    pub picture: Option<(&'a ID2D1Bitmap1, f32, f32)>,
    /// Where the drawing's top left is on the screen, in pixels.
    pub at: (f32, f32),
}

impl Whole<'_> {
    fn em(&self) -> f32 {
        nightsky_widgets::EM * self.unit
    }

    /// Its colours change all the time it's seen, so nothing round its
    /// drawing is blurred for each frame: a few faint copies do instead.
    fn lively(&self) -> bool {
        self.kind.group == "Sound"
    }

    /// Its tone as it's drawn.
    fn drawn(&self) -> Tone {
        let mut t = self.tone.clone();
        if self.lively() && self.look.back == Back::Auto {
            // Bars aren't read: an edge of their own is enough, and a dark
            // patch behind them is all one would see.
            t.halo = t.halo.max(t.back);
            t.back = 0.0;
        }
        t
    }

    /// Room a window leaves round it, for its shade and shadow, in whole DIPs.
    pub fn room(&self) -> f32 {
        let letters = if self.kind.big { 1.6 } else { 0.8 };
        skin::reach(self.look, Some(&self.drawn()), self.unit, self.em()).max(letters * self.em()).ceil()
    }

    /// The size of all of it, a tilt and its room included.
    pub fn size(&self) -> (f32, f32) {
        let (s, c) = self.look.tilt.to_radians().sin_cos();
        let (w, h) = self.inner;
        let room = 2.0 * self.room();
        (w * c.abs() + h * s.abs() + room, w * s.abs() + h * c.abs() + room)
    }

    /// From its own box to the drawing, whose size is [`Whole::size`].
    fn to(&self) -> Matrix3x2 {
        let (w, h) = self.size();
        then(Matrix3x2::translation(-self.inner.0 / 2.0, -self.inner.1 / 2.0), place(1.0, 1.0, self.look.tilt, w / 2.0, h / 2.0))
    }

    /// What's under the content; the same until its look, its colours or
    /// the wallpaper change.
    pub fn under(&self, g: &Gfx, on: &Ground) {
        let glass = on.glass.as_ref().map(|b| Glass { bitmap: b.bitmap, next: b.next, per: b.per });
        let u = Under { size: Box2 { w: self.inner.0, h: self.inner.1, unit: self.unit }, side: self.side, to: self.to(), at: on.at, glass, picture: on.picture };
        skin::draw(g, self.look, &self.drawn(), &u, self.em());
    }

    /// The content, and where the parts of it that do something are, in the
    /// widget's own box.
    pub fn over(&self, g: &Gfx, kind: &Type, node: &Node) -> Vec<(Hit, [f32; 4])> {
        if self.kind.is_panel() {
            return Vec::new();
        }
        let t = self.drawn();
        let k = self.em() / pen::EM;
        let to = then(place(k, k, 0.0, self.pad.0, self.pad.1), self.to());
        let mut pen = Pen::new(g, kind, Colours::of(&t), self.side);
        pen.set_to(to);
        let wide = pen.size(node).0;
        self.round(g, &pen, node, wide, &t);
        let mut hits = Vec::new();
        pen.draw(node, (0.0, 0.0), wide, &mut hits);
        g.transform(Matrix3x2::identity());
        for (_, r) in &mut hits {
            *r = [r[0] * k + self.pad.0, r[1] * k + self.pad.1, r[2] * k, r[3] * k];
        }
        hits
    }

    /// What's round the letters: a soft edge where they need one, or the
    /// effect someone chose.
    fn round(&self, g: &Gfx, pen: &Pen, node: &Node, wide: f32, t: &Tone) {
        let em = self.em();
        let (w, h) = self.size();
        let shape = |rgb: u32, alpha: f32, g: &Gfx, to: Matrix3x2| {
            let mut p = Pen::new(g, pen.kind(), Colours::of(t), self.side).only(rgb, alpha);
            p.set_to(then(pen.to(), to));
            p.draw(node, (0.0, 0.0), wide, &mut Vec::new());
        };
        // As the letters are large, so is what's round them.
        let big = if self.kind.big { 2.2 } else { 1.0 };
        let soft = |sigma: f32, rgb: u32, alpha: f32, by: (f32, f32)| {
            let blurred = g.blurred(w, h, sigma * em * big, |g| shape(rgb, 1.0, g, Matrix3x2::translation(by.0 * em, by.1 * em)));
            if let Some(b) = blurred {
                g.transform(Matrix3x2::identity());
                g.picture(&b, rect(0.0, 0.0, w, h), alpha);
            }
        };
        let (ink, shade) = (packed(t.ink), packed(t.shade));
        match self.look.effect {
            Effect::None => {}
            Effect::Auto if self.lively() => {
                for (far, alpha) in [(0.16, 0.1), (0.07, 0.2)] {
                    for (dx, dy) in around(8).filter(|_| t.halo > 0.0) {
                        shape(shade, alpha * t.halo, g, Matrix3x2::translation(dx * far * em, dy * far * em));
                    }
                }
            }
            Effect::Auto => {
                if t.halo > 0.0 {
                    soft(0.06, shade, t.halo, (0.0, 0.0));
                    soft(0.2, shade, t.halo, (0.0, 0.0));
                }
            }
            Effect::Shadow => soft(0.09, shade, 0.85, (0.04, 0.1 * big.sqrt())),
            Effect::Glow => soft(0.22, ink, 0.9, (0.0, 0.0)),
            Effect::Outline => {
                let r = (0.05 * em * big.sqrt()).max(1.0);
                for (dx, dy) in around(16) {
                    shape(shade, 1.0, g, Matrix3x2::translation(dx * r, dy * r));
                }
            }
        }
    }

    /// Which part that does something is at a spot of the drawing.
    pub fn hit(&self, hits: &[(Hit, [f32; 4])], (x, y): (f32, f32)) -> Option<Hit> {
        let m = skin::back(&self.to());
        let (x, y) = (x * m.M11 + y * m.M21 + m.M31, x * m.M12 + y * m.M22 + m.M32);
        // A finger's width of leeway round something small.
        let near = 0.25 * self.em();
        hits.iter().find(|(_, [l, t, w, h])| x >= l - near && x < l + w + near && y >= t - near && y < t + h + near).map(|(h, _)| *h)
    }

    /// All of it at once, faded as it's set to be.
    #[cfg(test)]
    pub fn draw(&self, g: &Gfx, kind: &Type, node: &Node, on: &Ground) -> Vec<(Hit, [f32; 4])> {
        self.under(g, on);
        self.over(g, kind, node)
    }
}

/// How large widgets' contents are, by drawing them on `g` with what's known.
pub struct Sizes<'a> {
    pub g: &'a Gfx,
    pub facts: &'a Facts<'a>,
}

impl Measure for Sizes<'_> {
    fn natural(&self, kind: &'static Kind, look: &Look) -> (f32, f32) {
        let t = Type::of(look);
        let c = Colours { ink: 0, hot: 0, shade: 0, soft: 1.0 };
        let (w, h) = Pen::new(self.g, &t, c, Align::Left).size(&content(kind, look, self.facts));
        (w / pen::EM, h / pen::EM)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    use nightsky_widgets::board::{Board, Desktop, Kept};
    use nightsky_widgets::kinds::KINDS;
    use nightsky_widgets::options::{Own, PRESETS, preset};
    use nightsky_widgets::picture::Picture;
    use nightsky_win::locale::Local;
    use serde_json::json;

    use crate::desk::feed::{Feed, Meet};
    use crate::desk::pc::Pc;
    use crate::desk::sample;
    use crate::island::gfx::Offscreen;

    /// 21:41 on Thursday 24 December 2026, in the zone the test runs in.
    pub fn unix() -> i64 {
        let utc = 1_798_148_460;
        let there = nightsky_win::locale::from_unix(utc).unwrap();
        let minutes = |day: u16, h: u16, m: u16| i64::from(day) * 1440 + i64::from(h) * 60 + i64::from(m);
        utc - (minutes(there.day, there.hour, there.minute) - minutes(24, 21, 41)) * 60
    }

    pub struct Known {
        pub feed: Feed,
        pub pc: Pc,
        pub at: Instant,
    }

    /// Something of everything.
    pub fn known() -> Known {
        let mut feed = sample::feed(&Feed::default(), unix());
        feed.meetings.insert(0, Meet { title: "Morning check".into(), start: unix() - 600 * 60, end: unix() - 570 * 60, link: None });
        let pc = sample::pc(&Pc::default());
        let at = Instant::now();
        Known { feed, pc, at }
    }

    pub fn facts(k: &Known) -> Facts<'_> {
        Facts { local: Local { year: 2026, month: 12, day: 24, weekday: 4, hour: 21, minute: 41, second: 7, ms: 0 }, saver: false, unix: unix(), instant: k.at + sample::LATER, h24: true, monday: true, feed: &k.feed, pc: &k.pc, levels: sample::levels(), art: None, lyrics_offset: 0.0, calendar_set: true, private: false }
    }

    /// Options that give every kind something to show.
    fn filled() -> Own {
        json!({ "list": [["Send the invoice", true], ["Book the dentist", false], ["Water the plants", false]], "note": "Ring the garage about the winter tyres before Friday", "words": "Slow is smooth", "day_name": "Trip to Goa", "day": "2027-02-06" }).as_object().unwrap().clone()
    }

    #[derive(Clone, Copy)]
    enum Paper {
        Dark,
        Light,
        Busy,
    }

    fn paint(g: &Gfx, p: Paper, w: f32, h: f32) {
        let (a, b) = match p {
            Paper::Dark => (0x1a2238, 0x4a3560),
            Paper::Light => (0xf1e7d8, 0xc7d8e4),
            Paper::Busy => (0x3f6f72, 0xd8a25c),
        };
        g.fill_linear(rect(0.0, 0.0, w, h), (0.0, 0.0), (w * 0.4, h), &[(0.0, a, 1.0), (1.0, b, 1.0)]);
        if matches!(p, Paper::Busy) {
            for i in 0..160 {
                let (x, y) = ((i * 197 % 1600) as f32 / 1600.0 * w, (i * 331 % 1000) as f32 / 1000.0 * h);
                g.fill_round(rect(x, y, 90.0, 60.0), 12.0, if i % 3 == 0 { 0xf4efe0 } else { 0x20343a }, 0.8);
            }
        }
    }

    /// Draws a desktop of widgets on a wallpaper: BGRA, and the board.
    fn scene(p: Paper, w: u32, h: u32, d: &Desktop, k: &Known) -> (Vec<u8>, Board) {
        let mut o = Offscreen::new(w, h, 1.0).unwrap();
        let (fw, fh) = (w as f32, h as f32);
        let bare = o.render(|g| {
            g.begin();
            paint(g, p, fw, fh);
        }).unwrap();
        let mut board = Board::new((fw, fh), Arc::new(Picture::from_pixels("test", &bare, w, h)));
        let f = facts(k);
        board.bring(d, &Sizes { g: o.gfx(), facts: &f });
        let glass = {
            let g = o.gfx();
            g.bitmap(&bare, w, h).and_then(|b| g.blurred(fw, fh, 14.0, |g| g.picture(&b, rect(0.0, 0.0, fw, fh), 1.0)))
        };
        let px = o.render(|g| {
            g.begin();
            paint(g, p, fw, fh);
            g.nested(|g| {
                for i in 0..board.items.len() {
                    let it = &board.items[i];
                    let tone = it.tone.as_ref().unwrap();
                    let whole = Whole { kind: it.kind, look: &it.look, tone, side: it.align(), unit: board.unit(i), inner: it.inner, pad: it.pad };
                    let (kind, node) = (Type::of(&it.look), content(it.kind, &it.look, &f));
                    let (pw, ph) = whole.size();
                    let (cx, cy) = it.rect.centre();
                    let at = ((cx - pw / 2.0).round(), (cy - ph / 2.0).round());
                    let one = g.offscreen(pw, ph, |g| {
                        whole.draw(g, &kind, &node, &Ground { glass: glass.as_ref().map(|b| Glass { bitmap: b, next: None, per: 1.0 }), picture: None, at });
                    });
                    g.transform(Matrix3x2::identity());
                    if let Some(b) = one {
                        g.picture(&b, rect(at.0, at.1, pw, ph), tone.opacity);
                    }
                }
            });
        }).unwrap();
        (px, board)
    }

    /// Kinds in rows across the scene, at `zoom`.
    fn rows(of: &[&'static Kind], own: &Own, zoom: f32, across: usize, cell: (f32, f32)) -> Desktop {
        let mut d = Desktop::default();
        for (i, k) in of.iter().enumerate() {
            let mut o = filled();
            o.extend(own.clone());
            d.items.push(Kept { id: i as u64 + 1, kind: k.id.into(), zoom, own: o, spot: (0, 0), off: (30.0 + (i % across) as f32 * cell.0, 30.0 + (i / across) as f32 * cell.1), ..Default::default() });
        }
        d
    }

    /// Writes a picture where `NIGHTSKY_PICTURES` says, to be looked at.
    fn keep(name: &str, px: &[u8], w: u32, h: u32) {
        if let Some(dir) = std::env::var_os("NIGHTSKY_PICTURES") {
            let mut out = Vec::with_capacity(px.len() + 8);
            out.extend(w.to_le_bytes());
            out.extend(h.to_le_bytes());
            out.extend(px);
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.bgra")), out).unwrap();
        }
    }

    #[test]
    fn every_kind_draws_within_its_box() {
        let k = known();
        for (name, p) in [("dark", Paper::Dark), ("light", Paper::Light), ("busy", Paper::Busy)] {
            for (n, of) in KINDS.iter().collect::<Vec<_>>().chunks(14).enumerate() {
                let d = rows(of, &Own::new(), 0.85, 4, (400.0, 250.0));
                let (px, board) = scene(p, 1600, 1000, &d, &k);
                assert_eq!(board.items.len(), of.len());
                for it in &board.items {
                    assert!(it.natural.0 > 1.0 && it.natural.1 > 0.9, "{}: {:?}", it.kind.id, it.natural);
                }
                keep(&format!("{name}-{n}"), &px, 1600, 1000);
            }
        }
    }

    /// Every kind at its smallest and largest, over each wallpaper, with
    /// nothing known and with a lot to say, in 12 and 24 hours: it stays on
    /// the screen, reads, and has no letter cut off at its edge.
    #[test]
    fn every_kind_at_its_limits() {
        let long = json!({ "list": [["Send the invoice to the accountant before the end of the month, with the receipts", true], ["Donaudampfschifffahrtsgesellschaftskapitän", false]], "note": "Ring the garage about the winter tyres before Friday and ask whether they kept the old ones", "words": "Rindfleischetikettierungsüberwachungsaufgabenübertragungsgesetz", "day_name": "Our trip to Llanfairpwllgwyngyllgogerychwyrndrobwllllantysiliogogogoch", "day": "2029-02-06" });
        let nothing = Known { feed: Feed::default(), pc: Pc::default(), at: Instant::now() };
        let full = known();
        let mut o = Offscreen::new(1600, 1000, 1.0).unwrap();
        for (p, k, own, h24) in [(Paper::Dark, &nothing, json!({}), true), (Paper::Light, &full, long.clone(), false), (Paper::Busy, &nothing, long.clone(), false), (Paper::Busy, &full, json!({ "seconds": true }), true)] {
            let bare = o.render(|g| {
                g.begin();
                paint(g, p, 1600.0, 1000.0);
            }).unwrap();
            let picture = Arc::new(Picture::from_pixels("test", &bare, 1600, 1000));
            // Wednesday 23 September, as long as a day gets.
            let f = Facts { h24, local: Local { month: 9, day: 23, weekday: 3, ..facts(k).local }, ..facts(k) };
            for (kind, zoom) in KINDS.iter().flat_map(|k| [(k, 0.0), (k, 1.0), (k, 99.0)]) {
                let said = format!("{} at {zoom}", kind.id);
                let mut board = Board::new((1600.0, 1000.0), picture.clone());
                let own = own.as_object().unwrap().clone();
                board.bring(&Desktop { items: vec![Kept { id: 1, kind: kind.id.into(), zoom, own, spot: (1, 1), ..Default::default() }], ..Default::default() }, &Sizes { g: o.gfx(), facts: &f });
                let it = &board.items[0];
                let r = it.rect;
                assert!(r.x >= -0.5 && r.y >= -0.5 && r.x + r.w <= 1600.5 && r.y + r.h <= 1000.5, "{said}: {r:?}");
                let tone = it.tone.as_ref().unwrap();
                assert!(tone.contrast >= 3.0, "{said}: {}", tone.contrast);
                // Its letters alone, nothing round them.
                let tone = Tone { back: 0.0, halo: 0.0, ..tone.clone() };
                let whole = Whole { kind: it.kind, look: &it.look, tone: &tone, side: it.align(), unit: board.unit(0), inner: it.inner, pad: it.pad };
                let (w, h) = whole.size();
                let (w, h) = (w.ceil() as u32, h.ceil() as u32);
                let mut one = Offscreen::new(w, h, 1.0).unwrap();
                let px = one.render(|g| {
                    g.begin();
                    g.nested(|g| {
                        whole.over(g, &Type::of(&it.look), &content(it.kind, &it.look, &f));
                    });
                }).unwrap();
                // An accent or a slanted letter reaches out a little.
                let out = (whole.room() - 0.3 * whole.em()).max(0.0);
                let ink = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize] > 24;
                let beyond = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| (*x as f32) < out || (*y as f32) < out || *x as f32 > w as f32 - out || *y as f32 > h as f32 - out).find(|(x, y)| ink(*x, *y));
                assert_eq!(beyond, None, "{said}: drawn beyond its box, {w}×{h}, room {}", whole.room());
            }
        }
    }

    #[test]
    fn every_panel_look_draws() {
        let k = known();
        let kinds = ["clock/date", "weather/now", "date/month", "day/next"];
        for (name, p) in [("dark", Paper::Dark), ("light", Paper::Light), ("busy", Paper::Busy)] {
            let mut d = Desktop::default();
            for (i, look) in PRESETS.iter().enumerate() {
                let mut own = filled();
                own.extend(preset(look).unwrap());
                if i % 5 == 4 {
                    own.insert("tilt".into(), json!(-6));
                }
                d.items.push(Kept { id: i as u64 + 1, kind: kinds[i % 4].into(), zoom: 0.85, own, spot: (0, 0), off: (40.0 + (i % 4) as f32 * 390.0, 40.0 + (i / 4) as f32 * 320.0), ..Default::default() });
            }
            let (px, _) = scene(p, 1600, 1000, &d, &k);
            keep(&format!("panels-{name}"), &px, 1600, 1000);
        }
    }

    #[test]
    fn typefaces_and_effects_draw() {
        let k = known();
        let mut d = Desktop::default();
        for (i, face) in super::pen::TYPES.iter().map(|t| t.0).chain(["pc:Georgia", "pc:No such font"]).enumerate() {
            let effect = ["auto", "none", "shadow", "outline", "glow"][i % 5];
            for (j, kind) in ["clock/date", "music/title"].into_iter().enumerate() {
                let mut own = filled();
                own.extend(json!({ "font": face, "effect": effect, "caps": i % 3 == 2 }).as_object().unwrap().clone());
                d.items.push(Kept { id: (i * 2 + j) as u64 + 1, kind: kind.into(), zoom: 0.85, own, spot: (0, 0), off: (40.0 + (i % 4) as f32 * 390.0, 40.0 + (i / 4) as f32 * 460.0 + j as f32 * 220.0), ..Default::default() });
            }
        }
        let (px, _) = scene(Paper::Busy, 1600, 1000, &d, &k);
        keep("faces", &px, 1600, 1000);
    }
}
