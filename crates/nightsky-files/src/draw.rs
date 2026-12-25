//! Draws a window's contents: only what's in sight, whatever the folder has.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use nightsky_paint::{Gpu, Look, colour, metrics, rect};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_WRAP, IDWriteTextFormat, IDWriteTextLayout};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{Interface, PCWSTR, Result};
use windows_numerics::Vector2;

use crate::browser::{Browser, Crumb, Field, Hit, Mark, State, items, side_rows};
use crate::common::Common;
use crate::folder::{By, count_words, size_words};
use crate::pics::{Pics, Want};
use crate::place::{CELL_NAME, CELL_PAD, Frame, Rect, SIDE_HEAD, SIDE_ROW, SIZES, STRIP, View};
use crate::side;

struct Fonts {
    /// Names, cut with "…", and the same in the middle of their room.
    name: IDWriteTextFormat,
    middle: IDWriteTextFormat,
    /// A name on two lines, under its picture.
    under: IDWriteTextFormat,
    /// The smaller ones: dates and sizes.
    small: IDWriteTextFormat,
    right: IDWriteTextFormat,
    /// Groups' and columns' names.
    title: IDWriteTextFormat,
}

/// Words laid out, kept from one frame to the next: as a list scrolls, only
/// the rows that come into sight are new.
#[derive(Default)]
struct Words {
    now: HashMap<u64, Laid>,
    last: HashMap<u64, Laid>,
}

#[derive(Clone)]
struct Laid {
    words: Box<str>,
    layout: IDWriteTextLayout,
    wide: f32,
}

impl Words {
    /// What the frame before didn't draw is let go of.
    fn frame(&mut self) {
        self.last = std::mem::take(&mut self.now);
    }

    fn get(&mut self, gpu: &Gpu, words: &str, font: &IDWriteTextFormat, w: f32, h: f32) -> Option<(IDWriteTextLayout, f32)> {
        let mut key = DefaultHasher::new();
        (words, font.as_raw() as usize, w.to_bits(), h.to_bits()).hash(&mut key);
        let key = key.finish();
        let laid = match self.now.get(&key).filter(|l| *l.words == *words) {
            Some(l) => return Some((l.layout.clone(), l.wide)),
            None => self.last.remove(&key).filter(|l| *l.words == *words),
        };
        let laid = match laid {
            Some(l) => l,
            None => {
                let layout = gpu.layout(words, font, w, h).ok()?;
                let wide = metrics(&layout).widthIncludingTrailingWhitespace;
                Laid { words: words.into(), layout, wide }
            }
        };
        let out = (laid.layout.clone(), laid.wide);
        self.now.insert(key, laid);
        Some(out)
    }
}

pub struct Painter {
    pub gpu: Gpu,
    pub dc: ID2D1DeviceContext,
    look: Look,
    fonts: Fonts,
    brush: ID2D1SolidColorBrush,
    dates: HashMap<u64, Arc<str>>,
    words: RefCell<Words>,
}

impl Painter {
    pub fn new(look: &Look) -> Result<Painter> {
        let gpu = Gpu::new()?;
        let dc = gpu.context()?;
        let brush = nightsky_paint::brush(&dc, 0, 1.0)?;
        let fonts = fonts(&gpu, look)?;
        Ok(Painter { gpu, dc, look: look.clone(), fonts, brush, dates: HashMap::new(), words: RefCell::default() })
    }

    pub fn set_look(&mut self, look: &Look) {
        if let Ok(f) = fonts(&self.gpu, look) {
            self.fonts = f;
            self.words.take();
        }
        self.look = look.clone();
    }

    fn ink(&self, rgb: u32, a: f32) -> &ID2D1SolidColorBrush {
        // SAFETY: our own brush.
        unsafe { self.brush.SetColor(&colour(rgb, a)) };
        &self.brush
    }

    fn fill(&self, r: Rect, rgb: u32, a: f32) {
        let b = self.ink(rgb, a);
        // SAFETY: draws with our own brush, as do all below.
        unsafe { self.dc.FillRectangle(&to(r), b) };
    }

    fn round(&self, r: Rect, rgb: u32, a: f32) {
        let b = self.ink(rgb, a);
        // SAFETY: as above.
        unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: to(r), radiusX: 4.0, radiusY: 4.0 }, b) };
    }

    fn outline(&self, r: Rect, rgb: u32, a: f32) {
        let b = self.ink(rgb, a);
        let r = r.inset(0.5);
        // SAFETY: as above.
        unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: to(r), radiusX: 4.0, radiusY: 4.0 }, b, 1.0, None) };
    }

    fn line(&self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), rgb: u32, a: f32, w: f32) {
        let b = self.ink(rgb, a);
        // SAFETY: as above.
        unsafe { self.dc.DrawLine(Vector2 { X: x0, Y: y0 }, Vector2 { X: x1, Y: y1 }, b, w, None) };
    }

    fn text(&self, words: &str, font: &IDWriteTextFormat, r: Rect, rgb: u32, a: f32) {
        if r.w > 1.0 && !words.is_empty() {
            self.text_wide(words, font, r, rgb, a);
        }
    }

    /// The same, and how wide it came out.
    fn text_wide(&self, words: &str, font: &IDWriteTextFormat, r: Rect, rgb: u32, a: f32) -> f32 {
        let Some((l, wide)) = self.words.borrow_mut().get(&self.gpu, words, font, r.w, r.h) else { return 0.0 };
        let b = self.ink(rgb, a);
        // SAFETY: as above.
        unsafe { self.dc.DrawTextLayout(Vector2 { X: r.x, Y: r.y }, &l, b, D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
        wide.min(r.w)
    }

    /// How wide a line of words is.
    fn measure(&self, words: &str, font: &IDWriteTextFormat) -> f32 {
        self.words.borrow_mut().get(&self.gpu, words, font, 100_000.0, 1_000.0).map_or(0.0, |(_, w)| w)
    }

    /// A picture in the middle of `r`, as large as fits and never larger than
    /// it is. Where it is comes back.
    fn picture(&self, p: &ID2D1Bitmap1, r: Rect, scale: f32, a: f32) -> Rect {
        // SAFETY: as above.
        let size = unsafe { p.GetPixelSize() };
        let (w, h) = nightsky_paint::fit(size.width as f32 / scale, size.height as f32 / scale, r.w, r.h);
        // On whole pixels, so it's as sharp as it's drawn.
        let whole = |v: f32| (v * scale).round() / scale;
        let at = Rect::new(whole(r.x + (r.w - w) / 2.0), whole(r.y + (r.h - h) / 2.0), w, h);
        // As it is there's nothing to work out between its pixels.
        let as_is = (w * scale).round() as u32 == size.width && (h * scale).round() as u32 == size.height;
        let way = if as_is { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
        // SAFETY: as above.
        unsafe { self.dc.DrawBitmap(p, Some(&to(at)), a, way, None, None) };
        at
    }

    fn date(&mut self, time: u64) -> Arc<str> {
        if time == 0 {
            return "".into();
        }
        if self.dates.len() > 4000 {
            self.dates.clear();
        }
        self.dates.entry(time).or_insert_with(|| date_words(time).into()).clone()
    }

    /// Draws all of it into the context's target, in DIPs. What pictures it
    /// lacked comes back.
    pub fn window(&mut self, b: &mut Browser, common: &Common, pics: &mut Pics, scale: f32) -> Vec<Want> {
        let mut wants = Vec::new();
        pics.frame();
        self.words.get_mut().frame();
        let (back, raise) = (self.look.back, self.look.raise);
        // SAFETY: draws into the target the caller set.
        unsafe {
            self.dc.SetDpi(96.0 * scale, 96.0 * scale);
            self.dc.Clear(Some(&colour(back, 1.0)));
            self.dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        }
        let f = b.frame;
        // Files first: they're pushed under the rest as they scroll.
        self.files(b, common, pics, scale, &mut wants);
        self.fill(Rect::new(0.0, 0.0, f.w, STRIP), raise, 1.0);
        self.strip(b, pics, scale, &mut wants);
        self.bar(b, common);
        self.side(b, common, pics, scale, &mut wants);
        self.foot(b);
        wants
    }

    fn strip(&self, b: &Browser, pics: &mut Pics, scale: f32, wants: &mut Vec<Want>) {
        let (l, f) = (&self.look, &b.frame);
        let calm = if b.active { 1.0 } else { 0.6 };
        let n = b.tabs.len();
        for (i, t) in b.tabs.iter().enumerate() {
            let r = f.tab(i, n);
            let front = i == b.tab;
            if front {
                self.round(Rect::new(r.x, r.y, r.w, r.h + 6.0), l.back, 1.0);
                self.fill(Rect::new(r.x + 8.0, r.y, r.w - 16.0, 2.0), l.accent, calm);
            } else if matches!(b.hover, Hit::Tab(h) | Hit::TabClose(h) if h == i) {
                self.round(Rect::new(r.x, r.y, r.w, r.h - 4.0), l.ink, 0.06);
            } else if i + 1 != b.tab {
                self.fill(Rect::new(r.right(), r.y + 9.0, 1.0, 16.0), l.line, 1.0);
            }
            if b.drop == Some(Mark::Tab(i)) {
                self.outline(Rect::new(r.x, r.y, r.w, r.h - 2.0), l.accent, 1.0);
            }
            if let Some(p) = pics.place(&t.path, (16.0 * scale) as u32, wants) {
                self.picture(&p, Rect::new(r.x + 8.0, r.y + 8.0, 16.0, 16.0), scale, calm);
            }
            let shut = n > 1 && r.w > 70.0;
            self.text(&side::last(&t.path), &self.fonts.name, Rect::new(r.x + 30.0, r.y, r.w - if shut { 58.0 } else { 36.0 }, 32.0), if front { l.ink } else { l.soft }, calm);
            if shut && (front || matches!(b.hover, Hit::Tab(h) | Hit::TabClose(h) if h == i)) {
                let c = Frame::tab_close(r);
                if b.hover == Hit::TabClose(i) {
                    self.round(c, l.ink, 0.12);
                }
                self.cross(c, 3.5, l.soft, 1.0);
            }
        }
        let plus = f.new_tab(n);
        if b.hover == Hit::NewTab {
            self.round(plus, l.ink, 0.1);
        }
        let (x, y) = middle(plus);
        self.line((x - 5.0, y), (x + 5.0, y), l.soft, 1.0, 1.2);
        self.line((x, y - 5.0), (x, y + 5.0), l.soft, 1.0, 1.2);
        for i in 0..3 {
            let r = f.caption(i);
            let hot = b.hover == Hit::Caption(i);
            if hot {
                self.fill(r, if i == 2 { l.signal } else { l.ink }, if i == 2 { 1.0 } else { 0.1 });
            }
            let ink = if hot && i == 2 { 0xFF_FFFF } else { l.ink };
            let (x, y) = middle(r);
            match i {
                0 => self.line((x - 5.0, y), (x + 5.0, y), ink, calm, 1.0),
                1 if b.zoomed => {
                    self.outline_square(Rect::new(x - 5.0, y - 3.0, 8.0, 8.0), ink, calm);
                    self.line((x - 2.5, y - 5.0), (x + 5.0, y - 5.0), ink, calm, 1.0);
                    self.line((x + 5.0, y - 5.0), (x + 5.0, y + 2.5), ink, calm, 1.0);
                }
                1 => self.outline_square(Rect::new(x - 5.0, y - 5.0, 10.0, 10.0), ink, calm),
                _ => self.cross(r, 5.0, ink, calm),
            }
        }
    }

    fn cross(&self, r: Rect, by: f32, rgb: u32, a: f32) {
        let (x, y) = middle(r);
        self.line((x - by, y - by), (x + by, y + by), rgb, a, 1.1);
        self.line((x - by, y + by), (x + by, y - by), rgb, a, 1.1);
    }

    fn bar(&self, b: &mut Browser, common: &Common) {
        let (l, f) = (&self.look, b.frame);
        self.fill(Rect::new(0.0, STRIP, f.w, f.side.y - STRIP), l.back, 1.0);
        for i in 0..3 {
            let r = f.button(i);
            let on = b.tab().can_go(i);
            if on && b.hover == Hit::Button(i) {
                self.round(r, l.ink, 0.09);
            }
            let (x, y) = middle(r);
            let a = if on { 1.0 } else { 0.28 };
            let (dx, dy) = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0)][i];
            self.line((x - dx * 6.0, y - dy * 6.0), (x + dx * 6.0, y + dy * 6.0), l.ink, a, 1.4);
            // The head's two strokes, back from its point and to each side.
            for s in [-1.0, 1.0] {
                self.line((x + dx * 6.0, y + dy * 6.0), (x + dx + s * dy * 5.0, y + dy + s * dx * 5.0), l.ink, a, 1.4);
            }
        }
        let types = |field: Field| matches!(b.typing, Some((t, _)) if t == field);
        for (r, field, hit) in [(f.path, Field::Path, b.hover == Hit::Path), (f.filter, Field::Filter, b.hover == Hit::Filter)] {
            self.round(r, l.raise, 1.0);
            let on = types(field);
            self.outline(r, if on { l.accent } else { l.line }, if on || hit { 1.0 } else { 0.7 });
        }
        if !types(Field::Path) {
            b.crumbs = self.crumbs(b, common);
            let n = b.crumbs.len();
            for (i, c) in b.crumbs.iter().enumerate() {
                if b.drop == Some(Mark::Crumb(i)) {
                    self.outline(c.at, l.accent, 1.0);
                } else if b.hover == Hit::Crumb(i) {
                    self.round(c.at, l.ink, 0.09);
                }
                self.text(&c.name, &self.fonts.middle, c.at, if i + 1 == n { l.ink } else { l.soft }, 1.0);
                if i + 1 < n {
                    let (x, y) = (c.at.right() + 5.0, c.at.y + c.at.h / 2.0);
                    self.line((x - 1.5, y - 3.5), (x + 2.0, y), l.dim, 1.0, 1.1);
                    self.line((x + 2.0, y), (x - 1.5, y + 3.5), l.dim, 1.0, 1.1);
                }
            }
        }
        // A looking glass.
        let (x, y) = (f.filter.x + 15.0, f.filter.y + f.filter.h / 2.0 - 1.0);
        self.outline(Rect::new(x - 5.0, y - 5.0, 9.0, 9.0), l.dim, 1.0);
        self.line((x + 3.0, y + 3.0), (x + 7.0, y + 7.0), l.dim, 1.0, 1.4);
        let filter = &b.tab().filter;
        if !types(Field::Filter) {
            let r = Rect::new(f.filter.x + 30.0, f.filter.y, f.filter.w - 58.0, f.filter.h);
            if filter.is_empty() { self.text("Filter", &self.fonts.name, r, l.dim, 1.0) } else { self.text(filter, &self.fonts.name, r, l.ink, 1.0) }
        }
        if !filter.is_empty() {
            let r = Rect::new(f.filter.right() - 26.0, f.filter.y + 6.0, 20.0, 20.0);
            if b.hover == Hit::FilterClear {
                self.round(r, l.ink, 0.12);
            }
            self.cross(r, 3.5, l.soft, 1.0);
        }
    }

    /// The path's parts, as many of the last ones as there's room for.
    fn crumbs(&self, b: &Browser, common: &Common) -> Vec<Crumb> {
        let path = b.frame.path;
        let mut room = path.w - 12.0;
        let mut out = Vec::new();
        for p in b.tab().path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
            let name = if p.parent().is_none() { common.places.iter().find(|q| side::same(&q.path, p)).map_or_else(|| side::last(p), |q| q.name.clone()) } else { side::last(p) };
            let w = (self.measure(&name, &self.fonts.name) + 14.0).ceil();
            let w = if out.is_empty() { w.min(room) } else { w };
            if w > room {
                break;
            }
            room -= w + 10.0;
            out.push(Crumb { at: Rect::new(0.0, path.y + 4.0, w, path.h - 8.0), path: p.to_path_buf(), name });
        }
        out.reverse();
        let mut x = path.x + 4.0;
        for c in &mut out {
            c.at.x = x;
            x += c.at.w + 10.0;
        }
        out
    }

    fn side(&self, b: &Browser, common: &Common, pics: &mut Pics, scale: f32, wants: &mut Vec<Want>) {
        let (l, s) = (&self.look, b.frame.side);
        if s.w <= 0.0 {
            return;
        }
        self.clip(s);
        self.fill(s, l.raise, 0.45);
        let here = &b.tab().path;
        // A drive and a pinned folder can both hold this one: the nearest is it.
        let on = common.places.iter().enumerate().filter(|(_, p)| side::same(&p.path, here)).map(|(i, _)| i).next();
        for (i, (p, (top, first))) in common.places.iter().zip(side_rows(&common.places)).enumerate() {
            let r = Rect::new(s.x + 6.0, s.y + top - b.side_by, s.w - 12.0, SIDE_ROW);
            if first {
                self.text(&p.group.title().to_uppercase(), &self.fonts.title, Rect::new(r.x + 8.0, r.y - SIDE_HEAD + 4.0, r.w, SIDE_HEAD - 4.0), l.dim, 1.0);
            }
            if r.bottom() < s.y || r.y > s.bottom() {
                continue;
            }
            let row = Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0);
            if on == Some(i) {
                self.round(row, l.accent, 0.14);
                self.fill(Rect::new(row.x, row.y + 6.0, 2.0, row.h - 12.0), l.accent, 1.0);
            } else if b.hover == Hit::Side(i) {
                self.round(row, l.ink, 0.06);
            }
            if b.in_side == Some(i) || b.drop == Some(Mark::Side(i)) {
                self.outline(row, l.accent, 1.0);
            }
            if let Some(icon) = pics.place(&p.path, (16.0 * scale) as u32, wants) {
                self.picture(&icon, Rect::new(r.x + 9.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), scale, 1.0);
            }
            let lift = if p.room.is_some() { 3.0 } else { 0.0 };
            self.text(&p.name, &self.fonts.name, Rect::new(r.x + 33.0, r.y - lift, r.w - 40.0, r.h), if on == Some(i) { l.ink } else { l.soft }, 1.0);
            if let Some((free, all)) = p.room {
                let bar = Rect::new(r.x + 33.0, r.bottom() - 7.0, r.w - 44.0, 2.0);
                let used = 1.0 - (free as f64 / all as f64) as f32;
                self.fill(bar, l.ink, 0.12);
                self.fill(Rect::new(bar.x, bar.y, bar.w * used.clamp(0.0, 1.0), bar.h), if used > 0.92 { l.signal } else { l.cool }, 0.9);
            }
        }
        self.unclip();
        self.fill(Rect::new(s.right() - 1.0, s.y, 1.0, s.h), l.line, 0.8);
    }

    fn files(&mut self, b: &mut Browser, common: &Common, pics: &mut Pics, scale: f32, wants: &mut Vec<Want>) {
        let l = self.look.clone();
        let f = b.frame;
        self.clip(f.files);
        let t = b.tab();
        let n = t.shown.len();
        let mut ends = Vec::new();
        let columns = f.columns();
        for place in f.shown(n, t.by) {
            let e = t.shown[place];
            let entry = &t.entries[e as usize];
            let c = f.cell(place, t.by);
            let (on, at) = (t.pick.has(e), t.pick.at == Some(e));
            let path_cut = common.clip.any_cut() && common.clip.is_cut(&t.path.join(&*entry.name));
            let a = if entry.hidden() || path_cut { 0.5 } else { 1.0 };
            let hover = matches!(b.hover, Hit::File { place: h, .. } if h == place);
            let renamed = matches!(&b.typing, Some((Field::Name, Some(name))) if **name == *entry.name);
            let body = if f.view == View::List { Rect::new(c.x + 4.0, c.y + 1.0, c.w - 4.0, c.h - 2.0) } else { c.inset(4.0) };
            if on {
                self.round(body, l.accent, if b.active { 0.18 } else { 0.1 });
            } else if hover {
                self.round(body, l.ink, 0.06);
            }
            if b.drop == Some(Mark::File(place)) || (at && b.active && b.in_side.is_none()) {
                self.outline(body, l.accent, if b.drop.is_some() || t.pick.count() > 1 || !on { 1.0 } else { 0.5 });
            }
            if f.view == View::List {
                let size = Rect::new(c.x + 12.0, c.y + (c.h - 16.0) / 2.0, 16.0, 16.0);
                if let Some(icon) = pics.icon(&t.path, entry, (16.0 * scale) as u32, wants) {
                    self.picture(&icon, size, scale, a);
                }
                for (by, col) in By::ALL.into_iter().zip(columns) {
                    let Some((x, w)) = col else { continue };
                    match by {
                        By::Name => {
                            let r = Rect::new(x + 36.0, c.y, w - 44.0, c.h);
                            let wide = if renamed { r.w } else { self.text_wide(&entry.name, &self.fonts.name, r, l.ink, a) };
                            ends.push((place, r.x + wide + 4.0));
                        }
                        By::Date => {
                            let words = self.date(entry.time);
                            self.text(&words, &self.fonts.small, Rect::new(x + 8.0, c.y, w - 16.0, c.h), l.soft, a);
                        }
                        By::Kind if entry.folder() => self.text("Folder", &self.fonts.small, Rect::new(x + 8.0, c.y, w - 16.0, c.h), l.dim, a),
                        By::Kind => self.text(&common.kinds.name(&entry.ext()), &self.fonts.small, Rect::new(x + 8.0, c.y, w - 16.0, c.h), l.dim, a),
                        By::Size if !entry.folder() => self.text(&size_words(entry.size), &self.fonts.right, Rect::new(x, c.y, w - 10.0, c.h), l.soft, a),
                        By::Size => {}
                    }
                }
            } else if let View::Grid(size) = f.view {
                let size = SIZES[size as usize];
                let room = Rect::new(c.x + (c.w - size) / 2.0, c.y + CELL_PAD, size, size);
                let px = (size * scale) as u32;
                if let Some(p) = pics.inside(&t.path, entry, px, wants) {
                    let at = self.picture(&p, room, scale, a);
                    if at.w > 40.0 && at.h > 40.0 {
                        self.outline_square(at, l.ink, 0.12);
                    }
                } else {
                    // Its icon, smaller than a picture would be.
                    let small = (size * 0.66).round();
                    if let Some(p) = pics.icon(&t.path, entry, (small * scale) as u32, wants) {
                        self.picture(&p, room.inset((size - small) / 2.0), scale, a);
                    }
                }
                if !renamed {
                    self.text(&entry.name, &self.fonts.under, Rect::new(c.x + 8.0, c.bottom() - CELL_NAME - CELL_PAD / 2.0, c.w - 16.0, CELL_NAME), l.ink, a);
                }
            }
        }
        if matches!(b.typing, Some((Field::Name, _)))
            && let Some(r) = b.typing_at()
        {
            self.round(r, l.raise, 1.0);
            self.outline(r, l.accent, 1.0);
        }
        if let Some(r) = b.drawn_box() {
            self.fill(r, l.accent, 0.12);
            self.outline_square(r, l.accent, 0.9);
        }
        self.words_instead(b);
        if b.drop == Some(Mark::Here) {
            self.outline(f.files.inset(2.0), l.accent, 0.8);
        }
        if let Some(thumb) = f.thumb(n, b.tab().by) {
            let hot = matches!(b.hover, Hit::Thumb | Hit::Track(_)) || b.drags_thumb();
            let w = if hot { 8.0 } else { 4.0 };
            self.round(Rect::new(thumb.right() - w - 2.0, thumb.y + 2.0, w, thumb.h - 4.0), l.ink, if hot { 0.45 } else { 0.25 });
        }
        self.unclip();
        b.ends = ends;
        if f.head.h > 0.0 {
            self.head(b);
        }
    }

    fn head(&self, b: &Browser) {
        let (l, f) = (&self.look, &b.frame);
        self.fill(f.head, l.back, 1.0);
        let sort = b.tab().sort;
        for (by, col) in By::ALL.into_iter().zip(f.columns()) {
            let Some((x, w)) = col else { continue };
            let r = Rect::new(x, f.head.y, w, f.head.h);
            if b.hover == Hit::Head(by) {
                self.fill(r, l.ink, 0.05);
            }
            let name = match by {
                By::Name => "NAME",
                By::Date => "CHANGED",
                By::Kind => "TYPE",
                By::Size => "SIZE",
            };
            let on = sort.by == by;
            let wide = self.measure(name, &self.fonts.title);
            let at = if by == By::Size { r.right() - 10.0 - wide } else { x + if by == By::Name { 12.0 } else { 8.0 } };
            self.text(name, &self.fonts.title, Rect::new(at, r.y, wide + 4.0, r.h), if on { l.accent } else { l.dim }, 1.0);
            if on {
                let (x, y) = (if by == By::Size { at - 10.0 } else { at + wide + 9.0 }, r.y + r.h / 2.0);
                let s = if sort.down { 1.0 } else { -1.0 };
                self.line((x - 3.5, y - s * 2.0), (x, y + s * 2.0), l.accent, 1.0, 1.3);
                self.line((x, y + s * 2.0), (x + 3.5, y - s * 2.0), l.accent, 1.0, 1.3);
            }
        }
        self.fill(Rect::new(f.head.x, f.head.bottom() - 1.0, f.head.w, 1.0), l.line, 0.7);
    }

    /// Where no files are: why.
    fn words_instead(&self, b: &Browser) {
        let t = b.tab();
        if !t.shown.is_empty() {
            return;
        }
        let words = match t.state {
            State::Reading if t.slow => "Reading…".to_string(),
            State::Reading => return,
            State::Trouble(why) => why.words(),
            _ if !t.filter.is_empty() => format!("Nothing here has “{}” in its name", t.filter),
            _ => "Nothing in this folder".to_string(),
        };
        let r = b.frame.files;
        self.text(&words, &self.fonts.middle, Rect::new(r.x + 16.0, r.y, r.w - 32.0, r.h.min(220.0)), self.look.dim, 1.0);
    }

    fn foot(&self, b: &Browser) {
        let (l, f) = (&self.look, &b.frame);
        self.fill(f.foot, l.back, 1.0);
        self.fill(Rect::new(f.foot.x, f.foot.y, f.foot.w, 1.0), l.line, 0.7);
        let t = b.tab();
        let words = match (t.chosen, t.state) {
            (_, State::Trouble(_)) => String::new(),
            (_, State::Reading) => String::new(),
            ((0, _), s) => items(t.shown.len()) + if s == State::Part { " so far" } else { "" },
            ((n, Some(bytes)), _) => format!("{} of {} selected   {}", count_words(n), count_words(t.shown.len()), size_words(bytes)),
            ((n, None), _) => format!("{} of {} selected", count_words(n), count_words(t.shown.len())),
        };
        let room = Rect::new(f.foot.x + 12.0, f.foot.y, (f.way(0).x - f.foot.x - 24.0).max(0.0), f.foot.h);
        match &b.said {
            Some(said) => self.text(said, &self.fonts.small, room, l.accent, 1.0),
            None => self.text(&words, &self.fonts.small, room, l.soft, 1.0),
        }
        for i in 0..2 {
            let r = f.way(i);
            let on = (f.view == View::List) == (i == 0);
            if on || b.hover == Hit::Way(i) {
                self.round(r, l.ink, if on { 0.1 } else { 0.06 });
            }
            let ink = if on { l.accent } else { l.soft };
            let (x, y) = middle(r);
            for s in [-1.0f32, 0.0, 1.0] {
                if i == 0 {
                    self.line((x - 6.0, y + s * 4.0), (x + 6.0, y + s * 4.0), ink, 1.0, 1.2);
                }
            }
            if i == 1 {
                for (dx, dy) in [(-5.5, -5.5), (0.5, -5.5), (-5.5, 0.5), (0.5, 0.5)] {
                    self.outline_square(Rect::new(x + dx, y + dy, 5.0, 5.0), ink, 1.0);
                }
            }
        }
    }

    fn outline_square(&self, r: Rect, rgb: u32, a: f32) {
        let b = self.ink(rgb, a);
        // SAFETY: as above.
        unsafe { self.dc.DrawRectangle(&to(r.inset(0.5)), b, 1.0, None) };
    }

    fn clip(&self, r: Rect) {
        // SAFETY: undone by `unclip`.
        unsafe { self.dc.PushAxisAlignedClip(&to(r), D2D1_ANTIALIAS_MODE_ALIASED) };
    }
    fn unclip(&self) {
        // SAFETY: undoes `clip`.
        unsafe { self.dc.PopAxisAlignedClip() };
    }
}

fn to(r: Rect) -> D2D_RECT_F {
    rect(r.x, r.y, r.w, r.h)
}

fn middle(r: Rect) -> (f32, f32) {
    // On half a pixel, where a thin line is one pixel and not two dim ones.
    ((r.x + r.w / 2.0).floor() + 0.5, (r.y + r.h / 2.0).floor() + 0.5)
}

fn fonts(gpu: &Gpu, l: &Look) -> Result<Fonts> {
    let one = |weight: i32, size: f32| -> Result<IDWriteTextFormat> {
        let f = gpu.cut_font(&l.ui, weight, size)?;
        // SAFETY: our own format, as below.
        unsafe { f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)? };
        Ok(f)
    };
    let (name, middle, under, small, right, title) = (one(400, 13.5)?, one(400, 13.5)?, one(400, 12.5)?, one(400, 12.5)?, one(400, 12.5)?, one(600, 10.5)?);
    // SAFETY: as above.
    unsafe {
        name.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        middle.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        under.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        under.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        under.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    }
    Ok(Fonts { name, middle, under, small, right, title })
}

/// A file's time as Windows writes it where you are.
fn date_words(time: u64) -> String {
    let ft = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let (mut day, mut hour) = ([0u16; 80], [0u16; 80]);
    // SAFETY: fills our own structs and buffers.
    let (d, h) = unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).is_err() {
            return String::new();
        }
        (GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&here), PCWSTR::null(), Some(&mut day), PCWSTR::null()), GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&here), PCWSTR::null(), Some(&mut hour)))
    };
    let text = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize]);
    format!("{}  {}", text(&day, d), text(&hour, h))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
    use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_MAP_OPTIONS_READ};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

    use crate::browser::Mods;
    use crate::common::{Event, Post};
    use crate::side::{Group, Place};
    use crate::testbox;

    /// Draws without a window, until every picture has come.
    pub fn picture(p: &mut Painter, pics: &mut Pics, b: &mut Browser, common: &Common, scale: f32, heard: &std::sync::mpsc::Receiver<Event>) -> (Vec<u8>, u32, u32) {
        let (w, h) = ((b.frame.w * scale) as u32, (b.frame.h * scale) as u32);
        let props = |options| D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: options, ..Default::default() };
        // SAFETY: draws into our own pictures and copies one out.
        unsafe {
            let target = p.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET)).unwrap();
            p.dc.SetTarget(&target);
            let began = Instant::now();
            loop {
                p.dc.BeginDraw();
                let wants = p.window(b, common, pics, scale);
                p.dc.EndDraw(None, None).unwrap();
                let none = wants.is_empty();
                pics.want(1, wants);
                if none && pics.all_here() {
                    break;
                }
                assert!(began.elapsed() < Duration::from_secs(20), "pictures never came");
                while let Ok(e) = heard.recv_timeout(Duration::from_millis(20)) {
                    if let Event::Picture(id, pixels) = e {
                        pics.take(&p.gpu, &p.dc, id, pixels);
                    }
                }
            }
            let copy = p.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)).unwrap();
            copy.CopyFromBitmap(None, &target, None).unwrap();
            let map = copy.Map(D2D1_MAP_OPTIONS_READ).unwrap();
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                out.extend_from_slice(std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), (w * 4) as usize));
            }
            out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            copy.Unmap().unwrap();
            (out, w, h)
        }
    }

    /// `NIGHTSKY_FILES_SEE` names the folder the pictures go to.
    fn see(name: &str, (pixels, w, h): &(Vec<u8>, u32, u32)) {
        if let Some(dir) = std::env::var_os("NIGHTSKY_FILES_SEE") {
            nightsky_win::image::save_png(&std::path::Path::new(&dir).join(name), pixels, *w, *h).unwrap();
        }
    }

    /// Times, from `cargo test --release`.
    #[test]
    #[ignore = "times frames"]
    fn how_quick_a_frame_is() {
        let _com = crate::shell::Com::new();
        let files = testbox::Box::new("frames");
        for i in 0..2000 {
            files.file(&format!("file {i:06}.{}", ["txt", "png", "pdf", "csv", "html", "zip", "rs", "md"][i % 8]), b"abc");
        }
        let (to, heard) = channel();
        let post = Post::new(to, HWND::default());
        let mut common = Common::new(post.clone());
        let mut pics = Pics::new(move |id, pixels| post.send(Event::Picture(id, pixels)));
        let mut p = Painter::new(&common.look).unwrap();
        let mut b = Browser::new(&mut common, files.dir.clone(), None, 1100.0, 700.0);
        while b.tab().state != State::Whole {
            if let Ok(Event::Read(r)) = heard.recv_timeout(Duration::from_millis(50)) {
                b.heard(&common, r);
            }
        }
        picture(&mut p, &mut pics, &mut b, &common, 1.5, &heard);
        for (what, step) in [("still", 0.0), ("slow", 3.0), ("quick", 200.0)] {
            let (mut ours, mut all) = (Duration::ZERO, Duration::ZERO);
            // SAFETY: draws into a picture of our own.
            unsafe {
                let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
                let target = p.dc.CreateBitmap(D2D_SIZE_U { width: 1650, height: 1050 }, None, 0, &props).unwrap();
                p.dc.SetTarget(&target);
                for i in 0..200 {
                    b.tabs[0].by = f64::from(i) * step;
                    let began = Instant::now();
                    p.dc.BeginDraw();
                    p.window(&mut b, &common, &mut pics, 1.5);
                    ours += began.elapsed();
                    p.dc.EndDraw(None, None).unwrap();
                    all += began.elapsed();
                }
            }
            println!("{what}: {:.2} ms ours, {:.2} ms with Windows'", ours.as_secs_f64() * 5.0, all.as_secs_f64() * 5.0);
        }
    }

    #[test]
    fn it_draws_a_folder_every_way() {
        let _com = crate::shell::Com::new();
        let files = testbox::Box::new("draw");
        for f in ["Album art", "Clients", "Letters"] {
            files.folder(f);
        }
        for (i, f) in ["Harbour at dusk.png", "Ridge.png", "Tall tower.png"].iter().enumerate() {
            let (w, h) = [(480u32, 300u32), (400, 400), (200, 420)][i];
            let pixels: Vec<u8> = (0..w * h).flat_map(|p| [(p % w * 255 / w) as u8, (p / w * 255 / h) as u8, (70 * (i + 1)) as u8, 255]).collect();
            nightsky_win::image::save_png(&files.dir.join(f), &pixels, w, h).unwrap();
        }
        files.file("Minutes of the March meeting, second version.txt", &[b'a'; 4200]);
        files.file("Plan.txt", &[b'a'; 820]);
        files.file("numbers.csv", &[b'a'; 90_000]);
        files.file("page.html", b"<p>");
        files.file("archive.zip", &[0; 2_400_000]);
        files.file("secret.ini", b"x");
        files.hide("secret.ini");
        let (to, heard) = channel();
        let post = Post::new(to, HWND::default());
        let mut common = Common::new(post.clone());
        common.habits.hidden = true;
        common.places = vec![
            Place { group: Group::Pinned, name: "Made up".into(), path: files.dir.clone(), room: None },
            Place { group: Group::Folders, name: "Clients".into(), path: files.dir.join("Clients"), room: None },
            Place { group: Group::Folders, name: "Letters".into(), path: files.dir.join("Letters"), room: None },
            Place { group: Group::Drives, name: "Made-up drive".into(), path: files.dir.join("Album art"), room: Some((30, 100)) },
            Place { group: Group::Drives, name: "A full one".into(), path: files.dir.join("nowhere"), room: Some((3, 100)) },
        ];
        let mut pics = Pics::new(move |id, pixels| post.send(Event::Picture(id, pixels)));
        let mut p = Painter::new(&common.look).unwrap();
        let mut b = Browser::new(&mut common, files.dir.clone(), None, 960.0, 560.0);
        let files_dir = files.dir.clone();
        b.open_tab(&mut common, files_dir, Some("Plan.txt".into()));
        let began = Instant::now();
        while b.tab().state != State::Whole {
            assert!(began.elapsed() < Duration::from_secs(10));
            if let Ok(Event::Read(r)) = heard.recv_timeout(Duration::from_millis(50)) {
                b.heard(&common, r);
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        let list = picture(&mut p, &mut pics, &mut b, &common, 1.5, &heard);
        see("list.png", &list);
        // The selected row is another colour than the one under it.
        let row = |pic: &(Vec<u8>, u32, u32), place: usize| {
            let c = b.frame.cell(place, 0.0);
            let i = (((c.y + 4.0) * 1.5) as usize * pic.1 as usize + ((c.right() - 40.0) * 1.5) as usize) * 4;
            pic.0[i..i + 3].to_vec()
        };
        let place = b.tab().place().expect("Plan.txt is selected");
        assert_ne!(row(&list, place), row(&list, place + 1));
        assert_eq!(b.ends.len(), b.tab().shown.len());
        assert_eq!(b.crumbs.last().map(|c| c.path.clone()), Some(files.dir.clone()));
        b.hover = Hit::Caption(2);
        b.set_view(&mut common, View::Grid(1));
        b.down(&mut common, b.frame.files.x + 30.0, b.frame.files.y + 40.0, Mods::default(), false);
        let grid = picture(&mut p, &mut pics, &mut b, &common, 1.5, &heard);
        see("grid.png", &grid);
        b.resize(420.0, 360.0);
        b.say("Copied".into());
        let small = picture(&mut p, &mut pics, &mut b, &common, 1.0, &heard);
        see("small.png", &small);
        common.look.read(&serde_json::json!({ "back": 0xF7F3EC, "raise": 0xEDE7DC, "line": 0xD8CFC0, "ink": 0x221A14, "soft": 0x55493E, "dim": 0x8A7D6E, "accent": 0xC2410C }));
        p.set_look(&common.look);
        b.set_view(&mut common, View::List);
        b.resize(960.0, 420.0);
        b.go(&common, files.dir.join("Letters"), None);
        while b.tab().state != State::Whole {
            if let Ok(Event::Read(r)) = heard.recv_timeout(Duration::from_millis(50)) {
                b.heard(&common, r);
            }
        }
        see("light.png", &picture(&mut p, &mut pics, &mut b, &common, 1.0, &heard));
    }

    #[test]
    fn a_date_is_a_day_and_a_time() {
        // Noon on 1 March 2024, UTC.
        let words = date_words(133_537_680_000_000_000);
        assert!(words.contains("2024") || words.contains("24"), "{words}");
        assert_eq!(&*date_words(u64::MAX), "");
    }
}
