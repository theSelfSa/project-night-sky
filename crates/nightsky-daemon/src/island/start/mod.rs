//! Project Night Sky's own Start: a sheet over the dock on the current screen, with search
//! in the centre and information at the sides. It stands where it is from its
//! first frame and powers on there.
//!
//! It has a window of its own, the one Project Night Sky window that takes the keyboard.
//! The window is the sheet plus a margin above, at the sides and under its foot
//! (so the put-away's drop is never cut by the window's edge), over a stage of
//! its own the size of the screen ([`backdrop`]). It's made on the first open,
//! hidden on close, and its graphics are let go a while after.

pub(crate) mod backdrop;
mod body;
pub(crate) mod boot;
pub(crate) mod conductor;
pub(crate) mod mech;
pub(crate) mod data;
pub(crate) mod input;
pub(crate) mod menu;
pub(crate) mod module;
mod parts;
pub(crate) mod paths;
pub(crate) mod parallax;
pub(crate) mod place;
pub(crate) mod react;
pub(crate) mod rig;
pub(crate) mod strip;
pub(crate) mod style;
pub(crate) mod tier;
#[cfg(test)]
pub(crate) mod trio;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_theme::Theme;
use windows::Win32::Foundation::HWND;
use windows::core::w;

use super::gfx::{Card, CardDue, Gfx, Offscreen};
use super::motion::{CARET_MS, HOVER, feel};
use super::nav::Nav;
use super::spring::Spring;
use super::surface::{Device, hide_window, show_window, start_device};
use super::windows::{START_GONE, START_KEYS, StartGone, StartKey, start_window};
use body::{Boot, View};
use data::{Row, SideAct, Sent, Side, StartCommand, StartData};
use input::{Did, Group, Input, Point, Reach, Spot};
use parts::{Look, PartId, Parts, Stand, key_of};
use module::ModId;
use place::{Rect, SheetBox, sheet_box_at};
use style::{Cue, Layout, Life, Score, Style};

/// Room above and beside the sheet in its window: for its shadow, and for
/// anything a style stands proud of its edge.
pub(crate) const MARGIN: f32 = 28.0;

/// A dial step: the reticle's travel and tighten, the machine's tooth and a
/// module standing forward each keep their feel (a kick, a bounce) and have all
/// landed by this, in the theme's time: no tail.
pub(crate) const STEP_MS: f32 = 250.0;

/// [`STEP_MS`] in real ms, in the feel now.
pub(crate) fn step_ms() -> f32 {
    feel().real(STEP_MS)
}
/// Room under the sheet's foot in its window: nothing is ever cut by the
/// window's edge.
pub(crate) const FOOT: f32 = 12.0;
/// Getting ready (`Start::prepare`) draws a module each idle turn, this far apart (ms).
const PREPARE_SLICE_MS: u64 = 16;
/// The window's graphics go this long after it closed.
const RELEASE_AFTER: Duration = Duration::from_secs(120);
/// The graphics card is let go this long after it closed: it is slow to
/// start and heavy to hold.
const CARD_AFTER: Duration = Duration::from_secs(6 * 60);
/// A card a cold open went without is made this long after Start closed, once
/// its power-off and the dock's turn back are over. A cold open draws on the
/// shared renderer (WARP), which holds up the island's message pump twice in
/// the power-on; made meanwhile, the card made both stalls 10 to 20 ms longer
/// (`live_the_dock_answers_an_open_request_first`).
const CARD_LATER: Duration = Duration::from_millis(500);
/// How long after the daemon starts Start gets ready for its first open:
/// once it has settled, before anyone is likely to ask.
pub(crate) const PREPARE_AFTER: Duration = Duration::from_secs(4);
/// The longest an open waits for the compositor's first frame of it before
/// its rise and boot start all the same.
const FIRST_FRAME_MOST: Duration = Duration::from_millis(120);
/// With nothing heard from the keys, the pointer or the dial for this long, an
/// open Start puts itself away, and that lets the dial go.
const IDLE_CLOSE: Duration = Duration::from_secs(45);
/// A value locked on is let go after the dial rests this long.
const LOCK_PAUSE: Duration = Duration::from_millis(1500);

/// Where a request to open came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The dock's Start button: the click itself gives Project Night Sky the keyboard.
    Dock,
    /// The dial's Start.
    Dial,
    /// The Win key, when that's turned on.
    Key,
    /// A script, the command line or the settings app.
    Asked,
}

/// What the app asks of Start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartShow {
    /// Opens on `screen` (a monitor), or stays open.
    Open { screen: isize, source: Source },
    /// Opens, or closes if it's open.
    Toggle { screen: isize, source: Source },
    Close,
    /// Something was run from it: it goes, and the keyboard stays with
    /// whatever the run brought forward.
    Done,
}

/// Where the sheet is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Closed,
    Open,
    Sinking,
}

/// The sheet as a whole: it stands where it rests from the first frame of an
/// open, and powers on (`boot`): real ms since its first composed frame.
/// Closed, it powers off over [`boot::CLOSE_MS`] of real time, and then it's
/// gone.
pub(crate) struct Machine {
    stage: Stage,
    /// Real ms since its power-on began (its first composed frame), summed in
    /// f64: in f32, 24 frames of 120 Hz came to just under 200 ms, so the lamps
    /// lit a frame after the dock gear had stopped.
    on: f64,
    /// Real ms since it began to power off, while it does.
    away: f32,
}

impl Machine {
    pub(crate) fn new() -> Self {
        Self { stage: Stage::Closed, on: 0.0, away: 0.0 }
    }

    /// Real ms into the power-on.
    pub(crate) fn on(&self) -> f32 {
        self.on as f32
    }

    /// Real ms into the power-off, while it powers off.
    pub(crate) fn away_ms(&self) -> f32 {
        if self.stage == Stage::Sinking { self.away } else { 0.0 }
    }

    pub(crate) fn stage(&self) -> Stage {
        self.stage
    }

    /// Whether the sheet stands: 1 open or being put away (where it
    /// stands), 0 closed.
    pub(crate) fn up(&self) -> f32 {
        if self.stage == Stage::Closed { 0.0 } else { 1.0 }
    }

    /// It stands, at once, and powers on: in Calm, already on.
    pub(crate) fn open(&mut self, calm: bool) {
        self.on = if calm { f64::from(boot::LOCKED_MS) } else { 0.0 };
        self.stage = Stage::Open;
    }

    /// Starts powering off. Calm, it's simply gone.
    pub(crate) fn close(&mut self, calm: bool) {
        if matches!(self.stage, Stage::Closed | Stage::Sinking) {
            return;
        }
        self.away = 0.0;
        self.stage = if calm { Stage::Closed } else { Stage::Sinking };
    }

    /// Moves on by `dt` seconds.
    pub(crate) fn step(&mut self, dt: f32) {
        match self.stage {
            Stage::Sinking => {
                self.away += dt * 1000.0;
                if self.away >= boot::CLOSE_MS {
                    self.stage = Stage::Closed;
                }
            }
            Stage::Open => self.on = (self.on + f64::from(dt) * 1000.0).min(60_000.0),
            Stage::Closed => {}
        }
    }

    /// Powering on or off.
    pub(crate) fn moving(&self) -> bool {
        self.stage == Stage::Sinking || self.stage == Stage::Open && self.on() < boot::LOCKED_MS
    }

    /// What of the sheet is lit now: powering on from `band`, powering
    /// off to `line`, else all of it (sheet DIPs, on whole pixels at `scale`).
    pub(crate) fn lit(&self, calm: bool, band: (f32, f32), line: f32, reach: (f32, f32), scale: f32) -> boot::Lit {
        match self.stage {
            _ if calm => boot::Lit::whole(),
            Stage::Open => boot::opening(self.on(), band, reach, scale),
            Stage::Sinking => boot::closing(self.away, line, reach, scale),
            Stage::Closed => boot::Lit::dark(line),
        }
    }
}

/// The style's own moments over the sheet's rise and sink: its opening, its
/// closing, the highlight moving, something coming to need you. Each is a score
/// of cues. With motion calmed nothing travels: a cue of light lands at once on
/// its end look's fade, and every other cue is dropped.
#[derive(Default)]
pub(crate) struct Moments {
    playing: Vec<Score>,
    closing: Option<Score>,
}

impl Moments {
    /// It opens: what played before is over, and the opening plays.
    pub(crate) fn open(&mut self, calm: bool, cues: Vec<Cue>) {
        self.playing.clear();
        self.closing = None;
        self.play(calm, cues);
    }

    /// It closes: the closing plays over whatever was still moving.
    pub(crate) fn close(&mut self, calm: bool, cues: Vec<Cue>) {
        self.closing = (!calm && !cues.is_empty()).then(|| Score::new(cues));
    }

    /// A key during the boot: the cues on `ids` (the line's module) land at
    /// once, and the rest finish their own boot.
    pub(crate) fn settle(&mut self, ids: &[PartId]) {
        for s in &mut self.playing {
            s.settle(ids);
        }
    }

    /// Plays more cues that must have landed by `ms` real ms from now (a dial
    /// step, an act), each keeping its feel; calm, as [`Moments::play`].
    pub(crate) fn play_within(&mut self, calm: bool, cues: Vec<Cue>, ms: f32) {
        if calm || cues.is_empty() {
            self.play(calm, cues);
        } else {
            self.playing.push(Score::new(cues).within(ms));
        }
    }

    /// Plays more cues alongside what's playing; calm, only their light, at once.
    pub(crate) fn play(&mut self, calm: bool, cues: Vec<Cue>) {
        if calm {
            let light: Vec<Cue> = cues.into_iter().filter(|c| c.light).map(|c| Cue { from: c.to.light_only(), to: c.to.light_only(), delay: 0.0, ..c }).collect();
            if !light.is_empty() {
                self.playing.push(Score::landed(light));
            }
        } else if !cues.is_empty() {
            self.playing.push(Score::new(cues));
        }
    }

    pub(crate) fn step(&mut self, dt: f32) {
        for s in &mut self.playing {
            s.step(dt);
        }
        if let Some(c) = &mut self.closing {
            c.step(dt);
        }
        // A score that has landed where everything is as drawn is done with.
        self.playing.retain(|s| !s.rests());
    }

    /// Something of the style's is still moving.
    pub(crate) fn moving(&self) -> bool {
        self.playing.iter().any(|s| !s.done()) || self.closing.as_ref().is_some_and(|c| !c.done())
    }

    /// Each part's look now: the scores, the closing while it sinks, and the
    /// looks that run on a clock over them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn looks(&self, style: &dyn Style, b: &SheetBox, view: &View, parts: &Parts, sinking: bool, life: Life, lively: bool) -> HashMap<PartId, Look> {
        let mut looks = HashMap::new();
        for s in &self.playing {
            s.looks(&mut looks);
        }
        // A module standing forward holds its lift and grow, out of Calm.
        if !super::motion::calm() {
            for (id, l) in react::standing(&parts.held_modules()) {
                let at = looks.entry(id).or_default();
                *at = at.then(l);
            }
        }
        if let (true, Some(c)) = (sinking, &self.closing) {
            c.looks(&mut looks);
        }
        for (id, l) in style.idle(life, b, view, parts, lively) {
            let at = looks.entry(id).or_default();
            *at = at.then(l);
        }
        looks
    }
}

/// The window round a sheet, in pixels: the sheet with the margin above and
/// at the sides, and room under its foot.
pub(crate) fn window_rect(b: &SheetBox) -> (i32, i32, u32, u32) {
    let (x, y, w, h) = b.pixels();
    let m = (MARGIN * b.scale).round() as i32;
    let f = (FOOT * b.scale).round() as u32;
    (x - m, y - m, w + 2 * m as u32, h + m as u32 + f)
}

/// What Start needs from the overlay to open.
pub(crate) struct Ask<'a> {
    pub theme: &'a Arc<Theme>,
    pub calm: bool,
    pub ui: f32,
    /// The dock on that screen, in DIPs as `screen` measures them, and its window.
    pub dock: Option<(Rect, Option<HWND>)>,
    /// How long it stays open with nothing heard.
    pub close_after: Duration,
    /// Idle life keeps going with battery saver on (`[start] lively_on_battery`).
    pub lively_on_battery: bool,
}

/// How far in Start's stage is: shown or not, and since when (real ms
/// counted on its frames) it has been coming or going, from what.
#[derive(Clone, Copy, Debug, Default)]
struct Veil {
    ms: f32,
    closing: bool,
    from: f32,
}

/// How Start is left, which says where the keyboard goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    /// Put away (Esc, Start again): the window that was in front gets the
    /// keyboard back, as when a menu closes.
    Back,
    /// Another window took the keyboard: it keeps it.
    Away,
}

/// The keyboard's handover to Start, done on a thread of its own.
#[derive(Default)]
struct Handover {
    /// The open it's for, counted; 0 once Start has shut.
    open: u64,
    /// The switch went through, once it's done.
    taken: Option<bool>,
}

/// The local time as Start shows it: "14:32", its seconds, and today.
pub(crate) fn clock_now() -> (String, u16, String) {
    // SAFETY: fills a local struct.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let day = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][usize::from(t.wDayOfWeek % 7)];
    (format!("{:02}:{:02}", t.wHour, t.wMinute), t.wSecond, format!("{day}, {} {}", t.wDay, super::time::month_name(t.wMonth)))
}

/// How long until the clock shows the next second.
fn until_next_second() -> Duration {
    // SAFETY: fills a local struct.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    // A moment past it, so that it's there to see.
    Duration::from_millis(1000 - u64::from(t.wMilliseconds.min(999)) + 5)
}

/// Start, on the island's thread.
pub(crate) struct Start {
    hwnd: Option<HWND>,
    gfx: Option<Gfx>,
    parts: Parts,
    /// The box the parts were drawn for: a new one draws them all again.
    parts_for: Option<SheetBox>,
    /// How many of the style's slow plans (the drive trains) had been made
    /// when it last drew: one made since is drawn.
    plans_seen: u32,
    /// The graphics card, kept warm between opens, and whether it failed.
    card: Option<Card>,
    /// Where it stands along the screen (`[start] at` and `shift`).
    aim: nightsky_engine::Aim,
    card_failed: bool,
    /// The card being made, on a thread of its own.
    card_due: Option<CardDue>,
    /// An open went without the card: it's made once Start has closed.
    card_later: bool,
    machine: Machine,
    /// The style's own moments over the rise.
    moments: Moments,
    /// When it opened, and when something came to need you since: the clock
    /// the style's idle life and pulses run on.
    opened_at: Instant,
    alert_at: Option<Instant>,
    /// When the dial or an arrow last stepped the machine.
    clicked_at: Option<Instant>,
    /// When the close began, while it sinks.
    closing_at: Option<Instant>,
    /// The read-outs flipping: which, from what, since when.
    flips: Vec<(u8, String, Instant)>,
    /// When a row was run, while its Run plays, and how Start was asked to
    /// leave while it did: the close waits for its moment.
    ran_at: Option<Instant>,
    run_leave: Option<Leave>,
    /// The output's peak meter while music plays and Start is open, its
    /// last reading, and when it was read.
    meter: Option<nightsky_win::audio::Meter>,
    level: Option<(f32, Instant)>,
    /// Something needs you, as the side data last said.
    needs: bool,
    /// Where everything stands, for this open's box and what it shows.
    lay: Layout,
    /// Where the highlight lit last, on the sheet.
    lit_at: Option<Rect>,
    /// This open's box: worked out once per open, from that screen's DPI.
    sheet: Option<SheetBox>,
    screen: isize,
    view: View,
    theme: Arc<Theme>,
    calm: bool,
    closed_at: Option<Instant>,
    /// When the pointer last asked for the graphics card.
    warmed_at: Option<Instant>,
    /// Since when the caret has been steady: the open, or the last key.
    typed_at: Instant,
    /// Windows' battery saver is on, so idle life rests, unless it's asked
    /// to keep going.
    saver: bool,
    lively_on_battery: bool,
    /// The window that had the keyboard before Start took it.
    before: Option<isize>,
    /// The keyboard's handover, run on a thread of its own: which open
    /// it's for, and how it went.
    handover: Arc<Mutex<Handover>>,
    /// Opens counted, so a handover knows its own.
    opens: u64,
    /// The line and the highlight, as the keys, the pointer and the dial left them.
    input: Input,
    /// How many rows each group holds, and where they are on the sheet, for
    /// the highlight and the pointer. What fills the groups sets these; the
    /// placeholder has none.
    rows: Reach,
    row_rects: Vec<(Spot, Rect)>,
    /// What each line of the open menu does.
    menu_does: Vec<menu::Does>,
    /// Rows run, menus asked for and values changed, for the app to carry out.
    chosen: Vec<Did>,
    /// When the keys, the pointer or the dial were last heard from.
    heard: Instant,
    /// How long it stays open with nothing heard.
    close_after: Duration,
    /// What it has to tell the app or the island, for the overlay to send.
    said: Vec<Sent>,
    /// The side data as the app sent it, and what the island adds to it.
    sent: StartData,
    media: Option<super::NowPlaying>,
    weather: Option<super::Weather>,
    /// Until the compositor composes the first frame of an open, the frame
    /// it had finished before it, and when the open was asked for: the rise
    /// and the boot are timed from that first frame, so a late start never
    /// eats them.
    boot: Option<(u64, Instant)>,
    /// How long after the open was asked for its first frame was composed (ms).
    pub(crate) first_frame: Option<f64>,
    /// When this open's power-on began (its first composed frame), once it
    /// has: the dock's gear turns from then, so it stops with the lock-on.
    powered: Option<Instant>,
    /// Who plays the style's acts while it rests, and whether it has any.
    conductor: conductor::Conductor,
    has_acts: bool,
    /// Each act the conductor started since the open: when (s since the
    /// open) and which.
    #[cfg(test)]
    pub(crate) played: Vec<(f32, usize)>,
    /// Where the pointer throws the sheet's depth, -1 to 1 across and up and
    /// down from its middle, on HOVER springs; still in Calm.
    throw: (Spring, Spring),
    /// When the open was asked for, on the compositor's clock (s).
    opened_qpc: f64,
    /// The modules an open hasn't drawn yet, in the order its boot shows them.
    later: Vec<ModId>,
    /// When to get ready for the first open, before anyone asks: once, a
    /// little after the daemon starts (none: done, or not asked for).
    prepare_at: Option<Instant>,
    /// When the open's first picture was committed (seconds on the performance counter).
    committed_qpc: f64,
    /// Where the pointer rested in the window as it opened, until it moves:
    /// Windows tells a window that appears under a still pointer that the
    /// pointer moved there, and that's no reason to light what it's on.
    rested: Option<(i32, i32)>,
    /// Where the pointer was last said to be in the window: Windows says it
    /// again, unmoved, whenever what's under it changes.
    pointer: Option<(i32, i32)>,
    /// What nothing typed shows, as the app last sent it, even while closed:
    /// an open shows it from its first frame, and the app's fresh rows follow.
    idle_rows: Vec<Row>,
    /// Its stage, made on the first open, and how far in it is.
    backdrop: Option<backdrop::Backdrop>,
    backdrop_failed: bool,
    veil: Veil,
    /// The island's window, which stays over the stage.
    island: Option<HWND>,
    /// The power-on's beams, drawn once for a sheet this wide in this theme
    /// (their key), and what's lit from an open's first frame.
    beams: Option<([super::gfx::Sprite; 2], u64)>,
    band: (f32, f32),
}

impl Start {
    /// Where it stands along the screen from its next open.
    pub(crate) fn set_aim(&mut self, aim: nightsky_engine::Aim) {
        self.aim = aim;
    }

    pub(crate) fn new(theme: Arc<Theme>) -> Self {
        Self {
            hwnd: None,
            gfx: None,
            parts: Parts::default(),
            parts_for: None,
            plans_seen: 0,
            card: None,
            aim: nightsky_engine::Aim::default(),
            card_failed: false,
            card_due: None,
            card_later: false,
            machine: Machine::new(),
            moments: Moments::default(),
            opened_at: Instant::now(),
            alert_at: None,
            clicked_at: None,
            closing_at: None,
            flips: Vec::new(),
            ran_at: None,
            run_leave: None,
            meter: None,
            level: None,
            needs: false,
            lay: Layout::default(),
            lit_at: None,
            sheet: None,
            screen: 0,
            view: View::default(),
            theme,
            calm: false,
            closed_at: None,
            warmed_at: None,
            before: None,
            handover: Arc::default(),
            opens: 0,
            typed_at: Instant::now(),
            saver: false,
            lively_on_battery: false,
            input: Input::default(),
            rows: Reach::default(),
            menu_does: Vec::new(),
            row_rects: Vec::new(),
            chosen: Vec::new(),
            heard: Instant::now(),
            close_after: IDLE_CLOSE,
            said: Vec::new(),
            sent: StartData::default(),
            media: None,
            weather: None,
            idle_rows: Vec::new(),
            rested: None,
            pointer: None,
            boot: None,
            first_frame: None,
            powered: None,
            opened_qpc: 0.0,
            later: Vec::new(),
            prepare_at: None,
            committed_qpc: 0.0,
            conductor: conductor::Conductor::new(),
            has_acts: false,
            #[cfg(test)]
            played: Vec::new(),
            throw: (Spring::unit(0.0, HOVER), Spring::unit(0.0, HOVER)),
            backdrop: None,
            backdrop_failed: false,
            veil: Veil::default(),
            island: None,
            beams: None,
            band: (0.0, 0.0),
        }
    }

    /// The island's window, which stays over Start's stage.
    pub(crate) fn set_island(&mut self, hwnd: Option<HWND>) {
        self.island = hwnd;
    }

    /// Its stage's window, once it has one.
    pub(crate) fn stage_hwnd(&self) -> Option<HWND> {
        self.backdrop.as_ref().map(backdrop::Backdrop::hwnd)
    }

    /// Its stage comes up over screen `p`, unseen until it fades in (at
    /// once in Calm).
    fn raise_stage(&mut self, p: &super::place::Place, start: HWND) {
        self.make_stage();
        let monitor = (p.x, p.top, p.w as i32, p.y + p.h as i32 - p.top);
        // Under the island (Start stands over it), or with no island, under Start.
        let (theme, under) = (self.theme.clone(), self.island.or(Some(start)));
        if let Some(b) = self.backdrop.as_mut() {
            b.show(monitor, under, &theme);
        }
        self.veil = Veil::default();
    }

    /// The stage's window and its visuals, made once, hidden: in the
    /// warm-up, so an open only shows it.
    fn make_stage(&mut self) {
        if self.backdrop.is_none() && !self.backdrop_failed {
            match backdrop::Backdrop::new() {
                Ok(b) => self.backdrop = Some(b),
                Err(e) => {
                    crate::log::warn(format!("Start's stage unavailable: {e}"));
                    self.backdrop_failed = true;
                }
            }
        }
    }

    /// The power-on's beams, drawn once for a sheet `b` wide in this theme
    /// (a picture as wide as the sheet, set at each edge of the cut).
    fn make_beams(&mut self, b: &SheetBox) {
        let Some(g) = self.gfx.as_ref() else { return };
        let Some(glass) = g.glass.as_ref() else { return };
        let key = key_of(&(b.sheet.w.to_bits(), g.scale.to_bits(), g.theme.accent));
        if self.beams.as_ref().is_some_and(|(_, k)| *k == key) {
            return;
        }
        self.beams = None;
        let (w, h) = (b.sheet.w, boot::BEAM_H);
        let Some(picture) = g.offscreen(w, h, |g| boot::draw_beam(g, Rect::new(0.0, 0.0, w, h), 1.0)) else { return };
        let (pw, ph) = ((w * g.scale).ceil() as u32, (h * g.scale).ceil() as u32);
        let made = (|| -> windows::core::Result<[super::gfx::Sprite; 2]> {
            let (a, z) = (glass.over_sprite(pw, ph)?, glass.over_sprite(pw, ph)?);
            g.paint(&a, &picture)?;
            g.paint(&z, &picture)?;
            Ok([a, z])
        })();
        match made {
            Ok(sprites) => self.beams = Some((sprites, key)),
            Err(e) => crate::log::warn(format!("Start's beams: {e}")),
        }
    }

    /// How far in the stage is now.
    fn veil_now(&self) -> f32 {
        let open = self.is_open();
        if self.calm {
            return if open { 1.0 } else { 0.0 };
        }
        if self.veil.closing { self.veil.from * backdrop::shown(self.veil.ms, true) } else { backdrop::shown(self.veil.ms, false) }
    }

    /// The rows each group holds now, and where they are on the sheet: the
    /// highlight stays on what's there.
    pub(crate) fn set_rows(&mut self, rows: impl Into<Reach>, rects: Vec<(Spot, Rect)>) {
        self.rows = rows.into();
        self.row_rects = rects;
        self.input.fit(&self.rows);
        self.view.locked = self.input.locked;
        // A menu on an item that went goes with it.
        if self.view.menu.as_ref().is_some_and(|m| !self.rows.drawn.contains(&m.spot)) {
            self.close_menu();
        }
        self.lit_moved();
    }

    /// The style this theme draws Start in.
    fn style(&self) -> &'static dyn Style {
        style::of(self.theme.start_style)
    }

    /// The groups as they are now: what's found in the centre, and the side
    /// items that do something in NOW and AROUND, where the style lays them
    /// out: the pointer finds them there, and the keys and the dial too.
    fn refresh_rows(&mut self) {
        if let Some(b) = self.sheet {
            self.lay = self.style().layout(&b, &self.view);
        }
        let data = &self.view.side.data;
        // With a pinned row, the centre is the rows the style shows, then the pins.
        let centre = if self.lay.pins > 0 { self.pins_from() + self.lay.pins } else { self.view.rows.len() };
        let counts = input::Counts([data.now_actions().len(), centre, data.around_actions().len()]);
        // Only what the style draws is reached; without a sheet yet, all of it.
        let reach = if self.sheet.is_some() {
            let drawn: Vec<Spot> = self.lay.spots.iter().map(|(s, _)| *s).collect();
            let values = drawn.iter().copied().filter(|&s| self.side_act(s).is_some_and(|a| a.is_value())).collect();
            Reach { counts: counts.0, drawn, values }
        } else {
            Reach::from(counts)
        };
        let rects = if self.sheet.is_some() { self.lay.spots.clone() } else { Vec::new() };
        self.set_rows(reach, rects);
    }

    /// The side item at `spot`, if it's on a side.
    fn side_act(&self, spot: Spot) -> Option<SideAct> {
        let data = &self.view.side.data;
        let acts = match spot.group {
            Group::Now => data.now_actions(),
            Group::Around => data.around_actions(),
            Group::Centre => return None,
        };
        acts.into_iter().nth(spot.at).map(|(_, act)| act)
    }

    /// A value locked on turned: the volume goes to the app at once (and shows
    /// so until the app says how it stands), the focus length stays here until
    /// it starts. True when the sheet changed.
    fn adjust(&mut self, spot: Spot, up: bool) -> bool {
        let Some(turned) = self.side_act(spot).and_then(|a| a.turned(up)) else { return false };
        match turned {
            SideAct::Volume(by) => {
                self.said.push(Sent::Start(StartCommand::Volume(by)));
                let Some(sound) = self.sent.sound.as_mut() else { return false };
                sound.percent = (i16::from(sound.percent) + i16::from(by)).clamp(0, 100) as u8;
                sound.muted = false;
                self.refill();
                true
            }
            // The next output (or the one before) at once, shown so until
            // the app says where the sound goes.
            SideAct::Output(next) => {
                self.said.push(Sent::Start(StartCommand::Output(next)));
                let outputs = self.sent.outputs.clone();
                let Some(sound) = self.sent.sound.as_mut() else { return false };
                let n = outputs.len();
                let Some(at) = outputs.iter().position(|o| *o == sound.output).filter(|_| n > 1) else { return false };
                sound.output = outputs[if next { (at + 1) % n } else { (at + n - 1) % n }].clone();
                self.refill();
                true
            }
            SideAct::FocusMinutes(by) => {
                let to = data::focus_turned(self.view.focus_minutes(), by);
                let changed = to != self.view.focus_minutes();
                self.view.focus_set = to;
                changed
            }
            _ => false,
        }
    }

    /// The menu for the item at `spot` opens, if it has anything to offer.
    fn open_menu(&mut self, spot: Spot) -> bool {
        let pins = self.lay.pins;
        let lines = menu::lines(&self.view, spot, self.pins_from(), pins);
        if lines.is_empty() {
            return false;
        }
        self.input.let_go();
        self.view.locked = false;
        let (labels, does): (Vec<String>, Vec<menu::Does>) = lines.into_iter().unzip();
        self.menu_does = does;
        self.view.menu = Some(menu::MenuView { spot, lines: labels, at: 0 });
        true
    }

    fn close_menu(&mut self) {
        self.view.menu = None;
        self.menu_does.clear();
    }

    /// The open menu's lit line moves `by`, stopping at its ends.
    fn menu_step(&mut self, by: isize) -> bool {
        let Some(m) = self.view.menu.as_mut() else { return false };
        let to = (m.at as isize + by).clamp(0, m.lines.len() as isize - 1) as usize;
        std::mem::replace(&mut m.at, to) != to
    }

    /// The open menu's lit line runs, and the menu closes.
    fn menu_run(&mut self) -> bool {
        let Some(m) = self.view.menu.as_ref() else { return false };
        let (spot, at) = (m.spot, m.at);
        let does = self.menu_does.get(at).cloned();
        self.close_menu();
        match does {
            Some(menu::Does::Run { admin }) => {
                self.did(Did::Run(spot, admin));
            }
            Some(menu::Does::Send(sent)) => self.said.push(sent),
            None => {}
        }
        true
    }

    /// The open menu's lines, where they stand on the sheet.
    fn menu_rows(&self) -> Vec<Rect> {
        let (Some(m), Some(b)) = (self.view.menu.as_ref(), self.sheet.as_ref()) else { return Vec::new() };
        match self.lay.at(m.spot) {
            Some(item) => menu::place(m.lines.len(), item, (b.sheet.w, b.sheet.h)).1,
            None => Vec::new(),
        }
    }

    /// A key, the pointer or the dial while the menu is open: it has them
    /// all. Up and down (and the dial) move through it, Enter (a press) runs
    /// a line, Esc (Back, Menu again) and a click off it close it. None: not
    /// the menu's, and it has closed (a key typed goes to the line).
    fn menu_heard(&mut self, key: Option<StartKey>, nav: Option<Nav>) -> Option<bool> {
        self.view.menu.as_ref()?;
        let at_pointer = |s: &Self, x: i32, y: i32| {
            let b = s.sheet.as_ref()?;
            let st = stand(b);
            let half = b.sheet.w / 2.0;
            let sx = (x as f32 / b.scale - st.x - half) / st.wide.max(0.01) + half;
            let sy = y as f32 / b.scale - st.y;
            s.menu_rows().iter().position(|r| sx >= r.x && sx < r.right() && sy >= r.y && sy < r.bottom())
        };
        let done = match (key, nav) {
            (_, Some(Nav::Turn(right))) => self.menu_step(if right { 1 } else { -1 }),
            (_, Some(Nav::Click)) => self.menu_run(),
            (_, Some(Nav::Menu | Nav::Back)) => {
                self.close_menu();
                true
            }
            (_, Some(_)) => false,
            (Some(StartKey::Down { vk: input::vk::UP, .. }), _) => self.menu_step(-1),
            (Some(StartKey::Down { vk: input::vk::DOWN, .. }), _) => self.menu_step(1),
            (Some(StartKey::Down { vk: input::vk::RETURN, .. }), _) => self.menu_run(),
            (Some(StartKey::Down { vk: input::vk::APPS, .. } | StartKey::Char('\u{1b}')), _) => {
                self.close_menu();
                true
            }
            (Some(StartKey::Pointer { x, y }), _) => match at_pointer(self, x, y) {
                Some(i) => {
                    let m = self.view.menu.as_mut()?;
                    std::mem::replace(&mut m.at, i) != i
                }
                None => false,
            },
            (Some(StartKey::Press { x, y, .. }), _) => match at_pointer(self, x, y) {
                Some(i) => {
                    if let Some(m) = self.view.menu.as_mut() {
                        m.at = i;
                    }
                    self.menu_run()
                }
                None => {
                    self.close_menu();
                    true
                }
            },
            (Some(StartKey::Char(c)), _) if !c.is_control() => {
                self.close_menu();
                return None;
            }
            _ => false,
        };
        Some(done)
    }

    /// The highlight may have moved: what's lit follows, and the style moves
    /// its cursor from where it was.
    fn lit_moved(&mut self) {
        let group = self.view.spot.group;
        self.view.spot = self.input.spot;
        self.view.selected = self.lit();
        let to = self.lay.at(self.input.spot);
        if self.is_open() {
            let style = self.style();
            if let (Some(from), Some(to)) = (self.lit_at, to) {
                if from != to {
                    self.moments.play_within(self.calm, style.select(from, to, &self.lay), step_ms());
                }
            }
            if group != self.input.spot.group {
                self.moments.play_within(self.calm, style.panel(self.input.spot.group, &self.lay), step_ms());
                self.restance();
            }
        }
        self.lit_at = to;
    }

    /// The modules that now stand otherwise than as last drawn (the focus came
    /// or went, a call came or ended) answer it.
    fn restance(&mut self) {
        let Some(b) = self.sheet else { return };
        let style = self.style();
        let after = style.modules(&b, &self.view, &self.lay);
        for event in react::stance_changes(&self.parts.stances(), &after) {
            let cues = style.react(&event, &b, &self.view, &self.lay);
            self.moments.play_within(self.calm, cues, step_ms());
        }
    }

    /// The sheet answers `event`, where it's open.
    fn answer(&mut self, event: react::Event) {
        let (Some(b), true) = (self.sheet, self.is_open()) else { return };
        let cues = self.style().react(&event, &b, &self.view, &self.lay);
        self.moments.play(self.calm, cues);
    }

    /// How long the style's moments have been going, on the feel's clock.
    fn life(&self, now: Instant) -> Life {
        let secs = |at: Instant| feel().ms(now.saturating_duration_since(at).as_secs_f32() * 1000.0) / 1000.0;
        Life { open: secs(self.opened_at), alert: self.alert_at.map(secs), click: self.clicked_at.filter(|_| !self.calm).map(secs), level: self.level.filter(|_| self.idle_life()).map(|(l, _)| l), run: self.run_ms(now) }
    }

    /// The row of what's found that's lit: none while the highlight is on a side.
    fn lit(&self) -> Option<usize> {
        (self.input.spot.group == Group::Centre && (!self.view.rows.is_empty() || self.lay.pins > 0)).then_some(self.input.spot.at)
    }

    /// What the keys, the pointer and the dial chose since this was last
    /// asked: rows to run, menus to open, values to change.
    pub(crate) fn take_chosen(&mut self) -> Vec<Did> {
        std::mem::take(&mut self.chosen)
    }

    /// Carries out what was chosen: a row of what's found is run by the app;
    /// a side item's command goes the way the island or a panel already sends
    /// it. Menus and values are carried out as they come (`did`).
    pub(crate) fn carry_out(&mut self) {
        for did in self.take_chosen() {
            let Did::Run(spot, admin) = did else { continue };
            let side = |acts: Vec<(String, SideAct)>| acts.into_iter().nth(spot.at).and_then(|(_, act)| act.sent());
            let sent = match spot.group {
                Group::Centre if self.lay.pins > 0 && spot.at >= self.pins_from() => self.view.side.data.pins.get(spot.at - self.pins_from()).map(|p| Sent::Start(StartCommand::Pin(p.key.clone()))),
                Group::Centre => (spot.at < self.view.rows.len()).then(|| Sent::Start(StartCommand::Run { line: self.view.line.clone(), row: spot.at, admin })),
                Group::Now => side(self.view.side.data.now_actions()),
                Group::Around => side(self.view.side.data.around_actions()),
            };
            self.said.extend(sent);
        }
    }

    /// Where the pins start among the centre's spots: after the rows the style shows.
    fn pins_from(&self) -> usize {
        self.lay.spots.iter().filter(|(s, _)| s.group == Group::Centre).count().saturating_sub(self.lay.pins)
    }

    /// What it has said since it was last asked: what's typed and chosen, for
    /// the app; a side item's command, for wherever the island sends it.
    pub(crate) fn said(&mut self) -> Vec<Sent> {
        self.carry_out();
        std::mem::take(&mut self.said)
    }

    /// The rows found for `line`. Rows for what was typed before are left:
    /// the ones for what's there now are on their way.
    pub(crate) fn results(&mut self, line: &str, rows: Vec<Row>) {
        if line.is_empty() {
            self.idle_rows.clone_from(&rows);
        }
        if line != self.view.line || !self.is_open() {
            return;
        }
        let top_changed = self.view.rows.first() != rows.first();
        let before = self.flaps_now();
        self.view.rows = rows;
        self.reflap(before);
        if top_changed && !self.view.rows.is_empty() {
            self.answer(react::Event::TopHit);
        }
        self.refresh_rows();
        self.paint();
    }

    /// As it opens: anything typed before belongs to the last time it was
    /// open, and with nothing typed it shows what nothing typed showed last
    /// (and the side data it kept), so its first frame and its opening have
    /// the rows, tiles and pins in, not a hint that they come later.
    /// The pointer rests at `at` (the window's pixels) as it opens, if it's over it.
    pub(crate) fn rest_pointer(&mut self, at: Option<(i32, i32)>) {
        self.rested = at;
        self.pointer = at;
    }

    fn ready_to_open(&mut self) {
        START_KEYS.with(|k| k.borrow_mut().clear());
        START_GONE.with(|g| g.set(None));
        self.view.line.clear();
        self.input = Input::default();
        self.chosen.clear();
        self.close_menu();
        self.view.locked = false;
        self.view.focus_set = 0;
        self.view.rows.clone_from(&self.idle_rows);
        self.lit_at = None;
        self.refresh_rows();
    }

    /// The icons the rows want that haven't come: what each loads from.
    pub(crate) fn icons_wanted(&self) -> Vec<String> {
        let pins = self.view.side.data.pins.iter().filter_map(|p| p.icon.clone());
        self.view.rows.iter().filter_map(|r| r.icon.clone()).chain(pins).filter(|k| self.view.icons.get(k).is_none()).collect()
    }

    /// An icon came in: kept, and drawn, if a row wants it.
    pub(crate) fn icon(&mut self, key: &str, art: Option<Arc<super::Art>>) {
        let Some(art) = art else { return };
        let wanted = self.view.rows.iter().any(|r| r.icon.as_deref() == Some(key)) || self.view.side.data.pins.iter().any(|p| p.icon.as_deref() == Some(key));
        if wanted && self.view.icons.put(key, art) && self.is_open() {
            self.paint();
        }
    }

    /// New side data from the app.
    pub(crate) fn set_data(&mut self, data: StartData) {
        self.sent = data;
        self.refill();
    }

    /// Whether the sides want the weather (its section is on).
    pub(crate) fn wants_weather(&self) -> bool {
        self.sent.wants_weather()
    }

    /// What the island hears that the sides show too: what plays, and the weather.
    pub(crate) fn hear(&mut self, show: &super::Show) {
        match show {
            super::Show::Media(m) => self.media = m.clone().map(|m| super::NowPlaying { art: None, ..m }),
            super::Show::Weather(w) => self.weather = Some(w.clone()),
            _ => return,
        }
        self.refill();
    }

    fn refill(&mut self) {
        let mut data = self.sent.clone();
        data.fill(self.media.as_ref(), self.weather.as_ref());
        let notices = self.view.side.data.notices.len();
        let before = self.flaps_now();
        if self.view.side.take(data) {
            self.reflap(before);
            self.refresh_rows();
            if self.is_open() {
                self.restance();
                if self.view.side.data.notices.len() > notices {
                    self.answer(react::Event::Notice);
                }
            }
            // Something came to need you, or no longer does: the style says so.
            let needs = !self.view.side.data.needs.is_empty();
            if needs != self.needs && self.is_open() {
                self.alert_at = needs.then(Instant::now);
                if let Some(b) = self.sheet {
                    let cues = self.style().alert(needs, &b, &self.view, &self.lay);
                    self.moments.play(self.calm, cues);
                }
            }
            self.needs = needs;
            if self.is_open() {
                self.paint();
            }
        }
    }

    /// Its window, once it has one.
    pub(crate) fn hwnd(&self) -> Option<HWND> {
        self.hwnd
    }

    pub(crate) fn is_open(&self) -> bool {
        self.machine.stage() == Stage::Open
    }

    /// The screen it's open on.
    pub(crate) fn screen(&self) -> Option<isize> {
        self.is_open().then_some(self.screen)
    }

    /// When its power-on began, its first composed frame, once it has: the
    /// dock's gear turns from then, so it stops on the lock-on's frame.
    pub(crate) fn powered_at(&self) -> Option<Instant> {
        self.powered.filter(|_| self.is_open())
    }

    /// Life for show (the caret's blink, and each style's): only when
    /// lively, and resting on battery saver unless Settings keeps it going.
    /// The data ticks either way.
    fn idle_life(&self) -> bool {
        idle_life(self.calm, self.saver, self.lively_on_battery)
    }

    /// Something is moving, so frames are wanted.
    pub(crate) fn moving(&self) -> bool {
        let thrown = !(self.throw.0.settled() && self.throw.1.settled());
        self.boot.is_some() || self.machine.moving() || self.machine.stage() != Stage::Closed && (self.moments.moving() || thrown || self.ran_at.is_some())
    }

    /// Where the pointer throws the depth now, and whether its springs have landed.
    pub(crate) fn throw(&self) -> ((f32, f32), bool) {
        ((self.throw.0.value, self.throw.1.value), self.throw.0.settled() && self.throw.1.settled())
    }

    /// When it next needs a turn with nothing moving: the clock's next second
    /// while it's open, and letting its graphics go once it has been closed a while.
    pub(crate) fn wake_at(&self) -> Option<Instant> {
        let now = Instant::now();
        let release = self.closed_at.filter(|_| self.gfx.is_some()).map(|at| at + RELEASE_AFTER);
        let card = self.card_goes_at();
        // The card a cold open went without, once it has closed.
        let later = self.closed_at.filter(|_| self.card_later && !self.is_open()).map(|at| at + CARD_LATER);
        let tick = self.is_open().then(|| now + until_next_second());
        let blink = blink_turns(self.is_open() && self.idle_life(), self.typed_at, now);
        let idle = self.is_open().then(|| self.heard + self.close_after);
        // The next act, while life runs.
        let since = now.saturating_duration_since(self.opened_at).as_secs_f32();
        let act = self.conductor.wake(since, self.is_open() && self.idle_life(), self.has_acts).map(|s| self.opened_at + Duration::from_secs_f32(s.max(since)));
        // Getting ready for the first open, before anyone asks; and its
        // slices, an idle turn apart.
        let prepare = self.prepare_at.filter(|_| !self.is_open());
        let slice = (!self.is_open() && self.parts.letting().is_some()).then(|| now + Duration::from_millis(PREPARE_SLICE_MS));
        // The style's idle life, at its own pace, while it runs.
        let life = self.sheet.and_then(|b| self.style().idle_frame(&b)).filter(|_| self.is_open() && self.idle_life()).map(|every| now + Duration::from_secs_f32(every));
        // A flip's end (its leaves go back), and the VU needle's next reading:
        // both are looked at only while it's open.
        let flip = self.flips.iter().map(|f| f.2 + Duration::from_secs_f32(FLIP_MS / 1000.0 / feel().ms(1.0))).min().filter(|_| self.is_open());
        let vu = self.level.map(|(_, at)| at + LEVEL_EVERY).filter(|_| self.is_open());
        // A value locked on is let go after a pause.
        let pause = (self.is_open() && self.input.locked).then(|| self.heard + LOCK_PAUSE);
        [release, card, later, tick, blink, idle, life, act, prepare, slice, flip, vu, pause].into_iter().flatten().min()
    }

    /// Draws in `theme` from now on.
    pub(crate) fn set_theme(&mut self, theme: &Arc<Theme>, calm: bool) {
        self.calm = calm;
        self.view.lively = self.idle_life();
        if !Arc::ptr_eq(&self.theme, theme) {
            self.theme = theme.clone();
            if let Some(g) = self.gfx.as_mut() {
                g.set_theme(theme.clone());
            }
            if self.is_open() {
                self.paint();
            }
        }
    }

    /// The pointer is on the dock's Start: the graphics card gets ready, so
    /// the open that's likely to follow finds it there.
    pub(crate) fn warm(&mut self) {
        self.card_arrived();
        self.warmed_at = Some(Instant::now());
        if self.card.is_none() && self.card_due.is_none() && start_device(self.calm, self.card_failed) == Device::Card {
            self.card_due = Some(CardDue::start());
        }
    }

    /// When the graphics card goes: a while after Start closed, or after the
    /// pointer last asked for it and no open followed.
    fn card_goes_at(&self) -> Option<Instant> {
        if self.card.is_none() || self.is_open() {
            return None;
        }
        self.closed_at.max(self.warmed_at).map(|at| at + CARD_AFTER)
    }

    /// Takes up the graphics card if its device has been made since.
    fn card_arrived(&mut self) {
        let Some(arrived) = self.card_due.as_ref().and_then(CardDue::take) else { return };
        self.card_due = None;
        match arrived {
            Ok(card) => self.card = Some(card),
            Err(e) => {
                crate::log::warn(format!("Start falls back to software, no graphics card: {e}"));
                self.card_failed = true;
            }
        }
    }

    /// The card to draw this open on: only one that's ready. A cold open (the
    /// dial's, or a click with no hover first) never waits the 50 to 150 ms a
    /// card takes to start: it draws on the shared renderer, which only ever
    /// draws the parts (the compositor moves them either way). The card is made
    /// for the next open once this one has closed, not meanwhile: made during
    /// the power-on, it stalled it ([`CARD_LATER`]).
    fn card_for_open(&mut self) -> Option<&Card> {
        self.card_arrived();
        if self.card.is_none() && self.card_due.is_none() && start_device(self.calm, self.card_failed) == Device::Card {
            self.card_later = true;
        }
        self.wanted_card()
    }

    /// The graphics card, when the feel wants it and it can be had.
    fn wanted_card(&self) -> Option<&Card> {
        self.card.as_ref().filter(|_| start_device(self.calm, self.card_failed) == Device::Card)
    }

    /// Gets ready for its first open `after` from now, before anyone asks.
    pub(crate) fn prepare_after(&mut self, after: Duration) {
        self.prepare_at = Some(Instant::now() + after);
    }

    /// Whether it's time to get ready (see [`Start::prepare`]).
    pub(crate) fn prepare_due(&self, now: Instant) -> bool {
        self.prepare_at.is_some_and(|at| now >= at) && !self.is_open()
    }

    /// Gets ready for an open on `screen` as `ask` would make it, without
    /// showing anything: its window made (hidden), its graphics on the card
    /// once the card is made (the shared renderer in Calm), and every part
    /// drawn. The first open then finds its pictures waiting, as an open
    /// after a hover does, not the cold path a dial press took. Kept as if
    /// just closed, so the release timers let it go as they let any go.
    /// False while the card is still being made: asked again shortly.
    pub(crate) fn prepare(&mut self, screen: isize, ask: Ask) -> bool {
        if self.is_open() {
            return false;
        }
        if crate::fullscreen::busy() {
            // Looked at again in a while: due at once, it would never sleep.
            self.prepare_at = Some(Instant::now() + PREPARE_AFTER);
            return false;
        }
        self.set_theme(ask.theme, ask.calm);
        self.warm();
        if self.card_due.is_some() {
            self.prepare_at = Some(Instant::now() + Duration::from_millis(100));
            return false;
        }
        self.prepare_at = None;
        let p = super::place::screen_dock_place(screen, ask.ui);
        let scale = p.scale;
        let area = Rect::new(p.x as f32 / scale, p.top as f32 / scale, p.w as f32 / scale, p.tall);
        // Fitted to what it holds now: its window is made this size.
        let b = self.style().fit(&sheet_box_at(area, scale, ask.dock.map(|(r, _)| r), self.theme.island_form, self.aim), &self.view);
        if self.hwnd.is_none() {
            match start_window(w!("NightSky-start")) {
                Ok(hwnd) => {
                    style::deck::wake_on_plans(hwnd.0 as isize);
                    self.hwnd = Some(hwnd);
                }
                Err(e) => {
                    crate::log::warn(format!("Start's window unavailable: {e}"));
                    return true;
                }
            }
        }
        let Some(hwnd) = self.hwnd else { return true };
        let (_, _, w, h) = window_rect(&b);
        if !self.ready(hwnd, w, h, scale) {
            return true;
        }
        self.make_stage();
        self.ready_to_open();
        (self.view.clock, self.view.seconds, self.view.date) = clock_now();
        self.view.lively = self.idle_life();
        // Drawn as the open's first frame will show it: Lively, its lamps out
        // until the lock-on, so the open draws none of them again.
        self.view.boot = if self.calm { Boot::Rest } else { Boot::Opening(0) };
        let lay = self.style().layout(&b, &self.view);
        self.make_beams(&b);
        if self.parts_for != Some(b) {
            self.parts.clear();
            self.parts_for = Some(b);
        }
        // In slices, never all at once: the line's module now, then one
        // module each idle turn after (`prepare_slice`), then the machine.
        // An open that comes meanwhile lets the rest in as it always does.
        let (first, later) = if self.calm { (None, Vec::new()) } else { first_modules(&self.style().modules(&b, &self.view, &lay), &b, boot::band(&lay, &self.view)) };
        self.parts.let_in(first);
        self.later = later;
        if let Some(g) = self.gfx.as_ref() {
            draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &lay);
        }
        self.closed_at = Some(Instant::now());
        true
    }

    /// Getting ready, a slice at a time: while closed, the next module of
    /// the sheet made ready (or, the modules all in, the rest: the machine).
    fn prepare_slice(&mut self) {
        if self.is_open() {
            return;
        }
        let Some(mut so_far) = self.parts.letting().map(<[ModId]>::to_vec) else { return };
        if self.later.is_empty() {
            self.parts.let_in(None);
        } else {
            so_far.push(self.later.remove(0));
            self.parts.let_in(Some(so_far));
        }
        if let (Some(g), Some(b)) = (self.gfx.as_ref(), self.parts_for) {
            let lay = self.style().layout(&b, &self.view);
            draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &lay);
        }
    }

    /// The graphics card: there, being made, to be made once closed.
    #[cfg(test)]
    pub(crate) fn card_state(&self) -> (bool, bool, bool) {
        (self.card.is_some(), self.card_due.is_some(), self.card_later)
    }

    /// Still getting ready, a slice at a time.
    #[cfg(test)]
    pub(crate) fn preparing(&self) -> bool {
        !self.is_open() && self.parts.letting().is_some()
    }

    /// Opens on `screen`, standing on its dock.
    pub(crate) fn open(&mut self, screen: isize, ask: Ask) {
        // When it was asked for: the first composed frame is counted from here.
        let asked = super::gfx::counter_now();
        if crate::fullscreen::busy() {
            return;
        }
        if self.is_open() && screen == self.screen {
            return;
        }
        if self.is_open() {
            // Asked for on another screen: it goes from this one at once.
            self.close_now(Leave::Away);
        }
        self.set_theme(ask.theme, ask.calm);
        let p = super::place::screen_dock_place(screen, ask.ui);
        let scale = p.scale;
        let area = Rect::new(p.x as f32 / scale, p.top as f32 / scale, p.w as f32 / scale, p.tall);
        // Fitted to what it holds now: its window is made this size.
        let b = self.style().fit(&sheet_box_at(area, scale, ask.dock.map(|(r, _)| r), self.theme.island_form, self.aim), &self.view);
        if self.hwnd.is_none() {
            match start_window(w!("NightSky-start")) {
                Ok(hwnd) => {
                    style::deck::wake_on_plans(hwnd.0 as isize);
                    self.hwnd = Some(hwnd);
                }
                Err(e) => {
                    crate::log::warn(format!("Start's window unavailable: {e}"));
                    return;
                }
            }
        }
        let Some(hwnd) = self.hwnd else { return };
        let (x, y, w, h) = window_rect(&b);
        if !self.ready(hwnd, w, h, scale) {
            return;
        }
        self.screen = screen;
        self.sheet = Some(b);
        self.closed_at = None;
        self.ready_to_open();
        self.make_beams(&b);
        self.band = boot::band(&self.lay, &self.view);
        (self.view.clock, self.view.seconds, self.view.date) = clock_now();
        self.machine.open(self.calm);
        self.moments.open(self.calm, self.style().open(&b, &self.view, &self.lay));
        // Lively, the first frame draws only what the boot shows at once (the
        // line's module); the rest, one module a frame, before its turn.
        let (first, later) = if self.calm { (None, Vec::new()) } else { first_modules(&self.style().modules(&b, &self.view, &self.lay), &b, self.band) };
        self.parts.let_in(first);
        self.later = later;
        self.opened_at = Instant::now();
        self.conductor = conductor::Conductor::new();
        self.has_acts = !self.style().acts(&b, &self.view, &self.lay).is_empty();
        #[cfg(test)]
        self.played.clear();
        // Each open starts with the depth at rest, until the pointer moves.
        self.throw.0.snap(0.0);
        self.throw.1.snap(0.0);
        self.alert_at = None;
        self.needs = !self.view.side.data.needs.is_empty();
        self.typed_at = Instant::now();
        self.heard = self.typed_at;
        self.close_after = ask.close_after;
        self.lively_on_battery = ask.lively_on_battery;
        self.saver = nightsky_win::power::saver_on();
        self.view.lively = self.idle_life();
        self.view.resting = false;
        self.view.still = false;
        self.flips.clear();
        self.ran_at = None;
        self.run_leave = None;
        self.view.run = None;
        self.view.act = None;
        self.view.flips.clear();
        // Ignition: the drive spins up three teeth (the dock's plate gear
        // with it), and the boot's machine stands at its start.
        self.view.shaft += 3;
        self.view.boot = if ask.calm { Boot::Rest } else { Boot::Opening(0) };
        self.closing_at = None;
        self.saver = nightsky_win::power::saver_on();
        // Where the pointer rests over the window as it appears: Windows will
        // say it moved there, and it didn't.
        let rested = super::place::cursor().map(|(cx, cy)| (cx - x, cy - y)).filter(|&(px, py)| px >= 0 && py >= 0 && px < w as i32 && py < h as i32);
        self.rest_pointer(rested);
        #[cfg(test)]
        let quiet = NO_KEYBOARD.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let quiet = false;
        self.before = nightsky_win::window::front().filter(|&w| w != hwnd.0 as isize && !quiet);
        show_window(hwnd, x, y, w as i32, h as i32);
        // It takes the keyboard (shown at the top just now, that's all there
        // is to do) while its first frame is drawn. The switch waits on the
        // thread of the window in front, 6 to 27 ms with a busy one: done
        // here, the first frame waited too. Keys go to the window in front
        // until the switch, as they did while this thread waited on it.
        // Windows may refuse: then it opens anyway, and a click on it takes it.
        self.view.refused = quiet;
        if !quiet {
            self.hand_over(hwnd);
        }
        // The stage, in the same composed frame.
        self.raise_stage(&p, hwnd);
        self.paint();
        // The rise and the boot wait for the compositor's first frame of it:
        // one finished after what's composed now, aimed after the commit.
        let (base, committed) = (super::gfx::composed(), super::gfx::counter_now());
        self.committed_qpc = committed;
        self.boot = (!self.calm).then(|| (base, Instant::now()));
        self.first_frame = None;
        // Calm waits for no frame: on at once.
        self.powered = self.calm.then(Instant::now);
        self.opened_qpc = asked;
        // The foot tucks behind the dock: the dock goes back over it.
        if let Some((_, Some(dock))) = ask.dock {
            raise(dock);
        }
    }

    /// Graphics at this size and scale on the device the feel wants, made if
    /// there are none: the card while it moves, once it's ready, and the
    /// shared renderer when calm, before the card is ready, or when it can't be had.
    fn ready(&mut self, hwnd: HWND, w: u32, h: u32, scale: f32) -> bool {
        let on_card = self.card_for_open().is_some();
        if let Some(g) = self.gfx.as_mut() {
            let here = self.card.as_ref().is_some_and(|c| g.on_card(c));
            if here == on_card && g.resize(w, h, scale).is_ok() {
                return true;
            }
            self.drop_graphics();
        }
        let made = match Gfx::for_parts(hwnd, w, h, scale, self.wanted_card()) {
            Err(e) if on_card => {
                crate::log::warn(format!("Start falls back to software: {e}"));
                self.card_failed = true;
                self.card = None;
                Gfx::for_parts(hwnd, w, h, scale, None)
            }
            made => made,
        };
        match made {
            Ok(mut g) => {
                g.set_theme(self.theme.clone());
                self.gfx = Some(g);
                true
            }
            Err(e) => {
                crate::log::warn(format!("Start's graphics unavailable: {e}"));
                false
            }
        }
    }

    fn drop_graphics(&mut self) {
        self.beams = None;
        self.parts.clear();
        self.parts_for = None;
        self.gfx = None;
    }

    /// Closes: it sinks back into the dock.
    pub(crate) fn close(&mut self, leave: Leave) {
        // While a Run plays, the close waits for its moment.
        if self.run_ms(Instant::now()).is_some_and(|ms| ms < self.run_close_ms()) && self.is_open() {
            self.run_leave = Some(leave);
            return;
        }
        if self.is_open() {
            self.hand_back(leave);
            let from = self.veil_now();
            self.machine.close(self.calm);
            self.veil = Veil { ms: 0.0, closing: true, from };
            self.closing_at = Some(Instant::now());
            self.boot_moved();
            if let Some(b) = self.sheet {
                let cues = self.style().close(&b, &self.view, &self.lay);
                self.moments.close(self.calm, cues);
            }
            if self.machine.stage() == Stage::Closed {
                self.gone();
            }
        }
    }

    /// Gone at once, with nothing to watch: its screen changed, or another
    /// screen asked for it.
    pub(crate) fn close_now(&mut self, leave: Leave) {
        if self.machine.stage() != Stage::Closed {
            self.hand_back(leave);
            self.machine = Machine::new();
            self.gone();
        }
    }

    /// Asks for the keyboard, on the handover's own thread. Shut before
    /// the switch is done, Start gives it back where it was, as a close does.
    fn hand_over(&mut self, hwnd: HWND) {
        self.opens += 1;
        let (open, told, before, window) = (self.opens, Arc::clone(&self.handover), self.before, hwnd.0 as isize);
        if let Ok(mut h) = told.lock() {
            *h = Handover { open, taken: None };
        }
        nightsky_win::focus::take_forward_soon(window, move |taken| {
            let shut = match told.lock() {
                Ok(mut h) if h.open == open => {
                    h.taken = Some(taken);
                    false
                }
                Ok(h) => h.open == 0,
                Err(_) => false,
            };
            if let (true, Some(before)) = (shut, before) {
                if nightsky_win::window::front() == Some(window) {
                    nightsky_win::focus::bring_forward(before);
                }
            }
        });
    }

    /// How this open's handover went, once it's done: told once.
    fn handover_done(&self) -> Option<bool> {
        let mut h = self.handover.lock().ok()?;
        if h.open == self.opens { h.taken.take() } else { None }
    }

    /// The keyboard goes back where it was, unless it has gone somewhere else since.
    fn hand_back(&mut self, leave: Leave) {
        self.said.push(Sent::Start(StartCommand::Closed));
        // A handover still on its way finds Start shut, and gives it back itself.
        if let Ok(mut h) = self.handover.lock() {
            h.open = 0;
        }
        let before = self.before.take();
        if let (Leave::Back, Some(before)) = (leave, before) {
            if self.hwnd.is_some() && front() == self.hwnd {
                nightsky_win::focus::bring_forward(before);
            }
        }
    }

    fn gone(&mut self) {
        if let Some(hwnd) = self.hwnd {
            hide_window(hwnd);
        }
        if let Some(b) = self.backdrop.as_mut() {
            b.hide();
        }
        // Cut off halfway: nothing reads or ends these until the next open.
        self.flips.clear();
        self.view.flips.clear();
        self.meter = None;
        self.level = None;
        self.closed_at = Some(Instant::now());
    }

    /// Its graphics went bad (the device was lost): it comes down, and makes
    /// new ones when it's next opened.
    pub(crate) fn lose(&mut self) {
        self.close_now(Leave::Back);
        self.drop_graphics();
        self.card = None;
        self.card_due = None;
        self.card_failed = false;
    }

    /// Takes what its window heard and keeps its graphics only while they're
    /// wanted; true when that changed what's on screen.
    pub(crate) fn turn(&mut self, now: Instant) -> bool {
        let mut fresh = false;
        // Getting ready, one slice an idle turn.
        self.prepare_slice();
        // A slow plan (the drive trains) made off the way to a frame: drawn
        // now, open or only ready, so the machine shows from then on.
        let made = style::deck::plans_made();
        if made != self.plans_seen {
            self.plans_seen = made;
            if let (Some(g), Some(b)) = (self.gfx.as_ref(), self.sheet.or(self.parts_for)) {
                self.lay = self.style().layout(&b, &self.view);
                fresh |= draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
                if self.is_open() {
                    self.place();
                }
            }
        }
        // A card made meanwhile is kept for the next open.
        self.card_arrived();
        if let Some(gone) = START_GONE.with(|g| g.take()) {
            match gone {
                StartGone::Dpi => self.close_now(Leave::Back),
                StartGone::Inactive(_) => self.close(Leave::Away),
                StartGone::Asked => self.close(Leave::Back),
            }
            fresh = true;
        }
        for key in START_KEYS.with(|k| std::mem::take(&mut *k.borrow_mut())) {
            fresh |= self.key(key);
        }
        // A pause lets go of a value locked on: what it was set to stands.
        if self.is_open() && self.input.locked && now.saturating_duration_since(self.heard) >= LOCK_PAUSE {
            self.input.let_go();
            self.view.locked = false;
            fresh = true;
        }
        // Left alone, it goes, and lets the dial go with it.
        if self.is_open() && now.saturating_duration_since(self.heard) >= self.close_after {
            self.close(Leave::Back);
            fresh = true;
        }
        if self.is_open() {
            self.conduct(now);
            // Flips that are done hand their leaves back; the VU needle reads
            // the music on twos. Either moves what's shown.
            let flipped = self.flips_done();
            if self.read_level() || flipped {
                self.place();
            }
            // The handover says how it went; refused the keyboard, Start
            // has it once it's clicked.
            if let Some(taken) = self.handover_done() {
                let refused = !taken && front() != self.hwnd;
                fresh |= refused != self.view.refused;
                self.view.refused = refused;
            }
            if self.view.refused && front() == self.hwnd {
                self.view.refused = false;
            }
            let (clock, seconds, date) = clock_now();
            if seconds != self.view.seconds || clock != self.view.clock {
                let before = self.flaps_now();
                (self.view.clock, self.view.seconds, self.view.date) = (clock, seconds, date);
                self.reflap(before);
                // Battery saver is looked at with the clock, once a second;
                // so is the minute untouched that rests the crawl.
                self.saver = nightsky_win::power::saver_on();
                self.view.lively = self.idle_life();
                self.view.resting = self.conductor.tired(now.saturating_duration_since(self.opened_at).as_secs_f32());
                self.view.still = self.conductor.done(now.saturating_duration_since(self.opened_at).as_secs_f32());
            }
            fresh |= self.paint();
        }
        let closed_for = self.closed_at.map(|at| now.duration_since(at));
        if self.card_later && !self.is_open() && closed_for.is_some_and(|t| t >= CARD_LATER) {
            self.card_later = false;
            self.warm();
        }
        if closed_for.is_some_and(|t| t >= RELEASE_AFTER) && self.gfx.is_some() {
            self.drop_graphics();
        }
        if self.gfx.is_none() && self.card_goes_at().is_some_and(|at| now >= at) {
            if let Some(card) = self.card.take() {
                card.trim();
            }
        }
        fresh
    }

    /// The conductor's turn: an act starts if one is due, while life runs
    /// and the sheet stands open.
    fn conduct(&mut self, now: Instant) {
        let Some(b) = self.sheet else { return };
        let t = now.saturating_duration_since(self.opened_at).as_secs_f32();
        let lively = self.idle_life() && self.machine.stage() == Stage::Open;
        // An act that lent parts is over: they go back.
        if self.view.act.is_some() && !self.conductor.playing(t) {
            self.view.act = None;
            self.redraw();
        }
        if self.conductor.wake(t, lively, self.has_acts).is_none_or(|due| due > t) {
            return;
        }
        let acts = self.style().acts(&b, &self.view, &self.lay);
        if let Some(i) = self.conductor.tick(t, &acts, lively, 1.0 / feel().ms(1.0)) {
            self.play_act(&acts[i]);
            #[cfg(test)]
            self.played.push((t, i));
        }
    }

    /// An act starts: its parts are lent and drawn, then it plays; the
    /// tooth turns the shaft as a dial click does, without the reticle.
    pub(crate) fn play_act(&mut self, act: &conductor::Act) {
        if act.lends.is_some() {
            self.view.act = act.lends;
            self.redraw();
        }
        if act.shaft != 0 {
            self.click(act.shaft);
        } else {
            self.moments.play_within(self.calm, act.cues.clone(), feel().real(act.ms));
        }
    }

    /// The sheet drawn again for the view as it stands: only what changed.
    fn redraw(&mut self) {
        if let (Some(g), Some(b)) = (self.gfx.as_ref(), self.sheet) {
            draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
        }
    }

    /// Input was heard: no act starts for a while.
    pub(crate) fn hush(&mut self) {
        self.heard = Instant::now();
        self.conductor.heard(self.heard.saturating_duration_since(self.opened_at).as_secs_f32());
        // Touched again: the crawl runs on, and the rings.
        self.view.resting = false;
        self.view.still = false;
    }

    /// A key or the pointer, as it reached the window; true when the sheet changed.
    fn key(&mut self, key: StartKey) -> bool {
        if !self.is_open() {
            return false;
        }
        // Windows saying the pointer is where it already was (where it rested
        // as Start opened, or last moved to) isn't input.
        let unmoved = matches!(key, StartKey::Pointer { x, y } if self.pointer == Some((x, y)));
        if let StartKey::Pointer { x, y } = key {
            self.pointer = Some((x, y));
        }
        if !unmoved {
            self.hush();
        }
        if let Some(changed) = self.menu_heard(Some(key), None) {
            return changed;
        }
        let did = match key {
            // Only once it has really moved: where it rested as Start opened lights nothing.
            StartKey::Pointer { x, y } if self.rested == Some((x, y)) => Did::Nothing,
            StartKey::Pointer { x, y } => {
                self.rested = None;
                self.aim(x, y);
                self.input.hover(self.point(x, y), &self.rows)
            }
            StartKey::Press { x, y, right } => self.input.click(self.point(x, y), right, &self.rows),
            StartKey::Wheel { x, y, delta } => self.input.wheel(self.point(x, y), i32::from(delta), &self.rows),
            // Alt+1 to 8: the dock's pins, shown or not.
            StartKey::Alt(vk) => match self.view.side.data.pins.get(usize::from(vk.wrapping_sub(0x31))).filter(|_| (0x31..=0x38).contains(&vk)) {
                Some(pin) => {
                    self.said.push(Sent::Start(StartCommand::Pin(pin.key.clone())));
                    return false;
                }
                None => Did::Nothing,
            },
            key => {
                self.typed_at = self.heard;
                self.path_key(key).unwrap_or_else(|| self.input.key(key, &self.rows))
            }
        };
        // An arrow that steps the highlight steps the machine one tooth.
        if let (StartKey::Down { vk, ctrl: false, .. }, Did::Moved) = (key, did) {
            match vk {
                input::vk::DOWN | input::vk::RIGHT => self.click(1),
                input::vk::UP | input::vk::LEFT => self.click(-1),
                _ => {}
            }
        }
        self.did(did)
    }

    /// The two keys that work differently on a typed path: Tab goes into the
    /// folder highlighted, and Ctrl+Backspace goes back to the one it's in.
    fn path_key(&mut self, key: StartKey) -> Option<Did> {
        let (dir, _) = paths::typed_here(&self.input.line)?;
        let to = match key {
            StartKey::Char('\u{7f}') => paths::back(&self.input.line)?,
            StartKey::Down { vk: input::vk::TAB, ctrl: false, shift: false } if self.input.spot.group == input::Group::Centre => {
                let row = self.view.rows.get(self.input.spot.at).filter(|r| r.kind == nightsky_search::Kind::Folder);
                let into = row.and_then(|r| r.icon.as_deref()).filter(|p| *p != dir)?;
                format!("{}\\", into.trim_end_matches('\\'))
            }
            _ => return None,
        };
        Some(self.input.set(to))
    }

    /// The dial or an arrow stepped the highlight: the shaft turns one tooth
    /// that way (`dir` +1 on, −1 back) and the style's machine follows. In
    /// Calm the highlight jumps and nothing turns.
    fn click(&mut self, dir: i32) {
        self.view.shaft += dir;
        self.clicked_at = Some(Instant::now());
        if let Some(b) = self.sheet {
            let cues = self.style().click(dir, &b, &self.view, &self.lay);
            self.moments.play_within(self.calm, cues, step_ms());
        }
        if self.style().shaft_draws() {
            self.redraw();
        }
    }

    /// The teeth the machine's shaft has turned: the dock's drive gear follows it.
    pub(crate) fn shaft(&self) -> i32 {
        self.view.shaft
    }

    /// The dial, while it drives Start; true when the sheet changed.
    pub(crate) fn nav(&mut self, nav: Nav) -> bool {
        if !self.is_open() {
            return false;
        }
        self.hush();
        if let Some(changed) = self.menu_heard(None, Some(nav)) {
            return changed;
        }
        let did = self.input.nav(nav, &self.rows);
        if let (Nav::Turn(right), Did::Moved) = (nav, did) {
            self.click(if right { 1 } else { -1 });
        }
        self.did(did)
    }

    /// Carries out what a key, the pointer or the dial came to; true when the sheet changed.
    fn did(&mut self, did: Did) -> bool {
        match did {
            Did::Nothing => false,
            Did::Typed => {
                // A key wins: the line's module lands at once, the rest boot on.
                if let Some(b) = self.sheet {
                    let mods = self.style().modules(&b, &self.view, &self.lay);
                    self.moments.settle(&boot::settles(&mods));
                }
                self.view.line.clone_from(&self.input.line);
                self.answer(react::Event::Typed);
                // The app finds what it now reads; until then the rows stay.
                self.said.push(Sent::Start(StartCommand::Query(self.view.line.clone())));
                self.lit_moved();
                true
            }
            Did::Moved => {
                self.view.locked = self.input.locked;
                self.lit_moved();
                true
            }
            Did::Close => {
                self.close(Leave::Back);
                true
            }
            // A press let go of a value: a focus length set starts.
            Did::Let(spot) => {
                self.view.locked = false;
                if let Some(SideAct::StartFocus(_)) = self.side_act(spot) {
                    self.said.push(Sent::Start(StartCommand::Focus(self.view.focus_minutes())));
                }
                true
            }
            Did::Adjust(spot, up) => {
                self.chosen.push(did);
                self.adjust(spot, up)
            }
            Did::Menu(spot) => {
                self.chosen.push(did);
                self.open_menu(spot)
            }
            Did::Run(spot, _) => {
                self.run(spot);
                self.chosen.push(did);
                false
            }
        }
    }

    /// The pointer at (`x`, `y`) in the window's pixels throws the sheet's depth
    /// toward it: its modules follow on HOVER springs. Not in Calm.
    fn aim(&mut self, x: i32, y: i32) {
        let Some(b) = self.sheet.as_ref() else { return };
        if self.calm {
            return;
        }
        let st = stand(b);
        let (sx, sy) = (x as f32 / b.scale - st.x, y as f32 / b.scale - st.y);
        let (hw, hh) = (b.sheet.w / 2.0, b.sheet.h / 2.0);
        self.throw.0.to(((sx - hw) / hw).clamp(-1.0, 1.0));
        self.throw.1.to(((sy - hh) / hh).clamp(-1.0, 1.0));
    }

    /// What's under the pointer at (`x`, `y`) in the window's pixels. The
    /// sheet stands in its window as `stand` says, narrowed about its middle
    /// while it rises.
    fn point(&self, x: i32, y: i32) -> Point {
        let Some(b) = self.sheet.as_ref() else { return Point::Outside };
        let st = stand(b);
        let half = b.sheet.w / 2.0;
        let sx = (x as f32 / b.scale - st.x - half) / st.wide.max(0.01) + half;
        let sy = y as f32 / b.scale - st.y;
        input::hit((b.sheet.w, b.sheet.h), self.lay.line, &self.row_rects, sx, sy)
    }

    /// Moves on by `dt` seconds and puts the sheet where it is now. While an
    /// open waits for its first composed frame nothing moves; once it's
    /// composed, everything catches up to it.
    pub(crate) fn step(&mut self, dt: f32) {
        if !self.moving() {
            return;
        }
        self.let_one_in();
        let dt = match self.boot {
            Some((base, since)) => match super::gfx::composed_after(base, self.committed_qpc) {
                Some(at) => {
                    self.boot = None;
                    self.first_frame = Some((at - self.opened_qpc) * 1000.0);
                    let late = (super::gfx::counter_now() - at).clamp(0.0, 0.1);
                    self.powered = Some(Instant::now().checked_sub(Duration::from_secs_f64(late)).unwrap_or_else(Instant::now));
                    late as f32
                }
                // Never waited on for long: some PCs may not say.
                None if since.elapsed() >= FIRST_FRAME_MOST => {
                    self.boot = None;
                    self.powered = Some(Instant::now());
                    dt
                }
                None => return,
            },
            None => dt,
        };
        // The hit-stop: for its first frames a Run holds every cue.
        let now = Instant::now();
        if self.run_ms(now).is_some_and(|ms| ms < HIT_STOP_MS) && !self.calm {
            self.place();
            return;
        }
        self.veil.ms += dt * 1000.0;
        self.machine.step(dt);
        self.moments.step(dt);
        self.throw.0.step(dt);
        self.throw.1.step(dt);
        self.run_moved(now);
        self.boot_moved();
        self.flips_done();
        self.read_level();
        self.place();
        if self.machine.stage() == Stage::Closed {
            self.gone();
        }
    }

    /// A row is run: where the style plays Run, the row's Run starts (its own
    /// picture leaves it out; a copy lent from the pool is thrown), and the
    /// close, when it's asked for, waits for its moment. Only the main screen's
    /// rows and pins, while Start is open and not closing.
    fn run(&mut self, spot: Spot) {
        let Some(b) = self.sheet else { return };
        if spot.group != Group::Centre || !self.is_open() || self.closing_at.is_some() || !self.style().runs() {
            return;
        }
        self.ran_at = Some(Instant::now());
        self.run_leave = None;
        self.view.run = Some(spot);
        if let Some(g) = self.gfx.as_ref() {
            draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
        }
    }

    /// Real milliseconds since the row was run, while its Run plays: Run's
    /// moments are real time in every feel so the close always
    /// begins within 300 ms.
    fn run_ms(&self, now: Instant) -> Option<f32> {
        self.ran_at.map(|at| now.saturating_duration_since(at).as_secs_f32() * 1000.0) // real time: Run
    }

    /// When a Run lets the close begin: after the throw, or in Calm after
    /// its one flash.
    fn run_close_ms(&self) -> f32 {
        if self.calm { RUN_FLASH_MS } else { RUN_CLOSE_MS }
    }

    /// The Run moves on: once its moment comes, the close it was asked for
    /// begins; if none was asked for by its end (Start stays open, as when a
    /// restart asks for Enter again), the row is put back.
    fn run_moved(&mut self, now: Instant) {
        let Some(ms) = self.run_ms(now) else { return };
        if ms >= self.run_close_ms() {
            if let Some(leave) = self.run_leave.take() {
                self.close(leave);
                return;
            }
        }
        if ms >= RUN_DONE_MS.max(self.run_close_ms()) && self.closing_at.is_none() {
            self.ran_at = None;
            self.view.run = None;
            if let (Some(g), Some(b)) = (self.gfx.as_ref(), self.sheet) {
                draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
            }
        }
    }

    /// What the read-outs show now.
    fn flaps_now(&self) -> Vec<(u8, String)> {
        self.sheet.map_or_else(Vec::new, |b| self.style().flaps(&b, &self.view))
    }

    /// The view changed what's shown, from `before`: each read-out whose value
    /// changed flips from it (a value that changes mid-flip flips again from
    /// the one shown, which is always the data), while Start is open and
    /// lively; in Calm the values swap in place.
    fn reflap(&mut self, before: Vec<(u8, String)>) {
        let Some(b) = self.sheet else { return };
        if self.calm || !self.is_open() {
            return;
        }
        let now = Instant::now();
        for (id, new) in self.flaps_now() {
            let Some((_, old)) = before.iter().find(|(k, _)| *k == id) else { continue };
            if *old == new {
                continue;
            }
            self.flips.retain(|f| f.0 != id);
            self.flips.push((id, old.clone(), now));
            let cues = self.style().flip(id, old, &b, &self.view, &self.lay);
            self.moments.play(self.calm, cues);
        }
        self.view.flips = self.flips.iter().map(|(id, old, _)| (*id, old.clone())).collect();
    }

    /// Flips that have run their course are done: their leaves go back to
    /// the pool. True when any went.
    fn flips_done(&mut self) -> bool {
        let before = self.flips.len();
        self.flips.retain(|f| feel().ms(f.2.elapsed().as_secs_f32() * 1000.0) < FLIP_MS);
        if self.flips.len() == before {
            return false;
        }
        self.view.flips = self.flips.iter().map(|(id, old, _)| (*id, old.clone())).collect();
        if let (Some(g), Some(b)) = (self.gfx.as_ref(), self.sheet) {
            draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
        }
        true
    }

    /// While music plays and Start is open and lively, the output's level,
    /// read on twos for the VU needle. True when it was read anew.
    fn read_level(&mut self) -> bool {
        let playing = self.is_open() && self.idle_life() && self.view.side.data.playing.as_ref().is_some_and(|p| p.playing);
        if !playing {
            self.meter = None;
            self.level = None;
            return false;
        }
        if self.level.is_some_and(|(_, at)| at.elapsed() < LEVEL_EVERY) {
            return false;
        }
        if self.meter.is_none() {
            self.meter = nightsky_win::audio::Meter::output();
        }
        let peak = self.meter.as_ref().and_then(nightsky_win::audio::Meter::peak);
        if peak.is_none() {
            self.meter = None;
        }
        self.level = Some((peak.unwrap_or(0.0), Instant::now()));
        true
    }

    /// Where the power-on or the power-off has got to, every frame (real
    /// ms): as it passes one of the style's marks, the sheet is drawn again
    /// for it (the lamps light at the lock-on, and go out as it closes).
    fn boot_moved(&mut self) {
        let real = |ms: f32| ms.min(f32::from(u16::MAX)) as u16;
        let boot = match self.machine.stage() {
            _ if self.calm => Boot::Rest,
            Stage::Sinking => Boot::Closing(real(self.machine.away_ms())),
            _ => match self.machine.on() {
                ms if ms < BOOT_MS => Boot::Opening(real(ms)),
                _ => Boot::Rest,
            },
        };
        if boot != self.view.boot {
            let marks = self.style().boot_marks();
            let moved = boot_phase(self.view.boot, marks) != boot_phase(boot, marks);
            self.view.boot = boot;
            if let (true, Some(g), Some(b)) = (moved, self.gfx.as_ref(), self.sheet) {
                draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
            }
        }
    }

    /// The next module waiting since the open is let in and drawn: one a frame,
    /// each before its boot reaches it; then every part is drawn as it comes.
    fn let_one_in(&mut self) {
        let Some(mut so_far) = self.parts.letting().map(<[ModId]>::to_vec) else { return };
        if self.later.is_empty() {
            self.parts.let_in(None);
        } else {
            so_far.push(self.later.remove(0));
            self.parts.let_in(Some(so_far));
        }
        if let (Some(g), Some(b)) = (self.gfx.as_ref(), self.sheet) {
            draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
        }
    }

    /// Draws again the parts whose content changed; true when any did.
    fn paint(&mut self) -> bool {
        let (Some(g), Some(b)) = (self.gfx.as_ref(), self.sheet) else { return false };
        if self.parts_for != Some(b) {
            self.parts.clear();
            self.parts_for = Some(b);
        }
        let drawn = draw_sheet(self.style(), &mut self.parts, g, &b, &self.view, &self.lay);
        // A value drawn anew lifts in, alone.
        if self.is_open() {
            let values = self.style().values();
            let changed: Vec<PartId> = self.parts.redrawn().iter().copied().filter(|id| values.contains(id)).collect();
            for id in changed {
                self.answer(react::Event::Value(id));
            }
        }
        self.place();
        drawn
    }

    /// Puts the sheet where it stands, and hands what moved to the compositor.
    fn place(&mut self) {
        let (Some(g), Some(b)) = (self.gfx.as_ref(), self.sheet.as_ref()) else { return };
        let s = g.scale;
        let st = stand(b);
        let now = Instant::now();
        let caret = caret_shown(self.idle_life(), self.typed_at, now);
        let mut looks = self.moments.looks(self.style(), b, &self.view, &self.parts, self.machine.stage() == Stage::Sinking, self.life(now), self.idle_life());
        let (throw, landed) = if self.calm { ((0.0, 0.0), true) } else { self.throw() };
        depth(&mut looks, self.style(), b, &self.view, &self.lay, &self.parts, throw, landed, s);
        put_looks(&mut self.parts, &looks, caret);
        let lit = self.machine.lit(self.calm, self.band, boot::line_y(&self.lay), boot::reach(b), s);
        // The lock-on's impact: the whole console a device pixel down.
        let drop = if !self.calm && self.machine.stage() == Stage::Open { boot::drop_px(self.machine.on()) } else { 0.0 };
        if let Some(glass) = g.glass.as_ref() {
            glass.sheet(st.x * s, st.y * s + drop, st.wide, st.sy, b.sheet.w * s / 2.0, 0.0, st.opacity);
            // Cut on the window's pixels: the sheet stands at its margin.
            glass.cut(lit.cut.map(|(t, z)| (((st.y + t) * s).round() - st.y * s, ((st.y + z) * s).round() - st.y * s)));
        }
        if let Some((sprites, _)) = self.beams.as_ref() {
            for (sprite, beam) in sprites.iter().zip(lit.beams) {
                let y = ((st.y + beam.y) * s - sprite.h as f32 / 2.0).round() - st.y * s;
                sprite.look(0.0, y, (beam.wide, 1.0), sprite.w as f32 / 2.0, sprite.h as f32 / 2.0, if beam.wide > 0.0 { beam.opacity } else { 0.0 }, (0.0, 0.0, 0.0, 0.0));
            }
        }
        self.parts.show(g.glass.as_ref(), s);
        g.commit();
        let veil = self.veil_now();
        if let Some(bd) = self.backdrop.as_mut().filter(|bd| bd.shown) {
            bd.fade(veil);
        }
    }
}

/// What a Lively open draws for its first frame, and the rest in the order
/// the power-on reveals them: the modules lit from the first frame (sharing
/// rows with `band`, the line's), then the others as the cut reaches them.
/// None for the whole sheet as one.
pub(crate) fn first_modules(mods: &[module::Module], b: &SheetBox, band: (f32, f32)) -> (Option<Vec<ModId>>, Vec<ModId>) {
    if module::whole(mods) {
        return (None, Vec::new());
    }
    let order = boot::order(b, band, mods);
    let first = order.iter().filter(|(d, _)| *d <= 0.0).map(|(_, m)| *m).collect();
    (Some(first), order.into_iter().filter(|(d, _)| *d > 0.0).map(|(_, m)| m).collect())
}

/// How the sheet stands in its window: just inside its margin, as drawn.
pub(crate) fn stand(b: &SheetBox) -> Stand {
    Stand { x: MARGIN, y: MARGIN, wide: 1.0, sy: 1.0, width: b.sheet.w, opacity: 1.0 }
}

/// Lays parallax over `looks`: the pointer's `throw`, rounded to whole pixels
/// at `scale` once `landed`; at no throw, only the leaders' resting cuts.
#[allow(clippy::too_many_arguments)]
pub(crate) fn depth(looks: &mut HashMap<PartId, Look>, style: &dyn Style, b: &SheetBox, view: &View, lay: &Layout, parts: &Parts, throw: (f32, f32), landed: bool, scale: f32) {
    let mods = parts.held_modules();
    if mods.is_empty() {
        return;
    }
    for (id, l) in parallax::looks(&mods, &style.rig(b, view, lay), throw, landed, scale, !super::motion::calm()) {
        let at = looks.entry(id).or_default();
        *at = at.then(l);
    }
}

/// Gives every part and module its look this frame: what the moments say,
/// else as drawn; the caret hidden while it blinks off.
pub(crate) fn put_looks(parts: &mut Parts, looks: &HashMap<PartId, Look>, caret: bool) {
    let ids: Vec<PartId> = parts.ids().chain(parts.modules().map(PartId::Module)).collect();
    let mods = parts.held_modules();
    for id in ids {
        // A tracer, or a part of an act, shows only while it runs.
        let rest = if conductor::shows_only_in_acts(id) { Look::faded(0.0) } else { Look::default() };
        let mut look = looks.get(&id).copied().unwrap_or(rest);
        if id == PartId::Caret && !caret {
            look.opacity = 0.0;
        }
        // A part riding a module in front takes the module's look over its own.
        if let (Some(m), Some(at)) = (mods.iter().find(|m| m.riders.contains(&id)), parts.at(id)) {
            look = riding(look, at, m, looks.get(&PartId::Module(m.id)).copied().unwrap_or_default());
        }
        parts.look(id, look);
    }
}

/// The look of a part standing at `at` with its own `look`, carried by
/// module `m` with `module`'s look on it, as if it were in the module's
/// group: its middle goes where the module takes it (turned with its lean),
/// and it scales and fades with it.
pub(crate) fn riding(look: Look, at: Rect, m: &module::Module, module: Look) -> Look {
    let rect = m.rect;
    let (cx, cy) = (at.x + at.w / 2.0 + look.dx, at.y + at.h / 2.0 + look.dy);
    let lean = if m.lean == 0.0 { 0.0 } else { m.lean + module.lean };
    let (cx, cy) = if lean == 0.0 { (cx, cy) } else { module::lean_mat(rect, lean, 1.0).apply(cx, cy) };
    let (mx, my) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let (sx, sy) = (module.scale, module.scale * module.sy);
    let (x, y) = (mx + (cx - mx) * sx + module.dx, my + (cy - my) * sy + module.dy);
    Look {
        dx: x - (at.x + at.w / 2.0),
        dy: y - (at.y + at.h / 2.0),
        scale: look.scale * module.scale,
        sy: look.sy * module.sy,
        opacity: look.opacity * module.opacity,
        clip: look.clip,
        lean: 0.0,
        turn: look.turn,
    }
}

/// The sheet `at` ms into opening (none: at rest), as a frame then shows it:
/// how far up it is, and each part's look. Stepped as the screen steps it, in
/// the feel set now.
#[allow(clippy::too_many_arguments)]
pub(crate) fn moment(style: &dyn Style, b: &SheetBox, view: &View, lay: &Layout, parts: &Parts, calm: bool, lively: bool, at: Option<f32>) -> (f32, HashMap<PartId, Look>) {
    let mut m = Machine::new();
    let mut moments = Moments::default();
    m.open(calm);
    moments.open(calm, style.open(b, view, lay));
    let ms = at.unwrap_or(4000.0);
    let frames = (ms * 120.0 / 1000.0).round() as u32;
    for _ in 0..frames {
        m.step(1.0 / 120.0);
        moments.step(1.0 / 120.0);
    }
    let life = Life { open: feel().ms(if at.is_some() { ms } else { 0.0 }) / 1000.0, alert: None, click: None, level: None, run: None };
    let mut looks = moments.looks(style, b, view, parts, false, life, lively);
    depth(&mut looks, style, b, view, lay, parts, (0.0, 0.0), true, b.scale);
    (m.up(), looks)
}

/// Whether idle life runs: never when calm; on battery saver only when
/// `[start] lively_on_battery` asks for it.
pub(crate) fn idle_life(calm: bool, saver: bool, lively_on_battery: bool) -> bool {
    !calm && (!saver || lively_on_battery)
}

/// Whether the caret shows now: steady while idle life rests (calm, or
/// battery saver), else blinking from the last key or the open, shown first.
pub(crate) fn caret_shown(idle: bool, since: Instant, now: Instant) -> bool {
    !idle || ((now.duration_since(since).as_millis() as f32 / CARET_MS) as u64).is_multiple_of(2)
}

/// When the caret next turns on or off; never while idle life rests, so a
/// calm sheet wakes only for the clock.
pub(crate) fn blink_turns(idle: bool, since: Instant, now: Instant) -> Option<Instant> {
    idle.then(|| {
        let gone = now.duration_since(since).as_millis() as f32;
        since + Duration::from_millis((((gone / CARET_MS).floor() + 1.0) * CARET_MS) as u64)
    })
}

#[cfg(test)]
thread_local! {
    /// Whether `draw_sheet` draws as one batch: a test draws part by part to compare.
    pub(crate) static BATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Sets every part of the sheet for `view` in `style`, drawing only those
/// whose share of it changed; true when any was drawn. A style without
/// modules of its own is the whole sheet, its slab (the body) drawn first; a
/// style with modules has none, and each module holds its own parts.
pub(crate) fn draw_sheet(style: &dyn Style, parts: &mut Parts, g: &Gfx, b: &SheetBox, view: &View, lay: &Layout) -> bool {
    let mods = style.modules(b, view, lay);
    let tk = &g.theme;
    parts.hold(&mods, super::kit::surface(g, tk.island_material, tk.island_solid, tk.island_strength).blurred);
    parts.begin();
    // Drawn as one: a cold sheet's forty parts in one go to the card.
    #[cfg(test)]
    let batching = BATCH.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let batching = true;
    if batching {
        g.batch();
    }
    let drawn = if module::whole(&mods) {
        let k = body::box_key(g, b);
        let (w, h) = body::body_size(b);
        parts.set(g, PartId::Body, Rect::new(0.0, 0.0, w, h), key_of(&k), |g| body::body(g, b))
    } else {
        // Each module's shadow, and what lands on each from those in front;
        // and the rig that carries them.
        tier::landed(parts, g, b, &mods);
        let rig = style.rig(b, view, lay);
        tier::shadows(parts, g, b, &mods) | tier::glows(parts, g, b, &mods) | rig::draw(parts, g, b, &rig, &mods)
    };
    let drawn = style.draw(parts, g, b, view, lay) | drawn;
    // The menu, over everything.
    let item = view.menu.as_ref().and_then(|m| lay.at(m.spot));
    let drawn = menu::draw(parts, g, b, view, item) | drawn;
    if let Err(e) = g.batch_end() {
        // What it drew can't be trusted: all of it drawn again next time.
        crate::log::warn(format!("Start's parts couldn't be drawn: {e}"));
        parts.clear();
        return true;
    }
    parts.end();
    drawn
}

/// The screen as a preview shows it, without the dock: a plain backdrop and
/// Start's window `at` ms into opening (none: at rest), cut at its own edges
/// as the window cuts it, for a screen `screen` DIPs across, drawn into `off`
/// in `style`, in the feel set now.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render(off: &mut Offscreen, style: &dyn Style, b: &SheetBox, screen: Rect, view: &View, at: Option<f32>, caret: bool, backdrop: u32) -> windows::core::Result<Vec<u8>> {
    // A frame of the boot draws what the boot has then (what a style lends through it).
    let booting = View { boot: at.filter(|_| !super::motion::calm()).map_or(Boot::Rest, |ms| boot_at(ms, false)), ..view.clone() };
    let view = &booting;
    let lay = style.layout(b, view);
    let mut parts = Parts::default();
    draw_sheet(style, &mut parts, off.gfx(), b, view, &lay);
    // The loops as they stand that far in.
    parts.set_clock(at.unwrap_or(0.0) / 1000.0);
    let calm = super::motion::calm();
    let (_, looks) = moment(style, b, view, &lay, &parts, calm, !calm, at);
    put_looks(&mut parts, &looks, caret);
    let (wx, wy) = (b.sheet.x - MARGIN - screen.x, b.sheet.y - MARGIN - screen.y);
    let (ww, wh) = (b.sheet.w + 2.0 * MARGIN, b.sheet.h + MARGIN + FOOT);
    let st = stand(b);
    let veil = if calm { 1.0 } else { backdrop::shown(at.unwrap_or(1000.0), false) };
    let lit = match at {
        Some(ms) if !calm => boot::opening(ms, boot::band(&lay, view), boot::reach(b), b.scale),
        _ => boot::Lit::whole(),
    };
    // The lock-on's impact: the console a device pixel down, in its window.
    let drop = at.filter(|_| !calm).map_or(0.0, |ms| boot::drop_px(ms) / b.scale);
    off.render(|g| {
        g.begin();
        g.fill_round(super::gfx::rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
        stage(g, screen, veil);
        g.push_clip(super::gfx::rect(wx, wy, ww, wh));
        lit_sheet(g, &parts, b, lit, Stand { x: wx + st.x, y: wy + st.y + drop, ..st });
        g.pop_clip();
    })
}

/// The sheet's parts standing at `st`, as much of them as `lit` shows,
/// and its beams over them: as the compositor shows them, for the previews.
pub(crate) fn lit_sheet(g: &Gfx, parts: &Parts, b: &SheetBox, lit: boot::Lit, st: Stand) {
    if let Some((top, bottom)) = lit.cut {
        g.push_clip(super::gfx::rect(st.x - MARGIN, st.y + top, b.sheet.w + 2.0 * MARGIN, (bottom - top).max(0.0)));
    }
    parts.compose(g, st);
    if lit.cut.is_some() {
        g.pop_clip();
    }
    for beam in lit.beams.iter().filter(|beam| beam.opacity > 0.0 && beam.wide > 0.0) {
        let w = b.sheet.w * beam.wide;
        boot::draw_beam(g, Rect::new(st.x + (b.sheet.w - w) / 2.0, st.y + beam.y - boot::BEAM_H / 2.0, w, boot::BEAM_H), beam.opacity);
    }
}

/// Which stretch of the boot or the close `boot` is in, between a style's
/// `marks` (open, close): the sheet draws the same all through one.
pub(crate) fn boot_phase(boot: Boot, (open, close): (&[f32], &[f32])) -> (u8, usize) {
    match boot {
        Boot::Rest => (0, 0),
        Boot::Opening(ms) => (1, open.iter().filter(|m| f32::from(ms) >= **m).count()),
        Boot::Closing(ms) => (2, close.iter().filter(|m| f32::from(ms) >= **m).count()),
    }
}

/// How long the boot keeps what lives only through it (ms of the theme's
/// time): by then every module's travel and every part lent through it is done.
pub(crate) const BOOT_MS: f32 = 1000.0;
/// How long a read-out's flip keeps its leaves (ms of the theme's time):
/// the top falls in a step, the bottom lands in the next, with room to settle.
pub(crate) const FLIP_MS: f32 = 330.0;
/// Run, in real milliseconds (not the feel's): every cue holds for the
/// hit-stop's two frames; the close begins once the tile has been thrown (under
/// 300 ms); the speed lines are gone by its end. In Calm it's one flash, then
/// the close.
pub(crate) const HIT_STOP_MS: f32 = 33.0;
pub(crate) const RUN_CLOSE_MS: f32 = 170.0;
pub(crate) const RUN_DONE_MS: f32 = 240.0;
pub(crate) const RUN_FLASH_MS: f32 = 50.0;
/// How often the VU needle reads the music's level: on twos.
const LEVEL_EVERY: Duration = Duration::from_millis(83);

/// Where the power-on (or, `closing`, the power-off) is `ms` of real time in:
/// it keeps real time in every feel.
pub(crate) fn boot_at(ms: f32, closing: bool) -> Boot {
    let t = ms.min(f32::from(u16::MAX)) as u16;
    match (closing, f32::from(t) < BOOT_MS) {
        (true, _) => Boot::Closing(t),
        (false, true) => Boot::Opening(t),
        (false, false) => Boot::Rest,
    }
}

/// A frame of the close, `at` ms in, after an open run to rest: the sheet
/// being put away and every part as the close has it. For the previews and
/// the tests.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_close(off: &mut Offscreen, style: &dyn Style, b: &SheetBox, screen: Rect, view: &View, at: f32, backdrop: u32) -> windows::core::Result<Vec<u8>> {
    let closing = View { boot: boot_at(at, true), ..view.clone() };
    let view = &closing;
    let lay = style.layout(b, view);
    let mut parts = Parts::default();
    draw_sheet(style, &mut parts, off.gfx(), b, view, &lay);
    let calm = super::motion::calm();
    let (mut m, mut moments) = (Machine::new(), Moments::default());
    m.open(calm);
    moments.open(calm, style.open(b, view, &lay));
    for _ in 0..600 {
        m.step(1.0 / 120.0);
        moments.step(1.0 / 120.0);
    }
    m.close(calm);
    moments.close(calm, style.close(b, view, &lay));
    for _ in 0..(at * 120.0 / 1000.0).round() as u32 {
        m.step(1.0 / 120.0);
        moments.step(1.0 / 120.0);
    }
    let mut looks = moments.looks(style, b, view, &parts, true, Life { open: 5.0, alert: None, click: None, level: None, run: None }, !calm);
    depth(&mut looks, style, b, view, &lay, &parts, (0.0, 0.0), true, b.scale);
    put_looks(&mut parts, &looks, true);
    let (wx, wy) = (b.sheet.x - MARGIN - screen.x, b.sheet.y - MARGIN - screen.y);
    let (ww, wh) = (b.sheet.w + 2.0 * MARGIN, b.sheet.h + MARGIN + FOOT);
    let st = stand(b);
    let line = boot::line_y(&lay);
    // Once it's powered off, its window is hidden: nothing of it shows.
    let lit = if m.stage() == Stage::Closed { boot::Lit::dark(line) } else { m.lit(calm, (0.0, 0.0), line, boot::reach(b), b.scale) };
    let veil = if calm { 0.0 } else { backdrop::shown(at, true) };
    off.render(|g| {
        g.begin();
        g.fill_round(super::gfx::rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
        stage(g, screen, if m.stage() == Stage::Closed { 0.0 } else { veil });
        g.push_clip(super::gfx::rect(wx, wy, ww, wh));
        lit_sheet(g, &parts, b, lit, Stand { x: wx + st.x, y: wy + st.y, ..st });
        g.pop_clip();
    })
}

/// Start's stage as a preview shows it: the theme's dim over `screen`,
/// `shown` of the way in (the blur isn't drawn).
fn stage(g: &Gfx, screen: Rect, shown: f32) {
    #[cfg(test)]
    if !STAGE.with(std::cell::Cell::get) {
        return;
    }
    let (tint, a) = backdrop::tint(&g.theme);
    if shown > 0.0 {
        g.fill_round(super::gfx::rect(0.0, 0.0, screen.w, screen.h), 0.0, tint, a * shown);
    }
}

#[cfg(test)]
impl Start {
    /// For the tests: Start open (in Calm or not) on a laptop's sheet with
    /// the sample view; its result count drops by one and its clock ticks.
    /// Which read-outs flip.
    pub(crate) fn flips_after_a_change(&mut self, calm: bool, theme: &nightsky_theme::Theme) -> Vec<u8> {
        super::motion::set_feel(theme.motion, calm);
        self.calm = calm;
        let s = Rect::new(0.0, 0.0, 2048.0, 1280.0);
        self.sheet = Some(place::sheet_box(s, 1.25, Some(place::sample_dock(s, theme.island_form)), theme.island_form));
        self.view = View { lively: !calm, ..sample_view() };
        self.machine.open(calm);
        let before = self.flaps_now();
        self.view.rows.pop();
        self.view.seconds += 1;
        self.reflap(before);
        assert_eq!(self.view.flips.len(), self.flips.len(), "the view has the flips");
        self.flips.iter().map(|f| f.0).collect()
    }
}

/// A frame `ms` (real) into `act`, after an open run to rest, as the conductor
/// plays it: its parts lent, the tooth's shaft a tooth on. For the previews.
#[cfg(test)]
pub(crate) fn render_act(off: &mut Offscreen, style: &dyn Style, b: &SheetBox, screen: Rect, view: &View, act: &conductor::Act, ms: f32, backdrop: u32) -> windows::core::Result<Vec<u8>> {
    let view = View { act: act.lends, shaft: view.shaft + act.shaft, ..view.clone() };
    let view = &view;
    let lay = style.layout(b, view);
    let mut parts = Parts::default();
    draw_sheet(style, &mut parts, off.gfx(), b, view, &lay);
    let calm = super::motion::calm();
    let (mut m, mut moments) = (Machine::new(), Moments::default());
    m.open(calm);
    moments.open(calm, style.open(b, view, &lay));
    for _ in 0..600 {
        m.step(1.0 / 120.0);
        moments.step(1.0 / 120.0);
    }
    let (cues, within) = if act.shaft != 0 { (style.click(act.shaft, b, view, &lay), step_ms()) } else { (act.cues.clone(), feel().real(act.ms)) };
    moments.play_within(calm, cues, within);
    for _ in 0..(ms * 120.0 / 1000.0).round() as u32 {
        moments.step(1.0 / 120.0);
    }
    let life = Life { open: 5.0, alert: None, click: None, level: Some(0.62), run: None };
    let mut looks = moments.looks(style, b, view, &parts, false, life, !calm);
    depth(&mut looks, style, b, view, &lay, &parts, (0.0, 0.0), false, b.scale);
    put_looks(&mut parts, &looks, true);
    let (wx, wy) = (b.sheet.x - MARGIN - screen.x, b.sheet.y - MARGIN - screen.y);
    let (ww, wh) = (b.sheet.w + 2.0 * MARGIN, b.sheet.h + MARGIN + FOOT);
    let st = stand(b);
    off.render(|g| {
        g.begin();
        g.fill_round(super::gfx::rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
        stage(g, screen, 1.0);
        g.push_clip(super::gfx::rect(wx, wy, ww, wh));
        parts.compose(g, Stand { x: wx + st.x, y: wy + st.y, ..st });
        g.pop_clip();
    })
}

/// A frame `ms` (real) into the Run of `spot`, after an open run to rest,
/// before the close begins: the row thrown, the impact, the speed lines and the
/// rail as Run has them then. For the previews.
#[cfg(test)]
pub(crate) fn render_run(off: &mut Offscreen, style: &dyn Style, b: &SheetBox, screen: Rect, view: &View, spot: Spot, ms: f32, backdrop: u32) -> windows::core::Result<Vec<u8>> {
    let view = View { run: Some(spot), ..view.clone() };
    let view = &view;
    let lay = style.layout(b, view);
    let mut parts = Parts::default();
    draw_sheet(style, &mut parts, off.gfx(), b, view, &lay);
    let calm = super::motion::calm();
    let (mut m, mut moments) = (Machine::new(), Moments::default());
    m.open(calm);
    moments.open(calm, style.open(b, view, &lay));
    for _ in 0..600 {
        m.step(1.0 / 120.0);
        moments.step(1.0 / 120.0);
    }
    let life = Life { open: 5.0, alert: None, click: None, level: None, run: Some(ms) };
    let mut looks = moments.looks(style, b, view, &parts, false, life, !calm);
    depth(&mut looks, style, b, view, &lay, &parts, (0.0, 0.0), false, b.scale);
    put_looks(&mut parts, &looks, true);
    let (wx, wy) = (b.sheet.x - MARGIN - screen.x, b.sheet.y - MARGIN - screen.y);
    let (ww, wh) = (b.sheet.w + 2.0 * MARGIN, b.sheet.h + MARGIN + FOOT);
    let st = stand(b);
    off.render(|g| {
        g.begin();
        g.fill_round(super::gfx::rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
        stage(g, screen, 1.0);
        g.push_clip(super::gfx::rect(wx, wy, ww, wh));
        parts.compose(g, Stand { x: wx + st.x, y: wy + st.y, ..st });
        g.pop_clip();
    })
}

/// A frame `at` ms into the flips `view` has, after an open run to rest: each
/// read-out's leaves (or needle) as its flip has them then. For the previews.
/// With the parts as drawn, to find the read-outs by.
#[cfg(test)]
pub(crate) fn render_flips(off: &mut Offscreen, style: &dyn Style, b: &SheetBox, screen: Rect, view: &View, at: f32, backdrop: u32) -> windows::core::Result<(Vec<u8>, Parts)> {
    let lay = style.layout(b, view);
    let mut parts = Parts::default();
    draw_sheet(style, &mut parts, off.gfx(), b, view, &lay);
    let calm = super::motion::calm();
    let (mut m, mut moments) = (Machine::new(), Moments::default());
    m.open(calm);
    moments.open(calm, style.open(b, view, &lay));
    for _ in 0..600 {
        m.step(1.0 / 120.0);
        moments.step(1.0 / 120.0);
    }
    for (id, old) in &view.flips {
        moments.play(calm, style.flip(*id, old, b, view, &lay));
    }
    for _ in 0..(at * 120.0 / 1000.0).round() as u32 {
        m.step(1.0 / 120.0);
        moments.step(1.0 / 120.0);
    }
    let life = Life { open: 5.0, alert: None, click: None, level: Some(0.62), run: None };
    let mut looks = moments.looks(style, b, view, &parts, false, life, !calm);
    depth(&mut looks, style, b, view, &lay, &parts, (0.0, 0.0), false, b.scale);
    put_looks(&mut parts, &looks, true);
    let (wx, wy) = (b.sheet.x - MARGIN - screen.x, b.sheet.y - MARGIN - screen.y);
    let (ww, wh) = (b.sheet.w + 2.0 * MARGIN, b.sheet.h + MARGIN + FOOT);
    let st = stand(b);
    let px = off.render(|g| {
        g.begin();
        g.fill_round(super::gfx::rect(0.0, 0.0, screen.w, screen.h), 0.0, backdrop, 1.0);
        stage(g, screen, 1.0);
        g.push_clip(super::gfx::rect(wx, wy, ww, wh));
        parts.compose(g, Stand { x: wx + st.x, y: wy + st.y, ..st });
        g.pop_clip();
    })?;
    Ok((px, parts))
}

#[cfg(test)]
thread_local! {
    /// The previews draw Start's stage; a test of what lands on the desktop
    /// itself (a shadow's shape) can leave it out.
    pub(crate) static STAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// A live test opens Start without the keyboard: shown no-activate,
    /// never brought in front, so the window the user is in keeps it.
    pub(crate) static NO_KEYBOARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The previews stand a leaning module upright. Windows' software renderer
    /// rounds a picture turned in perspective differently on Intel's and AMD's
    /// processors (a few levels in 255); upright, every one draws the same bytes.
    pub(crate) static UPRIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What previews and tests show: "ter" typed and what it finds, at 14:32:07
/// on a Monday, with made-up side data.
pub(crate) fn sample_view() -> View {
    let mut side = Side::default();
    side.take(data::sample_data());
    View { line: "ter".into(), refused: false, clock: "14:32".into(), seconds: 7, date: "Monday, 30 November".into(), rows: data::sample_rows(), selected: Some(0), side, ..View::default() }
}

/// The window in front.
fn front() -> Option<HWND> {
    // SAFETY: no arguments.
    let hwnd = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    (!hwnd.is_invalid()).then_some(hwnd)
}

/// Puts a window back over everything (the dock, over Start's foot).
fn raise(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
    // SAFETY: our own window; only its place in the order changes.
    let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

#[cfg(test)]
mod tests;
