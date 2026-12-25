//! Editing a desktop: everything someone can do to it, by mouse, by keys or
//! from the side panel, with one history for all of them.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::board::{Board, Desktop, MAX_ZOOM, MIN_ZOOM, MOST};
use crate::kinds::kind;
use crate::options::{Align, Of, Own, PANEL, STYLE, option, preset, sane};
use crate::picture::Picture;
use crate::{Measure, Rect, clamp};

/// How many steps can be undone.
const STEPS: usize = 120;

/// One thing done to a desktop. Without an `id` it is for all widgets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Do {
    /// An option; `hold` while it's still being changed (a slider dragged).
    Set {
        id: Option<u64>,
        key: String,
        value: Value,
        #[serde(default)]
        hold: bool,
    },
    /// An option back to automatic; all of them without a `key`; "panel" for
    /// the whole background.
    Reset { id: Option<u64>, key: Option<String> },
    /// A ready-made background.
    Preset { id: Option<u64>, name: String },
    Zoom {
        id: u64,
        zoom: f32,
        #[serde(default)]
        hold: bool,
    },
    /// Another style, or another kind altogether.
    Kind { id: u64, kind: String },
    Add { kind: String, at: Option<(f32, f32)> },
    Remove { id: u64 },
    Twin { id: u64 },
    Lock { id: u64, on: bool },
    Behind { id: u64, on: bool },
    /// In front of the others, or behind them.
    Front { id: u64, on: bool },
    /// Project Night Sky finds its place, or it stays where it is.
    Auto { id: u64, on: bool },
    /// One of the nine spots.
    Spot { id: u64, col: u8, row: u8 },
    /// An exact place.
    At {
        id: u64,
        x: Option<f32>,
        y: Option<f32>,
        #[serde(default)]
        hold: bool,
    },
    /// By an arrow key.
    Nudge { id: u64, x: f32, y: f32 },
    /// A panel round what lies on it.
    Fit { id: u64 },
    /// Takes this widget's style, and puts it on another.
    Copy { id: u64 },
    Paste { id: u64 },
    /// This widget's style for all.
    Share { id: u64 },
    /// Makes one readable, or all.
    Fix { id: Option<u64> },
    Arrange,
    /// A ready-made desktop.
    Ready { name: String },
    Clear,
    Undo,
    Redo,
}

/// What came of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Done {
    /// Something changed that should be kept.
    pub changed: bool,
    /// The widget to choose now.
    pub choose: Option<u64>,
    /// Why nothing happened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no: Option<&'static str>,
}

/// Where a line was found to line up with, while something is dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Guides {
    pub x: Option<f32>,
    pub y: Option<f32>,
}

/// What the pointer holds.
struct Held {
    id: u64,
    from: (f32, f32),
    start: Rect,
    zoom: f32,
    /// Everything that comes along, and where from.
    kids: Vec<(u64, Rect)>,
    grip: Option<(i8, i8)>,
    moved: bool,
}

/// How far the pointer goes before a press becomes a drag.
const SLACK: f32 = 5.0;
/// How near lines pull.
const PULL: f32 = 10.0;

pub struct Editing {
    pub board: Board,
    history: Vec<Desktop>,
    at: usize,
    clip: Option<Own>,
    held: Option<Held>,
}

impl Editing {
    pub fn new(size: (f32, f32), picture: Arc<Picture>, keep_off: Vec<Rect>, desktop: &Desktop, m: &dyn Measure) -> Self {
        let mut board = Board::new(size, picture);
        board.keep_off = keep_off;
        board.bring(desktop, m);
        let mut e = Self { board, history: Vec::new(), at: 0, clip: None, held: None };
        e.forget();
        e
    }

    /// The history starts here.
    pub fn forget(&mut self) {
        self.history = vec![self.board.keep()];
        self.at = 0;
    }

    pub fn can_undo(&self) -> bool {
        self.at > 0
    }

    pub fn can_redo(&self) -> bool {
        self.at + 1 < self.history.len()
    }

    pub fn has_style(&self) -> bool {
        self.clip.is_some()
    }

    /// The corner or edge that's held, if something is held by one.
    pub fn grip(&self) -> Option<(i8, i8)> {
        self.held.as_ref().and_then(|h| h.grip)
    }

    pub fn holding(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.moved)
    }

    /// The desktop as it stands. Not while something is dragged.
    pub fn desktop(&self) -> &Desktop {
        &self.history[self.at]
    }

    /// Puts another desktop in place (a saved one, or a screen's own); this
    /// can be undone.
    pub fn load(&mut self, d: &Desktop, m: &dyn Measure) {
        self.board.bring(d, m);
        self.board.arrange(m);
        self.commit();
    }

    /// Something outside changed what is there (a wallpaper, the minute, a
    /// song): `f` brings the board up to date. It isn't a step to undo.
    pub fn outside(&mut self, f: impl FnOnce(&mut Board)) {
        // A hand on a widget outranks it; it is caught up with on letting go.
        f(&mut self.board);
        if !self.holding() {
            self.history[self.at] = self.board.keep();
        }
    }

    fn commit(&mut self) -> bool {
        let now = self.board.keep();
        if now == self.history[self.at] {
            return false;
        }
        self.history.truncate(self.at + 1);
        self.history.push(now);
        if self.history.len() > STEPS {
            self.history.remove(0);
        }
        self.at = self.history.len() - 1;
        true
    }

    fn step(&mut self, to: usize, m: &dyn Measure) -> Done {
        self.at = to;
        let d = self.history[to].clone();
        self.board.bring(&d, m);
        Done { changed: true, ..Done::default() }
    }

    /// Does one thing.
    pub fn act(&mut self, what: Do, m: &dyn Measure) -> Done {
        let no = |why| Done { no: Some(why), ..Done::default() };
        if !matches!(what, Do::Undo | Do::Redo | Do::Copy { .. }) {
            self.held = None;
        }
        let mut choose = None;
        // The widget it is about, if it is about one.
        let about = match &what {
            Do::Set { id, .. } | Do::Reset { id, .. } | Do::Preset { id, .. } | Do::Fix { id } => *id,
            Do::Zoom { id, .. } | Do::Kind { id, .. } | Do::Remove { id } | Do::Twin { id } | Do::Lock { id, .. } | Do::Behind { id, .. } | Do::Front { id, .. } | Do::Auto { id, .. } | Do::Spot { id, .. } | Do::At { id, .. } | Do::Nudge { id, .. } | Do::Fit { id } | Do::Copy { id } | Do::Paste { id } | Do::Share { id } => Some(*id),
            Do::Add { .. } | Do::Arrange | Do::Ready { .. } | Do::Clear | Do::Undo | Do::Redo => None,
        };
        let i = match about {
            Some(id) => match self.board.at(id) {
                Some(i) => {
                    choose = Some(id);
                    Some(i)
                }
                None => return no("That widget isn't there any more"),
            },
            None => None,
        };
        let b = &mut self.board;
        let held_fast = |b: &Board| i.is_some_and(|i| b.items[i].locked);
        let mut hold = false;
        match what {
            Do::Set { key, value, hold: h, .. } => {
                let Some(o) = option(&key).filter(|o| o.of == Of::Any || (o.of == Of::One) == i.is_some()) else { return no("No such option") };
                let Some(v) = sane(o.key, &value) else { return no("That isn't something it can be") };
                hold = h;
                Self::bag(b, i).insert(key.clone(), v);
                Self::touched(b, i, Some(&key), m);
            }
            Do::Reset { key: None, .. } => {
                match i {
                    Some(i) => {
                        b.items[i].own.clear();
                        b.items[i].zoom = 1.0;
                    }
                    None => b.shared.clear(),
                }
                Self::touched(b, i, None, m);
            }
            Do::Reset { key: Some(key), .. } => {
                let bag = Self::bag(b, i);
                if key == "panel" {
                    PANEL.iter().for_each(|k| drop(bag.remove(*k)));
                } else {
                    bag.remove(&key);
                }
                Self::touched(b, i, None, m);
            }
            Do::Preset { name, .. } => {
                let Some(p) = preset(&name) else { return no("No such background") };
                let shared = b.shared.clone();
                let bag = Self::bag(b, i);
                PANEL.iter().for_each(|k| drop(bag.remove(*k)));
                bag.extend(p);
                // Automatic for one, where all have a background: its own none.
                if i.is_some() {
                    for k in PANEL.iter().filter(|k| shared.contains_key(**k)) {
                        if !bag.contains_key(*k) {
                            bag.insert((*k).into(), crate::options::default(k));
                        }
                    }
                }
                Self::touched(b, i, None, m);
            }
            Do::Zoom { zoom, hold: h, .. } => {
                let Some(i) = i else { return Done::default() };
                if held_fast(b) {
                    return no("This widget is locked");
                }
                hold = h;
                Self::zoom(b, i, zoom, m);
                b.settle(m);
            }
            Do::Kind { kind: k, .. } => {
                let (Some(i), Some(k)) = (i, kind(&k)) else { return no("No such widget") };
                if k.is_panel() != b.items[i].is_panel() {
                    return no("A panel can't become another widget");
                }
                b.items[i].kind = k;
                b.sync(i, m);
                b.set.clear();
                b.settle(m);
            }
            Do::Add { kind: k, at } => {
                let Some(k) = kind(&k) else { return no("No such widget") };
                if b.items.len() >= MOST {
                    return no("The desktop is full");
                }
                let i = b.add(k, at.filter(|(x, y)| x.is_finite() && y.is_finite()), m);
                choose = Some(b.items[i].id);
            }
            Do::Remove { .. } => {
                let Some(i) = i else { return Done::default() };
                b.items.remove(i);
                b.set.clear();
                b.settle(m);
                choose = None;
            }
            Do::Twin { .. } => {
                let Some(i) = i else { return Done::default() };
                let kids = b.on(i);
                if b.items.len() + 1 + kids.len() > MOST {
                    return no("The desktop is full");
                }
                choose = Some(Self::twin(b, i, &kids, m));
            }
            Do::Lock { on, .. } => {
                if let Some(i) = i {
                    b.items[i].locked = on;
                }
            }
            Do::Behind { on, .. } => {
                if let Some(i) = i {
                    b.items[i].behind = on;
                    b.colour();
                }
            }
            Do::Front { on, .. } => {
                if let Some(i) = i {
                    let o = b.items.remove(i);
                    if on { b.items.push(o) } else { b.items.insert(0, o) }
                    b.stack();
                    b.colour();
                }
            }
            Do::Auto { on, .. } => {
                let Some(i) = i else { return Done::default() };
                if held_fast(b) {
                    return no("This widget is locked");
                }
                b.mine(i);
                if on {
                    b.items[i].auto = true;
                    b.calm(i);
                    b.colour();
                }
            }
            Do::Spot { col, row, .. } => {
                let Some(i) = i else { return Done::default() };
                if held_fast(b) {
                    return no("This widget is locked");
                }
                let kids = b.on(i);
                let was = b.items[i].rect;
                b.mine(i);
                b.items[i].side = [Align::Left, Align::Centre, Align::Right][usize::from(col.min(2))];
                b.measure(i, m);
                let g = b.setting().margin;
                let at = |s: u8, all: f32, len: f32| [g, (all - len) / 2.0, all - g - len][usize::from(s.min(2))];
                let size = b.size;
                let r = &mut b.items[i].rect;
                (r.x, r.y) = (at(col, size.0, r.w), at(row, size.1, r.h));
                b.hold(i);
                let now = b.items[i].rect;
                b.carry(&kids, now.x - was.x, now.y - was.y);
                b.settle(m);
            }
            Do::At { x, y, hold: h, .. } => {
                let Some(i) = i else { return Done::default() };
                if held_fast(b) {
                    return no("This widget is locked");
                }
                hold = h;
                let r = b.items[i].rect;
                let ok = |v: Option<f32>, d: f32| v.filter(|v| v.is_finite()).unwrap_or(d);
                Self::go(b, i, ok(x, r.x), ok(y, r.y));
                b.settle(m);
            }
            Do::Nudge { x, y, .. } => {
                let Some(i) = i else { return Done::default() };
                if held_fast(b) {
                    return no("This widget is locked");
                }
                if !(x.is_finite() && y.is_finite()) {
                    return Done::default();
                }
                let r = b.items[i].rect;
                Self::go(b, i, r.x + x, r.y + y);
                b.settle(m);
            }
            Do::Fit { .. } => {
                let Some(i) = i else { return Done::default() };
                let kids = b.on(i);
                if kids.is_empty() {
                    return no("Nothing is on this panel yet");
                }
                Self::fit(b, i, &kids, m);
                b.settle(m);
            }
            Do::Copy { .. } => {
                if let Some(i) = i {
                    // As it looks, whether chosen here or for all.
                    let o = &b.items[i].own;
                    self.clip = Some(STYLE.iter().filter_map(|k| Some(((*k).to_string(), o.get(*k).or_else(|| b.shared.get(*k))?.clone()))).collect());
                }
                return Done { choose, ..Done::default() };
            }
            Do::Paste { .. } => {
                let (Some(i), Some(clip)) = (i, self.clip.clone()) else { return no("No style copied yet") };
                b.wear(i, &clip);
                b.sync(i, m);
                b.settle(m);
            }
            Do::Share { .. } => {
                let Some(i) = i else { return Done::default() };
                let mine: Own = b.items[i].own.iter().filter(|(k, _)| option(k).is_some_and(|o| o.of == Of::Any)).map(|(k, v)| (k.clone(), v.clone())).collect();
                for k in mine.keys() {
                    b.items.iter_mut().for_each(|o| drop(o.own.remove(k)));
                }
                b.shared.extend(mine);
                b.sync_all(m);
                b.settle(m);
            }
            Do::Fix { .. } => {
                let ids = i.map_or_else(|| b.trouble(), |i| vec![b.items[i].id]);
                for id in ids {
                    let Some(i) = b.at(id) else { continue };
                    if b.items[i].faint() {
                        b.items[i].own.insert("hot".into(), "auto".into());
                    }
                    b.readable(i, m);
                }
                b.colour();
            }
            Do::Arrange => {
                for o in b.items.iter_mut().filter(|o| !o.locked && !o.is_panel()) {
                    o.auto = true;
                }
                b.arrange(m);
            }
            Do::Ready { name } => {
                if !b.ready(&name, m) {
                    return no("No such desktop");
                }
            }
            Do::Clear => {
                b.items.clear();
                b.groups.clear();
                b.set.clear();
            }
            Do::Undo => return if self.at > 0 { self.step(self.at - 1, m) } else { no("Nothing to undo") },
            Do::Redo => return if self.can_redo() { self.step(self.at + 1, m) } else { no("Nothing to redo") },
        }
        let changed = !hold && self.commit();
        Done { changed, choose, no: None }
    }

    /// The options an action changes: one widget's, or those for all.
    fn bag(b: &mut Board, i: Option<usize>) -> &mut Own {
        match i {
            Some(i) => &mut b.items[i].own,
            None => &mut b.shared,
        }
    }

    /// Options changed: what they are about is measured and settled.
    fn touched(b: &mut Board, i: Option<usize>, key: Option<&str>, m: &dyn Measure) {
        match i {
            Some(i) => b.sync(i, m),
            None => b.sync_all(m),
        }
        // Colours alone move nothing.
        if key.is_some_and(|k| matches!(k, "ink" | "hot" | "strength" | "clear" | "fill" | "fill2" | "blur" | "angle" | "shadow" | "shadow_soft" | "shadow_far" | "border_colour" | "to" | "snap")) { b.colour() } else { b.settle(m) }
    }

    /// A new size about its own middle.
    fn zoom(b: &mut Board, i: usize, zoom: f32, m: &dyn Measure) {
        if !zoom.is_finite() {
            return;
        }
        let was = b.items[i].rect;
        b.items[i].zoom = clamp(zoom, MIN_ZOOM, MAX_ZOOM);
        b.measure(i, m);
        let r = &mut b.items[i].rect;
        (r.x, r.y) = (was.x + (was.w - r.w) / 2.0, was.y + (was.h - r.h) / 2.0);
        b.hold(i);
        if b.items[i].zoom != 1.0 {
            b.set.clear();
        }
    }

    /// Someone moves it, and what lies on it comes along.
    fn go(b: &mut Board, i: usize, x: f32, y: f32) {
        let kids = b.on(i);
        let was = b.items[i].rect;
        b.mine(i);
        (b.items[i].rect.x, b.items[i].rect.y) = (x, y);
        b.hold(i);
        let now = b.items[i].rect;
        b.carry(&kids, now.x - was.x, now.y - was.y);
    }

    fn twin(b: &mut Board, i: usize, kids: &[usize], m: &dyn Measure) -> u64 {
        let from = b.items[i].rect;
        let copy = |b: &mut Board, i: usize, auto: bool| {
            let (kind, zoom, own, behind, side) = {
                let o = &b.items[i];
                (o.kind, o.zoom, o.own.clone(), o.behind, o.side)
            };
            let n = b.make(kind, m);
            let o = &mut b.items[n];
            (o.zoom, o.own, o.behind, o.side, o.auto) = (zoom, own, behind, side, auto);
            b.measure(n, m);
            n
        };
        let n = copy(b, i, !b.items[i].is_panel());
        b.calm(n);
        let to = b.items[n].rect;
        for k in kids {
            let r = b.items[*k].rect;
            let c = copy(b, *k, false);
            (b.items[c].rect.x, b.items[c].rect.y) = (to.x + r.x - from.x, to.y + r.y - from.y);
            b.hold(c);
        }
        b.set.clear();
        let id = b.items[n].id;
        b.stack();
        b.colour();
        id
    }

    fn fit(b: &mut Board, i: usize, kids: &[usize], m: &dyn Measure) {
        let pad = 36.0;
        let all = kids.iter().map(|k| b.items[*k].rect).reduce(|a, r| {
            let (x, y) = (a.x.min(r.x), a.y.min(r.y));
            Rect::new(x, y, a.right().max(r.right()) - x, a.bottom().max(r.bottom()) - y)
        });
        let Some(all) = all.map(|r| r.grown(pad)) else { return };
        let (x, y) = (all.x.max(crate::board::EDGE), all.y.max(crate::board::EDGE));
        let (w, h) = (all.right().min(b.size.0 - crate::board::EDGE) - x, all.bottom().min(b.size.1 - crate::board::EDGE) - y);
        let u = b.unit(i);
        b.mine(i);
        b.items[i].own.remove("tilt");
        Self::shape(b, i, w / u, h / u, m);
        (b.items[i].rect.x, b.items[i].rect.y) = (x, y);
        b.hold(i);
    }

    /// A panel's own size.
    fn shape(b: &mut Board, i: usize, w: f32, h: f32, m: &dyn Measure) {
        for (k, v) in [("width", w), ("height", h)] {
            if let Some(v) = sane(k, &serde_json::json!(v.round())) {
                b.items[i].own.insert(k.into(), v);
            }
        }
        b.measure(i, m);
    }

    // By the pointer, in scene units.

    /// The widget at a point: the topmost, with a little room round it.
    pub fn under(&self, x: f32, y: f32) -> Option<u64> {
        self.board.items.iter().rev().find(|o| o.rect.holds((x, y))).or_else(|| self.board.items.iter().rev().find(|o| !o.is_panel() && o.rect.grown(10.0).holds((x, y)))).map(|o| o.id)
    }

    /// Takes hold of a widget: by its middle, or by a corner or an edge
    /// (`grip`: -1, 0 or 1 across and down).
    pub fn grab(&mut self, id: u64, grip: Option<(i8, i8)>, x: f32, y: f32) {
        let Some(i) = self.board.at(id) else { return };
        let b = &self.board;
        let kids = if grip.is_none() { b.on(i).into_iter().map(|k| (b.items[k].id, b.items[k].rect)).collect() } else { Vec::new() };
        self.held = Some(Held { id, from: (x, y), start: b.items[i].rect, zoom: b.items[i].zoom, kids, grip: grip.filter(|g| *g != (0, 0)), moved: false });
    }

    /// The pointer went to a point; `free` keeps lines from pulling.
    pub fn drag(&mut self, x: f32, y: f32, free: bool, m: &dyn Measure) -> Guides {
        let Some(mut h) = self.held.take() else { return Guides::default() };
        let b = &mut self.board;
        let Some(i) = b.at(h.id) else { return Guides::default() };
        let (dx, dy) = (x - h.from.0, y - h.from.1);
        let mut guides = Guides::default();
        if !(b.items[i].locked || (!h.moved && dx.hypot(dy) < SLACK)) {
            h.moved = true;
            match h.grip {
                Some(g) => Self::stretch(b, i, &h, g, (dx, dy), m),
                None => guides = Self::shift(b, i, &h, (dx, dy), free),
            }
        }
        self.held = Some(h);
        guides
    }

    fn shift(b: &mut Board, i: usize, h: &Held, d: (f32, f32), free: bool) -> Guides {
        b.mine(i);
        let mut g = Guides::default();
        let (mut x, mut y) = (h.start.x + d.0, h.start.y + d.1);
        let r = b.items[i].rect;
        if b.setting().snap && !free {
            let (sw, sh) = b.size;
            let gap = b.setting().margin;
            let (mut xs, mut ys) = (vec![gap, sw / 2.0, sw - gap], vec![gap, sh / 2.0, sh - gap]);
            for o in b.items.iter().filter(|o| o.id != h.id && !h.kids.iter().any(|k| k.0 == o.id)) {
                xs.extend([o.rect.x, o.rect.centre().0, o.rect.right()]);
                ys.extend([o.rect.y, o.rect.centre().1, o.rect.bottom()]);
            }
            if let Some((by, line)) = pull(x, r.w, &xs) {
                x += by;
                g.x = Some(line);
            }
            if let Some((by, line)) = pull(y, r.h, &ys) {
                y += by;
                g.y = Some(line);
            }
        }
        (b.items[i].rect.x, b.items[i].rect.y) = (x, y);
        b.hold(i);
        let now = b.items[i].rect;
        // At the screen's edge it doesn't line up after all.
        if (now.x - x).abs() > 1.0 {
            g.x = None;
        }
        if (now.y - y).abs() > 1.0 {
            g.y = None;
        }
        for (id, was) in &h.kids {
            if let Some(k) = b.at(*id) {
                (b.items[k].rect.x, b.items[k].rect.y) = (was.x + now.x - h.start.x, was.y + now.y - h.start.y);
                b.hold(k);
            }
        }
        b.dress(i);
        for (id, _) in &h.kids {
            if let Some(k) = b.at(*id) {
                b.dress(k);
            }
        }
        g
    }

    /// By a corner a widget grows whole; a panel takes any shape, also by an
    /// edge. The opposite corner stays where it is.
    fn stretch(b: &mut Board, i: usize, h: &Held, (gx, gy): (i8, i8), d: (f32, f32), m: &dyn Measure) {
        let s = h.start;
        let (sx, sy) = (f32::from(gx), f32::from(gy));
        // The corner or edge that stays.
        let ax = if gx >= 0 { s.x } else { s.right() };
        let ay = if gy >= 0 { s.y } else { s.bottom() };
        let edge = crate::board::EDGE;
        let most = |s: f32, a: f32, all: f32| if s >= 0.0 { all - a - edge } else { a - edge };
        let (mx, my) = (most(sx, ax, b.size.0), most(sy, ay, b.size.1));
        if b.items[i].is_panel() {
            let u = b.unit(i);
            let w = if gx == 0 { s.w } else { clamp(s.w + d.0 * sx, 50.0, mx) };
            let t = if gy == 0 { s.h } else { clamp(s.h + d.1 * sy, 40.0, my) };
            b.mine(i);
            Self::shape(b, i, w / u, t / u, m);
        } else {
            let k = match (gx, gy) {
                (0, _) => (s.h + d.1 * sy) / s.h,
                (_, 0) => (s.w + d.0 * sx) / s.w,
                _ => ((s.w + d.0 * sx) / s.w).max((s.h + d.1 * sy) / s.h),
            };
            b.mine(i);
            b.items[i].zoom = clamp(h.zoom * k.max(0.05), MIN_ZOOM, MAX_ZOOM);
            b.measure(i, m);
            let r = b.items[i].rect;
            let f = (mx / r.w).min(my / r.h).min(1.0);
            if f < 1.0 {
                b.items[i].zoom *= f;
                b.measure(i, m);
            }
        }
        let r = &mut b.items[i].rect;
        r.x = if gx > 0 { ax } else if gx < 0 { ax - r.w } else { s.x + (s.w - r.w) / 2.0 };
        r.y = if gy > 0 { ay } else if gy < 0 { ay - r.h } else { s.y + (s.h - r.h) / 2.0 };
        b.hold(i);
        b.dress(i);
    }

    /// Lets go: whether something was moved, which is then kept.
    pub fn drop(&mut self, m: &dyn Measure) -> bool {
        let moved = self.held.take().is_some_and(|h| h.moved);
        if moved {
            self.board.settle(m);
            self.commit();
        }
        moved
    }

    /// Lets go and puts everything back.
    pub fn cancel(&mut self, m: &dyn Measure) {
        if self.held.take().is_some_and(|h| h.moved) {
            let d = self.history[self.at].clone();
            self.board.bring(&d, m);
        }
    }
}

/// How far an edge or the middle of something `len` long at `v` is from the
/// nearest line, and that line.
fn pull(v: f32, len: f32, lines: &[f32]) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    for part in [0.0, len / 2.0, len] {
        for l in lines {
            let d = l - part - v;
            if d.abs() < PULL && best.is_none_or(|b| d.abs() < b.0.abs() - 0.5) {
                best = Some((d, *l));
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::{KINDS, Kind, PANEL as BOARD, READY};
    use crate::options::{Look, OPTIONS, PRESETS};
    use crate::picture::{COLS, ROWS};
    use serde_json::json;

    /// Text as wide as a font's name, weight and length make it.
    pub struct Rough;
    impl Measure for Rough {
        fn natural(&self, k: &'static Kind, l: &Look) -> (f32, f32) {
            let n = k.id.len() as f32;
            (n * (0.9 + l.weight / 2000.0 + l.spacing) * if l.caps { 1.2 } else { 1.0 } + if l.seconds { 2.0 } else { 0.0 }, 1.5 + n % 5.0 + l.note.lines().count() as f32)
        }
    }

    /// A small random source, the same each run.
    pub struct Dice(pub u64);
    impl Dice {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn up_to(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
        fn part(&mut self) -> f32 {
            (self.next() % 10_000) as f32 / 10_000.0
        }
    }

    fn picture(front: bool, seed: usize) -> Arc<Picture> {
        let p = Picture::read(&format!("p{seed}{front}"), (0..COLS * ROWS).map(|i| {
            let (x, y) = (i % COLS, i / COLS);
            let n = if y > 60 { ((x * 31 + y * 17 + seed * 7) % 90) as f32 } else { 0.0 };
            [20.0 + (seed * 60 % 200) as f32 + n, 30.0 + y as f32, 70.0 + n]
        }).collect());
        let mask: Vec<f32> = (0..COLS * ROWS).map(|i| f32::from(u8::from(i / COLS > 70))).collect();
        Arc::new(if front { p.with_front(&mask, COLS, ROWS) } else { p })
    }

    fn start(size: (f32, f32)) -> Editing {
        Editing::new(size, picture(false, 1), Vec::new(), &crate::file::first(), &Rough)
    }

    fn sound(e: &Editing, why: &str) {
        let (w, h) = e.board.size;
        for o in &e.board.items {
            let r = o.rect;
            assert!([r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()), "{why}: {r:?}");
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= w + 1.0 && r.bottom() <= h + 1.0, "{why}: {} at {r:?}", o.kind.id);
            assert!(o.tone.is_some(), "{why}: no colours");
        }
        let ids: std::collections::BTreeSet<u64> = e.board.items.iter().map(|o| o.id).collect();
        assert_eq!(ids.len(), e.board.items.len(), "{why}: an id twice");
        let first = e.board.items.iter().position(|o| !o.is_panel()).unwrap_or(e.board.items.len());
        assert!(e.board.items[first..].iter().all(|o| !o.is_panel()), "{why}: a panel over a widget");
    }

    /// The same desktop, named by the first widget that isn't.
    fn same(a: &Desktop, b: &Desktop, why: &str) {
        for (x, y) in a.items.iter().zip(&b.items) {
            assert_eq!(x, y, "{why}");
        }
        assert_eq!(a, b, "{why}");
    }

    fn some(d: &mut Dice, e: &Editing) -> Option<u64> {
        (!e.board.items.is_empty()).then(|| e.board.items[d.up_to(e.board.items.len())].id)
    }

    fn value(d: &mut Dice, key: &str) -> Value {
        use crate::options::May;
        match option(key).unwrap().may {
            May::Number(a, b) => json!(a + (b - a) * d.part()),
            May::Yes => json!(d.up_to(2) == 0),
            May::One(l) => json!(l[d.up_to(l.len())]),
            May::Colour(l) => if d.up_to(3) == 0 { json!(format!("#{:06x}", d.next() & 0xFF_FFFF)) } else { json!(l[d.up_to(l.len())]) },
            May::Font => json!(crate::options::FACES[d.up_to(6)]),
            May::Corners => json!([d.up_to(80), 0, d.up_to(80), 5]),
            May::List => json!([["one", true], ["two", false]]),
            May::Date => json!("2027-03-09"),
            May::Parts => json!(["CPU"]),
            May::Text(_) => json!("line\nline"),
        }
    }

    fn one(d: &mut Dice, e: &Editing) -> Do {
        let id = some(d, e);
        let one = id.unwrap_or(999);
        match d.up_to(26) {
            0..=2 => Do::Add { kind: KINDS[d.up_to(KINDS.len())].id.into(), at: (d.up_to(2) == 0).then(|| (d.part() * 1700.0, d.part() * 1100.0)) },
            3 => Do::Add { kind: BOARD.into(), at: Some((d.part() * 1600.0, d.part() * 1000.0)) },
            4..=8 => {
                let o = &OPTIONS[d.up_to(OPTIONS.len())];
                let value = value(d, o.key);
                Do::Set { id: (o.of == Of::One || (o.of == Of::Any && d.up_to(3) > 0)).then_some(one), key: o.key.into(), value, hold: d.up_to(4) == 0 }
            }
            9 => Do::Reset { id: (d.up_to(2) == 0).then_some(one), key: (d.up_to(2) == 0).then(|| OPTIONS[d.up_to(OPTIONS.len())].key.into()) },
            10 => Do::Preset { id: (d.up_to(3) > 0).then_some(one), name: PRESETS[d.up_to(PRESETS.len())].into() },
            11 | 12 => Do::Zoom { id: one, zoom: 0.2 + d.part() * 7.0, hold: false },
            13 => Do::Kind { id: one, kind: KINDS[d.up_to(KINDS.len())].id.into() },
            14 => Do::Remove { id: one },
            15 => Do::Twin { id: one },
            16 => Do::Lock { id: one, on: d.up_to(4) == 0 },
            17 => Do::Behind { id: one, on: d.up_to(2) == 0 },
            18 => Do::Front { id: one, on: d.up_to(2) == 0 },
            19 => Do::Auto { id: one, on: d.up_to(2) == 0 },
            20 => Do::Spot { id: one, col: d.up_to(3) as u8, row: d.up_to(3) as u8 },
            21 => Do::Nudge { id: one, x: d.part() * 80.0 - 40.0, y: d.part() * 80.0 - 40.0 },
            22 => Do::Fit { id: one },
            23 => [Do::Copy { id: one }, Do::Paste { id: one }, Do::Share { id: one }, Do::Fix { id: None }][d.up_to(4)].clone(),
            24 => if d.up_to(3) == 0 { Do::Ready { name: READY[d.up_to(READY.len())].0.into() } } else { Do::Arrange },
            _ => if d.up_to(12) == 0 { Do::Clear } else { Do::Undo },
        }
    }

    /// Any run of edits, by every means there is: nothing leaves the screen,
    /// and undoing them all and doing them again lands exactly.
    fn edits_and_back(seed: u64, size: (f32, f32)) {
        let mut d = Dice(seed);
        let mut e = start(size);
        for n in 0..1000 {
            let why;
            if d.up_to(4) == 0 {
                let Some(id) = some(&mut d, &e) else { continue };
                let r = e.board.item(id).unwrap().rect;
                let grip = (d.up_to(2) == 0).then(|| (d.up_to(3) as i8 - 1, d.up_to(3) as i8 - 1));
                why = format!("{seed}/{n} drag {id} {grip:?}");
                e.grab(id, grip, r.x + 3.0, r.y + 3.0);
                for _ in 0..3 {
                    e.drag(d.part() * size.0, d.part() * size.1, d.up_to(3) == 0, &Rough);
                }
                if d.up_to(5) == 0 { e.cancel(&Rough) } else { let _ = e.drop(&Rough); }
            } else {
                let what = one(&mut d, &e);
                why = format!("{seed}/{n} {what:?}");
                e.act(what, &Rough);
            }
            if d.up_to(60) == 0 {
                let p = picture(d.up_to(2) == 0, d.up_to(9));
                e.outside(|b| b.paper(p, &Rough));
            }
            sound(&e, &why);
            // What is kept comes back as it is.
            let kept = e.board.keep();
            let text = serde_json::to_string(&kept).unwrap();
            assert_eq!(serde_json::from_str::<Desktop>(&text).unwrap(), kept, "{why}");
        }
        // Let go of anything a held slider left unfinished.
        e.act(Do::Arrange, &Rough);
        let last = e.board.keep();
        let mut seen = vec![last.clone()];
        while e.can_undo() {
            e.act(Do::Undo, &Rough);
            same(&e.board.keep(), e.desktop(), &format!("{seed}: undoing to {}", e.at));
            seen.push(e.board.keep());
        }
        while e.can_redo() {
            e.act(Do::Redo, &Rough);
            seen.pop();
            assert_eq!(Some(&e.board.keep()), seen.last(), "{seed}: doing it again");
        }
        assert_eq!(e.board.keep(), last);
    }

    // One screen each, side by side.
    #[test]
    fn a_thousand_edits_and_back_on_a_laptop() {
        edits_and_back(7, (1600.0, 1000.0));
    }

    #[test]
    fn a_thousand_edits_and_back_on_a_wide_screen() {
        edits_and_back(99, (1777.8, 1000.0));
    }

    #[test]
    fn a_thousand_edits_and_back_on_a_screen_on_its_side() {
        edits_and_back(12345, (1600.0, 2844.0));
    }

    #[test]
    fn a_thousand_edits_and_back_on_a_very_wide_screen() {
        edits_and_back(4242, (2389.0, 1000.0));
    }

    #[test]
    fn a_drag_lines_up_unless_told_not_to_and_a_locked_one_stays() {
        let mut e = start((1600.0, 1000.0));
        let a = e.act(Do::Add { kind: "clock/plain".into(), at: Some((800.0, 500.0)) }, &Rough).choose.unwrap();
        let r = e.board.item(a).unwrap().rect;
        e.grab(a, None, r.x + 5.0, r.y + 5.0);
        // Near the left margin of 84.
        let g = e.drag(84.0 + 5.0 + 6.0, r.y + 5.0, false, &Rough);
        assert_eq!((g.x, e.board.item(a).unwrap().rect.x), (Some(84.0), 84.0));
        let g = e.drag(84.0 + 5.0 + 6.0, r.y + 5.0, true, &Rough);
        assert_eq!((g.x, e.board.item(a).unwrap().rect.x), (None, 90.0));
        assert!(e.drop(&Rough));
        e.act(Do::Lock { id: a, on: true }, &Rough);
        e.grab(a, None, 95.0, r.y + 5.0);
        e.drag(700.0, 700.0, true, &Rough);
        assert!(!e.drop(&Rough));
        assert_eq!(e.board.item(a).unwrap().rect.x, 90.0);
        assert!(e.act(Do::Nudge { id: a, x: 4.0, y: 0.0 }, &Rough).no.is_some());
    }

    #[test]
    fn a_panel_carries_what_lies_on_it() {
        let mut e = Editing::new((1600.0, 1000.0), picture(false, 1), Vec::new(), &Desktop::default(), &Rough);
        let p = e.act(Do::Add { kind: BOARD.into(), at: Some((600.0, 400.0)) }, &Rough).choose.unwrap();
        let w = e.act(Do::Add { kind: "clock/plain".into(), at: Some((600.0, 400.0)) }, &Rough).choose.unwrap();
        let (a, b) = (e.board.item(p).unwrap().rect, e.board.item(w).unwrap().rect);
        e.act(Do::Nudge { id: p, x: 40.0, y: -20.0 }, &Rough);
        let (a2, b2) = (e.board.item(p).unwrap().rect, e.board.item(w).unwrap().rect);
        assert_eq!((a2.x - a.x, a2.y - a.y, b2.x - b.x, b2.y - b.y), (40.0, -20.0, 40.0, -20.0));
        e.act(Do::Fit { id: p }, &Rough);
        let (a, b) = (e.board.item(p).unwrap().rect, e.board.item(w).unwrap().rect);
        assert!((b.x - a.x - 36.0).abs() <= 1.0 && (a.bottom() - b.bottom() - 36.0).abs() <= 1.0, "{a:?} round {b:?}");
        let n = e.act(Do::Twin { id: p }, &Rough).choose.unwrap();
        assert_eq!(e.board.items.len(), 4, "the copy has a clock of its own");
        assert_eq!(e.board.on(e.board.at(n).unwrap()).len(), 1);
    }

    #[test]
    fn making_it_readable_does() {
        for p in 0..8 {
            let mut e = Editing::new((1600.0, 1000.0), picture(false, p), Vec::new(), &Desktop::default(), &Rough);
            let own = [json!({"clear": 0.9}), json!({"ink": "#404040"}), json!({"back": "solid", "fill": "#808080", "ink": "#777777", "clear": 0.8}), json!({"hot": "#454545", "clear": 0.6, "back": "none"})];
            for (n, o) in own.iter().enumerate() {
                let id = e.act(Do::Add { kind: "clock/line".into(), at: Some((300.0 + 300.0 * n as f32, 800.0)) }, &Rough).choose.unwrap();
                for (k, v) in o.as_object().unwrap() {
                    e.act(Do::Set { id: Some(id), key: k.clone(), value: v.clone(), hold: false }, &Rough);
                }
                e.act(Do::Fix { id: Some(id) }, &Rough);
                let i = e.board.item(id).unwrap();
                assert!(i.contrast() >= 3.0 && !i.faint(), "{p}/{n}: {} {:?}", i.contrast(), i.own);
            }
            assert!(e.board.trouble().is_empty());
        }
    }

    #[test]
    fn automatic_widgets_never_cover_one_another_or_what_is_kept_clear() {
        for front in [false, true] {
            for (name, _) in READY {
                let dock = Rect::new(500.0, 930.0, 600.0, 70.0);
                let mut e = Editing::new((1600.0, 1000.0), picture(front, 3), vec![dock], &Desktop::default(), &Rough);
                e.act(Do::Ready { name: (*name).into() }, &Rough);
                let b = &e.board;
                for (i, o) in b.items.iter().enumerate() {
                    assert!(o.behind || !o.rect.hits(&dock, 0.0), "{name}: {} on the dock", o.kind.id);
                    assert!(b.items[i + 1..].iter().all(|q| o.behind || q.behind || !o.rect.hits(&q.rect, 0.0)), "{name}: {} covered", o.kind.id);
                }
            }
        }
    }

    #[test]
    fn a_minute_later_is_not_a_step_to_undo() {
        let mut e = start((1600.0, 1000.0));
        e.act(Do::Add { kind: "clock/plain".into(), at: Some((800.0, 500.0)) }, &Rough);
        struct Wide;
        impl Measure for Wide {
            fn natural(&self, _: &'static Kind, _: &Look) -> (f32, f32) {
                (14.0, 5.0)
            }
        }
        e.outside(|b| b.refresh(|_| true, &Wide));
        assert!(e.can_undo() && !e.can_redo());
        let now = e.board.keep();
        assert!(!e.act(Do::Lock { id: 2, on: false }, &Wide).changed, "nothing done, nothing kept");
        assert_eq!(e.board.keep(), now);
    }

    #[test]
    fn actions_read_from_the_side_panel() {
        let d: Do = serde_json::from_value(json!({"do": "set", "id": 3, "key": "tilt", "value": 5})).unwrap();
        assert_eq!(d, Do::Set { id: Some(3), key: "tilt".into(), value: json!(5), hold: false });
        assert_eq!(serde_json::from_value::<Do>(json!({"do": "arrange"})).unwrap(), Do::Arrange);
        assert!(serde_json::from_value::<Do>(json!({"do": "explode"})).is_err());
    }
}
