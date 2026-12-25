//! The widget editor's windows: one over each screen, on the desk thread,
//! showing the screen's own picture (decoded again at the screen's size,
//! never a capture) and every widget on it, drawn live by the same code as
//! on the desktop, with what's chosen in a frame. It takes the keyboard and
//! the pointer; what it's told goes to the desk as [`Input`].

use std::collections::BTreeMap;
use std::sync::Arc;

use nightsky_widgets::Rect;
use nightsky_widgets::edit::Guides;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, HTCLIENT, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    LoadCursorW, RegisterClassW, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetCursor, SetWindowLongPtrW, SetWindowPos, WHEEL_DELTA, WINDOWPOS, WM_CLOSE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use super::host::{Heard, heard};
use super::pen::Hit;
use super::reader::{Fill, Reading};
use super::scene::{self, Pass, Shown, Stock};
use super::show::Facts;
use crate::island::gfx::{Gfx, rect};

/// What the editor's windows were told; places are on the page, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Key { page: usize, vk: u32, shift: bool, ctrl: bool },
    Down { page: usize, x: f32, y: f32 },
    Move { page: usize, x: f32, y: f32, free: bool },
    Up { page: usize, x: f32, y: f32 },
    Right { page: usize, x: f32, y: f32 },
    /// Where the wheel turned is on the virtual screen.
    Wheel { page: usize, x: f32, y: f32, notches: f32 },
    Close,
}

/// A widget as it was last drawn, and where that lies on the page.
struct Drawn {
    is: Shown,
    bitmap: ID2D1Bitmap1,
    area: Rect,
    hits: Vec<(Hit, [f32; 4])>,
}

/// One screen's page of the editor.
pub struct Page {
    pub hwnd: HWND,
    pub screen: String,
    /// The screen, on the virtual screen.
    pub rect: (i32, i32, i32, i32),
    /// What widgets show changed: every one is drawn again.
    pub stale: bool,
    /// Something is elsewhere, or the frame is.
    pub dirty: bool,
    /// Something was on its way as it was last drawn.
    pub moved: bool,
    pub guides: Guides,
    /// The widget the pointer is over.
    pub over: Option<u64>,
    backdrop: Option<Backdrop>,
    picture: Option<ID2D1Bitmap1>,
    stock: Stock,
    drawn: BTreeMap<u64, Drawn>,
    gfx: Gfx,
    _dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

/// The screen's picture, its size, and where it lands on the screen.
pub type Backdrop = (Arc<Vec<u8>>, u32, u32, Rect);

/// Taking a colour from the wallpaper: for which option, of which widget.
#[derive(Clone, Debug, PartialEq)]
pub struct Dip {
    pub key: String,
    pub id: Option<u64>,
}

pub struct Overlay {
    pub pages: Vec<Page>,
    /// The page the pointer is held on.
    pub held: Option<usize>,
    /// The widget that's chosen, and on which page.
    pub chosen: Option<(usize, u64)>,
    /// The widgets act as they would, without frames.
    pub trying: bool,
    pub dip: Option<Dip>,
    /// A word about what just happened, and since when.
    pub word: Option<(String, std::time::Instant)>,
    /// The window that had the keyboard as the editor opened: it gets it
    /// back when the editor closes ([`Overlay::close`]).
    pub back_to: Option<Back>,
}

/// The window the keyboard goes back to, and whether it was shown when the
/// editor opened. A program's first window can be in front and never shown:
/// one started hidden gets the start's show state for it (measured with a
/// review's script stage), and it still gets the keyboard back.
#[derive(Clone, Copy, Debug)]
pub struct Back {
    pub hwnd: isize,
    pub shown: bool,
}

impl Overlay {
    /// Closes the editor, giving the keyboard back to the window that had it
    /// if the editor still has it (nobody went elsewhere meanwhile) and that
    /// window is still there, not hidden since, and answering. The switch is only asked for here:
    /// it happens when that app's thread takes its messages, which a busy
    /// app does late. Closing the pages before then would make Windows give
    /// the keyboard to the next window down (measured: the one under the
    /// app, or none), so they're moved off the screens at once, which leaves
    /// them the keyboard, and closed by [`Leaving`] once the switch is done.
    /// Nothing here waits on the other app.
    ///
    /// `panel`: it was closed from the side panel, which has the keyboard.
    pub fn close(self, panel: bool) -> Option<Leaving> {
        let Some(back) = self.back_to else {
            crate::log::info("desk editor: closed; nothing to give the keyboard back to");
            log_front_after_closing();
            drop(self);
            return None;
        };
        let (has, there) = (panel || self.has_keyboard(), still_there(back));
        let hung = there && nightsky_win::window::hung(HWND(back.hwnd as *mut _));
        if !(has && there && !hung) {
            crate::log::info(format!("desk editor: closed; not giving the keyboard back to {:#x}: the editor has it {has}, still there {there}, hung {hung}", back.hwnd));
            log_front_after_closing();
            drop(self);
            return None;
        }
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow};
        // SAFETY: asks for the switch (it doesn't wait on the other thread);
        // then moves our own windows away without activating anything.
        let asked = unsafe {
            let asked = SetForegroundWindow(HWND(back.hwnd as *mut _)).as_bool();
            if !asked {
                // Not ours to give: the handover thread joins the input.
                nightsky_win::focus::take_forward_soon(back.hwnd, |_| {});
            }
            for p in &self.pages {
                let _ = SetWindowPos(p.hwnd, None, -32_000, -32_000, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER);
            }
            asked
        };
        crate::log::info(format!("desk editor: closed; the keyboard goes back to {:#x} (shown at the start {}): asked {asked}", back.hwnd, back.shown));
        log_front_after_closing();
        Some(Leaving { overlay: self, until: super::time::instant() + LEAVE_WAIT })
    }

    /// Whether the keyboard is with a page, or with nothing in particular
    /// (the desktop, or no window at all).
    fn has_keyboard(&self) -> bool {
        // SAFETY: a plain query.
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        front.0.is_null() || self.pages.iter().any(|p| p.hwnd == front) || is_desktop(&nightsky_win::focus::class(front.0 as isize))
    }
}

/// The longest a closed editor's pages wait for an app to take the keyboard.
const LEAVE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
/// How often they look.
pub const LEAVE_LOOK: std::time::Duration = std::time::Duration::from_millis(15);

/// A closed editor's pages, off the screens, kept until the keyboard has
/// gone back (see [`Overlay::close`]); dropping it closes them.
pub struct Leaving {
    overlay: Overlay,
    until: std::time::Instant,
}

impl Leaving {
    /// Whether the pages may close now.
    pub fn done(&self, now: std::time::Instant) -> bool {
        // SAFETY: a plain query.
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        let pages: Vec<isize> = self.overlay.pages.iter().map(|p| p.hwnd.0 as isize).collect();
        may_close(front.0 as isize, &pages, now >= self.until)
    }
}

/// The pages close once a window other than theirs has the keyboard (the
/// app, or one the user went to), or the wait is over; not while the switch
/// is under way (nothing in front) or hasn't started (a page in front).
pub fn may_close(front: isize, pages: &[isize], late: bool) -> bool {
    late || (front != 0 && !pages.contains(&front))
}

/// The window in front now, if the editor should give the keyboard back to
/// it: not the desktop, not one of the editor's own pages, and not one of
/// Project Night Sky's own tool windows (the wheel that opened the editor, say).
pub fn front_to_return() -> Option<Back> {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible};
    // SAFETY: plain queries.
    unsafe {
        let front = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(front, Some(&mut pid));
        let tool = (GetWindowLongPtrW(front, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW.0 != 0;
        let class = nightsky_win::focus::class(front.0 as isize);
        let back = (!front.0.is_null() && worth_returning(&class, pid == GetCurrentProcessId(), tool)).then(|| Back { hwnd: front.0 as isize, shown: IsWindowVisible(front).as_bool() });
        crate::log::info(match back {
            Some(b) => format!("desk editor: opening; the keyboard goes back to {:#x} ({class}, shown {})", b.hwnd, b.shown),
            None => format!("desk editor: opening; nothing to give the keyboard back to (in front: {:#x} {class:?})", front.0 as isize),
        });
        back
    }
}

/// What's in front 0, 50 and 200 ms after the editor closes, in the log:
/// looked at from a thread of its own, so the desk never waits for it.
fn log_front_after_closing() {
    let _ = std::thread::Builder::new().name("desk editor focus log".into()).spawn(|| {
        let mut seen = Vec::new();
        let start = std::time::Instant::now();
        for at in [0u64, 50, 200] {
            std::thread::sleep(std::time::Duration::from_millis(at).saturating_sub(start.elapsed()));
            // SAFETY: a plain query.
            let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            seen.push(format!("{at} ms {:#x} {}", front.0 as isize, nightsky_win::focus::class(front.0 as isize)));
        }
        crate::log::info(format!("desk editor: in front after closing: {}", seen.join(", ")));
    });
}

/// Whether a window in front as the editor opens gets the keyboard back.
pub fn worth_returning(class: &str, ours: bool, tool: bool) -> bool {
    !is_desktop(class) && class != "NightSkyDeskEditor" && !(ours && tool)
}

fn is_desktop(class: &str) -> bool {
    ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class)
}

/// Still a window, and not hidden since the editor opened (an app gone to
/// the tray, say); one never shown keeps the keyboard it had.
fn still_there(back: Back) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};
    let h = HWND(back.hwnd as *mut _);
    // SAFETY: plain queries on a handle that may be gone.
    unsafe { IsWindow(Some(h)).as_bool() && gives_back(back.shown, IsWindowVisible(h).as_bool()) }
}

/// Whether a window still there gets the keyboard back: unless it was shown
/// when the editor opened and is hidden now.
pub fn gives_back(shown_then: bool, shown_now: bool) -> bool {
    shown_now || !shown_then
}

impl Drop for Overlay {
    fn drop(&mut self) {
        for p in &self.pages {
            // SAFETY: our own windows, on their own thread.
            unsafe {
                let _ = DestroyWindow(p.hwnd);
            }
        }
    }
}

/// Set once a page is where it belongs: a click on it doesn't bring it over
/// the side panel.
const KEEP: isize = 1 << 16;

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: our own window's user data: its page number plus one.
    let data = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    let page = (data & (KEEP - 1)) as usize;
    if page == 0 {
        // SAFETY: our own window.
        return unsafe { DefWindowProcW(hwnd, message, wp, lp) };
    }
    let page = page - 1;
    let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
    // SAFETY: plain state queries on this thread.
    let down = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe { GetKeyState(i32::from(vk.0)) } < 0;
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => heard(Heard::Editor(Input::Key { page, vk: wp.0 as u32, shift: down(VK_SHIFT), ctrl: down(VK_CONTROL) })),
        WM_LBUTTONDOWN => {
            // SAFETY: our own window takes the pointer while it's held.
            unsafe { SetCapture(hwnd) };
            heard(Heard::Editor(Input::Down { page, x, y }));
        }
        WM_MOUSEMOVE => heard(Heard::Editor(Input::Move { page, x, y, free: down(VK_MENU) })),
        WM_LBUTTONUP => {
            // SAFETY: lets the pointer go.
            let _ = unsafe { ReleaseCapture() };
            heard(Heard::Editor(Input::Up { page, x, y }));
        }
        WM_RBUTTONUP => heard(Heard::Editor(Input::Right { page, x, y })),
        WM_MOUSEWHEEL => {
            let notches = f32::from((wp.0 >> 16) as u16 as i16) / WHEEL_DELTA as f32;
            heard(Heard::Editor(Input::Wheel { page, x, y, notches }));
        }
        // The pointer's shape is set as it moves.
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => return LRESULT(1),
        WM_WINDOWPOSCHANGING if data & KEEP != 0 => {
            // SAFETY: Windows hands a WINDOWPOS of its own with this message.
            unsafe { (*(lp.0 as *mut WINDOWPOS)).flags |= SWP_NOZORDER };
            return LRESULT(0);
        }
        WM_CLOSE => {
            heard(Heard::Editor(Input::Close));
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: our own window.
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

/// The pointer's shape on a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Arrow,
    Move,
    Hand,
    Cross,
    /// By a corner or an edge: across and down, -1 to 1.
    Size(i8, i8),
}

pub fn cursor(c: Cursor) {
    let id = match c {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Move => IDC_SIZEALL,
        Cursor::Hand => IDC_HAND,
        Cursor::Cross => IDC_CROSS,
        Cursor::Size(0, _) => IDC_SIZENS,
        Cursor::Size(_, 0) => IDC_SIZEWE,
        Cursor::Size(a, b) if a == b => IDC_SIZENWSE,
        Cursor::Size(..) => IDC_SIZENESW,
    };
    // SAFETY: one of Windows' own cursors, shared, set on our own thread.
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

/// A page's window over its screen, drawn through composition.
pub fn page(index: usize, screen: &str, rect: (i32, i32, i32, i32), scale: f32, backdrop: Option<Backdrop>) -> windows::core::Result<Page> {
    // SAFETY: our own class and window on this thread; composition for it.
    unsafe {
        let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: w!("NightSkyDeskEditor"), ..Default::default() };
        RegisterClassW(&class);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let hwnd = CreateWindowExW(ex, w!("NightSkyDeskEditor"), w!("Edit widgets"), WS_POPUP, rect.0, rect.1, rect.2, rect.3, None, None, Some(module.into()), None)?;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, index as isize + 1);
        let gfx = Gfx::for_composition(rect.2.max(1) as u32, rect.3.max(1) as u32, scale, true)?;
        let dxgi = gfx.dxgi_device()?;
        let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
        let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
        let visual = dcomp.CreateVisual()?;
        let swapchain = gfx.swapchain().ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        visual.SetContent(swapchain)?;
        target.SetRoot(&visual)?;
        dcomp.Commit()?;
        Ok(Page {
            hwnd,
            screen: screen.into(),
            rect,
            stale: true,
            dirty: true,
            moved: false,
            guides: Guides::default(),
            over: None,
            backdrop,
            picture: None,
            stock: Stock::default(),
            drawn: BTreeMap::new(),
            gfx,
            _dcomp: dcomp,
            _target: target,
            _visual: visual,
        })
    }
}

/// What a page is drawn from.
pub struct View<'a> {
    pub facts: &'a Facts<'a>,
    pub widgets: Vec<Shown>,
    pub reading: Option<&'a Reading>,
    pub fills: &'a BTreeMap<String, Fill>,
    /// The frame, round this widget.
    pub chosen: Option<Frame>,
    /// How far from its place a widget is, in pixels, and how much of it shows.
    pub at: &'a dyn Fn(u64) -> (f32, f32, f32),
    pub trying: bool,
    pub accent: u32,
    /// What's said at the foot of the screen.
    pub word: Option<&'a str>,
}

/// What's drawn round the chosen widget.
pub struct Frame {
    pub id: u64,
    pub locked: bool,
    pub panel: bool,
    /// Its place or size, while it's dragged.
    pub says: Option<String>,
}

/// The handles of a frame: across and down, -1 to 1. A panel has them on its
/// edges too.
pub fn grips(panel: bool) -> impl Iterator<Item = (i8, i8)> {
    [(-1, -1), (1, -1), (-1, 1), (1, 1), (0, -1), (0, 1), (-1, 0), (1, 0)].into_iter().take(if panel { 8 } else { 4 })
}

/// Where a handle of a frame round `r` is.
pub fn grip_at(r: &Rect, (gx, gy): (i8, i8)) -> (f32, f32) {
    let (cx, cy) = r.centre();
    (cx + f32::from(gx) * r.w / 2.0, cy + f32::from(gy) * r.h / 2.0)
}

/// How near the pointer takes a handle, in DIPs.
pub const REACH: f32 = 16.0;

/// The frame's dark and its light, seen on any wallpaper.
const DARK: u32 = 0x17141D;
const LIGHT: u32 = 0xFFFFFF;
const GUIDE: u32 = 0xFF4F9A;

impl Page {
    /// Shows the page over everything; the first gets the keyboard.
    pub fn show(&self, focus: bool) {
        #[cfg(test)]
        if super::time::made_up::now().is_some() {
            return;
        }
        // SAFETY: our own window.
        unsafe {
            let data = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) & (KEEP - 1);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, data);
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), self.rect.0, self.rect.1, self.rect.2, self.rect.3, SWP_SHOWWINDOW | if focus { Default::default() } else { SWP_NOACTIVATE });
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, data | KEEP);
        }
        if focus {
            nightsky_win::focus::take_forward_soon(self.hwnd.0 as isize, |_| {});
        }
    }

    /// What this widget shows changed.
    pub fn again(&mut self, id: u64) {
        self.drawn.remove(&id);
        self.dirty = true;
    }

    /// Which part of widget `id` that does something is at a spot.
    pub fn hit(&self, id: u64, x: f32, y: f32) -> Option<Hit> {
        let d = self.drawn.get(&id)?;
        let sc = self.gfx.scale;
        d.is.whole(&d.is.tone).hit(&d.hits, ((x - d.area.x) / sc, (y - d.area.y) / sc))
    }

    /// The wallpaper's colour at a spot of the page, about the size of a
    /// fingertip's.
    pub fn colour(&self, x: f32, y: f32) -> Option<[f32; 3]> {
        let (px, w, h, at) = self.backdrop.as_ref()?;
        let (w, h) = (*w as i32, *h as i32);
        let (cx, cy) = (((x - at.x) / at.w.max(1.0) * w as f32) as i32, ((y - at.y) / at.h.max(1.0) * h as f32) as i32);
        let mut sum = [0.0f32; 3];
        let mut n = 0.0;
        for j in cy - 2..=cy + 2 {
            for i in cx - 2..=cx + 2 {
                if (0..w).contains(&i) && (0..h).contains(&j)
                    && let Some(p) = px.get((j * w + i) as usize * 4..)
                    && p.len() >= 3
                {
                    (0..3).for_each(|k| sum[k] += f32::from(p[2 - k]));
                    n += 1.0;
                }
            }
        }
        (n > 0.0).then(|| sum.map(|v| (v / n).round()))
    }

    /// What the page shows, as BGRA rows.
    #[cfg(test)]
    pub fn shown(&self) -> Vec<u8> {
        self.gfx.shown()
    }

    /// Draws the page: the picture, the widgets, and what's chosen.
    pub fn draw(&mut self, v: &View) {
        let size = (self.rect.2 as f32, self.rect.3 as f32);
        let g = &self.gfx;
        if self.picture.is_none()
            && let Some((pixels, w, h, _)) = &self.backdrop
        {
            self.picture = g.bitmap(pixels, *w, *h);
        }
        if std::mem::take(&mut self.stale) {
            self.drawn.clear();
        }
        self.dirty = false;
        self.stock.fit(g, v.widgets.iter(), v.reading, v.fills, v.facts.feed.playing.as_ref(), size);
        self.drawn.retain(|id, _| v.widgets.iter().any(|w| w.id == *id));
        let sc = g.scale;
        for is in &v.widgets {
            if self.drawn.get(&is.id).is_some_and(|d| d.is == *is) {
                continue;
            }
            let area = is.area(&is.tone, is.rect.centre(), sc);
            let pass = Pass { facts: v.facts, stock: &self.stock, tone: &is.tone, into: 0.0, covered: true, at: (area.x, area.y) };
            let mut hits = Vec::new();
            if let Some(bitmap) = g.offscreen(area.w / sc, area.h / sc, |g| hits = scene::draw(g, is, &pass, None)) {
                self.drawn.insert(is.id, Drawn { is: is.clone(), bitmap, area, hits });
            }
        }
        let (sw, sh) = (size.0 / sc, size.1 / sc);
        g.begin();
        g.fill_round(rect(0.0, 0.0, sw, sh), 0.0, DARK, 1.0);
        if let (Some(p), Some((_, _, _, at))) = (&self.picture, &self.backdrop) {
            g.picture(p, rect(at.x / sc, at.y / sc, at.w / sc, at.h / sc), 1.0);
        }
        for w in &v.widgets {
            if let Some(b) = self.drawn.get(&w.id) {
                let (dx, dy, alpha) = (v.at)(w.id);
                g.picture(&b.bitmap, d_of(&Rect::new(b.area.x + dx, b.area.y + dy, b.area.w, b.area.h), sc), w.tone.opacity * alpha);
            }
        }
        if !v.trying {
            let line = |r: &Rect, alpha: f32| {
                let r = r.grown(6.0 * sc);
                g.stroke_round(d_of(&r, sc), 4.0, DARK, 0.5 * alpha, 3.5);
                g.stroke_round(d_of(&r, sc), 4.0, LIGHT, alpha, 1.5);
            };
            let box_of = |id: u64| {
                let (dx, dy, _) = (v.at)(id);
                v.widgets.iter().find(|w| w.id == id).map(|w| Rect::new(w.rect.x + dx, w.rect.y + dy, w.rect.w, w.rect.h))
            };
            if let Some(r) = self.over.filter(|id| v.chosen.as_ref().is_none_or(|f| f.id != *id)).and_then(box_of) {
                line(&r, 0.55);
            }
            for (x, y) in [(self.guides.x, None), (None, self.guides.y)] {
                if let Some(x) = x {
                    g.line((x / sc, 0.0), (x / sc, sh), GUIDE, 1.0, 1.0);
                }
                if let Some(y) = y {
                    g.line((0.0, y / sc), (sw, y / sc), GUIDE, 1.0, 1.0);
                }
            }
            if let Some(f) = &v.chosen
                && let Some(r) = box_of(f.id)
            {
                line(&r, 1.0);
                let around = r.grown(6.0 * sc);
                for grip in grips(f.panel).filter(|_| !f.locked) {
                    let (x, y) = grip_at(&around, grip);
                    g.circle(x / sc, y / sc, 7.5, DARK, 0.55);
                    g.circle(x / sc, y / sc, 6.5, v.accent, 1.0);
                    g.circle(x / sc, y / sc, 4.5, LIGHT, 1.0);
                }
                if let Some(says) = &f.says {
                    let below = around.bottom() / sc + 14.0;
                    let y = if below + 30.0 > sh { around.y / sc - 40.0 } else { below };
                    say(g, says, around.centre().0 / sc, y, (sw, sh), 14.0);
                }
            }
        }
        if let Some(word) = v.word {
            say(g, word, sw / 2.0, sh - 64.0, (sw, sh), 15.0);
        }
        if let Err(e) = g.end() {
            crate::log::warn(format!("desk: the editor wasn't drawn ({e})"));
        }
    }
}

fn d_of(r: &Rect, sc: f32) -> windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
    rect(r.x / sc, r.y / sc, r.w / sc, r.h / sc)
}

/// A few words on a dark ground, about `x` and from `y` down.
fn say(g: &Gfx, words: &str, x: f32, y: f32, (sw, _): (f32, f32), size: f32) {
    let Some(f) = g.format("Segoe UI Variable Text", "Segoe UI", 500, false, size, 0.0) else { return };
    let (w, h) = g.size_of(words, &f);
    let (w, h) = (w + 28.0, h + 14.0);
    let r = rect((x - w / 2.0).clamp(8.0, (sw - w - 8.0).max(8.0)), y.max(8.0), w, h);
    g.fill_round(r, 9.0, DARK, 0.94);
    g.center(words, &f, r, LIGHT, 1.0);
}

#[cfg(test)]
mod tests {
    use super::worth_returning;

    #[test]
    fn the_keyboard_goes_back_to_an_app_never_to_the_desktop_or_our_own_tools() {
        assert!(worth_returning("Chrome_WidgetWin_1", false, false), "an app");
        assert!(worth_returning("Notepad", false, true), "another app's tool window");
        assert!(worth_returning("NightSky-desk-stage", true, false), "an ordinary window of this process");
        assert!(!worth_returning("Progman", false, false), "the desktop");
        assert!(!worth_returning("WorkerW", false, false), "the desktop");
        assert!(!worth_returning("Shell_TrayWnd", false, false), "the taskbar");
        assert!(!worth_returning("NightSkyDeskEditor", true, true), "the editor's own page");
        assert!(!worth_returning("NightSkyWheel", true, true), "a tool window of ours");
    }

    #[test]
    fn a_widget_has_handles_on_its_corners_and_a_panel_on_its_edges_too() {
        use super::{grip_at, grips};
        let r = nightsky_widgets::Rect::new(10.0, 20.0, 100.0, 40.0);
        let at: Vec<_> = grips(false).map(|g| grip_at(&r, g)).collect();
        assert_eq!(at, [(10.0, 20.0), (110.0, 20.0), (10.0, 60.0), (110.0, 60.0)]);
        assert_eq!(grips(true).count(), 8);
    }

    #[test]
    fn a_window_hidden_since_the_editor_opened_doesnt_get_the_keyboard_back() {
        use super::gives_back;
        assert!(gives_back(true, true), "shown then and now");
        assert!(!gives_back(true, false), "hidden since: gone to the tray, say");
        assert!(gives_back(false, false), "never shown (a program started hidden): as it was");
        assert!(gives_back(false, true), "shown since");
    }

    #[test]
    fn the_pages_close_once_another_window_has_the_keyboard_or_the_wait_is_over() {
        use super::may_close;
        let pages = [0x10, 0x20];
        assert!(!may_close(0, &pages, false), "the switch is under way: nothing in front");
        assert!(!may_close(0x10, &pages, false), "not started: a page in front");
        assert!(may_close(0x99, &pages, false), "the app, or another window, has it");
        assert!(may_close(0, &pages, true), "the wait is over");
        assert!(may_close(0x10, &pages, true), "the wait is over");
    }
}
