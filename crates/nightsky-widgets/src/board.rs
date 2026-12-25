//! One screen's desktop: its widgets, what they share, and how a change to
//! one is felt by the others.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::kinds::{Kind, PANEL, kind};
use crate::options::{Align, Look, Own, STYLE, Shared, tidy};
use crate::picture::Picture;
use crate::tone::{self, Tone};
use crate::{EM, Measure, Rect, clamp};

pub const MIN_ZOOM: f32 = 0.35;
pub const MAX_ZOOM: f32 = 6.0;
/// Nothing is put nearer to the screen's edge than this.
pub const EDGE: f32 = 6.0;
/// As many widgets as a desktop may hold.
pub const MOST: usize = 80;

/// A group of a ready-made desktop: where it goes, and where it went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub zone: String,
    pub side: Align,
    /// `t`, `m` or `b`.
    pub level: char,
    pub behind: bool,
}

/// A widget as it is kept: only what someone chose, and a place that means
/// the same on any screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub id: u64,
    pub kind: String,
    pub zoom: f32,
    /// The options changed for this one.
    pub own: Own,
    /// Project Night Sky finds its place.
    pub auto: bool,
    pub behind: bool,
    pub locked: bool,
    pub side: Align,
    pub group: Option<String>,
    /// The nearest of nine spots: 0 to 2 across, 0 to 2 down.
    pub spot: (u8, u8),
    /// From there, in the scene.
    pub off: (f32, f32),
}

impl Default for Kept {
    fn default() -> Self {
        Self { id: 0, kind: String::new(), zoom: 1.0, own: Own::new(), auto: true, behind: false, locked: false, side: Align::Left, group: None, spot: (0, 0), off: (0.0, 0.0) }
    }
}

/// A desktop as it is kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    pub items: Vec<Kept>,
    /// The options changed for all.
    pub shared: Own,
    pub groups: BTreeMap<String, Group>,
    /// The ready-made or saved desktop it is, untouched.
    pub set: String,
}

/// A widget on the screen.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: u64,
    pub kind: &'static Kind,
    pub zoom: f32,
    pub own: Own,
    pub auto: bool,
    pub behind: bool,
    pub locked: bool,
    pub side: Align,
    pub group: Option<String>,
    /// Every option as it stands.
    pub look: Look,
    /// All of it, as it lies on the screen, a tilt included.
    pub rect: Rect,
    /// Before the tilt: the content and the space round it.
    pub inner: (f32, f32),
    /// The space round the content.
    pub pad: (f32, f32),
    /// The content's size in ems.
    pub natural: (f32, f32),
    pub tone: Option<Tone>,
}

impl Item {
    /// Which edge its lines hang from.
    pub fn align(&self) -> Align {
        self.look.align.unwrap_or(self.side)
    }

    pub fn is_panel(&self) -> bool {
        self.kind.is_panel()
    }

    /// The untilted box, about the same centre.
    pub fn upright(&self) -> Rect {
        let (cx, cy) = self.rect.centre();
        Rect::new(cx - self.inner.0 / 2.0, cy - self.inner.1 / 2.0, self.inner.0, self.inner.1)
    }

    pub fn contrast(&self) -> f32 {
        self.tone.as_ref().map_or(21.0, |t| t.contrast)
    }

    /// Its highlight, of someone's choosing, can't be seen here.
    pub fn faint(&self) -> bool {
        self.kind.hot && self.tone.as_ref().and_then(|t| t.hot_contrast).is_some_and(|c| c < 1.7)
    }
}

pub struct Board {
    /// The scene's size.
    pub size: (f32, f32),
    pub picture: Arc<Picture>,
    /// Back to front; panels lie under everything else.
    pub items: Vec<Item>,
    pub shared: Own,
    pub groups: BTreeMap<String, Group>,
    pub set: String,
    /// Where nothing is put of its own accord: the dock, the island.
    pub keep_off: Vec<Rect>,
    /// The lightest and darkest of pictures panels are filled with, by path.
    pub fills: BTreeMap<String, tone::Own>,
    /// Text on the desktop is light.
    pub(crate) light: bool,
    next: u64,
}

impl Board {
    pub fn new(size: (f32, f32), picture: Arc<Picture>) -> Self {
        Self { size, picture, items: Vec::new(), shared: Own::new(), groups: BTreeMap::new(), set: String::new(), keep_off: Vec::new(), fills: BTreeMap::new(), light: true, next: 1 }
    }

    pub fn setting(&self) -> Shared {
        Shared::of(&self.shared)
    }

    pub fn at(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|o| o.id == id)
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|o| o.id == id)
    }

    /// Scene units to one em of this widget.
    pub fn em(&self, i: usize) -> f32 {
        EM * self.unit(i)
    }

    /// Its size against the design's.
    pub fn unit(&self, i: usize) -> f32 {
        self.items[i].zoom * self.setting().size
    }

    // Keeping and bringing back.

    pub fn keep(&self) -> Desktop {
        let items = self
            .items
            .iter()
            .map(|o| {
                let (spot, off) = self.spot_of(&o.rect);
                Kept { id: o.id, kind: o.kind.id.into(), zoom: o.zoom, own: o.own.clone(), auto: o.auto, behind: o.behind, locked: o.locked, side: o.side, group: o.group.clone(), spot, off }
            })
            .collect();
        Desktop { items, shared: self.shared.clone(), groups: self.groups.clone(), set: self.set.clone() }
    }

    /// The nearest of the nine spots, and how far it is from it.
    fn spot_of(&self, r: &Rect) -> ((u8, u8), (f32, f32)) {
        let third = |c: f32, all: f32| clamp((c / all * 3.0).floor(), 0.0, 2.0) as u8;
        let (cx, cy) = r.centre();
        let spot = (third(cx, self.size.0), third(cy, self.size.1));
        let at = |s: u8, all: f32, len: f32| (all - len) * f32::from(s) / 2.0;
        (spot, (r.x - at(spot.0, self.size.0, r.w), r.y - at(spot.1, self.size.1, r.h)))
    }

    /// Puts a kept desktop on the screen. What isn't a widget any more, or
    /// makes no sense, is left out.
    pub fn bring(&mut self, d: &Desktop, m: &dyn Measure) {
        self.items.clear();
        self.shared = tidy(d.shared.clone(), false);
        self.groups.clone_from(&d.groups);
        self.set.clone_from(&d.set);
        for q in d.items.iter().take(MOST) {
            let Some(kind) = kind(&q.kind) else { continue };
            let id = if q.id == 0 || self.at(q.id).is_some() { self.next } else { q.id };
            self.next = self.next.max(id + 1);
            let i = self.push(Item { id, zoom: if q.zoom.is_finite() { q.zoom } else { 1.0 }, own: tidy(q.own.clone(), true), auto: q.auto, behind: q.behind, locked: q.locked, side: q.side, group: q.group.clone(), ..blank(kind) }, m);
            let at = |s: u8, all: f32, len: f32| (all - len) * f32::from(s.min(2)) / 2.0;
            let o = &mut self.items[i];
            let off = |v: f32| if v.is_finite() { v } else { 0.0 };
            o.rect.x = at(q.spot.0, self.size.0, o.rect.w) + off(q.off.0);
            o.rect.y = at(q.spot.1, self.size.1, o.rect.h) + off(q.off.1);
            self.hold(i);
        }
        self.stack();
        self.colour();
    }

    /// A widget is added and measured; it isn't placed yet.
    pub(crate) fn push(&mut self, o: Item, m: &dyn Measure) -> usize {
        self.items.push(o);
        let i = self.items.len() - 1;
        self.items[i].zoom = clamp(self.items[i].zoom, MIN_ZOOM, MAX_ZOOM);
        self.measure(i, m);
        i
    }

    pub(crate) fn make(&mut self, kind: &'static Kind, m: &dyn Measure) -> usize {
        let id = self.next;
        self.next += 1;
        self.push(Item { id, ..blank(kind) }, m)
    }

    // Measuring.

    /// Takes the widget's options afresh and sizes it; it shrinks where it
    /// would be larger than the screen.
    pub(crate) fn measure(&mut self, i: usize, m: &dyn Measure) {
        let size = self.setting().size;
        let o = &mut self.items[i];
        o.look = Look::of(&self.shared, &o.own, o.kind.is_panel());
        let n = if o.kind.is_panel() { (o.look.width / EM, o.look.height / EM) } else { m.natural(o.kind, &o.look) };
        o.natural = (n.0.max(0.1), n.1.max(0.1));
        let tilt = o.look.tilt.to_radians();
        let (cos, sin) = (tilt.cos().abs(), tilt.sin().abs());
        let mut go = |zoom: f32| {
            let em = EM * zoom * size;
            o.pad = if o.look.boxed() { (o.look.pad_x * em, o.look.pad_y * em) } else { (0.0, 0.0) };
            o.inner = (o.natural.0 * em + 2.0 * o.pad.0, o.natural.1 * em + 2.0 * o.pad.1);
            o.rect.w = o.inner.0 * cos + o.inner.1 * sin;
            o.rect.h = o.inner.1 * cos + o.inner.0 * sin;
            (o.rect.w, o.rect.h)
        };
        let (w, h) = go(o.zoom);
        let k = ((self.size.0 - 50.0) / w).min((self.size.1 - 50.0) / h).min(1.0);
        if k < 1.0 {
            o.zoom *= k * 0.995;
            go(o.zoom);
        }
    }

    /// Measured again in place: it holds on to the edge it hangs from, and
    /// to its text when the space round it changes, so longer text or a
    /// bigger size grows into the screen.
    pub(crate) fn sync(&mut self, i: usize, m: &dyn Measure) {
        let (was, pad) = (self.items[i].rect, self.items[i].pad);
        self.measure(i, m);
        let o = &mut self.items[i];
        let (dx, dy) = if o.auto { (0.0, 0.0) } else { (o.pad.0 - pad.0, o.pad.1 - pad.1) };
        let (w, h) = (was.w - o.rect.w, was.h - o.rect.h);
        o.rect.x = was.x
            + match o.side_now() {
                Align::Right => w + dx,
                Align::Centre => w / 2.0,
                Align::Left => -dx,
            };
        let cy = was.y + was.h / 2.0;
        o.rect.y = was.y
            + if cy > self.size.1 * 0.66 {
                h + dy
            } else if cy > self.size.1 * 0.34 {
                h / 2.0
            } else {
                -dy
            };
        self.hold(i);
    }

    pub(crate) fn sync_all(&mut self, m: &dyn Measure) {
        (0..self.items.len()).for_each(|i| self.sync(i, m));
    }

    /// Kept on the screen, on whole units.
    pub(crate) fn hold(&mut self, i: usize) {
        let (w, h) = self.size;
        let r = &mut self.items[i].rect;
        r.x = clamp(r.x, EDGE, (w - r.w - EDGE).max(EDGE)).round();
        r.y = clamp(r.y, EDGE, (h - r.h - EDGE).max(EDGE)).round();
    }

    // Panels.

    /// Panels lie under everything else.
    pub(crate) fn stack(&mut self) {
        self.items.sort_by_key(|o| !o.is_panel());
    }

    /// The widgets that lie on panel `i`.
    pub fn on(&self, i: usize) -> Vec<usize> {
        let p = &self.items[i];
        if !p.is_panel() {
            return Vec::new();
        }
        (0..self.items.len()).filter(|j| self.host(*j) == Some(i)).collect()
    }

    /// The panel widget `i` lies on: the topmost under its middle.
    pub fn host(&self, i: usize) -> Option<usize> {
        let o = &self.items[i];
        if o.is_panel() {
            return None;
        }
        self.items.iter().rposition(|p| p.is_panel() && p.behind == o.behind && p.rect.holds(o.rect.centre()))
    }

    pub(crate) fn carry(&mut self, ids: &[usize], dx: f32, dy: f32) {
        for i in ids {
            self.items[*i].rect.x += dx;
            self.items[*i].rect.y += dy;
            self.hold(*i);
        }
    }

    /// Someone put it there: it stays.
    pub(crate) fn mine(&mut self, i: usize) {
        self.items[i].auto = false;
        self.items[i].group = None;
        self.set.clear();
    }

    // Colours.

    pub(crate) fn dress(&mut self, i: usize) {
        let ground = self.host(i).and_then(|h| self.items[h].tone.as_ref()).map(|t| t.ground.clone());
        let o = &self.items[i];
        let own = self.fills.get(&o.look.picture).copied();
        let on = tone::Stand { picture: &self.picture, at: o.rect, size: self.size, host: ground.as_deref(), own };
        let t = tone::tone(&on, o.kind.big, &o.look, self.light);
        self.items[i].tone = Some(t);
    }

    /// Every widget's colours, once the whole desktop agrees on light or
    /// dark text.
    pub fn colour(&mut self) {
        let spots = self.items.iter().filter(|o| o.look.ink == crate::options::Pick::Auto).map(|o| {
            let (l, d) = tone::lacks(&self.picture, &o.rect, self.size);
            (l, d, (o.rect.w * o.rect.h).max(0.0).sqrt())
        });
        self.light = tone::agree(spots);
        // Panels are first in the list, so what lies on one finds its ground.
        (0..self.items.len()).for_each(|i| self.dress(i));
    }

    // Changes that come from outside.

    /// Another wallpaper: automatic widgets find new places, and all take
    /// their colours from it.
    pub fn paper(&mut self, picture: Arc<Picture>, m: &dyn Measure) {
        self.picture = picture;
        self.arrange(m);
    }

    /// The screen's size, or what is kept clear, changed.
    pub fn resize(&mut self, size: (f32, f32), keep_off: Vec<Rect>, m: &dyn Measure) {
        let kept = self.keep();
        self.size = size;
        self.keep_off = keep_off;
        self.bring(&kept, m);
        self.arrange(m);
    }

    /// What widgets show changed: these are measured again.
    pub fn refresh(&mut self, which: impl Fn(&Item) -> bool, m: &dyn Measure) {
        let mut moved = false;
        for i in 0..self.items.len() {
            if which(&self.items[i]) {
                let was = self.items[i].rect;
                self.sync(i, m);
                moved |= self.items[i].rect != was;
            }
        }
        if moved {
            self.restack();
            self.colour();
        }
    }

    /// `own` of widget `i` with its style taken from `style`.
    pub(crate) fn wear(&mut self, i: usize, style: &Own) {
        for k in STYLE {
            match style.get(k) {
                Some(v) => self.items[i].own.insert(k.into(), v.clone()),
                None => self.items[i].own.remove(k),
            };
        }
    }

    // Whether it can be read.

    /// The least that makes widget `i` readable: less see-through, automatic
    /// colours, then more background.
    pub(crate) fn readable(&mut self, i: usize, m: &dyn Measure) {
        let ok = |b: &mut Self| {
            b.sync(i, m);
            b.dress(i);
            b.items[i].contrast() >= tone::ENOUGH
        };
        if ok(self) {
            return;
        }
        let set = |b: &mut Self, k: &str, v: serde_json::Value| {
            b.items[i].own.insert(k.into(), v);
        };
        for t in [0.5, 0.3, 0.15, 0.0] {
            if self.items[i].look.clear > t {
                set(self, "clear", json!(t));
                if ok(self) {
                    return;
                }
            }
        }
        if self.items[i].look.ink != crate::options::Pick::Auto {
            set(self, "ink", json!("auto"));
            if ok(self) {
                return;
            }
        }
        if !self.items[i].look.filled() {
            set(self, "back", json!("shade"));
        }
        for round in 0..2 {
            for s in [0.3f32, 0.5, 0.7, 0.9] {
                if s > self.items[i].look.strength || round == 1 {
                    set(self, "strength", json!((f64::from(s) * 10.0).round() / 10.0));
                    if ok(self) {
                        return;
                    }
                }
            }
            if self.items[i].look.fill != crate::options::Pick::Auto {
                set(self, "fill", json!("auto"));
            }
        }
        set(self, "back", json!("solid"));
        set(self, "strength", json!(0.95));
        ok(self);
    }

    /// The widgets that are hard to read or whose highlight can't be seen.
    pub fn trouble(&self) -> Vec<u64> {
        self.items.iter().filter(|o| !o.is_panel() && (o.contrast() < 2.3 || o.faint())).map(|o| o.id).collect()
    }

    /// The widget `i` covers, if it covers one.
    pub fn covers(&self, i: usize) -> Option<&Item> {
        let o = &self.items[i];
        if o.behind || o.is_panel() {
            return None;
        }
        self.items.iter().find(|b| b.id != o.id && !b.is_panel() && !b.behind && o.rect.hits(&b.rect, -6.0))
    }
}

impl Item {
    /// The edge it holds on to when its size changes.
    fn side_now(&self) -> Align {
        self.align()
    }
}

fn blank(kind: &'static Kind) -> Item {
    Item {
        id: 0,
        kind,
        zoom: 1.0,
        own: Own::new(),
        auto: kind.id != PANEL,
        behind: false,
        locked: false,
        side: Align::Left,
        group: None,
        look: Look::of(&Own::new(), &Own::new(), kind.id == PANEL),
        rect: Rect::default(),
        inner: (0.0, 0.0),
        pad: (0.0, 0.0),
        natural: (1.0, 1.0),
        tone: None,
    }
}
