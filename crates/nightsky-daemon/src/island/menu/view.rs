//! The menu on screen: a window for each card, what's drawn on them, and what
//! the keys, the pointer and the dial do.
//!
//! The first card's window takes the keyboard, as a menu does, and gives it
//! back as it closes. It holds the pointer's capture while it's open, so a
//! click on the dock or the island (windows that never take the keyboard) is
//! heard here too and closes it; a click on any other program takes the
//! keyboard away, which closes it as well. Nothing here runs while it's
//! closed, and while it's open only what moves is drawn.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use nightsky_theme::Theme;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};

use super::super::gfx::{Bitmaps, Gfx, rect};
use super::super::mass::Class;
use super::super::motion;
use super::super::nav::Nav;
use super::super::spring::Spring;
use super::super::start::module::{Stance, Tier};
use super::super::start::place::Rect;
use super::super::start::style::{Type, fit, words};
use super::super::start::tier::kit;
use super::super::surface::{Surface, hide_window, show_window};
use super::super::windows::{decode, start_styles};
use super::model::{Did, Icon, Line, Mark, Model};
use super::uia::{self, Event, Shared, Snapshot, Spot, What};
use super::crescent::{Crescent, On};
use super::{Ask, DROP_DEEPER, Hand, MenuSaid, MenuShow, Round, place};

/// The card's words, and the keys that do the same.
const FACE: Type = Type::ui(14.0);
const HINT: Type = Type::ui(12.0);
/// Room round a card in its window, for its shadow.
const ROOM: f32 = 10.0;
/// The pictures' column, the arrow's, and the gaps beside the words.
const PICTURE_W: f32 = 26.0;
const ARROW_W: f32 = 18.0;
const SIDE: f32 = 10.0;
const GAP: f32 = 24.0;
/// How long the pointer rests on a line before what's behind it opens: a hand
/// going past is quicker.
const REST: Duration = Duration::from_millis(100);
/// How long it rests on another line before what's open beside closes, where
/// that may be on the way there.
const PAST: Duration = Duration::from_millis(200);
/// The same on the crescent, for as long as it's seen to go to the list:
/// anywhere else, the option it's on lights at once.
const AIM: Duration = Duration::from_millis(120);
/// Which way it's going is told from where it was this long ago.
const TRAIL: Duration = Duration::from_millis(80);
/// What never rests (a theme's weather) is drawn at every refresh for this
/// long after something last happened, and then half as often.
const LIVELY: f32 = 10.0;
/// How long an option to be careful with has been lit before letting go takes
/// it: a flick goes through in less.
const SURE: Duration = Duration::from_millis(250);
/// How long the closed menu keeps its graphics, for the next one.
const KEEP: Duration = Duration::from_secs(45);
/// While the keyboard couldn't be had, how often a click elsewhere is looked for.
const WATCH: Duration = Duration::from_millis(30);
/// How often it looks where Explorer's own menu is, standing in for one.
const MIRROR: Duration = Duration::from_millis(25);
/// The longest a choice waits for the keyboard to be back where it was.
const BACK_WAIT: Duration = Duration::from_millis(300);

/// What reached the menu's windows, in screen pixels, kept until its next turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum In {
    Move(i32, i32),
    Down(i32, i32),
    Right(i32, i32),
    Up(i32, i32),
    Wheel(i32, i32, i16),
    Key(u16),
    Char(char),
    /// Alt by itself, or what asks a window to close.
    Leave,
    Active,
    Inactive,
}

thread_local! {
    static INPUT: RefCell<Vec<In>> = const { RefCell::new(Vec::new()) };
    static HIGH: Cell<Option<u16>> = const { Cell::new(None) };
    /// What the window that has the keyboard answers screen readers with.
    static READER: RefCell<Option<Arc<Shared>>> = const { RefCell::new(None) };
}

fn push(input: In) {
    // A window can still hear things as its thread ends, with nobody left to tell.
    let _ = INPUT.try_with(|q| {
        let mut q = q.borrow_mut();
        // Only where it is now matters: a run of moves is one.
        if matches!((q.last(), input), (Some(In::Move(..)), In::Move(..))) {
            q.pop();
        }
        q.push(input);
    });
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F4, VK_F10, VK_MENU};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let raw = ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    let on_screen = || {
        let mut p = POINT { x: raw.0, y: raw.1 };
        // SAFETY: our own window and a local point.
        let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p) };
        (p.x, p.y)
    };
    match msg {
        WM_MOUSEMOVE => {
            let (x, y) = on_screen();
            push(In::Move(x, y));
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let (x, y) = on_screen();
            push(if msg == WM_RBUTTONDOWN { In::Right(x, y) } else { In::Down(x, y) });
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let (x, y) = on_screen();
            push(In::Up(x, y));
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            // The wheel says where on the screen already.
            push(In::Wheel(raw.0, raw.1, (wparam.0 >> 16) as u16 as i16));
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ACTIVATE => push(if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE { In::Inactive } else { In::Active }),
        WM_CLOSE => {
            push(In::Leave);
            return LRESULT(0);
        }
        // It's made for the scale of the screen it opens on.
        WM_DPICHANGED => return LRESULT(0),
        WM_CHAR => {
            if let Some(c) = decode(wparam.0 as u16, &HIGH) {
                push(In::Char(c));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => push(In::Key(wparam.0 as u16)),
        // Alt and F10 leave a menu, as they do Windows' own; Alt+F4 closes it
        // and not the window it was opened over.
        WM_SYSKEYDOWN if [VK_MENU.0, VK_F10.0, VK_F4.0].contains(&(wparam.0 as u16)) => {
            push(In::Leave);
            return LRESULT(0);
        }
        WM_SYSCHAR | WM_CONTEXTMENU => return LRESULT(0),
        WM_GETOBJECT => {
            let shared = READER.try_with(|r| r.borrow().clone()).ok().flatten();
            if let Some(answer) = shared.and_then(|s| uia::answer(&s, hwnd, wparam, lparam)) {
                return answer;
            }
        }
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A card's window: the first is able to take the keyboard, the rest never do.
fn card_window(first: bool) -> windows::core::Result<HWND> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, IDC_ARROW, LoadCursorW, LWA_ALPHA, RegisterClassW, SetLayeredWindowAttributes, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE};
    let (ex, style) = start_styles();
    // Only a layered window lets the pointer through to other programs, which
    // it does while it fades.
    let ex = ex | WS_EX_LAYERED;
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = windows::core::w!("NightSky-menu");
        let wc = WNDCLASSW { lpfnWndProc: Some(menu_proc), hInstance: instance.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        let ex = if first { ex } else { ex | WS_EX_NOACTIVATE };
        let hwnd = CreateWindowExW(ex, class, windows::core::w!("Project Night Sky menu"), style, 0, 0, 1, 1, None, None, Some(instance.into()), None)?;
        let _ = SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA);
        Ok(hwnd)
    }
}

/// The work area of the screen at a point, in pixels, and its scale.
pub(in crate::island) fn screen_at(x: i32, y: i32) -> Option<(RECT, f32)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    // SAFETY: monitor queries with initialised out structs.
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut info).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some((info.rcWork, dx.max(96) as f32 / 96.0))
    }
}

pub(in crate::island) fn cursor() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: fills a local point.
    unsafe { GetCursorPos(&mut p) }.ok().map(|()| (p.x, p.y))
}

/// One open card.
struct Card {
    /// Where it stands, in DIPs on its screen's work area.
    at: Rect,
    scroll: f32,
    /// Its lines' words and keys, cut to fit.
    words: Vec<(String, String)>,
    /// Whether its lines leave room for pictures.
    pictures: bool,
    /// It grows upwards, from its foot.
    up: bool,
    open: Spring,
    /// Where the highlight is down the card's lines, and how strongly it shows.
    lit: Spring,
    glow: Spring,
}

impl Card {
    fn new() -> Self {
        let mut open = Spring::mass(if motion::calm() { 1.0 } else { 0.0 }, Class::Medium);
        open.to(1.0);
        Self { at: Rect::default(), scroll: 0.0, words: Vec::new(), pictures: false, up: false, open, lit: Spring::mass(0.0, Class::Light), glow: Spring::mass(0.0, Class::Light) }
    }

    fn settled(&self) -> bool {
        self.open.settled() && self.lit.settled() && self.glow.settled()
    }
}

/// Why the menu closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leave {
    /// The keyboard goes back where it was.
    Back,
    /// You went to another window: it stays there.
    Elsewhere,
}

type Say = Arc<dyn Fn(MenuSaid) + Send + Sync>;

pub(in crate::island) struct Menu {
    say: Say,
    theme: Arc<Theme>,
    /// The cards' windows, made as they're first needed and kept.
    windows: Vec<Surface>,
    bitmaps: Bitmaps<usize>,
    reader: Arc<Shared>,
    open: bool,
    id: u32,
    title: String,
    lets_forward: u32,
    model: Model,
    cards: Vec<Card>,
    /// Instead of cards: the crescent, and how it was opened.
    ring: Option<Crescent>,
    round: Round,
    /// Explorer's own menus it stands in for, the one behind the last line
    /// last, and the line that one was last on.
    drops: Vec<isize>,
    /// The option last lit by the pointer, and since when.
    lit: (usize, Instant),
    theirs: Option<usize>,
    /// The line of theirs ours was on when they last agreed.
    mine: Option<usize>,
    /// The work area it's on (pixels) and its scale.
    area: RECT,
    scale: f32,
    /// Where it was opened, in DIPs on that work area.
    at: (f32, f32),
    /// Goes up with each one opened.
    turn: u32,
    /// How much of it is left to see.
    fade: Spring,
    dirty: bool,
    /// How long since it was drawn, while only what never rests moves.
    waited: f32,
    /// How long since anything else did.
    alone: f32,
    /// Where the pointer was lately, in DIPs on the work area.
    trail: Vec<(Instant, (f32, f32))>,
    private: bool,
    /// The window in front as it opened.
    before: isize,
    active: bool,
    /// What came of asking for the keyboard: 0 not known yet, 1 had, 2 refused.
    took: Arc<AtomicU8>,
    /// Where the pointer was as it opened: until it moves, it points at nothing.
    still: Option<(i32, i32)>,
    /// The button went down on one of the cards.
    pressed: bool,
    /// The line the pointer rests on, and when that counts.
    rest: Option<(usize, usize, Instant)>,
    watched: Option<Instant>,
    /// When the graphics of a closed menu go.
    drop_at: Option<Instant>,
}

impl Menu {
    pub(in crate::island) fn new(say: impl Fn(MenuSaid) + Send + Sync + 'static, theme: Arc<Theme>) -> Self {
        Self {
            say: Arc::new(say),
            theme,
            windows: Vec::new(),
            bitmaps: Bitmaps::new(256),
            reader: Arc::default(),
            open: false,
            id: 0,
            title: String::new(),
            lets_forward: 0,
            model: Model::default(),
            cards: Vec::new(),
            ring: None,
            round: Round::default(),
            drops: Vec::new(),
            lit: (0, Instant::now()),
            theirs: None,
            mine: None,
            area: RECT::default(),
            scale: 1.0,
            at: (0.0, 0.0),
            turn: 0,
            fade: Spring::mass_both(0.0, Class::Light, Class::HeavyClose),
            dirty: false,
            waited: 0.0,
            alone: 0.0,
            trail: Vec::new(),
            private: false,
            before: 0,
            active: false,
            took: Arc::default(),
            still: None,
            pressed: false,
            rest: None,
            watched: None,
            drop_at: None,
        }
    }

    pub(in crate::island) fn is_open(&self) -> bool {
        self.open
    }

    pub(in crate::island) fn hwnds(&self) -> impl Iterator<Item = HWND> + '_ {
        self.windows.iter().filter_map(|w| w.hwnd)
    }

    pub(in crate::island) fn set_theme(&mut self, theme: &Arc<Theme>) {
        self.theme = theme.clone();
        for w in &mut self.windows {
            w.set_theme(theme);
        }
        if let Some(r) = &mut self.ring {
            r.forget(theme.menu_form);
        }
        self.dirty |= self.open;
    }

    /// `private`: kept out of screen sharing, as the setting says.
    pub(in crate::island) fn show(&mut self, show: MenuShow, private: bool) {
        self.private = private;
        match show {
            MenuShow::Open(ask) => self.open(*ask),
            MenuShow::Icon { id, line, art } if self.open && id == self.id => {
                if self.model.set_icon(line, art) {
                    if self.ring.is_some() {
                        return self.changed();
                    }
                    for card in 0..self.cards.len() {
                        // The first picture on a card makes room for them all.
                        if self.cards[card].pictures != pictures(self.model.lines(card)) {
                            self.arrange(card);
                            self.put_up(card);
                        }
                    }
                    self.dirty = true;
                }
            }
            MenuShow::Put { id, line } if self.open && id == self.id => {
                self.model.put_line(*line);
                self.changed();
            }
            MenuShow::Icon { .. } | MenuShow::Put { .. } => {}
            MenuShow::Hand(hand) => self.hand(hand),
            MenuShow::Deeper(menu) if self.open && !self.drops.is_empty() => {
                let card = self.drops.len() - 1;
                self.drops.push(menu);
                (self.theirs, self.mine) = (None, None);
                let did = self.model.open(card, false);
                self.happens(did, false);
            }
            MenuShow::Deeper(_) => {}
            MenuShow::Close => self.close(Leave::Back, None),
        }
    }

    fn open(&mut self, ask: Ask) {
        let began = Instant::now();
        if !ask.claim.take() {
            return;
        }
        // SAFETY: a plain query.
        let front = unsafe { GetForegroundWindow() };
        let ours = self.hwnds().any(|h| h == front);
        if self.open {
            (self.say)(MenuSaid::Closed(self.id));
        }
        self.take_down();
        if !ours {
            self.before = front.0 as isize;
        }
        self.id = ask.id;
        self.title = ask.title;
        self.lets_forward = ask.lets_forward;
        self.model = Model::new(ask.lines);
        let Some((area, scale)) = screen_at(ask.at.0, ask.at.1).filter(|_| !self.model.lines(0).is_empty()) else {
            (self.say)(MenuSaid::Failed(self.id));
            return;
        };
        self.area = area;
        self.scale = scale;
        self.at = ((ask.at.0 - area.left) as f32 / scale, (ask.at.1 - area.top) as f32 / scale);
        INPUT.with(|q| q.borrow_mut().clear());
        self.active = false;
        self.took = Arc::default();
        self.still = cursor();
        self.pressed = false;
        self.rest = None;
        self.trail.clear();
        self.watched = None;
        self.drop_at = None;
        self.fade.snap(1.0);
        self.turn = self.turn.wrapping_add(1) & 0x7FFF_FFFF;
        self.round = ask.round.unwrap_or_default();
        self.drops = self.round.drop.into_iter().collect();
        (self.theirs, self.mine) = (None, None);
        let up = if ask.round.is_some() { self.add_crescent() } else { self.add_card() };
        let key = if up { self.windows[0].hwnd } else { None };
        let Some(key) = key else {
            crate::log::warn("menu: no window for it");
            self.lose();
            (self.say)(MenuSaid::Failed(self.id));
            return;
        };
        self.open = true;
        self.publish();
        if self.round.drop.is_none() {
            // Explorer's own menu would close if the keyboard left it.
            // SAFETY: our own window, on the thread that made it.
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(key) };
            let took = self.took.clone();
            nightsky_win::focus::take_forward_soon(key.0 as isize, move |ok| took.store(if ok { 1 } else { 2 }, Ordering::Release));
        }
        crate::log::info(format!("menu: open with {} lines, {:.1} ms", self.model.lines(0).len(), began.elapsed().as_secs_f64() * 1000.0));
        uia::tell(&self.reader, Event::Opened);
        (self.say)(MenuSaid::Opened(self.id));
    }

    /// Has a window for this card, made the first time.
    fn window_for(&mut self, card: usize) -> bool {
        if self.windows.len() <= card {
            match card_window(card == 0) {
                Ok(h) => {
                    if card == 0 {
                        self.reader.of(h);
                        READER.with(|r| *r.borrow_mut() = Some(self.reader.clone()));
                    }
                    self.windows.push(Surface::new("menu", Some(h)));
                }
                Err(e) => {
                    crate::log::warn(format!("the menu's window: {e}"));
                    return false;
                }
            }
        }
        // Words are measured on its graphics, and then it has its size.
        self.windows[card].open(64, 64, self.scale, Some(&self.theme));
        true
    }

    /// Opens the crescent: placed, drawn and up. False if it can't be.
    fn add_crescent(&mut self) -> bool {
        if !self.window_for(0) {
            return false;
        }
        let area = ((self.area.right - self.area.left) as f32 / self.scale, (self.area.bottom - self.area.top) as f32 / self.scale);
        self.ring = Some(Crescent::new(self.theme.menu_form, self.model.lines(0).len(), self.at, area));
        let (x, y, w, h) = self.window_at(0);
        if !self.windows[0].fit(w as u32, h as u32, self.scale) {
            return false;
        }
        self.follow();
        if !self.draw_card(0, true) {
            return false;
        }
        self.windows[0].take_pointer(true);
        self.windows[0].shown = true;
        self.raise(0, (x, y, w, h));
        true
    }

    /// The crescent has what the model says, and its window takes the pointer there.
    fn follow(&mut self) {
        let Self { ring: Some(ring), windows, model, .. } = self else { return };
        let Some(g) = windows.first().and_then(|w| w.gfx.as_ref()) else { return };
        ring.follow(g, model);
        let px = |r: Rect| {
            let k = self.scale;
            [r.x * k, r.y * k, r.right() * k, r.bottom() * k].map(|v| v.round() as i32)
        };
        let (round, list) = ring.takes();
        if let Some(hwnd) = windows[0].hwnd {
            use windows::Win32::Graphics::Gdi::{CombineRgn, CreateEllipticRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
            let (c, l) = (px(round), list.map(px));
            // SAFETY: regions of our own; Windows owns the whole once it's set.
            unsafe {
                let whole = CreateEllipticRgn(c[0], c[1], c[2], c[3]);
                if let Some(l) = l {
                    let beside = CreateRectRgn(l[0], l[1], l[2], l[3]);
                    CombineRgn(Some(whole), Some(whole), Some(beside), RGN_OR);
                    let _ = DeleteObject(beside.into());
                }
                let _ = SetWindowRgn(hwnd, Some(whole), false);
            }
        }
    }

    /// Opens the next card's window: placed, drawn and up. False if it can't be.
    fn add_card(&mut self) -> bool {
        let card = self.cards.len();
        if !self.window_for(card) {
            return false;
        }
        if card == 0
            && let Some(hwnd) = self.windows[0].hwnd
        {
            // A crescent may have had it before.
            // SAFETY: our own window, whole again.
            unsafe { windows::Win32::Graphics::Gdi::SetWindowRgn(hwnd, None, false) };
            self.windows[0].take_pointer(true);
        }
        self.cards.push(Card::new());
        self.arrange(card);
        if !self.put_up(card) {
            self.cards.pop();
            return false;
        }
        true
    }

    /// Works out where a card stands and what its lines say there.
    fn arrange(&mut self, card: usize) {
        let Some(g) = self.windows.get(card).and_then(|w| w.gfx.as_ref()) else { return };
        let lines = self.model.lines(card);
        let area = ((self.area.right - self.area.left) as f32 / self.scale, (self.area.bottom - self.area.top) as f32 / self.scale);
        let with_pictures = pictures(lines);
        let left = SIDE + if with_pictures { PICTURE_W } else { 0.0 };
        let wide = |words: &str, face: Type| if words.is_empty() { 0.0 } else { face.format(g).map_or(0.0, |f| g.width_of(words, &f).ceil()) };
        let hint_w = |l: &Line| if l.hint.is_empty() { 0.0 } else { GAP + wide(&l.hint, HINT) };
        let arrow = |l: &Line| if l.sub.is_some() { ARROW_W } else { 0.0 };
        let want = lines.iter().map(|l| left + wide(&l.label, FACE) + hint_w(l) + arrow(l) + SIDE).fold(0.0, f32::max) + 2.0 * place::PAD + 2.0;
        let w = want.clamp(place::NARROW, place::WIDE).min(area.0 - 16.0);
        let h = place::card_h(lines, area.1);
        let at = if card == 0 {
            place::first(self.at, w, h, area)
        } else {
            let from = &self.cards[card - 1];
            let row = self.model.highlight(card - 1).and_then(|i| place::rows(self.model.lines(card - 1), from.at, from.scroll).get(i).copied()).unwrap_or(from.at);
            place::behind(from.at, row, w, h, area)
        };
        let words = lines
            .iter()
            .map(|l| {
                let room = w - 2.0 * place::PAD - left - SIDE - arrow(l) - hint_w(l);
                (fit(g, &l.label, FACE, room), fit(g, &l.hint, HINT, w / 2.0))
            })
            .collect();
        let up = card == 0 && at.bottom() <= self.at.1 + 1.0;
        let most = place::most_scroll(lines, at);
        let c = &mut self.cards[card];
        c.at = at;
        c.up = up;
        c.words = words;
        c.pictures = with_pictures;
        c.scroll = c.scroll.min(most);
    }

    /// Where a card's window goes, in screen pixels.
    fn window_at(&self, card: usize) -> (i32, i32, i32, i32) {
        let k = self.scale;
        let px = |v: f32| (v * k).round() as i32;
        if let Some(ring) = &self.ring {
            let r = ring.window();
            return (self.area.left + px(r.x), self.area.top + px(r.y), px(r.w), px(r.h));
        }
        let r = self.cards[card].at;
        (self.area.left + px(r.x - ROOM), self.area.top + px(r.y - ROOM), ((r.w + 2.0 * ROOM) * k).ceil() as i32, ((r.h + 2.0 * ROOM) * k).ceil() as i32)
    }

    /// Draws a card at its size and shows its window; false if it couldn't be drawn.
    fn put_up(&mut self, card: usize) -> bool {
        let (x, y, w, h) = self.window_at(card);
        if !self.windows[card].fit(w as u32, h as u32, self.scale) || !self.draw_card(card, true) {
            return false;
        }
        self.windows[card].shown = true;
        self.raise(card, (x, y, w, h));
        true
    }

    fn raise(&self, card: usize, (x, y, w, h): (i32, i32, i32, i32)) {
        if let Some(hwnd) = self.windows[card].hwnd {
            use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
            // SAFETY: our own window.
            let _ = unsafe { SetWindowDisplayAffinity(hwnd, if self.private { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) };
            show_window(hwnd, x, y, w, h);
        }
    }

    /// Draws one; `first` before its window goes up, when no frame waits its turn.
    fn draw_card(&mut self, card: usize, first: bool) -> bool {
        let Self { windows, cards, model, bitmaps, fade, ring, title, .. } = self;
        if let (Some(ring), Some(w)) = (ring, windows.first()) {
            let Some(g) = &w.gfx else { return false };
            ring.ready(g, model, bitmaps);
            let frame = |g: &Gfx| ring.paint(g, model, title, bitmaps);
            return match if first { w.draw_hidden(frame) } else { w.draw(frame) } {
                Ok(()) => true,
                Err(e) => {
                    crate::log::warn(format!("menu: a frame was lost: {e}"));
                    false
                }
            };
        }
        let (Some(w), Some(c)) = (windows.get(card), cards.get(card)) else { return false };
        if w.gfx.is_none() {
            return false;
        }
        let (lines, at, a) = (model.lines(card), model.highlight(card), fade.value.clamp(0.0, 1.0));
        let frame = |g: &Gfx| paint(g, c, lines, at, a, bitmaps);
        match if first && !w.shown { w.draw_hidden(frame) } else { w.draw(frame) } {
            Ok(()) => true,
            Err(e) => {
                crate::log::warn(format!("menu: a frame was lost: {e}"));
                false
            }
        }
    }

    fn hide_card(&mut self, card: usize) {
        if let Some(w) = self.windows.get_mut(card).filter(|w| w.shown) {
            w.hwnd.into_iter().for_each(hide_window);
            w.shown = false;
        }
    }

    /// Hides every window at once.
    fn take_down(&mut self) {
        self.open = false;
        self.cards.clear();
        self.ring = None;
        // The first last: it has the keyboard.
        for card in (0..self.windows.len()).rev() {
            self.hide_card(card);
        }
        self.fade.snap(0.0);
        self.dirty = false;
    }

    /// Closes it: the keyboard goes back, and a choice is told once it is.
    fn close(&mut self, how: Leave, chosen: Option<u32>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.rest = None;
        self.drop_at = Some(Instant::now() + KEEP);
        if self.ring.is_some() {
            // It's still seen for a moment, and in nobody's way.
            self.windows.iter_mut().for_each(|w| w.take_pointer(false));
        }
        uia::tell(&self.reader, Event::Closed);
        self.reader.show(Snapshot { turn: self.turn, ..Snapshot::default() });
        // SAFETY: lets go of the capture this thread took.
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
        let (say, id) = (self.say.clone(), self.id);
        let told = move || {
            if let Some(line) = chosen {
                say(MenuSaid::Chosen { id, line });
            }
            say(MenuSaid::Closed(id));
        };
        if chosen.is_some() && self.lets_forward != 0 {
            // While this program has the keyboard it may pass that on: what's
            // chosen may open a window of its own, and it should come in front.
            // SAFETY: a plain call; refused, that window only flashes instead.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(self.lets_forward) };
        }
        if how == Leave::Back && self.before != 0 && self.round.drop.is_none() {
            give_back(self.before, told);
        } else {
            told();
        }
        self.fade.to(0.0);
        if let Some(r) = &mut self.ring {
            r.leave(chosen.is_some());
        }
        self.dirty = true;
        if motion::calm() {
            self.take_down();
        }
    }

    pub(in crate::island) fn close_now(&mut self) {
        self.close(Leave::Back, None);
        self.take_down();
    }

    /// The graphics were lost: everything goes, and the next one starts anew.
    pub(in crate::island) fn lose(&mut self) {
        self.close_now();
        self.windows.iter_mut().for_each(Surface::release);
        self.bitmaps.clear();
    }

    /// Something on show changed: the windows follow the model, it's drawn
    /// again and screen readers have the new one.
    fn changed(&mut self) {
        if self.ring.is_some() {
            self.follow();
            self.dirty = true;
            return self.publish();
        }
        while self.cards.len() > self.model.depth() {
            self.cards.pop();
            self.hide_card(self.cards.len());
        }
        while self.cards.len() < self.model.depth() {
            if !self.add_card() {
                self.model.back();
                break;
            }
        }
        for card in 0..self.cards.len() {
            let Some(i) = self.model.highlight(card) else {
                self.cards[card].glow.to(0.0);
                continue;
            };
            let lines = self.model.lines(card);
            let c = &mut self.cards[card];
            let top: f32 = lines[..i.min(lines.len())].iter().map(place::line_h).sum();
            if c.glow.target == 0.0 || motion::calm() {
                c.lit.snap(top);
            } else if c.lit.target != top {
                c.lit.to(top);
            }
            if c.glow.target != 1.0 {
                c.glow.to(1.0);
            }
        }
        self.dirty = true;
        self.publish();
    }

    /// What a key, a click or a notch came to happens. `to_line`: the line is
    /// scrolled to, as the keys and the dial need; under the pointer the
    /// lines never move.
    fn happens(&mut self, did: Did, to_line: bool) {
        match did {
            Did::Nothing => {}
            Did::Moved | Did::Opened | Did::Shut => {
                if to_line {
                    for card in 0..self.cards.len().min(self.model.depth()) {
                        if let Some(i) = self.model.highlight(card) {
                            let c = &mut self.cards[card];
                            c.scroll = place::scroll_to(self.model.lines(card), c.at, c.scroll, i);
                        }
                    }
                }
                self.changed();
                uia::tell(&self.reader, Event::Moved);
            }
            Did::Chose(line) => self.close(Leave::Back, Some(line)),
            Did::Leave => self.close(Leave::Back, None),
        }
    }

    /// The card and the line at a point on the screen; a card with no line
    /// there is `Some((card, None))`.
    fn hit(&self, x: i32, y: i32) -> Option<(usize, Option<usize>)> {
        let (x, y) = self.dips(x, y);
        (0..self.cards.len()).rev().find_map(|card| {
            let c = &self.cards[card];
            let on = x >= c.at.x && x < c.at.right() && y >= c.at.y && y < c.at.bottom();
            on.then(|| {
                let lines = self.model.lines(card);
                (card, place::line_at(lines, c.at, c.scroll, x, y).filter(|&i| !lines[i].is_separator()))
            })
        })
    }

    /// A point on the screen, in DIPs on the work area.
    fn dips(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.area.left) as f32 / self.scale, (y - self.area.top) as f32 / self.scale)
    }

    /// The pointer over the crescent.
    fn round_pointer(&mut self, x: i32, y: i32, now: Instant) {
        let (dx, dy) = self.dips(x, y);
        let Some(ring) = &mut self.ring else { return };
        let on = ring.on(dx, dy);
        self.trail.retain(|(at, _)| now.saturating_duration_since(*at) < TRAIL);
        let aims = self.trail.first().is_some_and(|(_, from)| ring.aims(*from, (dx, dy)));
        self.trail.push((now, (dx, dy)));
        let last = self.model.depth() - 1;
        if let (On::Option(i), Some((0, was, _)), 0) = (on, self.rest, last)
            && i == was
        {
            return;
        }
        self.rest = None;
        match on {
            On::Option(i) if self.model.highlight(0) != Some(i) => {
                if aims {
                    // A list is open, and this is on the way there.
                    self.rest = Some((0, i, now + AIM));
                    return;
                }
                self.lit = (i, now);
                let did = self.model.point(0, i);
                self.happens(did, false);
                self.rest = self.model.lines(0).get(i).is_some_and(|l| l.sub.is_some() && !l.off).then_some((0, i, now + REST));
            }
            On::Line(i) => {
                let did = self.model.point(last, i);
                self.happens(did, false);
            }
            On::Option(_) if last > 0 => {
                let did = self.model.unpoint();
                self.happens(did, false);
            }
            On::Option(_) | On::List => {}
            // Of a list only its own line goes: the way there may lead past it.
            On::Middle | On::Nothing => {
                let did = self.model.unpoint();
                self.happens(did, false);
            }
        }
    }

    /// Whatever is under the pointer is chosen; the middle goes back a step.
    fn round_choose(&mut self, x: i32, y: i32) {
        self.rest = None;
        let (dx, dy) = self.dips(x, y);
        let Some(ring) = &mut self.ring else { return };
        ring.moved = true;
        let did = match ring.on(dx, dy) {
            On::Option(i) => {
                let did = if self.model.depth() > 1 && self.model.highlight(0) == Some(i) { Did::Nothing } else { self.model.point(0, i) };
                self.happens(did, false);
                self.enter(0)
            }
            On::Line(i) => {
                let card = self.model.depth() - 1;
                let did = self.model.point(card, i);
                self.happens(did, false);
                self.enter(card)
            }
            On::Middle => self.model.back(),
            On::List | On::Nothing => Did::Nothing,
        };
        self.happens(did, false);
    }

    /// Opens what's behind the highlighted line, or runs it.
    fn enter(&mut self, card: usize) -> Did {
        let behind = self.model.highlight(card).and_then(|i| self.model.lines(card).get(i)).is_some_and(|l| l.sub.is_some());
        if behind { self.model.open(card, false) } else { self.model.choose() }
    }

    /// The option is one to be careful with, and hardly lit yet, or not at all:
    /// with a list open, the way past one doesn't light it.
    fn careless(&self, i: usize, now: Instant) -> bool {
        self.model.lines(0)[i].care && (self.model.highlight(0) != Some(i) || self.lit.0 != i || now.saturating_duration_since(self.lit.1) < SURE)
    }

    /// What the hand did that holds the button it was opened with.
    fn hand(&mut self, hand: Hand) {
        let (Some((x, y)), true) = (cursor(), self.open && self.ring.is_some()) else { return };
        let now = Instant::now();
        match hand {
            Hand::LetGo => {
                let (dx, dy) = self.dips(x, y);
                let went = self.ring.as_ref().is_some_and(|r| r.went(dx, dy));
                if std::mem::take(&mut self.round.held) && went {
                    self.round_pointer(x, y, now);
                    let on = self.ring.as_mut().map(|r| r.on(dx, dy));
                    if !matches!(on, Some(On::Option(i)) if self.careless(i, now)) {
                        self.round_choose(x, y);
                    }
                }
            }
            // As a press of its own is: beside it, it closes.
            Hand::Press => {
                let (dx, dy) = self.dips(x, y);
                if self.ring.as_ref().is_some_and(|r| r.near(dx, dy)) {
                    self.round_choose(x, y);
                } else {
                    self.close(Leave::Back, None);
                }
            }
            Hand::Scroll(far) => self.input(In::Wheel(x, y, far.clamp(-1200, 1200) as i16), now),
        }
    }

    fn pointer(&mut self, x: i32, y: i32, now: Instant) {
        // Windows says it again whenever what's under it changes: that's no
        // move, and doesn't undo what the keys did.
        if self.still.replace((x, y)) == Some((x, y)) {
            return;
        }
        if self.ring.is_some() {
            return self.round_pointer(x, y, now);
        }
        let Some((card, Some(line))) = self.hit(x, y) else { return };
        if self.rest.is_some_and(|(c, l, _)| (c, l) == (card, line)) {
            return;
        }
        self.rest = None;
        if card + 1 < self.cards.len() && self.model.highlight(card) != Some(line) {
            // Something is open beside it, and this may be the way there.
            self.rest = Some((card, line, now + PAST));
            return;
        }
        let did = self.model.point(card, line);
        self.happens(did, false);
        if card + 1 == self.cards.len() && self.model.lines(card).get(line).is_some_and(|l| l.sub.is_some() && !l.off) {
            self.rest = Some((card, line, now + REST));
        }
    }

    /// The pointer stayed on a line: what's behind it opens.
    fn rested(&mut self, card: usize, line: usize, now: Instant) {
        if card == 0 && self.model.highlight(0) != Some(line) {
            self.lit = (line, now);
        }
        let did = self.model.point(card, line);
        self.happens(did, false);
        let did = self.model.open(card, false);
        self.happens(did, false);
    }

    /// Closes what's open behind `card`; true if anything was.
    fn shut_behind(&mut self, card: usize) -> bool {
        let was = self.model.depth();
        while self.model.depth() > card + 1 {
            self.model.back();
        }
        was != self.model.depth()
    }

    fn input(&mut self, input: In, now: Instant) {
        match input {
            // Given the keyboard after it closed: it passes it on.
            In::Active if !self.open => {
                if self.before != 0 {
                    give_back(self.before, || {});
                }
            }
            In::Active => self.active = true,
            In::Inactive if self.open && self.active => {
                self.active = false;
                self.close(Leave::Elsewhere, None);
            }
            In::Inactive => {}
            _ if !self.open => {}
            In::Leave => self.close(Leave::Back, None),
            In::Move(x, y) => self.pointer(x, y, now),
            // A second right click where the first opened it changes nothing.
            In::Right(..) if self.ring.as_ref().is_some_and(|r| !r.moved) => {}
            In::Down(x, y) | In::Right(x, y) => {
                let (dx, dy) = self.dips(x, y);
                self.pressed = self.ring.as_ref().map_or_else(|| self.hit(x, y).is_some(), |r| r.near(dx, dy));
                if !self.pressed {
                    self.close(Leave::Back, None);
                }
            }
            In::Up(x, y) => {
                // The button that opened it may come up over it: that's no choice.
                if !std::mem::take(&mut self.pressed) {
                    return;
                }
                if self.ring.is_some() {
                    return self.round_choose(x, y);
                }
                let Some((card, Some(line))) = self.hit(x, y) else { return };
                self.rest = None;
                let did = self.model.point(card, line);
                self.happens(did, false);
                let did = self.enter(card);
                self.happens(did, false);
            }
            In::Wheel(x, y, delta) if self.ring.is_some() => {
                if self.ring.as_mut().is_some_and(|r| r.scroll(f32::from(delta) / 120.0)) {
                    self.dirty = true;
                    self.round_pointer(x, y, now);
                    self.publish();
                }
            }
            In::Wheel(x, y, delta) => {
                let Some((card, _)) = self.hit(x, y) else { return };
                let most = place::most_scroll(self.model.lines(card), self.cards[card].at);
                if most <= 0.0 {
                    return;
                }
                self.cards[card].scroll = (self.cards[card].scroll - f32::from(delta) / 120.0 * 3.0 * place::LINE_H).clamp(0.0, most);
                // What was open beside it belongs to a line that moved.
                self.shut_behind(card);
                self.changed();
                self.still = None;
                self.pointer(x, y, now);
            }
            In::Key(vk) => self.key(vk),
            In::Char(c) => {
                let did = if c == ' ' && !self.model.typing(now) { self.model.choose() } else { self.model.typed(c, now) };
                self.happens(did, true);
            }
        }
    }

    fn key(&mut self, vk: u16) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        self.rest = None;
        let last = self.model.depth() - 1;
        // The arrow towards the lists opens them, whichever side they're on.
        let vk = match VIRTUAL_KEY(vk) {
            VK_RIGHT if self.turned() => VK_LEFT,
            VK_LEFT if self.turned() => VK_RIGHT,
            vk => vk,
        };
        let did = match vk {
            VK_DOWN => self.model.step(true, true),
            VK_UP => self.model.step(false, true),
            VK_HOME => self.model.end(false),
            VK_END => self.model.end(true),
            VK_RIGHT => self.model.open(last, true),
            VK_LEFT if last > 0 => self.model.back(),
            VK_RETURN => self.model.choose(),
            VK_ESCAPE => self.model.back(),
            VK_F10 | VK_APPS => Did::Leave,
            _ => Did::Nothing,
        };
        self.happens(did, true);
    }

    /// It opened to the left.
    fn turned(&self) -> bool {
        self.ring.as_ref().is_some_and(|r| r.shape.side < 0.0)
    }

    /// The dial: a turn moves the highlight, a press chooses, Back goes back.
    pub(in crate::island) fn nav(&mut self, step: Nav) {
        if !self.open {
            return;
        }
        self.rest = None;
        let did = match step {
            Nav::Turn(right) => self.model.step(right, false),
            Nav::Click => self.model.choose(),
            Nav::Back => self.model.back(),
            Nav::Menu => Did::Leave,
            _ => Did::Nothing,
        };
        self.happens(did, true);
    }

    /// What a screen reader asked for.
    fn asked(&mut self) {
        for ask in self.reader.asked() {
            let Some((&line, before)) = ask.path.split_last().filter(|_| self.open && ask.turn == self.turn) else { continue };
            let card = before.len();
            // Only a line on show: what's behind a closed one isn't there.
            if card >= self.model.depth() || self.model.path().get(..card) != Some(before) {
                continue;
            }
            let did = self.model.point(card, line);
            self.happens(did, true);
            let did = match ask.what {
                What::Highlight => Did::Nothing,
                What::Choose => self.model.choose(),
                What::Expand => self.model.open(card, true),
                What::Collapse if self.shut_behind(card) => Did::Shut,
                What::Collapse => Did::Nothing,
            };
            self.happens(did, true);
        }
    }

    /// What came since the last turn happens.
    pub(in crate::island) fn turn(&mut self, now: Instant) {
        for input in INPUT.with(|q| std::mem::take(&mut *q.borrow_mut())) {
            self.input(input, now);
        }
        if !self.open {
            if self.drop_at.is_some_and(|at| now >= at) {
                self.drop_at = None;
                self.windows.iter_mut().for_each(Surface::release);
                self.bitmaps.clear();
            }
            return;
        }
        self.asked();
        if let Some((card, line, _)) = self.rest.filter(|(.., at)| now >= *at) {
            self.rest = None;
            self.rested(card, line, now);
        }
        if self.unheard() && self.watched.is_none_or(|at| now >= at) {
            self.watched = Some(now + WATCH);
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
            // SAFETY: plain queries.
            let pressed = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 };
            if pressed && self.took.load(Ordering::Acquire) == 2 && cursor().is_some_and(|(x, y)| self.elsewhere(x, y)) {
                self.close(Leave::Elsewhere, None);
            }
        }
        if self.open && !self.drops.is_empty() {
            self.mirror();
        }
    }

    fn elsewhere(&self, x: i32, y: i32) -> bool {
        let (dx, dy) = self.dips(x, y);
        self.ring.as_ref().map_or_else(|| self.hit(x, y).is_none(), |r| !r.near(dx, dy))
    }

    /// The highlight and Explorer's own unseen one stay on the same line, which
    /// has the keyboard. Its lines are numbered by their place there, from one.
    fn mirror(&mut self) {
        use nightsky_win::drop_menu;
        while self.drops.last().is_some_and(|h| !drop_menu::is_open(*h)) {
            self.drops.pop();
            (self.theirs, self.mine) = (None, None);
            if self.model.depth() > self.drops.len().max(1) {
                let did = self.model.back();
                self.happens(did, false);
            }
        }
        let Some(&menu) = self.drops.last() else { return self.close(Leave::Elsewhere, None) };
        let card = self.drops.len() - 1;
        let place = |l: &Line| (l.id as usize % DROP_DEEPER).wrapping_sub(1);
        let ours = |m: &Self, card: usize| m.model.highlight(card).and_then(|i| m.model.lines(card).get(i)).map(place);
        // A list of its that isn't behind our line any more closes.
        for k in 0..card {
            if let Some(here) = ours(self, k).filter(|h| drop_menu::highlighted(self.drops[k]) != Some(*h)) {
                return drop_menu::point(self.drops[k], here);
            }
        }
        let there = drop_menu::highlighted(menu);
        if there != self.theirs {
            self.theirs = there;
            let line = there.and_then(|t| self.model.lines(card).iter().position(|l| !l.is_separator() && place(l) == t));
            match line {
                Some(i) if self.model.highlight(card) != Some(i) => {
                    let did = self.model.point(card, i);
                    self.happens(did, false);
                }
                // On one we haven't got, as Cancel: ours is on none.
                None if there.is_some() && card + 1 == self.model.depth() => {
                    let did = self.model.unpoint();
                    self.happens(did, false);
                }
                _ => {}
            }
            if there.is_some() {
                self.mine = ours(self, card);
            }
            return;
        }
        let here = ours(self, card);
        if here.is_some() && there != here {
            self.theirs = here;
            drop_menu::point(menu, here.unwrap_or_default());
        } else if here.is_none() && there.is_some() && self.mine.is_some() {
            // The pointer left our line: Enter mustn't run it unseen.
            self.theirs = None;
            drop_menu::unpoint(menu);
        }
        self.mine = here;
    }

    /// It hasn't got the keyboard (yet): nothing says a click went elsewhere.
    fn unheard(&self) -> bool {
        self.open && !self.active
    }

    pub(in crate::island) fn moving(&self) -> bool {
        self.dirty || !self.fade.settled() || (!self.open && self.ring.is_some()) || (self.open && (self.cards.iter().any(|c| !c.settled()) || self.ring.as_ref().is_some_and(|r| !r.settled() || r.lively()) || self.bitmaps.fading()))
    }

    /// All that moves is what a theme keeps moving: its weather, or a sweep.
    fn resting(&self) -> bool {
        self.open && !self.dirty && self.fade.settled() && !self.bitmaps.fading() && self.cards.iter().all(Card::settled) && self.ring.as_ref().is_some_and(|r| r.settled() && r.lively())
    }

    /// When it next has something to do by itself.
    pub(in crate::island) fn wake_at(&self) -> Option<Instant> {
        let rest = self.rest.map(|(.., at)| at).filter(|_| self.open);
        let watch = self.unheard().then(|| self.watched.unwrap_or_else(|| Instant::now() + WATCH));
        let mirror = (self.open && !self.drops.is_empty()).then(|| Instant::now() + MIRROR);
        [rest, watch, mirror, self.drop_at.filter(|_| !self.open)].into_iter().flatten().min()
    }

    /// Moves what moves by `dt` seconds and draws it.
    pub(in crate::island) fn step(&mut self, dt: f32) {
        if !self.moving() {
            return;
        }
        self.waited += dt;
        self.alone = if self.resting() { self.alone + dt } else { 0.0 };
        if self.alone > LIVELY && self.waited < 1.0 / 31.0 {
            return;
        }
        let dt = std::mem::take(&mut self.waited).max(dt);
        self.dirty = false;
        self.fade.step(dt);
        for c in &mut self.cards {
            c.open.step(dt);
            c.lit.step(dt);
            c.glow.step(dt);
        }
        if !self.open && self.fade.settled() && self.ring.as_ref().is_none_or(Crescent::gone) {
            self.take_down();
            return;
        }
        if (0..self.cards.len()).any(|card| !self.draw_card(card, false)) {
            self.lose();
        }
        if let Some(r) = &mut self.ring {
            r.step(dt);
            if !self.draw_card(0, false) {
                self.lose();
            }
        }
    }

    /// Leaves screen readers the menu as it shows now.
    fn publish(&self) {
        let spot = |r: Rect| -> Spot {
            let k = f64::from(self.scale);
            [f64::from(self.area.left) + f64::from(r.x) * k, f64::from(self.area.top) + f64::from(r.y) * k, f64::from(r.w) * k, f64::from(r.h) * k]
        };
        let rows = |(i, c): (usize, &Card)| -> Vec<Spot> {
            let on = |r: &Rect| r.bottom() > c.at.y && r.y < c.at.bottom();
            place::rows(self.model.lines(i), c.at, c.scroll).into_iter().map(|r| if on(&r) { spot(r) } else { Spot::default() }).collect()
        };
        let (cards, rows): (Vec<Spot>, Vec<Vec<Spot>>) = match &self.ring {
            Some(r) => r.boxes(&self.model).into_iter().map(|(card, rows)| (spot(card), rows.into_iter().map(|r| if r.w > 0.0 { spot(r) } else { Spot::default() }).collect())).unzip(),
            None => (self.cards.iter().map(|c| spot(c.at)).collect(), self.cards.iter().enumerate().map(rows).collect()),
        };
        let depth = cards.len();
        self.reader.show(Snapshot {
            turn: self.turn,
            open: self.open,
            title: self.title.clone(),
            lines: self.model.lines(0).to_vec(),
            path: self.model.path(),
            depth,
            trail: (0..depth.saturating_sub(1)).filter_map(|c| self.model.highlight(c)).collect(),
            cards,
            rows,
        });
    }
}

/// Gives the keyboard back to the window that had it, and then does `then`.
/// On a thread of its own: the switch waits on that window's program, and a
/// choice waits for it only so long.
pub(in crate::island) fn give_back(to: isize, then: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("menu handover".into()).spawn(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        // SAFETY: a plain query on a handle that may be gone.
        let there = unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(HWND(to as *mut _))) }.as_bool() && !nightsky_win::window::hung(HWND(to as *mut _));
        if there {
            let _ = std::thread::Builder::new().name("menu switch".into()).spawn(move || {
                // SAFETY: asks for the switch; this program has the keyboard, so it may.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(HWND(to as *mut _)) };
                let _ = tx.send(());
            });
            let _ = rx.recv_timeout(BACK_WAIT);
        }
        then();
    });
    if let Err(e) = spawned {
        crate::log::warn(format!("menu: no thread to give the keyboard back on: {e}"));
    }
}

fn pictures(lines: &[Line]) -> bool {
    lines.iter().any(|l| l.icon.is_some() || l.mark != Mark::None)
}

/// Draws a card, its window's corner at the origin, on the theme's own face:
/// the same card Start's menu is.
fn paint(g: &Gfx, c: &Card, lines: &[Line], at: Option<usize>, fade: f32, bitmaps: &mut Bitmaps<usize>) {
    g.begin();
    let tk = &g.theme;
    let kit = kit(tk, Tier::Main, Stance::Forward);
    let open = c.open.value.clamp(0.0, 1.0);
    // It comes out of the point it opened from.
    let h = (c.at.h * (0.4 + 0.6 * open)).round();
    let card = Rect::new(ROOM, if c.up { ROOM + c.at.h - h } else { ROOM }, c.at.w, h);
    let a = fade * (0.35 + 0.65 * open);
    let clear = tk.sees_through(tk.panel_material);
    if let Some(glass) = &g.glass {
        let k = g.scale;
        glass.place(card.x * k, card.y * k, card.w * k, card.h * k, 4.0 * k, if clear { a } else { 0.0 });
    }
    let corners = |dx: f32, dy: f32| [(card.x + dx, card.y + dy), (card.right() + dx, card.y + dy), (card.right() + dx, card.bottom() + dy), (card.x + dx, card.bottom() + dy)];
    g.shadow(&corners(2.0, 4.0), &corners(0.0, 0.0), kit.shadow.rgb, 0.35 * kit.shadow.alpha.min(1.0) * a);
    g.fill_round(rect(card.x, card.y, card.w, card.h), 4.0, tk.screen, if clear { tk.face() } else { 0.97 } * a);
    g.stroke_round(rect(card.x + 0.5, card.y + 0.5, card.w - 1.0, card.h - 1.0), 4.0, kit.rim.1, a, kit.rim.0);
    let inner = rect(card.x + 1.0, card.y + place::PAD, card.w - 2.0, (card.h - 2.0 * place::PAD).max(0.0));
    g.push_clip(inner);
    let whole = Rect::new(ROOM, ROOM, c.at.w, c.at.h);
    let top = whole.y + place::PAD - c.scroll;
    let glow = c.glow.value.clamp(0.0, 1.0);
    if glow > 0.003 {
        let r = rect(whole.x + place::PAD, top + c.lit.value + 1.0, whole.w - 2.0 * place::PAD, place::LINE_H - 2.0);
        if at.and_then(|i| lines.get(i)).is_some_and(|l| l.off) {
            g.stroke_round(r, 3.0, kit.chip.0, a * glow, 1.0);
        } else {
            g.fill_round(r, 3.0, kit.chip.0, kit.chip.2 * a * glow);
        }
    }
    let left = SIDE + if c.pictures { PICTURE_W } else { 0.0 };
    for (i, ((line, r), (label, hint))) in lines.iter().zip(place::rows(lines, whole, c.scroll)).zip(&c.words).enumerate() {
        if r.bottom() < inner.top || r.y > inner.bottom {
            continue;
        }
        if line.is_separator() {
            let y = (r.y + r.h / 2.0).round() + 0.5;
            g.line((r.x + 4.0, y), (r.right() - 4.0, y), tk.line, a, 1.0);
            continue;
        }
        let lit = at == Some(i) && !line.off;
        let alpha = a * if line.off { 0.45 } else { 1.0 };
        let (ink, soft) = if lit { (kit.chip.1, kit.chip.1) } else { (tk.ink, tk.soft) };
        let (cx, cy) = (r.x + SIDE + 8.0, r.y + r.h / 2.0);
        match (line.mark, &line.icon) {
            (Mark::Tick, _) => g.icon("check", cx, cy, 16.0, ink, alpha),
            (Mark::Dot, _) => g.circle(cx, cy, 3.0, ink, alpha),
            (Mark::None, Some(Icon::Named(name))) => g.icon(name, cx, cy, 16.0, soft, alpha),
            (Mark::None, Some(Icon::Art(art))) => {
                if let Some(b) = bitmaps.of(g, art) {
                    super::super::kit::fitted_small(g, &b, art.width, art.height, rect(cx - 8.0, cy - 8.0, 16.0, 16.0), alpha * bitmaps.fade_of(g, art));
                }
            }
            (Mark::None, None) => {}
        }
        let arrow = if line.sub.is_some() { ARROW_W } else { 0.0 };
        let text = Rect::new(r.x + left, r.y, (r.w - left - SIDE - arrow).max(0.0), r.h);
        words(g, label, FACE, text, ink, alpha, DWRITE_TEXT_ALIGNMENT_LEADING);
        if !hint.is_empty() {
            words(g, hint, HINT, text, soft, alpha, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        if line.sub.is_some() {
            g.icon("next_tab", r.right() - SIDE - 2.0, cy, 12.0, soft, alpha);
        }
    }
    if lines.is_empty() {
        // What's behind it is still being read.
        for k in -1..=1 {
            g.circle(whole.x + whole.w / 2.0 + k as f32 * 10.0, whole.y + whole.h / 2.0, 2.0, tk.soft, a);
        }
    }
    g.pop_clip();
}

/// The menu by itself on this thread, for a live test of what's round it.
#[cfg(test)]
pub(crate) struct Stand(Menu);

#[cfg(test)]
impl Stand {
    pub(crate) fn new(theme: &str, say: impl Fn(MenuSaid) + Send + Sync + 'static) -> Self {
        std::mem::forget(crate::island::gfx::dispatcher_queue());
        Self(Menu::new(say, Arc::new(nightsky_theme::resolve_for(theme, &[], nightsky_theme::Mode::Dark).0)))
    }

    pub(crate) fn show(&mut self, show: MenuShow) {
        self.0.show(show, false);
    }

    /// A turn of the island's thread.
    pub(crate) fn turn(&mut self, dt: f32) {
        self.0.turn(Instant::now());
        self.0.step(dt);
    }

    pub(crate) fn open(&self) -> bool {
        self.0.open
    }

    /// Where an option is on screen.
    pub(crate) fn option(&self, name: &str) -> Option<(i32, i32)> {
        let r = self.0.ring.as_ref()?;
        let i = self.0.model.lines(0).iter().position(|l| l.label == name)?;
        let (x, y) = r.shape.at(r.shape.middle(i), r.shape.angle(i));
        let k = self.0.scale;
        Some((self.0.area.left + ((r.centre.0 + x) * k) as i32, self.0.area.top + ((r.centre.1 + y) * k) as i32))
    }

    pub(crate) fn lit(&self) -> Option<String> {
        self.0.model.highlight(0).map(|i| self.0.model.lines(0)[i].label.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::gfx::Offscreen;
    use std::sync::mpsc::{Receiver, channel};

    fn line(id: u32, text: &str, icon: &'static str) -> Line {
        Line::new(id, text).icon(icon)
    }

    /// A menu as Explorer's is, with made-up names.
    fn lines() -> Vec<Line> {
        vec![
            line(1, "Copy path", "link"),
            line(2, "Pin to dock", "dock"),
            line(3, "Set as wallpaper", "wallpaper").off(true),
            Line::separator(),
            Line::new(4, "&Open\tEnter"),
            Line::new(5, "Open with an app that has a very long name which can't possibly fit on one line of a menu"),
            Line::new(6, "Se&nd to").behind(vec![Line::new(7, "Documents"), Line::new(8, "Desktop").tick(true)]),
            Line::separator(),
            Line::new(9, "P&roperties\tAlt+Enter"),
        ]
    }

    fn menu(theme: &str, dark: bool) -> (Menu, Receiver<MenuSaid>) {
        // What its graphics need, as the island's thread has; kept for the thread's life.
        std::mem::forget(crate::island::gfx::dispatcher_queue());
        let (tx, rx) = channel();
        let mode = if dark { nightsky_theme::Mode::Dark } else { nightsky_theme::Mode::Light };
        (Menu::new(move |s| _ = tx.send(s), Arc::new(nightsky_theme::resolve_for(theme, &[], mode).0)), rx)
    }

    /// A crescent as it is once open, on a made-up screen and with no window.
    fn ring(lines: Vec<Line>, at: (f32, f32), round: Round) -> (Menu, Receiver<MenuSaid>) {
        let (mut m, said) = menu("graphite", true);
        m.model = Model::new(lines);
        m.area = RECT { left: 0, top: 0, right: 2048, bottom: 1232 };
        m.at = at;
        m.id = 7;
        m.ring = Some(Crescent::new(m.theme.menu_form, m.model.lines(0).len(), at, (2048.0, 1232.0)));
        (m.round, m.open, m.scale) = (round, true, 1.0);
        (m, said)
    }

    fn file() -> Vec<Line> {
        let list = |n: u32| (0..3).map(|i| Line::new(n + i, "One")).collect::<Vec<_>>();
        vec![line(1, "Open", "open"), line(2, "Open with", "apps").behind(list(20)), line(3, "Cut", "cut"), line(4, "Copy", "copy"), line(5, "Rename", "rename").not_now("One at a time"), line(6, "Apps", "apps").behind(list(60)), line(7, "More", "more").behind(list(70)), line(8, "Delete", "bin").careful()]
    }

    /// Where an option is on the screen.
    fn on(m: &Menu, i: usize) -> (i32, i32) {
        let r = m.ring.as_ref().unwrap();
        let (x, y) = r.shape.at(r.shape.middle(i), r.shape.angle(i));
        ((r.centre.0 + x) as i32, (r.centre.1 + y) as i32)
    }

    fn told(said: &Receiver<MenuSaid>) -> Vec<MenuSaid> {
        said.try_iter().collect()
    }

    #[test]
    fn a_click_on_an_option_of_the_crescent_chooses_it() {
        for at in [(900.0, 600.0), (2040.0, 600.0), (5.0, 1225.0)] {
            let (mut m, said) = ring(file(), at, Round::default());
            let now = Instant::now();
            let (x, y) = on(&m, 3);
            m.input(In::Move(x, y), now);
            assert_eq!(m.model.highlight(0), Some(3), "{at:?}");
            m.input(In::Down(x, y), now);
            m.input(In::Up(x, y), now);
            assert_eq!(told(&said), [MenuSaid::Chosen { id: 7, line: 4 }, MenuSaid::Closed(7)]);
        }
    }

    #[test]
    fn a_second_right_click_where_it_opened_changes_nothing_and_a_click_in_the_middle_closes() {
        let (mut m, said) = ring(file(), (900.0, 600.0), Round::default());
        let now = Instant::now();
        m.input(In::Right(900, 600), now);
        m.input(In::Up(900, 600), now);
        assert!(m.open && m.model.highlight(0).is_none());
        m.input(In::Down(900, 600), now);
        m.input(In::Up(900, 600), now);
        assert_eq!(told(&said), [MenuSaid::Closed(7)]);
    }

    #[test]
    fn greyed_it_says_why_and_a_click_far_off_closes_it() {
        let (mut m, said) = ring(file(), (900.0, 600.0), Round::default());
        let now = Instant::now();
        let (x, y) = on(&m, 4);
        m.input(In::Move(x, y), now);
        m.input(In::Down(x, y), now);
        m.input(In::Up(x, y), now);
        assert!(m.open && m.model.highlight(0) == Some(4) && told(&said).is_empty());
        m.input(In::Down(1700, 200), now);
        assert_eq!(told(&said), [MenuSaid::Closed(7)]);
    }

    /// The test's menu has no window, so its lists are laid out here.
    fn laid(m: &mut Menu, off: &Offscreen) {
        let Menu { ring: Some(ring), model, .. } = m else { return };
        ring.follow(off.gfx(), model);
    }

    /// A hand going straight from one place to another, eight ms a step: what
    /// was lit on the way.
    fn goes(m: &mut Menu, off: &Offscreen, from: (i32, i32), to: (i32, i32), steps: i32, at: &mut Instant) -> Vec<Option<usize>> {
        let mut lit = Vec::new();
        for k in 0..=steps {
            *at += Duration::from_millis(8);
            m.input(In::Move(from.0 + (to.0 - from.0) * k / steps, from.1 + (to.1 - from.1) * k / steps), *at);
            m.turn(*at);
            laid(m, off);
            if lit.last() != Some(&m.model.highlight(0)) {
                lit.push(m.model.highlight(0));
            }
        }
        lit
    }

    /// Its list opens where the pointer rests. On the way there it may cross
    /// other options; going anywhere else, each lights as it's reached.
    #[test]
    fn a_list_opens_by_resting_and_only_the_way_to_it_leaves_other_options_dark() {
        let off = Offscreen::new(64, 64, 1.0).unwrap();
        for place in [(900.0, 600.0), (2040.0, 600.0)] {
            let (mut m, _said) = ring(file(), place, Round::default());
            let mut now = Instant::now();
            let five = on(&m, 5);
            m.input(In::Move(five.0, five.1), now);
            assert_eq!(m.model.depth(), 1);
            now += REST;
            m.turn(now);
            assert_eq!((m.model.depth(), m.model.highlight(0)), (2, Some(5)));
            laid(&mut m, &off);
            // To the list's first line, quickly and slowly.
            let r = m.ring.as_ref().unwrap().boxes(&m.model)[1].1[0];
            let first = ((r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
            for steps in [12, 70] {
                assert_eq!(goes(&mut m, &off, five, first, steps, &mut now), [Some(5)], "{place:?} {steps}: the list stays");
                assert_eq!((m.model.depth(), m.model.highlight(1)), (2, Some(0)));
                goes(&mut m, &off, first, five, steps, &mut now);
                now += REST * 2;
                m.turn(now);
                laid(&mut m, &off);
                assert_eq!((m.model.depth(), m.model.highlight(0)), (2, Some(5)));
            }
            // Round the crescent instead: nothing waits.
            let three = on(&m, 3);
            let four = on(&m, 4);
            assert_eq!(goes(&mut m, &off, five, four, 8, &mut now), [Some(5), Some(4)], "{place:?}");
            assert_eq!(goes(&mut m, &off, four, three, 8, &mut now), [Some(4), Some(3)], "{place:?}");
            assert_eq!(m.model.depth(), 1, "its list went with it");
        }
    }

    /// Stopped on the way there, it's that option that's wanted.
    #[test]
    fn stopping_on_the_way_to_a_list_lights_what_is_there() {
        let (mut m, _said) = ring(file(), (900.0, 600.0), Round::default());
        let mut now = Instant::now();
        let five = on(&m, 5);
        m.input(In::Move(five.0, five.1), now);
        now += REST;
        m.turn(now);
        let off = Offscreen::new(64, 64, 1.0).unwrap();
        laid(&mut m, &off);
        // Up and out, over the one before it.
        let four = on(&m, 4);
        let past = (four.0 + 30, four.1 + 24);
        goes(&mut m, &off, five, past, 10, &mut now);
        now += AIM;
        m.turn(now);
        assert_eq!(m.model.highlight(0), Some(4));
    }

    #[test]
    fn the_arrow_towards_the_lists_opens_them_on_either_side() {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        for (at, to, from) in [((900.0, 600.0), VK_RIGHT, VK_LEFT), ((2040.0, 600.0), VK_LEFT, VK_RIGHT)] {
            let (mut m, said) = ring(file(), at, Round::default());
            m.key(VK_DOWN.0);
            m.key(VK_DOWN.0);
            m.key(to.0);
            assert_eq!((m.model.depth(), m.model.highlight(1)), (2, Some(0)), "{at:?}");
            m.key(from.0);
            assert_eq!(m.model.depth(), 1);
            m.key(to.0);
            m.key(VK_RETURN.0);
            assert_eq!(told(&said), [MenuSaid::Chosen { id: 7, line: 20 }, MenuSaid::Closed(7)]);
        }
    }

    #[test]
    fn a_pointer_that_didnt_move_leaves_what_the_keys_did() {
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_DOWN;
        let (mut m, _said) = ring(file(), (900.0, 600.0), Round::default());
        let now = Instant::now();
        m.input(In::Move(200, 200), now);
        m.key(VK_DOWN.0);
        m.input(In::Move(200, 200), now);
        assert_eq!(m.model.highlight(0), Some(0));
        m.input(In::Move(201, 200), now);
        assert_eq!(m.model.highlight(0), None);
    }

    #[test]
    fn delete_isnt_taken_by_a_flick_nor_by_a_first_glance() {
        let (mut m, _said) = ring(file(), (900.0, 600.0), Round { held: true, drop: None });
        let now = Instant::now();
        let (x, y) = on(&m, 7);
        m.input(In::Move(x, y), now);
        assert!(m.careless(7, now + SURE / 2) && !m.careless(7, now + SURE));
        assert!(!m.careless(3, now), "the others go at once");
        // From an open list it lights at once, and counts from then.
        let (x, y) = on(&m, 6);
        m.input(In::Move(x, y), now + SURE);
        m.turn(now + SURE + REST);
        let later = now + SURE + REST;
        assert_eq!(m.model.depth(), 2);
        let (x, y) = on(&m, 7);
        m.input(In::Move(x, y), later);
        assert_eq!(m.model.highlight(0), Some(7));
        assert!(m.careless(7, later + SURE / 2) && !m.careless(7, later + SURE));
    }

    #[test]
    fn screen_readers_have_each_option_where_it_is() {
        let (m, _said) = ring(file(), (900.0, 600.0), Round::default());
        m.publish();
        let boxes = m.ring.as_ref().unwrap().boxes(&m.model);
        assert_eq!((boxes.len(), boxes[0].1.len()), (1, 8));
        for (i, r) in boxes[0].1.iter().enumerate() {
            let (x, y) = on(&m, i);
            assert!(x as f32 >= r.x && (x as f32) < r.right() && y as f32 >= r.y && (y as f32) < r.bottom());
        }
    }

    /// Draws it to pictures in NIGHTSKY_SHOTS, with nothing put on screen.
    #[test]
    #[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
    fn the_menu_for_a_look() {
        let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for id in nightsky_theme::builtins().iter().map(|p| p.id.clone()) {
            for dark in [true, false] {
                let (mut m, _) = menu(&id, dark);
                m.model = Model::new(lines());
                m.area = RECT { left: 0, top: 0, right: 900, bottom: 700 };
                m.scale = 1.0;
                m.at = (20.0, 20.0);
                // Measured on a window that's never shown.
                let mut s = Surface::new("menu test", Some(card_window(true).unwrap()));
                s.open(64, 64, 1.0, Some(&m.theme));
                assert!(s.gfx.is_some());
                m.windows.push(s);
                m.cards.push(Card::new());
                m.model.point(0, 4);
                m.arrange(0);
                let c = &mut m.cards[0];
                c.open.snap(1.0);
                c.glow.snap(1.0);
                c.lit.snap(place::rows(m.model.lines(0), c.at, 0.0)[4].y - c.at.y - place::PAD);
                let (w, h) = ((c.at.w + 2.0 * ROOM) as u32 * 2, (c.at.h + 2.0 * ROOM) as u32 * 2);
                let mut stage = crate::island::gfx::Offscreen::new(w, h, 2.0).unwrap();
                stage.set_theme(m.theme.clone());
                let mut bitmaps = Bitmaps::new(8);
                let pixels = stage.render(|g| paint(g, &m.cards[0], m.model.lines(0), Some(4), 1.0, &mut bitmaps)).unwrap();
                nightsky_win::image::save_png(&dir.join(format!("menu-{id}-{}.png", if dark { "dark" } else { "light" })), &pixels, w, h).unwrap();
            }
        }
    }

    /// A window of the test's own, in front, for the menu to open over.
    fn own_window() -> HWND {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE};
        // SAFETY: a plain window of a system class, on this thread.
        unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!("Project Night Sky menu test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 200, 200, 700, 500, None, None, None, None) }.unwrap()
    }

    /// Runs the menu as the island's thread does, until `done` or the time is up.
    fn run(m: &mut Menu, ms: u64, mut done: impl FnMut(&mut Menu) -> bool) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage};
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            let mut msg = MSG::default();
            // SAFETY: this thread's own messages.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            m.turn(Instant::now());
            m.step(0.008);
            if done(m) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        false
    }

    fn ask(id: u32, at: (i32, i32)) -> (MenuShow, super::super::Claim) {
        let claim = super::super::Claim::default();
        (MenuShow::Open(Box::new(Ask { id, title: "Test".into(), at, lines: lines(), claim: claim.clone(), lets_forward: 0, round: None })), claim)
    }

    /// What a screen reader finds in it, and a line it chooses; on another
    /// thread, as a reader is.
    fn read(hwnd: isize, choose: &'static str) -> Receiver<Vec<String>> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
        use windows::Win32::UI::Accessibility::*;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // SAFETY: a UI Automation client on a thread of its own.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
                let root = uia.ElementFromHandle(HWND(hwnd as *mut _)).unwrap();
                let mut found = vec![format!("{} {}", root.CurrentControlType().unwrap().0, root.CurrentName().unwrap())];
                let all = root.FindAll(TreeScope_Children, &uia.CreateTrueCondition().unwrap()).unwrap();
                for i in 0..all.Length().unwrap() {
                    let e = all.GetElement(i).unwrap();
                    found.push(format!("{} {}{}", e.CurrentControlType().unwrap().0, e.CurrentName().unwrap(), if e.CurrentIsEnabled().unwrap().as_bool() { "" } else { " (off)" }));
                    if e.CurrentName().unwrap() == choose {
                        e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).unwrap().Invoke().unwrap();
                    }
                }
                let _ = tx.send(found);
            }
        });
        rx
    }

    /// The menu itself, over a window of the test's own: read and chosen from
    /// as a screen reader does, with the keyboard given back after.
    #[test]
    #[ignore = "opens a menu on screen, over a window of its own"]
    fn the_menu_on_screen() {
        use windows::Win32::UI::Accessibility::{UIA_MenuControlTypeId, UIA_MenuItemControlTypeId};
        use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindowVisible};
        // SAFETY: as Project Night Sky does, before any window.
        let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let own = own_window();
        assert!(nightsky_win::focus::bring_forward_now(own.0 as isize), "the test's window is in front");
        let (mut m, said) = menu("graphite", true);
        for round in 1..=3u32 {
            let (show, claim) = ask(round, (400, 400));
            let began = Instant::now();
            m.show(show, false);
            println!("round {round}: open after {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
            assert!(!claim.take(), "the menu took it");
            assert_eq!(said.try_recv().ok(), Some(MenuSaid::Opened(round)));
            assert!(run(&mut m, 1500, |m| m.active), "it has the keyboard");
            let hwnd = m.windows[0].hwnd.unwrap();
            // SAFETY: a plain query.
            assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
            let reader = read(hwnd.0 as isize, "Pin to dock");
            assert!(run(&mut m, 5000, |m| !m.open), "a reader's choice closes it");
            let found = reader.recv_timeout(Duration::from_secs(5)).unwrap();
            if round == 1 {
                let (menu, item) = (UIA_MenuControlTypeId.0, UIA_MenuItemControlTypeId.0);
                assert_eq!(found[0], format!("{menu} Test"));
                assert_eq!(found[1], format!("{item} Copy path"));
                assert_eq!(found[3], format!("{item} Set as wallpaper (off)"));
                assert!(found.iter().any(|f| f == &format!("{item} Send to")), "{found:?}");
            }
            // This thread has the window that gets the keyboard too, so it can't just wait.
            let mut heard = Vec::new();
            run(&mut m, 2000, |_| {
                heard.extend(said.try_iter());
                heard.len() == 2
            });
            assert_eq!(heard, [MenuSaid::Chosen { id: round, line: 2 }, MenuSaid::Closed(round)]);
            assert_eq!(nightsky_win::window::front(), Some(own.0 as isize), "the keyboard is back where it was");
            run(&mut m, 600, |m| !m.moving());
            assert!(!m.moving(), "nothing runs once it's gone");
        }
        // Another window in front closes it, and keeps the keyboard.
        let other = own_window();
        nightsky_win::focus::bring_forward_now(own.0 as isize);
        m.show(ask(9, (400, 400)).0, false);
        assert!(run(&mut m, 1500, |m| m.active));
        nightsky_win::focus::bring_forward_now(other.0 as isize);
        assert!(run(&mut m, 1500, |m| !m.open), "it closes when you go elsewhere");
        assert_eq!(nightsky_win::window::front(), Some(other.0 as isize));
        m.close_now();
        // SAFETY: the test's own windows.
        unsafe {
            let _ = DestroyWindow(own);
            let _ = DestroyWindow(other);
        }
    }
}
