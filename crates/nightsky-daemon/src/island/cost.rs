//! What each theme signature costs to draw: `nightskyd --cost <file>`.
//!
//! The same wheel (or island) in the theme that uses a signature, with it on
//! and with only it turned off, through the loop the wheel's window runs: a
//! frame every 1/120 s while anything moves, less often once it rests, and the
//! still pictures it keeps of itself. Each frame is timed from the first draw
//! call until the software renderer has finished it. On and off take turns,
//! several times over, so whatever else the computer is doing lands on both.

use std::sync::Arc;
use std::time::{Duration, Instant};

use nightsky_engine::WheelView;
use nightsky_theme::{Atmosphere, Centre, Digits, Mode, Theme};

use super::{CANVAS_H, CANVAS_W, Show, gfx, scene};

/// The window's frame time while anything moves; left alone, the scene says.
const MOVING: f64 = 1.0 / 120.0;
/// The wheel's screen and scale, as the previews use.
const SCREEN: (u32, u32) = (2560, 1600);
const SCALE: f32 = 1.5;
/// On and off each this many times.
const ROUNDS: usize = 5;
/// When the knob turns one notch, and how long a run lasts.
const TURN_AT: f64 = 1.5;
const RUN: f64 = 4.0;

/// The parts of a run that are reported.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// The wheel coming up (its first 0.7 s).
    Opening,
    /// One notch, and what follows it for 0.7 s.
    Turning,
    /// Left alone, 2.5 to 4 s in.
    Resting,
    /// The island as a notice arrives.
    Notice,
    Other,
}

fn part(t: f64) -> Part {
    match t {
        t if t < 0.7 => Part::Opening,
        t if (TURN_AT..TURN_AT + 0.7).contains(&t) => Part::Turning,
        t if t >= 2.5 => Part::Resting,
        _ => Part::Other,
    }
}

/// One theme signature: its name, the theme that uses it, and how to turn it off.
struct Case {
    what: &'static str,
    theme: &'static str,
    off: fn(&mut Theme),
    island: bool,
}

fn cases() -> Vec<Case> {
    let wheel = |what, theme, off| Case { what, theme, off, island: false };
    vec![
        wheel("atmosphere: rain", "off-world", |t| t.atmosphere = Atmosphere::None),
        wheel("atmosphere: rain", "drift", |t| t.atmosphere = Atmosphere::None),
        wheel("atmosphere: dust", "lensing", |t| t.atmosphere = Atmosphere::None),
        wheel("atmosphere: ash", "rampart", |t| t.atmosphere = Atmosphere::None),
        wheel("atmosphere: embers", "spiral", |t| t.atmosphere = Atmosphere::None),
        wheel("atmosphere: leaves", "wildmetal", |t| t.atmosphere = Atmosphere::None),
        wheel("centre: iris", "off-world", |t| t.centre = Centre::Plain),
        wheel("centre: accretion", "lensing", |t| t.centre = Centre::Plain),
        wheel("centre: shield", "vanguard", |t| t.centre = Centre::Plain),
        wheel("centre: halo", "positron", |t| t.centre = Centre::Plain),
        wheel("centre: spiral", "spiral", |t| t.centre = Centre::Plain),
        wheel("centre: lens", "wildmetal", |t| t.centre = Centre::Plain),
        wheel("digits: nixie", "divergence", |t| t.digits = Digits::Plain),
        wheel("digits: type", "mother", |t| t.digits = Digits::Plain),
        wheel("digits: sort", "refinement", |t| t.digits = Digits::Plain),
        wheel("digits: ink", "ledger", |t| t.digits = Digits::Plain),
        wheel("glitch", "glitch", |t| t.glitch = false),
        wheel("trails", "grid", |t| t.trails = false),
        wheel("cables", "rampart", |t| t.cables = false),
        wheel("halftone", "halftone", |t| t.halftone = 0.0),
        wheel("wobble", "halftone", |t| t.wobble = false),
        wheel("veins", "undercity", |t| t.veins = false),
        Case { what: "comet", theme: "dusk", off: |t| t.comet = false, island: true },
    ]
}

/// Frame times in ms, by part, for one run.
type Frames = Vec<(Part, f64)>;

/// The wheel opened, turned one notch, then left alone.
fn wheel_run(stage: &mut gfx::Offscreen, theme: Arc<Theme>, status: &Show, wheel: &WheelView, turned: &WheelView) -> windows::core::Result<Frames> {
    stage.set_theme(theme.clone());
    let mut scene = scene::Scene::new();
    scene.set_form(&theme);
    let start = Instant::now();
    scene.apply(status.clone(), start);
    scene.apply(Show::Wheel(wheel.clone()), start);
    scene.appear();
    let (mut t, mut dt, mut turn) = (0.0f64, MOVING, true);
    let mut frames = Vec::new();
    while t < RUN {
        let now = start + Duration::from_secs_f64(t);
        if turn && t >= TURN_AT {
            scene.apply(Show::Wheel(turned.clone()), now);
            turn = false;
        }
        let resting = scene.idling(now);
        scene.step(dt as f32, now);
        let began = Instant::now();
        stage.finish(|g| scene.draw_wheel(g, now, SCALE, (0, 0)))?;
        frames.push((part(t), began.elapsed().as_secs_f64() * 1000.0));
        dt = if resting { scene.idle_frame() } else { MOVING };
        t += dt;
    }
    Ok(frames)
}

/// A notice arriving on the island, for its first 1.2 s.
fn island_run(canvas: &mut gfx::Offscreen, theme: Arc<Theme>, status: &Show, notice: &Show) -> windows::core::Result<Frames> {
    canvas.set_theme(theme.clone());
    let mut scene = scene::Scene::new();
    scene.set_form(&theme);
    let start = Instant::now();
    scene.apply(status.clone(), start);
    scene.apply(notice.clone(), start);
    scene.appear();
    let mut frames = Vec::new();
    let mut t = 0.0f64;
    while t < 1.2 {
        let now = start + Duration::from_secs_f64(t);
        scene.step(MOVING as f32, now);
        let began = Instant::now();
        canvas.finish(|g| scene.draw(g, now))?;
        frames.push((Part::Notice, began.elapsed().as_secs_f64() * 1000.0));
        t += MOVING;
    }
    Ok(frames)
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Per part: frames a run draws, the median frame, and the drawing time per second.
fn summary(runs: &[Frames], which: Part) -> (usize, f64, f64) {
    let frames: Vec<f64> = runs.iter().flat_map(|r| r.iter().filter(|(p, _)| *p == which).map(|(_, ms)| *ms)).collect();
    let per_run = frames.len() / runs.len().max(1);
    let seconds = match which {
        Part::Opening | Part::Turning => 0.7,
        Part::Resting => RUN - 2.5,
        Part::Notice => 1.2,
        Part::Other => 1.0,
    };
    let busy = frames.iter().sum::<f64>() / runs.len().max(1) as f64 / seconds;
    (per_run, median(frames), busy)
}

/// Measures every case and writes a Markdown table to `out`.
pub fn cost(out: &std::path::Path, wheel: WheelView, status: Show, notice: Show) -> windows::core::Result<()> {
    let turned = WheelView { index: wheel.index.map(|i| (i + 1) % wheel.items.len().max(1)), ..wheel.clone() };
    let mut stage = gfx::Offscreen::for_motion(SCREEN.0, SCREEN.1, SCALE)?;
    let mut canvas = gfx::Offscreen::new((CANVAS_W * SCALE) as u32, (CANVAS_H * SCALE) as u32, SCALE)?;
    let mut text = String::from(
        "| Signature | Theme | Part | Frames (off → on) | Median frame, ms (off → on) | Drawing per second, ms (off → on) |\n|---|---|---|---|---|---|\n",
    );
    // The renderer's threads and the processor's clock come up to speed first.
    let ghost = Arc::new(nightsky_theme::resolve_for("ghost", &[], Mode::Dark).0);
    for _ in 0..3 {
        wheel_run(&mut stage, ghost.clone(), &status, &wheel, &turned)?;
    }
    for case in cases() {
        let on = Arc::new(nightsky_theme::resolve_for(case.theme, &[], Mode::Dark).0);
        let mut plain = (*on).clone();
        (case.off)(&mut plain);
        let off = Arc::new(plain);
        let (mut with, mut without) = (Vec::new(), Vec::new());
        // One run each first, not counted: bitmaps, fonts and caches are made.
        for round in 0..=ROUNDS {
            for (theme, into) in [(&off, &mut without), (&on, &mut with)] {
                let frames = if case.island { island_run(&mut canvas, theme.clone(), &status, &notice)? } else { wheel_run(&mut stage, theme.clone(), &status, &wheel, &turned)? };
                if round > 0 {
                    into.push(frames);
                }
            }
        }
        let parts: &[Part] = if case.island { &[Part::Notice] } else { &[Part::Opening, Part::Turning, Part::Resting] };
        for &p in parts {
            let name = match p {
                Part::Opening => "opening",
                Part::Turning => "one notch",
                Part::Resting => "left open",
                Part::Notice => "notice arriving",
                Part::Other => "",
            };
            let (n0, m0, b0) = summary(&without, p);
            let (n1, m1, b1) = summary(&with, p);
            let line = format!("| {} | {} | {name} | {n0} → {n1} | {m0:.2} → {m1:.2} | {b0:.0} → {b1:.0} |\n", case.what, case.theme);
            print!("{line}");
            text.push_str(&line);
        }
    }
    std::fs::write(out, text).map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e.to_string()))
}
