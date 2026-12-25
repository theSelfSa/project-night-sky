//! The picker's cards on the engine ([`super::engine`]): the scene, the
//! atlas its pictures go into, and the draw into the picker's window, on the
//! device its graphics already use (the graphics card, or the shared
//! renderer when the card can't be had).
//!
//! The view tells it what is shown and where the focus is; it says which
//! pictures it wants (nearest the focus first), takes them as they come,
//! and draws the cards on a clear window: the wallpaper under them is the
//! desktop's own, live, in the backdrop window below ([`super::backdrop`]).
//! Words go on top with Direct2D, after.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::core::{Interface, Result};

use super::super::Art;
use super::super::gfx::Gfx;
use super::engine::atlas::{AtlasMap, FAR_H, FAR_W, fit};
use super::engine::pipeline::Pipeline;
use super::engine::scene::{Card, Ctx, Frame, Scene};
use super::engine::layout::Mode;
use super::engine::style::{Style, preset, preset_for};

/// The most pictures kept decoded, beyond those on cards: each is a
/// thumbnail (384 px on its longer side, about 0.4 MB).
const KEEP_PICTURES: usize = 240;
/// How long a frame may spend putting pictures up (an open asks for twenty).
const PUT_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

/// A card's key: its picture, as Windows names files (case aside).
pub(crate) fn key_of(picture: &str) -> u64 {
    // FNV-1a: stable across runs, and plenty for a few thousand names.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in picture.to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A key colour (0xRRGGBB) as the shader's fill.
pub(crate) fn fill_of(rgb: u32) -> [f32; 4] {
    [((rgb >> 16) & 0xFF) as f32 / 255.0, ((rgb >> 8) & 0xFF) as f32 / 255.0, (rgb & 0xFF) as f32 / 255.0, 1.0]
}

pub(crate) struct Stage {
    pipe: Option<Pipeline>,
    /// The renderer (`Gfx::renderer`) the pipeline was made on.
    renderer: Option<u64>,
    atlas: AtlasMap,
    scene: Scene,
    style: Style,
    cards: Vec<Card>,
    /// Pictures decoded, by key, and the order they came in.
    pictures: HashMap<u64, Arc<Art>>,
    order: Vec<u64>,
    /// Asked of the loader, not come yet.
    waiting: HashSet<u64>,
    /// Places whose pictures the last frame wanted and nobody has, and
    /// whether at the near tier's size.
    wants: Vec<(usize, bool)>,
    /// Pictures at the near tier's size on their way up: kept only until
    /// then (4 MB each).
    sharp: HashMap<u64, Arc<Art>>,
    /// Asked of the loader at that size, not come yet; and those it couldn't read.
    waiting_sharp: HashSet<u64>,
    no_sharp: HashSet<u64>,
    /// A card playing frames of its own (a small preview, a video), by key,
    /// and the frames' size.
    playing: Option<(u64, u32, u32)>,
    /// The view in DIPs, and the scale to pixels.
    view: (f32, f32),
    scale: f32,
    /// Drawn since the scene last changed.
    drawn: bool,
    /// skwd-wall's primary: the border of the selected card, and of a
    /// hovered one (at 0.4). The wallpaper's own key colour, lifted.
    outline: [f32; 4],
    /// Pictures to put up on the device, in order.
    owed: VecDeque<u64>,
    /// The pictures' own sizes, by key, as far as they've been read large.
    owns: HashMap<u64, (u32, u32)>,
}

impl Stage {
    pub(crate) fn new(style: Style) -> Self {
        let p = preset(style, 1600.0, 1000.0);
        let mut scene = Scene::new(p.mode, p.sp, p.gp, p.hp, &p.xp);
        // Past the last card is the first, on round as to the next one.
        scene.loop_around = true;
        Self {
            pipe: None,
            renderer: None,
            atlas: AtlasMap::new(1),
            scene,
            style,
            cards: Vec::new(),
            pictures: HashMap::new(),
            order: Vec::new(),
            waiting: HashSet::new(),
            wants: Vec::new(),
            sharp: HashMap::new(),
            waiting_sharp: HashSet::new(),
            no_sharp: HashSet::new(),
            playing: None,
            view: (1.0, 1.0),
            scale: 1.0,
            drawn: false,
            outline: [1.0; 4],
            owed: VecDeque::new(),
            owns: HashMap::new(),
        }
    }

    /// Opens on a screen `view` DIPs big, in `style`: the cards are in place
    /// at once, the view fading them in (skwd-wall's open).
    pub(crate) fn open(&mut self, style: Style, view: (f32, f32), scale: f32) {
        self.view = view;
        self.scale = scale;
        self.style = style;
        let p = preset(style, view.0, view.1);
        self.scene = Scene::new(p.mode, p.sp, p.gp, p.hp, &p.xp);
        self.scene.loop_around = true;
        self.scene.set_viewport(view.0, view.1);
        // The picker moves by keys, the dial and the wheel: the views follow
        // the focus and outline it (skwd-wall's keyboard navigation).
        self.scene.kb_nav = true;
        self.scene.set_visible(true, 0.0);
        self.cards.clear();
        self.wants.clear();
        self.waiting.clear();
        self.waiting_sharp.clear();
        self.no_sharp.clear();
        self.sharp.clear();
        self.owed.clear();
        // What was asked for last time and never came is asked for again.
        self.atlas.near.release_pending();
        self.atlas.far.release_pending();
        self.playing = None;
        self.drawn = false;
    }

    /// Another style, the cards gliding into it.
    pub(crate) fn set_style(&mut self, style: Style) {
        if style == self.style {
            return;
        }
        self.style = style;
        let p = preset_for(style, self.view.0, self.view.1, self.cards.len());
        if p.mode == self.scene.mode {
            self.scene.set_params(p.sp, p.gp, p.hp, &p.xp, true);
        } else {
            self.scene.set_params(p.sp, p.gp, p.hp, &p.xp, false);
            self.scene.set_mode(p.mode, true);
        }
        self.scene.touch();
    }

    /// What is shown, in order, and which has the focus. A new list (a
    /// search, a sort, another source) puts the focus in place at once.
    pub(crate) fn set_cards(&mut self, mut cards: Vec<Card>, focus: usize) {
        for c in &mut cards {
            if let Some(size) = self.owns.get(&c.key).copied().or_else(|| self.pictures.get(&c.key).map(|a| (a.width, a.height))) {
                (c.w, c.h) = size;
            }
        }
        let same = cards.len() == self.cards.len() && cards.iter().zip(&self.cards).all(|(a, b)| a.key == b.key);
        // A grid fits its columns and rows to how many cards there are.
        if self.scene.mode == Mode::Grid && cards.len() != self.cards.len() {
            let p = preset_for(self.style, self.view.0, self.view.1, cards.len());
            self.scene.set_params(p.sp, p.gp, p.hp, &p.xp, false);
        }
        let atlas = AtlasMap::new(cards.len());
        if atlas.far_layers > self.atlas.far_layers {
            // The far tier grows: made again, and filled again.
            self.atlas = atlas;
            self.renderer = None;
        }
        self.cards = cards;
        if same {
            self.scene.set_current(focus, self.cards.len());
        } else {
            self.scene.reset_to_index(focus, self.cards.len());
        }
        self.scene.touch();
    }

    /// The primary colour (0xRRGGBB) the selection and hover borders take.
    pub(crate) fn set_outline(&mut self, rgb: u32) {
        let fill = fill_of(rgb);
        if fill != self.outline {
            self.outline = fill;
            self.scene.touch();
        }
    }

    /// The scene still moving (drawn or not).
    #[cfg(test)]
    pub(crate) fn animating(&self) -> bool {
        self.scene.is_animating()
    }

    /// Where the cards are drawn, the top one first.
    #[cfg(test)]
    pub(crate) fn hits(&self) -> &[super::engine::layout::Hit] {
        &self.frame().hits
    }

    /// The cards on the screen whose picture isn't up in either tier (they
    /// show their colour), by place.
    #[cfg(test)]
    pub(crate) fn bare(&self) -> Vec<usize> {
        let (w, h) = self.view;
        let on = |c: &super::engine::layout::Hit| c.cx + c.hw > 0.0 && c.cx - c.hw < w && c.cy + c.hh > 0.0 && c.cy - c.hh < h;
        self.frame().hits.iter().filter(|c| on(c)).map(|c| c.index).filter(|&i| self.atlas.near.ready(self.cards[i].key).is_none() && self.atlas.far.ready(self.cards[i].key).is_none()).collect()
    }

    #[cfg(test)]
    pub(crate) fn plays(&self, key: u64) -> bool {
        self.playing.is_some_and(|p| p.0 == key)
    }

    /// The cards on the screen drawn large without their picture at the near
    /// tier's size, by place: they'd look soft.
    #[cfg(test)]
    pub(crate) fn soft(&self) -> Vec<usize> {
        let (w, h) = self.view;
        let on = |c: &super::engine::layout::Hit| c.cx + c.hw > 0.0 && c.cx - c.hw < w && c.cy + c.hh > 0.0 && c.cy - c.hh < h;
        let large = |c: &super::engine::layout::Hit| super::engine::scene::near_qualifies(false, c.hw * 2.0, c.hh * 2.0);
        self.frame().hits.iter().filter(|c| on(c) && large(c)).map(|c| c.index).filter(|&i| self.atlas.near.ready(self.cards[i].key).is_none()).collect()
    }

    #[cfg(test)]
    pub(crate) fn outline_rgb(&self) -> u32 {
        let b = |v: f32| (v * 255.0).round() as u32;
        (b(self.outline[0]) << 16) | (b(self.outline[1]) << 8) | b(self.outline[2])
    }

    /// Marks changed (a favourite): the same cards.
    pub(crate) fn remark(&mut self, place: usize, favourite: bool) {
        if let Some(c) = self.cards.get_mut(place) {
            c.favourite = favourite;
            self.scene.touch();
        }
    }

    pub(crate) fn focus(&mut self, place: usize) {
        if place != self.scene.current {
            self.scene.set_current(place, self.cards.len());
        }
    }

    /// Ticked for the wallpaper changing on its own, or not: the same cards.
    pub(crate) fn retick(&mut self, place: usize, ticked: bool) {
        if let Some(c) = self.cards.get_mut(place) {
            c.ticked = ticked;
            self.scene.touch();
        }
    }

    pub(crate) fn hover(&mut self, place: Option<usize>) {
        if self.scene.hover != place {
            self.scene.hover = place;
            self.scene.touch();
        }
    }

    /// The places whose pictures are wanted, nearest the focus first, and
    /// whether at the near tier's size; each is asked for once.
    pub(crate) fn wants(&mut self) -> Vec<(usize, bool)> {
        std::mem::take(&mut self.wants)
    }

    /// A card's small picture came.
    pub(crate) fn picture(&mut self, key: u64, art: Arc<Art>) {
        self.waiting.remove(&key);
        let size = self.owns.get(&key).copied().unwrap_or((art.width, art.height));
        for c in self.cards.iter_mut().filter(|c| c.key == key) {
            (c.w, c.h) = size;
        }
        if !self.pictures.contains_key(&key) {
            self.order.push(key);
        }
        self.pictures.insert(key, art.clone());
        self.forget_far_ones();
        // Put up with the frame's others, within its time.
        if self.atlas.far.slot(key).is_some() {
            self.owe(key);
        }
        self.scene.touch();
    }

    /// A card's picture came at the near tier's size; `own` is the picture's
    /// own. None: it couldn't be read, and its small one stays.
    pub(crate) fn sharp(&mut self, key: u64, art: Option<Arc<Art>>, own: (u32, u32)) {
        self.waiting_sharp.remove(&key);
        let Some(art) = art else {
            self.no_sharp.insert(key);
            if self.atlas.near.ready(key).is_none() {
                self.atlas.near.release(key);
            }
            return;
        };
        // Its card went while it was read: it asks again when it's next big.
        if self.atlas.near.slot(key).is_none() {
            return;
        }
        self.owns.insert(key, own);
        for c in self.cards.iter_mut().filter(|c| c.key == key) {
            (c.w, c.h) = own;
        }
        self.sharp.insert(key, art);
        self.owe(key);
        self.scene.touch();
    }

    fn owe(&mut self, key: u64) {
        if !self.owed.contains(&key) {
            self.owed.push_back(key);
        }
    }

    /// Puts up owed pictures, the visible cards' first, for at most
    /// `PUT_BUDGET` a frame: the rest go up in the next frames, their cards
    /// showing their colour until then, then fading in.
    fn put_owed(&mut self) {
        if self.pipe.is_none() {
            return;
        }
        let began = std::time::Instant::now();
        let mut put = false;
        while let Some(key) = self.owed.pop_front() {
            let (art, sharp) = (self.pictures.get(&key).cloned(), self.sharp.remove(&key));
            if art.is_none() && sharp.is_none() {
                // Let go before it went up: its empty slots go too, so the
                // card asks for it again when it's next drawn.
                if self.atlas.far.ready(key).is_none() {
                    self.atlas.far.release(key);
                }
                self.scene.touch();
                continue;
            }
            // Fades in over its colour; never again when the sharp one follows.
            let fresh = self.atlas.near.ready(key).is_none() && self.atlas.far.ready(key).is_none();
            self.put(key, art.as_deref(), sharp.as_deref());
            if fresh {
                self.scene.on_decoded(key);
            }
            put = true;
            if began.elapsed() >= PUT_BUDGET {
                break;
            }
        }
        if put {
            self.scene.touch();
        }
    }

    /// A picture made again while nothing showed it: read anew next time.
    pub(crate) fn forget(&mut self, key: u64) {
        self.pictures.remove(&key);
        self.order.retain(|k| *k != key);
        self.sharp.remove(&key);
        self.owns.remove(&key);
        self.atlas.near.release(key);
        self.atlas.far.release(key);
    }

    /// A picture that couldn't be read: its card keeps its colour.
    pub(crate) fn no_picture(&mut self, key: u64) {
        self.waiting.remove(&key);
        self.atlas.failed.insert(key);
    }

    /// A frame playing on the card `key` (a small preview, a video), at its
    /// own size, not kept.
    pub(crate) fn play(&mut self, key: u64, art: &Art) {
        if let Some(pipe) = self.pipe.as_mut()
            && pipe.set_full(&art.pixels, art.width, art.height).is_ok()
        {
            self.playing = Some((key, art.width, art.height));
            self.scene.touch();
        }
    }

    /// The card that played shows its own picture again.
    pub(crate) fn stop_playing(&mut self) {
        if self.playing.take().is_some() {
            if let Some(pipe) = self.pipe.as_mut() {
                let _ = pipe.set_full(&[], 0, 0);
            }
            self.scene.touch();
        }
    }

    /// Puts a picture into the slots its card holds.
    fn put(&mut self, key: u64, art: Option<&Art>, sharp: Option<&Art>) {
        let Some(pipe) = &self.pipe else { return };
        // The loader made it the slot's size already.
        if let (Some(slot), Some(sharp)) = (self.atlas.near.slot(key), sharp) {
            pipe.upload_near(slot, &sharp.pixels);
            self.atlas.near.mark_ready(key);
        }
        if let (Some(slot), Some(art)) = (self.atlas.far.slot(key), art) {
            pipe.upload_far(slot, &fit(&art.pixels, art.width, art.height, FAR_W, FAR_H));
            self.atlas.far.mark_ready(key);
        }
    }

    /// Lets go of the oldest pictures no card shows.
    fn forget_far_ones(&mut self) {
        if self.order.len() <= KEEP_PICTURES + self.cards.len().min(KEEP_PICTURES) {
            return;
        }
        let (lo, hi) = self.scene.visible_range();
        let near: HashSet<u64> = self.cards.iter().enumerate().filter(|(i, _)| (lo..=hi).contains(i)).map(|(_, c)| c.key).collect();
        let mut keep = Vec::with_capacity(self.order.len());
        let mut drop = self.order.len() - KEEP_PICTURES;
        for k in std::mem::take(&mut self.order) {
            if drop > 0 && !near.contains(&k) {
                self.pictures.remove(&k);
                drop -= 1;
            } else {
                keep.push(k);
            }
        }
        self.order = keep;
    }

    /// Whether anything still moves (and wants frames).
    pub(crate) fn moving(&self) -> bool {
        self.scene.is_animating() || !self.drawn || (!self.owed.is_empty() && self.pipe.is_some())
    }

    /// Springs on by `dt`, the frame built when anything moved; the
    /// pictures it wants put up from those already decoded.
    pub(crate) fn tick(&mut self, dt: f32) {
        let outline = self.outline;
        let full = self.playing.and_then(|(key, w, h)| self.cards.iter().position(|c| c.key == key).map(|i| (i, w, h)));
        let built = self.scene.tick(dt, Ctx { cards: &self.cards, atlas: Some(&mut self.atlas), outline, full }).is_some();
        if built {
            self.drawn = false;
            let frame = self.scene.frame();
            let near: Vec<usize> = frame.near_jobs.iter().map(|j| j.0).collect();
            let far: Vec<usize> = frame.far_jobs.iter().map(|j| j.0).collect();
            for place in near {
                let Some(key) = self.cards.get(place).map(|c| c.key) else { continue };
                if self.no_sharp.contains(&key) {
                    self.atlas.near.release(key);
                } else if self.waiting_sharp.insert(key) {
                    self.wants.push((place, true));
                }
            }
            for place in far {
                let Some(key) = self.cards.get(place).map(|c| c.key) else { continue };
                if self.pictures.contains_key(&key) {
                    self.owe(key);
                } else if self.waiting.insert(key) {
                    self.wants.push((place, false));
                }
            }
        }
        self.put_owed();
    }

    /// The cards' frame, as last built.
    pub(crate) fn frame(&self) -> &Frame {
        self.scene.frame()
    }

    /// The card (by place) at a point, in DIPs: the one on top.
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.scene.frame().hits.iter().find(|h| h.contains(x, y)).map(|h| h.index)
    }

    /// The pipeline on `g`'s device, made (again) when the device is new.
    fn ready(&mut self, g: &Gfx) -> Result<()> {
        if self.renderer == Some(g.renderer()) && self.pipe.as_ref().is_some_and(|p| !p.lost()) {
            return Ok(());
        }
        let device: ID3D11Device = g.dxgi_device()?.cast()?;
        // SAFETY: the device's own context.
        let context = unsafe { device.GetImmediateContext()? };
        let mut pipe = Pipeline::new(&device, &context)?;
        // A new atlas: every slot asked for again.
        self.atlas = AtlasMap::new(self.cards.len());
        pipe.ensure_atlas(&self.atlas)?;
        self.waiting.clear();
        self.waiting_sharp.clear();
        self.sharp.clear();
        self.owed.clear();
        self.pipe = Some(pipe);
        self.renderer = Some(g.renderer());
        self.scene.touch();
        Ok(())
    }

    /// Lets the device's things go (the picker's window went).
    pub(crate) fn release(&mut self) {
        self.pipe = None;
        self.renderer = None;
        self.pictures.clear();
        self.order.clear();
        self.sharp.clear();
        self.waiting.clear();
        self.waiting_sharp.clear();
        self.owed.clear();
        self.atlas = AtlasMap::new(1);
    }

    /// Draws into what `g` draws into (the window, or a picture): clear, then
    /// the cards at `on`. Direct2D draws over it after (`Gfx::begin_over`).
    pub(crate) fn draw(&mut self, g: &Gfx, on: f32) -> Result<()> {
        self.ready(g)?;
        let Some(pipe) = self.pipe.as_mut() else { return Ok(()) };
        let size = (g.width, g.height);
        let res = self.view;
        // SAFETY: what Direct2D draws into (the swap chain's back buffer, or
        // an offscreen picture), as a texture; a view of it for this frame
        // only, let go before anything resizes it.
        let target: ID3D11RenderTargetView = unsafe {
            let bitmap: ID2D1Bitmap1 = g.dc.GetTarget()?.cast()?;
            let buffer: ID3D11Texture2D = bitmap.GetSurface()?.cast()?;
            let mut rtv = None;
            pipe.device_ref().CreateRenderTargetView(&buffer, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            pipe.context().ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 0.0]);
            rtv
        };
        let frame = self.scene.frame();
        if on > 0.003 && !frame.instances.is_empty() {
            pipe.fade = on;
            let drawn = pipe.draw(&target, size, res, frame, 0.0);
            pipe.fade = 1.0;
            drawn?;
        }
        self.drawn = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_case_and_differ_by_name() {
        assert_eq!(key_of(r"C:\Pics\A.jpg"), key_of(r"c:\pics\a.JPG"));
        assert_ne!(key_of(r"C:\Pics\A.jpg"), key_of(r"C:\Pics\B.jpg"));
    }

    #[test]
    fn a_key_colour_is_a_fill() {
        assert_eq!(fill_of(0xFF8000), [1.0, 128.0 / 255.0, 0.0, 1.0]);
    }
}
