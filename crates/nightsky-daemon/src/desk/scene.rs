//! One widget of a desktop as it's drawn, and the pictures its drawing takes
//! (glass, a panel's picture, the song's cover, the wallpaper's subject),
//! made for the renderer they're drawn with. The desktop, the editor and the
//! gallery's pictures all draw through here.

use std::collections::BTreeMap;
use std::sync::Arc;

use nightsky_widgets::Rect;
use nightsky_widgets::board::Board;
use nightsky_widgets::kinds::Kind;
use nightsky_widgets::options::{Align, Back, Look};
use nightsky_widgets::tone::Tone;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COMPOSITE_MODE_DESTINATION_OUT;
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap1, ID2D1Image};
use windows::core::Interface;
use windows_numerics::Matrix3x2;

use super::feed::Playing;
use super::pen::{Hit, Type};
use super::reader::{self, Fill, Reading};
use super::show::{Facts, content};
use super::skin::Glass;
use super::whole::{Ground, Whole};
use crate::island::gfx::{Gfx, rect};

/// How soft a widget's glass is, in twentieths of the softest.
pub fn softness(look: &Look) -> Option<u8> {
    (look.back == Back::Glass).then(|| (look.blur.clamp(0.0, 1.0) * 20.0).round() as u8)
}

/// A widget on a screen, in its pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub id: u64,
    pub kind: &'static Kind,
    pub look: Look,
    pub tone: Tone,
    pub side: Align,
    /// It stands behind the wallpaper's subject.
    pub behind: bool,
    /// DIPs to one of its own units, and its box in DIPs.
    unit: f32,
    inner: (f32, f32),
    pad: (f32, f32),
    /// All of it on the screen, in pixels.
    pub rect: Rect,
}

impl Shown {
    /// Widget `i` of `board`, on a screen with `per` pixels to a scene unit
    /// and `scale` pixels to a DIP.
    pub fn of(board: &Board, i: usize, per: f32, scale: f32) -> Option<Self> {
        let o = board.items.get(i)?;
        let k = per / scale;
        Some(Self {
            id: o.id,
            kind: o.kind,
            look: o.look.clone(),
            tone: o.tone.clone()?,
            side: o.align(),
            behind: o.behind,
            unit: board.unit(i) * k,
            inner: (o.inner.0 * k, o.inner.1 * k),
            pad: (o.pad.0 * k, o.pad.1 * k),
            rect: Rect::new(o.rect.x * per, o.rect.y * per, o.rect.w * per, o.rect.h * per),
        })
    }

    pub fn whole<'a>(&'a self, tone: &'a Tone) -> Whole<'a> {
        Whole { kind: self.kind, look: &self.look, tone, side: self.side, unit: self.unit, inner: self.inner, pad: self.pad }
    }

    /// The area its drawing takes about `middle`, in whole pixels.
    pub fn area(&self, tone: &Tone, middle: (f32, f32), scale: f32) -> Rect {
        let (w, h) = self.whole(tone).size();
        let (w, h) = ((w * scale).ceil(), (h * scale).ceil());
        Rect::new((middle.0 - w / 2.0).round(), (middle.1 - h / 2.0).round(), w, h)
    }
}

/// The subject's own pixels, and where they land on the screen.
struct Subject {
    of: usize,
    bitmap: ID2D1Bitmap1,
    at: Rect,
}

/// The pictures one screen's widgets are drawn with, on one renderer.
#[derive(Default)]
pub struct Stock {
    /// The wallpaper they are cut from.
    key: String,
    /// Glass by its softness: this wallpaper's, and the coming one's.
    glass: BTreeMap<u8, ID2D1Bitmap1>,
    next: BTreeMap<u8, ID2D1Bitmap1>,
    /// A pixel of the glass, on the screen.
    per: f32,
    fills: BTreeMap<String, (ID2D1Bitmap1, f32, f32)>,
    art: Option<(usize, ID2D1Bitmap1)>,
    subject: Option<Subject>,
}

impl Stock {
    /// Makes what `widgets` need and lacks, and lets go of what none does.
    /// Never inside a frame.
    pub fn fit<'a>(&mut self, g: &Gfx, widgets: impl Iterator<Item = &'a Shown> + Clone, reading: Option<&Reading>, fills: &BTreeMap<String, Fill>, playing: Option<&Playing>, screen: (f32, f32)) {
        if let Some(r) = reading {
            // With a change under way the glass is still the old one's.
            if self.next.is_empty() && self.key != r.key {
                self.glass.clear();
                self.key.clone_from(&r.key);
            }
            self.per = screen.0 / r.cw.max(1) as f32;
            let soft: Vec<u8> = widgets.clone().filter_map(|w| softness(&w.look)).collect();
            self.glass.retain(|s, _| soft.contains(s));
            if self.key == r.key {
                for s in soft {
                    if !self.glass.contains_key(&s)
                        && let Some(b) = reader::glass_of(g, &r.canvas, (r.cw, r.ch), s)
                    {
                        self.glass.insert(s, b);
                    }
                }
            }
        }
        let path = |w: &'a Shown| (w.look.back == Back::Picture && !w.look.picture.is_empty()).then_some(w.look.picture.as_str());
        self.fills.retain(|p, _| widgets.clone().any(|w| path(w) == Some(p)));
        for p in widgets.clone().filter_map(path) {
            if !self.fills.contains_key(p)
                && let Some((px, w, h, _)) = fills.get(p).and_then(|f| f.got.as_ref())
                && let Some(b) = g.bitmap(px, *w, *h)
            {
                self.fills.insert(p.into(), (b, *w as f32, *h as f32));
            }
        }
        let art = playing.and_then(|p| p.art.as_ref()).filter(|_| widgets.clone().any(|w| w.kind.group == "Music"));
        let of = art.map(|a| Arc::as_ptr(a) as usize);
        if self.art.as_ref().map(|(k, _)| *k) != of {
            self.art = art.and_then(|a| Some((Arc::as_ptr(a) as usize, g.bitmap(&a.pixels, a.width, a.height)?)));
        }
        let subject = reading.and_then(|r| r.subject.as_ref()).filter(|_| widgets.clone().any(|w| w.behind));
        let of = subject.map(|s| Arc::as_ptr(s) as usize);
        if self.subject.as_ref().map(|s| s.of) != of {
            self.subject = subject.and_then(|s| {
                let d = s.place.dst;
                Some(Subject { of: Arc::as_ptr(s) as usize, bitmap: g.bitmap(&s.pixels, s.width, s.height)?, at: Rect::new(d.x as f32, d.y as f32, d.w as f32, d.h as f32) })
            });
        }
    }

    /// A change to another picture starts, `was` of the way into the one
    /// before it, if there was one: its glass, so what shows through a panel
    /// is never the old wallpaper with the new one round it.
    pub fn ride(&mut self, g: &Gfx, canvas: &[u8], size: (u32, u32), was: f32) {
        let next = std::mem::take(&mut self.next);
        let (w, h) = (size.0 as f32 / g.scale, size.1 as f32 / g.scale);
        let all = rect(0.0, 0.0, w, h);
        for (s, old) in &mut self.glass {
            if let Some(n) = next.get(s)
                && let Some(mix) = g.offscreen(w, h, |g| {
                    g.picture(old, all, 1.0);
                    g.picture(n, all, was);
                })
            {
                *old = mix;
            }
            if let Some(b) = reader::glass_of(g, canvas, size, *s) {
                self.next.insert(*s, b);
            }
        }
    }

    /// How it's drawn depends on where it stands.
    pub fn stands(&self, w: &Shown) -> bool {
        softness(&w.look).is_some() || w.behind && self.subject.is_some()
    }

    pub fn riding(&self) -> bool {
        !self.next.is_empty()
    }

    /// The change is over; the picture it went to is `key` once it's read.
    pub fn arrived(&mut self) {
        self.next.clear();
    }

    pub fn art(&self) -> Option<&ID2D1Bitmap1> {
        self.art.as_ref().map(|(_, b)| b)
    }

    /// What a widget stands on, drawn at `at` on the screen; `into` how far
    /// a change of wallpaper is.
    fn ground<'a>(&'a self, w: &Shown, at: (f32, f32), into: f32) -> Ground<'a> {
        let glass = softness(&w.look).and_then(|s| Some(Glass { bitmap: self.glass.get(&s)?, next: self.next.get(&s).map(|b| (b, into)), per: self.per }));
        let picture = self.fills.get(&w.look.picture).filter(|_| w.look.back == Back::Picture).map(|(b, w, h)| (b, *w, *h));
        Ground { glass, picture, at }
    }
}

/// What a widget is drawn with this time.
pub struct Pass<'a> {
    pub facts: &'a Facts<'a>,
    pub stock: &'a Stock,
    /// Its colours now, on their way or there.
    pub tone: &'a Tone,
    /// How far a change of wallpaper is.
    pub into: f32,
    /// The wallpaper holds still, so its subject can cover what's behind.
    pub covered: bool,
    /// Where the drawing's top left is on the screen, in pixels.
    pub at: (f32, f32),
}

/// Draws `w` from the target's top left, and says where the parts of it that
/// do something are. `kept` holds what's under the content from one drawing
/// to the next, for a widget that is drawn often; it is made where empty.
pub fn draw(g: &Gfx, w: &Shown, p: &Pass, kept: Option<&mut Option<ID2D1Bitmap1>>) -> Vec<(Hit, [f32; 4])> {
    let whole = w.whole(p.tone);
    let ground = p.stock.ground(w, p.at, p.into);
    let (ww, wh) = whole.size();
    match kept {
        Some(kept) => {
            if kept.is_none() {
                *kept = g.offscreen(ww, wh, |g| whole.under(g, &ground));
            }
            g.transform(Matrix3x2::identity());
            if let Some(b) = kept {
                g.picture(b, rect(0.0, 0.0, ww, wh), 1.0);
            }
        }
        None => whole.under(g, &ground),
    }
    let facts = Facts { art: p.stock.art(), ..*p.facts };
    let (kind, node) = (Type::of(&w.look), content(w.kind, &w.look, &facts));
    let hits = whole.over(g, &kind, &node);
    if p.covered && w.behind
        && let Some(s) = &p.stock.subject
    {
        cut(g, s, p.at);
    }
    g.transform(Matrix3x2::identity());
    hits
}

/// Takes the subject's shape out of what's drawn: the wallpaper itself shows
/// there.
fn cut(g: &Gfx, s: &Subject, at: (f32, f32)) {
    // SAFETY: drawing between begin and end, a picture of the same renderer.
    unsafe {
        let size = s.bitmap.GetSize();
        let k = 1.0 / g.scale;
        g.transform(Matrix3x2 { M11: s.at.w * k / size.width.max(1.0), M12: 0.0, M21: 0.0, M22: s.at.h * k / size.height.max(1.0), M31: (s.at.x - at.0) * k, M32: (s.at.y - at.1) * k });
        if let Ok(image) = s.bitmap.cast::<ID2D1Image>() {
            g.dc.DrawImage(&image, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_DESTINATION_OUT);
        }
    }
}
