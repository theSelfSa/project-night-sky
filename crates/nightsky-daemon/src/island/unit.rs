//! The wheel as a machine from 80s and 90s mecha anime ("Unit"), in the Ghost
//! palette, over the whole screen: armour plates with black outlines and two
//! flat tones of shading, a bezel that turns a detent per notch, a screen
//! behind an iris shutter naming the choice, and panels in the screen's
//! corners (the time left before it closes by itself, a trace of the knob).
//! It is an overlay in the island's material: Windows frosts the screen behind
//! the disc, so its colour and light stay but no sharp detail competes, and
//! everything you read sits on a solid part. Parts move on stiff springs, and some in held steps, as cel
//! animation did. Wheels, rings and typing all wear it.
//!
//! Everything is drawn in design units with (0, 0) in the middle of the screen,
//! scaled to a share of its height; the corner panels are drawn at the island's
//! own scale. Only flat fills and outlines, no blur; one layer only while the
//! whole unit fades, so it fades as one group.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use nightsky_engine::{TypingView, WheelItem, WheelView};
use nightsky_theme::{Atmosphere, Centre, Digits, Form, Theme};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_LINEAR, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, ID2D1Bitmap1};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
use windows_numerics::Matrix3x2;

use super::gfx::{Gfx, Shown, place, rect};
use super::flair;
use super::kit::*;
use super::mass::{self, Class, Move};
use super::motion::{self, SCREEN_MS};
use nightsky_theme::mix;
use super::spring::Spring;

/// How much of the screen's height the wheel takes.
const FILL: f32 = 0.48;
/// The most of it the wheel takes at a Sofa size, with room for the armour's crest.
const MOST_FILL: f32 = 0.92;
/// How big a design unit has to be at a Sofa size, in real DIPs, for the wheel's
/// smallest words to be 13 and its names over 16.
const SOFA_UNIT: f32 = 13.0 / 9.0;

const IRIS: f32 = 108.0;
/// How long ago the name on the screen changed, before the knob has turned:
/// long enough for any name to have typed, sorted or rolled in whole.
const NAME_SETTLED_MS: f32 = 60_000.0;
const MECH: f32 = 140.0;
const PLATE_IN: f32 = 146.0;
const PLATE_OUT: f32 = 224.0;
const BEZEL_IN: f32 = 238.0;
const BEZEL_OUT: f32 = 262.0;
/// Rotating rings: where their cells sit, and at most how many show.
const CELLS: f32 = 184.0;
const CELLS_SHOWN: usize = 9;


/// The knob's trace: how many samples it shows and how many it takes a second.
const TRACE_LEN: usize = 86;
const TRACE_RATE: f32 = 120.0;
/// How long after a notch the last of what it set moving has stopped.
const NOTCH_MS: f32 = 400.0;
/// Room round the bezel in a picture of the wheel: its edge, and the crest.
const STILL_MARGIN: f32 = 44.0;

/// The lock comes onto the plate this far into the wheel's opening (the
/// feel's time), as a Detent: on it, its lamp lit, by 240 ms in Snap.
const LOCK_AT: f32 = 120.0;
/// As the last plate lands the whole unit takes the blow: a jolt this far
/// (DIPs), out and back in a third of a Detent's time.
const JUDDER: f32 = 4.0;

const FIRE_MS: f32 = 640.0;
/// Closing without a choice (the feel's ms): the iris and the plates go
/// from the start, the plates at most this far apart, the chosen one last
/// and all within the spread; the unit fades out as one group from
/// `CLOSE_FADE_AT`, over the shut iris. Gone by 200 ms in Snap.
const CLOSE_EACH: f32 = 6.0;
const CLOSE_SPREAD: f32 = 20.0;
const CLOSE_FADE_AT: f32 = 100.0;
/// In Calm it holds, then goes in one frame.
const CALM_CLOSE_AT: f32 = 60.0;
/// A wheel carried on from the one before starts this far in: its chassis
/// is already up, so it doesn't fade in again.
const CARRY_MS: u64 = 60;
/// Light comes from the top left.
const LIGHT: f32 = -135.0;
/// Typing's keys, where they sit on the dial in your hand: the finger keys,
/// then Space and Delete.
const KEY_ANGLES: [f32; 7] = [-124.0, -90.0, -56.0, -8.0, 26.0, 188.0, 152.0];


/// Finds a ring item's picture (by its key) as a bitmap with its size and how far in it has faded.
pub type Pictures<'a> = dyn FnMut(&Gfx, &str) -> Option<Shown> + 'a;

/// Pictures of what doesn't move on a wheel left alone, so a frame only has to
/// draw what does: the bezel, plates and lock, then the machinery and screen. The
/// lock's lamp goes between them, as it blinks.
struct Still {
    /// What they were drawn for, the theme held so its address stays its own.
    key: StillKey,
    _theme: Arc<Theme>,
    back: ID2D1Bitmap1,
    front: ID2D1Bitmap1,
    place: D2D_RECT_F,
}

#[derive(Clone, Copy, PartialEq)]
struct StillKey {
    renderer: u64,
    theme: *const Theme,
    /// Screen size, scale, the bezel's turn and a ring's position, as bits.
    measures: [u32; 5],
    sel: usize,
    view: u64,
    pictures: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Gone,
    Open,
    /// An item was chosen: it rams out and leaves.
    Fire,
    /// Closed without choosing.
    Close,
}

pub struct Unit {
    phase: Phase,
    t0: Instant,
    view: WheelView,
    /// Slots: 0 is Cancel, items follow.
    sel: usize,
    prev: usize,
    notch_at: Option<Instant>,
    /// Where the choice is, in degrees, kept continuous.
    angle: Spring,
    bezel: Spring,
    ext: Vec<Spring>,
    /// When it closes by itself (`None` while its key is held).
    closes_at: Option<Instant>,
    fired: Option<usize>,
    trace: VecDeque<f32>,
    /// The next sample of the trace, counted from when the wheel opened.
    trace_next: u32,
    /// Goes up with each change to what the wheel shows.
    view_changes: u64,
    still: Option<Still>,
    /// Whole frames drawn from the pictures. Both of the window's buffers have
    /// one after two, and from then on only what ticks over has to change.
    still_frames: u8,
    /// Slot 0, in front of the view's own items.
    cancel: WheelItem,
    /// Film grain, and the renderer it was made on.
    grain: Option<(ID2D1Bitmap1, u64)>,
    /// The theme's print dots, for the renderer and theme they were made for.
    halftone: Option<(ID2D1Bitmap1, u64, usize)>,
    /// Something in the theme keeps moving while the wheel is open (weather,
    /// veins, a hand-drawn boil). At rest it's drawn over the still pictures,
    /// every frame and whole.
    lively: bool,
    /// Quieter motion: fades instead of slams, no flashes or grain.
    pub calm: bool,
    /// Tests draw a resting wheel whole, to hold its pictures up against.
    #[cfg(test)]
    pub(super) whole: bool,
    console: bool,
    /// How many times bigger the overlays are drawn.
    pub sofa: f32,
}

fn slot_angle(i: usize, slots: usize) -> f32 {
    -90.0 + i as f32 * 360.0 / slots.max(1) as f32
}
fn slot_of(view: &WheelView) -> usize {
    view.index.map_or(0, |i| i + 1)
}

/// How many DIPs a design unit is, on a screen `vh` DIPs tall at a scale `sofa`
/// times the usual one. The wheel's size follows the screen, so unlike what's
/// laid out in DIPs it has to be told to grow.
fn wheel_scale(vh: f32, sofa: f32) -> f32 {
    let full = vh / (2.0 * BEZEL_OUT);
    if sofa <= 1.0 {
        return full * FILL;
    }
    (full * FILL * sofa).max(SOFA_UNIT / sofa).min(full * MOST_FILL)
}

/// A corner panel's size, and how far it sits from the screen's edges.
const PANEL: (f32, f32) = (148.0, 60.0);
const PANEL_MARGIN: f32 = 20.0;
/// Past the last panel: a kept frame's part that isn't one.
const NO_PANEL: usize = 4;

/// Where corner panel `i` is, from the middle of a screen `hw` by `hh` to its
/// edges, with `slide` of the way still to come in from the side.
fn corner(i: usize, hw: f32, hh: f32, slide: f32) -> (f32, f32) {
    let (w, h, m) = (PANEL.0, PANEL.1, PANEL_MARGIN);
    let x = if i.is_multiple_of(2) { -hw + m - 170.0 * slide } else { hw - m - w + 170.0 * slide };
    (x, if i < 2 { -hh + m } else { hh - m - h })
}

/// The lock's lamp beside a lock at `(x, y)`, half `s2` across.
fn lock_lamp((x, y, s2): (f32, f32, f32)) -> D2D_RECT_F {
    rect(x - s2 - 1.0, y - s2 - 15.0, 10.0, 10.0)
}

/// Drawing the wheel in a picture of it, with its middle at (cx, cy).
fn in_picture(g: &Gfx, k: f32, cx: f32, cy: f32) -> Draw<'_> {
    let d = Draw { g, p: &g.theme, base: place(k, k, 0.0, cx, cy) };
    d.reset();
    d
}

/// Kanji for the names Project Night Sky's own wheels use.
fn kanji(label: &str) -> Option<&'static str> {
    Some(match label {
        "Cancel" => "取消",
        "Switch" => "切替",
        "Apps" => "起動",
        "Type" => "入力",
        "Windows" => "窓",
        "Show desktop" => "机上",
        "Sound" => "音響",
        "Games" => "遊戯",
        "Tools" => "工具",
        "Taskbar" => "基盤",
        "Dashboard" => "計器",
        "Settings" => "設定",
        "Power" => "電源",
        "Brightness" => "輝度",
        "Pointer" => "指針",
        "Timer" => "時限",
        "Screenshot" => "撮影",
        "Wallpaper" => "壁紙",
        "Calculator" => "計算",
        "Magnifier" => "拡大",
        "Voice typing" => "音声",
        "Layout" => "配置",
        "Maximise" => "最大",
        "Minimise" => "最小",
        "Close" | "Close window" => "閉",
        "Restart" => "再起",
        "Shut down" => "停止",
        "Sleep" => "休止",
        "Lock" => "施錠",
        "Sign out" => "退出",
        "Play" | "Play / pause" | "Pause" | "Playing" => "再生",
        "Paused" => "停",
        "Next" => "次",
        "Previous" => "前",
        "Full screen" => "全画",
        "Captions" => "字幕",
        "Like" => "好",
        "Zoom" => "拡縮",
        "Tabs" => "頁",
        "Refresh" => "更新",
        "More" => "他",
        "Theater" => "劇場",
        "Mute" => "消音",
        "Speed" => "速度",
        "Audio track" => "音声",
        "Skip intro" => "飛越",
        "Pop out" => "分離",
        "From the start" => "頭出",
        "Page back" => "戻",
        "Page forward" => "進",
        "Spaces" => "空間",
        "Shuffle" => "混合",
        "Repeat" => "反復",
        "Lyrics" => "歌詞",
        "Queue" => "順番",
        "Search" => "検索",
        "Address bar" => "住所",
        "New tab" => "新頁",
        "Close tab" => "閉頁",
        "Desktops" => "画面",
        "Size" => "寸法",
        "Position" => "位置",
        "Pick and layout" | "Pick and lay out" => "選択",
        _ => return None,
    })
}

impl Unit {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            phase: Phase::Gone,
            t0: now,
            view: WheelView::default(),
            sel: 0,
            prev: 0,
            notch_at: None,
            angle: Spring::mass(-90.0, Class::Detent),
            bezel: Spring::mass(0.0, Class::Detent),
            ext: Vec::new(),
            closes_at: None,
            fired: None,
            trace: VecDeque::new(),
            trace_next: 0,
            view_changes: 0,
            still: None,
            still_frames: 0,
            cancel: WheelItem { label: "Cancel".into(), icon: "close".into(), enabled: true, ..Default::default() },
            grain: None,
            halftone: None,
            lively: false,
            calm: false,
            #[cfg(test)]
            whole: false,
            console: false,
            sofa: 1.0,
        }
    }

    /// Milliseconds since it opened or closed, as its parts live them.
    fn ms(&self, now: Instant) -> f32 {
        motion::feel().ms(now.saturating_duration_since(self.t0).as_secs_f32() * 1000.0)
    }

    /// On screen, or still finishing its way off.
    pub fn active(&self) -> bool {
        self.phase != Phase::Gone
    }

    /// Off at once (the dial was handed back, a game went full screen).
    pub fn cut(&mut self) {
        self.phase = Phase::Gone;
    }

    pub fn forget(&mut self) {
        self.grain = None;
        self.still = None;
    }

    /// Something else was drawn over it, so the whole wheel is drawn again.
    pub fn repaint(&mut self) {
        self.still_frames = 0;
    }

    /// The window already holds the wheel: a frame only has to change what ticks.
    pub fn keeps(&self) -> bool {
        self.still.is_some() && self.still_frames >= 2 && !self.lively
    }

    /// At rest, part of the theme still moves all over the wheel.
    pub fn lively(&self) -> bool {
        self.lively && self.phase == Phase::Open
    }

    fn slots(&self) -> usize {
        self.view.items.len() + 1
    }

    /// A wheel of plates, not keys or a ring of pictures.
    fn plated(&self) -> bool {
        self.view.typing.is_none() && !self.view.rotating
    }

    fn plate_angles(&self) -> Vec<f32> {
        let slots = self.slots();
        (0..slots).map(|i| slot_angle(i, slots)).collect()
    }

    /// A wheel to show: a new one comes up; the same one follows the knob.
    pub fn show(&mut self, view: &WheelView, now: Instant) {
        let same = self.phase == Phase::Open
            && view.title == self.view.title
            && view.items.len() == self.view.items.len()
            && view.rotating == self.view.rotating
            && view.typing.is_some() == self.view.typing.is_some();
        let slot = slot_of(view);
        self.closes_at = view.closes_in.map(|ms| now + std::time::Duration::from_millis(ms));
        // Straight on from the wheel it was chosen on (a ring from the System
        // wheel): the unit stays up, and only what's on its face changes.
        let carried = matches!(self.phase, Phase::Fire | Phase::Close) && !self.calm;
        if !same {
            self.phase = Phase::Open;
            self.t0 = if carried { now.checked_sub(std::time::Duration::from_millis(CARRY_MS)).unwrap_or(now) } else { now };
            self.fired = None;
            self.view = view.clone();
            self.sel = slot;
            self.prev = slot;
            self.notch_at = None;
            self.angle.snap(slot_angle(slot, self.slots()));
            // A new wheel spins up; one carried on keeps turning where it was.
            if !carried {
                let b = self.bezel.target;
                self.bezel.snap(b - 30.0);
                self.bezel.to(b);
            }
            self.ext = (0..self.slots()).map(|_| Spring::mass(0.0, Class::Detent)).collect();
            self.trace_next = 0;
            self.view_changes += 1;
            return;
        }
        if *view != self.view {
            self.view_changes += 1;
        }
        if slot != self.sel {
            let total = self.slots() as f32;
            let mut steps = (slot as f32 - self.sel as f32).rem_euclid(total);
            if steps > total / 2.0 {
                steps -= total;
            }
            self.prev = self.sel;
            self.sel = slot;
            self.notch_at = Some(now);
            let target = slot_angle(slot, self.slots());
            self.angle.to(self.angle.target + wrap(target - self.angle.target));
            self.bezel.to(self.bezel.target + steps.signum() * 6.0);
        }
        self.view = view.clone();
    }

    /// It closed: by choosing (it fires) or not (it shuts).
    pub fn end(&mut self, chosen: bool, now: Instant) {
        if self.phase != Phase::Open {
            return;
        }
        self.t0 = now;
        if chosen && self.sel != 0 {
            self.phase = Phase::Fire;
            self.fired = Some(self.sel);
        } else {
            self.phase = Phase::Close;
        }
    }

    pub fn step(&mut self, dt: f32, now: Instant) {
        self.angle.step(dt);
        self.bezel.step(dt);
        let (sel, closing) = (self.sel, self.phase == Phase::Close);
        for (i, s) in self.ext.iter_mut().enumerate() {
            s.to(if i == sel && !closing { 1.0 } else { 0.0 });
            s.step(dt);
        }
        let t = self.ms(now);
        let done = match self.phase {
            Phase::Fire => t > if self.calm { 320.0 } else { FIRE_MS },
            Phase::Close => t >= self.gone_ms(),
            _ => false,
        };
        if done {
            self.phase = Phase::Gone;
        }
        if done {
            self.still = None;
        }
        // The knob's trace, by the clock: a slow frame takes in several samples.
        if self.phase == Phase::Open {
            let s = motion::feel().ms(now.saturating_duration_since(self.t0).as_secs_f32() * 1000.0) / 1000.0;
            let oldest = ((s * TRACE_RATE) as u32).saturating_sub(TRACE_LEN as u32);
            self.trace_next = self.trace_next.max(oldest);
            while self.trace_next as f32 / TRACE_RATE <= s + 0.25 / TRACE_RATE {
                self.trace.push_back(self.trace_at(self.trace_next as f32 / TRACE_RATE));
                self.trace_next += 1;
            }
            while self.trace.len() > TRACE_LEN {
                self.trace.pop_front();
            }
        }
    }

    /// The trace at `s` seconds in (the feel's time): a quiet line that jumps on every notch.
    fn trace_at(&self, s: f32) -> f32 {
        let since = self.notch_at.map_or(10.0, |at| (s - motion::feel().ms(at.saturating_duration_since(self.t0).as_secs_f32() * 1000.0) / 1000.0).max(0.0));
        let spike = (-since / 0.14).exp();
        // With reduced motion the line lies still, as the knob does.
        if self.calm {
            return 0.0;
        }
        (s * 16.0).sin() * 2.0 + (s * 71.0).sin() * 0.8 + spike * 22.0 * (since * 340.0).sin()
    }

    /// When the opening stands, everything home (the feel's ms): the last
    /// plate in and the unit's jolt, the lock on with its lamp lit, the iris
    /// and the panels open, the name up. 248 ms in Snap, so a wheel the dial
    /// calls up is usable at once.
    pub(crate) fn stands_ms(&self) -> f32 {
        let f = motion::feel();
        let ms = |c| f.ms(Move::new(c).ms);
        let n = self.slots();
        (fly_from(n / 2, n) + ms(Class::Medium) + f.ms(jolt_ms()))
            .max(LOCK_AT + ms(Class::Detent))
            .max(ms(Class::HeavyOpen))
            .max(SCREEN_IN + ms(Class::Light))
    }

    /// When a close without a choice is gone, nothing drawn (the feel's ms):
    /// the plates in, the iris shut and the unit faded out. 200 ms in Snap,
    /// quicker than the opening.
    pub(crate) fn gone_ms(&self) -> f32 {
        if self.calm {
            return CALM_CLOSE_AT;
        }
        let f = motion::feel();
        let ms = |c| f.ms(Move::new(c).ms);
        let n = self.slots();
        (CLOSE_FADE_AT + ms(Class::Light)).max(close_from(0, n) + ms(Class::HeavyClose))
    }

    /// How much of the unit shows, `t` (the feel's ms) into its phase: it
    /// comes and goes as Light, as one group (Calm: at once).
    fn fade(&self, t: f32) -> f32 {
        match self.phase {
            Phase::Open => light_in(t, 0.0),
            Phase::Close => 1.0 - light_in(t, if self.calm { CALM_CLOSE_AT } else { CLOSE_FADE_AT }),
            _ => 1.0 - light_in(t, if self.calm { 160.0 } else { 500.0 }),
        }
    }

    /// Open, with everything home and nothing left to settle. What still moves
    /// (the trace, the lock's light, the grain, the clock) keeps time at a few
    /// frames a second.
    pub fn at_rest(&self, now: Instant) -> bool {
        let t = self.ms(now);
        let home = self.stands_ms();
        let quiet = self.notch_at.is_none_or(|at| motion::feel().ms(now.saturating_duration_since(at).as_secs_f32() * 1000.0) >= NOTCH_MS);
        self.phase == Phase::Open && t >= home && quiet && self.angle.settled() && self.bezel.settled() && self.ext.iter().all(Spring::settled)
    }

    /// Where the wheel's still pictures go, whole pixels on the screen: their
    /// rectangle in DIPs, and how many pixels across they are.
    fn still_place(&self, g: &Gfx, k: f32) -> (D2D_RECT_F, f32) {
        let (vw, vh) = size(g);
        let half = (BEZEL_OUT + STILL_MARGIN) * k;
        let (left, top) = (((vw / 2.0 - half) * g.scale).floor() / g.scale, ((vh / 2.0 - half) * g.scale).floor() / g.scale);
        let across = (2.0 * half * g.scale).ceil();
        (rect(left, top, across / g.scale, across / g.scale), across)
    }

    /// Before a frame begins: pictures of what's still, if it's worth having them.
    pub fn prepare(&mut self, g: &Gfx, now: Instant, ring_pos: f32, pictures_changes: u64, pictures: &mut Pictures) {
        #[cfg(test)]
        let whole = self.whole;
        #[cfg(not(test))]
        let whole = false;
        if whole || !self.at_rest(now) {
            self.still = None;
            return;
        }
        self.console = g.theme.island_form == Form::Elbow;
        self.make_grain(g);
        let (vw, vh) = size(g);
        let k = wheel_scale(vh, self.sofa);
        let key = StillKey {
            renderer: g.renderer(),
            theme: Arc::as_ptr(&g.theme),
            measures: [vw.to_bits(), vh.to_bits(), g.scale.to_bits(), self.bezel.value.to_bits(), ring_pos.to_bits()],
            sel: self.sel,
            view: self.view_changes,
            pictures: if self.view.rotating { pictures_changes } else { 0 },
        };
        if self.still.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let t = self.ms(now);
        let (place, across) = self.still_place(g, k);
        // A hair under, so that rounding up lands on exactly this many pixels.
        let side = (across - 0.5) / g.scale;
        let (cx, cy) = (vw / 2.0 - place.left, vh / 2.0 - place.top);
        let this = &*self;
        let back = g.offscreen(side, side, |g| {
            let d = in_picture(g, k, cx, cy);
            // Home, the cables hang slack under the plates.
            if d.p.cables && this.plated() && !this.calm {
                flair::cables(&d, &this.plate_angles(), 1.0, MECH, PLATE_IN, 1.0);
            }
            this.back(&d, t, 1.0, ring_pos, pictures);
            if let Some(lock) = this.lock_at(now, t).filter(|_| this.locks(t)) {
                this.lock_frame(&d, lock, 1.0);
            }
        });
        let front = g.offscreen(side, side, |g| {
            let d = in_picture(g, k, cx, cy);
            this.front(&d, now, t, 1.0, 1.0, false, pictures);
            // It holds still with the rest, which saves turning it every frame.
            this.film(&d, t, 1.0);
        });
        self.still_frames = 0;
        self.still = back.zip(front).map(|(back, front)| Still { key, _theme: g.theme.clone(), back, front, place });
    }

    /// Where what ticks over is, in DIPs, and which corner panel each is if any
    /// (`NO_PANEL` otherwise). These are the only parts of a kept frame drawn.
    fn ticking(&self, g: &Gfx, k: f32, now: Instant, t: f32) -> Vec<(D2D_RECT_F, usize)> {
        let (vw, vh) = size(g);
        let (hw, hh) = (vw / 2.0, vh / 2.0);
        let mut parts = Vec::with_capacity(4);
        if g.theme.corner_panels {
            for i in [1, 2] {
                let (x, y) = corner(i, hw, hh, 0.0);
                parts.push((rect(x + hw - 2.0, y + hh - 2.0, PANEL.0 + 4.0, PANEL.1 + 4.0), i));
            }
        }
        // A little over, for soft edges.
        let design = |r: D2D_RECT_F| D2D_RECT_F { left: hw + r.left * k - 2.0, top: hh + r.top * k - 2.0, right: hw + r.right * k + 2.0, bottom: hh + r.bottom * k + 2.0 };
        if let Some(lock) = self.lock_at(now, t).filter(|_| self.locks(t)) {
            parts.push((design(lamp_glow(lock_lamp(lock))), NO_PANEL));
        }
        if self.eyed(g) {
            parts.push((design(rect(-124.0, -144.0, 248.0, 76.0)), NO_PANEL));
        }
        parts
    }

    /// The lock is up in this phase, on this kind of wheel.
    fn locks(&self, t: f32) -> bool {
        let (fire, close) = (self.phase == Phase::Fire, self.phase == Phase::Close);
        self.view.typing.is_none() && !self.view.rotating && !self.console && !close && (!fire || t < 300.0)
    }

    fn eyed(&self, g: &Gfx) -> bool {
        g.theme.island_form == Form::Vee && self.view.typing.is_none()
    }

    fn make_grain(&mut self, g: &Gfx) {
        if self.grain.as_ref().is_none_or(|(_, renderer)| *renderer != g.renderer()) {
            self.grain = if self.calm { None } else { grain(g).map(|bitmap| (bitmap, g.renderer())) };
        }
        let theme = Arc::as_ptr(&g.theme) as usize;
        if self.calm || g.theme.halftone <= 0.0 {
            self.halftone = None;
        } else if self.halftone.as_ref().is_none_or(|(_, renderer, of)| *renderer != g.renderer() || *of != theme) {
            self.halftone = flair::halftone(g, &g.theme).map(|bitmap| (bitmap, g.renderer(), theme));
        }
        let p = &g.theme;
        self.lively = !self.calm && (p.atmosphere != Atmosphere::None || p.veins || p.wobble);
    }

    /// Film grain over the wheel, turned by the clock, and a comic's print dots.
    fn film(&self, d: &Draw, t: f32, a: f32) {
        if let Some((dots, ..)) = &self.halftone {
            d.reset();
            let r = BEZEL_OUT + 4.0;
            // SAFETY: drawing between begin and end.
            unsafe { d.g.dc.DrawBitmap(dots, Some(&rect(-r, -r, 2.0 * r, 2.0 * r)), d.p.halftone.min(1.0) * a, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
        }
        if self.calm || d.p.grain <= 0.0 {
            return;
        }
        if let Some((grain, _)) = &self.grain {
            d.set(place(1.0, 1.0, (twos(t) / 83.0 * 97.0) % 360.0, 0.0, 0.0));
            let r = BEZEL_OUT + 4.0;
            // SAFETY: drawing between begin and end.
            unsafe { d.g.dc.DrawBitmap(grain, Some(&rect(-r, -r, 2.0 * r, 2.0 * r)), d.p.grain * a, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
            d.reset();
        }
    }

    /// Draws the wheel over the whole screen.
    /// `kept`: the window already shows the wheel, so only what ticks is drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, g: &Gfx, now: Instant, battery: Option<u8>, ring_pos: f32, kept: bool, pictures: &mut Pictures) {
        if let Some(glass) = g.glass.as_ref().filter(|_| !kept) {
            glass.clear();
        }
        if self.phase == Phase::Gone {
            return;
        }
        self.make_grain(g);
        self.console = g.theme.island_form == Form::Elbow;
        let t = self.ms(now);
        let (open, fire) = (self.phase == Phase::Open, self.phase == Phase::Fire);
        let calm = self.calm;
        let fade = self.fade(t);
        if fade <= 0.01 {
            return;
        }
        // While it fades the unit is laid whole, then faded as one group: a
        // part over another (the shut iris over its screen) never shows it
        // through. Opaque, it's drawn straight.
        let group = fade < 0.999;
        let a = if group { 1.0 } else { fade };
        // As the last plate lands the whole unit takes the blow, once.
        let shake = if open && !calm && g.theme.judder { self.judder(t) } else { 0.0 };
        let (vw, vh) = size(g);
        let k = wheel_scale(vh, self.sofa);
        let p: &Theme = &g.theme;
        let (wx, wy) = if p.wobble && !calm { flair::wobble(t) } else { (0.0, 0.0) };
        let d = Draw::scaled(g, k, (shake + wx) * k, (shake * 0.4 + wy) * k);
        d.reset();
        let room = (vw / (2.0 * k), vh / (2.0 * k));
        // The panels keep the island's scale, whatever the wheel's size.
        let hud = Draw::hud(g);

        let console = p.island_form == Form::Elbow;
        let iris = if calm || console {
            if open || console { 1.0 } else { 0.0 }
        } else {
            // A heavy shutter: it opens as a Heavy open and falls shut as a Heavy close.
            match self.phase {
                Phase::Open => Move::new(Class::HeavyOpen).at(real_ms(t)),
                Phase::Fire => 1.0 - Move::new(Class::HeavyClose).at(real_ms(t - 260.0)),
                _ => 1.0 - Move::new(Class::HeavyClose).at(real_ms(t)),
            }
        };
        let lock = self.lock_at(now, t).filter(|_| self.locks(t));

        // The disc: Windows blurs the screen behind it, as on the island.
        let disc = surface(g, p.wheel_material, p.frost, p.frost_strength);
        if let (Some(glass), true, false) = (&g.glass, disc.blurred, kept) {
            let (r, s) = (BEZEL_OUT * k, g.scale);
            glass.place((vw / 2.0 - r) * s, (vh / 2.0 - r) * s, 2.0 * r * s, 2.0 * r * s, r * s, fade);
        }
        if group {
            g.transform(Matrix3x2::identity());
            g.push_faded_in(fade, if p.corner_panels { rect(0.0, 0.0, vw, vh) } else { unit_bounds((vw, vh), k) });
            d.reset();
        }
        let ground = |panels: Option<usize>| {
            d.disc(0.0, 0.0, BEZEL_OUT, disc.tint, disc.alpha * a);
            if p.corner_panels {
                hud.reset();
                self.panels(&hud, now, t, a, battery, (vw / 2.0, vh / 2.0), panels);
                d.reset();
            }
        };
        if let Some(still) = &self.still {
            // Everything home: the pictures of it, one pixel to one.
            // A hand-drawn boil moves the pictures by part of a pixel, smoothly.
            let (bx, by) = (wx * k, wy * k);
            let place = D2D_RECT_F { left: still.place.left + bx, top: still.place.top + by, right: still.place.right + bx, bottom: still.place.bottom + by };
            let sampled = if bx == 0.0 && by == 0.0 { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_LINEAR };
            let whole = |bitmap: &ID2D1Bitmap1| {
                g.transform(Matrix3x2::identity());
                // SAFETY: drawing between begin and end.
                unsafe { g.dc.DrawBitmap(bitmap, Some(&place), 1.0, sampled, None, None) };
                d.reset();
            };
            // What keeps moving goes where it does on a wheel drawn whole:
            // veins under the plates, weather over everything.
            let frame = |panels: Option<usize>| {
                ground(panels);
                if p.veins && !calm {
                    flair::veins(&d, t, a);
                }
                whole(&still.back);
                if let Some(lock) = lock {
                    self.lock_light(&d, lock, now, t, a);
                }
                whole(&still.front);
                self.eye(&d, now, a);
                if p.atmosphere != Atmosphere::None && !calm {
                    d.reset();
                    flair::atmosphere(&d, p.atmosphere, t, a);
                }
            };
            if kept {
                for (part, panel) in self.ticking(g, k, now, t) {
                    g.transform(Matrix3x2::identity());
                    g.push_pixels(part);
                    g.clear();
                    d.reset();
                    frame(Some(panel));
                    g.transform(Matrix3x2::identity());
                    g.pop_clip();
                }
            } else {
                frame(None);
            }
            g.transform(Matrix3x2::identity());
            if group {
                g.pop_shape();
            }
            self.still_frames = (self.still_frames + 1).min(2);
            return;
        }
        ground(None);
        let plates = self.plated();
        if p.veins && !calm {
            flair::veins(&d, t, a);
        }
        if p.cables && plates && !calm {
            let pulled = if open { Move::new(Class::Medium).at(real_ms(t - 40.0)) } else { 1.0 };
            flair::cables(&d, &self.plate_angles(), pulled, MECH, PLATE_IN, a);
        }
        self.back(&d, t, a, ring_pos, pictures);
        if p.trails && plates && !calm {
            flair::trail(&d, self.angle.value, self.angle.target, PLATE_OUT + 8.0, a);
        }
        if let Some(lock) = lock {
            self.lock_frame(&d, lock, a);
            self.lock_light(&d, lock, now, t, a);
        }
        self.front(&d, now, t, a, iris, true, pictures);
        if fire && !calm && p.speed_lines {
            self.firing(&d, t, room);
        }
        if p.glitch && !calm {
            let since = self.notch_at.map_or(1000.0, |n| motion::feel().ms(now.saturating_duration_since(n).as_secs_f32() * 1000.0));
            let strength = if open { (1.0 - t / 240.0).max(1.0 - since / 160.0) } else { 1.0 - since / 160.0 };
            flair::glitch(&d, t, clamp01(strength), a);
        }
        if p.atmosphere != Atmosphere::None && !calm {
            d.reset();
            flair::atmosphere(&d, p.atmosphere, t, a);
        }
        self.film(&d, t, a);
        g.transform(Matrix3x2::identity());
        if group {
            g.pop_shape();
        }
    }

    /// What's under the lock: the bezel, and the plates, cells or keys.
    fn back(&self, d: &Draw, t: f32, a: f32, ring_pos: f32, pictures: &mut Pictures) {
        self.bezel_ring(d, a, t);
        if let Some(typing) = &self.view.typing {
            self.keys(d, typing, t, a);
        } else if self.view.rotating {
            self.cells(d, t, a, ring_pos, pictures);
        } else {
            if d.p.kanji {
                self.kanji_ring(d, a);
            } else if d.p.island_form == Form::Elbow {
                self.codes(d, a);
            }
            self.plates(d, t, a);
        }
    }

    /// What's over the lock: the machinery, the screen, the iris and its rim.
    /// `eye`: with the sensor, which moves and so is left out of a still picture.
    #[allow(clippy::too_many_arguments)]
    fn front(&self, d: &Draw, now: Instant, t: f32, a: f32, iris: f32, eye: bool, pictures: &mut Pictures) {
        let (g, p) = (d.g, d.p);
        let core = if let Some(typing) = &self.view.typing {
            d.disc(0.0, 0.0, MECH, p.screen, p.screen_opacity * a);
            grid(d, MECH, a);
            let ta = a * if self.phase == Phase::Open { light_in(t, if self.calm { 0.0 } else { SCREEN_IN }) } else { 1.0 };
            d.reset();
            super::scene::typing_screen(g, p, typing, ta);
            MECH
        } else {
            self.mechanism(d, a);
            // Calm motion keeps the theme's signature off, the still parts with the moving.
            if p.centre != Centre::Plain && !self.calm {
                let spin = t * 0.012;
                let open = if self.phase == Phase::Open { Move::new(Class::Medium).at(real_ms(t - 40.0)) } else { 1.0 };
                flair::centre(d, p.centre, spin, open, a);
                d.reset();
            }
            if eye {
                self.eye(d, now, a);
            }
            self.screen(d, now, t, a, pictures);
            IRIS
        };
        if p.island_form == Form::Vee {
            self.crest(d, a);
        }
        blades(d, iris, a, core);
        d.ring(0.0, 0.0, core + 1.0, d.p.outline, a, 3.0);
        d.arc(core + 3.0, 190.0, 290.0, d.p.ink, 0.3 * a, 1.0);
    }

    /// Sixty armoured blocks on a ring that turns a detent per notch.
    fn bezel_ring(&self, d: &Draw, a: f32, t: f32) {
        let a = a * if self.phase == Phase::Open && !self.calm { light_in(t, 0.0) } else { 1.0 };
        if d.p.island_form == Form::Elbow {
            // A long block of colour beside each control, not sixty armoured
            // ones: its reference number sits on it, and the chosen one lights.
            let slots = self.slots();
            let half = 180.0 / slots as f32;
            for i in 0..slots {
                let deg = slot_angle(i, slots);
                let tone = match i % 3 {
                    0 => d.p.tone_c,
                    1 => d.p.plate_shade,
                    _ => d.p.tone_b,
                };
                let parts = [(deg - half + 1.0, deg + half - 6.0, if i == self.sel { d.p.hot_lit } else { tone }), (deg + half - 5.0, deg + half - 1.0, d.p.tone_a)];
                for (from, to, rgb) in parts {
                    if let Some(shape) = d.g.polygon(&wedge(BEZEL_IN + 2.0, BEZEL_OUT, from, to)) {
                        d.g.fill(&shape, rgb, a);
                    }
                }
            }
            return;
        }
        let rot = self.bezel.value;
        for k in 0..60 {
            let (a0, a1) = (k as f32 * 6.0 + 0.7 + rot, k as f32 * 6.0 + 5.3 + rot);
            let mid = (a0 + a1) / 2.0;
            let light = 0.5 + 0.5 * (mid - LIGHT).to_radians().cos();
            let block = [at(BEZEL_IN, a0), at(BEZEL_OUT, a0), at(BEZEL_OUT, a1), at(BEZEL_IN, a1)];
            if let Some(shape) = d.g.polygon(&block) {
                d.g.fill(&shape, if light > 0.5 { d.p.bezel_lit } else { d.p.bezel_shade }, d.p.plate_opacity * a);
                d.g.stroke(&shape, d.p.outline, a, 1.0);
            }
        }
        d.ring(0.0, 0.0, BEZEL_OUT + 0.5, d.p.outline, a, 2.0);
        d.ring(0.0, 0.0, BEZEL_IN - 0.5, d.p.outline, a, 1.5);
        d.arc(BEZEL_OUT + 2.5, 180.0, 300.0, d.p.ink, 0.4 * a, 1.0);
    }

    /// Kanji set into the bezel, one per position, following its curve and
    /// always the right way up.
    fn kanji_ring(&self, d: &Draw, a: f32) {
        for (i, item) in self.items().enumerate() {
            let Some(k) = kanji(&item.label) else { continue };
            let deg = slot_angle(i, self.slots());
            let (x, y) = at((BEZEL_IN + BEZEL_OUT) / 2.0, deg);
            let lower = deg.rem_euclid(360.0) < 180.0;
            d.set(place(1.0, 1.0, if lower { deg - 90.0 } else { deg + 90.0 }, x, y));
            let on = i == self.sel;
            d.label(k, &d.g.fonts.unit.kanji, rect(-30.0, -11.0, 60.0, 22.0), if on { d.p.signal } else { d.p.soft }, a);
            d.reset();
        }
    }

    /// A reference number in the bezel beside each control, as a console has.
    fn codes(&self, d: &Draw, a: f32) {
        for (i, item) in self.items().enumerate().filter(|(_, item)| !item.empty) {
            let number = item.label.bytes().fold(i as u32 * 131 + 47, |n, b| (n * 31 + u32::from(b)) % 9973);
            let deg = slot_angle(i, self.slots());
            let (x, y) = at((BEZEL_IN + BEZEL_OUT) / 2.0 + 1.0, deg);
            let lower = deg.rem_euclid(360.0) < 180.0;
            d.set(place(1.0, 1.0, if lower { deg - 90.0 } else { deg + 90.0 }, x, y));
            d.g.center(&format!("{:02}-{number:04}", i + 1), &d.g.fonts.unit.stencil, rect(-40.0, -9.0, 80.0, 18.0), if i == self.sel { d.p.hot_ink } else { d.p.plate_ink }, a);
            d.reset();
        }
    }

    /// The armour's crest over the wheel: a gold fin either side of a marked block.
    fn crest(&self, d: &Draw, a: f32) {
        let (top, tip) = (-BEZEL_OUT - 26.0, -BEZEL_OUT + 12.0);
        for s in [-1.0f32, 1.0] {
            let fin = [(s * 72.0, top), (s * 58.0, top), (s * 4.0, tip), (s * 14.0, tip + 10.0)];
            if let Some(shape) = d.g.polygon(&fin) {
                d.g.fill(&shape, d.p.tone_a, a);
                d.g.stroke(&shape, d.p.outline, a, d.p.outline_width);
            }
        }
        let block = [(-16.0, tip - 2.0), (16.0, tip - 2.0), (10.0, tip + 16.0), (-10.0, tip + 16.0)];
        if let Some(shape) = d.g.polygon(&block) {
            d.g.fill(&shape, d.p.tone_b, a);
            d.g.stroke(&shape, d.p.outline, a, d.p.outline_width);
        }
    }

    /// A bearing ring of bolts round the screen, turning against the bezel. On a
    /// console, plain ticks; on the armour, a slit for the sensor.
    fn mechanism(&self, d: &Draw, a: f32) {
        d.ring(0.0, 0.0, (IRIS + MECH) / 2.0, d.p.machine, d.p.plate_opacity * a, MECH - IRIS);
        let rot = -self.bezel.value * 1.5;
        if d.p.island_form == Form::Elbow {
            for k in 0..48 {
                let deg = k as f32 * 7.5 + rot;
                d.g.line(at(IRIS + 9.0, deg), at(IRIS + if k % 4 == 0 { 24.0 } else { 15.0 }, deg), d.p.tone_c, 0.8 * a, 1.5);
            }
            d.ring(0.0, 0.0, MECH - 1.0, d.p.tone_a, a, 2.0);
            return;
        }
        for k in 0..24 {
            let (x, y) = at((IRIS + MECH) / 2.0, k as f32 * 15.0 + rot);
            d.disc(x, y, 3.2, d.p.bolt, a);
            d.ring(x, y, 3.2, d.p.outline, a, 1.0);
            d.disc(x - 0.8, y - 0.8, 1.0, d.p.ink, 0.4 * a);
        }
        d.ring(0.0, 0.0, MECH, d.p.outline, a, 2.0);
        if d.p.island_form == Form::Vee {
            d.arc((IRIS + MECH) / 2.0, -142.0, -38.0, d.p.outline, a, 14.0);
        }
    }

    /// The armour's sensor, sweeping along its slit.
    fn eye(&self, d: &Draw, now: Instant, a: f32) {
        if d.p.island_form == Form::Vee && self.view.typing.is_none() {
            let r = (IRIS + MECH) / 2.0;
            let s = motion::feel().ms(now.saturating_duration_since(self.t0).as_secs_f32() * 1000.0) / 1000.0;
            let eye = if self.calm { -90.0 } else { -90.0 + 46.0 * (s * 1.9).sin() };
            d.arc(r, eye - 11.0, eye + 11.0, d.p.signal, 0.5 * a, 6.0);
            let (x, y) = at(r, eye);
            d.disc(x, y, 5.0, d.p.signal, a);
            d.disc(x, y, 2.0, d.p.hot_ink, a);
        }
    }

    /// Slot by slot: Cancel, then the view's own.
    fn items(&self) -> impl Iterator<Item = &WheelItem> {
        std::iter::once(&self.cancel).chain(&self.view.items)
    }

    fn item(&self, slot: usize) -> Option<&WheelItem> {
        self.items().nth(slot)
    }

    /// How far part `i` of `n` is from home and how solid it is: parts fly
    /// in as Mediums, the chosen one first and the rest a step later each
    /// further round, all home well within [`Unit::stands_ms`]; they leave far side
    /// first, each a Heavy close.
    fn arrival(&self, i: usize, n: usize, t: f32, a: f32) -> (f32, f32) {
        let dist = { let d = (i as i32 - self.sel as i32).rem_euclid(n as i32) as usize; d.min(n - d) };
        match self.phase {
            _ if self.calm => (0.0, a),
            Phase::Open if self.console => (0.0, a * light_in(t, fly_from(dist, n))),
            Phase::Open => {
                let since = real_ms(t - fly_from(dist, n));
                (60.0 * (1.0 - Move::new(Class::Medium).at(since)), if since > 0.0 { a } else { 0.0 })
            }
            Phase::Close => {
                let p = Move::new(Class::HeavyClose).at(real_ms(t - close_from(dist, n)));
                (70.0 * p, a * (1.0 - p))
            }
            _ if self.fired == Some(i) => (0.0, a),
            _ => {
                let p = Move::new(Class::HeavyClose).at(real_ms(t - 300.0 - 12.0 * dist as f32));
                (70.0 * p, a * (1.0 - p))
            }
        }
    }

    /// The unit's jolt as its last plate lands (DIPs): out and back once in
    /// a third of a Detent's time, in the Detent's overtravel shape, never
    /// past rest.
    fn judder(&self, t: f32) -> f32 {
        let since = real_ms(t - fly_from(self.slots() / 2, self.slots())) - Move::new(Class::Medium).ms;
        let q = since / jolt_ms().max(1.0);
        if (0.0..1.0).contains(&q) { JUDDER * 27.0 / 4.0 * q * (1.0 - q) * (1.0 - q) } else { 0.0 }
    }

    /// The armour plates; the chosen one rams outward and turns blood red.
    fn plates(&self, d: &Draw, t: f32, a: f32) {
        let g = d.g;
        let slots = self.slots();
        let half = 180.0 / slots as f32 - 2.0;
        let fire = self.phase == Phase::Fire;
        // The press: the plate rams out as a Detent, flashing and burning as light.
        let since = real_ms(t);
        // A place with nothing in it is a gap: the others stay where they are.
        for (i, item) in self.items().enumerate().filter(|(_, item)| !item.empty) {
            let (slide, pa) = self.arrival(i, slots, t, a);
            if pa <= 0.01 {
                continue;
            }
            let pa = if item.enabled { pa } else { pa * 0.4 };
            let deg = slot_angle(i, slots);
            let firing = fire && self.fired == Some(i);
            if firing && t > 260.0 && !self.calm {
                continue;
            }
            let ext = self.ext.get(i).map_or(0.0, |s| s.value);
            let push = ext * 14.0 + slide + if firing { 22.0 * Move::new(Class::Detent).at(since) } else { 0.0 };
            if firing && d.p.island_form == Form::Vee && !self.calm {
                // Thrusters behind the plate as it launches: lit at once, dying as light.
                let burn = 70.0 * mass::light(since);
                for s in [-0.45f32, 0.45] {
                    let (nozzle, tail) = (PLATE_IN + push + 2.0, PLATE_IN + push - burn);
                    let flare = [at(nozzle, deg + (s - 0.2) * half), at(nozzle, deg + (s + 0.2) * half), at(tail, deg + s * half)];
                    if let Some(shape) = g.polygon(&flare) {
                        g.fill(&shape, d.p.tone_a, pa);
                    }
                }
            }
            let chosen = i == self.sel && wrap(self.angle.value - deg).abs() < 10.0;
            let flash = if firing && !self.calm { mass::light(since) } else { 0.0 };
            plate(d, (i, slots), deg, half, (PLATE_IN + push, PLATE_OUT + push), ext, chosen, flash, pa);
            // With nothing slamming, the press still shows, as a rim that fades.
            if firing && self.calm {
                if let Some(shape) = g.polygon(&plate_points(deg, PLATE_IN + push, PLATE_OUT + push, half, 12.0)) {
                    g.stroke(&shape, d.p.impact, pa * (1.0 - clamp01(t / motion::PRESS_MS)), 2.0);
                }
            }
            // The face lights as the marker comes onto it, not at one point.
            let onto = if i == self.sel { clamp01(1.0 - wrap(self.angle.value - deg).abs() / 16.0) } else { 0.0 };
            let ink = mix(d.p.plate_ink, d.p.hot_ink, onto);
            plate_face(d, &item.icon, &item.label, (deg, half), PLATE_IN + push, ink, pa);
        }
    }

    /// Typing's keys, as plates where they sit on the dial in your hand.
    fn keys(&self, d: &Draw, t: &TypingView, ms: f32, a: f32) {
        let g = d.g;
        let labels: Vec<&str> = t.keys.iter().map(String::as_str).chain(["SPACE", "DELETE"]).collect();
        for (i, (label, deg)) in labels.iter().zip(KEY_ANGLES).enumerate() {
            let (slide, pa) = self.arrival(i, KEY_ANGLES.len(), ms, a);
            if pa <= 0.01 {
                continue;
            }
            // A key held down shows it, as the chosen plate does.
            let held = t.down.get(i).copied().unwrap_or(false);
            plate(d, (i, KEY_ANGLES.len()), deg, 15.0, (PLATE_IN + slide, PLATE_OUT + slide), 0.0, held, 0.0, pa);
            let (lx, ly) = at(PLATE_IN + slide + 38.0, deg);
            d.label(label, &g.fonts.unit.small, rect(lx - 50.0, ly - 9.0, 100.0, 18.0), if held { d.p.hot_ink } else { d.p.plate_ink }, pa);
        }
        // The way out, in the gap at the bottom no key reaches. Only an outline:
        // it's the knob that does it, not a key.
        let (slide, pa) = self.arrival(KEY_ANGLES.len(), KEY_ANGLES.len() + 1, ms, a);
        if pa > 0.01 {
            let (inner, outer) = (PLATE_IN + slide, PLATE_OUT + slide);
            if let Some(shape) = g.polygon(&plate_points(90.0, inner, outer, 15.0, 12.0)) {
                g.stroke(&shape, d.p.line_strong, pa, 1.5);
            }
            plate_face(d, "x", "Cancel", (90.0, 15.0), inner - 7.0, d.p.soft, pa);
            // How, smaller, under its name.
            let (cx, cy) = at(inner + (PLATE_OUT - PLATE_IN) / 2.0, 90.0);
            d.set(place(0.78, 0.78, 0.0, cx, cy + 20.0));
            d.label("PUSH + TURN", &g.fonts.unit.small, rect(-60.0, -8.0, 120.0, 16.0), d.p.dim, pa);
            d.reset();
        }
    }

    /// The lock's moves, each a Detent: closing in on the plate as the wheel
    /// opens, and jumping to the next on each notch. How far each is, and
    /// how long since it last landed (real ms; none while it's on its way).
    fn lock_moves(&self, now: Instant, t: f32) -> (f32, f32, Option<f32>) {
        let come = Move::new(Class::Detent);
        let opening = if self.phase == Phase::Open && !self.calm { real_ms(t - LOCK_AT) } else { f32::INFINITY };
        let notch = self.notch_at.map_or(f32::INFINITY, |n| now.saturating_duration_since(n).as_secs_f32() * 1000.0); // real time: a mass move
        let landed = opening.min(notch) - come.ms;
        (come.at(opening), come.at(notch), (landed >= 0.0).then_some(landed))
    }

    /// Where the lock is: over (x, y), half its size across. None until it's up.
    fn lock_at(&self, now: Instant, t: f32) -> Option<(f32, f32, f32)> {
        let (lt, step, _) = self.lock_moves(now, t);
        if lt <= 0.0 {
            return None;
        }
        let slots = self.slots();
        let from = slot_angle(self.prev, slots);
        let angle = from + wrap(slot_angle(self.sel, slots) - from) * step;
        let (bx, by) = at((PLATE_IN + PLATE_OUT) / 2.0 + 14.0, angle);
        let size = 104.0 * (1.0 + (1.0 - lt) * 0.6) + (1.0 - step) * 10.0;
        Some((bx, by, size / 2.0))
    }

    /// LOCK ON: brackets that jump onto the chosen plate in held steps.
    fn lock_frame(&self, d: &Draw, (bx, by, s2): (f32, f32, f32), a: f32) {
        brackets(d.g, rect(bx - s2, by - s2, s2 * 2.0, s2 * 2.0), 0.0, 11.0, d.p.accent, a, 2.0);
        lock_tab(d.g, bx + s2, by - s2 - 3.0, d.p.accent, d.p.on_accent, a);
    }

    /// The lock's lamp: off while the lock is on its way, on in one frame
    /// as it lands, with a flash decaying as light.
    fn lock_light(&self, d: &Draw, lock: (f32, f32, f32), now: Instant, t: f32, a: f32) {
        let Some(landed) = self.lock_moves(now, t).2 else { return };
        let lamp = lock_lamp(lock);
        d.g.fill_round(lamp, 0.0, d.p.signal, a);
        let flash = if self.calm { 0.0 } else { mass::light(landed) };
        if flash > 0.0 {
            d.g.fill_round(lamp_glow(lamp), 0.0, d.p.signal, 0.5 * flash * a);
        }
    }

    /// A rotating ring: wide armour cells turning round the face under a
    /// marker at the top, the whole picture in view.
    fn cells(&self, d: &Draw, t: f32, a: f32, pos: f32, pictures: &mut Pictures) {
        let g = d.g;
        let total = self.slots();
        let ca = a * if self.phase == Phase::Open && !self.calm { light_in(t, 120.0) } else { 1.0 };
        let step = 360.0 / total.clamp(5, CELLS_SHOWN) as f32;
        let edge = total.min(CELLS_SHOWN) as f32 / 2.0;
        let my = -232.0;
        if let Some(m) = g.polygon(&[(-11.0, my - 6.0), (11.0, my - 6.0), (0.0, my + 6.0)]) {
            g.fill(&m, d.p.signal, a);
            g.stroke(&m, d.p.outline, a, 1.5);
        }
        let mut shown: Vec<(usize, f32)> = (0..total)
            .map(|k| (k, { let x = (k as f32 - pos).rem_euclid(total as f32); if x > total as f32 / 2.0 { x - total as f32 } else { x } }))
            .filter(|(_, x)| x.abs() <= edge + 0.2)
            .collect();
        shown.sort_by(|p, q| q.1.abs().total_cmp(&p.1.abs()));
        for (k, x) in shown {
            let Some(item) = self.item(k) else { continue };
            let near = (1.0 - x.abs()).max(0.0);
            // Items waiting beyond the last cell fade in as they come round.
            let fade = if total > CELLS_SHOWN { 1.0 - clamp01((x.abs() - (edge - 0.6)) / 0.6) } else { 1.0 };
            let ia = ca * fade * if item.enabled { 1.0 } else { 0.4 };
            let fired = self.phase == Phase::Fire && self.fired == Some(k);
            if ia <= 0.01 || (fired && t > 260.0 && !self.calm) {
                continue;
            }
            // The press: the cell rams out as a Detent and flashes as light.
            let lift = if fired { 18.0 * Move::new(Class::Detent).at(real_ms(t)) } else { 0.0 };
            let (cw, ch) = (100.0 + 36.0 * near, 54.0 + 22.0 * near);
            let (cx, cy) = at(CELLS + lift, -90.0 + x * step);
            let (hw, hh, cut) = (cw / 2.0, ch / 2.0, 10.0);
            let pts = [(cx - hw, cy - hh), (cx + hw - cut, cy - hh), (cx + hw, cy - hh + cut), (cx + hw, cy + hh), (cx - hw, cy + hh)];
            let chosen = near > 0.6;
            // It warms as it comes under the marker.
            let hot = clamp01((near - 0.35) / 0.5);
            let cell_ink = mix(d.p.plate_ink, d.p.hot_ink, hot);
            if let Some(s) = g.polygon(&pts.map(|p| (p.0 + 5.0, p.1 + 7.0))) {
                g.fill(&s, BLACK, 0.3 * ia);
            }
            if let Some(shape) = g.polygon(&pts) {
                g.fill(&shape, mix(d.p.plate_shade, d.p.hot_shade, hot), (d.p.plate_opacity + (d.p.hot_opacity - d.p.plate_opacity) * hot) * ia);
                if let Some(lit) = g.polygon(&lit_part(&pts)) {
                    g.fill(&lit, mix(d.p.plate_lit, d.p.hot_lit, hot), d.p.plate_lit_mix * ia);
                }
                let cell = rect(cx - hw + 4.0, cy - hh + 4.0, cw - 8.0, ch - 8.0);
                match item.art.as_ref().and_then(|key| pictures(g, key)) {
                    Some((bitmap, w, h, fade)) => {
                        // It's what shows until the picture has come in.
                        if fade < 1.0 {
                            item_icon(d, item, cx, cy, 1.0, cell_ink, ia * (1.0 - fade));
                        }
                        fitted(g, &bitmap, w, h, cell, ia * fade);
                    }
                    None => item_icon(d, item, cx, cy, 1.0, cell_ink, ia),
                }
                g.stroke(&shape, d.p.outline, ia, d.p.outline_width);
                if chosen {
                    g.stroke(&shape, d.p.signal, ia * (near - 0.6) / 0.4, 1.4);
                }
                // The same press as a plate's: a flash, or with nothing slamming, a rim.
                if fired && !self.calm {
                    g.fill(&shape, d.p.impact, ia * mass::light(real_ms(t)));
                } else if fired && self.calm {
                    g.stroke(&shape, d.p.impact, ia * (1.0 - clamp01(t / motion::PRESS_MS)), 2.0);
                }
            }
            if item.active {
                g.fill_round(rect(cx + hw - 9.0, cy + hh - 9.0, 6.0, 6.0), 0.0, d.p.good, ia);
            }
        }
    }

    /// The screen behind the iris: a title card for the choice, over a grid.
    fn screen(&self, d: &Draw, now: Instant, t: f32, a: f32, pictures: &mut Pictures) {
        let g = d.g;
        d.disc(0.0, 0.0, IRIS, d.p.screen, d.p.screen_opacity * a);
        grid(d, IRIS, a);
        let ta = a * if self.phase == Phase::Open { light_in(t, if self.calm { 0.0 } else { SCREEN_IN }) } else { 1.0 };
        if ta <= 0.01 {
            return;
        }
        let f = &g.fonts.unit;
        let Some(item) = self.item(self.sel.min(self.slots() - 1)) else { return };
        d.label(&self.view.title.to_uppercase(), &f.small, rect(-80.0, -92.0, 160.0, 16.0), d.p.accent, ta);
        g.fill_round(rect(-56.0, -78.0, 112.0, 1.5), 0.0, d.p.accent, ta);
        let since = self.notch_at.map_or(NAME_SETTLED_MS, |n| motion::feel().ms(now.saturating_duration_since(n).as_secs_f32() * 1000.0));
        // Calm shows the whole name at once, in plain figures.
        let digits = if self.calm { Digits::Plain } else { d.p.digits };
        let wipe = if self.calm { 1.0 } else { clamp01(since / flair::wipe_ms(digits)) };
        if self.view.rotating {
            // A ring's screen holds the chosen thing's picture, then its name.
            // The last one's picture crosses over to this one's.
            let cell = rect(-80.0, -72.0, 160.0, 76.0);
            let over = if self.calm { 1.0 } else { clamp01(since / SCREEN_MS) };
            if over < 1.0 {
                if let Some(was) = self.item(self.prev.min(self.slots() - 1)).filter(|_| self.prev != self.sel) {
                    match was.art.as_ref().and_then(|key| pictures(g, key)) {
                        Some((bitmap, w, h, fade)) => fitted(g, &bitmap, w, h, cell, ta * fade * (1.0 - over)),
                        None => item_icon(d, was, 0.0, -34.0, 1.7, d.p.ink, ta * (1.0 - over)),
                    }
                }
            }
            match item.art.as_ref().and_then(|key| pictures(g, key)) {
                Some((bitmap, w, h, fade)) => {
                    fitted(g, &bitmap, w, h, cell, ta * fade * over);
                    g.stroke_round(cell, 0.0, BLACK, ta * fade * over, 1.5);
                }
                None => item_icon(d, item, 0.0, -34.0, 1.7, d.p.ink, ta * over),
            }
            name(d, &item.label, 34.0, 0.62, ta, wipe, (digits, since));
            let place = match self.view.index {
                Some(i) => format!("{:02} / {:02}", i + 1, self.view.items.len()),
                None => format!("-- / {:02}", self.view.items.len()),
            };
            let detail = if item.detail.is_empty() { place } else { format!("{} · {place}", item.detail) };
            d.label(&detail, &f.stencil, rect(-80.0, 70.0, 160.0, 14.0), d.p.soft, ta);
        } else {
            if let Some(k) = kanji(&item.label).filter(|_| d.p.kanji) {
                d.label(k, &f.kanji_big, rect(-80.0, -70.0, 160.0, 32.0), if self.sel == 0 { d.p.dim } else { d.p.signal }, ta);
            }
            name(d, &item.label, 8.0, 1.0, ta, wipe, (digits, since));
            let hint = match () {
                _ if !item.enabled => "NOT SET HERE",
                _ if self.sel == 0 => if self.view.sticky { "CLICK TO CLOSE" } else { "RELEASE TO CLOSE" },
                _ => if self.view.sticky { "CLICK TO RUN" } else { "RELEASE TO RUN" },
            };
            // What it's on now: the view a View slot holds, or a view that's on.
            let state = match () {
                _ if !item.detail.is_empty() => item.detail.to_uppercase(),
                _ if item.active => "ON".to_string(),
                _ => String::new(),
            };
            // What can't be done here says why instead ("No full screen in this pop-out").
            let hint = match () {
                _ if state.is_empty() || self.sel == 0 => hint.to_string(),
                _ if !item.enabled => state,
                _ => format!("{state} · {hint}"),
            };
            d.label(&hint, &f.stencil, rect(-90.0, 54.0, 180.0, 14.0), d.p.soft, ta);
        }
    }

    /// The screen's corners: the wheel's name and the dial's charge, the time
    /// left before it closes by itself, the knob's trace, what the controls do.
    /// `only`: just that panel, of a kept frame.
    #[allow(clippy::too_many_arguments)]
    fn panels(&self, d: &Draw, now: Instant, t: f32, a: f32, battery: Option<u8>, (hw, hh): (f32, f32), only: Option<usize>) {
        let g = d.g;
        let wanted = |i: usize| only.is_none_or(|o| o == i);
        let f = &g.fonts.unit;
        // The corner panels slide in as a Heavy open, and light up as Light.
        let slide = if self.phase == Phase::Open && !self.calm { 1.0 - Move::new(Class::HeavyOpen).at(real_ms(t)) } else { 0.0 };
        let pa = a * if self.phase == Phase::Open && !self.calm { light_in(t, 0.0) } else { 1.0 };
        if pa <= 0.01 {
            return;
        }
        let (w, h) = PANEL;
        let corners = [0, 1, 2, 3].map(|i| corner(i, hw, hh, slide));
        let typing = self.view.typing.is_some();
        let kana = match self.view.title.as_str() {
            "System" => "システム",
            "Type" => "入力",
            _ => "操作盤",
        };
        let titles = [(self.view.title.to_uppercase(), kana), ("AUTO-CLOSE".to_string(), "活動限界"), ("KNOB TRACE".to_string(), "波形"), ("CONTROLS".to_string(), "操作")];
        let glass = surface(g, d.p.panel_material, d.p.panel, d.p.panel_opacity);
        for (i, ((x, y), (title, kana))) in corners.iter().zip(titles.iter()).enumerate().filter(|(i, _)| wanted(*i)) {
            if let (Some(pane), true) = (&g.glass, glass.blurred) {
                let s = g.scale;
                pane.pane(i + 1, (x + hw) * s, (y + hh) * s, w * s, h * s, 0.0, pa);
            }
            panel(d, *x, *y, w, h, title, kana, glass, pa);
        }
        // The wheel and the dial's charge.
        if wanted(0) {
            let (x, y) = corners[0];
            let what = if typing { "UNIT-01 · KEYS".to_string() } else { format!("UNIT-01 · {} POS", self.slots()) };
            g.left(&what, &f.small, rect(x + 7.0, y + 19.0, w - 14.0, 16.0), d.p.ink, 0.9 * pa);
            // No dial here, no gauge for one.
            if let Some(b) = battery {
                g.left("DIAL", &f.stencil, rect(x + 7.0, y + 39.0, 30.0, 14.0), d.p.dim, pa);
                g.fill_round(rect(x + 36.0, y + 43.0, 66.0, 7.0), 0.0, d.p.bezel_lit, pa);
                g.fill_round(rect(x + 36.0, y + 43.0, 66.0 * b as f32 / 100.0, 7.0), 0.0, if b <= 15 { d.p.signal } else { d.p.soft }, pa);
                g.text(&format!("{b}%"), &f.stencil, rect(x + 100.0, y + 39.0, 44.0, 14.0), d.p.ink, pa, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
        }
        // The time left: Eva's activity limit, honestly Project Night Sky's idle timeout.
        if wanted(1) {
            let (x, y) = corners[1];
            let (clock, urgent) = match self.phase {
                Phase::Fire => ("EXEC".to_string(), false),
                _ if typing => ("INPUT".to_string(), false),
                _ => match self.closes_at {
                    None => ("HOLD".to_string(), false),
                    Some(at) => {
                        let left = at.saturating_duration_since(now).as_millis() as u64; // real time: a countdown
                        let seconds = left.div_ceil(1000);
                        (format!("{:02}:{:02}", seconds / 60, seconds % 60), left < 2000)
                    }
                },
            };
            let rgb = if urgent { d.p.signal } else { d.p.ink };
            g.text(&clock, &f.clock, rect(x + 4.0, y + 15.0, w - 10.0, 42.0), rgb, pa, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        // The knob's trace.
        if wanted(2) {
            let (x, y) = corners[2];
            let mid = y + 38.0;
            g.line((x + 7.0, mid), (x + w - 7.0, mid), d.p.bezel_lit, pa, 1.0);
            let mut last: Option<(f32, f32)> = None;
            for (k, v) in self.trace.iter().enumerate() {
                let p = (x + 7.0 + k as f32 * 1.55, mid + v.clamp(-18.0, 18.0));
                if let Some(l) = last {
                    g.line(l, p, d.p.soft, pa, 1.0);
                }
                last = Some(p);
            }
        }
        // The controls.
        if wanted(3) {
            let (x, y) = corners[3];
            let lines = match () {
                _ if typing => ["SPACE · PUT IN", "HOLD · ENTER"],
                _ if self.view.sticky => ["TURN · SELECT", "CLICK · RUN"],
                _ => ["TURN · SELECT", "RELEASE · RUN"],
            };
            for (i, line) in lines.iter().enumerate() {
                g.left(line, &f.small, rect(x + 7.0, y + 19.0 + i as f32 * 17.0, w - 14.0, 16.0), d.p.ink, 0.85 * pa);
            }
        }
    }

    /// Firing: speed lines rushing at the plate, a flash in the wheel, and the
    /// plate flying up to the island.
    fn firing(&self, d: &Draw, t: f32, (hw, hh): (f32, f32)) {
        let g = d.g;
        let Some(fired) = self.fired else { return };
        let deg = slot_angle(fired, self.slots());
        let (fx, fy) = if self.view.rotating { at(CELLS + 20.0, -90.0) } else { at((PLATE_IN + PLATE_OUT) / 2.0 + 30.0, deg) };
        if t < 260.0 {
            let fade = 1.0 - clamp01((t - 120.0) / 140.0);
            let mut s = 1000u64 + (twos(t) as u64 / 42) * 97;
            let mut rnd = || {
                s = s * 16807 % 2147483647;
                s as f32 / 2147483647.0
            };
            let far = hw.max(hh) * 1.6;
            for i in 0..64 {
                let ang = rnd() * 360.0;
                let r0 = 70.0 + rnd() * 80.0;
                let w = 0.25 + rnd() * 0.7;
                let (ax, ay) = at(r0, ang);
                let (bx, by) = at(far, ang - w);
                let (cx, cy) = at(far, ang + w);
                if let Some(line) = g.polygon(&[(fx + ax, fy + ay), (fx + bx, fy + by), (fx + cx, fy + cy)]) {
                    g.fill(&line, if i % 3 == 0 { d.p.ink } else { BLACK }, if i % 3 == 0 { 0.2 } else { 0.5 } * fade);
                }
            }
        }
        // The press's flash in the wheel, as light.
        d.disc(0.0, 0.0, BEZEL_OUT, d.p.ink, 0.22 * mass::light(real_ms(t)));
        // The plate's flight up to the island: its path as it was, its
        // travel a Medium move.
        let (flight, since) = (Move::new(Class::Medium), real_ms(t - 260.0));
        if since > 0.0 && since < flight.ms {
            let e = flight.at(since);
            let target = -hh + 18.0;
            let (x, y) = (fx + (0.0 - fx) * e, fy + (target - fy) * e - (e * std::f32::consts::PI).sin() * 30.0);
            let s = 34.0 * (1.0 - 0.4 * e);
            d.set(place(1.0, 1.0, e * 35.0, x, y));
            g.fill_round(rect(-s / 2.0 + 5.0, -s / 2.0 + 7.0, s, s), 0.0, BLACK, 0.6);
            g.fill_round(rect(-s / 2.0, -s / 2.0, s, s), 0.0, d.p.hot_lit, 1.0);
            g.stroke_round(rect(-s / 2.0, -s / 2.0, s, s), 0.0, BLACK, 1.0, 2.0);
            if let Some(item) = self.item(fired) {
                icon(d, &item.icon, 0.0, 0.0, d.p.hot_ink, 1.0);
            }
            d.reset();
        }
    }
}

/// The plates fly in a step apart, each further round from the chosen one
/// (the feel's ms), and all of them within the spread.
const FLY_EACH: f32 = 12.0;
const FLY_SPREAD: f32 = 48.0;
/// The screen's name comes up as Light this far in (the feel's ms).
const SCREEN_IN: f32 = 100.0;

/// When a plate `dist` steps round from the chosen one of `n` starts flying
/// in (the feel's ms): the chosen one at once.
fn fly_from(dist: usize, n: usize) -> f32 {
    let far = (n / 2).max(1) as f32;
    dist as f32 * FLY_EACH.min(FLY_SPREAD / far)
}

/// When a plate `dist` steps round from the chosen one of `n` starts
/// leaving on a close (the feel's ms): the far ones first, the chosen one last.
fn close_from(dist: usize, n: usize) -> f32 {
    let far = (n / 2).max(1);
    (far - dist.min(far)) as f32 * CLOSE_EACH.min(CLOSE_SPREAD / far as f32)
}

/// The unit's jolt as the last plate lands (real ms): a third of a Detent.
fn jolt_ms() -> f32 {
    Move::new(Class::Detent).ms / 3.0
}

/// Where the unit draws while it fades as one group, room for the crest,
/// the jolt and the plates leaving, around the middle of the screen.
fn unit_bounds((vw, vh): (f32, f32), k: f32) -> D2D_RECT_F {
    let half = (BEZEL_OUT.max(PLATE_OUT + 80.0) + STILL_MARGIN + JUDDER) * k;
    rect(vw / 2.0 - half, vh / 2.0 - half, 2.0 * half, 2.0 * half)
}

/// The feel's `ms` back in real time, as a mass move takes it.
fn real_ms(ms: f32) -> f32 {
    motion::feel().real(ms)
}

/// A fade in as Light, `from` ms (the feel's) on: 0 to 1, at once in Calm.
fn light_in(t: f32, from: f32) -> f32 {
    Move::new(Class::Light).at(real_ms(t - from))
}


/// The lock lamp's flash: a little round it.
fn lamp_glow(lamp: D2D_RECT_F) -> D2D_RECT_F {
    D2D_RECT_F { left: lamp.left - 3.0, top: lamp.top - 3.0, right: lamp.right + 3.0, bottom: lamp.bottom + 3.0 }
}

/// The chosen name, tall like a title card; long names take two lines rather
/// than being squeezed.
/// How tall a plate's icon is, and the gap under it.
const FACE_ICON: f32 = 22.0;
const FACE_GAP: f32 = 3.0;
/// One line of a plate's name.
const FACE_LINE: f32 = 13.0;

/// How wide a plate's name can be, at `deg`, and keep clear of its edges. Names
/// run across the screen while plates point every way: one at the side is as
/// wide as the plate is deep, one at the top as wide as the plate is across.
fn face_room(deg: f32, half: f32) -> f32 {
    let deep = PLATE_OUT - PLATE_IN - 16.0;
    let across = 2.0 * (PLATE_IN + PLATE_OUT) / 2.0 * half.to_radians().sin() - 20.0;
    let (s, c) = deg.to_radians().sin_cos();
    deep * c.abs() + across * s.abs()
}

/// A plate's face: its icon over its name, as one block in the middle of the
/// plate, the same way up at every angle. A name too wide for the room the plate
/// has there is drawn smaller rather than over the icon or past the edge.
fn plate_face(d: &Draw, icon_name: &str, label: &str, (deg, half): (f32, f32), inner: f32, ink: u32, pa: f32) {
    let g = d.g;
    let font = &g.fonts.unit.small;
    let lines = two_lines(&label.to_uppercase(), 11);
    let widest = lines.iter().map(|l| g.width_of(l, font)).fold(0.0f32, f32::max);
    let fit = (face_room(deg, half) / widest.max(1.0)).min(1.0);
    let line = FACE_LINE * fit.max(0.8);
    let block = FACE_ICON + FACE_GAP + line * lines.len() as f32;
    let (cx, cy) = at(inner + (PLATE_OUT - PLATE_IN) / 2.0, deg);
    let top = cy - block / 2.0;
    icon(d, icon_name, cx, top + FACE_ICON / 2.0, ink, pa);
    for (n, text) in lines.iter().enumerate() {
        let y = top + FACE_ICON + FACE_GAP + line * (n as f32 + 0.5);
        d.set(place(fit, fit, 0.0, cx, y));
        d.label(text, font, rect(-60.0, -8.0, 120.0, 16.0), ink, pa);
        d.reset();
    }
}

/// `change`: how the name changes, and how long ago it did.
fn name(d: &Draw, label: &str, y: f32, size: f32, ta: f32, wipe: f32, (digits, since): (Digits, f32)) {
    let g = d.g;
    let font = &g.fonts.unit.title;
    let clean: String = label.chars().filter(|c| !"™®©".contains(*c)).collect();
    let lines = two_lines(&clean, 12);
    // How much of the name has arrived: the whole of it, letters typed so far,
    // or figures still rolling. Each line keeps its place as the whole name's.
    let (arrived, cursor) = flair::shown(digits, &clean, since);
    let rolling = digits == Digits::Nixie;
    let mut left = arrived.chars().count();
    let scale = if lines.len() == 1 { size } else { size.min(0.62) };
    let gap = 40.0 * scale * 1.05;
    let top = y - gap / 2.0 * (lines.len() as f32 - 1.0);
    let mut start = 0usize;
    for (n, line) in lines.iter().enumerate() {
        let count = line.chars().count();
        let here = left.min(count);
        left = left.saturating_sub(count + 1);
        let shown: String = if rolling { arrived.chars().skip(start).take(count).collect() } else { line.clone() };
        start += count + 1;
        let full = g.width_of(line, font);
        let width = (full * scale).max(1.0);
        let fit = (190.0 / width).min(1.0);
        let s = scale * fit;
        let ly = top + gap * n as f32;
        // Letters still to come stay hidden behind a clip at the last one that has.
        let typed = line.chars().take(here).collect::<String>();
        let reach = if here >= count { f32::MAX } else { g.width_of(&typed, font) };
        let clip = |draw: &dyn Fn()| {
            if reach == f32::MAX {
                draw();
            } else {
                g.push_clip(rect(-full / 2.0 - 4.0, -40.0, reach + 4.0, 80.0));
                draw();
                g.pop_clip();
            }
        };
        if shadowed(d.p.ink) {
            d.set(place(s, s * 1.15, 0.0, 1.5, ly + 1.8));
            clip(&|| g.center(&shown, font, rect(-260.0, -26.0, 520.0, 52.0), BLACK, 0.9 * ta));
        }
        if rolling {
            // The tube's glow, a little wider than the figures.
            d.set(place(s * 1.05, s * 1.2, 0.0, 0.0, ly));
            g.center(&shown, font, rect(-260.0, -26.0, 520.0, 52.0), d.p.accent, 0.35 * ta);
        }
        d.set(place(s, s * 1.15, 0.0, 0.0, ly));
        clip(&|| g.center(&shown, font, rect(-260.0, -26.0, 520.0, 52.0), d.p.ink, ta * (0.2 + 0.8 * wipe)));
        if cursor && here < count + 1 && (here > 0 || n == 0) && (here < count || n == lines.len() - 1) {
            let blink = if ((since / 260.0) as u32).is_multiple_of(2) { 1.0 } else { 0.3 };
            let x = -full / 2.0 + if here >= count { full } else { g.width_of(&typed, font) };
            g.fill_round(rect(x + 3.0, -16.0, 13.0, 32.0), 0.0, d.p.accent, ta * blink);
        }
    }
    d.reset();
    if wipe < 1.0 {
        let edge = -IRIS + 2.0 * IRIS * wipe;
        let span = gap * lines.len() as f32 / 2.0 + 14.0;
        let pen = if digits == Digits::Ink { d.p.signal } else { d.p.ink };
        g.fill_round(rect(edge - 1.5, y - span, 3.0, 2.0 * span), 0.0, pen, ta);
    }
}

/// An item's mark: a window layout's little screen, a typing key's character,
/// or its icon. `scale` grows it (the screen shows the chosen one large).
fn item_icon(d: &Draw, item: &WheelItem, x: f32, y: f32, scale: f32, rgb: u32, a: f32) {
    if let Some(layout) = layout_of(&item.icon) {
        draw_layout(d.g, layout, rect(x - 20.0 * scale, y - 13.0 * scale, 40.0 * scale, 26.0 * scale), rgb, d.p.accent, a);
    } else if item.icon.is_empty() {
        d.set(place(scale, scale, 0.0, x, y));
        d.g.center(&item.label, &d.g.fonts.unit.title, rect(-30.0, -26.0, 60.0, 52.0), rgb, a);
        d.reset();
    } else {
        d.set(place(scale, scale, 0.0, x, y));
        icon(d, &item.icon, 0.0, 0.0, rgb, a);
        d.reset();
    }
}

/// A window layout's place on the screen, from its icon `layout:x,y,w,h`.
fn layout_of(icon: &str) -> Option<[f32; 4]> {
    let mut parts = icon.strip_prefix("layout:")?.split(',').map(|p| p.parse::<f32>().ok());
    Some([parts.next()??, parts.next()??, parts.next()??, parts.next()??])
}

/// A little screen with the layout's part filled in.
fn draw_layout(g: &Gfx, [x, y, w, h]: [f32; 4], screen: D2D_RECT_F, frame: u32, part: u32, a: f32) {
    let (sw, sh) = (screen.right - screen.left, screen.bottom - screen.top);
    g.stroke_round(screen, 3.0, frame, a * 0.8, 1.2);
    let inset = 2.5;
    let at = rect(screen.left + inset + x * (sw - 2.0 * inset), screen.top + inset + y * (sh - 2.0 * inset), (w * (sw - 2.0 * inset)).max(2.0), (h * (sh - 2.0 * inset)).max(2.0));
    g.fill_round(at, 2.0, part, a * 0.95);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plate_has_as_much_room_across_as_it_is_deep_at_the_sides_and_wide_at_the_top() {
        let half = 18.0;
        let side = face_room(0.0, half);
        let top = face_room(-90.0, half);
        assert!((side - (PLATE_OUT - PLATE_IN - 16.0)).abs() < 0.01);
        assert!(top > side, "a plate at the top is wider across than one at the side is deep");
        assert!(face_room(45.0, half) > side.min(top) - 0.01);
    }
    use std::time::Duration;

    fn view(index: Option<usize>, n: usize) -> WheelView {
        WheelView {
            title: "System".into(),
            items: (0..n).map(|i| WheelItem { label: format!("Item {i}"), icon: "apps".into(), enabled: true, ..Default::default() }).collect(),
            index,
            closes_in: Some(5000),
            ..Default::default()
        }
    }

    /// A wheel as mass, in every feel, usable at once: it stands by 250 ms in
    /// Snap. Each plate flies in as a Medium, the chosen one first and each
    /// further round at most 12 ms later, landing exactly with nothing after;
    /// the whole unit takes one jolt as the last lands, out and back in a third
    /// of a Detent. The lock closes in as a Detent: its lamp is dark on the
    /// way, on the frame it lands, its flash decaying as light. A notch turns
    /// the marker, the bezel and the chosen plate as Detents (8% past, back, on
    /// their time), and the lamp goes dark until the lock lands on the next
    /// plate. In Calm it all stands at its end at once.
    #[test]
    fn a_wheel_flies_in_and_stands_by_250_ms_notches_as_detents_and_its_lamp_lights_as_it_lands() {
        use super::super::mass::LIGHT_CUT_MS;
        use nightsky_theme::Motion;
        let after = |t0: Instant, real: f32| t0 + Duration::from_secs_f64(f64::from(real) / 1000.0);
        for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            motion::set_feel(motion, false);
            let feel = motion::feel();
            let (medium, detent) = (Move::new(Class::Medium), Move::new(Class::Detent));
            let t0 = Instant::now();
            let mut u = Unit::new();
            u.show(&view(Some(1), 9), t0);
            let n = u.slots();
            assert_eq!(n, 10);
            let dist = |i: usize| { let d = (i as i32 - u.sel as i32).rem_euclid(n as i32) as usize; d.min(n - d) };
            let mut starts = Vec::new();
            for i in 0..n {
                let start = feel.real(fly_from(dist(i), n));
                starts.push((dist(i), start));
                let at = |real: f32| u.arrival(i, n, feel.ms(start + real), 1.0);
                assert_eq!(at(-1.0).1, 0.0, "{motion:?}: plate {i} isn't there before it starts");
                assert!((at(medium.ms / 2.0).0 - 60.0 * (1.0 - medium.at(medium.ms / 2.0))).abs() < 0.05, "{motion:?}: a Medium");
                assert_eq!(at(medium.ms + 0.5).0, 0.0, "{motion:?}: plate {i} lands exactly, nothing after");
            }
            // The chosen plate first; each step round, at most 12 ms (the feel's) later.
            starts.sort_by_key(|s| s.0);
            assert_eq!(starts[0], (0, 0.0), "{motion:?}: the chosen plate starts at once");
            assert!(starts.iter().skip(1).all(|s| s.1 > 0.0), "{motion:?}: and lands first");
            assert!(starts.windows(2).all(|w| w[1].1 - w[0].1 <= feel.real(FLY_EACH) + 1e-3), "{motion:?}: {starts:?}");
            // One jolt as the last plate lands, at most JUDDER, at rest after a third of a Detent.
            let last = feel.real(fly_from(n / 2, n)) + medium.ms;
            let jolt = |real: f32| u.judder(feel.ms(last + real));
            assert_eq!(jolt(-1.0), 0.0);
            assert!(jolt(jolt_ms() / 3.0) > JUDDER * 0.99 && (0..200).all(|m| jolt(m as f32) <= JUDDER + 1e-4), "{motion:?}");
            assert_eq!(jolt(jolt_ms() + 1.0), 0.0);
            // It all stands by stands_ms: 250 ms at most in Snap.
            let stands = u.stands_ms();
            if motion == Motion::Snap {
                assert!((240.0..=250.0).contains(&stands), "stands at {stands} ms");
            }
            assert!((0..n).all(|i| u.arrival(i, n, stands, 1.0) == (0.0, 1.0)), "{motion:?}: every plate home");
            assert_eq!(u.judder(stands), 0.0);
            assert_eq!(Move::new(Class::HeavyOpen).at(real_ms(stands)), 1.0, "{motion:?}: the iris open");
            let home = after(t0, feel.real(stands) + 0.5);
            assert!(u.lock_moves(home, u.ms(home)).2.is_some(), "{motion:?}: the lock on, its lamp lit");
            // The lock closing in, and its lamp.
            let lock = |u: &Unit, real: f32| {
                let now = after(t0, feel.real(LOCK_AT) + real);
                u.lock_moves(now, u.ms(now))
            };
            assert_eq!(lock(&u, -1.0).0, 0.0, "{motion:?}: not up before LOCK_AT");
            assert!(lock(&u, detent.ms * 0.8).0 > 1.0, "{motion:?}: past the plate, clamping on");
            assert!(lock(&u, detent.ms - 1.0).2.is_none(), "{motion:?}: dark on its way");
            let (lt, _, lit) = lock(&u, detent.ms + 0.5);
            assert_eq!(lt, 1.0);
            assert!(lit.is_some_and(|l| mass::light(l) > 0.95), "{motion:?}: lit, flashing, as it lands: {lit:?}");
            assert!(lock(&u, detent.ms + LIGHT_CUT_MS + 1.0).2.is_some_and(|l| mass::light(l) == 0.0), "{motion:?}: still lit, the flash gone");
            // A notch, once it's all home.
            let later = after(t0, 2000.0);
            for k in 0..240u32 {
                u.step(1.0 / 120.0, after(t0, k as f32 * 1000.0 / 120.0));
            }
            u.show(&view(Some(2), 9), later);
            let (from, to) = (u.angle.value, u.angle.target);
            let (b_from, b_to) = (u.bezel.value, u.bezel.target);
            let mut most = (0.0f32, 0.0f32);
            for m in 1..=(detent.ms.floor() as u32) {
                u.step(0.001, after(later, m as f32));
                most = (most.0.max((u.angle.value - from) / (to - from)), most.1.max((u.bezel.value - b_from) / (b_to - b_from)));
                if (m as f32) < detent.ms - 1.0 {
                    assert!(u.lock_moves(after(later, m as f32), u.ms(after(later, m as f32))).2.is_none(), "{motion:?}: dark while it jumps");
                }
            }
            u.step(0.002, after(later, detent.ms + 1.0));
            assert_eq!((u.angle.value, u.bezel.value, u.ext[3].value), (to, b_to, 1.0), "{motion:?}: home on its time");
            assert!((most.0 - 1.08).abs() < 0.01 && (most.1 - 1.08).abs() < 0.01, "{motion:?}: 8% past: {most:?}");
            assert!(u.lock_moves(after(later, detent.ms + 1.0), u.ms(after(later, detent.ms + 1.0))).2.is_some(), "{motion:?}: lit on the next plate");
        }
        // Calm: everything where it ends, at once.
        motion::set_feel(Motion::Snap, true);
        let t0 = Instant::now();
        let mut u = Unit::new();
        u.calm = true;
        u.show(&view(Some(1), 9), t0);
        assert_eq!(u.arrival(4, 10, 0.0, 1.0), (0.0, 1.0));
        let (lt, step, lit) = u.lock_moves(t0, 0.0);
        assert_eq!((lt, step), (1.0, 1.0));
        assert!(lit.is_some(), "the lamp is on at once");
        u.show(&view(Some(2), 9), t0);
        u.step(0.0, t0);
        assert_eq!(u.angle.value, u.angle.target);
        motion::set_feel(Motion::Snap, false);
    }

    /// The wheel fades as one group: once the iris is shut, two frames of the
    /// fade differ inside it only by the ratio of their fades (premultiplied),
    /// as one opaque picture faded would; so nothing under it (the screen, the
    /// chosen thing's name) shows through. Drawn part by part, each at the
    /// fade, the name showed through the blades. What moves over the iris on
    /// its own (grain, weather, wobble) is off, so two frames can be compared.
    #[test]
    fn the_wheel_fades_as_one_group_so_its_shut_iris_hides_the_screen() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::scene::Scene;
        use super::super::Show;
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let (pw, ph) = (960u32, 600u32);
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let mut theme = in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0);
            (theme.grain, theme.halftone, theme.wobble, theme.veins, theme.glitch) = (0.0, 0.0, false, false, false);
            theme.atmosphere = Atmosphere::None;
            let theme = Arc::new(theme);
            let mut stage = Offscreen::new(pw, ph, 1.0).unwrap();
            stage.set_theme(theme.clone());
            let mut s = Scene::new();
            s.set_form(&theme);
            let t0 = Instant::now();
            let at = |ms: u64| t0 + Duration::from_millis(ms);
            s.apply(Show::Wheel(view(Some(1), 9)), t0);
            for m in 1..=125u64 {
                s.step(0.008, at(m * 8));
            }
            s.apply(Show::WheelEnd { chosen: false }, at(1000));
            let mut frame = |from: u64, to: u64| {
                for m in from / 8 + 1..=to / 8 {
                    s.step(0.008, at(1000 + m * 8));
                }
                stage.render(|g| s.draw_wheel(g, at(1000 + to), 1.0, (0, 0))).unwrap()
            };
            // Just shut, and partway out; then further out.
            let shut_at = Move::new(Class::HeavyClose).ms;
            assert!(shut_at > CLOSE_FADE_AT);
            let shut = frame(0, shut_at as u64);
            let fading = frame(shut_at as u64, shut_at as u64 + 16);
            let out = |ms: f32| 1.0 - Move::new(Class::Light).at(ms - CLOSE_FADE_AT);
            let (was, now) = (out(shut_at), out(shut_at + 16.0));
            assert!(was > 0.25 && now > 0.1 && now < was, "{was} {now}");
            let fade = now / was;
            let k = wheel_scale(ph as f32, 1.0);
            let r = (IRIS * 0.9 * k) as i32;
            let (cx, cy) = (pw as i32 / 2, ph as i32 / 2);
            let mut worst = 0.0f32;
            for y in -r..=r {
                for x in -r..=r {
                    if x * x + y * y > r * r {
                        continue;
                    }
                    let i = (((cy + y) * pw as i32 + cx + x) * 4) as usize;
                    for c in 0..4 {
                        worst = worst.max((f32::from(fading[i + c]) - f32::from(shut[i + c]) * fade).abs());
                    }
                }
            }
            assert!(worst <= 3.0, "{id}: the shut iris fades as one, nothing through it: off by {worst}");
        }
    }

    /// Strips of a wheel, written to `NIGHTSKY_PREVIEW_DIR` when it's set, at
    /// 100%, a frame every 8 ms, in Graphite and Washi
    /// (`wheel-{theme}-{what}-every8ms.png`): opening (the plates flying in as
    /// Mediums, the chosen one first; red as the last lands and the unit jolts,
    /// and as the lock lands; standing green from then, its lamp's flash
    /// decaying after), a notch, a choice (the press, and the plate's flight to
    /// the island, which leaves the picture) and closing without one, whole and
    /// its iris at 3x over a bright ground
    /// (`wheel-{theme}-close-iris-every8ms-x3.png`). Its items are made up.
    #[test]
    fn m3_wheel_strips() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::mass::LIGHT_CUT_MS;
        use super::super::scene::Scene;
        use super::super::Show;
        use super::super::strips::{self, Frame, Mark};
        let Some(dir) = strips::dir() else { return };
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let (pw, ph) = (960u32, 600u32);
        let k = wheel_scale(ph as f32, 1.0);
        // Room for the plates flying in from 60 DIPs out, and the LOCK ON tab.
        let side = (2.0 * (PLATE_OUT + 90.0) * k).ceil() as u32;
        let area = (pw / 2 - side / 2, ph / 2 - side / 2, side, side);
        // The iris and what's round it, for the close at 3x.
        let eye = (2.0 * (MECH + 6.0) * k).ceil() as u32;
        let iris_area = (pw / 2 - eye / 2, ph / 2 - eye / 2, eye, eye);
        let bright = [0xF6, 0xF6, 0xF6];
        let (medium, detent) = (Move::new(Class::Medium), Move::new(Class::Detent));
        let names = ["Music", "Lights", "Timer", "Notes", "Camera", "Mail", "Files", "Clock", "Maps"];
        let wheel = |index: Option<usize>| {
            let items = names.iter().map(|n| WheelItem { label: (*n).into(), icon: "apps".into(), enabled: true, ..Default::default() }).collect();
            Show::Wheel(WheelView { title: "Things".into(), items, index, sticky: true, ..Default::default() })
        };
        // Opening: red as the last plate lands and through the unit's jolt, and as the lock lands.
        let last = fly_from(5, 10) + medium.ms;
        let lock = LOCK_AT + detent.ms;
        let stands = (last + jolt_ms()).max(lock);
        let open_mark = move |ms: f32| match () {
            _ if (last..last + jolt_ms()).contains(&ms) || (lock..lock + 8.0).contains(&ms) => Mark::Landing,
            _ if ms >= stands => Mark::Still,
            _ => Mark::Moving,
        };
        let at = |t0: Instant, ms: f32| t0 + Duration::from_secs_f64(f64::from(ms) / 1000.0);
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
            let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
            let mut stage = Offscreen::new(pw, ph, 1.0).unwrap();
            stage.set_theme(theme.clone());
            let fresh = || {
                let mut s = Scene::new();
                s.set_form(&theme);
                s.draw_whole();
                s
            };
            let run_in = |stage: &mut Offscreen, s: &mut Scene, t0: Instant, last: u32, mark: &dyn Fn(f32) -> Mark, area: (u32, u32, u32, u32)| {
                let mut frames = Vec::new();
                for ms in strips::times(last) {
                    if ms > 0.0 {
                        s.step(strips::EVERY as f32 / 1000.0, at(t0, ms));
                    }
                    let px = stage.render(|g| s.draw_wheel(g, at(t0, ms), 1.0, (0, 0))).unwrap();
                    frames.push(Frame { pixels: strips::crop(&px, pw, area), ms, mark: mark(ms) });
                }
                frames
            };
            let run = |stage: &mut Offscreen, s: &mut Scene, t0: Instant, last: u32, mark: &dyn Fn(f32) -> Mark| run_in(stage, s, t0, last, mark, area);
            let wait = |s: &mut Scene, from: Instant, ms: f32| {
                for i in 1..=(ms / 8.0) as u32 {
                    s.step(0.008, at(from, i as f32 * 8.0));
                }
            };
            let t0 = Instant::now();
            let mut s = fresh();
            s.apply(wheel(Some(1)), t0);
            let frames = run(&mut stage, &mut s, t0, 360, &open_mark);
            strips::save(&dir, &format!("wheel-{id}-open-every8ms.png"), &frames, (side, side), 10, 360.0, 1, back);
            // A notch, once it's all home: the marker, bezel and plate as Detents, the lamp dark until the lock lands.
            let t1 = at(t0, 2000.0);
            wait(&mut s, at(t0, 600.0), 1400.0);
            s.apply(wheel(Some(2)), t1);
            let notch = |ms: f32| if ms >= detent.ms + LIGHT_CUT_MS { Mark::Still } else if (detent.ms..detent.ms + 8.0).contains(&ms) { Mark::Landing } else { Mark::Moving };
            let frames = run(&mut stage, &mut s, t1, 240, &notch);
            strips::save(&dir, &format!("wheel-{id}-notch-every8ms.png"), &frames, (side, side), 10, 240.0, 1, back);
            // The choice: the plate rams out as a Detent and flashes, launches, and the wheel goes.
            let t2 = at(t1, 1000.0);
            wait(&mut s, at(t1, 240.0), 760.0);
            s.apply(Show::WheelEnd { chosen: true }, t2);
            let frames = run(&mut stage, &mut s, t2, 640, &|ms| if ms >= 600.0 { Mark::Still } else { Mark::Moving });
            strips::save(&dir, &format!("wheel-{id}-choice-every8ms.png"), &frames, (side, side), 10, 640.0, 1, back);
            // Closing without a choice: the iris and the plates (far side first) as Heavy closes from the start, out as one group from 100 ms, gone at 200.
            let t3 = at(t2, 2000.0);
            let mut s = fresh();
            s.apply(wheel(Some(1)), t3);
            wait(&mut s, t3, 1000.0);
            let t4 = at(t3, 1000.0);
            s.apply(Show::WheelEnd { chosen: false }, t4);
            let close_mark = |ms: f32| if ms >= 200.0 { Mark::Still } else { Mark::Moving };
            let frames = run(&mut stage, &mut s, t4, 240, &close_mark);
            strips::save(&dir, &format!("wheel-{id}-close-every8ms.png"), &frames, (side, side), 10, 240.0, 1, back);
            // The same close, the iris at 3x over a bright ground: about shut as the group fade starts.
            let t5 = at(t4, 2000.0);
            let mut s = fresh();
            s.apply(wheel(Some(1)), t5);
            wait(&mut s, t5, 1000.0);
            let t6 = at(t5, 1000.0);
            s.apply(Show::WheelEnd { chosen: false }, t6);
            let frames = run_in(&mut stage, &mut s, t6, 240, &close_mark, iris_area);
            strips::save(&dir, &format!("wheel-{id}-close-iris-every8ms-x3.png"), &frames, (eye, eye), 8, 240.0, 3, bright);
        }
    }

    /// The wheel for files with a place empty, and one with the rest of its pictures.
    #[test]
    #[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
    fn the_files_wheel_for_a_look() {
        use crate::island::Show;
        use crate::island::gfx::{Offscreen, in_our_fonts};
        use crate::island::scene::Scene;
        let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
        std::mem::forget(crate::island::gfx::dispatcher_queue());
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (1400u32, 900u32);
        let item = |(label, icon): &(&str, &str)| WheelItem { label: (*label).into(), icon: (*icon).into(), enabled: *label != "Paste", empty: label.is_empty(), ..Default::default() };
        let files = [("Open", "open"), ("Copy", "copy"), ("Paste", "paste"), ("More", "more"), ("Delete", "bin"), ("Cut", "cut"), ("Rename", "rename")];
        let space = [("New", "add"), ("Paste", "paste"), ("View", "view"), ("More", "more"), ("Sort by", "sort"), ("Terminal", "terminal"), ("Copy path", "link")];
        let drive = [("Open", "open"), ("Eject", "eject"), ("Properties", "info"), ("More", "more"), ("Disk cleanup", "cleanup"), ("Copy path", "link"), ("", "")];
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
            let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
            for (name, items, at) in [("files", &files, 1), ("space", &space, 0), ("drive", &drive, 1)] {
                let mut stage = Offscreen::new(w, h, 1.0).unwrap();
                stage.set_theme(theme.clone());
                let mut s = Scene::new();
                s.set_form(&theme);
                s.draw_whole();
                let t0 = Instant::now();
                s.apply(Show::Wheel(WheelView { title: "1 file".into(), items: items.iter().map(item).collect(), index: Some(at), sticky: true, ..Default::default() }), t0);
                let mut t = t0;
                for _ in 0..250 {
                    t += Duration::from_millis(8);
                    s.step(0.008, t);
                }
                let px = stage.render(|g| s.draw_wheel(g, t, 1.0, (0, 0))).unwrap();
                nightsky_win::image::save_png(&dir.join(format!("files-wheel-{name}-{id}.png")), &px, w, h).unwrap();
            }
        }
    }

    #[test]
    fn a_ring_chosen_on_a_wheel_carries_on_without_fading_in_again() {
        let now = Instant::now();
        let mut unit = Unit::new();
        unit.show(&view(Some(1), 8), now);
        unit.end(true, now);
        assert!(unit.phase == Phase::Fire);
        let ring = WheelView { title: "Apps".into(), rotating: true, ..view(None, 5) };
        unit.show(&ring, now);
        assert!(unit.phase == Phase::Open);
        assert!(unit.ms(now) >= CARRY_MS as f32, "it starts with its chassis up");
        // Opened fresh, it fades in from nothing.
        let mut fresh = Unit::new();
        fresh.show(&ring, now);
        assert!(fresh.ms(now) < 1.0);
    }

    #[test]
    fn at_the_usual_size_the_wheel_is_as_it_always_was() {
        assert!((wheel_scale(1067.0, 1.0) - 1067.0 * FILL / (2.0 * BEZEL_OUT)).abs() < 1e-5);
    }

    #[test]
    fn at_sofa_sizes_the_wheels_words_are_big_enough_and_it_still_fits() {
        // Screens as tall as they come, in DIPs at the usual scale.
        for tall in [864.0, 960.0, 1067.0, 1080.0, 1440.0, 2160.0] {
            for sofa in [1.5f32, 2.0] {
                let vh = tall / sofa;
                let k = wheel_scale(vh, sofa);
                assert!(2.0 * BEZEL_OUT * k <= vh * MOST_FILL + 0.01, "{tall} at {sofa}: {k}");
                // Real size: what's drawn in design units, at this scale.
                assert!(k * sofa * 9.0 >= 13.0 - 0.01, "stencil at {tall}, {sofa}: {}", k * sofa * 9.0);
                assert!(k * sofa * 12.0 >= 16.0, "names at {tall}, {sofa}: {}", k * sofa * 12.0);
            }
        }
    }

    #[test]
    fn it_opens_follows_the_knob_and_fires_only_when_chosen() {
        let now = Instant::now();
        let mut u = Unit::new();
        u.show(&view(Some(1), 9), now);
        assert!(u.active());
        assert_eq!(u.sel, 2);
        u.show(&view(Some(2), 9), now);
        assert_eq!((u.prev, u.sel), (2, 3));
        u.end(true, now);
        assert_eq!(u.phase, Phase::Fire);
        assert_eq!(u.fired, Some(3));
        // Gone once its last part has left.
        u.step(0.01, now + std::time::Duration::from_millis(700));
        assert!(!u.active());
    }

    #[test]
    fn the_trace_keeps_time_at_any_frame_rate() {
        let t0 = Instant::now();
        let run = |rate: u64| {
            let mut u = Unit::new();
            u.show(&view(Some(1), 9), t0);
            for i in 0..=rate {
                u.step(1.0 / rate as f32, t0 + Duration::from_secs(1) * i as u32 / rate as u32);
            }
            u.trace
        };
        let (fast, slow) = (run(120), run(12));
        assert_eq!(fast.len(), TRACE_LEN);
        assert_eq!(slow.len(), TRACE_LEN);
        for (a, b) in fast.iter().zip(&slow) {
            assert!((a - b).abs() < 0.01, "{a} and {b}");
        }
    }

    #[test]
    fn a_wheel_rests_once_everything_is_home_and_wakes_with_the_knob() {
        let t0 = Instant::now();
        let mut u = Unit::new();
        u.show(&view(Some(1), 9), t0);
        let settle = |u: &mut Unit, from: Instant| {
            for i in 0..240u32 {
                u.step(1.0 / 120.0, from + Duration::from_millis(u64::from(i) * 1000 / 120));
            }
        };
        assert!(!u.at_rest(t0));
        settle(&mut u, t0);
        let later = t0 + Duration::from_secs(2);
        assert!(u.at_rest(later));
        u.show(&view(Some(2), 9), later);
        assert!(!u.at_rest(later), "a notch sets it moving");
        settle(&mut u, later);
        assert!(u.at_rest(later + Duration::from_secs(2)));
        u.end(true, later + Duration::from_secs(2));
        assert!(!u.at_rest(later + Duration::from_secs(2)), "nor does firing count");
    }

    /// A close without a choice is quicker than the opening, in every feel: the
    /// plates go from the start as Heavy closes, at most 6 ms a step apart and
    /// the chosen one last, all in by 140 ms in Snap; the unit is opaque until
    /// the iris is about shut, then fades out as one group, gone by `gone_ms`
    /// (200 ms in Snap) with nothing drawn after. No hold between the parts and
    /// no jolt. In Calm it goes in one frame.
    #[test]
    fn a_close_is_gone_by_200_ms_the_chosen_plate_in_last() {
        use nightsky_theme::Motion;
        for motion in [Motion::Snap, Motion::Heavy, Motion::Glide, Motion::Quick] {
            motion::set_feel(motion, false);
            let feel = motion::feel();
            let t0 = Instant::now();
            let mut u = Unit::new();
            u.show(&view(Some(1), 9), t0);
            let shut = t0 + Duration::from_secs(1);
            u.end(false, shut);
            assert_eq!(u.phase, Phase::Close);
            let n = u.slots();
            let gone = u.gone_ms();
            if motion == Motion::Snap {
                assert!((190.0..=210.0).contains(&gone), "gone at {gone} ms");
            }
            // The plates: from the start, the chosen one last, a step at most 6 ms.
            let dist = |i: usize| { let d = (i as i32 - u.sel as i32).rem_euclid(n as i32) as usize; d.min(n - d) };
            let mut starts: Vec<(usize, f32)> = (0..n).map(|i| (dist(i), close_from(dist(i), n))).collect();
            starts.sort_by_key(|s| std::cmp::Reverse(s.0));
            assert_eq!(starts[0].1, 0.0, "{motion:?}: the far plates go at once");
            assert!(starts.windows(2).all(|w| (0.0..=CLOSE_EACH).contains(&(w[1].1 - w[0].1))), "{motion:?}: {starts:?}");
            assert_eq!(starts.last().map(|s| s.0), Some(0), "{motion:?}: the chosen plate last");
            let far = (0..n).find(|&i| dist(i) == n / 2).unwrap();
            assert!(u.arrival(far, n, feel.ms(1.0), 1.0).0 > 0.0, "{motion:?}: moving from the start");
            let all_in = close_from(0, n) + feel.ms(Move::new(Class::HeavyClose).ms);
            if motion == Motion::Snap {
                assert!(all_in <= 140.0, "all in by {all_in}");
            }
            assert!((0..n).all(|i| u.arrival(i, n, all_in + 0.01, 1.0).1 == 0.0), "{motion:?}: every plate in");
            assert!(all_in < gone, "{motion:?}");
            // Opaque until the iris is about shut, then out as one group, nothing after.
            assert_eq!(u.fade(CLOSE_FADE_AT - 0.5), 1.0, "{motion:?}: no fade before the iris is about shut");
            assert!(u.fade(CLOSE_FADE_AT + 1.0) > 0.5 && u.fade(CLOSE_FADE_AT + 1.0) < 1.0, "{motion:?}: then fading, no hold");
            assert!(u.fade(gone) <= 0.01, "{motion:?}: nothing drawn from {gone}");
            assert_eq!(u.judder(gone / 2.0), 0.0, "{motion:?}: no jolt on close");
            let at = |ms: f32| shut + Duration::from_secs_f64(f64::from(feel.real(ms)) / 1000.0);
            u.step(0.001, at(gone - 2.0));
            assert_eq!(u.phase, Phase::Close, "{motion:?}");
            u.step(0.001, at(gone + 0.5));
            assert_eq!(u.phase, Phase::Gone, "{motion:?}: gone on its time");
        }
        // Calm: it holds, then goes in one frame.
        motion::set_feel(Motion::Snap, true);
        let t0 = Instant::now();
        let mut u = Unit::new();
        u.calm = true;
        u.show(&view(Some(1), 9), t0);
        u.end(false, t0);
        assert_eq!(u.gone_ms(), CALM_CLOSE_AT);
        assert_eq!(u.fade(CALM_CLOSE_AT - 1.0), 1.0);
        assert!(u.fade(CALM_CLOSE_AT) <= 0.01);
        motion::set_feel(Motion::Snap, false);
    }

    #[test]
    fn closing_without_a_choice_shuts_instead_of_firing() {
        let now = Instant::now();
        let mut u = Unit::new();
        u.show(&view(None, 9), now);
        u.end(true, now);
        assert_eq!(u.phase, Phase::Close);
        let mut u = Unit::new();
        u.show(&view(Some(4), 9), now);
        u.end(false, now);
        assert_eq!(u.phase, Phase::Close);
    }

    #[test]
    fn the_short_way_round_from_the_last_item_to_cancel() {
        let now = Instant::now();
        let mut u = Unit::new();
        u.show(&view(Some(8), 9), now);
        let before = u.angle.target;
        u.show(&view(None, 9), now);
        assert!((u.angle.target - before - 36.0).abs() < 0.01, "{} → {}", before, u.angle.target);
    }
}
