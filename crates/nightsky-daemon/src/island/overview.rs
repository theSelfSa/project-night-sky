//! All windows at once: the rows of [`super::spread`] with the desktops in a
//! strip over them. Each window leaves from exactly where it is on the
//! screen and flies home when it closes; typing keeps the ones that match;
//! one dragged off its place follows the pointer to a desktop or to another
//! screen, and lands where it will really stand.
//!
//! The app decides everything ([`crate::app::overview`]) and sends one whole
//! [`OverState`] each time something changes; here it only moves. Windows
//! composes the pictures itself (thumbnails), in the clear window under the
//! stage's; one being carried is in a clear window of its own over the
//! stage, as it can leave the screen.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::time::{Duration, Instant};

use nightsky_engine::SwitchBackground;
use nightsky_win::window_motion::Rect;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};

use super::gfx::rect;
use super::kit::{BLACK, Draw, clamp01, fitted_small, size, within};
use super::mass::{Class, on_pixels};
use super::motion;
use super::spread::{self, NAME};
use super::spring::Spring;
use super::switcher::{ABOVE_US, DIM, SwitchItem, SwitchLook, X_IN, X_RADIUS, draw_x};
use super::unit::Pictures;

/// What's marked: a window, a desktop, or the one that adds a desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Window(usize),
    Desk(usize),
    Add,
}

/// A desktop on the strip, and the windows on it, the one at the back first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverDesk {
    pub id: u128,
    pub name: String,
    pub windows: Vec<Mini>,
}

/// A window as it stands on its desktop, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mini {
    pub hwnd: isize,
    pub at: (i32, i32, i32, i32),
    pub minimized: bool,
}

/// Everything the overview shows.
#[derive(Clone, Debug, PartialEq)]
pub struct OverState {
    /// The windows in order: those that match what's typed. One that isn't
    /// on the screen to start with (minimized, on another desktop) says it's
    /// minimized: it has nowhere to come from.
    pub items: Vec<SwitchItem>,
    pub spot: Spot,
    pub text: String,
    /// Empty when Windows doesn't say what desktops there are.
    pub desks: Vec<OverDesk>,
    pub current: usize,
    /// Windows can be sent to other desktops.
    pub moves: bool,
    /// Said quietly at the bottom.
    pub note: Option<String>,
}

/// Where a carried window was let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropTo {
    Desk(u128),
    NewDesk,
    /// A screen, by its handle.
    Screen(isize),
}

/// What was done on the overview, for the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum OverSaid {
    Pick(isize),
    Close(isize),
    /// A click beside everything.
    Missed,
    /// The mouse wheel: along by so many.
    Turn(i32),
    Go(u128),
    Add,
    Remove(u128),
    Drop { hwnd: isize, to: DropTo },
    Typed(char),
    Key { vk: u16, ctrl: bool, shift: bool },
    /// Its window has the keyboard, or has just lost it.
    Focus(bool),
}

/// What the pointer did, in the stage's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pointer {
    Move(i32, i32),
    Down { x: i32, y: i32, middle: bool },
    Up { x: i32, y: i32, middle: bool },
    /// Windows took the pointer away mid-drag.
    Lost,
    Wheel(i32),
}

/// What's under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Window(isize),
    WindowX(isize),
    Desk(u128),
    DeskX(u128),
    Add,
}

// The strip, in DIPs: under the island, and its cards' gap and names.
const STRIP_TOP: f32 = 54.0;
const CARD_GAP: f32 = 16.0;
const CARD_NAME: f32 = 24.0;
const STRIP_FOOT: f32 = 12.0;
/// The room what's typed takes under the strip.
const TYPED: f32 = 48.0;
/// How far the pointer goes with a window pressed before it's carried.
const LIFT: f32 = 6.0;
/// Pictures of the strip's windows made in one frame, so that no frame waits
/// for all of them.
const PICTURES_A_FRAME: usize = 10;
/// How long a let-go window waits to be told whether it went.
const ANSWER: Duration = Duration::from_millis(3500);
/// A let-go window's flight: straight there, at the speed it was let go with.
const CARRY: motion::Preset = (1600.0, 80.0);

/// Where the strip's cards stand.
#[derive(Clone, Debug, Default, PartialEq)]
struct Strip {
    cards: Vec<D2D_RECT_F>,
    add: Option<D2D_RECT_F>,
    /// Where the windows' room starts.
    bottom: f32,
}

fn strip(n: usize, adds: bool, vw: f32, vh: f32) -> Strip {
    if n == 0 {
        return Strip::default();
    }
    let shape = vw / vh.max(1.0);
    let tall = (vh * 0.11).clamp(64.0, 150.0);
    // The one that adds a desktop is as tall and half as wide.
    let wide = |h: f32| h * shape * (n as f32 + if adds { 0.5 } else { 0.0 });
    let gaps = CARD_GAP * (n - 1 + usize::from(adds)) as f32;
    let room = (vw - 48.0 - gaps).max(1.0);
    let h = tall * (room / wide(tall)).min(1.0);
    let w = h * shape;
    let mut x = (vw - wide(h) - gaps) / 2.0;
    let mut cards = Vec::with_capacity(n);
    for _ in 0..n {
        cards.push(rect(x, STRIP_TOP, w, h));
        x += w + CARD_GAP;
    }
    Strip { cards, add: adds.then(|| rect(x, STRIP_TOP, w / 2.0, h)), bottom: STRIP_TOP + h + CARD_NAME + STRIP_FOOT }
}

/// The windows' room: the free middle, under the strip and what's typed.
fn room(vw: f32, vh: f32, strip: &Strip, typed: bool) -> D2D_RECT_F {
    let free = spread::area(vw, vh);
    let top = free.top.max(strip.bottom) + if typed { TYPED } else { 0.0 };
    D2D_RECT_F { top: top.min(free.bottom - 80.0), ..free }
}

/// Four edges, each on a spring.
#[derive(Clone, Copy, Debug)]
struct Edges([Spring; 4]);

impl Edges {
    fn mass(r: D2D_RECT_F) -> Self {
        Self([r.left, r.top, r.right, r.bottom].map(|v| Spring::mass(v, Class::Medium)))
    }

    /// Let go at `speed`, in units a second.
    fn thrown(r: D2D_RECT_F, speed: (f32, f32)) -> Self {
        let mut s = [r.left, r.top, r.right, r.bottom].map(|v| Spring::new(v, CARRY).own_time());
        for (spring, v) in s.iter_mut().zip([speed.0, speed.1, speed.0, speed.1]) {
            spring.velocity = v;
        }
        Self(s)
    }

    fn to(&mut self, r: D2D_RECT_F) {
        for (s, v) in self.0.iter_mut().zip([r.left, r.top, r.right, r.bottom]) {
            s.to(v);
        }
    }

    fn snap(&mut self, r: D2D_RECT_F) {
        for (s, v) in self.0.iter_mut().zip([r.left, r.top, r.right, r.bottom]) {
            s.snap(v);
        }
    }

    fn step(&mut self, dt: f32) {
        self.0.iter_mut().for_each(|s| s.step(dt));
    }

    fn settled(&self) -> bool {
        self.0.iter().all(Spring::settled)
    }

    /// As good as there, in whole pixels: it lands on its place exactly.
    fn landed(&mut self) -> bool {
        let there = self.0.iter().all(|s| (s.value - s.target).abs() < 0.3 && s.velocity.abs() < 30.0);
        if there {
            self.snap(self.target());
        }
        there
    }

    fn now(&self) -> D2D_RECT_F {
        let [l, t, r, b] = self.0.map(|s| s.value);
        D2D_RECT_F { left: l, top: t, right: r, bottom: b }
    }

    fn target(&self) -> D2D_RECT_F {
        let [l, t, r, b] = self.0.map(|s| s.target);
        D2D_RECT_F { left: l, top: t, right: r, bottom: b }
    }
}

fn centre(r: D2D_RECT_F) -> (f32, f32) {
    ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0)
}

/// Nothing, at `r`'s middle.
fn point(r: D2D_RECT_F) -> D2D_RECT_F {
    let (x, y) = centre(r);
    D2D_RECT_F { left: x, top: y, right: x, bottom: y }
}

fn between(a: D2D_RECT_F, b: D2D_RECT_F, t: f32) -> D2D_RECT_F {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    D2D_RECT_F { left: mix(a.left, b.left), top: mix(a.top, b.top), right: mix(a.right, b.right), bottom: mix(a.bottom, b.bottom) }
}

fn on_device(r: D2D_RECT_F, scale: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: on_pixels(r.left, scale), top: on_pixels(r.top, scale), right: on_pixels(r.right, scale), bottom: on_pixels(r.bottom, scale) }
}

fn grown(r: D2D_RECT_F, by: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: r.left - by, top: r.top - by, right: r.right + by, bottom: r.bottom + by }
}

fn holds(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn wide(r: D2D_RECT_F) -> f32 {
    r.right - r.left
}

fn tall(r: D2D_RECT_F) -> f32 {
    r.bottom - r.top
}



/// A window standing at `at` on the screen at `screen` (x, y, w, h), in
/// pixels, shown on a card of that screen at `card`.
fn on_card(at: (i32, i32, i32, i32), screen: (i32, i32, i32, i32), card: D2D_RECT_F) -> D2D_RECT_F {
    let k = wide(card) / screen.2.max(1) as f32;
    let (x, y) = ((at.0 - screen.0) as f32 * k, (at.1 - screen.1) as f32 * k);
    rect(card.left + x, card.top + y, (at.2 - at.0) as f32 * k, (at.3 - at.1) as f32 * k)
}

/// `dest` kept inside `card`, with the part of `part` that shows; none when
/// it's all outside.
fn cut(dest: D2D_RECT_F, part: RECT, card: D2D_RECT_F) -> Option<(D2D_RECT_F, RECT)> {
    let in_it = D2D_RECT_F { left: dest.left.max(card.left), top: dest.top.max(card.top), right: dest.right.min(card.right), bottom: dest.bottom.min(card.bottom) };
    if in_it.right - in_it.left < 0.5 || in_it.bottom - in_it.top < 0.5 {
        return None;
    }
    let (kx, ky) = ((part.right - part.left) as f32 / wide(dest).max(0.01), (part.bottom - part.top) as f32 / tall(dest).max(0.01));
    let x = |v: f32| part.left + ((v - dest.left) * kx).round() as i32;
    let y = |v: f32| part.top + ((v - dest.top) * ky).round() as i32;
    let source = RECT { left: x(in_it.left), top: y(in_it.top), right: x(in_it.right).max(x(in_it.left) + 1), bottom: y(in_it.bottom).max(y(in_it.top) + 1) };
    Some((in_it, source))
}

/// `r` in whole pixels at `scale`, each edge on the nearest.
fn pixels(r: D2D_RECT_F, scale: f32) -> RECT {
    let px = |v: f32| (v * scale).round() as i32;
    RECT { left: px(r.left), top: px(r.top), right: px(r.right), bottom: px(r.bottom) }
}

/// One of Windows' live pictures in a window of ours, let go when dropped.
struct Thumb {
    id: isize,
    /// Which window it's of.
    of: isize,
    /// All of the window you see, to show a part of it (nothing yet: not
    /// asked for).
    whole: RECT,
    /// What it was last given: it's only told what changes.
    last: Option<(RECT, Option<RECT>, u8)>,
}

impl Thumb {
    fn new(target: HWND, hwnd: isize) -> Option<Self> {
        // SAFETY: both are top-level windows; one that closed just fails.
        let id = unsafe { DwmRegisterThumbnail(target, HWND(hwnd as *mut _)) }.ok()?;
        Some(Self { id, of: hwnd, whole: RECT::default(), last: None })
    }

    fn whole(&mut self) -> RECT {
        if self.whole.right == 0 {
            self.whole = nightsky_win::window::picture_part(self.of).unwrap_or_else(|| {
                // SAFETY: our own live thumbnail.
                let s = unsafe { DwmQueryThumbnailSourceSize(self.id) }.unwrap_or_default();
                RECT { left: 0, top: 0, right: s.cx, bottom: s.cy }
            });
        }
        self.whole
    }

    /// `part` of it at `dest`, `opacity` 0 to hide it. With none given
    /// Windows shows all of the window you see, and nothing of its unseen
    /// border; once one has been, there's no going back to that.
    fn put(&mut self, dest: RECT, part: Option<RECT>, opacity: u8) {
        let now = (dest, part, opacity);
        if self.last == Some(now) || (opacity == 0 && self.last.is_some_and(|l| l.2 == 0)) {
            return;
        }
        self.last = Some(now);
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | if part.is_some() { DWM_TNP_RECTSOURCE } else { 0 } | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: dest,
            rcSource: part.unwrap_or_default(),
            opacity,
            fVisible: (opacity > 0 && dest.right > dest.left && dest.bottom > dest.top).into(),
            fSourceClientAreaOnly: false.into(),
        };
        // SAFETY: the properties are read during the call.
        let _ = unsafe { DwmUpdateThumbnailProperties(self.id, &props) };
    }

    fn hide(&mut self) {
        let (dest, part, _) = self.last.unwrap_or_default();
        self.put(dest, part, 0);
    }
}

impl Drop for Thumb {
    fn drop(&mut self) {
        // SAFETY: registered in `new`, let go once.
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

/// A window in its place.
struct Tile {
    item: SwitchItem,
    edges: Edges,
    /// It's going: filtered out, closed, or on another desktop now.
    leaving: bool,
    /// A shake of its head: it couldn't go where it was let go.
    no: Spring,
}

/// A desktop on the strip.
struct Card {
    desk: OverDesk,
    edges: Edges,
    leaving: bool,
}

/// A window off its place: in the pointer's hand, on its way to where it was
/// let go, or on its way back. Everything here is in screen pixels.
struct Carry {
    hwnd: isize,
    /// Where in the picture the pointer holds it (0 to 1).
    grab: (f32, f32),
    pointer: (f32, f32),
    /// The pointer's speed, pixels a second, and when it last moved.
    speed: (f32, f32),
    moved: Instant,
    /// Its size, which follows where it is.
    w: Spring,
    h: Spring,
    /// What was left between the pointer and the hold as it was lifted.
    slack: (Spring, Spring),
    over: Option<DropTo>,
    way: Way,
}

enum Way {
    Held,
    /// Let go over `to`: on its way there, `went` once the app says so.
    /// (`known`: the desktops there were then).
    Going { to: DropTo, edges: Edges, since: Instant, went: bool, known: Vec<u128> },
    Back(Edges),
}

impl Carry {
    /// Where its picture is.
    fn now(&self) -> D2D_RECT_F {
        match &self.way {
            Way::Held => {
                let (w, h) = (self.w.value.max(1.0), self.h.value.max(1.0));
                rect(self.pointer.0 + self.slack.0.value - self.grab.0 * w, self.pointer.1 + self.slack.1.value - self.grab.1 * h, w, h)
            }
            Way::Going { edges, .. } | Way::Back(edges) => edges.now(),
        }
    }
}

/// A press that may become a click or a drag.
#[derive(Clone, Copy)]
struct Press {
    at: (i32, i32),
    hit: Option<Hit>,
    middle: bool,
}

pub(super) struct Overview {
    state: Option<OverState>,
    /// How far open: 0 is the desktop as it is.
    open: Spring,
    closing: bool,
    /// How far open it was when it closed, or most of the way home: the
    /// windows' pictures fade out from there.
    fades_from: f32,
    picked: bool,
    look: SwitchLook,
    /// The windows in their order, those on their way out after them.
    tiles: Vec<Tile>,
    cards: Vec<Card>,
    add: Option<Edges>,
    /// The size and scale it was laid out for, and whether it has to be again.
    laid: Option<(f32, f32, f32)>,
    stale: bool,
    mark: Edges,
    typed: Spring,
    hover: Option<Hit>,
    press: Option<Press>,
    carry: Option<Carry>,
    /// The pointer moved with a window in its hand.
    stirred: bool,
    /// The screen it's on, in pixels: x, y, w, h.
    screen: (i32, i32, i32, i32),
    /// The desktop's wallpaper over the real windows, under every other
    /// picture; none (asked for once) when Windows has none to give.
    wall: Option<Thumb>,
    wall_asked: bool,
    pictures: HashMap<isize, Thumb>,
    /// The chosen one's picture is over the others, on its way home.
    raised: bool,
    /// The strip's pictures, a desktop's wallpaper (0) and windows, and the
    /// order each desktop's were made in: the last made is on top.
    minis: HashMap<(u128, isize), Thumb>,
    made: HashMap<u128, Vec<isize>>,
    minis_left: bool,
    /// It has a window to show pictures in.
    placed: bool,
    carried: Option<Thumb>,
    /// The clear window over everything a carried picture is in.
    hand: Option<HWND>,
    hand_up: bool,
}

impl Overview {
    pub(super) fn new() -> Self {
        Self {
            state: None,
            open: Spring::heavy(0.0),
            closing: false,
            fades_from: 0.4,
            picked: false,
            look: SwitchLook::default(),
            tiles: Vec::new(),
            cards: Vec::new(),
            add: None,
            laid: None,
            stale: false,
            mark: Edges::mass(D2D_RECT_F::default()),
            typed: Spring::mass(0.0, Class::Light),
            hover: None,
            press: None,
            carry: None,
            stirred: false,
            screen: (0, 0, 1, 1),
            wall: None,
            wall_asked: false,
            pictures: HashMap::new(),
            raised: false,
            minis: HashMap::new(),
            made: HashMap::new(),
            minis_left: false,
            placed: false,
            carried: None,
            hand: None,
            hand_up: false,
        }
    }

    pub(super) fn set_look(&mut self, look: SwitchLook) {
        self.look = look;
    }

    /// The window a carried picture is shown in.
    pub(super) fn set_hand(&mut self, hand: Option<HWND>) {
        self.hand = hand;
    }

    pub(super) fn active(&self) -> bool {
        self.state.is_some()
    }

    /// It's up and not on its way out: the pointer and the keys are its.
    pub(super) fn listening(&self) -> bool {
        self.active() && !self.closing
    }

    /// What's marked, by name.
    pub(super) fn named(&self) -> Option<String> {
        let state = self.state.as_ref()?;
        Some(match state.spot {
            Spot::Window(i) => state.items.get(i).map_or_else(|| "All windows".into(), |i| if i.title.is_empty() { i.app.clone() } else { i.title.clone() }),
            Spot::Desk(i) => state.desks.get(i)?.name.clone(),
            Spot::Add => "New desktop".into(),
        })
    }

    pub(super) fn wanted(&self) -> impl Iterator<Item = &str> {
        self.tiles.iter().map(|t| t.item.icon.as_str())
    }

    /// What it shows now, from the app. The first opens it.
    pub(super) fn show(&mut self, state: OverState) {
        let opens = self.state.is_none() || self.closing;
        if opens {
            self.cut();
            self.open.snap(0.0);
            self.open.to(1.0);
            self.typed.snap(0.0);
        }
        // Explorer started again: its wallpaper's picture has to be made
        // anew, and all the others after it, as they're over it.
        if self.wall.as_ref().is_some_and(|w| !nightsky_win::window::exists(w.of)) {
            self.forget();
        }
        let mut old: Vec<Tile> = std::mem::take(&mut self.tiles);
        for item in &state.items {
            let tile = match old.iter().position(|t| t.item.hwnd == item.hwnd) {
                Some(at) => {
                    let mut t = old.remove(at);
                    t.item = item.clone();
                    t.leaving = false;
                    t
                }
                None => Tile { item: item.clone(), edges: Edges::mass(D2D_RECT_F::default()), leaving: false, no: Spring::mass(0.0, Class::Detent) },
            };
            self.tiles.push(tile);
        }
        for mut t in old {
            t.leaving = true;
            self.tiles.push(t);
        }
        let mut old: Vec<Card> = std::mem::take(&mut self.cards);
        for desk in &state.desks {
            match old.iter().position(|c| c.desk.id == desk.id) {
                Some(at) => {
                    let mut c = old.remove(at);
                    if c.desk.windows != desk.windows {
                        self.minis_left = true;
                        for w in &desk.windows {
                            if let Some(p) = self.minis.get_mut(&(desk.id, w.hwnd)) {
                                p.whole = RECT::default();
                            }
                        }
                    }
                    c.desk = desk.clone();
                    c.leaving = false;
                    self.cards.push(c);
                }
                None => {
                    self.minis_left = true;
                    self.cards.push(Card { desk: desk.clone(), edges: Edges::mass(D2D_RECT_F::default()), leaving: false });
                }
            }
        }
        for mut c in old {
            c.leaving = true;
            self.cards.push(c);
        }
        self.typed.to(if state.text.is_empty() { 0.0 } else { 1.0 });
        self.state = Some(state);
        self.stale = true;
        // What the pointer is over may have moved from under it.
        self.hover = None;
        self.answered();
    }

    pub(super) fn close(&mut self, picked: bool) {
        if !self.listening() {
            return;
        }
        self.put_down();
        self.tiles.retain(|t| !t.leaving);
        self.closing = true;
        self.picked = picked;
        self.raised = false;
        self.hover = None;
        self.press = None;
        self.fades_from = self.open.value.clamp(0.01, 0.4);
        self.open.to(0.0);
    }

    /// Off at once.
    pub(super) fn cut(&mut self) {
        self.put_down();
        self.forget();
        self.state = None;
        self.closing = false;
        self.raised = false;
        self.tiles.clear();
        self.cards.clear();
        self.add = None;
        self.laid = None;
        self.hover = None;
        self.press = None;
        spread::note(&[]);
    }

    /// Lets go of every picture.
    pub(super) fn forget(&mut self) {
        self.wall = None;
        self.wall_asked = false;
        self.pictures.clear();
        self.minis.clear();
        self.made.clear();
        self.minis_left = self.active();
        self.carried = None;
    }

    pub(super) fn moving(&self) -> bool {
        self.active()
            && (self.stale
                || self.stirred
                || self.closing
                || (self.minis_left && self.placed)
                || !self.open.settled()
                || !self.mark.settled()
                || !self.typed.settled()
                || self.tiles.iter().any(|t| t.leaving || !t.edges.settled() || !t.no.settled())
                || self.cards.iter().any(|c| c.leaving || !c.edges.settled())
                || self.add.is_some_and(|a| !a.settled())
                || self.carry.as_ref().is_some_and(|c| !matches!(c.way, Way::Held) || [&c.w, &c.h, &c.slack.0, &c.slack.1].iter().any(|s| !s.settled())))
    }

    pub(super) fn step(&mut self, dt: f32) {
        if !self.active() {
            return;
        }
        self.stirred = false;
        self.open.step(dt);
        self.mark.step(dt);
        self.typed.step(dt);
        for t in &mut self.tiles {
            t.edges.step(dt);
            t.no.step(dt);
        }
        for c in &mut self.cards {
            c.edges.step(dt);
        }
        if let Some(a) = &mut self.add {
            a.step(dt);
        }
        if !self.stale {
            let gone: Vec<isize> = self.tiles.iter().filter(|t| t.leaving && t.edges.settled()).map(|t| t.item.hwnd).collect();
            for hwnd in &gone {
                self.pictures.remove(hwnd);
            }
            self.tiles.retain(|t| !gone.contains(&t.item.hwnd));
            let gone: Vec<u128> = self.cards.iter().filter(|c| c.leaving && c.edges.settled()).map(|c| c.desk.id).collect();
            for id in &gone {
                self.minis.retain(|(desk, _), _| desk != id);
                self.made.remove(id);
            }
            self.cards.retain(|c| !gone.contains(&c.desk.id));
        }
        self.step_carry(dt);
        if self.closing && self.open.settled() {
            self.cut();
        }
    }

    // ---- where everything stands ----

    /// Works out where everything goes, when something changed.
    fn lay(&mut self, vw: f32, vh: f32, scale: f32, origin: (i32, i32)) {
        self.screen = (origin.0, origin.1, (vw * scale).round() as i32, (vh * scale).round() as i32);
        let size = (vw, vh, scale);
        if !self.stale && self.laid == Some(size) {
            return;
        }
        let Some(state) = &self.state else { return };
        // The first time, and on another size, everything is there already.
        let first = self.laid != Some(size);
        self.laid = Some(size);
        self.stale = false;
        let strip = strip(state.desks.len(), !state.desks.is_empty(), vw, vh);
        let sizes: Vec<(f32, f32)> = state.items.iter().map(|i| ((i.at.2 - i.at.0) as f32 / scale, (i.at.3 - i.at.1) as f32 / scale)).collect();
        let places = spread::places(&sizes, room(vw, vh, &strip, !state.text.is_empty()));
        spread::note(&places);
        let put = |edges: &mut Edges, to: D2D_RECT_F, new: bool, first: bool| {
            if first {
                edges.snap(to);
            } else {
                if new {
                    edges.snap(point(to));
                }
                edges.to(to);
            }
        };
        let unplaced = |e: &Edges| e.target() == D2D_RECT_F::default();
        let mut slots = places.iter().map(|p| p.0);
        for t in &mut self.tiles {
            match slots.next().filter(|_| !t.leaving) {
                Some(slot) => {
                    let new = unplaced(&t.edges);
                    put(&mut t.edges, slot, new, first);
                }
                None => t.edges.to(point(t.edges.target())),
            }
        }
        let mut slots = strip.cards.iter().copied();
        let add_was = self.add.map(|a| a.now());
        for c in &mut self.cards {
            match slots.next().filter(|_| !c.leaving) {
                Some(slot) => {
                    let new = unplaced(&c.edges);
                    if let (true, false, Some(from)) = (new, first, add_was) {
                        // A desktop just made comes out of the card that made it.
                        c.edges.snap(from);
                    }
                    put(&mut c.edges, slot, new && add_was.is_none(), first);
                }
                None => c.edges.to(point(c.edges.target())),
            }
        }
        self.add = strip.add.map(|slot| {
            let mut e = self.add.unwrap_or_else(|| Edges::mass(slot));
            put(&mut e, slot, false, first);
            e
        });
        if let Some(to) = self.marked() {
            if first { self.mark.snap(to) } else { self.mark.to(to) }
        }
        self.aim();
    }

    /// Where the mark goes.
    fn marked(&self) -> Option<D2D_RECT_F> {
        match self.state.as_ref()?.spot {
            Spot::Window(i) => self.tiles.get(i).filter(|t| !t.leaving).map(|t| t.edges.target()),
            Spot::Desk(i) => self.cards.get(i).filter(|c| !c.leaving).map(|c| c.edges.target()),
            Spot::Add => self.add.map(|a| a.target()),
        }
    }

    /// Where tile `t` is this moment, in DIPs.
    fn tile_at(&self, t: &Tile, scale: f32) -> D2D_RECT_F {
        let place = t.edges.now();
        let r = if self.open.value == 1.0 {
            place
        } else {
            let home = if t.item.minimized {
                point(place)
            } else {
                let (x, y) = (self.screen.0, self.screen.1);
                D2D_RECT_F { left: (t.item.at.0 - x) as f32 / scale, top: (t.item.at.1 - y) as f32 / scale, right: (t.item.at.2 - x) as f32 / scale, bottom: (t.item.at.3 - y) as f32 / scale }
            };
            between(home, place, self.open.value)
        };
        on_device(D2D_RECT_F { left: r.left + t.no.value, right: r.right + t.no.value, ..r }, scale)
    }

    /// The strip comes down from over the edge of the screen.
    fn slide(&self) -> f32 {
        let foot = self.cards.first().map_or(0.0, |c| c.edges.target().bottom) + CARD_NAME + 8.0;
        (self.open.value - 1.0) * foot
    }

    fn slid(&self, r: D2D_RECT_F, scale: f32) -> D2D_RECT_F {
        let by = self.slide();
        on_device(D2D_RECT_F { top: r.top + by, bottom: r.bottom + by, ..r }, scale)
    }

    // ---- the pointer ----

    // The pointer is always its: `[switcher] mouse` is about Alt+Tab.

    fn hit(&self, x: f32, y: f32, scale: f32) -> Option<Hit> {
        let state = self.state.as_ref()?;
        let on_x = |r: D2D_RECT_F| (x - (r.right - X_IN)).hypot(y - (r.top + X_IN)) <= X_RADIUS + 3.0;
        for c in self.cards.iter().filter(|c| !c.leaving) {
            let r = self.slid(c.edges.now(), scale);
            if holds(r, x, y) && state.desks.len() > 1 && self.look.close && on_x(r) {
                return Some(Hit::DeskX(c.desk.id));
            }
            if holds(D2D_RECT_F { bottom: r.bottom + CARD_NAME, ..r }, x, y) {
                return Some(Hit::Desk(c.desk.id));
            }
        }
        if self.add.is_some_and(|a| holds(self.slid(a.now(), scale), x, y)) {
            return Some(Hit::Add);
        }
        let t = self.tiles.iter().filter(|t| !t.leaving).find(|t| holds(self.tile_at(t, scale), x, y))?;
        let on_x = self.look.close && on_x(self.tile_at(t, scale));
        Some(if on_x { Hit::WindowX(t.item.hwnd) } else { Hit::Window(t.item.hwnd) })
    }

    /// What the pointer did; what to tell the app, if anything.
    pub(super) fn pointer(&mut self, what: Pointer, scale: f32) -> Option<OverSaid> {
        if !self.listening() {
            return None;
        }
        let dips = |x: i32, y: i32| (x as f32 / scale, y as f32 / scale);
        let held = self.carry.as_ref().is_some_and(|c| matches!(c.way, Way::Held));
        match what {
            Pointer::Move(x, y) => {
                if held {
                    self.drag_to(x, y);
                    return None;
                }
                if let Some(Press { at, hit: Some(Hit::Window(hwnd)), middle: false }) = self.press {
                    if ((x - at.0) as f32).hypot((y - at.1) as f32) >= LIFT * scale && self.can_carry() {
                        self.press = None;
                        self.lift(hwnd, at, (x, y), scale);
                        return None;
                    }
                }
                let (dx, dy) = dips(x, y);
                let hover = self.hit(dx, dy, scale);
                self.stirred |= std::mem::replace(&mut self.hover, hover) != hover;
                None
            }
            // The left button is the one that holds: with it down, the
            // middle one does nothing.
            Pointer::Down { middle: true, .. } if held || self.press.is_some_and(|p| !p.middle) => None,
            Pointer::Down { x, y, middle } => {
                let (dx, dy) = dips(x, y);
                self.press = Some(Press { at: (x, y), hit: self.hit(dx, dy, scale), middle });
                None
            }
            Pointer::Up { x, y, middle } => {
                if held {
                    if middle {
                        return None;
                    }
                    self.drag_to(x, y);
                    return self.let_go();
                }
                // Only the button that went down counts.
                let press = self.press.take_if(|p| p.middle == middle)?;
                let (dx, dy) = dips(x, y);
                // A click is one that comes up on what it went down on.
                if self.hit(dx, dy, scale) != press.hit {
                    return None;
                }
                match (press.hit, press.middle) {
                    (Some(Hit::Window(h)), true) => self.look.close.then_some(OverSaid::Close(h)),
                    (_, true) => None,
                    (Some(Hit::Window(h)), _) => Some(OverSaid::Pick(h)),
                    (Some(Hit::WindowX(h)), _) => Some(OverSaid::Close(h)),
                    (Some(Hit::Desk(id)), _) => Some(OverSaid::Go(id)),
                    (Some(Hit::DeskX(id)), _) => Some(OverSaid::Remove(id)),
                    (Some(Hit::Add), _) => Some(OverSaid::Add),
                    (None, _) => Some(OverSaid::Missed),
                }
            }
            Pointer::Lost => {
                self.press = None;
                self.put_back(false);
                None
            }
            Pointer::Wheel(notches) => (notches != 0).then_some(OverSaid::Turn(-notches)),
        }
    }

    /// There's somewhere to carry a window to.
    fn can_carry(&self) -> bool {
        let desks = self.state.as_ref().is_some_and(|s| s.moves && !s.desks.is_empty());
        self.carry.is_none() && (desks || screens() > 1)
    }

    fn px(&self, r: D2D_RECT_F, scale: f32) -> D2D_RECT_F {
        let (x, y) = (self.screen.0 as f32, self.screen.1 as f32);
        D2D_RECT_F { left: r.left * scale + x, top: r.top * scale + y, right: r.right * scale + x, bottom: r.bottom * scale + y }
    }

    /// Takes a window off its place, held where it was pressed.
    fn lift(&mut self, hwnd: isize, from: (i32, i32), to: (i32, i32), scale: f32) {
        let Some(tile) = self.tiles.iter().find(|t| t.item.hwnd == hwnd) else { return };
        let r = self.px(self.tile_at(tile, scale), scale);
        let (sx, sy) = (self.screen.0, self.screen.1);
        let at = ((from.0 + sx) as f32, (from.1 + sy) as f32);
        let grab = (clamp01((at.0 - r.left) / wide(r).max(1.0)), clamp01((at.1 - r.top) / tall(r).max(1.0)));
        let slack = |v: f32| {
            let mut s = Spring::mass(v, Class::Light);
            s.to(0.0);
            s
        };
        self.hover = None;
        self.carry = Some(Carry {
            hwnd,
            grab,
            pointer: ((to.0 + sx) as f32, (to.1 + sy) as f32),
            speed: (0.0, 0.0),
            moved: Instant::now(),
            w: Spring::mass(wide(r), Class::Medium),
            h: Spring::mass(tall(r), Class::Medium),
            slack: (slack((from.0 - to.0) as f32), slack((from.1 - to.1) as f32)),
            over: None,
            way: Way::Held,
        });
        self.stirred = true;
        self.aim();
    }

    fn drag_to(&mut self, x: i32, y: i32) {
        let to = ((x + self.screen.0) as f32, (y + self.screen.1) as f32);
        let Some(c) = &mut self.carry else { return };
        let dt = c.moved.elapsed().as_secs_f32();
        if to != c.pointer {
            if dt > 0.0005 {
                let v = ((to.0 - c.pointer.0) / dt, (to.1 - c.pointer.1) / dt);
                // One jumpy sample isn't the hand's speed.
                let k = clamp01(dt / 0.03).max(0.35);
                c.speed = (c.speed.0 + (v.0 - c.speed.0) * k, c.speed.1 + (v.1 - c.speed.1) * k);
                c.moved = Instant::now();
            }
            c.pointer = to;
            self.stirred = true;
        }
        self.aim();
    }

    /// What a held window is over, and the size it takes there.
    fn aim(&mut self) {
        let Some((_, _, scale)) = self.laid else { return };
        let Some(c) = &self.carry else { return };
        if !matches!(c.way, Way::Held) {
            return;
        }
        let over = self.over(c.hwnd, c.pointer, scale);
        let size = self.landing(c.hwnd, over, scale).map(|r| (wide(r), tall(r)));
        let slot = self.tiles.iter().find(|t| t.item.hwnd == c.hwnd).map(|t| t.edges.target());
        let size = size.or(slot.map(|r| (wide(r) * scale, tall(r) * scale)));
        let Some(c) = &mut self.carry else { return };
        self.stirred |= c.over != over;
        c.over = over;
        if let Some((w, h)) = size {
            c.w.to(w.max(1.0));
            c.h.to(h.max(1.0));
        }
    }

    /// Where a window let go at `p` (screen pixels) would go.
    fn over(&self, hwnd: isize, p: (f32, f32), scale: f32) -> Option<DropTo> {
        let state = self.state.as_ref()?;
        let (sx, sy, sw, sh) = self.screen;
        let (x, y) = (p.0 - sx as f32, p.1 - sy as f32);
        if x < 0.0 || y < 0.0 || x >= sw as f32 || y >= sh as f32 {
            return nightsky_win::window_move::screen_under(p.0 as i32, p.1 as i32).map(DropTo::Screen);
        }
        if !state.moves {
            return None;
        }
        let (x, y) = (x / scale, y / scale);
        let near = CARD_GAP / 2.0;
        for c in self.cards.iter().filter(|c| !c.leaving) {
            if holds(grown(D2D_RECT_F { bottom: c.edges.target().bottom + CARD_NAME, ..c.edges.target() }, near), x, y) {
                // On its own desktop already.
                let there = c.desk.windows.iter().any(|w| w.hwnd == hwnd);
                return (!there).then_some(DropTo::Desk(c.desk.id));
            }
        }
        self.add.filter(|a| holds(grown(a.target(), near), x, y)).map(|_| DropTo::NewDesk)
    }

    /// Where a window lands on `to`, in screen pixels: right where it will
    /// stand, or be shown.
    fn landing(&self, hwnd: isize, to: Option<DropTo>, scale: f32) -> Option<D2D_RECT_F> {
        let item = &self.tiles.iter().find(|t| t.item.hwnd == hwnd)?.item;
        let card = match to? {
            DropTo::Screen(screen) => {
                let Rect { left, top, right, bottom } = nightsky_win::window_move::landing(hwnd, screen)?;
                return Some(D2D_RECT_F { left: left as f32, top: top as f32, right: right as f32, bottom: bottom as f32 });
            }
            DropTo::Desk(id) => self.cards.iter().find(|c| c.desk.id == id && !c.leaving)?.edges.target(),
            DropTo::NewDesk => {
                // The desktop made for it, once it's there: the last.
                let made = match self.carry.as_ref().map(|c| &c.way) {
                    Some(Way::Going { known, .. }) => self.cards.iter().find(|c| !c.leaving && !known.contains(&c.desk.id)),
                    _ => None,
                };
                match made {
                    Some(c) => c.edges.target(),
                    None => {
                        // Before that, as it will be on the card that adds one.
                        let a = self.add?.target();
                        let k = wide(a) / (self.screen.2.max(1) as f32 / scale);
                        let h = self.screen.3 as f32 / scale * k;
                        let (_, y) = centre(a);
                        rect(a.left, y - h / 2.0, wide(a), h)
                    }
                }
            }
        };
        let card = self.px(card, scale);
        let there = self.cards.iter().flat_map(|c| &c.desk.windows).find(|w| w.hwnd == hwnd);
        let at = there.map_or(item.at, |w| w.at);
        // A minimized one isn't seen on its desktop.
        Some(if there.is_some_and(|w| w.minimized) { point(card) } else { on_card(at, self.screen, card) })
    }

    /// Lets go of the held window.
    fn let_go(&mut self) -> Option<OverSaid> {
        let (_, _, scale) = self.laid?;
        let c = self.carry.as_ref()?;
        let (hwnd, Some(to)) = (c.hwnd, c.over) else {
            self.put_back(false);
            return None;
        };
        let dest = self.landing(hwnd, Some(to), scale)?;
        let c = self.carry.as_mut()?;
        // Held still before it was let go, it has no speed of its own.
        let speed = if c.moved.elapsed() > Duration::from_millis(60) { (0.0, 0.0) } else { (c.speed.0.clamp(-4000.0, 4000.0), c.speed.1.clamp(-4000.0, 4000.0)) };
        let mut edges = Edges::thrown(c.now(), speed);
        edges.to(dest);
        if motion::calm() {
            edges.snap(dest);
        }
        let known = self.cards.iter().filter(|c| !c.leaving).map(|c| c.desk.id).collect();
        c.way = Way::Going { to, edges, since: Instant::now(), went: false, known };
        self.stirred = true;
        Some(OverSaid::Drop { hwnd, to })
    }

    /// Back to its place: Escape, nowhere to go, or (`no`) refused.
    pub(super) fn put_back(&mut self, no: bool) -> bool {
        let Some((_, _, scale)) = self.laid else { return false };
        let Some(c) = &self.carry else { return false };
        if matches!(c.way, Way::Back(_)) {
            return true;
        }
        let hwnd = c.hwnd;
        let slot = self.tiles.iter().find(|t| t.item.hwnd == hwnd).map(|t| self.px(t.edges.target(), scale));
        let Some(slot) = slot else {
            self.put_down();
            return true;
        };
        let c = self.carry.as_mut().expect("carried");
        let mut edges = Edges::thrown(c.now(), (0.0, 0.0));
        edges.to(slot);
        if motion::calm() {
            edges.snap(slot);
        }
        c.way = Way::Back(edges);
        if no && let Some(t) = self.tiles.iter_mut().find(|t| t.item.hwnd == hwnd) {
            t.no.shake(8.0, 3);
        }
        self.stirred = true;
        true
    }

    /// The app said a window didn't go where it was let go.
    pub(super) fn refused(&mut self, hwnd: isize) {
        if self.carry.as_ref().is_some_and(|c| c.hwnd == hwnd && matches!(c.way, Way::Going { .. })) {
            self.put_back(true);
        } else if let Some(t) = self.tiles.iter_mut().find(|t| t.item.hwnd == hwnd) {
            t.no.shake(8.0, 3);
        }
        self.stirred = true;
    }

    /// Escape while a window is held puts it back, and does nothing else.
    pub(super) fn escape(&mut self) -> bool {
        self.press = None;
        self.carry.as_ref().is_some_and(|c| matches!(c.way, Way::Held)) && self.put_back(false)
    }

    /// Something new from the app: whether a let-go window is where it was going.
    fn answered(&mut self) {
        let Some(c) = &self.carry else { return };
        let hwnd = c.hwnd;
        let Some(state) = &self.state else { return };
        let item = state.items.iter().find(|i| i.hwnd == hwnd);
        let on = |id: u128| state.desks.iter().any(|d| d.id == id && d.windows.iter().any(|w| w.hwnd == hwnd));
        let gone = item.is_none() && !state.desks.iter().any(|d| d.windows.iter().any(|w| w.hwnd == hwnd));
        let arrived = match &c.way {
            Way::Going { to: DropTo::Desk(id), .. } => on(*id),
            Way::Going { to: DropTo::NewDesk, known, .. } => state.desks.iter().any(|d| !known.contains(&d.id) && d.windows.iter().any(|w| w.hwnd == hwnd)),
            Way::Going { to: DropTo::Screen(screen), .. } => item.is_none_or(|i| nightsky_win::window_move::screen_under((i.at.0 + i.at.2) / 2, (i.at.1 + i.at.3) / 2) == Some(*screen)),
            // It closed, or left, in the pointer's hand.
            Way::Held | Way::Back(_) if item.is_none() => return self.put_down(),
            _ => return,
        };
        if gone && !arrived {
            return self.put_down();
        }
        if let Some(Carry { way: Way::Going { went, .. }, .. }) = &mut self.carry {
            *went |= arrived;
        }
    }

    fn step_carry(&mut self, dt: f32) {
        let Some((_, _, scale)) = self.laid else { return };
        // The place it's going to can move: a new desktop takes its place on the strip.
        let dest = match self.carry.as_ref().map(|c| (&c.way, c.hwnd)) {
            Some((Way::Going { to: to @ (DropTo::Desk(_) | DropTo::NewDesk), .. }, hwnd)) => self.landing(hwnd, Some(*to), scale),
            Some((Way::Back(_), hwnd)) => self.tiles.iter().find(|t| t.item.hwnd == hwnd).map(|t| self.px(t.edges.target(), scale)),
            _ => None,
        };
        let Some(c) = &mut self.carry else { return };
        for s in [&mut c.w, &mut c.h, &mut c.slack.0, &mut c.slack.1] {
            s.step(dt);
        }
        let (mut done, mut late) = (false, false);
        match &mut c.way {
            Way::Held => {}
            Way::Going { edges, since, went, .. } => {
                if let Some(d) = dest {
                    edges.to(d);
                }
                edges.step(dt);
                done = edges.landed() && *went;
                late = !*went && since.elapsed() > ANSWER;
            }
            Way::Back(edges) => {
                if let Some(d) = dest {
                    edges.to(d);
                }
                edges.step(dt);
                done = edges.landed();
            }
        }
        if done {
            let back = matches!(c.way, Way::Back(_));
            let hwnd = c.hwnd;
            self.carry = None;
            // Still listed after going somewhere: it comes up in its place anew.
            if !back && let Some(t) = self.tiles.iter_mut().find(|t| t.item.hwnd == hwnd) {
                let to = t.edges.target();
                t.edges.snap(point(to));
                t.edges.to(to);
            }
            self.stirred = true;
        } else if late {
            self.put_back(true);
        }
    }

    /// Nothing in the hand any more, at once.
    fn put_down(&mut self) {
        self.carry = None;
        self.carried = None;
        if std::mem::take(&mut self.hand_up)
            && let Some(hand) = self.hand
        {
            super::surface::hide_window(hand);
        }
    }

    // ---- the live pictures ----

    /// Moves the live pictures. `target` is the clear window under the stage's.
    pub(super) fn place(&mut self, target: HWND, vw: f32, vh: f32, scale: f32, origin: (i32, i32)) {
        self.placed = true;
        self.lay(vw, vh, scale, origin);
        let wallpaper = super::wallpick::backdrop::source_rect(self.screen, wallpaper_origin());
        self.place_wall(target, wallpaper);
        self.place_tiles(target, scale);
        self.place_carried();
        self.place_minis(target, scale, wallpaper);
    }

    /// There's a wallpaper to put behind the windows' pictures.
    fn walled(&self) -> bool {
        self.wall.is_some() || cfg!(test)
    }

    /// How much of the wallpaper is over the real windows: none of it on the
    /// first and the last frame, and all of it a little past half way, so the
    /// windows themselves are hardly seen beside their pictures.
    fn wall_on(&self) -> f32 {
        clamp01((self.open.value - 0.08) * 1.9)
    }

    /// How much of the windows' pictures shows. Over the wallpaper they fly
    /// all but home before the windows themselves take over.
    fn tiles_on(&self) -> f32 {
        match (self.closing, self.walled()) {
            (false, _) => 1.0,
            (true, true) => clamp01(self.open.value / self.fades_from),
            (true, false) => clamp01(self.open.value),
        }
    }

    /// The wallpaper, made first: whatever is made later is over it.
    fn place_wall(&mut self, target: HWND, part: RECT) {
        if !std::mem::replace(&mut self.wall_asked, true) {
            self.wall = wallpaper_layer().and_then(|w| Thumb::new(target, w));
        }
        let on = (self.wall_on() * 255.0).round() as u8;
        if let Some(wall) = &mut self.wall {
            wall.put(RECT { left: 0, top: 0, right: self.screen.2, bottom: self.screen.3 }, Some(part), on);
        }
    }

    fn place_tiles(&mut self, target: HWND, scale: f32) {
        let fade = self.tiles_on();
        let chosen = self.chosen();
        // The chosen window flies home over the ones that fade.
        if self.closing && self.picked && !std::mem::replace(&mut self.raised, true)
            && let Some(hwnd) = chosen
            && let Some(new) = Thumb::new(target, hwnd)
        {
            // The one it had goes once the new one is in place.
            let old = self.pictures.insert(hwnd, new);
            self.place_tile(target, hwnd, scale, 1.0);
            drop(old);
        }
        // The one made last is on top: the window in front, first on the list.
        for i in (0..self.tiles.len()).rev() {
            let hwnd = self.tiles[i].item.hwnd;
            let home = self.closing && self.picked && chosen == Some(hwnd);
            self.place_tile(target, hwnd, scale, if home { 1.0 } else { fade });
        }
    }

    fn place_tile(&mut self, target: HWND, hwnd: isize, scale: f32, fade: f32) {
        let Some(tile) = self.tiles.iter().find(|t| t.item.hwnd == hwnd) else { return };
        let at = self.tile_at(tile, scale);
        // Shown in the hand's window instead, once it has a picture there.
        let lifted = self.carry.as_ref().is_some_and(|c| c.hwnd == hwnd) && self.carried.is_some();
        let t = match self.pictures.entry(hwnd) {
            Entry::Occupied(t) => t.into_mut(),
            Entry::Vacant(v) => {
                let Some(t) = Thumb::new(target, hwnd) else { return };
                v.insert(t)
            }
        };
        if lifted {
            return t.hide();
        }
        t.put(pixels(at, scale), None, (fade * 255.0).round() as u8);
    }

    fn place_carried(&mut self) {
        let Some(c) = &self.carry else {
            // Its place has its own picture again (made before this one goes).
            return self.put_down();
        };
        let Some(hand) = self.hand else { return };
        let r = c.now();
        let hwnd = c.hwnd;
        let (vx, vy, vw, vh) = every_screen();
        let fresh = self.carried.is_none();
        if fresh {
            self.carried = Thumb::new(hand, hwnd);
        }
        let Some(t) = &mut self.carried else { return };
        let dest = pixels(D2D_RECT_F { left: r.left - vx as f32, top: r.top - vy as f32, right: r.right - vx as f32, bottom: r.bottom - vy as f32 }, 1.0);
        t.put(dest, None, 255);
        if !std::mem::replace(&mut self.hand_up, true) {
            super::surface::show_window(hand, vx, vy, vw, vh);
        }
        if fresh {
            // The one in its place goes the same frame.
            if let Some(p) = self.pictures.get_mut(&hwnd) {
                p.hide();
            }
        }
    }

    /// The desktops' little pictures: the wallpaper, then its windows from
    /// the back. A few are made a frame; the strip is still on its way then.
    fn place_minis(&mut self, target: HWND, scale: f32, wallpaper: RECT) {
        let mut budget = if self.open.value > 0.0 { PICTURES_A_FRAME } else { 0 };
        let mut left = false;

        for k in 0..self.cards.len() {
            let card = self.slid(self.cards[k].edges.now(), scale);
            let desk = &self.cards[k].desk;
            let id = desk.id;
            let shown: Vec<Mini> = desk.windows.iter().filter(|w| !w.minimized && meets(w.at, self.screen)).copied().collect();
            let order: Vec<isize> = std::iter::once(0).chain(shown.iter().map(|w| w.hwnd)).collect();
            let made = self.made.entry(id).or_default();
            made.retain(|h| {
                let keep = order.contains(h);
                if !keep {
                    self.minis.remove(&(id, *h));
                }
                keep
            });
            // Out of order from here on: made again, back to front.
            let same = made.iter().zip(&order).take_while(|(a, b)| a == b).count();
            let mut old: Vec<Thumb> = Vec::new();
            for h in made.drain(same..) {
                old.extend(self.minis.remove(&(id, h)));
            }
            for h in &order[same..] {
                if budget == 0 && old.is_empty() {
                    left = true;
                    break;
                }
                budget = budget.saturating_sub(1);
                let source = if *h == 0 { wallpaper_layer() } else { Some(*h) };
                // One that can't be had is passed over, not asked for each frame.
                made.push(*h);
                if let Some(t) = source.and_then(|s| Thumb::new(target, s)) {
                    self.minis.insert((id, *h), t);
                }
            }
            let fade = if self.closing { (self.open.value.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 255 };
            if let Some(t) = self.minis.get_mut(&(id, 0)) {
                t.put(pixels(card, scale), Some(wallpaper), fade);
            }
            for w in shown {
                let Some(t) = self.minis.get_mut(&(id, w.hwnd)) else { continue };
                // One on its way here in the hand shows once it's there.
                let coming = self.carry.as_ref().is_some_and(|c| c.hwnd == w.hwnd && matches!(c.way, Way::Going { to: DropTo::Desk(_) | DropTo::NewDesk, .. }));
                let all = on_card(w.at, self.screen, card);
                match cut(all, t.whole(), card).filter(|_| !coming) {
                    // All of it is on the card, and always was.
                    Some((dest, _)) if dest == all && t.last.is_none_or(|l| l.1.is_none()) => t.put(pixels(dest, scale), None, fade),
                    Some((dest, part)) => t.put(pixels(dest, scale), Some(part), fade),
                    None => t.hide(),
                }
            }
            drop(old);
        }
        self.minis_left = left;
    }

    fn chosen(&self) -> Option<isize> {
        let state = self.state.as_ref()?;
        let Spot::Window(i) = state.spot else { return None };
        state.items.get(i).map(|i| i.hwnd)
    }

    // ---- everything round the pictures ----

    pub(super) fn draw(&mut self, d: &Draw, scale: f32, origin: (i32, i32), pictures: &mut Pictures) {
        let (g, tk) = (d.g, d.p);
        let (vw, vh) = size(g);
        self.lay(vw, vh, scale, origin);
        let Some(state) = &self.state else { return };
        let open = clamp01(self.open.value);
        let lifted = self.carry.as_ref().map(|c| c.hwnd);
        let tiles: Vec<(&Tile, D2D_RECT_F)> = self.tiles.iter().map(|t| (t, self.tile_at(t, scale))).collect();
        let cards: Vec<(&Card, D2D_RECT_F)> = self.cards.iter().map(|c| (c, self.slid(c.edges.now(), scale))).collect();
        // A card with no wallpaper to show (Explorer starting) stays solid.
        let pictured = |c: &Card| self.minis.contains_key(&(c.desk.id, 0)) || cfg!(test);
        let holes: Vec<D2D_RECT_F> = tiles.iter().filter(|(t, _)| Some(t.item.hwnd) != lifted).map(|t| t.1).chain(cards.iter().filter(|(c, _)| pictured(c)).map(|c| c.1)).filter(|r| wide(*r) > 0.0 && tall(*r) > 0.0).collect();
        let corners = |r: &D2D_RECT_F| [(r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom)];
        let round: Vec<[(f32, f32); 4]> = spread::around(rect(0.0, 0.0, vw, vh), &holes).iter().map(corners).collect();
        let background = self.look.background;
        if let Some(glass) = &g.glass {
            let outlines: Vec<Vec<(f32, f32)>> = round.iter().map(|q| q.iter().map(|p| (p.0 * g.scale, p.1 * g.scale)).collect()).collect();
            let blurred = matches!(background, SwitchBackground::Style | SwitchBackground::Blur);
            glass.shapes(&outlines, if blurred { open } else { 0.0 });
        }
        let tint = match background {
            SwitchBackground::Style | SwitchBackground::Blur => Some((tk.panel, 0.42)),
            SwitchBackground::Dim => Some((BLACK, DIM)),
            SwitchBackground::Nothing => None,
        };
        if let Some((colour, a)) = tint {
            g.fill_quads(&round, colour, a * open);
        }

        // The desktops.
        let over = self.carry.as_ref().filter(|c| matches!(c.way, Way::Held | Way::Going { .. })).and_then(|c| c.over);
        for (k, (c, r)) in cards.iter().enumerate() {
            let a = clamp01(wide(*r) / wide(c.edges.target()).max(1.0) * 2.0 - 1.0) * if c.leaving { 0.5 } else { 1.0 };
            if !pictured(c) {
                g.fill_round(*r, 2.0, tk.screen, tk.screen_opacity.max(0.86) * a);
            }
            let here = !c.leaving && k == state.current;
            let target = over == Some(DropTo::Desk(c.desk.id));
            if target {
                g.fill_round(*r, 2.0, tk.accent, 0.22);
            }
            g.stroke_round(*r, 2.0, if here || target { tk.accent } else { tk.line_strong }, if here || target { a } else { 0.9 * a }, if here || target { 2.0 } else { 1.0 });
            let name = rect(r.left - CARD_GAP / 2.0 + 2.0, r.bottom + 3.0, wide(*r) + CARD_GAP - 4.0, CARD_NAME - 3.0);
            let across = (g.width_of(&c.desk.name, &g.fonts.small) + 14.0).min(wide(name));
            plate(g, tk, rect(centre(*r).0 - across / 2.0, name.top, across, tall(name)), a);
            g.center(&c.desk.name, &g.fonts.small, name, tk.ink, a * if here { 1.0 } else { UNCHOSEN });
        }
        if let Some(r) = self.add.map(|e| self.slid(e.now(), scale)) {
            let target = over == Some(DropTo::NewDesk);
            let lit = target || self.hover == Some(Hit::Add);
            g.fill_round(r, 2.0, if target { tk.accent } else { tk.panel }, if target { 0.22 } else { 0.5 });
            g.stroke_round(r, 2.0, if lit { tk.accent } else { tk.line_strong }, 0.9, if target { 2.0 } else { 1.0 });
            let (x, y) = centre(r);
            let arm = on_pixels((tall(r) * 0.12).clamp(6.0, 11.0), scale);
            let ink = if lit { tk.ink } else { tk.soft };
            g.line((x - arm, y), (x + arm, y), ink, 1.0, 2.0);
            g.line((x, y - arm), (x, y + arm), ink, 1.0, 2.0);
        }

        // Names come in once the windows are nearly there.
        let names = if self.closing { 0.0 } else { clamp01(open * 3.0 - 2.0) };
        let chosen = self.chosen();
        for (t, r) in tiles.iter().rev() {
            let item = &t.item;
            let to = t.edges.target();
            if Some(item.hwnd) == lifted {
                // Its place is kept while it's away.
                g.stroke_round(*r, 2.0, tk.line_strong, 0.7 * names, 1.0);
                continue;
            }
            // One coming or going has its name with its size.
            let there = if t.leaving { 0.0 } else { clamp01(wide(*r) / wide(to).max(1.0) * 3.0 - 2.0) };
            let on = names * there;
            if on <= 0.0 {
                continue;
            }
            let chosen = chosen == Some(item.hwnd);
            g.stroke_round(*r, 2.0, tk.line, 0.5 * on, 1.0);
            let name = if item.title.is_empty() { &item.app } else { &item.title };
            let room = wide(*r).max(150.0);
            let (cx, top) = (centre(*r).0, r.bottom + NAME.0);
            let across = (g.width_of(name, &g.fonts.small) + 2.0).min(room - 26.0);
            let left = cx - (across + 26.0) / 2.0;
            plate(g, tk, rect(left - 6.0, top + 2.0, across + 38.0, NAME.1 - 4.0), on);
            let a = on * if chosen { 1.0 } else { UNCHOSEN };
            match pictures(g, &item.icon) {
                Some((bitmap, bw, bh, fade)) => fitted_small(g, &bitmap, bw, bh, rect(left, top + 3.0, 20.0, 20.0), a * fade),
                None => g.icon("window", left + 10.0, top + 13.0, 14.0, tk.ink, a),
            }
            g.left(name, &g.fonts.small, rect(left + 26.0, top, across, NAME.1), tk.ink, a);
        }

        // The pointer's own mark, and the X.
        if names > 0.0 && lifted.is_none() {
            let at = match self.hover {
                Some(Hit::Window(h) | Hit::WindowX(h)) => tiles.iter().find(|(t, _)| t.item.hwnd == h && !t.leaving).map(|(_, r)| (*r, true)),
                Some(Hit::Desk(id) | Hit::DeskX(id)) => cards.iter().find(|(c, _)| c.desk.id == id && !c.leaving).map(|(_, r)| (*r, state.desks.len() > 1)),
                _ => None,
            };
            if let Some((r, x)) = at {
                g.stroke_round(grown(r, 2.0), 4.0, tk.accent, 0.7 * names, 1.5);
                if x && self.look.close {
                    draw_x(g, tk, r.right - X_IN, r.top + X_IN, names);
                }
            }
        }

        // The mark slides to the one chosen, and rides with it.
        if names > 0.0 && self.marked().is_some() {
            let on_strip = !matches!(state.spot, Spot::Window(_));
            let r = self.mark.now();
            let r = if on_strip { self.slid(r, scale) } else {
                let shake = match state.spot {
                    Spot::Window(i) => self.tiles.get(i).map_or(0.0, |t| t.no.value),
                    _ => 0.0,
                };
                let back = tiles.iter().find(|(t, _)| Some(t.item.hwnd) == chosen).map(|(t, at)| (t.edges.now(), *at));
                // On the last of the way open the window isn't quite there yet.
                let off = back.map_or(0.0, |(place, at)| at.top - place.top);
                let r = on_device(r, scale);
                D2D_RECT_F { left: r.left + shake, right: r.right + shake, top: r.top + off, bottom: r.bottom + off }
            };
            g.stroke_round(grown(r, 5.0), 7.0, tk.accent, names, 3.0);
        }

        // What's typed.
        let typed = clamp01(self.typed.value) * names;
        if typed > 0.0 {
            let foot = strip(state.desks.len(), true, vw, vh).bottom.max(spread::area(vw, vh).top);
            let across = within(g.width_of(&state.text, &g.fonts.title) + 64.0, 240.0, vw * 0.6);
            let r = on_device(rect((vw - across) / 2.0, foot - 2.0, across, 38.0), scale);
            g.fill_round(r, 4.0, tk.screen, tk.screen_opacity.max(0.9) * typed);
            g.stroke_round(r, 4.0, tk.accent, typed, 1.5);
            g.icon("search", r.left + 21.0, centre(r).1, 16.0, tk.soft, typed);
            let line = rect(r.left + 40.0, r.top + (38.0 - 26.0) / 2.0, across - 56.0, 26.0);
            g.left(&state.text, &g.fonts.title, line, tk.ink, typed);
        }
        if state.items.is_empty() {
            let line = if state.text.trim().is_empty() { "No windows here" } else { "No window matches" };
            let across = g.width_of(line, &g.fonts.title) + 36.0;
            plate(g, tk, rect((vw - across) / 2.0, vh * 0.5 - 6.0, across, 40.0), names);
            g.center(line, &g.fonts.title, rect(vw * 0.2, vh * 0.5, vw * 0.6, 28.0), tk.ink, names);
        }

        // The quiet line at the bottom.
        let above = chosen.is_some_and(|h| state.items.iter().any(|i| i.hwnd == h && i.above_us));
        let (line, colour, a) = match &state.note {
            Some(note) => (note.as_str(), tk.ink, 1.0),
            None if above => (ABOVE_US, tk.signal, 1.0),
            None if state.moves && state.desks.len() > 1 => ("Type to search  ·  Enter opens  ·  Delete closes  ·  Ctrl and a number sends it to that desktop", tk.ink, UNCHOSEN),
            None => ("Type to search  ·  Enter opens  ·  Delete closes", tk.ink, UNCHOSEN),
        };
        let across = (g.width_of(line, &g.fonts.small) + 24.0).min(vw * 0.8);
        plate(g, tk, rect((vw - across) / 2.0, vh - 36.0, across, 24.0), names);
        g.center(line, &g.fonts.small, rect(vw * 0.1, vh - 34.0, vw * 0.8, 20.0), colour, a * names);
    }
}

/// How strong the names of the windows and desktops not chosen are.
const UNCHOSEN: f32 = 0.82;

/// What a name is written on, so that it's as easy to read on any wallpaper.
fn plate(g: &super::gfx::Gfx, tk: &nightsky_theme::Theme, r: D2D_RECT_F, a: f32) {
    g.fill_round(r, 4.0, tk.panel, 0.66 * a);
}

/// Whether any of `at` is on the screen `screen` (x, y, w, h).
fn meets(at: (i32, i32, i32, i32), screen: (i32, i32, i32, i32)) -> bool {
    at.0 < screen.0 + screen.2 && at.2 > screen.0 && at.1 < screen.1 + screen.3 && at.3 > screen.1
}

fn screens() -> i32 {
    // SAFETY: a plain query.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CMONITORS) }
}

/// The rectangle round every screen: x, y, w, h.
fn every_screen() -> (i32, i32, i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
    // SAFETY: plain queries.
    unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) }
}

/// The window Windows draws the desktop's wallpaper in.
fn wallpaper_layer() -> Option<isize> {
    // SAFETY: a plain query.
    unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(windows::core::w!("Progman"), None) }.ok().map(|h| h.0 as isize)
}

fn wallpaper_origin() -> (i32, i32) {
    let mut r = RECT::default();
    if let Some(h) = wallpaper_layer() {
        // SAFETY: reads into a local.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(HWND(h as *mut _), &mut r) };
    }
    (r.left, r.top)
}

#[cfg(test)]
mod live;

#[cfg(test)]
mod tests {
    use super::*;

    const VW: f32 = 1600.0;
    const VH: f32 = 1000.0;
    /// At 125%, on a screen that isn't the first.
    const SCALE: f32 = 1.25;
    const AT: (i32, i32) = (-2000, 0);

    fn window(n: isize) -> SwitchItem {
        let k = n as i32;
        SwitchItem { hwnd: n, title: format!("Window {n}"), app: "App".into(), icon: String::new(), at: (AT.0 + 60 + 90 * k, 40 + 50 * k, AT.0 + 960 + 90 * k, 740 + 50 * k), minimized: false, above_us: false }
    }

    fn desk(id: u128, windows: &[isize]) -> OverDesk {
        OverDesk { id, name: format!("Desktop {id}"), windows: windows.iter().map(|h| Mini { hwnd: *h, at: window(*h).at, minimized: false }).collect() }
    }

    fn state(n: isize) -> OverState {
        OverState { items: (1..=n).map(window).collect(), spot: Spot::Window(0), text: String::new(), desks: vec![desk(10, &(1..=n).collect::<Vec<_>>()), desk(20, &[])], current: 0, moves: true, note: None }
    }

    fn lay(o: &mut Overview) {
        o.lay(VW, VH, SCALE, AT);
    }

    fn run(o: &mut Overview, ms: u32) {
        for _ in 0..ms / 4 {
            o.step(0.004);
            if o.active() {
                lay(o);
            }
        }
    }

    fn opened(n: isize) -> Overview {
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let mut o = Overview::new();
        o.show(state(n));
        lay(&mut o);
        o
    }

    fn at(o: &Overview, hwnd: isize) -> D2D_RECT_F {
        o.tile_at(o.tiles.iter().find(|t| t.item.hwnd == hwnd).unwrap(), SCALE)
    }

    fn near(a: D2D_RECT_F, b: D2D_RECT_F, by: f32) -> bool {
        [a.left - b.left, a.top - b.top, a.right - b.right, a.bottom - b.bottom].iter().all(|d| d.abs() <= by)
    }

    /// A point in the stage's pixels.
    fn px((x, y): (f32, f32)) -> (i32, i32) {
        ((x * SCALE) as i32, (y * SCALE) as i32)
    }

    /// Presses window `hwnd` and carries it to `to` (DIPs), in small steps.
    fn carry(o: &mut Overview, hwnd: isize, to: (f32, f32)) {
        let from = centre(at(o, hwnd));
        let (x, y) = px(from);
        assert_eq!(o.pointer(Pointer::Down { x, y, middle: false }, SCALE), None);
        for k in 1..=10 {
            let k = k as f32 / 10.0;
            let (x, y) = px((from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k));
            assert_eq!(o.pointer(Pointer::Move(x, y), SCALE), None);
            run(o, 8);
        }
    }

    fn card(o: &Overview, id: u128) -> D2D_RECT_F {
        o.cards.iter().find(|c| c.desk.id == id).unwrap().edges.target()
    }

    #[test]
    fn it_opens_from_the_desktop_as_it_is_and_every_window_goes_home() {
        let mut o = opened(6);
        for n in 1..=6 {
            let w = window(n).at;
            let home = D2D_RECT_F { left: (w.0 - AT.0) as f32 / SCALE, top: w.1 as f32 / SCALE, right: (w.2 - AT.0) as f32 / SCALE, bottom: w.3 as f32 / SCALE };
            assert!(near(at(&o, n), home, 0.01), "{n}: {:?}", at(&o, n));
        }
        assert!(o.slid(card(&o, 10), SCALE).bottom + CARD_NAME <= 0.0, "the strip starts out of sight");
        let mut last = at(&o, 1);
        for _ in 0..80 {
            run(&mut o, 4);
            let now = at(&o, 1);
            assert!(near(now, last, 130.0), "no jump: {last:?} to {now:?}");
            last = now;
        }
        assert!(!o.moving(), "and it rests");
        let free = room(VW, VH, &strip(2, true, VW, VH), false);
        for n in 1..=6 {
            let r = at(&o, n);
            assert!(r.top >= free.top - 1.0 && r.bottom + NAME.0 + NAME.1 <= free.bottom + 1.0, "under the strip");
        }
        o.close(false);
        run(&mut o, 112);
        assert!(o.active() && near(at(&o, 2), { let w = window(2).at; D2D_RECT_F { left: (w.0 - AT.0) as f32 / SCALE, top: w.1 as f32 / SCALE, right: (w.2 - AT.0) as f32 / SCALE, bottom: w.3 as f32 / SCALE } }, 90.0), "nearly home");
        run(&mut o, 40);
        assert!(!o.active() && !o.moving() && o.pictures.is_empty(), "gone, with nothing kept");
    }

    #[test]
    fn a_minimized_window_grows_from_nothing_and_shrinks_away() {
        let mut o = Overview::new();
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let mut s = state(3);
        s.items[1].minimized = true;
        o.show(s);
        lay(&mut o);
        assert!(wide(at(&o, 2)) < 0.01);
        run(&mut o, 400);
        assert!(wide(at(&o, 2)) > 100.0);
    }

    #[test]
    fn the_strip_fits_any_number_of_desktops_with_room_to_add_one() {
        for n in 1..=30 {
            for (vw, vh) in [(1600.0, 1000.0), (2560.0, 1080.0), (900.0, 1500.0), (1024.0, 640.0)] {
                let s = strip(n, true, vw, vh);
                assert_eq!(s.cards.len(), n);
                let add = s.add.unwrap();
                assert!(s.cards[0].left >= 0.0 && add.right <= vw, "{n} on {vw}x{vh}");
                for (a, b) in s.cards.iter().chain([&add]).zip(s.cards.iter().skip(1).chain([&add])) {
                    assert!(a.right <= b.left || std::ptr::eq(a, b) || a.left == b.left);
                }
                let r = s.cards[0];
                assert!((wide(r) / tall(r) - vw / vh).abs() < 0.01, "the shape of the screen");
            }
        }
        assert_eq!(strip(0, false, VW, VH), Strip::default());
    }

    #[test]
    fn typing_shrinks_what_does_not_match_and_brings_it_back() {
        let mut o = opened(5);
        run(&mut o, 400);
        let was = at(&o, 2);
        let mut s = state(5);
        s.items.retain(|i| i.hwnd == 2);
        s.text = "two".into();
        o.show(s);
        lay(&mut o);
        assert!(near(at(&o, 2), was, 0.01) && wide(at(&o, 4)) > 50.0, "nothing jumps");
        run(&mut o, 60);
        o.show(state(5));
        lay(&mut o);
        let mid = wide(at(&o, 4));
        run(&mut o, 8);
        assert!(mid > 0.0 && (wide(at(&o, 4)) - mid).abs() < 60.0, "turned round where it was");
        run(&mut o, 400);
        assert!(near(at(&o, 2), was, 0.01) && o.tiles.len() == 5 && !o.moving());
    }

    #[test]
    fn a_click_picks_on_the_way_up_and_only_where_it_went_down() {
        let mut o = opened(4);
        run(&mut o, 400);
        let (x, y) = px(centre(at(&o, 3)));
        o.pointer(Pointer::Down { x, y, middle: false }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x: x + 2, y, middle: false }, SCALE), Some(OverSaid::Pick(3)));
        o.pointer(Pointer::Down { x, y, middle: true }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: true }, SCALE), Some(OverSaid::Close(3)));
        o.pointer(Pointer::Down { x: 3, y: 1200, middle: false }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x: 3, y: 1200, middle: false }, SCALE), Some(OverSaid::Missed));
        o.pointer(Pointer::Down { x, y, middle: false }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x: 3, y: 1200, middle: false }, SCALE), None, "changed your mind");
        let (x, y) = px(centre(card(&o, 20)));
        o.pointer(Pointer::Down { x, y, middle: false }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), Some(OverSaid::Go(20)));
        let r = card(&o, 20);
        let (x, y) = px((r.right - X_IN, r.top + X_IN));
        o.pointer(Pointer::Down { x, y, middle: false }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), Some(OverSaid::Remove(20)));
        let (x, y) = px(centre(o.add.unwrap().target()));
        o.pointer(Pointer::Down { x, y, middle: false }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), Some(OverSaid::Add));
        assert_eq!(o.pointer(Pointer::Wheel(-1), SCALE), Some(OverSaid::Turn(1)));
    }

    #[test]
    fn only_the_button_that_went_down_counts_when_it_comes_up() {
        let mut o = opened(3);
        run(&mut o, 400);
        let (x, y) = px(centre(at(&o, 2)));
        let down = |middle| Pointer::Down { x, y, middle };
        let up = |middle| Pointer::Up { x, y, middle };
        // The middle one with the left one held is nothing.
        o.pointer(down(false), SCALE);
        assert_eq!((o.pointer(down(true), SCALE), o.pointer(up(true), SCALE)), (None, None));
        assert_eq!(o.pointer(up(false), SCALE), Some(OverSaid::Pick(2)));
        // And with a window in the hand it neither drops it nor closes one.
        let to = centre(card(&o, 20));
        carry(&mut o, 1, to);
        assert_eq!((o.pointer(down(true), SCALE), o.pointer(up(true), SCALE)), (None, None));
        assert!(matches!(o.carry.as_ref().unwrap().way, Way::Held));
        let (x, y) = px(to);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), Some(OverSaid::Drop { hwnd: 1, to: DropTo::Desk(20) }));
        assert_eq!(o.pointer(up(true), SCALE), None);
    }

    #[test]
    fn the_pointer_works_with_it_off_for_alt_tab() {
        let mut o = opened(3);
        run(&mut o, 400);
        o.set_look(SwitchLook { mouse: false, ..o.look });
        let (x, y) = px(centre(at(&o, 2)));
        o.pointer(Pointer::Down { x, y, middle: false }, SCALE);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), Some(OverSaid::Pick(2)));
    }

    #[test]
    fn the_wallpaper_covers_the_windows_behind_and_is_gone_at_both_ends() {
        let mut o = Overview::new();
        o.show(state(3));
        lay(&mut o);
        assert_eq!((o.wall_on(), o.tiles_on()), (0.0, 1.0), "the first frame is the desktop");
        run(&mut o, 400);
        assert_eq!((o.wall_on(), o.tiles_on()), (1.0, 1.0));
        o.close(true);
        let mut last = (1.0, 1.0);
        while o.active() {
            let now = (o.wall_on(), o.tiles_on());
            assert!(now.0 <= last.0 + 0.01 && now.1 <= last.1 + 0.01, "it only goes: {last:?} {now:?}");
            last = now;
            o.step(0.004);
        }
        assert!(last.0 < 0.05 && last.1 < 0.2, "nothing left to pop away: {last:?}");
    }

    #[test]
    fn a_window_dropped_on_a_desktop_lands_exactly_in_its_picture_there() {
        let mut o = opened(4);
        run(&mut o, 400);
        let to = centre(card(&o, 20));
        carry(&mut o, 2, to);
        let held = o.carry.as_ref().unwrap();
        assert_eq!(held.over, Some(DropTo::Desk(20)));
        run(&mut o, 300);
        let held = o.carry.as_ref().unwrap();
        // As big as it will be there, with the pointer where it took hold.
        let screen = (AT.0, AT.1, 2000, 1250);
        let dest = on_card(window(2).at, screen, o.px(card(&o, 20), SCALE));
        assert!((wide(held.now()) - wide(dest)).abs() < 0.5);
        let c = centre(held.now());
        assert!((c.0 - held.pointer.0).abs() < 2.0 && (c.1 - held.pointer.1).abs() < 2.0);
        let (x, y) = px(to);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), Some(OverSaid::Drop { hwnd: 2, to: DropTo::Desk(20) }));
        run(&mut o, 400);
        assert!(near(o.carry.as_ref().expect("waits to hear").now(), dest, 0.05), "right where it's shown");
        let mut s = state(4);
        s.items.retain(|i| i.hwnd != 2);
        s.desks = vec![desk(10, &[1, 3, 4]), desk(20, &[2])];
        o.show(s);
        lay(&mut o);
        run(&mut o, 400);
        assert!(o.carry.is_none() && o.tiles.len() == 3 && !o.moving());
    }

    #[test]
    fn escape_a_refusal_and_nowhere_to_go_all_put_it_back_in_its_place() {
        let mut o = opened(4);
        run(&mut o, 400);
        let place = at(&o, 2);
        let slot = o.px(place, SCALE);
        carry(&mut o, 2, (800.0, 700.0));
        assert!(o.escape(), "Escape is the hand's first");
        assert!(!o.escape(), "and once");
        run(&mut o, 60);
        assert!(o.carry.is_some(), "on its way");
        run(&mut o, 400);
        assert!(o.carry.is_none() && near(at(&o, 2), place, 0.01) && !o.moving());
        // Let go over nothing, or over the desktop it's on.
        for to in [(30.0, 900.0), centre(card(&o, 10))] {
            carry(&mut o, 2, to);
            let (x, y) = px(to);
            assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), None);
            run(&mut o, 400);
            assert!(o.carry.is_none() && near(at(&o, 2), place, 0.01));
        }
        // Windows said no.
        let to = centre(card(&o, 20));
        carry(&mut o, 2, to);
        let (x, y) = px(to);
        assert!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE).is_some());
        run(&mut o, 40);
        o.refused(2);
        let mut last = o.carry.as_ref().unwrap().now();
        for _ in 0..100 {
            run(&mut o, 4);
            let Some(c) = &o.carry else { break };
            assert!(near(c.now(), last, 90.0), "no jump");
            last = c.now();
        }
        assert!(o.carry.is_none() && near(last, slot, 1.0), "landed in its place: {last:?} for {slot:?}");
        run(&mut o, 400);
        assert!(near(at(&o, 2), place, 0.01));
        // Windows took the pointer away.
        carry(&mut o, 2, (800.0, 700.0));
        o.pointer(Pointer::Lost, SCALE);
        run(&mut o, 400);
        assert!(o.carry.is_none());
    }

    #[test]
    fn a_window_dropped_on_the_new_one_goes_where_that_desktop_comes_up() {
        let mut o = opened(3);
        run(&mut o, 400);
        let to = centre(o.add.unwrap().target());
        carry(&mut o, 1, to);
        let (x, y) = px(to);
        assert_eq!(o.pointer(Pointer::Up { x, y, middle: false }, SCALE), Some(OverSaid::Drop { hwnd: 1, to: DropTo::NewDesk }));
        run(&mut o, 40);
        let mut s = state(3);
        s.desks.push(desk(30, &[]));
        o.show(s.clone());
        lay(&mut o);
        run(&mut o, 40);
        s.items.remove(0);
        s.desks[0] = desk(10, &[2, 3]);
        s.desks[2] = desk(30, &[1]);
        o.show(s);
        lay(&mut o);
        assert!(o.carry.is_some());
        let dest = o.landing_for_test(1, DropTo::NewDesk);
        run(&mut o, 40);
        if let Some(c) = &o.carry {
            assert!(near(c.now(), dest, 200.0));
        }
        run(&mut o, 500);
        assert!(o.carry.is_none() && o.cards.len() == 3 && !o.moving());
    }

    #[test]
    fn a_window_that_closes_in_the_hand_is_just_gone() {
        let mut o = opened(3);
        run(&mut o, 400);
        carry(&mut o, 3, (800.0, 700.0));
        let mut s = state(2);
        s.desks = vec![desk(10, &[1, 2]), desk(20, &[])];
        o.show(s);
        assert!(o.carry.is_none());
        lay(&mut o);
        run(&mut o, 400);
        assert!(!o.moving() && o.tiles.len() == 2);
    }

    #[test]
    fn calm_is_there_at_once() {
        motion::set_feel(nightsky_theme::Motion::Snap, true);
        let mut o = Overview::new();
        o.show(state(4));
        lay(&mut o);
        o.step(0.008);
        lay(&mut o);
        assert!(o.open.value == 1.0 && !o.moving());
        let place = at(&o, 2);
        carry(&mut o, 2, (800.0, 700.0));
        assert!(o.escape());
        o.step(0.008);
        assert!(o.carry.is_none() && near(at(&o, 2), place, 0.01));
        motion::set_feel(nightsky_theme::Motion::Snap, false);
    }

    #[test]
    fn a_picture_is_cut_to_its_card() {
        let card = rect(100.0, 50.0, 200.0, 125.0);
        let d = on_card((-200, 0, 800, 1250), (0, 0, 2000, 1250), card);
        assert_eq!((d.left, d.top, d.right, d.bottom), (80.0, 50.0, 180.0, 175.0));
        let (d, p) = cut(d, RECT { left: 0, top: 0, right: 1000, bottom: 1250 }, card).unwrap();
        assert_eq!((d.left, p.left, p.right), (100.0, 200, 1000));
        // Counted from the edge of its unseen border.
        let (_, p) = cut(rect(80.0, 50.0, 100.0, 70.0), RECT { left: 8, top: 0, right: 1008, bottom: 700 }, card).unwrap();
        assert_eq!((p.left, p.right, p.bottom), (208, 1008, 700));
        assert!(cut(rect(400.0, 0.0, 10.0, 10.0), RECT::default(), card).is_none());
        assert!(meets((-100, 0, 10, 10), (0, 0, 100, 100)) && !meets((-100, 0, 0, 10), (0, 0, 100, 100)));
    }

    /// Strips of all windows at once, written to `NIGHTSKY_PREVIEW_DIR` when
    /// it's set: at rest at 100% and 200%, and opening, dragging, dropping,
    /// refused, typing and closing, in a dark theme, a light one and a loud
    /// one. The pictures are made up: blocks in the theme's own colours.
    #[test]
    fn overview_strips() {
        use super::super::gfx::{Offscreen, in_our_fonts};
        use super::super::strips::{self, Frame, Mark};
        use std::sync::Arc;
        let Some(dir) = strips::dir() else { return };
        motion::set_feel(nightsky_theme::Motion::Snap, false);
        let (vw, vh) = (1280.0f32, 800.0f32);
        let wins = |scale: f32, n: usize| -> Vec<SwitchItem> {
            let names = ["Weather, Friday", "Notes on the plan", "Invoice 2026.xlsx", "main.rs", "Mail", "Photos from the lake", "Terminal", "Calendar", "Music"];
            let s = |v: f32| (v * scale) as i32;
            (0..n).map(|i| { let k = i as f32; let (x, y) = (40.0 + (k * 137.0) % 520.0, 30.0 + (k * 71.0) % 260.0); let (w, h) = ([760.0, 560.0, 420.0][i % 3], [480.0, 420.0, 520.0][(i * 2) % 3]); SwitchItem { hwnd: 1 + i as isize, title: names[i % 9].into(), app: "App".into(), icon: String::new(), at: (s(x), s(y), s(x + w), s(y + h)), minimized: i == 5, above_us: i == 2 } }).collect()
        };
        let make = |scale: f32, n: usize| -> OverState {
            let items = wins(scale, n);
            let mini = |i: &SwitchItem| Mini { hwnd: i.hwnd, at: i.at, minimized: i.minimized };
            let desks = vec![OverDesk { id: 1, name: "Desktop 1".into(), windows: items.iter().rev().map(mini).collect() }, OverDesk { id: 2, name: "Work".into(), windows: vec![Mini { hwnd: 90, ..mini(&items[0]) }, Mini { hwnd: 91, ..mini(&items[1]) }] }, OverDesk { id: 3, name: "Desktop 3".into(), windows: vec![] }];
            OverState { items, spot: Spot::Window(1), text: String::new(), desks, current: 0, moves: true, note: None }
        };
        for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light), ("tribunal", nightsky_theme::Mode::Dark)] {
            let t = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
            let light = mode == nightsky_theme::Mode::Light;
            let back = strips::backdrop(light);
            let colours = [t.accent, t.cool, t.signal, t.good, t.hot_lit, t.plate_lit];
            let paint = |stage: &mut Offscreen, o: &mut Overview, scale: f32| {
                o.lay(vw, vh, scale, (0, 0));
                stage.render(|g| {
                    g.begin();
                    // The hard case for the names: a wallpaper as bright as
                    // the theme is dark, and the other way round.
                    let paper = |r: D2D_RECT_F, a: f32| {
                        let (sky, ground) = if light { (0x1D2B3A, 0x3A2A24) } else { (0xDCE8F2, 0xF1E3C4) };
                        g.fill_round(r, 0.0, sky, a);
                        g.fill_round(D2D_RECT_F { top: r.top + tall(r) * 0.6, ..r }, 0.0, ground, a);
                    };
                    paper(rect(0.0, 0.0, vw, vh), 1.0);
                    let block = |r: D2D_RECT_F, hwnd: isize, fade: f32| {
                        if wide(r) > 1.0 {
                            g.fill_round(r, 0.0, t.panel, fade);
                            g.fill_round(r, 0.0, colours[hwnd as usize % colours.len()], 0.35 * fade);
                            g.fill_round(D2D_RECT_F { bottom: r.top + (tall(r) * 0.07).max(1.0), ..r }, 0.0, colours[hwnd as usize % colours.len()], fade);
                        }
                    };
                    // The desktop itself, as it is behind it.
                    for w in wins(scale, 7).iter().rev().filter(|w| !w.minimized) {
                        block(D2D_RECT_F { left: w.at.0 as f32 / scale, top: w.at.1 as f32 / scale, right: w.at.2 as f32 / scale, bottom: w.at.3 as f32 / scale }, w.hwnd, 1.0);
                    }
                    paper(rect(0.0, 0.0, vw, vh), o.wall_on());
                    let lifted = o.carry.as_ref().map(|c| c.hwnd);
                    let fade = o.tiles_on();
                    // What the stage covers between the pictures goes first here.
                    let d = Draw { g, p: &t, base: windows_numerics::Matrix3x2::identity() };
                    o.draw(&d, scale, (0, 0), &mut |_, _| None);
                    for tile in o.tiles.iter().rev().filter(|x| Some(x.item.hwnd) != lifted) {
                        block(grown(o.tile_at(tile, scale), -1.0), tile.item.hwnd, fade);
                    }
                    for c in &o.cards {
                        let r = grown(o.slid(c.edges.now(), scale), -1.0);
                        paper(r, 1.0);
                        for w in c.desk.windows.iter().filter(|w| !w.minimized) {
                            if let Some((r, _)) = cut(on_card(w.at, o.screen, r), RECT { left: 0, top: 0, right: 100, bottom: 100 }, r) {
                                block(r, w.hwnd, 1.0);
                            }
                        }
                    }
                    if let Some(c) = &o.carry {
                        let r = c.now();
                        block(D2D_RECT_F { left: r.left / scale, top: r.top / scale, right: r.right / scale, bottom: r.bottom / scale }, c.hwnd, 1.0);
                    }
                    let _ = &d;
                }).unwrap()
            };
            for (scale, pct) in [(1.0f32, 100), (2.0, 200)] {
                let (pw, ph) = ((vw * scale) as u32, (vh * scale) as u32);
                let mut stage = Offscreen::new(pw, ph, scale).unwrap();
                stage.set_theme(t.clone());
                let mut o = Overview::new();
                o.show(make(scale, 9));
                o.lay(vw, vh, scale, (0, 0));
                for _ in 0..100 { o.step(0.004); }
                let (x, y) = centre(o.tiles[3].edges.target());
                o.pointer(Pointer::Move((x * scale) as i32, (y * scale) as i32), scale);
                let px = paint(&mut stage, &mut o, scale);
                strips::save(&dir, &format!("overview-{id}-rest-{pct}.png"), &[Frame { pixels: px, ms: 1.0, mark: Mark::Still }], (pw, ph), 1, 1.0, 1, back);
            }
            // The moves, at half size.
            let scale = 0.5f32;
            let (pw, ph) = ((vw * scale) as u32, (vh * scale) as u32);
            let mut stage = Offscreen::new(pw, ph, scale).unwrap();
            stage.set_theme(t.clone());
            let film = |stage: &mut Offscreen, o: &mut Overview, what: &str, ms: u32, every: u32, each: &mut dyn FnMut(&mut Overview, f32)| {
                let mut frames = Vec::new();
                for k in 0..=ms / every {
                    if k > 0 {
                        for _ in 0..every / 4 { o.step(0.004); if o.active() { o.lay(vw, vh, scale, (0, 0)); } }
                    }
                    each(o, k as f32 / (ms / every) as f32);
                    if !o.active() { break; }
                    let moving = o.moving();
                    frames.push(Frame { pixels: paint(stage, o, scale), ms: (k * every) as f32, mark: if moving { Mark::Moving } else { Mark::Still } });
                }
                strips::save(&dir, &format!("overview-{id}-{what}.png"), &frames, (pw, ph), 4, ms as f32, 1, back);
            };
            let mut o = Overview::new();
            o.show(make(scale, 7));
            film(&mut stage, &mut o, "1-open", 264, 24, &mut |_, _| ());
            let from = centre(o.tiles[0].edges.target());
            let to = centre(o.cards[1].edges.target());
            let p = |a: f32| ((a * scale) as i32).max(0);
            o.pointer(Pointer::Down { x: p(from.0), y: p(from.1), middle: false }, scale);
            film(&mut stage, &mut o, "2-drag", 264, 24, &mut |o, k| { o.pointer(Pointer::Move(p(from.0 + (to.0 - from.0) * k), p(from.1 + (to.1 - from.1) * k)), scale); });
            assert!(o.pointer(Pointer::Up { x: p(to.0), y: p(to.1), middle: false }, scale).is_some());
            let mut after = make(scale, 7);
            after.items.remove(0);
            let gone = after.desks[0].windows.pop().unwrap();
            after.desks[1].windows.push(gone);
            after.spot = Spot::Window(0);
            film(&mut stage, &mut o, "3-drop", 264, 24, &mut |o, k| if (0.3..0.4).contains(&k) { o.show(after.clone()) });
            let from = centre(o.tiles[1].edges.target());
            let to = centre(o.cards[2].edges.target());
            o.pointer(Pointer::Down { x: p(from.0), y: p(from.1), middle: false }, scale);
            for k in 1..=10 { let k = k as f32 / 10.0; o.pointer(Pointer::Move(p(from.0 + (to.0 - from.0) * k), p(from.1 + (to.1 - from.1) * k)), scale); o.step(0.03); o.lay(vw, vh, scale, (0, 0)); }
            assert!(o.pointer(Pointer::Up { x: p(to.0), y: p(to.1), middle: false }, scale).is_some());
            let mut no = after.clone();
            no.note = Some("That window runs as administrator, so it can't be moved from here".into());
            film(&mut stage, &mut o, "4-refused", 360, 24, &mut |o, k| if (0.13..0.2).contains(&k) { o.refused(o.carry.as_ref().unwrap().hwnd); o.show(no.clone()) });
            let mut found = after.clone();
            found.items.retain(|i| i.title.to_lowercase().contains("n"));
            found.items.truncate(2);
            found.text = "note".into();
            o.show(found);
            film(&mut stage, &mut o, "5-type", 264, 24, &mut |_, _| ());
            o.close(true);
            film(&mut stage, &mut o, "6-close", 144, 12, &mut |_, _| ());
        }
    }

    impl Overview {
        fn landing_for_test(&self, hwnd: isize, to: DropTo) -> D2D_RECT_F {
            self.landing(hwnd, Some(to), SCALE).unwrap()
        }
    }
}
