//! A board on screen: its window, what's drawn on it, and what the keys, the
//! pointer and the dial do.
//!
//! It takes the keyboard as Project Night Sky's menu does and gives it back as it
//! closes; Esc, the same key again or going to another window close it.
//! Nothing here runs while it's closed, and while it's open only what moves
//! is drawn.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use nightsky_engine::sheet::Shortcut;
use nightsky_theme::Theme;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;

use super::super::form;
use super::super::gfx::{Bitmaps, Gfx, rect};
use super::super::kit;
use super::super::mass::Class;
use super::super::menu::model::Line;
use super::super::menu::uia::{self, Event, Shared, Snapshot, Spot, What};
use super::super::menu::view::{cursor, give_back, screen_at};
use super::super::motion;
use super::super::nav::Nav;
use super::super::spring::Spring;
use super::super::start::place::Rect;
use super::super::surface::{Device, Surface, hide_window, show_window};
use super::super::windows::{decode, start_styles};
use super::model::{Act, Body, CopyRow, Did, Does, Entry, Model};
use super::{Ask, BoardSaid, BoardShow, Kind, place};

/// Room round the board in its window, for its shadow.
const ROOM: f32 = 14.0;
/// Inside the form's own frame: the margin, the heading, the search line and
/// the line of keys at the foot.
const PAD: f32 = 12.0;
const HEAD_H: f32 = 26.0;
const FIND_H: f32 = 38.0;
const FOOT_H: f32 = 28.0;
/// A row's buttons, on the right of the copy with the highlight.
const BUTTON: f32 = 30.0;
/// How long the closed board keeps its graphics, for the next time.
const KEEP: Duration = Duration::from_secs(5);
/// While the keyboard couldn't be had, how often a click elsewhere is looked for.
const WATCH: Duration = Duration::from_millis(30);

/// What reached the board's window, in screen pixels, kept until its next turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum In {
    Move(i32, i32),
    Down(i32, i32),
    Up(i32, i32),
    Wheel(i32, i32, i16),
    /// A key, with Ctrl and with Shift, and whether it's one held down that
    /// repeats.
    Key(u16, bool, bool, bool),
    Char(char),
    Leave,
    Active,
    Inactive,
}

thread_local! {
    static INPUT: RefCell<Vec<In>> = const { RefCell::new(Vec::new()) };
    static HIGH: Cell<Option<u16>> = const { Cell::new(None) };
    /// What the window answers screen readers with.
    static READER: RefCell<Option<Arc<Shared>>> = const { RefCell::new(None) };
}

fn push(input: In) {
    INPUT.with(|q| {
        let mut q = q.borrow_mut();
        if matches!((q.last(), input), (Some(In::Move(..)), In::Move(..))) {
            q.pop();
        }
        q.push(input);
    });
}

/// Whether a WM_KEYDOWN is of a key that was down already. One still held
/// from another window (Enter in Start) counts.
fn repeats(lparam: isize) -> bool {
    lparam & (1 << 30) != 0
}

/// Keys that paste, delete or pin do it once for each press: held down, they
/// would answer their own question, or go on with the next copy.
fn once(vk: u16, ctrl: bool) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DELETE, VK_P, VK_RETURN};
    matches!(VIRTUAL_KEY(vk), VK_RETURN | VK_DELETE) || (ctrl && VIRTUAL_KEY(vk) == VK_P)
}

unsafe extern "system" fn board_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F4, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let raw = ((lparam.0 & 0xFFFF) as u16 as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32);
    let on_screen = || {
        let mut p = POINT { x: raw.0, y: raw.1 };
        // SAFETY: our own window and a local point.
        let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p) };
        (p.x, p.y)
    };
    let held = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| {
        // SAFETY: a plain query of this thread's keys.
        unsafe { GetKeyState(i32::from(vk.0)) < 0 }
    };
    match msg {
        WM_MOUSEMOVE => {
            let (x, y) = on_screen();
            push(In::Move(x, y));
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let (x, y) = on_screen();
            push(In::Down(x, y));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = on_screen();
            push(In::Up(x, y));
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            push(In::Wheel(raw.0, raw.1, (wparam.0 >> 16) as u16 as i16));
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ACTIVATE => push(if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE { In::Inactive } else { In::Active }),
        WM_CLOSE => {
            push(In::Leave);
            return LRESULT(0);
        }
        WM_DPICHANGED => return LRESULT(0),
        WM_CHAR => {
            if let Some(c) = decode(wparam.0 as u16, &HIGH) {
                push(In::Char(c));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => push(In::Key(wparam.0 as u16, held(VK_CONTROL), held(VK_SHIFT), repeats(lparam.0))),
        // Alt+F4 closes the board and not the window behind it.
        WM_SYSKEYDOWN if wparam.0 as u16 == VK_F4.0 => {
            push(In::Leave);
            return LRESULT(0);
        }
        // Alt by itself opens nothing here.
        WM_SYSCOMMAND if wparam.0 as u32 & 0xFFF0 == SC_KEYMENU => return LRESULT(0),
        WM_SYSCHAR | WM_CONTEXTMENU => return LRESULT(0),
        WM_GETOBJECT => {
            let shared = READER.with(|r| r.borrow().clone());
            if let Some(answer) = shared.and_then(|s| uia::answer(&s, hwnd, wparam, lparam)) {
                return answer;
            }
        }
        _ => {}
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn window() -> windows::core::Result<HWND> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, IDC_ARROW, LoadCursorW, RegisterClassW, WNDCLASSW};
    let (ex, style) = start_styles();
    // SAFETY: window creation on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = windows::core::w!("NightSky-board");
        let wc = WNDCLASSW { lpfnWndProc: Some(board_proc), hInstance: instance.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(ex, class, windows::core::w!("Project Night Sky board"), style, 0, 0, 1, 1, None, None, Some(instance.into()), None)
    }
}

/// The work area of the screen a window is on, or the pointer's, and its scale.
fn screen_of(window: isize) -> Option<(RECT, f32)> {
    let mut r = RECT::default();
    // SAFETY: fills a local rectangle; a window that's gone only fails.
    let at = if window != 0 && unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(HWND(window as *mut _), &mut r) }.is_ok() {
        ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
    } else {
        cursor()?
    };
    screen_at(at.0, at.1)
}

/// Where the parts of a board stand in its window, in DIPs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Parts {
    pub all: Rect,
    head: Rect,
    find: Rect,
    pub list: Rect,
    foot: Rect,
}

/// What the form and the board's own lines take round the list.
fn frame(form: nightsky_theme::Form) -> (f32, f32) {
    let c = form::chrome(form);
    (c.left + c.right + 2.0 * PAD, c.top + c.bottom + 2.0 * PAD + HEAD_H + FIND_H + FOOT_H)
}

pub(super) fn parts(form: nightsky_theme::Form, list: (f32, f32)) -> Parts {
    let (c, f) = (form::chrome(form), frame(form));
    let all = Rect::new(ROOM, ROOM, list.0 + f.0, list.1 + f.1);
    let (x, mut y) = (all.x + c.left + PAD, all.y + c.top + PAD);
    let mut next = |h: f32| {
        let r = Rect::new(x, y, list.0, h);
        y += h;
        r
    };
    Parts { all, head: next(HEAD_H), find: next(FIND_H), list: next(list.1), foot: next(FOOT_H) }
}

/// What moves.
pub(super) struct Moves {
    pub open: Spring,
    pub fade: Spring,
    pub scroll: Spring,
    /// The highlight's place on the list, and how strongly it shows.
    pub lit: [Spring; 4],
    pub glow: Spring,
    /// The button that would be pressed: its place along the row's four.
    pub act: Spring,
}

impl Moves {
    pub(super) fn new() -> Self {
        let still = |v| Spring::mass(v, Class::Light);
        let mut open = Spring::mass(if motion::calm() { 1.0 } else { 0.0 }, Class::Medium);
        open.to(1.0);
        Self { open, fade: Spring::mass_both(1.0, Class::Light, Class::HeavyClose), scroll: still(0.0), lit: [0.0; 4].map(still), glow: still(0.0), act: still(0.0) }
    }

    fn each(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.open, &mut self.fade, &mut self.scroll, &mut self.glow, &mut self.act].into_iter().chain(&mut self.lit)
    }

    pub(super) fn step(&mut self, dt: f32) {
        self.each().for_each(|s| s.step(dt));
    }

    pub(super) fn settled(&self) -> bool {
        [&self.open, &self.fade, &self.scroll, &self.glow, &self.act].into_iter().chain(&self.lit).all(Spring::settled)
    }

    /// Sends the highlight to where the model has it.
    pub(super) fn follow(&mut self, m: &Model, laid: &place::Laid) {
        let calm = motion::calm();
        let go = |s: &mut Spring, to: f32, jump: bool| {
            if jump || calm {
                s.snap(to);
            } else if s.target != to {
                s.to(to);
            }
        };
        match m.at().and_then(|i| laid.rows.get(i)) {
            Some(r) => {
                // From nothing it comes up in its place.
                let new = self.glow.target == 0.0;
                for (s, v) in self.lit.iter_mut().zip([r.x, r.y, r.w, r.h]) {
                    go(s, v, new);
                }
                go(&mut self.glow, 1.0, false);
            }
            None => go(&mut self.glow, 0.0, false),
        }
        let act = Act::ALL.iter().position(|a| *a == m.act()).unwrap_or(0) as f32;
        go(&mut self.act, act, false);
    }

    fn scroll_to(&mut self, to: f32) {
        if motion::calm() {
            self.scroll.snap(to);
        } else if self.scroll.target != to {
            self.scroll.to(to);
        }
    }
}

/// Why it closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leave {
    /// The keyboard goes back where it was.
    Back,
    /// You went to another window: it stays there.
    Elsewhere,
}

type Say = Arc<dyn Fn(BoardSaid) + Send + Sync>;

pub(in crate::island) struct Board {
    say: Say,
    theme: Arc<Theme>,
    window: Option<Surface>,
    bitmaps: Bitmaps<usize>,
    reader: Arc<Shared>,
    open: bool,
    id: u32,
    kind: Kind,
    about: String,
    model: Model,
    laid: place::Laid,
    parts: Parts,
    moves: Moves,
    /// The work area it's on (pixels), its scale, and where its window is.
    area: RECT,
    scale: f32,
    at: (i32, i32, i32, i32),
    turn: u32,
    dirty: bool,
    private: bool,
    before: isize,
    active: bool,
    /// What came of asking for the keyboard: 0 not known yet, 1 had, 2 refused.
    took: Arc<AtomicU8>,
    /// Where the pointer was as it opened: until it moves, it points at nothing.
    still: Option<(i32, i32)>,
    pressed: bool,
    watched: Option<Instant>,
    drop_at: Option<Instant>,
}

impl Board {
    pub(in crate::island) fn new(say: impl Fn(BoardSaid) + Send + Sync + 'static, theme: Arc<Theme>) -> Self {
        Self {
            say: Arc::new(say),
            theme,
            window: None,
            bitmaps: Bitmaps::new(24),
            reader: Arc::default(),
            open: false,
            id: 0,
            kind: Kind::Clipboard,
            about: String::new(),
            model: Model::new(Body::Copies(Vec::new())),
            laid: place::Laid::default(),
            parts: Parts::default(),
            moves: Moves::new(),
            area: RECT::default(),
            scale: 1.0,
            at: (0, 0, 0, 0),
            turn: 0,
            dirty: false,
            private: false,
            before: 0,
            active: false,
            took: Arc::default(),
            still: None,
            pressed: false,
            watched: None,
            drop_at: None,
        }
    }

    pub(in crate::island) fn is_open(&self) -> bool {
        self.open
    }

    pub(in crate::island) fn hwnd(&self) -> Option<HWND> {
        self.window.as_ref()?.hwnd
    }

    fn shown(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.shown)
    }

    pub(in crate::island) fn set_theme(&mut self, theme: &Arc<Theme>) {
        self.theme = theme.clone();
        if let Some(w) = &mut self.window {
            w.set_theme(theme);
        }
        if self.open {
            self.arrange();
            self.dirty = true;
        }
    }

    /// `private`: kept out of screen sharing, as the setting says.
    pub(in crate::island) fn show(&mut self, show: BoardShow, private: bool) {
        self.private = private;
        match show {
            BoardShow::Open(ask) => self.open(*ask),
            BoardShow::Fill { id, body } if self.open && id == self.id => {
                self.model.fill(body);
                self.changed(true);
                uia::tell(&self.reader, Event::Moved);
            }
            BoardShow::Fill { .. } => {}
            BoardShow::Close => self.close(Leave::Back, None),
        }
    }

    fn open(&mut self, ask: Ask) {
        let began = Instant::now();
        if self.open {
            (self.say)(BoardSaid::Closed(self.id));
        }
        self.take_down();
        self.id = ask.id;
        self.kind = ask.kind;
        self.about = ask.about;
        self.before = ask.before;
        self.model = Model::new(ask.body);
        self.moves = Moves::new();
        let failed = |b: &Self, why: &str| {
            crate::log::warn(format!("the board didn't open: {why}"));
            (b.say)(BoardSaid::Closed(b.id));
        };
        let Some((area, scale)) = screen_of(self.before) else { return failed(self, "no screen") };
        (self.area, self.scale) = (area, scale);
        if self.window.is_none() {
            match window() {
                Ok(h) => {
                    self.reader.of(h);
                    READER.with(|r| *r.borrow_mut() = Some(self.reader.clone()));
                    self.window = Some(Surface::new("board", Some(h)).on(Device::Motion));
                }
                Err(e) => return failed(self, &e.to_string()),
            }
        }
        INPUT.with(|q| q.borrow_mut().clear());
        self.active = false;
        self.took = Arc::default();
        self.still = cursor();
        self.pressed = false;
        self.watched = None;
        self.drop_at = None;
        self.turn = self.turn.wrapping_add(1) & 0x7FFF_FFFF;
        self.arrange();
        self.moves.follow(&self.model, &self.laid);
        self.moves.glow.snap(self.moves.glow.target);
        if !self.put_up() {
            self.lose();
            return failed(self, "no graphics for it");
        }
        self.open = true;
        self.publish();
        let Some(hwnd) = self.hwnd() else { return };
        // SAFETY: our own window, on the thread that made it.
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd) };
        let took = self.took.clone();
        nightsky_win::focus::take_forward_soon(hwnd.0 as isize, move |ok| took.store(if ok { 1 } else { 2 }, Ordering::Release));
        crate::log::info(format!("{}: open with {} lines, {:.1} ms", self.kind.name().to_lowercase(), self.model.entries().len(), began.elapsed().as_secs_f64() * 1000.0));
        uia::tell(&self.reader, Event::Opened);
        (self.say)(BoardSaid::Opened(self.id));
    }

    /// Works out how big it is, where it stands and where its lines are.
    fn arrange(&mut self) {
        let form = self.theme.island_form;
        let area = ((self.area.right - self.area.left) as f32 / self.scale, (self.area.bottom - self.area.top) as f32 / self.scale);
        // Its size is what it opens with: typing and deleting leave it.
        let list = if self.open { (self.parts.list.w, self.parts.list.h) } else { place::size(&self.model, area, frame(form)) };
        self.parts = parts(form, list);
        self.laid = place::lay(&self.model, list.0, list.1);
        let (w, h) = (self.parts.all.w + 2.0 * ROOM, self.parts.all.h + 2.0 * ROOM);
        let px = |v: f32| (v * self.scale).round() as i32;
        // A little over the middle, where a list is read.
        let y = ((area.1 - h) * 0.42).max(0.0);
        self.at = (self.area.left + px((area.0 - w) / 2.0), self.area.top + px(y), (w * self.scale).ceil() as i32, (h * self.scale).ceil() as i32);
    }

    /// Draws its first frame and shows its window.
    fn put_up(&mut self) -> bool {
        let (x, y, w, h) = self.at;
        let (scale, theme) = (self.scale, self.theme.clone());
        let Some(s) = &mut self.window else { return false };
        s.open(w as u32, h as u32, scale, Some(&theme));
        if !s.fit(w as u32, h as u32, scale) || !self.draw() {
            return false;
        }
        let Some(s) = &mut self.window else { return false };
        s.shown = true;
        if let Some(hwnd) = s.hwnd {
            use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
            // SAFETY: our own window.
            let _ = unsafe { SetWindowDisplayAffinity(hwnd, if self.private { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) };
            show_window(hwnd, x, y, w, h);
        }
        true
    }

    fn draw(&mut self) -> bool {
        // The first goes up with its window; the rest take their turn.
        let first = self.window.as_ref().is_some_and(|w| !w.shown);
        let Self { window: Some(w), model, laid, parts, moves, bitmaps, kind, about, .. } = self else { return false };
        if w.gfx.is_none() {
            return false;
        }
        let paint = |g: &Gfx| paint(g, *kind, about, model, laid, parts, moves, bitmaps);
        match if first { w.draw_hidden(paint) } else { w.draw(paint) } {
            Ok(()) => true,
            Err(e) => {
                crate::log::warn(format!("board: a frame was lost: {e}"));
                false
            }
        }
    }

    fn take_down(&mut self) {
        self.open = false;
        if let Some(w) = self.window.as_mut().filter(|w| w.shown) {
            w.hwnd.into_iter().for_each(hide_window);
            w.shown = false;
        }
        // What was on it isn't kept a moment longer.
        self.model = Model::new(Body::Copies(Vec::new()));
        self.bitmaps.clear();
        self.dirty = false;
    }

    /// Closes it: the keyboard goes back, and a paste is told once it is.
    fn close(&mut self, how: Leave, does: Option<Does>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.drop_at = Some(Instant::now() + KEEP);
        uia::tell(&self.reader, Event::Closed);
        self.reader.show(Snapshot { turn: self.turn, ..Snapshot::default() });
        // SAFETY: lets go of the capture this thread took.
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
        let (say, id, over) = (self.say.clone(), self.id, self.before);
        let told = move || {
            if let Some(does) = does {
                say(BoardSaid::Do { id, does, over });
            }
            say(BoardSaid::Closed(id));
        };
        if how == Leave::Back && self.before != 0 {
            give_back(self.before, told);
        } else {
            told();
        }
        self.moves.fade.to(0.0);
        self.dirty = true;
        if motion::calm() {
            self.take_down();
        }
    }

    pub(in crate::island) fn close_now(&mut self) {
        self.close(Leave::Back, None);
        self.take_down();
    }

    /// The graphics were lost: it goes, and the next one starts anew.
    pub(in crate::island) fn lose(&mut self) {
        self.close_now();
        if let Some(w) = &mut self.window {
            w.release();
        }
    }

    /// Something on it changed: it's laid out and drawn again, and screen
    /// readers have the new one. `to_line`: the highlight is scrolled to.
    fn changed(&mut self, to_line: bool) {
        self.laid = place::lay(&self.model, self.parts.list.w, self.parts.list.h);
        let h = self.parts.list.h;
        let now = self.moves.scroll.target.min(place::most_scroll(&self.laid, h));
        let to = self.model.at().filter(|_| to_line).map_or(now, |i| place::scroll_to(&self.laid, h, now, i));
        self.moves.scroll_to(to);
        self.moves.follow(&self.model, &self.laid);
        self.dirty = true;
        self.publish();
    }

    fn happens(&mut self, did: Did, to_line: bool) {
        match did {
            Did::Nothing => {}
            Did::Moved => {
                self.changed(to_line);
                uia::tell(&self.reader, Event::Moved);
            }
            Did::Found => {
                self.moves.scroll.snap(0.0);
                // The lines are others now: the highlight is on the first at once.
                self.moves.glow.snap(0.0);
                self.changed(true);
                self.moves.glow.snap(self.moves.glow.target);
                uia::tell(&self.reader, Event::Moved);
            }
            Did::Do(does @ Does::Paste { .. }) => self.close(Leave::Back, Some(does)),
            Did::Do(does) => (self.say)(BoardSaid::Do { id: self.id, does, over: self.before }),
            Did::Leave => self.close(Leave::Back, None),
        }
    }

    /// A point on the screen, in DIPs in its window.
    fn local(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.at.0) as f32 / self.scale, (y - self.at.1) as f32 / self.scale)
    }

    fn on_board(&self, x: i32, y: i32) -> bool {
        let ((x, y), r) = (self.local(x, y), self.parts.all);
        x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
    }

    /// The line at a point, and which of its buttons.
    fn hit(&self, x: i32, y: i32) -> Option<(usize, Act)> {
        let ((x, y), l) = (self.local(x, y), self.parts.list);
        if x < l.x || x >= l.right() || y < l.y || y >= l.bottom() {
            return None;
        }
        let (x, y) = (x - l.x, y - l.y + self.moves.scroll.value);
        let i = place::at(&self.laid, x, y)?;
        let r = self.laid.rows[i];
        let copy = matches!(self.model.entries()[i], Entry::Copy(_));
        Some((i, if copy { button_at(r, x) } else { Act::Paste }))
    }

    fn pointer(&mut self, x: i32, y: i32) {
        if self.still == Some((x, y)) {
            return;
        }
        self.still = None;
        let Some((i, act)) = self.hit(x, y) else { return };
        let did = self.model.point(i);
        self.happens(did, false);
        let did = self.model.set_act(act);
        self.happens(did, false);
    }

    fn input(&mut self, input: In) {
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
            In::Move(x, y) => self.pointer(x, y),
            In::Down(x, y) => {
                self.pressed = self.on_board(x, y);
                if !self.pressed {
                    self.close(Leave::Back, None);
                }
            }
            In::Up(x, y) => {
                if !std::mem::take(&mut self.pressed) {
                    return;
                }
                let Some((i, act)) = self.hit(x, y) else { return };
                if matches!(self.model.entries()[i], Entry::Key(..)) {
                    return;
                }
                let did = self.model.point(i);
                self.happens(did, false);
                let did = self.model.set_act(act);
                self.happens(did, false);
                let did = self.model.choose(None);
                self.happens(did, false);
            }
            In::Wheel(x, y, delta) => {
                let most = place::most_scroll(&self.laid, self.parts.list.h);
                if most <= 0.0 {
                    return;
                }
                let to = (self.moves.scroll.target - f32::from(delta) / 120.0 * 3.0 * place::KEY_H).clamp(0.0, most);
                self.moves.scroll_to(to);
                self.dirty = true;
                self.publish();
                self.still = Some((x, y));
            }
            In::Key(vk, ctrl, _, true) if once(vk, ctrl) => {}
            In::Key(vk, ctrl, shift, _) => self.key(vk, ctrl, shift),
            In::Char(c) => {
                let did = self.model.add(c);
                self.happens(did, true);
            }
        }
    }

    fn key(&mut self, vk: u16, ctrl: bool, shift: bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let sheet = self.kind == Kind::Keys;
        let page = |b: &mut Self, on: bool| {
            let mut did = Did::Nothing;
            for _ in 0..((b.parts.list.h / place::COPY_H) as usize).max(1) {
                if let Did::Moved = b.model.step(on, false) {
                    did = Did::Moved;
                }
            }
            did
        };
        let beside = |b: &mut Self, right: bool| match b.model.at() {
            Some(i) => place::beside(&b.laid, i, right).map_or(Did::Nothing, |to| b.model.point(to)),
            None => b.model.step(true, false),
        };
        let did = match VIRTUAL_KEY(vk) {
            VK_DOWN => self.model.step(true, true),
            VK_UP => self.model.step(false, true),
            VK_TAB => self.model.step(!shift, true),
            VK_NEXT => page(self, true),
            VK_PRIOR => page(self, false),
            VK_HOME => self.model.end(false),
            VK_END => self.model.end(true),
            VK_LEFT if sheet => beside(self, false),
            VK_RIGHT if sheet => beside(self, true),
            VK_LEFT => self.model.side(false),
            VK_RIGHT => self.model.side(true),
            VK_RETURN if shift => self.model.choose(Some(Act::Plain)),
            VK_RETURN => self.model.choose(None),
            VK_ESCAPE => self.model.back(),
            VK_BACK => self.model.rub(ctrl),
            VK_DELETE if sheet => Did::Nothing,
            VK_DELETE if ctrl && shift => self.model.delete_all(),
            VK_DELETE => self.model.choose(Some(Act::Delete)),
            VK_P if ctrl && !sheet => self.model.choose(Some(Act::Pin)),
            _ => Did::Nothing,
        };
        self.happens(did, true);
    }

    /// The dial: a turn moves along the lines, a press does what's lit, the
    /// lower right key goes along the copy's buttons, and Back goes back.
    pub(in crate::island) fn nav(&mut self, step: Nav) {
        if !self.open {
            return;
        }
        let did = match step {
            // In a copy's buttons, a turn goes along them.
            Nav::Turn(right) if self.model.act() != Act::Paste => self.model.side(right),
            Nav::Turn(right) => self.model.step(right, false),
            Nav::Click => self.model.choose(None),
            Nav::Menu if self.model.act() == Act::Paste => self.model.side(true),
            Nav::Menu | Nav::Back => self.model.back(),
            _ => Did::Nothing,
        };
        self.happens(did, true);
    }

    /// What a screen reader asked for.
    fn asked(&mut self) {
        for ask in self.reader.asked() {
            let [line] = ask.path[..] else { continue };
            if !self.open || ask.turn != self.turn || line >= self.model.entries().len() {
                continue;
            }
            let did = self.model.point(line);
            self.happens(did, true);
            if ask.what == What::Choose {
                let did = self.model.choose(None);
                self.happens(did, true);
            }
        }
    }

    /// What came since the last turn happens.
    pub(in crate::island) fn turn(&mut self, now: Instant) {
        for input in INPUT.with(|q| std::mem::take(&mut *q.borrow_mut())) {
            self.input(input);
        }
        if !self.open {
            if self.drop_at.is_some_and(|at| now >= at) {
                self.drop_at = None;
                if let Some(w) = &mut self.window {
                    w.release();
                }
            }
            return;
        }
        self.asked();
        if self.unheard() && self.watched.is_none_or(|at| now >= at) {
            self.watched = Some(now + WATCH);
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
            // SAFETY: plain queries.
            let pressed = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 };
            if pressed && self.took.load(Ordering::Acquire) == 2 && cursor().is_some_and(|(x, y)| !self.on_board(x, y)) {
                self.close(Leave::Elsewhere, None);
            }
        }
    }

    /// It hasn't got the keyboard (yet): nothing says a click went elsewhere.
    fn unheard(&self) -> bool {
        self.open && !self.active
    }

    pub(in crate::island) fn moving(&self) -> bool {
        self.dirty || (self.shown() && (!self.moves.settled() || self.bitmaps.fading()))
    }

    /// When it next has something to do by itself.
    pub(in crate::island) fn wake_at(&self) -> Option<Instant> {
        let watch = self.unheard().then(|| self.watched.unwrap_or_else(|| Instant::now() + WATCH));
        [watch, self.drop_at.filter(|_| !self.open)].into_iter().flatten().min()
    }

    /// Moves what moves by `dt` seconds and draws it.
    pub(in crate::island) fn step(&mut self, dt: f32) {
        if !self.moving() {
            return;
        }
        self.dirty = false;
        self.moves.step(dt);
        if !self.open && self.moves.fade.settled() {
            self.take_down();
            return;
        }
        if self.shown() && !self.draw() {
            self.lose();
        }
    }

    /// Leaves screen readers the board as it shows now.
    fn publish(&self) {
        let k = f64::from(self.scale);
        let spot = |r: Rect| -> Spot { [f64::from(self.at.0) + f64::from(r.x) * k, f64::from(self.at.1) + f64::from(r.y) * k, f64::from(r.w) * k, f64::from(r.h) * k] };
        let list = self.parts.list;
        let scroll = self.moves.scroll.target;
        let rows = self.laid.rows.iter().map(|r| {
            let on = Rect::new(list.x + r.x, list.y + r.y - scroll, r.w, r.h);
            if on.bottom() > list.y && on.y < list.bottom() { spot(on) } else { Spot::default() }
        });
        let lines: Vec<Line> = self.model.entries().iter().enumerate().map(|(i, e)| Line { id: i as u32 + 1, label: spoken(&self.model, *e, self.model.at() == Some(i)), ..Line::default() }).collect();
        self.reader.show(Snapshot {
            turn: self.turn,
            open: self.open,
            title: title(self.kind, &self.about, &self.model),
            lines,
            path: self.model.at().into_iter().collect(),
            depth: 1,
            trail: Vec::new(),
            cards: vec![spot(self.parts.all)],
            rows: vec![rows.collect()],
        });
    }
}

/// What Narrator calls the board: what it is, what's typed and what's found.
fn title(kind: Kind, about: &str, m: &Model) -> String {
    let n = m.entries().iter().filter(|e| **e != Entry::DeleteAll).count();
    let of = if about.is_empty() { String::new() } else { format!(" for {about}") };
    match (m.nothing(), m.typed()) {
        (Some(nothing), _) => format!("{}{of}. {nothing}", kind.name()),
        (None, "") => format!("{}{of}, {n}. Type to search", kind.name()),
        (None, typed) => format!("{}{of}, {n} found for {typed}", kind.name()),
    }
}

/// A line as it's read out. Its words are in the reader's hands only while
/// the board is up.
fn spoken(m: &Model, e: Entry, lit: bool) -> String {
    if let Some(c) = m.copy(e) {
        let act = match m.act() {
            _ if !lit => "",
            Act::Paste => "",
            Act::Plain => "Paste as plain text: ",
            Act::Pin if c.pinned => "Unpin: ",
            Act::Pin => "Pin: ",
            Act::Delete => "Delete: ",
        };
        return format!("{act}{}, {}{}", c.text, c.about, if c.pinned { ", pinned" } else { "" });
    }
    if let Some(s) = m.key(e) {
        let keys: Vec<String> = s.keys.iter().map(|k| k.join(" ")).collect();
        return format!("{}, {}", s.label, keys.join(if s.range { " to " } else { " or " }));
    }
    delete_all_words(m)
}

fn delete_all_words(m: &Model) -> String {
    if m.asked() { format!("Delete all {}? Press again", m.loose()) } else { "Delete all but the pinned".into() }
}

/// Which of a copy's buttons is at `x` along its row; the row itself pastes.
fn button_at(r: Rect, x: f32) -> Act {
    let from = r.right() - 3.0 * BUTTON - 6.0;
    if x < from { Act::Paste } else { Act::ALL[1 + (((x - from) / BUTTON) as usize).min(2)] }
}

fn at_rect(r: Rect) -> windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
    rect(r.x, r.y, r.w, r.h)
}

/// A key, as a cap: how wide it is.
fn cap_w(g: &Gfx, name: &str) -> f32 {
    (g.width_of(name, &g.fonts.tiny) + 10.0).round().max(20.0)
}

/// The keys of a line as drawn: two that differ only in the last key say what
/// they share once (Alt Up / Down).
fn short(s: &Shortcut) -> Vec<&[String]> {
    let held = |k: &[String]| k.len().saturating_sub(1);
    let first = &s.keys[0][..];
    let same = |k: &[String]| k.len() == first.len() && k.len() > 1 && k[..held(k)] == first[..held(first)];
    s.keys.iter().enumerate().map(|(n, k)| if n > 0 && same(k) { &k[held(k)..] } else { &k[..] }).collect()
}

/// Shortcuts drawn to the left of `right`; gives where they start.
fn caps(g: &Gfx, s: &Shortcut, right: f32, mid: f32, a: f32) -> f32 {
    let tk = &*g.theme;
    let mut x = right;
    for (n, keys) in short(s).into_iter().enumerate().rev() {
        for name in keys.iter().rev() {
            let w = cap_w(g, name);
            x -= w;
            let r = rect(x, mid - 9.0, w, 18.0);
            g.fill_round(r, 3.0, tk.ink, 0.07 * a);
            g.stroke_round(rect(x + 0.5, mid - 8.5, w - 1.0, 17.0), 3.0, tk.line, a, 1.0);
            g.center(name, &g.fonts.tiny, r, tk.ink, a);
            x -= 3.0;
        }
        if n > 0 {
            let (word, w) = if s.range { ("to", 18.0) } else { ("/", 12.0) };
            x -= w - 3.0;
            g.center(word, &g.fonts.tiny, rect(x, mid - 9.0, w, 18.0), tk.soft, a);
        }
    }
    x
}

/// Draws the board, its window's corner at the origin.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(g: &Gfx, kind: Kind, about: &str, m: &Model, laid: &place::Laid, p: &Parts, mv: &Moves, bitmaps: &mut Bitmaps<usize>) {
    g.begin();
    let tk = &*g.theme;
    let open = mv.open.value.clamp(0.0, 1.0);
    let seen = mv.fade.value.clamp(0.0, 1.0) * (0.45 + 0.55 * open);
    // It fades as one thing: faded part by part, a form's pieces show through
    // each other.
    let faded = seen < 0.999;
    if faded {
        g.push_faded_in(seen, rect(0.0, 0.0, p.all.w + 2.0 * ROOM, p.all.h + 2.0 * ROOM));
    }
    let a = 1.0;
    // It opens from its own middle, and what's on it stays where it is.
    let h = (p.all.h * (0.4 + 0.6 * open)).round();
    let body = Rect::new(p.all.x, (p.all.y + (p.all.h - h) / 2.0).round(), p.all.w, h);
    form::plate(g, tk.island_form, at_rect(body), a);
    let well = form::well_rect(tk.island_form, at_rect(body));
    g.push_clip(well);

    // Its name, and what it's for.
    let (tag, kana) = kind.tag();
    g.fill_round(rect(p.head.x, p.head.y + 4.0, 3.0, 10.0), 0.0, tk.signal, a);
    g.left(tag, &g.fonts.tag, rect(p.head.x + 9.0, p.head.y - 1.0, 160.0, 20.0), tk.soft, a);
    let kana_w = if tk.kanji { g.width_of(kana, &g.fonts.kana) + 12.0 } else { 0.0 };
    if tk.kanji {
        g.text(kana, &g.fonts.kana, rect(p.head.x, p.head.y - 1.0, p.head.w, 20.0), tk.dim, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }
    let from = g.width_of(tag, &g.fonts.tag) + 22.0;
    g.text(about, &g.fonts.small, rect(p.head.x + from, p.head.y - 1.0, (p.head.w - from - kana_w).max(0.0), 20.0), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);

    // What's typed, with its caret; nothing blinks.
    let mid = p.find.y + 14.0;
    g.icon("search", p.find.x + 10.0, mid, 14.0, tk.soft, a);
    let words = rect(p.find.x + 28.0, p.find.y, p.find.w - 32.0, 28.0);
    if m.typed().is_empty() {
        g.fill_round(rect(words.left, mid - 8.0, 1.5, 16.0), 0.0, tk.signal, a);
        g.left(if kind == Kind::Clipboard { "Type to find a copy" } else { "Type to find a shortcut or a key" }, &g.fonts.small, rect(words.left + 6.0, words.top, words.right - words.left - 6.0, 28.0), tk.soft, a);
    } else {
        g.left(m.typed(), &g.fonts.small, words, tk.ink, a);
        let x = (words.left + g.width_of(m.typed(), &g.fonts.small) + 1.0).min(words.right - 2.0);
        g.fill_round(rect(x, mid - 8.0, 1.5, 16.0), 0.0, tk.signal, a);
    }
    g.line((p.find.x, p.find.y + 29.5), (p.find.right(), p.find.y + 29.5), tk.line, a, 1.0);

    list(g, m, laid, p, mv, bitmaps, a, (well.top, well.bottom));
    foot(g, kind, m, laid, p, a);
    g.pop_clip();
    if faded {
        g.pop_shape();
    }
}

/// `within`: from where to where the board is open, so what it hasn't opened
/// over yet isn't drawn.
#[allow(clippy::too_many_arguments)]
fn list(g: &Gfx, m: &Model, laid: &place::Laid, p: &Parts, mv: &Moves, bitmaps: &mut Bitmaps<usize>, a: f32, within: (f32, f32)) {
    let tk = &*g.theme;
    let l = p.list;
    if let Some(nothing) = m.nothing() {
        g.center(&nothing, &g.fonts.small, rect(l.x, l.y + l.h / 2.0 - 24.0, l.w, 28.0), tk.soft, a);
        return;
    }
    g.push_clip(at_rect(l));
    let top = l.y - (mv.scroll.value * g.scale).round() / g.scale;
    let glow = mv.glow.value.clamp(0.0, 1.0) * a;
    if glow > 0.003 {
        let [x, y, w, h] = [0, 1, 2, 3].map(|i| mv.lit[i].value);
        let r = Rect::new(l.x + x, top + y, w, h);
        g.fill_round(at_rect(r), 0.0, tk.ink, 0.08 * glow);
        g.fill_round(rect(r.x, r.y + 4.0, 2.0, (r.h - 8.0).max(0.0)), 0.0, tk.signal, glow);
    }
    let shows = |r: &Rect| top + r.bottom() > l.y.max(within.0) && top + r.y < l.bottom().min(within.1);
    if let Body::Keys(groups) = m.body() {
        for (i, r) in laid.titles.iter().filter(|(_, r)| shows(r)) {
            let area = rect(l.x + r.x + 8.0, top + r.y + 4.0, r.w - 8.0, 20.0);
            g.left(&groups[*i].title, &g.fonts.label, area, tk.ink, a);
        }
        for (i, r) in laid.empty.iter().filter(|(_, r)| shows(r)) {
            g.wrapped(&groups[*i].none, &g.fonts.tiny, rect(l.x + r.x + 8.0, top + r.y + 2.0, r.w - 16.0, r.h), tk.soft, a);
        }
    }
    for (i, r) in laid.rows.iter().enumerate().filter(|(_, r)| shows(r)) {
        let r = Rect::new(l.x + r.x, top + r.y, r.w, r.h);
        let (entry, lit) = (m.entries()[i], m.at() == Some(i));
        let mid = r.y + r.h / 2.0;
        if let Some(s) = m.key(entry) {
            let from = caps(g, s, r.right() - 6.0, mid, a);
            g.left(&s.label, &g.fonts.small, rect(r.x + 10.0, r.y, (from - r.x - 18.0).max(0.0), r.h), tk.ink, a);
        } else if let Some(c) = m.copy(entry) {
            let mut x = r.x + 12.0;
            if let Some(small) = &c.small {
                let cell = rect(x, r.y + 8.0, 100.0, r.h - 16.0);
                g.fill_round(cell, 2.0, tk.ink, 0.05 * a);
                if let Some(b) = bitmaps.of(g, small) {
                    kit::fitted_small(g, &b, small.width, small.height, cell, a * bitmaps.fade_of(g, small));
                }
                x += 112.0;
            }
            // Room for its buttons only where they are, and for the pin.
            let end = r.right() - if lit { 3.0 * BUTTON + 12.0 } else if c.pinned { 2.0 * BUTTON + 6.0 } else { 10.0 };
            g.left(&c.text, &g.fonts.small, rect(x, mid - 19.0, end - x, 20.0), tk.ink, a);
            g.left(&c.about, &g.fonts.tiny, rect(x, mid + 1.0, end - x, 16.0), tk.soft, a);
            if lit {
                // They come as the highlight gets here.
                let near = 1.0 - ((mv.lit[1].value - laid.rows[i].y).abs() / r.h).min(1.0);
                buttons(g, r, c, m.act(), mv.act.value, a, near);
            } else if c.pinned {
                g.icon("star", r.right() - 6.0 - BUTTON * 1.5, mid, 14.0, tk.signal, a);
            }
        } else {
            let asked = m.asked();
            let ink = if asked { tk.signal } else { tk.soft };
            g.icon("bin", r.x + 20.0, mid, 14.0, ink, a);
            g.left(&delete_all_words(m), &g.fonts.small, rect(r.x + 38.0, r.y, r.w - 48.0, r.h), ink, a);
        }
    }
    // How far down it is, when there's more than shows.
    let most = place::most_scroll(laid, l.h);
    if most > 0.0 {
        let tall = (l.h * l.h / laid.height).max(24.0);
        let y = l.y + (l.h - tall) * (mv.scroll.value / most).clamp(0.0, 1.0);
        g.fill_round(rect(l.right() - 2.0, y, 2.0, tall), 1.0, tk.soft, 0.5 * a);
    }
    g.pop_clip();
}

/// A copy's three buttons, with the one that would be pressed under a plate
/// that slides along them.
fn buttons(g: &Gfx, r: Rect, c: &CopyRow, act: Act, slid: f32, a: f32, near: f32) {
    let tk = &*g.theme;
    let from = r.right() - 3.0 * BUTTON - 6.0;
    let mid = r.y + r.h / 2.0;
    let on = slid.clamp(0.0, 1.0);
    if on > 0.003 {
        let x = from + (slid - 1.0).max(0.0) * BUTTON;
        g.fill_round(rect(x + 1.0, mid - 14.0, BUTTON - 2.0, 28.0), 3.0, tk.ink, 0.12 * a * on);
    }
    for (i, (which, icon)) in [(Act::Plain, "format"), (Act::Pin, "star"), (Act::Delete, "bin")].into_iter().enumerate() {
        if which == Act::Plain && !c.words {
            continue;
        }
        let rgb = match which {
            _ if act == which => tk.ink,
            Act::Pin if c.pinned => tk.signal,
            _ => tk.soft,
        };
        g.icon(icon, from + (i as f32 + 0.5) * BUTTON, mid, 14.0, rgb, if which == Act::Pin && c.pinned { a } else { a * near });
    }
}

/// The line at the foot: what the keys do with what has the highlight.
fn foot(g: &Gfx, kind: Kind, m: &Model, laid: &place::Laid, p: &Parts, a: f32) {
    let tk = &*g.theme;
    let entry = m.at().map(|i| m.entries()[i]);
    let said: &[(&str, &str)] = match (kind, entry) {
        _ if !m.typed().is_empty() && m.act() == Act::Paste && entry.is_none() => &[("Esc", "Clear")],
        (Kind::Keys, _) if place::most_scroll(laid, p.list.h) > 0.0 => &[("Esc", "Close"), ("PgDn", "More")],
        (Kind::Keys, _) => &[("Esc", "Close")],
        (_, Some(Entry::DeleteAll)) => &[("Enter", "Delete all"), ("Esc", "Back")],
        (_, None) => &[("Esc", "Close")],
        _ => match m.act() {
            Act::Paste if m.at().and_then(|i| m.copy(m.entries()[i])).is_some_and(|c| !c.words) => &[("Enter", "Paste"), ("Ctrl P", "Pin"), ("Del", "Delete")],
            Act::Paste => &[("Enter", "Paste"), ("Shift Enter", "Plain"), ("Ctrl P", "Pin"), ("Del", "Delete")],
            Act::Plain => &[("Enter", "Paste as plain text"), ("Esc", "Back")],
            Act::Pin if m.copy(m.entries()[m.at().unwrap_or(0)]).is_some_and(|c| c.pinned) => &[("Enter", "Unpin"), ("Esc", "Back")],
            Act::Pin => &[("Enter", "Pin, so it stays"), ("Esc", "Back")],
            Act::Delete => &[("Enter", "Delete"), ("Esc", "Back")],
        },
    };
    let y = p.foot.y + 10.0;
    let mut x = p.foot.x + 2.0;
    for (keys, does) in said {
        for key in keys.split(' ') {
            let w = cap_w(g, key);
            g.stroke_round(rect(x + 0.5, y + 0.5, w - 1.0, 17.0), 3.0, tk.line, a, 1.0);
            g.center(key, &g.fonts.tiny, rect(x, y, w, 18.0), tk.soft, a);
            x += w + 3.0;
        }
        let w = g.width_of(does, &g.fonts.tiny);
        if x + 3.0 + w > p.foot.right() {
            break;
        }
        g.left(does, &g.fonts.tiny, rect(x + 3.0, y, w + 4.0, 18.0), tk.soft, a);
        x += w + 18.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_KEYDOWN};

    #[test]
    fn a_held_key_moves_and_rubs_but_never_pastes_deletes_or_pins_again() {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        assert!(repeats(0x4153_0001) && !repeats(0x0153_0001), "bit 30: it was down before");
        for (vk, ctrl) in [(VK_RETURN, false), (VK_RETURN, true), (VK_DELETE, false), (VK_DELETE, true), (VK_P, true)] {
            assert!(once(vk.0, ctrl), "{vk:?}");
        }
        for (vk, ctrl) in [(VK_UP, false), (VK_DOWN, false), (VK_NEXT, false), (VK_BACK, false), (VK_BACK, true), (VK_P, false)] {
            assert!(!once(vk.0, ctrl), "{vk:?}");
        }
    }

    #[test]
    fn keys_two_shortcuts_share_are_said_once() {
        let of = |keys: &[&str]| Shortcut { label: "x".into(), keys: keys.iter().map(|k| k.split('+').map(String::from).collect()).collect(), range: false };
        let said = |s: &Shortcut| short(s).iter().map(|k| k.join("+")).collect::<Vec<_>>().join(" / ");
        assert_eq!(said(&of(&["Shift+Alt+Up", "Shift+Alt+Down"])), "Shift+Alt+Up / Down");
        assert_eq!(said(&of(&["Shift+F8", "F8"])), "Shift+F8 / F8");
        assert_eq!(said(&of(&["Shift+Alt+F5", "Ctrl+Alt+F5"])), "Shift+Alt+F5 / Ctrl+Alt+F5");
        assert_eq!(said(&of(&["F5", "F6"])), "F5 / F6");
    }

    #[test]
    fn a_reader_hears_what_enter_would_do() {
        use super::super::model::tests::copy;
        let mut m = Model::new(Body::Copies(vec![copy(1, "made-up words", false), copy(2, "others", true)]));
        assert_eq!(title(Kind::Clipboard, "", &m), "Clipboard, 2. Type to search");
        assert_eq!(spoken(&m, m.entries()[0], true), "made-up words, Notes · 5 min");
        m.set_act(Act::Delete);
        assert_eq!(spoken(&m, m.entries()[0], true), "Delete: made-up words, Notes · 5 min");
        assert_eq!(spoken(&m, m.entries()[1], false), "others, Notes · 5 min, pinned");
        "zz".chars().for_each(|c| _ = m.add(c));
        assert_eq!(title(Kind::Clipboard, "", &m), "Clipboard. Nothing found for “zz”");
    }

    #[test]
    fn a_rows_buttons_are_where_theyre_drawn() {
        let r = Rect::new(0.0, 0.0, 440.0, 46.0);
        assert_eq!([10.0, 343.0, 345.0, 375.0, 405.0, 439.0].map(|x| button_at(r, x)), [Act::Paste, Act::Paste, Act::Plain, Act::Pin, Act::Delete, Act::Delete]);
    }

    thread_local! {
        /// Ctrl+V as the test's window heard it.
        static PASTES: Cell<u32> = const { Cell::new(0) };
    }

    unsafe extern "system" fn own_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
        use windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN;
        // SAFETY: a plain query, and default handling for the test's window.
        unsafe {
            if msg == WM_KEYDOWN && wparam.0 == usize::from(b'V') && GetKeyState(i32::from(VK_CONTROL.0)) < 0 {
                PASTES.set(PASTES.get() + 1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    use windows::Win32::UI::WindowsAndMessaging::DefWindowProcW;

    /// A window of the test's own, for a board to open over.
    fn own_window(x: i32) -> HWND {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE};
        let class = windows::core::w!("NightSky-board-test");
        // SAFETY: a plain window on this thread.
        unsafe {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(own_proc), lpszClassName: class, ..Default::default() });
            CreateWindowExW(WINDOW_EX_STYLE(0), class, windows::core::w!("Project Night Sky board test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, x, 200, 700, 500, None, None, None, None).unwrap()
        }
    }

    /// Runs the board as the island's thread does, until `done` or the time is up.
    fn run(b: &mut Board, ms: u64, mut done: impl FnMut(&mut Board) -> bool) -> bool {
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
            b.turn(Instant::now());
            b.step(0.008);
            if done(b) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        false
    }

    /// The board itself, over a window of the test's own: opened, typed into,
    /// a copy chosen, and Ctrl+V sent to that window and to no other.
    #[test]
    #[ignore = "opens a board on screen, over windows of its own"]
    fn a_board_on_screen() {
        use super::super::model::tests::copy;
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN};
        use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindowVisible, PostMessageW};
        // SAFETY: as Project Night Sky does, before any window.
        let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        std::mem::forget(crate::island::gfx::dispatcher_queue());
        let (own, other) = (own_window(200), own_window(900));
        let (tx, said) = std::sync::mpsc::channel();
        let theme = Arc::new(crate::island::gfx::in_our_fonts(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0));
        let mut b = Board::new(move |s| _ = tx.send(s), theme);
        let body = || Body::Copies((1..=50).map(|i| copy(i, &format!("made-up words {i}"), i == 3)).collect());
        let ask = |id| BoardShow::Open(Box::new(Ask { id, kind: Kind::Clipboard, about: String::new(), body: body(), before: own.0 as isize }));
        let hear = |b: &mut Board, n: usize| {
            let mut heard = Vec::new();
            run(b, 2000, |_| { heard.extend(said.try_iter()); heard.len() >= n });
            heard
        };
        let post = |b: &Board, msg: u32, w: usize| _ = unsafe { PostMessageW(b.hwnd(), msg, WPARAM(w), LPARAM(0)) };
        let front = |h: HWND| assert!(nightsky_win::focus::bring_forward_now(h.0 as isize), "the test's window is in front");
        for round in 1..=4u32 {
            front(own);
            let began = Instant::now();
            b.show(ask(round), false);
            println!("round {round}: first frame up after {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
            assert!(run(&mut b, 1500, |b| b.active), "it has the keyboard");
            println!("  the keyboard after {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
            // SAFETY: a plain query.
            assert!(unsafe { IsWindowVisible(b.hwnd().unwrap()) }.as_bool());
            run(&mut b, 900, |b| !b.moving());
            assert!(!b.moving() && b.wake_at().is_none(), "nothing runs while it's left alone");
            "words 4".chars().for_each(|c| post(&b, WM_CHAR, c as usize));
            post(&b, WM_KEYDOWN, usize::from(VK_DOWN.0));
            run(&mut b, 200, |_| false);
            assert_eq!((b.model.typed(), b.model.at()), ("words 4", Some(1)));
            post(&b, WM_KEYDOWN, usize::from(VK_RETURN.0));
            let heard = hear(&mut b, 3);
            let copy = match &heard[..] {
                [BoardSaid::Opened(a), BoardSaid::Do { does: Does::Paste { copy, plain: false }, .. }, BoardSaid::Closed(c)] if (*a, *c) == (round, round) => *copy,
                _ => panic!("{heard:?}"),
            };
            assert_eq!(copy, 40, "the second of those found");
            // As the worker does, while this thread runs the window it's for.
            let to = own.0 as isize;
            let sent = std::thread::spawn(move || crate::app::board::send_paste(to, || true));
            assert!(run(&mut b, 2500, |_| sent.is_finished()) && sent.join().unwrap(), "it was sent");
            assert!(run(&mut b, 500, |_| PASTES.get() == round), "once a round: {}", PASTES.get());
        }
        // You went to another window meanwhile: nothing is sent to it.
        front(other);
        let to = own.0 as isize;
        let sent = std::thread::spawn(move || crate::app::board::send_paste(to, || true));
        run(&mut b, 2500, |_| sent.is_finished());
        assert!(!sent.join().unwrap(), "not sent");
        run(&mut b, 100, |_| false);
        assert_eq!(PASTES.get(), 4);
        // Going elsewhere closes it, and that window keeps the keyboard.
        front(own);
        b.show(ask(9), false);
        assert!(run(&mut b, 1500, |b| b.active));
        front(other);
        assert!(run(&mut b, 1500, |b| !b.open), "it closes");
        assert_eq!(nightsky_win::window::front(), Some(other.0 as isize));
        // Esc clears what's typed, then closes; and the keyboard goes back.
        front(own);
        b.show(ask(10), false);
        assert!(run(&mut b, 1500, |b| b.active));
        post(&b, WM_CHAR, usize::from(b'z'));
        post(&b, WM_KEYDOWN, usize::from(VK_ESCAPE.0));
        run(&mut b, 150, |_| false);
        assert!(b.open && b.model.typed().is_empty());
        post(&b, WM_KEYDOWN, usize::from(VK_ESCAPE.0));
        assert!(run(&mut b, 1500, |b| !b.open));
        assert!(run(&mut b, 1500, |_| nightsky_win::window::front() == Some(own.0 as isize)), "the keyboard is back");
        assert!(run(&mut b, 1500, |b| !b.shown() && !b.moving()), "it's gone and nothing runs");
        assert!(run(&mut b, 6000, |b| b.window.as_ref().is_some_and(|w| w.gfx.is_none())), "its graphics are let go");
        assert!(b.wake_at().is_none());
        // SAFETY: the test's own windows.
        unsafe {
            let _ = DestroyWindow(own);
            let _ = DestroyWindow(other);
        }
    }
}
