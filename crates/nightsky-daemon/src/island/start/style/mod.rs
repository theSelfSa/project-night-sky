//! Start's styles: the frame every style plugs into, and which one draws for
//! each of the eleven names a theme can give.
//!
//! A style lays the sheet out (`layout`), draws its parts (`draw`), and
//! choreographs them: how they come in (`open`) and go (`close`), how the
//! highlight moves (`select`), what happens when something needs you
//! (`alert`) or the highlight changes group (`panel`), and the small signs of
//! life while it rests (`idle`). Every method has a default, the plain
//! placeholder's.
//!
//! Motion is cues: a part moving from one look to another on a spring from
//! the motion table, starting a while in, held on twos where the feel holds
//! them. Cues only ever move, fade, scale or cut a part's still picture: the
//! compositor does it, and nothing is drawn again while it moves. With motion
//! calmed no cue plays and nothing runs for show: the sheet is simply there.

pub(crate) mod deck;
pub(crate) mod tribunal;

#[cfg(test)]
use std::cell::RefCell;
use std::collections::HashMap;

use nightsky_theme::StartStyle;
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT, IDWriteTextFormat};

use super::super::gfx::{Gfx, rect};
use super::super::motion::{Preset, SLIDE, feel};
use super::super::spring::Spring;
use super::body::{self, View};
use super::input::{Group, Spot};
use super::conductor::{Act, shows_only_in_acts};
use super::module::Module;
use super::rig::{Rig, Route};
use super::tier;
use super::parts::{Look, PartId, Parts};
use super::place::{Rect, SheetBox};

/// The style that draws for `id`: Flight Deck and Tribunal have a look of
/// their own, and the other nine names draw Flight Deck in the theme's own
/// colours.
pub(crate) fn drawn(id: StartStyle) -> StartStyle {
    if id == StartStyle::Tribunal { id } else { StartStyle::Deck }
}

/// The style a theme names, as [`drawn`] has it.
pub(crate) fn of(id: StartStyle) -> &'static dyn Style {
    if drawn(id) == StartStyle::Tribunal { &tribunal::Tribunal } else { &deck::Deck }
}

/// The styles with a look of their own: what the tests that every style
/// repeats run over.
#[cfg(test)]
pub(crate) const BUILT: [StartStyle; 2] = [StartStyle::Deck, StartStyle::Tribunal];

/// Where everything stands on one sheet for one view, in the sheet's DIPs.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    /// The search line: a click there takes the keyboard.
    pub line: Rect,
    /// Every row of what's found and every side item that does something,
    /// where the highlight lights it and the pointer finds it.
    pub spots: Vec<(Spot, Rect)>,
    /// The style's named regions, which must never overlap, each by its four
    /// corners as they really stand (a tilted station by its tilted corners).
    pub regions: Vec<(&'static str, [(f32, f32); 4])>,
    /// A tall sheet: room for more.
    pub tall: bool,
    /// How many of the dock's pins it shows. They're the last centre spots,
    /// after the rows it shows; a pin is run by the dock's key for it.
    pub pins: usize,
}

impl Layout {
    /// Where `spot` is, if it shows.
    pub(crate) fn at(&self, spot: Spot) -> Option<Rect> {
        self.spots.iter().find(|(s, _)| *s == spot).map(|(_, r)| *r)
    }
}

/// How long a style's moment has been going, for the looks that run on a
/// clock rather than a spring.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Life {
    /// Seconds since it opened.
    pub open: f32,
    /// Seconds since something came to need you, while it still does.
    pub alert: Option<f32>,
    /// Seconds since the dial or an arrow last stepped the machine one tooth
    /// (none in Calm).
    pub click: Option<f32>,
    /// The music's level as it plays (0 to 1), on twos, for a VU needle;
    /// none while nothing plays, and in Calm.
    pub level: Option<f32>,
    /// Real milliseconds since a row was run, while its Run plays.
    pub run: Option<f32>,
}

/// The plain placeholder: a search line, rows and two lists.
#[cfg(test)]
pub(crate) struct Placeholder;

#[cfg(test)]
impl Style for Placeholder {}

/// A style. Every method's default is the placeholder's.
pub(crate) trait Style: Sync {
    /// The sheet fitted to what it holds for this view: the default keeps it as
    /// its screen has it.
    fn fit(&self, b: &SheetBox, view: &View) -> SheetBox {
        let _ = view;
        *b
    }

    /// Where everything stands on this sheet for this view.
    fn layout(&self, b: &SheetBox, view: &View) -> Layout {
        body::layout(b, view)
    }

    /// The modules the sheet is made of, back to front: each a face of its own
    /// with the glass cut to it, holding its parts. The default is the whole
    /// sheet as one, today's slab: the body under every part.
    fn modules(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Module> {
        let _ = (view, lay);
        vec![Module::whole(b)]
    }

    /// The style's acts: small moves that each belong to one module, played one
    /// at a time by the conductor while Start rests. None by default.
    fn acts(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Act> {
        let _ = (b, view, lay);
        Vec::new()
    }

    /// How the sheet answers `event`. The shared answers by default.
    fn react(&self, event: &super::react::Event, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        super::react::answer(event, &self.modules(b, view, lay), &self.rig(b, view, lay), b, view, lay)
    }

    /// The parts that each hold one value (a clock): drawn again for a new
    /// value, they're refreshed in place. None by default.
    fn values(&self) -> Vec<PartId> {
        Vec::new()
    }

    /// The rig that carries the modules: its pieces, the leaders and the routes
    /// its tracers run. None by default.
    fn rig(&self, b: &SheetBox, view: &View, lay: &Layout) -> Rig {
        let _ = (b, view, lay);
        Rig::default()
    }

    /// Sets every part but the body for `view`, drawing only those whose share
    /// of it changed; true when any was drawn.
    fn draw(&self, parts: &mut Parts, g: &Gfx, b: &SheetBox, view: &View, lay: &Layout) -> bool {
        let _ = lay;
        body::placeholder(parts, g, b, view)
    }

    /// How the parts come in as it opens. With modules, the boot director
    /// powers them on from the dock. The placeholder's search line and what's
    /// found come in from 60% on SLIDE, readable well within 300 ms.
    fn open(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let mods = self.modules(b, view, lay);
        if !super::module::whole(&mods) {
            return super::boot::open(b, &mods, &self.rig(b, view, lay));
        }
        let from = Look { opacity: 0.6, ..Look::default() };
        [PartId::Line, PartId::Caret, PartId::Results].into_iter().map(|part| Cue::new(part, from, Look::default(), SLIDE)).collect()
    }

    /// How the parts go as it closes, while the sheet sinks. With modules,
    /// the close director powers them down in reverse.
    fn close(&self, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        super::boot::close(b, &self.modules(b, view, lay), &self.rig(b, view, lay))
    }

    /// The highlight moved from `from` to `to` (each where it lights, on the sheet).
    fn select(&self, from: Rect, to: Rect, lay: &Layout) -> Vec<Cue> {
        let _ = (from, to, lay);
        Vec::new()
    }

    /// Something came to need you (`on`), or no longer does.
    fn alert(&self, on: bool, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = (on, b, view, lay);
        Vec::new()
    }

    /// The dial or an arrow stepped the highlight: the machine's shaft turns
    /// one tooth (`dir` +1 on, −1 back), already counted in `view.shaft`.
    fn click(&self, dir: i32, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = (dir, b, view, lay);
        Vec::new()
    }

    /// Whether running a row plays its Run: the hit-stop, the impact and the
    /// throw, before the close.
    fn runs(&self) -> bool {
        false
    }

    /// Whether a turn of the shaft changes a picture (Tribunal's hex racks
    /// light a tooth on), so a click draws the sheet again.
    fn shaft_draws(&self) -> bool {
        false
    }

    /// The read-outs that flip when their value changes, each by a number of
    /// the style's, with the value it shows now.
    fn flaps(&self, b: &SheetBox, view: &View) -> Vec<(u8, String)> {
        let _ = (b, view);
        Vec::new()
    }

    /// Read-out `id` changed from `old` to what `view` has now: its flip
    /// (the old digits' leaves falling and landing, a drum rolling, a needle
    /// swinging).
    fn flip(&self, id: u8, old: &str, b: &SheetBox, view: &View, lay: &Layout) -> Vec<Cue> {
        let _ = (id, old, b, view, lay);
        Vec::new()
    }

    /// The highlight moved into another group.
    fn panel(&self, to: Group, lay: &Layout) -> Vec<Cue> {
        let _ = (to, lay);
        Vec::new()
    }

    /// Looks that run on a clock, laid over the rest: idle life, and pulses.
    /// `lively` is false when idle life rests (calm, battery saver): then
    /// nothing may move for show, and what would is still. Parts not named
    /// keep their look; `parts` says where each stands.
    fn idle(&self, life: Life, b: &SheetBox, view: &View, parts: &Parts, lively: bool) -> Vec<(PartId, Look)> {
        let _ = (life, b, view, parts, lively);
        Vec::new()
    }

    /// The moments of the boot (ms of the theme's time) at which what the sheet
    /// draws changes (a part lent or given back, a lamp going FREE), and of the
    /// close: the boot's clock runs every frame, and the sheet is drawn again
    /// only as it passes one.
    fn boot_marks(&self) -> (&'static [f32], &'static [f32]) {
        (&[], &[])
    }

    /// How often idle life wants a frame while it runs on sheet `b`, if it
    /// moves at all.
    fn idle_frame(&self, b: &SheetBox) -> Option<f32> {
        let _ = b;
        None
    }
}

/// One part's move: from one look to another on a spring from the table,
/// starting `delay` ms in (the theme's own time, as the motion specs write it),
/// drawn every frame (nothing on Start steps on twos any more). A `light` cue
/// changes only light (colour and opacity): with motion calmed it lands at once
/// on its end look's fade, where every other cue is dropped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cue {
    pub part: PartId,
    pub from: Look,
    pub to: Look,
    pub preset: Preset,
    pub delay: f32,
    pub light: bool,
    /// Its share of a longer reveal: it shows only between these points of
    /// its spring's way (0 to 1), as a leader's segments one after another.
    pub span: Option<(f32, f32)>,
    /// A route it runs along, by length, faded in and out at its ends.
    pub along: Option<Route>,
    /// It keeps its own time ([`Cue::own_time`]).
    pub own: bool,
    /// On a clock of real time, not a spring: eased over this many ms,
    /// from its delay on ([`Cue::eased_in`], [`Cue::eased_out`]).
    pub eased: Option<(f32, Ease)>,
}

/// How an eased cue runs: slow first, as a thing let go (the put-away), or
/// fast first, as a thing let out (a station unrolling, the rig growing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ease {
    In,
    Out,
    /// As light decays: all of it at once, then exponentially less, gone at
    /// [`mass::LIGHT_CUT_MS`](super::super::mass::LIGHT_CUT_MS).
    Light,
    /// As the power-on's cut: a Heavy open's drive with the feel's inertia, so
    /// what it drives turns on the cut's own move.
    Heavy,
}

impl Cue {
    pub(crate) fn new(part: PartId, from: Look, to: Look, preset: Preset) -> Self {
        Self { part, from, to, preset, delay: 0.0, light: false, span: None, along: None, own: false, eased: None }
    }

    /// Starting this many ms in.
    pub(crate) fn after(self, delay: f32) -> Self {
        Self { delay, ..self }
    }

    /// Keeping its own time in every feel: its spring as a snap feel has it.
    /// For what answers input at once (the cursor, the reticle): a slow
    /// theme's feel stays in the rest.
    pub(crate) fn own_time(self) -> Self {
        Self { own: true, ..self }
    }

    /// How far it shows a change, from its first look to its last, in DIPs: a
    /// move, a cut or a route as it is; a fade, a scale and a turn as much as
    /// they show (a 1/255 step of light, a part 100 DIPs across, a turn at 35
    /// DIPs out). What a spring has left of it times this is what's left to see.
    pub(crate) fn travel(&self) -> f32 {
        let (a, z) = (self.from, self.to);
        let d = |x: f32, y: f32| (x - y).abs();
        let moved = d(a.dx, z.dx).max(d(a.dy, z.dy));
        let cut = d(a.clip.0, z.clip.0).max(d(a.clip.1, z.clip.1)).max(d(a.clip.2, z.clip.2)).max(d(a.clip.3, z.clip.3));
        let sized = (d(a.scale, z.scale).max(d(a.sy, z.sy))) * 100.0;
        let turned = d(a.turn, z.turn).max(d(a.lean, z.lean)) * 35.0 * std::f32::consts::PI / 180.0;
        let faded = d(a.opacity, z.opacity) * 64.0;
        let route = self.along.map_or(0.0, |r| r.length());
        moved.max(cut).max(sized).max(turned).max(faded).max(route)
    }

    /// Eased in over `ms` of real time in every feel (the put-away: gone in
    /// time whatever the theme's pace).
    pub(crate) fn eased_in(self, ms: f32) -> Self {
        Self { eased: Some((ms, Ease::In)), ..self }
    }

    /// Eased out over `ms` of real time in every feel: quick at first, landing
    /// gently, and never past its end (a station unrolling).
    pub(crate) fn eased_out(self, ms: f32) -> Self {
        Self { eased: Some((ms, Ease::Out)), ..self }
    }

    /// Driven over `ms` of real time as the power-on's cut is (a Heavy open),
    /// landing with it: the machine's gears coupled to the reveal.
    pub(crate) fn driven(self, ms: f32) -> Self {
        Self { eased: Some((ms, Ease::Heavy)), ..self }
    }

    /// From its delay on, as a flash of light decays: shown at once and then
    /// less and less, landing as the light is cut, in real time.
    pub(crate) fn decaying(self) -> Self {
        Self { eased: Some((super::super::mass::LIGHT_CUT_MS, Ease::Light)), ..self }
    }

    /// Only between `span` of its spring's way.
    pub(crate) fn span(self, span: (f32, f32)) -> Self {
        Self { span: Some(span), ..self }
    }

    /// Along `route`, by length, as a tracer runs: its look is moved from the
    /// route's start to where it is, faded in over the first 8% of the way and
    /// out over the last.
    pub(crate) fn along(self, route: Route) -> Self {
        Self { along: Some(route), ..self }
    }

    /// Its look `shown` of the way along its spring.
    pub(crate) fn look_at(&self, shown: f32) -> Look {
        let t = match self.span {
            Some((a, b)) => ((shown - a) / (b - a).max(f32::EPSILON)).clamp(0.0, 1.0),
            None => shown,
        };
        let mut look = self.from.mix(self.to, t);
        if let Some(route) = self.along {
            let t = t.clamp(0.0, 1.0);
            let ((x, y), (x0, y0)) = (route.at(t), route.at(0.0));
            look.dx += x - x0;
            look.dy += y - y0;
            look.opacity *= (t / 0.08).min((1.0 - t) / 0.08).clamp(0.0, 1.0);
        }
        look
    }

    /// A change of light only, which Calm keeps.
    pub(crate) fn light(self) -> Self {
        Self { light: true, ..self }
    }
}

struct Live {
    cue: Cue,
    spring: Spring,
    /// How far along it shows, 0 to 1.
    shown: f32,
}

/// How little of a move is left when it counts as landed (DIPs, or as
/// much as shows of a fade or a turn): under half a device pixel up to 200%.
pub(crate) const LANDED: f32 = 0.25;

/// Cues playing together from one moment: an opening, a closing, a move of the highlight.
pub(crate) struct Score {
    live: Vec<Live>,
    /// How long it has run, in the theme's own time (ms).
    ms: f32,
    /// How long it has run in real time (ms), and when it must have landed (a
    /// dial step, an act), if it must.
    real: f32,
    until: Option<f32>,
}

/// The last stretch of a score's time (real ms) in which what's left of its
/// springs' swing is drawn in to nothing, so it lands on time, smoothly.
pub(crate) const TAPER_MS: f32 = 60.0;

impl Score {
    pub(crate) fn new(cues: Vec<Cue>) -> Self {
        let live = cues
            .into_iter()
            .map(|cue| {
                let mut spring = Spring::unit(0.0, cue.preset);
                if cue.own {
                    spring = spring.own_time();
                }
                spring.to(1.0);
                Live { cue, spring, shown: 0.0 }
            })
            .collect();
        Self { live, ms: 0.0, real: 0.0, until: None }
    }

    /// Every cue already landed on its end look: what Calm shows of light.
    pub(crate) fn landed(cues: Vec<Cue>) -> Self {
        let live = cues
            .into_iter()
            .map(|cue| {
                let mut spring = Spring::unit(0.0, cue.preset);
                spring.to(1.0);
                spring.snap(1.0);
                Live { cue, spring, shown: 1.0 }
            })
            .collect::<Vec<_>>();
        let ms = cues_after(&live);
        Self { live, ms, real: 0.0, until: None }
    }

    /// The cues on `ids` land at once, wherever they were.
    pub(crate) fn settle(&mut self, ids: &[PartId]) {
        for l in self.live.iter_mut().filter(|l| ids.contains(&l.cue.part)) {
            l.spring.snap(1.0);
            l.shown = 1.0;
            l.cue.delay = 0.0;
        }
    }

    /// The same score, landed whole by `ms` real ms from its start: each spring
    /// keeps its feel, its kick and its bounce, but what it has left is drawn
    /// in over the last [`TAPER_MS`] and it lands on time, no tail; an eased
    /// cue ends by then too.
    pub(crate) fn within(self, ms: f32) -> Self {
        Self { until: Some(ms), ..self }
    }

    /// Moves on by `dt` real seconds.
    pub(crate) fn step(&mut self, dt: f32) {
        let f = feel();
        let before = self.ms;
        self.ms += f.ms(dt * 1000.0);
        self.real += dt * 1000.0;
        let pace = f.ms(1.0);
        // What's left of its time, while it must land: drawn in over the last stretch.
        let left = self.until.map(|u| u - self.real);
        let keep = left.map_or(1.0, |left| {
            let s = (left / TAPER_MS.min(self.until.unwrap_or(0.0) / 2.0).max(1.0)).clamp(0.0, 1.0);
            s * s * (3.0 - 2.0 * s)
        });
        if left.is_some_and(|left| left <= 0.0) {
            for l in &mut self.live {
                l.spring.snap(1.0);
                l.shown = 1.0;
            }
            return;
        }
        for l in &mut self.live {
            if let Some((len, ease)) = l.cue.eased {
                // Its delay in the theme's time, as every cue's; its run in real time.
                let since = f.real(self.ms - l.cue.delay);
                if since <= 0.0 || l.shown == 1.0 {
                    continue;
                }
                let p = (since / len.max(1.0)).min(1.0);
                l.shown = match ease {
                    Ease::In => p * p,
                    Ease::Out => super::super::mass::ease_out(p),
                    Ease::Light => 1.0 - super::super::mass::light(since),
                    Ease::Heavy => super::super::mass::drive(p, super::super::mass::weight().inertia, super::super::mass::BRAKE),
                };
                l.shown = 1.0 - (1.0 - l.shown) * keep;
                // Landed: it may round to whole a frame before its run ends.
                if p >= 1.0 || l.shown >= 1.0 {
                    l.shown = 1.0;
                    l.spring.snap(1.0);
                }
                continue;
            }
            if self.ms <= l.cue.delay || l.spring.settled() && l.shown == 1.0 {
                continue;
            }
            // Only the time since it started, in real seconds.
            let run = (self.ms - before.max(l.cue.delay)) / pace / 1000.0;
            l.spring.step(run);
            // Landed once all the swing it has left could no longer show (no
            // tails): a quarter of a DIP, under half a pixel up to 200%. Its
            // feel's bounces still play; only the creep is cut.
            if l.spring.reach() * keep * l.cue.travel() < LANDED {
                l.spring.snap(1.0);
            }
            l.shown = 1.0 + (l.spring.value - 1.0) * keep;
        }
    }

    /// Every cue has landed.
    pub(crate) fn done(&self) -> bool {
        self.live.iter().all(|l| (l.cue.eased.is_some() || self.ms > l.cue.delay) && l.spring.settled() && l.shown == l.spring.value)
    }

    /// Done, and everything stands as drawn (or, for a part that shows only
    /// while an act runs, unseen again): nothing it says is needed any more.
    pub(crate) fn rests(&self) -> bool {
        self.done() && self.live.iter().all(|l| l.cue.to == Look::default() || shows_only_in_acts(l.cue.part))
    }

    /// Each part's look now, laid into `looks` over what's there.
    pub(crate) fn looks(&self, looks: &mut HashMap<PartId, Look>) {
        for l in &self.live {
            let look = l.cue.look_at(l.shown);
            let at = looks.entry(l.cue.part).or_default();
            *at = at.then(look);
        }
    }
}

/// A moment past every cue's start.
fn cues_after(live: &[Live]) -> f32 {
    live.iter().map(|l| l.cue.delay).fold(0.0, f32::max) + 1.0
}

/// A face for words: which of the theme's families, how heavy, slanted or
/// not, its size in DIPs, and how far apart its letters are (a share of the
/// size, as CSS's `em` letter spacing).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Type {
    pub family: Family,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub tracking: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    /// The theme's interface face.
    Ui,
    /// Its face for large titles.
    Display,
    /// Its face for numbers and read-outs.
    Mono,
    /// Its kanji.
    Kanji,
}

impl Type {
    pub(crate) const fn ui(size: f32) -> Self {
        Self { family: Family::Ui, size, weight: 400, italic: false, tracking: 0.0 }
    }

    pub(crate) const fn mono(size: f32) -> Self {
        Self { family: Family::Mono, size, weight: 400, italic: false, tracking: 0.0 }
    }

    pub(crate) const fn display(size: f32) -> Self {
        Self { family: Family::Display, size, weight: 700, italic: false, tracking: 0.0 }
    }

    pub(crate) const fn kanji(size: f32) -> Self {
        Self { family: Family::Kanji, size, weight: 700, italic: false, tracking: 0.0 }
    }

    pub(crate) const fn weight(self, weight: u16) -> Self {
        Self { weight, ..self }
    }

    pub(crate) const fn italic(self) -> Self {
        Self { italic: true, ..self }
    }

    /// Letters this share of the size apart.
    pub(crate) const fn spaced(self, em: f32) -> Self {
        Self { tracking: em, ..self }
    }

    /// The format for this face in the theme `g` draws in.
    pub(crate) fn format(self, g: &Gfx) -> Option<IDWriteTextFormat> {
        let t = &g.theme;
        let (face, fallback) = match self.family {
            Family::Ui => (t.font_ui.as_str(), "Segoe UI Variable Text"),
            Family::Display => (t.font_display.as_str(), "Segoe UI Variable Display"),
            Family::Mono => (t.font_mono.as_str(), "Cascadia Mono"),
            Family::Kanji => (t.font_kanji.as_str(), "Yu Gothic UI"),
        };
        g.format(face, fallback, self.weight, self.italic, self.size, self.tracking * self.size)
    }
}

/// One run of words a style drew: what tests read to check that every run
/// fits its box and is big enough to read.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub words: String,
    pub size: f32,
    pub weight: u16,
    /// The scale its module is drawn at for its distance: it reads at size × scale.
    pub scale: f32,
    /// Its box as drawn on the sheet, after that scale.
    pub drawn: Rect,
    /// The module whose part it's in, if one holds it.
    pub module: Option<super::module::ModId>,
    /// Its box, in the part's picture as drawn (the sheet's DIPs).
    pub at: Rect,
    /// Its own size, as DirectWrite measures it.
    pub w: f32,
    pub h: f32,
    /// Its ink and how strongly it's laid on.
    pub rgb: u32,
    pub alpha: f32,
    /// Where its letters stand, as drawn on the sheet: its own width placed
    /// as it's aligned (no wider than its box), its own height centred.
    pub ink: Rect,
    /// Its letters' spacing (a share of its size): labels are spaced.
    pub tracking: f32,
    /// The part it's drawn in, if it's drawn in one.
    pub part: Option<super::parts::PartId>,
}

/// One line a style drew (a rule, a tick, a gridline), as drawn on the
/// sheet: its box, the line's width round it.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub drawn: Rect,
    pub module: Option<super::module::ModId>,
}

/// One indicator a style drew (a lamp, a lit bar, a dot): what tests read
/// to hold it to 3:1 against its face, as words are held to theirs.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    /// Its box as drawn on the sheet.
    pub drawn: Rect,
    pub rgb: u32,
    pub alpha: f32,
    pub module: Option<super::module::ModId>,
}

#[cfg(test)]
thread_local! {
    /// Marks drawn while a test listens.
    static MARKS: RefCell<Option<Vec<Mark>>> = const { RefCell::new(None) };
    /// Lines drawn while a test listens.
    static RULES: RefCell<Option<Vec<Rule>>> = const { RefCell::new(None) };
    /// Whether a material is being drawn: its lines are its texture, not rules.
    static TEXTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While it lives, the lines drawn are a material's texture (a grid in a
/// well), not rules: the tests leave them out.
#[cfg(test)]
pub(crate) struct Texture(bool);

#[cfg(test)]
impl Texture {
    pub(crate) fn begin() -> Self {
        Self(TEXTURE.with(|t| t.replace(true)))
    }
}

#[cfg(test)]
impl Drop for Texture {
    fn drop(&mut self) {
        TEXTURE.with(|t| t.set(self.0));
    }
}

/// A line drawn from `from` to `to`, `width` wide: kept while a test listens.
#[cfg(test)]
pub(crate) fn note_line(from: (f32, f32), to: (f32, f32), width: f32) {
    if TEXTURE.with(std::cell::Cell::get) {
        return;
    }
    RULES.with(|r| {
        if let Some(rules) = r.borrow_mut().as_mut() {
            let (k, dx, dy) = DRAWN_AT.with(std::cell::Cell::get);
            let half = width / 2.0;
            let (x0, x1) = (from.0.min(to.0) - half, from.0.max(to.0) + half);
            let (y0, y1) = (from.1.min(to.1) - half, from.1.max(to.1) + half);
            let drawn = Rect::new(x0 * k + dx, y0 * k + dy, (x1 - x0) * k, (y1 - y0) * k);
            rules.push(Rule { drawn, module: HELD.with(std::cell::Cell::get) });
        }
    });
}

/// The lines drawn since `listen`, and stops listening for them.
#[cfg(test)]
pub(crate) fn heard_rules() -> Vec<Rule> {
    RULES.with(|r| r.borrow_mut().take()).unwrap_or_default()
}

/// An indicator in `rgb` at `alpha` in `at` (DIPs), drawn by `draw`. Every
/// indicator a style draws goes through here, so the tests can measure it;
/// it's left out with the words while a test looks under them.
pub(crate) fn mark(g: &Gfx, at: Rect, rgb: u32, alpha: f32, draw: impl FnOnce(&Gfx)) {
    #[cfg(test)]
    let inked = INK.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let inked = true;
    if inked {
        draw(g);
    }
    #[cfg(test)]
    MARKS.with(|m| {
        if let Some(marks) = m.borrow_mut().as_mut() {
            let (k, dx, dy) = DRAWN_AT.with(std::cell::Cell::get);
            let drawn = Rect::new(at.x * k + dx, at.y * k + dy, at.w * k, at.h * k);
            marks.push(Mark { drawn, rgb, alpha, module: HELD.with(std::cell::Cell::get) });
        }
    });
    #[cfg(not(test))]
    let _ = (at, rgb, alpha);
}

/// The marks drawn since `listen`, and stops listening for them.
#[cfg(test)]
pub(crate) fn heard_marks() -> Vec<Mark> {
    MARKS.with(|m| m.borrow_mut().take()).unwrap_or_default()
}

#[cfg(test)]
thread_local! {
    /// Runs drawn while a test listens.
    static RUNS: RefCell<Option<Vec<Run>>> = const { RefCell::new(None) };
    /// How what's drawn now lands on the sheet: (scale, dx, dy), set by the
    /// parts while a module drawn smaller for its distance is drawn.
    pub(crate) static DRAWN_AT: std::cell::Cell<(f32, f32, f32)> = const { std::cell::Cell::new((1.0, 0.0, 0.0)) };
    /// Whether words are inked: a test turns it off to see what lies under them.
    pub(crate) static INK: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// The module whose part is being drawn, if one holds it.
    pub(crate) static HELD: std::cell::Cell<Option<super::module::ModId>> = const { std::cell::Cell::new(None) };
    /// The part being drawn now.
    pub(crate) static DRAWING: std::cell::Cell<Option<super::parts::PartId>> = const { std::cell::Cell::new(None) };
}

/// Listens for the runs drawn from now on.
#[cfg(test)]
pub(crate) fn listen() {
    RUNS.with(|r| *r.borrow_mut() = Some(Vec::new()));
    MARKS.with(|m| *m.borrow_mut() = Some(Vec::new()));
    RULES.with(|r| *r.borrow_mut() = Some(Vec::new()));
}

/// The runs drawn since `listen`, and stops listening.
#[cfg(test)]
pub(crate) fn heard() -> Vec<Run> {
    RUNS.with(|r| r.borrow_mut().take()).unwrap_or_default()
}

/// `words` in `face`, in `at` (DIPs), aligned as `align` says and centred
/// up and down. Every run a style draws goes through here, so the tests can
/// measure it.
pub(crate) fn words(g: &Gfx, words: &str, face: Type, at: Rect, rgb: u32, alpha: f32, align: DWRITE_TEXT_ALIGNMENT) {
    let Some(format) = face.format(g) else { return };
    #[cfg(test)]
    let inked = INK.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let inked = true;
    if inked {
        g.text(words, &format, rect(at.x, at.y, at.w, at.h), rgb, alpha, align);
    }
    #[cfg(test)]
    RUNS.with(|r| {
        if let Some(runs) = r.borrow_mut().as_mut() {
            let (w, h) = g.size_of(words, &format);
            let (k, dx, dy) = DRAWN_AT.with(std::cell::Cell::get);
            let drawn = Rect::new(at.x * k + dx, at.y * k + dy, at.w * k, at.h * k);
            let iw = w.min(at.w);
            let ix = match align {
                windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER => at.x + (at.w - iw) / 2.0,
                windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING => at.right() - iw,
                _ => at.x,
            };
            let iy = at.y + (at.h - h) / 2.0;
            let ink = Rect::new(ix * k + dx, iy * k + dy, iw * k, h * k);
            runs.push(Run { words: words.to_string(), size: face.size, weight: face.weight, scale: k, drawn, module: HELD.with(std::cell::Cell::get), at, w, h, rgb, alpha, ink, tracking: face.tracking, part: DRAWING.with(std::cell::Cell::get) });
        }
    });
}

/// The haze over module `m`'s face (far things paler), in its layout: drawn
/// over its background and under its words. None while it stands forward.
pub(crate) fn haze(g: &Gfx, m: &Module) {
    let (rgb, share) = tier::kit(&g.theme, m.tier, m.stance).haze;
    if share > 0.0 {
        if let Some(shape) = g.polygon(&m.layout_outline()) {
            g.fill(&shape, rgb, share);
        }
    }
}

/// The light caught along module `m`'s top edge: light falls from above.
pub(crate) fn top_edge(g: &Gfx, m: &Module) {
    let white = tier::kit(&g.theme, m.tier, m.stance).top_edge;
    let (Some(shape), true) = (g.polygon(&m.layout_outline()), white > 0.0) else { return };
    let at = m.layout();
    let h = at.h * 0.4;
    g.push_shape(&shape);
    g.fill_linear(rect(at.x, at.y, at.w, h), (at.x, at.y), (at.x, at.y + h), &[(0.0, 0xFFFFFF, white), (1.0, 0xFFFFFF, 0.0)]);
    g.pop_shape();
}

/// The hairline rim inside module `m`'s cut shape: brightest on the main
/// screen, accent with the focus, signal for a call.
pub(crate) fn rim(g: &Gfx, m: &Module) {
    let (w, rgb) = tier::kit(&g.theme, m.tier, m.stance).rim;
    let Some(shape) = g.polygon(&m.layout_outline()) else { return };
    // Stroked on the line, kept inside: twice as wide, half of it cut away.
    g.push_shape(&shape);
    g.stroke(&shape, rgb, 1.0, 2.0 * w / m.scale());
    g.pop_shape();
}

/// The four corner registration ticks on module `m`'s face.
pub(crate) fn ticks(g: &Gfx, m: &Module) {
    let rgb = tier::kit(&g.theme, m.tier, m.stance).tick;
    let at = m.layout();
    let (n, i) = (9.0, 5.0);
    for (x, y, dx, dy) in [(at.x + i, at.y + i, 1.0, 1.0), (at.right() - i, at.y + i, -1.0, 1.0), (at.x + i, at.bottom() - i, 1.0, -1.0), (at.right() - i, at.bottom() - i, -1.0, -1.0)] {
        g.line((x, y), (x + n * dx, y), rgb, 1.0, 1.0);
        g.line((x, y), (x, y + n * dy), rgb, 1.0, 1.0);
    }
}

/// A module's number chip in its header, `at` in its layout: dim at rest,
/// accent with the focus, signal for a call.
pub(crate) fn chip(g: &Gfx, m: &Module, at: Rect, number: &str) {
    let (fill, ink, share) = tier::kit(&g.theme, m.tier, m.stance).chip;
    g.fill_round(rect(at.x, at.y, at.w, at.h), 2.0, fill, share);
    words(g, number, Type::mono(13.0).weight(700), at, ink, 1.0, windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER);
}

/// How wide `words` are in `face`, in DIPs.
pub(crate) fn width(g: &Gfx, words: &str, face: Type) -> f32 {
    face.format(g).map_or(0.0, |f| g.size_of(words, &f).0)
}

/// `words` cut with an ellipsis to fit `w` in `face`.
pub(crate) fn fit(g: &Gfx, words: &str, face: Type, w: f32) -> String {
    let Some(format) = face.format(g) else {
        return String::new();
    };
    if g.size_of(words, &format).0 <= w {
        return words.to_string();
    }
    let mut cut: Vec<char> = words.chars().collect();
    while !cut.is_empty() {
        cut.pop();
        let tried: String = cut.iter().collect::<String>().trim_end().to_string() + "…";
        if g.size_of(&tried, &format).0 <= w {
            return tried;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests;

/// The corners of `r` as they stand.
pub(crate) fn corners(r: Rect) -> [(f32, f32); 4] {
    [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())]
}
