//! Pictures on the island and the rings: asking the loader for them, and their
//! GPU copies. App icons and the rings' covers are kept apart: the icons stay
//! with the dock, while covers are many and large, and go at rest.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use nightsky_engine::WheelView;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, ID2D1Bitmap1};

use super::Scene;
use crate::island::{Art, NowPlaying, Shelf};
use crate::island::gfx::{Bitmaps, Gfx, Picture, Shown};
use crate::island::unit::Pictures;

/// How many app icons are kept. There are never this many on a dock.
const ICONS: usize = 256;
/// How many covers are kept: far more than a ring shows, each up to 640 KB.
const COVERS: usize = 48;

/// Pictures that were asked for, the ones loaded (`None`: there is none), and
/// their GPU copies. Past `most`, the least lately used goes.
pub(super) struct Store {
    shelf: Shelf,
    most: usize,
    held: HashMap<String, (Option<Arc<Art>>, u64)>,
    asked: HashSet<String>,
    bitmaps: Bitmaps<String>,
    /// Counts uses, to tell which was least lately used.
    clock: u64,
    /// Counts what arrived, so a picture of them knows when it's out of date.
    arrived: u64,
}

impl Store {
    pub(super) fn new(shelf: Shelf) -> Self {
        let most = if shelf == Shelf::Icons { ICONS } else { COVERS };
        Self { shelf, most, held: HashMap::new(), asked: HashSet::new(), bitmaps: Bitmaps::new(most + 1), clock: 0, arrived: 0 }
    }

    fn ask(&mut self, loader: Option<&Sender<(String, Shelf)>>, key: &str) {
        if let Some(loader) = loader {
            if self.asked.insert(key.to_string()) {
                let _ = loader.send((key.to_string(), self.shelf));
            }
        }
    }

    pub(super) fn arrived(&self) -> u64 {
        self.arrived
    }

    pub(super) fn put(&mut self, key: String, art: Option<Arc<Art>>) {
        self.clock += 1;
        self.arrived += 1;
        self.bitmaps.remove(&key);
        self.held.insert(key, (art, self.clock));
        if self.held.len() > self.most {
            let oldest = self.held.iter().min_by_key(|(_, (_, used))| *used).map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.held.remove(&oldest);
                self.asked.remove(&oldest);
                self.bitmaps.remove(&oldest);
            }
        }
    }

    pub(super) fn art(&self, key: &str) -> Option<Arc<Art>> {
        self.held.get(key).and_then(|(art, _)| art.clone())
    }

    /// A loaded picture as a bitmap for drawing, with its size. An icon is made
    /// the size it's drawn at, once, and not scaled again every frame.
    pub(super) fn picture(&mut self, g: &Gfx, key: &str) -> Option<Picture> {
        let (art, used) = self.held.get_mut(key)?;
        self.clock += 1;
        *used = self.clock;
        let art = art.as_ref()?;
        match self.shelf {
            Shelf::Icons => self.bitmaps.small(g, key, art, (crate::island::art::icon_dips() * g.scale).ceil() as u32),
            Shelf::Covers => self.bitmaps.picture(g, key, art),
        }
    }

    /// The same with how far in it has faded.
    pub(super) fn shown(&mut self, g: &Gfx, key: &str) -> Option<Shown> {
        let (bitmap, w, h) = self.picture(g, key)?;
        Some((bitmap, w, h, self.bitmaps.fade(g, key)))
    }

    pub(super) fn fading(&self) -> bool {
        self.bitmaps.fading()
    }

    /// See [`Bitmaps::fade_frame`].
    fn fade_frame(&mut self) -> bool {
        self.bitmaps.fade_frame()
    }

    /// Changes whenever a picture is made to be drawn.
    pub(super) fn made(&self) -> u64 {
        self.bitmaps.made()
    }

    /// Lets go of the GPU copies; what was loaded stays.
    pub(super) fn forget_bitmaps(&mut self) {
        self.bitmaps.clear();
    }

    /// The same for one renderer, which is going away.
    pub(super) fn forget_renderer(&mut self, renderer: u64) {
        self.bitmaps.forget_renderer(renderer);
    }

    /// Lets go of everything: the next use loads it again, from Windows' cache.
    pub(super) fn forget(&mut self) {
        self.held.clear();
        self.asked.clear();
        self.bitmaps.clear();
    }
}

impl Scene {
    /// Where pictures are sent for.
    pub fn set_loader(&mut self, loader: Sender<(String, Shelf)>) {
        self.loader = Some(loader);
    }

    /// Asks for the pictures of the items around the chosen one, nearest first.
    pub(super) fn request_pictures(&mut self, view: &WheelView) {
        let total = view.items.len() as i32 + 1;
        let at = slot(view) as i32;
        for distance in 0..=6 {
            for k in [at + distance, at - distance] {
                let k = k.rem_euclid(total);
                let Some(key) = (k > 0).then(|| view.items[k as usize - 1].art.as_ref()).flatten() else { continue };
                self.covers.ask(self.loader.as_ref(), key);
            }
        }
    }

    /// An app's icon, for a surface with a device of its own.
    pub fn art_of(&self, key: &str) -> Option<Arc<Art>> {
        self.icons.art(key)
    }

    /// Asks for an app's icon, once.
    pub fn want_icon(&mut self, key: &str) {
        self.icons.ask(self.loader.as_ref(), key);
    }

    /// Draws something else with the app icons.
    pub fn with_icons(&mut self, draw: impl FnOnce(&mut Pictures)) {
        draw(&mut |g, key| self.icons.shown(g, key));
    }

    /// A cover or a copied picture, and how far in it has faded.
    pub(super) fn art_bitmap(&mut self, g: &Gfx, art: &Arc<Art>) -> Option<(ID2D1Bitmap1, f32)> {
        let bitmap = self.art.of(g, art)?;
        Some((bitmap, self.art.fade_of(g, art)))
    }

    /// A picture is still coming in somewhere.
    pub fn pictures_fading(&self) -> bool {
        self.art.fading() || self.icons.fading() || self.covers.fading()
    }

    /// An app's icon on a dock or a panel wants a frame: it's coming in, or
    /// just has.
    pub fn icons_want_a_frame(&mut self) -> bool {
        self.icons.fade_frame()
    }
}

/// A picture stretched to fill `r`.
pub(super) fn whole(g: &Gfx, bitmap: &ID2D1Bitmap1, r: D2D_RECT_F, a: f32) {
    // SAFETY: drawing between begin and end.
    unsafe { g.dc.DrawBitmap(bitmap, Some(&r), a, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) };
}

/// A picture filling `r`, with its edges clipped to it.
pub(super) fn cover(g: &Gfx, bitmap: &ID2D1Bitmap1, r: D2D_RECT_F, a: f32) {
    g.push_clip(r);
    whole(g, bitmap, r, a);
    g.pop_clip();
}

/// Who a track is by, and what's playing it.
pub(super) fn by_line(np: &NowPlaying) -> String {
    if np.artist.is_empty() {
        np.app.clone()
    } else if np.app.is_empty() {
        np.artist.clone()
    } else {
        format!("{} · {}", np.artist, np.app)
    }
}

/// The highlighted slot of a wheel: 0 is Cancel, items follow from 1.
pub(super) fn slot(view: &WheelView) -> usize {
    view.index.map_or(0, |i| i + 1)
}
