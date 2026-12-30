//! Flight Deck: a command floor in the sheet.
//!
//! The crown is the status crawl, hanging from the sheet's top edge. Below it
//! a main screen holds the search, the top hit and the next results, between
//! two wing screens with the huge read-outs: the focus time left, and the
//! clock with the next event. Four numbered operator stations stand along
//! the foot: now, desktops, people and system. 03 and 04 stand on the dock at
//! its width, between two rails that run up from the dock's ends; 02 and 05
//! fill the floor to each side and turn in towards the middle.
//!
//! Everything is laid out from the sheet's box, so it holds from 1000 × 460
//! (1366 × 768) to 1240 × 720. Each screen, station and rail is a picture of
//! its own that the compositor moves; only what ticks is drawn again.
//!
//! On a wide sheet the deck is a rig of modules, not a slab. The main screen
//! stands on two pylons from the dock's ends, the wings hang from the beam, the
//! crown hangs in front of it and the four stations stand on the dock line,
//! each a face of its own with clear desktop in the gaps between. Under 1000
//! DIPs across, it's the narrow slab.

use std::cell::Cell;

use nightsky_search::Kind;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};

use super::super::super::form;
use super::super::super::gfx::{Gfx, rect};
use super::super::super::motion::{CONTENT, DETENT, FLASH_MS, FLASH_PULSES, NEEDLE, PANEL, PISTON, SHAPE, SINK, SLIDE, SWEEP, SWEEP_TURN};
use super::super::body::{View, box_key};
use super::super::conductor::Act;
use super::super::data::{QUICK_TIMERS, Row, SideAct, StartData};
use super::super::strip::{self, STRIP_H};
use super::super::input::{Group, Spot};
use super::super::mech::{self, Gear, Metal};
use super::super::module::{Material, ModId, Module, Stance, Tier};
use super::super::rig::{self, Kind as RigKind, Leader, Piece, Ride, Rig, RigId, Route};
use super::super::tier;
use super::super::boot;
use super::super::parts::{Channel, Look, Loop, PartId, Parts, key_of};
use super::super::place::{CROWN_H, Fit, Rect, SheetBox, TUCK};
use super::{Cue, Layout, Life, Style, Type, chip, corners, fit as fit_at, haze, mark, rim, ticks, top_edge, width as width_at, words as words_at};

thread_local! {
    /// The least size words are laid out at while a module drawn smaller for
    /// its distance is drawn: they land at 12 DIPs or more.
    static LEAST: Cell<f32> = const { Cell::new(0.0) };
}

/// `face` at least as big as the module being drawn needs.
fn laid_type(face: Type) -> Type {
    let least = LEAST.with(Cell::get);
    if face.size < least { Type { size: least, ..face } } else { face }
}

/// What `draw` draws, in a module drawn at `k` for its distance: its words
/// laid out big enough to land at 12 DIPs.
pub(crate) fn at_scale<R>(k: f32, draw: impl FnOnce() -> R) -> R {
    let was = LEAST.with(|l| l.replace(if k < 1.0 { 12.0 / k + 0.01 } else { 0.0 }));
    let out = draw();
    LEAST.with(|l| l.set(was));
    out
}

pub(crate) fn words(g: &Gfx, said: &str, face: Type, at: Rect, rgb: u32, alpha: f32, align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT) {
    words_at(g, said, laid_type(face), at, rgb, alpha, align);
}

pub(crate) fn fit(g: &Gfx, said: &str, face: Type, w: f32) -> String {
    fit_at(g, said, laid_type(face), w)
}

pub(crate) fn width(g: &Gfx, said: &str, face: Type) -> f32 {
    width_at(g, said, laid_type(face))
}

/// Flight Deck.
pub(crate) struct Deck;

// Its parts, by where they lie (see `PartId::rank`).
const FLOOR: PartId = PartId::Own(10);
pub(crate) const WING_L: PartId = PartId::Own(20);
/// Over its own face (`Face(5)`, 23): a module's parts lie over its face.
pub(crate) const WING_R: PartId = PartId::Own(24);
const MAIN: PartId = PartId::Own(22);
/// Stations 02, 03, 04 and 05.
const STATIONS: [PartId; 4] = [PartId::Own(30), PartId::Own(31), PartId::Own(32), PartId::Own(33)];
const CALL: PartId = PartId::Own(36);
const RAILS: [PartId; 2] = [PartId::Own(40), PartId::Own(41)];
const SCAN: PartId = PartId::Own(45);
const SCANLINES: PartId = PartId::Own(46);
const POWER: PartId = PartId::Own(47);
const BAND: PartId = PartId::Own(50);
const TILES: PartId = PartId::Own(105);
/// The dial strip, where the legend stood.
const STRIP: PartId = PartId::Strip;
/// The dock's pins across a tall main screen's foot.
const PINS_ROW: PartId = PartId::Own(107);
const LAMPS: [PartId; 4] = [PartId::Own(200), PartId::Own(201), PartId::Own(202), PartId::Own(203)];
pub(crate) const CURSOR: [PartId; 4] = [PartId::Own(230), PartId::Own(231), PartId::Own(232), PartId::Own(233)];
pub(crate) const CRAWL: PartId = PartId::Own(251);
/// The machine's drive: each corner's pair, C on the pylon and I meshed with
/// it, half tucked behind the main screen's corner; C's lit tips; each corner's
/// light, which doesn't turn.
pub(crate) const TRAIN: [[PartId; 2]; 2] = [[PartId::Mech(0), PartId::Mech(1)], [PartId::Mech(3), PartId::Mech(4)]];
pub(crate) const TIPS: [PartId; 2] = [PartId::Mech(6), PartId::Mech(7)];
pub(crate) const LIGHTS: [PartId; 2] = [PartId::Mech(8), PartId::Mech(9)];
/// The restraints: two bolts on each of the main screen's collars, on the
/// pylons' tops (the left's outer and inner, the right's inner and outer), held
/// by the main screen; and two pistons from the main screen's side to each
/// wing's inner edge, held by the wing.
pub(crate) const BOLTS: [PartId; 4] = [PartId::Own(160), PartId::Own(161), PartId::Own(162), PartId::Own(163)];
pub(crate) const PISTONS: [[PartId; 2]; 2] = [[PartId::Own(164), PartId::Own(165)], [PartId::Own(166), PartId::Own(167)]];

/// The read-outs that flip, by number: the crown's clock (the one clock), the
/// focus countdown or the length a press starts, the result count, the copy's
/// percent (an odometer), and the battery and volume gauges (needles). 2 was
/// the wing's clock, gone now.
pub(crate) const FLAP_CLOCK: u8 = 0;
pub(crate) const FLAP_COUNTDOWN: u8 = 1;
pub(crate) const FLAP_COUNT: u8 = 3;
pub(crate) const FLAP_COPY: u8 = 4;
pub(crate) const GAUGE_BAT: u8 = 5;
pub(crate) const GAUGE_VOL: u8 = 6;
/// The needles (battery in Links, volume and the music's VU in Sound), each
/// held by its station, and the crown's bezel rings, held by the crown.
pub(crate) const NEEDLES: [PartId; 3] = [PartId::Own(168), PartId::Own(169), PartId::Own(170)];
pub(crate) const RINGS: [PartId; 2] = [PartId::Own(171), PartId::Own(172)];
/// A flipping read-out's leaves, from the pool: two a cell (the old digit's
/// top and bottom halves, or the old and new digits of a roll).
const LEAVES_FROM: u8 = 16;
pub(crate) fn flap_leaf(id: u8, cell: usize, second: bool) -> PartId {
    PartId::Brief(LEAVES_FROM + 16 * id + 2 * cell as u8 + u8::from(second))
}
/// Run's parts, lent from the pool while it plays, bottom to top: four speed
/// lines and the rail, the row thrown, and the impact plate.
pub(crate) const RUN_LINES: [PartId; 4] = [PartId::Brief(100), PartId::Brief(101), PartId::Brief(102), PartId::Brief(103)];
pub(crate) const RUN_RAIL: PartId = PartId::Brief(104);
pub(crate) const RUN_TILE: PartId = PartId::Brief(105);
pub(crate) const RUN_IMPACT: PartId = PartId::Brief(106);
/// The idle acts' own parts, lent only while their act plays: the radar's sweep
/// (held by System) and a piston's breath (held by its wing, over the piston).
/// `View::act` names the act playing by these numbers.
pub(crate) const RADAR_SWEEP: PartId = PartId::Brief(110);
pub(crate) const PISTON_BREATH: PartId = PartId::Brief(111);
pub(crate) const ACT_RADAR: u8 = 1;
pub(crate) const ACT_PISTON: u8 = 2;
/// How far a breathing piston's stage joint goes out.
const BREATH: f32 = 2.0;

/// How far the row is thrown along its rail, and Run's moments (real ms):
/// the impact for one frame after the hit-stop, then the throw.
pub(crate) const THROW: f32 = 24.0;
const IMPACT_END: f32 = 50.0;
const THROW_MS: f32 = 95.0;

/// Run's parts' looks `ms` (real) after the row was run, with `room` DIPs
/// between the row's right edge and the main screen's glass: the row thrown
/// past it is cut there, so nothing of Run leaves the main screen.
pub(crate) fn run_looks(ms: f32, calm: bool, room: f32) -> Vec<(PartId, Look)> {
    use super::super::HIT_STOP_MS;
    let shown = |on: bool| Look::faded(if on { 1.0 } else { 0.0 });
    if calm {
        let mut out = vec![(RUN_IMPACT, shown(ms < IMPACT_END)), (RUN_TILE, shown(true)), (RUN_RAIL, shown(false))];
        out.extend(RUN_LINES.iter().map(|&id| (id, shown(false))));
        return out;
    }
    let u = ((ms - IMPACT_END) / THROW_MS).clamp(0.0, 1.0);
    let dx = THROW * u * u;
    let thrown = Look { clip: (0.0, 0.0, (dx - room).max(0.0), 0.0), ..Look::moved(dx, 0.0) };
    let trail = if ms < IMPACT_END { 0.0 } else { (1.0 - (ms - IMPACT_END - THROW_MS) / (super::super::RUN_DONE_MS - IMPACT_END - THROW_MS)).clamp(0.0, 1.0) };
    let mut out = vec![(RUN_TILE, thrown), (RUN_IMPACT, shown((HIT_STOP_MS..IMPACT_END).contains(&ms))), (RUN_RAIL, Look::faded(trail))];
    out.extend(RUN_LINES.iter().map(|&id| (id, Look::faded(trail))));
    out
}

/// Speed line `n` behind a row `r` thrown along its rail: 2 DIPs tall (the
/// odd ones 1, in the signal), 16 to 40 long, ending where the row lands,
/// cut at the main screen's glass `room`.
pub(crate) fn run_line(r: Rect, n: usize, room: Rect) -> Rect {
    let len = [40.0, 28.0, 36.0, 16.0][n];
    let h = if n.is_multiple_of(2) { 2.0 } else { 1.0 };
    let y = (r.y + r.h * [0.28, 0.42, 0.58, 0.72][n]).round();
    let x = (r.x + THROW - len).max(room.x);
    Rect::new(x, y, r.x + THROW - x, h)
}

/// The rail a row is thrown along: 2 DIPs under it, from its icon's left to the
/// throw's length past its right edge, ending at the main screen's glass `room`
/// (nothing of Run leaves the main screen).
pub(crate) fn run_rail(r: Rect, room: Rect) -> Rect {
    let y = (r.bottom() + 1.0).min(room.bottom() - 2.0);
    Rect::new(r.x + 6.0, y, (r.right() + THROW).min(room.right()) - (r.x + 6.0), 2.0)
}

/// Where Run plays: the main screen's glass, inside its rim.
pub(crate) fn run_room(b: &SheetBox) -> Rect {
    let m = geo(b).main;
    Rect::new(m.x + 6.0, m.y + 6.0, m.w - 12.0, m.h - 12.0)
}

thread_local! {
    /// A theme a drawing takes in place of its sheet's: the impact plate's
    /// inverted one, while it's drawn.
    static THEME_OVER: std::cell::RefCell<Option<std::sync::Arc<nightsky_theme::Theme>>> = const { std::cell::RefCell::new(None) };
}

/// The theme `g` draws a row in: its own, or the impact's while it's drawn.
pub(crate) fn theme_of(g: &Gfx) -> std::sync::Arc<nightsky_theme::Theme> {
    THEME_OVER.with(|o| o.borrow().clone()).unwrap_or_else(|| g.theme.clone())
}

/// Run's impact plate: `draw` (the row) in its sheet's theme inverted, on a
/// flat white plate over `r`, its words and icon in ink.
pub(crate) fn impact(g: &Gfx, r: Rect, draw: impl FnOnce(&Gfx)) {
    THEME_OVER.with(|o| *o.borrow_mut() = Some(std::sync::Arc::new(nightsky_theme::Theme { hot_shade: 0xFFFFFF, hot_lit: 0xFFFFFF, hot_opacity: 1.0, hot_line: 0x000000, hot_ink: 0x000000, ink: 0x000000, soft: 0x000000, dim: 0x000000, ..(*g.theme).clone() })));
    g.fill_round(d2d(r), 0.0, 0xFFFFFF, 1.0);
    draw(g);
    THEME_OVER.with(|o| *o.borrow_mut() = None);
}

/// The sheet height (DIPs) from which System may read on needles (design
/// 2.8: sheets 600 or more tall, where its station has a slot for them).
const GAUGES_FROM: f32 = 600.0;
/// The bezel's room at the crown's right end, and its two rings, tied to the
/// one clock: the outer is its seconds, a step a second and a turn a minute;
/// the inner its minutes, a step a minute and a turn an hour. Each is
/// (segments, period in seconds, steps a turn); its index is the hand.
const BEZEL_W: f32 = 30.0;
const RING_OUT: (u16, f32, u16) = (12, 60.0, 60);
const RING_IN: (u16, f32, u16) = (12, 3600.0, 60);
/// The crown's lamp: "ALL CLEAR", or what needs you, where the tag stood.
pub(crate) const CROWN_LAMP: PartId = PartId::Own(250);
/// The flips' moves: the top half falls in a step, the bottom lands in the next.
const LAND_AFTER: f32 = 83.0;

/// A read-out laid out as cells: how much smaller the module that holds it
/// is drawn (wings and stations stand back), its cells as laid out and how
/// far they lean (with an italic face), its digits' face and ink, and
/// whether it rolls (an odometer) rather than flaps.
struct Readout {
    scale: f32,
    cells: Vec<(char, Rect)>,
    skew: f32,
    face: Type,
    ink: Hue,
    rolls: bool,
}

/// Which of the theme's inks a read-out's digits take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hue {
    Ink,
    Signal,
    Dim,
}

impl Hue {
    fn of(self, tk: &nightsky_theme::Theme) -> u32 {
        match self {
            Hue::Ink => tk.ink,
            Hue::Signal => tk.signal,
            Hue::Dim => tk.dim,
        }
    }
}

/// Where read-out `id` stands for `view` on the sheet `geo`, and what it
/// shows, if it shows: `g` measures the count's word (the cells stand left
/// of it); without one the cells' places across are near enough for a flip's
/// heights, which is all it needs.
fn readout(id: u8, geo: &Geo, form: nightsky_theme::Form, view: &View, s: &Screen, g: Option<&Gfx>) -> Option<(String, Readout)> {
    if !geo.modular {
        return None;
    }
    let d = &view.side.data;
    let scale_of = |k: usize| geo.scaled[k].map_or(1.0, |(_, s)| s);
    match id {
        FLAP_CLOCK => {
            let (_, _, time) = crown_parts(geo, form);
            let text = format!("{}:{:02}", view.clock, view.seconds);
            let c = mech::Cells::for_digits(15.0);
            let cells = c.lay(&text, time.right(), time.y + ((time.h - c.h) / 2.0).round(), true);
            Some((text, Readout { scale: 1.0, cells, skew: 0.0, face: Type::mono(15.0), ink: Hue::Ink, rolls: false }))
        }
        FLAP_COUNTDOWN => {
            let w = geo.wing_l?;
            let i = wing_inside(w);
            // The focus left while it runs; at rest the length a press starts,
            // as the dial turns it: never "--:--".
            let (text, ink) = match focus_timers(d).0.map(|n| &d.timers[n]) {
                Some(t) => (t.value.clone(), Hue::Signal),
                None => (view.focus_minutes().to_string(), Hue::Ink),
            };
            let top = focus_plan(w, geo, d).top;
            let digits = Rect::new(i.x, top + 18.0, i.w, (geo.big * 1.34).ceil());
            // The largest digits whose cells, leaning with them, fit inside
            // the wing's padding (and MIN after them at rest).
            let room = if focus_timers(d).0.is_some() { i.w } else { i.w - 44.0 };
            let mut size = geo.big.floor();
            while size > 12.0 && mech::Cells::for_digits(size).slanted().width(&text) + 1.0 > room {
                size -= 1.0;
            }
            let c = mech::Cells::for_digits(size).slanted();
            let cells = c.lay(&text, i.x, digits.y + ((digits.h - c.h) / 2.0).round(), false);
            Some((text, Readout { scale: scale_of(0), cells, skew: c.skew, face: Type::mono(size).weight(800).italic(), ink, rolls: false }))
        }
        FLAP_COUNT => {
            // The compact dial strip stands where the count would.
            if view.rows.is_empty() || view.line.is_empty() || s.compact.is_some() {
                return None;
            }
            let text = view.rows.len().to_string();
            let word = if view.rows.len() == 1 { "RESULT" } else { "RESULTS" };
            let r = s.line;
            let word_w = g.map_or(word.len() as f32 * 9.4, |g| width(g, word, Type::mono(12.0).spaced(0.18))) + 4.0;
            let c = mech::Cells::for_digits(13.0);
            let cells = c.lay(&text, r.right() - 10.0 - word_w - 4.0, r.y + ((r.h - c.h) / 2.0).round(), true);
            Some((text, Readout { scale: 1.0, cells, skew: 0.0, face: Type::mono(13.0), ink: Hue::Dim, rolls: false }))
        }
        FLAP_COPY => {
            let w = geo.wing_l?;
            let r = d.running.first().filter(|r| r.progress.is_some())?;
            let text = format!("{:.0}%", r.progress.unwrap_or(0.0) * 100.0);
            let (_, b) = wing_cells(w, geo);
            let value = Rect::new(b.x, b.y + 22.0, b.w, b.h - 22.0);
            let size = if geo.tall { 26.0 } else { 24.0 };
            let c = mech::Cells::for_digits(size * 0.8);
            let cells = c.lay(&text, value.x, value.y + ((value.h - c.h) / 2.0).round(), false);
            Some((text, Readout { scale: scale_of(0), cells, skew: 0.0, face: Type::mono(size * 0.8), ink: Hue::Ink, rolls: true }))
        }
        _ => None,
    }
}

/// Each read-out's row as laid out, its cells' lean included, and the
/// padded box of the module it sits in: a wing's inside, the crown's time
/// slot, the main screen's line inside its ends. For the tests.
#[cfg(test)]
pub(crate) fn readout_rows(b: &SheetBox, view: &View) -> Vec<(u8, Rect, Rect)> {
    let geo = geo(b);
    let s = screen(&geo, !view.side.data.needs.is_empty(), view.rows.len(), view.side.data.pins.len().min(PINS));
    let mut out = Vec::new();
    for id in [FLAP_CLOCK, FLAP_COUNTDOWN, FLAP_COUNT, FLAP_COPY] {
        let Some((_, r)) = readout(id, &geo, b.form, view, &s, None) else { continue };
        let boxes: Vec<Rect> = r.cells.iter().map(|(_, at)| mech::slanted_box(*at, r.face.size, r.skew, at.y, at.bottom())).collect();
        let Some(first) = boxes.first().copied() else { continue };
        let row = boxes.iter().fold(first, |a, c| {
            let (x0, y0) = (a.x.min(c.x), a.y.min(c.y));
            Rect::new(x0, y0, a.right().max(c.right()) - x0, a.bottom().max(c.bottom()) - y0)
        });
        let padded = match id {
            FLAP_CLOCK => crown_parts(&geo, b.form).2,
            FLAP_COUNTDOWN | FLAP_COPY => wing_inside(geo.wing_l.unwrap_or_default()),
            _ => Rect::new(s.line.x + 10.0, s.line.y, s.line.w - 20.0, s.line.h),
        };
        out.push((id, row, padded));
    }
    out
}

/// A read-out drawn as its cells (in the picture of the part that holds it):
/// flap cells, or an odometer's drum windows.
fn draw_readout(g: &Gfx, m: &Metal, r: &Readout) {
    if r.rolls {
        for (c, at) in &r.cells {
            let ink = r.ink.of(&g.theme);
            if c.is_ascii_digit() {
                g.fill_round(d2d(*at), 2.0, m.cell, 1.0);
                words(g, &c.to_string(), r.face, *at, mech::on_cell(ink, m.cell), 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
            } else {
                words(g, &c.to_string(), r.face, *at, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
        }
    } else {
        mech::flap_row(g, m, &r.cells, r.face, r.ink.of(&g.theme), r.skew);
    }
}

/// Links' instruments, where the station has room under its rows (the taller
/// screens; shorter ones keep the bars): the battery's needle gauge, and the
/// radar with a blip for each Bluetooth device connected, each with its name
/// under it. As laid out in the station.
struct Instruments {
    bat: Option<mech::Gauge>,
    radar: Option<((f32, f32), f32)>,
    labels: Vec<(Rect, String)>,
}

/// Links' rows, each a spot, and its instruments under them where there's room:
/// the battery, the Wi-Fi, Bluetooth devices, the dial.
#[derive(Default)]
struct LinksPlan {
    power: Option<Rect>,
    /// The battery's bar under its row, where no needle shows it.
    power_bar: Option<Rect>,
    wifi: Option<Rect>,
    bt: Vec<Rect>,
    dial: Option<Rect>,
    ins: Option<Instruments>,
    /// With no room for a device's row, the radar and its name stand for
    /// the first device: a press there lets it go, as its row's would.
    radar_spot: Option<Rect>,
}

const LINK_ROW: f32 = 22.0;
const INSTRUMENTS_H: f32 = 50.0;

fn links_plan(geo: &Geo, view: &View) -> Option<LinksPlan> {
    let s = geo.stations[3]?;
    let d = &view.side.data;
    let b = station_body(s);
    let row = |y: f32| Rect::new(b.x, y, b.w, 18.0);
    let mut p = LinksPlan::default();
    // The needles show on a tall sheet as modules, where the rows leave room.
    let rows = usize::from(d.power.is_some()) + usize::from(d.network.is_some()) + usize::from(d.dial.is_some());
    let wants = geo.modular && geo.gauges && (d.power.is_some() || !d.bluetooth.is_empty());
    let devices = d.bluetooth.len().min(3);
    // Whether `bt` device rows fit, a row each `pitch` apart, with the
    // battery's bar under its row or not, and the instruments or not.
    let fits = |bt: usize, bar: bool, pitch: f32, ins: bool| {
        (rows + bt) as f32 * pitch + if bar && d.power.is_some() { 12.0 } else { 0.0 } + if ins { INSTRUMENTS_H } else { 0.0 } <= b.h + 0.5
    };
    let most = |bar: bool, pitch: f32, ins: bool| (0..=devices).rev().find(|&k| fits(k, bar, pitch, ins));
    // The instruments where they fit (the radar stands for a device no row
    // names); else the bar with as many devices as fit; else at least one
    // device (each is selectable), the bar giving way (the row says the
    // percent), then the rows closer.
    let tight = (b.h / (rows + 1) as f32).floor().clamp(18.0, LINK_ROW);
    let (gauges, bar, pitch, bt_n) = match (wants, devices) {
        (true, _) if fits(0, false, LINK_ROW, true) => (true, false, LINK_ROW, most(false, LINK_ROW, true).unwrap_or(0)),
        (_, 0) => (false, true, LINK_ROW, 0),
        _ => match most(true, LINK_ROW, false).filter(|&k| k > 0) {
            Some(k) => (false, true, LINK_ROW, k),
            None if fits(1, false, LINK_ROW, false) => (false, false, LINK_ROW, most(false, LINK_ROW, false).unwrap_or(1)),
            None => (false, false, tight, usize::from(fits(1, false, tight, false))),
        },
    };
    let mut y = b.y;
    if d.power.is_some() {
        p.power = Some(row(y));
        if bar {
            p.power_bar = Some(Rect::new(b.x, y + 21.0, b.w, 8.0));
            y += 34.0;
        } else {
            y += pitch;
        }
    }
    if d.network.is_some() && y + 18.0 <= b.bottom() + 0.5 {
        p.wifi = Some(row(y));
        y += pitch;
    }
    for _ in 0..bt_n {
        if y + 18.0 > b.bottom() + 0.5 {
            break;
        }
        p.bt.push(row(y));
        y += pitch;
    }
    if d.dial.is_some() && y + 18.0 <= b.bottom() + 0.5 {
        p.dial = Some(row(y));
        y += pitch;
    }
    if gauges && b.bottom() - y >= INSTRUMENTS_H {
        let h = INSTRUMENTS_H;
        let bw = ((b.w - 16.0) / 3.0).min(84.0).floor();
        let label = |k: f32| Rect::new(b.x + k * (bw + 8.0), y + h - 13.0, bw, 12.0);
        let bat = d.power.map(|_| {
            let r = ((h - 13.0) / 2.0).min(bw / 2.0 - 4.0).floor();
            mech::Gauge { centre: ((b.x + bw / 2.0).round(), (y + 2.0 + r).round()), r }
        });
        let radar = (!d.bluetooth.is_empty()).then(|| (((b.x + (bw + 8.0) + bw / 2.0).round(), (y + (h - 13.0) / 2.0).round()), ((h - 16.0) / 2.0).floor()));
        let mut labels = Vec::new();
        if bat.is_some() {
            labels.push((label(0.0), "BAT".to_string()));
        }
        if radar.is_some() {
            // Named for its device where no row names it.
            let named = p.bt.is_empty().then(|| d.bluetooth.first().map(|b| b.name.clone())).flatten();
            if named.is_some() {
                p.radar_spot = Some(Rect::new(b.x + bw + 8.0 - 4.0, y - 2.0, bw + 8.0, h + 4.0));
            }
            labels.push((label(1.0), named.unwrap_or_else(|| "LINK".to_string())));
        }
        p.ins = Some(Instruments { bat, radar, labels });
    }
    Some(p)
}

/// Links' instruments, where they show.
fn instruments(geo: &Geo, view: &View) -> Option<Instruments> {
    links_plan(geo, view)?.ins
}

/// Sound's rows: what plays (with its controls), or the player to resume; the
/// output a turn switches; the volume a turn sets, on its needle where there's
/// room.
#[derive(Default)]
struct SoundPlan {
    play: Option<Rect>,
    resume: Option<Rect>,
    output: Option<Rect>,
    volume: Option<Rect>,
    gauge: Option<mech::Gauge>,
}

/// The volume's width where it shares its row with the output.
const VOL_SHARED: f32 = 64.0;

fn sound_plan(geo: &Geo, d: &StartData) -> Option<SoundPlan> {
    let s = geo.stations[0]?;
    let b = station_body(s);
    let mut p = SoundPlan::default();
    let mut y = b.y;
    if d.playing.is_some() {
        p.play = Some(Rect::new(b.x, y, b.w, 40.0));
        y += 40.0 + 16.0;
    } else if d.last_player.is_some() {
        p.resume = Some(Rect::new(b.x, y, b.w, 18.0));
        y += LINK_ROW;
    }
    if d.sound.is_some() {
        // With room for one row only, the output and the volume share it, each
        // its value alone (both are always there to turn).
        if y + 18.0 <= b.bottom() + 0.5 && y + LINK_ROW + 18.0 > b.bottom() + 0.5 {
            p.output = Some(Rect::new(b.x, y, b.w - VOL_SHARED - 10.0, 18.0));
            p.volume = Some(Rect::new(b.right() - VOL_SHARED, y, VOL_SHARED, 18.0));
            return Some(p);
        }
        if y + 18.0 <= b.bottom() + 0.5 {
            p.output = Some(Rect::new(b.x, y, b.w, 18.0));
            y += LINK_ROW;
        }
        if geo.modular && geo.gauges && y + 24.0 <= b.bottom() + 0.5 {
            let row = Rect::new(b.x, y, b.w, 24.0);
            p.volume = Some(row);
            p.gauge = Some(mech::Gauge { centre: (row.right() - 13.0, row.y + 13.0), r: 11.0 });
        } else if y + 18.0 <= b.bottom() + 0.5 {
            p.volume = Some(Rect::new(b.x, y, b.w, 18.0));
        }
    }
    Some(p)
}

/// The VU needle's gauge at the right of the play row in Sound, while
/// music plays and the row has room for it: over the title's end, clear of
/// Play and Next under it.
fn vu(geo: &Geo, view: &View) -> Option<mech::Gauge> {
    view.side.data.playing.as_ref().filter(|p| p.playing)?;
    let play = sound_plan(geo, &view.side.data)?.play?;
    (play.w >= 220.0).then(|| mech::Gauge { centre: (play.right() - 14.0, play.y + 10.0), r: 11.0 })
}

/// The driven gear's tips stay lit this long after a click (s, the
/// theme's time): one step on twos.
const TIPS_LIT: f32 = 0.083;
const TIME: PartId = PartId::Own(252);
/// The crawl's two soft ends, over it, still while it scrolls under them.
pub(crate) const CRAWL_EDGES: PartId = PartId::Own(253);
/// The main screen's header strip, which a call's band takes over.
const HEADER: PartId = PartId::Own(49);
/// The clamps where the pylons hold the main screen's foot: its own parts,
/// lying over its face and under its words.
const CLAMPS: [PartId; 2] = [PartId::Rig(RigId { at: MAIN_MOD, over: true, n: 0 }), PartId::Rig(RigId { at: MAIN_MOD, over: true, n: 1 })];
/// The sheens acts pass across the wings.
const SHEENS: [PartId; 2] = [PartId::Act(0), PartId::Act(1)];
/// The scan band an act runs down the main screen, under its words.
pub(crate) const SCAN_ACT: PartId = PartId::Beneath(0);
/// The Wi-Fi bars lighting in turn on station 05.
pub(crate) const WIFI_ACT: PartId = PartId::Act(2);
/// The glow that breathes once over the focus countdown.
pub(crate) const GLOW_ACT: PartId = PartId::Act(3);
/// A call's band, dimmed once by each, in turn: one part a pulse, since
/// looks on one part multiply and a pulse waiting to start shows its start.
pub(crate) const PULSES: [PartId; 3] = [PartId::Act(4), PartId::Act(5), PartId::Act(6)];

/// The modules on a wide sheet, back to front: stations 02 to 05, the wings,
/// the main screen and the crown.
pub(crate) const STATION_MODS: [ModId; 4] = [ModId(0), ModId(1), ModId(2), ModId(3)];
pub(crate) const WING_MODS: [ModId; 2] = [ModId(4), ModId(5)];
pub(crate) const MAIN_MOD: ModId = ModId(6);
pub(crate) const CROWN_MOD: ModId = ModId(7);

// The spacing on a wide sheet (DIPs).
/// Each wing from the main screen: parallax takes 3 from it at most.
const WING_GAP: f32 = 35.0;
/// The station row under the main screen.
const ROW_GAP: f32 = 36.0;
/// Between stations: a pylon runs up the middle of the gap at each dock end.
const STATION_GAP: f32 = 16.0;
/// The main screen under the crown.
const CROWN_CLEAR: f32 = 16.0;
/// The wings' tops stand this far under the main screen's, and their feet hang this far below its foot.
const WINGS_DROP: f32 = 16.0;
const WINGS_HANG: f32 = 19.0;
/// The wings, and the outer stations, from the sheet's ends.
const SIDE_X: f32 = 12.0;
const ROW_X: f32 = 14.0;
/// The main screen's width, which its results keep; the wings give way first.
const MAIN_W: f32 = 740.0;
const WING_LEAST: f32 = 176.0;
const WING_MOST: f32 = 203.0;
const CROWN_W: f32 = 460.0;
const PYLON_W: f32 = 12.0;
/// A station's header.
const HEAD: f32 = 28.0;
/// How far the crawl fades out at each end of its window.
pub(crate) const CRAWL_FADE: f32 = 28.0;

/// The status crawl takes this long to go round once.
pub(crate) const CRAWL_LAP: f32 = 40.0;
/// A faint band runs down the main screen this often.
const SCAN_EVERY: f32 = 7.0;
const SCAN_H: f32 = 90.0;
/// Each station's lamp dips in turn, this often; a warning lamp pulses on FLASH_MS.
const LAMP_EVERY: f32 = 4.2;
/// The bright line the main screen powers on from: when, and how long (ms).
const POWER_AT: f32 = 20.0;
const POWER_MS: f32 = 200.0;
/// The gap between stations, and the rails' width.
const GAP: f32 = 14.0;
const RAIL_W: f32 = 8.0;
/// Fewer than this across, a side station isn't worth having.
const SIDE_LEAST: f32 = 150.0;
/// The middle pair stand on the dock at its width, but never narrower than this each.
const PAIR_LEAST: f32 = 190.0;

// Faces, as the mockup's CSS sets them (DIPs; tracking as a share of the size).
const LABEL: Type = Type::mono(12.0).spaced(0.24);
const SMALL: Type = Type::ui(12.0);
const ROW: Type = Type::ui(13.0);

/// Where everything stands on one sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geo {
    w: f32,
    dock: Rect,
    /// The floor of stations: its top and height.
    floor_top: f32,
    fh: f32,
    wing_l: Option<Rect>,
    wing_r: Option<Rect>,
    main: Rect,
    /// Stations 02, 03, 04 and 05; the outer two only where there's room.
    stations: [Option<Rect>; 4],
    rails: [Rect; 2],
    crown: Rect,
    tall: bool,
    /// On a sheet at least 600 DIPs tall: System's needles show where its
    /// station has room; elsewhere it keeps the bars.
    gauges: bool,
    /// The wings' huge read-outs.
    big: f32,
    /// Modules (a wide sheet), not the narrow slab. The wings and stations
    /// above are then the boxes they're laid out in, at 1/scale.
    modular: bool,
    /// Each wing's and station's box as drawn, and the scale it's drawn at
    /// for its distance: the left wing, the right, then stations 02 to 05.
    scaled: [Option<(Rect, f32)>; 6],
    /// The pylons' middles across, at the dock's ends.
    pylons: [f32; 2],
}

/// Where everything stands: modules on a wide sheet, one slab on a narrow one.
fn geo(b: &SheetBox) -> Geo {
    if b.narrow { slab_geo(b) } else { modular_geo(b) }
}

/// `r` as laid out at 1/`k`, from the same corner.
fn laid(r: Rect, k: f32) -> Rect {
    Rect::new(r.x, r.y, r.w / k, r.h / k)
}

/// The crown's top, by form.
pub(crate) fn crown_y(form: nightsky_theme::Form) -> f32 {
    match form {
        nightsky_theme::Form::Clamp | nightsky_theme::Form::Vee => 0.0,
        nightsky_theme::Form::Elbow => 1.0,
        nightsky_theme::Form::Shutter => 6.0,
    }
}

/// The modules on a wide sheet: at 1240 × 720 the main screen at 250, 50, 740 ×
/// 470, the wings 35 from it, 16 lower and hanging 19 below its foot, the
/// station row 36 under it, standing on the dock line, 16 apart, the middle
/// pair between the pylons at the dock's ends. Narrower, the wings give way
/// first, then the main screen.
fn modular_geo(b: &SheetBox) -> Geo {
    let (w, h) = (b.sheet.w, b.sheet.h);
    let dock = b.dock.unwrap_or_else(|| {
        let dw = (w * 0.5).round();
        Rect::new(((w - dw) / 2.0).round(), h - TUCK, dw, 50.0)
    });
    let main_w = MAIN_W.min(w - 2.0 * (SIDE_X + WING_LEAST + WING_GAP));
    let crown_w = CROWN_W.min(main_w - 80.0);
    // The stations stand on the dock's top edge: as tall as the screen's sheet
    // gives them, or as their content asks, the sheet that much shorter. Where
    // a sheet isn't shorter for them, the room they gave up stands empty over
    // the crown: the main screen never grows into it.
    let nominal = ((h + b.fit.trimmed) * 0.222).round().clamp(120.0, 160.0);
    let sh = b.fit.stations.unwrap_or(nominal);
    let over = (nominal - sh - b.fit.trimmed).max(0.0);
    let sy = dock.y - sh;
    // The main screen down to the station row, or as tall as what it holds, its
    // foot where it was, the crown over it.
    let natural = sy - ROW_GAP - (crown_y(b.form) + over + CROWN_H + CROWN_CLEAR);
    let (main_h, tall) = b.fit.main.unwrap_or((natural, natural >= 330.0));
    let (mx, my) = (((w - main_w) / 2.0).round(), sy - ROW_GAP - main_h);
    let crown = Rect::new(((w - crown_w) / 2.0).round(), my - CROWN_CLEAR - CROWN_H, crown_w, CROWN_H);
    let main = Rect::new(mx, my, main_w, main_h);
    let wing_w = (mx - WING_GAP - SIDE_X).min(WING_MOST);
    // A wing hangs past the main screen's foot, or stands as tall as what it
    // holds, its top where it was.
    let wing = |x: f32, k: usize| Rect::new(x, my + WINGS_DROP, wing_w, b.fit.wings[k].unwrap_or(main.h - WINGS_DROP + WINGS_HANG));
    let (wl, wr) = (wing(mx - WING_GAP - wing_w, 0), wing(main.right() + WING_GAP, 1));
    // The middle pair between the pylons at the dock's ends, as wide as
    // leaves the outer two room.
    let least = ROW_X + SIDE_LEAST + STATION_GAP;
    let pair_w = (dock.w - STATION_GAP).clamp(2.0 * PAIR_LEAST + STATION_GAP, w - 2.0 * least);
    let pair_x = (dock.x + dock.w / 2.0 - pair_w / 2.0).round().clamp(least, w - least - pair_w);
    let half = ((pair_w - STATION_GAP) / 2.0).floor();
    let s03 = Rect::new(pair_x, sy, half, sh);
    let s04 = Rect::new(s03.right() + STATION_GAP, sy, pair_w - half - STATION_GAP, sh);
    let s02 = Rect::new(ROW_X, sy, pair_x - STATION_GAP - ROW_X, sh);
    let s05 = Rect::new(s04.right() + STATION_GAP, sy, w - ROW_X - s04.right() - STATION_GAP, sh);
    let (kw, ks) = (Tier::Wing.depth().scale, Tier::Station.depth().scale);
    let stations = [s02, s03, s04, s05].map(|s| Some(laid(s, ks)));
    let (lw, rw) = (laid(wl, kw), laid(wr, kw));
    Geo {
        w,
        dock,
        floor_top: sy,
        fh: sh / ks,
        wing_l: Some(lw),
        wing_r: Some(rw),
        main,
        stations,
        rails: [Rect::default(); 2],
        crown,
        tall,
        gauges: h + b.fit.trimmed >= GAUGES_FROM,
        big: 52.0_f32.min(((lw.w - 28.0) / 3.3).floor()),
        modular: true,
        scaled: [Some((wl, kw)), Some((wr, kw)), Some((s02, ks)), Some((s03, ks)), Some((s04, ks)), Some((s05, ks))],
        pylons: [pair_x - STATION_GAP / 2.0, s04.right() + STATION_GAP / 2.0],
    }
}

/// The least a station stands, laid out: its header and three rows.
const STATION_LEAST: f32 = 35.0 + 2.0 * LINK_ROW + 18.0 + 7.0;
/// Desktops' tiles at their least: a name and its apps.
const DESK_LEAST: f32 = 36.0;
/// How much of a wing may stand empty before it's fitted to what it holds.
const BLANK_MOST: f32 = 0.15;

/// The sheet fitted to `view` ("no empty areas"): the station row as tall as
/// its tallest station's content (three rows at least, never more than the
/// screen's sheet gives it), the sheet that much shorter, the main screen as it
/// was; then each wing as tall as what it holds, where that would leave more
/// than 15% of it empty. A narrow sheet's slab as it is.
fn fitted(b: &SheetBox, view: &View) -> SheetBox {
    let open = b.fitted(Fit::default());
    if open.narrow {
        return open;
    }
    let g = modular_geo(&open);
    let ks = Tier::Station.depth().scale;
    let nominal = g.scaled[2].map_or(0.0, |(r, _)| r.h);
    let sh = (station_need(&g, view).max(STATION_LEAST) * ks).ceil().min(nominal);
    let rowed = open.fitted(Fit { stations: Some(sh), trimmed: nominal - sh, ..Fit::default() });
    let g = modular_geo(&rowed);
    let rowed = match main_need(&g, view) {
        Some(need) if need < g.main.h - 0.5 => rowed.fitted(Fit { main: Some((need, g.tall)), trimmed: rowed.fit.trimmed + g.main.h - need, ..rowed.fit }),
        _ => rowed,
    };
    let g = modular_geo(&rowed);
    let wings = [0, 1].map(|k| wing_fit(&g, view, k));
    rowed.fitted(Fit { wings, ..rowed.fit })
}

/// For the tests: on the main screen, how far its dial strip stands under
/// its pins, where it has both.
#[cfg(test)]
pub(crate) fn pins_to_strip(b: &SheetBox, view: &View) -> Option<f32> {
    let g = modular_geo(b);
    let s = screen(&g, !view.side.data.needs.is_empty(), view.rows.len(), view.side.data.pins.len().min(PINS));
    Some(s.strip?.y - s.pins?.bottom())
}

/// The results the main screen is fitted to hold: the top hit and two rows
/// of tiles, whatever is found as it opens (what's typed next fits too).
const MAIN_ROWS: usize = 5;

/// How tall the main screen's content asks it to be: the header, the line, the
/// top hit, two rows of results, the pins under them and the dial's strip, each
/// its gap apart, and the foot's margin. None where its strip doesn't fit or
/// the pins stand alone: it stays as it is.
fn main_need(g: &Geo, view: &View) -> Option<f32> {
    let s = screen(g, false, MAIN_ROWS, view.side.data.pins.len().min(PINS));
    let strip = s.strip?;
    let (above, gap) = match s.pins {
        // (Two over the least, as the pins' rule asks.)
        Some(p) => (p.bottom() + 2.0, 6.0),
        // (Its gap under the last row of results is in that row.)
        None => (s.tiles.last().map_or(s.hit.bottom() + 6.0, |t| t.bottom() + 6.0), 2.0),
    };
    let need = (above + gap + strip.h + 10.0 - g.main.y).ceil();
    // (The strip under the pins.)
    (s.pins.is_none() || strip.y > s.pins.map_or(0.0, |p| p.y)).then_some(need)
}

/// How tall (laid out) the tallest station's content asks its station to
/// be, as each lays it out with all the room the screen's sheet gives:
/// what plays and the sound's rows; the desktops' tiles at their least;
/// the call, every notice or copy; the links and their instruments.
fn station_need(g: &Geo, view: &View) -> f32 {
    let d = &view.side.data;
    let mut need = 0.0f32;
    let mut reach = |s: Rect, bottom: f32| need = need.max(bottom - s.y + 7.0);
    if let (Some(s), Some(p)) = (g.stations[0], sound_plan(g, d)) {
        let gauge = p.gauge.map(|c| c.centre.1 + c.r + 2.0);
        for bottom in [p.play, p.resume, p.output, p.volume].into_iter().flatten().map(|r| r.bottom() + if p.play == Some(r) { 12.0 } else { 0.0 }).chain(gauge) {
            reach(s, bottom);
        }
        if d.no_sound() {
            reach(s, empty_row(s).bottom());
        }
    }
    if let Some(s) = g.stations[1] {
        let rows = (d.desktops.len().clamp(1, 3) + 1).div_ceil(2) as f32;
        reach(s, station_body(s).y + rows * DESK_LEAST + (rows - 1.0) * 5.0);
    }
    if let Some(s) = g.stations[2] {
        let top = call_box(g, d).map_or(station_body(s).y, |c| c.bottom() + 5.0);
        let rows = if d.notices.is_empty() { d.inbox_clips().len() } else { d.notices.len() };
        if rows > 0 {
            reach(s, top + rows as f32 * LINK_ROW - 4.0);
        } else {
            reach(s, top);
        }
    }
    // Links' instruments come where there's room for them: they ask none.
    if let (Some(s), Some(p)) = (g.stations[3], links_plan(&Geo { gauges: false, ..*g }, view)) {
        let mut bottoms: Vec<f32> = [p.power, p.power_bar, p.wifi, p.dial, p.radar_spot].into_iter().flatten().chain(p.bt.iter().copied()).map(|r| r.bottom()).collect();
        if let Some(ins) = &p.ins {
            bottoms.extend(ins.labels.iter().map(|(r, _)| r.bottom()));
            bottoms.extend(ins.bat.map(|c| c.centre.1 + c.r));
        }
        for bottom in bottoms {
            reach(s, bottom);
        }
    }
    need.ceil()
}

/// Wing `k`'s height as drawn (0 Focus, 1 Today), fitted to what it holds,
/// where at its full height more than 15% of it would stand empty.
fn wing_fit(g: &Geo, view: &View, k: usize) -> Option<f32> {
    let (drawn, kw) = g.scaled[k]?;
    let w = laid(drawn, kw);
    let d = &view.side.data;
    let empty = if k == 0 {
        focus_plan(w, g, d).slack
    } else {
        let p = today_plan(w, g, d);
        let i = wing_inside(w);
        let bottom = match p.rest {
            // The rest of the day stretches down all the room there is.
            Some(r) if agenda_plan(r, view).is_some() => i.bottom(),
            // Else the day line under NEXT.
            Some(r) => r.y + 44.0,
            None => [p.weather, p.head, p.link, p.downloads].into_iter().flatten().chain(p.files.iter().copied()).map(|r| r.bottom()).fold(i.y + 18.0, f32::max),
        };
        i.bottom() - bottom
    };
    // (A DIP over, so nothing it holds is lost to rounding.)
    (empty > BLANK_MOST * w.h).then(|| ((w.h - empty) * kw).ceil() + 1.0)
}

/// Where `r`, laid out in a wing or a station, is drawn on the sheet (size
/// by distance); anywhere else, where it is.
fn drawn_of(g: &Geo, r: Rect) -> Rect {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    for (d, k) in g.scaled.iter().flatten() {
        let l = laid(*d, *k);
        if cx >= l.x && cx <= l.right() && cy >= l.y && cy <= l.bottom() {
            return Rect::new(d.x + (r.x - d.x) * k, d.y + (r.y - d.y) * k, r.w * k, r.h * k);
        }
    }
    r
}

/// The module whose face `r` (where it's laid out) lies on.
fn holder(g: &Geo, r: Rect) -> ModId {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let on = |l: Rect| cx >= l.x && cx <= l.right() && cy >= l.y && cy <= l.bottom();
    let ids = [WING_MODS[0], WING_MODS[1], STATION_MODS[0], STATION_MODS[1], STATION_MODS[2], STATION_MODS[3]];
    for (i, s) in g.scaled.iter().enumerate() {
        if let Some((d, k)) = s {
            if on(laid(*d, *k)) {
                return ids[i];
            }
        }
    }
    if on(g.crown) { CROWN_MOD } else { MAIN_MOD }
}

/// The slab, on a narrow sheet: only the centre, the main screen over stations
/// 03 and 04 between the rails.
fn slab_geo(b: &SheetBox) -> Geo {
    let (w, h) = (b.sheet.w, b.sheet.h);
    let i = b.inside;
    // A screen with no Project Night Sky dock: a dock's worth of the foot, centred.
    let dock = b.dock.unwrap_or_else(|| {
        let dw = (w * 0.5).round();
        Rect::new(((w - dw) / 2.0).round(), h - TUCK, dw, 50.0)
    });
    let fh = (h * 0.34).round().clamp(132.0, 214.0);
    let floor_top = dock.y - 2.0 - fh;
    let y0 = CROWN_H + if form::docked(b.form) { 14.0 } else { 18.0 };
    let uh = floor_top - 14.0 - y0;
    let wing_w = (w * 0.2).round().clamp(200.0, 268.0);
    let (wing_l, wing_r, main) = if b.narrow {
        (None, None, Rect::new(i.x + 6.0, y0, i.w - 12.0, uh))
    } else {
        let wl = Rect::new(i.x + 6.0, y0, wing_w, uh);
        let wr = Rect::new(i.right() - 6.0 - wing_w, y0, wing_w, uh);
        let mx = wl.right() + 12.0;
        (Some(wl), Some(wr), Rect::new(mx, y0, wr.x - 12.0 - mx, uh))
    };
    // 03 and 04 stand on the dock at its width, unless that would starve the sides.
    let room = i.w - 8.0;
    let most = if b.narrow { room } else { room - 2.0 * (SIDE_LEAST + GAP) };
    let pair_w = dock.w.max(2.0 * PAIR_LEAST + 10.0).min(most);
    let pair_x = (dock.x + dock.w / 2.0 - pair_w / 2.0).round().clamp(i.x + 4.0, i.right() - 4.0 - pair_w);
    let half = ((pair_w - 10.0) / 2.0).round();
    let s03 = Rect::new(pair_x, floor_top, half, fh);
    let s04 = Rect::new(pair_x + half + 10.0, floor_top, pair_w - half - 10.0, fh);
    // The outer two stand a little back, and their tilt brings their outer
    // edges forward and taller: they're kept clear of the foot for it.
    let left = Rect::new(i.x + 4.0, floor_top + 8.0, pair_x - GAP - (i.x + 4.0), fh - 13.0);
    let right_x = s04.right() + GAP;
    let right = Rect::new(right_x, floor_top + 8.0, i.right() - 4.0 - right_x, fh - 13.0);
    let side = |r: Rect| (!b.narrow && r.w >= SIDE_LEAST).then_some(r);
    let rail = |x: f32| Rect::new(x, y0 + uh, RAIL_W, dock.y - (y0 + uh));
    let crown_w = (main.w + 40.0).min(w - 80.0);
    let crown_y = crown_y(b.form);
    Geo {
        w,
        dock,
        floor_top,
        fh,
        wing_l,
        wing_r,
        main,
        stations: [side(left), Some(s03), Some(s04), side(right)],
        rails: [rail(pair_x - 3.0 - RAIL_W), rail(s04.right() + 3.0)],
        crown: Rect::new(((w - crown_w) / 2.0).round(), crown_y, crown_w, CROWN_H),
        tall: uh >= 330.0,
        gauges: false,
        big: (uh * 0.3).round().clamp(48.0, 92.0).min(((wing_w - 32.0) / 3.3).floor()),
        modular: false,
        scaled: [None; 6],
        pylons: [0.0; 2],
    }
}

/// Inside the main screen: the warning band, the search line, the top hit,
/// and the tiles under it.
#[derive(Clone, Debug, PartialEq)]
struct Screen {
    band: Option<Rect>,
    /// The header strip at the main screen's top, while no call takes it over.
    header: Option<Rect>,
    line: Rect,
    hit: Rect,
    tiles: Vec<Rect>,
    /// The dial's keys, at the foot of a tall screen with room for them.
    strip: Option<Rect>,
    /// Else, with results, the strip in one line where the count stood (the
    /// dial is always told).
    compact: Option<Rect>,
    /// The dock's pins in a row across a tall screen's foot (over the
    /// legend where both fit), as many as `pins` says.
    pins: Option<Rect>,
    query: f32,
    /// On a tall screen: everything in it is bigger.
    tall: bool,
}

/// The pinned row's height: its rule and gap, a 40 DIP tile, and its key.
const PINS_H: f32 = 69.0;
/// The most pins the row holds (the first 8).
pub(crate) const PINS: usize = 8;

/// Pin `k` of `n`'s cell in the row `r`, under the rule: each an eighth of
/// the row, the `n` of them standing centred in it (a few pins aren't bunched
/// at the left with the rest of the row empty), in their order.
fn pin_cell(r: Rect, k: usize, n: usize) -> Rect {
    let w = (r.w / PINS as f32).floor();
    let from = r.x + ((r.w - n.clamp(1, PINS) as f32 * w) / 2.0).floor();
    Rect::new(from + k as f32 * w, r.y + 10.0, w, r.h - 10.0)
}

/// Where pin `k` of `n` lights, and the pointer finds it: its tile and its key.
pub(crate) fn pin_spot(r: Rect, k: usize, n: usize) -> Rect {
    let c = pin_cell(r, k, n);
    let w = 56.0_f32.min(c.w - 4.0);
    Rect::new(c.x + ((c.w - w) / 2.0).round(), c.y - 3.0, w, c.h + 3.0)
}

fn screen(g: &Geo, needs: bool, rows: usize, pins: usize) -> Screen {
    let m = g.main;
    let (band_h, line_h, hit_h, tile_h, query) = if g.tall { (30.0, 66.0, 78.0, 46.0, 44.0) } else { (28.0, 44.0, 52.0, 38.0, 31.0) };
    let mut y = m.y + 6.0;
    // The wide main screen always has its header strip, and a call's band takes
    // it over, so the line and the top hit never move. The narrow one adds the
    // band as a row.
    let strip = g.modular.then(|| {
        let r = Rect::new(m.x + 6.0, y, m.w - 12.0, band_h);
        y += band_h;
        r
    });
    let band = match strip {
        Some(r) => needs.then_some(r),
        None => needs.then(|| {
            let r = Rect::new(m.x + 6.0, y, m.w - 12.0, band_h);
            y += band_h;
            r
        }),
    };
    let header = strip.filter(|_| !needs);
    let line = Rect::new(m.x + 8.0, y, m.w - 16.0, line_h);
    y = line.bottom();
    let hit = Rect::new(m.x + 14.0, y, m.w - 28.0, hit_h);
    y = hit.bottom() + 6.0;
    // Rows of tiles that fit above `bottom`, two to a row.
    let fit = |bottom: f32| ((((bottom - 8.0) - y) + 6.0) / (tile_h + 6.0)).floor().clamp(0.0, 4.0) as usize;
    let foot = m.bottom() - 10.0;
    let legend_at = Rect::new(m.x + 14.0, foot - STRIP_H, m.w - 28.0, STRIP_H);
    // A tall screen's foot holds the dock's pins, as the mockup's does, with
    // the dial's keys under them. What's found comes first: the pins show
    // only while two rows of results (the mockup's four tiles, or all there
    // are) still fit above them, and the keys only while they fit too.
    let want = rows.saturating_sub(1).div_ceil(2).min(2);
    let over_legend = Rect::new(m.x + 14.0, legend_at.y - 6.0 - PINS_H, m.w - 28.0, PINS_H);
    let alone = Rect::new(m.x + 14.0, foot - PINS_H, m.w - 28.0, PINS_H);
    let (pins, legend_kept) = match (g.tall && pins > 0, fit(over_legend.y) >= want, fit(alone.y) >= want) {
        (true, true, _) => (Some(over_legend), Some(legend_at)),
        (true, false, true) => (Some(alone), None),
        _ => (None, None),
    };
    let fits = fit(pins.map_or(m.bottom(), |p| p.y));
    let wanted = rows.saturating_sub(1).min(fits * 2);
    let tw = ((m.w - 28.0 - 6.0) / 2.0).floor();
    let tiles: Vec<Rect> = (0..wanted).map(|k| Rect::new(m.x + 14.0 + (k % 2) as f32 * (tw + 6.0), y + (k / 2) as f32 * (tile_h + 6.0), tw, tile_h)).collect();
    let used = tiles.last().map_or(y, |t| t.bottom() + 6.0);
    // The taller screen: the pins right under what's found, the dial's keys at
    // the foot.
    let pins = pins.map(|p| if g.modular && p.y > used { Rect { y: used, ..p } } else { p });
    // The dial strip: under the pins on a tall screen; else at the foot
    // wherever it fits under what's found.
    let strip = match pins {
        Some(_) => legend_kept,
        // (Into the foot's margin, where that's what it takes.)
        None => Some(Rect { y: legend_at.y.max(used + 2.0), ..legend_at }).filter(|r| r.bottom() <= m.bottom() - 4.0),
    };
    let compact = (strip.is_none() && rows > 0).then(|| {
        let w = (line.w * 0.46).min(300.0).floor();
        Rect::new(line.right() - 10.0 - w, line.y, w, line.h)
    });
    Screen { band, header, line, hit, tiles, strip, compact, pins, query, tall: g.tall }
}


/// "Monday, 30 November" as "MON 30 NOV".
fn short_date(date: &str) -> String {
    let (day, rest) = date.split_once(", ").unwrap_or(("", date));
    let mut words = rest.split_whitespace();
    let (n, month) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let three = |s: &str| s.chars().take(3).collect::<String>().to_uppercase();
    [three(day), n.to_string(), three(month)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// "18:42" or "1:02:03" in seconds.
fn seconds_of(value: &str) -> Option<u32> {
    value.split(':').try_fold(0u32, |acc, part| part.trim().parse::<u32>().ok().map(|n| acc * 60 + n))
}

/// What a focus timer was set for, from what's left and how far through it is.
pub(crate) fn set_for(value: &str, progress: Option<f32>) -> Option<String> {
    let left = seconds_of(value)? as f32;
    let p = progress.filter(|p| (0.0..0.99).contains(p))?;
    let total = ((left / (1.0 - p)) / 60.0).round() as u32;
    Some(format!("{}:00", total))
}

/// The crown's window: the date, still; and while something real is happening
/// (a call, a copy on its way), that, running round after it. The weather's
/// glyph and "ALL CLEAR" have places of their own.
fn crawl_text(view: &View) -> (String, bool) {
    let d = &view.side.data;
    let mut news = Vec::new();
    if let Some(n) = d.needs.first() {
        news.push(format!("{} NEEDS YOU: {}", d.needs.len(), n.title.to_uppercase()));
    }
    news.extend(d.running.iter().filter_map(|r| Some(format!("{} {:.0}%", r.title.to_uppercase(), r.progress? * 100.0))));
    let date = short_date(&view.date);
    if news.is_empty() { (date, false) } else { (format!("{date} · {} · ", news.join(" · ")), true) }
}

/// The kinds' glyphs, for a row with no icon of its own.
fn glyph(kind: Kind) -> &'static str {
    match kind {
        Kind::App => "apps",
        Kind::Game => "game",
        Kind::Action => "run",
        Kind::Desktop => "desktops",
        Kind::Window => "window",
        Kind::File => "open_file",
        Kind::Folder => "folder",
        Kind::Setting => "settings",
        Kind::Answer => "copy",
        Kind::Web => "search",
    }
}

/// The focus timer only (a tea isn't the focus), and the first other timer,
/// shown at the focus wing's foot.
fn focus_timers(d: &StartData) -> (Option<usize>, Option<usize>) {
    let focus = d.timers.iter().position(|t| t.id == "clock:focus");
    let other = (0..d.timers.len()).find(|&i| Some(i) != focus);
    (focus, other)
}

/// The focus timer, and the other timer shown beside it (the tea), as
/// Tribunal has them.
pub(crate) fn timers(d: &StartData) -> (Option<usize>, Option<usize>) {
    let focus = d.timers.iter().position(|t| t.id == "clock:focus").or(if d.timers.is_empty() { None } else { Some(0) });
    let other = (0..d.timers.len()).find(|&i| Some(i) != focus);
    (focus, other)
}

/// The rects every side item lights in, each where its module draws it, in the
/// order the eye reads them, which the dial steps through (`Reach::order`):
/// NOW's call buttons, then the focus wing, Sound and Desktops; AROUND's Today,
/// Inbox and Links. A side item not drawn gets none, so the dial passes it
/// over.
fn side_spots(g: &Geo, view: &View) -> Vec<(Spot, Rect)> {
    let d = &view.side.data;
    let call = call_box(g, d);
    let focus = g.wing_l.map(|w| focus_plan(w, g, d));
    let sound = sound_plan(g, d).unwrap_or_default();
    let desks = desk_rects(g, d);
    let (f, other) = focus_timers(d);
    let place = |rank: u8, group: Group, at: usize, r: Option<Rect>| r.map(|r| (rank, Spot { group, at }, r));
    let mut now = Vec::new();
    let mut media = 0;
    for (k, (_, act)) in d.now_actions().into_iter().enumerate() {
        let spot = |rank: u8, r: Option<Rect>| place(rank, Group::Now, k, r);
        now.extend(match &act {
            SideAct::Activity(id, j) => {
                if let Some(i) = d.needs.iter().position(|a| a.id == *id) {
                    spot(0, call.filter(|_| i == 0).map(|c| call_button(c, *j)))
                } else if let Some(i) = d.timers.iter().position(|a| a.id == *id) {
                    let r = if Some(i) == f {
                        focus.as_ref().and_then(|p| p.chips.get(*j).copied())
                    } else if Some(i) == other {
                        focus.as_ref().and_then(|p| p.cells.map(|c| c.0))
                    } else {
                        None
                    };
                    spot(1, r)
                } else if d.running.first().is_some_and(|r| r.id == *id) {
                    spot(1, focus.as_ref().and_then(|p| p.cells.map(|c| c.1)))
                } else {
                    None
                }
            }
            SideAct::Media(_) => {
                media += 1;
                spot(2, sound.play.map(|p| play_chip(p, media - 1)))
            }
            SideAct::Resume => spot(2, sound.resume.map(row_lit)),
            SideAct::Output(_) => spot(2, sound.output.map(row_lit)),
            SideAct::Volume(_) => spot(2, sound.volume.map(row_lit)),
            SideAct::SoundSettings => spot(2, g.stations[0].map(|s| row_lit(empty_row(s)))),
            SideAct::Desktop(id) => spot(3, d.desktops.iter().position(|x| x.id == *id).and_then(|i| desks.get(i).copied())),
            SideAct::NewDesktop => spot(3, desks.get(d.desktops.len().max(1)).copied()),
            SideAct::StartFocus(_) => spot(1, focus.as_ref().map(|p| p.line)),
            SideAct::StartTimer(m) => spot(1, focus.as_ref().and_then(|p| QUICK_TIMERS.iter().position(|q| q == m).and_then(|q| p.quick.get(q).copied()))),
            SideAct::Stopwatch => spot(1, focus.as_ref().and_then(|p| p.quick.get(3).copied())),
            _ => None,
        });
    }
    let today = g.wing_r.map(|w| today_plan(w, g, d));
    let links = links_plan(g, view).unwrap_or_default();
    let notices = g.stations[2].map(|s| notice_rows(s, g, d)).unwrap_or_default();
    let clips = g.stations[2].map(|s| clip_rows(s, d)).unwrap_or_default();
    let files: Vec<String> = d.today_files().into_iter().map(|f| f.path.clone()).collect();
    let mut around = Vec::new();
    for (k, (_, act)) in d.around_actions().into_iter().enumerate() {
        let spot = |rank: u8, r: Option<Rect>| place(rank, Group::Around, k, r);
        around.extend(match &act {
            // The NEXT block shows whichever is lit.
            SideAct::Join(_) => spot(0, today.as_ref().and_then(|t| t.next_lit)),
            SideAct::File(path) => spot(0, today.as_ref().and_then(|t| files.iter().position(|f| f == path).and_then(|i| t.files.get(i).copied()))),
            SideAct::LinkCalendar => spot(0, today.as_ref().and_then(|t| t.link)),
            SideAct::OpenDownloads => spot(0, today.as_ref().and_then(|t| t.downloads)),
            SideAct::Devices => spot(2, g.stations[3].map(|s| row_lit(empty_row(s)))),
            SideAct::Note(id) => spot(1, d.notices.iter().position(|n| n.id == *id).and_then(|i| notices.get(i).copied()).map(row_lit)),
            SideAct::Clip(id) => spot(1, d.inbox_clips().iter().position(|c| c.id == *id).and_then(|i| clips.get(i).copied()).map(row_lit)),
            SideAct::Power => spot(2, links.power.map(row_lit)),
            SideAct::Wifi => spot(2, links.wifi.map(row_lit)),
            SideAct::Pair(name, _) => spot(2, d.bluetooth.iter().position(|b| b.name == *name).and_then(|i| links.bt.get(i).copied().map(row_lit).or(if i == 0 { links.radar_spot } else { None }))),
            SideAct::Dial => spot(2, links.dial.map(row_lit)),
            _ => None,
        });
    }
    // Where the eye goes: module by module, then down, then across.
    let order = |a: &(u8, Spot, Rect), b: &(u8, Spot, Rect)| a.0.cmp(&b.0).then(a.2.y.total_cmp(&b.2.y)).then(a.2.x.total_cmp(&b.2.x));
    now.sort_by(order);
    around.sort_by(order);
    now.into_iter().chain(around).map(|(_, spot, r)| (spot, r)).collect()
}

/// Station 03's tiles as drawn: the desktops (up to three), then New; with
/// none heard of, this one and New.
fn desk_rects(g: &Geo, d: &StartData) -> Vec<Rect> {
    g.stations[1].map(|s| desk_tiles(s, d.desktops.len().clamp(1, 3) + 1)).unwrap_or_default()
}

/// The focus wing's places, in its layout `w`.
struct FocusPlan {
    /// Where its label stands, the digits under it.
    top: f32,
    /// At rest the focus start (a press starts it, a turn sets it while
    /// held); running, the focus timer's buttons along it (`chips`).
    line: Rect,
    chips: Vec<Rect>,
    /// At rest the quick timers, then the stopwatch.
    quick: Vec<Rect>,
    /// Running: its one progress bar.
    bar: Option<Rect>,
    /// Today's focus: its total, and its hours where there's room.
    today: Option<Rect>,
    /// The other timer and what runs, at the foot, while there are any.
    cells: Option<(Rect, Rect)>,
    /// The room it leaves empty: with no bars of today's focus to grow into it,
    /// what there is stands in its middle, half of it over and half under; a
    /// wing fits its height to it where it's too much.
    slack: f32,
}

fn focus_plan(w: Rect, g: &Geo, d: &StartData) -> FocusPlan {
    let i = wing_inside(w);
    let (f, other) = focus_timers(d);
    let cells = (other.is_some() || !d.running.is_empty()).then(|| wing_cells(w, g));
    let floor = cells.map_or(i.bottom(), |(a, _)| a.y - 16.0);
    // Running with no focus yet today (its bars go), its buttons and bar
    // grow, and what there is stands in the middle of its room, not over a
    // dead band.
    let roomy = f.is_some() && d.focus_today.iter().all(|m| *m == 0);
    let (line_h, bar_h) = if roomy { (40.0, 16.0) } else { (22.0, 9.0) };
    let used = 18.0 + (g.big * 1.34).ceil() + 4.0 + line_h + 6.0 + bar_h + 14.0 + 18.0;
    let top = if roomy { i.y + ((floor - i.y - used) / 2.0).max(0.0).floor() } else { i.y };
    let line = Rect::new(i.x, top + 18.0 + (g.big * 1.34).ceil() + 4.0, i.w, line_h);
    let mut y = line.bottom() + 8.0;
    let (mut chips, mut quick, mut bar) = (Vec::new(), Vec::new(), None);
    match f {
        Some(k) => {
            let n = d.timers[k].actions.len().max(1);
            let cw = ((line.w - 6.0 * (n as f32 - 1.0)) / n as f32).floor();
            chips = (0..n).map(|j| Rect::new(line.x + j as f32 * (cw + 6.0), line.y, cw, line.h)).collect();
            let b = Rect::new(i.x, line.bottom() + 6.0, i.w, bar_h);
            y = b.bottom() + 14.0;
            bar = Some(b);
        }
        None => {
            let n = d.now_actions().iter().filter(|(_, a)| matches!(a, SideAct::StartTimer(_) | SideAct::Stopwatch)).count();
            if n > 0 {
                // Two by two, as tall as the room allows, where they leave
                // today's line room (and its bars, when there are any);
                // else one row.
                let room = floor - y - 30.0;
                let none_today = d.focus_today.iter().all(|m| *m == 0);
                if none_today && n > 2 && room >= n as f32 * 40.0 + 6.0 * (n as f32 - 1.0) {
                    // No bars to leave room for: one under another, named.
                    let th = ((room - 6.0 * (n as f32 - 1.0)) / n as f32).floor().min(56.0);
                    quick = (0..n).map(|k| Rect::new(i.x, y + k as f32 * (th + 6.0), i.w, th)).collect();
                } else if room >= 2.0 * 26.0 + 6.0 {
                    let most = if none_today { 72.0 } else { 44.0 };
                    let th = ((room - 6.0) / 2.0).floor().min(most);
                    let tw = ((i.w - 6.0) / 2.0).floor();
                    quick = (0..n).map(|k| Rect::new(i.x + (k % 2) as f32 * (tw + 6.0), y + (k / 2) as f32 * (th + 6.0), tw, th)).collect();
                } else {
                    let tw = ((i.w - 6.0 * (n as f32 - 1.0)) / n as f32).floor();
                    quick = (0..n).map(|k| Rect::new(i.x + k as f32 * (tw + 6.0), y, tw, 24.0)).collect();
                }
                y = quick.iter().map(|r| r.bottom()).fold(y, f32::max) + 12.0;
            }
        }
    }
    // Today's focus: its bars grow down the room left; with none, its one line,
    // and what there is stands in the middle of the room.
    let bars = d.focus_today.iter().any(|m| *m > 0);
    let today = (floor - y >= 18.0).then(|| Rect::new(i.x, y, i.w, if bars { floor - y } else { 18.0 }));
    // (A roomy timer already stands in the middle: its slack is the room
    // round it.)
    let slack = if bars {
        0.0
    } else if roomy {
        (floor - i.y - used).max(0.0)
    } else {
        (floor - today.map_or(y - 8.0, |t| t.bottom())).max(0.0)
    };
    let down = if roomy { 0.0 } else { (slack / 2.0).floor() };
    let by = |r: Rect| Rect { y: r.y + down, ..r };
    FocusPlan {
        top: top + down,
        line: by(line),
        chips: chips.into_iter().map(by).collect(),
        quick: quick.into_iter().map(by).collect(),
        bar: bar.map(by),
        today: today.map(by),
        cells,
        slack,
    }
}

/// The Today wing's places, in its layout `w`: the weather; with today's
/// events, NEXT and the rest of the day; else the newest files and a calendar
/// to link.
struct TodayPlan {
    weather: Option<Rect>,
    next: Option<Rect>,
    next_lit: Option<Rect>,
    rest: Option<Rect>,
    head: Option<Rect>,
    files: Vec<Rect>,
    link: Option<Rect>,
    downloads: Option<Rect>,
}

const FILE_H: f32 = 38.0;

fn today_plan(w: Rect, g: &Geo, d: &StartData) -> TodayPlan {
    let _ = g;
    let i = wing_inside(w);
    let mut y = i.y + 22.0;
    let weather = d.weather.as_ref().map(|_| {
        let r = Rect::new(i.x, y, i.w, 44.0);
        y = r.bottom() + 8.0;
        r
    });
    let mut plan = TodayPlan { weather, next: None, next_lit: None, rest: None, head: None, files: Vec::new(), link: None, downloads: None };
    if !d.events.is_empty() {
        let next = Rect::new(i.x, y, i.w, 82.0);
        plan.next = Some(next);
        plan.next_lit = Some(Rect::new(next.x - 8.0, next.y, next.w + 16.0, next.h + 4.0));
        plan.rest = Some(Rect::new(i.x, next.bottom() + 10.0, i.w, (i.bottom() - next.bottom() - 10.0).max(0.0)));
        return plan;
    }
    let files = d.today_files().len();
    if files > 0 {
        plan.head = Some(Rect::new(i.x, y, i.w, 18.0));
        y += 22.0;
    }
    let link_h = if d.calendar_hint { 30.0 } else { 0.0 };
    let n = (((i.bottom() - link_h - y) + 4.0) / (FILE_H + 4.0)).floor().max(0.0) as usize;
    plan.files = (0..files.min(n)).map(|k| Rect::new(i.x, y + k as f32 * (FILE_H + 4.0), i.w, FILE_H)).collect();
    y = plan.files.last().map_or(y, |r| r.bottom() + 6.0);
    if d.calendar_hint && y + 26.0 <= i.bottom() + 0.5 {
        plan.link = Some(Rect::new(i.x, y, i.w, 26.0));
        y += 32.0;
    }
    // With no files either: the Downloads folder, so Today is never blank.
    if d.wants_downloads() && y + 26.0 <= i.bottom() + 0.5 {
        plan.downloads = Some(Rect::new(i.x, y, i.w, 26.0));
    }
    plan
}

/// A station's one row where it has nothing of its own (Sound with no
/// device, Links with nothing linked): a way to Windows' settings.
fn empty_row(s: Rect) -> Rect {
    let b = station_body(s);
    Rect::new(b.x, b.y, b.w, 18.0)
}

/// Where a side item in `group` lights, if it's lit.
fn lit_rect(geo: &Geo, view: &View, group: Group) -> Option<Rect> {
    let lit = view.lit_side().filter(|s| s.group == group)?;
    side_spots(geo, view).into_iter().find(|(p, _)| *p == lit).map(|(_, r)| r)
}

// --- Where things sit inside the screens and stations ---------------------

/// The wing's inside, past its edge: 14 DIPs in.
fn wing_inside(w: Rect) -> Rect {
    Rect::new(w.x + 14.0, w.y + 12.0, w.w - 28.0, w.h - 24.0)
}

/// The left wing's two cells at its foot: the other timer, and a copy.
fn wing_cells(w: Rect, g: &Geo) -> (Rect, Rect) {
    let i = wing_inside(w);
    let h = if g.tall { 60.0 } else { 54.0 };
    let half = ((i.w - 12.0) / 2.0).floor();
    (Rect::new(i.x, i.bottom() - h, half, h), Rect::new(i.x + half + 12.0, i.bottom() - h, i.w - half - 12.0, h))
}

/// Where a row in a station lights, and the cursor goes: a little round its words.
fn row_lit(r: Rect) -> Rect {
    Rect::new(r.x - 4.0, r.y - 2.0, r.w + 8.0, r.h + 4.0)
}

/// Play and Next, over the right of what plays while one of them is lit.
fn play_chip(play: Rect, j: usize) -> Rect {
    let w = 52.0;
    Rect::new(play.right() - (2.0 - j as f32) * (w + 4.0) + 4.0, play.y + 20.0, w, 20.0)
}

/// A station's inside, under its header.
fn station_body(s: Rect) -> Rect {
    Rect::new(s.x + 10.0, s.y + 28.0 + 7.0, s.w - 20.0, s.h - 28.0 - 14.0)
}

/// The desktops' tiles in station 03: two across, two down, the last for New.
fn desk_tiles(s: Rect, count: usize) -> Vec<Rect> {
    let b = station_body(s);
    let (tw, th) = (((b.w - 5.0) / 2.0).floor(), ((b.h - 5.0) / 2.0).floor().min(48.0));
    (0..count.min(4)).map(|k| Rect::new(b.x + (k % 2) as f32 * (tw + 5.0), b.y + (k / 2) as f32 * (th + 5.0), tw, th)).collect()
}

/// The call box in station 04, while something needs you.
fn call_box(g: &Geo, d: &StartData) -> Option<Rect> {
    let s = g.stations[2]?;
    d.needs.first()?;
    let b = station_body(s);
    Some(Rect::new(b.x, b.y, b.w, 52.0))
}

/// The call box's buttons, Answer then Decline.
fn call_button(c: Rect, j: usize) -> Rect {
    let w = 70.0;
    Rect::new(c.x + 8.0 + j as f32 * (w + 6.0), c.bottom() - 25.0, w, 20.0)
}

/// A notice as a card, its app over its words: its least pitch and its most.
const NOTICE_CARD: f32 = 40.0;
const NOTICE_CARD_MOST: f32 = 54.0;

/// Station 04's notices, under the call box.
fn notice_rows(s: Rect, g: &Geo, d: &StartData) -> Vec<Rect> {
    let b = station_body(s);
    let top = call_box(g, d).map_or(b.y, |c| c.bottom() + 5.0);
    let room = (b.bottom() - top) + 4.0;
    let n = d.notices.len().min((room / 22.0).floor().max(0.0) as usize);
    // One alone, with room for a card: the card fills the room.
    if n == 1 && room >= NOTICE_CARD {
        return vec![Rect::new(b.x, top, b.w, room - 4.0)];
    }
    // Where they leave room, each is a card, its app over its words, the cards
    // sharing the room.
    let (pitch, h) = if n > 0 && room >= n as f32 * NOTICE_CARD {
        let p = (room / n as f32).floor().min(NOTICE_CARD_MOST);
        (p, p - 6.0)
    } else {
        (22.0, 18.0)
    };
    (0..n).map(|k| Rect::new(b.x, top + k as f32 * pitch, b.w, h)).collect()
}

/// A notice alone in the Inbox, whole: its app and time, its whole title, and
/// its text on up to two lines, spread down its room where there's more than it
/// takes. (Windows lends a notice's buttons to no reader: it has none here.)
fn notice_whole(g: &Gfx, r: Rect, note: &super::super::data::Notice, lit: bool) {
    let tk = &g.theme;
    let title = if note.title.is_empty() { note.text.as_str() } else { note.title.as_str() };
    let body = if note.title.is_empty() { "" } else { note.body.as_str() };
    let titles = lines_in(g, title, ROW, r.w, 2);
    // As many lines of its text as the room takes, two at most.
    let fixed = 16.0 + 3.0 + titles.len() as f32 * 19.0;
    let room = ((r.h - fixed - 3.0) / 16.0).floor().clamp(0.0, 2.0) as usize;
    let bodies = if body.is_empty() { Vec::new() } else { lines_in(g, body, SMALL, r.w, room) };
    let tall = fixed + if bodies.is_empty() { 0.0 } else { 3.0 + bodies.len() as f32 * 16.0 };
    // The room left over shared out between its parts, a half share over
    // it (under the header's own margin) and under it.
    let gap = ((r.h - tall) / 3.0).clamp(0.0, 14.0).floor();
    let mut y = r.y + (gap / 2.0).floor();
    let at_w = if note.at.is_empty() { 0.0 } else { width(g, &note.at, SMALL) + 2.0 };
    let dim = if lit { tk.hot_line } else { tk.dim };
    words(g, &fit(g, &note.app, SMALL, r.w - at_w - 8.0), SMALL, Rect::new(r.x, y, r.w - at_w - 8.0, 16.0), dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    if at_w > 0.0 {
        words(g, &note.at, SMALL, Rect::new(r.right() - at_w, y, at_w, 16.0), dim, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
    y += 19.0 + gap;
    for line in &titles {
        words(g, line, ROW, Rect::new(r.x, y, r.w, 19.0), if lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        y += 19.0;
    }
    y += 3.0 + gap;
    for line in &bodies {
        words(g, line, SMALL, Rect::new(r.x, y, r.w, 16.0), if lit { tk.hot_line } else { tk.soft }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        y += 16.0;
    }
}

/// `said` on up to `most` lines `w` wide, broken between words, the last
/// cut short where it runs over.
fn lines_in(g: &Gfx, said: &str, face: Type, w: f32, most: usize) -> Vec<String> {
    let words_of: Vec<&str> = said.split_whitespace().collect();
    let (mut out, mut line, mut i) = (Vec::new(), String::new(), 0);
    while i < words_of.len() && most > 0 {
        if out.len() + 1 == most {
            let rest = words_of[i..].join(" ");
            out.push(fit(g, &if line.is_empty() { rest } else { format!("{line} {rest}") }, face, w));
            return out;
        }
        let next = if line.is_empty() { words_of[i].to_string() } else { format!("{line} {}", words_of[i]) };
        if line.is_empty() || width(g, &next, face) <= w {
            line = next;
            i += 1;
        } else {
            out.push(std::mem::take(&mut line));
        }
    }
    if !line.is_empty() {
        out.push(fit(g, &line, face, w));
    }
    out
}

/// Station 04's clipboard texts, while the Inbox is otherwise empty.
fn clip_rows(s: Rect, d: &StartData) -> Vec<Rect> {
    let b = station_body(s);
    let n = ((b.h + 4.0) / 22.0).floor().max(0.0) as usize;
    (0..d.inbox_clips().len().min(n)).map(|k| Rect::new(b.x, b.y + k as f32 * 22.0, b.w, 18.0)).collect()
}

/// The lamp on a station's header.
fn lamp_rect(g: &Geo, n: usize) -> Option<Rect> {
    let s = g.stations[n]?;
    Some(Rect::new((s.right() - 18.0).round(), (s.y + 9.0).round(), 10.0, 10.0))
}

/// The crown's well: the lamp (where the tag stood), the window, the weather's
/// glyph and the one clock in a row.
fn crown_parts(g: &Geo, form: nightsky_theme::Form) -> (Rect, Rect, Rect) {
    let c = g.crown;
    let well = form::well_rect(form, rect(c.x, c.y, c.w, c.h));
    let (x, y, w, h) = (well.left + 10.0, well.top, well.right - well.left - 20.0, well.bottom - well.top);
    let tag = Rect::new(x, y + (h - 20.0) / 2.0, LAMP_W, 20.0);
    // The clock's flap cells, then the bezel at the crown's right end.
    let time = Rect::new(x + w - 94.0 - BEZEL_W, y, 94.0, h);
    let crawl = Rect::new(tag.right() + 10.0, y, time.x - 10.0 - ICON_W - tag.right() - 10.0, h);
    (tag, crawl, time)
}

/// The crown's lamp's width, and the weather glyph's room before the clock.
const LAMP_W: f32 = 112.0;
const ICON_W: f32 = 24.0;

/// The weather's glyph in the crown, just before the clock.
fn crown_icon(g: &Geo, form: nightsky_theme::Form) -> Rect {
    let (_, _, time) = crown_parts(g, form);
    Rect::new(time.x - ICON_W - 4.0, time.y, ICON_W, time.h)
}

/// The bezel at the crown's right end: its middle and its rings' radius.
fn bezel_at(g: &Geo, form: nightsky_theme::Form) -> ((f32, f32), f32) {
    let (_, _, time) = crown_parts(g, form);
    let r = ((time.h / 2.0) - 1.5).min(12.5).floor();
    ((time.right() + BEZEL_W / 2.0 + 1.0, time.y + time.h / 2.0), r)
}

// --- Drawing ----------------------------------------------------------------

pub(crate) fn d2d(r: Rect) -> windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
    rect(r.x, r.y, r.w, r.h)
}

/// A screen: dark glass in a bezel, its rim in `edge`.
fn bezel(g: &Gfx, r: Rect, edge: u32) {
    let tk = &g.theme;
    g.fill_round(d2d(r), 0.0, tk.screen, 0.92);
    let inset = [(r.x, r.y, r.w, 6.0), (r.x, r.bottom() - 6.0, r.w, 6.0), (r.x, r.y + 6.0, 6.0, r.h - 12.0), (r.right() - 6.0, r.y + 6.0, 6.0, r.h - 12.0)];
    for (x, y, w, h) in inset {
        g.fill_round(rect(x, y, w, h), 0.0, tk.bezel_shade, 0.75);
    }
    g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, edge, 1.0, 1.0);
}

/// Segment bars, slanted, `on` of `n` lit.
fn segs(g: &Gfx, r: Rect, n: usize, on: usize, rgb: u32) {
    let gap = 3.0;
    let sw = (r.w - gap * (n as f32 - 1.0)) / n as f32;
    let lean = r.h * 0.325;
    let quads = |range: std::ops::Range<usize>| -> Vec<[(f32, f32); 4]> {
        range
            .map(|k| {
                let x = r.x + k as f32 * (sw + gap);
                [(x + lean, r.y), (x + sw + lean, r.y), (x + sw, r.bottom()), (x, r.bottom())]
            })
            .collect()
    };
    g.fill_quads(&quads(on.min(n)..n), rgb, 0.15);
    let lit = on.min(n);
    if lit > 0 {
        let at = Rect::new(r.x, r.y, lit as f32 * (sw + gap) - gap + lean, r.h);
        mark(g, at, rgb, 1.0, |g| g.fill_quads(&quads(0..lit), rgb, 1.0));
    }
}

/// `rgb` taken toward the ink that reads on `face` until it stands 4:1 from
/// it: an indicator must stand 3:1 (non-text contrast) wherever it lies, and
/// the haze, a desktop through the glass and the shadows that land on a
/// face take up to a quarter of that. As it was where it already does.
pub(crate) fn legible(rgb: u32, face: u32) -> u32 {
    let to = nightsky_theme::readable_on(face);
    let mut out = rgb;
    let mut by = 0.0;
    while nightsky_theme::contrast(out, face) < 4.0 && by < 1.0 {
        by += 0.05;
        out = nightsky_theme::mix(rgb, to, by);
    }
    out
}

/// The faces indicators stand on: a body, a station's header, a wing.
pub(crate) fn faces(tk: &nightsky_theme::Theme) -> (u32, u32, u32) {
    (tk.screen, nightsky_theme::over(tk.bezel_lit, 0.6, tk.screen), nightsky_theme::over(tk.bezel_lit, 0.18, tk.screen))
}

/// The chosen plate: the hot shade to the hot light, with a fine hot edge.
pub(crate) fn hot(g: &Gfx, r: Rect) {
    let tk = &theme_of(g);
    g.fill_linear(d2d(r), (r.x, r.y), (r.right(), r.y), &[(0.0, tk.hot_shade, tk.hot_opacity), (1.0, tk.hot_lit, tk.hot_opacity)]);
    g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.hot_line, 1.0, 1.0);
}

/// A row's tile: its app's own icon when it has come, else its kind's glyph.
pub(crate) fn tile(g: &Gfx, r: Rect, row: &Row, view: &View, lit: bool) {
    let tk = &theme_of(g);
    g.fill_round(d2d(r), 3.0, if lit { tk.hot_shade } else { tk.bezel_lit }, 1.0);
    g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 3.0, if lit { tk.hot_line } else { tk.line_strong }, 1.0, 1.0);
    let art = row.icon.as_deref().and_then(|k| view.icons.get(k));
    match art.and_then(|a| g.bitmap(&a.pixels, a.width, a.height)) {
        Some(bitmap) => {
            let inset = (r.w * 0.14).round();
            g.picture(&bitmap, rect(r.x + inset, r.y + inset, r.w - 2.0 * inset, r.h - 2.0 * inset), 1.0);
        }
        None => g.icon(glyph(row.kind), r.x + r.w / 2.0, r.y + r.h / 2.0, (r.w * 0.42).min(24.0), if lit { tk.hot_ink } else { tk.soft }, 1.0),
    }
}

/// A label on the accent, as the station numbers and the crawl's tag are.
fn tag(g: &Gfx, r: Rect, words_: &str, face: Type) {
    g.fill_round(d2d(r), 0.0, g.theme.accent, 1.0);
    words(g, words_, face, r, g.theme.on_accent, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
}

/// The floor under the stations: the panel's tint, the machine below the floor line.
fn floor(g: &Gfx, geo: &Geo, b: &SheetBox) {
    let tk = &g.theme;
    let i = b.inside;
    let r = Rect::new(i.x, geo.floor_top - 6.0, i.w, geo.dock.y - (geo.floor_top - 6.0));
    g.fill_linear(d2d(r), (r.x, r.y), (r.x, r.bottom()), &[(0.0, tk.machine, 0.55), (1.0, tk.machine, 0.25)]);
    g.line((r.x, r.y + 0.5), (r.right(), r.y + 0.5), tk.line_strong, 0.8, 1.0);
}

/// The focus wing, in its layout `w`, on its face. At rest: the length a press
/// starts (a turn sets it), the start, the quick timers and the stopwatch,
/// today's focus. Running: the countdown, its buttons (+5, Stop), one bar,
/// today's focus. The other timer and what runs at its foot. `deco` is its
/// decoration's colour, as its distance has it.
fn wing_left(g: &Gfx, geo: &Geo, w: Rect, view: &View, deco: u32) {
    let tk = &g.theme;
    let d = &view.side.data;
    let lit = lit_rect(geo, view, Group::Now);
    let i = wing_inside(w);
    let p = focus_plan(w, geo, d);
    let (focus, other) = focus_timers(d);
    let f = focus.map(|k| &d.timers[k]);
    let label = f.map_or("FOCUS".to_string(), |t| format!("FOCUS · {}", t.title.to_uppercase()));
    // Tighter before it's cut short.
    let face = if width(g, &label, LABEL) <= i.w { LABEL } else { Type::mono(12.0).spaced(0.1) };
    words(g, &fit(g, &label, face, i.w), face, Rect::new(i.x, p.top, i.w, 18.0), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    // The huge digits: flap cells as modules, else plain.
    let huge = Type::mono(geo.big).weight(800).italic().spaced(0.03);
    let digits = Rect::new(i.x, p.top + 18.0, i.w, (geo.big * 1.34).ceil());
    let minutes = view.focus_minutes();
    match geo.modular.then(|| readout(FLAP_COUNTDOWN, geo, nightsky_theme::Form::Clamp, view, &screen(geo, false, 0, 0), Some(g))).flatten() {
        Some((_, r)) => {
            draw_readout(g, &Metal::of(tk), &r);
            if f.is_none() {
                let (end, foot) = r.cells.last().map_or((i.x, digits.bottom()), |(_, c)| (c.right() + 8.0, c.bottom()));
                words(g, "MIN", LABEL, Rect::new(end, foot - 18.0, (i.right() - end).max(0.0), 18.0), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            }
        }
        None => match f {
            Some(t) => words(g, &t.value, huge, digits, tk.signal, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING),
            None => words(g, &format!("{minutes} MIN"), huge, digits, tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING),
        },
    }
    let chip_face = Type::mono(12.0).spaced(0.12);
    let outline = |r: Rect| g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
    match f {
        // Its buttons, always there, the lit one hot.
        Some(t) => {
            for (j, (label, _)) in t.actions.iter().enumerate() {
                let Some(&chip) = p.chips.get(j) else { break };
                let on = lit == Some(chip);
                if on { hot(g, chip) } else { outline(chip) }
                words(g, &fit(g, &label.to_uppercase(), chip_face, chip.w - 8.0), chip_face, chip, if on { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
        }
        // None runs: a focus to start, its length turned while it's held.
        None => {
            let on = lit == Some(p.line);
            if on { hot(g, p.line) } else { outline(p.line) }
            // The longest that fits whole: the digits above say the length.
            let ways = match (on, view.locked) {
                (true, true) => vec![format!("◂ {minutes} MIN ▸ · PRESS TO START"), format!("◂ {minutes} MIN ▸ · PRESS"), format!("◂ {minutes} MIN ▸")],
                _ => vec!["START FOCUS".to_string()],
            };
            let said = ways.iter().find(|w| width(g, w, chip_face) <= p.line.w - 8.0).unwrap_or(ways.last().unwrap()).clone();
            words(g, &fit(g, &said, chip_face, p.line.w - 8.0), chip_face, p.line, if on { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }
    let frost = faces(tk).2;
    if let (Some(bar), Some(t)) = (p.bar, f) {
        let left = t.progress.map_or(0.0, |p| 1.0 - p);
        segs(g, bar, 20, (left * 20.0).round() as usize, legible(tk.signal, frost));
    }
    // The quick timers and the stopwatch: two by two with their names, or
    // in a row by their minutes alone.
    let two = p.quick.len() > 1 && p.quick[1].y > p.quick[0].y || p.quick.len() > 2 && p.quick[2].y > p.quick[0].y;
    for (k, r) in p.quick.iter().enumerate() {
        let on = lit == Some(*r);
        if on { hot(g, *r) } else { outline(*r) }
        let ink = if on { tk.hot_ink } else { tk.ink };
        match (QUICK_TIMERS.get(k), two) {
            (Some(m), true) => words(g, &format!("{m} min"), Type::ui(14.0), *r, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER),
            (Some(m), false) => words(g, &m.to_string(), Type::mono(13.0), *r, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER),
            (None, true) => words(g, "Stopwatch", Type::ui(14.0), *r, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER),
            (None, false) => g.icon("clock", r.x + r.w / 2.0, r.y + r.h / 2.0, 14.0, ink, 1.0),
        }
    }
    if let Some(r) = p.today {
        today(g, r, d, hour_of(&view.clock), legible(deco, frost));
    }
    // The other timer and what runs, in two cells at the foot.
    let Some((a, b)) = p.cells else { return };
    g.line((i.x, a.y - 0.5), (i.right(), a.y - 0.5), tk.line_strong, 1.0, 1.0);
    let value = Type::mono(if geo.tall { 26.0 } else { 24.0 });
    let label_at = |c: Rect| Rect::new(c.x, c.y + 6.0, c.w, 17.0);
    let value_at = |c: Rect| Rect::new(c.x, c.y + 22.0, c.w, c.h - 22.0);
    if let Some(t) = other.map(|k| &d.timers[k]) {
        let on = lit == Some(a);
        if on {
            hot(g, a);
        }
        let label = if on { t.actions.first().map_or(String::new(), |(l, _)| l.to_uppercase()) } else { t.title.to_uppercase() };
        words(g, &fit(g, &label, LABEL, a.w - 4.0), LABEL, label_at(a), if on { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        words(g, &fit(g, &t.value, value, a.w - 4.0), value, value_at(a), if on { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
    if let Some(r) = d.running.first() {
        let on = lit == Some(b);
        if on {
            hot(g, b);
        }
        let word = r.title.split_whitespace().next().unwrap_or("COPY").trim_end_matches("ing").to_uppercase();
        let word = if word == "COPY" || word.len() > 8 { "COPY".to_string() } else { word };
        let word = if on { r.actions.first().map_or(word, |(l, _)| l.to_uppercase()) } else { word };
        words(g, &fit(g, &word, LABEL, b.w - 4.0), LABEL, label_at(b), if on { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        match geo.modular.then(|| readout(FLAP_COPY, geo, nightsky_theme::Form::Clamp, view, &screen(geo, false, 0, 0), Some(g))).flatten() {
            Some((_, r)) => draw_readout(g, &Metal::of(tk), &r),
            None => {
                let said = r.progress.map_or_else(|| r.value.clone(), |p| format!("{:.0}%", p * 100.0));
                words(g, &fit(g, &said, value, b.w - 4.0), value, value_at(b), if on { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            }
        }
    }
}

/// The Today wing, in its layout `w`, on its face: the weather; with today's
/// events, what's next and the rest of the day; else the newest files and
/// downloads, and a calendar to link. Never the time (the crown has the one
/// clock) or the date (the crown has it).
fn wing_right(g: &Gfx, geo: &Geo, w: Rect, view: &View, deco: u32) {
    let tk = &g.theme;
    let d = &view.side.data;
    let lit = lit_rect(geo, view, Group::Around);
    let i = wing_inside(w);
    let p = today_plan(w, geo, d);
    words(g, "TODAY", LABEL, Rect::new(i.x, i.y, i.w, 18.0), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    // The weather: its temperature big, what it's doing beside it.
    if let (Some(r), Some(wx)) = (p.weather, &d.weather) {
        let (temp, what) = wx.split_once(' ').unwrap_or((wx.as_str(), ""));
        let big = Type::mono(30.0).weight(800).italic();
        let tw = (width(g, temp, big) + 4.0).min(r.w);
        words(g, temp, big, Rect::new(r.x, r.y, tw, r.h), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        let rest = Rect::new(r.x + tw + 10.0, r.y, (r.w - tw - 10.0).max(0.0), r.h);
        words(g, &fit(g, what, Type::ui(15.0), rest.w), Type::ui(15.0), rest, tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
    let frost = faces(tk).2;
    if let (Some(next), Some(next_lit)) = (p.next, p.next_lit) {
        // NEXT: the first event, or the one to join while it's lit.
        let lit_next = lit == Some(next_lit);
        let joinable: Vec<usize> = (0..d.events.len()).filter(|&k| d.events[k].join.is_some()).collect();
        let shown = match view.lit_side() {
            Some(s) if lit_next => joinable.get(s.at).copied().unwrap_or(0),
            _ => 0,
        };
        if lit_next {
            hot(g, next_lit);
        }
        g.line((i.x, next.y + 0.5), (i.right(), next.y + 0.5), tk.line_strong, 1.0, 1.0);
        if let Some(e) = d.events.get(shown) {
            let head = if lit_next { "JOIN" } else { "NEXT" };
            words(g, head, LABEL, Rect::new(next.x, next.y + 6.0, next.w, 17.0), if lit_next { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            let at = Type::mono(if geo.tall { 32.0 } else { 28.0 });
            words(g, &e.at, at, Rect::new(next.x, next.y + 23.0, next.w, 38.0), if lit_next { tk.hot_ink } else { tk.cool }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            let what = format!("{} · {}", e.title, e.when);
            words(g, &fit(g, &what, Type::ui(15.0), next.w), Type::ui(15.0), Rect::new(next.x, next.y + 61.0, next.w, 21.0), if lit_next { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        }
        // One timeline under it: the rest of the day down what's left of
        // the wing where it has room for its hours, else the day line across.
        if let Some(rest) = p.rest {
            match agenda_plan(rest, view) {
                Some(plan) => agenda(g, rest, view, &plan, deco),
                None => {
                    let day = Rect::new(i.x, next.bottom() + 14.0, i.w, 40.0);
                    if day.bottom() + 12.0 <= i.bottom() {
                        day_line(g, day, view, deco);
                    }
                }
            }
        }
        return;
    }
    let _ = frost;
    // No events: the newest files and downloads, each opened by a press.
    if let Some(h) = p.head {
        g.line((i.x, h.y - 3.5), (i.right(), h.y - 3.5), tk.line_strong, 1.0, 1.0);
        words(g, "RECENT", LABEL, h, tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
    for (f, r) in d.today_files().into_iter().zip(&p.files) {
        let on = lit == Some(*r);
        if on {
            hot(g, *r);
        }
        let glyph = if f.detail.starts_with("Downloads") { "download" } else { "open_file" };
        g.icon(glyph, r.x + 9.0, r.y + 11.0, 14.0, if on { tk.hot_ink } else { tk.soft }, 1.0);
        let x = r.x + 24.0;
        let tw = r.right() - 4.0 - x;
        words(g, &fit(g, &f.name, Type::ui(14.0), tw), Type::ui(14.0), Rect::new(x, r.y + 1.0, tw, 19.0), if on { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        words(g, &fit(g, &f.detail, SMALL, tw), SMALL, Rect::new(x, r.y + 20.0, tw, 17.0), if on { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
    // A calendar to link, once, until it's put away for good.
    if let Some(r) = p.link {
        let on = lit == Some(r);
        if on {
            hot(g, r);
        } else {
            g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
        }
        let ink = if on { tk.hot_ink } else { tk.soft };
        words(g, "+", Type::mono(16.0), Rect::new(r.x + 6.0, r.y, 16.0, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        words(g, &fit(g, "Link a calendar", Type::ui(14.0), r.w - 30.0), Type::ui(14.0), Rect::new(r.x + 24.0, r.y, r.w - 28.0, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
    // The Downloads folder, opened by a press.
    if let Some(r) = p.downloads {
        let on = lit == Some(r);
        if on {
            hot(g, r);
        } else {
            g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
        }
        let ink = if on { tk.hot_ink } else { tk.soft };
        g.icon("download", r.x + 9.0, r.y + r.h / 2.0, 13.0, ink, 1.0);
        words(g, &fit(g, "Open Downloads", Type::ui(14.0), r.w - 30.0), Type::ui(14.0), Rect::new(r.x + 24.0, r.y, r.w - 28.0, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
}

/// Today's focus in the room `r`: its total and sessions, and where there's
/// room and some was kept, the last 12 hours, this hour lit, with the hours
/// under them. Never made-up hours: none kept, only the total.
fn today(g: &Gfx, r: Rect, d: &StartData, now: Option<f32>, deco: u32) {
    let tk = &g.theme;
    let minutes = &d.focus_today;
    let total: u32 = minutes.iter().map(|m| u32::from(*m)).sum();
    let amount = if total >= 60 { format!("{} h {:02}", total / 60, total % 60) } else { format!("{total} min") };
    let said = match d.focus_sessions {
        0 => format!("Today · {amount}"),
        1 => format!("Today · {amount} · 1 session"),
        n => format!("Today · {amount} · {n} sessions"),
    };
    words(g, &fit(g, &said, SMALL, r.w), SMALL, Rect::new(r.x, r.y, r.w, 18.0), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    if total == 0 || r.h < 56.0 {
        return;
    }
    let shown = &minutes[minutes.len().saturating_sub(12)..];
    // As tall as the room allows, so the wing has no dead band.
    let bars = Rect::new(r.x, r.y + 26.0, r.w, (r.h - 26.0 - 22.0).min(160.0));
    let gap = 3.0;
    let bw = ((bars.w - gap * 11.0) / 12.0).floor();
    let lit = legible(tk.accent, faces(tk).2);
    let base = bars.bottom();
    g.line((bars.x, base + 0.5), (bars.right(), base + 0.5), tk.line_strong, 1.0, 1.0);
    for (k, m) in shown.iter().enumerate() {
        let slot = 12 - shown.len() + k;
        let x = bars.x + slot as f32 * (bw + gap);
        let h = (bars.h * f32::from(*m).min(60.0) / 60.0).max(2.0);
        let is_now = k + 1 == shown.len();
        let rgb = if is_now { lit } else { deco };
        let at = Rect::new(x, base - h, bw, h);
        mark(g, at, rgb, 1.0, |g| g.fill_round(d2d(at), 0.0, rgb, 1.0));
        // Every fourth hour named under it, and this one.
        if let Some(hour) = now.map(|n| n.floor() as i32 - (shown.len() - 1 - k) as i32).filter(|_| slot.is_multiple_of(4) || is_now) {
            let said = format!("{:02}", hour.rem_euclid(24));
            words(g, &said, Type::mono(12.0), Rect::new(x + bw / 2.0 - 16.0, base + 4.0, 32.0, 18.0), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }
}

/// An hour of the day from "16:30".
fn hour_of(at: &str) -> Option<f32> {
    let (h, m) = at.split_once(':')?;
    Some(h.trim().parse::<f32>().ok()? + m.trim().parse::<f32>().ok()? / 60.0)
}

/// The day line: 08 to 20 across, today's events marked at their times, and
/// now, moving each minute.
fn day_line(g: &Gfx, r: Rect, view: &View, deco: u32) {
    let tk = &g.theme;
    let x_of = |h: f32| r.x + (h - 8.0) / 12.0 * r.w;
    let y = (r.y + 12.0).round();
    g.line((r.x, y + 0.5), (r.right(), y + 0.5), tk.line_strong, 1.0, 1.0);
    for h in [8.0, 11.0, 14.0, 17.0, 20.0] {
        let x = x_of(h).round().clamp(r.x, r.right() - 1.0);
        g.line((x + 0.5, y - 3.0), (x + 0.5, y + 4.0), tk.line_strong, 1.0, 1.0);
    }
    let face = Type::mono(12.0);
    let label = |said: &str, x: f32, align| words(g, said, face, Rect::new(x, y + 6.0, 40.0, 18.0), tk.dim, 1.0, align);
    label("08", r.x, DWRITE_TEXT_ALIGNMENT_LEADING);
    label("14", x_of(14.0) - 20.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    label("20", r.right() - 40.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
    let frost = faces(tk).2;
    let deco = legible(deco, frost);
    for e in view.side.data.events.iter().filter(|e| !e.when.contains("tomorrow")) {
        if let Some(h) = hour_of(&e.at).filter(|h| (8.0..=20.0).contains(h)) {
            let at = Rect::new(x_of(h).round() - 2.0, y - 6.0, 4.0, 13.0);
            mark(g, at, deco, 1.0, |g| g.fill_round(d2d(at), 1.0, deco, 1.0));
        }
    }
    if let Some(now) = hour_of(&view.clock).filter(|h| (8.0..=20.0).contains(h)) {
        let x = x_of(now).round();
        let lit = legible(tk.accent, frost);
        mark(g, Rect::new(x - 5.0, y - 11.0, 10.0, 7.0), lit, 1.0, |g| {
            g.fill_quads(&[[(x - 5.0, y - 11.0), (x + 5.0, y - 11.0), (x + 0.5, y - 4.0), (x - 0.5, y - 4.0)]], lit, 1.0);
            g.line((x + 0.5, y - 4.0), (x + 0.5, y + 5.0), lit, 1.0, 1.5);
        });
    }
}

/// The agenda's height for each event: its words, and the room under them.
const ENTRY_H: f32 = 18.0;
const ENTRY_GAP: f32 = 4.0;
/// An hour's label is this tall; labels stand at least this far apart.
const HOUR_H: f32 = 18.0;
/// Where the agenda's events start, right of the hours and their bars.
const ENTRY_X: f32 = 34.0;

/// How the rest of today lies in the room `r`: the hours it spans, each
/// labelled hour, where now is, and each event's place (its box, then the
/// events it stands for: one, or the last with those that didn't fit).
pub(crate) struct AgendaPlan {
    span: Rect,
    from: f32,
    to: f32,
    hours: Vec<f32>,
    now: f32,
    entries: Vec<(Rect, Vec<usize>)>,
    tomorrow: Option<usize>,
}

impl AgendaPlan {
    fn y_of(&self, h: f32) -> f32 {
        self.span.y + (h - self.from) / (self.to - self.from) * self.span.h
    }
}

/// The rest of today in the room `r`, if it has room for its hours apart
/// and its first event: none, and the day line stands in for it.
pub(crate) fn agenda_plan(r: Rect, view: &View) -> Option<AgendaPlan> {
    let d = &view.side.data;
    let tomorrow = d.events.iter().position(|e| e.when.contains("tomorrow"));
    let foot = if tomorrow.is_some() { 26.0 } else { 0.0 };
    let now = hour_of(&view.clock).unwrap_or(8.0);
    let (from, to) = (now.floor(), (now.floor() + 4.0).clamp(20.0, 24.0));
    let span = Rect::new(r.x, r.y + HOUR_H / 2.0, r.w, r.h - HOUR_H / 2.0 - foot - HOUR_H / 2.0);
    if span.h < 2.0 * (HOUR_H + 4.0) {
        return None;
    }
    let per = span.h / (to - from);
    // The fewest hours between labels that keeps them apart.
    let step = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0].into_iter().find(|s| per * s >= HOUR_H + 4.0)?;
    let hours: Vec<f32> = std::iter::successors(Some(from), |h| Some(h + step)).take_while(|h| *h <= to).collect();
    let mut plan = AgendaPlan { span, from, to, hours, now, entries: Vec::new(), tomorrow };
    // Each of today's events at its time, below now and the one before it.
    let now_y = plan.y_of(now).round();
    let mut free = now_y + 4.0;
    let today: Vec<usize> = (0..d.events.len()).filter(|&k| Some(k) != tomorrow && hour_of(&d.events[k].at).is_some_and(|h| h >= from && h <= to)).collect();
    for k in today {
        let at = hour_of(&d.events[k].at).unwrap_or(from);
        let y = (plan.y_of(at) - ENTRY_H / 2.0).max(free).round();
        if y + ENTRY_H > span.bottom() + HOUR_H / 2.0 {
            // No room: it's counted with the last that fits.
            match plan.entries.last_mut() {
                Some((_, ks)) => ks.push(k),
                None => return None,
            }
            continue;
        }
        plan.entries.push((Rect::new(r.x + ENTRY_X, y, r.w - ENTRY_X, ENTRY_H), vec![k]));
        free = y + ENTRY_H + ENTRY_GAP;
    }
    Some(plan)
}

/// The rest of today, down the room `r` under what's next, as `plan` lays
/// it: the hours from now to the evening, each event at its time and off
/// every line, now lit across it, and tomorrow's first at the foot.
fn agenda(g: &Gfx, r: Rect, view: &View, plan: &AgendaPlan, deco: u32) {
    let tk = &g.theme;
    let frost = faces(tk).2;
    let d = &view.side.data;
    // Each event's words, as wide as they're drawn.
    let face = Type::ui(14.0);
    // NEXT above says the first event (once): here it's only its tick.
    let said: Vec<(Rect, String)> = plan
        .entries
        .iter()
        .map(|(at, ks)| {
            let ks: Vec<usize> = ks.iter().copied().filter(|&k| k != 0).collect();
            let Some(&first) = ks.first() else { return (*at, String::new()) };
            let e = &d.events[first];
            let more = if ks.len() > 1 { format!(" +{}", ks.len() - 1) } else { String::new() };
            let room = at.w - 10.0;
            let words_ = fit(g, &format!("{} {}", e.at, e.title), face, room - width(g, &more, face));
            (*at, format!("{words_}{more}"))
        })
        .collect();
    // Each labelled hour's gridline.
    for &h in &plan.hours {
        let y = plan.y_of(h).round();
        let mut x = r.x + 30.0;
        // (It stops short of an event it would cross, rather than run on past its words.)
        let mut cuts: Vec<(f32, f32)> = said.iter().filter(|(at, _)| y + 1.0 >= at.y - 2.0 && y <= at.bottom() + 2.0).map(|(at, w)| (at.x - 4.0, if w.is_empty() { at.x + 7.0 } else { r.right() })).collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (a, b) in cuts {
            if a > x {
                g.line((x, y + 0.5), (a, y + 0.5), tk.line, 1.0, 1.0);
            }
            x = x.max(b);
        }
        if x < r.right() {
            g.line((x, y + 0.5), (r.right(), y + 0.5), tk.line, 1.0, 1.0);
        }
        words(g, &format!("{:02}", h as i32 % 24), Type::mono(12.0), Rect::new(r.x, y - HOUR_H / 2.0, 26.0, HOUR_H), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
    let deco = legible(deco, frost);
    for (at, w) in &said {
        let bar = Rect::new(at.x, at.y, 3.0, at.h);
        mark(g, bar, deco, 1.0, |g| g.fill_round(d2d(bar), 0.0, deco, 1.0));
        if !w.is_empty() {
            words(g, w, face, Rect::new(at.x + 10.0, at.y - 1.0, at.w - 10.0, at.h + 2.0), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    }
    let lit = legible(tk.accent, frost);
    let y = plan.y_of(plan.now).round();
    mark(g, Rect::new(r.x + 26.0, y - 1.0, r.w - 26.0, 2.0), lit, 1.0, |g| {
        g.fill_round(rect(r.x + 26.0, y - 1.0, r.w - 26.0, 2.0), 0.0, lit, 1.0);
        g.fill_quads(&[[(r.x + 26.0, y - 5.0), (r.x + 32.0, y), (r.x + 26.0, y + 5.0), (r.x + 26.0, y)]], lit, 1.0);
    });
    if let Some(e) = plan.tomorrow.map(|k| &d.events[k]) {
        let said = format!("Tomorrow · {} {}", e.at, e.title);
        words(g, &fit(g, &said, SMALL, r.w), SMALL, Rect::new(r.x, r.bottom() - 20.0, r.w, 18.0), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
}

/// Where Links shows the Wi-Fi bars, if it has a network: at its row's end.
fn wifi_bars(geo: &Geo, view: &View) -> Option<Rect> {
    let r = links_plan(geo, view)?.wifi?;
    Some(Rect::new(r.right() - 22.0, r.y + 2.0, 22.0, 14.0))
}

/// The focus countdown's digits in the left wing `w` (where it's laid out).
fn countdown(w: Rect, g: &Geo, d: &StartData) -> Rect {
    let i = wing_inside(w);
    Rect::new(i.x, focus_plan(w, g, d).top + 18.0, i.w, (g.big * 1.34).ceil())
}

/// The scan band's sweep down the main screen: under the top hit to its
/// foot, so it never crosses the line or the top hit.
fn sweep(g: &Geo, s: &Screen) -> Rect {
    let m = g.main;
    let top = s.hit.bottom() + 6.0;
    Rect::new(m.x + 6.0, top, m.w - 12.0, (m.bottom() - 10.0 - top).max(0.0))
}

/// The scan band's height in a sweep `r`: 40% of it, 90 DIPs at most.
fn scan_h(r: Rect) -> f32 {
    (r.h * 0.4).min(SCAN_H).round()
}

/// Module `m`'s face in its layout: its material; what lands on it from in
/// front, the haze and the top-lit edge, under its words; the ticks and the
/// rim. A station is a console, a lit bezel header over a darker body; a wing
/// is frost, a little lighter than the screen. `focus` lays an accent edge
/// inside it: the main screen's, while the search has it.
pub(crate) fn face(g: &Gfx, m: &Module, landed: Option<&ID2D1Bitmap1>, focus: bool) {
    let tk = g.theme.clone();
    let Some(shape) = g.polygon(&m.layout_outline()) else { return };
    let r = m.layout();
    // As solid as the theme's glass is: no desktop, black or white, takes its
    // words under their floor.
    g.fill(&shape, tk.screen, tk.face());
    let light = if tk.glass.is_some() { 0.5 } else { 1.0 };
    g.push_shape(&shape);
    match m.material {
        Material::Console => {
            g.fill_round(rect(r.x, r.y, r.w, HEAD), 0.0, tk.bezel_lit, 0.6 * light);
            g.line((r.x, r.y + HEAD - 0.5), (r.right(), r.y + HEAD - 0.5), tk.line, 1.0, 1.0);
        }
        Material::Frost => g.fill_round(d2d(r), 0.0, tk.bezel_lit, 0.18 * light),
        // The gears stand behind the main screen's foot, and its keys on it.
        _ if tk.glass.is_some() => {
            let (top, foot) = (r.bottom() - 64.0, r.bottom());
            g.fill_linear(rect(r.x, top, r.w, foot - top), (r.x, top), (r.x, foot), &[(0.0, tk.screen, 0.0), (0.3, tk.screen, 0.85), (1.0, tk.screen, 0.92)]);
        }
        _ => {}
    }
    g.pop_shape();
    tier::received(g, m, landed);
    haze(g, m);
    top_edge(g, m);
    ticks(g, m);
    rim(g, m);
    if focus {
        g.push_shape(&shape);
        g.stroke(&shape, tk.accent, 1.0, 2.0);
        g.pop_shape();
    }
}

/// Whether station `n` has nothing of its own to show (its lamp is dim): Sound
/// with no sound and no player, Links with nothing linked. Desktops always has
/// New, and an empty Inbox is "All clear".
fn asleep(n: usize, d: &StartData) -> bool {
    match n {
        0 => d.playing.is_none() && d.last_player.is_none() && d.sound.is_none(),
        3 => d.power.is_none() && d.network.is_none() && d.dial.is_none() && d.bluetooth.is_empty(),
        _ => false,
    }
}

fn main_screen(g: &Gfx, geo: &Geo, view: &View) {
    let tk = &g.theme;
    let m = geo.main;
    bezel(g, m, tk.accent);
    if view.spot.group == Group::Centre {
        g.stroke_round(rect(m.x - 0.5, m.y - 0.5, m.w + 1.0, m.h + 1.0), 0.0, tk.accent, 1.0, 1.0);
    }
    // Registration marks at the corners.
    let (l, t, r, b) = (m.x - 6.0, m.y - 6.0, m.right() + 6.0, m.bottom() + 6.0);
    for (x, y, sx, sy) in [(l, t, 1.0, 1.0), (r, t, -1.0, 1.0), (l, b, 1.0, -1.0), (r, b, -1.0, -1.0)] {
        g.fill_quads(&[[(x, y), (x + 18.0 * sx, y), (x + 18.0 * sx, y + 3.0 * sy), (x, y + 3.0 * sy)], [(x, y), (x + 3.0 * sx, y), (x + 3.0 * sx, y + 18.0 * sy), (x, y + 18.0 * sy)]], tk.accent, 1.0);
    }
}

/// Chevrons pointing along the band, `dir` 1 right or -1 left.
fn chevrons(g: &Gfx, r: Rect, dir: f32, rgb: u32) {
    let (h, step) = (r.h, r.w / 4.0);
    for k in 0..4 {
        let x = r.x + k as f32 * step;
        let (a, b) = if dir > 0.0 { (x + step * 0.2, x + step * 0.73) } else { (x + step * 0.8, x + step * 0.27) };
        g.line((a, r.y + h * 0.15), (b, r.y + h / 2.0), rgb, 0.5, 4.0);
        g.line((b, r.y + h / 2.0), (a, r.y + h * 0.85), rgb, 0.5, 4.0);
    }
}

fn band(g: &Gfx, r: Rect, d: &StartData) {
    let tk = &g.theme;
    let Some(n) = d.needs.first() else { return };
    g.fill_round(d2d(r), 0.0, tk.accent, 1.0);
    let chev = Rect::new(r.x + 6.0, r.y + 4.0, 80.0, r.h - 8.0);
    chevrons(g, chev, 1.0, tk.on_accent);
    chevrons(g, Rect::new(r.right() - 86.0, r.y + 4.0, 80.0, r.h - 8.0), -1.0, tk.on_accent);
    let kind = if n.id.starts_with("call:") { "CALL" } else { "ALERT" };
    let who = n.title.to_uppercase();
    let face = Type::mono(12.0).weight(700).spaced(0.18);
    let text = Rect::new(chev.right() + 8.0, r.y, r.w - 2.0 * (86.0 + 8.0), r.h);
    // The longest that fits whole: the band's words are never cut.
    let ways = [format!("NEEDS YOU · {kind} · {who} · PRESS TO ANSWER"), format!("NEEDS YOU · {kind} · {who}"), format!("{kind} · {who}"), who.clone(), format!("NEEDS YOU · {kind}"), kind.to_string()];
    let said = ways.iter().find(|w| width(g, w, face) <= text.w).unwrap_or(&ways[5]);
    words(g, said, face, text, tk.on_accent, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
}

/// The search line: the prompt, what's typed (or what to do), and how many found.
fn line(g: &Gfx, s: &Screen, view: &View, modular: bool) -> f32 {
    let tk = &g.theme;
    let r = s.line;
    let prompt = Type::mono(s.query * 0.85);
    words(g, "›", prompt, Rect::new(r.x + 10.0, r.y, s.query * 0.6, r.h), tk.signal, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    // With nothing typed the rows are pins and recent files, not results.
    let count = if view.rows.is_empty() || view.line.is_empty() || s.compact.is_some() { String::new() } else { format!("{} RESULT{}", view.rows.len(), if view.rows.len() == 1 { "" } else { "S" }) };
    let count_face = Type::mono(12.0).spaced(0.18);
    // The compact strip takes the count's place, and room as wide.
    let mut count_w = match s.compact {
        Some(c) => r.right() - 10.0 - c.x,
        None if count.is_empty() => 0.0,
        None => width(g, &count, count_face) + 4.0,
    };
    // As modules the number is flap cells, its word after it.
    if modular && !count.is_empty() {
        // As modules the number is flap cells, its word after it, laid as
        // `readout` lays them for the flip's leaves.
        let word = if view.rows.len() == 1 { "RESULT" } else { "RESULTS" };
        let word_w = width(g, word, count_face) + 4.0;
        words(g, word, count_face, Rect::new(r.right() - 10.0 - word_w, r.y, word_w, r.h), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
        let c = mech::Cells::for_digits(13.0);
        let cells = c.lay(&view.rows.len().to_string(), r.right() - 10.0 - word_w - 4.0, r.y + ((r.h - c.h) / 2.0).round(), true);
        mech::flap_row(g, &Metal::of(tk), &cells, Type::mono(13.0), tk.dim, 0.0);
        count_w = r.right() - 10.0 - cells.first().map_or(r.right(), |c| c.1.x);
    } else {
        words(g, &count, count_face, Rect::new(r.right() - 10.0 - count_w, r.y, count_w, r.h), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
    let x = r.x + 10.0 + s.query * 0.6 + 6.0;
    // With nothing typed the caret stands where typing starts, and the hint
    // just after it, the gap typed words leave before it.
    let hint_x = if view.line.is_empty() { x + caret_w(s) + 3.0 } else { x };
    let room = r.right() - 10.0 - count_w - 12.0 - hint_x;
    let face = Type::ui(s.query);
    let (said, ink, face) = match (view.line.is_empty(), view.refused) {
        (false, _) => (view.line.clone(), tk.ink, face),
        (true, true) => ("Click here to type".to_string(), tk.soft, Type::ui(s.query * 0.6)),
        // Shorter where the compact strip leaves less room, never cut.
        (true, false) => {
            let small = Type::ui(s.query * 0.6);
            let long = "Type to search apps, files and settings";
            (if width(g, long, small) <= room { long } else { "Type to search" }.to_string(), tk.soft, small)
        }
    };
    let said = fit(g, &said, face, room);
    words(g, &said, face, Rect::new(hint_x, r.y, room, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    if view.line.is_empty() { x } else { x + width(g, &said, face) + 3.0 }
}

/// The caret's width: a tall screen's search is bigger.
fn caret_w(s: &Screen) -> f32 {
    if s.tall { 9.0 } else { 7.0 }
}

/// The top hit: big, with its kind and what Enter does.
fn top_hit(g: &Gfx, s: &Screen, view: &View, tall: bool) {
    let tk = &theme_of(g);
    let r = s.hit;
    // Being run, it's thrown from here: its slot stands empty.
    if view.run == Some(Spot { group: Group::Centre, at: 0 }) {
        return;
    }
    let Some(row) = view.rows.first() else {
        let said = if view.line.is_empty() { "Your pinned apps and recent files show here" } else { "Searching…" };
        words(g, said, Type::ui(15.0), Rect::new(r.x + 4.0, r.y + 6.0, r.w - 8.0, 22.0), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        return;
    };
    let lit = view.selected == Some(0);
    if lit {
        hot(g, r);
    } else {
        g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
    }
    let side = if tall { 60.0 } else { 42.0 };
    tile(g, Rect::new(r.x + 10.0, r.y + (r.h - side) / 2.0, side, side), row, view, lit);
    let num = Type::mono(20.0);
    // The highlight's line colour reads on the highlight; off it, the screen's own dim ink, as the other rows' numbers.
    words(g, "01", num, Rect::new(r.right() - 44.0, r.y, 34.0, r.h), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
    let x = r.x + 10.0 + side + 12.0;
    let tw = r.right() - 50.0 - x;
    let title = Type::display(if tall { 30.0 } else { 22.0 });
    // Room for a display face's tall line, as some themes' are.
    let (th, sh) = (if tall { 44.0 } else { 33.0 }, 17.0);
    let top = r.y + (r.h - th - sh) / 2.0;
    words(g, &fit(g, &row.title, title, tw), title, Rect::new(x, top, tw, th), if lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    // With nothing typed the first row is a pin, not a hit.
    let hit = if view.line.is_empty() { "" } else { "TOP HIT · " };
    let sub = format!("{hit}{} · ENTER TO {}", row.group().to_uppercase(), row.verb().to_uppercase());
    let face = Type::mono(12.0).spaced(0.14);
    words(g, &fit(g, &sub, face, tw), face, Rect::new(x, top + th, tw, sh), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// The pinned row: a rule, then each of the dock's first pins as its tile
/// (its own icon once loaded, else an app's glyph) over the key that runs it,
/// Alt+1 to Alt+8; `lit` is the pin the highlight is on.
pub(crate) fn pinned(g: &Gfx, r: Rect, view: &View, lit: Option<usize>) {
    let tk = &theme_of(g);
    g.line((r.x, r.y + 0.5), (r.right(), r.y + 0.5), tk.line_strong, 1.0, 1.0);
    let key = Type::mono(12.0);
    let n = view.side.data.pins.len().min(PINS);
    for (k, pin) in view.side.data.pins.iter().take(PINS).enumerate() {
        let c = pin_cell(r, k, n);
        let is_lit = lit == Some(k);
        // The lit pin being run is thrown from here.
        if is_lit && view.run.is_some_and(|s| s.group == Group::Centre) {
            continue;
        }
        if is_lit {
            hot(g, pin_spot(r, k, n));
        }
        let row = Row { kind: Kind::App, title: pin.name.clone(), subtitle: String::new(), icon: pin.icon.clone() };
        tile(g, Rect::new(c.x + ((c.w - 40.0) / 2.0).round(), c.y, 40.0, 40.0), &row, view, is_lit);
        words(g, &format!("Alt+{}", k + 1), key, Rect::new(c.x, c.y + 42.0, c.w, 16.0), if is_lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    }
}

/// A row's kind and what's said under it, each once: "FILE · Downloads ·
/// Reader", and "APP" for an app whose source calls it just "App".
pub(crate) fn detail(row: &Row) -> String {
    let rest: Vec<&str> = row.subtitle.split(" · ").filter(|bit| !bit.is_empty() && !bit.eq_ignore_ascii_case(row.group())).collect();
    let kind = row.group().to_uppercase();
    if rest.is_empty() { kind } else { format!("{kind} · {}", rest.join(" · ")) }
}

/// The next results, two to a row.
fn tiles(g: &Gfx, s: &Screen, view: &View) {
    let tk = &theme_of(g);
    for (k, r) in s.tiles.iter().enumerate() {
        let Some(row) = view.rows.get(k + 1) else {
            break;
        };
        if view.run == Some(Spot { group: Group::Centre, at: k + 1 }) {
            continue;
        }
        let lit = view.selected == Some(k + 1);
        if lit {
            hot(g, *r);
        } else {
            g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
        }
        let side = r.h - 10.0;
        tile(g, Rect::new(r.x + 6.0, r.y + 5.0, side, side), row, view, lit);
        let num = format!("{:02}", k + 2);
        let num_face = Type::mono(13.0);
        words(g, &num, num_face, Rect::new(r.right() - 30.0, r.y, 24.0, r.h), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
        let x = r.x + 6.0 + side + 10.0;
        let tw = r.right() - 34.0 - x;
        let top = r.y + (r.h - 19.0 - 17.0) / 2.0;
        words(g, &fit(g, &row.title, Type::ui(14.0), tw), Type::ui(14.0), Rect::new(x, top, tw, 19.0), if lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        let sub = detail(row);
        words(g, &fit(g, &sub, SMALL, tw), SMALL, Rect::new(x, top + 19.0, tw, 17.0), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
}

/// A station's frame and header, flat: its number, name, kanji where the
/// theme has it, and the lamp's socket. Its header goes hot while something
/// in it is lit. As module `m`, its face is its frame: only the header's
/// words are drawn, its number on the kit's chip.
#[allow(clippy::too_many_arguments)]
fn station_frame(g: &Gfx, s: Rect, n: usize, name: &str, kanji: &str, lit: bool, warn: bool, m: Option<&Module>) {
    let tk = &g.theme;
    if m.is_none() {
        g.fill_linear(d2d(s), (s.x, s.y), (s.x, s.bottom()), &[(0.0, tk.screen, 0.94), (0.86, tk.screen, 0.94), (0.861, tk.bezel_lit, 1.0), (1.0, tk.bezel_shade, 1.0)]);
    }
    let head = Rect::new(s.x, s.y, s.w, HEAD);
    if lit {
        hot(g, head);
    } else if m.is_none() {
        g.fill_round(d2d(head), 0.0, tk.bezel_lit, 0.6);
    }
    if m.is_none() {
        g.line((s.x, head.bottom() - 0.5), (s.right(), head.bottom() - 0.5), tk.line, 1.0, 1.0);
    }
    let num = Rect::new(s.x + 10.0, s.y + 3.0, 30.0, 22.0);
    match m {
        Some(m) => chip(g, m, num, &format!("0{n}")),
        None => tag(g, num, &format!("0{n}"), Type::mono(16.0).weight(800)),
    }
    let label = Type::mono(12.0).spaced(0.22);
    let name_w = width(g, name, label) + 2.0;
    words(g, name, label, Rect::new(num.right() + 8.0, s.y + 5.0, name_w, 18.0), if lit { tk.hot_ink } else { tk.soft }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    if tk.kanji {
        let k = Rect::new(num.right() + 8.0 + name_w + 6.0, s.y + 2.0, 22.0, 24.0);
        if k.right() < s.right() - 26.0 {
            // As a module, where shadows land on its header: soft, to read there.
            let rest = if m.is_some() { tk.soft } else { tk.dim };
            words(g, kanji, Type::kanji(15.0), k, if lit { tk.hot_ink } else { rest }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    }
    g.circle(s.right() - 13.0, s.y + 14.0, 6.0, tk.machine, 0.9);
    if m.is_none() {
        g.stroke_round(
            d2d(s),
            0.0,
            if warn {
                tk.accent
            } else if lit {
                tk.hot_line
            } else {
                tk.line_strong
            },
            1.0,
            1.0,
        );
    }
}

/// A row in a station: words on the left, a value on the right; hot while lit.
fn station_row(g: &Gfx, r: Rect, left: &str, value: &str, lit: bool, value_ink: Option<u32>) {
    let tk = &g.theme;
    if lit {
        hot(g, row_lit(r));
    }
    let ink = if lit { tk.hot_ink } else { tk.ink };
    let value_ink = if lit { tk.hot_ink } else { value_ink.unwrap_or(tk.ink) };
    let gap = if value.is_empty() { 0.0 } else { 8.0 };
    // Both whole, at its size or a step down.
    for face in [ROW, Type::ui(12.0)] {
        let (lw, vw) = (width(g, left, face), if value.is_empty() { 0.0 } else { width(g, value, face) + 2.0 });
        if lw + gap + vw <= r.w {
            words(g, left, face, Rect::new(r.x, r.y, r.w - vw - gap, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            if !value.is_empty() {
                words(g, value, face, Rect::new(r.right() - vw, r.y, vw, r.h), value_ink, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
            return;
        }
    }
    // Its own words whole; the value cut short only while six of its letters
    // still show, else left out.
    let face = Type::ui(12.0);
    let lw = width(g, left, face).min(r.w);
    words(g, &fit(g, left, face, r.w), face, Rect::new(r.x, r.y, lw + 2.0, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    let room = r.w - lw - gap - 2.0;
    let least: String = value.chars().take(6).chain(std::iter::once('…')).collect();
    if !value.is_empty() && room >= width(g, &least, face) {
        words(g, &fit(g, value, face, room), face, Rect::new(r.right() - room, r.y, room, r.h), value_ink, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
}

fn minutes(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// What the station number `n` (0 for 02) holds, drawn flat in its own box;
/// as module `m`, on its face, and its standby face while it has nothing.
fn station(g: &Gfx, geo: &Geo, n: usize, s: Rect, view: &View, lit: Option<Rect>, m: Option<&Module>) {
    let tk = &g.theme;
    let d = &view.side.data;
    let b = station_body(s);
    let lit_here = lit.is_some();
    // As a module, every indicator stands 3:1 from its face.
    let ind = |rgb: u32| if m.is_some() { legible(rgb, faces(tk).0) } else { rgb };
    match n {
        0 => {
            station_frame(g, s, 2, "SOUND", "音", lit_here, false, m);
            let plan = sound_plan(geo, d).unwrap_or_default();
            match (&d.playing, plan.play) {
                (Some(p), Some(play)) => {
                    let lit_play = lit.filter(|r| r.y >= play.y && r.bottom() <= play.bottom() + 0.5);
                    if lit_play.is_some() {
                        hot(g, Rect::new(play.x - 4.0, play.y - 2.0, play.w + 8.0, play.h + 4.0));
                    }
                    let cover = Rect::new(play.x, play.y + 3.0, 34.0, 34.0);
                    g.fill_linear(d2d(cover), (cover.x, cover.y), (cover.right(), cover.bottom()), &[(0.0, tk.tone_a, 1.0), (1.0, tk.tone_b, 1.0)]);
                    let x = cover.right() + 10.0;
                    let vu_at = m.is_some().then(|| vu(geo, view)).flatten();
                    let tw = play.right() - x - if vu_at.is_some() { 32.0 } else { 0.0 };
                    if let Some(v) = vu_at {
                        v.face(g, &Metal::of(tk));
                    }
                    let ink = if lit_play.is_some() { tk.hot_ink } else { tk.ink };
                    words(g, &fit(g, &p.title, Type::ui(16.0), tw), Type::ui(16.0), Rect::new(x, play.y, tw, 22.0), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    match lit_play {
                        Some(_) => {
                            for (j, (label, _)) in p.acts().iter().enumerate() {
                                let chip = play_chip(play, j);
                                if Some(chip) == lit {
                                    g.fill_round(d2d(chip), 0.0, tk.hot_line, 1.0);
                                } else {
                                    g.stroke_round(rect(chip.x + 0.5, chip.y + 0.5, chip.w - 1.0, chip.h - 1.0), 0.0, tk.hot_line, 1.0, 1.0);
                                }
                                let face = Type::mono(12.0).spaced(0.08);
                                words(g, &label.to_uppercase(), face, chip, if Some(chip) == lit { tk.hot_shade } else { tk.hot_ink }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
                            }
                        }
                        None => {
                            let at = p.position.map(minutes).unwrap_or_default();
                            let by = if at.is_empty() { p.artist.clone() } else { format!("{} · {at}", p.artist) };
                            words(g, &fit(g, &by, SMALL, tw), SMALL, Rect::new(x, play.y + 21.0, tw, 17.0), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                        }
                    }
                    let done = match (p.position, p.length) {
                        (Some(at), Some(len)) if len > 0 => at as f32 / len as f32,
                        _ => 0.0,
                    };
                    segs(g, Rect::new(b.x, play.bottom() + 4.0, b.w, 8.0), 16, (done * 16.0).round() as usize, ind(tk.cool));
                }
                // Nothing plays: the player heard last, to go on.
                _ => {
                    if let (Some(r), Some(last)) = (plan.resume, &d.last_player) {
                        station_row(g, r, &format!("Resume · {}", last.title), &last.app, lit == Some(row_lit(r)), Some(tk.dim));
                    }
                }
            }
            if let (Some(r), Some(sound)) = (plan.output, &d.sound) {
                let on = lit == Some(row_lit(r));
                let value = if on && view.locked { format!("◂ {} ▸", sound.output) } else { format!("{} ▸", sound.output) };
                if r.w < 140.0 {
                    // Sharing its row: the output alone.
                    station_row(g, r, &value, "", on, None);
                } else {
                    station_row(g, r, "Output", &value, on, Some(tk.soft));
                }
            }
            if let (Some(r), Some(sound)) = (plan.volume, &d.sound) {
                let on = lit == Some(row_lit(r));
                let level = if sound.muted { "muted".to_string() } else { format!("{}%", sound.percent) };
                // Sharing its row, the level alone (the strip says it's held).
                let value = if on && view.locked && r.w > VOL_SHARED { format!("◂ {level} ▸") } else { level };
                // Its needle at the row's end, where there's room for it.
                let words_w = if plan.gauge.is_some() { r.w - 32.0 } else { r.w };
                if on {
                    hot(g, row_lit(r));
                }
                let row = Rect::new(r.x, r.y + (r.h - 18.0) / 2.0, words_w, 18.0);
                let (ink, value_ink) = if on { (tk.hot_ink, tk.hot_ink) } else { (tk.ink, tk.soft) };
                // Sharing its row, a speaker before the level.
                let shared = r.w <= VOL_SHARED;
                if shared {
                    g.icon("volume", r.x + 8.0, r.y + 9.0, 13.0, ink, 1.0);
                } else {
                    words(g, "Volume", ROW, row, ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                let vw = (width(g, &value, ROW) + 2.0).min(if shared { r.w - 18.0 } else { r.w });
                words(g, &fit(g, &value, ROW, vw), ROW, Rect::new(row.right() - vw, row.y, vw, row.h), value_ink, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
                match plan.gauge {
                    Some(gauge) => gauge.face(g, &Metal::of(tk)),
                    None if shared => {}
                    None => segs(g, Rect::new(r.x + 60.0, r.y + 5.0, (r.w - 120.0).max(0.0), 8.0), 16, (f32::from(sound.percent) / 100.0 * 16.0).round() as usize, ind(tk.cool)),
                }
            }
            // No device and no player: Windows' sound settings, a row to press.
            if d.no_sound() {
                let r = empty_row(s);
                station_row(g, r, "Sound settings", "No device", lit == Some(row_lit(r)), Some(tk.dim));
            }
        }
        1 => {
            station_frame(g, s, 3, "DESKTOPS", "面", lit_here, false, m);
            // New stands after the desktops there are; with none heard of,
            // the words say so alone.
            let all = desk_rects(geo, d);
            for (k, at) in all.iter().enumerate() {
                let r = *at;
                // With none heard of, this one stands first, as one desktop.
                if d.desktops.is_empty() && k == 0 {
                    g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.cool, 1.0, 1.0);
                    words(g, "1", Type::mono(20.0), Rect::new(r.x + 6.0, r.y, 18.0, r.h), tk.cool, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    words(g, &fit(g, "One desktop", Type::ui(14.0), r.w - 34.0), Type::ui(14.0), Rect::new(r.x + 30.0, r.y, r.w - 34.0, r.h), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    continue;
                }
                match d.desktops.get(k) {
                    Some(desk) => {
                        let is_lit = lit == Some(r);
                        if is_lit {
                            hot(g, r);
                        } else {
                            g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, if desk.current { tk.cool } else { tk.line_strong }, 1.0, 1.0);
                        }
                        let num_ink = if is_lit {
                            tk.hot_ink
                        } else if desk.current {
                            tk.cool
                        } else {
                            tk.soft
                        };
                        words(g, &format!("{}", k + 1), Type::mono(20.0), Rect::new(r.x + 6.0, r.y, 18.0, r.h), num_ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                        let x = r.x + 30.0;
                        let tw = r.right() - 4.0 - x;
                        let top = r.y + (r.h - 19.0 - 17.0) / 2.0;
                        words(g, &fit(g, &desk.name, Type::ui(14.0), tw), Type::ui(14.0), Rect::new(x, top, tw, 19.0), if is_lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                        let apps = if desk.apps.is_empty() { "Empty".to_string() } else { desk.apps.join(", ") };
                        words(g, &fit(g, &apps, SMALL, tw), SMALL, Rect::new(x, top + 19.0, tw, 17.0), if is_lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    None if lit == Some(r) => {
                        hot(g, r);
                        words(g, "+", Type::mono(20.0), Rect::new(r.x + 6.0, r.y, 18.0, r.h), tk.hot_ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                        words(g, "New", Type::ui(14.0), Rect::new(r.x + 30.0, r.y, r.w - 34.0, r.h), tk.hot_ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    None => {
                        // New, dashed.
                        let mut x = r.x;
                        while x < r.right() {
                            let e = (x + 5.0).min(r.right());
                            g.line((x, r.y + 0.5), (e, r.y + 0.5), tk.line_strong, 1.0, 1.0);
                            g.line((x, r.bottom() - 0.5), (e, r.bottom() - 0.5), tk.line_strong, 1.0, 1.0);
                            x += 9.0;
                        }
                        let mut y = r.y;
                        while y < r.bottom() {
                            let e = (y + 5.0).min(r.bottom());
                            g.line((r.x + 0.5, y), (r.x + 0.5, e), tk.line_strong, 1.0, 1.0);
                            g.line((r.right() - 0.5, y), (r.right() - 0.5, e), tk.line_strong, 1.0, 1.0);
                            y += 9.0;
                        }
                        words(g, "+", Type::mono(20.0), Rect::new(r.x + 6.0, r.y, 18.0, r.h), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                        words(g, "New", Type::ui(14.0), Rect::new(r.x + 30.0, r.y, r.w - 34.0, r.h), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                }
            }
        }
        2 => {
            station_frame(g, s, 4, "INBOX", "信", lit_here, !d.needs.is_empty(), m);
            let rows = notice_rows(s, geo, d);
            for (k, r) in rows.iter().enumerate() {
                let note = &d.notices[k];
                let is_lit = lit == Some(row_lit(*r));
                if is_lit {
                    hot(g, row_lit(*r));
                }
                if rows.len() == 1 && r.h > 30.0 {
                    notice_whole(g, *r, note, is_lit);
                    continue;
                }
                if r.h > 30.0 {
                    // A card: the app small over its words, a rule under it.
                    let y = r.y + ((r.h - 36.0) / 2.0).floor();
                    words(g, &fit(g, &note.app, SMALL, r.w), SMALL, Rect::new(r.x, y, r.w, 16.0), if is_lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    words(g, &fit(g, &note.text, ROW, r.w), ROW, Rect::new(r.x, y + 17.0, r.w, 19.0), if is_lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    if k + 1 < rows.len() {
                        g.line((r.x, r.bottom() + 2.5), (r.right(), r.bottom() + 2.5), tk.line, 1.0, 1.0);
                    }
                    continue;
                }
                let app_w = (width(g, &note.app, ROW) + 2.0).min(r.w * 0.45);
                words(g, &fit(g, &note.app, ROW, app_w), ROW, Rect::new(r.x, r.y, app_w, r.h), if is_lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                let tw = r.w - app_w - 8.0;
                words(g, &fit(g, &note.text, ROW, tw), ROW, Rect::new(r.right() - tw, r.y, tw, r.h), if is_lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
            // An empty Inbox: the clipboard's texts, each copied again with a press.
            for (r, c) in clip_rows(s, d).into_iter().zip(d.inbox_clips()) {
                let is_lit = lit == Some(row_lit(r));
                if is_lit {
                    hot(g, row_lit(r));
                }
                let label = if c.pinned { "Pinned" } else { "Copied" };
                let lw = width(g, label, SMALL) + 2.0;
                words(g, label, SMALL, Rect::new(r.x, r.y, lw, r.h), if is_lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                let tw = r.w - lw - 8.0;
                words(g, &fit(g, &c.text, ROW, tw), ROW, Rect::new(r.right() - tw, r.y, tw, r.h), if is_lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
            // Quiet is a state. Centred in its body, which it fills.
            if d.needs.is_empty() && d.notices.is_empty() && d.clips.is_empty() {
                let dot = ind(tk.good);
                let ww = (width(g, "All clear", ROW).max(width(g, "Nothing needs you", SMALL)) + 2.0).min(b.w - 14.0);
                let (x, y) = ((b.x + (b.w - 14.0 - ww) / 2.0).round(), (b.y + (b.h - 37.0) / 2.0).round().max(b.y));
                mark(g, Rect::new(x + 0.5, y + 5.5, 7.0, 7.0), dot, 1.0, |g| g.circle(x + 4.0, y + 9.0, 3.5, dot, 1.0));
                words(g, "All clear", ROW, Rect::new(x + 14.0, y, ww, 18.0), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                words(g, "Nothing needs you", SMALL, Rect::new(x + 14.0, y + 20.0, ww, 17.0), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            }
        }
        _ => {
            station_frame(g, s, 5, "LINKS", "接", lit_here, false, m);
            let plan = links_plan(geo, view).unwrap_or_default();
            let on = |r: Rect| lit == Some(row_lit(r));
            if let (Some(r), Some(p)) = (plan.power, d.power) {
                let state = if p.charging { "charging" } else { "on battery" };
                let left = match p.minutes.filter(|_| !p.charging) {
                    Some(m) => format!("{}% · {} h {:02} left", p.percent, m / 60, m % 60),
                    None => format!("{}%", p.percent),
                };
                station_row(g, r, &format!("Power · {state}"), &left, on(r), None);
                if let Some(bar) = plan.power_bar {
                    segs(g, bar, 16, (f32::from(p.percent) / 100.0 * 16.0).round() as usize, ind(tk.good));
                }
            }
            // The radar standing for a device, lit under it.
            let radar_lit = plan.radar_spot.is_some_and(|r| lit == Some(r));
            if let (Some(r), true) = (plan.radar_spot, radar_lit) {
                hot(g, r);
            }
            if let Some(ins) = &plan.ins {
                let metal = Metal::of(tk);
                if let Some(bat) = &ins.bat {
                    bat.face(g, &metal);
                }
                if let Some((c, r)) = ins.radar {
                    mech::radar_face(g, &metal, c, r);
                    // A blip for each device connected, its battery the nearer
                    // the middle the lower it is.
                    for (k, bt) in d.bluetooth.iter().take(6).enumerate() {
                        let a = (-40.0 + 110.0 * k as f32).to_radians();
                        let dist = r * bt.battery.map_or(0.62, |p| 0.3 + 0.6 * f32::from(p.min(100)) / 100.0);
                        let (x, y) = (c.0 + dist * a.cos(), c.1 + dist * a.sin());
                        let blip = ind(tk.accent);
                        mark(g, Rect::new(x - 2.5, y - 2.5, 5.0, 5.0), blip, 1.0, |g| g.circle(x, y, 2.4, blip, 1.0));
                    }
                }
                for (k, (at, name)) in ins.labels.iter().enumerate() {
                    // A device's own name in the small face and readable ink,
                    // else the gauge's.
                    let gauge = name == "BAT" || name == "LINK";
                    let ink = if radar_lit && k + 1 == ins.labels.len() { tk.hot_ink } else if gauge { tk.dim } else { tk.soft };
                    let face = if gauge { Type::mono(10.0).spaced(0.2) } else { Type::ui(12.0) };
                    let at = if gauge { *at } else { Rect::new(at.x - 6.0, at.y - 2.0, at.w + 12.0, at.h + 4.0) };
                    words(g, &fit(g, name, face, at.w), face, at, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
            }
            if let (Some(r), Some(net)) = (plan.wifi, &d.network) {
                let lit_row = on(r);
                if lit_row {
                    hot(g, row_lit(r));
                }
                station_row(g, Rect::new(r.x, r.y, r.w - 30.0, 18.0), &format!("Wi-Fi · {}", net.name), "", lit_row, None);
                let bars = Rect::new(r.right() - 22.0, r.y + 2.0, 22.0, 14.0);
                let ink = if lit_row { tk.hot_ink } else { tk.ink };
                for k in 0..4u8 {
                    let h = bars.h * [0.3, 0.55, 0.8, 1.0][k as usize];
                    let bar = Rect::new(bars.x + f32::from(k) * 6.0, bars.bottom() - h, 4.0, h);
                    if k < net.bars {
                        mark(g, bar, ink, 1.0, |g| g.fill_round(d2d(bar), 0.0, ink, 1.0));
                    } else {
                        g.fill_round(d2d(bar), 0.0, ink, 0.25);
                    }
                }
            }
            for (bt, r) in d.bluetooth.iter().zip(&plan.bt) {
                let said = bt.battery.map_or_else(|| "Bluetooth".to_string(), |p| format!("Bluetooth · {p}%"));
                station_row(g, *r, &bt.name, &said, on(*r), Some(tk.dim));
            }
            // With the system and the dial both off in Start's sides (or
            // nothing heard yet), the station says so rather than standing empty.
            // Nothing linked: Windows' Bluetooth & devices, a row to press.
            if asleep(3, d) {
                let r = empty_row(s);
                station_row(g, r, "Bluetooth & devices", "", lit == Some(row_lit(r)), None);
            }
            // The dial and its profile (Profile(next) isn't built: the engine
            // has no switch; the profile follows the app in front).
            if let (Some(r), Some(dial)) = (plan.dial, &d.dial) {
                let lit_row = on(r);
                if lit_row {
                    hot(g, row_lit(r));
                }
                let state = if dial.linked { "linked" } else { "not linked" };
                station_row(g, Rect::new(r.x + 12.0, r.y, r.w - 12.0, 18.0), &format!("Dial · {state}"), &dial.on().unwrap_or_default(), lit_row, Some(tk.dim));
                let dot = if lit_row { tk.hot_ink } else { ind(if dial.linked { tk.good } else { tk.dim }) };
                mark(g, Rect::new(r.x + 0.5, r.y + 5.5, 7.0, 7.0), dot, 1.0, |g| g.circle(r.x + 4.0, r.y + 9.0, 3.5, dot, 1.0));
            }
        }
    }
}

/// Words on a `fill` of the theme's: its screen colour or its ink, whichever
/// reads better there, and black or white when neither reads well enough
/// (a light theme's pale green button is pale under pale words).
pub(crate) fn ink_on(g: &Gfx, fill: u32) -> u32 {
    use nightsky_theme::{contrast, readable_on};
    let tk = &g.theme;
    let best = if contrast(tk.screen, fill) >= contrast(tk.ink, fill) { tk.screen } else { tk.ink };
    if contrast(best, fill) >= 4.5 { best } else { readable_on(fill) }
}

/// The call box on station 04: who needs you, and its buttons.
fn call(g: &Gfx, c: Rect, d: &StartData, lit: Option<Rect>) {
    let tk = &g.theme;
    let Some(n) = d.needs.first() else { return };
    g.fill_round(d2d(c), 0.0, tk.screen, 1.0);
    g.fill_round(d2d(c), 0.0, tk.accent, 0.14);
    g.stroke_round(rect(c.x + 1.0, c.y + 1.0, c.w - 2.0, c.h - 2.0), 0.0, tk.accent, 1.0, 2.0);
    let head = Type::mono(13.0).weight(700).spaced(0.1);
    // Who it is comes first: the app's name takes what room is left beside
    // it, and goes when that's too little to read.
    let title_w = width(g, &n.title.to_uppercase(), head) + 2.0;
    let left = c.w - 16.0 - title_w - 6.0;
    let from_w = if n.detail.is_empty() { 0.0 } else { (width(g, &n.detail, SMALL) + 2.0).min(left) };
    let from = if from_w >= 40.0 { n.detail.clone() } else { String::new() };
    let from_w = if from.is_empty() { 0.0 } else { from_w };
    let hw = c.w - 16.0 - if from.is_empty() { 0.0 } else { from_w + 6.0 };
    words(g, &fit(g, &n.title.to_uppercase(), head, hw), head, Rect::new(c.x + 8.0, c.y + 4.0, hw, 19.0), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    words(g, &fit(g, &from, SMALL, from_w), SMALL, Rect::new(c.right() - 8.0 - from_w, c.y + 4.0, from_w, 19.0), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
    for (j, (label, _)) in n.actions.iter().enumerate().take(2) {
        let r = call_button(c, j);
        let is_lit = lit == Some(r);
        if is_lit {
            hot(g, r);
        } else if j == 0 {
            g.fill_round(d2d(r), 0.0, tk.good, 1.0);
        } else {
            g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
        }
        let ink = if is_lit {
            tk.hot_ink
        } else if j == 0 {
            ink_on(g, tk.good)
        } else {
            tk.ink
        };
        words(g, &fit(g, label, SMALL, r.w - 6.0), SMALL, r, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    }
}

fn rail(g: &Gfx, r: Rect) {
    let tk = &g.theme;
    let mut y = r.bottom();
    // Accent blocks with darker gaps, counted up from the dock.
    while y > r.y {
        let top = (y - 26.0).max(r.y);
        g.fill_round(rect(r.x, top, r.w, y - top), 0.0, tk.accent, 1.0);
        let gap = (top - 4.0).max(r.y);
        g.fill_round(rect(r.x, gap, r.w, top - gap), 0.0, tk.accent, 0.4);
        y = gap;
    }
}

/// The crown's plate, the weather's glyph before the clock, and the bezel's
/// face (the lamp is its own part).
fn crown(g: &Gfx, geo: &Geo, b: &SheetBox, icon: Option<&str>) {
    let c = geo.crown;
    form::plate(g, b.form, rect(c.x, c.y, c.w, c.h), 1.0);
    if let Some(icon) = icon {
        let at = crown_icon(geo, b.form);
        g.icon(icon, at.x + at.w / 2.0, at.y + at.h / 2.0, 16.0, g.theme.soft, 1.0);
    }
    if geo.modular {
        let (centre, r) = bezel_at(geo, b.form);
        mech::bezel_face(g, &Metal::of(&g.theme), centre, r + 1.5);
    }
}

/// The crown's lamp: a lit dot and "ALL CLEAR" while nothing needs
/// you; the accent tag and "1 NEEDS YOU" while something does.
fn crown_lamp(g: &Gfx, r: Rect, needs: usize, lit: bool) {
    let tk = &g.theme;
    let face = Type::mono(12.0).weight(700).spaced(0.12);
    if needs > 0 {
        let said = format!("{needs} NEEDS YOU");
        tag(g, r, &fit(g, &said, face, r.w - 6.0), face);
        return;
    }
    // Legible on the crown's well, where it stands. Out until the lock-on.
    let dot = legible(if lit { tk.good } else { tk.dim }, crown_well(g));
    mark(g, Rect::new(r.x + 1.0, r.y + 5.0, 10.0, 10.0), dot, 1.0, |g| g.circle(r.x + 6.0, r.y + 10.0, 4.5, dot, 1.0));
    words(g, "ALL CLEAR", face, Rect::new(r.x + 16.0, r.y, r.w - 16.0, r.h), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// The crawl's picture: its words once round, and on again for as far as
/// its window shows, so it can scroll round without a seam.
fn crawl(g: &Gfx, at: Rect, text: &str, lap: f32) {
    let face = Type::mono(13.0).spaced(0.1);
    let mut x = at.x;
    while x < at.right() {
        words(g, text, face, Rect::new(x, at.y, lap + 1.0, at.h), g.theme.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        x += lap;
    }
}

/// The crown's well colour: its screen over the plate's shade.
fn crown_well(g: &Gfx) -> u32 {
    let tk = &g.theme;
    let s = super::super::super::kit::surface(g, tk.island_material, tk.island_solid, tk.island_strength);
    nightsky_theme::over(tk.screen, if s.blurred { tk.screen_opacity } else { 1.0 }, tk.plate_shade)
}

/// The crawl's soft ends: the crown's well colour, fading in over
/// [`CRAWL_FADE`] at each end of its window, so the words go out softly
/// by the tag and the clock instead of a cut sliver of a letter.
fn crawl_edges(g: &Gfx, at: Rect) {
    let well = crown_well(g);
    let fade = CRAWL_FADE.min(at.w / 2.0);
    let left = Rect::new(at.x, at.y, fade, at.h);
    g.fill_linear(d2d(left), (left.x, left.y), (left.right(), left.y), &[(0.0, well, 1.0), (1.0, well, 0.0)]);
    let right = Rect::new(at.right() - fade, at.y, fade, at.h);
    g.fill_linear(d2d(right), (right.x, right.y), (right.right(), right.y), &[(0.0, well, 0.0), (1.0, well, 1.0)]);
}

/// A corner of the cursor: two short bars in the signal colour.
fn corner(g: &Gfx, r: Rect, k: usize) {
    let (left, top) = (k.is_multiple_of(2), k < 2);
    let x = if left { r.x } else { r.right() - 3.0 };
    let y = if top { r.y } else { r.bottom() - 3.0 };
    let tk = &g.theme;
    g.fill_round(rect(r.x, y, 14.0, 3.0), 0.0, tk.signal, 1.0);
    g.fill_round(rect(x, r.y, 3.0, 14.0), 0.0, tk.signal, 1.0);
}

/// Each corner's train: which corner, and its gears from C out.
type Trains = Vec<(usize, Vec<Gear>)>;

/// The trains as planned, for the geometry they were planned for, in the
/// whole process: the plan searches (about 340 ms the first time, on the
/// build PC), and idle life asks every frame.
static PLANNED: std::sync::Mutex<Vec<(Vec<u32>, Trains)>> = std::sync::Mutex::new(Vec::new());
/// The geometries being planned now, on threads of their own.
static PLANNING: std::sync::Mutex<Vec<Vec<u32>>> = std::sync::Mutex::new(Vec::new());
/// How many plans have been made: Start draws again when it changes.
static PLANS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The window to wake when a plan is made (Start's), so it draws it.
static PLAN_WAKE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

thread_local! {
    /// Plans not yet made are made on a thread of their own, never on the
    /// way to a frame: the trains show once theirs is made. The tests plan
    /// at once (and a test of the cold open sets this as Start has it).
    static PLAN_LATER: Cell<bool> = const { Cell::new(!cfg!(test)) };
}

/// How many plans have been made so far.
pub(crate) fn plans_made() -> u32 {
    PLANS.load(std::sync::atomic::Ordering::Acquire)
}

/// The window woken when a plan is made.
pub(crate) fn wake_on_plans(hwnd: isize) {
    PLAN_WAKE.store(hwnd, std::sync::atomic::Ordering::Relaxed);
}

/// For the tests: plans made on a thread of their own, as Start has them.
#[cfg(test)]
pub(crate) fn plan_later(on: bool) {
    PLAN_LATER.with(|p| p.set(on));
}

/// The pairs for `room`, C on the pylons `pylons` in the band from `top`
/// (the main screen's foot) to `foot` (the stations' tops): the search.
fn plan(room: &mech::Room, (top, foot): (f32, f32), pylons: [f32; 2]) -> Trains {
    (0..=4)
        .map(|k| top + (foot - top) * k as f32 / 8.0)
        .filter_map(|cy| mech::plan_trains([(pylons[0], cy), (pylons[1], cy)], [room, room]))
        .max_by(|a, b| a[0].len().cmp(&b[0].len()).then(a[0][0].tip().total_cmp(&b[0][0].tip())))
        .map_or_else(Vec::new, |[l, r]| vec![(0, l), (1, r)])
}

/// Keeps a plan made for `key`: a few dozen geometries (each screen, scale
/// and dock the sheet has stood on), each a few gears, so none is planned twice.
fn keep_plan(key: Vec<u32>, plan: Trains) {
    let mut planned = PLANNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if planned.len() >= 64 {
        planned.remove(0);
    }
    planned.push((key, plan));
}

/// Each corner's pair where the main screen stands over both pylons (few, and
/// large): C on the pylon in the band between the main screen's foot and the
/// stations, I meshed with it toward the corner, the largest pair both corners
/// hold alike: never over a station (its header strip included), and no gear
/// more than half behind the main screen, its collars or a wing. The left
/// corner, then the right. None on a narrow slab.
fn trains(g: &Geo) -> Vec<(usize, Vec<Gear>)> {
    let under = |px: f32| px - PYLON_W / 2.0 > g.main.x && px + PYLON_W / 2.0 < g.main.right();
    if !g.modular || !g.pylons.iter().all(|&px| under(px)) {
        return Vec::new();
    }
    let key: Vec<u32> = [g.w, g.main.x, g.main.y, g.main.w, g.main.h, g.floor_top, g.pylons[0], g.pylons[1]]
        .into_iter()
        .chain(g.scaled.iter().flatten().flat_map(|(r, _)| [r.x, r.y, r.w, r.h]))
        .map(f32::to_bits)
        .collect();
    if let Some(found) = PLANNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(k, _)| *k == key).map(|(_, t)| t.clone()) {
        return found;
    }
    let wings: Vec<Rect> = g.scaled[..2].iter().flatten().map(|(r, _)| *r).collect();
    let keep_out: Vec<Rect> = g.scaled[2..].iter().flatten().map(|(r, _)| *r).collect();
    let collars: Vec<Rect> = g.pylons.iter().map(|&px| Rect::new(px - 15.0, g.main.bottom() - 8.0, 30.0, 14.0)).collect();
    let room = mech::Room { over: [g.main].into_iter().chain(wings).chain(collars).collect(), keep_out, sheet_w: g.w };
    // C as high in the band as lets it be biggest: from the main screen's
    // foot (half behind it) down to the band's middle.
    let band = (g.main.bottom(), g.floor_top);
    let pylons = g.pylons;
    if PLAN_LATER.with(Cell::get) {
        // Not on the way to a frame: on a thread of its own, once a geometry.
        // Until it's made there are no gears (nor their bolts);
        // then Start, woken, draws them.
        let mut planning = PLANNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !planning.contains(&key) {
            planning.push(key.clone());
            let spawned = std::thread::Builder::new().name("nightsky-start-trains".into()).spawn(move || {
                let made = plan(&room, band, pylons);
                keep_plan(key.clone(), made);
                PLANNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|k| *k != key);
                PLANS.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                let wake = PLAN_WAKE.load(std::sync::atomic::Ordering::Relaxed);
                if wake != 0 {
                    // SAFETY: a message to Start's own window; a stale handle only fails.
                    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(wake as *mut _)), windows::Win32::UI::WindowsAndMessaging::WM_NULL, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)) };
                }
            });
            if spawned.is_err() {
                planning.pop();
            }
        }
        return Vec::new();
    }
    let made = plan(&room, band, pylons);
    keep_plan(key, made.clone());
    made
}

/// The bolts on the main screen's collars, where the trains stand: the
/// left's outer and inner, the right's inner and outer.
fn bolts(g: &Geo) -> Vec<mech::Bolt> {
    if trains(g).is_empty() {
        return Vec::new();
    }
    let y = g.main.bottom() - 1.0;
    let [l, r] = g.pylons;
    [l - 8.0, l + 8.0, r - 8.0, r + 8.0].into_iter().map(|x| mech::Bolt { centre: (x, y) }).collect()
}

/// The wings' pistons: each from the main screen's side to the wing's inner
/// edge, at 0.28 and 0.72 of the wing's height, in the gap between them; laid
/// out for the wing's distance, since the wing holds them and draws them
/// smaller about its corner. None where the gap is too narrow for a barrel and
/// a rod.
fn pistons(g: &Geo) -> Vec<(usize, usize, mech::Piston, Rect)> {
    let mut out = Vec::new();
    for (k, scaled) in g.scaled[..2].iter().enumerate() {
        let Some((w, scale)) = *scaled else { continue };
        let (main_x, wing_x) = if k == 0 { (g.main.x, w.right()) } else { (g.main.right(), w.x) };
        if (main_x - wing_x).abs() < 24.0 {
            continue;
        }
        for (n, share) in [0.28f32, 0.72].into_iter().enumerate() {
            let y = (w.y + w.h * share).round();
            let p = mech::Piston { from: (main_x, y), to: (wing_x, y), thick: 9.0 };
            let at = p.rect();
            // Drawn at `scale` about the wing's corner: laid out so it lands here.
            let laid_at = Rect::new(w.x + (at.x - w.x) / scale, w.y + (at.y - w.y) / scale, at.w / scale, at.h / scale);
            out.push((k, n, p, laid_at));
        }
    }
    out
}

/// The drive trains on sheet `b`, for the tests.
#[cfg(test)]
pub(crate) fn trains_on(b: &SheetBox) -> Vec<(usize, Vec<Gear>)> {
    trains(&geo(b))
}

/// Where the cursor's corners stand round `r`, each a 14 × 14 box.
fn corner_rects(r: Rect) -> [Rect; 4] {
    let (l, t, rt, b) = (r.x - 5.0, r.y - 5.0, r.right() + 5.0 - 14.0, r.bottom() + 5.0 - 14.0);
    [Rect::new(l, t, 14.0, 14.0), Rect::new(rt, t, 14.0, 14.0), Rect::new(l, b, 14.0, 14.0), Rect::new(rt, b, 14.0, 14.0)]
}

/// Every spot that does something, where it's laid out (in a wing or a
/// station, at 1/scale): the top hit, the tiles, the pins, then the sides;
/// and how many pins show.
fn spots_of(g: &Geo, s: &Screen, view: &View) -> (Vec<(Spot, Rect)>, usize) {
    let mut spots = Vec::new();
    if !view.rows.is_empty() {
        spots.push((Spot { group: Group::Centre, at: 0 }, s.hit));
    }
    spots.extend(s.tiles.iter().enumerate().map(|(k, r)| (Spot { group: Group::Centre, at: k + 1 }, *r)));
    // The pins follow the rows shown.
    let from = spots.len();
    let pins = s.pins.map_or(0, |_| view.side.data.pins.len().min(PINS));
    spots.extend(s.pins.iter().flat_map(|r| (0..pins).map(move |k| (Spot { group: Group::Centre, at: from + k }, pin_spot(*r, k, pins)))));
    spots.extend(side_spots(g, view));
    (spots, pins)
}

/// The modules for `view`, back to front. The station or wing the highlight is
/// in stands forward; station 04 stands forward for a call. The cursor rides in
/// the module its spot is on.
fn deck_modules(g: &Geo, b: &SheetBox, view: &View) -> Vec<Module> {
    let d = &view.side.data;
    let s = screen(g, !d.needs.is_empty(), view.rows.len(), d.pins.len().min(PINS));
    let (spots, _) = spots_of(g, &s, view);
    let on = |spot: Spot| spots.iter().find(|(p, _)| *p == spot).map(|(_, r)| holder(g, *r));
    let lit = view.lit_side().and_then(on);
    let cursor = on(view.spot);
    let stance = |id: ModId| {
        if id == STATION_MODS[2] && !d.needs.is_empty() {
            Stance::Call
        } else if Some(id) == lit {
            Stance::Forward
        } else {
            Stance::Rest
        }
    };
    let frame = rig::frame(b);
    let drawn = |i: usize| g.scaled[i].map_or(Rect::default(), |(r, _)| r);
    let mut mods = Vec::new();
    for n in 0..4 {
        let mut parts = vec![STATIONS[n], LAMPS[n]];
        if n == 2 {
            parts.push(CALL);
        }
        if n == 3 {
            parts.push(WIFI_ACT);
        }
        mods.push(Module::new(n as u8, drawn(2 + n), Tier::Station, Material::Console).cut([10.0, 10.0, 0.0, 0.0], b.form).holding(parts));
    }
    // Each wing's outer top corner is cut, so they point outward.
    mods.push(Module::new(WING_MODS[0].0, drawn(0), Tier::Wing, Material::Frost).cut([20.0, 0.0, 0.0, 0.0], b.form).holding([WING_L, SHEENS[0], GLOW_ACT]));
    mods.push(Module::new(WING_MODS[1].0, drawn(1), Tier::Wing, Material::Frost).cut([0.0, 20.0, 0.0, 0.0], b.form).holding([WING_R, SHEENS[1]]));
    mods.push(
        Module::new(MAIN_MOD.0, g.main, Tier::Main, Material::Screen)
            .cut([16.0, 16.0, 0.0, 0.0], b.form)
            .holding([HEADER, BAND, PartId::Line, PartId::Caret, PartId::Results, TILES, STRIP, PINS_ROW, SCANLINES])
            .holding(CLAMPS)
            .holding([SCAN_ACT])
            .holding(PULSES),
    );
    mods.push(Module::new(CROWN_MOD.0, g.crown, Tier::Crown, Material::Island).cut([0.0, 0.0, 12.0, 12.0], b.form).holding([PartId::Crown, CRAWL, CRAWL_EDGES, TIME, CROWN_LAMP]));
    // The restraints: the main screen holds its bolts, each wing its pistons;
    // System and Now their needles, the crown its rings.
    for m in &mut mods {
        if m.id == MAIN_MOD {
            m.parts.extend(BOLTS);
        } else if let Some(k) = WING_MODS.iter().position(|w| *w == m.id) {
            m.parts.extend(PISTONS[k]);
        } else if m.id == STATION_MODS[3] {
            m.parts.push(NEEDLES[0]);
        } else if m.id == STATION_MODS[0] {
            m.parts.extend(&NEEDLES[1..]);
        } else if m.id == CROWN_MOD {
            m.parts.extend(RINGS);
        }
    }
    // An act's own parts, held by their module while it plays.
    let breathing = pistons(g).first().map(|(k, ..)| WING_MODS[*k]);
    for m in &mut mods {
        if view.act == Some(ACT_RADAR) && m.id == STATION_MODS[3] {
            m.parts.push(RADAR_SWEEP);
        }
        if view.act == Some(ACT_PISTON) && Some(m.id) == breathing {
            m.parts.push(PISTON_BREATH);
        }
    }
    let mut riding: Vec<(PartId, ModId)> = Vec::new();
    // A flipping read-out's leaves ride the module that holds it.
    for (id, _) in &view.flips {
        let m = match *id {
            FLAP_CLOCK => CROWN_MOD,
            FLAP_COUNTDOWN | FLAP_COPY => WING_MODS[0],
            FLAP_COUNT => MAIN_MOD,
            _ => continue,
        };
        riding.extend((0..8).flat_map(|n| [flap_leaf(*id, n, false), flap_leaf(*id, n, true)]).map(|leaf| (leaf, m)));
    }
    // Run's parts ride the main screen.
    if view.run.is_some() {
        riding.extend(RUN_LINES.iter().chain(&[RUN_RAIL, RUN_TILE, RUN_IMPACT]).map(|&id| (id, MAIN_MOD)));
    }
    mods.into_iter()
        .map(|m| {
            let m = Module { stance: stance(m.id), ..m }.framed(frame);
            let leaves: Vec<PartId> = riding.iter().filter(|(_, at)| *at == m.id).map(|(id, _)| *id).collect();
            let m = m.ridden_by(leaves);
            // The cursor rides its module, frontmost (what stands forward is
            // never covered).
            if cursor == Some(m.id) { m.ridden_by(CURSOR) } else { m }
        })
        .collect()
}

/// Flight Deck's rig: the pylons up from the dock's ends between the stations
/// to the main screen's foot, in front of the stations, with collars gripping
/// the stations' edges, and clamps where they hold the main screen. Tracers run
/// up the pylons; a leader runs from the main screen to each station standing
/// forward.
fn deck_rig(g: &Geo, b: &SheetBox, mods: &[Module]) -> Rig {
    // The rig only joins modules: no posts at the sheet's far edges, no beam
    // across it, no hangers; the pylons from the dock to the main screen's
    // foot, their collars, and the clamps it stands on.
    let _ = b;
    let h = g.dock.y;
    let mut pieces = Vec::new();
    let mut tracers = Vec::new();
    let (main, sy) = (g.main, g.floor_top);
    let sh = g.scaled[2].map_or(0.0, |(r, _)| r.h);
    let front = |n: u8| RigId { at: STATION_MODS[3], over: true, n };
    for (k, &px) in g.pylons.iter().enumerate() {
        // Up to behind the main screen's foot where it stands over them; else a stub between the stations.
        let under = px - PYLON_W / 2.0 > main.x && px + PYLON_W / 2.0 < main.right();
        let top = if under { main.bottom() - 24.0 } else { sy - 12.0 };
        let k8 = k as u8;
        pieces.push(Piece::new(front(3 * k8), Rect::new(px - PYLON_W / 2.0, top, PYLON_W, h - top), RigKind::Bar).riding(Ride::Still));
        for (j, y) in [sy + 30.0, sy + sh - 40.0].into_iter().enumerate() {
            pieces.push(Piece::new(front(3 * k8 + 1 + j as u8), Rect::new(px - 13.0, y, 26.0, 10.0), RigKind::Collar).riding(Ride::Still));
        }
        if under {
            // Held by the main screen (`CLAMPS`): its group carries them
            // through the boot, a stance and parallax, under its words.
            pieces.push(Piece::new(RigId { at: MAIN_MOD, over: true, n: k8 }, Rect::new(px - 15.0, main.bottom() - 8.0, 30.0, 14.0), RigKind::Collar).riding(Ride::Still));
            tracers.push(Route::new(&[(px, h), (px, main.bottom())]));
        }
    }
    // A lit line through the gap to each station standing forward: straight
    // down where the main screen stands over it, else round its foot's corner
    // under the wing's foot.
    let mut leaders = Vec::new();
    let mut first = 0u8;
    for m in mods.iter().filter(|m| STATION_MODS.contains(&m.id) && m.stance != Stance::Rest) {
        let s = m.rect;
        let (l, r) = (s.x.max(main.x + 20.0), s.right().min(main.right() - 20.0));
        let route = if l < r {
            let x = ((l + r) / 2.0).round();
            Route::new(&[(x, main.bottom()), (x, s.y)])
        } else {
            let x0 = if s.right() <= main.x + 20.0 { main.x + 20.0 } else { main.right() - 20.0 };
            let mid = (sy - 8.0).round();
            let sx = (s.x + s.w / 2.0).round();
            Route::new(&[(x0, main.bottom()), (x0, mid), (sx, mid), (sx, s.y)])
        };
        leaders.push(Leader { route, first, warn: m.stance == Stance::Call, from: Some(MAIN_MOD), to: Some(m.id) });
        first += route.points().len() as u8 - 1;
    }
    Rig { pieces, leaders, tracers }
}

/// Flight Deck's acts, one at a time while it rests: a station's lamp dips, a
/// sheen passes across a wing, a pulse of power climbs a pylon. And the
/// machine's: the shaft ticks a tooth, the radar sweeps, a piston breathes, a
/// ring blips.
fn deck_acts(g: &Geo, mods: &[Module], rig: &Rig, view: &View, form: nightsky_theme::Form) -> Vec<Act> {
    let mut acts = machine_acts(g, view, form);
    let d = &view.side.data;
    let s = screen(g, !d.needs.is_empty(), view.rows.len(), d.pins.len().min(PINS));
    // The scan band runs down under the main screen's words, at under 5%.
    let r = sweep(g, &s);
    let travel = r.h - scan_h(r);
    if travel > 24.0 {
        let cues = vec![
            Cue::new(SCAN_ACT, Look::default(), Look { dy: travel, ..Look::default() }, SWEEP),
            Cue::new(SCAN_ACT, Look::faded(0.0), Look::default(), SLIDE),
            Cue::new(SCAN_ACT, Look::default(), Look::faded(0.0), CONTENT).after(1700.0),
        ];
        acts.push(Act { module: MAIN_MOD, cues, ms: 2200.0, area: r, under_words: true, lends: None, shaft: 0 });
    }
    // Station 05's Wi-Fi bars light in turn, left to right.
    if let Some(bars) = wifi_bars(g, view) {
        let cues = vec![
            Cue::new(WIFI_ACT, Look { clip: (0.0, 0.0, bars.w, 0.0), ..Look::default() }, Look::default(), SLIDE),
            Cue::new(WIFI_ACT, Look::default(), Look::faded(0.0), CONTENT).after(220.0),
        ];
        acts.push(Act { module: STATION_MODS[3], cues, ms: 400.0, area: drawn_of(g, bars), under_words: false, lends: None, shaft: 0 });
    }
    // The countdown's glow breathes once, while a focus timer runs.
    if let (Some(w), true) = (g.wing_l, focus_timers(d).0.is_some()) {
        let cues = vec![Cue::new(GLOW_ACT, Look::faded(0.0), Look::default(), CONTENT), Cue::new(GLOW_ACT, Look::default(), Look::faded(0.0), CONTENT).after(450.0)];
        acts.push(Act { module: WING_MODS[0], cues, ms: 900.0, area: drawn_of(g, countdown(w, g, d)), under_words: false, lends: None, shaft: 0 });
    }
    for n in 0..4 {
        if let Some(r) = lamp_rect(g, n) {
            let dip = vec![Cue::new(LAMPS[n], Look::faded(0.35), Look::default(), CONTENT)];
            acts.push(Act { module: STATION_MODS[n], cues: dip, ms: 280.0, area: drawn_of(g, r), under_words: false, lends: None, shaft: 0 });
        }
    }
    for (k, id) in WING_MODS.into_iter().enumerate() {
        let Some(wing) = mods.iter().find(|m| m.id == id) else { continue };
        let travel = wing.layout().w - 56.0;
        let sheen = vec![
            Cue::new(SHEENS[k], Look::faded(0.0), Look { dx: travel, ..Look::default() }, CONTENT),
            Cue::new(SHEENS[k], Look::faded(0.0), Look::default(), SLIDE),
            Cue::new(SHEENS[k], Look::default(), Look::faded(0.0), CONTENT).after(520.0),
        ];
        acts.push(Act { module: id, cues: sheen, ms: 1000.0, area: wing.rect, under_words: false, lends: None, shaft: 0 });
    }
    // Up the first pylon that holds the main screen.
    if let Some((t, route)) = rig.tracers.iter().enumerate().find(|(_, r)| r.points().len() == 2) {
        let pts = route.points();
        let area = Rect::new(pts[0].0 - rig::TRACER / 2.0, pts[1].1, rig::TRACER, pts[0].1 - pts[1].1);
        acts.push(Act { module: MAIN_MOD, cues: vec![Cue::new(PartId::Tracer(t as u8), Look::default(), Look::default(), SLIDE).along(*route)], ms: 520.0, area, under_words: false, lends: None, shaft: 0 });
    }
    acts
}

/// The machine's idle acts, each where its parts are.
fn machine_acts(g: &Geo, view: &View, form: nightsky_theme::Form) -> Vec<Act> {
    let mut acts = Vec::new();
    let union = |rs: &mut dyn Iterator<Item = Rect>| {
        rs.reduce(|a, r| {
            let (x, y) = (a.x.min(r.x), a.y.min(r.y));
            Rect::new(x, y, a.right().max(r.right()) - x, a.bottom().max(r.bottom()) - y)
        })
    };
    // The shaft ticks one tooth: the whole train (and the dock's drive gear
    // and pawl) as a dial click turns it, without the reticle.
    let trains = trains(g);
    if let Some(area) = union(&mut trains.iter().flat_map(|(_, gears)| gears.iter().map(Gear::rect))) {
        let mut cues = Vec::new();
        for (corner, gears) in &trains {
            for (n, gear) in gears.iter().enumerate() {
                cues.push(Cue::new(TRAIN[*corner][n], Look::turned(-gear.rate), Look::default(), DETENT));
                if n == 0 {
                    cues.push(Cue::new(TIPS[*corner], Look::turned(-gear.rate), Look::default(), DETENT));
                }
            }
        }
        acts.push(Act { module: MAIN_MOD, cues, ms: 420.0, area, under_words: false, lends: None, shaft: 1 });
    }
    // The radar sweeps once round System's LINK face, fading at its end.
    if let Some((c, r)) = instruments(g, view).and_then(|ins| ins.radar) {
        let cues = vec![
            Cue::new(RADAR_SWEEP, Look::faded(0.0), Look::default(), CONTENT).light(),
            Cue::new(RADAR_SWEEP, Look::default(), Look::turned(360.0), SWEEP_TURN).light(),
            Cue::new(RADAR_SWEEP, Look::default(), Look::faded(0.0), CONTENT).after(950.0).light(),
        ];
        let area = drawn_of(g, Rect::new(c.0 - r, c.1 - r, 2.0 * r, 2.0 * r));
        acts.push(Act { module: STATION_MODS[3], cues, ms: 1300.0, area, under_words: false, lends: Some(ACT_RADAR), shaft: 0 });
    }
    // One wing piston breathes: its stage joint out 2 DIPs and back on
    // twos, its seal lit; the wing never moves.
    if let Some((k, _, piston, _)) = pistons(g).first().copied() {
        let cues = vec![
            Cue::new(PISTON_BREATH, Look::faded(0.0), Look::default(), CONTENT),
            Cue::new(PISTON_BREATH, Look::default(), Look::faded(0.0), CONTENT).after(500.0),
        ];
        acts.push(Act { module: WING_MODS[k], cues, ms: 830.0, area: piston.rect(), under_words: false, lends: Some(ACT_PISTON), shaft: 0 });
    }
    // The bezel's rings blip no more: they're the one clock's hands.
    let _ = form;
    acts
}

impl Style for Deck {
    fn fit(&self, b: &SheetBox, view: &View) -> SheetBox {
        fitted(b, view)
    }

    fn layout(&self, b: &SheetBox, view: &View) -> Layout {
        let g = geo(b);
        let s = screen(&g, !view.side.data.needs.is_empty(), view.rows.len(), view.side.data.pins.len().min(PINS));
        let (spots, pins) = spots_of(&g, &s, view);
        // Where each lights and the pointer finds it: as drawn.
        let spots = spots.into_iter().map(|(p, r)| (p, drawn_of(&g, r))).collect();
        let mut regions = vec![("crown", corners(g.crown)), ("main", corners(g.main))];
        if g.modular {
            for (name, i) in [("wing left", 0), ("wing right", 1), ("station 02", 2), ("station 03", 3), ("station 04", 4), ("station 05", 5)] {
                regions.extend(g.scaled[i].map(|(r, _)| (name, corners(r))));
            }
        } else {
            regions.extend(g.wing_l.map(|w| ("wing left", corners(w))));
            regions.extend(g.wing_r.map(|w| ("wing right", corners(w))));
            for (n, name) in ["station 02", "station 03", "station 04", "station 05"].into_iter().enumerate() {
                regions.extend(g.stations[n].map(|s| (name, corners(s))));
            }
            regions.push(("rail left", corners(g.rails[0])));
            regions.push(("rail right", corners(g.rails[1])));
        }
        Layout { line: s.line, spots, regions, tall: g.tall, pins }
    }

    fn modules(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Module> {
        let _ = lay;
        let g = geo(b);
        if g.modular { deck_modules(&g, b, view) } else { vec![Module::whole(b)] }
    }

    fn rig(&self, b: &SheetBox, view: &View, lay: &Layout) -> Rig {
        let _ = lay;
        let g = geo(b);
        if g.modular { deck_rig(&g, b, &deck_modules(&g, b, view)) } else { Rig::default() }
    }

    fn acts(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Act> {
        let g = geo(b);
        if !g.modular {
            return Vec::new();
        }
        let mods = deck_modules(&g, b, view);
        deck_acts(&g, &mods, &self.rig(b, view, lay), view, b.form)
    }

    fn values(&self) -> Vec<PartId> {
        vec![TIME]
    }

    fn draw(&self, parts: &mut Parts, g: &Gfx, b: &SheetBox, view: &View, lay: &Layout) -> bool {
        let geo = geo(b);
        let d = &view.side.data;
        let needs = !d.needs.is_empty();
        let s = screen(&geo, needs, view.rows.len(), view.side.data.pins.len().min(PINS));
        let k = box_key(g, b);
        // What's lit and where the cursor goes, where they're laid out.
        let (spots, _) = spots_of(&geo, &s, view);
        let spot_at = |spot: Spot| spots.iter().find(|(p, _)| *p == spot).map(|(_, r)| *r);
        let lit_at = view.lit_side().and_then(spot_at);
        let within = |r: Rect| lit_at.filter(|l| l.x >= r.x - 5.0 && l.right() <= r.right() + 5.0 && l.y >= r.y - 3.0 && l.bottom() <= r.bottom() + 3.0);
        let mods = if geo.modular { deck_modules(&geo, b, view) } else { Vec::new() };
        let module = |id: ModId| mods.iter().find(|m| m.id == id);
        let scale_of = |id: ModId| module(id).map_or(1.0, Module::scale);
        let mut drawn = false;

        if geo.modular {
            // Each module's face, with what lands on it from in front; the
            // crown's plate is its own. No floor, rails or slab: the gaps
            // between them show the desktop.
            for m in mods.iter().filter(|m| m.id != CROWN_MOD) {
                let landed = parts.landed(m.id);
                let focus = m.id == MAIN_MOD && view.spot.group == Group::Centre;
                let key = key_of(&(k, m.stance, focus, landed.as_ref().map(windows::core::Interface::as_raw).map(|p| p as usize)));
                drawn |= parts.set(g, PartId::Face(m.id), m.layout(), key, |g| face(g, m, landed.as_ref(), focus));
            }
            for id in [FLOOR, MAIN, RAILS[0], RAILS[1], SCAN, POWER] {
                parts.drop_part(id);
            }
        } else {
            let floor_at = Rect::new(b.inside.x, geo.floor_top - 7.0, b.inside.w, geo.dock.y - (geo.floor_top - 7.0));
            drawn |= parts.set(g, FLOOR, floor_at, key_of(&k), |g| floor(g, &geo, b));
            let m = geo.main;
            drawn |= parts.set(g, MAIN, Rect::new(m.x - 7.0, m.y - 7.0, m.w + 14.0, m.h + 14.0), key_of(&(k, view.spot.group == Group::Centre)), |g| main_screen(g, &geo, view));
            for (n, r) in geo.rails.iter().enumerate() {
                drawn |= parts.set(g, RAILS[n], *r, key_of(&k), |g| rail(g, *r));
            }
        }
        // The wings: only on a wide sheet, as modules.
        for (n, (at, id)) in [(geo.wing_l, WING_L), (geo.wing_r, WING_R)].into_iter().enumerate() {
            let (Some(w), Some(m)) = (at, module(WING_MODS[n])) else {
                parts.drop_part(id);
                parts.drop_part(SHEENS[n]);
                continue;
            };
            let deco = tier::decoration(&g.theme, m, g.theme.accent);
            let key = key_of(&(k, &view.side, view.spot, &view.clock, &view.date, view.locked, view.focus_set));
            drawn |= parts.set(g, id, Rect::new(w.x - 4.0, w.y - 4.0, w.w + 8.0, w.h + 8.0), key, |g| {
                at_scale(m.scale(), || if n == 0 { wing_left(g, &geo, w, view, deco) } else { wing_right(g, &geo, w, view, deco) })
            });
            // The sheen an act passes across it: a soft band, unseen at rest.
            let band = Rect::new(w.x, w.y, 56.0, w.h);
            drawn |= parts.set(g, SHEENS[n], band, key_of(&k), |g| {
                g.fill_linear(d2d(band), (band.x, band.y), (band.right(), band.y), &[(0.0, 0xFFFFFF, 0.0), (0.5, 0xFFFFFF, 0.08), (1.0, 0xFFFFFF, 0.0)]);
            });
        }
        let m = geo.main;
        for (n, id) in STATIONS.into_iter().enumerate() {
            let Some(flat) = geo.stations[n] else {
                parts.drop_part(id);
                continue;
            };
            let lit_here = within(flat);
            let held = module(STATION_MODS[n]);
            let key = key_of(&(k, &view.side, lit_here.map(|r| (r.x.to_bits(), r.y.to_bits())), &view.icons, held.map(|m| m.stance)));
            drawn |= parts.set(g, id, flat, key, |g| at_scale(held.map_or(1.0, Module::scale), || station(g, &geo, n, flat, view, lit_here, held)));
        }
        match call_box(&geo, d) {
            Some(c) => {
                let key = key_of(&(k, &view.side, within(c).map(|r| (r.x.to_bits(), r.y.to_bits()))));
                drawn |= parts.set(g, CALL, Rect::new(c.x - 2.0, c.y - 2.0, c.w + 4.0, c.h + 4.0), key, |g| at_scale(scale_of(STATION_MODS[2]), || call(g, c, d, within(c))));
            }
            None => parts.drop_part(CALL),
        }
        // The scan band, the scanlines and the power-on line, laid over the
        // main screen's glass: only while idle life runs, since they move
        // only for show, and calm's first frame is quicker without them. As
        // modules, the scanlines alone: the boot powers the screen on.
        let glass = Rect::new(m.x + 6.0, m.y + 6.0, m.w - 12.0, m.h - 12.0);
        if !view.lively {
            for id in [SCAN, SCANLINES, POWER] {
                parts.drop_part(id);
            }
        } else {
            if !geo.modular {
                drawn |= parts.set(g, SCAN, Rect::new(glass.x, glass.y, glass.w, SCAN_H), key_of(&k), |g| {
                    let r = Rect::new(glass.x, glass.y, glass.w, SCAN_H);
                    g.fill_linear(d2d(r), (r.x, r.y), (r.x, r.bottom()), &[(0.0, g.theme.signal, 0.0), (0.8, g.theme.signal, 0.07), (1.0, g.theme.signal, 0.18)]);
                });
            }
            if g.theme.scanlines > 0.0 {
                drawn |= parts.set(g, SCANLINES, glass, key_of(&k), |g| {
                    let mut y = glass.y + 1.0;
                    while y < glass.bottom() {
                        g.line((glass.x, y + 0.5), (glass.right(), y + 0.5), 0x000000, 0.5 * g.theme.scanlines, 1.0);
                        y += 3.0;
                    }
                });
            } else {
                parts.drop_part(SCANLINES);
            }
            if !geo.modular {
                let power = Rect::new(m.x, m.y + m.h / 2.0 - 8.0, m.w, 16.0);
                drawn |= parts.set(g, POWER, power, key_of(&k), |g| {
                    let mid = power.y + 8.0;
                    g.fill_linear(d2d(power), (power.x, power.y), (power.x, power.bottom()), &[(0.0, g.theme.signal, 0.0), (0.5, g.theme.signal, 0.45), (1.0, g.theme.signal, 0.0)]);
                    g.fill_round(rect(power.x, mid - 1.0, power.w, 2.0), 0.0, g.theme.impact, 1.0);
                });
            }
        }
        // What the acts show, unseen at rest: the scan band, the Wi-Fi
        // bars lit, the countdown's glow, and the band's pulses.
        if geo.modular {
            let r = sweep(&geo, &s);
            let band_at = Rect::new(r.x, r.y, r.w, scan_h(r));
            drawn |= parts.set(g, SCAN_ACT, band_at, key_of(&k), |g| {
                g.fill_linear(d2d(band_at), (band_at.x, band_at.y), (band_at.x, band_at.bottom()), &[(0.0, g.theme.signal, 0.0), (0.8, g.theme.signal, 0.03), (1.0, g.theme.signal, 0.045)]);
            });
            match wifi_bars(&geo, view) {
                Some(bars) => {
                    // Only the bars the network really has light.
                    let real = d.network.as_ref().map_or(0, |n| n.bars.min(4) as usize);
                    drawn |= parts.set(g, WIFI_ACT, bars, key_of(&(k, real)), |g| {
                        let lit = legible(g.theme.accent, faces(&g.theme).0);
                        for n in 0..real {
                            let h = bars.h * [0.3, 0.55, 0.8, 1.0][n];
                            g.fill_round(rect(bars.x + n as f32 * 6.0, bars.bottom() - h, 4.0, h), 0.0, lit, 1.0);
                        }
                    });
                }
                None => parts.drop_part(WIFI_ACT),
            }
            match geo.wing_l {
                Some(w) => {
                    let at = countdown(w, &geo, d);
                    drawn |= parts.set(g, GLOW_ACT, at, key_of(&k), |g| {
                        g.fill_linear(d2d(at), (at.x, at.y), (at.x, at.bottom()), &[(0.0, g.theme.signal, 0.0), (0.5, g.theme.signal, 0.16), (1.0, g.theme.signal, 0.0)]);
                    });
                }
                None => parts.drop_part(GLOW_ACT),
            }
            match s.band {
                Some(r) => {
                    for id in PULSES {
                        drawn |= parts.set(g, id, r, key_of(&k), |g| g.fill_round(d2d(r), 0.0, g.theme.screen, 1.0));
                    }
                }
                None => {
                    for id in PULSES {
                        parts.drop_part(id);
                    }
                }
            }
        }
        // The header strip, while no call takes it over.
        match s.header {
            Some(r) => drawn |= parts.set(g, HEADER, r, key_of(&(k, view.spot.group == Group::Centre)), |g| header(g, r, view.spot.group == Group::Centre)),
            None => parts.drop_part(HEADER),
        }
        // Where each part lies is its rank, never the order it's made in: the
        // band is made only when a call comes, after everything else, and lies
        // at 50, under the line and what's found.
        match s.band {
            Some(r) => drawn |= parts.set(g, BAND, r, key_of(&(k, &view.side)), |g| band(g, r, d)),
            None => parts.drop_part(BAND),
        }
        // The line, the caret after what's typed, the top hit and the tiles. Made
        // in this order, they lie by rank: the tiles (105) and pins (107) and the
        // top hit (110) under the line (120), and the caret (121) over it.
        let caret_x = std::cell::Cell::new(0.0);
        drawn |= parts.set(g, PartId::Line, s.line, key_of(&(k, &view.line, view.refused, view.rows.len(), needs)), |g| caret_x.set(line(g, &s, view, geo.modular)));
        if caret_x.get() == 0.0 {
            // Not drawn this time: where the caret goes is measured all the same.
            let face = Type::ui(s.query);
            let x = s.line.x + 10.0 + s.query * 0.6 + 6.0;
            caret_x.set(if view.line.is_empty() { x } else { x + width(g, &fit(g, &view.line, face, s.line.w), face) + 3.0 });
        }
        let caret = Rect::new(caret_x.get().min(s.line.right() - 12.0), s.line.y + (s.line.h - s.query * 0.95) / 2.0, caret_w(&s), (s.query * 0.95).round());
        drawn |= parts.set(g, PartId::Caret, caret, key_of(&k), |g| g.fill_round(d2d(caret), 0.0, g.theme.signal, 1.0));
        drawn |= parts.set(g, PartId::Results, s.hit, key_of(&(k, view.rows.first(), view.selected == Some(0), view.line.is_empty(), &view.icons, view.run)), |g| top_hit(g, &s, view, geo.tall));
        if s.tiles.is_empty() {
            parts.drop_part(TILES);
        } else if let Some(all) = tiles_rect(&s) {
            drawn |= parts.set(g, TILES, all, key_of(&(k, &view.rows, view.selected, &view.icons, s.tiles.len(), view.run)), |g| tiles(g, &s, view));
        }
        // The dial strip at the foot, or in one line where the count stood.
        match (s.strip, s.compact) {
            (Some(r), _) => {
                let said = strip::said(view, lay);
                drawn |= parts.set(g, STRIP, r, key_of(&(k, &said, 0)), |g| strip::draw(g, r, &said));
            }
            (None, Some(r)) => {
                let said = strip::said(view, lay);
                drawn |= parts.set(g, STRIP, r, key_of(&(k, &said, 1)), |g| strip::draw_line(g, r, &said));
            }
            (None, None) => parts.drop_part(STRIP),
        }
        match s.pins {
            Some(r) => {
                let from = usize::from(!view.rows.is_empty()) + s.tiles.len();
                let lit = view.selected.filter(|_| view.spot.group == Group::Centre).and_then(|at| at.checked_sub(from));
                drawn |= parts.set(g, PINS_ROW, r, key_of(&(k, &d.pins, lit, &view.icons, view.run)), |g| pinned(g, r, view, lit));
            }
            None => parts.drop_part(PINS_ROW),
        }
        // Run: the row thrown, lent from the pool while it plays.
        if let Some((spot, r)) = view.run.and_then(|spot| lay.at(spot).map(|r| (spot, r))) {
            let plain = View { run: None, ..view.clone() };
            let pins_from = usize::from(!view.rows.is_empty()) + s.tiles.len();
            let draw_row = |g: &Gfx| {
                if spot.at == 0 && !view.rows.is_empty() {
                    top_hit(g, &s, &plain, geo.tall);
                } else if spot.at < pins_from {
                    tiles(g, &s, &plain);
                } else if let Some(p) = s.pins {
                    pinned(g, p, &plain, Some(spot.at - pins_from));
                }
            };
            let key = key_of(&(k, spot, view.rows.first(), view.selected, &view.icons, r.x.to_bits(), r.y.to_bits()));
            // Speed lines and the rail under it, behind the tile on its left.
            let room = run_room(b);
            for (n, line) in RUN_LINES.iter().enumerate() {
                let at = run_line(r, n, room);
                let (rgb, alpha) = if n % 2 == 0 { (g.theme.hot_lit, 0.95) } else { (g.theme.signal, 0.8) };
                drawn |= parts.set(g, *line, at, key, |g| g.fill_linear(d2d(at), (at.x, at.y), (at.right(), at.y), &[(0.0, rgb, alpha * 0.35), (1.0, rgb, alpha)]));
            }
            let rail = run_rail(r, room);
            drawn |= parts.set(g, RUN_RAIL, rail, key, |g| g.fill_round(d2d(rail), 0.0, g.theme.hot_lit, 0.9));
            drawn |= parts.set(g, RUN_TILE, r, key, |g| draw_row(g));
            // The impact: the same row inverted, the plate flat white, its words and icon in ink.
            drawn |= parts.set(g, RUN_IMPACT, r, key, |g| {
                THEME_OVER.with(|o| *o.borrow_mut() = Some(std::sync::Arc::new(nightsky_theme::Theme { hot_shade: 0xFFFFFF, hot_lit: 0xFFFFFF, hot_opacity: 1.0, hot_line: 0x000000, hot_ink: 0x000000, ..(*g.theme).clone() })));
                g.fill_round(d2d(r), 0.0, 0xFFFFFF, 1.0);
                draw_row(g);
                THEME_OVER.with(|o| *o.borrow_mut() = None);
            });
        }
        // The lamps, each its own so it can dip; an empty station's is dim.
        // Through the power-on they're out, and all light at the lock-on.
        let on = boot::lamps_on(view.boot);
        for (n, id) in LAMPS.into_iter().enumerate() {
            match lamp_rect(&geo, n) {
                Some(r) => {
                    let warn = n == 2 && needs && on;
                    let asleep = geo.modular && asleep(n, d) || !on;
                    let on_hot = geo.stations[n].and_then(within).is_some();
                    drawn |= parts.set(g, id, r, key_of(&(k, warn, asleep, on_hot)), |g| {
                        let tk = &g.theme;
                        let rgb = if warn { tk.accent } else if asleep { tk.dim } else { tk.good };
                        // As a module, 3:1 from its socket, which sits on its
                        // station's header or the lit plate on it.
                        let head = if on_hot { nightsky_theme::over(tk.hot_lit, tk.hot_opacity, faces(tk).1) } else { faces(tk).1 };
                        let rgb = if geo.modular { legible(rgb, nightsky_theme::over(tk.machine, 0.9, head)) } else { rgb };
                        mark(g, r, rgb, 1.0, |g| {
                            g.circle(r.x + 5.0, r.y + 5.0, 4.5, rgb, 1.0);
                            g.circle(r.x + 3.8, r.y + 3.8, 1.3, 0xFFFFFF, if asleep { 0.2 } else { 0.5 });
                        });
                    });
                }
                None => parts.drop_part(id),
            }
        }
        // The cursor's corners, round what's lit, where it's drawn: they lie in
        // front of everything and ride the module it's on.
        match spot_at(view.spot).map(|r| drawn_of(&geo, r)) {
            Some(r) => {
                for (n, c) in corner_rects(r).into_iter().enumerate() {
                    drawn |= parts.set(g, CURSOR[n], c, key_of(&(k, n)), |g| corner(g, c, n));
                }
            }
            None => {
                for id in CURSOR {
                    parts.drop_part(id);
                }
            }
        }
        // The drive trains: drawn at rest, turned by their looks (a click
        // redraws nothing). In each corner K, I, then C over them, C's tips,
        // and the catch-light over all.
        let metal = Metal::of(&g.theme);
        // The flipping read-outs' leaves, lent while they flip: for each
        // changed digit, the old one's halves (or, rolling, the old digit and
        // the new), where the read-out stands as drawn.
        for (id, old) in &view.flips {
            let Some((new, r)) = readout(*id, &geo, b.form, view, &s, Some(g)) else { continue };
            if old.chars().count() != new.chars().count() {
                continue;
            }
            let face = Type { size: r.face.size * r.scale, ..r.face };
            for (n, ((was, _), (c, cell))) in old.chars().zip(new.chars()).zip(&r.cells).enumerate() {
                let _ = c;
                if was == *c || !was.is_ascii_digit() {
                    continue;
                }
                let at = if r.scale == 1.0 { *cell } else { drawn_of(&geo, *cell) };
                // Each leaf's box, as far as its half leans.
                let mid = at.y + (at.h / 2.0).round();
                let half = mech::slanted_box(at, face.size, r.skew, at.y, mid);
                let low = mech::slanted_box(at, face.size, r.skew, mid, at.bottom());
                let key = |which: u8| key_of(&(k, was, *c, which, at.x.to_bits(), at.y.to_bits(), face.size.to_bits()));
                if r.rolls {
                    let (from, to) = (was.to_string(), c.to_string());
                    let cell_of = |g: &Gfx, d: &str| {
                        g.fill_round(d2d(at), 2.0, metal.cell, 1.0);
                        words(g, d, face, at, mech::on_cell(r.ink.of(&g.theme), metal.cell), 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
                    };
                    drawn |= parts.set(g, flap_leaf(*id, n, false), at, key(0), |g| cell_of(g, &from));
                    drawn |= parts.set(g, flap_leaf(*id, n, true), at, key(1), |g| cell_of(g, &to));
                } else {
                    let w = was.to_string();
                    drawn |= parts.set(g, flap_leaf(*id, n, false), half, key(0), |g| mech::flap_in(g, &metal, at, &w, face, mech::Half::Top, r.ink.of(&g.theme), r.skew));
                    drawn |= parts.set(g, flap_leaf(*id, n, true), low, key(1), |g| mech::flap_in(g, &metal, at, &w, face, mech::Half::Bottom, r.ink.of(&g.theme), r.skew));
                }
            }
        }
        // The needles: the battery in Links' instruments, the volume and
        // the VU in Sound.
        match instruments(&geo, view).and_then(|ins| ins.bat) {
            Some(bat) => drawn |= parts.set(g, NEEDLES[0], bat.needle_rect(), key_of(&(k, bat.centre.0.to_bits(), bat.centre.1.to_bits())), |g| bat.needle(g, &metal)),
            None => parts.drop_part(NEEDLES[0]),
        }
        match sound_plan(&geo, d).and_then(|p| p.gauge) {
            Some(v) => drawn |= parts.set(g, NEEDLES[1], v.needle_rect(), key_of(&(k, v.centre.0.to_bits(), v.centre.1.to_bits())), |g| v.needle(g, &metal)),
            None => parts.drop_part(NEEDLES[1]),
        }
        if let Some(v) = vu(&geo, view) {
            drawn |= parts.set(g, NEEDLES[2], v.needle_rect(), key_of(&(k, v.centre.0.to_bits(), v.centre.1.to_bits())), |g| v.needle(g, &metal));
        }
        // The crown's bezel rings are the one clock's hands: the outer its
        // seconds, a step a second, the inner its minutes, a step a minute,
        // each from where the clock is now, in held steps. Still in Calm and
        // once Start's been left five minutes, where the clock stood.
        if geo.modular {
            let (centre, r) = bezel_at(&geo, b.form);
            let turning = view.lively && !view.still;
            let (minute, second) = (view.clock.split(':').nth(1).and_then(|m| m.trim().parse::<f32>().ok()).unwrap_or(0.0), f32::from(view.seconds));
            for (n, (ring, (_, period, steps), at, rgb)) in [
                (mech::Ring { centre, r, segments: RING_OUT.0, width: 1.6 }, RING_OUT, second / 60.0, g.theme.accent),
                (mech::Ring { centre, r: (r * 0.8).floor(), segments: RING_IN.0, width: 1.2 }, RING_IN, (minute * 60.0 + second) / 3600.0, g.theme.signal),
            ]
            .into_iter()
            .enumerate()
            {
                drawn |= parts.set(g, RINGS[n], ring.rect(), key_of(&(k, ring.r.to_bits(), centre.0.to_bits(), 1)), |g| ring.draw_indexed(g, rgb, 1.0, mech::index_ink(g.theme.accent, g.theme.screen)));
                // Stood still, the hand rests where the clock is.
                let phase = (at * f32::from(steps)).floor() / f32::from(steps);
                parts.set_loop(RINGS[n], Some(Loop { channel: Channel::Turn, from: 0.0, to: 360.0, period: if turning { period } else { 0.0 }, phase, key: key_of(&turning), steps }));
            }
        }
        // An idle act's own parts, only while it plays.
        match view.act {
            Some(ACT_RADAR) => {
                if let Some((c, r)) = instruments(&geo, view).and_then(|ins| ins.radar) {
                    let at = Rect::new(c.0 - r, c.1 - r, 2.0 * r, 2.0 * r);
                    drawn |= parts.set(g, RADAR_SWEEP, at, key_of(&(k, c.0.to_bits(), c.1.to_bits(), r.to_bits())), |g| mech::sweep(g, &metal, c, r));
                }
            }
            Some(ACT_PISTON) => {
                if let Some((_, _, piston, at)) = pistons(&geo).first().copied() {
                    drawn |= parts.set(g, PISTON_BREATH, at, key_of(&(k, at.x.to_bits(), at.y.to_bits())), |g| piston.draw_breathing(g, &metal, 1.0, 1.0, BREATH));
                }
            }
            _ => {}
        }
        // The restraints on the collars, their lamps from the boot.
        for (n, bolt) in bolts(&geo).into_iter().enumerate() {
            // FREE: nothing locks or lets go in the boot any more.
            let lamp = mech::Lamp::Free;
            drawn |= parts.set(g, BOLTS[n], bolt.rect(), key_of(&(k, bolt.centre.0.to_bits(), bolt.centre.1.to_bits(), lamp)), |g| bolt.draw_lit(g, &metal, lamp));
        }
        // The wings' pistons.
        for (wing, n, piston, at) in pistons(&geo) {
            let scale = geo.scaled[wing].map_or(1.0, |(_, s)| s);
            drawn |= parts.set(g, PISTONS[wing][n], at, key_of(&(k, at.x.to_bits(), at.y.to_bits(), scale.to_bits())), |g| piston.draw(g, &metal, 1.0, mech::SEAL));
        }
        for (corner, gears) in trains(&geo) {
            for (n, gear) in gears.iter().enumerate().rev() {
                let paper = n == 1 && metal.paper.is_some();
                drawn |= parts.set(g, TRAIN[corner][n], gear.rect(), key_of(&(k, gear.centre.0.to_bits(), gear.centre.1.to_bits(), gear.teeth)), |g| gear.draw(g, &metal, gear.phase, false, paper));
            }
            let c = gears[0];
            drawn |= parts.set(g, TIPS[corner], c.rect(), key_of(&(k, c.centre.0.to_bits(), c.centre.1.to_bits())), |g| c.draw_tips(g, &metal, c.phase));
            let all = gears.iter().map(Gear::rect).reduce(|a, r| {
                let (x, y) = (a.x.min(r.x), a.y.min(r.y));
                Rect::new(x, y, a.right().max(r.right()) - x, a.bottom().max(r.bottom()) - y)
            });
            if let Some(all) = all {
                drawn |= parts.set(g, LIGHTS[corner], all, key_of(&(k, gears.len(), all.x.to_bits(), all.y.to_bits())), |g| mech::catch_light(g, &metal, &gears));
            }
        }
        // The crown: its plate and the weather's glyph, the lamp, the date (and
        // what's happening, running round), and the one clock.
        let icon = d.weather_icon.as_deref().filter(|_| geo.modular);
        drawn |= parts.set(g, PartId::Crown, geo.crown, key_of(&(k, icon)), |g| crown(g, &geo, b, icon));
        let (lamp_at, window, time) = crown_parts(&geo, b.form);
        let lit = boot::lamps_on(view.boot);
        drawn |= parts.set(g, CROWN_LAMP, lamp_at, key_of(&(k, d.needs.len(), lit)), |g| crown_lamp(g, lamp_at, d.needs.len(), lit));
        let (text, news) = crawl_text(view);
        let lap = width(g, &text, Type::mono(13.0).spaced(0.1)).ceil().max(1.0);
        let strip = if news { Rect::new(window.x, window.y, lap + window.w + 2.0, window.h) } else { window };
        drawn |= parts.set(g, CRAWL, strip, key_of(&(k, &text, news)), |g| if news { crawl(g, strip, &text, lap) } else { crawl(g, strip, &text, strip.w + 1.0) });
        // It runs round on the compositor, from where the wall clock has it, so
        // it's in the same place whenever Start opens; new words of the same
        // length keep it running. Held still in Calm, and once Start has been
        // left a minute (it costs the graphics card ~1.8% at rest), where it
        // stands then, until it's touched.
        let secs = view.clock.split(':').filter_map(|p| p.trim().parse::<u32>().ok()).fold(0, |a, n| a * 60 + n) * 60 + u32::from(view.seconds);
        let phase = (secs as f32 % CRAWL_LAP) / CRAWL_LAP;
        // With nothing happening the date stands still, with no soft ends.
        if news {
            let period = if view.lively && !view.resting { CRAWL_LAP } else { 0.0 };
            parts.set_loop(CRAWL, Some(Loop { channel: Channel::OffsetX, from: 0.0, to: -lap, period, phase: if view.lively { phase } else { 0.0 }, key: key_of(&(lap.to_bits(), view.lively, view.resting)), steps: 0 }));
            drawn |= parts.set(g, CRAWL_EDGES, window, key_of(&k), |g| crawl_edges(g, window));
        } else {
            parts.set_loop(CRAWL, None);
            parts.drop_part(CRAWL_EDGES);
        }
        let clock = format!("{}:{:02}", view.clock, view.seconds);
        match readout(FLAP_CLOCK, &geo, b.form, view, &s, Some(g)) {
            // As modules, flap cells.
            Some((_, r)) => drawn |= parts.set(g, TIME, time, key_of(&(k, &clock, 1)), |g| draw_readout(g, &Metal::of(&g.theme), &r)),
            None => drawn |= parts.set(g, TIME, time, key_of(&(k, &clock)), |g| words(g, &clock, Type::mono(15.0), time, g.theme.ink, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING)),
        }
        drawn
    }

    /// The power-on: the shared one (`boot`), its frames' pulse, and the
    /// machine's turn; the cursor stands on the top hit from the first frame.
    /// The narrow slab is revealed as one, with nothing of its own.
    fn open(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let g = geo(b);
        if !g.modular {
            return Vec::new();
        }
        let mods = deck_modules(&g, b, view);
        let mut cues = boot::open(b, &mods, &self.rig(b, view, lay));
        cues.extend(ignition(&g, view));
        cues
    }

    /// Its lamps light at the lock-on, and go out as it powers off.
    fn boot_marks(&self) -> (&'static [f32], &'static [f32]) {
        boot::MARKS
    }

    /// The power-off: the shared one, and the trains turning back. The slab
    /// goes with the sheet alone.
    fn close(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let g = geo(b);
        if !g.modular {
            return Vec::new();
        }
        let mods = deck_modules(&g, b, view);
        let mut cues = boot::close(b, &mods, &self.rig(b, view, lay));
        cues.extend(shutdown(&g));
        cues
    }

    /// The reticle: its corners travel from where they were on RETICLE, and
    /// tighten onto the new spot from 21 DIPs out to 5 on DETENT a little
    /// after, both in their own time in every feel (within the dial step's
    /// time), as the machine moves.
    fn select(&self, from: Rect, to: Rect, lay: &Layout) -> Vec<Cue> {
        let _ = lay;
        let (a, z) = (corner_rects(from), corner_rects(to));
        let out = [(-16.0, -16.0), (16.0, -16.0), (-16.0, 16.0), (16.0, 16.0)];
        (0..4)
            .flat_map(|n| {
                [
                    Cue::new(CURSOR[n], Look::moved(a[n].x - z[n].x, a[n].y - z[n].y), Look::default(), super::super::super::motion::RETICLE).own_time(),
                    Cue::new(CURSOR[n], Look::moved(out[n].0, out[n].1), Look::default(), DETENT).after(30.0).own_time(),
                ]
            })
            .collect()
    }

    /// The read-outs that flip: the clocks, the countdown, the count, the
    /// copy's percent, and the battery's and volume's needles, with what each
    /// shows now.
    fn runs(&self) -> bool {
        true
    }

    fn flaps(&self, b: &SheetBox, view: &View) -> Vec<(u8, String)> {
        let geo = geo(b);
        if !geo.modular {
            return Vec::new();
        }
        let s = screen(&geo, !view.side.data.needs.is_empty(), view.rows.len(), view.side.data.pins.len().min(PINS));
        let mut out: Vec<(u8, String)> = [FLAP_CLOCK, FLAP_COUNTDOWN, FLAP_COUNT, FLAP_COPY].into_iter().filter_map(|id| readout(id, &geo, b.form, view, &s, None).map(|(v, _)| (id, v))).collect();
        let d = &view.side.data;
        if instruments(&geo, view).is_some_and(|ins| ins.bat.is_some()) {
            out.extend(d.power.map(|p| (GAUGE_BAT, p.percent.to_string())));
        }
        if sound_plan(&geo, d).is_some_and(|p| p.gauge.is_some()) {
            out.extend(d.sound.as_ref().map(|s| (GAUGE_VOL, s.percent.to_string())));
        }
        out
    }

    /// A read-out's flip (on twos as the machine moves): each changed digit's
    /// old top half falls to the hinge in a step and its old bottom half is
    /// covered as the new one lands in the next; a drum's digit rolls up on
    /// CONTENT (slow enough that a step shows it mid-roll); a needle swings to
    /// its new reading on NEEDLE.
    fn flip(&self, id: u8, old: &str, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = lay;
        let geo = geo(b);
        if id == GAUGE_BAT || id == GAUGE_VOL {
            let new = if id == GAUGE_BAT { view.side.data.power.map(|p| p.percent) } else { view.side.data.sound.as_ref().map(|s| s.percent) };
            let (Ok(was), Some(now)) = (old.parse::<f32>(), new) else { return Vec::new() };
            let delta = mech::Gauge::needle_turn(was / 100.0) - mech::Gauge::needle_turn(f32::from(now) / 100.0);
            return vec![Cue::new(NEEDLES[usize::from(id - GAUGE_BAT)], Look::turned(delta), Look::default(), NEEDLE)];
        }
        let s = screen(&geo, !view.side.data.needs.is_empty(), view.rows.len(), view.side.data.pins.len().min(PINS));
        let Some((new, r)) = readout(id, &geo, b.form, view, &s, None) else { return Vec::new() };
        if old.chars().count() != new.chars().count() {
            return Vec::new();
        }
        let mut cues = Vec::new();
        for (n, ((was, c), (_, cell))) in old.chars().zip(new.chars()).zip(&r.cells).enumerate() {
            if was == c || !was.is_ascii_digit() {
                continue;
            }
            let h = cell.h * r.scale;
            let half = (h / 2.0).round();
            let (a, z) = (flap_leaf(id, n, false), flap_leaf(id, n, true));
            if r.rolls {
                cues.push(Cue::new(a, mech::roll_out_look(h, 0.0), mech::roll_out_look(h, 1.0), CONTENT));
                cues.push(Cue::new(z, mech::roll_in_look(h, 0.0), mech::roll_in_look(h, 1.0), CONTENT));
            } else {
                cues.push(Cue::new(a, mech::fall_look(half, 0.0), mech::fall_look(half, 1.0), SINK));
                cues.push(Cue::new(z, mech::land_look(h - half, 0.0), mech::land_look(h - half, 1.0), SINK).after(LAND_AFTER));
            }
        }
        cues
    }

    /// The shaft turns one tooth: every gear turns its own tooth from where
    /// it was, on DETENT (the click's kick and settle), C's tips with it;
    /// the rest (`idle`) already stands a tooth on.
    fn click(&self, dir: i32, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = (view, lay);
        let mut cues = Vec::new();
        for (corner, gears) in trains(&geo(b)) {
            for (n, gear) in gears.iter().enumerate() {
                let back = Look::turned(-gear.rate * dir as f32);
                cues.push(Cue::new(TRAIN[corner][n], back, Look::default(), DETENT));
                if n == 0 {
                    cues.push(Cue::new(TIPS[corner], back, Look::default(), DETENT));
                }
            }
        }
        cues
    }

    /// The warning band wipes across the main screen from the left, and the
    /// call box pops in on station 04; they pulse after (in `idle`).
    fn alert(&self, on: bool, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = lay;
        if !on {
            return Vec::new();
        }
        let s = screen(&geo(b), true, view.rows.len(), view.side.data.pins.len().min(PINS));
        let mut cues = Vec::new();
        if let Some(band) = s.band {
            cues.push(Cue::new(BAND, Look { clip: (0.0, 0.0, band.w, 0.0), ..Look::default() }, Look::default(), PISTON));
        }
        cues.push(Cue::new(CALL, Look { scale: 0.9, opacity: 0.0, ..Look::default() }, Look::default(), SHAPE).after(120.0));
        // As modules, the band pulses three times, Lively only: each pulse
        // dims it toward the screen and back, one part a pulse.
        if geo(b).modular && view.lively {
            for (k, id) in PULSES.into_iter().enumerate() {
                let at = 300.0 + k as f32 * FLASH_MS;
                cues.push(Cue::new(id, Look::faded(0.0), Look::faded(0.35), CONTENT).after(at).light());
                cues.push(Cue::new(id, Look::default(), Look::faded(0.0), CONTENT).after(at + FLASH_MS / 2.0).light());
            }
        }
        cues
    }

    fn idle(&self, life: Life, b: &SheetBox, view: &View, parts: &Parts, lively: bool) -> Vec<(PartId, Look)> {
        let geo = geo(b);
        let mut out = Vec::new();
        // The needles rest on their readings: battery, volume, the music's level.
        let d = &view.side.data;
        if let (Some(_), Some(p)) = (instruments(&geo, view).and_then(|ins| ins.bat), d.power) {
            out.push((NEEDLES[0], Look::turned(mech::Gauge::needle_turn(f32::from(p.percent) / 100.0))));
        }
        if let (Some(_), Some(s)) = (sound_plan(&geo, d).and_then(|p| p.gauge), &d.sound) {
            out.push((NEEDLES[1], Look::turned(mech::Gauge::needle_turn(f32::from(s.percent) / 100.0))));
        }
        if vu(&geo, view).is_some() {
            out.push((NEEDLES[2], Look::turned(mech::Gauge::needle_turn(life.level.unwrap_or(0.0)))));
        }
        // Run: the hit-stop holds the row where it was; the impact shows for a
        // frame; the row is thrown along its rail (x = 24·u²) and the speed
        // lines and rail show while it goes, then fade. In Calm, the flash
        // only.
        if let Some(ms) = life.run {
            let room = parts.at(RUN_TILE).map_or(0.0, |r| run_room(b).right() - r.right());
            out.extend(run_looks(ms, super::super::super::motion::calm(), room));
        }
        // The bolts at rest: let go, retracted.
        for (n, _) in bolts(&geo).iter().enumerate() {
            out.push((BOLTS[n], mech::Bolt::look(1.0)));
        }
        // The drive trains stand as many teeth on as the shaft has turned,
        // each at its own ratio; C's tips are lit for the step after a click.
        for (corner, gears) in trains(&geo) {
            for (n, gear) in gears.iter().enumerate() {
                out.push((TRAIN[corner][n], gear.look(view.shaft as f32)));
            }
            let lit = life.click.is_some_and(|s| s < TIPS_LIT);
            out.push((TIPS[corner], Look { opacity: if lit { 1.0 } else { 0.0 }, ..gears[0].look(view.shaft as f32) }));
        }
        // The crawl, cut to its window: its loop scrolls it under the cut.
        if let Some(strip) = parts.at(CRAWL) {
            let (_, window, _) = crown_parts(&geo, b.form);
            out.push((CRAWL, Look { clip: (0.0, 0.0, (strip.w - window.w).max(0.0), 0.0), ..Look::default() }));
        }
        // As modules, the rest of idle life is the conductor's acts.
        if geo.modular {
            out.push((SCANLINES, Look::faded(if lively { 1.0 } else { 0.0 })));
            return out;
        }
        // The scan band runs down the main screen every 7 s.
        let glass_h = geo.main.h - 12.0;
        let scan = if lively {
            let f = (life.open % SCAN_EVERY) / SCAN_EVERY;
            let travel = (glass_h - SCAN_H).max(0.0);
            let dy = travel * (f / 0.8).min(1.0);
            let opacity = if f < 0.08 {
                f / 0.08
            } else if f < 0.7 {
                1.0
            } else if f < 0.8 {
                1.0 - (f - 0.7) / 0.1
            } else {
                0.0
            };
            Look { dy, opacity, ..Look::default() }
        } else {
            Look::faded(0.0)
        };
        out.push((SCAN, scan));
        out.push((SCANLINES, Look::faded(if lively { 1.0 } else { 0.0 })));
        // The bright line the main screen powers on from.
        let ms = life.open * 1000.0;
        let p = (ms - POWER_AT) / POWER_MS;
        let power = if lively && (0.0..1.0).contains(&p) {
            let grow = (p / 0.4).min(1.0);
            let opacity = if p < 0.4 { p / 0.4 } else { 1.0 - (p - 0.4) / 0.6 };
            let cut = (1.0 - grow) * geo.main.w / 2.0;
            Look { opacity, clip: (cut, 0.0, cut, 0.0), ..Look::default() }
        } else {
            Look::faded(0.0)
        };
        out.push((POWER, power));
        // The lamps dip in turn; a warning lamp pulses.
        let needs = !view.side.data.needs.is_empty();
        for (n, id) in LAMPS.into_iter().enumerate() {
            let opacity = match (lively, n == 2 && needs) {
                (false, _) => 1.0,
                (true, true) => {
                    let f = (life.open % (FLASH_MS / 1000.0)) / (FLASH_MS / 1000.0);
                    1.0 - 0.65 * (1.0 - (2.0 * f - 1.0).abs())
                }
                (true, false) => {
                    let f = ((life.open + n as f32 * 0.7) % LAMP_EVERY) / LAMP_EVERY;
                    if f < 0.88 {
                        1.0
                    } else if f < 0.92 {
                        1.0 - 0.65 * (f - 0.88) / 0.04
                    } else {
                        0.35 + 0.65 * (f - 0.92) / 0.08
                    }
                }
            };
            out.push((id, Look::faded(opacity)));
        }
        // Something new needs you: the band and the call box pulse three times, then hold.
        if let Some(a) = life.alert.filter(|_| lively) {
            let pulse = FLASH_MS / 1000.0;
            if a < pulse * FLASH_PULSES {
                let dip = 1.0 - 0.35 * (std::f32::consts::PI * a / pulse).sin().powi(2);
                out.push((BAND, Look::faded(dip)));
                out.push((CALL, Look::faded(dip)));
            }
        }
        out
    }

    /// The narrow slab steps its idle life each frame; as modules, nothing at
    /// rest needs a frame: the crawl is a loop and the rest are acts.
    fn idle_frame(&self, b: &SheetBox) -> Option<f32> {
        b.narrow.then_some(1.0 / 60.0)
    }
}

/// The tiles' part: all of them together.
fn tiles_rect(s: &Screen) -> Option<Rect> {
    let first = *s.tiles.first()?;
    Some(s.tiles.iter().fold(first, |a, r| {
        let (x, y) = (a.x.min(r.x), a.y.min(r.y));
        Rect::new(x, y, a.right().max(r.right()) - x, a.bottom().max(r.bottom()) - y)
    }))
}

/// The machine's power-on: the corner pairs turn a third of a turn on the cut's
/// own move (a Heavy open), stopping on the lock-on's frame, the impact's
/// ([`boot::LOCK_MS`]); the gauges' needles swing up from nothing over the same
/// run, eased out. Nothing else moves: the cut reveals every panel where it
/// rests.
fn ignition(g: &Geo, view: &View) -> Vec<Cue> {
    let run = boot::LOCK_MS;
    let mut cues = Vec::new();
    for (corner, gears) in trains(g) {
        let spin = spin(&gears);
        for (n, gear) in gears.iter().enumerate() {
            let from = Look::turned(-spin * gear.rate);
            cues.push(Cue::new(TRAIN[corner][n], from, Look::default(), PANEL).driven(run));
            if n == 0 {
                cues.push(Cue::new(TIPS[corner], from, Look::default(), PANEL).driven(run));
            }
        }
    }
    // The battery's and volume's needles swing up from nothing.
    let d = &view.side.data;
    let from = |v: f32| Look::turned(mech::Gauge::needle_turn(0.0) - mech::Gauge::needle_turn(v));
    if let (Some(_), Some(p)) = (instruments(g, view).and_then(|ins| ins.bat), d.power) {
        cues.push(Cue::new(NEEDLES[0], from(f32::from(p.percent) / 100.0), Look::default(), NEEDLE).eased_out(run));
    }
    if let (Some(_), Some(s)) = (sound_plan(g, d).and_then(|p| p.gauge), &d.sound) {
        cues.push(Cue::new(NEEDLES[1], from(f32::from(s.percent) / 100.0), Look::default(), NEEDLE).eased_out(run));
    }
    cues
}

/// The teeth a corner's pair turns as Start opens, and back as it closes:
/// a third of a turn of C.
fn spin(gears: &[Gear]) -> f32 {
    gears.first().map_or(0.0, |c| (f32::from(c.teeth) / 3.0).round())
}

/// The machine's power-off: the corner pairs turn back the third of a turn they
/// made opening on the cut's own move (a Heavy close, eased in), stopping hard
/// with it.
fn shutdown(g: &Geo) -> Vec<Cue> {
    let mut cues = Vec::new();
    for (corner, gears) in trains(g) {
        let spin = spin(&gears);
        for (n, gear) in gears.iter().enumerate() {
            let to = Look::turned(-spin * gear.rate);
            cues.push(Cue::new(TRAIN[corner][n], Look::default(), to, SINK).eased_in(boot::SHUT_MS));
            if n == 0 {
                cues.push(Cue::new(TIPS[corner], Look::default(), to, SINK).eased_in(boot::SHUT_MS));
            }
        }
    }
    cues
}

/// The main screen's header strip: its number and name, dim; a call's band
/// takes it over. The number goes accent with the focus.
fn header(g: &Gfx, r: Rect, focus: bool) {
    let tk = &g.theme;
    let num = Rect::new(r.x + 8.0, r.y + ((r.h - 20.0) / 2.0).round(), 30.0, 20.0);
    g.fill_round(d2d(num), 2.0, if focus { tk.accent } else { tk.bezel_lit }, if focus { 1.0 } else { 0.6 });
    words(g, "01", Type::mono(13.0).weight(700), num, if focus { tk.on_accent } else { tk.soft }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    words(g, "GO · MAIN SCREEN", LABEL, Rect::new(num.right() + 10.0, r.y, r.w - 60.0, r.h), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    g.line((r.x, r.bottom() - 0.5), (r.right(), r.bottom() - 0.5), tk.line, 1.0, 1.0);
}


