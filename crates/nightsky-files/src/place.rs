//! Where everything is in the window, in DIPs, and what's under the pointer.

/// The strip at the top with the tabs, and the bar under it.
pub const STRIP: f32 = 40.0;
pub const BAR: f32 = 44.0;
const SIDE: f32 = 204.0;
/// A window narrower than this does without the sidebar.
const SLIM: f32 = 640.0;
pub const HEAD: f32 = 28.0;
pub const FOOT: f32 = 28.0;
pub const ROW: f32 = 28.0;
pub const SIDE_ROW: f32 = 30.0;
/// The column names over the sidebar's groups.
pub const SIDE_HEAD: f32 = 30.0;
/// Each of the three buttons at the top right.
pub const CAPTION: f32 = 46.0;
const TAB: f32 = 200.0;
/// The grid's picture sizes, small to large.
pub const SIZES: [f32; 3] = [72.0, 120.0, 192.0];
/// Room round a picture, and under it for two lines of name.
pub const CELL_PAD: f32 = 10.0;
pub const CELL_NAME: f32 = 38.0;
/// The scroll bar's width, and the least length of what's dragged in it.
pub const SCROLL: f32 = 12.0;
const THUMB: f32 = 32.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn inset(&self, by: f32) -> Rect {
        Rect::new(self.x + by, self.y + by, (self.w - by * 2.0).max(0.0), (self.h - by * 2.0).max(0.0))
    }
    fn meets(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// How the files are shown: a list, or pictures of one of the [`SIZES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    List,
    Grid(u8),
}

impl View {
    /// One size up or down: from the list to the smallest pictures and on.
    pub fn step(self, up: bool) -> View {
        match (self, up) {
            (View::List, true) => View::Grid(0),
            (View::List, false) | (View::Grid(0), false) => View::List,
            (View::Grid(n), true) => View::Grid((n + 1).min(SIZES.len() as u8 - 1)),
            (View::Grid(n), false) => View::Grid(n - 1),
        }
    }
    pub fn number(self) -> u64 {
        match self {
            View::List => 0,
            View::Grid(n) => u64::from(n) + 1,
        }
    }
    pub fn read(n: u64) -> View {
        match n {
            0 => View::List,
            n => View::Grid((n - 1).min(SIZES.len() as u64 - 1) as u8),
        }
    }
}

/// The window's parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub side: Rect,
    /// The path's box, and the filter's.
    pub path: Rect,
    pub filter: Rect,
    /// The columns' names: no height in a grid.
    pub head: Rect,
    /// Where the files are.
    pub files: Rect,
    pub foot: Rect,
    pub view: View,
}

impl Frame {
    pub fn new(w: f32, h: f32, view: View) -> Frame {
        let side_w = if w < SLIM { 0.0 } else { SIDE };
        let top = STRIP + BAR;
        let head_h = if view == View::List { HEAD } else { 0.0 };
        let filter_w = (w * 0.22).clamp(110.0, 240.0);
        let filter = Rect::new(w - filter_w - 8.0, STRIP + 6.0, filter_w, BAR - 12.0);
        let path_x = 8.0 + 3.0 * 34.0 + 4.0;
        Frame {
            w,
            h,
            side: Rect::new(0.0, top, side_w, (h - top).max(0.0)),
            path: Rect::new(path_x, STRIP + 6.0, (filter.x - 8.0 - path_x).max(40.0), BAR - 12.0),
            filter,
            head: Rect::new(side_w, top, w - side_w, head_h),
            files: Rect::new(side_w, top + head_h, w - side_w, (h - top - head_h - FOOT).max(0.0)),
            foot: Rect::new(side_w, (h - FOOT).max(0.0), w - side_w, FOOT),
            view,
        }
    }

    /// Back, forward and up.
    pub fn button(&self, i: usize) -> Rect {
        Rect::new(8.0 + i as f32 * 34.0, STRIP + 6.0, 32.0, BAR - 12.0)
    }

    /// The two ways to see files, at the bottom right.
    pub fn way(&self, i: usize) -> Rect {
        Rect::new(self.foot.right() - 8.0 - (2 - i) as f32 * 30.0, self.foot.y + 2.0, 28.0, FOOT - 4.0)
    }

    /// Minimize, maximize and close.
    pub fn caption(&self, i: usize) -> Rect {
        Rect::new(self.w - CAPTION * (3 - i) as f32, 0.0, CAPTION, STRIP - 8.0)
    }

    /// Tab `i` of `n`.
    pub fn tab(&self, i: usize, n: usize) -> Rect {
        let room = self.w - CAPTION * 3.0 - 8.0 - 36.0 - 24.0;
        let w = (room / n.max(1) as f32).clamp(44.0, TAB);
        Rect::new(8.0 + i as f32 * w, 6.0, w - 2.0, STRIP - 6.0)
    }

    pub fn tab_close(tab: Rect) -> Rect {
        Rect::new(tab.right() - 26.0, tab.y + 6.0, 20.0, 20.0)
    }

    pub fn new_tab(&self, n: usize) -> Rect {
        let last = self.tab(n.saturating_sub(1), n);
        Rect::new(last.right() + 4.0, 8.0, 28.0, 26.0)
    }

    /// The list's columns, left to right: where each starts and how wide it
    /// is. A narrow window leaves out the type, then the date.
    pub fn columns(&self) -> [Option<(f32, f32)>; 4] {
        let w = self.head.w - SCROLL - 4.0;
        let (date, kind, size) = (if w > 440.0 { 150.0 } else { 0.0 }, if w > 600.0 { 170.0 } else { 0.0 }, if w > 300.0 { 84.0 } else { 0.0 });
        let name = w - date - kind - size;
        let x = self.head.x;
        let col = |x: f32, w: f32| (w > 0.0).then_some((x, w));
        [col(x, name), col(x + name, date), col(x + name + date, kind), col(x + name + date + kind, size)]
    }

    /// How many to a row, and each one's width and height.
    pub fn cells(&self) -> (usize, f32, f32) {
        match self.view {
            View::List => (1, self.files.w - SCROLL, ROW),
            View::Grid(n) => {
                let size = SIZES[n as usize];
                let room = (self.files.w - SCROLL - 8.0).max(1.0);
                let across = (room / (size + CELL_PAD * 2.0 + 8.0)).floor().max(1.0);
                (across as usize, room / across, size + CELL_PAD * 2.0 + CELL_NAME)
            }
        }
    }

    /// The height of `n` files.
    pub fn tall(&self, n: usize) -> f64 {
        let (across, _, h) = self.cells();
        n.div_ceil(across) as f64 * f64::from(h) + 8.0
    }

    pub fn most_scroll(&self, n: usize) -> f64 {
        (self.tall(n) - f64::from(self.files.h)).max(0.0)
    }

    /// Which places show, in part or whole, scrolled down by `by`.
    pub fn shown(&self, n: usize, by: f64) -> std::ops::Range<usize> {
        let (across, _, h) = self.cells();
        let first = (by / f64::from(h)).floor().max(0.0) as usize * across;
        let last = ((by + f64::from(self.files.h)) / f64::from(h)).ceil().max(0.0) as usize * across;
        first.min(n)..last.min(n)
    }

    /// Where the file at `place` is in the window.
    pub fn cell(&self, place: usize, by: f64) -> Rect {
        let (across, w, h) = self.cells();
        let left = if self.view == View::List { 0.0 } else { 4.0 };
        let y = (place / across) as f64 * f64::from(h) - by;
        Rect::new(self.files.x + left + (place % across) as f32 * w, self.files.y + y as f32, w, h)
    }

    /// How far to scroll so `place` shows whole: as little as does it.
    pub fn reveal(&self, place: usize, n: usize, by: f64) -> f64 {
        let (across, _, h) = self.cells();
        let y = (place / across) as f64 * f64::from(h);
        let bottom = y + f64::from(h) - f64::from(self.files.h);
        by.min(y).max(bottom).clamp(0.0, self.most_scroll(n))
    }

    /// A page of rows, less one.
    pub fn page(&self) -> usize {
        ((self.files.h / self.cells().2).floor() as usize).saturating_sub(1).max(1)
    }

    /// What's dragged in the scroll bar: none when everything shows.
    pub fn thumb(&self, n: usize, by: f64) -> Option<Rect> {
        let most = self.most_scroll(n);
        if most <= 0.5 {
            return None;
        }
        let h = (f64::from(self.files.h) * f64::from(self.files.h) / self.tall(n)).max(f64::from(THUMB)).min(f64::from(self.files.h));
        let y = (f64::from(self.files.h) - h) * (by / most).clamp(0.0, 1.0);
        Some(Rect::new(self.files.right() - SCROLL, self.files.y + y as f32, SCROLL, h as f32))
    }

    /// The scroll that puts the thumb's top at `y`.
    pub fn scroll_at(&self, n: usize, y: f32) -> f64 {
        let Some(t) = self.thumb(n, 0.0) else { return 0.0 };
        let room = f64::from(self.files.h - t.h).max(1.0);
        (f64::from(y - self.files.y) / room).clamp(0.0, 1.0) * self.most_scroll(n)
    }

    /// The places a box touches. It's given in the files' own space:
    /// scrolled, its y counts from the top of the first file.
    pub fn boxed(&self, n: usize, (x0, y0): (f32, f64), (x1, y1): (f32, f64)) -> Vec<usize> {
        let (across, _, h) = self.cells();
        let (top, bottom) = (y0.min(y1).max(0.0), y0.max(y1));
        let (first, last) = ((top / f64::from(h)).floor() as usize, (bottom / f64::from(h)).floor().max(0.0) as usize);
        let drawn = Rect::new(x0.min(x1), 0.0, (x1 - x0).abs().max(0.5), 1.0);
        let mut out = Vec::new();
        for row in first..=last {
            for col in 0..across {
                let place = row * across + col;
                if place >= n {
                    return out;
                }
                let c = self.cell(col, 0.0);
                if Rect::new(c.x, 0.0, c.w, 1.0).meets(&drawn) {
                    out.push(place);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whats_in_sight_is_drawn() {
        let f = Frame::new(1100.0, 700.0, View::List);
        let n = 100_000;
        let first = f.shown(n, 0.0);
        assert!(first.start == 0 && first.len() < 30, "{first:?}");
        let end = f.shown(n, f.most_scroll(n));
        assert!(end.end == n && end.len() < 30, "{end:?}");
        let middle = f.shown(n, 1_000_003.0);
        assert!(middle.contains(&((1_000_003.0 / f64::from(ROW)) as usize)));
        let g = Frame::new(1100.0, 700.0, View::Grid(1));
        assert!(g.shown(n, 5000.0).len() < 60);
        assert_eq!(f.shown(0, 0.0), 0..0);
    }

    #[test]
    fn a_place_is_where_its_drawn() {
        for view in [View::List, View::Grid(0), View::Grid(2)] {
            let f = Frame::new(1000.0, 600.0, view);
            for place in [0, 7, 99_999] {
                let by = f.reveal(place, 100_000, 0.0);
                let c = f.cell(place, by);
                assert!(c.y >= f.files.y - 0.6 && c.bottom() <= f.files.bottom() + 0.6, "{view:?} {place}: {c:?}");
                assert_eq!(f.reveal(place, 100_000, by), by, "in sight, it stays");
            }
        }
    }

    #[test]
    fn the_thumb_and_the_scroll_agree() {
        let f = Frame::new(1000.0, 600.0, View::List);
        for by in [0.0, 1234.0, f.most_scroll(5000)] {
            let t = f.thumb(5000, by).unwrap();
            assert!((f.scroll_at(5000, t.y) - by).abs() < 1.0, "{by}");
        }
        assert!(f.thumb(3, 0.0).is_none());
    }

    #[test]
    fn a_box_has_what_it_touches() {
        let f = Frame::new(1000.0, 600.0, View::List);
        let x = f.files.x;
        assert_eq!(f.boxed(10, (x + 5.0, 30.0), (x + 90.0, 90.0)), [1, 2, 3]);
        assert_eq!(f.boxed(2, (x + 5.0, 90.0), (x + 6.0, 1.0)), [0, 1]);
        let g = Frame::new(1000.0, 600.0, View::Grid(0));
        let (across, w, h) = g.cells();
        let got = g.boxed(100, (g.files.x + 10.0, 10.0), (g.files.x + w + 20.0, f64::from(h) + 10.0));
        assert_eq!(got, [0, 1, across, across + 1]);
    }

    #[test]
    fn parts_give_way_in_a_narrow_window() {
        let slim = Frame::new(420.0, 500.0, View::List);
        assert_eq!(slim.side.w, 0.0);
        let c = slim.columns();
        assert!(c[0].is_some_and(|c| c.1 > 200.0) && c[2].is_none());
        assert!(slim.path.right() <= slim.filter.x);
        let wide = Frame::new(1200.0, 500.0, View::List).columns();
        assert!(wide.iter().all(Option::is_some));
        // Many tabs stay left of the window's buttons.
        for n in [1, 5, 12] {
            let f = Frame::new(1000.0, 500.0, View::List);
            assert!(f.new_tab(n).right() <= f.caption(0).x, "{n}");
        }
    }

    #[test]
    fn sizes_step_from_the_list_up() {
        let mut v = View::List;
        let mut seen = vec![v];
        for _ in 0..5 {
            v = v.step(true);
            seen.push(v);
        }
        assert_eq!(seen, [View::List, View::Grid(0), View::Grid(1), View::Grid(2), View::Grid(2), View::Grid(2)]);
        assert_eq!(View::Grid(0).step(false), View::List);
        assert_eq!([0, 1, 3, 9].map(View::read), [View::List, View::Grid(0), View::Grid(2), View::Grid(2)]);
        assert_eq!(View::read(View::Grid(1).number()), View::Grid(1));
    }
}
