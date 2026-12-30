//! The wallpaper picker on screen, as skwd-wall's is: the pictures laid
//! out in the chosen style by the card engine ([`super::stage`]) over the
//! desktop's own wallpaper layer, live and sharp, and nothing else: no
//! words, no marks, no dim.
//!
//! Three windows: the backdrop, which shows the wallpaper layer as a DWM
//! thumbnail of Progman ([`super::backdrop`]); the cards window over it (owned
//! by it, so it stays right above), which takes the pointer; and a 1×1 key
//! window, owned by nobody, which takes the keyboard. Wallpaper Engine unloads
//! its wallpaper when a full-screen window is in front, so neither full-screen
//! window ever takes the keyboard.
//!
//! A change chosen here plays on the wallpaper layer behind the cards (the
//! wall's paper). As in skwd-wall's own videos, the picker goes as a picture
//! is chosen: the cards fade away in a moment and the change plays over the
//! clear desktop. With `close_after_choosing` off it stays open and the change
//! plays behind the cards, seen through the backdrop. Nothing here waits
//! for a change to land. A full preview plays there too, the cards
//! making way; a small one is drawn off screen and handed back frame by
//! frame to be drawn in its card. A change can go to one screen: 1–9 aim
//! at one, and while a card is dragged a map of the screens takes it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nightsky_theme::Theme;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use super::super::gfx::{Gfx, Kept, Mat, rect};
use super::super::motion;
use super::super::nav::Nav;
use super::super::spring::Spring;
use super::engine::scene::Card as Placed;
use super::engine::style::Style;
use super::stage::{self, Stage};
use super::super::surface::{Device, Surface, hide_window, show_window};
use crate::wall::effects::Effect;
use super::super::windows::{StartGone, WALL_GONE, WALL_KEYS, WallKey, wall_back_window, wall_key_window, wall_window};
use super::super::{Art, Island};
use super::layout::{self, Frame};
use super::load::{self, Load};
use super::pick::{Entry, Input, Item, Kind, Pick, Row, Said, Source, Target};
use super::{Held, Opening, WallSaid, WallShow};

/// How long the picker fades in and out (skwd-wall's open fade).
const FADE_MS: f32 = 250.0;
/// The longest a fade out may take before the windows go anyway.
const FADE_WAIT: Duration = Duration::from_millis(600);
/// How long the cards take to go once one is chosen.
const AWAY_MS: f32 = 140.0;
/// Win+W let go this soon: the switcher never shows, only the change does.
const QUICK_TAP: Duration = Duration::from_millis(110);
/// How often it looks whether Win is still held, how long it must read up
/// for the switcher to take it as let go unheard, and when one never seen
/// held is put away.
const HOLD_LOOK: Duration = Duration::from_millis(100);
const HOLD_UP: Duration = Duration::from_millis(250);
const HOLD_LOST: Duration = Duration::from_secs(20);
/// After a choice the desktop's own layer stays over your windows while the
/// change plays: this long for it to start, and at most.
const CHANGE_WAIT: Duration = Duration::from_millis(1500);
const CHANGE_MOST: Duration = Duration::from_secs(12);
/// The longest a closed picker waits, off the screens, for the app it gave
/// the keyboard back to to take it.
const LEAVE_WAIT: Duration = Duration::from_secs(2);
/// The longest it waits, off the screens, for its own dialog to close
/// (cancelling one gives up after 2 s).
const DIALOG_WAIT: Duration = Duration::from_millis(2500);
/// How often it looks meanwhile.
const LEAVE_LOOK: Duration = Duration::from_millis(15);
/// Thumbnails kept either side of the focus; the rest are let go.
const KEEP_THUMBS: usize = 60;
/// How long the card's renderer and the cards' pictures stay after a close.
const KEEP_FOR: Duration = Duration::from_secs(60);

/// When what's `kept` for the next open goes, and whether it goes now. Once
/// there's nothing to wait for there's no time either: one left in the past
/// would have the island's thread look again at once, for ever.
fn keeps(until: Option<Instant>, down: bool, kept: bool, now: Instant) -> (Option<Instant>, bool) {
    match (down, kept, until.unwrap_or(now + KEEP_FOR)) {
        (false, ..) => (None, false),
        (true, true, until) if now < until => (Some(until), false),
        _ => (None, true),
    }
}
/// The words of the menu and the page, and of an empty picker (dark glass
/// under them, in every theme).
const PILL_INK: u32 = 0xF3F5FA;
/// What those boxes are filled with: the same in every theme.
const BOX: u32 = 0x080B16;
/// Words on the primary colour, which is always a light one.
const ON_PRIMARY: u32 = 0x0A0E1C;
/// A card whose picture gave no colour, until the picture is up.
const NO_COLOUR: u32 = 0x1B1F2B;
/// The This wallpaper page: its width, its heading, a row, its foot.
const PAGE_W: f32 = 440.0;
const PAGE_TOP: f32 = 76.0;
const PAGE_ROW: f32 = 50.0;
const PAGE_FOOT: f32 = 40.0;

/// The small preview playing in a card.
struct Mini {
    item: usize,
    /// Its id on the wall thread, once known.
    id: Option<u64>,
}

/// A picture, and its bitmap on the graphics it was last drawn with.
struct Picture {
    art: Arc<Art>,
    bitmap: Option<ID2D1Bitmap1>,
}

impl Picture {
    fn new(art: Arc<Art>) -> Self {
        Self { art, bitmap: None }
    }

    fn bitmap(&mut self, g: &Gfx) -> Option<ID2D1Bitmap1> {
        if self.bitmap.is_none() {
            self.bitmap = g.bitmap(&self.art.pixels, self.art.width, self.art.height);
        }
        self.bitmap.clone()
    }
}

/// The keyboard handover asked as the picker opened ([`WallPick::open`]).
#[derive(Default)]
struct LateHand {
    landed: bool,
    pass_on: Option<isize>,
}

/// The window the keyboard goes back to as the picker closes, and whether it
/// was shown as the picker opened: one in front but never shown (a program's
/// first window, started hidden) still gets it back, as the desk editor's does.
#[derive(Clone, Copy, Debug)]
struct Back {
    hwnd: isize,
    shown: bool,
}

/// Where the keyboard goes if the closed picker's window finds itself in
/// front ([`closed_but_in_front`]): 0 while it's open, -1 the desktop.
static PASS_ON: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// Whether that window was shown as the picker opened: one never shown (a
/// program started hidden) still gets the keyboard, as [`still_there`] says.
static PASS_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// The closed picker's window was given the keyboard: [`WallPick::turn`]
/// passes it on.
static GIVEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How a close was asked for: given back to the window you were in, or
/// left to the one that took the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    Back,
    Away,
}

/// The switcher held on Win.
struct Hold {
    held: Held,
    /// Steps asked for before the pictures were listed.
    by: i32,
    /// When it comes up: not before, for a quick tap.
    shows: Option<Instant>,
    opened: Instant,
    /// Win has read as held since it opened, and since when it reads up.
    seen: bool,
    up: Option<Instant>,
}

pub(crate) struct WallPick {
    island: Island,
    loader: Option<load::Loader>,
    theme: Arc<Theme>,
    /// The cards window (the pointer's), the backdrop under it and the key
    /// window (the keyboard's), and the live wallpaper layer in the backdrop.
    hwnd: Option<HWND>,
    back: Option<HWND>,
    key: Option<HWND>,
    thumb: Option<super::backdrop::Thumb>,
    surface: Option<Surface>,
    card_failed: bool,
    open: bool,
    /// Closing: the cards fade, and the windows go once they have, or at this time.
    closing: Option<Instant>,
    pick: Pick,
    style: Style,
    /// The cards on the engine, and the places (items in `pick.shown()`) it
    /// was last given.
    stage: Stage,
    staged: Vec<usize>,
    /// Each item's card key, by item.
    keys: Vec<u64>,
    /// The engine couldn't draw last frame (said once).
    draw_failed: bool,
    /// The graphics card's renderer, kept after a close until `kept_until`.
    kept: Option<Kept>,
    kept_until: Option<Instant>,
    /// What the window's name says now.
    named: Option<String>,
    transitions: Vec<Effect>,
    /// The window, in screen pixels, and its scale.
    at: (i32, i32, i32, i32),
    scale: f32,
    /// The map of the screens, in DIPs: one rectangle for each of `screens`.
    monitors: Vec<(f32, f32, f32, f32)>,
    /// The screens, as Windows names them (a target is a place in this list).
    screens: Vec<nightsky_win::wallpaper::Monitor>,
    /// Which of them the picker is on.
    my_screen: Option<usize>,
    /// The pointer, in DIPs; where the left button went down, and on which card.
    pointer: Option<(f32, f32)>,
    /// The pointer has moved since the picker opened.
    pointer_moved: bool,
    down: Option<((f32, f32), Option<usize>)>,
    /// A card being dragged (its item).
    dragging: Option<usize>,
    /// Where the card's menu opens (a right click's point), when not at its card.
    menu_at: Option<(f32, f32)>,
    mini: Option<Mini>,
    /// Previews asked for whose ids haven't come back: whether each is small.
    asked: VecDeque<bool>,
    appear: Spring,
    /// The cards' own way in: it starts with the first list, so the cards
    /// never pop up part way through the fade.
    cards_in: Spring,
    /// The primary colour the cards are bordered in (0xRRGGBB): what the
    /// page, the menu and the map light up in too.
    primary: u32,
    peek: Spring,
    thumbs: HashMap<String, Option<Picture>>,
    colours: HashMap<String, u32>,
    /// The wallpaper shown now (its original, or `we:<id>`).
    current: Option<String>,
    /// Changes chosen for other screens than this one, not landed yet.
    elsewhere: Vec<String>,
    /// When a picture was last chosen, and which: the same one again at
    /// once (a second Enter, a double click's second press) isn't set twice.
    last_set: Option<(String, Instant)>,
    /// Closing after a picture was chosen (`close_after_choosing`):
    /// toggling the picker can't open it again until it's gone.
    left: bool,
    hold: Option<Hold>,
    /// The cards on their way out after a choice (0 to 1).
    away: Spring,
    /// A picture was chosen: until when the desktop's own layer stays over
    /// your windows for the change to play on.
    lingers: Option<Instant>,
    /// Project Night Sky's windows the change plays under: the dock, the island.
    above: Vec<HWND>,
    /// The focused picture last told, so it is made ready for Enter.
    told_focus: Option<String>,
    /// The list has come: with nothing in it, there's nothing to choose.
    listed: bool,
    said: Vec<WallSaid>,
    /// The window that had the keyboard as the picker opened: it gets it
    /// back as the picker closes ([`WallPick::close`]).
    before: Option<Back>,
    /// The keyboard was given back as it closed: until when the window may
    /// wait for the switch.
    handover: Option<Instant>,
    /// Off the screens, still shown, waiting for that switch ([`WallPick::gone`]).
    parked: bool,
    /// The keyboard handover asked as it opened: whether it has landed, and
    /// where to pass the keyboard on if it lands after the picker closed.
    late_hand: Arc<std::sync::Mutex<LateHand>>,
    favourites: HashSet<String>,
    /// A focused video may move on its card; the one that does.
    moving: bool,
    moving_now: Option<String>,
    dirty: bool,
    clock: Instant,
}

/// The monitor `screen` (an HMONITOR): its rectangle in pixels and its scale.
fn monitor(screen: isize) -> ((i32, i32, i32, i32), f32) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    // SAFETY: monitor queries with initialised out structs.
    unsafe {
        let m = HMONITOR(screen as *mut _);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = info.rcMonitor;
        ((r.left, r.top, r.right - r.left, r.bottom - r.top), dx.max(96) as f32 / 96.0)
    }
}

/// A name cut to `n` characters, with an ellipsis when cut.
fn short(name: &str, n: usize) -> String {
    if name.chars().count() <= n { name.to_string() } else { name.chars().take(n.saturating_sub(1)).collect::<String>() + "…" }
}

/// A transition's id as words: "clock-sweep" is "Clock sweep".
pub fn title_of(id: &str) -> String {
    let words = id.replace('-', " ");
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The part of a `w` × `h` picture that fills a card of shape `aspect`, centred.
fn crop(w: f32, h: f32, aspect: f32) -> D2D_RECT_F {
    if w / h > aspect {
        let cw = h * aspect;
        rect((w - cw) / 2.0, 0.0, cw, h)
    } else {
        let ch = w / aspect;
        rect(0.0, (h - ch) / 2.0, w, ch)
    }
}

impl WallPick {
    pub(crate) fn new(island: Island, theme: Arc<Theme>) -> Self {
        Self {
            island,
            loader: None,
            theme,
            hwnd: None,
            back: None,
            key: None,
            thumb: None,
            surface: None,
            card_failed: false,
            open: false,
            closing: None,
            pick: Pick::new(Vec::new(), None, 1, Vec::new(), HashSet::new()),
            style: Style::Strip,
            stage: Stage::new(Style::Strip),
            staged: Vec::new(),
            keys: Vec::new(),
            draw_failed: false,
            kept: None,
            kept_until: None,
            named: None,
            transitions: Vec::new(),
            at: (0, 0, 0, 0),
            scale: 1.0,
            monitors: Vec::new(),
            screens: Vec::new(),
            my_screen: None,
            pointer: None,
            pointer_moved: false,
            down: None,
            dragging: None,
            menu_at: None,
            mini: None,
            asked: VecDeque::new(),
            appear: fade_spring(0.0),
            cards_in: fade_spring(1.0),
            primary: primary_of(None),
            peek: Spring::new(0.0, motion::CONTENT),
            thumbs: HashMap::new(),
            colours: HashMap::new(),
            current: None,
            elsewhere: Vec::new(),
            last_set: None,
            left: false,
            hold: None,
            away: super::engine::anim::unit_ms(0.0, AWAY_MS),
            lingers: None,
            above: Vec::new(),
            told_focus: None,
            listed: false,
            said: Vec::new(),
            before: None,
            handover: None,
            parked: false,
            late_hand: Arc::default(),
            favourites: HashSet::new(),
            moving: false,
            moving_now: None,
            dirty: false,
            clock: Instant::now(),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Up on screen, open or closing.
    fn up(&self) -> bool {
        self.open || self.closing.is_some()
    }

    pub(crate) fn hwnd(&self) -> Option<HWND> {
        self.hwnd
    }

    /// The small window that has the keyboard while the picker is open.
    #[cfg(test)]
    fn key_hwnd(&self) -> Option<HWND> {
        self.key
    }

    pub(crate) fn set_theme(&mut self, theme: &Arc<Theme>) {
        self.theme = theme.clone();
        if let Some(s) = self.surface.as_mut() {
            s.set_theme(theme);
        }
        self.dirty = true;
    }

    /// Project Night Sky's own windows over the desktop: a change with no cards shown
    /// plays under them.
    pub(crate) fn set_above(&mut self, above: Vec<HWND>) {
        self.above = above;
    }

    /// What it said since last asked.
    pub(crate) fn said(&mut self) -> Vec<WallSaid> {
        // The focused picture is made ready, so Enter changes at once.
        if self.up()
            && let Some(p) = self.pick.focused().map(|i| i.path.clone())
            && self.told_focus.as_deref() != Some(p.as_str())
        {
            self.told_focus = Some(p.clone());
            let shown = self.pick.shown();
            let at = self.pick.focus();
            let around = [at.checked_sub(1), Some(at + 1)].into_iter().flatten().filter_map(|k| shown.get(k)).map(|&i| self.pick.items()[i].path.clone()).collect();
            self.said.push(WallSaid::Focused { path: p, around });
        }
        std::mem::take(&mut self.said)
    }

    pub(crate) fn moving(&self) -> bool {
        self.up()
            && (self.dirty
                || self.stage.moving()
                || !self.appear.settled()
                || !self.cards_in.settled()
                || !self.peek.settled()
                || !self.away.settled()
                || self.mini.is_some()
                || self.dragging.is_some())
    }

    /// When it must look again with nothing moving: a close waiting on
    /// Windows, or a held key or a resting pointer coming due.
    pub(crate) fn wake_at(&self) -> Option<Instant> {
        if self.parked {
            return Some(Instant::now() + LEAVE_LOOK);
        }
        let due = self.pick.next_tick().filter(|_| self.open).map(|t| self.clock + Duration::from_secs_f64(t.max(0.0)) + Duration::from_millis(4));
        let held = self.hold.as_ref().filter(|_| self.open).map(|h| h.shows.unwrap_or_else(|| Instant::now() + HOLD_LOOK));
        let due = [due, held, self.lingers].into_iter().flatten().min();
        // The kept renderer and pictures go at their time.
        let due = match (self.kept_until, due) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        match (self.closing, due) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn seconds(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    fn frame(&self) -> Frame {
        let (w, h) = (self.at.2 as f32 / self.scale, self.at.3 as f32 / self.scale);
        Frame { w, h, aspect: w / h.max(1.0) }
    }

    fn load(&mut self, l: Load) {
        if self.loader.is_none() {
            self.loader = Some(load::start(self.island.clone()));
        }
        if let Some(tx) = &self.loader {
            tx.send(l);
        }
    }

    pub(crate) fn show(&mut self, show: WallShow) {
        match show {
            WallShow::Open(o) => self.open(*o),
            WallShow::Items(items) => self.items(items),
            WallShow::Close => self.close(Leave::Back),
            WallShow::Step(by) => self.step_by(by),
            WallShow::LetGo => self.let_go(),
            WallShow::Changing { seconds } => self.change_over_in(seconds),
            WallShow::Unchanged => self.change_over_in(0.0),
            // The change plays on the wallpaper layer, which the backdrop
            // shows live: the picker holds nothing for it.
            WallShow::Chosen { id, .. } => self.said.push(WallSaid::Taken(id)),
            // Landed on another screen: this one's stays.
            WallShow::Landed { path } if self.elsewhere.iter().any(|p| p.eq_ignore_ascii_case(&path)) => {
                self.elsewhere.retain(|p| !p.eq_ignore_ascii_case(&path));
            }
            WallShow::Landed { path } => {
                self.current = Some(path);
                self.sync_primary();
                self.dirty = true;
            }
            WallShow::Thumb { path, art, colour } => {
                if let Some(c) = colour {
                    self.colours.insert(path.clone(), c);
                    self.pick.coloured(&path, c);
                    self.sync_primary();
                }
                if let Some(slot) = self.thumbs.get_mut(&path) {
                    *slot = art.clone().map(Picture::new);
                }
                let key = stage::key_of(&path);
                match art {
                    Some(art) => self.stage.picture(key, art),
                    None => self.stage.no_picture(key),
                }
                self.dirty = true;
            }
            WallShow::Sharp { path, art, own } => {
                self.stage.sharp(stage::key_of(&path), art, own);
                self.dirty = true;
            }
            // A small preview on the same card goes before it.
            WallShow::Playing { path, art } if self.mini.is_none() => {
                match art {
                    Some(art) => self.stage.play(stage::key_of(&path), &art),
                    None => self.stage.stop_playing(),
                }
                self.dirty = true;
            }
            WallShow::Playing { .. } => {}
            WallShow::Again(path) if self.open && self.pick.items().iter().any(|i| i.picture() == path) => {
                self.load(Load::Thumb(path.clone()));
                self.load(Load::Sharp(path));
            }
            WallShow::Again(path) => {
                // Kept from before: read anew when it opens next.
                self.thumbs.remove(&path);
                self.stage.forget(stage::key_of(&path));
            }
            WallShow::Previewing(id) => {
                if self.asked.pop_front() == Some(true)
                    && let Some(m) = self.mini.as_mut()
                    && m.id.is_none()
                {
                    m.id = Some(id);
                }
            }
            WallShow::PreviewFrame { id, art } => {
                if let Some(item) = self.mini.as_ref().filter(|m| m.id == Some(id)).map(|m| m.item)
                    && let Some(key) = self.keys.get(item).copied()
                {
                    self.stage.play(key, &art);
                    self.dirty = true;
                }
            }
            WallShow::Sets { sets, hidden, ticked } => {
                let hidden = hidden.iter().map(|h| crate::everyday::library::norm(h)).collect();
                self.pick = self.pick.with_sets(sets, hidden, self.current.as_deref());
                self.pick.set_ticked(ticked.iter().map(|t| crate::everyday::library::norm(t)).collect());
                // The cards up keep their places and take their ticks.
                for (place, &i) in self.staged.iter().enumerate() {
                    self.stage.retick(place, self.pick.items().get(i).is_some_and(|it| self.pick.is_ticked(&it.path)));
                }
                self.sync_stage();
                self.sync_moving();
                self.dirty = true;
            }
            WallShow::Colours(list) => {
                for (path, c) in list {
                    self.colours.insert(path.clone(), c);
                    self.pick.coloured(&path, c);
                }
                // The cards take their colours (a picture not up yet shows its colour).
                self.staged.clear();
                self.sync_stage();
                self.sync_primary();
            }
        }
    }

    /// The map of the screens, in the corner (large while a card is dragged).
    fn map_rects(&self) -> Vec<(f32, f32, f32, f32)> {
        let ms: Vec<(f32, f32, f32, f32)> = self.screens.iter().map(|m| (m.rect.0 as f32, m.rect.1 as f32, m.rect.2 as f32, m.rect.3 as f32)).collect();
        layout::corner_map(self.frame(), &ms, self.dragging.is_some())
    }

    /// Whether the map shows: only while a card is dragged onto a screen.
    fn map_shown(&self) -> bool {
        self.dragging.is_some()
    }

    /// The open menu's lines, under its card (or where it was asked for).
    fn menu_rects(&self) -> Vec<(f32, f32, f32, f32)> {
        let Some(m) = self.pick.menu() else { return Vec::new() };
        let f = self.frame();
        let at = self.menu_at.unwrap_or_else(|| {
            let place = self.pick.shown().iter().position(|&i| i == m.item);
            place
                .and_then(|p| self.stage.frame().hits.iter().find(|h| h.index == p))
                .map_or((f.w * 0.5 - layout::MENU_W * 0.5, f.h * 0.5), |h| (h.cx - layout::MENU_W * 0.5, h.cy + h.hh + 12.0))
        });
        layout::menu(f, at, m.entries.len())
    }

    /// Whether a point is on the map or an open menu, not the cards.
    fn over_controls(&self, p: (f32, f32)) -> bool {
        (self.map_shown() && layout::hit_rect(&self.monitors, p.0, p.1).is_some()) || layout::hit_rect(&self.menu_rects(), p.0, p.1).is_some() || self.page_box().is_some_and(|b| layout::hit_rect(&[b], p.0, p.1).is_some())
    }

    /// The This wallpaper page's box, in DIPs: right of the middle, upright.
    fn page_box(&self) -> Option<(f32, f32, f32, f32)> {
        self.pick.page()?;
        let f = self.frame();
        let w = PAGE_W.min(f.w - 48.0);
        let h = PAGE_TOP + PAGE_ROW * Row::ALL.len() as f32 + PAGE_FOOT;
        Some(((f.w - w - 56.0).max(24.0), ((f.h - h) * 0.5).max(24.0), w, h))
    }

    /// Its rows, top to bottom.
    fn page_rects(&self) -> Vec<(f32, f32, f32, f32)> {
        let Some((x, y, w, _)) = self.page_box() else { return Vec::new() };
        (0..Row::ALL.len()).map(|i| (x + 10.0, y + PAGE_TOP + PAGE_ROW * i as f32, w - 20.0, PAGE_ROW)).collect()
    }

    /// The This wallpaper page (E): what one wallpaper keeps of its own.
    fn draw_page(&self, g: &Gfx, on: f32) {
        let (Some(page), Some((x, y, w, h))) = (self.pick.page(), self.page_box()) else { return };
        let Some(item) = self.pick.items().get(page.item) else { return };
        let fonts = &g.fonts;
        g.fill_round(rect(x + 4.0, y + 10.0, w, h), 16.0, 0x000000, 0.32 * on);
        g.fill_round(rect(x, y, w, h), 16.0, BOX, 0.9 * on);
        g.stroke_round(rect(x, y, w, h), 16.0, 0xFFFFFF, 0.12 * on, 1.0);
        g.left("This wallpaper", &fonts.small, rect(x + 24.0, y + 16.0, w - 48.0, 20.0), PILL_INK, 0.6 * on);
        g.left(&short(&item.name, 34), &fonts.label, rect(x + 24.0, y + 36.0, w - 48.0, 28.0), PILL_INK, on);
        let fit_name = |f: crate::wall::fit::Fit| title_of(f.name());
        for (i, (row, r)) in Row::ALL.iter().zip(self.page_rects()).enumerate() {
            let (key, label, value) = match row {
                Row::Transition => ("T", "Transition", page.transition.map_or_else(|| "The usual one".to_string(), Effect::title)),
                Row::Fit => ("\u{2190}\u{2192}", "Fit", page.fit.map_or_else(|| "As usual".to_string(), fit_name)),
                Row::Cutout => ("U", "Subject cutout", if page.cutout { "Chosen \u{00b7} Del forgets".to_string() } else { "None".to_string() }),
                Row::Desk => ("L", "Desk widgets", "Edit layout".to_string()),
                Row::Favourite => ("F", "Favourite", if self.pick.is_favourite(&item.path) { "Yes".to_string() } else { "No".to_string() }),
                Row::Rotation => ("C", "In rotation", if self.pick.is_ticked(&item.path) { "Yes".to_string() } else { "No".to_string() }),
                Row::Never => ("N", "Never show", "Hide it".to_string()),
            };
            let line = rect(r.0, r.1 + 3.0, r.2, r.3 - 6.0);
            let (ink, soft) = if i == page.at {
                g.fill_round(line, 10.0, self.primary, on);
                (ON_PRIMARY, 1.0)
            } else {
                (PILL_INK, 0.72)
            };
            let chip_w = g.width_of(key, &fonts.mono) + 16.0;
            let chip = rect(line.left + 12.0, line.top + (r.3 - 6.0 - 26.0) * 0.5, chip_w, 26.0);
            g.fill_round(chip, 6.0, ON_PRIMARY, if i == page.at { 0.85 } else { 0.6 } * on);
            g.stroke_round(chip, 6.0, 0xFFFFFF, 0.14 * on, 1.0);
            g.center(key, &fonts.mono, chip, PILL_INK, 0.9 * on);
            // The labels in one column, whatever the key's width.
            g.left(label, &fonts.label, rect(line.left + 12.0 + 44.0 + 12.0, line.top, 170.0, r.3 - 6.0), ink, on);
            let vw = g.width_of(&value, &fonts.small) + 2.0;
            g.left(&value, &fonts.small, rect(line.right - vw - 14.0, line.top, vw, r.3 - 6.0), ink, soft * on);
        }
        let foot = if self.screens.len() > 1 { "1\u{2013}9 \u{00b7} A set on a screen    Esc back" } else { "Enter does the row    Esc back" };
        g.center(foot, &fonts.small, rect(x, y + h - PAGE_FOOT, w, PAGE_FOOT - 6.0), PILL_INK, 0.55 * on);
    }

    /// The item whose card is at a point (in DIPs), on top.
    fn item_at(&self, p: (f32, f32)) -> Option<usize> {
        self.stage.hit(p.0, p.1).and_then(|place| self.pick.shown().get(place).copied())
    }

    /// The engine shows what the picker shows: the cards (again, when the
    /// list changed) and the focus.
    fn sync_stage(&mut self) {
        if self.pick.shown() != self.staged.as_slice() {
            self.staged = self.pick.shown().to_vec();
            let panel = stage::fill_of(NO_COLOUR);
            let cards: Vec<Placed> = self
                .staged
                .iter()
                .map(|&i| {
                    let it = &self.pick.items()[i];
                    Placed {
                        key: self.keys.get(i).copied().unwrap_or_else(|| stage::key_of(it.picture())),
                        w: 16,
                        h: 10,
                        colour: it.colour.map_or(panel, stage::fill_of),
                        live: it.source.live() || crate::everyday::library::is_video(std::path::Path::new(&it.path)),
                        favourite: self.pick.is_favourite(&it.path),
                        ticked: self.pick.is_ticked(&it.path),
                    }
                })
                .collect();
            self.stage.set_cards(cards, self.pick.focus());
            // Next and Previous walk them as the picker shows them
            // (not while a search narrows them).
            if self.pick.query().is_empty() {
                let order: Vec<String> = self.staged.iter().map(|&i| self.pick.items()[i].path.clone()).collect();
                if !order.is_empty() {
                    self.said.push(WallSaid::Order(order));
                }
            }
        } else if self.hold.as_ref().is_none_or(|h| h.shows.is_none()) {
            // (Held on Win it glides to the next once it shows.)
            self.stage.focus(self.pick.focus());
        }
        self.name_window();
        self.dirty = true;
    }

    /// skwd-wall's primary, which borders the selected card (and a hovered
    /// one, fainter): the wallpaper in use's own key colour, else the
    /// focused card's, lifted as a dark scheme's primary is. Never the
    /// theme's.
    fn sync_primary(&mut self) {
        let colour_of = |i: &Item| i.colour.or_else(|| self.colours.get(i.picture()).copied());
        let current = self.current.as_deref().and_then(|c| match self.pick.items().iter().find(|i| i.path.eq_ignore_ascii_case(c)) {
            Some(i) => colour_of(i),
            None => self.colours.get(c).copied(),
        });
        let key = current.or_else(|| self.pick.focused().and_then(colour_of));
        self.primary = primary_of(key);
        self.stage.set_outline(self.primary);
    }

    /// The key window's name says what has the focus, for Narrator and other
    /// screen readers: "Girl with Goggles, Wallpaper Engine, 46 of 73", and
    /// what a key chose for the next set (no words show on screen).
    fn name_window(&mut self) {
        let Some(h) = self.key else { return };
        let words = match self.pick.focused() {
            Some(item) => {
                let from = match item.source {
                    Source::Folders => item.folder.clone(),
                    Source::Set(_) => self.pick.source_name(),
                    s => s.name().to_string(),
                };
                let mut words = format!("{}, {from}, {} of {}", item.name, self.pick.focus() + 1, self.pick.shown().len());
                if let Some(t) = self.pick.transition() {
                    words += &format!(", {} transition", t.title());
                }
                if let Target::Screen(n) = self.pick.target() {
                    words += &format!(", to screen {}", n + 1);
                }
                words
            }
            None => "Wallpaper picker".to_string(),
        };
        if self.named.as_deref() == Some(words.as_str()) {
            return;
        }
        let wide: Vec<u16> = words.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: our own window; the text lives for the call.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(h, windows::core::PCWSTR(wide.as_ptr())) };
        self.named = Some(words);
    }

    fn open(&mut self, o: Opening) {
        if self.open {
            self.close(Leave::Back);
            return;
        }
        // Leaving with a picture just chosen: toggled again meanwhile, it
        // stays closed (it would open over the change, and press it twice).
        // Win+W again is meant.
        if self.left && self.closing.is_some() && o.hold.is_none() && !self.away.settled() {
            crate::log::info("wallpaper picker: not opened again while it leaves with a picture chosen");
            self.said.push(WallSaid::Closed);
            return;
        }
        let (at, scale) = monitor(o.screen);
        if at.2 <= 0 || at.3 <= 0 {
            self.said.push(WallSaid::Closed);
            return;
        }
        let hwnd = match self.hwnd {
            Some(h) => h,
            None => match wall_window(windows::core::w!("NightSky-wallpick")) {
                Ok(h) => {
                    self.hwnd = Some(h);
                    h
                }
                Err(e) => {
                    crate::log::warn(format!("the wallpaper picker's window: {e}"));
                    self.said.push(WallSaid::Closed);
                    return;
                }
            },
        };
        let (Some(_), Some(key)) = (self.made(|| wall_back_window(windows::core::w!("NightSky-wallpick-back")), |s| &mut s.back), self.made(|| wall_key_window(windows::core::w!("NightSky-wallpick-key")), |s| &mut s.key)) else {
            self.said.push(WallSaid::Closed);
            return;
        };
        if !self.ready(hwnd, at, scale) {
            self.said.push(WallSaid::Closed);
            return;
        }
        // Still on its way out, or the last change still playing under the
        // desktop's layer: the cards come up over it, from the picture it
        // goes to.
        let again = self.closing.is_some() && self.at == at;
        self.lingers = None;
        let current = if again { self.current.clone() } else { o.current.clone() };
        if !again {
            self.thumb = None;
        }
        self.at = at;
        self.scale = scale;
        self.style = Style::from_picker(o.style);
        self.transitions = o.transitions;
        self.moving = o.moving;
        self.moving_now = None;
        self.current = current.clone();
        self.favourites = load::read_favourites().into_iter().collect();
        self.screens = nightsky_win::wallpaper::monitors();
        self.my_screen = self.screens.iter().position(|m| m.rect == at);
        // Held on Win, the last list is there at once, until the new one comes.
        let (screens, transitions, favourites) = (self.screens.len(), self.transitions.clone(), self.favourites.clone());
        self.pick = match o.hold {
            Some(h) => self.pick.again(current.as_deref(), h.engine, screens, transitions, favourites),
            None => Pick::new(Vec::new(), current.as_deref(), screens, transitions, favourites),
        }
        .closing_after(o.close_after || o.hold.is_some());
        self.monitors = self.map_rects();
        self.pointer = None;
        self.pointer_moved = false;
        self.down = None;
        self.dragging = None;
        self.menu_at = None;
        self.mini = None;
        self.asked.clear();
        self.left = false;
        self.told_focus = None;
        self.listed = false;
        // Back and on again at once is meant, held on Win.
        self.last_set = self.last_set.take().filter(|_| o.hold.is_none());
        self.away.snap(0.0);
        self.stage.stop_playing();
        self.stage.open(self.style, (at.2 as f32 / scale, at.3 as f32 / scale), scale);
        self.staged.clear();
        self.keys.clear();
        self.sync_stage();
        self.hold = o.hold.map(|held| Hold { held, by: held.by, shows: Some(Instant::now() + QUICK_TAP), opened: Instant::now(), seen: false, up: None });
        if !again {
            self.appear.snap(0.0);
        }
        self.cards_in.snap(0.0);
        self.peek.snap(0.0);
        WALL_KEYS.with(|k| k.borrow_mut().clear());
        WALL_GONE.with(|g| g.set(None));
        if o.hold.is_some() {
            // It never takes the keyboard: the hooks tell it Win's keys.
            self.before = None;
            self.handover = None;
            self.hide_key();
            self.parked = false;
            self.late_hand = Arc::default();
            self.open = true;
            self.closing = None;
            self.clock = Instant::now();
            if again {
                self.appear.to(1.0);
            }
            let items = self.pick.items().to_vec();
            if !items.is_empty() {
                self.items(items);
            }
            self.dirty = true;
            return;
        }
        self.before = front_to_return(key.0 as isize);
        self.handover = None;
        self.parked = false;
        PASS_ON.store(0, std::sync::atomic::Ordering::Relaxed);
        GIVEN.store(false, std::sync::atomic::Ordering::Relaxed);
        // The key window goes over the others: none of them is activated.
        self.come_up();
        show_window(key, at.0, at.1, 1, 1);
        // The switch waits on the app in front: with a busy one it can land
        // after the picker has closed again, and then passes the keyboard on.
        // One from an earlier opening still on its way passes nothing on now.
        self.late_hand.lock().unwrap_or_else(|p| p.into_inner()).pass_on = None;
        let late = Arc::new(std::sync::Mutex::new(LateHand::default()));
        self.late_hand = late.clone();
        nightsky_win::focus::take_forward_soon(key.0 as isize, move |_| {
            let mut l = late.lock().unwrap_or_else(|p| p.into_inner());
            l.landed = true;
            if let Some(to) = l.pass_on {
                // SAFETY: asks for the switch; it doesn't wait on the other thread.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(HWND(to as *mut _)) };
            }
        });
        self.open = true;
        self.closing = None;
        self.clock = Instant::now();
        self.dirty = true;
        self.paint();
    }

    /// Comes up: the backdrop, and the cards right above it (owned by it),
    /// fading in together over 250 ms, as skwd-wall's open does.
    fn come_up(&mut self) {
        let (Some(hwnd), Some(back)) = (self.hwnd, self.back) else { return };
        let at = self.at;
        show_window(back, at.0, at.1, at.2, at.3);
        self.backdrop();
        own_by(hwnd, back);
        show_window(hwnd, at.0, at.1, at.2, at.3);
        self.fade_in();
    }

    fn fade_in(&mut self) {
        self.appear.to(1.0);
        if motion::calm() {
            self.appear.snap(1.0);
        }
    }

    /// The desktop's wallpaper layer in the backdrop, unless it's there.
    fn backdrop(&mut self) {
        if self.thumb.is_some() {
            return;
        }
        let Some(back) = self.back else { return };
        self.thumb = super::backdrop::Thumb::show(back, self.at, self.appear.value);
        if self.thumb.is_none() {
            crate::log::warn("wallpaper picker: the desktop's wallpaper layer couldn't be shown under the cards");
        }
    }

    /// The backdrop alone, under Project Night Sky's dock and island: a quick tap of
    /// Win+W shows no cards, but the change still plays over your windows.
    fn come_up_under(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetWindowPos, ShowWindow};
        let Some(back) = self.back else { return };
        let at = self.at;
        let after = lowest(&self.above).unwrap_or(HWND_TOPMOST);
        // SAFETY: our own window, placed and shown without activating it.
        unsafe {
            let _ = SetWindowPos(back, Some(after), at.0, at.1, at.2, at.3, SWP_NOACTIVATE);
            let _ = ShowWindow(back, SW_SHOWNOACTIVATE);
        }
        self.backdrop();
        self.fade_in();
    }

    /// The cards may come in: at once, or when a held switcher shows.
    fn cards_come(&mut self) {
        if !self.open || self.hold.as_ref().is_some_and(|h| h.shows.is_some()) {
            return;
        }
        self.cards_in.to(1.0);
        if motion::calm() {
            self.cards_in.snap(1.0);
        }
    }

    /// The steps Win+W asked for before the pictures were listed.
    fn walk_owed(&mut self) {
        let Some(h) = self.hold.as_mut().filter(|h| h.by != 0) else { return };
        if self.pick.shown().is_empty() {
            return;
        }
        let mut by = std::mem::take(&mut h.by);
        // The wallpaper in use isn't one of them: the first is the next.
        if !self.on_current() && by > 0 {
            by -= 1;
        }
        if by != 0 {
            self.step_by(by);
        }
    }

    /// Whether the focus is on the wallpaper in use.
    fn on_current(&self) -> bool {
        self.pick.focused().zip(self.current.as_deref()).is_some_and(|(f, c)| f.path.eq_ignore_ascii_case(c))
    }

    /// Win+W again, or while the picker is open anyway.
    fn step_by(&mut self, by: i32) {
        if !self.open {
            // Just left: it's one on from what was chosen.
            self.said.push(WallSaid::Walk(by));
            return;
        }
        if self.pick.shown().is_empty() {
            if let Some(h) = self.hold.as_mut() {
                h.by += by;
            }
            return;
        }
        let said = self.pick.input(Input::Walk(by), self.seconds());
        self.heard(said);
    }

    /// Win came up: the focus is chosen, and the cards make way for the
    /// change. On the wallpaper in use it only closes.
    fn let_go(&mut self) {
        let Some(h) = self.hold.as_ref().filter(|_| self.open) else { return };
        if self.pick.focused().is_none() || h.by != 0 {
            let by = h.by;
            self.leave_for((by != 0).then_some(WallSaid::Walk(by)));
            return;
        }
        if self.on_current() {
            self.leave_for(None);
            return;
        }
        let said = self.pick.input(Input::Choose, self.seconds());
        self.heard(said);
    }

    /// The held switcher's time: it comes up once it's no quick tap, and a
    /// Win let go unheard still chooses.
    fn look_after_hold(&mut self, now: Instant) {
        let Some(h) = self.hold.as_mut().filter(|_| self.open) else { return };
        if h.shows.is_some_and(|at| now >= at) {
            h.shows = None;
            self.come_up();
            if !self.pick.items().is_empty() {
                self.cards_come();
            }
            self.sync_stage();
        }
        let Some(h) = self.hold.as_mut() else { return };
        if nightsky_win::alt_tab::win_held() {
            (h.seen, h.up) = (true, None);
            return;
        }
        // Over an administrator window it may never read as held: then only
        // the hooks' word counts, for as long as anyone would hold it.
        let since = *h.up.get_or_insert(now);
        if h.seen && now.saturating_duration_since(since) >= HOLD_UP {
            self.let_go();
        } else if !h.seen && now.saturating_duration_since(h.opened) >= HOLD_LOST {
            self.close(Leave::Back);
        }
    }

    /// One of the picker's windows, made the first time it's wanted.
    fn made(&mut self, make: impl FnOnce() -> windows::core::Result<HWND>, slot: impl Fn(&mut Self) -> &mut Option<HWND>) -> Option<HWND> {
        if let Some(h) = *slot(self) {
            return Some(h);
        }
        match make() {
            Ok(h) => {
                *slot(self) = Some(h);
                Some(h)
            }
            Err(e) => {
                crate::log::warn(format!("a wallpaper picker window: {e}"));
                None
            }
        }
    }

    /// Graphics at the window's size: on the graphics card, else in software
    /// with every core (the cards' shader is too much for the shared
    /// renderer's one thread at full screen), else the shared renderer.
    fn ready(&mut self, hwnd: HWND, at: (i32, i32, i32, i32), scale: f32) -> bool {
        let (w, h) = (at.2 as u32, at.3 as u32);
        if let Some(s) = self.surface.as_mut() {
            if s.gfx.is_some() && s.fit(w, h, scale) {
                return true;
            }
        }
        // The renderer kept from the last open first: no device to make,
        // and the cards' pictures still on it.
        if let Some(kept) = self.kept.take() {
            let mut s = Surface::new("wallpaper picker", Some(hwnd)).with_kept(Some(kept.clone()));
            s.open(w, h, scale, Some(&self.theme));
            if s.gfx.is_some() {
                self.surface = Some(s);
                self.kept = Some(kept);
                self.forget_bitmaps();
                return true;
            }
        }
        for device in [Device::Card, Device::Motion, Device::Shared] {
            if device == Device::Card && self.card_failed {
                continue;
            }
            let mut s = Surface::new("wallpaper picker", Some(hwnd)).on(device);
            s.open(w, h, scale, Some(&self.theme));
            if let Some(g) = s.gfx.as_ref() {
                // The card's renderer outlives the window a while (`KEEP_FOR`).
                self.kept = (device == Device::Card).then(|| g.kept());
                self.surface = Some(s);
                self.forget_bitmaps();
                return true;
            }
            if device == Device::Card {
                self.card_failed = true;
            }
        }
        false
    }

    /// Bitmaps belong to the graphics they were made on.
    fn forget_bitmaps(&mut self) {
        for p in self.thumbs.values_mut().flatten() {
            p.bitmap = None;
        }
    }

    fn items(&mut self, items: Vec<Item>) {
        self.listed = true;
        let items: Vec<Item> = items
            .into_iter()
            .map(|mut i| {
                if let Some(&c) = self.colours.get(i.picture()) {
                    i.colour = Some(c);
                }
                i
            })
            .collect();
        // The key colours of the whole library, for the colour filters.
        let wanted: Vec<(String, u64)> = items.iter().filter(|i| i.colour.is_none()).map(|i| (i.picture().to_string(), i.modified)).collect();
        if !wanted.is_empty() {
            self.load(Load::Colours(wanted));
        }
        self.pick = self.pick.with_items(items, self.current.as_deref());
        self.keys = self.pick.items().iter().map(|i| stage::key_of(i.picture())).collect();
        self.staged.clear();
        self.sync_stage();
        self.sync_primary();
        self.cards_come();
        // Placed on the wallpaper in use, then off to the next: it glides there.
        self.walk_owed();
        self.sync_moving();
        self.dirty = true;
    }

    /// The focused card moves when it's a video (and the picker may).
    fn sync_moving(&mut self) {
        let want = self
            .pick
            .focused()
            .filter(|i| self.open && self.moving && (i.plays.is_some() || crate::everyday::library::is_video(std::path::Path::new(&i.path)) || load::animated(i.picture())))
            .map(|i| (if load::animated(i.picture()) { i.picture() } else { i.plays.as_deref().unwrap_or(&i.path) }.to_string(), i.picture().to_string()));
        if want.as_ref().map(|w| &w.0) != self.moving_now.as_ref() {
            self.moving_now = want.as_ref().map(|w| w.0.clone());
            self.load(Load::Moving(want));
        }
    }

    pub(crate) fn close(&mut self, leave: Leave) {
        if !self.open {
            return;
        }
        self.open = false;
        self.appear.to(0.0);
        if motion::calm() {
            self.appear.snap(0.0);
        }
        self.peek.to(0.0);
        if self.mini.take().is_some() || self.peek.value > 0.0 {
            self.said.push(WallSaid::PreviewEnd);
        }
        self.dragging = None;
        self.down = None;
        self.closing = Some(Instant::now() + FADE_WAIT);
        // The keyboard goes back to the window that had it, if the picker (or
        // its own dialog) still has it (nobody went elsewhere meanwhile: a
        // click outside, a video gone full screen) and that window is still
        // there and answering. The switch is only asked for here, never waited
        // on: it happens when that app takes its messages, which a busy one
        // does late, and the window stays up until then ([`WallPick::gone`]).
        let before = self.before.take();
        let has = self.has_keyboard();
        let to = before.filter(|b| leave == Leave::Back && has && still_there(*b)).map(|b| b.hwnd);
        // U's Open dialog is cancelled with it: left up, its owner hidden, it
        // gives the keyboard to that hidden window as it closes.
        let dialogs = self.own_dialogs();
        crate::log::info(match (before, to) {
            (_, Some(to)) => format!("wallpaper picker: closed ({leave:?}); the keyboard goes back to {to:#x} ({}); its own dialogs to cancel {}", nightsky_win::focus::class(to), dialogs.len()),
            (Some(b), None) => format!(
                "wallpaper picker: closed ({leave:?}); not giving the keyboard back to {:#x}: the picker has it {has}, still there {}; its own dialogs to cancel {}",
                b.hwnd,
                still_there(b),
                dialogs.len()
            ),
            (None, None) => format!("wallpaper picker: closed ({leave:?}); nothing to give the keyboard back to; its own dialogs to cancel {}", dialogs.len()),
        });
        if !dialogs.is_empty() {
            // Only cancelled here. Closing with the keyboard, the dialog gives it
            // to its owner, the picker, and [`WallPick::turn`] passes it on once
            // that switch is done ([`closed_but_in_front`]). Measured: asking the
            // app to take it before the dialog closed, or during that switch, left
            // the picker's thread holding its hidden window as the active one
            // with no word that it wasn't, and the next opening never got the
            // keyboard.
            let _ = std::thread::Builder::new().name("picker dialog".into()).spawn(move || {
                crate::log::info(format!("wallpaper picker: its own dialog cancelled: {}", cancel_dialogs(&dialogs)));
            });
        } else if let Some(to) = to {
            // On a thread of its own, and only SetForegroundWindow: with a busy
            // app it waits on that app's thread (measured: 3 s, then refused, on
            // one that takes its messages every 900 ms; moving it to the top as
            // well waited over 2 s), and the picker's thread never waits on
            // another program. This process has the keyboard (the picker), so
            // any of its threads may give it.
            let _ = std::thread::Builder::new().name("picker handover".into()).spawn(move || {
                // SAFETY: asks for the switch; nothing here is the picker's.
                let asked = unsafe { windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(HWND(to as *mut _)) }.as_bool();
                crate::log::info(format!("wallpaper picker: asked {to:#x} to take the keyboard: {asked}"));
            });
        }
        if to.is_some() {
            self.handover = Some(Instant::now() + LEAVE_WAIT);
        }
        // Should the closed window find itself in front, the keyboard goes on
        // to that app, or to the one you went to, else to what's still there
        // of the one it opened over, else to the desktop.
        // SAFETY: a plain query.
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        // SAFETY: a plain query.
        let elsewhere = (!front.0.is_null() && !self.ours(front) && !self.owns(front.0 as isize)).then(|| Back { hwnd: front.0 as isize, shown: unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(front) }.as_bool() });
        // `to` is `before`'s window: with it goes whether it was shown.
        let pass = before.filter(|_| to.is_some()).or(elsewhere).or(before.filter(|b| still_there(*b)));
        PASS_ON.store(pass.map_or(-1, |b| b.hwnd), std::sync::atomic::Ordering::Relaxed);
        PASS_SHOWN.store(pass.is_none_or(|b| b.shown), std::sync::atomic::Ordering::Relaxed);
        log_front_after_closing();
        // A handover still on its way as it closes would take the keyboard
        // from where it now is (or is going): it passes it on there.
        let mut l = self.late_hand.lock().unwrap_or_else(|p| p.into_inner());
        if !l.landed {
            // SAFETY: a plain query.
            let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize;
            let elsewhere = (front != 0 && !self.ours(HWND(front as *mut _))).then_some(front);
            l.pass_on = to.or(elsewhere);
        }
        drop(l);
        self.said.push(self.hold.as_ref().map_or(WallSaid::Closed, |h| WallSaid::Over(h.held.id)));
        if self.hold.take().is_some_and(|h| h.shows.is_some()) && self.appear.value < 0.01 {
            // Never shown: nothing to fade.
            self.closing = Some(Instant::now());
        }
        self.moving_now = None;
        self.forget_waiting();
        self.dirty = true;
    }

    /// Lets go of the pictures asked for and not here yet, and that they
    /// were: opened again before it's gone, their cards ask again. (Kept as
    /// asked for, they stayed flat colour the whole next time.)
    fn forget_waiting(&mut self) {
        self.load(Load::Clear);
        self.thumbs.retain(|_, p| p.is_some());
    }

    /// Whether the keyboard is with the picker or a dialog of its own, or
    /// with no window at all (a switch under way).
    fn has_keyboard(&self) -> bool {
        // SAFETY: a plain query.
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        front.0.is_null() || self.ours(front) || self.owns(front.0 as isize)
    }

    /// One of the picker's own three windows.
    fn ours(&self, w: HWND) -> bool {
        [self.key, self.hwnd, self.back].contains(&Some(w))
    }

    /// The picker's own dialogs up now: U's Open dialog.
    fn own_dialogs(&self) -> Vec<isize> {
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GetWindow};
        struct Find {
            me: HWND,
            found: Vec<isize>,
        }
        unsafe extern "system" fn each(w: HWND, l: LPARAM) -> windows::core::BOOL {
            // SAFETY: `l` is the `Find` passed below, alive for the call.
            let f = unsafe { &mut *(l.0 as *mut Find) };
            // SAFETY: a plain query.
            if unsafe { GetWindow(w, GW_OWNER) }.is_ok_and(|o| o == f.me) && nightsky_win::focus::class(w.0 as isize) == "#32770" {
                f.found.push(w.0 as isize);
            }
            true.into()
        }
        let Some(me) = self.key else { return Vec::new() };
        let mut f = Find { me, found: Vec::new() };
        // SAFETY: the callback only reads windows and writes `f`, which outlives the call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut f as *mut Find as isize)) };
        f.found
    }

    /// Whether `w` (or, not named, the window in front) is one the picker
    /// owns: the Open dialog U shows over it (owned by the key window).
    fn owns(&self, w: isize) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetForegroundWindow, GetWindow};
        let Some(me) = self.key else { return false };
        // SAFETY: plain queries on handles that may be gone.
        let w = if w == 0 { unsafe { GetForegroundWindow() } } else { HWND(w as *mut _) };
        !w.0.is_null() && unsafe { GetWindow(w, GW_OWNER) }.is_ok_and(|o| o == me)
    }

    /// The key window hidden. Should this thread still hold it as its active
    /// window (U's dialog, cancelled while you were in another app, gives
    /// the activation to its owner as it closes), hiding a small tool window
    /// doesn't move that on (measured) and the next opening never gets the
    /// keyboard: it is destroyed instead, and the next opening makes another.
    fn hide_key(&mut self) {
        let Some(h) = self.key else { return };
        hide_window(h);
        // SAFETY: a plain query of this thread's own state.
        if unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() } == h {
            crate::log::info("wallpaper picker: its hidden key window was still this thread's active one: made anew next time");
            // SAFETY: our own window, on its own thread; its dialogs are gone.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h) };
            self.key = None;
        }
    }

    /// The window waiting off the screens hides once another window has the
    /// keyboard (the app it went back to, or one you went to), or the wait
    /// is over.
    fn unpark(&mut self, now: Instant) {
        if !self.parked || self.open {
            return;
        }
        let late = self.handover.is_none_or(|until| now >= until);
        if late || (!self.has_keyboard() && self.own_dialogs().is_empty()) {
            self.hide_key();
            self.parked = false;
            self.handover = None;
        }
    }

    /// A picture chosen with `close_after_choosing` on: the picker leaves
    /// (the keyboard goes back as with Esc).
    fn leave_set(&mut self) {
        if !self.open {
            return;
        }
        let set = self.said.iter().rposition(|s| matches!(s, WallSaid::Set { .. })).map(|i| self.said.remove(i));
        self.leave_for(set);
    }

    /// Leaves for the change asked for (none: the wallpaper stays): the cards
    /// fade where they stand, quickly, and the transition starts at once
    /// under them, so it's seen from its first moment. Until the change is
    /// over the desktop's own layer stays over your windows, so it's seen
    /// whole; then they come back.
    fn leave_for(&mut self, set: Option<WallSaid>) {
        let quick = self.hold.as_ref().is_some_and(|h| h.shows.is_some());
        // Lively draws its own, and a change on other screens isn't seen here.
        let plays = match &set {
            Some(WallSaid::Set { path, here, .. }) => *here && !path.starts_with("lively:"),
            Some(_) => true,
            None => false,
        };
        let seen = self.appear.value > 0.01;
        self.close(Leave::Back);
        // That it's over is told after the change: the app then makes other
        // pictures ready in place of the one chosen.
        let (over, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.said).into_iter().partition(|s| matches!(s, WallSaid::Closed | WallSaid::Over(_)));
        self.said = rest;
        self.said.extend(set.into_iter().chain(over));
        // A tap over the bare desktop: it plays there as it is.
        if !plays || (quick && !seen && desktop_in_front()) {
            return;
        }
        let now = Instant::now();
        self.left = true;
        self.lingers = Some(now + CHANGE_WAIT);
        self.closing = Some(now + CHANGE_MOST + CHANGE_WAIT);
        if quick {
            self.cards_in.snap(0.0);
            self.come_up_under();
        }
        self.fade_in();
        self.away.to(1.0);
        if motion::calm() {
            self.away.snap(1.0);
        }
    }

    /// The change asked for plays, and is over in so long: your windows come
    /// back then.
    fn change_over_in(&mut self, seconds: f64) {
        let until = Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, CHANGE_MOST.as_secs_f64())) + Duration::from_millis(30);
        if self.lingers.is_some() {
            self.lingers = Some(until);
        }
    }

    /// The change after a choice: your windows come back once it has played.
    fn look_after_change(&mut self, now: Instant) {
        if !self.lingers.is_some_and(|until| now >= until) {
            return;
        }
        self.lingers = None;
        self.appear.to(0.0);
        if motion::calm() {
            self.appear.snap(0.0);
        }
        self.closing = Some(now + FADE_WAIT);
    }

    /// Gone at once: the screens changed, or the session went quiet.
    pub(crate) fn close_now(&mut self) {
        self.close(Leave::Away);
        self.gone();
    }

    /// The graphics were lost.
    pub(crate) fn lose(&mut self) {
        self.close_now();
        self.surface = None;
    }

    fn gone(&mut self) {
        // The cards and the backdrop go at once; the key window may wait.
        self.thumb = None;
        for h in [self.hwnd, self.back].into_iter().flatten() {
            hide_window(h);
        }
        if let Some(h) = self.key {
            // Hidden before the app has taken the keyboard, Windows would give
            // it to the next window down, or to none (measured, also while the
            // switch is under way and nothing is in front): off the screens,
            // still shown, it waits until another window has the keyboard.
            // U's dialog still closing (cancelled with the picker) gives the
            // activation to its owner as it goes: hidden by then, this thread
            // would go on holding a hidden window as its active one and the
            // next opening never get the keyboard (measured with the 250 ms
            // fade). Shown off the screens, it hides once the dialog is gone.
            let dialogs = !self.own_dialogs().is_empty();
            if dialogs {
                self.handover = Some(self.handover.unwrap_or_else(Instant::now).max(Instant::now() + DIALOG_WAIT));
            }
            if self.handover.is_some_and(|until| Instant::now() < until) && (dialogs || self.has_keyboard()) {
                use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos};
                // SAFETY: our own window, moved without activating anything.
                let _ = unsafe { SetWindowPos(h, None, -32_000, -32_000, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER) };
                self.parked = true;
            } else {
                self.hide_key();
                self.handover = None;
            }
        }
        self.closing = None;
        self.left = false;
        self.lingers = None;
        self.away.snap(0.0);
        self.thumbs.clear();
        if let Some(s) = self.surface.as_mut() {
            s.release();
        }
        self.surface = None;
    }

    /// The dial, while it drives the picker.
    pub(crate) fn nav(&mut self, nav: Nav) {
        if !self.open {
            return;
        }
        let now = self.seconds();
        let input = match nav {
            Nav::Turn(right) => Input::Turn(if right { 1 } else { -1 }),
            Nav::Panel(right) => Input::HeldTurn(if right { 1 } else { -1 }),
            Nav::Click => Input::Press,
            Nav::Menu => Input::MenuDown,
            Nav::MenuUp => Input::MenuUp,
            Nav::Button(b) => Input::Button(b),
            Nav::Back => {
                self.close(Leave::Back);
                return;
            }
            Nav::Enter(_) | Nav::Leave => return,
        };
        let said = self.pick.input(input, now);
        self.heard(said);
    }

    /// The screens a target names (none: every screen), and whether this
    /// window's screen is one of them.
    fn screens_of(&self, target: Target) -> (Option<Vec<String>>, bool) {
        match target {
            Target::Screen(n) if self.screens.len() > 1 => match self.screens.get(n) {
                Some(m) => (Some(vec![m.id.clone()]), self.my_screen == Some(n)),
                None => (None, true),
            },
            _ => (None, true),
        }
    }

    fn heard(&mut self, said: Vec<Said>) {
        for s in said {
            match s {
                Said::Set { path, target, transition } => {
                    let now = Instant::now();
                    if once_more(self.last_set.as_ref(), &path, now) {
                        continue;
                    }
                    self.last_set = Some((path.clone(), now));
                    let (screens, here) = self.screens_of(target);
                    if here {
                        self.current = Some(path.clone());
                        self.sync_primary();
                    } else {
                        self.elsewhere.push(path.clone());
                    }
                    self.said.push(WallSaid::Set { path, effect: transition, screens, here });
                }
                Said::Preview { path, transition, kind: Kind::Full } => {
                    // It plays on the wallpaper layer under the backdrop
                    // (the wall's paper): the cards make way.
                    self.mini = None;
                    self.peek.to(1.0);
                    let monitor = self.my_screen.and_then(|n| self.screens.get(n)).map(|m| m.id.clone()).unwrap_or_default();
                    let place = crate::wall::preview::Place::Screen { monitor, rect: self.at };
                    self.asked.push_back(false);
                    self.said.push(WallSaid::Preview(Box::new(crate::wall::preview::Ask { from: self.current.clone(), to: path, effect: transition, place })));
                }
                Said::Preview { path, transition, kind: Kind::Mini(item) } => {
                    let place = self.staged.iter().position(|&i| i == item);
                    let hit = place.and_then(|p| self.stage.frame().hits.iter().find(|h| h.index == p));
                    let (w, h) = hit.map_or((320, 200), |c| crate::wall::preview::mini_size(c.hw * 2.0 * self.scale, c.hh * 2.0 * self.scale));
                    self.mini = Some(Mini { item, id: None });
                    self.asked.push_back(true);
                    let place = crate::wall::preview::Place::Card { w, h };
                    self.said.push(WallSaid::Preview(Box::new(crate::wall::preview::Ask { from: self.current.clone(), to: path, effect: transition, place })));
                }
                Said::PreviewEnd => {
                    self.peek.to(0.0);
                    self.mini = None;
                    self.said.push(WallSaid::PreviewEnd);
                }
                Said::Close => self.close(Leave::Back),
                Said::Leave => self.leave_set(),
                Said::Favourite { path, on } => {
                    self.favourites = self.pick.items().iter().filter(|i| self.pick.is_favourite(&i.path)).map(|i| i.path.clone()).collect();
                    let list: Vec<String> = self.favourites.iter().cloned().collect();
                    self.load(Load::SaveFavourites(list));
                    if let Some(place) = self.staged.iter().position(|&i| self.pick.items().get(i).is_some_and(|it| it.path == path)) {
                        self.stage.remark(place, on);
                    }
                }
                Said::Tick { path, on } => {
                    if let Some(place) = self.staged.iter().position(|&i| self.pick.items().get(i).is_some_and(|it| it.path == path)) {
                        self.stage.retick(place, on);
                    }
                    self.said.push(WallSaid::Tick { path, on });
                }
                Said::ShowInFolder { path } => self.said.push(WallSaid::ShowInFolder(path)),
                Said::Hide { path, on } => self.said.push(WallSaid::Hide { path, on }),
                Said::Cutout { path, choose } => {
                    if !choose {
                        self.pick.page_cutout(&path, false);
                    }
                    // Owned by the key window: over the picker, and never a
                    // full-screen window's (Wallpaper Engine looks at the owner).
                    self.said.push(WallSaid::Cutout { path, choose, owner: self.key.map(|h| h.0 as isize) });
                }
                Said::Folder => self.said.push(WallSaid::Folder { owner: self.key.map(|h| h.0 as isize) }),
                Said::AddTo { path, set, add } => self.said.push(WallSaid::AddTo { path, set, add }),
                // skwd-wall shows no words over the cards: what a key
                // changed is seen in the cards, and Narrator reads the name.
                Said::Transition(_) | Said::Target(_) | Said::Source(_) | Said::Sort(_) | Said::ShowHidden(_) | Said::Keys => {}
                Said::Style(by) => {
                    self.style = self.style.next(by);
                    self.stage.set_style(self.style);
                }
                // The page shows what the picture keeps: read now (a small
                // file, and 128 KiB of the picture for its key).
                Said::PageOpened { path } => {
                    let key = crate::desk::cutout::key_of(&path);
                    let own = key.as_deref().map(|k| crate::wall::own::read_in(&crate::wall::own::dir(), k)).unwrap_or_default();
                    let cutout = key.as_deref().is_some_and(crate::desk::cutout::has);
                    self.pick.fill_page(own.effect, own.fit, cutout);
                }
                Said::Own { path, transition, fit } => {
                    if !crate::wall::own::change(&path, |o| (o.effect, o.fit) = (transition, fit)) {
                        crate::log::warn("wallpaper picker: couldn't keep the picture's own transition and fit");
                    }
                }
                Said::EditDesk { path } => self.said.push(WallSaid::EditDesk { path }),
            }
        }
        if self.pick.menu().is_none() {
            self.menu_at = None;
        }
        self.sync_stage();
        self.sync_moving();
        self.dirty = true;
    }

    /// How far, in DIPs, the pointer moves with the button down before it drags.
    fn drag_dips(&self) -> f32 {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXDRAG};
        // SAFETY: a plain query.
        let px = unsafe { GetSystemMetrics(SM_CXDRAG) }.max(4) as f32;
        px / self.scale
    }

    /// What a key, a press or the pointer means here.
    fn input_of(&mut self, key: WallKey) -> Option<Input> {
        let dip = |x: i32, y: i32, s: f32| (x as f32 / s, y as f32 / s);
        Some(match key {
            WallKey::Char(c) => Input::Char(c),
            WallKey::Down { vk, ctrl, shift } => Input::Key { vk, ctrl, shift },
            WallKey::Up(vk) => Input::KeyUp { vk },
            WallKey::Wheel { delta } => Input::Wheel(if delta > 0 { -1 } else { 1 }),
            WallKey::Pointer { x, y } => {
                let p = dip(x, y, self.scale);
                // Windows says where the pointer is as the window shows: a
                // card lights only once the pointer really moves.
                let moved = self.pointer.is_some_and(|q| (q.0 - p.0).hypot(q.1 - p.1) > 2.0);
                self.pointer = Some(p);
                if !self.pointer_moved {
                    if !moved {
                        return None;
                    }
                    self.pointer_moved = true;
                }
                self.dirty = true;
                if let Some((from, Some(item))) = self.down
                    && self.dragging.is_none()
                    && (p.0 - from.0).hypot(p.1 - from.1) > self.drag_dips()
                {
                    self.dragging = Some(item);
                    self.monitors = self.map_rects();
                    return Some(Input::Hover(None));
                }
                if self.dragging.is_some() || self.pick.menu().is_some() {
                    return None;
                }
                let over = if self.over_controls(p) { None } else { self.stage.hit(p.0, p.1) };
                self.stage.hover(over);
                Input::Hover(over.and_then(|place| self.pick.shown().get(place).copied()))
            }
            WallKey::LeftDown { x, y } => {
                let p = dip(x, y, self.scale);
                let card = if self.over_controls(p) || self.pick.menu().is_some() { None } else { self.item_at(p) };
                self.down = Some((p, card));
                return None;
            }
            WallKey::Press { x, y, double } => {
                let p = dip(x, y, self.scale);
                self.down = None;
                if let Some(row) = layout::hit_rect(&self.page_rects(), p.0, p.1) {
                    return Some(Input::PageRow(row));
                }
                if self.page_box().is_some_and(|b| layout::hit_rect(&[b], p.0, p.1).is_some()) {
                    return None;
                }
                if let Some(item) = self.dragging.take() {
                    self.dirty = true;
                    let screen = layout::hit_rect(&self.monitors, p.0, p.1);
                    self.monitors = self.map_rects();
                    return screen.map(|screen| Input::Drop { index: item, screen });
                }
                if self.pick.menu().is_some() {
                    return Some(match layout::hit_rect(&self.menu_rects(), p.0, p.1) {
                        Some(i) => Input::MenuPick(i),
                        None => Input::MenuAway,
                    });
                }
                if self.map_shown()
                    && let Some(s) = layout::hit_rect(&self.monitors, p.0, p.1)
                {
                    return (!double).then_some(Input::Aim(Target::Screen(s)));
                }
                Input::Click { index: self.item_at(p)?, double }
            }
            WallKey::Right { x, y } => {
                let p = dip(x, y, self.scale);
                self.menu_at = Some(p);
                Input::RightClick(self.item_at(p))
            }
        })
    }

    /// Keys, the pointer and the window going: once a loop.
    pub(crate) fn turn(&mut self, now: Instant) {
        if let Some(gone) = WALL_GONE.with(|g| g.take()) {
            match gone {
                StartGone::Dpi => self.close_now(),
                // Its own window over it (U's Open dialog) keeps it open.
                StartGone::Inactive(to) if self.owns(to) => {}
                StartGone::Inactive(_) => self.close(Leave::Away),
                StartGone::Asked => self.close(Leave::Back),
            }
        }
        if GIVEN.swap(false, std::sync::atomic::Ordering::Relaxed)
            && let Some(h) = self.key
        {
            pass_on(h);
        }
        self.unpark(now);
        self.look_after_hold(now);
        let keys = WALL_KEYS.with(|k| std::mem::take(&mut *k.borrow_mut()));
        if !self.open && self.lingers.is_some() && keys.iter().any(|k| matches!(k, WallKey::LeftDown { .. } | WallKey::Right { .. })) {
            // A click while the change plays: your windows come back now.
            self.lingers = Some(now);
        }
        self.look_after_change(now);
        if self.open {
            let t = self.seconds();
            for key in keys {
                let Some(input) = self.input_of(key) else { continue };
                let said = self.pick.input(input, t);
                self.heard(said);
            }
            // Time passes: a held key or a resting pointer may come due.
            let said = self.pick.input(Input::Tick, t);
            if !said.is_empty() {
                self.heard(said);
            }
        }
        // Faded out: the windows go at once, so a click right after reaches
        // the desktop (at the latest at `FADE_WAIT`).
        if let Some(until) = self.closing
            && ((self.lingers.is_none() && self.appear.value < 0.01) || now >= until)
        {
            self.gone();
        }
        // The window let go of its graphics: the renderer and the cards'
        // pictures stay a while for the next open, then go.
        let down = !self.up() && self.surface.is_none();
        let (until, go) = keeps(self.kept_until, down, self.kept.is_some(), now);
        self.kept_until = until;
        if go {
            self.kept = None;
            self.stage.release();
        }
    }

    /// Moves everything on by `dt` seconds and draws, when anything moved.
    pub(crate) fn step(&mut self, dt: f32) {
        if !self.up() {
            return;
        }
        self.appear.step(dt);
        self.cards_in.step(dt);
        self.peek.step(dt);
        self.away.step(dt);
        // The wallpaper layer fades with the cards.
        if let Some(t) = self.thumb.as_mut() {
            t.fade(self.appear.value);
        }
        // A small preview ended: its card shows its own picture again.
        if self.mini.is_none() && self.moving_now.is_none() {
            self.stage.stop_playing();
        }
        self.stage.tick(dt);
        self.want_thumbs();
        self.paint();
    }

    /// Asks for the thumbnails the engine wants (nearest the focus first),
    /// gives it those already here, and lets go of those far away.
    fn want_thumbs(&mut self) {
        for (place, sharp) in self.stage.wants() {
            let Some(shows) = self.staged.get(place).and_then(|&i| self.pick.items().get(i)).map(|i| i.picture().to_string()) else { continue };
            if sharp {
                self.load(Load::Sharp(shows));
                continue;
            }
            match self.thumbs.get(&shows) {
                Some(Some(p)) => {
                    let art = p.art.clone();
                    self.stage.picture(stage::key_of(&shows), art);
                }
                Some(None) => {}
                None => {
                    self.thumbs.insert(shows.clone(), None);
                    self.load(Load::Thumb(shows));
                }
            }
        }
        if self.thumbs.len() > KEEP_THUMBS * 3 {
            let at = self.pick.focus();
            let keep: HashSet<&str> = self.pick.shown().iter().enumerate().filter(|(k, _)| k.abs_diff(at) <= KEEP_THUMBS).map(|(_, &i)| self.pick.items()[i].picture()).collect();
            let keep: HashSet<String> = keep.into_iter().map(str::to_string).collect();
            self.thumbs.retain(|p, _| keep.contains(p));
        }
    }

    fn paint(&mut self) {
        if !self.up() {
            return;
        }
        self.dirty = false;
        // Out of `self` for the frame, so the pictures can change as they're drawn.
        let Some(surface) = self.surface.take() else { return };
        if let Some(g) = surface.gfx.as_ref() {
            self.draw(g);
            let _ = g.end();
        }
        self.surface = Some(surface);
    }

    fn draw(&mut self, g: &Gfx) {
        let f = self.frame();
        let appear = self.appear.value.clamp(0.0, 1.0);
        let peek = self.peek.value.clamp(0.0, 1.0);
        // A full preview plays on the wallpaper layer: the cards make way.
        let on = appear.min(self.cards_in.value.clamp(0.0, 1.0)) * (1.0 - peek) * (1.0 - self.away.value.clamp(0.0, 1.0));
        match self.stage.draw(g, on) {
            Ok(()) => {
                self.draw_failed = false;
                g.begin_over();
            }
            Err(e) => {
                if !self.draw_failed {
                    crate::log::warn(format!("the wallpaper picker's cards: {e}"));
                    self.draw_failed = true;
                }
                // A device that failed isn't kept for the next open.
                self.kept = None;
                g.begin();
            }
        }
        if on > 0.003 {
            self.draw_empty(g, &f, on);
            self.draw_screens(g, on);
            self.draw_menu(g, on);
            self.draw_page(g, on);
            self.draw_dragged(g, on);
        }
    }

    /// No cards: what to do, in the middle.
    fn draw_empty(&self, g: &Gfx, f: &Frame, on: f32) {
        if !self.pick.shown().is_empty() || !self.listed {
            return;
        }
        let words = if self.pick.items().is_empty() { "No pictures yet: press F2 to choose a folder" } else { "Nothing matches" };
        let w = (g.width_of(words, &g.fonts.title) + 56.0).min(f.w - 40.0);
        let r = rect((f.w - w) * 0.5, f.h * 0.5 - 26.0, w, 52.0);
        g.fill_round(r, 26.0, BOX, 0.62 * on);
        g.center(words, &g.fonts.title, r, PILL_INK, 0.9 * on);
    }

    /// While a card is dragged: the screens it can go to, the one under it lit.
    fn draw_screens(&self, g: &Gfx, on: f32) {
        if !self.map_shown() {
            return;
        }
        let under = self.pointer.and_then(|p| layout::hit_rect(&self.monitors, p.0, p.1));
        for (n, &(x, y, w, h)) in self.monitors.iter().enumerate() {
            let r = rect(x, y, w, h);
            let lit = under == Some(n);
            g.fill_round(r, 4.0, if lit { self.primary } else { BOX }, if lit { 1.0 } else { 0.8 } * on);
            g.stroke_round(r, 4.0, if lit { self.primary } else { PILL_INK }, if lit { 0.95 } else { 0.3 } * on, 1.5);
            g.center(&(n + 1).to_string(), &g.fonts.small, rect(x + 6.0, y + 4.0, 28.0, 22.0), if lit { ON_PRIMARY } else { PILL_INK }, 0.9 * on);
        }
    }

    fn draw_menu(&self, g: &Gfx, on: f32) {
        let Some(m) = self.pick.menu() else { return };
        let lines = self.menu_rects();
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else { return };
        let box_r = rect(first.0, first.1 - 8.0, first.2, last.1 + last.3 - first.1 + 16.0);
        g.fill_round(rect(box_r.left + 3.0, box_r.top + 6.0, first.2, box_r.bottom - box_r.top), 12.0, 0x000000, 0.3 * on);
        g.fill_round(box_r, 12.0, BOX, 0.97 * on);
        g.stroke_round(box_r, 12.0, PILL_INK, 0.14 * on, 1.0);
        let many = self.screens.len() > 1;
        for (i, (entry, r)) in m.entries.iter().zip(&lines).enumerate() {
            let words = match entry {
                Entry::SetAll if many => "Set on all screens".to_string(),
                Entry::SetAll => "Set as wallpaper".to_string(),
                Entry::SetOn(n) => format!("Set on screen {}", n + 1),
                Entry::Favourite(true) => "Add to favourites".to_string(),
                Entry::Favourite(false) => "Remove from favourites".to_string(),
                Entry::Tick(true) => "Add to rotation".to_string(),
                Entry::Tick(false) => "Take out of rotation".to_string(),
                Entry::ShowInFolder => "Show in folder".to_string(),
                Entry::AddTo(s, add) => {
                    let name = self.pick.sets().get(usize::from(*s)).map_or_else(|| "the set".to_string(), |s| short(&s.name, 20));
                    if *add { format!("Add to {name}") } else { format!("Take out of {name}") }
                }
                Entry::Hide(true) => "Never show again".to_string(),
                Entry::Hide(false) => "Show again".to_string(),
                Entry::Folder => "Choose a folder\u{2026}".to_string(),
            };
            let line = rect(r.0 + 6.0, r.1 + 2.0, r.2 - 12.0, r.3 - 4.0);
            if i == m.at {
                g.fill_round(line, 8.0, self.primary, on);
            }
            g.left(&words, &g.fonts.label, rect(line.left + 14.0, line.top, line.right - line.left - 20.0, r.3 - 4.0), if i == m.at { ON_PRIMARY } else { PILL_INK }, on);
        }
    }

    /// A card being dragged, under the pointer.
    fn draw_dragged(&mut self, g: &Gfx, on: f32) {
        let (Some(item), Some(p)) = (self.dragging, self.pointer) else { return };
        let aspect = self.frame().aspect.max(0.1);
        let primary = self.primary;
        let Some(shows) = self.pick.items().get(item).map(|i| i.picture().to_string()) else { return };
        let Some(pic) = self.thumbs.get_mut(&shows).and_then(Option::as_mut) else { return };
        let (aw, ah) = (pic.art.width as f32, pic.art.height as f32);
        let Some(b) = pic.bitmap(g) else { return };
        // Below and left of the pointer, so the screen it's over shows.
        let (w, h) = (128.0, 128.0 / aspect);
        let dest = rect(p.0 - w - 10.0, p.1 + 14.0, w, h);
        g.fill_round(rect(dest.left + 4.0, dest.top + 8.0, w, h), 8.0, 0x000000, 0.3 * on);
        g.draw_tilted(&b, dest, Some(crop(aw, ah, aspect)), 0.88 * on, Mat::identity());
        g.stroke_round(dest, 6.0, primary, on, 2.0);
    }
}

/// The fade in and out: skwd-wall's 250 ms, critically damped (ω = 6.64/T).
fn fade_spring(at: f32) -> Spring {
    super::engine::anim::unit_ms(at, FADE_MS)
}

/// The primary colour from a key colour (0xRRGGBB): its hue, saturated
/// enough to read and light (as Material's dark-scheme primary is, about
/// tone 80), so it shows on any picture. None known: a light grey.
pub(crate) fn primary_of(key: Option<u32>) -> u32 {
    let Some(key) = key else { return 0xD8DCE4 };
    let (r, g, b) = (((key >> 16) & 0xFF) as f32 / 255.0, ((key >> 8) & 0xFF) as f32 / 255.0, (key & 0xFF) as f32 / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    let l = (hi + lo) * 0.5;
    let s = if d < 1e-4 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-4) };
    let h = if d < 1e-4 {
        0.0
    } else if hi == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    // A grey stays a grey; any colour gets at least some saturation.
    let s = if s < 0.06 { 0.0 } else { s.clamp(0.45, 0.85) };
    let l = 0.78;
    let c = (1.0 - (2.0 * l - 1.0f32).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    let byte = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

/// The same picture chosen again within a second (a second Enter, the
/// knob pressed twice): not set again.
fn once_more(last: Option<&(String, Instant)>, path: &str, now: Instant) -> bool {
    last.is_some_and(|(p, at)| p.eq_ignore_ascii_case(path) && now.saturating_duration_since(*at) < Duration::from_secs(1))
}

/// The one of `windows` that's lowest, of those shown.
fn lowest(windows: &[HWND]) -> Option<HWND> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible};
    struct Find<'a> {
        ours: &'a [HWND],
        last: Option<HWND>,
    }
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> windows::core::BOOL {
        // SAFETY: `l` is the `Find` passed below, alive for the call.
        let f = unsafe { &mut *(l.0 as *mut Find<'_>) };
        // SAFETY: a plain query.
        if f.ours.contains(&w) && unsafe { IsWindowVisible(w) }.as_bool() {
            f.last = Some(w);
        }
        true.into()
    }
    let mut f = Find { ours: windows, last: None };
    // SAFETY: from the top down; the callback only writes `f`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut f as *mut Find<'_> as isize)) };
    f.last
}

/// Whether the desktop itself is in front: nothing of yours over it is in use.
fn desktop_in_front() -> bool {
    // SAFETY: a plain query.
    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    front.0.is_null() || ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&nightsky_win::focus::class(front.0 as isize).as_str())
}

/// Makes `owner` own `w` (a top-level window's owner keeps it right above).
fn own_by(w: HWND, owner: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};
    // SAFETY: both are this thread's own windows.
    unsafe { SetWindowLongPtrW(w, GWLP_HWNDPARENT, owner.0 as isize) };
}

/// The window in front as the picker opens, if it should get the keyboard
/// back: not the desktop, not the picker, not one of Project Night Sky's own tool
/// windows (the wheel or the island it was opened from).
fn front_to_return(picker: isize) -> Option<Back> {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW};
    // SAFETY: plain queries.
    unsafe {
        let front = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(front, Some(&mut pid));
        let tool = (GetWindowLongPtrW(front, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW.0 != 0;
        let class = nightsky_win::focus::class(front.0 as isize);
        let back = (!front.0.is_null() && front.0 as isize != picker && worth_returning(&class, pid == GetCurrentProcessId(), tool)).then(|| Back { hwnd: front.0 as isize, shown: IsWindowVisible(front).as_bool() });
        crate::log::info(match back {
            Some(b) => format!("wallpaper picker: opening; the keyboard goes back to {:#x} ({class}, shown {})", b.hwnd, b.shown),
            None => format!("wallpaper picker: opening; nothing to give the keyboard back to (in front: {:#x} {class:?})", front.0 as isize),
        });
        back
    }
}

/// What's in front 0, 50 and 200 ms after the picker closes, in the log:
/// looked at from a thread of its own, so the island never waits for it.
fn log_front_after_closing() {
    let _ = std::thread::Builder::new().name("picker focus log".into()).spawn(|| {
        let mut seen = Vec::new();
        let start = Instant::now();
        for at in [0u64, 50, 200] {
            std::thread::sleep(Duration::from_millis(at).saturating_sub(start.elapsed()));
            // SAFETY: a plain query.
            let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            seen.push(format!("{at} ms {:#x} {}", front.0 as isize, nightsky_win::focus::class(front.0 as isize)));
        }
        crate::log::info(format!("wallpaper picker: in front after closing: {}", seen.join(", ")));
    });
}

/// The closed picker's window was given the keyboard (a dialog of its own
/// closing gives it to its owner, hidden or not; so may a late switch): it
/// passes it on, so it never stays in a window you can't see. Not from
/// here, in the middle of Windows' switch: measured, a switch away asked
/// 1 ms into it left the picker's thread holding it as its active window,
/// with no word that it had gone, and the next opening never got the
/// keyboard. [`WallPick::turn`] asks once the switch is done.
pub(crate) fn closed_but_in_front() {
    if PASS_ON.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        GIVEN.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Passes the keyboard on from the closed picker, if it still has it.
fn pass_on(picker: HWND) {
    let to = PASS_ON.load(std::sync::atomic::Ordering::Relaxed);
    if to == 0 {
        return;
    }
    let picker = picker.0 as isize;
    let _ = std::thread::Builder::new().name("picker pass-on".into()).spawn(move || {
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetShellWindow, SetForegroundWindow};
        // SAFETY: plain queries, and a switch asked for, not waited on.
        unsafe {
            if GetForegroundWindow().0 as isize != picker {
                return;
            }
            let back = Back { hwnd: to, shown: PASS_SHOWN.load(std::sync::atomic::Ordering::Relaxed) };
            let app = (to != -1 && still_there(back)).then_some(HWND(to as *mut _));
            let w = app.unwrap_or_else(|| GetShellWindow());
            let asked = SetForegroundWindow(w).as_bool();
            crate::log::info(format!("wallpaper picker: closed but given the keyboard; passed on to {:#x} ({}): {asked}", w.0 as isize, nightsky_win::focus::class(w.0 as isize)));
        }
    });
}

/// Cancels the picker's own dialogs, as their Cancel button does, and waits
/// (at most 2 s) until they're gone. On a thread of its own.
fn cancel_dialogs(dialogs: &[isize]) -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, WM_COMMAND};
    let until = Instant::now() + Duration::from_secs(2);
    let mut next = Instant::now();
    loop {
        // SAFETY: plain queries on handles that may be gone.
        let up: Vec<HWND> = dialogs.iter().map(|&d| HWND(d as *mut _)).filter(|&d| unsafe { IsWindow(Some(d)) }.as_bool()).collect();
        if up.is_empty() {
            return true;
        }
        let now = Instant::now();
        if now >= until {
            return false;
        }
        if now >= next {
            for d in up {
                // SAFETY: posted, not waited on; 2 is IDCANCEL.
                let _ = unsafe { PostMessageW(Some(d), WM_COMMAND, WPARAM(2), LPARAM(0)) };
            }
            next = now + Duration::from_millis(250);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether a window in front as the picker opens gets the keyboard back.
fn worth_returning(class: &str, ours: bool, tool: bool) -> bool {
    !["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class) && !class.starts_with("NightSky-wallpick") && !(ours && tool)
}

/// Still a window, not hidden since the picker opened (an app gone to the
/// tray, say; one never shown keeps the keyboard it had), and answering.
fn still_there(b: Back) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};
    let h = HWND(b.hwnd as *mut _);
    // SAFETY: plain queries on a handle that may be gone.
    let there = unsafe { IsWindow(Some(h)).as_bool() && (IsWindowVisible(h).as_bool() || !b.shown) };
    there && !nightsky_win::window::hung(h)
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
