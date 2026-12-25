//! The picker's twelve styles as presets of the engine's views: each a view
//! (slices, depth, grid, hexagons, hand, collection) and its parameters.
//!
//! Sizes are given on the design canvas (1600 × 1000) and scaled by the
//! screen's height in DIPs, so a style looks the same on every screen.

use super::hand::HandParams;
use super::layout::{CardCorners, CollectionParams, DepthParams, ExtraParams, GridParams, HexParams, Mode, SliceParams, StageParams};

/// How the picker lays out its cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Strip,
    Slant,
    Fan,
    Cards,
    Deck,
    Coverflow,
    Flow,
    Hexagons,
    Orbit,
    Fisheye,
    Tunnel,
    RadialFan,
}

impl Style {
    pub const ALL: [Style; 12] = [Style::Strip, Style::Slant, Style::Fan, Style::Cards, Style::Deck, Style::Coverflow, Style::Flow, Style::Hexagons, Style::Orbit, Style::Fisheye, Style::Tunnel, Style::RadialFan];

    /// The style a theme or the settings name (older names are read as
    /// the style each became, in `nightsky_theme::WallPicker::parse`).
    pub fn from_picker(p: nightsky_theme::WallPicker) -> Self {
        use nightsky_theme::WallPicker as P;
        match p {
            P::Strip => Style::Strip,
            P::Slant => Style::Slant,
            P::Fan => Style::Fan,
            P::Cards => Style::Cards,
            P::Deck => Style::Deck,
            P::Coverflow => Style::Coverflow,
            P::Flow => Style::Flow,
            P::Hexagons => Style::Hexagons,
            P::Orbit => Style::Orbit,
            P::Fisheye => Style::Fisheye,
            P::Tunnel => Style::Tunnel,
            P::RadialFan => Style::RadialFan,
        }
    }

    /// Its name, as Settings says it.
    #[cfg(test)]
    pub fn label(self) -> &'static str {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        nightsky_theme::WallPicker::ALL[at].label()
    }

    /// The next style round (S).
    pub fn next(self, by: i32) -> Self {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0) as i32;
        Self::ALL[(at + by).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// A style as the engine takes it.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub mode: Mode,
    pub sp: SliceParams,
    pub gp: GridParams,
    pub hp: HexParams,
    pub xp: ExtraParams,
}

fn slices(k: f32, skew: f32, spacing: f32) -> SliceParams {
    SliceParams {
        parallax: false,
        shadows: true,
        offset_x: 0.0,
        offset_y: 0.0,
        slice_w: 150.0 * k,
        expanded_w: 600.0 * k,
        slice_h: 360.0 * k,
        spacing: spacing * k,
        skew: skew * k,
        edge_tilt: 0.0,
        visible_count: 9,
        corners: CardCorners::round(10.0 * k),
        wobble: false,
        wobble_strength: 0.0,
    }
}

fn hand(k: f32, h: HandParams) -> HandParams {
    // The deal's ghosts stay; skwd-wall's reveal, backdrop and bob are left out.
    HandParams { backdrop: false, bob: false, reveal_fill: false, card_w: h.card_w * k, card_h: h.card_h * k, spread: h.spread * k, arch: h.arch * k, perspective: h.perspective * k, corners: CardCorners::round(10.0 * k), ..h }
}

/// A grid of `cols` × `rows` cards as wide as `share` of the screen.
fn grid(base: GridParams, vw: f32, k: f32, cols: usize, rows: usize, share: f32) -> GridParams {
    let gap = 14.0 * k;
    let w = ((vw * share - gap * (cols - 1) as f32) / cols as f32).max(40.0);
    GridParams { cols, rows, thumb_w: w, thumb_h: w * 0.625, gap_x: gap, gap_y: gap, ..base }
}

/// How much of the screen a grid may fill, across and down.
const GRID_W: f32 = 0.9;
const GRID_H: f32 = 0.8;

/// `style` for a screen `vw` × `vh` DIPs, holding `count` cards. A grid
/// takes the columns that make its cards largest with all of them on the
/// screen, so a few fill it as many do; past what fits at its usual size
/// it has as many rows as the screen holds, and scrolls. Larger cards grow
/// less when they have the focus.
pub fn preset_for(style: Style, vw: f32, vh: f32, count: usize) -> Preset {
    let mut p = preset(style, vw, vh);
    if p.mode != Mode::Grid || count == 0 {
        return p;
    }
    let (usual, most) = (p.gp.thumb_w, vw * 0.3);
    let (gx, gy) = (p.gp.gap_x, p.gp.gap_y);
    let fits = |cols: usize| {
        let rows = count.div_ceil(cols);
        let w = (vw * GRID_W - gx * (cols - 1) as f32) / cols as f32;
        let h = (vh * GRID_H - gy * (rows - 1) as f32) / rows as f32;
        (w.min(h / 0.625).min(most), cols, rows)
    };
    // Near enough alike in size, the fuller rows win: three in a row, not
    // two and one.
    let worth = |f: (f32, usize, usize)| f.0 * (0.9 + 0.1 * count as f32 / (f.1 * f.2) as f32);
    let best = (1..=p.gp.cols.min(count)).map(fits).fold((0.0, 1, 1), |b, f| if worth(f) > worth(b) + 0.5 { f } else { b });
    if best.0 >= usual - 0.5 {
        (p.gp.thumb_w, p.gp.cols, p.gp.rows) = best;
        p.gp.thumb_h = p.gp.thumb_w * 0.625;
        let larger = ((best.0 - usual) / (vw * 0.25 - usual).max(1.0)).clamp(0.0, 1.0);
        p.gp.selected_scale += (1.25 - p.gp.selected_scale) * larger;
    } else {
        p.gp.rows = p.gp.rows_in(vh * GRID_H);
    }
    p
}

/// `style` for a screen `vw` × `vh` DIPs.
pub fn preset(style: Style, vw: f32, vh: f32) -> Preset {
    let k = (vh / 1000.0).max(0.4);
    let base_hand = HandParams::default();
    let base_grid = GridParams { corners: CardCorners::round(10.0 * k), ..GridParams::default() };
    let mut p = Preset {
        mode: Mode::Slices,
        sp: slices(k, 0.0, 12.0),
        gp: grid(base_grid, vw, k, 6, 3, 0.86),
        hp: HexParams { r: 140.0 * k, gap_x: 6.0 * k, gap_y: 6.0 * k, lens_radius: 620.0 * k, orbit_radius: 620.0 * k, ..HexParams::default() },
        xp: ExtraParams {
            depth: DepthParams { width: 280.0 * k, spacing: 280.0 * k, ..DepthParams::default() },
            collection: CollectionParams::default(),
            hand: hand(k, HandParams { count: 7, card_w: 220.0, card_h: 330.0, spread: 150.0, ..base_hand }),
        },
    };
    match style {
        // A calm row: the focus opened wide, the rest upright beside it.
        Style::Strip => {}
        // Sliced and leaning, overlapping.
        Style::Slant => p.sp = slices(k, -40.0, -36.0),
        // A hand of cards round a point below.
        Style::Fan => p.mode = Mode::Hand,
        // Tall slivers, the focus opened between them.
        Style::Cards => {
            p.sp = SliceParams { slice_w: 54.0 * k, expanded_w: 620.0 * k, slice_h: 560.0 * k, spacing: 8.0 * k, visible_count: 15, ..slices(k, 0.0, 8.0) };
        }
        // A stack: the next one dealt off the top.
        Style::Deck => p.mode = Mode::Collection,
        // Covers: the focus large and facing you, the rest turned in on
        // either side of it.
        Style::Coverflow => {
            p.mode = Mode::Depth;
            p.sp = SliceParams { slice_h: vw * 0.46 * 0.625, visible_count: 11, ..p.sp };
            p.xp.depth = DepthParams { selection_frame: true, width: vw * 0.46, first: vw * 0.4, spacing: vw * 0.042, turn: 58.0, navigation_ms: 420.0, ..p.xp.depth };
        }
        // A gentle wave: a row of landscape cards on a long, shallow arc.
        Style::Flow => {
            p.mode = Mode::Hand;
            p.xp.hand = hand(k, HandParams { count: 9, card_w: 300.0, card_h: 188.0, spread: 320.0, fan_angle: 4.0, fan_roll: 0.0, arch: 40.0, ..base_hand });
        }
        // A honeycomb.
        Style::Hexagons => {
            p.mode = Mode::Hex;
            p.hp = HexParams { r: 104.0 * k, ..p.hp };
        }
        // Round the ring.
        Style::Orbit => {
            p.mode = Mode::Hex;
            // The ring turned over, so the focus is at its front (the bottom),
            // largest, and the far side small at the top.
            let stage = StageParams { rotation: 180.0, perspective: 0.45, offset_y: 0.28, ..StageParams::default() };
            p.hp = HexParams { rows: 1, orbit: 1.0, twist: 0.0, r: 84.0 * k, orbit_radius: (vw * 0.17).min(vh * 0.27), stage, ..p.hp };
        }
        // The whole folder at once, the focus magnified.
        Style::Fisheye => {
            p.mode = Mode::Grid;
            p.gp = GridParams { selected_scale: 1.9, ..grid(base_grid, vw, k, 8, 4, GRID_W) };
        }
        // Fly into it: the far ones crowd together.
        Style::Tunnel => {
            p.mode = Mode::Depth;
            p.sp = SliceParams { slice_h: 420.0 * k, visible_count: 13, ..p.sp };
            p.xp.depth = DepthParams { width: 640.0 * k, spacing: 300.0 * k, falloff: 0.45, ..p.xp.depth };
        }
        // Wide cards fanned out from the right edge.
        Style::RadialFan => {
            p.mode = Mode::Hand;
            p.xp.hand = hand(k, HandParams { count: 7, card_w: 460.0, card_h: 260.0, spread: 90.0, fan_angle: 26.0, fan_roll: 0.0, arch: 0.0, offset_x: 0.28, ..base_hand });
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_is_named_alike_and_s_goes_round() {
        for (p, s) in nightsky_theme::WallPicker::ALL.iter().zip(Style::ALL) {
            assert_eq!(Style::from_picker(*p), s);
        }
        assert_eq!(Style::from_picker(nightsky_theme::WallPicker::parse("hangar").unwrap()), Style::Coverflow);
        assert_eq!(Style::RadialFan.next(1), Style::Strip);
        assert_eq!(Style::Strip.next(-1), Style::RadialFan);
        // A grid takes the columns that show its cards largest, all on the
        // screen, never smaller than its usual size; then it scrolls.
        let usual = preset(Style::Fisheye, 1600.0, 1000.0).gp;
        for (count, cols, rows) in [(1, 1, 1), (3, 3, 1), (9, 3, 3), (200, usual.cols, 6)] {
            let g = preset_for(Style::Fisheye, 1600.0, 1000.0, count).gp;
            assert_eq!((g.cols, g.rows), (cols, rows), "{count}");
        }
        let nine = preset_for(Style::Fisheye, 1600.0, 1000.0, 9).gp;
        assert!(nine.total_w() > 1600.0 * 0.7 && nine.total_h() > 1000.0 * 0.7, "nine fill the screen: {} x {}", nine.total_w(), nine.total_h());
        for count in 1..=200 {
            let g = preset_for(Style::Fisheye, 1600.0, 1000.0, count).gp;
            assert!(g.thumb_w >= usual.thumb_w - 0.5 && g.total_w() <= 1441.0 && g.total_h() <= 801.0, "{count}: {g:?}");
        }
        assert_eq!(preset_for(Style::Slant, 1600.0, 1000.0, 1).sp.slice_w, preset(Style::Slant, 1600.0, 1000.0).sp.slice_w, "only grids");
        let mut s = Style::Strip;
        for _ in 0..12 {
            s = s.next(1);
        }
        assert_eq!(s, Style::Strip);
    }

    #[test]
    fn a_preset_scales_with_the_screen() {
        let small = preset(Style::Slant, 1280.0, 800.0);
        let big = preset(Style::Slant, 2560.0, 1600.0);
        assert!((big.sp.expanded_w / small.sp.expanded_w - 2.0).abs() < 1e-3);
    }
}
