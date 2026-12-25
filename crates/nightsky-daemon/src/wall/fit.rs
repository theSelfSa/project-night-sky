//! Where a picture lands on a screen, as Windows places it: pure maths in
//! physical pixels, so mixed sizes, portrait screens and screens left of or
//! above the main one (negative coordinates) all come out the same way.

/// How a picture fills a screen (Windows' own six).
// Fit::Fit is Windows' own name for it.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Covers the screen, cut at the long sides, centred.
    #[default]
    Fill,
    /// Shows all of it, centred, with the fill colour around.
    Fit,
    /// Pulled to the screen's shape.
    Stretch,
    /// Repeated at its own size from the screen's top left.
    Tile,
    /// At its own size, centred.
    Centre,
    /// One picture across every screen, covering their bounding box.
    Span,
}

impl Fit {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "fill" => Self::Fill,
            "fit" => Self::Fit,
            "stretch" => Self::Stretch,
            "tile" => Self::Tile,
            "centre" | "center" => Self::Centre,
            "span" => Self::Span,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Fit => "fit",
            Self::Stretch => "stretch",
            Self::Tile => "tile",
            Self::Centre => "centre",
            Self::Span => "span",
        }
    }
}

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    /// The smallest rectangle holding every one of `all` (Span's canvas).
    pub fn bounds(all: &[Rect]) -> Rect {
        let Some(first) = all.first() else { return Rect::default() };
        let (mut l, mut t, mut r, mut b) = (first.x, first.y, first.right(), first.bottom());
        for m in &all[1..] {
            l = l.min(m.x);
            t = t.min(m.y);
            r = r.max(m.right());
            b = b.max(m.bottom());
        }
        Rect::new(l, t, r - l, b - t)
    }
}

/// Where the picture is drawn on one screen: its rectangle in the screen's
/// own pixels (from the screen's top left; it may reach past the edges),
/// and whether it repeats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub dst: Rect,
    pub tile: bool,
}

impl Place {
    /// The size worth decoding the picture at: what it covers on this
    /// screen, never more than the picture itself (scaling up is left to
    /// the graphics card), and at least a pixel.
    pub fn decode_size(&self, picture: (u32, u32)) -> (u32, u32) {
        let w = self.dst.w.round().clamp(1.0, picture.0.max(1) as f64);
        let h = self.dst.h.round().clamp(1.0, picture.1.max(1) as f64);
        (w as u32, h as u32)
    }

    /// Whether the picture covers the whole screen (no fill colour shows).
    #[cfg(test)]
    pub fn covers(&self, screen: (f64, f64)) -> bool {
        self.tile || (self.dst.x <= 0.0 && self.dst.y <= 0.0 && self.dst.right() >= screen.0 - 1e-6 && self.dst.bottom() >= screen.1 - 1e-6)
    }

    /// For the shader: x, y, width and height as fractions of the screen.
    pub fn uniform(&self, screen: (f64, f64)) -> [f32; 4] {
        let (sw, sh) = (screen.0.max(1.0), screen.1.max(1.0));
        [(self.dst.x / sw) as f32, (self.dst.y / sh) as f32, (self.dst.w / sw) as f32, (self.dst.h / sh) as f32]
    }
}

/// Where a `picture` (width, height) lands on `screen`, with `fit`. `all`
/// is every screen, for Span (the screen itself is enough otherwise).
pub fn place(fit: Fit, picture: (u32, u32), screen: Rect, all: &[Rect]) -> Place {
    let (pw, ph) = (picture.0.max(1) as f64, picture.1.max(1) as f64);
    let centred = |w: f64, h: f64| Rect::new((screen.w - w) / 2.0, (screen.h - h) / 2.0, w, h);
    match fit {
        Fit::Fill => {
            let s = (screen.w / pw).max(screen.h / ph);
            Place { dst: centred(pw * s, ph * s), tile: false }
        }
        Fit::Fit => {
            let s = (screen.w / pw).min(screen.h / ph);
            Place { dst: centred(pw * s, ph * s), tile: false }
        }
        Fit::Stretch => Place { dst: Rect::new(0.0, 0.0, screen.w, screen.h), tile: false },
        Fit::Centre => Place { dst: centred(pw, ph), tile: false },
        Fit::Tile => Place { dst: Rect::new(0.0, 0.0, pw, ph), tile: true },
        Fit::Span => {
            let canvas = if all.is_empty() { screen } else { Rect::bounds(all) };
            let s = (canvas.w / pw).max(canvas.h / ph);
            let (w, h) = (pw * s, ph * s);
            // Centred on the canvas, then seen from this screen's corner.
            let x = canvas.x + (canvas.w - w) / 2.0 - screen.x;
            let y = canvas.y + (canvas.h - h) / 2.0 - screen.y;
            Place { dst: Rect::new(x, y, w, h), tile: false }
        }
    }
}

/// A screen as the wallpaper sees it: where it is, and its scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub rect: Rect,
    /// Its DPI (96 is 100%).
    pub dpi: u32,
}

/// Why Windows can't show a picture exactly as Project Night Sky drew it, so Project Night Sky
/// hands it a lossless picture of its own last frame instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bake {
    /// Screens don't all share one fit (Windows has one for all).
    OwnFit,
    /// The file is turned by its EXIF orientation.
    Turned,
    /// The file carries a colour profile.
    Profile,
    /// A format Windows' wallpaper may not read the same (HEIC, AVIF, JXL).
    Format,
    /// Span across screens of different scales.
    MixedSpan,
}

/// What the "exact handoff" setting allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Exact {
    #[default]
    Auto,
    Always,
    Never,
}

impl Exact {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "always" => Self::Always,
            "never" => Self::Never,
            _ => Self::Auto,
        }
    }
}

/// What Project Night Sky knows of a picture file, for the bake rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// EXIF orientation other than 1.
    pub turned: bool,
    pub profile: bool,
    /// HEIC, AVIF, JXL and the like.
    pub odd_format: bool,
}

/// Whether to bake, and why: `fits` is each target screen's fit (they may
/// differ only when screens each have their own), `screens` all screens.
pub fn bake(exact: Exact, facts: Facts, fits: &[Fit], screens: &[Screen]) -> Option<Bake> {
    let why = if fits.windows(2).any(|w| w[0] != w[1]) {
        Some(Bake::OwnFit)
    } else if facts.turned {
        Some(Bake::Turned)
    } else if facts.profile {
        Some(Bake::Profile)
    } else if facts.odd_format {
        Some(Bake::Format)
    } else if fits.first() == Some(&Fit::Span) && screens.windows(2).any(|w| w[0].dpi != w[1].dpi) {
        Some(Bake::MixedSpan)
    } else {
        None
    };
    match exact {
        Exact::Never => None,
        Exact::Auto => why,
        // Always: every change is a bake, named by its first reason if any.
        Exact::Always => Some(why.unwrap_or(Bake::OwnFit)),
    }
}

/// Whether a file name's extension is one Windows' wallpaper may draw
/// differently from WIC (so Auto bakes it).
pub fn odd_format(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "heic" | "heif" | "avif" | "jxl" | "jxr" | "wdp" | "hdp")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Rect = Rect::new(0.0, 0.0, 2560.0, 1600.0);

    #[test]
    fn fill_covers_and_centres() {
        // A 16:9 picture on a 16:10 screen is cut at the sides.
        let p = place(Fit::Fill, (1920, 1080), MAIN, &[MAIN]);
        assert!((p.dst.h - 1600.0).abs() < 1e-9);
        assert!((p.dst.w - 1600.0 * 16.0 / 9.0).abs() < 1e-9);
        assert!((p.dst.x - (2560.0 - p.dst.w) / 2.0).abs() < 1e-9);
        assert!(p.dst.x < 0.0 && p.dst.y == 0.0);
        assert!(p.covers((2560.0, 1600.0)));
    }

    #[test]
    fn fit_shows_all_with_bars() {
        let p = place(Fit::Fit, (1920, 1080), MAIN, &[MAIN]);
        assert!((p.dst.w - 2560.0).abs() < 1e-9);
        assert!((p.dst.h - 1440.0).abs() < 1e-9);
        assert!((p.dst.y - 80.0).abs() < 1e-9);
        assert!(!p.covers((2560.0, 1600.0)));
    }

    #[test]
    fn portrait_screen_uses_its_own_shape() {
        let portrait = Rect::new(2560.0, -400.0, 1200.0, 1920.0);
        let p = place(Fit::Fill, (3840, 2160), portrait, &[MAIN, portrait]);
        assert!((p.dst.h - 1920.0).abs() < 1e-9);
        assert!(p.dst.w > 1200.0);
        let f = place(Fit::Fit, (3840, 2160), portrait, &[MAIN, portrait]);
        assert!((f.dst.w - 1200.0).abs() < 1e-9);
    }

    #[test]
    fn centre_and_tile_keep_the_picture_size() {
        let c = place(Fit::Centre, (800, 600), MAIN, &[MAIN]);
        assert_eq!(c.dst, Rect::new(880.0, 500.0, 800.0, 600.0));
        let t = place(Fit::Tile, (800, 600), MAIN, &[MAIN]);
        assert_eq!(t.dst, Rect::new(0.0, 0.0, 800.0, 600.0));
        assert!(t.tile && t.covers((2560.0, 1600.0)));
    }

    #[test]
    fn stretch_is_the_screen() {
        let p = place(Fit::Stretch, (10, 4000), MAIN, &[MAIN]);
        assert_eq!(p.dst, Rect::new(0.0, 0.0, 2560.0, 1600.0));
    }

    #[test]
    fn span_is_one_picture_across_screens() {
        // A screen left of the main one, with negative coordinates.
        let left = Rect::new(-1920.0, 200.0, 1920.0, 1080.0);
        let all = [left, MAIN];
        let a = place(Fit::Span, (4480, 1600), left, &all);
        let b = place(Fit::Span, (4480, 1600), MAIN, &all);
        // The same picture rectangle, seen from each screen's corner.
        assert!((a.dst.x + left.x - (b.dst.x + MAIN.x)).abs() < 1e-9);
        assert!((a.dst.y + left.y - (b.dst.y + MAIN.y)).abs() < 1e-9);
        assert!((a.dst.w - b.dst.w).abs() < 1e-9);
        // The canvas is 4480 x 1600, which the picture matches exactly.
        assert!((b.dst.w - 4480.0).abs() < 1e-9 && (b.dst.x + 1920.0).abs() < 1e-9);
    }

    #[test]
    fn decode_size_never_scales_up() {
        let p = place(Fit::Fill, (1280, 800), MAIN, &[MAIN]);
        assert_eq!(p.decode_size((1280, 800)), (1280, 800));
        let q = place(Fit::Fill, (7680, 4800), MAIN, &[MAIN]);
        assert_eq!(q.decode_size((7680, 4800)), (2560, 1600));
    }

    #[test]
    fn uniform_is_in_screen_fractions() {
        let p = place(Fit::Fit, (1920, 1080), MAIN, &[MAIN]);
        let u = p.uniform((2560.0, 1600.0));
        assert!((u[0] - 0.0).abs() < 1e-6 && (u[1] - 0.05).abs() < 1e-6 && (u[2] - 1.0).abs() < 1e-6 && (u[3] - 0.9).abs() < 1e-6);
    }

    #[test]
    fn bake_rules() {
        let one = [Screen { rect: MAIN, dpi: 120 }];
        let plain = Facts::default();
        assert_eq!(bake(Exact::Auto, plain, &[Fit::Fill], &one), None);
        assert_eq!(bake(Exact::Auto, Facts { turned: true, ..plain }, &[Fit::Fill], &one), Some(Bake::Turned));
        assert_eq!(bake(Exact::Auto, Facts { profile: true, ..plain }, &[Fit::Fill], &one), Some(Bake::Profile));
        assert_eq!(bake(Exact::Auto, Facts { odd_format: true, ..plain }, &[Fit::Fill], &one), Some(Bake::Format));
        assert_eq!(bake(Exact::Auto, plain, &[Fit::Fill, Fit::Fit], &one), Some(Bake::OwnFit));
        let mixed = [Screen { rect: MAIN, dpi: 120 }, Screen { rect: Rect::new(2560.0, 0.0, 1920.0, 1080.0), dpi: 96 }];
        assert_eq!(bake(Exact::Auto, plain, &[Fit::Span, Fit::Span], &mixed), Some(Bake::MixedSpan));
        assert_eq!(bake(Exact::Auto, plain, &[Fit::Fill, Fit::Fill], &mixed), None);
        assert_eq!(bake(Exact::Never, Facts { turned: true, ..plain }, &[Fit::Fill], &one), None);
        assert!(bake(Exact::Always, plain, &[Fit::Fill], &one).is_some());
    }

    #[test]
    fn names_round_trip() {
        for f in [Fit::Fill, Fit::Fit, Fit::Stretch, Fit::Tile, Fit::Centre, Fit::Span] {
            assert_eq!(Fit::from_name(f.name()), Some(f));
        }
        assert_eq!(Fit::from_name("Center"), Some(Fit::Centre));
        assert!(odd_format("C:\\a\\b.HEIC") && !odd_format("x.jpg"));
    }
}
