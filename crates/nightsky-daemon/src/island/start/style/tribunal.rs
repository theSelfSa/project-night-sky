//! Tribunal: three slabs that vote, built of modules.
//!
//! Three slabs stand on the sheet, numbered 1, 2 and 3 and named NOW, GO and
//! AROUND, each ending in a verdict: RUNNING, READY, NEEDS YOU. GO is the
//! hero: the search as a title card, standing on a collar as wide as the
//! dock. NOW and AROUND lean 20° in toward it, in perspective, as the
//! compositor turns them. The crown is the focus countdown in segment
//! digits. Hexagon strips run along the foot from the dock's ends: the rig.
//!
//! The boot: GO rises through the floor first, carrying the line and the
//! top hit from 60%; the side slabs rise and swing to their lean; each
//! verdict stamps; the countdown warms up. Its acts: a hex wave out from the
//! dock, a flicker of the digits, a verdict lamp. A call: AROUND stamps
//! NEEDS YOU, eases its lean to 12° and steps forward, and a signal leader
//! joins it to the countdown.
//!
//! Under 1000 DIPs across, GO and the countdown alone.

use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};

use super::super::super::form;
use super::super::super::gfx::{Gfx, rect};
use super::super::super::motion::{BLIP, CONTENT, DETENT, HOVER, PISTON, SINK, SLIDE};
use super::super::body::{Boot, View, box_key};
use super::super::conductor::Act;
use super::super::data::{SideAct, StartData};
use super::super::strip::{self, STRIP_H};
use super::super::input::{Group, Spot};
use super::super::mech::{self, Gear, Metal};
use super::super::boot;
use super::super::module::{Material, ModId, Module, Stance, Tier, lean_mat};
use super::super::parts::{Channel, Look, Loop, PartId, Parts, key_of};
use super::super::place::{Rect, SheetBox, TUCK};
use super::super::react::{Event, answer};
use super::super::rig::{self, Kind, Leader, Piece, Ride, Rig, RigId, Route};
use super::deck::{self, PINS, at_scale, d2d, face, faces, fit, hot, ink_on, legible, pin_spot, pinned, timers, words};
use super::{Cue, Layout, Life, Style, Type, corners};

/// Tribunal.
pub(crate) struct Tribunal;

/// The modules, back to front: the side slabs, GO, the countdown.
pub(crate) const NOW: ModId = ModId(0);
pub(crate) const AROUND: ModId = ModId(1);
pub(crate) const GO: ModId = ModId(2);
pub(crate) const CROWN: ModId = ModId(3);

// Its parts. Inside a module each lies over the module's face (by rank).
const NOW_BODY: PartId = PartId::Own(20);
const AROUND_BODY: PartId = PartId::Own(21);
const GO_HEAD: PartId = PartId::Own(30);
/// The verdicts at the slabs' feet: NOW's, GO's and AROUND's.
pub(crate) const VERDICTS: [PartId; 3] = [PartId::Own(40), PartId::Own(41), PartId::Own(42)];
const RESULTS: PartId = PartId::Own(105);
const PINS_ROW: PartId = PartId::Own(107);
/// The hexagon strips along the foot, behind everything.
pub(crate) const STRIPS: [PartId; 2] = [PartId::Own(1), PartId::Own(2)];
/// The cursor: a bar either side of what's lit.
pub(crate) const CURSOR: [PartId; 2] = [PartId::Own(230), PartId::Own(231)];
/// What its acts show: a wave through each strip, the digits' flicker, the verdict lamp.
pub(crate) const WAVES: [PartId; 2] = [PartId::Act(0), PartId::Act(1)];
/// The time in the crown: the one thing that ticks each second.
const TIME: PartId = PartId::Own(252);
pub(crate) const FLICKER: PartId = PartId::Act(2);
pub(crate) const LAMP: PartId = PartId::Act(3);

/// The machine. Each side slab's two struts, from GO's side to the slab's hinge
/// at 0.26 and 0.74 of its height: the rod, then its barrel over it, both
/// riding GO (on the sheet, over the slabs' faces).
pub(crate) const STRUT_RODS: [[PartId; 2]; 2] = [[PartId::Mech(20), PartId::Mech(21)], [PartId::Mech(22), PartId::Mech(23)]];
pub(crate) const STRUT_BARRELS: [[PartId; 2]; 2] = [[PartId::Mech(24), PartId::Mech(25)], [PartId::Mech(26), PartId::Mech(27)]];
/// The gears at the dock's ends that drive the hex racks.
pub(crate) const END_GEARS: [PartId; 2] = [PartId::Mech(28), PartId::Mech(29)];
/// GO's restraints (top left, top right, foot left, foot right), held by GO;
/// the countdown's ring, held by the crown, over its plate (which lies at
/// 250, under the time).
pub(crate) const BOLTS: [PartId; 4] = [PartId::Own(160), PartId::Own(161), PartId::Own(162), PartId::Own(163)];
pub(crate) const RING: PartId = PartId::Own(254);
/// The countdown's flaps, by Start's number for them.
pub(crate) const FLAP_COUNTDOWN: u8 = 0;
/// The countdown ring: a segment a second, clockwise.
const RING_TURN: (u16, f32) = (16, 16.0);

/// How far the side slabs lean in (degrees), and AROUND during a call.
pub(crate) const LEAN: f32 = 20.0;
pub(crate) const CALL_LEAN: f32 = 12.0;
/// Between the slabs, and their least width.
const GAP: f32 = 26.0;
const SIDE_LEAST: f32 = 220.0;
const EDGE: f32 = 14.0;
/// GO's least width: it stands as wide as the dock, but a dock of a few
/// apps would leave the top hit no room.
const GO_LEAST: f32 = 520.0;
/// The slabs' names are at most this big (tall, short): each slab's the
/// same, and GO's top hit stays the largest words on it.
const HEAD_MOST: (f32, f32) = (41.0, 26.0);
/// What's typed in GO's line (tall, short); the top hit is bigger.
const QUERY: (f32, f32) = (40.0, 26.0);
/// The slabs' padding inside, across and down.
const PAD_X: f32 = 18.0;
const PAD_TOP: f32 = 19.0;
const PAD_FOOT: f32 = 12.0;

const LABEL: Type = Type::mono(12.0).spaced(0.2);
const VALUE: Type = Type::ui(16.0);

/// Where everything stands on one sheet, as drawn (before any lean).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geo {
    pub tall: bool,
    pub crown: Rect,
    pub go: Rect,
    pub now: Option<Rect>,
    pub around: Option<Rect>,
    /// The hexagon strips, left and right of the dock.
    pub strips: [Rect; 2],
    pub dock: Rect,
}

/// The side slab at `x`, `w` wide, from `top` to over the strips at
/// `floor`: narrowed until its outer edge, turned `lean` about its inner
/// one, stays inside the frame, and shortened until it stands between the
/// two (it comes nearer, so it grows).
fn side(x: f32, w: f32, top: f32, floor: f32, lean: f32, frame: Rect) -> Rect {
    let mut r = Rect::new(x, top, w, floor - top);
    for _ in 0..400 {
        let m = lean_mat(r, lean, 1.0);
        let pts = corners(r).map(|(px, py)| m.apply(px, py));
        let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        if lean > 0.0 && x0 < frame.x + 4.0 {
            r = Rect::new(r.x + 2.0, r.y, r.w - 2.0, r.h);
        } else if lean < 0.0 && x1 > frame.right() - 4.0 {
            r = Rect::new(r.x, r.y, r.w - 2.0, r.h);
        } else if y0 < top || y1 > floor {
            r = Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0);
        } else {
            break;
        }
    }
    r
}

pub(crate) fn geo(b: &SheetBox) -> Geo {
    let (w, h) = (b.sheet.w, b.sheet.h);
    let dock = b.dock.unwrap_or_else(|| {
        let dw = (w * 0.5).round();
        Rect::new(((w - dw) / 2.0).round(), h - TUCK, dw, 50.0)
    });
    let tall = h >= 600.0;
    let cw = (w * 0.42).round().clamp(460.0, 560.0);
    let crown = Rect::new(((w - cw) / 2.0).round(), deck::crown_y(b.form), cw, if tall { 136.0 } else { 96.0 });
    let top = crown.bottom() + 16.0;
    let sh = if tall { 48.0 } else { 40.0 };
    let strip_y = dock.y - sh;
    let (l, r) = (rig::POST + 4.0, w - rig::POST - 4.0);
    let strips = [Rect::new(l, strip_y, (dock.x - 10.0 - l).max(0.0), sh), Rect::new(dock.right() + 10.0, strip_y, (r - dock.right() - 10.0).max(0.0), sh)];
    let go_w = if b.narrow { dock.w.max(GO_LEAST).min(w - 2.0 * EDGE) } else { dock.w.max(GO_LEAST).min(w - 2.0 * (EDGE + SIDE_LEAST + GAP)) };
    let gx = (dock.x + dock.w / 2.0 - go_w / 2.0).round().clamp(EDGE, w - EDGE - go_w);
    let go = Rect::new(gx, top, go_w, dock.y - 8.0 - top);
    let frame = rig::frame(b);
    let floor = strip_y - 10.0;
    let (now, around) = if b.narrow {
        (None, None)
    } else {
        let ax = go.right() + GAP;
        (Some(side(EDGE, go.x - GAP - EDGE, top, floor, LEAN, frame)), Some(side(ax, w - EDGE - ax, top, floor, -LEAN, frame)))
    };
    Geo { tall, crown, go, now, around, strips, dock }
}

/// `r`, laid out where it's drawn at 1/`k`, from the same corner.
fn laid(r: Rect, k: f32) -> Rect {
    Rect::new(r.x, r.y, r.w / k, r.h / k)
}

/// Where `r`, laid out in module `m`, shows on the sheet: drawn at its
/// scale, turned with its lean; the box round it.
pub(crate) fn shown(m: &Module, r: Rect) -> Rect {
    let d = m.to_drawn(r);
    if m.lean == 0.0 {
        return d;
    }
    let t = lean_mat(m.rect, m.lean, 1.0);
    let pts = corners(d).map(|(x, y)| t.apply(x, y));
    let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// A slab's head, body and foot, in its layout `l`.
struct Slab {
    head: Rect,
    body: Rect,
    foot: Rect,
}

fn slab(l: Rect, tall: bool, centre: bool) -> Slab {
    let hd = match (tall, centre) {
        (true, true) => 66.0,
        (true, false) => 62.0,
        (false, true) => 46.0,
        // A short sheet's side slabs give their rows room.
        (false, false) => 40.0,
    };
    let ft = if tall { 50.0 } else { 40.0 };
    let head = Rect::new(l.x + PAD_X, l.y + PAD_TOP, l.w - 2.0 * PAD_X, hd);
    let foot = Rect::new(l.x + PAD_X, l.bottom() - PAD_FOOT - ft, l.w - 2.0 * PAD_X, ft);
    let gap = if tall { 8.0 } else { 6.0 };
    let body = Rect::new(head.x, head.bottom() + gap, head.w, (foot.y - gap - head.bottom() - gap).max(0.0));
    Slab { head, body, foot }
}

/// One row of a side slab: what it says, and where each of its actions is
/// lit (the row itself for one; chips at its right for more).
struct Line {
    at: Rect,
    label: String,
    value: String,
    /// What it says without its label, where the label won't fit whole.
    alone: String,
    /// A section's name over its rows: TIMERS, SOUND, DESKTOPS; INBOX, TODAY,
    /// LINKS.
    head: bool,
    /// A value the dial turns once it's held: the output and the volume.
    turn: bool,
    /// The volume's level, as a meter under its words where the row has room.
    meter: Option<u8>,
    chips: Vec<(String, Rect)>,
    /// The desktops: each desk's box, then + New.
    desks: Vec<DeskBox>,
    /// Where each of its actions (its chips, then its desks you're not on)
    /// comes in its slab's own order, whatever row it's laid in.
    order: Vec<usize>,
    /// Which of the slab's sections it's in: what room is left goes between them.
    sec: u8,
}

impl Line {
    fn row(at: Rect, label: impl Into<String>, value: impl Into<String>, sec: u8) -> Self {
        let (label, value) = (label.into(), value.into());
        Line { at, alone: said_alone(&label, &value), label, value, head: false, turn: false, meter: None, chips: Vec::new(), desks: Vec::new(), order: Vec::new(), sec }
    }

    /// The row as one action, `k` in its slab's order (none: it only says).
    fn acting(mut self, k: Option<usize>) -> Self {
        if let Some(k) = k {
            self.chips = vec![(String::new(), self.at)];
            self.order = vec![k];
        }
        self
    }
}

/// A desktop's box in NOW: its name, its apps, whether it's the one you're
/// on, and whether it's + New.
struct DeskBox {
    name: String,
    apps: String,
    at: Rect,
    current: bool,
    new: bool,
}

/// What a row says without its label: the label as a word, then the value
/// ("Track 2:14 / 4:02"), or the value where it says it alone.
fn said_alone(label: &str, value: &str) -> String {
    let mut cs = label.chars();
    match cs.next() {
        None => value.to_string(),
        Some(c) => format!("{}{} {value}", c.to_uppercase(), cs.as_str().to_lowercase()),
    }
}

/// A row's words beside its chips need at least this much room; with less,
/// its words go over its chips, on a line of their own.
const WORDS_LEAST: f32 = 96.0;

/// Chips for `labels` at the right of `r`.
fn chips(r: Rect, labels: &[String]) -> Vec<(String, Rect)> {
    // Each as wide as its label (the chip face's advance) and a margin.
    let mut right = r.right();
    let widths: Vec<f32> = labels.iter().map(|l| chip_w(l)).collect();
    let lefts: Vec<f32> = widths.iter().rev().map(|w| { right -= w; let x = right; right -= 4.0; x }).collect::<Vec<_>>().into_iter().rev().collect();
    labels.iter().enumerate().map(|(k, l)| (l.to_uppercase(), Rect::new(lefts[k], r.y + 5.0, widths[k], r.h - 10.0))).collect()
}

/// A chip in a row: its label's width in the chip face (mono 12, spaced),
/// and a margin each side; never narrower than 44.
fn chip_w(label: &str) -> f32 {
    (label.chars().count() as f32 * 8.3 + 16.0).max(44.0).round()
}

/// How a side slab's rows are laid: their height, whether each section is
/// named, how NOW's desktops stand (`DESKS_*`), how NOW's output and
/// volume stand (`SOUND_*`), and whether AROUND's Links go two to a row
/// (`column`).
#[derive(Clone, Copy)]
struct Plan {
    row: f32,
    heads: bool,
    column: bool,
    desks: u8,
    sound: u8,
}

/// NOW's output and volume: a row each; side by side in one row; or the
/// output alone, where nothing else leaves the desktops room (rule 5.5:
/// the volume is still turned from the output's menu and the strip's lock).
const SOUND_ROWS: u8 = 0;
const SOUND_PAIRED: u8 = 1;
const SOUND_NO_VOLUME: u8 = 2;

/// NOW's desktops: a box each down the slab with its apps; two by two
/// with their apps; or all in one strip.
const DESKS_COLUMN: u8 = 0;
const DESKS_GRID: u8 = 1;
const DESKS_STRIP: u8 = 2;

/// The rows' heights a side slab tries, roomiest first.
fn row_heights(tall: bool) -> &'static [f32] {
    if tall { &[52.0, 46.0, 40.0, 34.0, 30.0] } else { &[30.0, 28.0, 26.0] }
}

/// A section's name's height.
fn head_h(tall: bool) -> f32 {
    if tall { 22.0 } else { 18.0 }
}

/// What's left of `b` under `bottom` goes between the sections, up to a most
/// each, so a tall slab holds its rows down its height.
fn spread(mut lines: Vec<Line>, bottom: f32, b: Rect, tall: bool) -> Vec<Line> {
    let secs = lines.iter().map(|l| usize::from(l.sec) + 1).max().unwrap_or(0);
    if secs > 1 {
        let extra = ((b.bottom() - bottom) / (secs - 1) as f32).clamp(0.0, if tall { 44.0 } else { 10.0 }).floor();
        for l in &mut lines {
            let dy = extra * f32::from(l.sec);
            l.at.y += dy;
            for c in &mut l.chips {
                c.1.y += dy;
            }
            for d in &mut l.desks {
                d.at.y += dy;
            }
        }
    }
    lines
}

/// The rows that fit in `b`, where no plan fits them all.
fn inside(lines: Vec<Line>, b: Rect) -> Vec<Line> {
    lines.into_iter().filter(|l| l.at.bottom() <= b.bottom()).collect()
}

/// One of NOW's entries: its label, value, what it says alone, its
/// actions' labels, and where its first action comes in NOW's order.
type Entry = (String, String, String, Vec<String>, usize);

/// `rows` of entries from `y`: each entry's words, its one action the row
/// itself, more as chips at its right (or under its words, where they'd
/// leave them a stub).
fn entry_lines(b: Rect, y: &mut f32, rows: Vec<Vec<Entry>>, row_h: f32, gap: f32, sec: u8, out: &mut Vec<Line>) {
    for row in rows {
        let half = ((b.w - 8.0) / row.len() as f32).floor();
        for (k, (label, value, alone, acts, first)) in row.into_iter().enumerate() {
            let cell = Rect::new(b.x + k as f32 * (half + 8.0), *y, half, row_h);
            let order = (first..first + acts.len()).collect();
            if acts.len() > 1 && cell.w - acts.iter().map(|l| chip_w(l) + 4.0).sum::<f32>() - 2.0 < WORDS_LEAST {
                // Its words over its chips, on a line a little shorter and
                // flush on them: beside them they'd be cut to a stub.
                let over = Rect::new(cell.x, *y, cell.w, (row_h - 6.0).max(22.0));
                out.push(Line { alone, ..Line::row(over, label, value, sec) });
                *y += over.h;
                let under = Rect::new(cell.x, *y, cell.w, row_h);
                out.push(Line { chips: chips(under, &acts), order, ..Line::row(under, "", "", sec) });
                continue;
            }
            let chips = if acts.len() > 1 { chips(cell, &acts) } else { acts.into_iter().map(|l| (l, cell)).collect() };
            out.push(Line { alone, chips, order, ..Line::row(cell, label, value, sec) });
        }
        *y += row_h + gap;
    }
}

/// NOW's rows in its body `b`: what runs and the quick timers; the sound (what
/// plays or Resume, then the output and the volume, each a value the dial
/// turns); the desktops and + New. The focus is the crown's.
fn now_lines(b: Rect, d: &StartData, tall: bool) -> Vec<Line> {
    // Of the plans that fit, the output and the volume a row each first;
    // then the desktops with room for their names and apps, the sections
    // named, the roomiest rows. The two side by side, or no volume row,
    // only where the desktops wouldn't fit else (rule 5.5).
    let mut best: Option<(f32, Vec<Line>, f32)> = None;
    let mut last = Vec::new();
    for sound in [SOUND_ROWS, SOUND_PAIRED, SOUND_NO_VOLUME] {
        if best.is_some() {
            break;
        }
        for heads in [true, false] {
            for &row in row_heights(tall) {
                for desks in [DESKS_COLUMN, DESKS_GRID, DESKS_STRIP] {
                    let (lines, bottom) = now_try(b, d, tall, Plan { row, heads, column: false, desks, sound });
                    if bottom > b.bottom() {
                        if sound == SOUND_ROWS {
                            last = lines;
                        }
                        continue;
                    }
                    let score = [20.0, 12.0, 0.0][usize::from(desks)] + if heads { 15.0 } else { 0.0 } + row / 10.0;
                    if best.as_ref().is_none_or(|x| score > x.0) {
                        best = Some((score, lines, bottom));
                    }
                }
            }
        }
    }
    match best {
        Some((_, lines, bottom)) => spread(lines, bottom, b, tall),
        None => inside(last, b),
    }
}

fn now_try(b: Rect, d: &StartData, tall: bool, p: Plan) -> (Vec<Line>, f32) {
    let mut out: Vec<Line> = Vec::new();
    let mut y = b.y;
    let gap = if tall { 6.0 } else { 2.0 };
    let mut sec = 0u8;
    let needs: usize = d.needs.iter().map(|n| n.actions.len()).sum();
    let acts = d.now_actions();
    // Where an action comes in NOW's own order (after what needs you).
    let at = |want: &SideAct| acts.iter().position(|(_, a)| a == want).map(|k| k - needs);
    let labels = |a: &super::super::super::ActivityView| a.actions.iter().map(|(l, _)| l.clone()).collect::<Vec<_>>();
    let head = |name: &str, y: &mut f32, out: &mut Vec<Line>, sec: u8| {
        if p.heads {
            let h = head_h(tall);
            out.push(Line { head: true, ..Line::row(Rect::new(b.x, *y, b.w, h), name, "", sec) });
            *y += h + 2.0;
        }
    };
    // What runs: the other timers and the copies; then the quick timers.
    let (focus, _) = timers(d);
    let mut runs: Vec<Entry> = Vec::new();
    for (i, t) in d.timers.iter().enumerate() {
        if Some(i) != focus {
            let said = format!("{} {}", t.title, t.value);
            runs.push(("TIMER".into(), said.clone(), said, labels(t), at(&SideAct::Activity(t.id.clone(), 0)).unwrap_or(0)));
        }
    }
    let mut copies: Vec<Entry> = Vec::new();
    for r in &d.running {
        let word = r.title.split_whitespace().next().unwrap_or("COPY").trim_end_matches("ing").to_uppercase();
        let word = if word.len() > 8 { "COPY".to_string() } else { word };
        let value = r.progress.map_or_else(|| r.value.clone(), |p| format!("{:.0}%", p * 100.0));
        let alone = format!("{} {value}", r.title.split_whitespace().next().unwrap_or("Copying"));
        copies.push((word, value, alone, labels(r), at(&SideAct::Activity(r.id.clone(), 0)).unwrap_or(0)));
    }
    let quick: Vec<(String, usize)> = acts
        .iter()
        .enumerate()
        .filter_map(|(k, (_, a))| match a {
            SideAct::StartTimer(m) => Some((format!("{m} MIN"), k - needs)),
            SideAct::Stopwatch => Some(("STOPWATCH".to_string(), k - needs)),
            _ => None,
        })
        .collect();
    if !runs.is_empty() || !copies.is_empty() || !quick.is_empty() {
        head(if copies.is_empty() { "TIMERS" } else { "TIMERS · COPIES" }, &mut y, &mut out, sec);
        // Tall: a row each. Short: the rows that run one thing two to a row.
        let mut rows: Vec<Vec<Entry>> = Vec::new();
        if tall {
            rows.extend(runs.into_iter().chain(copies).map(|e| vec![e]));
        } else {
            let (single, multi): (Vec<Entry>, Vec<Entry>) = runs.into_iter().chain(copies).partition(|e| e.3.len() <= 1);
            rows.extend(single.chunks(2).map(<[Entry]>::to_vec));
            rows.extend(multi.into_iter().map(|e| vec![e]));
        }
        entry_lines(b, &mut y, rows, p.row, gap, sec, &mut out);
        if !quick.is_empty() {
            // The stopwatch a little wider; the minutes alone where "15 MIN"
            // won't fit; and the stopwatch on a row of its own where it won't.
            let weight = |l: &str| if l == "STOPWATCH" { 1.7 } else { 1.0 };
            let unit = |row: &[(String, usize)]| (b.w - 6.0 * (row.len() as f32 - 1.0)) / row.iter().map(|(l, _)| weight(l)).sum::<f32>();
            let rows: Vec<&[(String, usize)]> = if quick.len() > 1 && unit(&quick) * 1.7 < chip_w("STOPWATCH") - 4.0 && quick.last().is_some_and(|(l, _)| l == "STOPWATCH") { vec![&quick[..quick.len() - 1], &quick[quick.len() - 1..]] } else { vec![&quick[..]] };
            for row in rows {
                let u = unit(row);
                let bare = u < chip_w("15 MIN");
                let mut x = b.x;
                let mut placed = Vec::new();
                for (l, _) in row {
                    let w = (u * weight(l)).floor();
                    let said = if bare { l.trim_end_matches(" MIN").to_string() } else { l.clone() };
                    placed.push((said, Rect::new(x, y + 3.0, w, p.row - 6.0)));
                    x += w + 6.0;
                }
                out.push(Line { chips: placed, order: row.iter().map(|(_, k)| *k).collect(), ..Line::row(Rect::new(b.x, y, b.w, p.row), "", "", sec) });
                y += p.row + gap;
            }
        }
        sec += 1;
    }
    // The sound.
    {
        head("SOUND", &mut y, &mut out, sec);
        if d.no_sound() {
            let r = Rect::new(b.x, y, b.w, p.row);
            out.push(Line { alone: "Sound settings".into(), ..Line::row(r, "NO DEVICE", "Sound settings", sec) }.acting(at(&SideAct::SoundSettings)));
            y += p.row + gap;
        }
        if let Some(pl) = &d.playing {
            let pacts = pl.acts();
            let first = at(&pacts[0].1).unwrap_or(0);
            let names: Vec<String> = pacts.iter().map(|(l, _)| l.to_string()).collect();
            entry_lines(b, &mut y, vec![vec![("PLAY".into(), pl.title.clone(), pl.title.clone(), names, first)]], p.row, gap, sec, &mut out);
        } else if let Some(last) = &d.last_player {
            let r = Rect::new(b.x, y, b.w, p.row);
            out.push(Line::row(r, "RESUME", last.title.clone(), sec).acting(at(&SideAct::Resume)));
            y += p.row + gap;
        }
        if let Some(s) = &d.sound {
            let level = if s.muted { "muted".to_string() } else { format!("{}%", s.percent) };
            if p.sound == SOUND_PAIRED {
                // Side by side: the volume the narrower, with no meter.
                let vw = (b.w * 0.4).floor();
                let ow = b.w - vw - 8.0;
                out.push(Line { turn: true, ..Line::row(Rect::new(b.x, y, ow, p.row), "OUTPUT", s.output.clone(), sec) }.acting(at(&SideAct::Output(true))));
                out.push(Line { turn: true, ..Line::row(Rect::new(b.x + ow + 8.0, y, vw, p.row), "VOLUME", level, sec) }.acting(at(&SideAct::Volume(0))));
                y += p.row + gap;
            } else {
                let r = Rect::new(b.x, y, b.w, p.row);
                out.push(Line { turn: true, ..Line::row(r, "OUTPUT", s.output.clone(), sec) }.acting(at(&SideAct::Output(true))));
                y += p.row + gap;
                if p.sound == SOUND_ROWS {
                    let r = Rect::new(b.x, y, b.w, p.row);
                    out.push(Line { turn: true, meter: (!s.muted).then_some(s.percent), ..Line::row(r, "VOLUME", level, sec) }.acting(at(&SideAct::Volume(0))));
                    y += p.row + gap;
                }
            }
        }
        sec += 1;
    }
    // The desktops, each its own box, and + New.
    let new = at(&SideAct::NewDesktop);
    if !d.desktops.is_empty() || new.is_some() {
        head("DESKTOPS", &mut y, &mut out, sec);
        let most = if new.is_some() { 3 } else { 4 };
        let shown: Vec<(usize, &super::super::data::Desk)> = d.desktops.iter().enumerate().take(most).collect();
        let n = shown.len() + usize::from(new.is_some());
        // Across: all in one strip, or two to a row.
        let across = match p.desks {
            DESKS_COLUMN => 1,
            DESKS_GRID => 2,
            _ => n.max(1),
        };
        // A box shows its apps from 40 high.
        let h = if p.desks == DESKS_STRIP { if tall { p.row.max(34.0) } else { 28.0 } } else { p.row.max(40.0) };
        let w = ((b.w - 5.0 * (across as f32 - 1.0)) / across as f32).floor();
        let top = y;
        let mut boxes = Vec::new();
        let mut order = Vec::new();
        let place = |k: usize| Rect::new(b.x + (k % across) as f32 * (w + 5.0), top + (k / across) as f32 * (h + gap), w, h);
        for (k, desk) in &shown {
            boxes.push(DeskBox { name: format!("{} {}", k + 1, desk.name), apps: desk.apps.join(", "), at: place(*k), current: desk.current, new: false });
            if !desk.current {
                order.extend(at(&SideAct::Desktop(desk.id)));
            }
        }
        if let Some(k) = new {
            boxes.push(DeskBox { name: "+ New".into(), apps: String::new(), at: place(shown.len()), current: false, new: true });
            order.push(k);
        }
        y = boxes.iter().map(|d| d.at.bottom()).fold(y, f32::max) + gap;
        out.push(Line { desks: boxes, order, ..Line::row(Rect::new(b.x, top, b.w, y - gap - top), "", "", sec) });
    }
    let bottom = if out.is_empty() { b.y } else { y - gap };
    (out, bottom)
}

/// What needs you, in AROUND: its box and its buttons, each said and where.
type Need = Option<(Rect, Vec<(String, Rect)>)>;

/// AROUND's rows in its body `b`: Inbox (what needs you, then the notices, or
/// all clear); Today (the weather, then the calendar, or the files GO doesn't
/// show, `skip` being those it does); Links, each row a way in.
fn around_lines(b: Rect, d: &StartData, tall: bool, skip: &[usize]) -> (Need, Vec<Line>) {
    // Of the plans that fit, the one showing the most; then with the
    // sections named, Links a row each, the rows roomiest.
    let mut best: Option<(usize, Need, Vec<Line>, f32)> = None;
    for heads in [true, false] {
        for &row in row_heights(tall).iter().filter(|r| **r <= if tall { 40.0 } else { 30.0 }) {
            for paired in [false, true] {
                let (need, lines, bottom, shown) = around_try(b, d, tall, Plan { row, heads, column: paired, desks: 0, sound: SOUND_ROWS }, skip);
                if bottom > b.bottom() {
                    continue;
                }
                let score = shown * 4 + usize::from(heads) * 2 + usize::from(!paired) * 6;
                if best.as_ref().is_none_or(|x| score > x.0) {
                    best = Some((score, need, lines, bottom));
                }
            }
        }
    }
    match best {
        Some((_, need, lines, bottom)) => (need, spread(lines, bottom, b, tall)),
        None => {
            let least = *row_heights(tall).last().unwrap_or(&26.0);
            let (need, lines, _, _) = around_try(b, d, tall, Plan { row: least, heads: false, column: true, desks: 0, sound: SOUND_ROWS }, skip);
            (need, inside(lines, b))
        }
    }
}

/// AROUND's rows for plan `p` (`column`: Links two to a row): what needs
/// you and Links always; then, while there's room, by what matters most: a
/// notice, a meeting to join, the weather, more notices, Today's files,
/// the day's other events, a calendar to link. Laid in Inbox, Today, Links
/// order; with how far down they reach and how many of those it shows.
fn around_try(b: Rect, d: &StartData, tall: bool, p: Plan, skip: &[usize]) -> (Need, Vec<Line>, f32, usize) {
    let gap = if tall { 6.0 } else { 4.0 };
    let step = p.row + gap;
    let hh = if p.heads { head_h(tall) + 2.0 } else { 0.0 };
    let acts = d.around_actions();
    let at = |want: &SideAct| acts.iter().position(|(_, a)| a == want);
    // What needs you: its box, narrow with what it comes from on a line of its own.
    let need_h = if b.w - 2.0 * 78.0 - 14.0 < 110.0 { 84.0 } else { 62.0 };
    let has_need = !d.needs.is_empty();
    let links = (usize::from(d.power.is_some()) + usize::from(d.network.is_some()) + d.bluetooth.len() + usize::from(d.dial.is_some())).max(1);
    let link_rows = if p.column { links.div_ceil(2) } else { links };
    // What's always there.
    let notices: Vec<&super::super::data::Notice> = d.notices.iter().take(3).collect();
    let first_notice_kept = !has_need && !notices.is_empty();
    // An otherwise empty Inbox: the clipboard's texts, the first always.
    let clips = d.inbox_clips();
    let mut used = hh + if has_need { need_h + gap } else { step };
    if links > 0 {
        used += hh + link_rows as f32 * step;
    }
    // Then, while there's room: (section, which).
    #[derive(Clone, Copy, PartialEq)]
    enum Item {
        Notice(usize),
        Clip(usize),
        Join(usize),
        Weather,
        File(usize),
        Event(usize),
        Hint,
        Downloads,
    }
    let files: Vec<(usize, &super::super::data::FileItem)> = if d.events.is_empty() { d.today_files().into_iter().enumerate().filter(|(k, _)| !skip.contains(k)).collect() } else { Vec::new() };
    let mut wish: Vec<Item> = Vec::new();
    if has_need {
        wish.extend(notices.first().map(|_| Item::Notice(0)));
    }
    wish.extend(d.events.iter().enumerate().filter(|(_, e)| e.join.is_some()).map(|(k, _)| Item::Join(k)));
    if d.weather.is_some() && d.wants_weather() {
        wish.push(Item::Weather);
    }
    wish.extend((1..notices.len()).map(Item::Notice));
    wish.extend((1..clips.len()).map(Item::Clip));
    wish.extend(files.iter().map(|(k, _)| Item::File(*k)));
    wish.extend(d.events.iter().enumerate().filter(|(_, e)| e.join.is_none()).take(2).map(|(k, _)| Item::Event(k)));
    if d.events.is_empty() && d.calendar_hint {
        wish.push(Item::Hint);
    }
    if d.wants_downloads() {
        wish.push(Item::Downloads);
    }
    let mut chosen: Vec<Item> = Vec::new();
    let mut today_paid = false;
    for item in wish {
        let today = !matches!(item, Item::Notice(_) | Item::Clip(_));
        let cost = step + if today && !today_paid { hh } else { 0.0 };
        if b.y + used + cost - gap <= b.bottom() {
            used += cost;
            today_paid |= today;
            chosen.push(item);
        }
    }
    let shown = chosen.len();
    let has = |i: Item| chosen.contains(&i);
    // Laid in order.
    let mut y = b.y;
    let mut sec = 0u8;
    let mut out: Vec<Line> = Vec::new();
    let head = |name: &str, y: &mut f32, out: &mut Vec<Line>, sec: u8| {
        if p.heads {
            let h = head_h(tall);
            out.push(Line { head: true, ..Line::row(Rect::new(b.x, *y, b.w, h), name, "", sec) });
            *y += h + 2.0;
        }
    };
    let row = |y: &mut f32| {
        let r = Rect::new(b.x, *y, b.w, p.row);
        *y += step;
        r
    };
    head("INBOX", &mut y, &mut out, sec);
    let need = d.needs.first().map(|n| {
        let at = Rect::new(b.x, y, b.w, need_h);
        y += need_h + gap;
        let labels: Vec<String> = n.actions.iter().take(2).map(|(l, _)| l.clone()).collect();
        let buttons = labels.iter().enumerate().map(|(k, l)| (l.clone(), Rect::new(at.right() - (labels.len() - k) as f32 * 78.0 - 4.0, at.bottom() - 26.0, 74.0, 22.0))).collect();
        (at, buttons)
    });
    for (k, n) in notices.iter().enumerate() {
        if (k == 0 && first_notice_kept) || has(Item::Notice(k)) {
            let mut l = Line::row(row(&mut y), n.app.to_uppercase(), n.text.clone(), sec).acting(at(&SideAct::Note(n.id)));
            // Alone, the app is named as it names itself.
            l.alone = format!("{} · {}", n.app, n.text);
            out.push(l);
        }
    }
    for (k, c) in clips.iter().enumerate() {
        if k == 0 || has(Item::Clip(k)) {
            let mut l = Line::row(row(&mut y), if c.pinned { "PINNED" } else { "COPIED" }, c.text.clone(), sec).acting(at(&SideAct::Clip(c.id.clone())));
            l.alone = c.text.clone();
            out.push(l);
        }
    }
    if !has_need && notices.is_empty() && clips.is_empty() {
        out.push(Line::row(row(&mut y), if p.heads { "" } else { "INBOX" }, "All clear", sec));
    }
    sec += 1;
    if today_paid {
        head("TODAY", &mut y, &mut out, sec);
        if has(Item::Weather) {
            out.push(Line::row(row(&mut y), "WEATHER", d.weather.clone().unwrap_or_default(), sec));
        }
        for (k, e) in d.events.iter().enumerate() {
            if let (true, Some(link)) = (has(Item::Join(k)), &e.join) {
                out.push(Line::row(row(&mut y), "JOIN", format!("{} {}", e.at, e.title), sec).acting(at(&SideAct::Join(link.clone()))));
            }
        }
        for (k, e) in d.events.iter().enumerate() {
            if has(Item::Event(k)) {
                out.push(Line::row(row(&mut y), e.at.clone(), e.title.clone(), sec));
            }
        }
        for (k, f) in &files {
            if has(Item::File(*k)) {
                let kind = if d.downloads.iter().any(|x| x.path == f.path) { "DOWNLOAD" } else { "RECENT" };
                out.push(Line::row(row(&mut y), kind, f.name.clone(), sec).acting(at(&SideAct::File(f.path.clone()))));
            }
        }
        if has(Item::Hint) {
            out.push(Line::row(row(&mut y), "CALENDAR", "Link a calendar", sec).acting(at(&SideAct::LinkCalendar)));
        }
        if has(Item::Downloads) {
            out.push(Line::row(row(&mut y), "FOLDER", "Open Downloads", sec).acting(at(&SideAct::OpenDownloads)));
        }
        sec += 1;
    }
    // Links: each a way in.
    if links > 0 {
        head("LINKS", &mut y, &mut out, sec);
        // Two to a row, each says what it must in short ("76%", "Media").
        let short = p.column;
        let mut all: Vec<(&str, String, Option<usize>)> = Vec::new();
        if let Some(pw) = d.power {
            let said = if short { format!("{}%", pw.percent) } else { format!("{}% {}", pw.percent, if pw.charging { "charging" } else { "on battery" }) };
            all.push(("POWER", said, at(&SideAct::Power)));
        }
        if let Some(n) = &d.network {
            all.push(("WI-FI", n.name.clone(), at(&SideAct::Wifi)));
        }
        for bt in &d.bluetooth {
            all.push(("BLUETOOTH", bt.battery.map_or_else(|| bt.name.clone(), |p| format!("{} {p}%", bt.name)), at(&SideAct::Pair(bt.name.clone(), false))));
        }
        if let Some(dial) = &d.dial {
            let said = match (dial.linked, short) {
                (true, true) => dial.profile.clone(),
                (true, false) => format!("linked · {}", dial.profile),
                (false, _) => "not linked".into(),
            };
            all.push(("DIAL", said, at(&SideAct::Dial)));
        }
        // Nothing linked: Windows' Bluetooth & devices.
        if d.no_links() {
            all.push(("NOTHING LINKED", "Bluetooth & devices".into(), at(&SideAct::Devices)));
        }
        let per = if p.column { 2 } else { 1 };
        for pair in all.chunks(per) {
            let r = row(&mut y);
            let w = ((r.w - 8.0 * (per as f32 - 1.0)) / per as f32).floor();
            for (k, (label, value, act)) in pair.iter().enumerate() {
                let cell = Rect::new(r.x + k as f32 * (w + 8.0), r.y, w, r.h);
                let line = Line::row(cell, *label, value.clone(), sec).acting(*act);
                // Short, or a way to settings: alone, it says only the value.
                out.push(if short || *label == "NOTHING LINKED" { Line { alone: value.clone(), ..line } } else { line });
            }
        }
    }
    let bottom = (y - gap).max(b.y);
    (need, out, bottom, shown)
}

/// GO's body: the input line, the top hit, the results and, on a tall
/// sheet with room, the pins.
struct Centre {
    line: Rect,
    hit: Rect,
    rows: Vec<Rect>,
    /// At rest, the rows the rest list leaves empty hold Today's files: each
    /// one's row, which of `today_files` it is, and where it comes in AROUND's
    /// order.
    files: Vec<(Rect, usize, Option<usize>)>,
    pins: Option<Rect>,
    /// The dial strip: at GO's foot over its verdict where it fits, else on one
    /// line inside the verdict's box (`inline`).
    strip: Option<Rect>,
    inline: bool,
    query: f32,
    title: f32,
}

fn centre(g: &Geo, view: &View) -> Centre {
    let s = slab(g.go, g.tall, true);
    let b = s.body;
    let d = &view.side.data;
    let (q, hit_h) = if g.tall { (70.0, 166.0) } else { (52.0, 78.0) };
    let line = Rect::new(b.x, b.y, b.w, q);
    let hit = Rect::new(b.x, line.bottom() + 8.0, b.w, hit_h);
    // The rows that fit above `bottom`, and those of what's found.
    let slots = |bottom: f32| (((bottom - hit.bottom() - 8.0) / 28.0).floor().max(0.0) as usize).min(4);
    let fit = |bottom: f32| slots(bottom).min(view.rows.len().saturating_sub(1));
    // The dial strip takes the body's foot while two rows of what's found
    // (or all there are) still show over it: what's found comes first.
    // Else it's said on one line in the verdict's box.
    let with_strip = b.bottom() - STRIP_H - 6.0;
    let in_body = with_strip >= hit.bottom() && fit(with_strip) >= fit(b.bottom()).min(2);
    let (strip, inline) = if in_body {
        (Some(Rect::new(b.x, b.bottom() - STRIP_H, b.w, STRIP_H)), false)
    } else {
        let f = s.foot;
        let w = (f.w * 0.58).round();
        (Some(Rect::new(f.right() - 10.0 - w, f.y + 4.0, w, f.h - 8.0)), true)
    };
    let bottom = if inline { b.bottom() } else { b.bottom() - STRIP_H - 6.0 };
    let n = fit(bottom);
    let row_at = |k: usize| Rect::new(b.x, hit.bottom() + 8.0 + k as f32 * 28.0, b.w, 28.0);
    let rows: Vec<Rect> = (0..n).map(row_at).collect();
    let mut files = Vec::new();
    if view.line.is_empty() && d.events.is_empty() {
        let acts = d.around_actions();
        let free = slots(bottom).saturating_sub(n);
        let listed = |name: &str| view.rows.iter().any(|r| r.title.eq_ignore_ascii_case(name));
        for (k, f) in d.today_files().into_iter().enumerate().filter(|(_, f)| !listed(&f.name)).take(free) {
            files.push((row_at(n + files.len()), k, acts.iter().position(|(_, a)| *a == SideAct::File(f.path.clone()))));
        }
    }
    let used = files.last().map(|f| f.0.bottom()).or_else(|| rows.last().map(|r| r.bottom())).unwrap_or(hit.bottom() + 8.0);
    let pins = (g.tall && !d.pins.is_empty() && bottom - used >= 69.0 + 8.0).then(|| Rect::new(b.x, bottom - 69.0, b.w, 69.0));
    let (title, _) = title_range(g.tall, b.w);
    Centre { line, hit, rows, files, pins, strip, inline, query: if g.tall { QUERY.0 } else { QUERY.1 }, title }
}

/// The verdict lamp an act lights on GO's foot: at its right, or left of
/// the strip where that's in the box.
fn lamp_at(c: &Centre, foot: Rect) -> Rect {
    let right = if c.inline { c.strip.map_or(foot.right(), |s| s.x - 6.0) } else { foot.right() };
    Rect::new(right - 30.0, foot.y + (foot.h - 18.0) / 2.0, 18.0, 18.0)
}

/// The crown's focus: at rest, the length to start, a value the dial turns; its
/// digits and the words under them.
fn focus_spot(g: &Geo) -> Rect {
    let c = g.crown;
    let top = c.y + 22.0;
    let hint_bottom = top + (digits_size(g) * 1.34).ceil() + 2.0 + 15.0;
    Rect::new(c.x + 16.0, top, c.w - 32.0, hint_bottom.min(c.bottom() - 3.0) - top)
}

/// The running focus's buttons (+5 MIN, STOP), stacked at the crown's right
/// beside its digits.
fn crown_chips(g: &Geo, n: usize) -> Vec<Rect> {
    let c = g.crown;
    let top = c.y + 24.0;
    let all = (digits_size(g) * 1.34).ceil() - 4.0;
    let h = ((all - 4.0 * (n as f32 - 1.0)) / n.max(1) as f32).floor();
    (0..n).map(|k| Rect::new(c.right() - 20.0 - 80.0, top + k as f32 * (h + 4.0), 80.0, h)).collect()
}

/// The crown's spots, by where they come in NOW's order: the running
/// focus's buttons, else the focus to start.
fn crown_spots(g: &Geo, d: &StartData) -> Vec<(usize, Rect)> {
    let acts = d.now_actions();
    match timers(d).0.map(|k| &d.timers[k]) {
        Some(f) => acts.iter().position(|(_, a)| *a == SideAct::Activity(f.id.clone(), 0)).map_or_else(Vec::new, |first| crown_chips(g, f.actions.len()).into_iter().enumerate().map(|(j, r)| (first + j, r)).collect()),
        None => acts.iter().position(|(_, a)| matches!(a, SideAct::StartFocus(_))).map_or_else(Vec::new, |k| vec![(k, focus_spot(g))]),
    }
}

/// Tribunal's modules for `view`: the side slab the highlight is in stands
/// forward; AROUND for a call, its lean eased to 12°. The cursor rides the
/// module its spot is on.
pub(crate) fn mods(b: &SheetBox, view: &View) -> Vec<Module> {
    let g = geo(b);
    let d = &view.side.data;
    let calling = !d.needs.is_empty();
    let frame = rig::frame(b);
    let kw = Tier::Wing.depth().scale;
    let (spots, _) = spots_of(&g, view);
    let on = |spot: Spot| spots.iter().find(|(p, _)| *p == spot).map(|(_, (m, _))| *m);
    let lit = view.lit_side().and_then(on);
    let cursor = on(view.spot);
    let mut out = Vec::new();
    if let Some(r) = g.now {
        out.push(Module::new(NOW.0, r, Tier::Wing, Material::Frost).leaning(LEAN).holding([NOW_BODY, VERDICTS[0]]));
    }
    if let Some(r) = g.around {
        let lean = if calling { -CALL_LEAN } else { -LEAN };
        out.push(Module::new(AROUND.0, r, Tier::Wing, Material::Frost).leaning(lean).holding([AROUND_BODY, VERDICTS[2]]));
    }
    out.push(
        Module::new(GO.0, g.go, Tier::Main, Material::Screen)
            .cut([12.0, 12.0, 0.0, 0.0], b.form)
            .holding([GO_HEAD, VERDICTS[1], PartId::Line, PartId::Caret, PartId::Results, RESULTS, PINS_ROW, LAMP, PartId::Strip]),
    );
    out.push(Module::new(CROWN.0, g.crown, Tier::Crown, Material::Island).cut([0.0, 0.0, 12.0, 12.0], b.form).holding([PartId::Crown, TIME, FLICKER, RING]));
    let _ = kw;
    // The machine: GO holds its bolts.
    for m in out.iter_mut().filter(|m| m.id == GO) {
        m.parts.extend(BOLTS);
    }
    // The struts ride GO, as does Run's row thrown; the countdown's flap
    // leaves ride the crown.
    let mut go_riders: Vec<PartId> = struts(&g).iter().flat_map(|(k, n, _)| [STRUT_RODS[*k][*n], STRUT_BARRELS[*k][*n]]).collect();
    if view.run.is_some() {
        go_riders.extend(deck::RUN_LINES.iter().chain(&[deck::RUN_RAIL, deck::RUN_TILE, deck::RUN_IMPACT]));
    }
    let crown_riders: Vec<PartId> = if view.flips.iter().any(|(id, _)| *id == FLAP_COUNTDOWN) { (0..8).flat_map(|n| [deck::flap_leaf(FLAP_COUNTDOWN, n, false), deck::flap_leaf(FLAP_COUNTDOWN, n, true)]).collect() } else { Vec::new() };
    out.into_iter()
        .map(|m| {
            let m = if m.id == GO { m.ridden_by(go_riders.clone()) } else if m.id == CROWN { m.ridden_by(crown_riders.clone()) } else { m };
            let stance = if m.id == AROUND && calling {
                Stance::Call
            } else if Some(m.id) == lit && m.id != GO {
                Stance::Forward
            } else {
                Stance::Rest
            };
            let m = Module { stance, ..m }.framed(frame);
            if cursor == Some(m.id) { m.ridden_by(CURSOR) } else { m }
        })
        .collect()
}

/// Every spot that does something: the module it's on and where it's laid
/// out there; and how many pins show. In the order the groups count them.
/// Each spot, the module it's on, and where it's laid out there.
type Spots = Vec<(Spot, (ModId, Rect))>;

fn spots_of(g: &Geo, view: &View) -> (Spots, usize) {
    let d = &view.side.data;
    let c = centre(g, view);
    let mut out = Vec::new();
    if !view.rows.is_empty() {
        out.push((Spot { group: Group::Centre, at: 0 }, (GO, c.hit)));
    }
    out.extend(c.rows.iter().enumerate().map(|(k, r)| (Spot { group: Group::Centre, at: k + 1 }, (GO, *r))));
    let pins = c.pins.map_or(0, |_| d.pins.len().min(PINS));
    let from = out.len();
    if let Some(r) = c.pins {
        out.extend((0..pins).map(|k| (Spot { group: Group::Centre, at: from + k }, (GO, pin_spot(r, k, pins)))));
    }
    let kw = Tier::Wing.depth().scale;
    // NOW: what needs you (AROUND's buttons), then the crown's focus, then
    // NOW's own rows top to bottom: the dial steps through them so.
    let mut now = 0;
    let skip: Vec<usize> = c.files.iter().map(|f| f.1).collect();
    let around_b = g.around.map(|r| slab(laid(r, kw), g.tall, false).body);
    let (need, around) = around_b.map(|b| around_lines(b, d, g.tall, &skip)).unwrap_or((None, Vec::new()));
    for (i, n) in d.needs.iter().enumerate() {
        for j in 0..n.actions.len() {
            if let Some((_, r)) = need.as_ref().filter(|_| i == 0).and_then(|(_, buttons)| buttons.get(j)) {
                out.push((Spot { group: Group::Now, at: now }, (AROUND, *r)));
            }
            now += 1;
        }
    }
    for (k, r) in crown_spots(g, d) {
        out.push((Spot { group: Group::Now, at: k }, (CROWN, r)));
    }
    if let Some(b) = g.now.map(|r| slab(laid(r, kw), g.tall, false).body) {
        for line in now_lines(b, d, g.tall) {
            let places = line.chips.iter().map(|(_, r)| *r).chain(line.desks.iter().filter(|d| !d.current).map(|d| d.at));
            out.extend(line.order.iter().zip(places).map(|(k, r)| (Spot { group: Group::Now, at: now + k }, (NOW, r))));
        }
    }
    // AROUND: Today's files GO shows at rest, under its rows; then AROUND's own.
    out.extend(c.files.iter().filter_map(|(r, _, at)| at.map(|at| (Spot { group: Group::Around, at }, (GO, *r)))));
    for line in &around {
        out.extend(line.order.iter().zip(&line.chips).map(|(k, (_, r))| (Spot { group: Group::Around, at: *k }, (AROUND, *r))));
    }
    (out, pins)
}

/// A slab's frame drawn over its face: the accent bar along its top, its
/// number and name in the head, and its verdict at the foot (its own part).
fn head(g: &Gfx, s: &Slab, n: u8, word: &str, focus: bool) {
    let tk = &g.theme;
    let h = s.head;
    let num = Rect::new(h.x, h.y, (h.h * 0.86).round(), h.h);
    // The vote chip, a flap cell.
    vote(g, num, &n.to_string(), mech::Half::Whole);
    // A display face's line is about 1.45 times its size: each fits its box.
    let tallest = (h.h / 1.5).floor().min(if h.h > 50.0 { HEAD_MOST.0 } else { HEAD_MOST.1 });
    let room = h.w - num.w - 14.0;
    let size = ((room / (word.chars().count() as f32 * 0.95)).floor()).clamp(20.0, if h.h > 50.0 { 46.0 } else { 34.0 }).min(tallest);
    let face = Type::display(size).weight(800);
    words(g, &fit(g, word, face, room), face, Rect::new(num.right() + 14.0, h.y, room, h.h), if focus { tk.accent } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// The bar of accent along a slab's top edge, in its layout `l`.
fn top_bar(g: &Gfx, l: Rect) {
    g.fill_round(rect(l.x, l.y, l.w, 5.0), 0.0, g.theme.accent, 1.0);
}

/// A verdict at a slab's foot: RUNNING, READY, NEEDS YOU.
fn verdict(g: &Gfx, f: Rect, said: &str, kind: u8, room: f32) {
    let tk = &g.theme;
    let (fill, ink, edge) = match kind {
        1 => (None, tk.accent, tk.accent),
        2 => (Some(tk.signal), ink_on(g, tk.signal), tk.signal),
        _ => (None, tk.soft, tk.line_strong),
    };
    if let Some(fill) = fill {
        g.fill_round(d2d(f), 0.0, fill, 1.0);
    }
    g.stroke_round(rect(f.x + 1.0, f.y + 1.0, f.w - 2.0, f.h - 2.0), 0.0, edge, 1.0, 2.0);
    // Its words in `room` from its left: what the strip leaves, where it's inside.
    let w = room.min(f.w) - 24.0;
    let face = Type::display((f.h * 0.52).round().min((w / (said.chars().count() as f32 * 0.78)).floor()).min((f.h / 1.5).floor())).weight(800);
    words(g, &fit(g, said, face, w), face, Rect::new(f.x + 12.0, f.y, w, f.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// A row: its label at the left, its value at the right; lit while it's
/// what's chosen. A label is shown whole or not at all: where label and
/// value won't both fit whole, the value steps down a size or two; then the
/// row says `alone` (what it says without its label), stepping down the
/// same way, and only at the least size is that cut short.
fn kv(g: &Gfx, r: Rect, label: &str, value: &str, alone: &str, lit: bool) {
    let tk = &g.theme;
    if lit {
        hot(g, r);
    }
    g.line((r.x, r.y + 0.5), (r.right(), r.y + 0.5), tk.line, 1.0, 1.0);
    let ink = if lit { tk.hot_ink } else { tk.ink };
    let room = r.w - 4.0;
    let sizes = [VALUE.size, 14.0, 13.0];
    let lw = if label.is_empty() { 0.0 } else { deck::width(g, label, LABEL) + 12.0 };
    for size in sizes {
        let face = Type::ui(size);
        if lw + deck::width(g, value, face) <= room {
            if lw > 0.0 {
                words(g, label, LABEL, Rect::new(r.x + 2.0, r.y, lw, r.h), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
            }
            words(g, value, face, Rect::new(r.x + 2.0 + lw, r.y, room - lw, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
            return;
        }
    }
    let alone = if alone.is_empty() { value } else { alone };
    let size = sizes.into_iter().find(|s| deck::width(g, alone, Type::ui(*s)) <= room).unwrap_or(13.0);
    let face = Type::ui(size);
    words(g, &fit(g, alone, face, room), face, Rect::new(r.x + 2.0, r.y, room, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// A chip: its label, lit or not.
fn chip_at(g: &Gfx, r: Rect, label: &str, lit: bool) {
    let tk = &g.theme;
    if lit {
        hot(g, r);
    } else {
        g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
    }
    let face = Type::mono(12.0).spaced(0.08);
    words(g, &fit(g, label, face, r.w - 6.0), face, r, if lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
}

/// A section's name: in the accent, a rule running on from it.
fn section(g: &Gfx, line: &Line) {
    let tk = &g.theme;
    let r = line.at;
    let w = deck::width(g, &line.label, LABEL);
    words(g, &line.label, LABEL, Rect::new(r.x + 2.0, r.y, w + 4.0, r.h), legible(tk.accent, faces(tk).0), 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    let mid = (r.y + r.h / 2.0).round() + 0.5;
    if r.x + w + 14.0 < r.right() {
        g.line((r.x + w + 12.0, mid), (r.right(), mid), tk.line, 1.0, 1.0);
    }
}

/// A row of one action, or one that only says: a value held shows its
/// arrows; the volume its meter under its words where the row has room.
fn row(g: &Gfx, line: &Line, lit: Option<Rect>, locked: bool) {
    let tk = &g.theme;
    let is_lit = line.chips.first().is_some_and(|(_, r)| lit == Some(*r));
    let value = if is_lit && locked && line.turn { format!("◂ {} ▸", line.value) } else { line.value.clone() };
    let r = line.at;
    match line.meter.filter(|_| r.h >= 40.0) {
        Some(level) => {
            if is_lit {
                hot(g, r);
            }
            kv(g, Rect::new(r.x, r.y, r.w, r.h - 12.0), &line.label, &value, &line.alone, is_lit);
            let (n, gap) = (20usize, 3.0);
            let cw = ((r.w - 4.0 - gap * (n as f32 - 1.0)) / n as f32).floor();
            let on = (f32::from(level) / 100.0 * n as f32).round() as usize;
            let ink = if is_lit { tk.hot_ink } else { legible(tk.accent, faces(tk).0) };
            for k in 0..n {
                let x = r.x + 2.0 + k as f32 * (cw + gap);
                g.fill_round(rect(x, r.bottom() - 10.0, cw, 5.0), 0.0, ink, if k < on { 1.0 } else { 0.2 });
            }
        }
        None => kv(g, r, &line.label, &value, &line.alone, is_lit),
    }
}

/// NOW's body.
fn now_body(g: &Gfx, b: Rect, view: &View, tall: bool, lit: Option<Rect>) {
    let tk = &g.theme;
    for line in now_lines(b, &view.side.data, tall) {
        if line.head {
            section(g, &line);
        } else if !line.desks.is_empty() {
            for d in &line.desks {
                let r = d.at;
                let is_lit = lit == Some(r);
                if is_lit {
                    hot(g, r);
                } else {
                    g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, if d.current { tk.cool } else { tk.line_strong }, 1.0, 1.0);
                }
                let ink = if is_lit {
                    tk.hot_ink
                } else if d.current {
                    tk.cool
                } else if d.new {
                    tk.soft
                } else {
                    tk.ink
                };
                // Its apps under its name, where the box has room.
                if r.h >= 40.0 && !d.apps.is_empty() {
                    let half = ((r.h - 8.0) / 2.0).floor();
                    words(g, &fit(g, &d.name, Type::ui(15.0), r.w - 16.0), Type::ui(15.0), Rect::new(r.x + 8.0, r.y + 4.0, r.w - 16.0, half), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                    words(g, &fit(g, &d.apps, Type::ui(12.0), r.w - 16.0), Type::ui(12.0), Rect::new(r.x + 8.0, r.y + 4.0 + half, r.w - 16.0, half), if is_lit { tk.hot_line } else { tk.soft }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                } else {
                    // Narrow, its name without its number, else its number
                    // alone ("+" for New), before anything's cut short.
                    let face = Type::ui(13.0);
                    let (num, bare) = d.name.split_once(' ').unwrap_or(("", d.name.as_str()));
                    let said = [d.name.as_str(), bare, num].into_iter().find(|w| !w.is_empty() && deck::width(g, w, face) <= r.w - 10.0).map_or_else(|| fit(g, num, face, r.w - 10.0), str::to_string);
                    words(g, &said, face, Rect::new(r.x + 5.0, r.y, r.w - 10.0, r.h), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
            }
        } else if line.chips.len() > 1 || (line.label.is_empty() && line.value.is_empty() && !line.chips.is_empty()) {
            // Its words beside its chips, unless they're on the line above
            // (or it's chips alone: the quick timers).
            if !(line.label.is_empty() && line.value.is_empty()) {
                let room = Rect::new(line.at.x, line.at.y, line.chips[0].1.x - line.at.x - 6.0, line.at.h);
                kv(g, room, &line.label, &line.value, &line.alone, false);
            }
            for (label, r) in &line.chips {
                chip_at(g, *r, label, lit == Some(*r));
            }
        } else {
            row(g, &line, lit, view.locked);
        }
    }
}

/// AROUND's body.
fn around_body(g: &Gfx, b: Rect, view: &View, tall: bool, lit: Option<Rect>, skip: &[usize]) {
    let tk = &g.theme;
    let d = &view.side.data;
    let (need, lines) = around_lines(b, d, tall, skip);
    if let (Some((at, buttons)), Some(n)) = (need, d.needs.first()) {
        g.fill_round(d2d(at), 0.0, tk.signal, 0.14);
        g.stroke_round(rect(at.x + 1.0, at.y + 1.0, at.w - 2.0, at.h - 2.0), 0.0, tk.signal, 1.0, 2.0);
        let kind = if n.id.starts_with("call:") { "CALL" } else { "ALERT" };
        // As big as it fits whole, down a step or two; then the name alone the
        // same way; only then cut short.
        let ways = [format!("{kind} · {}", n.title.to_uppercase()), n.title.to_uppercase()];
        let fits = |w: &String, s: f32| deck::width(g, w, Type::display(s).weight(800)) <= at.w - 20.0;
        let (said, size) = ways.iter().flat_map(|w| [18.0, 16.0, 14.0].map(|s| (w.clone(), s))).find(|(w, s)| fits(w, *s)).unwrap_or((ways[1].clone(), 14.0));
        let head = Type::display(size).weight(800);
        words(g, &fit(g, &said, head, at.w - 20.0), head, Rect::new(at.x + 10.0, at.y + 7.0, at.w - 20.0, 27.0), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        // Where it comes from: on its own line in a tall card, else beside the buttons.
        let from = if at.h > 70.0 {
            Rect::new(at.x + 10.0, at.y + 34.0, at.w - 20.0, 20.0)
        } else {
            Rect::new(at.x + 8.0, at.bottom() - 24.0, buttons.first().map_or(at.w - 16.0, |(_, r)| r.x - at.x - 14.0), 20.0)
        };
        if deck::width(g, "WhatsA…", Type::ui(13.0)) <= from.w {
            words(g, &fit(g, &n.detail, Type::ui(13.0), from.w), Type::ui(13.0), from, tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        }
        for (k, (label, r)) in buttons.iter().enumerate() {
            let is_lit = lit == Some(*r);
            if is_lit {
                hot(g, *r);
            } else if k == 0 {
                g.fill_round(d2d(*r), 0.0, tk.good, 1.0);
            } else {
                g.stroke_round(rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0), 0.0, tk.line_strong, 1.0, 1.0);
            }
            let ink = if is_lit {
                tk.hot_ink
            } else if k == 0 {
                ink_on(g, tk.good)
            } else {
                tk.ink
            };
            words(g, &fit(g, label, Type::ui(12.0), r.w - 6.0), Type::ui(12.0), *r, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }
    for line in lines {
        if line.head {
            section(g, &line);
        } else {
            row(g, &line, lit, false);
        }
    }
}

/// GO's head and body, but for what Start draws itself (the line, the caret, the top hit).
fn go_body(g: &Gfx, geo: &Geo, view: &View, c: &Centre, focus: bool) {
    let tk = &g.theme;
    let s = slab(geo.go, geo.tall, true);
    top_bar(g, geo.go);
    head(g, &s, 2, "GO", focus);
    let _ = (view, c, tk);
}

/// The input line: its label, and what's typed (or what to do). How many match
/// is GO's verdict's to say.
fn input(g: &Gfx, c: &Centre, view: &View) -> f32 {
    let tk = &g.theme;
    let r = c.line;
    g.line((r.x, r.bottom() - 1.0), (r.right(), r.bottom() - 1.0), tk.accent, 1.0, 2.0);
    words(g, "INPUT", Type::mono(12.0).spaced(0.28), Rect::new(r.x, r.y + 4.0, 60.0, 18.0), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    let x = r.x + 72.0;
    let room = r.right() - 12.0 - x;
    let (said, face, ink) = if view.line.is_empty() {
        (if view.refused { "Click here to type" } else { "Type to search apps, files and settings" }.to_string(), Type::ui(c.query * 0.55), tk.soft)
    } else {
        (view.line.clone(), Type::display(c.query).weight(800), tk.ink)
    };
    let said = fit(g, &said, face, room);
    let hint_x = if view.line.is_empty() { x + 14.0 } else { x };
    words(g, &said, face, Rect::new(hint_x, r.y, room, r.h - 4.0), ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    if view.line.is_empty() { x } else { x + deck::width(g, &said, face) + 3.0 }
}

/// The top hit's title sizes on GO's body `w` wide: the most, and the
/// least it steps down to before it takes a second line or is cut short,
/// still bigger than anything else on GO.
fn title_range(tall: bool, w: f32) -> (f32, f32) {
    let (most, query) = if tall { (44.0_f32, QUERY.0) } else { (30.0, QUERY.1) };
    let least = query + 2.0;
    (most.min(((w - 68.0) / (8.0 * 0.7)).floor()).max(least), least)
}

/// The top hit's title sizes on the sheet `b`: the most, the least, and
/// whether it may take two lines.
#[cfg(test)]
pub(crate) fn title_sizes(b: &SheetBox) -> (f32, f32, bool) {
    let g = geo(b);
    let (most, least) = title_range(g.tall, slab(g.go, g.tall, true).body.w);
    (most, least, g.tall)
}

/// How the top hit's `said` lies in `w` x `h`: on one line as big as it
/// fits, down to `least`; then, where two lines fit, on two, from as big as
/// they fit down to `least`; then at `least` on as many lines as it may
/// take, the last cut short. Its size and its lines.
fn title_lines(g: &Gfx, said: &str, (most, least): (f32, f32), w: f32, h: f32) -> (f32, Vec<String>) {
    let face = |size: f32| Type::display(size).weight(800);
    let sizes = || std::iter::successors(Some(most), |s| Some(s - 1.0)).take_while(|s| *s >= least);
    // A display face's line is about 1.45 times its size.
    let two = h >= 2.0 * least * 1.45;
    for size in sizes() {
        if size * 1.45 <= h && deck::width(g, said, face(size)) <= w {
            return (size, vec![said.to_string()]);
        }
    }
    let words_: Vec<&str> = said.split(' ').collect();
    // The two lines at a break, the longer of them as short as can be.
    let split = |size: f32| {
        (1..words_.len())
            .map(|k| (words_[..k].join(" "), words_[k..].join(" ")))
            .min_by(|a, b| deck::width(g, &a.0, face(size)).max(deck::width(g, &a.1, face(size))).total_cmp(&deck::width(g, &b.0, face(size)).max(deck::width(g, &b.1, face(size)))))
    };
    if two {
        for size in sizes().filter(|s| 2.0 * s * 1.45 <= h) {
            if let Some((a, b)) = split(size).filter(|(a, b)| deck::width(g, a, face(size)) <= w && deck::width(g, b, face(size)) <= w) {
                return (size, vec![a, b]);
            }
        }
        // At its least: as many words as fit on the first line, the rest cut short.
        let f = face(least);
        let k = (1..=words_.len()).take_while(|k| deck::width(g, &words_[..*k].join(" "), f) <= w).last().unwrap_or(0);
        if k > 0 {
            return (least, vec![words_[..k].join(" "), fit(g, &words_[k..].join(" "), f, w)]);
        }
    }
    (least, vec![fit(g, said, face(least), w)])
}

/// The top hit as a title card.
fn top_hit(g: &Gfx, c: &Centre, view: &View) {
    let tk = &deck::theme_of(g);
    let r = c.hit;
    // Being run, it's thrown from here: its slot stands empty.
    if view.run == Some(Spot { group: Group::Centre, at: 0 }) && !view.rows.is_empty() {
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
        g.stroke_round(rect(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0), 0.0, tk.line_strong, 1.0, 2.0);
    }
    let hit = if view.line.is_empty() { "" } else { "TOP HIT · " };
    let sub = format!("01 · {hit}{} · PRESS TO {}", row.group().to_uppercase(), row.verb().to_uppercase());
    let face = Type::mono(12.0).spaced(0.22);
    words(g, &fit(g, &sub, face, r.w - 28.0), face, Rect::new(r.x + 14.0, r.y + 8.0, r.w - 28.0, 16.0), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    let said = row.title.to_uppercase();
    let room = Rect::new(r.x + 14.0, r.y + 26.0, r.w - 28.0, r.h - 32.0);
    let (size, lines) = title_lines(g, &said, (c.title, c.query + 2.0), room.w, room.h);
    let title = Type::display(size).weight(800);
    let line_h = (room.h / lines.len() as f32).min(size * 1.45);
    let top = room.y + (room.h - line_h * lines.len() as f32) / 2.0;
    for (k, line) in lines.iter().enumerate() {
        words(g, line, title, Rect::new(room.x, top + k as f32 * line_h, room.w, line_h), if lit { tk.hot_ink } else { tk.ink }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    }
}

/// The next results, one to a row; at rest, then Today's files.
fn results(g: &Gfx, c: &Centre, view: &View) {
    let tk = &deck::theme_of(g);
    let d = &view.side.data;
    let files = d.today_files();
    let one = |r: Rect, n: usize, kind: &str, title: &str, lit: bool| {
        if lit {
            hot(g, r);
        }
        g.line((r.x, r.bottom() - 0.5), (r.right(), r.bottom() - 0.5), tk.line, 1.0, 1.0);
        let mono = Type::mono(12.0);
        words(g, &format!("{n:02}"), mono, Rect::new(r.x + 2.0, r.y, 28.0, r.h), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        let kind_face = Type::mono(12.0).spaced(0.18);
        let kw = deck::width(g, kind, kind_face) + 4.0;
        words(g, kind, kind_face, Rect::new(r.right() - kw - 2.0, r.y, kw, r.h), if lit { tk.hot_line } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
        let tw = r.w - 40.0 - kw - 10.0;
        words(g, &fit(g, title, Type::ui(15.0), tw), Type::ui(15.0), Rect::new(r.x + 40.0, r.y, tw, r.h), if lit { tk.hot_ink } else { tk.soft }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    };
    for (k, r) in c.rows.iter().enumerate() {
        let Some(row) = view.rows.get(k + 1) else { break };
        if view.run == Some(Spot { group: Group::Centre, at: k + 1 }) {
            continue;
        }
        one(*r, k + 2, &row.group().to_uppercase(), &row.title, view.selected == Some(k + 1));
    }
    let from = usize::from(!view.rows.is_empty()) + c.rows.len();
    for (n, (r, k, at)) in c.files.iter().enumerate() {
        let Some(f) = files.get(*k) else { continue };
        let kind = if d.downloads.iter().any(|x| x.path == f.path) { "DOWNLOAD" } else { "RECENT" };
        let lit = at.is_some_and(|at| view.lit_side() == Some(Spot { group: Group::Around, at }));
        one(*r, from + n + 1, kind, &f.name, lit);
    }
}

/// The focus length to start, as the countdown shows it ("25:00").
fn length(view: &View) -> String {
    format!("{}:00", view.focus_minutes())
}

/// The crown: the focus machine. Running, what's left in its digits, the bar of
/// 25 cells, +5 MIN and STOP at its right, and on a tall sheet its limit. At
/// rest, the length to start in dim digits, a value the dial turns, and how:
/// PRESS TO START · TURN TO SET. `lit`, where the highlight is on it.
fn countdown(g: &Gfx, geo: &Geo, b: &SheetBox, view: &View, lit: Option<Rect>) {
    let tk = &g.theme;
    let c = geo.crown;
    form::plate(g, b.form, rect(c.x, c.y, c.w, c.h), 1.0);
    let d = &view.side.data;
    let f = timers(d).0.map(|k| &d.timers[k]);
    let x = c.x + 20.0;
    let w = c.w - 40.0;
    // Its name, clear of the ring at its left and the time at its right.
    // At rest the digits carry the length: the name doesn't say it again.
    let label = if f.is_some() { "FOCUS TIME LEFT" } else { "FOCUS LIMIT" };
    let face = Type::mono(12.0).spaced(0.3);
    let room = w - 2.0 * 96.0;
    words(g, &fit(g, label, face, room), face, Rect::new(x + 96.0, c.y + 6.0, room, 17.0), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    let size = digits_size(geo);
    let at = Rect::new(x, c.y + 22.0, w, (size * 1.34).ceil());
    // Flap cells, leaning with the italic digits: dim at rest, but while the
    // length is held and turned.
    let held = f.is_none() && lit.is_some() && view.locked;
    let value = countdown_value(view);
    let (cells, digits) = countdown_cells(geo, &value);
    mech::flap_row(g, &Metal::of(tk), &cells, digits, if f.is_some() || held { tk.signal } else { tk.dim }, mech::SLANT);
    let by = at.bottom() + 2.0;
    let small = Type::mono(12.0).spaced(0.18);
    let Some(f) = f else {
        if let Some(r) = lit {
            g.stroke_round(rect(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0), 0.0, tk.signal, 1.0, 2.0);
        }
        let how = if held { "TURN TO SET · PRESS TO START" } else { "PRESS TO START · TURN TO SET" };
        words(g, &fit(g, how, small, w), small, Rect::new(x, by - 1.0, w, 16.0), if lit.is_some() { legible(tk.accent, faces(tk).0) } else { tk.soft }, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
        return;
    };
    // The bar: 25 cells, those left lit.
    let left = f.progress.map_or(0.0, |p| 1.0 - p);
    let on = (left * 25.0).round() as usize;
    let (cw, gap) = (12.0, 4.0);
    let bw = 25.0 * (cw + gap) - gap;
    let ink = legible(tk.signal, faces(tk).0);
    for k in 0..25 {
        let cx = c.x + (c.w - bw) / 2.0 + k as f32 * (cw + gap);
        let quad = [(cx + 2.5, by), (cx + cw + 2.5, by), (cx + cw, by + 7.0), (cx, by + 7.0)];
        if k < on {
            let (x0, x1) = (quad[3].0, quad[1].0);
            super::mark(g, Rect::new(x0, by, x1 - x0, 7.0), ink, 1.0, |g| g.fill_quads(&[quad], ink, 1.0));
        } else {
            g.fill_quads(&[quad], tk.signal, 0.16);
        }
    }
    for ((label, _), r) in f.actions.iter().zip(crown_chips(geo, f.actions.len())) {
        chip_at(g, r, &label.to_uppercase(), lit == Some(r));
    }
    if geo.tall {
        if let Some(of) = deck::set_for(&f.value, f.progress) {
            words(g, &fit(g, &format!("LIMIT {of}"), small, w), small, Rect::new(x, by + 11.0, w, 17.0), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }
}

/// The countdown's digits' size, to fit the crown.
fn digits_size(g: &Geo) -> f32 {
    if g.tall { 56.0 } else { 40.0 }
}

/// Where the crown shows the time, at its label's right: a part of its own,
/// as the one thing that ticks each second.
fn time_at(g: &Geo) -> Rect {
    let c = g.crown;
    Rect::new(c.right() - 20.0 - 84.0, c.y + 6.0, 84.0, 17.0)
}

/// Points round a flat-topped hexagon of radius `r` about (`x`, `y`).
fn hexagon(x: f32, y: f32, r: f32) -> Vec<(f32, f32)> {
    (0..6).map(|k| (k as f32 * 60.0_f32).to_radians()).map(|a| (x + r * a.cos(), y + r * a.sin())).collect()
}

/// A hexagon strip in `r`: two offset rows of hexagons along the sheet's
/// foot. Quiet with nothing needing you; signal while something does
/// (`warn`), the left strip carrying a hazard label saying what (`needs`).
/// `all` lights every cell: the wave's picture.
#[allow(clippy::too_many_arguments)]
fn strip(g: &Gfx, r: Rect, warn: bool, needs: Option<&str>, tall: bool, all: bool, shaft: i32, from_right: bool) {
    let tk = &g.theme;
    let warn = warn || all;
    g.line((r.x, r.y + 1.0), (r.right(), r.y + 1.0), if warn { tk.signal } else { tk.line_strong }, 1.0, 2.0);
    let mut from = r.x;
    // The hazard label, where the strip has room for it. The wave's picture
    // (`all`) leaves its room clear: it never runs over its words.
    let label_w = (r.w * 0.62).round().clamp(132.0, 220.0).min(r.w);
    if all && needs.is_some() && r.w >= 160.0 {
        from = r.x + label_w + 4.0;
    }
    if let (Some(who), false, true) = (needs, all, r.w >= 160.0) {
        let lab = Rect::new(r.x, r.y + 2.0, label_w, r.h - 2.0);
        g.push_clip(rect(lab.x, lab.y, lab.w, lab.h));
        let mut x = lab.x - lab.h;
        while x < lab.right() {
            g.fill_quads(&[[(x, lab.bottom()), (x + lab.h, lab.y), (x + lab.h + 14.0, lab.y), (x + 14.0, lab.bottom())]], tk.signal, 1.0);
            g.fill_quads(&[[(x + 14.0, lab.bottom()), (x + lab.h + 14.0, lab.y), (x + lab.h + 28.0, lab.y), (x + 28.0, lab.bottom())]], tk.hazard, 1.0);
            x += 28.0;
        }
        g.pop_clip();
        let ink = nightsky_theme::readable_on(tk.signal);
        let top = Rect::new(lab.x + 12.0, lab.y + 1.0, lab.w - 24.0, 20.0);
        g.fill_round(rect(top.x - 6.0, top.y - 1.0, deck::width(g, "NEEDS YOU", Type::display(13.0).weight(800)) + 14.0, top.h + 2.0), 0.0, tk.signal, 1.0);
        words(g, "NEEDS YOU", Type::display(13.0).weight(800), top, ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        let small = Type::mono(12.0).spaced(0.12);
        // Who, whole: the kind and the name, else the name, else the kind.
        let who = who.to_uppercase();
        let ways = [who.clone(), who.split(" · ").nth(1).unwrap_or(&who).to_string(), who.split(" · ").next().unwrap_or(&who).to_string()];
        let said = ways.iter().find(|w| deck::width(g, w, small) <= lab.w - 24.0).cloned().unwrap_or_else(|| ways[2].clone());
        let low = Rect::new(lab.x + 12.0, lab.bottom() - 18.0, lab.w - 24.0, 17.0);
        g.fill_round(rect(low.x - 6.0, low.y - 1.0, deck::width(g, &said, small) + 14.0, low.h + 2.0), 0.0, tk.signal, 1.0);
        words(g, &said, small, low, ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        from = lab.right() + 4.0;
    }
    let hr = if tall { 15.0 } else { 12.0 };
    let (dx, dy) = (hr * 1.5, hr * 0.866);
    let mut x = from + hr;
    let mut i = 0usize;
    let count = ((r.right() - hr * 0.5 - (from + hr)) / dx).ceil().max(0.0) as usize;
    while x < r.right() - hr * 0.5 {
        let y = r.y + 4.0 + hr + if i % 2 == 1 { dy } else { 0.0 };
        if let Some(shape) = g.polygon(&hexagon(x, y, hr * 0.9)) {
            let lit = all || (warn && (i % 7 == 2 || i % 7 == 3 || i % 11 == 5));
            // The rack's lit chain: two in six from the dock's end, a tooth
            // outward for each the shaft turns.
            let k = if from_right { count.saturating_sub(1 + i) } else { i } as i32;
            let chained = (k - shaft).rem_euclid(6) < 2;
            g.fill(&shape, tk.signal, if lit { 1.0 } else if chained { 0.5 } else { 0.1 });
            g.stroke(&shape, if warn { tk.signal } else { tk.line_strong }, 1.0, 1.5);
        }
        x += dx;
        i += 1;
    }
}

/// Each side slab's struts: which slab, which strut, the strut. None where the
/// gap is too narrow for a barrel and a rod.
pub(crate) fn struts(g: &Geo) -> Vec<(usize, usize, mech::Piston)> {
    let mut out = Vec::new();
    for (k, slab) in [g.now, g.around].into_iter().enumerate() {
        let Some(s) = slab else { continue };
        let (go_x, slab_x) = if k == 0 { (g.go.x, s.right()) } else { (g.go.right(), s.x) };
        if (go_x - slab_x).abs() < 18.0 {
            continue;
        }
        for (n, share) in [0.26f32, 0.74].into_iter().enumerate() {
            let y = (s.y + s.h * share).round();
            out.push((k, n, mech::Piston { from: (go_x, y), to: (slab_x, y), thick: 8.0 }));
        }
    }
    out
}

/// GO's bolts: 9 in from its sides and 11 from its top and foot, in its
/// padding, clear of its cut corners, its bar and its words.
pub(crate) fn bolts(g: &Geo) -> [mech::Bolt; 4] {
    let r = g.go;
    [(r.x + 9.0, r.y + 11.0), (r.right() - 9.0, r.y + 11.0), (r.x + 9.0, r.bottom() - 11.0), (r.right() - 9.0, r.bottom() - 11.0)].map(|c| mech::Bolt { centre: c })
}

/// The bolts' lamps through the power-on and the power-off: LOCK until the
/// lock-on, when every one goes FREE on the same frame, and LOCK again from the
/// power-off's first.
fn lamp(boot: Boot) -> mech::Lamp {
    if boot::lamps_on(boot) { mech::Lamp::Free } else { mech::Lamp::Lock }
}

/// The hex racks' drive gears: one at each of GO's sides, level with the
/// strips, in the gap by the slab; 10 teeth, the left turning clockwise.
pub(crate) fn end_gears(g: &Geo) -> Vec<(usize, Gear)> {
    let y = (g.strips[0].y + g.strips[0].h / 2.0).round();
    [(0usize, g.go.x - 14.0, true), (1, g.go.right() + 14.0, false)]
        .into_iter()
        .filter(|&(k, x, _)| g.strips[k].w > 24.0 && x - 12.0 >= rig::POST && x + 12.0 <= g.strips[1].right() + 4.0)
        .map(|(k, x, cw)| (k, Gear::driver(10, 2.0, (x, y), 0.0, cw)))
        .collect()
}

/// The countdown's ring, left of its digits: its centre and radius.
fn ring_at(g: &Geo) -> ((f32, f32), f32) {
    let c = g.crown;
    let size = digits_size(g);
    let r = if g.tall { 26.0 } else { 18.0 };
    ((c.x + 24.0 + r, (c.y + 22.0 + (size * 1.34).ceil() / 2.0).round()), r)
}

/// The countdown's flap cells for `value`, centred in the crown, and their face.
fn countdown_cells(g: &Geo, value: &str) -> (Vec<(char, Rect)>, Type) {
    let c = g.crown;
    let size = digits_size(g);
    let cells = mech::Cells::for_digits(size).slanted();
    let w = c.w - 40.0;
    (cells.lay(value, c.x + 20.0 + ((w - cells.width(value)) / 2.0).round(), c.y + 22.0, false), Type::mono(size).weight(800).italic())
}

/// The countdown's cells as `view` has it, upright (a test compares its
/// leaves, which lean with their digits, upright as its words are).
#[cfg(test)]
pub(crate) fn countdown_cells_now(b: &SheetBox, view: &View) -> Vec<(char, Rect)> {
    countdown_cells(&geo(b), &countdown_value(view)).0
}

/// What the countdown shows: the focus timer's value, or the length to start.
fn countdown_value(view: &View) -> String {
    let d = &view.side.data;
    timers(d).0.map_or_else(|| length(view), |k| d.timers[k].value.clone())
}

/// Where Run plays on GO: inside its rim.
pub(crate) fn run_room(b: &SheetBox) -> Rect {
    let r = geo(b).go;
    Rect::new(r.x + 6.0, r.y + 6.0, r.w - 12.0, r.h - 12.0)
}

/// A vote chip, or one half of it (a leaf): the accent cell, its hinge
/// seam across, and `n` on it.
fn vote(g: &Gfx, num: Rect, n: &str, half: mech::Half) {
    let tk = &g.theme;
    let mid = num.y + (num.h / 2.0).round();
    let (y0, y1) = match half {
        mech::Half::Whole => (num.y, num.bottom()),
        mech::Half::Top => (num.y, mid),
        mech::Half::Bottom => (mid, num.bottom()),
    };
    g.push_clip(rect(num.x, y0, num.w, y1 - y0));
    g.fill_round(d2d(num), 0.0, tk.accent, 1.0);
    // The seam, away from the digit's ink: it never takes from its contrast.
    let ink = ink_on(g, tk.accent);
    g.fill_round(rect(num.x, mid - 0.5, num.w, 1.0), 0.0, nightsky_theme::mix(tk.accent, nightsky_theme::readable_on(ink), 0.45), 1.0);
    let tallest = (num.h / 1.5).floor().min(if num.h > 50.0 { HEAD_MOST.0 } else { HEAD_MOST.1 });
    words(g, n, Type::display(tallest).weight(800), num, ink, 1.0, DWRITE_TEXT_ALIGNMENT_CENTER);
    g.pop_clip();
}

/// Each spot, and the module it's on, in the dial's order.
#[cfg(test)]
pub(crate) fn spot_mods(b: &SheetBox, view: &View) -> Vec<(Spot, ModId)> {
    spots_of(&geo(b), view).0.into_iter().map(|(s, (m, _))| (s, m)).collect()
}

/// Each side slab's rows, where they're laid out, and its body's foot: what a test holds inside it.
#[cfg(test)]
pub(crate) fn bodies(b: &SheetBox, view: &View) -> Vec<(&'static str, f32, Vec<Rect>)> {
    let g = geo(b);
    let kw = Tier::Wing.depth().scale;
    let mut out = Vec::new();
    if let Some(r) = g.now {
        let s = slab(laid(r, kw), g.tall, false);
        out.push(("NOW", s.body.bottom(), now_lines(s.body, &view.side.data, g.tall).iter().map(|l| l.at).collect()));
    }
    if let Some(r) = g.around {
        let s = slab(laid(r, kw), g.tall, false);
        let skip: Vec<usize> = centre(&g, view).files.iter().map(|f| f.1).collect();
        let (need, lines) = around_lines(s.body, &view.side.data, g.tall, &skip);
        out.push(("AROUND", s.body.bottom(), need.map(|(r, _)| r).into_iter().chain(lines.iter().map(|l| l.at)).collect()));
    }
    out
}

impl Style for Tribunal {
    fn layout(&self, b: &SheetBox, view: &View) -> Layout {
        let g = geo(b);
        let mods = mods(b, view);
        let (spots, pins) = spots_of(&g, view);
        let find = |id: ModId| mods.iter().find(|m| m.id == id);
        let spots = spots.into_iter().filter_map(|(s, (m, r))| find(m).map(|m| (s, shown(m, r)))).collect();
        let mut regions = vec![("crown", corners(g.crown)), ("go", corners(g.go))];
        for (name, id) in [("now", NOW), ("around", AROUND)] {
            if let Some(m) = find(id) {
                let t = lean_mat(m.rect, m.lean, 1.0);
                regions.push((name, corners(m.rect).map(|(x, y)| t.apply(x, y))));
            }
        }
        for (name, r) in [("strip left", g.strips[0]), ("strip right", g.strips[1])] {
            if r.w > 0.0 {
                regions.push((name, corners(r)));
            }
        }
        Layout { line: centre(&g, view).line, spots, regions, tall: g.tall, pins }
    }

    fn modules(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Module> {
        let _ = lay;
        mods(b, view)
    }

    fn boot_marks(&self) -> (&'static [f32], &'static [f32]) {
        boot::MARKS
    }

    fn rig(&self, b: &SheetBox, view: &View, lay: &Layout) -> Rig {
        let _ = lay;
        let g = geo(b);
        let d = &view.side.data;
        // The collar GO stands on, as wide as the dock: in front of GO.
        let collar = Rect::new(g.dock.x, g.go.bottom() - 2.0, g.dock.w, g.dock.y - g.go.bottom() + 2.0);
        let pieces = vec![Piece::new(RigId { at: GO, over: true, n: 0 }, collar, Kind::Collar).riding(Ride::Still)];
        // Tracers out along the strips from the dock's ends.
        let mid = g.strips[0].y + g.strips[0].h / 2.0;
        let tracers = [(g.strips[0], -1.0), (g.strips[1], 1.0)]
            .into_iter()
            .filter(|(r, _)| r.w > 24.0)
            .map(|(r, out)| if out < 0.0 { Route::new(&[(r.right(), mid), (r.x, mid)]) } else { Route::new(&[(r.x, mid), (r.right(), mid)]) })
            .collect();
        // During a call, a signal leader from AROUND up to the countdown.
        let mut leaders = Vec::new();
        if let (Some(a), false) = (g.around, d.needs.is_empty()) {
            let (x, y, c) = (a.x + 24.0, g.crown.bottom() + 8.0, g.crown.right() - 24.0);
            leaders.push(Leader { route: Route::new(&[(x, a.y), (x, y), (c, y), (c, g.crown.bottom())]), first: 0, warn: true, from: Some(AROUND), to: Some(CROWN) });
        }
        Rig { pieces, leaders, tracers }
    }

    /// The hex wave out from the dock through both strips, a flicker of the
    /// countdown's digits, the verdict lamp on GO's foot.
    fn acts(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Act> {
        let _ = lay;
        let g = geo(b);
        let mut out = Vec::new();
        let gears = end_gears(&g);
        for (k, r) in g.strips.iter().enumerate().filter(|(_, r)| r.w > 80.0) {
            let win = 60.0;
            let (from, to) = if k == 0 { ((r.w - win, 0.0, 0.0, 0.0), (0.0, 0.0, r.w - win, 0.0)) } else { ((0.0, 0.0, r.w - win, 0.0), (r.w - win, 0.0, 0.0, 0.0)) };
            // On twos, driven by its gear: six teeth as the lit window runs out.
            let mut cues = vec![
                Cue::new(WAVES[k], Look { clip: from, ..Look::default() }, Look { clip: to, ..Look::default() }, CONTENT),
                Cue::new(WAVES[k], Look::faded(0.0), Look::default(), SLIDE),
                Cue::new(WAVES[k], Look::default(), Look::faded(0.0), CONTENT).after(520.0),
            ];
            if let Some((_, gear)) = gears.iter().find(|(n, _)| *n == k) {
                cues.push(Cue::new(END_GEARS[k], Look::turned(-6.0 * gear.rate), Look::default(), CONTENT));
            }
            out.push(Act { module: GO, cues, ms: 900.0, area: *r, under_words: false, lends: None, shaft: 0 });
        }
        // The tooth: the racks light a tooth on, as a dial click without its cursor.
        if !gears.is_empty() {
            let cues = gears.iter().map(|(k, gear)| Cue::new(END_GEARS[*k], Look::turned(-gear.rate), Look::default(), DETENT)).collect();
            let area = gears.iter().map(|(_, gear)| gear.rect()).reduce(|a, r| {
                let (x, y) = (a.x.min(r.x), a.y.min(r.y));
                Rect::new(x, y, a.right().max(r.right()) - x, a.bottom().max(r.bottom()) - y)
            });
            out.push(Act { module: GO, cues, ms: 420.0, area: area.unwrap_or_default(), under_words: false, lends: None, shaft: 1 });
        }
        // The countdown's ring blips: one extra turn on twos.
        let ((cx, cy), r) = ring_at(&g);
        let ring = mech::Ring { centre: (cx, cy), r, segments: RING_TURN.0, width: 1.6 };
        out.push(Act { module: CROWN, cues: vec![Cue::new(RING, Look::turned(-360.0), Look::default(), BLIP)], ms: 800.0, area: ring.rect(), under_words: false, lends: None, shaft: 0 });
        let c = g.crown;
        out.push(Act { module: CROWN, cues: vec![Cue::new(FLICKER, Look::default(), Look::faded(0.0), PISTON)], ms: 140.0, area: Rect::new(c.x, c.y + 20.0, c.w, c.h - 20.0), under_words: false, lends: None, shaft: 0 });
        let lamp = lamp_at(&centre(&g, view), slab(g.go, g.tall, true).foot);
        out.push(Act { module: GO, cues: vec![Cue::new(LAMP, Look::faded(0.0), Look::default(), CONTENT), Cue::new(LAMP, Look::default(), Look::faded(0.0), CONTENT).after(300.0)], ms: 700.0, area: lamp, under_words: false, lends: None, shaft: 0 });
        out
    }

    /// The shared answers, and AROUND easing its lean as a call comes and goes.
    fn react(&self, event: &Event, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let mut cues = answer(event, &self.modules(b, view, lay), &self.rig(b, view, lay), b, view, lay);
        if let Event::Stance { module: AROUND, from, to } = *event {
            let lean = |s: Stance| if s == Stance::Call { -CALL_LEAN } else { -LEAN };
            if lean(from) != lean(to) {
                cues.push(Cue::new(PartId::Module(AROUND), Look { lean: lean(from) - lean(to), ..Look::default() }, Look::default(), HOVER));
            }
        }
        cues
    }

    fn draw(&self, parts: &mut Parts, g: &Gfx, b: &SheetBox, view: &View, lay: &Layout) -> bool {
        let _ = lay;
        let geo = geo(b);
        let d = &view.side.data;
        let mods = mods(b, view);
        let find = |id: ModId| mods.iter().find(|m| m.id == id);
        let k = box_key(g, b);
        let (spots, _) = spots_of(&geo, view);
        let lit_of = |id: ModId| view.lit_side().and_then(|s| spots.iter().find(|(p, _)| *p == s)).filter(|(_, (m, _))| *m == id).map(|(_, (_, r))| *r);
        let c = centre(&geo, view);
        let skip: Vec<usize> = c.files.iter().map(|f| f.1).collect();
        let mut drawn = false;
        // Each module's face, with what lands on it.
        for m in mods.iter().filter(|m| m.id != CROWN) {
            let landed = parts.landed(m.id);
            let focus = m.id == GO && view.spot.group == Group::Centre;
            let key = key_of(&(k, m.stance, m.lean.to_bits(), focus, landed.as_ref().map(windows::core::Interface::as_raw).map(|p| p as usize)));
            drawn |= parts.set(g, PartId::Face(m.id), m.layout(), key, |g| face(g, m, landed.as_ref(), focus));
        }
        // The side slabs: their frame and rows, laid out at 1/scale. The
        // verdicts follow the state: NOW runs something or stands by; AROUND is
        // quiet or needs you.
        let calling = !d.needs.is_empty();
        let running = !d.timers.is_empty() || !d.running.is_empty() || d.playing.as_ref().is_some_and(|p| p.playing);
        for (id, part, n, word) in [(NOW, NOW_BODY, 1u8, "NOW"), (AROUND, AROUND_BODY, 3, "AROUND")] {
            let Some(m) = find(id) else {
                parts.drop_part(part);
                parts.drop_part(VERDICTS[usize::from(n - 1)]);
                continue;
            };
            let l = m.layout();
            let s = slab(l, geo.tall, false);
            let focus = view.spot.group == if id == NOW { Group::Now } else { Group::Around };
            let lit = lit_of(id);
            let key = key_of(&(k, &view.side, focus, lit.map(|r| (r.x.to_bits(), r.y.to_bits())), view.locked, &skip));
            drawn |= parts.set(g, part, l, key, |g| {
                at_scale(m.scale(), || {
                    top_bar(g, l);
                    head(g, &s, n, word, focus);
                    if id == NOW { now_body(g, s.body, view, geo.tall, lit) } else { around_body(g, s.body, view, geo.tall, lit, &skip) }
                })
            });
            let v = VERDICTS[usize::from(n - 1)];
            let (said, kind) = match (id == NOW, running, calling) {
                (true, true, _) => ("RUNNING", 1),
                (true, false, _) => ("STANDBY READY", 0),
                (false, _, true) => ("NEEDS YOU", 2),
                (false, _, false) => ("QUIET", 0),
            };
            drawn |= parts.set(g, v, s.foot, key_of(&(k, kind, said)), |g| at_scale(m.scale(), || verdict(g, s.foot, said, kind, s.foot.w)));
        }
        // GO: its frame, the line and caret, the top hit, the results, the pins.
        let go_slab = slab(geo.go, geo.tall, true);
        drawn |= parts.set(g, GO_HEAD, geo.go, key_of(&(k, view.spot.group == Group::Centre)), |g| go_body(g, &geo, view, &c, view.spot.group == Group::Centre));
        // GO says how many match, once; with the strip in its box, its words keep left of it.
        let matches = if view.line.is_empty() || view.rows.is_empty() { "READY".to_string() } else { format!("{} MATCH{}", view.rows.len(), if view.rows.len() == 1 { "" } else { "ES" }) };
        let foot = go_slab.foot;
        let room = if c.inline { c.strip.map_or(foot.w, |r| r.x - foot.x - 8.0) } else { foot.w };
        drawn |= parts.set(g, VERDICTS[1], foot, key_of(&(k, &matches, room.to_bits())), |g| verdict(g, foot, &matches, 1, room));
        let caret_x = std::cell::Cell::new(0.0);
        drawn |= parts.set(g, PartId::Line, c.line, key_of(&(k, &view.line, view.refused, view.rows.len())), |g| caret_x.set(input(g, &c, view)));
        if caret_x.get() == 0.0 {
            let x = c.line.x + 72.0;
            let face = Type::display(c.query).weight(800);
            caret_x.set(if view.line.is_empty() { x } else { x + deck::width(g, &fit(g, &view.line, face, c.line.w), face) + 3.0 });
        }
        let caret = Rect::new(caret_x.get().min(c.line.right() - 14.0), c.line.y + 4.0, 10.0, (c.line.h - 12.0).round());
        drawn |= parts.set(g, PartId::Caret, caret, key_of(&k), |g| g.fill_round(d2d(caret), 0.0, g.theme.signal, 1.0));
        drawn |= parts.set(g, PartId::Results, c.hit, key_of(&(k, view.rows.first(), view.selected == Some(0), view.line.is_empty(), view.run)), |g| top_hit(g, &c, view));
        let listed: Vec<Rect> = c.rows.iter().copied().chain(c.files.iter().map(|f| f.0)).collect();
        match (listed.first(), listed.last()) {
            (Some(first), Some(last)) => {
                let all = Rect::new(first.x, first.y, first.w, last.bottom() - first.y);
                drawn |= parts.set(g, RESULTS, all, key_of(&(k, &view.rows, view.selected, view.run, &view.side, view.lit_side())), |g| results(g, &c, view));
            }
            _ => parts.drop_part(RESULTS),
        }
        match c.strip {
            Some(r) => {
                let said = strip::said(view, lay);
                let inline = c.inline;
                drawn |= parts.set(g, PartId::Strip, r, key_of(&(k, &said, inline)), |g| if inline { strip::draw_line(g, r, &said) } else { strip::draw(g, r, &said) });
            }
            None => parts.drop_part(PartId::Strip),
        }
        match c.pins {
            Some(r) => {
                let from = usize::from(!view.rows.is_empty()) + c.rows.len();
                let lit = view.selected.filter(|_| view.spot.group == Group::Centre).and_then(|at| at.checked_sub(from));
                drawn |= parts.set(g, PINS_ROW, r, key_of(&(k, &d.pins, lit, &view.icons, view.run)), |g| pinned(g, r, view, lit));
            }
            None => parts.drop_part(PINS_ROW),
        }
        // The countdown.
        let crown_lit = lit_of(CROWN);
        let crown_key = key_of(&(k, &view.side, 1, view.focus_minutes(), view.locked, crown_lit.map(|r| (r.x.to_bits(), r.y.to_bits()))));
        drawn |= parts.set(g, PartId::Crown, geo.crown, crown_key, |g| countdown(g, &geo, b, view, crown_lit));
        let metal = Metal::of(&g.theme);
        // Its ring, in held steps: half as fast once Start's been left a
        // minute, still once it's been left five, and in Calm.
        let (centre, r) = ring_at(&geo);
        let ring = mech::Ring { centre, r, segments: RING_TURN.0, width: 1.6 };
        drawn |= parts.set(g, RING, ring.rect(), key_of(&(k, r.to_bits(), centre.0.to_bits())), |g| ring.draw_indexed(g, g.theme.accent, 1.0, mech::index_ink(g.theme.accent, g.theme.screen)));
        let turning = view.lively && !view.still;
        let slow = if view.resting { 2.0 } else { 1.0 };
        parts.set_loop(RING, Some(Loop { channel: Channel::Turn, from: 0.0, to: 360.0, period: if turning { RING_TURN.1 * slow } else { 0.0 }, phase: 0.0, key: key_of(&(turning, view.resting)), steps: RING_TURN.0 }));
        // The countdown's flaps' leaves, lent while they flip.
        for (id, old) in view.flips.iter().filter(|(id, _)| *id == FLAP_COUNTDOWN) {
            let new = countdown_value(view);
            if old.chars().count() != new.chars().count() {
                continue;
            }
            let (cells, face) = countdown_cells(&geo, &new);
            for (n, (was, (c, at))) in old.chars().zip(&cells).enumerate() {
                if was == *c || !was.is_ascii_digit() {
                    continue;
                }
                let mid = at.y + (at.h / 2.0).round();
                let half = mech::slanted_box(*at, face.size, mech::SLANT, at.y, mid);
                let low = mech::slanted_box(*at, face.size, mech::SLANT, mid, at.bottom());
                let key = |which: u8| key_of(&(k, was, *c, which, at.x.to_bits(), at.y.to_bits()));
                let w = was.to_string();
                let ink = if timers(d).0.is_some() { g.theme.signal } else { g.theme.dim };
                drawn |= parts.set(g, deck::flap_leaf(*id, n, false), half, key(0), |g| mech::flap_in(g, &metal, *at, &w, face, mech::Half::Top, ink, mech::SLANT));
                drawn |= parts.set(g, deck::flap_leaf(*id, n, true), low, key(1), |g| mech::flap_in(g, &metal, *at, &w, face, mech::Half::Bottom, ink, mech::SLANT));
            }
        }
        // GO's restraints, their lamps from the boot.
        for (n, bolt) in bolts(&geo).into_iter().enumerate() {
            let lamp = lamp(view.boot);
            drawn |= parts.set(g, BOLTS[n], bolt.rect(), key_of(&(k, bolt.centre.0.to_bits(), bolt.centre.1.to_bits(), lamp)), |g| bolt.draw_lit(g, &metal, lamp));
        }
        // The struts: each rod, then its barrel over it.
        for (s, n, p) in struts(&geo) {
            let at = p.rect();
            let key = key_of(&(k, at.x.to_bits(), at.y.to_bits(), at.w.to_bits()));
            drawn |= parts.set(g, STRUT_RODS[s][n], at, key, |g| p.draw_split(g, &metal, 1.0, mech::SEAL, 0.0, (false, true)));
            drawn |= parts.set(g, STRUT_BARRELS[s][n], at, key, |g| p.draw_split(g, &metal, 1.0, mech::SEAL, 0.0, (true, false)));
        }
        // The racks' drive gears.
        for (n, gear) in end_gears(&geo) {
            drawn |= parts.set(g, END_GEARS[n], gear.rect(), key_of(&(k, gear.centre.0.to_bits(), gear.centre.1.to_bits())), |g| gear.draw(g, &metal, gear.phase, false, false));
        }
        // Run (as Flight Deck's): the row thrown, lent from the pool while it plays.
        if let Some((spot, r)) = view.run.and_then(|spot| lay.at(spot).map(|r| (spot, r))) {
            let plain = View { run: None, ..view.clone() };
            let pins_from = usize::from(!view.rows.is_empty()) + c.rows.len();
            let draw_row = |g: &Gfx| {
                if spot.at == 0 && !view.rows.is_empty() {
                    top_hit(g, &c, &plain);
                } else if spot.at < pins_from {
                    results(g, &c, &plain);
                } else if let Some(p) = c.pins {
                    pinned(g, p, &plain, Some(spot.at - pins_from));
                }
            };
            let key = key_of(&(k, spot, view.rows.first(), view.selected, &view.icons, r.x.to_bits(), r.y.to_bits()));
            let room = run_room(b);
            for (n, line) in deck::RUN_LINES.iter().enumerate() {
                let at = deck::run_line(r, n, room);
                let (rgb, alpha) = if n % 2 == 0 { (g.theme.hot_lit, 0.95) } else { (g.theme.signal, 0.8) };
                drawn |= parts.set(g, *line, at, key, |g| g.fill_linear(d2d(at), (at.x, at.y), (at.right(), at.y), &[(0.0, rgb, alpha * 0.35), (1.0, rgb, alpha)]));
            }
            let rail = deck::run_rail(r, room);
            drawn |= parts.set(g, deck::RUN_RAIL, rail, key, |g| g.fill_round(d2d(rail), 0.0, g.theme.hot_lit, 0.9));
            drawn |= parts.set(g, deck::RUN_TILE, r, key, |g| draw_row(g));
            drawn |= parts.set(g, deck::RUN_IMPACT, r, key, |g| deck::impact(g, r, draw_row));
        }
        let time = time_at(&geo);
        let clock = format!("{}:{:02}", view.clock, view.seconds);
        drawn |= parts.set(g, TIME, time, key_of(&(k, &clock)), |g| words(g, &clock, Type::mono(12.0).spaced(0.1), time, g.theme.soft, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING));
        let digits_at = Rect::new(geo.crown.x + 20.0, geo.crown.y + 22.0, geo.crown.w - 40.0, (digits_size(&geo) * 1.34).ceil());
        drawn |= parts.set(g, FLICKER, digits_at, key_of(&k), |g| {
            let s = super::super::super::kit::surface(g, g.theme.island_material, g.theme.island_solid, g.theme.island_strength);
            let well = nightsky_theme::over(g.theme.screen, if s.blurred { g.theme.screen_opacity } else { 1.0 }, g.theme.plate_shade);
            g.fill_round(d2d(digits_at), 0.0, well, 0.35);
        });
        // The verdict lamp an act lights on GO's foot.
        let lamp = lamp_at(&c, foot);
        drawn |= parts.set(g, LAMP, lamp, key_of(&k), |g| {
            let rgb = legible(g.theme.accent, faces(&g.theme).0);
            g.circle(lamp.x + 9.0, lamp.y + 9.0, 7.0, rgb, 1.0);
        });
        // The hexagon strips, and the wave an act runs through each.
        let needs = d.needs.first().map(|n| format!("{} · {}", if n.id.starts_with("call:") { "CALL" } else { "ALERT" }, n.title));
        for (n, r) in geo.strips.iter().enumerate() {
            if r.w < 24.0 {
                parts.drop_part(STRIPS[n]);
                parts.drop_part(WAVES[n]);
                continue;
            }
            let who = needs.as_deref().filter(|_| n == 0);
            let shaft = view.shaft;
            drawn |= parts.set(g, STRIPS[n], *r, key_of(&(k, who, calling, shaft)), |g| strip(g, *r, calling, who, geo.tall, false, shaft, n == 0));
            drawn |= parts.set(g, WAVES[n], *r, key_of(&(k, who)), |g| strip(g, *r, false, who, geo.tall, true, 0, n == 0));
        }
        // The cursor: a bar of signal either side of what's chosen, where it shows.
        let at = spots.iter().find(|(s, _)| *s == view.spot).and_then(|(_, (m, r))| find(*m).map(|m| shown(m, *r)));
        match at {
            Some(r) => {
                for (n, x) in [r.x - 10.0, r.right() + 5.0].into_iter().enumerate() {
                    let bar = Rect::new(x, r.y, 5.0, r.h);
                    drawn |= parts.set(g, CURSOR[n], bar, key_of(&(k, n)), |g| g.fill_round(d2d(bar), 0.0, g.theme.signal, 1.0));
                }
            }
            None => {
                for id in CURSOR {
                    parts.drop_part(id);
                }
            }
        }
        drawn
    }

    /// The power-on: the shared one, its frames' pulse. Everything stands where
    /// it rests from the first frame (the verdicts, the votes at their numbers,
    /// the struts out, the bolts drawn back); the bolts' lamps go FREE together
    /// at the lock-on.
    fn open(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        boot::open(b, &mods(b, view), &self.rig(b, view, lay))
    }

    /// The power-off: the shared one; the bolts' lamps LOCK at once.
    fn close(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        boot::close(b, &mods(b, view), &self.rig(b, view, lay))
    }

    /// The racks' gears turn one tooth from where they were, on DETENT, on
    /// twos; the strips light a tooth on (`shaft_draws`).
    fn click(&self, dir: i32, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = (view, lay);
        end_gears(&geo(b)).into_iter().map(|(k, gear)| Cue::new(END_GEARS[k], Look::turned(-gear.rate * dir as f32), Look::default(), DETENT)).collect()
    }

    fn shaft_draws(&self) -> bool {
        true
    }

    fn runs(&self) -> bool {
        true
    }

    /// The countdown's flaps, while a focus timer runs.
    fn flaps(&self, b: &SheetBox, view: &View) -> Vec<(u8, String)> {
        let _ = b;
        let d = &view.side.data;
        timers(d).0.map(|_| vec![(FLAP_COUNTDOWN, countdown_value(view))]).unwrap_or_default()
    }

    /// A countdown digit's flip, as Flight Deck's: the old top falls to the
    /// hinge in a step, its bottom is covered as the new one lands in the next.
    fn flip(&self, id: u8, old: &str, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = lay;
        let new = countdown_value(view);
        if id != FLAP_COUNTDOWN || old.chars().count() != new.chars().count() {
            return Vec::new();
        }
        let (cells, _) = countdown_cells(&geo(b), &new);
        let mut cues = Vec::new();
        for (n, (was, (c, cell))) in old.chars().zip(&cells).enumerate() {
            if was == *c || !was.is_ascii_digit() {
                continue;
            }
            let half = (cell.h / 2.0).round();
            cues.push(Cue::new(deck::flap_leaf(id, n, false), mech::fall_look(half, 0.0), mech::fall_look(half, 1.0), SINK));
            cues.push(Cue::new(deck::flap_leaf(id, n, true), mech::land_look(cell.h - half, 0.0), mech::land_look(cell.h - half, 1.0), SINK).after(83.0));
        }
        cues
    }

    /// At rest: GO's bolts let go; the racks' gears stand as many teeth on
    /// as the shaft has turned; Run's moments while it plays.
    fn idle(&self, life: Life, b: &SheetBox, view: &View, parts: &Parts, lively: bool) -> Vec<(PartId, Look)> {
        let _ = lively;
        let g = geo(b);
        let mut out = Vec::new();
        if let Some(ms) = life.run {
            let room = parts.at(deck::RUN_TILE).map_or(0.0, |r| run_room(b).right() - r.right());
            out.extend(deck::run_looks(ms, super::super::super::motion::calm(), room));
        }
        for (n, _) in bolts(&g).iter().enumerate() {
            out.push((BOLTS[n], mech::Bolt::look(1.0)));
        }
        for (k, gear) in end_gears(&g) {
            out.push((END_GEARS[k], gear.look(view.shaft as f32)));
        }
        out
    }

    /// The cursor's bars spring from where they were.
    fn select(&self, from: Rect, to: Rect, lay: &Layout) -> Vec<Cue> {
        let _ = lay;
        let (a, z) = ([from.x - 10.0, from.right() + 5.0], [to.x - 10.0, to.right() + 5.0]);
        // Its own time in every feel: input lands at once.
        (0..2).map(|n| Cue::new(CURSOR[n], Look { dx: a[n] - z[n], dy: from.y - to.y, sy: from.h / to.h.max(1.0), ..Look::default() }, Look::default(), super::super::super::motion::RETICLE).own_time()).collect()
    }

    /// A call: AROUND's verdict stamps NEEDS YOU; the alert runs out through
    /// the strips from the dock.
    fn alert(&self, on: bool, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        if !on {
            return Vec::new();
        }
        let mut cues = vec![Cue::new(VERDICTS[2], Look { scale: 1.4, opacity: 0.0, ..Look::default() }, Look::default(), PISTON)];
        for (k, r) in self.rig(b, view, lay).tracers.into_iter().enumerate() {
            cues.push(Cue::new(PartId::Tracer(k as u8), Look::default(), Look::default(), SLIDE).along(r));
        }
        cues
    }
}
