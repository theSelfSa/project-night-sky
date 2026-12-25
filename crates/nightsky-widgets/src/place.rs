//! Where automatic widgets go: the calm parts of a picture, in columns and
//! rows that hang from an edge.

use crate::board::{Board, Group};
use crate::kinds::{Kind, READY, kind};
use crate::options::Align;
use crate::picture::Picture;
use crate::tone::lacks;
use crate::{Measure, Rect, clamp};

/// A layout tried out: each widget and where it would go.
type Tried = Vec<(usize, Rect)>;

impl Board {
    /// How badly a spot suits text: what it takes to read there, and how
    /// busy it is.
    fn cost(&self, r: &Rect) -> f32 {
        let (l, d) = lacks(&self.picture, r, self.size);
        l.min(d) + self.busy(r) * 5.0 + self.covered(r)
    }

    fn busy(&self, r: &Rect) -> f32 {
        let (mut sum, mut n) = (0.0, 0);
        for i in Picture::cells(r, self.size) {
            sum += self.picture.busy[i];
            n += 1;
        }
        sum / n.max(1) as f32
    }

    /// The share of `r` on the picture's scenery.
    fn covered(&self, r: &Rect) -> f32 {
        let Some(f) = &self.picture.front else { return 0.0 };
        let (mut sum, mut n) = (0.0, 0);
        for i in Picture::cells(r, self.size) {
            sum += f[i];
            n += 1;
        }
        sum / n.max(1) as f32
    }

    /// Everything widget `i` should keep clear of.
    fn others(&self, i: usize) -> Vec<Rect> {
        self.items.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o.rect).chain(self.keep_off.iter().copied()).collect()
    }

    /// The calmest free place for widget `i`.
    pub(crate) fn calm(&mut self, i: usize) {
        let (sw, sh) = self.size;
        let m = self.setting().margin;
        let (w, h) = (self.items[i].rect.w, self.items[i].rect.h);
        let others = self.others(i);
        let mut best: Option<(f32, f32, f32)> = None;
        for gap in [44.0, 10.0, -1e4] {
            let mut y = m;
            while y <= sh - h - m + 1.0 {
                let mut x = m;
                while x <= sw - w - m + 1.0 {
                    let r = Rect::new(x, y, w, h);
                    if !others.iter().any(|b| r.hits(b, gap)) {
                        let (mut l, mut l2, mut n) = (0.0f32, 0.0f32, 0u32);
                        for c in Picture::cells(&r, self.size) {
                            let v = self.picture.light[c];
                            l += v;
                            l2 += v * v;
                            n += 1;
                        }
                        let mean = l / n as f32;
                        let even = (l2 / n as f32 - mean * mean).max(0.0).sqrt();
                        // Edges are better than the middle, and lined up is better than not.
                        let k = self.busy(&r) * 1.6 + even * 1.3 + self.covered(&r) + (x - m).min(sw - m - x - w) / sw * 0.12 + (y - m).min(sh - m - y - h) / sh * 0.05
                            - if others.iter().any(|b| (b.x - x).abs() < 4.0) { 0.03 } else { 0.0 };
                        if best.is_none_or(|b| k < b.0) {
                            let (li, da) = lacks(&self.picture, &r, self.size);
                            let t = k + 0.5 * if self.light { li } else { da };
                            if best.is_none_or(|b| t < b.0) {
                                best = Some((t, x, y));
                            }
                        }
                    }
                    x += 40.0;
                }
                y += 30.0;
            }
            if best.is_some() {
                break;
            }
        }
        let (x, y) = best.map_or(((sw - w) / 2.0, (sh - h) / 2.0), |b| (b.1, b.2));
        let o = &mut self.items[i];
        (o.rect.x, o.rect.y, o.side) = (x, y, Align::Left);
        self.hold(i);
    }

    /// Columns that hang from one edge; a second starts when the first is full.
    fn column(&self, os: &[usize], side: Align, level: char) -> Tried {
        let (sw, sh) = self.size;
        let s = self.setting();
        let size = |i: &usize| (self.items[*i].rect.w, self.items[*i].rect.h);
        let mut cols: Vec<(f32, f32, Vec<usize>)> = Vec::new();
        for i in os {
            let (w, h) = size(i);
            match cols.last_mut() {
                Some(c) if c.1 + s.gap + h <= sh - 2.0 * s.margin => {
                    c.0 = c.0.max(w);
                    c.1 += s.gap + h;
                    c.2.push(*i);
                }
                _ => cols.push((w, h, vec![*i])),
            }
        }
        let all = cols.iter().map(|c| c.0).sum::<f32>() + 60.0 * (cols.len().max(1) - 1) as f32;
        let mut out = Vec::new();
        let mut off = 0.0;
        for (cw, ch, l) in cols {
            let mut y = match level {
                't' => s.margin,
                'b' => sh - s.margin - ch,
                _ => (sh - ch) / 2.0,
            };
            for i in l {
                let (w, h) = size(&i);
                let x = match side {
                    Align::Left => s.margin + off,
                    Align::Right => sw - s.margin - off - w,
                    Align::Centre => (sw - all) / 2.0 + off + (cw - w) / 2.0,
                };
                out.push((i, Rect::new(x, y, w, h)));
                y += h + s.gap;
            }
            off += cw + 60.0;
        }
        out
    }

    /// Rows along the top or the bottom, spread from edge to edge.
    fn row(&self, os: &[usize], level: char) -> Tried {
        let (sw, sh) = self.size;
        let m = self.setting().margin;
        let size = |i: &usize| (self.items[*i].rect.w, self.items[*i].rect.h);
        let mut rows: Vec<(f32, f32, Vec<usize>)> = Vec::new();
        for i in os {
            let (w, h) = size(i);
            match rows.last_mut() {
                Some(c) if c.0 + 40.0 + w <= sw - 2.0 * m => {
                    c.0 += 40.0 + w;
                    c.1 = c.1.max(h);
                    c.2.push(*i);
                }
                _ => rows.push((w, h, vec![*i])),
            }
        }
        let tall = rows.iter().map(|c| c.1).sum::<f32>() + 30.0 * (rows.len().max(1) - 1) as f32;
        let mut y = if level == 't' { m * 0.8 } else { sh - m * 0.8 - tall };
        let mut out = Vec::new();
        for (_, rh, l) in rows {
            let used: f32 = l.iter().map(|i| size(i).0).sum();
            let g = if l.len() > 1 { (sw - 2.0 * m - used) / (l.len() - 1) as f32 } else { 0.0 };
            let mut x = m;
            for i in l {
                let (w, h) = size(&i);
                out.push((i, Rect::new(x, y + (rh - h) / 2.0, w, h)));
                x += w + g;
            }
            y += rh + 30.0;
        }
        out
    }

    fn lay(&self, g: &Group, os: &[usize], side: Align, level: char) -> Tried {
        if g.zone == "row" { self.row(os, level) } else { self.column(os, side, level) }
    }

    fn group(&self, k: &str) -> Vec<usize> {
        (0..self.items.len()).filter(|i| self.items[*i].auto && self.items[*i].group.as_deref() == Some(k)).collect()
    }

    fn put(&mut self, l: Tried) {
        for (i, r) in l {
            (self.items[i].rect.x, self.items[i].rect.y) = (r.x, r.y);
            self.hold(i);
        }
    }

    /// It can stand behind this picture's scenery.
    fn has_front(&self) -> bool {
        self.picture.front.is_some()
    }

    /// Groups close up where they are after something in them changed size.
    pub(crate) fn restack(&mut self) {
        for (k, g) in self.groups.clone() {
            let os = self.group(&k);
            if os.is_empty() {
                continue;
            }
            if g.behind && self.has_front() {
                for i in os {
                    self.items[i].rect.x = (self.size.0 - self.items[i].rect.w) / 2.0;
                    self.hold(i);
                }
            } else {
                let l = self.lay(&g, &os, g.side, g.level);
                self.put(l);
            }
        }
    }

    /// Every automatic widget finds its place afresh.
    pub fn arrange(&mut self, m: &dyn Measure) {
        let mut taken: Vec<Rect> = self.items.iter().filter(|o| !o.auto).map(|o| o.rect).chain(self.keep_off.iter().copied()).collect();
        for (k, mut g) in self.groups.clone() {
            let os = self.group(&k);
            if os.is_empty() {
                continue;
            }
            if g.behind && self.has_front() {
                let i = os[0];
                g.side = Align::Centre;
                self.items[i].side = Align::Centre;
                self.items[i].rect.x = (self.size.0 - self.items[i].rect.w) / 2.0;
                self.items[i].rect.y = self.size.1 * 0.6;
                self.clear_of_scenery(i);
                self.hold(i);
                taken.push(self.items[i].rect);
                self.groups.insert(k, g);
                continue;
            }
            let (level, side) = zone(&g.zone);
            let tries: Vec<(Align, char, f32)> = if g.zone == "row" {
                vec![(Align::Left, 'b', 0.0), (Align::Left, 't', 0.5)]
            } else {
                let sides: &[Align] = if side == Align::Centre { &[Align::Centre] } else { &[Align::Left, Align::Right] };
                sides.iter().flat_map(|s| ['t', 'm', 'b'].map(|v| (*s, v, if *s == side { 0.0 } else { 0.35 } + if v == level { 0.0 } else { 0.3 }))).collect()
            };
            let mut best: Option<(f32, Align, char, Tried)> = None;
            for (s, v, away) in tries {
                let l = self.lay(&g, &os, s, v);
                let q = away + l.iter().map(|(_, r)| self.cost(r) + if taken.iter().any(|b| b.hits(r, 16.0)) { 20.0 } else { 0.0 }).sum::<f32>();
                if best.as_ref().is_none_or(|b| q < b.0) {
                    best = Some((q, s, v, l));
                }
            }
            let Some((_, s, v, l)) = best else { continue };
            (g.side, g.level) = (s, v);
            for i in &os {
                self.items[*i].side = if g.zone == "row" { Align::Left } else { s };
                // Lines that hang from another edge may be drawn differently.
                let was = self.items[*i].rect;
                self.measure(*i, m);
                (self.items[*i].rect.x, self.items[*i].rect.y) = (was.x, was.y);
            }
            taken.extend(l.iter().map(|x| x.1));
            self.put(l);
            self.groups.insert(k, g);
        }
        for i in 0..self.items.len() {
            let o = &self.items[i];
            if o.auto && !o.group.as_ref().is_some_and(|g| self.groups.contains_key(g)) {
                self.calm(i);
            }
        }
        self.colour();
    }

    /// Raised until every part of it can still be read behind the scenery.
    fn clear_of_scenery(&mut self, i: usize) {
        let Some(front) = self.picture.front.clone() else { return };
        while self.items[i].rect.y > 70.0 {
            let r = self.items[i].rect;
            let hidden = (0..5)
                .map(|k| {
                    let part = Rect::new(r.x + r.w * k as f32 / 5.0, r.y, r.w / 5.0, r.h);
                    let (mut on, mut n) = (0, 0);
                    for c in Picture::cells(&part, self.size) {
                        on += u32::from(front[c] > 0.5);
                        n += 1;
                    }
                    on as f32 / n.max(1) as f32
                })
                .fold(0.0, f32::max);
            if hidden <= 0.3 {
                break;
            }
            self.items[i].rect.y -= 10.0;
        }
    }

    /// After a change: groups close up; where something automatic now covers
    /// another widget, the automatic ones find new places.
    pub(crate) fn settle(&mut self, m: &dyn Measure) {
        for i in 0..self.items.len() {
            for k in self.on(i) {
                if self.items[k].auto {
                    self.mine(k);
                }
            }
        }
        self.restack();
        let off = self.keep_off.clone();
        let clash = |o: &crate::board::Item| o.auto && !o.behind && (self.items.iter().any(|b| b.id != o.id && !b.behind && o.rect.hits(&b.rect, 0.0)) || off.iter().any(|b| o.rect.hits(b, 0.0)));
        if self.items.iter().any(clash) {
            self.arrange(m);
        } else {
            self.colour();
        }
    }

    /// Puts a ready-made desktop in place of what is there. What was chosen
    /// for all widgets stays.
    pub(crate) fn ready(&mut self, name: &str, m: &dyn Measure) -> bool {
        let Some((name, groups)) = READY.iter().find(|r| r.0 == name) else { return false };
        self.items.clear();
        self.groups.clear();
        for (n, (z, parts)) in groups.iter().enumerate() {
            let k = format!("g{n}");
            let (level, side) = zone(z);
            self.groups.insert(k.clone(), Group { zone: (*z).into(), side, level, behind: parts[0].2 });
            for (id, zoom, behind) in *parts {
                let Some(kind) = kind(id) else { continue };
                let i = self.make(kind, m);
                let o = &mut self.items[i];
                (o.zoom, o.behind, o.group) = (*zoom, *behind, Some(k.clone()));
                self.measure(i, m);
            }
        }
        self.set = (*name).into();
        self.arrange(m);
        true
    }

    /// A new widget, in a calm place or with its middle at `at`.
    pub(crate) fn add(&mut self, kind: &'static Kind, at: Option<(f32, f32)>, m: &dyn Measure) -> usize {
        let i = self.make(kind, m);
        if kind.is_panel() {
            self.items[i].own = crate::options::preset("Frosted glass").unwrap_or_default();
            self.items[i].auto = false;
            self.measure(i, m);
        }
        self.set.clear();
        match at {
            Some((x, y)) => {
                self.mine(i);
                let r = &mut self.items[i].rect;
                (r.x, r.y) = (x - r.w / 2.0, y - r.h / 2.0);
                self.hold(i);
            }
            None => self.calm(i),
        }
        let id = self.items[i].id;
        self.stack();
        self.colour();
        self.at(id).unwrap_or(0)
    }
}

/// A zone's level and side; a row hangs from the bottom.
fn zone(z: &str) -> (char, Align) {
    let mut c = z.chars();
    match (z, c.next(), c.next()) {
        ("row", ..) => ('b', Align::Left),
        (_, Some(v), Some('r')) => (v, Align::Right),
        (_, Some(v), Some('c')) => (v, Align::Centre),
        (_, v, _) => (v.unwrap_or('t'), Align::Left),
    }
}

/// `v` limited, for a caller outside the board.
pub fn within(v: f32, a: f32, b: f32) -> f32 {
    clamp(v, a, b)
}
