//! The twelve designs of Project Night Sky's lock screen, drawn with Direct2D.
//!
//! The caller owns the window, the swap chain and the clock. It makes a
//! [`Scene`] for each screen, and calls [`Scene::draw`] between BeginDraw and
//! EndDraw whenever the last [`Next`] says to, or when something it hands over
//! has changed. Nothing here opens a file, reads the clock or keeps a thread.

mod design;
mod ease;
mod facts;
mod fonts;
mod kit;
mod path;
mod reveal;
mod wall;

use std::time::Duration;

use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::core::Result;
use windows_numerics::Matrix3x2;

pub use facts::{Battery, Clock, Facts, Song, Weather};
pub use reveal::Reveal;

use design::{Art, Now};
use ease::{EASE, Move, Turn, turn};
use kit::{Kit, Plate, View};
use wall::Wall;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Design {
    Depth,
    Hatch,
    Quiet,
    Dial,
    Paper,
    Neon,
    Reactor,
    Dive,
    Launch,
    Bridge,
    Flip,
    Horizon,
}

impl Design {
    pub const ALL: [Design; 12] = [Design::Depth, Design::Hatch, Design::Quiet, Design::Dial, Design::Paper, Design::Neon, Design::Reactor, Design::Dive, Design::Launch, Design::Bridge, Design::Flip, Design::Horizon];

    pub fn id(self) -> &'static str {
        match self {
            Design::Depth => "depth",
            Design::Hatch => "hatch",
            Design::Quiet => "quiet",
            Design::Dial => "dial",
            Design::Paper => "paper",
            Design::Neon => "neon",
            Design::Reactor => "reactor",
            Design::Dive => "dive",
            Design::Launch => "launch",
            Design::Bridge => "bridge",
            Design::Flip => "flip",
            Design::Horizon => "horizon",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Design::Depth => "Depth",
            Design::Hatch => "Hatch",
            Design::Quiet => "Quiet",
            Design::Dial => "Dial",
            Design::Paper => "Paper",
            Design::Neon => "Neon",
            Design::Reactor => "Reactor",
            Design::Dive => "Dive",
            Design::Launch => "Launch",
            Design::Bridge => "Bridge",
            Design::Flip => "Flip",
            Design::Horizon => "Horizon",
        }
    }

    pub fn of_id(id: &str) -> Option<Design> {
        Design::ALL.into_iter().find(|d| d.id() == id)
    }

    /// The design that goes with a theme. A theme without one of its own gets
    /// Depth when there is a cutout of the wallpaper's subject, else Quiet.
    pub fn for_theme(theme_id: &str, cutout: bool) -> Design {
        match theme_id {
            "mobile-suit" => Design::Hatch,
            "graphite" => Design::Dial,
            "washi" => Design::Paper,
            "neo-tokyo" => Design::Neon,
            "arc" => Design::Reactor,
            "section" => Design::Dive,
            "sortie" => Design::Launch,
            "bridge" => Design::Bridge,
            _ if cutout => Design::Depth,
            _ => Design::Quiet,
        }
    }

    /// Whether it shows the user's wallpaper, and so needs [`Layers`].
    pub fn shows_wallpaper(self) -> bool {
        matches!(self, Design::Depth | Design::Hatch | Design::Quiet)
    }
}

/// Decoded premultiplied BGRA, rows from the top with nothing between them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

impl Pixels {
    /// Whether the numbers agree and a graphics card can hold it. Anything
    /// else is treated as no picture at all.
    pub fn sound(&self) -> bool {
        (1..=16384).contains(&self.w) && (1..=16384).contains(&self.h) && self.bgra.len() as u64 == self.w as u64 * self.h as u64 * 4
    }
}

/// What a design stands on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ground {
    /// Its own scene. Depth, Hatch and Quiet show the wallpaper anyway.
    #[default]
    Own,
    /// The wallpaper in [`Layers::back`], under the design's clock parts only.
    Wallpaper,
    /// Nothing: the clock parts, each with its shade, on a see-through picture
    /// for the caller to lay over a wallpaper that moves. The caller clears
    /// its target first. `back`, a still of that wallpaper, only says how
    /// light it is; `front` isn't used, for it belongs to a still picture.
    Clear,
}

/// The user's wallpaper and the cutout of its subject, which must be the same
/// picture's: both are placed over the screen alike. Without `back` the
/// designs that show a wallpaper show Project Night Sky's own robot.
#[derive(Clone, Debug, Default)]
pub struct Layers {
    pub back: Option<Pixels>,
    pub front: Option<Pixels>,
    pub ground: Ground,
}

/// Where in its life the picture is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// Seconds since the screen was shown. Start it from 0 each time it comes
    /// back, and let it run on through the opening.
    pub time: f64,
    /// 0 is the same picture as [`still`], 1 is the design at rest. Take it
    /// from 0 to 1 over [`Scene::showing_seconds`] at an even pace.
    pub shown: f32,
    /// Seconds into the opening. Past its end the picture stays finished.
    pub opening: Option<f32>,
    /// The pointer from the middle of the screen, -1 to 1 each way. Smooth it
    /// with [`glide`].
    pub nudge: (f32, f32),
    /// How much of "Press any key or click" shows, 0 to 1.
    pub hint: f32,
    /// No motion: nothing moves by itself, and the opening is a short fade.
    pub still: bool,
}

impl Default for Moment {
    fn default() -> Self {
        Moment { time: 0.0, shown: 1.0, opening: None, nudge: (0.0, 0.0), hint: 0.0, still: false }
    }
}

/// When to draw again, unless something changes before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// At the screen's own rate.
    Frame,
    In(Duration),
}

/// The pointer's pull on the picture, `dt` seconds later: most of the way in
/// a third of a second, as the designs do it.
pub fn glide(now: (f32, f32), to: (f32, f32), dt: f32) -> (f32, f32) {
    let k = 1.0 - (-dt.max(0.0) / 0.11).exp();
    let one = |a: f32, b: f32| if (b - a).abs() < 0.002 { b } else { a + (b - a) * k };
    (one(now.0, to.0), one(now.1, to.1))
}

/// How long the short fade lasts when nothing may move.
const FADE: f32 = 0.2;
/// The dark that Windows' PIN page stands on.
const VEIL: (u32, f32) = (0x080204, 0.62);
const VEIL_TURN: Turn = turn(Move(0.45, 0.12, EASE), Move(0.3, 0.0, EASE));
const HINT_TURN: Turn = turn(Move(0.3, 0.0, EASE), Move(0.01, 0.0, EASE));

/// Everything kept for one design on one screen.
pub struct Scene {
    kit: Kit,
    /// The wallpaper in place of the design's own scene.
    wall: Option<Wall>,
    /// Nothing at all is drawn behind the clock parts.
    clear: bool,
    art: Box<dyn Art>,
    facts: Option<Facts>,
    /// What stays once the screen is open, once it has been drawn.
    left: Option<Option<design::Left>>,
    /// The finished picture, kept once something had to fade to it.
    last: Option<Plate>,
    /// How many frames it has rested, up to [`WARM`].
    rested: u32,
}

/// The resting frame at which the opening is tried out of sight: the first
/// time, the graphics card's driver takes tens of milliseconds over it.
const WARM: u32 = 3;

impl Scene {
    /// `dc` may be any context of the device that will draw, at 96 dpi.
    pub fn new(dc: &ID2D1DeviceContext, design: Design, px: (u32, u32), layers: &Layers) -> Result<Scene> {
        let mut kit = Kit::new(dc, View::new(px, design::narrowest(design)))?;
        let clear = layers.ground == Ground::Clear;
        let wall = if layers.ground == Ground::Own || design.shows_wallpaper() { None } else { Some(Wall::new(&kit, layers)?) };
        kit.under = wall.as_ref().map(Wall::light);
        let art = design::make(design, &kit, layers)?;
        Ok(Scene { kit, wall, clear, art, facts: None, left: None, last: None, rested: 0 })
    }

    /// How long the opening lasts; with no motion, how long the fade does.
    pub fn opening_seconds(&self, still: bool) -> f32 {
        if still { FADE } else { self.art.seconds().0 }
    }

    /// How long coming on lasts (see [`Moment::shown`]).
    pub fn showing_seconds(&self, still: bool) -> f32 {
        if still { FADE } else { self.art.seconds().1 }
    }

    fn know(&mut self, facts: &Facts) -> Result<()> {
        if self.facts.as_ref().is_none_or(|f| !f.looks_like(facts)) {
            self.art.facts(&self.kit, facts)?;
            self.facts = Some(facts.clone());
        }
        Ok(())
    }

    /// Draws what stays: when it's first needed, or before that at rest.
    fn leave(&mut self) -> Result<()> {
        if self.left.is_none() {
            self.left = Some(if self.wall.is_none() && !self.clear { self.art.left(&self.kit)? } else { None });
        }
        Ok(())
    }

    /// The finished picture as a plate.
    fn finished(&self, facts: &Facts) -> Result<Plate> {
        let at = Moment { opening: Some(f32::MAX), ..Moment::default() };
        let v = self.kit.view;
        self.kit.plate((0.0, 0.0, v.w, v.h), |pen| {
            self.paint(pen, facts, &at);
            Ok(())
        })
    }

    /// Draws a frame of the opening and lets it go.
    fn try_out(&self, facts: &Facts) -> Result<()> {
        let at = Moment { opening: Some(self.art.seconds().0 * 0.3), ..Moment::default() };
        let v = self.kit.view;
        self.kit.plate((0.0, 0.0, v.w, v.h), |pen| {
            self.paint(pen, facts, &at);
            Ok(())
        })?;
        Ok(())
    }

    fn paint(&self, pen: &kit::Pen, facts: &Facts, at: &Moment) -> Next {
        let now = Now::new(at, facts.now, self.art.seconds());
        if let Some(wall) = &self.wall {
            wall.draw_back(pen, &now);
        }
        let next = self.art.draw(pen, &now);
        let veil = now.go(VEIL_TURN);
        if veil > 0.0 {
            pen.rect(-1.0, -1.0, self.kit.view.w + 2.0, self.kit.view.h + 2.0, (VEIL.0, VEIL.1 * veil));
        }
        if let Some(Some(design::Left(plate, comes))) = &self.left {
            let come = now.go(*comes);
            if come > 0.0 {
                pen.faded(come).plate(plate);
            }
        }
        next
    }

    /// Draws the whole picture at the context's own transform, between the
    /// caller's BeginDraw and EndDraw.
    pub fn draw(&mut self, dc: &ID2D1DeviceContext, facts: &Facts, at: &Moment) -> Result<Next> {
        self.know(facts)?;
        let (over, moving) = (at.opening.is_some_and(|t| t >= self.opening_seconds(at.still)), at.opening.is_some() || at.shown < 1.0);
        if moving || self.rested + 1 == WARM {
            self.leave()?;
        }
        let mut base = Matrix3x2::identity();
        // SAFETY: reads and later puts back the caller's transform.
        unsafe { dc.GetTransform(&mut base) };
        let pen = self.kit.pen(dc, base);
        let minute = Duration::from_millis(60_000u64.saturating_sub(facts.now.second as u64 * 1000 + facts.now.ms as u64).max(1));
        let next = if at.still && moving {
            if self.last.is_none() {
                self.last = Some(self.finished(facts)?);
            }
            let left = 1.0 - at.shown.clamp(0.0, 1.0);
            let gone = left + (1.0 - left) * at.opening.map_or(0.0, |t| (t / FADE).clamp(0.0, 1.0));
            if gone < 1.0 {
                // A see-through picture isn't covered by the one that comes.
                let rest = Moment { opening: None, shown: 1.0, ..*at };
                if self.clear {
                    pen.as_one(1.0 - gone, || self.paint(&pen, facts, &rest));
                } else {
                    self.paint(&pen, facts, &rest);
                }
            }
            if let Some(last) = &self.last {
                pen.faded(gone).plate(last);
            }
            Next::Frame
        } else {
            if !moving && self.rested < WARM {
                self.rested += 1;
                if self.rested == WARM && !at.still {
                    self.try_out(facts)?;
                }
            }
            self.paint(&pen, facts, at)
        };
        // SAFETY: as above.
        unsafe { dc.SetTransform(&base) };
        Ok(if over {
            Next::In(minute)
        } else if moving {
            Next::Frame
        } else {
            match next {
                _ if at.still => Next::In(minute),
                _ if self.rested < WARM => Next::Frame,
                Next::In(d) => Next::In(d.min(minute)),
                Next::Frame => Next::Frame,
            }
        })
    }
}

/// Which drawing of the designs this is: one more whenever [`still`] comes out
/// different, for who keeps its pictures to make them again.
pub const DRAWING: u32 = 2;

/// The dark picture for the PIN page: the opening's last frame. Over a
/// wallpaper that moves it is the one of its still, `Layers::back`.
pub fn still(design: Design, px: (u32, u32), layers: &Layers) -> Result<Pixels> {
    let gpu = nightsky_paint::Gpu::new()?;
    let (kit, last) = ending(&gpu.context()?, design, px, layers)?;
    let mut p = kit.read(&last)?;
    p.bgra.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    Ok(p)
}

/// That picture as a plate, and what it was drawn with.
fn ending(dc: &ID2D1DeviceContext, design: Design, px: (u32, u32), layers: &Layers) -> Result<(Kit, Plate)> {
    let shown;
    let layers = if layers.ground == Ground::Clear {
        shown = Layers { ground: Ground::Wallpaper, ..layers.clone() };
        &shown
    } else {
        layers
    };
    let mut scene = Scene::new(dc, design, px, layers)?;
    let facts = Facts::default();
    scene.know(&facts)?;
    scene.leave()?;
    let last = scene.finished(&facts)?;
    Ok((scene.kit, last))
}

#[cfg(test)]
mod tests;
