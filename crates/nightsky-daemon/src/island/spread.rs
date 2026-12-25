//! The Spread: every window at once, in rows, the way Task View and Mission
//! Control show them. Each starts exactly where it is on the screen and flies
//! to its place, and the chosen one flies back. The rows are in the order the
//! windows were used, so the knob and the arrows go through them in reading
//! order; up and down go to the window above or below.
//!
//! Only the places are worked out here: the live pictures, the keys and the
//! pointer are the switcher's own ([`super::switcher`]).

use std::sync::Mutex;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::gfx::rect;

/// Between two windows across, and between two rows (a name stands there).
const ACROSS: f32 = 30.0;
const DOWN: f32 = 58.0;
/// A window never shows bigger than this part of itself.
const MOST: f32 = 0.95;
/// A name's strip under a window: how far down it starts, and its height.
pub(super) const NAME: (f32, f32) = (8.0, 26.0);

/// Where the rows last stood: each window's row and its middle across.
static ROWS: Mutex<Vec<(usize, f32)>> = Mutex::new(Vec::new());

/// A small window is shown somewhat bigger next to the others than it is, so
/// it can be read: half as big again for a tiny one, as it is for a tall one.
fn weight(h: f32, area_h: f32) -> f32 {
    1.5 - 0.5 * (h / area_h.max(1.0)).clamp(0.0, 1.0)
}

/// Splits `widths` in order into `n` rows of about the same width.
fn split(widths: &[f32], n: usize) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::with_capacity(n);
    let mut from = 0;
    let mut left: f32 = widths.iter().sum();
    for row in 0..n {
        let rows_after = n - row - 1;
        if rows_after == 0 {
            rows.push(from..widths.len());
            break;
        }
        let ideal = left / (rows_after + 1) as f32;
        let mut to = from + 1;
        let mut w = widths[from];
        // One more while that comes nearer to an even share, and every row
        // after still has a window.
        while to < widths.len() - rows_after && (w + widths[to] - ideal).abs() <= (ideal - w).abs() {
            w += widths[to];
            to += 1;
        }
        left -= w;
        rows.push(from..to);
        from = to;
    }
    rows
}

/// Where windows of these sizes stand in `area`, in order, in as many rows as
/// show them biggest.
pub(super) fn places(sizes: &[(f32, f32)], area: D2D_RECT_F) -> Vec<(D2D_RECT_F, usize)> {
    if sizes.is_empty() {
        return Vec::new();
    }
    let (aw, ah) = ((area.right - area.left).max(1.0), (area.bottom - area.top).max(1.0));
    let sizes: Vec<(f32, f32)> = sizes
        .iter()
        .map(|&(w, h)| {
            let (w, h) = if w < 1.0 || h < 1.0 { (aw * 0.5, ah * 0.5) } else { (w, h) };
            let k = weight(h, ah);
            (w * k, h * k)
        })
        .collect();
    let widths: Vec<f32> = sizes.iter().map(|s| s.0).collect();
    let mut best: Option<(f32, Vec<std::ops::Range<usize>>)> = None;
    for n in 1..=sizes.len() {
        let (free_w, free_h) = (aw, ah - DOWN * n as f32);
        if free_h < ah * 0.2 {
            break;
        }
        let rows = split(&widths, n);
        let tall: f32 = rows.iter().map(|r| sizes[r.clone()].iter().map(|s| s.1).fold(0.0, f32::max)).sum();
        let across = rows.iter().map(|r| (free_w - ACROSS * (r.len() - 1) as f32).max(1.0) / widths[r.clone()].iter().sum::<f32>()).fold(f32::MAX, f32::min);
        let k = across.min(free_h / tall);
        if best.as_ref().is_none_or(|(b, _)| k > *b) {
            best = Some((k, rows));
        }
    }
    let (k, rows) = best.unwrap_or_else(|| (aw / widths.iter().sum::<f32>().max(1.0), split(&widths, 1)));
    // Bigger than itself is only blurred: each stops at its own size.
    let shown = |i: usize| {
        let most = MOST / weight(sizes[i].1 / 1.5, ah).max(1.0);
        let k = k.min(most);
        (sizes[i].0 * k, sizes[i].1 * k)
    };
    let heights: Vec<f32> = rows.iter().map(|r| r.clone().map(|i| shown(i).1).fold(0.0, f32::max)).collect();
    let mut y = area.top + (ah - heights.iter().sum::<f32>() - DOWN * rows.len() as f32) / 2.0;
    let mut out = Vec::with_capacity(sizes.len());
    for (n, (row, h)) in rows.into_iter().zip(heights).enumerate() {
        let wide: f32 = row.clone().map(|i| shown(i).0).sum::<f32>() + ACROSS * (row.len() - 1) as f32;
        let mut x = area.left + (aw - wide) / 2.0;
        for i in row {
            let (w, own) = shown(i);
            // Stood on the row's foot, where its name is.
            out.push((rect(x, y + h - own, w, own), n));
            x += w + ACROSS;
        }
        y += h + DOWN;
    }
    out
}

/// What's left of `whole` round `holes`, as rectangles that never overlap:
/// on their way, the windows lie over each other, and no fill rule cuts
/// crossing holes out of one shape.
pub(super) fn around(whole: D2D_RECT_F, holes: &[D2D_RECT_F]) -> Vec<D2D_RECT_F> {
    let mut ys: Vec<f32> = holes.iter().flat_map(|h| [h.top, h.bottom]).chain([whole.top, whole.bottom]).map(|y| y.clamp(whole.top, whole.bottom)).collect();
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let mut out: Vec<D2D_RECT_F> = Vec::new();
    for band in ys.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut cuts: Vec<(f32, f32)> = holes.iter().filter(|h| h.top <= top && h.bottom >= bottom && h.right > h.left).map(|h| (h.left, h.right)).collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = whole.left;
        for (from, to) in cuts.into_iter().chain([(whole.right, whole.right)]) {
            let from = from.min(whole.right);
            if from > x {
                // The same piece as in the band above only grows.
                match out.iter_mut().find(|r| r.bottom == top && r.left == x && r.right == from) {
                    Some(r) => r.bottom = bottom,
                    None => out.push(D2D_RECT_F { left: x, top, right: from, bottom }),
                }
            }
            x = x.max(to);
        }
    }
    out
}

/// The free middle of a screen `vw` x `vh`.
pub(super) fn area(vw: f32, vh: f32) -> D2D_RECT_F {
    let (side, end) = ((vw * 0.05).max(24.0), (vh * 0.06).max(24.0));
    rect(side, end, vw - side * 2.0, vh - end * 2.0)
}

/// Tells [`beside`] where the windows stand now (none: the Spread isn't up).
pub(super) fn note(places: &[(D2D_RECT_F, usize)]) {
    let rows = places.iter().map(|(r, row)| (*row, (r.left + r.right) / 2.0)).collect();
    *ROWS.lock().unwrap_or_else(|p| p.into_inner()) = rows;
}

/// The window above (`down` false) or below the one at `index`, round the
/// ends. None when the Spread isn't up, or it's one row.
pub fn beside(index: usize, down: bool) -> Option<usize> {
    nearest(&ROWS.lock().unwrap_or_else(|p| p.into_inner()), index, down)
}

/// The same, but none past the first or the last row: over the first are the
/// desktops ([`super::overview`]).
pub fn over(index: usize, down: bool) -> Option<usize> {
    let rows = ROWS.lock().unwrap_or_else(|p| p.into_inner());
    let row = rows.get(index)?.0;
    let last = rows.last()?.0;
    if (down && row == last) || (!down && row == 0) { None } else { nearest(&rows, index, down) }
}

fn nearest(rows: &[(usize, f32)], index: usize, down: bool) -> Option<usize> {
    let &(row, x) = rows.get(index)?;
    let n = rows.last()?.0 + 1;
    if n < 2 {
        return None;
    }
    let to = if down { (row + 1) % n } else { (row + n - 1) % n };
    rows.iter().enumerate().filter(|(_, (r, _))| *r == to).min_by(|a, b| (a.1.1 - x).abs().total_cmp(&(b.1.1 - x).abs())).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: D2D_RECT_F = D2D_RECT_F { left: 100.0, top: 60.0, right: 1900.0, bottom: 1100.0 };

    fn sizes(n: usize) -> Vec<(f32, f32)> {
        let some = [(1600.0, 1000.0), (800.0, 600.0), (420.0, 900.0), (1900.0, 1040.0), (300.0, 200.0)];
        (0..n).map(|i| some[i % some.len()]).collect()
    }

    #[test]
    fn every_window_is_in_its_order_whole_and_apart_from_the_others() {
        for n in 1..=40 {
            let list = sizes(n);
            let at = places(&list, AREA);
            assert_eq!(at.len(), n);
            for (i, (r, row)) in at.iter().enumerate() {
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                assert!(r.left >= AREA.left - 0.5 && r.right <= AREA.right + 0.5 && r.top >= AREA.top - 0.5 && r.bottom + NAME.0 + NAME.1 <= AREA.bottom + 0.5, "{n}: {i} at {r:?}");
                assert!((w / h - list[i].0 / list[i].1).abs() < 0.01, "its own shape");
                assert!(w <= list[i].0 * MOST + 0.5, "{n}: {i} no bigger than it is: {w} of {}", list[i].0);
                for (other, other_row) in &at[..i] {
                    if other_row == row {
                        assert!(other.right + ACROSS <= r.left + 0.5, "in reading order, apart");
                    } else {
                        assert!(other_row < row && other.bottom + NAME.0 + NAME.1 <= r.top + 0.5, "its name has its room");
                    }
                }
            }
        }
    }

    #[test]
    fn one_window_stands_in_the_middle_and_four_make_two_rows() {
        let one = places(&[(1600.0, 900.0)], AREA)[0].0;
        assert!(((one.left + one.right) / 2.0 - 1000.0).abs() < 0.5);
        let four = places(&[(1600.0, 900.0); 4], AREA);
        assert_eq!(four.iter().map(|p| p.1).collect::<Vec<_>>(), [0, 0, 1, 1]);
        assert!(places(&[], AREA).is_empty());
        assert_eq!(places(&[(0.0, 0.0)], AREA).len(), 1, "a window with no size still shows");
    }

    #[test]
    fn the_backdrop_goes_round_every_window_and_over_none() {
        let whole = rect(0.0, 0.0, 100.0, 80.0);
        // Two that cross, one half off the screen, one of no size.
        let holes = [rect(10.0, 10.0, 40.0, 30.0), rect(30.0, 20.0, 40.0, 40.0), rect(90.0, 60.0, 40.0, 40.0), rect(5.0, 5.0, 0.0, 10.0)];
        let pieces = around(whole, &holes);
        for y in 0..80 {
            for x in 0..100 {
                let at = |r: &D2D_RECT_F| (x as f32 + 0.5) > r.left && (x as f32 + 0.5) < r.right && (y as f32 + 0.5) > r.top && (y as f32 + 0.5) < r.bottom;
                let covered = pieces.iter().filter(|r| at(r)).count();
                assert_eq!(covered, usize::from(!holes.iter().any(at)), "{x},{y}");
            }
        }
        assert_eq!(around(whole, &[]), vec![whole]);
    }

    #[test]
    fn up_and_down_go_to_the_nearest_window_in_the_next_row() {
        let rows = [(0, 100.0), (0, 300.0), (0, 500.0), (1, 200.0), (1, 480.0)];
        assert_eq!(nearest(&rows, 2, true), Some(4));
        assert_eq!(nearest(&rows, 0, true), Some(3));
        assert_eq!(nearest(&rows, 4, false), Some(2));
        assert_eq!(nearest(&rows, 4, true), Some(2), "round the end");
        assert_eq!(nearest(&rows[..3], 1, true), None, "one row");
        assert_eq!(nearest(&[], 0, true), None);
    }
}
