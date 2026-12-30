//! A test style of three modules on three tiers, for the module engine's
//! tests and previews: a station row along the dock (tier 1), a wing at the
//! left (tier 2) and the main screen (tier 3), with real gaps between them.
//! Each face wears its tier's kit; the stations stand forward with the focus
//! on NOW, and for a call. Its words are made up.

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};

use super::super::gfx::{Gfx, rect};
#[cfg(test)]
use super::super::motion::PLATE;
use super::super::motion::{CONTENT, SLIDE};
use super::body::{View, box_key};
use super::input::{Group, Spot};
use super::module::{Material, ModId, Module, Stance, Tier};
use super::conductor::Act;
use super::parts::{Channel, Look, Loop, PartId, Parts, key_of};
use super::place::{Rect, SheetBox};
use super::rig::{Kind, Leader, Piece, Ride, Rig, RigId, Route};
#[cfg(test)]
use super::rig::leader_cues;
use super::style::{Cue, Layout, Style, Type, chip, haze, rim, ticks, top_edge, words};
use super::tier;

pub(crate) struct Trio;

/// The modules, back to front.
pub(crate) const STATIONS: ModId = ModId(0);
pub(crate) const WING: ModId = ModId(1);
pub(crate) const MAIN: ModId = ModId(2);

/// The wing's own words, and the stations'.
const WING_WORDS: PartId = PartId::Own(70);
const STATION_WORDS: PartId = PartId::Own(71);
/// The minute line under the wing's words: it fills across each minute.
pub(crate) const MINUTE: PartId = PartId::Own(74);
/// The sheen an act passes across the wing.
pub(crate) const SHEEN: PartId = PartId::Act(0);
/// The clock in the main screen's header: a value, refreshed in place.
pub(crate) const CLOCK: PartId = PartId::Own(75);

/// How solid a face is over its glass: thick enough to read over a white window.
const FACE: f32 = 0.9;

/// Where the three stand on the sheet, as drawn: (stations, wing, main). The
/// spacing: the wing 35 DIPs from the main screen, its top 16 under the main
/// screen's and its foot 19 below; the station row 36 under the main screen.
pub(crate) fn boxes(b: &SheetBox) -> (Rect, Rect, Rect) {
    let (w, h) = (b.sheet.w, b.sheet.h);
    let main_h = (h * 0.65).round();
    let wing = Rect::new(12.0, 66.0, (w * 0.165).round(), 50.0 + main_h + 19.0 - 66.0);
    let mx = wing.right() + 35.0;
    let main = Rect::new(mx, 50.0, (w - mx - 12.0).min(740.0), main_h);
    let sy = main.bottom() + 36.0;
    let stations = Rect::new(14.0, sy, w - 28.0, (h - sy - 4.0).max(40.0));
    (stations, wing, main)
}

fn line_at(main: Rect) -> Rect {
    Rect::new(main.x + 20.0, main.y + 44.0, main.w - 40.0, 44.0)
}

fn row_at(main: Rect, k: usize) -> Rect {
    Rect::new(main.x + 20.0, main.y + 104.0 + k as f32 * 40.0, main.w - 40.0, 34.0)
}

fn rows(main: Rect, view: &View) -> usize {
    view.rows.len().min(((main.h - 120.0) / 40.0).max(0.0) as usize)
}

/// A face in its module's layout: the cut shape filled, what lands on it from
/// in front, the haze and the top-lit edge under its words, the ticks and the
/// rim, and its header: the number chip and its name.
fn face(g: &Gfx, m: &Module, number: &str, name: &str, aside: &str, landed: Option<&ID2D1Bitmap1>) {
    let tk = g.theme.clone();
    let Some(shape) = g.polygon(&m.layout_outline()) else { return };
    g.fill(&shape, tk.screen, FACE.min(tk.face()));
    tier::received(g, m, landed);
    haze(g, m);
    top_edge(g, m);
    ticks(g, m);
    rim(g, m);
    let r = m.layout();
    chip(g, m, Rect::new(r.x + 18.0, r.y + 12.0, 30.0, 20.0), number);
    words(g, name, Type::mono(13.0).spaced(0.12), Rect::new(r.x + 56.0, r.y + 12.0, r.w * 0.3, 20.0), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    // Further along the header: on the stations, under where the main screen's shadow lands.
    words(g, aside, Type::mono(13.0).spaced(0.08), Rect::new(r.x + r.w * 0.42, r.y + 12.0, r.w * 0.3, 20.0), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// The rig: a post at each end of the sheet and the beam along its top
/// (behind everything), a collar gripping the station row's edge, the wing's two hangers from the beam with nodes where
/// they hold it; a tracer up the left post, along the beam and down a hanger;
/// and, while the stations stand forward, a leader from the main screen down
/// the gap beside it to the station row.
pub(crate) fn rig_of(b: &SheetBox, view: &View) -> Rig {
    let (w, h) = (b.sheet.w, b.sheet.h);
    let (stations, wing, main) = boxes(b);
    let back = |n| RigId { at: STATIONS, over: false, n };
    let hx = [wing.x + (wing.w * 0.2).round(), wing.x + (wing.w * 0.8).round()];
    let mut pieces = vec![
        Piece::new(back(0), Rect::new(0.0, 0.0, super::rig::POST, h), Kind::Bar),
        Piece::new(back(1), Rect::new(w - super::rig::POST, 0.0, super::rig::POST, h), Kind::Bar),
        Piece::new(back(2), Rect::new(0.0, 0.0, w, 6.0), Kind::Bar),
        // A collar on the left post, gripping the station row's edge, over it.
        Piece::new(RigId { at: STATIONS, over: true, n: 3 }, Rect::new(0.0, stations.y + 22.0, 22.0, 14.0), Kind::Collar).riding(Ride::Still),
    ];
    for (n, x) in hx.iter().enumerate() {
        pieces.push(Piece::new(RigId { at: WING, over: false, n: n as u8 }, Rect::new(x - 2.0, 0.0, 4.0, wing.y + 4.0), Kind::Bar));
        pieces.push(Piece::new(RigId { at: WING, over: true, n: n as u8 }, Rect::new(x - 3.0, wing.y - 3.0, 6.0, 6.0), Kind::Collar));
    }
    let tracers = vec![Route::new(&[(3.0, h), (3.0, 3.0), (hx[0], 3.0), (hx[0], wing.y)])];
    let calling = !view.side.data.needs.is_empty();
    let leaders = if calling || view.spot.group == Group::Now {
        let gx = ((wing.right() + main.x) / 2.0).round();
        let y = main.y + 140.0;
        vec![Leader { route: Route::new(&[(main.x, y), (gx, y), (gx, stations.y)]), first: 0, warn: calling, from: Some(MAIN), to: Some(STATIONS) }]
    } else {
        Vec::new()
    };
    Rig { pieces, leaders, tracers }
}

impl Trio {
    /// The three for `view`: the stations stand forward with the focus on
    /// NOW and for a call, the wing with the focus on AROUND.
    pub(crate) fn mods(b: &SheetBox, view: &View) -> Vec<Module> {
        let (stations, wing, main) = boxes(b);
        let calling = !view.side.data.needs.is_empty();
        let station = if calling { Stance::Call } else if view.spot.group == Group::Now { Stance::Forward } else { Stance::Rest };
        let winged = if view.spot.group == Group::Around { Stance::Forward } else { Stance::Rest };
        let frame = super::rig::frame(b);
        vec![
            Module { stance: station, ..Module::new(STATIONS.0, stations, Tier::Station, Material::Console).cut([10.0, 10.0, 0.0, 0.0], b.form).holding([STATION_WORDS]).framed(frame) },
            Module { stance: winged, ..Module::new(WING.0, wing, Tier::Wing, Material::Frost).cut([20.0, 0.0, 0.0, 0.0], b.form).holding([WING_WORDS, MINUTE, SHEEN]).framed(frame) },
            Module::new(MAIN.0, main, Tier::Main, Material::Screen).cut([16.0, 16.0, 0.0, 0.0], b.form).holding([PartId::Line, PartId::Caret, PartId::Results, CLOCK]).framed(frame),
        ]
    }
}

impl Style for Trio {
    fn modules(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Module> {
        let _ = lay;
        Trio::mods(b, view)
    }

    fn layout(&self, b: &SheetBox, view: &View) -> Layout {
        let (_, _, main) = boxes(b);
        let spots = (0..rows(main, view)).map(|at| (Spot { group: Group::Centre, at }, row_at(main, at))).collect();
        Layout { line: line_at(main), spots, ..Layout::default() }
    }

    fn rig(&self, b: &SheetBox, view: &View, lay: &Layout) -> Rig {
        let _ = lay;
        rig_of(b, view)
    }

    fn values(&self) -> Vec<PartId> {
        vec![CLOCK]
    }

    /// Two acts: a sheen passes across the wing's face; a pulse of power
    /// climbs the left post and runs along the beam to the wing.
    fn acts(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Act> {
        let _ = lay;
        let mods = Trio::mods(b, view);
        let wing = &mods[1];
        let travel = wing.layout().w - 56.0;
        let sheen = vec![
            Cue::new(SHEEN, Look::faded(0.0), Look { dx: travel, ..Look::default() }, CONTENT),
            Cue::new(SHEEN, Look::faded(0.0), Look::default(), SLIDE),
            Cue::new(SHEEN, Look::default(), Look::faded(0.0), CONTENT).after(520.0),
        ];
        let route = rig_of(b, view).tracers[0];
        let (xs, ys): (Vec<f32>, Vec<f32>) = route.points().iter().copied().unzip();
        let (l, t) = (xs.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MAX, f32::min));
        let bounds = Rect::new(l, t, xs.iter().copied().fold(f32::MIN, f32::max) - l, ys.iter().copied().fold(f32::MIN, f32::max) - t);
        vec![
            Act { module: WING, cues: sheen, ms: 1000.0, area: wing.rect, under_words: false, lends: None, shaft: 0 },
            Act { module: STATIONS, cues: vec![Cue::new(PartId::Tracer(0), Look::default(), Look::default(), SLIDE).along(route)], ms: 520.0, area: bounds, under_words: false, lends: None, shaft: 0 },
        ]
    }

    fn draw(&self, parts: &mut Parts, g: &Gfx, b: &SheetBox, view: &View, lay: &Layout) -> bool {
        let _ = lay;
        let k = box_key(g, b);
        let mods = Trio::mods(b, view);
        let mut drawn = false;
        for (m, (number, name, aside)) in mods.iter().zip([("02", "STATIONS", "4 NOTICES · 2 DESKTOPS"), ("L", "FOCUS", ""), ("01", "SEARCH", "")]) {
            let landed = parts.landed(m.id);
            let key = key_of(&(k, m.stance, landed.as_ref().map(windows::core::Interface::as_raw).map(|p| p as usize)));
            drawn |= parts.set(g, PartId::Face(m.id), m.layout(), key, |g| face(g, m, number, name, aside, landed.as_ref()));
        }
        let tk = g.theme.clone();
        // The wing's words, laid out at its size by distance.
        let wing = mods[1].layout();
        let inside = Rect::new(wing.x + 18.0, wing.y + 46.0, wing.w - 36.0, 124.0);
        drawn |= parts.set(g, WING_WORDS, inside, key_of(&k), |g| {
            words(g, "25:00", Type::display(40.0), Rect::new(inside.x, inside.y, inside.w, 56.0), tk.signal, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            words(g, "Write the brief", Type::ui(14.0), Rect::new(inside.x, inside.y + 64.0, inside.w, 20.0), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            words(g, "3 of 4 today", Type::ui(13.0), Rect::new(inside.x, inside.y + 90.0, inside.w, 20.0), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        });
        // The minute line: a compositor loop filling across the minute, begun
        // from the wall clock and begun again each minute; in Calm, still, a
        // step each second.
        let line = Rect::new(inside.x, inside.y + 118.0, inside.w, 2.0);
        drawn |= parts.set(g, MINUTE, line, key_of(&k), |g| g.fill_round(rect(line.x, line.y, line.w, line.h), 0.0, tk.accent, 1.0));
        let phase = f32::from(view.seconds) / 60.0;
        parts.set_loop(MINUTE, Some(Loop { channel: Channel::ScaleX, from: 0.0, to: 1.0, period: if view.lively { 60.0 } else { 0.0 }, phase, key: key_of(&(&view.clock, view.lively, if view.lively { 0 } else { view.seconds })), steps: 0 }));
        // The sheen an act passes across the wing: a soft band, unseen at rest.
        let band = Rect::new(wing.x, wing.y, 56.0, wing.h);
        drawn |= parts.set(g, SHEEN, band, key_of(&k), |g| {
            g.fill_linear(rect(band.x, band.y, band.w, band.h), (band.x, band.y), (band.right(), band.y), &[(0.0, 0xFFFFFF, 0.0), (0.5, 0xFFFFFF, 0.09), (1.0, 0xFFFFFF, 0.0)]);
        });
        // The stations' words and a meter, its colour atmospheric.
        let st = &mods[0];
        let row = st.layout();
        let inside = Rect::new(row.x + 18.0, row.y + 44.0, row.w - 36.0, 70.0);
        let meter = tier::decoration(&tk, st, tk.accent);
        drawn |= parts.set(g, STATION_WORDS, inside, key_of(&(k, st.stance)), |g| {
            words(g, "Low Tide · Harbour Lights", Type::ui(14.0), Rect::new(inside.x, inside.y, inside.w * 0.5, 22.0), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            words(g, "Deep work · 18:42 left", Type::ui(13.0), Rect::new(inside.x, inside.y + 26.0, inside.w * 0.5, 20.0), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            g.fill_round(rect(inside.x + inside.w * 0.55, inside.y + 8.0, inside.w * 0.4, 6.0), 1.0, tk.line_strong, 1.0);
            g.fill_round(rect(inside.x + inside.w * 0.55, inside.y + 8.0, inside.w * 0.4 * 0.64, 6.0), 1.0, meter, 1.0);
        });
        let main = mods[2].layout();
        let clock = Rect::new(main.right() - 120.0, main.y + 12.0, 100.0, 20.0);
        let time = format!("{}:{:02}", view.clock, view.seconds);
        drawn |= parts.set(g, CLOCK, clock, key_of(&(k, &time)), |g| words(g, &time, Type::mono(14.0), clock, tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING));
        let line = line_at(main);
        drawn |= parts.set(g, PartId::Line, line, key_of(&(k, &view.line)), |g| {
            g.fill_round(rect(line.x, line.y, line.w, line.h), 4.0, tk.raise, 1.0);
            g.stroke_round(rect(line.x, line.y, line.w, line.h), 4.0, tk.line_strong, 1.0, 1.0);
            words(g, &view.line, Type::ui(20.0), Rect::new(line.x + 14.0, line.y, line.w - 28.0, line.h), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        });
        let caret = Rect::new(line.x + 16.0 + super::style::width(g, &view.line, Type::ui(20.0)), line.y + 11.0, 2.0, 22.0);
        drawn |= parts.set(g, PartId::Caret, caret, key_of(&k), |g| g.fill_round(rect(caret.x, caret.y, caret.w, caret.h), 0.0, tk.signal, 1.0));
        let n = rows(main, view);
        let all = Rect::new(main.x + 20.0, main.y + 104.0, main.w - 40.0, (n as f32 * 40.0).max(1.0));
        drawn |= parts.set(g, PartId::Results, all, key_of(&(k, &view.rows, view.selected)), |g| {
            for (at, row) in view.rows.iter().take(n).enumerate() {
                let r = row_at(main, at);
                if view.selected == Some(at) {
                    g.fill_round(rect(r.x, r.y, r.w, r.h), 3.0, tk.hot_shade, 1.0);
                }
                let ink = if view.selected == Some(at) { tk.hot_ink } else { tk.ink };
                words(g, &row.title, Type::ui(15.0), Rect::new(r.x + 12.0, r.y, r.w - 120.0, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                words(g, "App", Type::ui(13.0), Rect::new(r.right() - 100.0, r.y, 88.0, r.h), if view.selected == Some(at) { tk.hot_ink } else { tk.soft }, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
        });
        drawn
    }

}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use nightsky_theme::Form;

    use super::super::super::gfx::{Gfx, Offscreen};
    use super::super::module::inside;
    use super::super::place::{sample_dock, sheet_box};
    use super::super::{Stand, draw_sheet, put_looks, sample_view, stand, style};
    use super::*;

    /// A 1366 × 768 screen's sheet at 100%, and the screen.
    fn sheet() -> (SheetBox, Rect) {
        let s = Rect::new(0.0, 0.0, 1366.0, 768.0);
        (sheet_box(s, 1.0, Some(sample_dock(s, Form::Clamp)), Form::Clamp), s)
    }

    /// The sheet in `style` at rest, with `looks` laid over it, as the screen
    /// shows it over a plain `backdrop`, the caret off.
    fn shown(style: &dyn Style, looks: &HashMap<PartId, Look>, backdrop: u32) -> (Vec<u8>, Parts, SheetBox) {
        shown_in(nightsky_theme::by_id("graphite"), &sample_view(), style, looks, backdrop)
    }

    /// The same in `theme`, showing `view`.
    fn shown_in(theme: nightsky_theme::Theme, view: &View, style: &dyn Style, looks: &HashMap<PartId, Look>, backdrop: u32) -> (Vec<u8>, Parts, SheetBox) {
        shown_on(theme, view, style, looks, backdrop, false)
    }

    /// The same, with Start's stage between the desktop and the sheet when
    /// `staged`, all the way in.
    fn shown_on(theme: nightsky_theme::Theme, view: &View, style: &dyn Style, looks: &HashMap<PartId, Look>, backdrop: u32, staged: bool) -> (Vec<u8>, Parts, SheetBox) {
        let (b, screen) = sheet();
        let mut off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        off.set_theme(std::sync::Arc::new(super::super::super::gfx::in_our_fonts(theme)));
        let view = view.clone();
        let lay = style.layout(&b, &view);
        let mut parts = Parts::default();
        draw_sheet(style, &mut parts, off.gfx(), &b, &view, &lay);
        put_looks(&mut parts, looks, false);
        let st = stand(&b);
        let pixels = off
            .render(|g: &Gfx| {
                g.begin();
                g.fill_round(rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
                if staged {
                    super::super::stage(g, screen, 1.0);
                }
                parts.compose(g, Stand { x: b.sheet.x - super::super::MARGIN + st.x, y: b.sheet.y - super::super::MARGIN + st.y, ..st });
            })
            .unwrap();
        (pixels, parts, b)
    }

    fn px(pixels: &[u8], w: u32, (x, y): (f32, f32)) -> [u8; 3] {
        let i = ((y as u32 * w + x as u32) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    }

    /// Every module's shadow and the leader hidden, to see what's under them.
    fn no_shadows() -> HashMap<PartId, Look> {
        let shadows = [STATIONS, WING, MAIN].into_iter().map(|m| (PartId::Shadow(m), Look::faded(0.0)));
        shadows.chain((0..3).map(|n| (PartId::Lead(n), Look::faded(0.0)))).collect()
    }

    /// The view with nothing needing you, and the highlight in `group`.
    fn quiet(group: Group) -> View {
        let mut view = sample_view();
        let mut data = view.side.data.as_ref().clone();
        data.hide(&[super::super::data::Section::Needs]);
        view.side.take(data);
        view.spot.group = group;
        view
    }

    /// The three's glass, as their parts hold them with the glass showing.
    fn held(looks: &HashMap<PartId, Look>) -> (Parts, SheetBox) {
        let (b, _) = sheet();
        let mut parts = Parts::default();
        parts.hold(&Trio::mods(&b, &sample_view()), true);
        put_looks(&mut parts, looks, true);
        (parts, b)
    }

    #[test]
    fn pane_zero_is_cut_to_each_module_and_not_the_gaps() {
        let (parts, b) = held(&HashMap::new());
        let (stations, wing, main) = boxes(&b);
        let mods = Trio::mods(&b, &sample_view());
        let cuts = parts.cuts();
        // Each tier's pane is cut to its own modules' outlines, and shows.
        assert_eq!(cuts[0], (vec![mods[2].outline.clone()], 1.0), "pane 0: Windows' own blur, the main screen");
        assert_eq!(cuts[1], (vec![mods[1].outline.clone()], 1.0), "pane 1: more blurred, the wing");
        assert_eq!(cuts[2], (vec![mods[0].outline.clone()], 1.0), "pane 2: the most blurred, the stations");
        let all: Vec<&Vec<(f32, f32)>> = cuts.iter().flat_map(|(o, _)| o).collect();
        let panes_at = |p: (f32, f32)| (0..3).filter(|&k| cuts[k].0.iter().any(|o| inside(o, p))).collect::<Vec<_>>();
        // Each module's middle is under its own tier's glass only.
        for (r, pane) in [(main, 0), (wing, 1), (stations, 2)] {
            assert_eq!(panes_at((r.x + r.w / 2.0, r.y + r.h / 2.0)), vec![pane], "{r:?}");
        }
        // The gaps between them are under no glass at all.
        let gaps = [(wing.right() + 17.0, main.y + 100.0), (main.x + main.w / 2.0, main.bottom() + 18.0), (wing.x + 40.0, wing.bottom() + 8.0), (main.x + 4.0, main.y + 4.0)];
        for gap in gaps {
            assert!(all.iter().all(|o| !inside(o, gap)), "{gap:?} is in a gap, so no pane covers it");
        }

        // The cut follows a module that moves, and leaves out one faded away.
        let mut looks = HashMap::new();
        looks.insert(PartId::Module(MAIN), Look::moved(10.0, -4.0));
        looks.insert(PartId::Module(WING), Look::faded(0.0));
        let (parts, _) = held(&looks);
        let cuts = parts.cuts();
        assert_eq!(cuts[0].0, vec![mods[2].outline.iter().map(|&(x, y)| (x + 10.0, y - 4.0)).collect::<Vec<_>>()]);
        assert_eq!(cuts[1], (Vec::new(), 0.0), "the wing faded out takes its glass with it");

        // Without glass in the theme, the panes are cut but don't show.
        let mut parts = Parts::default();
        parts.hold(&Trio::mods(&b, &sample_view()), false);
        assert!(parts.cuts().iter().all(|(o, opacity)| o.len() == 1 && *opacity == 0.0));

        // A style without modules leaves the panes to its body, as before.
        let mut parts = Parts::default();
        parts.hold(&style::Placeholder.modules(&b, &sample_view(), &Layout::default()), true);
        assert!(parts.cuts().iter().all(|(o, _)| o.is_empty()));
        assert_eq!(parts.modules().count(), 0);
    }

    #[test]
    fn a_gap_shows_the_stage() {
        let backdrop = 0x1C2230;
        let theme = nightsky_theme::by_id("graphite");
        let staged = |looks: &HashMap<PartId, Look>| shown_on(theme.clone(), &sample_view(), &Trio, looks, backdrop, true);
        let (pixels, parts, b) = staged(&no_shadows());
        let (shaded, ..) = staged(&HashMap::new());
        let (_, wing, main) = boxes(&b);
        assert!(!parts.has(PartId::Body), "a style with modules has no slab under them");
        let on_screen = |(x, y): (f32, f32)| (b.sheet.x + x, b.sheet.y + y);
        // The desktop under the stage's dim, in the theme's screen colour.
        let (tint, a) = super::super::backdrop::tint(&theme);
        let mix = |d: u32, t: u32| ((d & 0xFF) as f32 * (1.0 - a) + (t & 0xFF) as f32 * a).round() as i32;
        let wanted = [mix(backdrop, tint), mix(backdrop >> 8, tint >> 8), mix(backdrop >> 16, tint >> 16)];
        for gap in [(wing.right() + 17.0, main.y + 100.0), (main.x + main.w / 2.0, main.bottom() + 18.0)] {
            let got = px(&pixels, 1366, on_screen(gap));
            assert!((0..3).all(|c| (got[c] as i32 - wanted[c]).abs() <= 2), "{gap:?}: the stage over the desktop, {got:?} not {wanted:?}");
            assert!(parts.cuts().iter().all(|(o, _)| o.iter().all(|o| !inside(o, gap))), "{gap:?}: and no pane of Start's own over it");
            // A shadow may fall there: it only darkens the desktop.
            let s = px(&shaded, 1366, on_screen(gap));
            assert!((0..3).all(|c| s[c] <= got[c]), "{gap:?}: {s:?}");
        }
        let wanted = wanted.map(|c| c as u8);
        // A module's face isn't the stage.
        assert_ne!(px(&pixels, 1366, on_screen((main.x + 30.0, main.bottom() - 30.0))), wanted);
        // Today's slab covers the same place.
        let (today, _, _) = shown(&style::Placeholder, &HashMap::new(), backdrop);
        assert_ne!(px(&today, 1366, on_screen((wing.right() + 17.0, main.y + 100.0))), wanted);
    }

    #[test]
    fn a_modules_look_moves_all_its_parts_together() {
        let backdrop = 0x1C2230;
        // The shadows hidden: the wing's falls under the main screen's edge.
        let (rest, parts, b) = shown(&Trio, &no_shadows(), backdrop);
        let (_, wing, main) = boxes(&b);
        for id in [PartId::Face(MAIN), PartId::Line, PartId::Caret, PartId::Results] {
            assert_eq!(parts.held_by(id), Some(MAIN), "{id:?}");
        }
        assert_eq!(parts.held_by(WING_WORDS), Some(WING));
        // The main screen moved by (24, 12): everything it holds moves with it, the rest stays.
        let (dx, dy) = (24.0, 12.0);
        let mut looks = no_shadows();
        looks.insert(PartId::Module(MAIN), Look::moved(dx, dy));
        let (moved, _, _) = shown(&Trio, &looks, backdrop);
        let (ox, oy) = (b.sheet.x as u32, b.sheet.y as u32);
        let at = |p: &[u8], x: u32, y: u32| px(p, 1366, (x as f32, y as f32));
        let mut checked = 0;
        for y in (main.y as u32 + 1..main.bottom() as u32 - 1).step_by(3) {
            for x in (main.x as u32 + 1..main.right() as u32 - 1).step_by(3) {
                assert_eq!(at(&moved, ox + x + dx as u32, oy + y + dy as u32), at(&rest, ox + x, oy + y), "({x}, {y}) of the main screen");
                checked += 1;
            }
        }
        assert!(checked > 10_000);
        for y in (wing.y as u32..wing.bottom() as u32).step_by(5) {
            for x in (wing.x as u32..wing.right() as u32).step_by(5) {
                assert_eq!(at(&moved, ox + x, oy + y), at(&rest, ox + x, oy + y), "the wing stays: ({x}, {y})");
            }
        }
        // One look fades all of it as one, and lays over the parts' own looks.
        let mut looks = no_shadows();
        looks.insert(PartId::Module(MAIN), Look::faded(0.0));
        let (gone, _, _) = shown(&Trio, &looks, backdrop);
        let line = line_at(main);
        for p in [(line.x + 20.0, line.y + 22.0), (main.x + 30.0, main.bottom() - 30.0), (main.x + 60.0, main.y + 120.0)] {
            assert_eq!(px(&gone, 1366, (b.sheet.x + p.0, b.sheet.y + p.1)), [0x30, 0x22, 0x1C], "{p:?}");
        }
        let mut looks = no_shadows();
        looks.insert(PartId::Module(MAIN), Look::moved(dx, dy));
        looks.insert(PartId::Line, Look::moved(0.0, 6.0));
        let (both, _, _) = shown(&Trio, &looks, backdrop);
        let mut line_only = no_shadows();
        line_only.insert(PartId::Line, Look::moved(dx, dy + 6.0));
        let (expected, _, _) = shown(&Trio, &line_only, backdrop);
        // Clear of what's found under the line, and of the main screen's right
        // edge: both stay with their module, which stands still in the other.
        // Inside the line's rounded box: its edges blend with what's behind.
        for y in (line.y as u32 + 4..line.bottom() as u32 - 6).step_by(2) {
            for x in (line.x as u32 + 4..line.right() as u32 - dx as u32 - 4).step_by(2) {
                assert_eq!(at(&both, ox + x + dx as u32, oy + y + dy as u32 + 6), at(&expected, ox + x + dx as u32, oy + y + dy as u32 + 6), "the line's own look rides on its module's: ({x}, {y})");
            }
        }
    }

    /// The build PC's screen in DIPs (2560 x 1600 at 125%), drawn at 100%.
    const BIG: (f32, f32) = (2048.0, 1280.0);

    /// The sheet in `theme`'s `mode` look and `style`, showing `view` at rest
    /// over `backdrop`, as `render` draws it for previews, in the theme's
    /// feel, calm or not; and the runs of words drawn. With `ink` off the
    /// words are left out, to see what lies under them.
    fn rendered(theme: &str, light: bool, view: &View, calm: bool, ink: bool, backdrop: u32) -> (Vec<u8>, Vec<super::super::style::Run>, SheetBox) {
        let screen = Rect::new(0.0, 0.0, BIG.0, BIG.1);
        let b = sheet_box(screen, 1.25, Some(sample_dock(screen, Form::Clamp)), Form::Clamp);
        let mode = if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark };
        let theme = nightsky_theme::resolve_for(theme, &[], mode).0;
        let mut off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        super::super::super::motion::set_feel(theme.motion, calm);
        off.set_theme(std::sync::Arc::new(theme));
        let mut view = view.clone();
        view.lively = !calm;
        super::super::style::INK.with(|i| i.set(ink));
        super::super::style::listen();
        let pixels = super::super::render(&mut off, &Trio, &b, screen, &view, None, false, backdrop).unwrap();
        let runs = super::super::style::heard();
        super::super::style::INK.with(|i| i.set(true));
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
        (pixels, runs, b)
    }

    fn lum(p: [u8; 3]) -> f32 {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(p[2]) + 0.7152 * lin(p[1]) + 0.0722 * lin(p[0])
    }

    #[test]
    fn each_tier_has_its_shadow_under_its_face() {
        let (_, parts, _) = shown(&Trio, &HashMap::new(), 0x1C2230);
        for m in [STATIONS, WING, MAIN] {
            assert!(parts.has(PartId::Shadow(m)), "{m:?} casts a shadow");
            assert_eq!(parts.held_by(PartId::Shadow(m)), Some(m), "{m:?}: its shadow moves with it");
            assert!(PartId::Shadow(m).rank() < PartId::Face(m).rank(), "{m:?}: under its face");
        }
        // Further forward, a deeper and stronger shadow.
        let theme = nightsky_theme::by_id("graphite");
        let s = [Tier::Station, Tier::Wing, Tier::Main].map(|t| tier::kit(&theme, t, Stance::Rest).shadow);
        assert!(s[0].drop < s[1].drop && s[1].drop < s[2].drop, "{s:?}");
        assert!(s[0].alpha < s[1].alpha && s[1].alpha < s[2].alpha, "{s:?}");
        // The hero's and the crown's shadows sit under them, drawn in at the sides.
        assert_eq!(Tier::Main.depth().cast, 10.0);
        assert_eq!(Tier::Crown.depth().cast, 10.0);
    }

    #[test]
    fn a_module_standing_forward_casts_a_longer_shadow() {
        let theme = nightsky_theme::by_id("graphite");
        for t in [Tier::Station, Tier::Wing, Tier::Main, Tier::Crown] {
            let (rest, fwd, call) = (tier::kit(&theme, t, Stance::Rest).shadow, tier::kit(&theme, t, Stance::Forward).shadow, tier::kit(&theme, t, Stance::Call).shadow);
            assert!(rest.drop < fwd.drop && fwd.drop < call.drop, "{t:?}: further");
            assert!(rest.blur < fwd.blur && fwd.blur < call.blur, "{t:?}: and softer");
        }
        // On the sheet: the stations with the focus on NOW cast further down.
        let (_, rest, _) = shown_in(nightsky_theme::by_id("graphite"), &quiet(Group::Centre), &Trio, &HashMap::new(), 0x1C2230);
        let (_, fwd, _) = shown_in(nightsky_theme::by_id("graphite"), &quiet(Group::Now), &Trio, &HashMap::new(), 0x1C2230);
        let (r, f) = (rest.at(PartId::Shadow(STATIONS)).unwrap(), fwd.at(PartId::Shadow(STATIONS)).unwrap());
        assert!(f.bottom() > r.bottom(), "{r:?} then {f:?}");
        // Standing forward is light in Calm too: no lift there, but its kit changes.
        let (a, b) = (tier::kit(&theme, Tier::Station, Stance::Rest), tier::kit(&theme, Tier::Station, Stance::Forward));
        assert_ne!(a.rim.1, b.rim.1, "the rim turns accent");
        assert_ne!(a.chip, b.chip, "the chip lights");
        assert!(a.haze.1 > 0.0 && b.haze.1 == 0.0, "the haze clears");
        assert_eq!(Stance::Forward.lift(), (6.0, 1.0), "its travel, Lively only: a lift, no grow (R10)");
    }

    #[test]
    fn shadows_are_drawn_once_per_open() {
        let (b, screen) = sheet();
        let off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        let mut view = sample_view();
        let mut parts = Parts::default();
        // An open, then a second ticking by every frame for a while, and typing.
        for frame in 0..30u16 {
            view.seconds = frame % 60;
            if frame == 10 {
                view.line.push('m');
            }
            let lay = Trio.layout(&b, &view);
            draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &lay);
            put_looks(&mut parts, &HashMap::new(), true);
        }
        let shadows = parts.drawn_ids.iter().filter(|id| matches!(id, PartId::Shadow(_))).count();
        assert_eq!(shadows, 3, "each module's shadow once: {:?}", parts.drawn_ids);
        let faces = parts.drawn_ids.iter().filter(|id| matches!(id, PartId::Face(_))).count();
        assert_eq!(faces, 3, "and each face once");
        let _ = screen;
    }

    #[test]
    fn back_tiers_are_dimmer_smaller_and_more_blurred() {
        let order = [Tier::Station, Tier::Wing, Tier::Main];
        let d = order.map(Tier::depth);
        for w in d.windows(2) {
            assert!(w[0].scale < w[1].scale, "smaller further back: {w:?}");
            assert!(w[0].decoration.1 < w[1].decoration.1 && w[0].decoration.0 < w[1].decoration.0, "dimmer and greyer decoration further back: {w:?}");
            assert!(w[0].blur > w[1].blur, "more blurred glass further back: {w:?}");
            assert!(w[0].haze > w[1].haze || w[1].haze == 0.0 && w[0].haze > 0.0, "more haze further back: {w:?}");
            assert!(w[0].bevel < w[1].bevel, "a thinner body further back: {w:?}");
        }
        assert_eq!(d.map(|d| d.scale), [0.95, 0.97, 1.0]);
        assert_eq!([Tier::Station, Tier::Wing, Tier::Main, Tier::Crown].map(|t| t.depth().bevel), [1.5, 2.0, 3.0, 2.5]);
        // The rim is brightest on the main screen, dimmer behind; a decoration
        // colour is drawn dimmer and greyer further back, a word never.
        for theme in ["sortie", "graphite", "bridge"] {
            let t = nightsky_theme::by_id(theme);
            let rims = order.map(|tier| nightsky_theme::contrast(tier::kit(&t, tier, Stance::Rest).rim.1, t.screen));
            assert!(rims[0] <= rims[1] && rims[1] <= rims[2], "{theme}: {rims:?}");
            let (b, _) = sheet();
            let mods = Trio::mods(&b, &quiet(Group::Centre));
            let bright = mods.iter().map(|m| nightsky_theme::luminance(tier::decoration(&t, m, t.accent))).collect::<Vec<_>>();
            assert!(bright[0] < bright[1] && bright[1] < bright[2], "{theme}: {bright:?}");
        }
    }

    #[test]
    fn type_stays_at_least_12_dip_after_size_by_distance() {
        for (theme, light) in [("sortie", false), ("washi", true), ("bridge", false)] {
            for view in [quiet(Group::Centre), quiet(Group::Now), sample_view()] {
                let (_, runs, _) = rendered(theme, light, &view, false, true, 0x000000);
                assert!(runs.iter().any(|r| r.scale == 0.95) && runs.iter().any(|r| r.scale == 0.97), "runs on every tier");
                for r in &runs {
                    assert!(r.size * r.scale >= 12.0 - 1e-3, "{theme}: {:?} reads at {} DIPs", r.words, r.size * r.scale);
                }
            }
        }
    }

    #[test]
    fn every_module_shows_its_bevel() {
        let (b, screen) = sheet();
        let mut off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        let theme = nightsky_theme::by_id("graphite");
        off.set_theme(std::sync::Arc::new(theme.clone()));
        let view = quiet(Group::Centre);
        let mut parts = Parts::default();
        draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &Trio.layout(&b, &view));
        for m in Trio::mods(&b, &view) {
            let (t, rgb) = tier::kit(&theme, m.tier, m.stance).bevel;
            let at = parts.at(PartId::Shadow(m.id)).unwrap();
            let (w, _, px) = off.gfx().read(&parts.picture(PartId::Shadow(m.id)).unwrap()).unwrap();
            let read = |x: f32, y: f32| {
                let i = (((y - at.y) as u32 * w + (x - at.x) as u32) * 4) as usize;
                [px[i], px[i + 1], px[i + 2], px[i + 3]]
            };
            let want = [(rgb & 0xFF) as u8, ((rgb >> 8) & 0xFF) as u8, ((rgb >> 16) & 0xFF) as u8, 255];
            let near = |p: [u8; 4]| (0..4).all(|c| (i32::from(p[c]) - i32::from(want[c])).abs() <= 2);
            // Its lower side shows under its foot.
            let foot = read(m.rect.x + m.rect.w * 0.5, m.rect.bottom() + t * 0.5);
            assert!(near(foot), "{:?}: its foot {foot:?}, the bevel {want:?}", m.id);
            // And its side toward the middle.
            let side = m.side(b.sheet.w);
            if side != 0.0 {
                let x = if side > 0.0 { m.rect.right() + t * side * 0.5 } else { m.rect.x + t * side * 0.5 };
                let p = read(x, m.rect.y + m.rect.h * 0.5);
                assert!(near(p), "{:?}: its inner side {p:?}", m.id);
            }
        }
    }

    #[test]
    fn the_main_screens_shadow_lands_on_the_station_tops() {
        // On the desktop itself: the stage left out of the picture.
        super::super::STAGE.with(|s| s.set(false));
        // In a light theme, where a shadow shows best on a face; and a dark one.
        for (theme, light) in [("washi", true), ("sortie", false)] {
            let view = quiet(Group::Centre);
            let (pixels, _, b) = rendered(theme, light, &view, false, false, if light { 0xC6CAD2 } else { 0x1C2230 });
            super::super::tier::RECEIVE.with(|r| r.set(false));
            let (bare, _, _) = rendered(theme, light, &view, false, false, if light { 0xC6CAD2 } else { 0x1C2230 });
            super::super::tier::RECEIVE.with(|r| r.set(true));
            let (stations, _, main) = boxes(&b);
            let on = |p: &[u8], x: f32, y: f32| lum(px(p, BIG.0 as u32, (b.sheet.x + x, b.sheet.y + y)));
            // Its top edge, where the shadow ramping off the main screen still lands.
            let y = stations.y + 2.0;
            let under = main.x + main.w * 0.5;
            let outside = stations.right() - 30.0;
            assert!(on(&pixels, under, y) < on(&pixels, outside, y) * 0.99, "{theme}: under the main screen {} against {}", on(&pixels, under, y), on(&pixels, outside, y));
            assert!(on(&pixels, under, y) < on(&bare, under, y), "{theme}: the station draws it into its face");
            assert_eq!(on(&pixels, outside, y), on(&bare, outside, y), "{theme}: only where it lands");
        }
        super::super::STAGE.with(|s| s.set(true));
    }

    /// The main screen's shadow over the 36 DIPs of desktop above the stations
    /// is a soft shadow, not a slab: at each distance below the main screen's
    /// foot it's no darker than its side shadow at the same distance from its
    /// side; it fades going down; it runs on into what the stations receive
    /// without a step; and in a light theme it stays light (no more than 35%
    /// darker than the desktop anywhere). Darkness is the share of the
    /// desktop's level taken away, as a picture's pixels read.
    #[test]
    fn the_main_screens_shadow_falls_soft_into_the_gap() {
        // On the desktop itself: the stage left out of the picture.
        super::super::STAGE.with(|s| s.set(false));
        let view = quiet(Group::Centre);
        for (theme, light, backdrop) in [("washi", true, 0xC6CAD2u32), ("graphite", false, 0x1C2230), ("bridge", false, 0x1C2230)] {
            let (shot, _, b) = rendered(theme, light, &view, false, true, backdrop);
            super::super::tier::RECEIVE.with(|r| r.set(false));
            let (bare, _, _) = rendered(theme, light, &view, false, true, backdrop);
            super::super::tier::RECEIVE.with(|r| r.set(true));
            let (stations, _, main) = boxes(&b);
            let w = BIG.0 as u32;
            // In levels, as a picture is read: the mean of its channels.
            let level = |p: [u8; 3]| (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])) / 3.0;
            let at = |p: &[u8], x: f32, y: f32| level(px(p, w, (b.sheet.x + x, b.sheet.y + y)));
            let desk = level([(backdrop & 0xFF) as u8, ((backdrop >> 8) & 0xFF) as u8, ((backdrop >> 16) & 0xFF) as u8]);
            let dark = |l: f32| 1.0 - l / desk;
            let x = main.x + main.w / 2.0;
            let side_y = main.y + main.h / 2.0;
            let gap = (stations.y - main.bottom()).floor() as i32;
            let mut profile = Vec::new();
            // From past its own bevel, the slab's lower side.
            let bevel = Tier::Main.depth().bevel.ceil() as i32 + 2;
            for d in bevel..gap - 1 {
                let g = dark(at(&shot, x, main.bottom() + d as f32));
                let s = dark(at(&shot, main.right() + d as f32, side_y));
                profile.push((d, g, s));
                assert!(g <= s + 0.03, "{theme}: {d} DIPs below the foot {:.0}% darker, its side shadow {d} DIPs out {:.0}%: {profile:.2?}", g * 100.0, s * 100.0);
                if light {
                    assert!(g <= 0.35, "{theme}: a light theme's shadow {:.0}% dark at {d} DIPs", g * 100.0);
                }
            }
            for pair in profile.windows(4) {
                assert!(pair[3].1 <= pair[0].1 + 0.01, "{theme}: it fades going down: {profile:.2?}");
            }
            // Into the station without a step: the share it takes from the
            // desktop just above the station is the share it takes from the
            // station's face just inside.
            let above = dark(at(&shot, x, stations.y - 2.0));
            let (lit, unlit) = (at(&shot, x, stations.y + 5.0), at(&bare, x, stations.y + 5.0));
            let inside = 1.0 - lit / unlit;
            // On a face a few levels bright, a light shadow is lost in the rounding.
            let rounded = unlit < 40.0 && (unlit - lit) <= 1.0 && above <= 0.08;
            assert!((above - inside).abs() <= 0.05 || rounded, "{theme}: {:.0}% over the desktop, {:.0}% on the station", above * 100.0, inside * 100.0);
        }
        super::super::STAGE.with(|s| s.set(true));
    }

    /// At rest, with nothing standing forward, Calm looks just as Lively does:
    /// every still depth cue kept. (A module standing forward holds its lift
    /// and grow in Lively only: that's travel.)
    #[test]
    fn calm_keeps_every_depth_cue_but_parallax() {
        for (theme, light) in [("sortie", false), ("washi", true), ("bridge", false)] {
            let view = quiet(Group::Centre);
            let (lively, ..) = rendered(theme, light, &view, false, true, 0x1C2230);
            let (calm, ..) = rendered(theme, light, &view, true, true, 0x1C2230);
            assert!(lively == calm, "{theme}: at rest, Calm looks just as Lively does");
        }
    }

    #[test]
    fn a_received_shadow_never_covers_words() {
        for (theme, light) in [("washi", true), ("sortie", false)] {
            let view = quiet(Group::Centre);
            let back = if light { 0xC6CAD2 } else { 0x1C2230 };
            let (with, runs, b) = rendered(theme, light, &view, false, true, back);
            super::super::tier::RECEIVE.with(|r| r.set(false));
            let (without, ..) = rendered(theme, light, &view, false, true, back);
            let (bare_without, ..) = rendered(theme, light, &view, false, false, back);
            super::super::tier::RECEIVE.with(|r| r.set(true));
            let (bare_with, ..) = rendered(theme, light, &view, false, false, back);
            let (stations, _, _) = boxes(&b);
            let mut shaded_runs = 0;
            for r in runs.iter().filter(|r| r.drawn.y >= stations.y - 1.0 && r.alpha >= 1.0) {
                let (x0, y0) = ((b.sheet.x + r.drawn.x) as u32, (b.sheet.y + r.drawn.y) as u32);
                let (mut ink, mut darker) = (0, 0);
                for y in y0..y0 + r.drawn.h as u32 {
                    for x in x0..x0 + r.drawn.w as u32 {
                        let at = (x as f32, y as f32);
                        let full = [(r.rgb & 0xFF) as u8, ((r.rgb >> 8) & 0xFF) as u8, ((r.rgb >> 16) & 0xFF) as u8];
                        let w = BIG.0 as u32;
                        if px(&without, w, at) == full && px(&bare_without, w, at) != full {
                            // A pixel wholly inked: the shadow leaves it as it is.
                            assert_eq!(px(&with, w, at), full, "{theme}: {:?} at {at:?}", r.words);
                            ink += 1;
                        }
                        darker += usize::from(lum(px(&bare_with, w, at)) < lum(px(&bare_without, w, at)));
                    }
                }
                if ink > 0 && darker > 0 {
                    shaded_runs += 1;
                }
            }
            assert!(shaded_runs > 0, "{theme}: some station words lie in the main screen's shadow");
        }
    }

    #[test]
    fn haze_never_drops_text_below_its_contrast_floor() {
        let ratio = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
        let mut worst: HashMap<String, (f32, String)> = HashMap::new();
        for (theme, light) in [("sortie", false), ("washi", true), ("bridge", false)] {
            for (scene, view) in [("at rest", quiet(Group::Centre)), ("with the focus in a station", quiet(Group::Now)), ("during a call", sample_view())] {
                for calm in [false, true] {
                    for back in [0xFFFFFF, 0x000000] {
                        let (under, runs, b) = rendered(theme, light, &view, calm, false, back);
                        assert!(runs.len() > 10);
                        // Where each module stands: lifted and grown while forward, in Lively.
                        let mods = Trio::mods(&b, &view);
                        for r in &runs {
                            let r = &{
                                let mut r = r.clone();
                                if let (false, Some(m)) = (calm, r.module.and_then(|id| mods.iter().find(|m| m.id == id))) {
                                    let l = super::super::module::stand_as(&mods, m.id, m.stance);
                                    let (cx, cy) = (m.rect.x + m.rect.w / 2.0, m.rect.y + m.rect.h / 2.0);
                                    let d = r.drawn;
                                    r.drawn = Rect::new(cx + (d.x - cx) * l.scale + l.dx, cy + (d.y - cy) * l.scale + l.dy, d.w * l.scale, d.h * l.scale);
                                    r.scale *= l.scale;
                                }
                                r
                            };
                            let large = r.size * r.scale >= 24.0 || r.weight >= 700 && r.size * r.scale >= 18.66;
                            let floor = if large { 3.0 } else { 4.5 };
                            // The rows the words stand in: their own height, in the middle of the box.
                            let h = (r.h * r.scale).min(r.drawn.h);
                            // Clear of the box's sides, which words never touch (a chip's rounded edge).
                            let (x0, x1) = (b.sheet.x + r.drawn.x + 2.0, b.sheet.x + r.drawn.right() - 2.0);
                            let (y0, y1) = (b.sheet.y + r.drawn.y + (r.drawn.h - h) / 2.0, b.sheet.y + r.drawn.y + (r.drawn.h + h) / 2.0);
                            let mut low = f32::MAX;
                            let mut y = y0.ceil();
                            while y < y1 {
                                let mut x = x0.ceil();
                                while x < x1 {
                                    let bg = px(&under, BIG.0 as u32, (x, y));
                                    let ink = [0u32, 8, 16].map(|s| ((r.rgb >> s) & 0xFF) as f32);
                                    let over = |c: usize| (ink[c] * r.alpha + f32::from(bg[c]) * (1.0 - r.alpha)).round() as u8;
                                    low = low.min(ratio(lum([over(0), over(1), over(2)]), lum(bg)));
                                    x += 2.0;
                                }
                                y += 2.0;
                            }
                            let what = format!("{theme} {scene}{} over {back:06x}: {:?} at {:.1} DIPs", if calm { ", calm" } else { "" }, r.words, r.size * r.scale);
                            assert!(low >= floor, "{what}: {low:.2}:1 under its floor of {floor}:1");
                            let tier = format!("scale {}", r.scale);
                            if worst.get(&tier).is_none_or(|(w, _)| low < *w) {
                                worst.insert(tier, (low, what));
                            }
                        }
                    }
                }
            }
        }
        for (tier, (low, what)) in &worst {
            println!("{tier}: worst {low:.2}:1, {what}");
        }
    }

    #[test]
    fn modules_of_one_pane_never_overlap_even_standing_forward() {
        use super::super::module::overlaps;
        let (b, _) = sheet();
        for view in [quiet(Group::Centre), quiet(Group::Now), quiet(Group::Around), sample_view()] {
            assert_eq!(overlaps(&Trio::mods(&b, &view)), Vec::new());
        }
        // Two wings 2 DIPs apart: standing forward, neither grows toward the
        // other (nor at all: it has no room either way), so they never touch.
        let a = Module::new(0, Rect::new(0.0, 100.0, 200.0, 400.0), Tier::Wing, Material::Frost);
        let near = Module::new(1, Rect::new(202.0, 100.0, 200.0, 400.0), Tier::Wing, Material::Frost);
        assert_eq!(overlaps(&[a.clone(), near.clone()]), Vec::new());
        // Laid over each other, they do.
        let over = Module::new(1, Rect::new(190.0, 100.0, 200.0, 400.0), Tier::Wing, Material::Frost);
        assert_eq!(overlaps(&[a.clone(), over]), vec![(ModId(0), ModId(1))]);
        // 40 apart they never do; nor across panes.
        let far = Module::new(1, Rect::new(240.0, 100.0, 200.0, 400.0), Tier::Wing, Material::Frost);
        assert_eq!(overlaps(&[a.clone(), far]), Vec::new());
        let other = Module::new(1, Rect::new(210.0, 100.0, 200.0, 400.0), Tier::Station, Material::Console);
        assert_eq!(overlaps(&[a, other]), Vec::new());
        // The crown 14 DIPs above the main screen (one pane): clear, even with the main screen forward.
        let main = Module::new(0, Rect::new(250.0, 50.0, 740.0, 470.0), Tier::Main, Material::Screen);
        let crown = Module::new(1, Rect::new(390.0, 0.0, 460.0, 36.0), Tier::Crown, Material::Island);
        assert_eq!(overlaps(&[main.clone(), crown.clone()]), Vec::new());
        // 4 DIPs above it, standing forward it doesn't grow down into it.
        let low = Module::new(1, Rect::new(390.0, 10.0, 460.0, 36.0), Tier::Crown, Material::Island);
        assert_eq!(overlaps(&[main.clone(), Module { stance: Stance::Forward, ..low.clone() }]), Vec::new());
        // Hung over its top edge, it does.
        let over = Module::new(1, Rect::new(390.0, 30.0, 460.0, 36.0), Tier::Crown, Material::Island);
        assert_eq!(overlaps(&[main, over]), vec![(ModId(0), ModId(1))]);
        let _ = low;
        // And the glass is one shape however they're cut: modules never punch holes in it.
        let _ = crown;
    }

    #[test]
    fn no_route_crosses_a_modules_face() {
        use super::super::rig::{check, crosses};
        let (b, _) = sheet();
        for view in [quiet(Group::Centre), quiet(Group::Now), sample_view()] {
            let (mods, rig) = (Trio::mods(&b, &view), rig_of(&b, &view));
            assert!(!rig.tracers.is_empty() && (rig.leaders.is_empty() || rig.leaders.len() == 1));
            assert_eq!(check(&rig, &mods), Vec::new(), "every route runs through the gaps");
        }
        // A route straight across the main screen is rejected; one that only
        // meets it at its end is not.
        let mods = Trio::mods(&b, &sample_view());
        let (_, _, main) = boxes(&b);
        let y = main.y + 100.0;
        assert_eq!(crosses(&Route::new(&[(main.x - 20.0, y), (main.right() + 20.0, y)]), &mods), Some(MAIN));
        assert_eq!(crosses(&Route::new(&[(main.x - 20.0, y), (main.x, y)]), &mods), None);
        // And the engine leaves a crossing leader undrawn.
        struct Through;
        impl Style for Through {
            fn modules(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Module> {
                Trio.modules(b, view, lay)
            }
            fn rig(&self, b: &SheetBox, _: &View, _: &Layout) -> Rig {
                let (_, _, main) = boxes(b);
                let y = main.y + 100.0;
                Rig { leaders: vec![Leader { route: Route::new(&[(main.x - 20.0, y), (main.right() + 20.0, y)]), first: 0, warn: false, from: None, to: None }], ..Rig::default() }
            }
        }
        let (_, parts, _) = shown(&Through, &HashMap::new(), 0x1C2230);
        assert!(!parts.has(PartId::Lead(0)), "a leader over a face isn't drawn");
    }

    #[test]
    fn tracers_and_leaders_never_cross_the_search_line_or_top_hit() {
        let (b, _) = sheet();
        let meets = |r: Rect, (x, y): (f32, f32), pad: f32| x + pad > r.x && x - pad < r.right() && y + pad > r.y && y - pad < r.bottom();
        for view in [quiet(Group::Centre), quiet(Group::Now), sample_view()] {
            let lay = Trio.layout(&b, &view);
            let hit = lay.spots.first().map(|(_, r)| *r).expect("a top hit");
            let rig = rig_of(&b, &view);
            let routes = rig.leaders.iter().map(|l| (l.route, 3.6)).chain(rig.tracers.iter().map(|r| (*r, super::super::rig::TRACER / 2.0)));
            for (route, pad) in routes {
                for k in 0..=400 {
                    let p = route.at(k as f32 / 400.0);
                    assert!(!meets(lay.line, p, pad) && !meets(hit, p, pad), "{p:?} on {route:?}");
                }
            }
        }
    }

    #[test]
    fn a_leader_reveals_segment_by_segment() {
        use super::super::Moments;
        use super::super::style::Score;
        let route = Route::new(&[(100.0, 100.0), (60.0, 100.0), (60.0, 300.0), (200.0, 300.0)]);
        let leader = Leader { route, first: 0, warn: false, from: None, to: None };
        let cues = leader_cues(&leader, PLATE, 20.0);
        assert_eq!(cues.len(), 3);
        // How much of each segment shows (0 to 1), from its cut.
        let lens = [40.0, 200.0, 140.0];
        let shown = |looks: &HashMap<PartId, Look>, s: usize| looks.get(&PartId::Lead(s as u8)).map_or(1.0, |l| 1.0 - (l.clip.0 + l.clip.1 + l.clip.2 + l.clip.3 - 0.0).min(lens[s] + 7.2) / (lens[s] + 7.2));
        super::super::super::motion::set_feel(nightsky_theme::Motion::Glide, false);
        let mut score = Score::new(cues.clone());
        let mut seen = [false; 3];
        for _ in 0..240 {
            score.step(1.0 / 120.0);
            let mut looks = HashMap::new();
            score.looks(&mut looks);
            let s = [0, 1, 2].map(|k| shown(&looks, k));
            for k in 0..3 {
                if s[k] > 0.02 {
                    seen[k] = true;
                    for (j, earlier) in s.iter().enumerate().take(k) {
                        assert!(*earlier >= 0.999, "segment {k} shows {:.2} before segment {j} is all shown ({earlier:.2})", s[k]);
                    }
                }
            }
        }
        assert_eq!(seen, [true; 3], "each segment came in");
        assert!(score.done());
        // In Calm it's simply there, with nothing to step.
        super::super::super::motion::set_feel(nightsky_theme::Motion::Glide, true);
        let mut moments = Moments::default();
        moments.open(true, cues);
        assert!(!moments.moving());
        let (b, _) = sheet();
        let looks = moments.looks(&Trio, &b, &quiet(Group::Centre), &Parts::default(), false, super::super::style::Life::default(), false);
        assert!((0..3).all(|k| shown(&looks, k) == 1.0));
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    #[test]
    fn a_tracer_runs_its_route_and_rests_unseen() {
        let (b, screen) = sheet();
        let view = quiet(Group::Centre);
        let off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        let lay = Trio.layout(&b, &view);
        let mut parts = Parts::default();
        draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &lay);
        let rig = rig_of(&b, &view);
        super::super::super::motion::set_feel(nightsky_theme::Motion::Glide, false);
        // The power-on runs no tracer; a notice does.
        assert!(!Trio.open(&b, &view, &lay).iter().any(|c| matches!(c.part, PartId::Tracer(_))), "the power-on runs no tracer");
        let mods = Trio.modules(&b, &view, &lay);
        let mut moments = super::super::Moments::default();
        moments.play(false, super::super::react::answer(&super::super::react::Event::Notice, &mods, &rig, &b, &view, &lay));
        let mut ys = Vec::new();
        let mut was = 0.0;
        for at in [20.0, 80.0, 160.0] {
            moments.step((at - was) / 1000.0);
            was = at;
            let looks = moments.looks(&Trio, &b, &view, &parts, false, super::super::style::Life::default(), true);
            let l = looks[&PartId::Tracer(0)];
            ys.push((l.dx, l.dy, l.opacity));
        }
        // Up the post first, then along the beam.
        assert!(ys[0].1 < 0.0 && ys[1].1 < ys[0].1, "{ys:?}");
        moments.step(3.0);
        let looks = moments.looks(&Trio, &b, &view, &parts, false, super::super::style::Life::default(), true);
        let mut rest = parts;
        put_looks(&mut rest, &looks, true);
        assert!(!looks.contains_key(&PartId::Tracer(0)), "done, it has no look of its own");
        assert_eq!(rest.look_of(PartId::Tracer(0)).map(|l| l.opacity), Some(0.0), "and rests unseen");
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// Every feel, as the theme's motion sets it.
    const FEELS: [nightsky_theme::Motion; 4] = [nightsky_theme::Motion::Snap, nightsky_theme::Motion::Heavy, nightsky_theme::Motion::Glide, nightsky_theme::Motion::Quick];

    /// The sheet and its parts for the boot's tests, on the build PC's screen.
    fn booted(view: &View) -> (SheetBox, Layout, Parts) {
        let screen = Rect::new(0.0, 0.0, BIG.0, BIG.1);
        let b = sheet_box(screen, 1.25, Some(sample_dock(screen, Form::Clamp)), Form::Clamp);
        let off = Offscreen::new(64, 64, 1.0).unwrap();
        let lay = Trio.layout(&b, view);
        let mut parts = Parts::default();
        draw_sheet(&Trio, &mut parts, off.gfx(), &b, view, &lay);
        (b, lay, parts)
    }

    /// The power-on reaches each module from the search line out: the line's at
    /// once, the rest as the cut's edge passes their nearest row, every one by
    /// 200 ms; and seen in the frames, the cut has reached a module just after
    /// its time, and not just before.
    #[test]
    fn the_reveal_reaches_each_module_from_the_line_outward() {
        use super::super::boot::{REVEAL_MS, band, opening, order, reach};
        let view = quiet(Group::Centre);
        let (b, lay, _) = booted(&view);
        let mods = Trio::mods(&b, &view);
        let band = band(&lay, &view);
        let at = order(&b, band, &mods);
        assert!(at.iter().any(|&(ms, id)| ms == 0.0 && id == MAIN), "the line's module lit at once (with any sharing its rows): {at:?}");
        assert!(at.windows(2).all(|w| w[0].0 <= w[1].0), "in order of the reveal: {at:?}");
        assert!(at.iter().all(|(ms, _)| *ms <= REVEAL_MS), "{at:?}");
        for (ms, id) in at.iter().filter(|(ms, _)| *ms > 0.0) {
            let m = mods.iter().find(|m| m.id == *id).unwrap();
            let meets = |ms: f32| opening(ms, band, reach(&b), b.scale).cut.is_none_or(|(t, z)| t < m.rect.bottom() && z > m.rect.y);
            assert!(meets(ms + 1.0), "{id:?} lit just after {ms} ms");
            assert!(!meets(ms - 4.0), "{id:?} not yet lit before {ms} ms");
        }
    }

    #[test]
    fn the_line_module_reads_from_the_first_frame_in_every_feel() {
        let view = sample_view();
        for feel in FEELS {
            super::super::super::motion::set_feel(feel, false);
            let (b, lay, parts) = booted(&view);
            let main = |at: f32| {
                let (_, looks) = super::super::moment(&Trio, &b, &view, &lay, &parts, false, true, Some(at));
                looks.get(&PartId::Module(MAIN)).copied().unwrap_or_default()
            };
            // Whole, where it rests, and lit from its first frame: the line and
            // the top hit inside the first frame's cut.
            assert_eq!(main(0.0), Look::default(), "{feel:?}: as drawn on its first frame");
            let band = super::super::boot::band(&lay, &view);
            let first = super::super::boot::opening(0.0, band, super::super::boot::reach(&b), b.scale);
            let hit = lay.spots.first().map(|(_, r)| *r).expect("a top hit");
            assert!(first.shows(lay.line.y, lay.line.bottom()) && first.shows(hit.y, hit.bottom()), "{feel:?}: {first:?}");
            // A leader stands where it rests: the cut reveals it with what it joins.
            let (_, looks) = super::super::moment(&Trio, &b, &view, &lay, &parts, false, true, Some(120.0));
            let (_, rest) = super::super::moment(&Trio, &b, &view, &lay, &parts, false, true, None);
            assert_eq!(looks.get(&PartId::Lead(0)).copied().unwrap_or_default(), rest.get(&PartId::Lead(0)).copied().unwrap_or_default(), "{feel:?}: the leader stands as it rests");
            assert_eq!(main(120.0), Look::default(), "{feel:?}");
            // All of it by 200 ms, in every feel.
            assert_eq!(super::super::boot::opening(super::super::boot::REVEAL_MS, band, super::super::boot::reach(&b), b.scale), super::super::boot::Lit::whole(), "{feel:?}");
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// A style of two stations (one pane) and a main screen, the stations far
    /// apart along the dock, so they power on at different times.
    struct Pair;

    impl Style for Pair {
        fn modules(&self, b: &SheetBox, view: &View, _: &Layout) -> Vec<Module> {
            let (stations, wing, main) = boxes(b);
            let _ = (view, wing);
            let half = (stations.w - 16.0) / 2.0;
            vec![
                Module::new(0, Rect::new(stations.x, stations.y, half * 0.4, stations.h), Tier::Station, Material::Console),
                Module::new(1, Rect::new(stations.x + half + 16.0, stations.y, half, stations.h), Tier::Station, Material::Console),
                Module::new(2, main, Tier::Main, Material::Screen).holding([PartId::Line]),
            ]
        }
    }

    /// No pane fades through the power-on, nor any module on it: the stations
    /// far apart along the dock are revealed together, whole.
    #[test]
    fn no_pane_fades_through_the_power_on() {
        let view = quiet(Group::Centre);
        let (b, lay, parts) = booted(&view);
        let mods = Pair.modules(&b, &view, &lay);
        let band = super::super::boot::band(&lay, &view);
        let at = |m: u8| super::super::boot::reached(&b, band, &mods[usize::from(m)]);
        assert_eq!(at(0), at(1), "the cut reaches the row at once");
        for feel in FEELS {
            super::super::super::motion::set_feel(feel, false);
            for ms in (0..700).step_by(10) {
                let (_, looks) = super::super::moment(&Pair, &b, &view, &lay, &parts, false, true, Some(ms as f32));
                let o = |m: u8| looks.get(&PartId::Module(ModId(m))).map_or(1.0, |l| l.opacity);
                assert_eq!((o(0), o(1), o(2)), (1.0, 1.0, 1.0), "{feel:?} at {ms} ms: whole");
            }
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// The line's module never waits: it stands as drawn from the first frame,
    /// and a key during the power-on leaves it there while the rest of the
    /// power-on (the frames' pulse) runs on.
    #[test]
    fn a_key_during_the_boot_leaves_the_main_screen_as_drawn() {
        use super::super::Moments;
        use super::super::boot::settles;
        super::super::super::motion::set_feel(nightsky_theme::Motion::Heavy, false);
        let view = quiet(Group::Centre);
        let (b, lay, parts) = booted(&view);
        let mods = Trio::mods(&b, &view);
        let ids = settles(&mods);
        assert!(ids.contains(&PartId::Module(MAIN)) && ids.contains(&PartId::Line) && ids.contains(&PartId::Results));
        let mut moments = Moments::default();
        moments.open(false, Trio.open(&b, &view, &lay));
        for _ in 0..4 {
            moments.step(1.0 / 120.0);
        }
        let life = super::super::style::Life::default();
        let looks = moments.looks(&Trio, &b, &view, &parts, false, life, true);
        assert_eq!(looks.get(&PartId::Module(MAIN)).copied().unwrap_or_default(), Look::default(), "33 ms in, the main screen stands as drawn");
        // A key: it stays as drawn; the pulse is still to come.
        moments.settle(&ids);
        let looks = moments.looks(&Trio, &b, &view, &parts, false, life, true);
        assert_eq!(looks.get(&PartId::Module(MAIN)).copied().unwrap_or_default(), Look::default(), "it stands as drawn");
        assert_eq!(looks.get(&PartId::Module(WING)).copied().unwrap_or_default(), Look::default(), "and so does the wing");
        moments.step(1.0 / 120.0);
        assert!(moments.moving());
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// The power-off is gone within 140 ms, quicker than the power-on, in every
    /// feel; each module only ever goes dark, from its top and its foot toward
    /// the line, never brighter again.
    #[test]
    fn close_is_gone_in_140_ms_and_quicker_than_open_in_every_feel() {
        use super::super::{Machine, Moments, Stage, boot};
        let view = quiet(Group::Centre);
        for feel in FEELS {
            super::super::super::motion::set_feel(feel, false);
            let (b, lay, parts) = booted(&view);
            // The open: until the sheet stands and every module has landed.
            let (mut m, mut moments) = (Machine::new(), Moments::default());
            m.open(false);
            moments.open(false, Trio.open(&b, &view, &lay));
            let mut opened = 0.0;
            while m.moving() || moments.moving() {
                m.step(1.0 / 120.0);
                moments.step(1.0 / 120.0);
                opened += 1000.0 / 120.0;
                assert!(opened < 3000.0);
            }
            // The close: gone once the cut has shut; every module going dark.
            m.close(false);
            moments.close(false, Trio.close(&b, &view, &lay));
            let mut gone = 0.0;
            let mut faded = [f32::MAX; 3];
            let line = boot::line_y(&lay);
            while m.stage() != Stage::Closed {
                m.step(1.0 / 120.0);
                moments.step(1.0 / 120.0);
                gone += 1000.0 / 120.0;
                if m.stage() == Stage::Closed {
                    // Hidden now.
                    break;
                }
                let looks = moments.looks(&Trio, &b, &view, &parts, true, super::super::style::Life::default(), true);
                // Each module as it shows: whole, as much of it as the cut leaves lit.
                let (top, bottom) = m.lit(false, (0.0, 0.0), line, boot::reach(&b), b.scale).cut.unwrap();
                let mods = Trio::mods(&b, &view);
                for (k, id) in [STATIONS, WING, MAIN].into_iter().enumerate() {
                    assert_eq!(looks.get(&PartId::Module(id)).copied().unwrap_or_default(), Look::default(), "{feel:?}: {id:?} stands as drawn");
                    let r = mods.iter().find(|x| x.id == id).unwrap().rect;
                    let shown = (r.bottom().min(bottom) - r.y.max(top)).max(0.0);
                    assert!(shown <= faded[k] + 1e-4, "{feel:?}: {id:?} goes dark without coming back");
                    faded[k] = shown;
                }
                assert!(gone < 1000.0);
            }
            assert!(gone <= 140.0, "{feel:?}: gone in {gone} ms");
            assert!(gone < opened, "{feel:?}: gone in {gone} ms, quicker than the {opened} ms it took to open");
            assert!(faded.iter().all(|o| *o == 0.0), "{feel:?}: every module went dark: {faded:?}");
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// Nothing travels: through the power-on every module stands as it rests
    /// from the first frame (no travel, no scale, no cut of its own), and the
    /// sheet under it never moves. The module in focus stands forward there as
    /// it does at rest.
    #[test]
    fn no_module_travels_through_the_power_on() {
        let view = sample_view();
        for feel in FEELS {
            super::super::super::motion::set_feel(feel, false);
            let (b, lay, parts) = booted(&view);
            let mut last: HashMap<ModId, (f32, f32, f32, f32)> = HashMap::new();
            let (_, rest) = super::super::moment(&Trio, &b, &view, &lay, &parts, false, true, None);
            for ms in (0..700).step_by(5) {
                let (up, looks) = super::super::moment(&Trio, &b, &view, &lay, &parts, false, true, Some(ms as f32));
                assert_eq!(up, 1.0, "{feel:?} at {ms} ms: the sheet stands");
                for m in [STATIONS, WING, MAIN] {
                    let l = looks.get(&PartId::Module(m)).copied().unwrap_or_default();
                    let r = rest.get(&PartId::Module(m)).copied().unwrap_or_default();
                    assert_eq!(l, r, "{feel:?} at {ms} ms: {m:?} as it rests");
                    last.insert(m, (l.dx, l.dy, l.scale, l.opacity));
                }
            }
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    #[test]
    fn no_act_crosses_the_search_line_or_top_hit() {
        let (b, _) = sheet();
        let meets = |a: Rect, r: Rect| a.x < r.right() && r.x < a.right() && a.y < r.bottom() && r.y < a.bottom();
        for view in [quiet(Group::Centre), sample_view()] {
            let lay = Trio.layout(&b, &view);
            let hit = lay.spots.first().map(|(_, r)| *r).expect("a top hit");
            let acts = Trio.acts(&b, &view, &lay);
            assert_eq!(acts.len(), 2);
            for act in acts.iter().filter(|a| !a.under_words) {
                assert!(!meets(act.area, lay.line) && !meets(act.area, hit), "{:?} over the line or the top hit", act.module);
                // And what moves stays in it: every cue's part, through its run.
                let mods = Trio::mods(&b, &view);
                for cue in &act.cues {
                    let holder = mods.iter().find(|m| m.parts.contains(&cue.part));
                    for k in 0..=20 {
                        let l = cue.look_at(k as f32 / 20.0);
                        if let (PartId::Tracer(_), Some(route)) = (cue.part, cue.along) {
                            let (x, y) = route.at(k as f32 / 20.0);
                            assert!(x >= act.area.x - 0.5 && x <= act.area.right() + 0.5 && y >= act.area.y - 0.5 && y <= act.area.bottom() + 0.5);
                        } else if let Some(m) = holder {
                            assert!(l.dx >= 0.0 && l.dx <= m.layout().w, "{:?} leaves its module: {l:?}", cue.part);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_minute_line_follows_the_wall_clock() {
        let (b, screen) = sheet();
        let off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        let draw = |parts: &mut Parts, view: &View| {
            let lay = Trio.layout(&b, view);
            draw_sheet(&Trio, parts, off.gfx(), &b, view, &lay);
        };
        // Lively: a compositor loop over the minute, begun where the clock stands.
        let mut view = quiet(Group::Centre);
        view.lively = true;
        view.seconds = 15;
        let mut parts = Parts::default();
        draw(&mut parts, &view);
        let l = parts.loop_of(MINUTE).expect("a loop");
        assert_eq!((l.period, l.phase), (60.0, 0.25));
        assert!((l.at(1.0) - 16.0 / 60.0).abs() < 1e-5 && (l.at(45.0) - 0.0).abs() < 1e-5, "round again at the minute");
        // A second later it keeps running: not begun again.
        view.seconds = 16;
        draw(&mut parts, &view);
        assert_eq!(parts.loop_of(MINUTE), Some(l), "the same loop, undisturbed");
        // The next minute: begun again from the wall clock (the compositor runs a little slow).
        view.clock = "14:33".into();
        view.seconds = 0;
        draw(&mut parts, &view);
        let next = parts.loop_of(MINUTE).unwrap();
        assert!(next.key != l.key && next.phase == 0.0);
        // Calm: no loop running, a step each second.
        view.lively = false;
        view.seconds = 30;
        draw(&mut parts, &view);
        let still = parts.loop_of(MINUTE).unwrap();
        assert_eq!((still.period, still.phase), (0.0, 0.5));
        view.seconds = 31;
        draw(&mut parts, &view);
        assert_ne!(parts.loop_of(MINUTE).unwrap().key, still.key, "stepped");
        // As composed: at 15 s a quarter of its width shows, at 45 s three quarters.
        let width = |seconds: u16| {
            let mut v = quiet(Group::Centre);
            v.lively = true;
            v.seconds = seconds;
            let (pixels, _, b) = shown_in(nightsky_theme::by_id("graphite"), &v, &Trio, &no_shadows(), 0x1C2230);
            let wing = Trio::mods(&b, &v)[1].clone();
            let row = wing.to_drawn(Rect::new(wing.layout().x + 18.0, wing.layout().y + 46.0 + 118.0, 1.0, 2.0)).y + 0.5;
            let (x0, x1) = (wing.rect.x + 10.0, wing.rect.right() - 10.0);
            let accent = |p: [u8; 3]| p != px(&pixels, 1366, (b.sheet.x + x1 - 2.0, b.sheet.y + row));
            ((x0 as u32)..(x1 as u32)).filter(|&x| accent(px(&pixels, 1366, (b.sheet.x + x as f32, b.sheet.y + row)))).count() as f32
        };
        let (quarter, three) = (width(15), width(45));
        assert!(quarter > 10.0 && (three / quarter - 3.0).abs() < 0.3, "{quarter} then {three} pixels");
    }

    /// Previews of idle life at 2560 x 1600 at 125%, written to
    /// `NIGHTSKY_PREVIEW_DIR` when it's set: at rest with the minute line's loop
    /// at two moments a second apart, and the wing's sheen act 400 ms in.
    #[test]
    fn the_three_modules_preview_their_idle_life() {
        use super::super::Moments;
        let dir = std::env::var_os("NIGHTSKY_PREVIEW_DIR").map(std::path::PathBuf::from);
        if dir.is_some() {
            // SAFETY: COM for this test thread, for writing the pictures.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        }
        let (w, h, scale) = (2560u32, 1600u32, 1.25f32);
        let screen = Rect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale);
        for (theme, light) in [("graphite", false), ("washi", true)] {
            let mode = if light { "light" } else { "dark" };
            let t = nightsky_theme::resolve_for(theme, &[], if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark }).0;
            let b = sheet_box(screen, scale, Some(sample_dock(screen, t.island_form)), t.island_form);
            let backdrop = if light { 0xC6CAD2 } else { 0x1C2230 };
            let mut off = Offscreen::new(w, h, scale).unwrap();
            off.set_theme(std::sync::Arc::new(t.clone()));
            super::super::super::motion::set_feel(t.motion, false);
            let mut view = quiet(Group::Centre);
            view.lively = true;
            view.seconds = 15;
            let lay = Trio.layout(&b, &view);
            let mut parts = Parts::default();
            draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &lay);
            let mut shoot = |parts: &mut Parts, looks: &HashMap<PartId, Look>, name: &str| {
                put_looks(parts, looks, true);
                let st = stand(&b);
                let (wx, wy) = (b.sheet.x - super::super::MARGIN, b.sheet.y - super::super::MARGIN);
                let pixels = off
                    .render(|g: &Gfx| {
                        g.begin();
                        g.fill_round(rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
                        parts.compose(g, Stand { x: wx + st.x, y: wy + st.y, ..st });
                    })
                    .unwrap();
                if let Some(dir) = &dir {
                    nightsky_win::image::save_png(&dir.join(format!("trio-{theme}-{mode}-2560x1600@125-{name}.png")), &pixels, w, h).unwrap();
                }
                pixels
            };
            // The loop, at rest: as begun at 14:32:15, and a second on.
            parts.set_clock(0.0);
            let a = shoot(&mut parts, &HashMap::new(), "loop@0s");
            parts.set_clock(1.0);
            let b1 = shoot(&mut parts, &HashMap::new(), "loop@1s");
            assert!(a != b1, "{theme}: a second on, the minute line has grown");
            // An act: the sheen across the wing, 400 ms in.
            let acts = Trio.acts(&b, &view, &lay);
            let mut moments = Moments::default();
            moments.play(false, acts[0].cues.clone());
            for _ in 0..48 {
                moments.step(1.0 / 120.0);
            }
            let looks = moments.looks(&Trio, &b, &view, &parts, false, super::super::style::Life::default(), true);
            assert!(looks.get(&SHEEN).is_some_and(|l| l.opacity > 0.3 && l.dx > 0.0), "{theme}: the sheen is on its way: {:?}", looks.get(&SHEEN));
            shoot(&mut parts, &looks, "act-sheen@400");
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// What `view` draws, with its parts, on the 1366 sheet.
    fn drawn_for(view: &View) -> (SheetBox, Layout, Parts) {
        let (b, screen) = sheet();
        let off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        let lay = Trio.layout(&b, view);
        let mut parts = Parts::default();
        draw_sheet(&Trio, &mut parts, off.gfx(), &b, view, &lay);
        (b, lay, parts)
    }

    /// The reactions when the sheet goes from `before` to `after`: the stance changes' answers.
    fn restanced(before: &View, after: &View) -> (Vec<super::super::react::Event>, Vec<Cue>, Parts, SheetBox, Layout) {
        let (_, _, was) = drawn_for(before);
        let (b, lay, now) = drawn_for(after);
        let events = super::super::react::stance_changes(&was.stances(), &Trio.modules(&b, after, &lay));
        let cues = events.iter().flat_map(|e| Trio.react(e, &b, after, &lay)).collect();
        (events, cues, now, b, lay)
    }

    fn travels(l: &Look) -> bool {
        (l.dx, l.dy, l.scale, l.sy, l.clip) != (0.0, 0.0, 1.0, 1.0, (0.0, 0.0, 0.0, 0.0))
    }

    #[test]
    fn a_call_never_moves_the_search_line_or_top_hit() {
        use super::super::Moments;
        let (quiet_view, calling) = (quiet(Group::Centre), sample_view());
        let (b, _) = sheet();
        let (a, z) = (Trio.layout(&b, &quiet_view), Trio.layout(&b, &calling));
        assert_eq!(a.line, z.line, "the line stays where it is");
        assert_eq!(a.spots.first(), z.spots.first(), "and the top hit");
        let (events, cues, parts, b, _) = restanced(&quiet_view, &calling);
        assert!(events.iter().any(|e| matches!(e, super::super::react::Event::Stance { module: STATIONS, to: Stance::Call, .. })), "{events:?}");
        let still = [PartId::Line, PartId::Caret, PartId::Results, PartId::Module(MAIN)];
        assert!(cues.iter().all(|c| !still.contains(&c.part)), "nothing answering a call touches the line or the top hit");
        // Frame by frame, Lively, they stand still while the stations step forward.
        super::super::super::motion::set_feel(nightsky_theme::Motion::Heavy, false);
        let mut moments = Moments::default();
        moments.play(false, cues);
        for _ in 0..60 {
            moments.step(1.0 / 120.0);
            let looks = moments.looks(&Trio, &b, &calling, &parts, false, super::super::style::Life::default(), true);
            for id in still {
                assert!(looks.get(&id).is_none_or(|l| !travels(l)), "{id:?}: {:?}", looks.get(&id));
            }
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    #[test]
    fn the_module_you_enter_stands_forward_and_the_one_you_leave_settles() {
        use super::super::Moments;
        let life = super::super::style::Life::default();
        super::super::super::motion::set_feel(nightsky_theme::Motion::Glide, false);
        // In: the focus comes to the stations.
        let (centre, now) = (quiet(Group::Centre), quiet(Group::Now));
        let (events, cues, parts, b, _) = restanced(&centre, &now);
        assert_eq!(events, vec![super::super::react::Event::Stance { module: STATIONS, from: Stance::Rest, to: Stance::Forward }]);
        assert!(cues.iter().any(|c| matches!(c.part, PartId::Lead(_))), "a leader runs to it");
        let mut moments = Moments::default();
        moments.play(false, cues);
        let first = moments.looks(&Trio, &b, &now, &parts, false, life, true)[&PartId::Module(STATIONS)];
        assert!(first.dy.abs() < 0.01 && (first.scale - 1.0).abs() < 1e-4, "it starts where it stood: {first:?}");
        for _ in 0..120 {
            moments.step(1.0 / 120.0);
        }
        let there = moments.looks(&Trio, &b, &now, &parts, false, life, true)[&PartId::Module(STATIONS)];
        let stood = super::super::module::stand_as(&Trio::mods(&b, &now), STATIONS, Stance::Forward);
        assert!(stood.dy < -1.0 && stood.scale == 1.0, "it has room to stand forward, lifted, not grown (R10): {stood:?}");
        assert!((there.dy - stood.dy).abs() < 0.05 && (there.dx - stood.dx).abs() < 0.05 && (there.scale - stood.scale).abs() < 1e-3, "lifted: {there:?}");
        // Out: the focus leaves; it settles.
        let (_, cues, parts, b, _) = restanced(&now, &centre);
        let mut moments = Moments::default();
        moments.play(false, cues);
        let leaving = moments.looks(&Trio, &b, &centre, &parts, false, life, true)[&PartId::Module(STATIONS)];
        assert!((leaving.dy - stood.dy).abs() < 0.05, "it starts from forward: {leaving:?}");
        for _ in 0..120 {
            moments.step(1.0 / 120.0);
        }
        let back = moments.looks(&Trio, &b, &centre, &parts, false, life, true).get(&PartId::Module(STATIONS)).copied().unwrap_or_default();
        assert!(!travels(&back), "settled: {back:?}");
        // In Calm it's shown at once by its light alone: no lift, its kit changed.
        super::super::super::motion::set_feel(nightsky_theme::Motion::Glide, true);
        let (_, cues, parts, b, _) = restanced(&centre, &now);
        let mut moments = Moments::default();
        moments.play(true, cues);
        let looks = moments.looks(&Trio, &b, &now, &parts, false, life, false);
        assert!(looks.values().all(|l| !travels(l)), "Calm: nothing moves");
        let theme = nightsky_theme::by_id("graphite");
        assert_ne!(tier::kit(&theme, Tier::Station, Stance::Forward), tier::kit(&theme, Tier::Station, Stance::Rest));
        assert_eq!(parts.stances().iter().find(|(m, _)| *m == STATIONS).map(|(_, s)| *s), Some(Stance::Forward));
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    #[test]
    fn a_changed_value_refreshes_only_its_own_run() {
        let (b, screen) = sheet();
        let off = Offscreen::new(screen.w as u32, screen.h as u32, 1.0).unwrap();
        let mut view = quiet(Group::Centre);
        let lay = Trio.layout(&b, &view);
        let mut parts = Parts::default();
        draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &lay);
        assert!(parts.redrawn().is_empty(), "a first drawing refreshes nothing");
        view.seconds += 1;
        super::super::style::listen();
        draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &lay);
        let runs = super::super::style::heard();
        assert_eq!(parts.redrawn(), &[CLOCK], "a second later, only the clock");
        assert_eq!(runs.iter().map(|r| r.words.as_str()).collect::<Vec<_>>(), vec!["14:32:08"], "and only its run of words");
        assert!(Trio.values().contains(&CLOCK));
        let cues = Trio.react(&super::super::react::Event::Value(CLOCK), &b, &view, &lay);
        assert!(!cues.is_empty() && cues.iter().all(|c| c.part == CLOCK), "{cues:?}");
    }

    #[test]
    fn typing_reacts_only_where_something_changed() {
        use super::super::react::{Event, stance_changes};
        let view = quiet(Group::Centre);
        let (b, lay, parts) = drawn_for(&view);
        let typed = Trio.react(&Event::Typed, &b, &view, &lay);
        let touched: std::collections::HashSet<PartId> = typed.iter().map(|c| c.part).collect();
        assert_eq!(touched, [PartId::Caret, PartId::Glow(MAIN)].into_iter().collect(), "the caret kicks, the rim glows");
        assert!(parts.has(PartId::Glow(MAIN)), "the glow is drawn once, ready");
        // Typing changes no module's stance, and a top hit only answers when it changed.
        let mut more = view.clone();
        more.line.push('m');
        assert!(stance_changes(&parts.stances(), &Trio.modules(&b, &more, &lay)).is_empty());
        let top = Trio.react(&Event::TopHit, &b, &view, &lay);
        assert!(!top.is_empty() && top.iter().all(|c| c.part == PartId::Results));
    }

    #[test]
    fn in_calm_reactions_change_light_only() {
        use super::super::Moments;
        use super::super::react::Event;
        super::super::super::motion::set_feel(nightsky_theme::Motion::Heavy, true);
        let view = sample_view();
        let (b, lay, parts) = drawn_for(&view);
        let events = [
            Event::Typed,
            Event::TopHit,
            Event::Value(CLOCK),
            Event::Notice,
            Event::Stance { module: STATIONS, from: Stance::Rest, to: Stance::Call },
            Event::Stance { module: WING, from: Stance::Forward, to: Stance::Rest },
        ];
        for e in events {
            let mut moments = Moments::default();
            moments.play(true, Trio.react(&e, &b, &view, &lay));
            assert!(!moments.moving(), "{e:?}: no frames asked for");
            let looks = moments.looks(&Trio, &b, &view, &parts, false, super::super::style::Life::default(), false);
            for (id, l) in &looks {
                assert!(!travels(l), "{e:?}: {id:?} moves in Calm: {l:?}");
            }
            // And a glow typing lights lands unseen: no glow in Calm.
            assert!(looks.get(&PartId::Glow(MAIN)).is_none_or(|l| l.opacity == 0.0));
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// Previews of reactions at 2560 x 1600 at 125%, written to
    /// `NIGHTSKY_PREVIEW_DIR` when it's set: the stations standing forward 100 ms
    /// and 400 ms after the focus comes to them, and the rim's glow 80 ms after a key.
    #[test]
    fn the_three_modules_preview_their_reactions() {
        use super::super::Moments;
        use super::super::react::{Event, stance_changes};
        let dir = std::env::var_os("NIGHTSKY_PREVIEW_DIR").map(std::path::PathBuf::from);
        if dir.is_some() {
            // SAFETY: COM for this test thread, for writing the pictures.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        }
        let (w, h, scale) = (2560u32, 1600u32, 1.25f32);
        let screen = Rect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale);
        for (theme, light) in [("graphite", false), ("washi", true)] {
            let mode = if light { "light" } else { "dark" };
            let t = nightsky_theme::resolve_for(theme, &[], if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark }).0;
            let b = sheet_box(screen, scale, Some(sample_dock(screen, t.island_form)), t.island_form);
            let backdrop = if light { 0xC6CAD2 } else { 0x1C2230 };
            let mut off = Offscreen::new(w, h, scale).unwrap();
            off.set_theme(std::sync::Arc::new(t.clone()));
            super::super::super::motion::set_feel(t.motion, false);
            let (before, after) = (quiet(Group::Centre), quiet(Group::Now));
            let lay = Trio.layout(&b, &after);
            let mut parts = Parts::default();
            draw_sheet(&Trio, &mut parts, off.gfx(), &b, &before, &lay);
            let was = parts.stances();
            draw_sheet(&Trio, &mut parts, off.gfx(), &b, &after, &lay);
            let cues: Vec<Cue> = stance_changes(&was, &Trio.modules(&b, &after, &lay)).iter().flat_map(|e| Trio.react(e, &b, &after, &lay)).collect();
            let mut shoot = |parts: &mut Parts, moments: &Moments, view: &View, name: &str| {
                let mut looks = moments.looks(&Trio, &b, view, parts, false, super::super::style::Life::default(), true);
                super::super::depth(&mut looks, &Trio, &b, view, &lay, parts, (0.0, 0.0), true, scale);
                put_looks(parts, &looks, true);
                let st = stand(&b);
                let (wx, wy) = (b.sheet.x - super::super::MARGIN, b.sheet.y - super::super::MARGIN);
                let pixels = off
                    .render(|g: &Gfx| {
                        g.begin();
                        g.fill_round(rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
                        parts.compose(g, Stand { x: wx + st.x, y: wy + st.y, ..st });
                    })
                    .unwrap();
                if let Some(dir) = &dir {
                    nightsky_win::image::save_png(&dir.join(format!("trio-{theme}-{mode}-2560x1600@125-{name}.png")), &pixels, w, h).unwrap();
                }
            };
            let mut moments = Moments::default();
            moments.play(false, cues);
            let mut stepped = 0u32;
            for (ms, name) in [(100u32, "focus-in@100"), (400, "focus-in@400")] {
                while stepped * 1000 / 120 < ms {
                    moments.step(1.0 / 120.0);
                    stepped += 1;
                }
                shoot(&mut parts, &moments, &after, name);
            }
            // A key: the main screen's rim glows.
            let mut typed = Moments::default();
            typed.play(false, Trio.react(&Event::Typed, &b, &after, &lay));
            for _ in 0..10 {
                typed.step(1.0 / 120.0);
            }
            shoot(&mut parts, &typed, &after, "typed-glow@80");
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }


    /// The pointer at each corner of the sheet: full throw.
    const CORNERS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];

    fn moved(looks: &[(PartId, Look)], id: PartId) -> (f32, f32) {
        looks.iter().find(|(p, _)| *p == id).map_or((0.0, 0.0), |(_, l)| (l.dx, l.dy))
    }

    #[test]
    fn parallax_rates_follow_the_tiers() {
        use super::super::parallax::looks;
        let (b, _) = sheet();
        let view = quiet(Group::Centre);
        let mut mods = Trio::mods(&b, &view);
        mods.push(Module::new(3, Rect::new(500.0, 0.0, 300.0, 36.0), Tier::Crown, Material::Island));
        let rig = rig_of(&b, &view);
        let l = looks(&mods, &rig, (1.0, 1.0), false, 1.0, true);
        let back = moved(&l, PartId::Rig(rig.pieces[0].id));
        let at = [back, moved(&l, PartId::Module(STATIONS)), moved(&l, PartId::Module(WING)), moved(&l, PartId::Module(MAIN)), moved(&l, PartId::Module(ModId(3)))];
        assert_eq!(at, [(-1.0, -0.6), (0.0, 0.0), (2.0, 1.2), (5.0, 3.0), (6.0, 3.6)], "posts and beam, stations, wings, main, crown");
        assert!(at.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1), "back to front, each moves more");
        // A collar on the dock doesn't move.
        let collar = rig.pieces.iter().find(|p| p.kind == Kind::Collar).unwrap();
        assert_eq!(moved(&l, PartId::Rig(collar.id)), (0.0, 0.0));
    }

    #[test]
    fn shadows_move_against_the_parallax() {
        use super::super::parallax::looks;
        let (b, _) = sheet();
        let view = quiet(Group::Centre);
        let mods = Trio::mods(&b, &view);
        for throw in CORNERS {
            let l = looks(&mods, &rig_of(&b, &view), throw, false, 1.0, true);
            for (m, rate) in [(STATIONS, 1.0), (WING, 2.0), (MAIN, 3.0)] {
                let s = moved(&l, PartId::Shadow(m));
                assert_eq!(s, (-rate * throw.0, -rate * throw.1 * 0.6), "{m:?} at {throw:?}");
                assert!(s.0 * throw.0 < 0.0, "against the pointer");
            }
        }
    }

    #[test]
    fn faces_rest_on_whole_pixels_at_scale_one() {
        use super::super::parallax::looks;
        let (b, _) = sheet();
        let view = quiet(Group::Centre);
        let mods = Trio::mods(&b, &view);
        // No throw: every module stands exactly where it's drawn, at scale 1.
        let rest = looks(&mods, &rig_of(&b, &view), (0.0, 0.0), true, 1.25, true);
        assert!(rest.iter().all(|(id, _)| !matches!(id, PartId::Module(_) | PartId::Shadow(_))), "nothing moved at rest");
        // Landed anywhere: whole pixels at 125%, and no scale.
        for throw in [(0.37, -0.81), (-0.13, 0.55), (0.9, 0.9), (-1.0, 0.21)] {
            for (id, l) in looks(&mods, &rig_of(&b, &view), throw, true, 1.25, true) {
                if matches!(id, PartId::Module(_) | PartId::Shadow(_) | PartId::Rig(_)) {
                    let whole = |v: f32| ((v * 1.25) - (v * 1.25).round()).abs() < 1e-4;
                    assert!(whole(l.dx) && whole(l.dy) && l.scale == 1.0 && l.sy == 1.0, "{id:?} at {throw:?}: {l:?}");
                }
            }
        }
    }

    #[test]
    fn standing_forward_keeps_every_gap_and_the_frame() {
        use super::super::parallax::tightest;
        let (b, _) = sheet();
        let view = quiet(Group::Centre);
        for station in [Stance::Rest, Stance::Forward, Stance::Call] {
            for wing in [Stance::Rest, Stance::Forward] {
                let mods: Vec<Module> = Trio::mods(&b, &view)
                    .into_iter()
                    .map(|m| match m.id {
                        STATIONS => Module { stance: station, ..m },
                        WING => Module { stance: wing, ..m },
                        _ => m,
                    })
                    .collect();
                for throw in CORNERS.into_iter().chain([(0.0, 0.0)]) {
                    let (gap, outside) = tightest(&mods, &rig_of(&b, &view), super::super::rig::frame(&b), throw, 1.25);
                    assert!(gap >= 12.0 - 0.01, "stations {station:?}, wing {wing:?} at {throw:?}: a gap of {gap} DIPs");
                    assert!(outside <= 0.01, "stations {station:?}, wing {wing:?} at {throw:?}: {outside} DIPs outside the rig's frame");
                }
            }
        }
    }

    #[test]
    fn parallax_never_narrows_a_gap_below_its_minimum() {
        use super::super::parallax::offset;
        let (b, _) = sheet();
        let (stations, wing, main) = boxes(&b);
        for throw in CORNERS {
            let o = |t: Tier| offset(t, throw, true, 1.25);
            let (s, w, m) = (o(Tier::Station), o(Tier::Wing), o(Tier::Main));
            let beside = (main.x + m.0) - (wing.right() + w.0);
            let under = (stations.y + s.1) - (main.bottom() + m.1);
            assert!(beside >= 32.0, "{throw:?}: the wing {beside} DIPs from the main screen");
            assert!(under >= 24.0, "{throw:?}: the stations {under} DIPs under it");
        }
    }

    #[test]
    fn leaders_and_the_cursor_stay_attached_under_parallax() {
        use super::super::parallax::looks;
        use super::super::rig::segment_box;
        let (b, _) = sheet();
        let view = sample_view();
        let mods = Trio::mods(&b, &view);
        let rig = rig_of(&b, &view);
        let leader = rig.leaders[0];
        let pts = leader.route.points().to_vec();
        let station = mods.iter().find(|m| m.id == STATIONS).unwrap();
        for throw in CORNERS.into_iter().chain([(0.0, 0.0)]) {
            let l = looks(&mods, &rig, throw, true, 1.25, true);
            let (mo, so) = (super::super::parallax::offset(Tier::Main, throw, true, 1.25), super::super::parallax::offset(Tier::Station, throw, true, 1.25));
            // The stations stand forward for the call: their top lifts and grows.
            let st = super::super::module::stand_as(&mods, STATIONS, Stance::Call);
            let top = (station.rect.y - (station.rect.y + station.rect.h / 2.0)) * (st.scale - 1.0) + st.dy + so.1;
            // Its foot is on the stations' top edge: it keeps its place across as they grow.
            let side = so.0;
            // Each segment as it shows: its box moved and cut.
            let shown: Vec<Rect> = (0..2)
                .map(|s| {
                    let (a, z) = (pts[s], pts[s + 1]);
                    let at = segment_box(a, z);
                    let lk = l.iter().find(|(p, _)| *p == PartId::Lead(s as u8)).map(|(_, k)| *k).unwrap();
                    Rect::new(at.x + lk.dx + lk.clip.0, at.y + lk.dy + lk.clip.1, at.w - lk.clip.0 - lk.clip.2, at.h - lk.clip.1 - lk.clip.3)
                })
                .collect();
            // Across, from the main screen's edge (its end dot round it) to the gap.
            let near = |a: f32, b: f32, by: f32| (a - b).abs() <= by;
            assert!(near(shown[0].right(), pts[0].0 + mo.0 + 3.6, 0.01), "{throw:?}: it leaves the main screen where it stands: {:?}", shown[0]);
            assert!(near(shown[0].y + shown[0].h / 2.0, pts[0].1 + mo.1, 0.01), "{throw:?}: at the main screen's height");
            // Down the gap, from that corner to the stations' top as they stand.
            assert!(near(shown[1].x + shown[1].w / 2.0, pts[1].0 + side, 0.01), "{throw:?}: down the gap: {:?}", shown[1]);
            assert!(near(shown[1].y, pts[1].1 + mo.1 - 0.75, 0.01), "{throw:?}: from the corner: {:?}", shown[1]);
            assert!(near(shown[1].bottom(), pts[2].1 + top + 3.6, 0.01), "{throw:?}: to the stations' top: {:?} against {}", shown[1], pts[2].1 + top);
            // And the corner joins: the across part reaches the upright one.
            assert!(near(shown[0].x, pts[1].0 + side - 0.75, 0.01), "{throw:?}: the corner joins: {:?} {:?}", shown[0], shown[1]);
        }
        // The cursor is a style's part: held by its module, it rides with it (its group).
        let _ = mods;
    }

    /// Previews of parallax at 2560 x 1600 at 125%, written to
    /// `NIGHTSKY_PREVIEW_DIR` when it's set: during a call (the stations forward,
    /// a leader to them), the pointer still, then at the sheet's top left and
    /// its bottom right, landed.
    #[test]
    fn the_three_modules_preview_their_parallax() {
        let dir = std::env::var_os("NIGHTSKY_PREVIEW_DIR").map(std::path::PathBuf::from);
        if dir.is_some() {
            // SAFETY: COM for this test thread, for writing the pictures.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        }
        let (w, h, scale) = (2560u32, 1600u32, 1.25f32);
        let screen = Rect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale);
        for (theme, light) in [("graphite", false), ("washi", true)] {
            let mode = if light { "light" } else { "dark" };
            let t = nightsky_theme::resolve_for(theme, &[], if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark }).0;
            let b = sheet_box(screen, scale, Some(sample_dock(screen, t.island_form)), t.island_form);
            let backdrop = if light { 0xC6CAD2 } else { 0x1C2230 };
            let mut off = Offscreen::new(w, h, scale).unwrap();
            off.set_theme(std::sync::Arc::new(t.clone()));
            super::super::super::motion::set_feel(t.motion, false);
            let view = sample_view();
            let lay = Trio.layout(&b, &view);
            let mut parts = Parts::default();
            draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &lay);
            let mut pictures = Vec::new();
            for (name, throw) in [("still", (0.0, 0.0)), ("top-left", (-1.0, -1.0)), ("bottom-right", (1.0, 1.0))] {
                let mut looks = super::super::Moments::default().looks(&Trio, &b, &view, &parts, false, super::super::style::Life::default(), true);
                super::super::depth(&mut looks, &Trio, &b, &view, &lay, &parts, throw, true, scale);
                put_looks(&mut parts, &looks, true);
                let st = stand(&b);
                let (wx, wy) = (b.sheet.x - super::super::MARGIN, b.sheet.y - super::super::MARGIN);
                let pixels = off
                    .render(|g: &Gfx| {
                        g.begin();
                        g.fill_round(rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
                        parts.compose(g, Stand { x: wx + st.x, y: wy + st.y, ..st });
                    })
                    .unwrap();
                if let Some(dir) = &dir {
                    nightsky_win::image::save_png(&dir.join(format!("trio-{theme}-{mode}-2560x1600@125-parallax-{name}.png")), &pixels, w, h).unwrap();
                }
                pictures.push(pixels);
            }
            assert!(pictures[0] != pictures[1] && pictures[1] != pictures[2], "{theme}: the depth follows the pointer");
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    /// The previews of the three at 2560 x 1600 at 125% (the build PC's
    /// screen), one theme of each form, at rest and through their opening.
    /// Written to `NIGHTSKY_PREVIEW_DIR` when it's set.
    #[test]
    fn the_three_modules_preview_on_the_build_pcs_screen() {
        use super::super::super::tools::{StartShot, start_picture_in};
        use super::super::{Machine, Moments};
        let dir = std::env::var_os("NIGHTSKY_PREVIEW_DIR").map(std::path::PathBuf::from);
        if dir.is_some() {
            // SAFETY: COM for this test thread, for writing the pictures.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        }
        let save = |name: String, pixels: &[u8], w: u32, h: u32| {
            if let Some(dir) = &dir {
                nightsky_win::image::save_png(&dir.join(name), pixels, w, h).unwrap();
            }
        };
        let (w, h, scale) = (2560u32, 1600u32, 1.25f32);
        let screen = Rect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale);
        for (theme, light) in [("graphite", false), ("washi", true), ("bridge", false), ("mobile-suit", false)] {
            let mode = if light { "light" } else { "dark" };
            // The boot, with the dock over the sheet's foot, during a call.
            for at in [None, Some(0), Some(60), Some(120), Some(300), Some(600)] {
                let shot = StartShot { style: nightsky_theme::StartStyle::Deck, theme: theme.into(), light, screen: 5, at };
                let p = start_picture_in(&shot, &Trio, true).unwrap();
                assert_eq!(p.pixels.len(), (p.w * p.h * 4) as usize);
                save(format!("trio-{theme}-{mode}-2560x1600@125{}.png", at.map(|ms| format!("@{ms}")).unwrap_or_default()), &p.pixels, p.w, p.h);
            }
            let t = nightsky_theme::resolve_for(theme, &[], if light { nightsky_theme::Mode::Light } else { nightsky_theme::Mode::Dark }).0;
            let b = sheet_box(screen, scale, Some(sample_dock(screen, t.island_form)), t.island_form);
            let backdrop = if light { 0xC6CAD2 } else { 0x1C2230 };
            let mut off = Offscreen::new(w, h, scale).unwrap();
            off.set_theme(std::sync::Arc::new(t.clone()));
            super::super::super::motion::set_feel(t.motion, false);
            // At rest, and with the focus on the stations, nothing needing you.
            for (name, group) in [("rest", Group::Centre), ("focus", Group::Now)] {
                let pixels = super::super::render(&mut off, &Trio, &b, screen, &quiet(group), None, true, backdrop).unwrap();
                save(format!("trio-{theme}-{mode}-2560x1600@125-{name}.png"), &pixels, w, h);
            }
            // The close, 50 and 120 ms in, from rest.
            let view = quiet(Group::Centre);
            let lay = Trio.layout(&b, &view);
            let mut parts = Parts::default();
            draw_sheet(&Trio, &mut parts, off.gfx(), &b, &view, &lay);
            for ms in [50u32, 120] {
                let (mut m, mut moments) = (Machine::new(), Moments::default());
                m.open(false);
                moments.open(false, Trio.open(&b, &view, &lay));
                for _ in 0..480 {
                    m.step(1.0 / 120.0);
                    moments.step(1.0 / 120.0);
                }
                m.close(false);
                moments.close(false, Trio.close(&b, &view, &lay));
                for _ in 0..(ms * 120 / 1000) {
                    m.step(1.0 / 120.0);
                    moments.step(1.0 / 120.0);
                }
                let mut looks = moments.looks(&Trio, &b, &view, &parts, true, super::super::style::Life::default(), true);
                super::super::depth(&mut looks, &Trio, &b, &view, &lay, &parts, (0.0, 0.0), true, scale);
                put_looks(&mut parts, &looks, true);
                let st = stand(&b);
                let (wx, wy) = (b.sheet.x - super::super::MARGIN, b.sheet.y - super::super::MARGIN);
                let (ww, wh) = (b.sheet.w + 2.0 * super::super::MARGIN, b.sheet.h + super::super::MARGIN);
                let pixels = off
                    .render(|g: &Gfx| {
                        g.begin();
                        g.fill_round(rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
                        g.push_clip(rect(wx, wy, ww, wh));
                        parts.compose(g, Stand { x: wx + st.x, y: wy + st.y, ..st });
                        g.pop_clip();
                    })
                    .unwrap();
                save(format!("trio-{theme}-{mode}-2560x1600@125-close@{ms}.png"), &pixels, w, h);
            }
        }
        super::super::super::motion::set_feel(nightsky_theme::Motion::Snap, false);
    }
}
