//! Project Night Sky's own Alt+Tab: a steel rail across the screen with a live picture of
//! every window. Windows composes the pictures itself (a thumbnail costs us
//! nothing a frame), so they sit in a clear window under the wheel's: the rail
//! leaves holes for them, and only the armour round them is ours to draw.

use std::collections::HashMap;

use nightsky_theme::Theme;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;

use nightsky_engine::SwitchBackground;

use super::gfx::{Gfx, rect};
use super::overview::{OverState, Overview};
use super::spread::{self, NAME};
use super::kit::{BLACK, Draw, Surface, brackets, by_turns, clamp01, cut_corners, fitted_small, lit_part, lock_tab, size, surface, tab_lamp};
use super::mass::{Class, on_pixels};
use super::spring::Spring;
use super::unit::Pictures;

/// One window you can switch to.
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchItem {
    pub hwnd: isize,
    pub title: String,
    pub app: String,
    /// A picture's name for its app's icon.
    pub icon: String,
    /// Where it is on screen, in pixels.
    pub at: (i32, i32, i32, i32),
    pub minimized: bool,
    /// It runs as administrator: Windows keeps the dial from it once it's in front.
    pub above_us: bool,
}

/// Says so for a window running as administrator.
pub(super) const ABOVE_US: &str = "Runs as admin: Night Sky can't reach it once it's in front";

/// What the app tells the switcher.
#[derive(Clone, Debug, PartialEq)]
pub enum SwitchShow {
    Open { items: Vec<SwitchItem>, index: usize },
    /// All windows at once, with the desktops ([`super::overview`]): what it
    /// shows now. The first opens it.
    Overview(Box<OverState>),
    /// A window let go over a desktop or a screen couldn't go there.
    Refused(isize),
    Move(usize),
    /// `picked`: the chosen window flies home; otherwise the rail just shuts.
    Close { picked: bool },
    /// A window was closed from the switcher: the list closes up round where
    /// it was, and `index` is the chosen one's place in what's left.
    Remove { hwnd: isize, index: usize },
}

/// How the switcher takes the pointer and what's behind it: `[switcher]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchLook {
    pub background: nightsky_engine::SwitchBackground,
    /// Over a window the pointer marks it, a click picks, the wheel moves.
    pub mouse: bool,
    /// A middle click closes a window, and the one under the pointer has an X.
    pub close: bool,
}

impl Default for SwitchLook {
    fn default() -> Self {
        Self::of(&nightsky_engine::SwitcherSettings::default())
    }
}

impl SwitchLook {
    pub fn of(s: &nightsky_engine::SwitcherSettings) -> Self {
        Self { background: s.background(), mouse: s.mouse, close: s.close }
    }

    /// Whether there's an X on the window under the pointer.
    pub fn x(&self) -> bool {
        self.mouse && self.close
    }
}

/// What the pointer is over on the switcher: a window's card, or its X.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchHit {
    Card(usize),
    Close(usize),
}

impl SwitchHit {
    pub fn index(self) -> usize {
        match self {
            Self::Card(i) | Self::Close(i) => i,
        }
    }
}

/// The X on a card, its middle and its radius in DIPs, from its top right.
pub(super) const X_IN: f32 = 17.0;
pub(super) const X_RADIUS: f32 = 11.0;

/// Whether `(x, y)` is in the convex outline `points` (either way round).
pub(super) fn inside(points: &[(f32, f32)], x: f32, y: f32) -> bool {
    let n = points.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0f32;
    for k in 0..n {
        let (a, b) = (points[k], points[(k + 1) % n]);
        let cross = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

/// Draws the X that closes a window, at `(cx, cy)`.
pub(super) fn draw_x(g: &Gfx, tk: &Theme, cx: f32, cy: f32, a: f32) {
    g.circle(cx, cy, X_RADIUS, tk.accent, a);
    let arm = X_RADIUS * 0.42;
    g.line((cx - arm, cy - arm), (cx + arm, cy + arm), tk.on_accent, a, 2.0);
    g.line((cx - arm, cy + arm), (cx + arm, cy - arm), tk.on_accent, a, 2.0);
}

/// What the pointer is over, of `drawn` (front last) and the X at `x`.
pub(super) fn hit_of(drawn: &[(usize, Vec<(f32, f32)>)], x_at: Option<(usize, f32, f32)>, px: f32, py: f32) -> Option<SwitchHit> {
    if let Some((i, cx, cy)) = x_at {
        if (px - cx).hypot(py - cy) <= X_RADIUS + 3.0 {
            return Some(SwitchHit::Close(i));
        }
    }
    drawn.iter().rev().find(|(_, pts)| inside(pts, px, py)).map(|(i, _)| SwitchHit::Card(*i))
}

/// How dark the screen goes behind it with the background dimmed.
pub(super) const DIM: f32 = 0.55;

/// Cards drawn each side of the chosen one. Thumbnails are only kept for these.
const REACH: i32 = 4;
const GAP: f32 = 26.0;

#[derive(Default)]
struct Thumbs {
    live: HashMap<isize, isize>,
}

impl Thumbs {
    fn clear(&mut self) {
        for (_, thumb) in self.live.drain() {
            // SAFETY: a handle we registered.
            let _ = unsafe { DwmUnregisterThumbnail(thumb) };
        }
    }

    /// A fresh picture of a window, which is over all the others, and the
    /// one it had, to let go of once the new one is in place.
    fn raise(&mut self, target: HWND, hwnd: isize) -> Option<isize> {
        let old = self.live.remove(&hwnd)?;
        if self.get(target, hwnd).is_none() {
            self.live.insert(hwnd, old);
            return None;
        }
        Some(old)
    }

    fn get(&mut self, target: HWND, hwnd: isize) -> Option<isize> {
        if let Some(t) = self.live.get(&hwnd) {
            return Some(*t);
        }
        // SAFETY: both are top-level windows; a window that closed just fails.
        let thumb = unsafe { DwmRegisterThumbnail(target, HWND(hwnd as *mut _)) }.ok()?;
        self.live.insert(hwnd, thumb);
        Some(thumb)
    }
}

pub struct Switcher {
    items: Vec<SwitchItem>,
    index: usize,
    /// How open the rail is, and where it's centred (in cards).
    open: Spring,
    pos: Spring,
    /// A window closed from the rail leaves a gap at `gap_at` that closes
    /// up: the cards from there on stand this many places further along.
    gap: Spring,
    gap_at: usize,
    closing: bool,
    picked: bool,
    thumbs: Thumbs,
    /// What the frosted rail and the holes were last set to.
    calm: bool,
    look: SwitchLook,
    /// The card under the pointer.
    hover: Option<usize>,
    /// The cards as last drawn, front last, and the X if one was.
    drawn: Vec<(usize, Vec<(f32, f32)>)>,
    x_at: Option<(usize, f32, f32)>,
    /// In rows ([`spread`]) instead of on the rail: where each stands on a
    /// screen this size, and where they stood before one was closed.
    spread: bool,
    /// The chosen one's picture is over the others, on its way home.
    raised: bool,
    rows: (f32, f32, Vec<(D2D_RECT_F, usize)>),
    stood: HashMap<isize, D2D_RECT_F>,
    /// The mark round the chosen one, sliding from the one before.
    mark: Spring,
    mark_from: usize,
    /// All windows at once, while that's what is up.
    pub(super) over: Overview,
}

impl Switcher {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            index: 0,
            open: Spring::heavy(0.0),
            pos: Spring::mass(0.0, Class::Detent),
            gap: Spring::mass(0.0, Class::Detent),
            gap_at: 0,
            closing: false,
            picked: false,
            thumbs: Thumbs::default(),
            calm: false,
            look: SwitchLook::default(),
            hover: None,
            drawn: Vec::new(),
            x_at: None,
            spread: false,
            raised: false,
            rows: Default::default(),
            stood: HashMap::new(),
            mark: Spring::mass(1.0, Class::Detent),
            mark_from: 0,
            over: Overview::new(),
        }
    }

    pub fn set_spread(&mut self, spread: bool) {
        self.spread = spread;
        spread::note(&[]);
    }

    /// Works out where each window stands in its rows, when that changed.
    fn set_rows(&mut self, vw: f32, vh: f32, scale: f32) {
        if !self.spread || (self.rows.2.len() == self.items.len() && (self.rows.0, self.rows.1) == (vw, vh)) {
            return;
        }
        let sizes: Vec<(f32, f32)> = self.items.iter().map(|i| ((i.at.2 - i.at.0) as f32 / scale, (i.at.3 - i.at.1) as f32 / scale)).collect();
        self.rows = (vw, vh, spread::places(&sizes, spread::area(vw, vh)));
        spread::note(&self.rows.2);
    }

    /// Where window `i` stands in its row, on its way from where it stood.
    fn standing(&self, i: usize) -> D2D_RECT_F {
        let Some(&(to, _)) = self.rows.2.get(i) else { return D2D_RECT_F::default() };
        match self.stood.get(&self.items[i].hwnd) {
            Some(from) if self.gap.value.abs() > 0.001 => between(to, *from, self.gap.value),
            _ => to,
        }
    }

    pub fn set_calm(&mut self, calm: bool) {
        self.calm = calm;
    }

    pub fn set_look(&mut self, look: SwitchLook) {
        self.look = look;
        self.over.set_look(look);
    }

    /// Marks the card under the pointer; true if that changed.
    pub fn hover(&mut self, hover: Option<usize>) -> bool {
        let hover = hover.filter(|i| *i < self.items.len() && !self.closing);
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// What's at `(x, y)` in the rail's window, in DIPs, as last drawn.
    pub fn hit(&self, x: f32, y: f32) -> Option<SwitchHit> {
        if !self.active() || self.closing {
            return None;
        }
        hit_of(&self.drawn, self.x_at, x, y)
    }

    /// The window at `i` in the list.
    pub fn hwnd(&self, i: usize) -> Option<isize> {
        self.items.get(i).map(|i| i.hwnd)
    }

    /// How far along card `i` stands, the gap a closed window left counted.
    fn along(&self, i: usize) -> f32 {
        i as f32 + if i >= self.gap_at { self.gap.value } else { 0.0 }
    }

    /// The icons it wants.
    pub fn wanted(&self) -> impl Iterator<Item = &str> {
        self.items.iter().map(|i| i.icon.as_str()).chain(self.over.wanted())
    }

    pub fn apply(&mut self, show: SwitchShow) {
        match show {
            SwitchShow::Overview(state) => {
                if !self.items.is_empty() {
                    self.thumbs.clear();
                    self.items.clear();
                }
                self.over.show(*state);
            }
            SwitchShow::Refused(hwnd) => self.over.refused(hwnd),
            SwitchShow::Close { picked } if self.over.active() => self.over.close(picked),
            SwitchShow::Open { items, index } => {
                self.over.cut();
                self.rows.2.clear();
                self.stood.clear();
                self.mark.snap(1.0);
                self.items = items;
                self.index = index.min(self.items.len().saturating_sub(1));
                self.pos.snap(self.index as f32);
                self.open.snap(0.0);
                self.open.to(1.0);
                self.closing = false;
                self.picked = false;
                self.gap.snap(0.0);
                self.hover = None;
                self.drawn.clear();
                self.x_at = None;
            }
            SwitchShow::Move(index) => {
                self.mark_from = self.index;
                self.mark.snap(0.0);
                self.mark.to(1.0);
                self.index = index.min(self.items.len().saturating_sub(1));
                self.pos.to(self.index as f32);
            }
            SwitchShow::Close { picked } => {
                self.closing = true;
                self.raised = false;
                self.picked = picked;
                self.hover = None;
                self.open.to(0.0);
            }
            SwitchShow::Remove { hwnd, index } => {
                let Some(at) = self.items.iter().position(|i| i.hwnd == hwnd) else { return };
                if let Some(t) = self.thumbs.live.remove(&hwnd) {
                    // SAFETY: a handle we registered.
                    let _ = unsafe { DwmUnregisterThumbnail(t) };
                }
                if self.spread {
                    self.stood = (0..self.items.len().min(self.rows.2.len())).map(|i| (self.items[i].hwnd, self.standing(i))).collect();
                    self.rows.2.clear();
                    self.mark.snap(1.0);
                }
                self.items.remove(at);
                self.hover = None;
                self.drawn.clear();
                self.x_at = None;
                if self.items.is_empty() {
                    return;
                }
                let old = self.index;
                self.index = index.min(self.items.len() - 1);
                // The cards past it stay where they were and close up, as
                // the rail moves on to the chosen one in step with them.
                self.gap_at = at;
                self.gap.snap(1.0);
                self.gap.to(0.0);
                // Where it stood (the rail's place is the chosen card's number).
                self.pos.rebase(old as f32 - self.pos.target);
                self.pos.to(self.index as f32);
            }
        }
    }

    pub fn active(&self) -> bool {
        !self.items.is_empty() || self.over.active()
    }

    pub fn moving(&self) -> bool {
        self.over.moving() || !self.items.is_empty() && (!self.open.settled() || !self.pos.settled() || !self.gap.settled() || !self.mark.settled() || self.closing)
    }

    pub fn step(&mut self, dt: f32) {
        self.over.step(dt);
        if self.items.is_empty() {
            return;
        }
        self.open.step(dt);
        self.pos.step(dt);
        self.gap.step(dt);
        self.mark.step(dt);
        // Gone once the Heavy close has fallen shut.
        if self.closing && self.open.settled() {
            self.thumbs.clear();
            self.items.clear();
            spread::note(&[]);
        }
    }

    /// Lets go of every picture (the graphics are going away).
    pub fn forget(&mut self) {
        self.thumbs.clear();
        self.over.forget();
    }

    /// Off at once, with no closing move.
    pub fn cut(&mut self) {
        self.over.cut();
        self.thumbs.clear();
        self.items.clear();
        self.closing = false;
        spread::note(&[]);
    }

    fn card_size(vw: f32) -> (f32, f32) {
        let w = (vw / 5.2).clamp(200.0, 340.0);
        (w, w * 0.625)
    }

    /// The chosen card's row, in DIPs: (row centre y, rail top, rail bottom).
    fn rail(vh: f32, card_h: f32) -> (f32, f32, f32) {
        let cy = vh * 0.46;
        (cy, cy - card_h / 2.0 - 52.0, cy + card_h / 2.0 + 116.0)
    }

    /// Where card `i` is this moment, in DIPs: between its window on screen
    /// and its place on the rail, its edges on whole device pixels.
    fn card(&self, i: usize, vw: f32, vh: f32, scale: f32, origin: (i32, i32)) -> (D2D_RECT_F, f32) {
        if self.spread {
            return self.spread_card(i, scale, origin);
        }
        let (cw, ch) = Self::card_size(vw);
        let (cy, ..) = Self::rail(vh, ch);
        let offset = self.along(i) - self.pos.value;
        let near = 1.0 - offset.abs().min(1.0);
        let grow = 1.0 + 0.16 * near;
        let (w, h) = (cw * grow, ch * grow);
        // The chosen card pushes its neighbours aside as it grows.
        let push = offset.signum() * (cw * 0.16 * (1.0 - near));
        let x = vw / 2.0 + offset * (cw + GAP) + push - w / 2.0;
        let slot = rect(x, cy - h / 2.0, w, h);
        let item = &self.items[i];
        // Windows arrive one after the other, the nearest first.
        let distance = (i as f32 - self.index as f32).abs();
        let chosen_home = self.closing && self.picked && i == self.index;
        let t = if self.calm {
            1.0
        } else if chosen_home {
            self.open.value
        } else {
            clamp01(self.open.value * 1.3 - distance * 0.06)
        };
        if item.minimized {
            return (on_device(slot, scale), t);
        }
        let home = rect((item.at.0 - origin.0) as f32 / scale, (item.at.1 - origin.1) as f32 / scale, (item.at.2 - item.at.0) as f32 / scale, (item.at.3 - item.at.1) as f32 / scale);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        (on_device(D2D_RECT_F { left: mix(home.left, slot.left), top: mix(home.top, slot.top), right: mix(home.right, slot.right), bottom: mix(home.bottom, slot.bottom) }, scale), t)
    }

    /// Where window `i` of the Spread is this moment: all of them leave
    /// their places on the screen together, and go home together.
    fn spread_card(&self, i: usize, scale: f32, origin: (i32, i32)) -> (D2D_RECT_F, f32) {
        let slot = self.standing(i);
        let item = &self.items[i];
        let t = if self.calm { 1.0 } else { self.open.value };
        if item.minimized {
            // Nowhere to come from: it grows into its place.
            let (cx, cy) = ((slot.left + slot.right) / 2.0, (slot.top + slot.bottom) / 2.0);
            return (on_device(between(D2D_RECT_F { left: cx, top: cy, right: cx, bottom: cy }, slot, 0.6 + 0.4 * t), scale), t);
        }
        let home = rect((item.at.0 - origin.0) as f32 / scale, (item.at.1 - origin.1) as f32 / scale, (item.at.2 - item.at.0) as f32 / scale, (item.at.3 - item.at.1) as f32 / scale);
        (on_device(between(home, slot, t), scale), t)
    }

    fn range(&self) -> std::ops::Range<usize> {
        if self.spread {
            return 0..self.items.len();
        }
        let at = self.pos.value.round() as i32;
        let len = self.items.len();
        // The list empties on closing while `pos` stays where it was.
        let from = ((at - REACH).max(0) as usize).min(len);
        let to = ((at + REACH + 1).max(0) as usize).min(len);
        from..to.max(from)
    }

    /// Moves the live pictures. `target` is the clear window under the wheel's.
    pub fn place(&mut self, target: HWND, vw: f32, vh: f32, scale: f32, origin: (i32, i32)) {
        if self.over.active() {
            return self.over.place(target, vw, vh, scale, origin);
        }
        self.set_rows(vw, vh, scale);
        let range = self.range();
        let shown: Vec<isize> = self.items[range.clone()].iter().map(|i| i.hwnd).collect();
        // Pictures that scrolled away are let go.
        let gone: Vec<isize> = self.thumbs.live.keys().filter(|h| !shown.contains(h)).copied().collect();
        for hwnd in gone {
            if let Some(t) = self.thumbs.live.remove(&hwnd) {
                // SAFETY: a handle we registered.
                let _ = unsafe { DwmUnregisterThumbnail(t) };
            }
        }
        // The chosen window flies home over the ones that fade.
        let mut old = None;
        if self.spread && self.closing && self.picked && !self.raised {
            self.raised = true;
            old = self.items.get(self.index).map(|i| i.hwnd).and_then(|h| self.thumbs.raise(target, h));
        }
        // The one made last is on top: the window in front, first on the list.
        for i in range.rev() {
            let (at, _) = self.card(i, vw, vh, scale, origin);
            let hwnd = self.items[i].hwnd;
            let Some(thumb) = self.thumbs.get(target, hwnd) else { continue };
            let inner = if self.spread { at } else { inset(at, 3.0) };
            // Every frame, so Windows is asked only when it has to be.
            let source = nightsky_win::window::picture_size(hwnd).unwrap_or_else(|| {
                // SAFETY: a live thumbnail handle.
                let s = unsafe { DwmQueryThumbnailSourceSize(thumb) }.unwrap_or_default();
                (s.cx, s.cy)
            });
            let (fw, fh) = (inner.right - inner.left, inner.bottom - inner.top);
            let fit = (fw / source.0.max(1) as f32).min(fh / source.1.max(1) as f32);
            let (w, h) = (source.0 as f32 * fit, source.1 as f32 * fit);
            let (x, y) = (inner.left + (fw - w) / 2.0, inner.top + (fh - h) / 2.0);
            let fade = if self.closing && !(self.picked && i == self.index) { self.open.value } else { 1.0 };
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: thumb_rect(x, y, w, h, scale),
                opacity: (fade.clamp(0.0, 1.0) * 255.0) as u8,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            // SAFETY: the properties are read during the call.
            let _ = unsafe { DwmUpdateThumbnailProperties(thumb, &props) };
        }
        if let Some(old) = old {
            // SAFETY: a handle we registered.
            let _ = unsafe { DwmUnregisterThumbnail(old) };
        }
    }

    pub fn draw(&mut self, g: &Gfx, scale: f32, origin: (i32, i32), pictures: &mut Pictures) {
        if !self.active() {
            return;
        }
        let (vw, vh) = size(g);
        let tk = g.theme.clone();
        let d = Draw { g, p: &tk, base: windows_numerics::Matrix3x2::identity() };
        d.reset();
        if self.over.active() {
            return self.over.draw(&d, scale, origin, pictures);
        }
        if self.spread {
            return self.draw_spread(&d, vw, vh, scale, origin, pictures);
        }
        let open = clamp01(self.open.value);
        let (_, ch) = Self::card_size(vw);
        let (cy, top, bottom) = Self::rail(vh, ch);
        // The rail opens from its middle line, like a visor: a Heavy open,
        // on whole device pixels, its impact a device pixel past each edge.
        let half = on_pixels((bottom - top) / 2.0 * open, scale) + self.open.impact_px() / scale;
        let middle = (top + bottom) / 2.0;
        let (rt, rb) = (middle - half, middle + half);
        let band = rail_outline(vw, rt, rb);

        let range = self.range();
        let cards: Vec<(usize, D2D_RECT_F)> = range.clone().map(|i| (i, self.card(i, vw, vh, scale, origin).0)).collect();
        let holes: Vec<Vec<(f32, f32)>> = cards.iter().map(|(_, r)| rect_points(inset(*r, 3.0))).collect();

        let surf: Surface = surface(g, tk.panel_material, tk.panel, tk.panel_opacity);
        // Behind it: the rail's own frost (as it always was), or the whole
        // screen blurred or dimmed round the windows' pictures.
        let screen = vec![(0.0, 0.0), (vw, 0.0), (vw, vh), (0.0, vh)];
        let blur = self.look.background == SwitchBackground::Blur;
        if let Some(glass) = &g.glass {
            let mut outlines = vec![if blur { &screen } else { &band }.iter().map(|p| (p.0 * g.scale, p.1 * g.scale)).collect::<Vec<_>>()];
            outlines.extend(holes.iter().map(|h| h.iter().map(|p| (p.0 * g.scale, p.1 * g.scale)).collect::<Vec<_>>()));
            glass.shapes(&outlines, if surf.blurred || blur { open } else { 0.0 });
        }
        let tint = match self.look.background {
            SwitchBackground::Blur => Some((tk.panel, 0.16)),
            SwitchBackground::Dim => Some((BLACK, DIM)),
            SwitchBackground::Style | SwitchBackground::Nothing => None,
        };
        if let Some((colour, a)) = tint {
            let mut figures = vec![screen.clone()];
            figures.extend(holes.iter().cloned());
            if let Some(shape) = g.polygons(&figures) {
                g.fill(&shape, colour, a * open);
            }
        }
        let mut figures = vec![band.clone()];
        figures.extend(holes.iter().cloned());
        if let Some(shape) = g.polygons(&figures) {
            g.fill(&shape, tk.plate_shade, solid(surf, tk.plate_opacity) * open);
        }
        rail_detail(&d, vw, rt, rb, open);

        self.drawn.clear();
        for (i, r) in cards.iter().rev().filter(|(i, _)| *i != self.index).chain(cards.iter().filter(|(i, _)| *i == self.index)) {
            self.frame(&d, *i, *r, pictures, open);
            self.drawn.push((*i, rect_points(*r)));
        }
        // The card under the pointer, and its X.
        self.x_at = None;
        if let Some((i, r)) = self.hover.and_then(|h| cards.iter().find(|(i, _)| *i == h)).filter(|_| !self.closing) {
            let a = clamp01(open * 1.6);
            if let Some(shape) = g.polygon(&rect_points(*r)) {
                g.stroke(&shape, tk.accent, a, 2.0);
            }
            if self.look.x() {
                let (cx, cy) = (r.right - X_IN, r.top + X_IN);
                draw_x(g, &tk, cx, cy, a);
                self.x_at = Some((*i, cx, cy));
            }
        }

        // What's chosen, under the row.
        if let Some(item) = self.items.get(self.index) {
            let a = clamp01(open * 2.0 - 1.0) * if self.closing { open } else { 1.0 };
            let text_top = cy + ch * 0.58 + 16.0;
            g.center(&item.title, &g.fonts.title, rect(vw * 0.2, text_top, vw * 0.6, 26.0), tk.ink, a);
            g.center(&item.app, &g.fonts.small, rect(vw * 0.2, text_top + 26.0, vw * 0.6, 20.0), tk.soft, a);
            if item.above_us {
                g.center(ABOVE_US, &g.fonts.tiny, rect(vw * 0.2, text_top + 46.0, vw * 0.6, 16.0), tk.signal, a);
            }
            let count = format!("{:02}/{:02}", self.index + 1, self.items.len());
            g.left("SWITCH", &g.fonts.tag, rect(46.0, rt + 14.0, 90.0, 16.0), tk.soft, a);
            if tk.kanji {
                g.left("切替", &g.fonts.kana, rect(46.0, rt + 30.0, 90.0, 14.0), tk.dim, a);
            }
            g.text(&count, &g.fonts.mono, rect(vw - 160.0, rt + 14.0, 114.0, 18.0), tk.signal, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
    }

    /// The Spread: the screen blurred and tinted round the live windows, each
    /// with its icon and name under it, and a mark round the chosen one.
    fn draw_spread(&mut self, d: &Draw, vw: f32, vh: f32, scale: f32, origin: (i32, i32), pictures: &mut Pictures) {
        let (g, tk) = (d.g, d.p);
        self.set_rows(vw, vh, scale);
        let open = clamp01(self.open.value);
        let cards: Vec<D2D_RECT_F> = self.range().map(|i| self.card(i, vw, vh, scale, origin).0).collect();
        let corners = |r: &D2D_RECT_F| [(r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom)];
        let round: Vec<[(f32, f32); 4]> = spread::around(rect(0.0, 0.0, vw, vh), &cards).iter().map(corners).collect();
        let background = self.look.background;
        if let Some(glass) = &g.glass {
            let outlines: Vec<Vec<(f32, f32)>> = round.iter().map(|q| q.iter().map(|p| (p.0 * g.scale, p.1 * g.scale)).collect()).collect();
            let blurred = matches!(background, SwitchBackground::Style | SwitchBackground::Blur);
            glass.shapes(&outlines, if blurred { open } else { 0.0 });
        }
        let tint = match background {
            SwitchBackground::Style | SwitchBackground::Blur => Some((tk.panel, 0.42)),
            SwitchBackground::Dim => Some((BLACK, DIM)),
            SwitchBackground::Nothing => None,
        };
        if let Some((colour, a)) = tint {
            g.fill_quads(&round, colour, a * open);
        }
        // Names come in once the windows are nearly there.
        let names = if self.closing { 0.0 } else { clamp01(open * 3.0 - 2.0) };
        self.drawn.clear();
        self.x_at = None;
        for (i, r) in cards.iter().enumerate().rev() {
            self.drawn.push((i, corners(r).to_vec()));
            let chosen = i == self.index;
            g.stroke_round(*r, 2.0, tk.line, 0.5 * names, 1.0);
            let item = &self.items[i];
            let name = if item.title.is_empty() { &item.app } else { &item.title };
            let room = (r.right - r.left).max(150.0);
            let (cx, top) = ((r.left + r.right) / 2.0, r.bottom + NAME.0);
            let wide = (g.width_of(name, &g.fonts.small) + 2.0).min(room - 26.0);
            let left = cx - (wide + 26.0) / 2.0;
            let a = names * if chosen { 1.0 } else { 0.8 };
            let spot = rect(left, top + 3.0, 20.0, 20.0);
            match pictures(g, &item.icon) {
                Some((bitmap, bw, bh, fade)) => fitted_small(g, &bitmap, bw, bh, spot, a * fade),
                None => g.icon("window", left + 10.0, top + 13.0, 14.0, tk.soft, a),
            }
            g.left(name, &g.fonts.small, rect(left + 26.0, top, wide, NAME.1), if chosen { tk.ink } else { tk.soft }, a);
        }
        // The mark slides to the one chosen.
        if let (Some(to), true) = (cards.get(self.index), names > 0.0) {
            let from = cards.get(self.mark_from).unwrap_or(to);
            let r = inset(between(*from, *to, self.mark.value), -5.0);
            g.stroke_round(r, 7.0, tk.accent, names, 3.0);
            if self.items[self.index].above_us {
                g.center(ABOVE_US, &g.fonts.tiny, rect(vw * 0.2, vh - 34.0, vw * 0.6, 16.0), tk.signal, names);
            }
        }
        if let Some((i, r)) = self.hover.and_then(|h| cards.get(h).map(|r| (h, r))).filter(|_| !self.closing) {
            g.stroke_round(inset(*r, -2.0), 4.0, tk.accent, 0.7 * names, 1.5);
            if self.look.x() {
                let (cx, cy) = (r.right - X_IN, r.top + X_IN);
                draw_x(g, tk, cx, cy, names);
                self.x_at = Some((i, cx, cy));
            }
        }
    }

    /// A card's armour: an outline, and for the chosen one the brackets and LOCK ON tab.
    fn frame(&self, d: &Draw, i: usize, r: D2D_RECT_F, pictures: &mut Pictures, open: f32) {
        let (g, tk) = (d.g, d.p);
        let chosen = i == self.index;
        let item = &self.items[i];
        let a = if self.closing && !(self.picked && chosen) { open } else { clamp01(open * 1.6) };
        let inner = inset(r, 3.0);
        let outer = rect_points(r);
        let inner_pts = rect_points(inner);
        let mut figures = vec![outer.clone()];
        figures.push(inner_pts);
        if let Some(rim) = g.polygons(&figures) {
            g.fill(&rim, if chosen { tk.hot_shade } else { tk.plate_shade }, a);
            if chosen {
                if let Some(lit) = g.polygon(&lit_part(&outer)) {
                    g.push_shape(&rim);
                    g.fill(&lit, tk.hot_lit, a);
                    g.pop_shape();
                }
            } else if let Some(lit) = g.polygon(&lit_part(&outer)) {
                g.push_shape(&rim);
                g.fill(&lit, tk.plate_lit, tk.plate_lit_mix * a);
                g.pop_shape();
            }
        }
        if let Some(shape) = g.polygon(&outer) {
            g.stroke(&shape, tk.outline, a, tk.outline_width);
        }

        // The app's icon rides on the card's corner.
        let badge = rect(r.left - 8.0, r.bottom - 34.0, 42.0, 42.0);
        if let Some(plate) = g.polygon(&rect_points(badge)) {
            g.fill(&plate, tk.screen, a);
            g.stroke(&plate, if chosen { tk.hot_line } else { tk.line_strong }, a, 1.0);
        }
        if let Some((bitmap, bw, bh, fade)) = pictures(g, &item.icon) {
            fitted_small(g, &bitmap, bw, bh, inset(badge, 6.0), a * fade);
        } else {
            g.icon("window", (badge.left + badge.right) / 2.0, (badge.top + badge.bottom) / 2.0, 17.0, tk.soft, a);
        }

        if chosen {
            let reach = 14.0 + 6.0 * (1.0 - clamp01((open - 0.8) / 0.2));
            brackets(g, r, 9.0, reach, tk.accent, a, 2.0);
            tab_lamp(g, lock_tab(g, r.right, r.top - 5.0, tk.accent, tk.on_accent, a), a);
        }
    }
}

/// A live picture's rectangle (DIPs) in pixels at `scale`: each edge on the
/// nearest pixel (it was cut down to the one before).
fn thumb_rect(x: f32, y: f32, w: f32, h: f32, scale: f32) -> RECT {
    RECT { left: (x * scale).round() as i32, top: (y * scale).round() as i32, right: ((x + w) * scale).round() as i32, bottom: ((y + h) * scale).round() as i32 }
}

/// Part `t` of the way from `a` to `b`.
fn between(a: D2D_RECT_F, b: D2D_RECT_F, t: f32) -> D2D_RECT_F {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    D2D_RECT_F { left: mix(a.left, b.left), top: mix(a.top, b.top), right: mix(a.right, b.right), bottom: mix(a.bottom, b.bottom) }
}

/// `r` with its edges on whole device pixels at `scale`.
fn on_device(r: D2D_RECT_F, scale: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: on_pixels(r.left, scale), top: on_pixels(r.top, scale), right: on_pixels(r.right, scale), bottom: on_pixels(r.bottom, scale) }
}

fn inset(r: D2D_RECT_F, by: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: r.left + by, top: r.top + by, right: r.right - by, bottom: r.bottom - by }
}

/// A rectangle with two corners cut on its long diagonal: the wheel's plate corner.
fn rect_points(r: D2D_RECT_F) -> Vec<(f32, f32)> {
    cut_corners(r, 9.0, 0.2)
}

/// The rail runs off both sides of the screen, its ends stepped.
fn rail_outline(vw: f32, top: f32, bottom: f32) -> Vec<(f32, f32)> {
    let step = 26.0f32.min((bottom - top) / 3.0);
    vec![(-4.0, top + step), (34.0, top + step), (34.0 + step, top), (vw - 34.0 - step, top), (vw - 34.0, top + step), (vw + 4.0, top + step), (vw + 4.0, bottom - step), (vw - 34.0, bottom - step), (vw - 34.0 - step, bottom), (34.0 + step, bottom), (34.0, bottom - step), (-4.0, bottom - step)]
}

fn solid(s: Surface, opacity: f32) -> f32 {
    if s.blurred { opacity } else { 1.0 }
}

/// Lines, bolts and stripes along the rail.
fn rail_detail(d: &Draw, vw: f32, top: f32, bottom: f32, a: f32) {
    let (g, tk): (&Gfx, &Theme) = (d.g, d.p);
    let outline = rail_outline(vw, top, bottom);
    if let Some(shape) = g.polygon(&outline) {
        g.stroke(&shape, tk.outline, a, tk.outline_width + 0.6);
    }
    g.line((60.0, top + 1.0), (vw - 60.0, top + 1.0), tk.plate_ink, 0.22 * a, 1.0);
    g.line((60.0, bottom - 1.0), (vw - 60.0, bottom - 1.0), BLACK, 0.5 * a, 1.0);
    let mut x = 90.0;
    while x < vw - 60.0 {
        for y in [top + 10.0, bottom - 10.0] {
            g.circle(x, y, 2.4, tk.bolt, a);
            g.circle(x - 0.5, y - 0.6, 0.8, tk.plate_ink, 0.4 * a);
        }
        x += 180.0;
    }
    if tk.hazard_stripes {
        let h = 7.0;
        for x0 in [120.0, vw - 280.0] {
            let blocks = (0..20).map(|k| {
                let at = x0 + k as f32 * 8.0;
                [(at + 4.0, bottom - 17.0 - h), (at + 12.0, bottom - 17.0 - h), (at + 8.0, bottom - 17.0), (at, bottom - 17.0)]
            });
            by_turns(g, blocks, (tk.accent, a), (tk.hazard, a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(n: isize) -> SwitchItem {
        SwitchItem { hwnd: n, title: format!("Window {n}"), app: "App".into(), icon: String::new(), at: (100, 100, 900, 700), minimized: false, above_us: false }
    }

    fn settle(s: &mut Switcher) {
        for _ in 0..240 {
            s.step(1.0 / 120.0);
        }
    }

    #[test]
    fn the_pointer_finds_the_card_in_front_and_the_x_first() {
        let square = |x: f32, y: f32, w: f32| vec![(x, y), (x + w, y), (x + w, y + w), (x, y + w)];
        assert!(inside(&square(0.0, 0.0, 10.0), 5.0, 5.0));
        assert!(!inside(&square(0.0, 0.0, 10.0), 11.0, 5.0));
        // Wound the other way round, and a slanted card.
        let mut back = square(0.0, 0.0, 10.0);
        back.reverse();
        assert!(inside(&back, 5.0, 5.0));
        let slant = vec![(0.0, 0.0), (10.0, 4.0), (10.0, 14.0), (0.0, 10.0)];
        assert!(inside(&slant, 5.0, 3.0));
        assert!(!inside(&slant, 9.0, 1.0));
        assert!(!inside(&[(0.0, 0.0), (1.0, 1.0)], 0.5, 0.5));
        // Drawn back to front: the one drawn last is on top.
        let drawn = vec![(0, square(0.0, 0.0, 100.0)), (1, square(50.0, 50.0, 100.0))];
        assert_eq!(hit_of(&drawn, None, 75.0, 75.0), Some(SwitchHit::Card(1)));
        assert_eq!(hit_of(&drawn, None, 25.0, 25.0), Some(SwitchHit::Card(0)));
        assert_eq!(hit_of(&drawn, None, 300.0, 300.0), None);
        assert_eq!(hit_of(&drawn, Some((0, 20.0, 20.0)), 22.0, 21.0), Some(SwitchHit::Close(0)));
        assert_eq!(hit_of(&drawn, Some((0, 20.0, 20.0)), 40.0, 40.0), Some(SwitchHit::Card(0)));
        assert_eq!(SwitchHit::Close(3).index(), 3);
    }

    #[test]
    fn a_closed_window_leaves_a_gap_the_rail_closes_without_a_card_jumping() {
        for (index, gone) in [(2usize, 1isize), (2, 3), (2, 5), (4, 5), (0, 1)] {
            let mut s = Switcher::new();
            s.apply(SwitchShow::Open { items: (1..=5).map(window).collect(), index });
            settle(&mut s);
            let left = |s: &Switcher, i: usize| s.card(i, 2000.0, 1200.0, 1.0, (0, 0)).0.left;
            let before: Vec<(isize, f32)> = (0..5).map(|i| (s.items[i].hwnd, left(&s, i))).collect();
            let at = before.iter().position(|(h, _)| *h == gone).unwrap();
            let next = if index > at || (index == at && index == 4) { index - 1 } else { index };
            s.apply(SwitchShow::Remove { hwnd: gone, index: next });
            for (i, item) in s.items.iter().enumerate() {
                let was = before.iter().find(|(h, _)| *h == item.hwnd).unwrap().1;
                assert!((left(&s, i) - was).abs() < 0.5, "window {} moved from {was} to {}", item.hwnd, left(&s, i));
            }
            settle(&mut s);
            let (chosen, _) = s.card(s.index, 2000.0, 1200.0, 1.0, (0, 0));
            assert!(((chosen.left + chosen.right) / 2.0 - 1000.0).abs() < 1.0, "the chosen one in the middle");
        }
    }

    #[test]
    fn hover_is_only_a_card_it_has() {
        let mut s = Switcher::new();
        s.apply(SwitchShow::Open { items: (1..=3).map(window).collect(), index: 0 });
        assert!(s.hover(Some(1)));
        assert!(!s.hover(Some(1)));
        assert!(s.hover(Some(7)));
        assert_eq!(s.hover, None);
    }

    #[test]
    fn a_pick_far_down_the_list_leaves_it_safe_to_draw() {
        let mut s = Switcher::new();
        s.apply(SwitchShow::Open { items: (1..=9).map(window).collect(), index: 8 });
        settle(&mut s);
        s.apply(SwitchShow::Close { picked: true });
        settle(&mut s);
        assert!(s.range().is_empty());
    }

    #[test]
    fn it_opens_on_the_chosen_card_and_shuts_clean() {
        let mut s = Switcher::new();
        s.apply(SwitchShow::Open { items: (1..=3).map(window).collect(), index: 1 });
        settle(&mut s);
        assert_eq!(s.pos.value.round() as usize, 1);
        let (chosen, t) = s.card(1, 2000.0, 1200.0, 1.0, (0, 0));
        assert!(t > 0.99);
        // The chosen card sits in the middle of the rail.
        assert!(((chosen.left + chosen.right) / 2.0 - 1000.0).abs() < 1.0);
        s.apply(SwitchShow::Close { picked: true });
        settle(&mut s);
        assert!(!s.active());
    }

    /// The switcher as mass: its rail opens as a Heavy open, landing with its
    /// impact; the cards stand on whole device pixels all the way; a new choice
    /// slides as a Detent (8% past and back, on its time); it closes as a Heavy
    /// close and is gone on its time. The live pictures' rectangles round to
    /// the nearest pixel.
    #[test]
    fn the_switcher_opens_heavy_moves_as_a_detent_and_stands_on_whole_pixels() {
        use super::super::mass::{Class, IMPACT_MS, Move};
        use super::super::motion;
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let (heavy, detent, close) = (Move::new(Class::HeavyOpen), Move::new(Class::Detent), Move::new(Class::HeavyClose));
        let run = |s: &mut Switcher, ms: f32| (0..ms.round() as u32).for_each(|_| s.step(0.001));
        let whole = |s: &Switcher| (0..5).all(|i| {
            let (r, _) = s.card(i, 2048.0, 1280.0, 1.25, (0, 0));
            [r.left, r.top, r.right, r.bottom].iter().all(|e| (e * 1.25 - (e * 1.25).round()).abs() < 1e-3)
        });
        let mut s = Switcher::new();
        s.apply(SwitchShow::Open { items: (1..=5).map(window).collect(), index: 1 });
        run(&mut s, (heavy.ms / 2.0).round());
        assert!((s.open.value - heavy.at((heavy.ms / 2.0).round())).abs() < 1e-3, "a Heavy open: {}", s.open.value);
        assert!(whole(&s), "on whole pixels on its way");
        run(&mut s, heavy.ms.ceil() - (heavy.ms / 2.0).round() + 1.0);
        assert_eq!((s.open.value, s.open.impact_px()), (1.0, 1.0), "landed, with its impact");
        run(&mut s, IMPACT_MS);
        assert!(s.open.impact_px() == 0.0 && s.open.settled(), "and stands");
        assert!(whole(&s));
        s.apply(SwitchShow::Move(2));
        let mut most = 0.0f32;
        for _ in 0..detent.ms.floor() as u32 {
            s.step(0.001);
            most = most.max(s.pos.value);
            assert!(whole(&s));
        }
        run(&mut s, 2.0);
        assert_eq!(s.pos.value, 2.0, "there on its time");
        assert!((most - 2.08).abs() < 0.005, "8% past: {most}");
        s.apply(SwitchShow::Close { picked: true });
        run(&mut s, close.ms - 2.0);
        assert!(s.active(), "still falling shut");
        run(&mut s, 3.0);
        assert!(!s.active(), "gone on its time");
        let r = thumb_rect(10.6, 20.4, 100.5, 50.5, 1.0);
        assert_eq!((r.left, r.top, r.right, r.bottom), (11, 20, 111, 71));
    }

    /// Windows of the Spread leave from exactly where they are on the screen
    /// and, the list closing up, none of them jumps.
    #[test]
    fn the_spread_starts_on_the_windows_themselves_and_never_jumps() {
        let at = |n: i32| (40 + 90 * n, 30 + 40 * n, 900 + 90 * n, 640 + 40 * n);
        let items: Vec<SwitchItem> = (1..=6).map(|n| SwitchItem { at: at(n as i32), ..window(n) }).collect();
        let mut s = Switcher::new();
        s.set_spread(true);
        s.apply(SwitchShow::Open { items, index: 1 });
        s.set_rows(1600.0, 1000.0, 1.0);
        for i in 0..6 {
            let (r, h) = (s.card(i, 1600.0, 1000.0, 1.0, (0, 0)).0, at(i as i32 + 1));
            assert_eq!((r.left, r.top, r.right, r.bottom), (h.0 as f32, h.1 as f32, h.2 as f32, h.3 as f32));
        }
        settle(&mut s);
        let stood: Vec<(isize, D2D_RECT_F)> = (0..6).map(|i| (s.items[i].hwnd, s.card(i, 1600.0, 1000.0, 1.0, (0, 0)).0)).collect();
        s.apply(SwitchShow::Remove { hwnd: 3, index: 1 });
        s.set_rows(1600.0, 1000.0, 1.0);
        for i in 0..5 {
            let was = stood.iter().find(|w| w.0 == s.items[i].hwnd).unwrap().1;
            let r = s.card(i, 1600.0, 1000.0, 1.0, (0, 0)).0;
            assert!((r.left - was.left).abs() <= 1.0 && (r.bottom - was.bottom).abs() <= 1.0, "{i}: {r:?} was {was:?}");
        }
        settle(&mut s);
        s.apply(SwitchShow::Close { picked: true });
        settle(&mut s);
        assert!(!s.active());
    }

    /// Strips of the switcher, written to `NIGHTSKY_PREVIEW_DIR` when it's set,
    /// at 125%, a frame every 8 ms, in Graphite and Washi: opening (a Heavy
    /// open), a new choice (a Detent) and closing on it (a Heavy close),
    /// `switcher-{theme}-{what}-every8ms.png`. The windows and their pictures
    /// are made up: blocks in the theme's own colours.
    #[test]
    fn m3_switcher_strips() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::mass::{Class, Move};
        use super::super::motion;
        use super::super::strips::{self, Frame, Mark};
        use std::sync::Arc;
        let Some(dir) = strips::dir() else { return };
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let scale = 1.25f32;
        let (vw, vh) = (768.0f32, 480.0f32);
        let (pw, ph) = ((vw * scale) as u32, (vh * scale) as u32);
        let (_, ch) = Switcher::card_size(vw);
        let (_, top, bottom) = Switcher::rail(vh, ch);
        let y = ((top - 10.0) * scale) as u32;
        let area = (0, y, pw, (((bottom + 70.0) * scale) as u32).min(ph) - y);
        let (heavy, detent, close) = (Move::new(Class::HeavyOpen), Move::new(Class::Detent), Move::new(Class::HeavyClose));
        let windows: Vec<SwitchItem> = (0..5)
            .map(|i| SwitchItem { hwnd: 100 + i, title: format!("Window {}", i + 1), app: "App".into(), icon: String::new(), at: (60 + 90 * i as i32, 40 + 30 * i as i32, 560 + 90 * i as i32, 400 + 30 * i as i32), minimized: false, above_us: false })
            .collect();
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let t = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
            let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
            let mut stage = Offscreen::new(pw, ph, scale).unwrap();
            stage.set_theme(t.clone());
            let colours = [t.accent, t.cool, t.signal, t.good, t.hot_lit];
            // A frame: each window's made-up picture where its live one would be, then the switcher.
            let shot = |stage: &mut Offscreen, s: &mut Switcher| {
                stage
                    .render(|g| {
                        g.begin();
                        for i in s.range() {
                            let (r, _) = s.card(i, vw, vh, scale, (0, 0));
                            let fade = if s.closing && !(s.picked && i == s.index) { clamp01(s.open.value) } else { 1.0 };
                            let inner = inset(r, 3.0);
                            g.fill_round(inner, 0.0, colours[i % colours.len()], 0.85 * fade);
                            g.fill_round(rect(inner.left, inner.top, inner.right - inner.left, 10.0), 0.0, t.ink, 0.35 * fade);
                        }
                        s.draw(g, scale, (0, 0), &mut |_, _| None);
                    })
                    .unwrap()
            };
            let run = |stage: &mut Offscreen, s: &mut Switcher, last: u32, mark: &dyn Fn(f32) -> Mark| {
                let mut frames = Vec::new();
                for ms in strips::times(last) {
                    if ms > 0.0 {
                        s.step(strips::EVERY as f32 / 1000.0);
                    }
                    if !s.active() {
                        frames.push(Frame { pixels: vec![0; (area.2 * area.3 * 4) as usize], ms, mark: mark(ms) });
                        continue;
                    }
                    frames.push(Frame { pixels: strips::crop(&shot(stage, s), pw, area), ms, mark: mark(ms) });
                }
                frames
            };
            let mut s = Switcher::new();
            s.apply(SwitchShow::Open { items: windows.clone(), index: 1 });
            let frames = run(&mut stage, &mut s, 304, &|ms| if ms >= heavy.still_ms() { Mark::Still } else if ms >= heavy.ms { Mark::Landing } else { Mark::Moving });
            strips::save(&dir, &format!("switcher-{id}-open-every8ms.png"), &frames, (area.2, area.3), 4, 304.0, 1, back);
            s.apply(SwitchShow::Move(2));
            let frames = run(&mut stage, &mut s, 160, &|ms| if ms >= detent.ms { Mark::Still } else { Mark::Moving });
            strips::save(&dir, &format!("switcher-{id}-select-every8ms.png"), &frames, (area.2, area.3), 4, 160.0, 1, back);
            s.apply(SwitchShow::Close { picked: true });
            let frames = run(&mut stage, &mut s, 160, &|ms| if ms >= close.ms { Mark::Still } else { Mark::Moving });
            strips::save(&dir, &format!("switcher-{id}-close-every8ms.png"), &frames, (area.2, area.3), 4, 160.0, 1, back);
        }
    }

    /// The rail's strips, written to `NIGHTSKY_PREVIEW_DIR` when it's set, at
    /// 125%, in Graphite and Washi, over a made-up desktop:
    /// `phase-f-rail-{theme}-backgrounds.png` at rest with the pointer on the
    /// chosen card and its X (the style's own, blur, dim, none; blur is
    /// Windows' glass, which an offscreen picture hasn't: there it's only its
    /// tint), and `phase-f-rail-{theme}-close-a-window.png`, a window closed
    /// from it and the rail closing up (0, 40, 80, 160 ms).
    #[test]
    fn phase_f_rail_strips() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::motion;
        use super::super::strips::{self, Frame, Mark};
        use std::sync::Arc;
        let Some(dir) = strips::dir() else { return };
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let scale = 1.25f32;
        let (vw, vh) = (768.0f32, 480.0f32);
        let (pw, ph) = ((vw * scale) as u32, (vh * scale) as u32);
        let windows: Vec<SwitchItem> = (0..5)
            .map(|i| SwitchItem { hwnd: 100 + i, title: format!("Window {}", i + 1), app: "App".into(), icon: String::new(), at: (60 + 90 * i as i32, 40 + 30 * i as i32, 560 + 90 * i as i32, 400 + 30 * i as i32), minimized: false, above_us: false })
            .collect();
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let t = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
            let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
            let mut stage = Offscreen::new(pw, ph, scale).unwrap();
            stage.set_theme(t.clone());
            let colours = [t.accent, t.cool, t.signal, t.good, t.hot_lit];
            // The desktop, each window's made-up picture where its live one would be, then the rail.
            let shot = |stage: &mut Offscreen, s: &mut Switcher| {
                stage
                    .render(|g| {
                        g.begin();
                        g.fill_round(rect(0.0, 0.0, vw, vh), 0.0, t.cool, 0.55);
                        for (k, colour) in [t.accent, t.signal, t.good].into_iter().enumerate() {
                            let (x, y) = (40.0 + 150.0 * k as f32, 30.0 + 60.0 * k as f32);
                            g.fill_round(rect(x, y, vw * 0.42, vh * 0.5), 6.0, t.panel, 1.0);
                            g.fill_round(rect(x, y, vw * 0.42, 18.0), 6.0, colour, 0.9);
                        }
                        for i in s.range() {
                            let (r, _) = s.card(i, vw, vh, scale, (0, 0));
                            let inner = inset(r, 3.0);
                            g.fill_round(inner, 0.0, colours[s.items[i].hwnd as usize % colours.len()], 0.85);
                            g.fill_round(rect(inner.left, inner.top, inner.right - inner.left, 10.0), 0.0, t.ink, 0.35);
                        }
                        s.draw(g, scale, (0, 0), &mut |_, _| None);
                    })
                    .unwrap()
            };
            let mut frames = Vec::new();
            for background in [SwitchBackground::Style, SwitchBackground::Blur, SwitchBackground::Dim, SwitchBackground::Nothing] {
                let mut s = Switcher::new();
                s.set_look(SwitchLook { background, ..SwitchLook::default() });
                s.apply(SwitchShow::Open { items: windows.clone(), index: 1 });
                settle(&mut s);
                shot(&mut stage, &mut s);
                s.hover(Some(1));
                frames.push(Frame { pixels: shot(&mut stage, &mut s), ms: 400.0, mark: Mark::Still });
            }
            strips::save(&dir, &format!("phase-f-rail-{id}-backgrounds.png"), &frames, (pw, ph), 2, 400.0, 1, back);

            let mut s = Switcher::new();
            s.apply(SwitchShow::Open { items: windows.clone(), index: 2 });
            settle(&mut s);
            let mut frames = vec![Frame { pixels: shot(&mut stage, &mut s), ms: 0.0, mark: Mark::Still }];
            s.apply(SwitchShow::Remove { hwnd: 102, index: 2 });
            let mut now = 0.0;
            for at in [0.0, 40.0, 80.0, 160.0] {
                while now < at {
                    s.step(0.001);
                    now += 1.0;
                }
                frames.push(Frame { pixels: shot(&mut stage, &mut s), ms: at, mark: if at >= 160.0 { Mark::Still } else { Mark::Moving } });
            }
            strips::save(&dir, &format!("phase-f-rail-{id}-close-a-window.png"), &frames, (pw, ph), 5, 160.0, 1, back);
        }
    }

    /// The Spread's strips, written to `NIGHTSKY_PREVIEW_DIR` when it's set, at
    /// 125%, in Graphite and Washi, over a made-up desktop: opening, the mark
    /// moving and closing, `spread-{theme}.png`.
    #[test]
    fn spread_strips() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::motion;
        use super::super::strips::{self, Frame, Mark};
        use std::sync::Arc;
        let Some(dir) = strips::dir() else { return };
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let scale = 1.25f32;
        let (vw, vh) = (1024.0f32, 640.0f32);
        let (pw, ph) = ((vw * scale) as u32, (vh * scale) as u32);
        let at = [(40, 30, 1100, 700), (500, 120, 1240, 760), (0, 0, 1280, 780), (80, 300, 480, 620), (700, 60, 1000, 700), (200, 200, 900, 640), (820, 500, 1200, 740)];
        let windows: Vec<SwitchItem> = at.iter().enumerate().map(|(i, at)| SwitchItem { hwnd: 100 + i as isize, title: ["Quarterly notes", "A rather long document name that has to be cut somewhere", "Browser", "Chat", "Music", "Terminal", "Sums"][i].into(), app: "App".into(), icon: String::new(), at: *at, minimized: i == 6, above_us: false }).collect();
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let t = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
            let mut stage = Offscreen::new(pw, ph, scale).unwrap();
            stage.set_theme(t.clone());
            let colours = [t.accent, t.cool, t.signal, t.good, t.hot_lit, t.plate_lit, t.soft];
            let shot = |stage: &mut Offscreen, s: &mut Switcher| {
                stage
                    .render(|g| {
                        g.begin();
                        s.set_rows(vw, vh, scale);
                        let top = s.closing.then_some(s.index);
                        for i in s.range().rev().filter(|i| Some(*i) != top).chain(top) {
                            let (r, _) = s.card(i, vw, vh, scale, (0, 0));
                            let fade = if s.closing && !(s.picked && i == s.index) { clamp01(s.open.value) } else { 1.0 };
                            g.fill_round(r, 0.0, colours[i % colours.len()], fade);
                            g.fill_round(rect(r.left, r.top, r.right - r.left, 12.0), 0.0, t.ink, 0.35 * fade);
                        }
                        s.draw(g, scale, (0, 0), &mut |_, _| None);
                    })
                    .unwrap()
            };
            let mut s = Switcher::new();
            s.set_spread(true);
            s.apply(SwitchShow::Open { items: windows.clone(), index: 1 });
            let mut frames = Vec::new();
            let mut go = |s: &mut Switcher, ms: u32, label: f32| {
                (0..ms).for_each(|_| s.step(0.001));
                if s.active() {
                    frames.push(Frame { pixels: shot(&mut stage, s), ms: label, mark: if s.moving() { Mark::Moving } else { Mark::Still } });
                }
            };
            go(&mut s, 0, 0.0);
            go(&mut s, 60, 60.0);
            go(&mut s, 60, 120.0);
            go(&mut s, 600, 300.0);
            s.apply(SwitchShow::Move(4));
            go(&mut s, 40, 40.0);
            s.hover(Some(0));
            go(&mut s, 400, 300.0);
            s.apply(SwitchShow::Remove { hwnd: 102, index: 3 });
            go(&mut s, 50, 50.0);
            go(&mut s, 400, 300.0);
            s.apply(SwitchShow::Close { picked: true });
            go(&mut s, 60, 60.0);
            strips::save(&dir, &format!("spread-{id}.png"), &frames, (pw, ph), 3, 300.0, 1, strips::backdrop(mode == nightsky_theme::Mode::Light));
        }
    }

    #[test]
    fn long_lists_only_keep_what_is_near() {
        let mut s = Switcher::new();
        s.apply(SwitchShow::Open { items: (1..=30).map(window).collect(), index: 15 });
        settle(&mut s);
        assert_eq!(s.range().len() as i32, REACH * 2 + 1);
    }
}
