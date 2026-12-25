//! Where the docks' icons stand, for windows flying into them and out.
//!
//! The island thread puts each dock's icon places here as it draws, only
//! while a minimize effect is on and only when they change; the fly thread
//! reads them when a window goes.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use nightsky_win::window_motion::Rect;

use super::super::dock::Dock;
use super::super::place::Place;

/// An app's icon on a dock.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub key: String,
    /// Its windows.
    pub windows: Vec<isize>,
    /// Where it stands at rest, in screen pixels.
    pub at: Rect,
}

/// A dock that's on, where it stands at rest (even while it has slid away).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The middle of its bar: a small square there, for a window whose app
    /// has no icon on it.
    pub middle: Rect,
    pub icons: Vec<Icon>,
}

/// Each dock that's on, by the screen it's on.
static ICONS: RwLock<Vec<(isize, Placed)>> = RwLock::new(Vec::new());
/// A minimize effect is on: the island keeps the icons here.
static WANTED: AtomicBool = AtomicBool::new(false);

/// Whether the island should keep the icons here.
pub fn wanted() -> bool {
    WANTED.load(Ordering::Acquire)
}

pub(super) fn want(on: bool) {
    WANTED.store(on, Ordering::Release);
    if !on && let Ok(mut held) = ICONS.write() {
        held.clear();
    }
}

/// `dock` in its window at `p`, on screen; none when it isn't on.
pub fn dock_of(dock: &Dock, form: nightsky_theme::Form, p: &Place) -> Option<Placed> {
    if !dock.on {
        return None;
    }
    let (vw, vh) = (p.w as f32 / p.scale, p.h as f32 / p.scale);
    let px = |d: f32, o: i32| o + (d * p.scale).round() as i32;
    let icons = dock
        .icon_places(form, vw, vh)
        .into_iter()
        .map(|(key, windows, r)| Icon { key, windows, at: Rect::new(px(r.left, p.x), px(r.top, p.y), px(r.right, p.x), px(r.bottom, p.y)) })
        .collect();
    let bar = dock.bar_at_rest(form, vw, vh);
    let (cx, cy) = (px((bar.left + bar.right) / 2.0, p.x), px((bar.top + bar.bottom) / 2.0, p.y));
    let half = (MIDDLE / 2.0 * p.scale).round() as i32;
    Some(Placed { middle: Rect::new(cx - half, cy - half, cx + half, cy + half), icons })
}

/// The square a window with no icon goes into, in the middle of the bar (DIPs).
const MIDDLE: f32 = 16.0;

/// Every dock that's on now, by screen.
pub fn publish(docks: Vec<(isize, Placed)>) {
    let Ok(held) = ICONS.read() else { return };
    if *held == docks {
        return;
    }
    drop(held);
    if let Ok(mut held) = ICONS.write() {
        *held = docks;
    }
}

/// Where `hwnd` goes on the dock of the screen `screen`, at rest: its app's
/// icon (with the app's key), or with no icon for it a small square in the
/// middle of the bar. None when that screen has no dock on (it keeps
/// Windows' taskbar, or the dock is off).
pub fn icon_for(hwnd: isize, screen: isize) -> Option<(Option<String>, Rect)> {
    let held = ICONS.read().ok()?;
    let (_, dock) = held.iter().find(|(s, _)| *s == screen)?;
    Some(dock.icons.iter().find(|i| i.windows.contains(&hwnd)).map_or((None, dock.middle), |i| (Some(i.key.clone()), i.at)))
}

/// Where an app's icon stands, by its key, on the dock that has it.
pub fn icon_at(key: &str) -> Option<Rect> {
    let held = ICONS.read().ok()?;
    held.iter().find_map(|(_, dock)| dock.icons.iter().find(|i| i.key == key).map(|i| i.at))
}

/// Where a window goes on a screen with no dock: a small square at the
/// bottom middle of its free area, `scale` the screen's.
pub fn no_icon(work: Rect, scale: f32) -> Rect {
    let half = (24.0 * scale).round() as i32;
    let cx = (work.left + work.right) / 2;
    let bottom = work.bottom - (8.0 * scale).round() as i32;
    Rect::new(cx - half, bottom - 2 * half, cx + half, bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_finds_its_icon_on_its_own_screen() {
        let icon = |key: &str, windows: Vec<isize>, x: i32| Icon { key: key.into(), windows, at: Rect::new(x, 1400, x + 28, 1428) };
        let middle = Rect::new(1272, 1406, 1288, 1422);
        want(true);
        publish(vec![(1, Placed { middle, icons: vec![icon("code", vec![10, 11], 100), icon("zen", vec![12], 140)] }), (2, Placed { middle, icons: vec![icon("code", vec![20], 900)] })]);
        assert_eq!(icon_for(11, 1), Some((Some("code".into()), Rect::new(100, 1400, 128, 1428))));
        assert_eq!(icon_for(20, 2).map(|i| i.1.left), Some(900), "the other screen's dock");
        assert_eq!(icon_for(20, 1), Some((None, middle)), "no icon on that dock: the middle of its bar");
        assert_eq!(icon_for(10, 3), None, "a screen with no dock");
        want(false);
        assert_eq!(icon_for(11, 1), None, "let go when no effect wants them");
        assert_eq!(no_icon(Rect::new(0, 0, 2560, 1392), 1.5), Rect::new(1244, 1308, 1316, 1380));
    }
}
