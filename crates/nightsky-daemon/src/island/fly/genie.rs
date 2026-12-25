//! The Genie: a window's picture poured into its dock icon down a funnel.
//!
//! The picture is cut into rows across the way it travels. Each row stays
//! straight; its two ends follow the funnel's walls, an S-curve from the
//! window's edges to the icon's. Two phases overlap, as the classic effect
//! has them: the walls bend in first, then the picture slides down them
//! into the icon. Worked out in a frame where the icon is "below", so a
//! dock on any side, or on another screen, goes the same way.

/// Rows the picture is cut into.
pub const ROWS: usize = 48;

/// A rectangle in overlay pixels: left, top, right, bottom.
pub type Box4 = [f32; 4];

/// One row: its two ends on screen, and where they are in the picture (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub left: (f32, f32),
    pub right: (f32, f32),
    pub left_uv: (f32, f32),
    pub right_uv: (f32, f32),
}

/// Which way the icon lies from the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    Down,
    Up,
    Left,
    Right,
}

/// The way from `from` to `to`: down when the icon is below the window
/// (or in its lowest quarter, as for a maximized window over the dock),
/// however far off to the side, so the funnel bends sideways to it and
/// never turns over; up likewise; else toward the side it's on.
pub fn toward(from: Box4, to: Box4) -> Toward {
    let quarter = (from[3] - from[1]) * 0.25;
    if to[1] >= from[3] - quarter {
        Toward::Down
    } else if to[3] <= from[1] + quarter {
        Toward::Up
    } else if (to[0] + to[2]) / 2.0 >= (from[0] + from[2]) / 2.0 {
        Toward::Right
    } else {
        Toward::Left
    }
}

/// A point from the travelling frame (x across, y along the way) to the
/// overlay's, and back: the frame turns so the icon is below.
fn to_frame(t: Toward, (x, y): (f32, f32)) -> (f32, f32) {
    match t {
        Toward::Down => (x, y),
        Toward::Up => (x, -y),
        Toward::Right => (y, x),
        Toward::Left => (y, -x),
    }
}

fn from_frame(t: Toward, (a, b): (f32, f32)) -> (f32, f32) {
    match t {
        Toward::Down => (a, b),
        Toward::Up => (a, -b),
        Toward::Right => (b, a),
        Toward::Left => (-b, a),
    }
}

/// A box in the travelling frame (left, top, right, bottom with top < bottom).
fn box_to_frame(t: Toward, b: Box4) -> Box4 {
    let (a0, b0) = to_frame(t, (b[0], b[1]));
    let (a1, b1) = to_frame(t, (b[2], b[3]));
    [a0.min(a1), b0.min(b1), a0.max(a1), b0.max(b1)]
}

/// A picture's (u, v) for a point `across` (0 left to 1 right) and `along`
/// (0 first in to 1 last in) the travelling frame.
fn uv_of(t: Toward, across: f32, along: f32) -> (f32, f32) {
    match t {
        Toward::Down => (across, along),
        Toward::Up => (across, 1.0 - along),
        Toward::Right => (along, across),
        Toward::Left => (1.0 - along, across),
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Where the Genie is at `t` of its time (0 to 1): how far the walls have
/// bent in, how far the picture's bottom has stretched down to the neck,
/// and how far its top has slid down into the icon. Going `out`, into the
/// icon: the walls bend from the first frame, eased out; the bottom
/// reaches the neck by 35% of the time; then the top slides down and is
/// in the icon from 90%, where the picture fades into it. Coming back,
/// the same in reverse: the top pours up out of the icon first, then the
/// bottom, and the walls straighten as it lands, eased in to rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub bend: f32,
    pub bottom: f32,
    pub top: f32,
}

pub fn shape(t: f32, out: bool) -> Shape {
    let t = t.clamp(0.0, 1.0);
    if out {
        Shape { bend: ease_out(t / 0.35), bottom: smooth(t / 0.35), top: smooth((t - 0.35) / 0.55) }
    } else {
        let s = 1.0 - t;
        Shape { bend: smooth(s / 0.35), bottom: smooth(s / 0.35), top: smooth((s - 0.35) / 0.55) }
    }
}

fn ease_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x) * (1.0 - x)
}

/// How far a picture that only scales (Scale, or the Genie before its
/// picture comes) is from the window toward the icon at `t` of its time:
/// going out it moves at once and slows into the icon, in it from 90%
/// (as it fades); coming back it leaves the icon at once and slows into
/// the window.
pub fn scaled(t: f32, out: bool) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if out { 1.0 - (1.0 - (t / 0.9).min(1.0)).powi(3) } else { (1.0 - t).powi(3) }
}

/// The rows at `t` of the time from the window `from` to the icon `to`,
/// `out` toward the icon (else back out of it).
///
/// The funnel's walls are S-curves from the window's edges at its top down
/// to the icon's edges at the neck (the icon's top), and the icon's below
/// it. The picture's top row is at `top` of the way from the window's top
/// to the neck, its bottom row (until the top moves) at `bottom` of the way
/// from the window's bottom to the neck. What of the picture has passed the
/// neck fills the icon from its top: all of it once the top is in.
pub fn rows(from: Box4, to: Box4, t: f32, out: bool) -> [Row; ROWS] {
    let way = toward(from, to);
    let (f, i) = (box_to_frame(way, from), box_to_frame(way, to));
    let Shape { bend, bottom, top } = shape(t, out);
    let neck = i[1];
    let reach = (neck - f[1]).max(1.0);
    let wall = |y: f32, side: usize| {
        let s = smooth((y - f[1]) / reach);
        let (wide, narrow) = if side == 0 { (f[0], i[0]) } else { (f[2], i[2]) };
        wide + (narrow - wide) * s * bend
    };
    let first = f[1] + (neck - f[1]) * top;
    let last = f[3] + (neck - f[3]) * bottom;
    // The share of the picture still above the neck.
    let above = 1.0 - top;
    let deep = i[3] - i[1];
    std::array::from_fn(|r| {
        let along = r as f32 / (ROWS - 1) as f32;
        let y = if along <= above && above > 0.0 { first + (last - first) * (along / above) } else { neck + deep * (along - above) };
        let (l, rr) = (wall(y, 0), wall(y, 1));
        Row { left: from_frame(way, (l, y)), right: from_frame(way, (rr, y)), left_uv: uv_of(way, 0.0, along), right_uv: uv_of(way, 1.0, along) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Box4 = [300.0, 120.0, 1300.0, 820.0];
    const ICON: Box4 = [900.0, 1380.0, 956.0, 1436.0];

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    /// The four corners of what the rows cover, in the overlay.
    fn corners(rows: &[Row; ROWS]) -> [(f32, f32); 4] {
        [rows[0].left, rows[0].right, rows[ROWS - 1].left, rows[ROWS - 1].right]
    }

    #[test]
    fn it_starts_exactly_on_the_window_and_ends_exactly_on_the_icon() {
        for icon in [ICON, [900.0, -200.0, 956.0, -144.0], [2600.0, 400.0, 2656.0, 456.0], [-300.0, 400.0, -244.0, 456.0]] {
            let way = toward(WINDOW, icon);
            let start = rows(WINDOW, icon, 0.0, true);
            let mut on: Vec<(f32, f32)> = corners(&start).to_vec();
            on.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut want = vec![(WINDOW[0], WINDOW[1]), (WINDOW[2], WINDOW[1]), (WINDOW[0], WINDOW[3]), (WINDOW[2], WINDOW[3])];
            want.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert!(on.iter().zip(&want).all(|(a, b)| close(*a, *b)), "{way:?}: starts {on:?}");
            let end = rows(WINDOW, icon, 1.0, true);
            let mut on: Vec<(f32, f32)> = corners(&end).to_vec();
            on.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut want = vec![(icon[0], icon[1]), (icon[2], icon[1]), (icon[0], icon[3]), (icon[2], icon[3])];
            want.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert!(on.iter().zip(&want).all(|(a, b)| close(*a, *b)), "{way:?}: ends {on:?} for {want:?}");
            // The picture's corners stay its corners, whichever way it goes.
            assert_eq!(start[0].left_uv, end[0].left_uv);
            let uvs: Vec<(f32, f32)> = [start[0].left_uv, start[0].right_uv, start[ROWS - 1].left_uv, start[ROWS - 1].right_uv].to_vec();
            for corner in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                assert!(uvs.contains(&corner), "{way:?}: {uvs:?}");
            }
        }
    }

    #[test]
    fn rows_never_cross_and_stay_inside_the_funnel() {
        for icon in [ICON, [900.0, -200.0, 956.0, -144.0], [2600.0, 400.0, 2656.0, 456.0]] {
            let way = toward(WINDOW, icon);
            let (f, t) = (box_to_frame(way, WINDOW), box_to_frame(way, icon));
            for k in 0..=100 {
                let p = k as f32 / 100.0;
                let rows = rows(WINDOW, icon, p, true);
                let framed: Vec<((f32, f32), (f32, f32))> = rows.iter().map(|r| (to_frame(way, r.left), to_frame(way, r.right))).collect();
                for pair in framed.windows(2) {
                    assert!(pair[1].0.1 >= pair[0].0.1 - 0.001, "{way:?} p {p}: rows cross");
                }
                for (l, r) in &framed {
                    let (lo, hi) = (f[0].min(t[0]).min(f[2]).min(t[2]), f[0].max(t[0]).max(f[2]).max(t[2]));
                    assert!(l.0 <= r.0 + 0.001, "{way:?} p {p}: a row turned over");
                    assert!(l.0 >= lo - 0.001 && r.0 <= hi + 0.001, "{way:?} p {p}: outside the funnel");
                    // Each row stays straight across the way it travels.
                    assert!((l.1 - r.1).abs() < 0.001, "{way:?} p {p}: a row tilted");
                }
            }
        }
    }

    #[test]
    fn the_walls_bend_from_the_first_frame_and_the_bottom_goes_in_before_the_top() {
        // A first frame at 240 Hz of a 360 ms minimize: the walls have moved.
        let first = shape(4.2 / 360.0, true);
        assert!(first.bend > 0.04, "{first:?}");
        // The bottom is at the neck by 35% of the time, before the top moves.
        assert_eq!(shape(0.35, true).bottom, 1.0);
        assert_eq!(shape(0.35, true).top, 0.0);
        // In the icon for the last tenth, as it fades.
        assert_eq!(shape(0.9, true), Shape { bend: 1.0, bottom: 1.0, top: 1.0 });
        assert_eq!(shape(0.0, true), Shape { bend: 0.0, bottom: 0.0, top: 0.0 });
        // Coming back: the same shapes the other way round, the top out first.
        assert_eq!(shape(0.0, false), Shape { bend: 1.0, bottom: 1.0, top: 1.0 });
        assert!(shape(0.2, false).top < 1.0 && shape(0.2, false).bottom == 1.0);
        assert_eq!(shape(1.0, false), Shape { bend: 0.0, bottom: 0.0, top: 0.0 });
        assert_eq!(scaled(0.0, true), 0.0);
        assert_eq!(scaled(0.9, true), 1.0);
        assert!(scaled(0.02, true) > 0.05, "a scale moves at once");
        assert_eq!(scaled(0.0, false), 1.0);
        assert_eq!(scaled(1.0, false), 0.0);
    }

    #[test]
    fn the_walls_are_s_curves_from_the_window_to_the_icon_with_no_shear() {
        // An icon far off to the left: the walls bend sideways toward it,
        // the top row stays as wide as the window and where it was.
        let icon = [40.0, 1554.0, 75.0, 1589.0];
        let window = [1048.0, 700.0, 1530.0, 1059.0];
        let r = rows(window, icon, 0.35, true);
        assert!(close(r[0].left, (1048.0, 700.0)) && close(r[0].right, (1530.0, 700.0)), "{:?}", r[0]);
        // The bottom row is at the neck, at the icon's width.
        assert!(close(r[ROWS - 1].left, (40.0, 1554.0)) && close(r[ROWS - 1].right, (75.0, 1554.0)), "{:?}", r[ROWS - 1]);
        // Each wall moves one way only, and is level with the window at its top.
        for side in [0, 1] {
            let x: Vec<f32> = r.iter().map(|row| if side == 0 { row.left.0 } else { row.right.0 }).collect();
            assert!(x.windows(2).all(|p| p[1] <= p[0] + 0.001), "side {side}: {x:?}");
            assert!((x[1] - x[0]).abs() < (x[ROWS / 2] - x[ROWS / 2 - 1]).abs(), "side {side}: eased from the top");
        }
    }

    #[test]
    fn a_wide_window_over_an_icon_off_to_the_side_still_goes_down() {
        assert_eq!(toward([0.0, 0.0, 2000.0, 1000.0], [1900.0, 1300.0, 1950.0, 1350.0]), Toward::Down);
        assert_eq!(toward(WINDOW, [-500.0, 400.0, -450.0, 450.0]), Toward::Left);
        // An icon at the far end of a dock below: still down, bent sideways.
        assert_eq!(toward([1048.0, 700.0, 1530.0, 1059.0], [40.0, 1554.0, 75.0, 1589.0]), Toward::Down);
        // A maximized window over the dock: down into it.
        assert_eq!(toward([0.0, 0.0, 2560.0, 1600.0], [1263.0, 1554.0, 1298.0, 1589.0]), Toward::Down);
    }
}
