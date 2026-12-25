//! The sheet's body in the theme's form, the crown on its top edge, and the
//! plain placeholder (a search line and lists) that stands in for a style until
//! the styles are built.
//!
//! The body is drawn as a very large island body, upside down like the dock:
//! the corners away from the dock are shaped, the foot is square where it
//! stands. The crown is a small island body of the same form, hanging from the
//! sheet's top edge (clamp, vee) or floating just under it (shutter, elbow), as
//! the island does from the screen's.

use nightsky_theme::Form;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};

use super::super::form;
use super::super::gfx::{Gfx, rect};
use super::data::{Icons, Row, Side, StartData};
use super::input::{Group, Spot};
use super::parts::{PartId, Parts, key_of};
use super::place::{CROWN_H, Rect, SheetBox};
use super::style::Layout;

/// How far the body runs on below the foot, hidden behind the dock, so a
/// bounce never shows a gap under it.
pub(crate) const RUN_ON: f32 = 40.0;

/// The body's picture: the sheet's width, and its height with the run-on.
pub(crate) fn body_size(b: &SheetBox) -> (f32, f32) {
    (b.sheet.w, b.sheet.h + RUN_ON)
}

/// How far the body's top corners are cut.
const CUT: f32 = 22.0;
/// The Elbow's round top-left corner, and its top-right one.
const ELBOW: f32 = 46.0;
const ELBOW_RIGHT: f32 = 12.0;

/// Points round a quarter circle about (`cx`, `cy`), from `from` degrees.
fn arc(cx: f32, cy: f32, radius: f32, from: f32) -> impl Iterator<Item = (f32, f32)> {
    (0..=8).map(move |k| (from + k as f32 * 11.25).to_radians().sin_cos()).map(move |(s, c)| (cx + c * radius, cy + s * radius))
}

/// The body's outline in its own picture, `w` × `h`: the shaped corners at the
/// top, away from the dock, and the foot square where it stands.
pub(crate) fn outline(form: Form, w: f32, h: f32) -> Vec<(f32, f32)> {
    let c = CUT;
    match form {
        Form::Clamp => vec![(0.0, h), (0.0, c), (c, 0.0), (w - c, 0.0), (w, c), (w, h)],
        // One big diagonal at the leading (top left) corner, a small one at the other.
        Form::Shutter => vec![(0.0, h), (0.0, c + 6.0), (c + 6.0, 0.0), (w - 8.0, 0.0), (w, 8.0), (w, h)],
        // Cut top corners and the fin raised at the top centre.
        Form::Vee => {
            let (cx, half) = (w / 2.0, 70.0);
            vec![(0.0, h), (0.0, c + 3.0), (c, 3.0), (cx - half - 3.0, 3.0), (cx - half, 0.0), (cx + half, 0.0), (cx + half + 3.0, 3.0), (w - c, 3.0), (w, c + 3.0), (w, h)]
        }
        // The starship console's elbow, round at the top left.
        Form::Elbow => {
            let mut points = vec![(0.0, h)];
            points.extend(arc(ELBOW, ELBOW, ELBOW, 180.0));
            points.extend(arc(w - ELBOW_RIGHT, ELBOW_RIGHT, ELBOW_RIGHT, 270.0));
            points.push((w, h));
            points
        }
    }
}

/// The screen inside the rim, in the body's picture: it runs on down to the
/// picture's foot, behind the dock.
fn screen_outline(b: &SheetBox, h: f32) -> Vec<(f32, f32)> {
    let (l, t, r) = (b.inside.x - 4.0, b.inside.y - 4.0, b.inside.right() + 4.0);
    let c = 14.0;
    match b.form {
        Form::Shutter => vec![(l + c, t), (r, t), (r, h), (l, h), (l, t + c)],
        Form::Elbow => {
            let mut points = vec![(l, h)];
            points.extend(arc(l + 10.0, t + 10.0, 10.0, 180.0));
            points.extend(arc(r - 10.0, t + 10.0, 10.0, 270.0));
            points.push((r, h));
            points
        }
        Form::Clamp | Form::Vee => vec![(l, h), (l, t + c), (l + c, t), (r - c, t), (r, t + c), (r, h)],
    }
}

/// Draws the body, at the top left of its picture, in the theme's armour: the
/// blur behind where the theme has it, plates in two tones, the screen inside
/// the rim, bolts and cel outlines, and each form's own markings.
pub(crate) fn body(g: &Gfx, b: &SheetBox) {
    use super::super::kit::{BLACK, by_turns, lit_part, surface};
    let tk = g.theme.clone();
    let (w, h) = body_size(b);
    let s = surface(g, tk.island_material, tk.island_solid, tk.island_strength);
    let solid = |opacity: f32| if s.blurred { opacity } else { 1.0 };
    let points = outline(b.form, w, h);
    if let Some(glass) = g.glass.as_ref() {
        let scaled: Vec<(f32, f32)> = points.iter().map(|p| (p.0 * g.scale, p.1 * g.scale)).collect();
        glass.shape(&scaled, if s.blurred { 1.0 } else { 0.0 });
    }
    let Some(shape) = g.polygon(&points) else { return };
    g.fill(&shape, tk.plate_shade, solid(tk.plate_opacity));
    if let Some(lit) = g.polygon(&lit_part(&points)) {
        g.fill(&lit, tk.plate_lit, tk.plate_lit_mix);
    }
    if b.form == Form::Elbow {
        // A coloured column down the left joined to a bar of blocks along the top.
        g.push_shape(&shape);
        let (bar, top) = (30.0, 16.0);
        let mut column = vec![(0.0, h)];
        column.extend(arc(ELBOW, ELBOW, ELBOW, 180.0));
        column.extend([(w * 0.46, 0.0), (w * 0.46, top), (bar + 18.0, top)]);
        column.extend(arc(bar + 18.0, top + 18.0, 18.0, 180.0).collect::<Vec<_>>().into_iter().rev());
        column.push((bar, h));
        if let Some(part) = g.polygon(&column) {
            g.fill(&part, tk.tone_b, 1.0);
        }
        g.fill_quads(&[[(w * 0.46 + 4.0, 0.0), (w * 0.66 + 4.0, 0.0), (w * 0.66 + 4.0, top), (w * 0.46 + 4.0, top)]], tk.tone_a, 1.0);
        g.fill_quads(&[[(w * 0.66 + 8.0, 0.0), (w, 0.0), (w, top), (w * 0.66 + 8.0, top)]], tk.tone_c, 1.0);
        for y in [h * 0.42, h * 0.7] {
            g.fill_quads(&[[(0.0, y), (bar, y), (bar, y + 3.0), (0.0, y + 3.0)]], tk.screen, 1.0);
        }
        g.pop_shape();
    }
    if let Some(screen) = g.polygon(&screen_outline(b, h)) {
        g.fill(&screen, tk.screen, solid(tk.screen_opacity));
        g.stroke(&screen, tk.outline, 1.0, 1.0);
    }
    if b.form == Form::Shutter && tk.hazard_stripes {
        // The hazard band down the leading edge.
        g.push_shape(&shape);
        let (x0, x1, step) = (2.0, 13.0, 10.0);
        let mut blocks = Vec::new();
        let mut y = -step;
        while y < h {
            blocks.push([(x0, y + step), (x1, y), (x1, y + step), (x0, y + 2.0 * step)]);
            y += step;
        }
        by_turns(g, blocks, (tk.accent, 1.0), (tk.hazard, 1.0));
        g.pop_shape();
    }
    if form::docked(b.form) {
        for (x, y) in [(5.0, 40.0), (w - 5.0, 40.0), (5.0, b.sheet.h - 30.0), (w - 5.0, b.sheet.h - 30.0)] {
            g.circle(x + 0.5, y + 0.7, 2.2, BLACK, 0.5);
            g.circle(x, y, 2.0, tk.bolt, 1.0);
        }
    }
    g.stroke(&shape, tk.outline, 1.0, tk.outline_width);
    if b.form == Form::Vee {
        let cx = w / 2.0;
        g.fill_quads(&[[(cx - 40.0, 4.0), (cx - 20.0, 4.0), (cx - 20.0, 1.0), (cx - 37.0, 1.0)]], tk.tone_c, 1.0);
        g.fill_quads(&[[(cx + 20.0, 4.0), (cx + 40.0, 4.0), (cx + 37.0, 1.0), (cx + 20.0, 1.0)]], tk.tone_b, 1.0);
    }
}

/// The crown, in the sheet's coordinates.
pub(crate) fn crown_rect(b: &SheetBox) -> Rect {
    let w = if b.narrow { 320.0 } else { 400.0 };
    let y = match b.form {
        Form::Clamp | Form::Vee => 0.0,
        Form::Elbow => 1.0,
        Form::Shutter => 6.0,
    };
    Rect::new(((b.sheet.w - w) / 2.0).round(), y, w, CROWN_H)
}

/// Where Start is in its boot or its close, on twos of the theme's time: what
/// lives only through them (the shutters' leaves, lent from the pool) is set
/// while it's needed and handed back after, and the restraints' lamps read LOCK
/// or FREE from it. At rest, neither.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) enum Boot {
    #[default]
    Rest,
    /// Opening, this many ms in.
    Opening(u16),
    /// Closing, this many ms in.
    Closing(u16),
}

/// What the sheet shows. Each part draws from its own share of it, so only
/// the parts whose share changed are drawn again.
#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) struct View {
    /// What's been typed.
    pub line: String,
    /// Windows wouldn't hand Start the keyboard: a click on the line takes it.
    pub refused: bool,
    /// "14:32", its seconds, and today: "Monday, 30 November".
    pub clock: String,
    pub seconds: u16,
    pub date: String,
    /// What's found for the line (or, with nothing typed, your pins and
    /// recent things), and which of them Enter runs.
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    /// Where the highlight is, in whichever group: what a style lights.
    pub spot: Spot,
    /// What the sides show.
    pub side: Side,
    /// The rows' app icons, as they've come in.
    pub icons: Icons,
    /// Idle life runs: a style may leave out what only moves for show
    /// (a scan band, a flash) while it doesn't, and draw less.
    pub lively: bool,
    /// The teeth the machine's shaft has turned so far: one a step of the dial
    /// or an arrow, back for back. The dock's drive gear follows it.
    pub shaft: i32,
    /// Where the boot or the close is.
    pub boot: Boot,
    /// The read-outs flipping now, each by the style's number for it, with the
    /// value it's flipping from: their leaves are lent from the pool while they
    /// flip.
    pub flips: Vec<(u8, String)>,
    /// Untouched five minutes or more (the conductor's end): the crown's
    /// rings hold still, as every act has.
    pub still: bool,
    /// The row being run, while its Run plays: its own picture leaves it out,
    /// and a copy lent from the pool is thrown.
    pub run: Option<super::input::Spot>,
    /// The act playing, by the style's number for it, while the parts it lends
    /// are drawn: they exist only while it plays.
    pub act: Option<u8>,
    /// Untouched a minute or more (the conductor's fatigue): what turns on
    /// its own at rest (the crown's crawl) holds where it is until a key,
    /// the pointer or the dial. It costs the graphics card while it runs.
    pub resting: bool,
    /// The dial is locked on the value the highlight is on: turning changes it.
    pub locked: bool,
    /// The focus length turned to before it starts, in minutes (0: not
    /// turned yet, the first length offered).
    pub focus_set: u16,
    /// The menu open on an item, drawn over everything.
    pub menu: Option<super::menu::MenuView>,
}

impl View {
    /// The focus length a press would start now.
    pub(crate) fn focus_minutes(&self) -> u16 {
        if self.focus_set == 0 { self.side.data.focus_length() } else { self.focus_set }
    }

    /// The side item the highlight is on, if it's on a side.
    pub(crate) fn lit_side(&self) -> Option<Spot> {
        (self.spot.group != Group::Centre).then_some(self.spot)
    }
}

/// What a box is known by, for the parts' keys: the theme, the size and the form.
pub(crate) fn box_key(g: &Gfx, b: &SheetBox) -> (u64, u32, u32, u8, bool) {
    (super::super::kit::fingerprint(&g.theme), b.sheet.w.to_bits(), b.sheet.h.to_bits(), b.form as u8, b.narrow)
}

/// The placeholder's layout: its line, and its rows of what's found. Its
/// sides draw no rows of their own.
pub(crate) fn layout(b: &SheetBox, view: &View) -> Layout {
    let rows = (0..view.rows.len().min(rows_shown(b))).map(|at| (Spot { group: Group::Centre, at }, row_rect(b, at))).collect();
    Layout { line: line_rect(b), spots: rows, ..Layout::default() }
}

/// The placeholder's parts, every one but the body: the crown, the line and
/// caret, what's found, and the sides with the clock. True when any was drawn.
pub(crate) fn placeholder(parts: &mut Parts, g: &Gfx, b: &SheetBox, view: &View) -> bool {
    let k = box_key(g, b);
    let mut drawn = parts.set(g, PartId::Crown, crown_rect(b), key_of(&(k, &view.clock)), |g| crown(g, b, view));
    drawn |= parts.set(g, PartId::Line, line_rect(b), key_of(&(k, &view.line, view.refused)), |g| line(g, b, view));
    let caret = caret_rect(g, b, view);
    drawn |= parts.set(g, PartId::Caret, caret, key_of(&k), |g| self::caret(g, caret));
    drawn |= parts.set(g, PartId::Results, results_rect(b), key_of(&(k, &view.rows, view.selected, view.line.is_empty())), |g| results(g, b, view));
    let (now_at, _, around_at) = columns(b);
    match (now_at, clock_rect(b)) {
        (Some(at), Some(clock_at)) => {
            drawn |= parts.set(g, PartId::Now, at, key_of(&(k, &view.date, &view.side)), |g| now(g, b, view));
            drawn |= parts.set(g, PartId::Clock, clock_at, key_of(&(k, &view.clock, view.seconds)), |g| clock(g, b, view));
        }
        _ => {
            parts.drop_part(PartId::Now);
            parts.drop_part(PartId::Clock);
        }
    }
    match around_at {
        Some(at) => drawn |= parts.set(g, PartId::Around, at, key_of(&(k, &view.side)), |g| around(g, b, view)),
        None => parts.drop_part(PartId::Around),
    }
    drawn
}

/// The three columns inside the sheet, under the crown: (now, centre, around).
/// On a narrow sheet only the centre shows, the full width.
pub(crate) fn columns(b: &SheetBox) -> (Option<Rect>, Rect, Option<Rect>) {
    let i = b.inside;
    let top = (CROWN_H + 10.0).max(i.y);
    let (y, h) = (top, i.bottom() - top);
    if b.narrow {
        return (None, Rect::new(i.x + 8.0, y, i.w - 16.0, h), None);
    }
    let side = (i.w * 0.22).clamp(200.0, 260.0);
    let gap = 16.0;
    let now = Rect::new(i.x + 8.0, y, side, h);
    let around = Rect::new(i.right() - 8.0 - side, y, side, h);
    let centre = Rect::new(now.right() + gap, y, around.x - gap - now.right() - gap, h);
    (Some(now), centre, Some(around))
}

fn d2d(r: Rect) -> D2D_RECT_F {
    rect(r.x, r.y, r.w, r.h)
}

/// The search line in the centre column.
pub(crate) fn line_rect(b: &SheetBox) -> Rect {
    let (_, c, _) = columns(b);
    Rect::new(c.x, c.y + 4.0, c.w, 44.0)
}

/// What's found, under the search line.
pub(crate) fn results_rect(b: &SheetBox) -> Rect {
    let (_, c, _) = columns(b);
    let top = line_rect(b).bottom() + 8.0;
    Rect::new(c.x, top, c.w, c.bottom() - top)
}

/// The clock in NOW: the part that ticks.
pub(crate) fn clock_rect(b: &SheetBox) -> Option<Rect> {
    columns(b).0.map(|now| Rect::new(now.x, now.y + 26.0, now.w, 52.0))
}

/// The crown: START, and the time.
pub(crate) fn crown(g: &Gfx, b: &SheetBox, view: &View) {
    let tk = g.theme.clone();
    let r = d2d(crown_rect(b));
    form::plate(g, b.form, r, 1.0);
    let well = form::well_rect(b.form, r);
    let inner = rect(well.left + 10.0, well.top, well.right - well.left - 20.0, well.bottom - well.top);
    g.text("START", &g.fonts.label, inner, tk.signal, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    g.text(&view.clock, &g.fonts.label, inner, tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
}

/// The search line: what's typed, or what to do.
pub(crate) fn line(g: &Gfx, b: &SheetBox, view: &View) {
    let tk = g.theme.clone();
    let line = line_rect(b);
    g.fill_round(d2d(line), 8.0, tk.raise, 0.92);
    g.stroke_round(d2d(line), 8.0, tk.line_strong, 0.9, 1.0);
    let text = Rect::new(line.x + 16.0, line.y, line.w - 32.0, line.h);
    let (words, colour) = match (view.line.is_empty(), view.refused) {
        (false, _) => (view.line.as_str(), tk.ink),
        (true, true) => ("Click here to type", tk.soft),
        (true, false) => ("Type to search apps, files and settings", tk.soft),
    };
    g.text(words, &g.fonts.title, d2d(text), colour, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// The caret, after what's typed: a part of its own, so blinking is a fade
/// the compositor does, never a drawing.
pub(crate) fn caret_rect(g: &Gfx, b: &SheetBox, view: &View) -> Rect {
    let line = line_rect(b);
    // Just before the hint when nothing is typed, just after the text when something is.
    let typed = if view.line.is_empty() { -3.0 } else { g.width_of(&view.line, &g.fonts.title) + 1.0 };
    let x = (line.x + 16.0 + typed).min(line.right() - 16.0);
    Rect::new(x, line.y + 11.0, 2.0, line.h - 22.0)
}

pub(crate) fn caret(g: &Gfx, r: Rect) {
    g.fill_round(d2d(r), 1.0, g.theme.signal, 1.0);
}

/// How tall a row of what's found is, with the gap under it.
pub(crate) const ROW_H: f32 = 40.0;
const ROW_GAP: f32 = 4.0;

/// `text` cut with an ellipsis to fit `width` in `format`.
fn fit(g: &Gfx, text: &str, format: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat, width: f32) -> String {
    if g.width_of(text, format) <= width {
        return text.to_string();
    }
    let mut cut: Vec<char> = text.chars().collect();
    while !cut.is_empty() {
        cut.pop();
        let tried: String = cut.iter().collect::<String>().trim_end().to_string() + "…";
        if g.width_of(&tried, format) <= width {
            return tried;
        }
    }
    String::new()
}

/// The rows that fit in what's found, at most.
pub(crate) fn rows_shown(b: &SheetBox) -> usize {
    ((results_rect(b).h + ROW_GAP) / (ROW_H + ROW_GAP)).floor().max(0.0) as usize
}

/// Where row `i` of what's found is drawn.
pub(crate) fn row_rect(b: &SheetBox, i: usize) -> Rect {
    let r = results_rect(b);
    Rect::new(r.x, r.y + i as f32 * (ROW_H + ROW_GAP), r.w, ROW_H)
}

/// What's found: a row each, its kind, title and where it's from, and what
/// choosing it does; the one Enter runs is lit.
pub(crate) fn results(g: &Gfx, b: &SheetBox, view: &View) {
    let tk = g.theme.clone();
    let r = results_rect(b);
    if view.rows.is_empty() {
        let said = if view.line.is_empty() { "Your pinned apps and recent files show here" } else { "Searching…" };
        g.text(said, &g.fonts.small, d2d(Rect::new(r.x, r.y + 10.0, r.w, 24.0)), tk.dim, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        return;
    }
    for (i, row) in view.rows.iter().take(rows_shown(b)).enumerate() {
        let at = row_rect(b, i);
        if Some(i) == view.selected {
            g.fill_round(d2d(at), 6.0, tk.raise, 0.92);
            g.stroke_round(d2d(at), 6.0, tk.line_strong, 0.9, 1.0);
        }
        let group = Rect::new(at.x + 12.0, at.y, 64.0, at.h);
        g.text(row.group(), &g.fonts.tiny, d2d(group), if Some(i) == view.selected { tk.signal } else { tk.dim }, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        let verb = row.verb();
        let verb_w = g.width_of(verb, &g.fonts.small) + 8.0;
        let words = Rect::new(group.right() + 6.0, at.y + 3.0, at.right() - group.right() - 18.0 - verb_w, 18.0);
        g.text(&fit(g, &row.title, &g.fonts.label, words.w), &g.fonts.label, d2d(words), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        let under = Rect::new(words.x, words.bottom(), words.w, 16.0);
        g.text(&fit(g, &row.subtitle, &g.fonts.tiny, under.w), &g.fonts.tiny, d2d(under), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        if Some(i) == view.selected {
            g.text(verb, &g.fonts.small, d2d(Rect::new(at.right() - verb_w - 10.0, at.y, verb_w, at.h)), tk.accent, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
    }
}

/// One line of a side: words on the left, and a value on the right.
struct Lines<'a> {
    g: &'a Gfx,
    x: f32,
    y: f32,
    w: f32,
    bottom: f32,
}

impl Lines<'_> {
    /// A section's heading; false when there's no room left for it and a line.
    fn head(&mut self, words: &str, rgb: u32) -> bool {
        if self.y + 40.0 > self.bottom {
            return false;
        }
        self.y += 6.0;
        self.g.text(words, &self.g.fonts.tiny, d2d(Rect::new(self.x, self.y, self.w, 16.0)), rgb, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        self.y += 16.0;
        true
    }

    fn line(&mut self, words: &str, value: &str, rgb: u32) {
        if self.y + 18.0 > self.bottom {
            return;
        }
        let g = self.g;
        let value_w = if value.is_empty() { 0.0 } else { g.width_of(value, &g.fonts.small) + 8.0 };
        let left = Rect::new(self.x, self.y, self.w - value_w, 18.0);
        g.text(&fit(g, words, &g.fonts.small, left.w), &g.fonts.small, d2d(left), rgb, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
        if !value.is_empty() {
            g.text(value, &g.fonts.small, d2d(Rect::new(self.x + self.w - value_w, self.y, value_w, 18.0)), g.theme.soft, 1.0, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        self.y += 19.0;
    }
}

/// "2:14 / 4:02".
fn minutes(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// NOW, round its clock: its title and today, then what's moving: what needs
/// you, the timers, what plays, what's running, and the desktops.
pub(crate) fn now(g: &Gfx, b: &SheetBox, view: &View) {
    let tk = g.theme.clone();
    let Some(now) = columns(b).0 else { return };
    g.text("NOW", &g.fonts.label, d2d(Rect::new(now.x, now.y, now.w, 24.0)), tk.signal, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    g.text(&view.date, &g.fonts.small, d2d(Rect::new(now.x, now.y + 80.0, now.w, 20.0)), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    let d: &StartData = &view.side.data;
    let mut l = Lines { g, x: now.x, y: now.y + 104.0, w: now.w, bottom: now.bottom() };
    if !d.needs.is_empty() && l.head("NEEDS YOU", tk.signal) {
        for a in &d.needs {
            let buttons: Vec<&str> = a.actions.iter().map(|(label, _)| label.as_str()).collect();
            l.line(&a.title, &buttons.join(" · "), tk.signal);
        }
    }
    if !d.timers.is_empty() && l.head("TIMERS", tk.dim) {
        for a in &d.timers {
            l.line(&a.title, &a.value, tk.ink);
        }
    }
    if let Some(p) = &d.playing {
        if l.head(if p.playing { "PLAYING" } else { "PAUSED" }, tk.dim) {
            let at = match (p.position, p.length) {
                (Some(at), Some(len)) => format!("{} / {}", minutes(at), minutes(len)),
                _ => String::new(),
            };
            l.line(&p.title, &at, tk.ink);
            l.line(&format!("{} · {}", p.artist, p.app), "", tk.soft);
        }
    }
    if !d.running.is_empty() && l.head("RUNNING", tk.dim) {
        for a in &d.running {
            let value = a.progress.map(|p| format!("{:.0}%", p * 100.0)).unwrap_or_else(|| a.value.clone());
            l.line(&a.title, &value, tk.ink);
        }
    }
    if !d.desktops.is_empty() && l.head("DESKTOPS", tk.dim) {
        for desk in &d.desktops {
            l.line(&desk.name, if desk.current { "here" } else { "" }, if desk.current { tk.ink } else { tk.soft });
        }
    }
}

/// The clock, to the second.
pub(crate) fn clock(g: &Gfx, b: &SheetBox, view: &View) {
    let tk = g.theme.clone();
    let Some(r) = clock_rect(b) else { return };
    let wide = g.width_of(&view.clock, &g.fonts.clock);
    g.text(&view.clock, &g.fonts.clock, d2d(r), tk.ink, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    let seconds = format!("{:02}", view.seconds);
    g.text(&seconds, &g.fonts.label, d2d(Rect::new(r.x + wide + 6.0, r.y + 8.0, 40.0, r.h - 8.0)), tk.soft, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
}

/// AROUND: the world round you. What's next today, the notifications, the
/// PC (battery, network, Bluetooth, sound), the dial and the weather.
pub(crate) fn around(g: &Gfx, b: &SheetBox, view: &View) {
    let tk = g.theme.clone();
    let Some(around) = columns(b).2 else { return };
    g.text("AROUND", &g.fonts.label, d2d(Rect::new(around.x, around.y, around.w, 24.0)), tk.signal, 1.0, DWRITE_TEXT_ALIGNMENT_LEADING);
    let d: &StartData = &view.side.data;
    let mut l = Lines { g, x: around.x, y: around.y + 24.0, w: around.w, bottom: around.bottom() };
    if let Some(w) = &d.weather {
        l.line(w, "", tk.soft);
    }
    if !d.events.is_empty() && l.head("TODAY", tk.dim) {
        for e in d.events.iter().take(3) {
            l.line(&format!("{}  {}", e.at, e.title), &e.when, tk.ink);
        }
    }
    if !d.notices.is_empty() && l.head("NOTIFICATIONS", tk.dim) {
        for n in d.notices.iter().take(3) {
            l.line(&format!("{}: {}", n.app, n.text), "", tk.ink);
        }
    }
    // With no notifications, the clipboard's texts.
    if !d.inbox_clips().is_empty() && l.head("CLIPBOARD", tk.dim) {
        for c in d.inbox_clips().iter().take(3) {
            l.line(&c.text, if c.pinned { "pinned" } else { "" }, tk.ink);
        }
    }
    let system = d.power.is_some() || d.network.is_some() || d.sound.is_some() || !d.bluetooth.is_empty();
    if system && l.head("SYSTEM", tk.dim) {
        if let Some(p) = d.power {
            let left = p.minutes.map(|m| format!("{} h {:02}", m / 60, m % 60)).unwrap_or_default();
            l.line(&format!("Battery {}%{}", p.percent, if p.charging { ", charging" } else { "" }), &left, tk.ink);
        }
        if let Some(n) = &d.network {
            l.line(&n.name, &format!("{}/4", n.bars), tk.ink);
        }
        for b in d.bluetooth.iter().take(2) {
            l.line(&b.name, &b.battery.map_or_else(|| "Bluetooth".to_string(), |p| format!("{p}%")), tk.ink);
        }
        if let Some(s) = &d.sound {
            l.line(&format!("Sound · {}", s.output), &if s.muted { "muted".to_string() } else { format!("{}%", s.percent) }, tk.ink);
        }
    }
    if let Some(dial) = &d.dial {
        if l.head("DIAL", tk.dim) {
            let state = if dial.linked { "Linked" } else { "Not linked" };
            let battery = dial.battery.map(|b| format!("{b}%")).unwrap_or_default();
            let said = dial.on().map_or(state.to_string(), |on| format!("{state} · {on}"));
            l.line(&said, &battery, if dial.linked { tk.ink } else { tk.soft });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::place::{sample_dock, sheet_box};
    use super::*;

    #[test]
    fn the_body_is_shaped_at_the_top_and_square_at_the_foot() {
        let (w, h) = (1000.0, 500.0);
        let top_left = |points: &[(f32, f32)]| points.iter().filter(|p| p.1 < 0.01).map(|p| p.0).fold(f32::MAX, f32::min);
        for form in [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee] {
            let points = outline(form, w, h);
            // The foot is square where it stands on the dock.
            assert!(points.contains(&(0.0, h)) && points.contains(&(w, h)), "{form:?}");
            // Nothing is outside the picture.
            assert!(points.iter().all(|&(x, y)| (-0.01..=w + 0.01).contains(&x) && (-0.01..=h + 0.01).contains(&y)), "{form:?}");
            // The top corners are shaped, never square.
            assert!(!points.contains(&(0.0, 0.0)) && !points.contains(&(w, 0.0)), "{form:?}");
            let cut = top_left(&points);
            match form {
                Form::Clamp => assert_eq!(cut, CUT),
                Form::Vee => assert!(points.contains(&(w / 2.0 - 70.0, 0.0)), "the fin stands at the top centre"),
                Form::Shutter => assert_eq!(cut, CUT + 6.0, "one big diagonal at the leading corner"),
                Form::Elbow => assert!((cut - ELBOW).abs() < 0.01, "{cut}"),
            }
        }
        // The island's own outline, for comparison, hangs the other way: its shaped corners are at the bottom.
        let island = form::outline(Form::Clamp, rect(0.0, 0.0, w, h));
        assert!(island.contains(&(0.0, 0.0)) && island.contains(&(w, 0.0)));
    }

    #[test]
    fn the_columns_fit_inside_and_a_narrow_sheet_shows_only_the_centre() {
        for (sw, sh) in [(1366.0, 768.0), (1920.0, 1080.0), (2560.0, 1440.0), (960.0, 1707.0)] {
            let s = Rect::new(0.0, 0.0, sw, sh);
            for form in [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee] {
                let b = sheet_box(s, 1.0, Some(sample_dock(s, form)), form);
                let (now, centre, around) = columns(&b);
                assert!(b.inside.holds(&centre), "{sw}x{sh} {form:?}: {centre:?} in {:?}", b.inside);
                assert!(centre.w >= 420.0, "{sw}x{sh}: a result row with its icon, title and action");
                assert_eq!(now.is_none(), b.narrow);
                for side in [now, around].into_iter().flatten() {
                    assert!(b.inside.holds(&side) && side.w >= 200.0, "{sw}x{sh} {form:?}");
                    assert!(side.right() <= centre.x || side.x >= centre.right(), "the sides keep clear of the centre");
                }
                assert!(b.inside.holds(&line_rect(&b)));
                // The crown on the top edge, clear of the columns.
                let c = crown_rect(&b);
                assert!(c.bottom() <= centre.y && c.x >= 0.0 && c.right() <= b.sheet.w);
            }
        }
    }
}
