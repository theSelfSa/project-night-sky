//! The paper: Project Night Sky's own window on the desktop layer of every screen,
//! which shows what the wallpaper looks like, as skwd-paper's wallpaper
//! layer does: every still, every transition, and nothing (see-through) where
//! Wallpaper Engine plays.
//!
//! Where it sits (measured on build 26300): a child of Progman, straight after
//! `SHELLDLL_DefView`, so above Wallpaper Engine's `WorkerW` and below the
//! icons. The desktop layer's host (`nightsky_win::desktop_layer`) makes, places
//! and restores the windows: its window thread only pumps messages, a watch
//! thread pings it and hides the windows if it stalls past 250 ms, every call
//! into Explorer is `SMTO_ABORTIFHUNG`, `0x052C` goes only when the wallpaper
//! `WorkerW` is missing, and after an Explorer restart the windows come back by
//! themselves (about 0.7 s after the loss).
//!
//! What draws in them is the wall thread's, never the window thread's: a
//! DirectComposition swapchain per window, premultiplied alpha. A window is
//! shown once its first frame is presented, so it never flashes empty.
//!
//! A window's composition target can be made only once, so a screen that
//! moves or changes size gets a new window (a new key), never a resized one.

use nightsky_win::desktop_layer::{self, Child, Host, Wanted};

use super::fit::{Fit, Rect};
use super::gpu::{Cover, Gpu};

/// What a screen's paper shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Shows {
    /// Nothing drawn yet (hidden): Windows' own wallpaper shows.
    Nothing,
    /// A still: the picture as asked for (an exact copy's original), its fit,
    /// and whether it was decoded at full quality.
    Still { path: String, fit: Fit, sharp: bool },
    /// See-through: Wallpaper Engine plays underneath.
    Clear,
    /// A transition's frame, or a frame held for one.
    Moving,
}

/// One screen's paper.
pub struct Sheet {
    /// The shell's monitor id.
    pub monitor: String,
    /// The screen, in physical pixels on the virtual screen.
    pub rect: Rect,
    key: u64,
    child: Option<Child>,
    cover: Option<Cover>,
    pub shows: Shows,
    /// Presented at least once in this window (it may be shown).
    drawn: bool,
}

impl Sheet {
    pub fn size(&self) -> (u32, u32) {
        (self.rect.w.round().max(1.0) as u32, self.rect.h.round().max(1.0) as u32)
    }

    pub fn at(&self) -> (i32, i32, i32, i32) {
        (self.rect.x.round() as i32, self.rect.y.round() as i32, self.rect.w.round().max(1.0) as i32, self.rect.h.round().max(1.0) as i32)
    }

    /// Its window and frames are there to draw into.
    pub fn ready(&self) -> bool {
        self.cover.as_ref().is_some_and(|c| c.view().is_some())
    }

    pub fn cover(&mut self) -> Option<&mut Cover> {
        self.cover.as_mut()
    }

    pub fn window(&self) -> Option<isize> {
        self.child.map(|c| c.hwnd)
    }
}

/// Every screen's paper.
pub struct Paper {
    host: Option<Host>,
    /// The desktop can't be had (none, or its window thread stalled):
    /// changes go to Windows at once, which draws its own wallpaper.
    pub bad: bool,
    pub sheets: Vec<Sheet>,
    next_key: u64,
}

impl Paper {
    /// The host started (`notify` hears its notes, on its own threads); none
    /// when there is no desktop to start on.
    pub fn start(notify: impl Fn(desktop_layer::Note) + Send + Sync + 'static) -> Self {
        #[cfg(test)]
        let host = Host::start_with("wall", super::stand_in_test::finder_for_the_paper(), notify);
        #[cfg(not(test))]
        let host = Host::start("wall", notify);
        let bad = host.is_none();
        Self { host, bad, sheets: Vec::new(), next_key: 1 }
    }

    /// A paper with no desktop (tests).
    #[cfg(test)]
    pub fn none() -> Self {
        Self { host: None, bad: true, sheets: Vec::new(), next_key: 1 }
    }

    pub fn usable(&self) -> bool {
        self.host.is_some() && !self.bad
    }

    /// The screens there are now: a sheet for each, kept where a screen is
    /// unchanged, new where it moved, came or changed size.
    pub fn screens(&mut self, screens: &[(String, Rect)]) {
        let mut old = std::mem::take(&mut self.sheets);
        for (monitor, rect) in screens {
            match old.iter().position(|s| nightsky_win::wallpaper::same_screen(&s.monitor, monitor) && s.rect == *rect) {
                Some(i) => self.sheets.push(old.remove(i)),
                None => {
                    let key = self.next_key;
                    self.next_key += 1;
                    self.sheets.push(Sheet { monitor: monitor.clone(), rect: *rect, key, child: None, cover: None, shows: Shows::Nothing, drawn: false });
                }
            }
        }
        self.want();
    }

    /// Tells the host the windows wanted: one per sheet, shown once drawn.
    pub fn want(&self) {
        if let Some(host) = &self.host {
            host.want(wanted(&self.sheets));
        }
    }

    /// The host placed its windows: each sheet has its own. A new one (at
    /// first, or after an Explorer restart) shows nothing until it's drawn.
    pub fn placed(&mut self, children: &[Child]) {
        for s in &mut self.sheets {
            let child = children.iter().find(|c| c.key == s.key).copied();
            if child.is_some() && s.child.map(|c| (c.hwnd, c.generation)) == child.map(|c| (c.hwnd, c.generation)) {
                continue;
            }
            s.cover = None;
            s.drawn = false;
            if child.is_some() {
                s.shows = Shows::Nothing;
            }
            s.child = child;
        }
    }

    /// Every window has its frames, made on `gpu` where it has none.
    pub fn wake(&mut self, gpu: &Gpu) {
        for s in &mut self.sheets {
            let Some(child) = s.child else { continue };
            let made = match s.cover.as_mut() {
                Some(c) => c.wake(gpu),
                // Kept even if its frames fail: a window takes only one.
                None => gpu.cover_on(child.hwnd, s.at()).and_then(|c| s.cover.insert(c).wake(gpu)),
            };
            if let Err(e) = made {
                crate::log::info(format!("wallpaper paper: no frames for a screen ({e})"));
            }
        }
    }

    /// Hidden windows let go of their frames; true if any did.
    pub fn sleep(&mut self) -> bool {
        let mut any = false;
        for s in self.sheets.iter_mut().filter(|s| !s.drawn && s.ready()) {
            if let Some(c) = s.cover.as_mut() {
                c.sleep();
                any = true;
            }
        }
        any
    }

    /// Something of its own shows on a screen: a still, or a transition.
    pub fn shows_anything(&self) -> bool {
        self.sheets.iter().any(|s| matches!(s.shows, Shows::Still { .. } | Shows::Moving))
    }

    /// Explorer's desktop went: the windows and their frames with it.
    pub fn lost(&mut self) {
        for s in &mut self.sheets {
            s.child = None;
            s.cover = None;
            s.drawn = false;
            s.shows = Shows::Nothing;
        }
    }

    /// The device went: every sheet's frames with it (the windows stay,
    /// but a window's target can't be made twice, so they are made anew).
    pub fn gpu_gone(&mut self) {
        for s in &mut self.sheets {
            s.cover = None;
            s.child = None;
            s.drawn = false;
            s.shows = Shows::Nothing;
            s.key = self.next_key;
            self.next_key += 1;
        }
        self.want();
    }

    /// Sheet `i`'s frame was presented: it may show now.
    pub fn presented(&mut self, i: usize) {
        let Some(s) = self.sheets.get_mut(i) else { return };
        if !s.drawn {
            s.drawn = true;
            self.want();
        }
    }

    /// Sheet `i` is hidden: what is under it shows (Wallpaper Engine, or
    /// Windows' own wallpaper).
    pub fn conceal(&mut self, i: usize, shows: Shows) {
        let Some(s) = self.sheets.get_mut(i) else { return };
        let was = s.drawn;
        s.drawn = false;
        s.shows = shows;
        if was {
            self.want();
        }
    }

    /// The windows the host has placed.
    pub fn children(&self) -> Vec<Child> {
        self.host.as_ref().map(Host::children).unwrap_or_default()
    }

    /// Every sheet is hidden: Windows' own wallpaper shows (no desktop, a
    /// stall, no graphics card).
    pub fn hide(&mut self) {
        for s in &mut self.sheets {
            s.drawn = false;
            s.shows = Shows::Nothing;
        }
        self.want();
    }
}

/// The windows wanted for these sheets: one each under the icons, shown
/// once drawn.
fn wanted(sheets: &[Sheet]) -> Vec<Wanted> {
    sheets
        .iter()
        .map(|s| {
            let (x, y, w, h) = s.at();
            Wanted { key: s.key, rect: desktop_layer::Rect { x, y, w, h }, layer: desktop_layer::Layer::BelowIcons, visible: s.drawn }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_that_moves_gets_a_new_window_and_one_that_stays_keeps_its_own() {
        let mut p = Paper::none();
        let a = Rect::new(0.0, 0.0, 2560.0, 1600.0);
        let b = Rect::new(-1920.0, 200.0, 1920.0, 1080.0);
        p.screens(&[("A".into(), a), ("B".into(), b)]);
        let keys: Vec<u64> = p.sheets.iter().map(|s| s.key).collect();
        assert_eq!(keys, vec![1, 2]);
        // B moves; A stays.
        p.screens(&[("A".into(), a), ("B".into(), Rect::new(2560.0, 0.0, 1920.0, 1080.0))]);
        assert_eq!(p.sheets.iter().map(|s| s.key).collect::<Vec<_>>(), vec![1, 3], "a window's target is made once: a moved screen gets a new window");
        let w = wanted(&p.sheets);
        assert!(w.iter().all(|w| w.layer == desktop_layer::Layer::BelowIcons && !w.visible), "under the icons, hidden until drawn");
        assert_eq!((w[1].rect.x, w[1].rect.w), (2560, 1920));
    }

    /// A hidden window of the test's own, as the host would place it.
    fn window(key: u64) -> Child {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_POPUP};
        use windows::core::w;
        // SAFETY: a plain hidden window; it goes with the test's thread.
        let hwnd = unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("Static"), w!("Project Night Sky check"), WS_POPUP, 0, 0, 64, 40, None, None, None, None) }.unwrap();
        Child { key, hwnd: hwnd.0 as isize, layer: desktop_layer::Layer::BelowIcons, rect: desktop_layer::Rect { x: 0, y: 0, w: 64, h: 40 }, generation: 1 }
    }

    /// The card isn't needed to know the windows; hidden, they let go of
    /// their frames; and the card gone, new windows are drawn into again.
    #[test]
    fn frames_go_when_hidden_and_come_back_for_the_next_change() {
        let (a, b) = (Rect::new(0.0, 0.0, 64.0, 40.0), Rect::new(64.0, 0.0, 64.0, 40.0));
        let mut p = Paper::none();
        p.screens(&[("A".into(), a), ("B".into(), b)]);
        let children = [window(p.sheets[0].key), window(p.sheets[1].key)];
        p.placed(&children);
        assert!(p.sheets.iter().all(|s| s.window().is_some() && !s.ready()) && !p.shows_anything(), "placed with no card");
        p.conceal(0, Shows::Clear);

        let gpu = Gpu::warp_with_paper().unwrap();
        p.wake(&gpu);
        assert!(p.sheets.iter().all(Sheet::ready));
        assert_eq!(p.sheets[0].shows, Shows::Clear, "what a screen shows is known already");
        p.placed(&children);
        assert!(p.sheets.iter().all(Sheet::ready), "told of the same windows again: nothing is made anew");

        // A shows Wallpaper Engine, B a still: only A's frames go.
        p.sheets[1].shows = Shows::Still { path: "b.png".into(), fit: Fit::Fill, sharp: true };
        p.presented(1);
        assert!(p.shows_anything() && p.sleep());
        assert!(!p.sheets[0].ready() && p.sheets[1].ready());
        assert!(!p.sleep(), "asleep already");
        p.wake(&gpu);
        assert!(p.sheets.iter().all(Sheet::ready), "awake in the same window");
        p.sheets[0].cover().unwrap().present(true).unwrap();

        // The card goes: a window's frames can be hung only once, so new ones are asked for.
        let keys: Vec<u64> = p.sheets.iter().map(|s| s.key).collect();
        p.gpu_gone();
        drop(gpu);
        assert!(p.sheets.iter().zip(&keys).all(|(s, k)| s.key != *k && !s.ready() && s.window().is_none()));
        let gpu = Gpu::warp_with_paper().unwrap();
        p.placed(&[window(p.sheets[0].key), window(p.sheets[1].key)]);
        p.wake(&gpu);
        for s in &mut p.sheets {
            s.cover().unwrap().present(true).unwrap();
        }
    }

    /// What the paper's card and frames cost, and what's left once they go;
    /// and how long making them takes a change that finds none. `cargo test
    /// -p nightsky-daemon -- --ignored --nocapture what_the_paper_holds`.
    #[test]
    #[ignore = "makes a graphics device; prints what it holds"]
    fn what_the_paper_holds() {
        use crate::{vram, wall::effects};
        // Window motion's device is there besides, as in Project Night Sky.
        let motion = Gpu::new().unwrap();
        let card = vram::card(&motion.device);
        println!("without it: {:.0} MB, {} threads", vram::used(&card), vram::threads());
        let mut p = Paper::none();
        p.screens(&[("A".into(), Rect::new(0.0, 0.0, 2560.0, 1600.0))]);
        for i in 1..=3 {
            p.placed(&[window(p.sheets[0].key)]);
            let t = std::time::Instant::now();
            let gpu = Gpu::new().unwrap();
            let fx = effects::Skwd::new(&gpu.device).unwrap();
            p.wake(&gpu);
            let took = t.elapsed();
            p.sheets[0].cover().unwrap().present(true).unwrap();
            println!("{i}: made in {took:?}: {:.0} MB, {} threads", vram::used(&card), vram::threads());
            p.conceal(0, Shows::Clear);
            p.sleep();
            gpu.trim();
            println!("   its frames asleep: {:.0} MB", vram::used(&card));
            p.gpu_gone();
            drop((fx, gpu));
            std::thread::sleep(std::time::Duration::from_millis(500));
            println!("   let go: {:.0} MB, {} threads", vram::used(&card), vram::threads());
        }
    }
}
