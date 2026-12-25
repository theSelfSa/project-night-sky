// Adapted from skwd-wall by liixini (MIT), src/rendering/scene/atlas.rs (and its
// tier tests) at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc.
//! Where each card's picture sits on the graphics card: two tiers, filled
//! nearest the focus first and reused least recently used first.
//!
//! - The near tier is a texture array with mips, one picture a layer, for the
//!   focus, the pointer's card and any card drawn big.
//! - The far tier is a few big layers cut into small slots, for every other
//!   card on screen and the ones just past its edges.
//!
//! A picture is stored stretched to its slot; the card's cover crop is worked
//! out from the picture's own size, so nothing is cut twice. A card whose
//! picture isn't here yet shows its average colour (never blank).
//!
//! Keys are the picker's own (a picture's path hashed): a list sorted or
//! filtered again keeps what is already up.

use std::collections::{HashMap, HashSet};

/// A near layer. Project Night Sky: skwd-wall's is 384 × 240, its focus then drawn from
/// the full picture; ours holds a card at the size it is drawn, so the focus
/// and the cards beside it are all sharp, and stay so as they move.
pub const NEAR_W: u32 = 1280;
pub const NEAR_H: u32 = 800;
/// Near layers: the focus, its neighbours and the pointer's card (5.5 MB
/// each on the graphics card, let go a minute after the picker closes).
pub const NEAR_CAP: u32 = 20;
/// A far slot: crisp up to about 250 pixels across on screen.
pub const FAR_W: u32 = 192;
pub const FAR_H: u32 = 120;
/// A far layer's side.
pub const FAR_SIZE: u32 = 2048;
/// Far layers at most (16 MB each): 680 cards; past that the least recently
/// used give their slots up.
pub const FAR_LAYERS_CAP: u32 = 4;
/// The smallest mip kept for the near tier.
const NEAR_MIP_MIN: u32 = 16;

pub const fn far_slots_per_layer() -> u32 {
    (FAR_SIZE / FAR_W) * (FAR_SIZE / FAR_H)
}

pub const fn near_mip_count() -> u32 {
    let (mut w, mut h, mut count) = (NEAR_W, NEAR_H, 0u32);
    loop {
        count += 1;
        let (nw, nh) = (w / 2, h / 2);
        if (if nw < nh { nw } else { nh }) < NEAR_MIP_MIN {
            break;
        }
        w = nw;
        h = nh;
    }
    count
}

pub const NEAR_MIPS: u32 = near_mip_count();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    Pending,
    Ready,
}

#[derive(Debug, Clone, Copy)]
pub struct Slot {
    pub id: u32,
    pub state: SlotState,
    last_used: u64,
}

/// One tier's slots: who holds which, and who was used last.
pub struct TierMap {
    slot_of: HashMap<u64, Slot>,
    free: Vec<u32>,
    clock: u64,
    previous_frame: HashSet<u64>,
    current_frame: HashSet<u64>,
}

impl TierMap {
    fn new(capacity: u32) -> Self {
        Self { slot_of: HashMap::new(), free: (0..capacity).rev().collect(), clock: 0, previous_frame: HashSet::new(), current_frame: HashSet::new() }
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn touch(&mut self, key: u64) {
        let now = self.tick();
        if let Some(slot) = self.slot_of.get_mut(&key) {
            slot.last_used = now;
        }
    }

    /// A new frame: what the last one drew stays safe from reuse for this one.
    pub fn begin_frame(&mut self) {
        self.previous_frame = std::mem::take(&mut self.current_frame);
    }

    /// Drawn this frame: not to be given away under it.
    pub fn pin(&mut self, key: u64) {
        self.current_frame.insert(key);
        self.touch(key);
    }

    /// A slot for `key` to be filled: None when it has one already, or when
    /// every slot is drawn now or was last frame.
    pub fn acquire(&mut self, key: u64) -> Option<u32> {
        let now = self.tick();
        if let Some(slot) = self.slot_of.get_mut(&key) {
            slot.last_used = now;
            return None;
        }
        let id = if let Some(id) = self.free.pop() {
            id
        } else {
            let cand = self
                .slot_of
                .iter()
                .filter(|(candidate, slot)| slot.state == SlotState::Ready && !self.previous_frame.contains(candidate) && !self.current_frame.contains(candidate))
                .min_by_key(|(_, slot)| slot.last_used)
                .map(|(&key, _)| key)?;
            self.slot_of.remove(&cand).map(|slot| slot.id)?
        };
        self.slot_of.insert(key, Slot { id, state: SlotState::Pending, last_used: now });
        Some(id)
    }

    pub fn mark_ready(&mut self, key: u64) {
        if let Some(slot) = self.slot_of.get_mut(&key) {
            slot.state = SlotState::Ready;
        }
    }

    pub fn ready(&self, key: u64) -> Option<u32> {
        match self.slot_of.get(&key) {
            Some(slot) if slot.state == SlotState::Ready => Some(slot.id),
            _ => None,
        }
    }

    /// The slot `key` holds or waits on.
    pub fn slot(&self, key: u64) -> Option<u32> {
        self.slot_of.get(&key).map(|s| s.id)
    }

    pub fn is_known(&self, key: u64) -> bool {
        self.slot_of.contains_key(&key)
    }

    pub fn release(&mut self, key: u64) {
        if let Some(slot) = self.slot_of.remove(&key) {
            self.free.push(slot.id);
        }
    }

    /// Project Night Sky: the slots still waiting for their picture are free again (what
    /// was asked for was let go): their cards ask again.
    pub fn release_pending(&mut self) {
        let waiting: Vec<u64> = self.slot_of.iter().filter(|(_, s)| s.state == SlotState::Pending).map(|(k, _)| *k).collect();
        for key in waiting {
            self.release(key);
        }
    }
}

/// Both tiers, and the pictures that failed to load (asked for no more).
pub struct AtlasMap {
    pub near: TierMap,
    pub far: TierMap,
    pub far_layers: u32,
    pub failed: HashSet<u64>,
}

impl AtlasMap {
    /// For a library of `cards`: as many far layers as it needs, up to the
    /// cap, and every slot those layers hold. (Project Night Sky: skwd-wall gives out
    /// only `cards` slots. Our list comes in parts, the first frame before
    /// any of it, and a longer list that still fits the layers keeps the
    /// atlas: the cards past the first count then never got a slot.)
    pub fn new(cards: usize) -> Self {
        let per = far_slots_per_layer();
        let far_layers = (cards as u32).div_ceil(per).clamp(1, FAR_LAYERS_CAP);
        Self { near: TierMap::new(NEAR_CAP), far: TierMap::new(far_layers * per), far_layers, failed: HashSet::new() }
    }

    pub fn begin_frame(&mut self) {
        self.near.begin_frame();
        self.far.begin_frame();
    }

    /// Where far slot `id` is: its layer and top left corner, in pixels.
    pub fn far_px(id: u32) -> (u32, u32, u32) {
        let per = far_slots_per_layer();
        let cols = FAR_SIZE / FAR_W;
        let (layer, within) = (id / per, id % per);
        (layer, (within % cols) * FAR_W, (within / cols) * FAR_H)
    }

    /// Far slot `id` as texture coordinates (half a pixel in, so a
    /// neighbour never bleeds in): offset, size, layer.
    pub fn far_uv(id: u32) -> ([f32; 2], [f32; 2], u32) {
        let (layer, x, y) = Self::far_px(id);
        let size = FAR_SIZE as f32;
        let inset = 0.5;
        ([(x as f32 + inset) / size, (y as f32 + inset) / size], [(FAR_W as f32 - 2.0 * inset) / size, (FAR_H as f32 - 2.0 * inset) / size], layer)
    }

    /// Near slot `id`: a whole layer.
    pub fn near_uv(id: u32) -> ([f32; 2], [f32; 2], u32) {
        ([0.0, 0.0], [1.0, 1.0], id)
    }
}

/// A BGRA picture scaled to `w` × `h` (each output pixel the average of the
/// source pixels under it; between its neighbours when growing): what a slot holds.
pub fn fit(pixels: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    if sw == 0 || sh == 0 || pixels.len() < (sw * sh * 4) as usize {
        return out;
    }
    // Project Night Sky: a picture at the size asked for is a copy, and twice that a
    // plain 2 × 2 average, without the general loop.
    if (sw, sh) == (w, h) {
        return pixels[..out.len()].to_vec();
    }
    if (sw, sh) == (w * 2, h * 2) {
        let row = (sw * 4) as usize;
        for y in 0..h as usize {
            let (a, b) = (&pixels[y * 2 * row..][..row], &pixels[(y * 2 + 1) * row..][..row]);
            for x in 0..w as usize {
                let o = (y * w as usize + x) * 4;
                for c in 0..4 {
                    let s = u32::from(a[x * 8 + c]) + u32::from(a[x * 8 + 4 + c]) + u32::from(b[x * 8 + c]) + u32::from(b[x * 8 + 4 + c]);
                    out[o + c] = ((s + 2) / 4) as u8;
                }
            }
        }
        return out;
    }
    // Project Night Sky: growing either way is smooth: the nearest pixel made squares.
    if sw < w || sh < h {
        return grow(pixels, sw, sh, w, h);
    }
    let (fx, fy) = (sw as f32 / w as f32, sh as f32 / h as f32);
    for y in 0..h {
        let y0 = ((y as f32 * fy) as u32).min(sh - 1);
        let y1 = (((y + 1) as f32 * fy).ceil() as u32).clamp(y0 + 1, sh);
        for x in 0..w {
            let x0 = ((x as f32 * fx) as u32).min(sw - 1);
            let x1 = (((x + 1) as f32 * fx).ceil() as u32).clamp(x0 + 1, sw);
            let mut acc = [0u32; 4];
            for sy in y0..y1 {
                let row = (sy * sw) as usize * 4;
                for sx in x0..x1 {
                    let p = row + sx as usize * 4;
                    for (a, v) in acc.iter_mut().zip(&pixels[p..p + 4]) {
                        *a += u32::from(*v);
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((y * w + x) * 4) as usize;
            for (v, a) in out[o..o + 4].iter_mut().zip(acc) {
                *v = ((a + n / 2) / n) as u8;
            }
        }
    }
    out
}

/// `fit` for a picture smaller than its slot: each pixel between the four
/// around it (in 1/256ths).
fn grow(pixels: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    let at = |i: u32, from: u32, to: u32| {
        let p = ((f64::from(i) + 0.5) * f64::from(from) / f64::from(to) - 0.5).clamp(0.0, f64::from(from - 1));
        let a = p as u32;
        (a as usize, (a + 1).min(from - 1) as usize, ((p - f64::from(a)) * 256.0) as u32)
    };
    let columns: Vec<(usize, usize, u32)> = (0..w).map(|x| at(x, sw, w)).collect();
    let row = sw as usize * 4;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let (y0, y1, fy) = at(y, sh, h);
        let (a, b) = (&pixels[y0 * row..][..row], &pixels[y1 * row..][..row]);
        for &(x0, x1, fx) in &columns {
            for c in 0..4 {
                let mix = |line: &[u8]| u32::from(line[x0 * 4 + c]) * (256 - fx) + u32::from(line[x1 * 4 + c]) * fx;
                out.push(((mix(a) * (256 - fy) + mix(b) * fy + 32768) >> 16) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_grows_smoothly() {
        // Black beside white, four times as wide: no hard step, the ends kept.
        let px = [0, 0, 0, 255, 255, 255, 255, 255];
        let out = fit(&px, 2, 1, 8, 2);
        let line: Vec<u8> = out.chunks_exact(4).take(8).map(|p| p[0]).collect();
        assert_eq!((line[0], line[7]), (0, 255));
        assert!(line.windows(2).all(|p| p[0] <= p[1] && p[1] - p[0] < 80), "{line:?}");
        assert!(out.chunks_exact(4).all(|p| p[3] == 255));
    }

    #[test]
    fn slots_that_wait_are_given_back_and_filled_ones_kept() {
        let mut tier = TierMap::new(3);
        tier.acquire(1);
        tier.acquire(2);
        tier.mark_ready(1);
        tier.release_pending();
        assert!(tier.ready(1).is_some() && !tier.is_known(2));
        assert!(tier.acquire(2).is_some(), "asked for again");
    }

    #[test]
    fn reuse_takes_the_least_recently_used_ready_slot() {
        let mut tier = TierMap::new(2);
        assert_eq!(tier.acquire(10), Some(0));
        assert_eq!(tier.acquire(11), Some(1));
        tier.mark_ready(10);
        tier.mark_ready(11);
        tier.touch(10);
        tier.begin_frame();
        tier.begin_frame();
        // 11 was used longer ago: its slot goes.
        assert_eq!(tier.acquire(12), Some(1));
        assert!(!tier.is_known(11) && tier.ready(10) == Some(0));
    }

    #[test]
    fn a_slot_drawn_now_or_last_frame_is_never_given_away() {
        let mut tier = TierMap::new(1);
        assert_eq!(tier.acquire(1), Some(0));
        tier.mark_ready(1);
        tier.pin(1);
        assert_eq!(tier.acquire(2), None);
        tier.begin_frame();
        assert_eq!(tier.acquire(2), None, "drawn last frame");
        tier.begin_frame();
        assert_eq!(tier.acquire(2), Some(0));
    }

    #[test]
    fn a_pending_slot_is_never_given_away() {
        let mut tier = TierMap::new(1);
        assert_eq!(tier.acquire(1), Some(0));
        tier.begin_frame();
        tier.begin_frame();
        assert_eq!(tier.acquire(2), None);
        tier.release(1);
        assert_eq!(tier.acquire(2), Some(0));
    }

    #[test]
    fn far_slots_tile_their_layers_and_stay_inside() {
        let per = far_slots_per_layer();
        assert_eq!(AtlasMap::far_px(0), (0, 0, 0));
        assert_eq!(AtlasMap::far_px(per), (1, 0, 0));
        let (layer, x, y) = AtlasMap::far_px(per - 1);
        assert_eq!(layer, 0);
        assert!(x + FAR_W <= FAR_SIZE && y + FAR_H <= FAR_SIZE);
        let (o, s, _) = AtlasMap::far_uv(per - 1);
        assert!(o[0] + s[0] <= 1.0 && o[1] + s[1] <= 1.0);
        assert_eq!(AtlasMap::new(10).far_layers, 1);
        // Made for few, it holds all its layer can: a longer list fits too.
        let mut few = AtlasMap::new(0);
        assert!((0..u64::from(per)).all(|k| few.far.acquire(k).is_some()));
        assert!(few.far.acquire(u64::from(per)).is_none());
        assert_eq!(AtlasMap::new(per as usize + 1).far_layers, 2);
        assert_eq!(AtlasMap::new(100_000).far_layers, FAR_LAYERS_CAP);
    }

    #[test]
    fn near_mips_stop_at_the_smallest_kept() {
        // 1280×800, then 400, 200, 100, 50 and 25 high; 12 is under 16: six.
        assert_eq!(NEAR_MIPS, 6);
    }

    #[test]
    fn fit_averages_shrinking_and_keeps_a_flat_colour() {
        let flat: Vec<u8> = [10u8, 20, 30, 255].repeat(8 * 6);
        assert_eq!(fit(&flat, 8, 6, 3, 2), [10u8, 20, 30, 255].repeat(6));
        let two = [0u8, 0, 0, 255, 200, 200, 200, 255];
        assert_eq!(fit(&two, 2, 1, 1, 1), vec![100, 100, 100, 255]);
        assert_eq!(fit(&two, 2, 1, 4, 1).len(), 16);
    }

    #[test]
    fn fit_copies_the_same_size_and_averages_an_exact_half() {
        let px: Vec<u8> = (0..4 * 6 * 4).map(|i| (i * 37 % 251) as u8).collect();
        assert_eq!(fit(&px, 4, 6, 4, 6), px);
        let half = fit(&px, 4, 6, 2, 3);
        for (y, x, c) in (0..3).flat_map(|y| (0..2).flat_map(move |x| (0..4).map(move |c| (y, x, c)))) {
            let at = |sx: usize, sy: usize| u32::from(px[(sy * 4 + sx) * 4 + c]);
            let sum = at(x * 2, y * 2) + at(x * 2 + 1, y * 2) + at(x * 2, y * 2 + 1) + at(x * 2 + 1, y * 2 + 1);
            assert_eq!(u32::from(half[(y * 2 + x) * 4 + c]), (sum + 2) / 4);
        }
    }
}
