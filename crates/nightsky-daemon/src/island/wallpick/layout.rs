//! Where the wallpaper picker's few controls stand: the map of the screens
//! a dragged card can go to, and a card's menu. The cards themselves are
//! the engine's ([`super::engine`]).

/// The picker's area and its pictures' shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    /// Card width over height (the screen's own shape).
    pub aspect: f32,
}

/// A small map of the screens in the top right corner: where a dragged card
/// is dropped. While a card is dragged it grows, to drop onto easily.
pub fn corner_map(f: Frame, monitors: &[(f32, f32, f32, f32)], large: bool) -> Vec<(f32, f32, f32, f32)> {
    if monitors.is_empty() {
        return Vec::new();
    }
    let (x0, y0) = monitors.iter().fold((f32::MAX, f32::MAX), |(a, b), m| (a.min(m.0), b.min(m.1)));
    let (x1, y1) = monitors.iter().fold((f32::MIN, f32::MIN), |(a, b), m| (a.max(m.0 + m.2), b.max(m.1 + m.3)));
    let (bw, bh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let grow = if large { 2.0 } else { 1.0 };
    let (aw, ah) = (f.w * 0.16 * grow, f.h * 0.12 * grow);
    let s = (aw / bw).min(ah / bh);
    let margin = 32.0;
    let (ox, oy) = (f.w - margin - bw * s, if large { 88.0 } else { margin + 4.0 });
    monitors.iter().map(|m| (ox + (m.0 - x0) * s, oy + (m.1 - y0) * s, m.2 * s - 4.0, m.3 * s - 4.0)).collect()
}

/// A card's menu: its lines, opening down and right of `at` and kept on
/// the screen.
pub const MENU_W: f32 = 260.0;
pub const MENU_LINE: f32 = 38.0;

pub fn menu(f: Frame, at: (f32, f32), lines: usize) -> Vec<(f32, f32, f32, f32)> {
    let pad = 8.0;
    let h = lines as f32 * MENU_LINE + pad * 2.0;
    let x = at.0.min(f.w - MENU_W - 16.0).max(16.0);
    let y = if at.1 + h > f.h - 16.0 { (at.1 - h).max(16.0) } else { at.1 };
    (0..lines).map(|i| (x, y + pad + i as f32 * MENU_LINE, MENU_W, MENU_LINE)).collect()
}

/// The rectangle under a point, by its place in the list.
pub fn hit_rect(rects: &[(f32, f32, f32, f32)], x: f32, y: f32) -> Option<usize> {
    rects.iter().position(|r| x >= r.0 && x <= r.0 + r.2 && y >= r.1 && y <= r.1 + r.3)
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: Frame = Frame { w: 2560.0, h: 1600.0, aspect: 1.6 };

    #[test]
    fn the_corner_map_and_menu_stay_on_screen() {
        let m = corner_map(F, &[(0.0, 0.0, 2560.0, 1600.0), (2560.0, 200.0, 1920.0, 1080.0)], false);
        let big = corner_map(F, &[(0.0, 0.0, 2560.0, 1600.0), (2560.0, 200.0, 1920.0, 1080.0)], true);
        assert!(big[0].2 > m[0].2 * 1.9 && big.iter().all(|r| r.0 + r.2 <= F.w), "larger while dragging, still on screen");
        assert!(m[1].0 > m[0].0 && m.iter().all(|r| r.0 + r.2 <= F.w - 30.0 && r.1 >= 30.0 && r.1 + r.3 < F.h * 0.2), "{m:?}");
        assert_eq!(hit_rect(&m, m[1].0 + 5.0, m[1].1 + 5.0), Some(1));
        assert_eq!(hit_rect(&m, 5.0, 5.0), None);
        let lines = menu(F, (F.w - 10.0, F.h - 10.0), 4);
        assert!(lines.iter().all(|r| r.0 >= 0.0 && r.0 + r.2 <= F.w && r.1 >= 0.0 && r.1 + r.3 <= F.h), "{lines:?}");
        assert!(lines[1].1 > lines[0].1);
    }
}
