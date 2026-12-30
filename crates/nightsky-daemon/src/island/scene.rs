//! What the island shows and how it moves between states.
//!
//! The body's width and height are springs; each state names
//! the size it wants and the outline flows there. Content cross-fades when the
//! kind of state changes and updates in place when it does not (turning the
//! volume keeps one bar moving). Red is used only for "happening now": the
//! level, the highlighted wheel item, a risky action waiting for its click.

use std::cell::RefCell;
use std::sync::mpsc::Sender;
use std::time::Instant;

use nightsky_engine::WheelView;
use nightsky_theme::{Form, Motion, SwitchStyle, Theme};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::form;
use super::kit::{Armed, Line};
use super::gfx::{Bitmaps, Gfx, Ruler, rect};
use super::mass::{self, Class, Move, on_pixels};
use super::motion::{self, NOTICE_LEAST_MS};
use super::spring::Spring;
use super::stack::Stack;
use super::switcher::{SwitchShow, Switcher};
use super::unit::Unit;
use super::{Art, MediaCommand, NowPlaying, Shelf, Show, Tone, Weather};
use std::sync::Arc;
use nightsky_win::stats::Load;

mod bars;
mod bubble;
mod content;
mod dashboard;
mod lyric;
mod monitor;
mod tuck;
mod pictures;
mod shelf_pane;
mod states;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod g_shots;
#[cfg(test)]
mod daily_shots;
mod typing;

use content::{Content, new_words, opens, outline_for};
pub use shelf_pane::ShelfHit;
use dashboard::Pane;
use pictures::{Store, slot};

pub(super) use typing::typing_screen;

/// The window's size in DIPs: room for the largest state plus its overshoot.
pub const CANVAS_W: f32 = 640.0;
pub const CANVAS_H: f32 = 140.0;
/// The mark that the PC is kept awake: how far from the island, and the room its icon has.
const AWAKE_GAP: f32 = 8.0;
const AWAKE_ICON: f32 = 22.0;
/// How long a moved window's icon takes to reach its desktop's dot, and to
/// settle into it.
const FLY_MS: f32 = 620.0;
const LAND_MS: f32 = 260.0;

/// A wheel left alone draws this often, in seconds: its blink and grain run on twos.
const IDLE_FRAME: f64 = 1.0 / 12.0;
/// One whose theme keeps moving: smooth enough for rain, at half the rate of a
/// wheel that's turning, and each frame only two pictures and what moves.
const LIVELY_FRAME: f64 = 1.0 / 60.0;
/// Space above the island inside the window, so a stretch never clips.
pub const TOP_MARGIN: f32 = 6.0;
const DOT: (f32, f32) = (36.0, 18.0);

// The island's kicks: each is one jolt, out and back within a Detent's time
// (DIPs, as far as a spring's kick would swing it at its peak); the failed
// shake keeps its strokes, so it still says "no".
/// A click opening or closing it: a little narrower, once.
const JOLT_CLICK: f32 = -1.2;
/// The volume at its limit: the body stretches the way the knob turned.
const JOLT_LIMIT_UP: f32 = 6.8;
const JOLT_LIMIT_DOWN: f32 = -4.2;
/// Something done: a nod (a little shorter, once).
const JOLT_DID: f32 = -2.1;
/// An activity done.
const JOLT_DONE: f32 = -1.8;
/// Something not there: a little narrower, once.
const JOLT_UNAVAILABLE: f32 = -3.4;
/// A tour's step.
const JOLT_TOUR: f32 = -2.4;
/// Something failed: a head shake, sideways, each stroke half the last.
const SHAKE_BY: f32 = 21.0;
const SHAKE_STROKES: u8 = 4;
/// The rim's flash as new content comes, and waiting on you how often it flashes.
const RIM_FLASH: f32 = 0.9;
const NEEDS_EVERY_MS: f32 = 1250.0;

/// Real ms since `at`: light keeps real time in every feel.
fn lit_ms(at: Instant) -> f32 {
    at.elapsed().as_secs_f32() * 1000.0 // real time: a mass move, the feel in its time
}

/// The stack, reachable while the scene lends out its pictures.
pub struct StackCell(RefCell<Stack>);

impl StackCell {
    pub fn active(&self) -> bool {
        self.0.borrow().active()
    }

    pub fn still(&self) -> bool {
        self.0.borrow().still()
    }

    pub fn borrow_mut(&self) -> std::cell::RefMut<'_, Stack> {
        self.0.borrow_mut()
    }
}

pub struct Scene {
    w: Spring,
    h: Spring,
    /// Sideways offset: a shake when something failed.
    shake: Spring,
    alpha: Spring,
    /// What fades out while the new content fades in: its opacity now, and how
    /// long it has been going (real ms) from what opacity (it decays as light
    /// does).
    old: Option<(Content, f32)>,
    old_from: (f32, f32),
    current: Option<Content>,
    content_alpha: Spring,
    level: Spring,
    /// Where the level was a moment ago: a fall leaves a ghost.
    trail: Spring,
    progress: Spring,
    /// How wide words are, in the theme's type, for a size to fit them.
    ruler: Ruler,
    /// The body the theme picked, and how it was told to move.
    form: Form,
    motion: Motion,
    calm: bool,
    doors: bool,
    /// When the doors started shutting, on a change big enough.
    doors_at: Option<Instant>,
    /// The rim's light now: it lights as new content comes, and decays.
    flash: f32,
    /// How long ago the rim lit (real ms), and how bright.
    lit_at: Option<(f32, f32)>,
    /// The scale last drawn at, for moves on whole device pixels.
    last_scale: f32,
    /// Wheels and rings: the Unit, drawn in its own window.
    unit: Unit,
    /// The window switcher, in the same window.
    pub switcher: Switcher,
    /// Or the stack of live windows, when the theme picks one.
    pub stack: StackCell,
    /// The switcher the theme asks for, and the one in use: it falls back to
    /// the rail for as long as the graphics card can't be had.
    chosen_style: SwitchStyle,
    /// The wheel's motion and Alt+Tab's, where they have looks of their own.
    wheel_motion: Motion,
    switch_motion: Motion,
    switch_style: SwitchStyle,
    /// A rotating ring's position, in slots (0 is Cancel), kept continuous
    /// so it always turns the short way.
    ring_pos: Spring,
    /// App icons, and what rotating rings show.
    icons: Store,
    covers: Store,
    loader: Option<Sender<(String, Shelf)>>,
    // Layers, highest first: wheel, confirm, a passing state, adjust.
    wheel: Option<WheelView>,
    confirm: Option<(String, String, Armed)>,
    passing: Option<(Content, Instant)>,
    adjust: Option<Content>,
    /// What stays up until it's taken back.
    held: Option<Content>,
    art: Bitmaps<usize>,
    visible: bool,
    mic: bool,
    camera: bool,
    /// The PC is kept awake, until when: a small mark.
    awake: Option<String>,
    /// The mark beside the island: how far out it is, and its last words.
    awake_out: Spring,
    awake_words: String,
    dashboard: bool,
    /// A click opened the state showing to its full detail.
    expanded: bool,
    /// The pointer is at the top edge: one line, ready for a click.
    peek: bool,
    load: Option<Load>,
    /// The system's load can't be read here.
    load_failed: bool,
    weather: Option<Weather>,
    /// Where the weather stands while there's none to show.
    weather_news: Option<Line>,
    dial_battery: Option<u8>,
    timer_until: Option<Instant>,
    tour: Option<Content>,
    /// What plays (for the dashboard), and when that was read.
    media: Option<(NowPlaying, Instant)>,
    pane: Pane,
    /// Scroll position through the panes, in DIPs.
    page: Spring,
    hover: Option<MediaCommand>,
    pressed: Option<(MediaCommand, Instant)>,
    /// The other activity, in the bubble beside the island. It stays set while
    /// the bubble goes back in.
    beside: Option<Content>,
    /// How far the bubble has come out from behind the island, 0 to 1.
    bubble: Spring,
    /// The pointer is on the bubble.
    bubble_hot: bool,
    /// A click on the bubble put the timer in front of the music.
    timer_leads: bool,
    /// The seconds on the timer when it was last drawn.
    counted: u64,
    /// What's leaving was drawn small or in full, and is drawn that way as it
    /// goes; while it's drawn, `full` answers with this.
    old_full: Option<bool>,
    full_override: Option<bool>,
    /// The theme draws a streak as a notice arrives.
    comet: bool,
    /// Notices waiting their turn behind the one on show.
    notices: std::collections::VecDeque<Content>,
    /// The pointer on the island, lighting its rim.
    hovered: Spring,
    /// The media buttons' light under the pointer, and play turning into pause.
    media_lit: [Spring; 3],
    toggle: Spring,
    toggle_playing: bool,
    /// The system pane's meters, gliding to each reading.
    meters: [Spring; 4],
    /// When the media pane's bar last moved on.
    media_beat: Instant,
    /// Where the light is among the desktops' dots.
    space_at: Spring,
    /// When a moved window's icon set off for its desktop's dot.
    fly_at: Option<Instant>,
    /// Live activities, the one to show first first; and since when one has
    /// been waiting on you.
    activities: Vec<crate::island::ActivityView>,
    needs_since: Option<Instant>,
    /// The second a live clock was last drawn at.
    activity_second: u64,
    /// The last cover shown whole, which the next one comes in over.
    last_cover: Option<Arc<Art>>,
    /// Waiting notices, stacked under an opened one, and how far apart.
    spread: Spring,
    /// The song's lyrics while they're on, how much later lines come
    /// (seconds), the line sung now and when it changes next.
    lyrics: Option<Arc<crate::lyrics::Lyrics>>,
    lyrics_offset: f32,
    lyric_now: Option<String>,
    lyric_due: Option<Instant>,
    /// The spectrum's bands while it runs.
    spectrum: Option<[f32; super::spectrum::BANDS]>,
    /// The files held on the shelf, newest first (for drawing; the island
    /// thread keeps them), and files being dragged over the island now.
    shelf: Vec<String>,
    shelf_over: bool,
    /// The hardware monitor stays on the island, as asked.
    monitor: bool,
    /// A lasting state tucks away after this long with nothing new; when
    /// something last was new; whether it's tucked; and what was last on
    /// show before tucking, to tell what's new.
    idle_hide: Option<std::time::Duration>,
    news_at: Instant,
    tucked: bool,
    seen: Option<Content>,
}

impl Scene {
    pub fn new() -> Self {
        let mut scene = Self {
            // The body is heavy (a Heavy open as it grows, with its impact; a
            // Heavy close as it shrinks); fades are Light.
            w: Spring::heavy(DOT.0),
            h: Spring::heavy(DOT.1),
            shake: Spring::heavy(0.0),
            alpha: Spring::mass(0.0, Class::Light),
            beside: None,
            bubble: Spring::heavy(0.0),
            bubble_hot: false,
            timer_leads: false,
            counted: 0,
            old: None,
            old_from: (0.0, 0.0),
            current: None,
            content_alpha: Spring::mass(0.0, Class::Light),
            level: Spring::mass(0.0, Class::Light),
            // The level's ghost falls to it as light fades.
            trail: Spring::decaying(0.0),
            progress: Spring::mass(0.0, Class::Light),
            ruler: Ruler::default(),
            form: Form::default(),
            motion: Motion::default(),
            calm: false,
            doors: true,
            doors_at: None,
            flash: 0.0,
            lit_at: None,
            last_scale: 1.0,
            unit: Unit::new(),
            switcher: Switcher::new(),
            stack: StackCell(RefCell::new(Stack::new())),
            chosen_style: SwitchStyle::Rail,
            wheel_motion: Motion::Snap,
            switch_motion: Motion::Snap,
            switch_style: SwitchStyle::Rail,
            // A ring's cells turn a notch as a Detent, as the wheel's bezel does.
            ring_pos: Spring::mass(0.0, Class::Detent),
            icons: Store::new(Shelf::Icons),
            covers: Store::new(Shelf::Covers),
            loader: None,
            wheel: None,
            confirm: None,
            passing: None,
            adjust: None,
            held: None,
            // The cover on show and the one it's crossing from.
            art: Bitmaps::new(2),
            visible: false,
            mic: false,
            camera: false,
            awake: None,
            awake_out: Spring::mass(0.0, Class::Light),
            awake_words: String::new(),
            dashboard: false,
            expanded: false,
            peek: false,
            load: None,
            load_failed: false,
            weather: None,
            weather_news: None,
            dial_battery: None,
            timer_until: None,
            tour: None,
            media: None,
            pane: Pane::Time,
            page: Spring::mass(0.0, Class::Medium),
            hover: None,
            pressed: None,
            old_full: None,
            full_override: None,
            comet: false,
            notices: std::collections::VecDeque::new(),
            hovered: Spring::mass(0.0, Class::Light),
            media_lit: [Spring::mass(0.0, Class::Light), Spring::mass(0.0, Class::Light), Spring::mass(0.0, Class::Light)],
            toggle: Spring::mass(1.0, Class::Light),
            toggle_playing: false,
            meters: [Spring::mass(0.0, Class::Light), Spring::mass(0.0, Class::Light), Spring::mass(0.0, Class::Light), Spring::mass(0.0, Class::Light)],
            media_beat: Instant::now(),
            last_cover: None,
            space_at: Spring::mass(0.0, Class::Medium),
            fly_at: None,
            activities: Vec::new(),
            needs_since: None,
            activity_second: 0,
            spread: Spring::mass(0.0, Class::Medium),
            lyrics: None,
            lyrics_offset: 0.0,
            lyric_now: None,
            lyric_due: None,
            spectrum: None,
            shelf: Vec::new(),
            shelf_over: false,
            monitor: false,
            idle_hide: None,
            news_at: Instant::now(),
            tucked: false,
            seen: None,
        };
        // Nothing to show yet: the body waits where it goes back to.
        scene.retarget();
        scene
    }

    pub fn dashboard_open(&self) -> bool {
        self.dashboard
    }

    /// Something's on the island that can open up.
    pub fn has_state(&self) -> bool {
        !self.dashboard && self.current.as_ref().is_some_and(opens)
    }

    pub fn expanded(&self) -> bool {
        self.expanded
    }

    pub fn peeking(&self) -> bool {
        self.peek
    }

    /// Shows or takes away the one line for a pointer at the top edge.
    pub fn set_peek(&mut self, on: bool) {
        if self.peek != on {
            self.peek = on;
            self.retarget();
        }
    }

    /// Opens the state showing, or lets it go small again; held open, it stays.
    pub fn set_expanded(&mut self, on: bool) {
        if self.expanded == on {
            return;
        }
        // The small layout fades out as the full one fades in, and the other
        // way back, rather than one jumping to the other.
        if let Some(current) = self.current.clone() {
            self.old_full = Some(self.full(&current));
            self.let_go(current);
        }
        self.expanded = on;
        if !on {
            if let Some((_, at)) = &mut self.passing {
                *at = Instant::now();
            }
        }
        self.content_alpha.snap(0.0);
        // A click squeezes it a little as it goes: one jolt.
        self.w.jolt(JOLT_CLICK);
        self.retarget();
    }

    /// The pointer is on the island, or it left; true when that changed.
    pub fn set_hovered(&mut self, on: bool) -> bool {
        let to = if on && self.current.is_some() { 1.0 } else { 0.0 };
        let changed = self.hovered.target != to;
        self.hovered.to(to);
        changed
    }

    /// The size the outline is heading for, in DIPs.
    pub fn target_outline(&self) -> (f32, f32) {
        (self.w.target, self.h.target)
    }

    /// The outline's current size in DIPs.
    pub fn outline(&self) -> (f32, f32) {
        (self.w.value, self.h.value)
    }

    /// Takes a new state; true when it should be on screen.
    pub fn apply(&mut self, show: Show, now: Instant) -> bool {
        let passing = |c: Content| Some((c, now));
        // The wheel and Alt+Tab move as their own looks do.
        let _felt = match &show {
            Show::Wheel(_) | Show::WheelEnd { .. } => Some(motion::felt(self.wheel_motion)),
            Show::Switcher(_) => Some(motion::felt(self.switch_motion)),
            _ => None,
        };
        match show {
            Show::Volume { level, muted, label, right, at_limit } => {
                self.passing = passing(Content::Volume { level, muted, label, right });
                if at_limit {
                    // Rubber band: the body stretches the way the knob turned,
                    // once, and comes back (a jolt).
                    self.w.jolt(if right { JOLT_LIMIT_UP } else { JOLT_LIMIT_DOWN });
                }
            }
            Show::Level { icon, label, level } => self.passing = passing(Content::Level { icon, label, level: level.clamp(0.0, 1.0) }),
            Show::Did { icon, label } => {
                self.passing = passing(Content::Did { icon, label });
                self.h.jolt(JOLT_DID);
            }
            Show::Unavailable { label, app } => {
                self.passing = passing(Content::Unavailable { label, app });
                self.w.jolt(JOLT_UNAVAILABLE);
            }
            Show::Failed { label, reason } => {
                self.passing = passing(Content::Failed { label, reason });
                self.shake.shake(SHAKE_BY, SHAKE_STROKES);
            }
            Show::Turn { icon, label, right } => self.passing = passing(Content::Turn { icon, label, right }),
            Show::Scrub { right, position, duration } => self.passing = passing(Content::Scrub { right, position, duration }),
            Show::Adjust { icon, label, value, detail } => {
                self.adjust = Some(Content::Adjust { icon, label, value, detail });
                self.passing = None;
            }
            Show::AdjustEnd => self.adjust = None,
            Show::Wheel(view) if view.rotating => {
                self.unit.show(&view, now);
                let total = (view.items.len() + 1) as f32;
                let target = slot(&view) as f32;
                let same = self.wheel.as_ref().is_some_and(|w| w.rotating && w.title == view.title && w.items.len() == view.items.len());
                if same {
                    let mut delta = (target - self.ring_pos.target).rem_euclid(total);
                    if delta > total / 2.0 {
                        delta -= total;
                    }
                    self.ring_pos.to(self.ring_pos.target + delta);
                } else {
                    self.ring_pos.snap(target);
                }
                self.request_pictures(&view);
                self.wheel = Some(view);
            }
            Show::Wheel(view) => {
                self.unit.show(&view, now);
                self.wheel = Some(view);
            }
            Show::WheelEnd { chosen } => {
                self.wheel = None;
                self.unit.end(chosen, now);
            }
            Show::Confirm { icon, label, until } => self.confirm = Some((icon, label, Armed::new(now, until))),
            Show::ConfirmEnd => self.confirm = None,
            Show::NowPlaying(np) => self.passing = passing(Content::NowPlaying(np)),
            Show::Desktop { names, current, note, moved } => {
                // A window moved: its icon flies to its desktop's dot.
                if let Some((key, _)) = &moved {
                    self.want_icon(key);
                }
                self.fly_at = moved.is_some().then_some(now);
                self.passing = passing(Content::Space { names, current, note, moved });
            }
            Show::Activities(list) => {
                for key in list.iter().filter_map(|a| a.art.as_ref()) {
                    self.want_icon(key);
                }
                // The one on the island, just done or failed, says so with a jolt;
                // one put away or kept quiet ends quietly.
                let island = list.iter().find(|a| a.on_island).map(|a| a.id.clone());
                for a in list.iter().filter(|a| Some(&a.id) == island.as_ref()) {
                    let was = self.activities.iter().find(|b| b.id == a.id).map(|b| b.phase);
                    match (was, a.phase) {
                        (Some(p), crate::island::Phase::Done) if p != crate::island::Phase::Done => self.h.jolt(JOLT_DONE),
                        (Some(p), crate::island::Phase::Failed) if p != crate::island::Phase::Failed => self.shake.shake(SHAKE_BY, SHAKE_STROKES),
                        _ => {}
                    }
                }
                self.activities = list;
                self.keep_page();
            }
            Show::Notice { icon, title, text } => {
                let notice = Content::Notice { icon, title, text };
                match &mut self.passing {
                    // One on show is read first: the new one waits its turn, and the
                    // one on show goes once it's been up a moment.
                    Some((up @ Content::Notice { .. }, at)) if !self.expanded => {
                        let shown = now.saturating_duration_since(*at);
                        let left = std::time::Duration::from_millis(NOTICE_LEAST_MS).saturating_sub(shown);
                        // It ends by then, if it wasn't going to already.
                        if let Some(sooner) = (now + left).checked_sub(up.lifetime()) {
                            if sooner < *at {
                                *at = sooner;
                            }
                        }
                        self.notices.push_back(notice);
                        if self.notices.len() > 5 {
                            self.notices.pop_front();
                        }
                    }
                    _ => self.passing = passing(notice),
                }
            }
            Show::Context { icon, label } => {
                // A context chip never interrupts something more useful.
                if self.passing.is_none() && self.wheel.is_none() {
                    self.passing = passing(Content::Context { icon, label });
                }
            }
            Show::Chip { icon, label, tone } => self.passing = passing(Content::Chip { icon, label, tone }),
            Show::Held(what) => self.held = what.map(|(icon, label)| Content::Chip { icon, label, tone: Tone::Plain }),
            Show::Clipboard { text, image } => self.passing = passing(Content::Clipboard { text, image }),
            Show::Privacy { mic, camera } => {
                self.mic = mic;
                self.camera = camera;
            }
            Show::Awake(until) => {
                if let Some(words) = &until {
                    self.awake_words.clone_from(words);
                }
                self.awake = until;
            }
            Show::Status { dial_battery, timer_until } => {
                self.dial_battery = dial_battery;
                self.timer_until = timer_until;
                self.timer_leads &= timer_until.is_some();
            }
            Show::Weather(w) => {
                self.weather = Some(w);
                self.weather_news = None;
                self.keep_page();
            }
            Show::WeatherFailed => {
                self.weather_news = Some(Line::Failed);
                self.keep_page();
            }
            Show::Media(m) => {
                self.media = m.map(|m| (m, now));
                self.keep_page();
                self.lyrics_moved(now);
            }
            Show::Monitor(on) => {
                self.set_monitor(on.unwrap_or(!self.monitor));
            }
            Show::Lyrics(l) => {
                self.lyrics = l;
                self.lyrics_moved(now);
            }
            Show::Tour(step) => {
                self.tour = step.map(|(icon, title, text, step, steps)| Content::Tour { icon, title, text, step, steps });
                self.h.jolt(JOLT_TOUR);
            }
            Show::Quiet => self.clear(),
            Show::Art { key, art, shelf } => match shelf {
                Shelf::Icons => self.icons.put(key, art),
                Shelf::Covers => self.covers.put(key, art),
            },
            Show::Switcher(show) => {
                // Each time it opens, the graphics card gets another chance.
                if matches!(show, SwitchShow::Open { .. }) {
                    self.switch_style = self.chosen_style;
                    self.switcher.set_spread(self.switch_style == SwitchStyle::Spread);
                }
                // All windows at once is drawn flat, whatever Alt+Tab's style.
                if matches!(show, SwitchShow::Overview(_)) && !self.switcher.over.listening() {
                    self.switch_style = SwitchStyle::Spread;
                    self.stack.borrow_mut().cut();
                }
                let wanted: Vec<String> = if self.switch_on_rail() {
                    self.switcher.apply(show);
                    self.switcher.wanted().map(str::to_string).collect()
                } else {
                    self.stack.borrow_mut().apply(show);
                    self.stack.borrow_mut().wanted()
                };
                for key in wanted {
                    self.want_icon(&key);
                }
            }
            Show::Options(_) | Show::Dashboard { .. } | Show::Load(_) | Show::Toggle | Show::Dock(_) | Show::Nav(_) | Show::Expand | Show::Swap | Show::Displays | Show::Covered(_) | Show::Start(_) | Show::StartData(_) | Show::StartResults { .. } | Show::WallPick(_) | Show::LookTurns { .. } | Show::Menu(_) | Show::Board(_) | Show::Shelve(_) => {}
        }
        self.retarget();
        self.wants_screen() || self.wheel.is_some() || self.switcher.active()
    }

    /// Everything off at once, with nothing left that keeps the loop drawing.
    pub fn clear(&mut self) {
        self.wheel = None;
        self.unit.cut();
        self.switcher.cut();
        self.stack.borrow_mut().cut();
        self.confirm = None;
        self.passing = None;
        self.notices.clear();
        self.adjust = None;
        self.held = None;
        self.tour = None;
        self.dashboard = false;
        self.hover = None;
        self.peek = false;
        self.expanded = false;
        self.retarget();
    }

    pub fn wants_screen(&self) -> bool {
        self.top().is_some()
    }

    /// What the island shows (the wheel has a window of its own, mid-screen):
    /// what's there, unless it's a lasting state tucked away.
    fn top(&self) -> Option<Content> {
        let raw = self.top_raw();
        if self.tucked && raw.as_ref().is_some_and(tuck::lingers) {
            return None;
        }
        raw
    }

    /// What there is to show, tucked or not.
    fn top_raw(&self) -> Option<Content> {
        if let Some((icon, label, armed)) = &self.confirm {
            return Some(Content::Confirm { icon: icon.clone(), label: label.clone(), armed: *armed });
        }
        if let Some(h) = &self.held {
            return Some(h.clone());
        }
        // Files dragged over the island: it says it holds them if dropped.
        if let Some(shelf) = self.shelf_now() {
            return Some(shelf);
        }
        // Open, the dashboard is what you're looking at: a notice or a chip
        // arriving doesn't shrink it out from under the pointer.
        if self.dashboard {
            return Some(Content::Dashboard);
        }
        // Something waiting on you comes back over anything passing.
        if let Some(a) = self.island_activity().filter(|a| a.phase == crate::island::Phase::NeedsYou) {
            return Some(Content::Activity(a.clone()));
        }
        if let Some((c, _)) = &self.passing {
            return Some(c.clone());
        }
        if let Some(a) = &self.adjust {
            return Some(a.clone());
        }
        if let Some(a) = self.island_activity() {
            return Some(Content::Activity(a.clone()));
        }
        if let Some(t) = &self.tour {
            return Some(t.clone());
        }
        // The hardware monitor, asked for by a key or the dial.
        if self.monitor {
            return Some(Content::Monitor);
        }
        // The line sung now, while lyrics are on and the song has them timed.
        if let Some(text) = &self.lyric_now {
            return Some(Content::Lyric { text: text.clone() });
        }
        if self.peek {
            return Some(self.leading().unwrap_or(Content::Now));
        }
        if self.mic || self.camera {
            return Some(Content::Dots);
        }
        self.awake.clone().map(|until| Content::Awake { until })
    }

    /// The activity that may take the island, if any.
    /// A sign-in code is among what it shows.
    pub fn has_secret(&self) -> bool {
        self.activities.iter().any(|a| a.id == crate::island::SECRET)
    }

    fn island_activity(&self) -> Option<&crate::island::ActivityView> {
        self.activities.iter().find(|a| a.on_island)
    }

    /// The activity first on the island waits on you.
    pub fn needs_you(&self) -> bool {
        self.island_activity().is_some_and(|a| a.phase == crate::island::Phase::NeedsYou)
    }

    /// How many island activities wait beyond the island and its bubble.
    fn activities_waiting(&self) -> usize {
        self.activities.iter().filter(|a| a.on_island).count().saturating_sub(2)
    }

    /// The button under the pointer on an opened activity: (its id, which button).
    pub fn activity_hit(&self, x: f32, y: f32) -> Option<(String, usize)> {
        let Some(Content::Activity(a)) = &self.current else { return None };
        if !self.expanded {
            return None;
        }
        let well = form::well_rect(self.form, self.shape_now());
        let (bx, by, _, _) = self.content_origin(&Content::Activity(a.clone()), well);
        (0..a.actions.len()).find(|&i| {
            let r = states::activity_button(bx, by, self.h.target - form::chrome(self.form).top - form::chrome(self.form).bottom, i);
            x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
        })
        .map(|i| (a.id.clone(), i))
    }

    /// When something next changes by itself: what's passing goes, or the
    /// lyrics move on a line.
    pub fn next_expiry(&self) -> Option<Instant> {
        [self.passing_ends(), self.lyric_due(), self.tuck_due()].into_iter().flatten().min()
    }

    /// When what's passing goes (held open, it stays).
    fn passing_ends(&self) -> Option<Instant> {
        if self.expanded {
            return None;
        }
        self.passing.as_ref().map(|(c, at)| *at + c.lifetime())
    }

    pub fn expire(&mut self, now: Instant) {
        if self.passing_ends().is_some_and(|at| now >= at) {
            // The next notice waiting comes up in its place.
            self.passing = self.notices.pop_front().map(|n| (n, now));
            self.retarget();
        }
        self.tuck_if_idle(now);
    }

    /// Starts from nothing, so the first state deploys: the Clamp drops out of
    /// the top of the screen, the Shutter's visor opens from a slit.
    pub fn appear(&mut self) {
        self.content_alpha.snap(0.0);
        self.old = None;
        self.visible = true;
        self.retarget();
        let (w, h) = (self.w.target, self.h.target);
        // With reduced motion it's there, and fades in.
        if self.calm {
            self.w.snap(w);
            self.h.snap(h);
            self.alpha.snap(0.0);
            self.alpha.to(1.0);
            return;
        }
        let (from_w, from_h) = match self.form {
            Form::Clamp | Form::Vee => (w, 0.0),
            Form::Shutter | Form::Elbow => (w * 0.86, 6.0),
        };
        self.w.snap(from_w);
        self.h.snap(from_h);
        self.w.to(w);
        self.h.to(h);
        self.alpha.snap(1.0);
    }

    /// What's showing goes, decaying from where its opacity stands.
    fn let_go(&mut self, content: Content) {
        let a = self.content_alpha.value;
        self.old = Some((content, a));
        self.old_from = (0.0, a);
    }

    /// The body as it is this moment, in window DIPs.
    fn shape_now(&self) -> D2D_RECT_F {
        // On whole device pixels: its width an even number of them, so it stays
        // centred on one; one impact as it grows, on its foot (a pixel past),
        // or, growing only sideways, a pixel past each side.
        let s = self.last_scale;
        let (w, min) = (self.w.value.max(8.0), if form::docked(self.form) { 0.0 } else { 8.0 });
        let h_hit = self.h.impact_px();
        let w_hit = if h_hit == 0.0 { self.w.impact_px() } else { 0.0 };
        let w = ((w * s / 2.0).round() * 2.0 + 2.0 * w_hit) / s;
        let h = on_pixels(self.h.value.max(min), s) + h_hit / s;
        let y = if form::docked(self.form) { 0.0 } else { TOP_MARGIN };
        rect((CANVAS_W - w) / 2.0 + on_pixels(self.shake.value, s), y, w, h)
    }

    /// Fully faded out with nothing to show.
    pub fn gone(&self) -> bool {
        let away = if form::docked(self.form) { self.h.value < 1.0 } else { self.alpha.value < 0.01 && self.alpha.target == 0.0 };
        self.top().is_none() && away
    }

    pub fn forget_bitmaps(&mut self) {
        self.art.clear();
        self.unit.forget();
        self.switcher.forget();
        self.icons.forget();
        self.forget_covers();
    }

    /// Lets go of what rings showed: the next ring loads it again.
    pub fn forget_covers(&mut self) {
        self.covers.forget();
    }

    /// Icons are drawn bigger than they were loaded: they're loaded again.
    pub fn icons_reloaded(&mut self) {
        self.icons.forget();
    }

    /// The scale changed: icons are made again at the size they're now drawn.
    pub fn icons_resized(&mut self) {
        self.icons.forget_bitmaps();
    }

    /// The graphics went away: everything made with them goes too. What was
    /// loaded stays, ready for new copies.
    pub fn forget_device(&mut self) {
        self.art.clear();
        self.unit.forget();
        self.switcher.forget();
        self.icons.forget_bitmaps();
        self.covers.forget_bitmaps();
        self.stack.borrow_mut().forget();
    }

    /// The wheel's renderer is going: nothing made on it can stay, or it would
    /// keep it alive, and its worker threads with it.
    pub fn forget_renderer(&mut self, renderer: u64) {
        self.unit.forget();
        self.icons.forget_renderer(renderer);
        self.covers.forget_renderer(renderer);
    }

    /// Something is still moving (or counting down), so keep drawing.
    pub fn animating(&self) -> bool {
        self.unit.active() || self.moving() || self.spectrum_live()
    }

    /// Something other than the wheel is moving.
    fn moving(&self) -> bool {
        let springs = [&self.w, &self.h, &self.shake, &self.alpha, &self.bubble, &self.content_alpha, &self.level, &self.trail, &self.progress, &self.ring_pos, &self.page, &self.space_at];
        let flashing = self.pressed.is_some_and(|(_, at)| lit_ms(at) < mass::LIGHT_CUT_MS);
        let pulsing = self.needs_since.is_some_and(|at| motion::feel().ms(at.elapsed().as_secs_f32() * 1000.0) < motion::NEEDS_PULSE_MS);
        let lit = pulsing || !self.awake_out.settled() || self.awake_out.target != self.awake_aim() || !self.spread.settled() || !self.hovered.settled() || !self.toggle.settled() || self.media_lit.iter().chain(&self.meters).any(|s| !s.settled());
        self.old.is_some() || self.confirm.is_some() || flashing || lit || self.comet_running() || self.flying() || self.pictures_fading() || self.doors_at.is_some() || self.flash > 0.01 || self.switcher.moving() || springs.iter().any(|s| !s.settled())
    }

    /// Kept awake with something else on the island: the mark stands beside it.
    fn awake_aim(&self) -> f32 {
        if self.awake.is_some() && !matches!(self.current, None | Some(Content::Awake { .. })) { 1.0 } else { 0.0 }
    }

    /// A moved window's icon is still on its way, or landing.
    fn flying(&self) -> bool {
        matches!(self.current, Some(Content::Space { moved: Some(_), .. })) && self.fly_at.is_some_and(|at| motion::feel().ms(at.elapsed().as_secs_f32() * 1000.0) < FLY_MS + LAND_MS)
    }

    /// When the streak for the notice on show started, while it's still crossing.
    fn comet_running(&self) -> bool {
        self.comet_at().is_some_and(|at| at.elapsed().as_secs_f32() * 1000.0 < Move::new(Class::Medium).ms) // real time: a mass move
    }

    fn comet_at(&self) -> Option<Instant> {
        if !self.comet || self.calm || !matches!(self.current, Some(Content::Notice { .. })) {
            return None;
        }
        self.passing.as_ref().map(|(_, at)| *at)
    }

    /// All that's moving is what a wheel left alone ticks over with.
    pub fn idling(&self, now: Instant) -> bool {
        (self.unit.at_rest(now) || (!self.unit.active() && self.spectrum_live())) && !self.moving()
    }

    /// Tests: the wheel is always drawn whole, never from its pictures.
    #[cfg(test)]
    pub(super) fn draw_whole(&mut self) {
        self.unit.whole = true;
    }

    /// How often a wheel left alone is drawn, in seconds: a few times a second
    /// for its blink and grain, or smoothly when weather, veins or a boil keep
    /// moving over its still pictures.
    pub fn idle_frame(&self) -> f64 {
        if self.unit.lively() {
            LIVELY_FRAME
        } else if self.spectrum_live() {
            bars::SPECTRUM_FRAME
        } else {
            IDLE_FRAME
        }
    }

    fn retarget(&mut self) {
        self.note_news();
        let next = self.top();
        if next.is_none() || matches!(next, Some(Content::Dashboard | Content::Dots | Content::Awake { .. })) {
            self.expanded = false;
        }
        let same_kind = matches!((&self.current, &next), (Some(a), Some(b)) if a.kind() == b.kind());
        if same_kind && matches!((&self.current, &next), (Some(a), Some(b)) if new_words(a, b)) {
            if let Some(old) = self.current.clone() {
                self.old_full = Some(self.full(&old));
                self.let_go(old);
            }
            self.content_alpha.snap(0.0);
        }
        if !same_kind {
            // On the small island they'd only be in the way.
            if self.doors && !self.calm && next.as_ref().is_some_and(|c| c.big() && self.full(c)) {
                self.doors_at = Some(Instant::now());
            }
            if next.is_some() && !self.calm {
                self.lit_at = Some((0.0, RIM_FLASH));
            }
            if let Some(old) = self.current.take() {
                self.old_full = Some(self.full(&old));
                self.let_go(old);
            }
            self.content_alpha.snap(0.0);
        }
        match next.as_ref().and_then(|c| self.second(c)) {
            Some(second) => {
                self.beside = Some(second);
                self.bubble.to(1.0);
            }
            None => self.bubble.to(0.0),
        }
        match &next {
            Some(content) => {
                let (w, h) = outline_for(self.form, content, self.full(content), &self.ruler);
                self.w.to(w);
                self.h.to(h);
                self.alpha.to(1.0);
                self.content_alpha.to(1.0);
                match content {
                    Content::Volume { level: Some(l), .. } | Content::Level { level: l, .. } => {
                        self.level.to(*l);
                        // Up, the ghost goes with it; down, it falls behind.
                        if *l >= self.trail.value {
                            self.trail.snap(*l);
                        } else {
                            self.trail.to(*l);
                        }
                    }
                    Content::Activity(a) => match a.progress {
                        Some(p) if same_kind && !self.calm => self.progress.to(p),
                        Some(p) => self.progress.snap(p),
                        None => {}
                    },
                    // The desktops' light glides along from where it was.
                    Content::Space { current, .. } if same_kind && !self.calm => self.space_at.to(*current as f32),
                    Content::Space { current, .. } => self.space_at.snap(*current as f32),
                    Content::Scrub { position: Some(p), duration: Some(d), .. } if *d > 0.0 => self.progress.to((*p / *d) as f32),
                    Content::NowPlaying(NowPlaying { position: Some(p), duration: Some(d), .. }) if *d > 0.0 => self.progress.to((*p / *d) as f32),
                    _ => {}
                }
                if !same_kind {
                    if let Content::Volume { level: Some(l), .. } | Content::Level { level: l, .. } = content {
                        self.level.snap(*l);
                        self.trail.snap(*l);
                    }
                    if let Content::Scrub { position: Some(p), duration: Some(d), .. } | Content::NowPlaying(NowPlaying { position: Some(p), duration: Some(d), .. }) = content {
                        if *d > 0.0 {
                            self.progress.snap((*p / *d) as f32);
                        }
                    }
                }
            }
            None => {
                // The body goes back the way it came.
                self.content_alpha.to(0.0);
                match self.form {
                    Form::Clamp | Form::Vee => self.h.to(0.0),
                    Form::Shutter | Form::Elbow => {
                        self.h.to(6.0);
                        self.alpha.to(0.0);
                    }
                }
                // With reduced motion it fades as it came, in every form.
                if self.calm {
                    self.alpha.to(0.0);
                }
            }
        }
        self.current = next;
    }

    pub fn step(&mut self, dt: f32, now: Instant) {
        for s in [
            &mut self.w,
            &mut self.h,
            &mut self.shake,
            &mut self.alpha,
            &mut self.bubble,
            &mut self.content_alpha,
            &mut self.level,
            &mut self.trail,
            &mut self.progress,
            &mut self.page,
            &mut self.space_at,
        ] {
            s.step(dt);
        }
        let out = self.awake_aim();
        if self.calm {
            self.awake_out.snap(out);
        } else if self.awake_out.target != out {
            self.awake_out.to(out);
        }
        self.awake_out.step(dt);
        {
            let _wheel = motion::felt(self.wheel_motion);
            self.ring_pos.step(dt);
            self.unit.step(dt, now);
        }
        {
            let _switcher = motion::felt(self.switch_motion);
            self.switcher.step(dt);
            self.stack.borrow_mut().step(dt);
        }
        // The rim's flash: lit at once, decaying as light does, on the frames'
        // real time as the springs are.
        let ms = dt * 1000.0; // real time: a mass move, the feel in its time
        if let Some((since, _)) = &mut self.lit_at {
            *since += ms;
        }
        self.flash = self.lit_at.map_or(0.0, |(since, peak)| peak * mass::light(since));
        if self.lit_at.is_some_and(|(since, _)| since >= mass::LIGHT_CUT_MS) {
            self.lit_at = None;
        }
        // Waiting on you, the rim flashes for a while (each flash decaying as
        // light does), then stops.
        let waiting = matches!(&self.current, Some(Content::Activity(a)) if a.phase == crate::island::Phase::NeedsYou);
        match (waiting, self.needs_since) {
            (true, None) => self.needs_since = Some(now),
            (false, Some(_)) => self.needs_since = None,
            _ => {}
        }
        if let Some(at) = self.needs_since.filter(|_| !self.calm) {
            let t = motion::feel().ms(now.saturating_duration_since(at).as_secs_f32() * 1000.0);
            if t < motion::NEEDS_PULSE_MS {
                let real = now.saturating_duration_since(at).as_secs_f32() * 1000.0; // real time: a mass move, the feel in its time
                self.flash = self.flash.max(RIM_FLASH * mass::light(real % motion::feel().real(NEEDS_EVERY_MS)));
            }
        }
        // Waiting notices spread under an opened one.
        let stacked = self.expanded
            && ((!self.notices.is_empty() && matches!(self.current, Some(Content::Notice { .. }))) || (self.activities.iter().filter(|a| a.on_island).count() > 1 && matches!(self.current, Some(Content::Activity(_)))));
        self.spread.to(if stacked { 1.0 } else { 0.0 });
        for s in [&mut self.hovered, &mut self.toggle, &mut self.spread].into_iter().chain(self.media_lit.iter_mut()).chain(self.meters.iter_mut()) {
            s.step(dt);
        }
        if self.doors_at.is_some_and(|at| motion::doors(now.saturating_duration_since(at).as_secs_f32() * 1000.0).done) { // real time: a mass move
            self.doors_at = None;
        }
        // What's leaving decays as light does, gone within 120 ms.
        self.old_from.0 += ms;
        let (went, from) = self.old_from;
        if let Some((_, a)) = &mut self.old {
            *a = from * mass::light(went);
            if went >= mass::LIGHT_CUT_MS || self.calm {
                self.old = None;
                self.old_full = None;
            }
        }
    }

    pub fn stack_ref(&self) -> &RefCell<Stack> {
        &self.stack.0
    }

    /// The graphics card isn't there: this stack shows as the flat rail.
    pub fn stack_failed(&mut self) {
        self.switch_style = SwitchStyle::Rail;
        self.switcher.set_spread(false);
        let shows = self.stack.borrow_mut().take();
        if let Some(show) = shows {
            self.switcher.apply(show);
        }
    }

    /// The wheel's window, over the whole screen: wheels, rings and typing as the Unit.
    pub fn draw_wheel(&mut self, g: &Gfx, now: Instant, scale: f32, origin: (i32, i32)) {
        let felt = motion::felt(self.wheel_motion);
        let Self { unit, switcher, covers, icons, .. } = self;
        // One still picture of a ring holds pictures as they stood: when one is
        // made, and when they've finished coming in, it's out of date. Counting
        // the ones made matters when no frame falls inside the fade: "fading"
        // alone would read the same before and after it.
        let arrived = (covers.arrived() + covers.made()) * 2 + u64::from(covers.fading());
        unit.prepare(g, now, self.ring_pos.value, arrived, &mut |g, key| covers.shown(g, key));
        if switcher.active() {
            unit.repaint();
        }
        let kept = unit.keeps();
        if kept {
            g.begin_over();
        } else {
            g.begin();
        }
        unit.draw(g, now, self.dial_battery, self.ring_pos.value, kept, &mut |g, key| covers.shown(g, key));
        drop(felt);
        let _switcher = motion::felt(self.switch_motion);
        switcher.draw(g, scale, origin, &mut |g, key| icons.shown(g, key));
    }

    /// How the switcher takes the pointer and what's behind it.
    pub fn set_switch_look(&mut self, look: super::switcher::SwitchLook) {
        self.switcher.set_look(look);
        self.stack.borrow_mut().set_look(look);
    }

    /// A window switcher is up, the flat rail or the stack.
    pub fn switching(&self) -> bool {
        if self.switch_on_rail() { self.switcher.active() } else { self.stack.active() }
    }

    /// What the pointer is over on the switcher, at `(x, y)` DIPs in its window.
    pub fn switch_hit(&self, x: f32, y: f32) -> Option<super::switcher::SwitchHit> {
        if self.switch_on_rail() { self.switcher.hit(x, y) } else { self.stack.0.borrow().hit(x, y) }
    }

    /// Marks the switcher's card under the pointer; true if that changed.
    pub fn switch_hover(&mut self, hover: Option<usize>) -> bool {
        if self.switch_on_rail() { self.switcher.hover(hover) } else { self.stack.borrow_mut().hover(hover) }
    }

    /// The window at `i` on the switcher.
    pub fn switch_window(&self, i: usize) -> Option<isize> {
        if self.switch_on_rail() { self.switcher.hwnd(i) } else { self.stack.0.borrow().hwnd(i) }
    }

    /// The rail (or the Spread, which is drawn as it is) is the one up, not
    /// the stack.
    pub fn switch_on_rail(&self) -> bool {
        matches!(self.switch_style, SwitchStyle::Rail | SwitchStyle::Spread)
    }

    /// Wheels move less (Settings, or Windows' animation effects off).
    pub fn set_calm(&mut self, calm: bool) {
        // The wheel's pictures of itself were made with or without the motion.
        if self.unit.calm != calm {
            self.unit.forget();
        }
        self.unit.calm = calm;
        self.switcher.set_calm(calm);
        self.stack.borrow_mut().calm = calm;
        self.calm = calm;
        motion::set_feel(self.motion, calm);
    }

    /// How many times bigger the overlays are drawn. The windows take care of
    /// that for everything else; the wheel fills its own share of the screen.
    pub fn set_ui(&mut self, ui: f32) {
        self.unit.sofa = ui;
    }

    /// The body the theme asks for.
    pub fn set_form(&mut self, theme: &Theme) {
        let form = theme.island_form;
        self.doors = theme.island_doors;
        self.motion = theme.motion;
        self.set_apart(theme, theme);
        self.ruler.set_theme(theme);
        motion::set_feel(self.motion, self.calm);
        self.comet = theme.comet;
        if form == self.form {
            return;
        }
        self.form = form;
        self.doors_at = None;
        self.retarget();
    }

    /// How the wheel and Alt+Tab move, whose looks may be their own.
    pub fn set_apart(&mut self, wheel: &Theme, switcher: &Theme) {
        self.wheel_motion = wheel.motion;
        self.switch_motion = switcher.motion;
        self.chosen_style = switcher.switcher_style;
        // An open switcher finishes as it started.
        if !self.switcher.active() && !self.stack.active() {
            self.switch_style = self.chosen_style;
        }
    }

    /// Hangs from the very top of the screen.
    pub fn docked(&self) -> bool {
        form::docked(self.form)
    }

    /// The doors now: how shut, whether the new content is what's behind
    /// them yet, and their impact's light at the edges.
    fn doors_now(&self, now: Instant) -> motion::Doors {
        let Some(at) = self.doors_at else { return motion::Doors { closed: 0.0, met: true, flash: 0.0, done: true } };
        motion::doors(now.saturating_duration_since(at).as_secs_f32() * 1000.0) // real time: a mass move
    }

    /// The wheel wants its window on screen (or is still fading out).
    pub fn wheel_wanted(&self) -> bool {
        self.wheel.is_some() || self.switcher.active()
    }

    /// A wheel is up that the pointer drives.
    pub fn wheel_pointer(&self) -> bool {
        self.wheel.as_ref().is_some_and(|w| w.pointer)
    }

    /// The wheel has faded out: its window can hide.
    pub fn wheel_gone(&self) -> bool {
        self.wheel.is_none() && !self.unit.active() && !self.switcher.active()
    }

    pub fn draw(&mut self, g: &Gfx, now: Instant) {
        let tk = g.theme.clone();
        self.last_scale = g.scale;
        g.begin();
        let alpha = self.alpha.value.clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let shape = self.shape_now();
        let doors_now = self.doors_now(now);
        let (closed, changed) = (doors_now.closed, doors_now.met);

        // It comes out from behind the island, so it goes down first.
        let out = self.bubble.value.clamp(0.0, 1.0);
        let bubble = (out > 0.01 && self.beside.is_some()).then(|| self.bubble_at(shape, out));
        if let Some(r) = bubble {
            form::plate(g, self.form, r, alpha * out);
        }

        // Opened, the notices waiting their turn stack under this one, and
        // spring apart as it opens.
        let spread = self.spread.value.clamp(0.0, 1.2);
        if spread > 0.01 {
            let waiting = match &self.current {
                Some(Content::Activity(_)) => self.activities.iter().filter(|a| a.on_island).count().saturating_sub(1),
                _ => self.notices.len(),
            }
            .min(2);
            for i in (1..=waiting).rev() {
                let k = i as f32;
                let inset = 12.0 * k;
                let r = rect(shape.left + inset, shape.top + (4.0 + 8.0 * spread) * k, shape.right - shape.left - inset * 2.0, shape.bottom - shape.top);
                form::plate(g, self.form, r, alpha * spread.min(1.0) * (0.8 - 0.25 * k));
            }
        }
        let alarm = self.current.as_ref().is_some_and(Content::alarm);
        form::body(g, self.form, shape, self.flash, alarm, alpha);
        // The bubble has its glass all the way out, not only once it's clear.
        if let Some(r) = bubble {
            form::blur_behind(g, self.form, &[shape, r], alpha);
        }
        let hover = self.hovered.value.clamp(0.0, 1.0);
        if hover > 0.01 {
            form::rim(g, self.form, shape, alpha * 0.6 * hover);
        }

        let well = form::well_rect(self.form, shape);
        g.push_clip(well);
        // What's leaving rises a little as it fades, and what's coming rises
        // into its place; behind the doors they simply change.
        let calm = self.calm;
        let scale = self.last_scale;
        let lift = |a: f32| if calm { 0.0 } else { on_pixels((1.0 - a.clamp(0.0, 1.0)) * 5.0, scale) };
        let moved = |g: &Gfx, dy: f32| g.transform(windows_numerics::Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: dy });
        if let Some((old, a)) = self.old.clone() {
            // Behind the doors the old state stays until they meet.
            let doors = self.doors_at.is_some();
            let a = if doors { 1.0 } else { a };
            if !doors || !changed {
                self.full_override = self.old_full;
                moved(g, if doors { 0.0 } else { -lift(a) });
                self.content(g, &old, well, a.clamp(0.0, 1.0) * alpha, now);
                g.transform(windows_numerics::Matrix3x2::identity());
                self.full_override = None;
            }
        }
        if let Some(current) = self.current.clone() {
            if changed {
                let doors = self.doors_at.is_some();
                let a = if doors { 1.0 } else { self.content_alpha.value };
                moved(g, if doors { 0.0 } else { lift(a) });
                self.content(g, &current, well, a.clamp(0.0, 1.0) * alpha, now);
                g.transform(windows_numerics::Matrix3x2::identity());
            }
        }
        g.pop_clip();
        form::doors(g, self.form, shape, closed, doors_now.flash, alpha);

        if let Some(r) = bubble {
            self.bubble_content(g, r, alpha * out, now);
        }

        // A comet across the island as a notice arrives.
        if tk.comet && !self.calm && matches!(self.current, Some(Content::Notice { .. })) {
            if let Some((_, at)) = &self.passing {
                // Its path as before; its travel a Medium move, its streak
                // fading as it goes.
                let travel = Move::new(Class::Medium);
                let since = now.saturating_duration_since(*at).as_secs_f32() * 1000.0; // real time: a mass move
                let p = travel.at(since);
                if since < travel.ms {
                    let w = shape.right - shape.left;
                    let x = shape.left - 60.0 + (w + 120.0) * p;
                    let y = shape.top + (shape.bottom - shape.top) * (0.3 + 0.2 * p);
                    for (len, width, share) in [(140.0, 6.0, 0.12), (90.0, 3.0, 0.35), (40.0, 1.5, 0.9)] {
                        g.line((x - len, y - len * 0.08), (x, y), tk.ink, share * alpha * (1.0 - p), width);
                    }
                    g.fill_round(rect(x - 3.0, y - 3.0, 6.0, 6.0), 3.0, tk.ink, alpha * (1.0 - p));
                }
            }
        }

        // Notices waiting their turn, as a count beside the one on show.
        let mut right = bubble.map_or(shape.right, |r| r.right);
        let waiting = match &self.current {
            Some(Content::Notice { .. }) => self.notices.len(),
            Some(Content::Activity(_)) => self.activities_waiting(),
            _ => 0,
        };
        if waiting > 0 {
            let cy = (shape.top + shape.bottom) / 2.0;
            let pip = rect(right + 8.0, cy - 9.0, 26.0, 18.0);
            g.fill_round(pip, 0.0, tk.screen, 0.9 * alpha);
            g.stroke_round(pip, 0.0, tk.line_strong, alpha, 1.0);
            g.center(&format!("+{waiting}"), &g.fonts.tiny, pip, tk.ink, alpha);
            right = pip.right;
        }
        // Kept awake: a small mark on the free side, with until when where
        // there's room for the words.
        let out = self.awake_out.value.clamp(0.0, 1.0);
        if out > 0.01 {
            let (until, alpha) = (&self.awake_words, alpha * out);
            let cy = (shape.top + shape.bottom) / 2.0;
            let words = g.width_of(until, &g.fonts.tiny) + 9.0;
            let says = shape.left - AWAKE_GAP - (AWAKE_ICON + words) > 2.0;
            let w = AWAKE_ICON + if says { words } else { 0.0 };
            // It comes out from the island's edge.
            let pip = rect(shape.left - AWAKE_GAP * (2.0 * out - 1.0) - w, cy - 9.0, w, 18.0);
            g.fill_round(pip, 0.0, tk.screen, 0.9 * alpha);
            g.stroke_round(pip, 0.0, tk.line_strong, alpha, 1.0);
            g.icon("awake", pip.left + AWAKE_ICON / 2.0, cy, 11.0, tk.accent, alpha);
            if says {
                g.left(until, &g.fonts.tiny, rect(pip.left + AWAKE_ICON + 2.0, pip.top, words - 2.0, 18.0), tk.ink, alpha);
            }
        }
        // Privacy dots float beside anything else on the island.
        if (self.mic || self.camera) && !matches!(self.current, Some(Content::Dots)) {
            let (mut dx, dy) = (right + 12.0, (shape.top + shape.bottom) / 2.0);
            for (on, rgb) in [(self.mic, tk.accent), (self.camera, tk.good)] {
                if on {
                    g.fill_round(rect(dx - 4.0, dy - 4.0, 8.0, 8.0), 0.0, rgb, alpha);
                    dx += 13.0;
                }
            }
        }
    }

}

