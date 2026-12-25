//! Start's power-on and power-off: the one timeline every style opens and
//! closes on, through Start's [`Machine`](super::Machine).
//!
//! **Nothing travels.** Every panel stands where it rests, whole, from the
//! first frame; what changes is how much of the sheet is lit.
//!
//! **Power-on** (real time in every feel, from the first composed frame; the
//! feel gives it its inertia, its impact and its flash):
//! - 0 ms: the rows of the search line and the top hit are lit, a beam (the
//!   theme's accent, 2 DIPs and a 6-DIP glow) at each edge of them.
//! - 0 to 200 ms: one cut on the whole sheet opens up and down from there
//!   on a Heavy open ([`mass`]: it speeds up, holds its speed and brakes),
//!   on whole pixels, landing exactly at 200 ms. The beams ride its edges
//!   and fade over its last 40 ms.
//! - 200 ms, the lock-on, one impact: the whole console drops a device
//!   pixel and is back 33 ms later, every status lamp snaps on (the styles'
//!   boot mark at [`LOCK_MS`]), and every module's frame flashes, the
//!   flash decaying as light does (gone by 320 ms). The gears' turns end
//!   with it. From 233 ms nothing moves but the loops and the reticle's
//!   own act; only the flash's light fades on.
//!
//! **Power-off**: the cut closes to the search line's height on a Heavy
//! close (eased in, 100 ms), the beams riding its edges into one line; the
//! line shrinks to its middle and goes (30 ms). Gone at 130 ms. The lamps
//! go out at once, and the stage fades out with it.
//!
//! No springs, no scale, no slide: every moving edge lands on a whole pixel.
//! In Calm the sheet is simply there, with no beam, and simply gone.

use super::super::gfx::{Gfx, rect};
use super::super::mass::{self, Class, Move, Weight};
use super::super::motion::{CLOSE, feel};
use super::body::{Boot, View};
use super::input::{Group, Spot};
use super::module::{ModId, Module, whole};
use super::parts::{Look, PartId};
use super::place::{Rect, SheetBox};
use super::rig::Rig;
use super::style::{Cue, Layout};
use super::{FOOT, MARGIN};

/// The reveal's run, and the beams' fade over its end (real ms).
pub(crate) const REVEAL_MS: f32 = 200.0;
pub(crate) const BEAM_FADE_MS: f32 = 40.0;
/// The lock-on, as the cut lands: the lamps light and the impact drops the
/// console; by [`LOCKED_MS`] the impact is back and nothing moves.
pub(crate) const LOCK_MS: f32 = REVEAL_MS;
pub(crate) const LOCKED_MS: f32 = REVEAL_MS + mass::IMPACT_MS;
/// How bright the frames' flash is at the lock-on (before the feel's flash).
const PULSE: f32 = 0.55;
/// The power-off: the cut closing, then the line going out.
pub(crate) const SHUT_MS: f32 = 100.0;
pub(crate) const LINE_OUT_MS: f32 = 30.0;
pub(crate) const CLOSE_MS: f32 = SHUT_MS + LINE_OUT_MS;
/// A beam: its bright line and the glow either side of it (DIPs).
pub(crate) const BEAM: f32 = 2.0;
pub(crate) const GLOW: f32 = 6.0;
pub(crate) const BEAM_H: f32 = BEAM + 2.0 * GLOW;
/// What's lit from the first frame reaches this far past the line and the top hit.
const BAND_PAD: f32 = 8.0;

/// A beam this frame: where its middle is (sheet DIPs, from the sheet's
/// top), how far it reaches across (1: the sheet's width, about its middle)
/// and how bright.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Beam {
    pub y: f32,
    pub wide: f32,
    pub opacity: f32,
}

/// What of the sheet is lit this frame: the rows it's cut to (sheet DIPs,
/// none: all of it), and the two beams.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Lit {
    pub cut: Option<(f32, f32)>,
    pub beams: [Beam; 2],
}

impl Lit {
    /// All of it, no beam: at rest, and in Calm.
    pub(crate) fn whole() -> Self {
        Self::default()
    }

    /// Nothing at all.
    pub(crate) fn dark(line: f32) -> Self {
        Self { cut: Some((line, line)), beams: [Beam::default(); 2] }
    }

    /// Whether the rows from `top` to `bottom` (sheet DIPs) are all lit.
    #[cfg(test)]
    pub(crate) fn shows(&self, top: f32, bottom: f32) -> bool {
        self.cut.is_none_or(|(t, b)| t <= top && b >= bottom)
    }
}

/// What's lit from the first frame: the search line and, when something is
/// found, the top hit, padded (sheet DIPs: top, bottom).
pub(crate) fn band(lay: &Layout, view: &View) -> (f32, f32) {
    let line = lay.line;
    let hit = (!view.rows.is_empty()).then(|| lay.at(Spot { group: Group::Centre, at: 0 })).flatten();
    let (top, bottom) = hit.map_or((line.y, line.bottom()), |h| (line.y.min(h.y), line.bottom().max(h.bottom())));
    (top - BAND_PAD, bottom + BAND_PAD)
}

/// Where the power-off closes to: the search line's middle.
pub(crate) fn line_y(lay: &Layout) -> f32 {
    lay.line.y + lay.line.h / 2.0
}

/// How far the cut can reach, all of Start's window (sheet DIPs).
pub(crate) fn reach(b: &SheetBox) -> (f32, f32) {
    (-MARGIN, b.sheet.h + FOOT)
}

/// A row `y` of the sheet (DIPs) on the window's pixel grid at `scale`:
/// down (`up` false) or up to a whole pixel.
fn snap(y: f32, scale: f32, up: bool) -> f32 {
    let px = (MARGIN + y) * scale;
    let px = if up { (px - 1e-3).ceil() } else { (px + 1e-3).floor() };
    px / scale - MARGIN
}


/// The feel's weight with its times taken out: the power-on and the
/// power-off keep real time in every feel (their lock-on is a fixed frame
/// the dock's gear and the styles' marks stop on); Calm, no time at all.
fn real_time() -> Weight {
    let w = mass::weight();
    Weight { times: if w.calm { 0.0 } else { 1.0 }, ..w }
}

/// The power-on's cut: a Heavy open of [`REVEAL_MS`], and its impact.
pub(crate) fn reveal() -> Move {
    Move::with(Class::HeavyOpen, REVEAL_MS, real_time())
}

/// The power-off's cut: a Heavy close of [`SHUT_MS`].
pub(crate) fn shut() -> Move {
    Move::with(Class::HeavyClose, SHUT_MS, real_time())
}

/// How far the whole console has dropped `ms` (real) into the power-on:
/// the impact's device pixel as the cut lands, held 33 ms; else none.
pub(crate) fn drop_px(ms: f32) -> f32 {
    reveal().impact_px(ms)
}

/// The power-on `ms` (real) after its first frame: the cut opening from
/// `band` out to `reach`, on whole pixels at `scale`, and its beams.
pub(crate) fn opening(ms: f32, band: (f32, f32), reach: (f32, f32), scale: f32) -> Lit {
    if ms >= REVEAL_MS {
        return Lit::whole();
    }
    let e = reveal().at(ms);
    let top = snap(band.0 + (reach.0 - band.0) * e, scale, false).max(reach.0);
    let bottom = snap(band.1 + (reach.1 - band.1) * e, scale, true).min(reach.1);
    let opacity = ((REVEAL_MS - ms) / BEAM_FADE_MS).clamp(0.0, 1.0);
    Lit { cut: Some((top, bottom)), beams: [Beam { y: top, wide: 1.0, opacity }, Beam { y: bottom, wide: 1.0, opacity }] }
}

/// The power-off `ms` (real) in: the cut closing from all of `reach` to
/// the line at `line`, eased in, its beams riding its edges; then the one
/// line shrinking to its middle and going out.
pub(crate) fn closing(ms: f32, line: f32, reach: (f32, f32), scale: f32) -> Lit {
    // The line it closes to, on a whole pixel too.
    let line = snap(line, scale, false);
    if ms >= CLOSE_MS {
        return Lit::dark(line);
    }
    if ms >= SHUT_MS {
        let r = ((ms - SHUT_MS) / LINE_OUT_MS).clamp(0.0, 1.0);
        let gone = Beam { y: line, wide: 1.0 - r * r, opacity: 1.0 - r };
        return Lit { cut: Some((line, line)), beams: [gone, Beam { opacity: 0.0, ..gone }] };
    }
    let e = shut().at(ms);
    let top = snap(reach.0 + (line - reach.0) * e, scale, true).min(line);
    let bottom = snap(reach.1 + (line - reach.1) * e, scale, false).max(line);
    Lit { cut: Some((top, bottom)), beams: [Beam { y: top, wide: 1.0, opacity: 1.0 }, Beam { y: bottom, wide: 1.0, opacity: 1.0 }] }
}

/// A beam across `r` (its height [`BEAM_H`]): the bright line along its
/// middle and the glow either side, in the theme's accent, `alpha` bright.
pub(crate) fn draw_beam(g: &Gfx, r: Rect, alpha: f32) {
    let accent = g.theme.accent;
    let mid = r.y + r.h / 2.0;
    let steps = GLOW.round() as i32;
    for i in 0..steps {
        let fall = 1.0 - (i as f32 + 0.5) / GLOW;
        let a = alpha * 0.42 * fall * fall;
        let off = BEAM / 2.0 + i as f32;
        g.fill_round(rect(r.x, mid - off - 1.0, r.w, 1.0), 0.0, accent, a);
        g.fill_round(rect(r.x, mid + off, r.w, 1.0), 0.0, accent, a);
    }
    g.fill_round(rect(r.x, mid - BEAM / 2.0, r.w, BEAM), 0.0, accent, alpha);
    // A hotter core, toward white, down its middle.
    g.fill_round(rect(r.x, mid - 0.5, r.w, 1.0), 0.0, 0xFF_FFFF, alpha * 0.35);
}

/// Whether the status lamps are lit through `boot`: from the lock-on, at
/// rest, and never through the power-off.
pub(crate) fn lamps_on(boot: Boot) -> bool {
    match boot {
        Boot::Opening(ms) => f32::from(ms) >= LOCK_MS,
        Boot::Closing(_) => false,
        Boot::Rest => true,
    }
}

/// Where a style's sheet draws differently through the power-on (its
/// lamps light at the lock-on) and the power-off (they go out at once).
pub(crate) const MARKS: (&[f32], &[f32]) = (&[LOCK_MS], &[0.0]);

/// The module holding the search line, if one does.
pub(crate) fn line_module(mods: &[Module]) -> Option<&Module> {
    mods.iter().find(|m| m.parts.contains(&PartId::Line))
}

/// When the reveal reaches `m` (real ms): at once where it shares rows with
/// `band`, else as the cut's edge passes its nearest row.
pub(crate) fn reached(b: &SheetBox, band: (f32, f32), m: &Module) -> f32 {
    let (top, bottom) = reach(b);
    let (d, room) = if m.rect.bottom() < band.0 {
        (band.0 - m.rect.bottom(), band.0 - top)
    } else if m.rect.y > band.1 {
        (m.rect.y - band.1, bottom - band.1)
    } else {
        return 0.0;
    };
    // The share of the way the edge must go, back through the Heavy open
    // (halved: it only ever goes on).
    let e = (d / room.max(1.0)).clamp(0.0, 1.0);
    let cut = reveal();
    let (mut lo, mut hi) = (0.0f32, cut.ms);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if cut.at(mid) < e {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// The power-on's cues: every module's frame flashes as it locks on (its
/// glow on at once at [`LOCK_MS`], then decaying as light does). The
/// panels themselves have none: the cut reveals them where they stand.
/// None for the whole sheet as one.
pub(crate) fn open(b: &SheetBox, mods: &[Module], rig: &Rig) -> Vec<Cue> {
    let _ = (b, rig);
    if whole(mods) || mods.is_empty() {
        return Vec::new();
    }
    let at = feel().ms(LOCK_MS);
    let peak = PULSE * real_time().flash;
    mods.iter()
        .filter(|m| !m.is_whole())
        .flat_map(|m| {
            let id = PartId::Glow(m.id);
            [Cue::new(id, Look::faded(0.0), Look::faded(peak), CLOSE).after(at).eased_in(1.0), Cue::new(id, Look::faded(1.0), Look::faded(0.0), CLOSE).after(at).decaying()]
        })
        .collect()
}

/// The power-off's cues: the leaders and the tracers go at once; the cut
/// takes the rest.
pub(crate) fn close(b: &SheetBox, mods: &[Module], rig: &Rig) -> Vec<Cue> {
    let _ = b;
    if whole(mods) || mods.is_empty() {
        return Vec::new();
    }
    let gone = Look::faded(0.0);
    let mut cues = Vec::new();
    for l in &rig.leaders {
        cues.extend((0..l.route.segments().count()).map(|s| Cue::new(PartId::Lead(l.first.saturating_add(s as u8)), gone, gone, CLOSE)));
    }
    cues.extend((0..rig.tracers.len()).map(|n| Cue::new(PartId::Tracer(n as u8), gone, gone, CLOSE)));
    // At once, on a clock: no spring.
    cues.into_iter().map(|c| c.eased_in(1.0)).collect()
}

/// What a key during the power-on settles at once: the line's module and all it holds.
pub(crate) fn settles(mods: &[Module]) -> Vec<PartId> {
    line_module(mods).filter(|m| !m.is_whole()).map(|m| std::iter::once(PartId::Module(m.id)).chain(m.parts.iter().copied()).collect()).unwrap_or_default()
}

/// The modules in the order the reveal reaches them, and when (real ms).
pub(crate) fn order(b: &SheetBox, band: (f32, f32), mods: &[Module]) -> Vec<(f32, ModId)> {
    let mut order: Vec<(f32, ModId)> = mods.iter().map(|m| (reached(b, band, m), m.id)).collect();
    order.sort_by(|a, z| a.0.total_cmp(&z.0));
    order
}
