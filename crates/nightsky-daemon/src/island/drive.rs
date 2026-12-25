//! The dock's Start button (round L): the machine's drive gear, set in a
//! round socket in the bar, with a hinged pawl on its teeth and a lamp in its
//! hub in the theme's accent.
//!
//! Its moves are the mass classes ([`mass`]):
//! - Start's power-on: a whole turn on the cut's own Heavy open (the same
//!   [`boot::reveal`], from Start's first composed frame), so it stops on the
//!   lock-on frame, the impact's. There it runs an eighth of a tooth on, a
//!   pawl catching, and is back by 240 ms. Its lamp snaps on at the lock-on
//!   and flashes, the flash decaying as light does.
//! - Start's power-off: half a turn back on the cut's own Heavy close, its
//!   lamp out at once.
//! - A tooth under the pointer, a tooth for each of Start's clicks, and one
//!   every 12 s at rest until the PC has been untouched for 5 minutes: each
//!   a Detent, with its tick of light.
//! - A press doesn't turn it: the dock sinks the button (a Press).
//!
//! It moves every frame while it moves (nothing on twos) and asks for no frame
//! at rest. In Calm it stands still (Start's clicks still step it), its lamp
//! lit while Start is open.

use std::f32::consts::PI;
use std::time::{Duration, Instant};

use nightsky_theme::{luminance, mix};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::gfx::{Gfx, rect};
use super::kit::BLACK;
use super::mass::{self, Class, Move};
use super::motion;
use super::start::boot;
use super::start::mech::Metal;

/// The gear's teeth: Start's shaft turns it one of them a click. Ten bold
/// ones read as a gear at a glance at the dock's size; fourteen blurred.
pub(super) const TEETH: u16 = 10;
/// A frame while it moves, and how far back a fast spin's blur reaches (real ms).
const FRAME_MS: f32 = 16.0;
const SMEAR_MS: f32 = 83.0;
/// The lock-on's catch: an eighth of a tooth on and back, over 40 ms (real),
/// so it stands from 240 ms.
pub(super) const CATCH: f32 = 1.0 / 8.0;
pub(super) const CATCH_MS: f32 = 40.0;
/// The lamp: at rest, under the pointer, with Start open (strong); and the
/// lock-on's flash on top, at its peak.
const LAMP_REST: f32 = 0.0;
const LAMP_HOT: f32 = 0.5;
pub(super) const LAMP_OPEN: f32 = 1.35;
const FLASH: f32 = 0.6;
/// A tooth at rest this often, and none once the PC has been untouched this long.
pub(super) const IDLE_EVERY: Duration = Duration::from_secs(12);
pub(super) const IDLE_UNTIL_MS: u32 = 5 * 60 * 1000;

/// What a frame of the gear shows: teeth turned, the lamp, and how far it
/// went since the drawing before (a fast spin smears).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    pub turned: f32,
    pub lamp: f32,
    pub smear: f32,
}

/// A move on its way: from where, to where (teeth), since when, on which
/// move, and whether it catches as it lands (the lock-on).
#[derive(Clone, Copy, Debug)]
struct Turn {
    from: f32,
    to: f32,
    at: Instant,
    mv: Move,
    catch: bool,
}

impl Turn {
    /// Where it is `e` real ms in: on its move, then its catch; exactly on
    /// its tooth once it stands.
    fn value(&self, e: f32) -> f32 {
        if e < self.mv.ms {
            return self.from + (self.to - self.from) * self.mv.at(e.max(0.0));
        }
        let q = (e - self.mv.ms) / CATCH_MS;
        if self.catch && q < 1.0 { self.to + CATCH * (self.to - self.from).signum() * 27.0 / 4.0 * q * (1.0 - q) * (1.0 - q) } else { self.to }
    }

    /// When it stands, real ms in.
    fn ms(&self) -> f32 {
        self.mv.ms + if self.catch { CATCH_MS } else { 0.0 }
    }
}

/// The drive gear's state.
#[derive(Debug)]
pub(super) struct Drive {
    /// Where the last move lands, in teeth.
    at: f32,
    turn: Option<Turn>,
    /// When the open's lamp snaps on: the lock-on, maybe still to come.
    lit_at: Option<Instant>,
    /// A flash of light: from when (maybe still to come), and its peak.
    flash: Option<(Instant, f32)>,
    /// Start's shaft, as last heard: `None` until the first after an open.
    shaft: Option<i32>,
    /// The pointer or the dial is on it; Project Night Sky's Start is open.
    hot: bool,
    open: bool,
    /// When it last moved, or was told something: the idle tooth waits from here.
    stirred: Instant,
    /// The last frame drawn.
    drawn: Drawn,
    /// Every frame shows this, for a test that draws one twice.
    #[cfg(test)]
    held: Option<Drawn>,
}

/// `ms` real ms after `now`, exactly: in f64, so 200 ms is 200 ms and not
/// 200 ms and a few ns (f32 seconds), which would light a lamp a frame late.
pub(super) fn after(now: Instant, ms: f32) -> Instant {
    now + Duration::from_secs_f64(f64::from(ms) / 1000.0) // real time: a mass move, the feel in its time
}

/// Real ms from `at` to `now`: less than 0 while `at` is still to come.
fn since(at: Instant, now: Instant) -> f32 {
    let ms = |d: Duration| (d.as_secs_f64() * 1000.0) as f32; // real time: a mass move, the feel in its time
    if now >= at { ms(now.duration_since(at)) } else { -ms(at.duration_since(now)) }
}

/// Real ms from `now` until the next drawing of something running from
/// `at` until `until` ms: the next frame, its start, or its end. None once
/// it's over.
fn next_frame(at: Instant, now: Instant, until: f32) -> Option<u32> {
    let e = since(at, now);
    if e >= until {
        return None;
    }
    let wait = if e < 0.0 { -e } else { until - e };
    Some((wait.min(FRAME_MS).ceil() as u32).max(1))
}

impl Drive {
    pub(super) fn new() -> Self {
        Self { at: 0.0, turn: None, lit_at: None, flash: None, shaft: Some(0), hot: false, open: false, stirred: Instant::now(), drawn: Drawn::default(), #[cfg(test)] held: None }
    }

    /// Turns it `by` teeth on `mv`, from wherever it is at `now`, catching
    /// as it lands or not.
    fn go(&mut self, by: f32, mv: Move, catch: bool, now: Instant) {
        if self.turn.is_none() {
            // A whole turn looks the same: keep the numbers small.
            let whole = (self.at / f32::from(TEETH)).trunc() * f32::from(TEETH);
            self.at -= whole;
            self.drawn.turned -= whole;
        }
        let from = self.turned_at(now);
        self.at += by;
        self.turn = Some(Turn { from, to: self.at, at: now, mv, catch });
        self.stirred = now;
    }

    /// `by` teeth as a Detent, its tick of light as it lands.
    fn tooth(&mut self, by: f32, now: Instant) {
        let mv = Move::new(Class::Detent);
        self.go(by, mv, false, now);
        self.flash = Some((after(now, mv.ms), mass::TICK));
    }

    /// Teeth turned at `now`, as drawn.
    fn turned_at(&self, now: Instant) -> f32 {
        match self.turn {
            Some(t) => t.value(since(t.at, now)),
            None => self.at,
        }
    }

    /// The lamp at `now`, without the flash: it snaps from one to the next.
    fn lamp_at(&self, now: Instant) -> f32 {
        if self.open && self.lit_at.is_none_or(|at| now >= at) {
            LAMP_OPEN
        } else if self.hot && !motion::calm() {
            LAMP_HOT
        } else {
            LAMP_REST
        }
    }

    /// What a frame drawn at `now` shows.
    pub(super) fn frame(&self, now: Instant) -> Drawn {
        #[cfg(test)]
        if let Some(d) = self.held {
            return d;
        }
        let turned = self.turned_at(now);
        // A fast spin's blur: how far it went over the last SMEAR_MS.
        let smear = match self.turn {
            Some(t) => {
                let e = since(t.at, now);
                if e < t.ms() && e >= SMEAR_MS { turned - t.value(e - SMEAR_MS) } else { 0.0 }
            }
            None => 0.0,
        };
        let flash = self.flash.map_or(0.0, |(at, peak)| peak * mass::light(since(at, now)));
        Drawn { turned, lamp: self.lamp_at(now) + flash, smear }
    }

    /// The frame at `now` differs from the last one drawn.
    pub(super) fn wants_frame(&self, now: Instant) -> bool {
        let d = self.frame(now);
        (d.turned - self.drawn.turned).abs() > 1e-4 || (d.lamp - self.drawn.lamp).abs() > 1e-3 || (d.smear - self.drawn.smear).abs() > 1e-4
    }

    /// A frame showing `d` was drawn: what's done is put away.
    pub(super) fn drew(&mut self, d: Drawn, now: Instant) {
        self.drawn = d;
        if self.turn.is_some_and(|t| since(t.at, now) >= t.ms()) {
            self.turn = None;
        }
        if self.lit_at.is_some_and(|at| now >= at) {
            self.lit_at = None;
        }
        if self.flash.is_some_and(|(at, _)| since(at, now) >= mass::LIGHT_CUT_MS) {
            self.flash = None;
        }
    }

    /// Real ms until the drawing next changes, while something's on its way.
    pub(super) fn next_ms(&self, now: Instant) -> Option<u32> {
        let mut wake: Option<u32> = None;
        let mut take = |w: Option<u32>| {
            if let Some(w) = w {
                wake = Some(wake.map_or(w, |x: u32| x.min(w)));
            }
        };
        if let Some(t) = self.turn {
            take(next_frame(t.at, now, t.ms()));
        }
        if let Some(at) = self.lit_at {
            take(next_frame(at, now, 0.0));
        }
        if let Some((at, _)) = self.flash {
            take(next_frame(at, now, mass::LIGHT_CUT_MS));
        }
        wake
    }

    /// The pointer or the dial came onto it (`true`) or left: a tooth on
    /// arriving, and the lamp comes up at once.
    pub(super) fn set_hot(&mut self, hot: bool, now: Instant) {
        if hot == self.hot {
            return;
        }
        self.hot = hot;
        if hot && !motion::calm() {
            self.tooth(1.0, now);
        }
    }

    /// Project Night Sky's Start began its power-on at `now` (its first composed
    /// frame) over this bar (`true`), or began its power-off: the gear drives
    /// the machine up a whole turn on the cut's own move, or half a turn back.
    pub(super) fn set_open(&mut self, open: bool, now: Instant) {
        if open == self.open {
            return;
        }
        self.open = open;
        self.stirred = now;
        self.lit_at = None;
        self.flash = None;
        if open {
            // Start's shaft starts again with each open: the next one heard is where it stands.
            self.shaft = None;
        }
        if motion::calm() {
            return;
        }
        if open {
            let mv = boot::reveal();
            self.go(f32::from(TEETH), mv, true, now);
            let lock = after(now, mv.ms);
            self.lit_at = Some(lock);
            self.flash = Some((lock, FLASH * mass::weight().flash));
        } else {
            self.go(-f32::from(TEETH) / 2.0, boot::shut(), false, now);
        }
    }

    /// Start opened: its shaft starts again, so the next one heard is where
    /// it stands (before its power-on turns the gear).
    pub(super) fn unshaft(&mut self) {
        self.shaft = None;
    }

    /// Start's shaft stands at `shaft` teeth: a tooth a click. In Calm it jumps.
    pub(super) fn set_shaft(&mut self, shaft: i32, now: Instant) {
        let Some(was) = self.shaft else {
            self.shaft = Some(shaft);
            return;
        };
        if was == shaft {
            return;
        }
        self.shaft = Some(shaft);
        let by = (shaft - was) as f32;
        if motion::calm() {
            self.at += by;
            self.turn = None;
            self.stirred = now;
        } else {
            self.tooth(by, now);
        }
    }

    /// When the idle tooth is due, if one can be: at rest, in Lively.
    fn idle_ready(&self) -> bool {
        !motion::calm() && !self.open && !self.hot && self.turn.is_none()
    }

    /// Real ms until the idle tooth is next due, while one can be.
    pub(super) fn idle_wake_ms(&self, now: Instant) -> Option<u32> {
        self.idle_ready().then(|| IDLE_EVERY.saturating_sub(now.saturating_duration_since(self.stirred)).as_millis() as u32)
    }

    /// The idle tooth, if it's due at `now` and the PC has been touched
    /// within 5 minutes (`untouched` ms, asked only when it's due). True
    /// when it turned.
    pub(super) fn idle(&mut self, now: Instant, untouched: impl FnOnce() -> u32) -> bool {
        if !self.idle_ready() || now.saturating_duration_since(self.stirred) < IDLE_EVERY {
            return false;
        }
        if untouched() >= IDLE_UNTIL_MS {
            // Untouched: none, and asked again a tick later.
            self.stirred = now;
            return false;
        }
        self.tooth(1.0, now);
        true
    }

    #[cfg(test)]
    pub(super) fn hold(&mut self, d: Option<Drawn>) {
        self.held = d;
    }

    /// Where it lands, in teeth.
    #[cfg(test)]
    pub(super) fn landing(&self) -> f32 {
        self.at
    }
}

// ------------------------------------------------------------------ drawing

/// The icon size the measures below are for (DIPs): the dock's ICON.
const ICON: f32 = 28.0;
/// The socket: the bezel's outside and inside, and the gear's module.
const SOCKET_OUT: f32 = 18.6;
const SOCKET_IN: f32 = 17.0;
/// The gear: its tips and roots, and a tooth's half-width at each (a share of
/// the angle from one tooth to the next). Short, stocky teeth on a big body:
/// the train's long involute teeth read as a sunburst this small. It fills its
/// socket, with a thinner bezel, so it reads at 1:1.
const TIP: f32 = 15.4;
const ROOT: f32 = 11.6;
const TOOTH: (f32, f32) = (0.17, 0.31);
/// The gear at rest: a gap under the pawl's tip, which stands at -92°.
const HOOK_AT: f32 = -92.0;
/// The hub and its lamp.
const HUB: f32 = 3.9;
/// Where the light comes from: upper left (degrees, clockwise from +x).
const LIGHT: f32 = 225.0;

fn polar(c: (f32, f32), r: f32, deg: f32) -> (f32, f32) {
    let a = deg.to_radians();
    (c.0 + r * a.cos(), c.1 + r * a.sin())
}

fn ring(c: (f32, f32), r: f32, n: usize) -> Vec<(f32, f32)> {
    (0..n).map(|i| polar(c, r, i as f32 * 360.0 / n as f32)).collect()
}

fn square(c: (f32, f32), r: f32) -> D2D_RECT_F {
    rect(c.0 - r, c.1 - r, 2.0 * r, 2.0 * r)
}

/// The Start button's gear, at `k` times the size its measures are for.
struct Gear {
    centre: (f32, f32),
    k: f32,
    /// Degrees it turns a tooth, and its turn at rest: a gap under the
    /// pawl's tip when it rests on a whole tooth.
    rate: f32,
    phase: f32,
}

impl Gear {
    fn step(&self) -> f32 {
        360.0 / f32::from(TEETH)
    }

    fn tip(&self) -> f32 {
        TIP * self.k
    }

    fn root(&self) -> f32 {
        ROOT * self.k
    }

    fn angle(&self, turned: f32) -> f32 {
        self.phase + self.rate * turned
    }
}

fn gear(c: (f32, f32), k: f32) -> Gear {
    let step = 360.0 / f32::from(TEETH);
    Gear { centre: c, k, rate: step, phase: (HOOK_AT - step / 2.0).rem_euclid(step) }
}

/// The gear's outline turned to `angle`, as points: each tooth's four corners
/// exactly where they are (crisp at 1:1), its tip and the root between teeth as
/// short arcs.
fn outline(gear: &Gear, angle: f32) -> Vec<(f32, f32)> {
    let s = gear.step();
    let (ht, hr) = TOOTH;
    let arc = |r: f32, from: f32, to: f32, n: usize| (0..=n).map(move |k| (r, from + (to - from) * k as f32 / n as f32));
    (0..TEETH)
        .flat_map(|i| {
            let a = angle + f32::from(i) * s;
            std::iter::once((gear.root(), a - hr * s))
                .chain(arc(gear.tip(), a - ht * s, a + ht * s, 4))
                .chain(arc(gear.root(), a + hr * s, a + (1.0 - hr) * s, 4))
        })
        .map(|(r, deg)| polar(gear.centre, r, deg))
        .collect()
}

/// The lightening holes' centres and radius, turned to `angle`: five, small.
fn holes(gear: &Gear, angle: f32, k: f32) -> ([(f32, f32); 5], f32) {
    let r = (HUB * k + gear.root()) / 2.0 + 0.3 * k;
    let at = |i: usize| polar(gear.centre, r, angle + 18.0 + i as f32 * 72.0);
    ([at(0), at(1), at(2), at(3), at(4)], 1.45 * k)
}

/// All that [`draw`] draws at (`x`, `y`), `size` its icon size, falls in this:
/// the socket and its shadow, and the pawl's bolt on its edge.
pub(super) fn reach(x: f32, y: f32, size: f32) -> D2D_RECT_F {
    square((x, y), 25.0 * size / ICON)
}

/// Draws the Start button at (`x`, `y`), `size` its icon size, showing `d`.
pub(super) fn draw(g: &Gfx, x: f32, y: f32, size: f32, d: Drawn) {
    let t = &g.theme;
    let m = Metal::of(t);
    let dark = Metal::dark(t);
    let k = size / ICON;
    let c = (x, y);
    let px = 1.0 / g.scale.max(1.0);
    socket(g, &m, dark, c, k, px);
    let gear = gear(c, k);
    let angle = gear.angle(d.turned);

    // In the socket: the gear's shadow, and a fast spin's blur.
    if let Some(recess) = g.polygon(&ring(c, SOCKET_IN * k, 48)) {
        g.push_shape(&recess);
        let shadow: Vec<(f32, f32)> = outline(&gear, angle).iter().map(|p| (p.0 + 0.9 * k, p.1 + 1.4 * k)).collect();
        if let Some(s) = g.polygon(&shadow) {
            g.fill(&s, BLACK, if dark { 0.55 } else { 0.35 });
        }
        if d.smear.abs() >= 0.5 {
            if let Some(ghost) = g.polygon(&outline(&gear, angle - gear.rate * d.smear * 0.5)) {
                g.fill(&ghost, m.mid, 0.22);
            }
        }
        g.pop_shape();
    }
    // A fast spin's speed lines, trailing in the ring round the teeth.
    if d.smear.abs() >= 0.5 {
        let sweep = (gear.rate * d.smear).clamp(-150.0, 150.0);
        let r = (gear.tip() + SOCKET_IN * k) / 2.0;
        for i in 0..3 {
            let lead = angle + 60.0 + i as f32 * 120.0;
            arc(g, c, r, lead - sweep / 2.0, sweep.abs(), mix(m.hi, 0xFFFFFF, 0.3), 0.55, 1.2 * px.max(0.8 * k));
        }
    }

    // The body: lit upper left, shaded lower right, its holes cut through.
    let (hole_at, hole_r) = holes(&gear, angle, k);
    let mut shape = vec![outline(&gear, angle)];
    shape.extend(hole_at.iter().map(|h| ring(*h, hole_r, 18)));
    let Some(body) = g.polygons(&shape) else { return };
    let tip = gear.tip();
    let ul = polar(c, tip, LIGHT);
    let lr = polar(c, tip, LIGHT - 180.0);
    g.push_shape(&body);
    // Bright steel: lit nearly white at the upper left.
    g.fill_linear(square(c, tip + 1.0), ul, lr, &[(0.0, mix(m.hi, 0xFFFFFF, 0.3), 1.0), (0.45, mix(m.mid, m.hi, 0.35), 1.0), (1.0, m.lo, 1.0)]);
    // The web inside the teeth, a step down: a groove and its lit lip.
    let web = gear.root() - 0.8 * k;
    g.stroke_round(square((c.0 + 0.35 * k, c.1 + 0.35 * k), web), web, m.hi, if dark { 0.35 } else { 0.5 }, px);
    g.stroke_round(square(c, web), web, m.lo, 0.8, 0.9 * k);
    g.pop_shape();
    // The holes have depth: a dark inner rim, lit on the far (lower right) wall.
    for h in hole_at {
        g.stroke_round(square(h, hole_r - 0.35 * k), hole_r - 0.35 * k, m.edge, 0.85, 0.8 * k);
        arc(g, h, hole_r - 0.5 * k, LIGHT - 180.0, 70.0, m.hi, 0.55, px);
    }
    // A bright line on the tips that face the light, and the crisp edge.
    let s = gear.step();
    let tip_lit = if dark { mix(m.hi, 0xFFFFFF, 0.35) } else { mix(m.hi, 0xFFFFFF, 0.5) };
    for i in 0..TEETH {
        let a = angle + f32::from(i) * s;
        let face = ((a - LIGHT).to_radians()).cos();
        if face > 0.1 {
            let r = tip - 0.55 * px.max(0.4);
            g.line(polar(c, r, a - 0.13 * s), polar(c, r, a + 0.13 * s), tip_lit, face.min(1.0), px);
        }
    }
    // The edge one device pixel wide: crisp at 1:1.
    g.stroke(&body, m.edge, 1.0, px.max(0.8 * k * px));
    hub(g, &m, c, k, d.lamp, px);
    pawl(g, &m, dark, c, k, Pawl::lift(d.turned), px);
}

/// The button pressed (a Press): its socket and all in it `by` darker (0 to
/// [`mass::PRESS_DARKEN`]), over what [`draw`] drew at (`x`, `y`), `size` its
/// icon size.
pub(super) fn darken(g: &Gfx, x: f32, y: f32, size: f32, by: f32) {
    if by > 0.0 {
        g.circle(x, y, SOCKET_OUT * size / ICON, BLACK, by);
    }
}

/// An arc of `sweep` degrees round `deg`, as short lines.
#[allow(clippy::too_many_arguments)]
fn arc(g: &Gfx, c: (f32, f32), r: f32, deg: f32, sweep: f32, rgb: u32, alpha: f32, width: f32) {
    let n = 6;
    for i in 0..n {
        let a0 = deg - sweep / 2.0 + sweep * i as f32 / n as f32;
        let a1 = deg - sweep / 2.0 + sweep * (i + 1) as f32 / n as f32;
        g.line(polar(c, r, a0), polar(c, r, a1), rgb, alpha, width);
    }
}

/// The round socket the gear sits in: a dark bezel, lit at its upper left
/// rim and shaded at its lower right, round a recess.
fn socket(g: &Gfx, m: &Metal, dark: bool, c: (f32, f32), k: f32, px: f32) {
    let (out, inner) = (SOCKET_OUT * k, SOCKET_IN * k);
    // It sits in the bar: a soft shadow under its lower right.
    g.circle(c.0 + 0.6 * k, c.1 + 1.0 * k, out + 0.6 * k, BLACK, if dark { 0.35 } else { 0.18 });
    let bezel = if dark { (mix(m.lo, m.hi, 0.35), m.lo, m.edge) } else { (m.hi, m.mid, m.lo) };
    if let Some(rim) = g.polygons(&[ring(c, out, 64), ring(c, inner, 56)]) {
        g.push_shape(&rim);
        g.fill_linear(square(c, out), polar(c, out, LIGHT), polar(c, out, LIGHT - 180.0), &[(0.0, bezel.0, 1.0), (0.5, bezel.1, 1.0), (1.0, bezel.2, 1.0)]);
        g.pop_shape();
    }
    // The recess: deep, darkest under the lip at its upper left.
    let floor = if dark { mix(m.edge, m.deep, 0.45) } else { mix(m.lo, m.deep, 0.55) };
    g.circle(c.0, c.1, inner, floor, 1.0);
    if let Some(recess) = g.polygon(&ring(c, inner, 48)) {
        g.push_shape(&recess);
        g.stroke_round(square((c.0 - 0.8 * k, c.1 - 0.8 * k), inner), inner, BLACK, 0.5, 2.0 * k);
        g.pop_shape();
    }
    // The rim's edges: crisp, the outer lit at the upper left.
    g.stroke_round(square(c, out - 0.5 * px), out - 0.5 * px, m.edge, 0.9, px);
    arc(g, c, out - 1.2 * px, LIGHT, 110.0, mix(m.hi, 0xFFFFFF, 0.3), if dark { 0.6 } else { 0.8 }, px);
    g.stroke_round(square(c, inner), inner, m.edge, 0.9, px);
}

/// The hub, and its lamp in the theme's accent: dim at rest, bright while
/// Start is open, brighter for a press's flash.
fn hub(g: &Gfx, m: &Metal, c: (f32, f32), k: f32, lamp: f32, px: f32) {
    let r = HUB * k;
    g.circle(c.0, c.1, r, m.deep, 1.0);
    g.stroke_round(square(c, r), r, m.edge, 1.0, px.max(0.7 * k));
    arc(g, c, r - 0.6 * k, LIGHT, 100.0, m.hi, 0.6, px);
    // A lamp that lights: the accent, or the signal where the accent is ink.
    let glow = if luminance(m.accent) >= 0.18 || luminance(m.signal) < luminance(m.accent) { m.accent } else { m.signal };
    let l = lamp.max(0.0);
    if l > 0.01 {
        for (grow, a) in [(1.55f32, 0.3f32), (2.3, 0.16), (3.2, 0.07)] {
            g.circle(c.0, c.1, r * grow * (0.8 + 0.2 * l.min(1.5)), glow, a * l.min(1.5));
        }
    }
    g.circle(c.0, c.1, 1.8 * k, mix(glow, m.edge, 0.55 * (1.0 - l.min(1.0))), 1.0);
    g.circle(c.0, c.1, 1.8 * k, glow, (0.35 + 0.65 * l).min(1.0));
    if l > 0.05 {
        g.circle(c.0 - 0.3 * k, c.1 - 0.3 * k, 0.75 * k, mix(glow, 0xFFFFFF, 0.65), l.min(1.0));
    }
}

/// The ratchet pawl's lift, in degrees, `u` teeth on: up and back down over each tooth.
struct Pawl;

impl Pawl {
    fn lift(u: f32) -> f32 {
        15.0 * (PI * u.rem_euclid(1.0)).sin().abs()
    }
}

/// The pawl: hinged on a bolt in the bezel at the upper right, a short tapered
/// arm over the top teeth (short, so it reads as a pawl, not a pipe) and a tip
/// that sits in a gap, lifted `lift`°.
fn pawl(g: &Gfx, m: &Metal, dark: bool, c: (f32, f32), k: f32, lift: f32, px: f32) {
    let pivot = polar(c, 17.8 * k, -58.0);
    // At rest the tip's hook stands in the gap at HOOK_AT, just inside the tips.
    let hook = polar(c, (TIP + ROOT) / 2.0 * k, HOOK_AT);
    let reach = (hook.0 - pivot.0, hook.1 - pivot.1);
    let rest = reach.1.atan2(reach.0).to_degrees();
    // Raised: it turns about its bolt, its tip up off the teeth.
    let toward = rest + lift;
    let len = (reach.0 * reach.0 + reach.1 * reach.1).sqrt();
    let along = |s: f32, out: f32| {
        let p = polar(pivot, s, toward);
        // `out`: across the arm, away from the gear's centre (+) or toward it (-).
        polar(p, out, toward + 90.0)
    };
    // Which side of the arm the gear is on.
    let probe = along(len * 0.5, 1.0);
    let mid = polar(pivot, len * 0.5, toward);
    let toward_centre = (c.0 - mid.0) * (probe.0 - mid.0) + (c.1 - mid.1) * (probe.1 - mid.1) > 0.0;
    let side = if toward_centre { -1.0 } else { 1.0 };
    let pt = |s: f32, out: f32| along(s, out * side);
    // The arm along the line to the hook: wide at the bolt, tapering, its
    // tip a tooth that drops into the gap.
    let pts = [
        pt(0.0, 2.7 * k),
        pt(len - 3.4 * k, 1.3 * k),
        pt(len + 0.2 * k, 0.8 * k),
        pt(len + 0.7 * k, -0.6 * k),
        pt(len - 0.5 * k, -2.2 * k),
        pt(len - 2.6 * k, -k),
        pt(0.0, -2.7 * k),
    ];
    let shadow: Vec<(f32, f32)> = pts.iter().map(|p| (p.0 + 0.8 * k, p.1 + 1.2 * k)).collect();
    if let Some(s) = g.polygon(&shadow) {
        g.fill(&s, BLACK, if dark { 0.5 } else { 0.3 });
    }
    if let Some(arm) = g.polygon(&pts) {
        let a = pt(0.0, 2.3 * k);
        let b = pt(0.0, -2.3 * k);
        let (lit, shade) = if toward_centre { (b, a) } else { (a, b) };
        g.push_shape(&arm);
        g.fill_linear(square(mid, len), lit, shade, &[(0.0, m.hi, 1.0), (0.5, m.mid, 1.0), (1.0, m.lo, 1.0)]);
        g.pop_shape();
        g.stroke(&arm, m.edge, 1.0, px.max(0.8 * k));
        // The top edge catches the light.
        g.line(pt(1.5 * k, 1.6 * k), pt(len - 3.0 * k, 1.1 * k), mix(m.hi, 0xFFFFFF, 0.3), 0.7, px);
    }
    // The bolt it hinges on: a boss, a lit cap and a slot.
    let r = 2.7 * k;
    g.circle(pivot.0, pivot.1, r, m.lo, 1.0);
    if let Some(cap) = g.polygon(&ring(pivot, r, 24)) {
        g.push_shape(&cap);
        g.fill_linear(square(pivot, r), polar(pivot, r, LIGHT), polar(pivot, r, LIGHT - 180.0), &[(0.0, m.hi, 1.0), (1.0, m.lo, 1.0)]);
        g.pop_shape();
        g.stroke(&cap, m.edge, 1.0, px.max(0.8 * k));
    }
    g.line(polar(pivot, 1.6 * k, 135.0 + lift), polar(pivot, 1.6 * k, -45.0 + lift), m.edge, 0.9, 0.9 * k);
}
