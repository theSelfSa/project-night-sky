//! The size rule: where the Start sheet stands and how big it is, on any screen.
//!
//! Everything is in DIPs, so the sheet is the same physical size at every scale
//! (a sheet sized in pixels would shrink as the scale falls). The numbers are
//! the mockups' `sheetBox`, line for line.

use nightsky_theme::Form;

/// A rectangle in DIPs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) fn right(&self) -> f32 {
        self.x + self.w
    }

    pub(crate) fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Whether `other` lies wholly inside this one.
    #[cfg(test)]
    pub(crate) fn holds(&self, other: &Rect) -> bool {
        other.x >= self.x - 0.01 && other.y >= self.y - 0.01 && other.right() <= self.right() + 0.01 && other.bottom() <= self.bottom() + 0.01
    }
}

/// How far the sheet's foot tucks behind the dock's top edge.
pub(crate) const TUCK: f32 = 6.0;
/// The island's band and the dock's band, left out of the height the sheet shares.
const BANDS: f32 = 116.0;
/// Never closer than this to a screen's edge.
const EDGE: f32 = 24.0;
/// The smallest sheet that holds the three panels; under it only the centre shows.
pub(crate) const NARROW: f32 = 1000.0;
/// The widest sheet: past this the side panels need a turn of the head.
const WIDEST: f32 = 1240.0;
const LOWEST: f32 = 460.0;
const TALLEST: f32 = 720.0;
/// The sheet overhangs the dock by at least this much on each side.
const OVERHANG: f32 = 64.0;
/// The crown's height, on the sheet's top edge.
pub(crate) const CROWN_H: f32 = 34.0;

/// The rim round the inside, per form: (left, top, right, bottom), the foot
/// added to the bottom.
pub(crate) fn rim(form: Form) -> (f32, f32, f32, f32) {
    match form {
        Form::Elbow => (44.0, 22.0, 10.0, 12.0),
        Form::Shutter => (22.0, 10.0, 10.0, 12.0),
        Form::Clamp | Form::Vee => (10.0, 10.0, 10.0, 12.0),
    }
}

/// The sheet on one screen, in DIPs on the desktop (the screen's own pixels
/// divided by its scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SheetBox {
    /// The sheet itself; its bottom is the foot line.
    pub sheet: Rect,
    /// What a style may draw in, in the sheet's own coordinates: inside the
    /// rim, and clear of the foot behind the dock.
    pub inside: Rect,
    /// The dock in the sheet's own coordinates (its top edge at `dock.y`), or
    /// none when the screen has no Project Night Sky dock.
    pub dock: Option<Rect>,
    /// Less than the three panels' width: only the centre shows.
    pub narrow: bool,
    pub form: Form,
    /// Pixels per DIP on this screen.
    pub scale: f32,
    /// How its style fitted it to what it holds; none at first.
    pub fit: Fit,
}

/// What a style fitted the sheet to ("no empty areas"): the station row's
/// height and each wing's where they hold less than they're given, and how much
/// shorter than its screen's sheet it stands for them (its top come down, its
/// foot where it was).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fit {
    pub stations: Option<f32>,
    /// The main screen's height, and whether it lays out as the tall one
    /// it was before it was fitted.
    pub main: Option<(f32, bool)>,
    pub wings: [Option<f32>; 2],
    pub trimmed: f32,
}

impl SheetBox {
    /// This sheet fitted as `fit` says: as much shorter than its screen's
    /// sheet as `fit.trimmed`, standing where it stood.
    pub(crate) fn fitted(mut self, fit: Fit) -> Self {
        let dy = fit.trimmed - self.fit.trimmed;
        self.sheet.y += dy;
        self.sheet.h -= dy;
        self.inside.h -= dy;
        if let Some(d) = &mut self.dock {
            d.y -= dy;
        }
        self.fit = fit;
        self
    }

    /// The sheet in the screen's pixels: (x, y, w, h). The size is the DIPs'
    /// times the scale, and the foot keeps its line.
    pub(crate) fn pixels(&self) -> (i32, i32, u32, u32) {
        let s = self.scale;
        let (w, h) = ((self.sheet.w * s).round().max(1.0) as i32, (self.sheet.h * s).round().max(1.0) as i32);
        let (x, foot) = ((self.sheet.x * s).round() as i32, (self.sheet.bottom() * s).round() as i32);
        (x, foot - h, w as u32, h as u32)
    }
}

/// The sheet's box on `screen` (in DIPs), standing on `dock` (in DIPs, on the
/// same desktop) when the screen has one, else on the screen's bottom edge.
pub(crate) fn sheet_box(screen: Rect, scale: f32, dock: Option<Rect>, form: Form) -> SheetBox {
    sheet_box_at(screen, scale, dock, form, nightsky_engine::Aim::default())
}

/// The sheet's box as [`sheet_box`] makes it, along the screen where `aim`
/// says: over the dock (as before), at the screen's left or right edge or
/// its middle, then shifted. Its foot stays on the dock's line either way.
pub(crate) fn sheet_box_at(screen: Rect, scale: f32, dock: Option<Rect>, form: Form, aim: nightsky_engine::Aim) -> SheetBox {
    use nightsky_engine::Along;
    let h = (0.66 * (screen.h - BANDS)).round().clamp(LOWEST, TALLEST);
    let mut w = (0.70 * screen.w).round().clamp(NARROW, WIDEST);
    w = w.max(dock.map_or(0.0, |d| d.w + 2.0 * OVERHANG)).min(screen.w - 2.0 * EDGE);
    let centre = match aim.at {
        Along::Part => dock.map_or(screen.x + screen.w / 2.0, |d| d.x + d.w / 2.0),
        Along::Left => screen.x + EDGE + w / 2.0,
        Along::Centre => screen.x + screen.w / 2.0,
        Along::Right => screen.right() - EDGE - w / 2.0,
    } + aim.shift as f32;
    let x = (centre - w / 2.0).round().min(screen.right() - EDGE - w).max(screen.x + EDGE);
    let foot = dock.map_or(screen.bottom(), |d| d.y + TUCK);
    let sheet = Rect::new(x, foot - h, w, h);
    let (l, t, r, b) = rim(form);
    let inside = Rect::new(l, t, w - l - r, h - t - b - TUCK);
    // The styles draw the sheet's foot round the dock: moved off it, the
    // sheet keeps its dock under itself, as near the real one as it goes.
    let moved = aim != nightsky_engine::Aim::default();
    let dock = dock.map(|d| Rect::new(if moved { (d.x - sheet.x).clamp(0.0, (w - d.w).max(0.0)) } else { d.x - sheet.x }, d.y - sheet.y, d.w, d.h));
    SheetBox { sheet, inside, dock, narrow: screen.w - 2.0 * EDGE < NARROW, form, scale, fit: Fit::default() }
}

/// The dock the mockups draw (seven pins), for screens a test or a preview
/// makes up: centred at the foot of the screen, 50 tall, hanging 8 above the
/// bottom for the floating forms.
#[cfg(test)]
pub(crate) fn sample_dock(screen: Rect, form: Form) -> Rect {
    let (left, right) = match form {
        Form::Clamp => (12.0, 12.0),
        Form::Shutter => (12.0, 3.0),
        Form::Elbow => (16.0, 7.0),
        Form::Vee => (12.0, 12.0),
    };
    let w = 46.0 + 7.0 * 46.0 + 28.0 + 36.0 * 3.0 + 60.0 + 10.0 + left + right + 8.0;
    let gap = if matches!(form, Form::Clamp | Form::Vee) { 0.0 } else { 8.0 };
    Rect::new(screen.x + ((screen.w - w) / 2.0).round(), screen.bottom() - 50.0 - gap, w, 50.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(w: f32, h: f32) -> Rect {
        Rect::new(0.0, 0.0, w, h)
    }

    /// The screens it's checked on: the screen in DIPs, and the sheet the mockups
    /// draw on it.
    const TABLE: [(f32, f32, f32, f32, bool); 9] = [
        (1366.0, 768.0, 1000.0, 460.0, false),
        (1536.0, 864.0, 1075.0, 494.0, false),
        (1920.0, 1080.0, 1240.0, 636.0, false),
        (1707.0, 960.0, 1195.0, 557.0, false),
        (2048.0, 1152.0, 1240.0, 684.0, false),
        (2560.0, 1440.0, 1240.0, 720.0, false),
        (3440.0, 1440.0, 1240.0, 720.0, false),
        (1080.0, 1920.0, 1000.0, 720.0, false),
        (960.0, 1707.0, 912.0, 720.0, true),
    ];

    #[test]
    fn every_screen_in_the_table_gets_the_mockups_sheet() {
        for form in [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee] {
            for (sw, sh, w, h, narrow) in TABLE {
                let s = screen(sw, sh);
                let dock = sample_dock(s, form);
                let b = sheet_box(s, 1.0, Some(dock), form);
                assert_eq!((b.sheet.w, b.sheet.h, b.narrow), (w, h, narrow), "{sw}x{sh} {form:?}");
                // Standing on the dock: the foot 6 below its top edge, centred on it.
                assert_eq!(b.sheet.bottom(), dock.y + TUCK, "{sw}x{sh}");
                let centre = b.sheet.x + b.sheet.w / 2.0;
                assert!((centre - (dock.x + dock.w / 2.0)).abs() <= 0.5 || narrow, "{sw}x{sh}: centred on the dock");
                assert!(b.sheet.x >= 24.0 && b.sheet.right() <= sw - 24.0, "{sw}x{sh}: kept from the edges");
                // The dock in the sheet's own coordinates.
                let d = b.dock.unwrap();
                assert_eq!((d.x + b.sheet.x, d.y + b.sheet.y, d.w), (dock.x, dock.y, dock.w));
            }
        }
    }

    #[test]
    fn the_inside_follows_the_form_rims_and_clears_the_foot() {
        let s = screen(1366.0, 768.0);
        let cases = [(Form::Clamp, (10.0, 10.0, 10.0)), (Form::Vee, (10.0, 10.0, 10.0)), (Form::Shutter, (22.0, 10.0, 10.0)), (Form::Elbow, (44.0, 22.0, 10.0))];
        for (form, (l, t, r)) in cases {
            let b = sheet_box(s, 1.0, Some(sample_dock(s, form)), form);
            assert_eq!(b.inside, Rect::new(l, t, 1000.0 - l - r, 460.0 - t - 12.0 - TUCK), "{form:?}");
        }
    }

    #[test]
    fn a_wide_dock_widens_the_sheet_to_overhang_it() {
        let s = screen(1920.0, 1080.0);
        let dock = Rect::new(360.0, 1030.0, 1200.0, 50.0);
        let b = sheet_box(s, 1.0, Some(dock), Form::Clamp);
        assert_eq!(b.sheet.w, 1328.0);
        assert_eq!(b.sheet.x, 296.0);
        // Never wider than the screen allows, however wide the dock.
        let b = sheet_box(screen(1366.0, 768.0), 1.0, Some(Rect::new(0.0, 718.0, 1366.0, 50.0)), Form::Clamp);
        assert_eq!(b.sheet.w, 1366.0 - 48.0);
    }

    #[test]
    fn the_sheet_is_never_off_screen() {
        // Odd screens, off-centre docks, screens left of and above the primary.
        for (sx, sy) in [(0.0, 0.0), (-1920.0, 0.0), (2560.0, -400.0)] {
            for (sw, sh, ..) in TABLE {
                let s = Rect::new(sx, sy, sw, sh);
                for dx in [-2000.0, -400.0, 0.0, 300.0, 3000.0] {
                    let mut dock = sample_dock(s, Form::Clamp);
                    dock.x += dx;
                    let b = sheet_box(s, 1.0, Some(dock), Form::Clamp);
                    assert!(s.holds(&b.sheet), "{sw}x{sh} at ({sx}, {sy}), dock moved {dx}: {:?}", b.sheet);
                }
                let b = sheet_box(s, 1.0, None, Form::Shutter);
                assert!(s.holds(&b.sheet));
            }
        }
    }

    #[test]
    fn it_stands_over_the_dock_or_where_it_is_told_its_foot_on_the_dock() {
        use nightsky_engine::{Aim, Along};
        let s = Rect::new(-1920.0, 0.0, 1920.0, 1080.0);
        let dock = sample_dock(s, Form::Clamp);
        let at = |at, shift| sheet_box_at(s, 1.0, Some(dock), Form::Clamp, Aim { at, shift });
        let over = sheet_box(s, 1.0, Some(dock), Form::Clamp);
        assert_eq!(at(Along::Part, 0), over, "over the dock, as before");
        let left = at(Along::Left, 0);
        assert_eq!(left.sheet.x, s.x + EDGE);
        assert_eq!(left.sheet.bottom(), over.sheet.bottom(), "its foot where it was");
        assert_eq!(at(Along::Right, 0).sheet.right(), s.right() - EDGE);
        let centre = at(Along::Centre, -50);
        assert_eq!(centre.sheet.x + centre.sheet.w / 2.0, s.x + s.w / 2.0 - 50.0);
        assert_eq!(at(Along::Part, 30).sheet.x, over.sheet.x + 30.0);
        for b in [left, at(Along::Right, 0), at(Along::Right, 900), at(Along::Left, -900)] {
            assert!(s.holds(&b.sheet), "on the screen: {:?}", b.sheet);
            let d = b.dock.unwrap();
            assert!(d.x >= 0.0 && d.x + d.w <= b.sheet.w + 0.01, "its dock under it: {d:?} in {:?}", b.sheet);
        }
    }

    #[test]
    fn with_no_dock_it_stands_on_the_screens_bottom_edge_centred() {
        let s = Rect::new(1920.0, 0.0, 1920.0, 1080.0);
        let b = sheet_box(s, 1.0, None, Form::Clamp);
        assert_eq!(b.sheet, Rect::new(1920.0 + 340.0, 1080.0 - 636.0, 1240.0, 636.0));
        assert_eq!(b.dock, None);
    }

    #[test]
    fn the_box_in_pixels_follows_the_scale() {
        // 1920 x 1080 at 125% is 1536 x 864 DIPs: 1075 x 494, 1344 x 618 real pixels.
        let s = screen(1536.0, 864.0);
        let b = sheet_box(s, 1.25, Some(sample_dock(s, Form::Clamp)), Form::Clamp);
        let (_, _, w, h) = b.pixels();
        assert_eq!((w, h), (1344, 618));
    }
}
