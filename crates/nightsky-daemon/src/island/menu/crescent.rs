//! The crescent on show: how it opens, what moves on it, the list beside it,
//! and what's under the pointer. The lines and the highlight are the menu's
//! own ([`super::model`]): the first card's are the options, and the last
//! one's, where more are open, are the list.
//!
//! It moves as the wheel does, in the mass table's classes: solid plates are
//! pulled in on their rods and slam home one after another, the unit takes the
//! last one's blow, an iris opens over the middle, and the lock jumps from
//! plate to plate with its lamp lit once it lands. What it's made of is in
//! [`super::machine`] and [`super::forms`].
//!
//! What lies behind the options is drawn once and kept as a picture, and so
//! is each option, at rest and chosen; a frame only lays the pictures down.

use nightsky_theme::MenuForm;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use super::super::gfx::{Bitmaps, Geometry, Gfx, place, rect, then};
use super::super::kit::twos;
use super::super::mass::{self, Class, Move};
use super::super::motion;
use super::super::spring::Spring;
use super::super::start::place::Rect;
use super::super::start::style::{Type, fit};
use super::forms::{self, FACE, HINT, Middle};
use super::machine::{self, Lock};
use super::model::{Line, Mark, Model};
use super::worn::{self, Film};
use super::ring::{self, Bow, GAP, LIP, NARROW, REACH, ROOM, SEE, Shape, WIDE};

/// Its window: this far from the centre on the side it opens to, for the
/// widest list, and on the side towards the file.
/// (Whole pixels at every scale Windows offers, so its pictures stay sharp.)
pub(super) const AHEAD: f32 = REACH + GAP + WIDE + LIP + 18.0;
pub(super) const ASTERN: f32 = 200.0;
/// An option's own picture: half its side.
const HALF: f32 = 128.0;

/// Opening: the plates come in from this far out, one after another. (Times
/// are the feel's, in ms.)
const SLIDE: f32 = 44.0;
const EACH: f32 = 4.0;
const HOME: f32 = 100.0;
const IRIS: f32 = 120.0;
/// It's this far on its way in its first frame, and so is a drawer (real ms):
/// a move that starts from rest shows nothing of itself for a frame.
const AHEAD_MS: f32 = 16.0;
/// The belt and what lies behind the plates are laid from one end to the other.
const LAID: f32 = 120.0;
/// The bearing spins up to rest, this many degrees.
const SPIN: f32 = 60.0;
/// The blow as the last plate lands, or a drawer slams: this far (DIPs), out
/// and back.
const JOLT: f32 = 3.0;
const JOLT_MS: f32 = 40.0;
/// The lock closes in this far into the opening.
const LOCK_AT: f32 = 30.0;
/// A name comes up under a scan line, and however a theme writes it it's all
/// there by `NAMED`.
const SCAN: f32 = 60.0;
const NAMED: f32 = 140.0;
/// A list's drawer shoots out and slams, and falls shut; its lines come up
/// behind its front, or one after another in one that's out already.
const DOOR: f32 = 105.0;
const SHUT: f32 = 75.0;
const LINE_MS: f32 = 50.0;
const LINE_AFTER: f32 = 4.0;
/// Closing: the plates pull away, the last first, and the core goes over the
/// shut iris.
const AWAY: f32 = 80.0;
const AWAY_EACH: f32 = 2.5;
const DARK: f32 = 75.0;
const DARK_MS: f32 = 40.0;
/// The chosen plate rams out this much further, holds, and launches.
const RAM: f32 = 16.0;
const RAM_MS: f32 = 70.0;
const LAUNCH: f32 = 70.0;
const FIRED: f32 = 55.0;
/// The chosen line flashes this long before its drawer goes.
const FLASH: f32 = 40.0;
/// How far the pointer moves before it points at anything.
const STILL: f32 = 6.0;

/// The list beside it, in its drawer.
struct List {
    bow: Bow,
    /// The first line on show.
    top: usize,
    words: Vec<(String, String)>,
    pictures: bool,
    /// How long its drawer has been on its way, and its lines, in ms.
    door: f32,
    lines: f32,
    /// Where the bar is, in lines down, and how long since it set off.
    bar: Spring,
    barred: f32,
    /// The card it shows, and the option it's behind.
    card: usize,
    option: usize,
}

/// Leaving: with the option that fired, if one was chosen.
#[derive(Clone, Copy)]
struct Left {
    t: f32,
    fired: Option<usize>,
}

/// An option as drawn, at rest or chosen: its plate, the plate's shape for
/// light over it, and its mark on the belt.
struct Face {
    plate: ID2D1Bitmap1,
    shape: Option<Geometry>,
    outline: Vec<(f32, f32)>,
    mark: Option<ID2D1Bitmap1>,
}

pub(super) struct Crescent {
    pub shape: Shape,
    /// Its centre in DIPs on the work area, and that area.
    pub centre: (f32, f32),
    area: (f32, f32),
    /// Where the press was, from the centre.
    from: (f32, f32),
    /// The pointer has gone somewhere since.
    pub moved: bool,
    /// How long it has been open, in ms.
    t: f32,
    left: Option<Left>,
    push: Vec<Spring>,
    /// The chosen option, and how long since that changed.
    hot: Option<usize>,
    notch: f32,
    /// How long the lock has been closing in; below nothing it's yet to.
    locking: f32,
    /// Where the lock and the sensor are, in degrees, and how far round the
    /// belt has crawled.
    mark: Spring,
    look: Spring,
    crawl: Spring,
    /// What the middle says, how long since that changed, and since the iris
    /// last winked.
    says: Option<(usize, usize)>,
    said: f32,
    deep: usize,
    wink: f32,
    /// The lock has its LOCK ON tab.
    pub tabbed: bool,
    list: Option<List>,
    /// A drawer falling shut, and for how long.
    shutting: Option<(Bow, f32)>,
    under: Option<ID2D1Bitmap1>,
    bearing: Option<ID2D1Bitmap1>,
    film: Option<Film>,
    /// How long it has been moving, in the feel's ms, for what never rests;
    /// what the theme has of that, and how long a name takes to come up.
    clock: f32,
    lively: bool,
    /// How long the sensor has had nothing to look at, where it sweeps then.
    roam: Option<f32>,
    naming: f32,
    /// How much faster than on the wheel it comes up, to be there by then.
    haste: f32,
    /// Each option at rest and chosen, as last drawn, and of what line.
    faces: Vec<[Option<Face>; 2]>,
    of: Vec<Line>,
}

/// What's at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum On {
    Option(usize),
    /// A line of the list, by its place in it.
    Line(usize),
    /// The list, between its lines.
    List,
    Middle,
    Nothing,
}

/// A move of `class` lasting `time`, `t` ms after it set off; there at once in Calm.
fn run(class: Class, time: f32, t: f32) -> f32 {
    if motion::calm() { 1.0 } else { Move::lasting(class, time).at(t) }
}

/// How long since a move of `class` lasting `time` landed, if it has.
fn landed(class: Class, time: f32, t: f32) -> Option<f32> {
    Some(t - Move::lasting(class, time).ms).filter(|t| *t >= 0.0)
}

/// Light from a landing, none in Calm.
fn light(since: Option<f32>) -> f32 {
    since.filter(|_| !motion::calm()).map_or(0.0, mass::light)
}

/// How solid a part leaving is: whole for most of its way, then gone.
fn solid(p: f32) -> f32 {
    ((1.0 - p) / 0.3).min(1.0)
}

/// The feel's `ms` in real time.
fn real(ms: f32) -> f32 {
    motion::feel().real(ms)
}

/// Out and back once in `JOLT_MS`, quick out: a blow, `t` ms after it struck.
fn blow(t: Option<f32>) -> f32 {
    let q = t.map_or(0.0, |t| (t / real(JOLT_MS)).clamp(0.0, 1.0));
    27.0 / 4.0 * q * (1.0 - q) * (1.0 - q)
}

impl Crescent {
    pub(super) fn new(form: MenuForm, n: usize, at: (f32, f32), area: (f32, f32)) -> Self {
        let (centre, side) = ring::stand(at, area);
        let shape = Shape::new(form, n, side);
        Self {
            shape,
            centre,
            area,
            from: (at.0 - centre.0, at.1 - centre.1),
            moved: false,
            t: AHEAD_MS,
            left: None,
            push: (0..n).map(|_| Spring::mass_both(0.0, Class::Detent, Class::Light)).collect(),
            hot: None,
            notch: f32::INFINITY,
            locking: f32::INFINITY,
            mark: Spring::mass(0.0, Class::Detent),
            look: Spring::mass(shape.angle(0).midpoint(shape.angle(n.max(1) - 1)), Class::Detent),
            crawl: Spring::mass(0.0, Class::Detent),
            says: None,
            said: f32::INFINITY,
            deep: 0,
            wink: f32::INFINITY,
            tabbed: true,
            list: None,
            shutting: None,
            under: None,
            bearing: None,
            film: None,
            clock: 0.0,
            lively: false,
            roam: None,
            naming: 0.0,
            haste: 1.0,
            faces: Vec::new(),
            of: Vec::new(),
        }
    }

    /// Its window's box, in DIPs on the work area.
    pub(super) fn window(&self) -> Rect {
        let left = if self.shape.side > 0.0 { ASTERN } else { AHEAD };
        Rect::new(self.centre.0 - left, self.centre.1 - ROOM, ASTERN + AHEAD, 2.0 * ROOM)
    }

    /// What of its window is its own, in DIPs from the window's corner: a circle
    /// (its box) and the list's box. Beside them the pointer is on what's behind.
    pub(super) fn takes(&self) -> (Rect, Option<Rect>) {
        let x = if self.shape.side > 0.0 { ASTERN } else { AHEAD };
        let r = REACH + 40.0;
        let list = self.list.as_ref().map(|l| l.bow.bounds()).map(|b| Rect::new(x + b.x - 24.0, ROOM + b.y - 18.0, b.w + 48.0, b.h + 36.0));
        (Rect::new(x - r, ROOM - r, 2.0 * r, 2.0 * r), list)
    }

    /// Its pictures belong to graphics that are gone, or to another theme.
    pub(super) fn forget(&mut self, form: MenuForm) {
        self.shape.form = form;
        self.under = None;
        self.bearing = None;
        self.film = None;
        self.faces.clear();
        self.of.clear();
    }

    /// The list follows the model: opened, filled, gone deeper or back, or closed.
    pub(super) fn follow(&mut self, g: &Gfx, model: &Model) {
        let card = model.depth() - 1;
        let hot = model.highlight(0);
        for (i, p) in self.push.iter_mut().enumerate() {
            let to = if hot == Some(i) { 1.0 } else { 0.0 };
            if p.target != to {
                p.to(to);
            }
        }
        self.lively = worn::lively(&g.theme);
        self.roam = if hot.is_none() && worn::sweeps(&g.theme) { Some(self.roam.unwrap_or(0.0)) } else { None };
        self.lock_on(hot);
        // Going in or out of a list, the iris winks.
        if std::mem::replace(&mut self.deep, card) != card {
            self.wink = 0.0;
        }
        let says = model.highlight(card).map(|i| (card, i)).or_else(|| card.checked_sub(1).map(|c| (c, model.highlight(c).unwrap_or_default())));
        if self.says != says {
            self.says = says;
            self.said = if self.t <= AHEAD_MS { f32::INFINITY } else { 0.0 };
            let name = says.and_then(|(c, i)| model.lines(c).get(i)).map_or(0, |l| l.label.chars().count().max(if l.off { l.why.chars().count() } else { 0 }));
            let whole = forms::name_ms(g.theme.digits, name);
            self.haste = (whole / NAMED).max(1.0);
            self.naming = real(whole.min(NAMED));
        }
        let Some(option) = hot.filter(|_| card > 0) else {
            self.shut();
            return;
        };
        let lines = model.lines(card);
        let pictures = lines.iter().any(|l| l.icon.is_some() || l.mark != Mark::None);
        let wide = |words: &str, face: Type| if words.is_empty() { 0.0 } else { face.format(g).map_or(0.0, |f| g.width_of(words, &f).ceil()) };
        let hint = |l: &Line| if l.hint.is_empty() { 0.0 } else { 22.0 + wide(&l.hint, HINT) };
        let beside = |l: &Line| forms::text_left(pictures) + forms::text_right(l) + hint(l);
        let w = lines.iter().map(|l| beside(l) + wide(&l.label, FACE)).fold(NARROW, f32::max).min(WIDE).min((self.area.0 - 60.0).max(120.0));
        let words = lines.iter().map(|l| (fit(g, &l.label, FACE, w - beside(l)), l.hint.clone())).collect();
        let bow = Bow::new(&self.shape, option, lines.len(), w, self.centre, self.area);
        // Its lines came: the drawer stays out, and only they come up.
        if self.list.as_ref().is_some_and(|l| l.card != card || l.option != option) {
            self.shut();
        }
        let was = self.list.take();
        let filled = was.as_ref().is_none_or(|l| l.words.len() != lines.len());
        let (door, top, since) = was.as_ref().map_or((AHEAD_MS, 0, AHEAD_MS), |l| (l.door, l.top, if filled { 0.0 } else { l.lines }));
        let (bar, barred) = was.map_or_else(|| (Spring::mass(0.0, Class::Detent), f32::INFINITY), |l| (l.bar, l.barred));
        let mut l = List { bow, top: top.min(lines.len().saturating_sub(SEE)), words, pictures, door, lines: since, bar, barred, card, option };
        let at = model.highlight(card);
        if let Some(i) = at {
            l.show(i);
        }
        // The bar jumps to the next line; one that wasn't there is just there.
        match at.map(|i| i as f32) {
            Some(to) if l.barred.is_finite() => {
                if l.bar.target != to {
                    l.bar.to(to);
                    l.barred = 0.0;
                }
            }
            Some(to) => {
                l.bar.snap(to);
                l.barred = 0.0;
            }
            None => {}
        }
        self.list = Some(l);
    }

    /// The lock goes to another option, or away.
    fn lock_on(&mut self, hot: Option<usize>) {
        if self.hot == hot {
            return;
        }
        if let Some(i) = hot {
            let to = self.shape.angle(i);
            match self.hot {
                Some(was) => {
                    self.mark.to(to);
                    self.crawl.to(self.crawl.target + (i as f32 - was as f32).signum() * machine::PITCH);
                    self.notch = 0.0;
                }
                None => {
                    self.mark.snap(to);
                    self.notch = f32::INFINITY;
                    self.locking = if self.t < real(LOCK_AT) { self.t - real(LOCK_AT) } else { 0.0 };
                }
            }
            let from = self.looking();
            self.look.snap(from);
            self.look.to(to);
        } else if self.roam.is_some() {
            self.look.to(self.shape.angle(0).midpoint(self.shape.angle(self.shape.n - 1)));
        }
        self.hot = hot;
    }

    /// Where the sensor looks: at the lock, or sweeping while there's none.
    fn looking(&self) -> f32 {
        self.look.value + self.roam.map_or(0.0, |t| 62.0 * (t * 0.0019).sin())
    }

    /// Something of the theme's moves for as long as it's up.
    pub(super) fn lively(&self) -> bool {
        self.left.is_none() && (self.lively || self.roam.is_some())
    }

    /// The drawer falls shut.
    fn shut(&mut self) {
        if let Some(l) = self.list.take().filter(|l| l.door > 0.0 && !motion::calm()) {
            self.shutting = Some((l.bow, 0.0));
        }
    }

    /// It goes: with a choice, that option's plate fires.
    pub(super) fn leave(&mut self, chosen: bool) {
        self.left = Some(Left { t: 0.0, fired: self.hot.filter(|_| chosen) });
    }

    /// It has gone, and nothing of it is left to see.
    pub(super) fn gone(&self) -> bool {
        self.left.is_some_and(|l| motion::calm() || l.t >= real(if l.fired.is_some() { LAUNCH + FIRED } else { DARK + DARK_MS }))
    }

    /// The wheel over the list; false if it's all on show.
    pub(super) fn scroll(&mut self, notches: f32) -> bool {
        let Some(l) = &mut self.list else { return false };
        let most = l.words.len().saturating_sub(SEE) as f32;
        let to = (l.top as f32 - notches * 3.0).round().clamp(0.0, most) as usize;
        std::mem::replace(&mut l.top, to) != to
    }

    /// What's at a point, in DIPs on the work area; nothing until the pointer
    /// has moved a little.
    pub(super) fn on(&mut self, x: f32, y: f32) -> On {
        let (x, y) = (x - self.centre.0, y - self.centre.1);
        if !self.moved && (x - self.from.0).hypot(y - self.from.1) < STILL {
            return On::Nothing;
        }
        self.moved = true;
        self.under_point(x, y)
    }

    fn under_point(&self, x: f32, y: f32) -> On {
        if let Some(l) = &self.list {
            match l.bow.hit(x, y) {
                Some(Some(k)) if l.top + k < l.words.len() => return On::Line(l.top + k),
                Some(_) => return On::List,
                None => {}
            }
        }
        if self.shape.in_middle(x, y) {
            return On::Middle;
        }
        // Far out still points at an option, but not past a list.
        let near = self.list.is_none() || x.hypot(y) < REACH + 60.0;
        self.shape.option_at(x, y).filter(|_| near).map_or(On::Nothing, On::Option)
    }

    /// Whether going from one point to another is going to the list: between
    /// its two near corners, as seen from the first.
    pub(super) fn aims(&self, from: (f32, f32), to: (f32, f32)) -> bool {
        let Some(l) = &self.list else { return false };
        let from = (from.0 - self.centre.0, from.1 - self.centre.1);
        let way = (to.0 - self.centre.0 - from.0, to.1 - self.centre.1 - from.1);
        let corner = |y: f32| (l.bow.curve(y) - from.0, y - from.1);
        let (a, b) = (corner(l.bow.top() - 20.0), corner(l.bow.foot() + 20.0));
        let cross = |p: (f32, f32), q: (f32, f32)| p.0 * q.1 - p.1 * q.0;
        let turn = cross(a, b);
        way.0 * self.shape.side > 0.5 && cross(a, way) * turn >= 0.0 && cross(way, b) * turn >= 0.0
    }

    /// Whether a press here is meant for it: further out closes it.
    pub(super) fn near(&self, x: f32, y: f32) -> bool {
        let (x, y) = (x - self.centre.0, y - self.centre.1);
        x.hypot(y) < REACH + 60.0 && self.under_point(x, y) != On::Nothing || self.list.as_ref().is_some_and(|l| l.bow.hit(x, y).is_some())
    }

    /// Whether the pointer has gone far enough since the press for letting go
    /// to choose.
    pub(super) fn went(&self, x: f32, y: f32) -> bool {
        (x - self.centre.0 - self.from.0).hypot(y - self.centre.1 - self.from.1) > 20.0
    }

    /// Where its lines and lists are, for screen readers: a box on the work
    /// area for each line of each card open; what's not on show has none.
    pub(super) fn boxes(&self, model: &Model) -> Vec<(Rect, Vec<Rect>)> {
        let (cx, cy) = self.centre;
        let round = |x: f32, y: f32, h: f32| Rect::new(cx + x - h, cy + y - h, h * 2.0, h * 2.0);
        let options = (0..self.shape.n).map(|i| self.shape.at(self.shape.middle(i), self.shape.angle(i))).map(|(x, y)| round(x, y, 28.0)).collect();
        let mut out = vec![(round(0.0, 0.0, REACH), options)];
        for card in 1..model.depth() {
            let list = self.list.as_ref().filter(|l| l.card == card);
            let rows = (0..model.lines(card).len()).map(|i| list.filter(|l| i >= l.top && i < l.top + l.bow.n).map_or(Rect::default(), |l| {
                let r = l.bow.line(i - l.top);
                Rect::new(cx + r.x, cy + r.y, r.w, r.h)
            }));
            let whole = list.map_or(Rect::default(), |l| {
                let r = l.bow.bounds();
                Rect::new(cx + r.x, cy + r.y, r.w, r.h)
            });
            out.push((whole, rows.collect()));
        }
        out
    }

    /// When nothing about its opening changes any more.
    fn open_ms(&self) -> f32 {
        let ms = |class, time| Move::lasting(class, time).ms;
        let home = real(self.shape.n as f32 * EACH) + ms(Class::Medium, HOME) + mass::LIGHT_CUT_MS;
        if motion::calm() { 0.0 } else { home.max(ms(Class::HeavyOpen, IRIS)).max(ms(Class::Medium, LAID)) }
    }

    pub(super) fn settled(&self) -> bool {
        // As long as anything lasts after a notch, its light with it.
        let after = |t: f32| motion::calm() || t >= Move::new(Class::Detent).ms + mass::LIGHT_CUT_MS;
        let list = |l: &List| motion::calm() || l.door >= Move::lasting(Class::HeavyOpen, DOOR).still_ms() + mass::LIGHT_CUT_MS && l.lines >= real(LINE_MS + LINE_AFTER * SEE as f32) && after(l.barred);
        self.left.is_none()
            && self.t >= self.open_ms()
            && self.push.iter().chain([&self.mark, &self.look, &self.crawl]).all(Spring::settled)
            && after(self.notch)
            && after(self.locking)
            && after(self.said)
            && (motion::calm() || self.said >= self.naming)
            && after(self.wink)
            && self.shutting.is_none()
            && self.list.as_ref().is_none_or(list)
    }

    pub(super) fn step(&mut self, dt: f32) {
        let ms = dt * 1000.0;
        // What's still coming in as it leaves goes back from where it was.
        match &mut self.left {
            Some(l) => l.t += ms,
            None => self.t += ms,
        }
        self.clock += motion::feel().ms(ms);
        if let Some(t) = &mut self.roam {
            *t += ms;
        }
        for t in [&mut self.notch, &mut self.locking, &mut self.said, &mut self.wink] {
            *t += ms;
        }
        for p in self.push.iter_mut().chain([&mut self.mark, &mut self.look, &mut self.crawl]) {
            p.step(dt);
        }
        if let Some(l) = &mut self.list {
            l.door += ms;
            l.lines += ms;
            l.barred += ms;
            l.bar.step(dt);
        }
        if let Some((_, t)) = &mut self.shutting {
            *t += ms;
            if *t >= Move::lasting(Class::HeavyClose, SHUT).ms {
                self.shutting = None;
            }
        }
    }

    /// Everything about it has come to rest.
    pub(super) fn finish(&mut self) {
        self.t = 1.0e6;
        (self.notch, self.locking, self.said, self.wink) = (1.0e6, 1.0e6, 1.0e6, 1.0e6);
        for p in self.push.iter_mut().chain([&mut self.mark, &mut self.look, &mut self.crawl]) {
            p.snap(p.target);
        }
        self.shutting = None;
        if let Some(l) = &mut self.list {
            (l.door, l.lines, l.barred) = (1.0e6, 1.0e6, 1.0e6);
            l.bar.snap(l.bar.target);
        }
    }

    /// Makes the pictures that aren't there yet, outside any frame.
    pub(super) fn ready(&mut self, g: &Gfx, model: &Model, bitmaps: &mut Bitmaps<usize>) {
        let s = self.shape;
        let shifted = |x: f32, y: f32| place(1.0, 1.0, 0.0, x, y);
        if self.under.is_none() {
            self.under = g.offscreen(2.0 * ROOM, 2.0 * ROOM, |g| {
                g.transform(shifted(ROOM, ROOM));
                forms::under(g, &s);
            });
        }
        if self.bearing.is_none() {
            self.bearing = machine::bearing(g);
        }
        let film = self.film.get_or_insert_with(|| Film::new(g));
        let lines = model.lines(0);
        self.faces.resize_with(lines.len(), Default::default);
        self.of.resize_with(lines.len(), Line::default);
        for (i, line) in lines.iter().enumerate() {
            // Only what an option shows counts: what's behind it does not.
            let face = Line { sub: None, ..line.clone() };
            if self.of[i] != face {
                self.faces[i] = Default::default();
                self.of[i] = face;
            }
            let hot = model.highlight(0) == Some(i);
            // The chosen face of one is made when it's first chosen.
            for k in [0, 1] {
                if self.faces[i][k].is_some() || (k == 1 && !hot) {
                    continue;
                }
                let (x, y) = s.at(s.middle(i), s.angle(i));
                let (x, y) = (x.round(), y.round());
                let plate = g.offscreen(2.0 * HALF, 2.0 * HALF, |g| {
                    g.transform(shifted(HALF - x, HALF - y));
                    forms::option(g, &s, i, line, k == 1, bitmaps);
                    film.plate(g, &s, i, k == 1);
                });
                self.faces[i][k] = plate.map(|plate| {
                    let outline = forms::plate(g, &s, i, k == 1);
                    Face { plate, shape: g.polygon(&outline), outline, mark: worn::stamp(g, &s, i, line, k == 1) }
                });
            }
        }
    }

    /// How far option `i`'s plate is from home, and how solid it is; none while
    /// it's yet to come.
    fn plate(&self, i: usize) -> Option<(f32, f32)> {
        let since = self.t - real(EACH * i as f32);
        if since < 0.0 && !motion::calm() {
            return None;
        }
        let far = SLIDE * (1.0 - run(Class::Medium, HOME, since));
        let Some(l) = self.left else { return Some((far, 1.0)) };
        if l.fired == Some(i) {
            let go = run(Class::HeavyClose, FIRED, l.t - real(LAUNCH));
            return Some((far + RAM * run(Class::Detent, RAM_MS, l.t) + SLIDE * go, solid(go)));
        }
        let p = run(Class::HeavyClose, AWAY, l.t - real(AWAY_EACH * (self.shape.n - 1 - i) as f32));
        Some((far + (SLIDE - far) * p, solid(p)))
    }

    /// Where a blow has the whole unit now.
    fn jolt(&self) -> (f32, f32) {
        if motion::calm() || self.left.is_some() {
            return (0.0, 0.0);
        }
        let home = landed(Class::Medium, HOME, self.t - real(EACH * (self.shape.n - 1) as f32));
        let slam = self.list.as_ref().and_then(|l| landed(Class::HeavyOpen, DOOR, l.door));
        let (a, b) = (blow(home) * JOLT, blow(slam) * JOLT * 0.6);
        (self.shape.side * (b - a), a * 0.4)
    }

    /// Draws it with its window's corner at the origin.
    pub(super) fn paint(&self, g: &Gfx, model: &Model, title: &str, bitmaps: &mut Bitmaps<usize>) {
        g.begin();
        let s = &self.shape;
        let jolt = if g.theme.judder { self.jolt() } else { (0.0, 0.0) };
        let boil = worn::boil(&g.theme, self.clock);
        let origin = (if s.side > 0.0 { ASTERN } else { AHEAD }, ROOM);
        let base = place(1.0, 1.0, 0.0, origin.0 + jolt.0 + boil.0, origin.1 + jolt.1 + boil.1);
        g.transform(base);
        let hot = model.highlight(0);
        let ram = |i: usize| self.push[i].value * forms::push(s.form);
        // The marks come out from under the belt once their plates are home.
        let away = self.left.map_or(0.0, |l| run(Class::HeavyClose, SHUT, l.t));
        for (i, [rest, lit]) in self.faces.iter().enumerate().take(s.n) {
            let face = lit.as_ref().filter(|_| hot == Some(i)).or(rest.as_ref());
            if let Some(mark) = face.and_then(|f| f.mark.as_ref()) {
                let home = self.t - real(EACH * i as f32 + HOME * 0.6);
                worn::mark(g, s, i, mark, run(Class::Detent, Class::Detent.snap_ms(), home) * (1.0 - away), ram(i));
            }
        }
        let over = self.list.as_ref().is_some_and(|l| l.bow.inset > 0.0);
        if !over {
            self.paint_drawer(g, base, model, bitmaps);
        }
        // Laid from one end to the other, and taken up again.
        let laid = run(Class::Medium, LAID, self.t) * self.left.map_or(1.0, |l| 1.0 - run(Class::HeavyClose, AWAY, l.t));
        if let Some(p) = self.under.as_ref().filter(|_| laid > 0.0) {
            let swept = forms::swept(s, laid).and_then(|p| g.polygon(&p));
            if let Some(shape) = &swept {
                g.push_shape(shape);
            }
            g.picture(p, rect(-ROOM, -ROOM, 2.0 * ROOM, 2.0 * ROOM), 1.0);
            if swept.is_some() {
                g.pop_shape();
            }
        }
        worn::veins(g, s, self.clock, laid);
        machine::belt(g, s, self.crawl.value - (1.0 - laid) * 4.0 * machine::PITCH, laid);
        if self.hot.is_some() && self.left.is_none() {
            worn::trail(g, s, self.mark.value, self.mark.target);
        }
        worn::cables(g, s, |i| self.plate(i).filter(|p| p.1 >= 1.0).map(|p| p.0 + ram(i)), SLIDE);
        machine::rods(g, s, |i| self.plate(i).filter(|p| p.1 > 0.02).map(|p| p.0 + ram(i)));
        for (i, p) in self.push.iter().enumerate().filter(|_| self.left.is_none()) {
            forms::behind(g, s, i, p.value.clamp(0.0, 1.0));
        }
        for i in (0..s.n).filter(|i| hot != Some(*i)).chain(hot) {
            self.paint_plate(g, base, i, hot == Some(i), ram(i));
        }
        self.paint_lock(g, model, ram(hot.unwrap_or_default()));
        worn::weather(g, s, base, self.clock, laid);
        self.paint_core(g, base, model, title);
        let turned = self.notch.min(self.locking.max(0.0)).min(self.list.as_ref().map_or(f32::INFINITY, |l| l.barred));
        worn::torn(g, s, base, self.clock, motion::feel().ms(turned));
        if over {
            self.paint_drawer(g, base, model, bitmaps);
        }
        self.blur_behind(g, base, laid, ram);
    }

    /// Windows' blur behind every part of it that's glass, where each one is
    /// this frame.
    fn blur_behind(&self, g: &Gfx, base: windows_numerics::Matrix3x2, laid: f32, ram: impl Fn(usize) -> f32) {
        let Some(glass) = &g.glass else { return };
        let s = &self.shape;
        if !forms::clear(&g.theme, s.form) {
            return glass.tier(0, 0.0, &[], 0.0);
        }
        let on_screen = |p: &[(f32, f32)], (dx, dy): (f32, f32)| -> Vec<(f32, f32)> {
            let k = g.scale;
            p.iter().map(|&(x, y)| ((x + dx + base.M31) * k, (y + dy + base.M32) * k)).collect()
        };
        let mut parts = Vec::new();
        let mut most = 0.0f32;
        for (i, [rest, lit]) in self.faces.iter().enumerate().take(s.n) {
            let (Some((far, a)), Some(face)) = (self.plate(i), rest.as_ref().or(lit.as_ref())) else { continue };
            most = most.max(a);
            // One that's half gone takes its blur with it.
            if a >= 0.5 {
                parts.push(on_screen(&face.outline, s.at(far + ram(i), s.angle(i))));
            }
        }
        parts.extend(forms::bed(s, laid).filter(|_| self.under.is_some()).map(|p| on_screen(&p, (0.0, 0.0))));
        let shut = self.left.map_or(0.0, |l| ((l.t - real(DARK)) / real(DARK_MS)).clamp(0.0, 1.0));
        if shut < 0.5 {
            most = most.max(1.0 - shut);
            let round: Vec<(f32, f32)> = (0..48).map(|k| s.at(ring::MIDDLE, k as f32 * 7.5)).collect();
            parts.push(on_screen(&round, (0.0, 0.0)));
        }
        if let Some(l) = self.list.as_ref().filter(|l| l.bow.inset <= 0.0) {
            let shut = self.left.map_or(0.0, |left| run(Class::HeavyClose, SHUT, left.t - if left.fired.is_some() { real(FLASH) } else { 0.0 }));
            let out = run(Class::HeavyOpen, DOOR, l.door) * (1.0 - shut);
            if out > 0.02 {
                parts.push(on_screen(&forms::drawn_out(&l.bow, out).outline(), (0.0, 0.0)));
            }
        }
        if let Some((bow, t)) = &self.shutting {
            let out = 1.0 - run(Class::HeavyClose, SHUT, *t);
            if out > 0.02 {
                parts.push(on_screen(&forms::drawn_out(bow, out).outline(), (0.0, 0.0)));
            }
        }
        glass.tier(0, 0.0, &parts, most);
    }

    fn paint_plate(&self, g: &Gfx, base: windows_numerics::Matrix3x2, i: usize, hot: bool, ram: f32) {
        let s = &self.shape;
        let Some((far, a)) = self.plate(i) else { return };
        let Some([rest, lit]) = self.faces.get(i) else { return };
        let out = far + ram;
        let fired = self.left.filter(|l| l.fired == Some(i) && !motion::calm());
        if let Some(l) = fired {
            machine::thrust(g, s, i, out, mass::light(l.t * 0.7));
            if g.theme.speed_lines {
                machine::burst(g, s, i, (twos(motion::feel().ms(l.t)) / 42.0) as u32, 1.0 - (l.t / real(LAUNCH)).min(1.0));
            }
        }
        let (px, py) = s.at(out, s.angle(i));
        let (x, y) = s.at(s.middle(i), s.angle(i));
        let (x, y) = (x.round(), y.round());
        g.transform(then(place(1.0, 1.0, 0.0, px, py), base));
        // It lights as the lock comes onto it, not all at once.
        let onto = if !hot || lit.is_none() { 0.0 } else if motion::calm() { 1.0 } else { (1.5 - (self.mark.value - s.angle(i)).abs() / s.step * 2.0).clamp(0.0, 1.0) };
        for (face, a) in [(rest, if onto < 1.0 { a } else { 0.0 }), (lit, onto * a)] {
            if let Some(face) = face.as_ref().filter(|_| a > 0.0) {
                g.picture(&face.plate, rect(x - HALF, y - HALF, 2.0 * HALF, 2.0 * HALF), a);
            }
        }
        // Light over it as it slams home, as it locks out, and as it fires.
        let home = if self.left.is_none() { light(landed(Class::Medium, HOME, self.t - real(EACH * i as f32))) * 0.22 } else { 0.0 };
        let locked = if hot && self.left.is_none() { light(landed(Class::Detent, Class::Detent.snap_ms(), self.notch.min(self.locking))) * 0.3 } else { 0.0 };
        // The one that fires flashes white, and all of them take some of it.
        let press = self.left.filter(|l| l.fired.is_some() && !motion::calm()).map_or(0.0, |l| mass::light(l.t));
        let flash = home.max(locked).max(press * if fired.is_some() { 0.9 } else { 0.24 });
        if flash > 0.01 {
            let face = lit.as_ref().filter(|_| hot).or(rest.as_ref());
            if let Some(shape) = face.and_then(|f| f.shape.as_ref()) {
                g.fill(shape, g.theme.impact, flash * a);
            }
        }
        g.transform(base);
    }

    fn paint_lock(&self, g: &Gfx, model: &Model, ram: f32) {
        let Some(i) = self.hot.filter(|_| self.left.is_none()) else { return };
        let time = Class::Detent.snap_ms();
        let (closed, step) = (run(Class::Detent, time, self.locking), run(Class::Detent, time, self.notch));
        if closed <= 0.0 {
            return;
        }
        let lamp = if motion::calm() { Some(f32::INFINITY) } else { landed(Class::Detent, time, self.notch.min(self.locking)) };
        machine::lock(g, &self.shape, &Lock { q: self.mark.value, r: self.shape.middle(i) + ram, closed, step, landed: lamp });
        // A list stands where its tab would be.
        if self.list.is_none() && self.tabbed {
            let marked = model.lines(0).get(i).is_some_and(|l| worn::marked(&g.theme, i, l));
            worn::tab(g, &self.shape, i, self.mark.value, ram, marked, (-self.centre.0, self.area.0 - self.centre.0));
        }
    }

    /// The middle: its bearing and sensor, what it says under a scan line, and
    /// the iris.
    fn paint_core(&self, g: &Gfx, base: windows_numerics::Matrix3x2, model: &Model, title: &str) {
        let s = &self.shape;
        let dark = self.left.map_or(0.0, |l| ((l.t - real(DARK)) / real(DARK_MS)).clamp(0.0, 1.0));
        if dark >= 1.0 {
            return;
        }
        if dark > 0.0 {
            let r = machine::BEARING_HALF;
            g.push_faded_in(1.0 - dark, rect(-r, -r, 2.0 * r, 2.0 * r));
        }
        let shut = self.left.map_or(0.0, |l| run(Class::HeavyClose, AWAY, l.t));
        let up = run(Class::Medium, LAID, self.t);
        if let Some(p) = &self.bearing {
            machine::turned(g, p, base, s.side * (self.crawl.value * -1.5 - SPIN * (1.0 - up) - 30.0 * shut));
        }
        worn::ornament(g, base, self.clock * 0.012, up);
        let card = model.depth() - 1;
        let line = model.highlight(card).and_then(|i| model.lines(card).get(i));
        let above = card.checked_sub(1).and_then(|c| model.highlight(c).and_then(|i| model.lines(c).get(i)));
        let (name, of) = match (line, above) {
            (Some(l), _) if l.off && !l.why.is_empty() => (l.why, None),
            (Some(l), _) => (l.label.as_str(), (card == 0).then_some(l.label.as_str())),
            (None, Some(l)) => (l.label.as_str(), (card == 1).then_some(l.label.as_str())),
            _ => (title, None),
        };
        let scan = run(Class::Light, SCAN, self.said);
        forms::middle(g, s, Middle { name, of, hot: line.is_some(), back: card > 0, since: motion::feel().ms(self.said) * self.haste }, scan);
        if let Some(film) = &self.film {
            film.middle(g, base, if self.settled() { 0.0 } else { twos(self.clock) / 83.0 * 97.0 % 360.0 });
        }
        if let Some(l) = self.left.filter(|l| l.fired.is_some() && !motion::calm()) {
            g.circle(0.0, 0.0, ring::MIDDLE, g.theme.ink, 0.24 * mass::light(l.t));
        }
        machine::eye(g, s, s.from + (self.looking() - s.from) * up);
        // Open, but for a wink as a list comes or goes.
        let wink = if motion::calm() { 0.0 } else { (std::f32::consts::PI * (self.wink / real(120.0)).min(1.0)).sin() * 0.6 };
        machine::iris(g, base, run(Class::HeavyOpen, IRIS, self.t) * (1.0 - shut) * (1.0 - wink));
        if dark > 0.0 {
            g.pop_shape();
        }
    }

    fn paint_drawer(&self, g: &Gfx, base: windows_numerics::Matrix3x2, model: &Model, bitmaps: &mut Bitmaps<usize>) {
        let s = &self.shape;
        if let Some((bow, t)) = &self.shutting {
            let out = 1.0 - run(Class::HeavyClose, SHUT, *t);
            if out > 0.02 {
                forms::panel(g, s, bow, out, 0.0, (false, false));
            }
        }
        let Some(l) = &self.list else { return };
        let door = Move::lasting(Class::HeavyOpen, DOOR);
        // Leaving, it falls shut with what it holds: its chosen line first flashes.
        let shut = self.left.map_or(0.0, |left| run(Class::HeavyClose, SHUT, left.t - if left.fired.is_some() { real(FLASH) } else { 0.0 }));
        let out = run(Class::HeavyOpen, DOOR, l.door) * (1.0 - shut);
        if l.bow.inset <= 0.0 && (shut <= 0.0 || out > 0.02) {
            machine::arm(g, s, l.option, self.push[l.option].value * forms::push(s.form), &l.bow, if shut > 0.0 { 1.0 } else { (out * 1.6).min(1.0) });
        }
        if out <= 0.02 {
            return;
        }
        forms::panel(g, s, &l.bow, out, if motion::calm() { 0.0 } else { door.light(l.door) * 0.4 }, (l.top > 0, l.top + l.bow.n < l.words.len()));
        let lines = model.lines(l.card);
        let there = out >= 1.0 || shut > 0.0;
        if lines.is_empty() && there && shut <= 0.0 {
            forms::waiting(g, &l.bow, 1.0);
        }
        // What's behind its front as it comes out is there; nothing beyond it is.
        let show = |k: usize| {
            let r = l.bow.line(k);
            let front = l.bow.curve(r.y + r.h / 2.0) + s.side * (l.bow.w + ring::LIP) * out;
            let up = run(Class::Light, LINE_MS, l.lines - real(LINE_AFTER * k as f32));
            let wide = if s.side > 0.0 { (front - r.x).clamp(0.0, r.w) } else { (r.right() - front).clamp(0.0, r.w) }.min(r.w * up);
            (up > 0.0 && wide > 1.0).then(|| rect(if s.side > 0.0 { r.x } else { r.right() - wide }, r.y, wide, r.h))
        };
        let at = model.highlight(l.card);
        let bar = l.bar.value - l.top as f32;
        let barred = at.filter(|_| bar > -0.6 && bar < l.bow.n as f32 - 0.4 && there);
        if let Some(i) = barred {
            let flash = light(landed(Class::Detent, Class::Detent.snap_ms(), l.barred)) * mass::TICK;
            let flash = flash.max(self.left.filter(|l| l.fired.is_some()).map_or(0.0, |l| light(Some(l.t)) * 2.0));
            let mut bow = l.bow;
            bow.w = (bow.w + ring::LIP) * out - ring::LIP;
            forms::bar(g, s, &bow, bar, lines.get(i).is_some_and(|l| l.off), flash);
        }
        for (k, i) in (l.top..lines.len().min(l.top + l.bow.n)).enumerate() {
            let (Some((label, hint)), Some(seen)) = (l.words.get(i), show(k)) else { continue };
            let onto = if barred.is_some() { (1.0 - (bar - k as f32).abs()).max(0.0) } else { 0.0 };
            let whole = seen.right - seen.left >= l.bow.w - 0.5;
            if !whole {
                g.push_clip(seen);
            }
            forms::row(g, s, &l.bow, k, &lines[i], (label, hint), onto, l.pictures, bitmaps);
            if !whole {
                g.pop_clip();
            }
        }
        g.transform(base);
    }
}

impl List {
    /// The list shows this line; false if it did already.
    fn show(&mut self, line: usize) -> bool {
        let was = self.top;
        self.top = self.top.min(line).max((line + 1).saturating_sub(SEE));
        self.top != was
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::gfx::Offscreen;
    use crate::island::strips;

    fn line(id: u32, text: &str, icon: &'static str) -> Line {
        Line::new(id, text).icon(icon)
    }

    /// What a file's menu is, with made-up apps.
    pub(in crate::island::menu) fn file() -> Vec<Line> {
        let apps = vec![line(20, "Open with Code", "code"), line(21, "7-Zip", "file").behind(vec![Line::new(40, "Extract here"), Line::new(41, "Test")]), Line::separator(), line(22, "Scan with Defender", "check"), line(23, "Edit in Notepad\tCtrl+E", "edit")];
        vec![
            line(1, "Open", "open_file"),
            line(2, "Open with", "apps").behind(vec![line(24, "Photos", "wallpaper"), line(25, "Paint", "edit"), line(26, "Choose another app", "more").off(true)]).count(3),
            line(3, "Cut", "cut"),
            line(4, "Copy", "copy"),
            line(5, "Rename", "rename").not_now("One at a time"),
            line(6, "Apps", "component").behind(apps).count(4),
            line(7, "More", "more").behind((60..80).map(|i| Line::new(i, "Properties of it").tick(i == 63)).collect()).main(true),
            line(8, "Delete", "bin").careful(),
        ]
    }

    pub(in crate::island::menu) fn drop() -> Vec<Line> {
        vec![line(1, "Move here", "move").main(true), line(2, "Copy here", "copy"), line(3, "Shortcut", "link"), line(4, "7-Zip", "file").behind(vec![Line::new(5, "Add to archive")]).count(1)]
    }

    struct Stage {
        off: Offscreen,
        c: Crescent,
        model: Model,
        bitmaps: Bitmaps<usize>,
        size: (u32, u32),
    }

    const THEMES: [&str; 29] = [
        "graphite", "ghost", "crystal", "set-aside", "divergence", "spiral", "wildmetal", "washi", "sumi", "dusk", "ledger", "halftone", "mobile-suit", "vanguard", "rampart", "neo-tokyo", "glitch",
        "undercity", "sortie", "arc", "drift", "lensing", "positron", "section", "grid", "off-world", "bridge", "mother", "refinement",
    ];

    fn stage(theme: &str, dark: bool, form: Option<MenuForm>, lines: Vec<Line>, left: bool, scale: f32) -> Stage {
        let mode = if dark { nightsky_theme::Mode::Dark } else { nightsky_theme::Mode::Light };
        let t = nightsky_theme::resolve_for(theme, &[], mode).0;
        let form = form.unwrap_or(t.menu_form);
        let c = Crescent::new(form, lines.len(), (if left { 2030.0 } else { 900.0 }, 600.0), (2048.0, 1232.0));
        let w = c.window();
        let size = ((w.w * scale).ceil() as u32, (w.h * scale).ceil() as u32);
        let mut off = Offscreen::new(size.0, size.1, scale).unwrap();
        off.set_theme(std::sync::Arc::new(t));
        Stage { off, c, model: Model::new(lines), bitmaps: Bitmaps::new(8), size }
    }

    impl Stage {
        fn shot(&mut self) -> Vec<u8> {
            self.c.follow(self.off.gfx(), &self.model);
            self.c.ready(self.off.gfx(), &self.model, &mut self.bitmaps);
            let Self { off, c, model, bitmaps, .. } = self;
            off.render(|g| c.paint(g, model, "Holiday photos.zip", bitmaps)).unwrap()
        }
    }

    /// Steps it as a 120 Hz screen would, until `done`; how long that took.
    fn until(s: &mut Stage, done: impl Fn(&Crescent) -> bool) -> f32 {
        let mut t = 0.0;
        while !done(&s.c) && t < 5000.0 {
            s.c.step(1.0 / 120.0);
            t += 1000.0 / 120.0;
        }
        t
    }

    /// Every plate is solid and on its way from its first frame, home within a
    /// fifth of a second, and then nothing moves until something's pointed at.
    #[test]
    fn it_stands_soon_and_then_rests() {
        let mut s = stage("graphite", true, None, file(), false, 1.0);
        s.shot();
        assert!(s.c.plate(0).is_some_and(|p| p.0 > SLIDE * 0.7 && p.0 < SLIDE && p.1 == 1.0) && s.c.plate(7).is_none());
        let home = until(&mut s, |c| (0..8).all(|i| c.plate(i).is_some_and(|p| p.0 == 0.0)));
        assert!(home < 135.0, "{home}");
        let still = until(&mut s, Crescent::settled);
        assert!(still < 250.0, "{still}");
        let was = s.shot();
        s.c.step(1.0);
        assert!(s.c.settled() && s.shot() == was, "at rest it's the same picture");
        s.model.point(0, 3);
        s.shot();
        assert!(!s.c.settled());
        assert!(until(&mut s, Crescent::settled) < 400.0);
    }

    #[test]
    fn it_is_gone_soon_whatever_it_was_doing() {
        for (steps, chosen, most) in [(0, false, 170.0), (3, true, 180.0), (60, false, 170.0), (60, true, 180.0)] {
            let mut s = stage("mobile-suit", true, None, file(), false, 1.0);
            s.model.point(0, 5);
            s.model.open(0, false);
            s.shot();
            for _ in 0..steps {
                s.c.step(1.0 / 120.0);
            }
            s.c.leave(chosen);
            let far = |c: &Crescent| (0..8).map(|i| c.plate(i).map_or(SLIDE, |p| p.0)).fold(0.0, f32::max);
            assert!(far(&s.c) <= SLIDE, "it goes from where it was");
            let t = until(&mut s, Crescent::gone);
            assert!(t > 0.0 && t < most, "{steps} {chosen}: {t}");
        }
    }

    /// Lines that come late fill a drawer that's out: it doesn't slam again.
    #[test]
    fn a_drawer_opens_once_and_its_bar_runs_from_line_to_line() {
        let mut s = stage("washi", false, None, file(), false, 1.0);
        s.model.point(0, 5);
        s.model.open(0, false);
        s.shot();
        until(&mut s, Crescent::settled);
        let mut more = file().remove(5);
        if let Some(sub) = &mut more.sub {
            sub.push(Line::new(90, "One more"));
        }
        s.model.put_line(more);
        s.shot();
        assert!(s.c.list.as_ref().is_some_and(|l| l.words.len() == 6 && l.door > 200.0 && l.lines == 0.0), "only its lines come up again");
        s.model.point(1, 0);
        s.shot();
        assert_eq!(s.c.list.as_ref().map(|l| l.bar.value), Some(0.0), "the first is just there");
        s.model.point(1, 1);
        s.shot();
        s.c.step(0.02);
        assert!(s.c.list.as_ref().is_some_and(|l| l.bar.value > 0.0 && l.bar.value < 1.0), "and then it jumps");
        s.model.back();
        s.shot();
        assert!(s.c.list.is_none() && s.c.shutting.is_some(), "it falls shut");
    }

    #[test]
    fn calm_it_is_all_there_at_once() {
        let was = motion::feel();
        motion::set_feel(nightsky_theme::Motion::Snap, true);
        let mut s = stage("graphite", true, None, file(), false, 1.0);
        s.model.point(0, 5);
        s.model.open(0, false);
        s.model.point(1, 1);
        let first = s.shot();
        assert!(s.c.settled());
        s.c.finish();
        assert!(s.shot() == first);
        s.c.leave(true);
        assert!(s.c.gone());
        motion::set_feel(was.motion(), was.calm());
    }

    /// A few moments of it in one theme: opening, open, and as another option
    /// is chosen.
    fn moments(t: &nightsky_theme::Theme) -> Vec<Vec<u8>> {
        let mut s = stage("graphite", true, Some(t.menu_form), file(), false, 1.0);
        s.off.set_theme(std::sync::Arc::new(t.clone()));
        let mut shots = Vec::new();
        for n in 0..52 {
            match n {
                32 => _ = s.model.point(0, 2),
                46 => _ = s.model.point(0, 3),
                _ => {}
            }
            let shot = s.shot();
            if [3, 30, 44, 48, 51].contains(&n) {
                shots.push(shot);
            }
            s.c.step(1.0 / 60.0);
        }
        shots
    }

    /// What a theme wears on the wheel it wears here too, and Calm has none of it.
    #[test]
    fn it_wears_what_the_wheel_does_and_calm_takes_it_off() {
        use nightsky_theme::{Atmosphere, Centre, Digits, Theme};
        type Off = fn(&mut Theme);
        let worn: [(&str, &[&str], Off); 10] = [
            ("weather", &["off-world", "drift", "lensing", "rampart", "spiral", "wildmetal"], |t| t.atmosphere = Atmosphere::None),
            ("an ornament", &["off-world", "lensing", "vanguard", "positron", "spiral", "wildmetal"], |t| t.centre = Centre::Plain),
            ("its own way with names", &["divergence", "mother", "refinement", "ledger"], |t| t.digits = Digits::Plain),
            ("torn bands", &["glitch"], |t| t.glitch = false),
            ("a trail", &["grid"], |t| t.trails = false),
            ("cables", &["rampart"], |t| t.cables = false),
            ("veins", &["undercity"], |t| t.veins = false),
            ("print dots", &["halftone"], |t| t.halftone = 0.0),
            ("a boil", &["halftone"], |t| t.wobble = false),
            ("grain", &["graphite"], |t| t.grain = 0.0),
        ];
        let was = motion::feel();
        for (what, themes, off) in worn {
            for id in themes {
                let on = nightsky_theme::resolve_for(id, &[], nightsky_theme::Mode::Dark).0;
                let mut plain = on.clone();
                off(&mut plain);
                assert_ne!(on, plain, "{id} has {what}");
                assert!(moments(&on) != moments(&plain), "{id}: {what} shows");
                motion::set_feel(nightsky_theme::Motion::Snap, true);
                let same = moments(&on) == moments(&plain);
                motion::set_feel(was.motion(), was.calm());
                assert!(same, "{id}: {what} shows in Calm");
            }
        }
    }

    /// Only a theme with something that never rests keeps drawing, and only
    /// while it's up.
    #[test]
    fn it_keeps_moving_only_where_the_theme_does() {
        for id in THEMES {
            let t = nightsky_theme::resolve_for(id, &[], nightsky_theme::Mode::Dark).0;
            let mut s = stage(id, true, None, file(), false, 0.5);
            s.model.point(0, 3);
            s.shot();
            until(&mut s, Crescent::settled);
            let moves = t.atmosphere != nightsky_theme::Atmosphere::None || t.veins || t.wobble;
            assert_eq!(s.c.lively(), moves, "{id}");
            let was = s.shot();
            s.c.step(0.4);
            assert_eq!(s.shot() != was, moves, "{id}");
            s.c.leave(true);
            assert!(!s.c.lively(), "{id}");
        }
    }

    /// Opening, a list, and closing, in frames of a 60 Hz screen, and what a
    /// frame costs.
    #[test]
    #[ignore = "draws to pictures for a look (needs NIGHTSKY_PREVIEW_DIR)"]
    fn the_crescent_opening_for_a_look() {
        let Some(dir) = strips::dir() else { return };
        let only = std::env::var("NIGHTSKY_THEME").unwrap_or_default();
        const FRAME: f32 = 1000.0 / 60.0;
        let scale = std::env::var("NIGHTSKY_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(0.75);
        for theme in THEMES.into_iter().filter(|t| only.is_empty() || only == *t) {
            let mut s = stage(theme, true, None, file(), false, scale);
            let mut frames = Vec::new();
            let mut costs = Vec::new();
            for n in 0..112 {
                match n {
                    17 => _ = s.model.point(0, 3),
                    27 => _ = s.model.point(0, 5),
                    35 => _ = s.model.open(0, false),
                    49 => _ = s.model.point(1, 1),
                    55 => _ = s.model.point(1, 3),
                    61 => s.c.leave(true),
                    80 => s = stage(theme, true, None, file(), false, scale),
                    100 => s.c.leave(false),
                    _ => {}
                }
                let began = std::time::Instant::now();
                if s.c.left.is_none() {
                    s.c.follow(s.off.gfx(), &s.model);
                }
                s.c.ready(s.off.gfx(), &s.model, &mut s.bitmaps);
                let Stage { off, c, model, bitmaps, .. } = &mut s;
                let pixels = off.render(|g| if c.gone() { g.begin() } else { c.paint(g, model, "File", bitmaps) }).unwrap();
                costs.push(began.elapsed().as_secs_f32() * 1000.0);
                frames.push(strips::Frame { pixels, ms: n as f32 * FRAME, mark: if c.settled() || c.gone() { strips::Mark::Still } else { strips::Mark::Moving } });
                s.c.step(FRAME / 1000.0);
            }
            let mut slow: Vec<_> = costs.iter().enumerate().skip(1).map(|(n, c)| (*c, n)).collect();
            slow.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!("{theme}: slowest (ms, frame) {:.1?}", &slow[..6]);
            let first = costs.remove(0);
            costs.sort_by(f32::total_cmp);
            println!("{theme}: first {first:.1} ms, then {:.2} in the middle and {:.2} at worst, with reading it back", costs[costs.len() / 2], costs.last().unwrap());
            strips::save(&dir, &format!("crescent-opening-{theme}.png"), &frames, s.size, 8, 112.0 * FRAME, 1, strips::backdrop(false));
        }
    }

    /// What the wheel wears, in every theme there is: four of them to a row,
    /// each opening, with an option just chosen, and firing.
    #[test]
    #[ignore = "draws to pictures for a look (needs NIGHTSKY_PREVIEW_DIR)"]
    fn every_theme_wears_its_own_for_a_look() {
        let Some(dir) = strips::dir() else { return };
        for (sheet, themes) in THEMES.chunks(6).enumerate() {
            let (mut frames, mut size) = (Vec::new(), (0, 0));
            for theme in themes {
                let mut s = stage(theme, true, None, file(), false, 1.0);
                for n in 0..=78 {
                    match n {
                        30 => _ = s.model.point(0, 2),
                        70 => _ = s.model.point(0, 3),
                        76 => s.c.leave(true),
                        _ => {}
                    }
                    if [4, 66, 72, 78].contains(&n) {
                        frames.push(strips::Frame { pixels: s.shot(), ms: n as f32, mark: strips::Mark::Moving });
                    } else if s.c.left.is_none() {
                        s.c.follow(s.off.gfx(), &s.model);
                    }
                    s.c.step(1.0 / 60.0);
                }
                size = s.size;
            }
            // Only the crescent: nothing is open beside it.
            let wide = 470;
            let frames: Vec<_> = frames.into_iter().map(|f| strips::Frame { pixels: strips::crop(&f.pixels, size.0, (0, 0, wide, size.1)), ..f }).collect();
            strips::save(&dir, &format!("crescent-worn-{sheet}.png"), &frames, (wide, size.1), 4, 78.0, 1, strips::backdrop(false));
        }
    }

    /// Every theme's own, at rest and with things chosen, on one sheet each.
    #[test]
    #[ignore = "draws to pictures for a look (needs NIGHTSKY_PREVIEW_DIR)"]
    fn the_crescent_for_a_look() {
        let Some(dir) = strips::dir() else { return };
        let all = [("graphite", true), ("washi", true), ("washi", false), ("mobile-suit", true), ("mobile-suit", false), ("neo-tokyo", true), ("sortie", true), ("arc", true), ("section", true), ("bridge", true), ("bridge", false)];
        let only = std::env::var("NIGHTSKY_THEME").unwrap_or_default();
        for (theme, dark) in all.into_iter().filter(|(t, _)| only.is_empty() || only == *t) {
            let mut frames = Vec::new();
            let mut size = (0, 0);
            // At rest; one chosen; a list; a long list; turned round; a drop.
            for (scene, left) in [(0, false), (1, false), (2, false), (3, false), (4, true), (5, false)] {
                let mut s = stage(theme, dark, None, if scene == 5 { drop() } else { file() }, left, 1.25);
                match scene {
                    1 => _ = s.model.point(0, 3),
                    2 | 4 => {
                        s.model.point(0, 5);
                        s.model.open(0, false);
                        s.model.point(1, 1);
                    }
                    3 => {
                        s.model.point(0, 6);
                        s.model.open(0, false);
                        s.model.point(1, 14);
                    }
                    _ => {}
                }
                s.c.follow(s.off.gfx(), &s.model);
                s.c.finish();
                size = s.size;
                frames.push(strips::Frame { pixels: s.shot(), ms: scene as f32, mark: strips::Mark::Still });
            }
            strips::save(&dir, &format!("crescent-{theme}{}.png", if dark { "" } else { "-day" }), &frames, size, 3, 5.0, 1, strips::backdrop(!dark));
        }
    }
}
