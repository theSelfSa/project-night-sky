//! Themed pointers for the private ones apps carry in their own files, such as
//! the panel divider in Chromium and Electron apps. Replacing Windows' shared
//! pointers doesn't reach those, and no code goes into any app to do it.
//!
//! Windows announces every change of pointer. When an app has just put up a
//! pointer whose shape is one of ours, a thread of its own, owning no windows,
//! joins the input of the thread that set it and sets ours in its place. It
//! stays joined while the pointer stays private, because an app sets its pointer
//! again on every move, and lets go the moment a shared pointer shows or the
//! shape isn't one it knows. Anything it doesn't know is left strictly alone.
//!
//! Nothing runs while nothing changes: no polling and no timers.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nightsky_theme::pointer::Role;
use nightsky_theme::pointer::shape::{self, Signature, Silhouette};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ, RGBQUAD, ReleaseDC,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId, GetProcessIdOfThread, OpenThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, EVENT_OBJECT_NAMECHANGE, GA_ROOT, GetAncestor, GetCursorInfo, GetIconInfoExW, GetMessageW, GetWindowThreadProcessId, HCURSOR, HICON, ICONINFOEXW, IDC_ARROW, LoadCursorW,
    MSG, OBJID_CURSOR, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetCursor, WINEVENT_OUTOFCONTEXT, WM_APP, WM_QUIT, WM_USER, WindowFromPoint,
};
use windows::core::PCWSTR;

use crate::pointers::Cursor;
use crate::{focus, window};

/// How long a thread that couldn't be joined, such as an administrator window's,
/// is left alone before it's worth trying again.
const LEFT_ALONE: Duration = Duration::from_secs(5);

/// Shapes remembered, by handle. Apps that make pointers as they go could
/// otherwise grow this for as long as Project Night Sky runs.
const MOST_REMEMBERED: usize = 2048;

/// Different shapes written to the log, for the same reason.
const MOST_TOLD: usize = 512;

/// A new set is waiting.
const NEW_SET: u32 = WM_APP + 1;
/// The PC was locked or unlocked.
const PAUSE_CHANGED: u32 = WM_APP + 2;

/// Project Night Sky's own programs, whose windows are never touched.
const OURS: [&str; 2] = ["nightskyd.exe", "nightsky-settings.exe"];

/// While the PC is locked nothing is joined.
static PAUSED: AtomicBool = AtomicBool::new(false);

/// What the pointer turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// A pointer Windows shares, nothing at all, or a shape nobody knows.
    Plain,
    /// One of ours, set here.
    Ours,
    Known(Role),
}

/// What to do about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    LetGo(u32),
    /// Joined to the right thread already: put ours up.
    Show,
    /// Let go of `from`, if anything, and try `to`, then say how it went.
    Join { from: Option<u32>, to: u32 },
}

/// Which thread is joined, and which ones won't be for now.
#[derive(Debug, Default)]
struct Tether {
    held: Option<u32>,
    refused: Vec<(u32, Instant)>,
}

impl Tether {
    fn let_go(&mut self) -> Step {
        self.held.take().map_or(Step::Nothing, Step::LetGo)
    }

    /// The pointer changed. `thread` set it; 0 when that isn't known.
    fn next(&mut self, seen: Seen, thread: u32, paused: bool, now: Instant) -> Step {
        match seen {
            Seen::Ours => Step::Nothing,
            Seen::Plain => self.let_go(),
            Seen::Known(_) if paused => self.let_go(),
            Seen::Known(_) if thread == 0 => {
                if self.held.is_some() {
                    Step::Show
                } else {
                    Step::Nothing
                }
            }
            Seen::Known(_) if self.held == Some(thread) => Step::Show,
            Seen::Known(_) if self.refuses(thread, now) => self.let_go(),
            Seen::Known(_) => Step::Join { from: self.held.take(), to: thread },
        }
    }

    fn refuses(&self, thread: u32, now: Instant) -> bool {
        self.refused.iter().any(|(who, when)| *who == thread && now.duration_since(*when) < LEFT_ALONE)
    }

    /// How a [`Step::Join`] went.
    fn joined(&mut self, thread: u32, worked: bool, now: Instant) {
        if worked {
            self.held = Some(thread);
        } else {
            self.refused.retain(|(who, when)| *who != thread && now.duration_since(*when) < LEFT_ALONE);
            self.refused.push((thread, now));
        }
    }
}

/// A bit of a one-bit bitmap, first row at the top.
fn bit(rows: &[u8], stride: usize, x: usize, y: usize) -> bool {
    rows[y * stride + x / 8] & (0x80 >> (x % 8)) != 0
}

/// Below this a pixel counts as dark ink, on a scale of 0 to 255.
const DARK: u32 = 96;

/// An old pointer in two colours: a mask of what's see-through, then under it
/// one of what's drawn or, over see-through, turned to its opposite. Turned
/// pixels show up against anything, so they count as showing but not as dark.
fn two_colour_outline(width: usize, height: usize, rows: &[u8], stride: usize) -> Silhouette {
    let cells = || (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let solid = cells().map(|(x, y)| !bit(rows, stride, x, y) || bit(rows, stride, x, y + height)).collect();
    let dark = cells().map(|(x, y)| !bit(rows, stride, x, y) && !bit(rows, stride, x, y + height)).collect();
    Silhouette { width, height, solid, dark }
}

/// A pointer in colour. With no see-through levels at all, it's the mask that
/// says what shows.
fn colour_outline(width: usize, height: usize, pixels: &[u32], mask: &[u8], stride: usize) -> Silhouette {
    let levels = pixels.iter().any(|p| p >> 24 != 0);
    let cells = || (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let shows = |x: usize, y: usize| {
        let pixel = pixels[y * width + x];
        if levels { pixel >> 24 >= 128 } else { !bit(mask, stride, x, y) || pixel & 0x00FF_FFFF != 0 }
    };
    let solid = cells().map(|(x, y)| shows(x, y)).collect();
    let dark = cells()
        .map(|(x, y)| {
            let pixel = pixels[y * width + x];
            let light = (pixel >> 16 & 255) * 3 + (pixel >> 8 & 255) * 6 + (pixel & 255);
            shows(x, y) && light < DARK * 10
        })
        .collect();
    Silhouette { width, height, solid, dark }
}

fn size_of_bitmap(bitmap: HBITMAP) -> Option<(usize, usize)> {
    let mut info = BITMAP::default();
    // SAFETY: fills a struct of the size given.
    let got = unsafe { GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) };
    (got != 0 && info.bmWidth > 0 && info.bmHeight > 0).then_some((info.bmWidth as usize, info.bmHeight as usize))
}

/// A header asking for rows from the top down.
fn header(width: usize, height: usize, depth: u16) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width as i32, biHeight: -(height as i32), biPlanes: 1, biBitCount: depth, biCompression: BI_RGB.0, ..Default::default() }
}

/// A mask's rows, one bit a pixel, and how long a row is.
fn mask_rows(dc: HDC, mask: HBITMAP, width: usize, height: usize) -> Option<(Vec<u8>, usize)> {
    #[repr(C)]
    struct TwoColours {
        header: BITMAPINFOHEADER,
        colours: [RGBQUAD; 2],
    }
    let stride = width.div_ceil(32) * 4;
    let mut rows = vec![0u8; stride * height];
    let mut info = TwoColours { header: header(width, height, 1), colours: [RGBQUAD::default(); 2] };
    // SAFETY: `rows` holds what `info` asks for, and `info` has room for a
    // two-colour table.
    let lines = unsafe { GetDIBits(dc, mask, 0, height as u32, Some(rows.as_mut_ptr().cast()), (&raw mut info).cast(), DIB_RGB_COLORS) };
    (lines == height as i32).then_some((rows, stride))
}

fn colour_pixels(dc: HDC, colour: HBITMAP, width: usize, height: usize) -> Option<Vec<u32>> {
    let mut pixels = vec![0u32; width * height];
    let mut info = BITMAPINFO { bmiHeader: header(width, height, 32), ..Default::default() };
    // SAFETY: `pixels` holds what `info` asks for.
    let lines = unsafe { GetDIBits(dc, colour, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) };
    (lines == height as i32).then_some(pixels)
}

fn read_outline(mask: HBITMAP, colour: Option<HBITMAP>) -> Option<Silhouette> {
    let (width, tall) = size_of_bitmap(mask)?;
    // SAFETY: the screen's device context, given back below.
    let dc = unsafe { GetDC(None) };
    let outline = (|| {
        let (rows, stride) = mask_rows(dc, mask, width, tall)?;
        match colour {
            Some(colour) => Some(colour_outline(width, tall, &colour_pixels(dc, colour, width, tall)?, &rows, stride)),
            // The two masks are one bitmap, one above the other.
            None => Some(two_colour_outline(width, tall / 2, &rows, stride)),
        }
    })();
    // SAFETY: taken above.
    unsafe { ReleaseDC(None, dc) };
    outline
}

/// What Windows can say about a pointer, whoever made it.
struct Picture {
    outline: Silhouette,
    /// The file it came from and its number there; empty and 0 if it was made
    /// by the app as it ran.
    module: String,
    resource: u16,
}

fn picture_of(cursor: HCURSOR) -> Option<Picture> {
    let mut info = ICONINFOEXW { cbSize: size_of::<ICONINFOEXW>() as u32, ..Default::default() };
    // SAFETY: fills a struct of the size it says. This works on another
    // process's pointer, and the two bitmaps it makes are this one's to delete.
    if !unsafe { GetIconInfoExW(HICON(cursor.0), &mut info) }.as_bool() {
        return None;
    }
    let colour = (!info.hbmColor.is_invalid()).then_some(info.hbmColor);
    let outline = read_outline(info.hbmMask, colour);
    // SAFETY: as above.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        if let Some(colour) = colour {
            let _ = DeleteObject(HGDIOBJ(colour.0));
        }
    }
    let end = info.szModName.iter().position(|c| *c == 0).unwrap_or(info.szModName.len());
    Some(Picture { outline: outline?, module: String::from_utf16_lossy(&info.szModName[..end]), resource: info.wResID })
}

/// The thread's own state. It's made there and ends there.
struct Watch {
    me: u32,
    shared: [isize; Role::SYSTEM.len()],
    set: Vec<(Role, Cursor)>,
    /// What each pointer seen so far turned out to be.
    known: HashMap<isize, Option<Role>>,
    told: HashSet<Signature>,
    tether: Tether,
    showing: Option<Role>,
    note: fn(String),
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

fn process_of_thread(thread: u32) -> Option<u32> {
    // SAFETY: the handle is closed before returning.
    unsafe {
        let handle = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, thread).ok()?;
        let pid = GetProcessIdOfThread(handle);
        let _ = CloseHandle(handle);
        (pid != 0).then_some(pid)
    }
}

fn one_of_ours(pid: u32) -> bool {
    // SAFETY: no arguments.
    pid == unsafe { GetCurrentProcessId() } || focus::exe_of(pid).is_some_and(|name| OURS.iter().any(|ours| name.eq_ignore_ascii_case(ours)))
}

/// Something that isn't to be touched has the pointer: Project Night Sky's own windows,
/// which includes the web view Settings hosts from another process, or a game
/// that draws its own.
fn off_limits(thread: u32, at: POINT) -> bool {
    if process_of_thread(thread).is_some_and(one_of_ours) {
        return true;
    }
    let mut pid = 0;
    // SAFETY: plain window queries, on a window that may be gone by now.
    unsafe { GetWindowThreadProcessId(GetAncestor(WindowFromPoint(at), GA_ROOT), Some(&mut pid)) };
    if one_of_ours(pid) {
        return true;
    }
    // SAFETY: no arguments.
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(state) if state == QUNS_RUNNING_D3D_FULL_SCREEN) || window::front().is_some_and(focus::looks_like_game)
}

/// The handles of the pointers Windows shares.
fn shared_pointers() -> [isize; Role::SYSTEM.len()] {
    Role::SYSTEM.map(|role| {
        let id = role.system_id().unwrap_or_default() as usize;
        // SAFETY: Windows' own pointers, by number. The handles are shared.
        unsafe { LoadCursorW(None, PCWSTR(id as *const u16)) }.map_or(0, |cursor| cursor.0 as isize)
    })
}

impl Watch {
    fn new(set: Vec<(Role, Cursor)>, note: fn(String)) -> Self {
        // SAFETY: no arguments.
        let me = unsafe { GetCurrentThreadId() };
        Self { me, shared: shared_pointers(), set, known: HashMap::new(), told: HashSet::new(), tether: Tether::default(), showing: None, note }
    }

    fn is_ours(&self, cursor: isize) -> bool {
        self.set.iter().any(|(_, ours)| ours.handle().0 as isize == cursor)
    }

    /// The thread to join. A thread can't join itself, and hears of its own
    /// pointers too, so then it's the window under the pointer, unless a
    /// thread is joined already.
    fn setter(&self, thread: u32, at: POINT) -> u32 {
        if thread != 0 && thread != self.me {
            return thread;
        }
        if self.tether.held.is_some() {
            return 0;
        }
        // SAFETY: plain window queries, on a window that may be gone by now.
        unsafe { GetWindowThreadProcessId(WindowFromPoint(at), None) }
    }

    /// Works out a pointer once, and says so once for each new shape.
    fn shape(&mut self, cursor: HCURSOR, thread: u32, at: POINT) -> Option<Role> {
        let key = cursor.0 as isize;
        if let Some(role) = self.known.get(&key) {
            return *role;
        }
        let picture = picture_of(cursor)?;
        let signature = picture.outline.signature();
        let role = shape::identify(&signature);
        if self.known.len() >= MOST_REMEMBERED {
            self.known.clear();
        }
        self.known.insert(key, role);
        if self.told.len() < MOST_TOLD && self.told.insert(signature) {
            let app = process_of_thread(self.setter(thread, at)).and_then(focus::exe_of).unwrap_or_else(|| "an app".into());
            (self.note)(match role {
                Some(role) => format!("pointers: {app} shows {}, themed", role.name()),
                None => format!("pointers: {app} has its own, left alone: {} #{}", picture.module, picture.resource),
            });
        }
        role
    }

    /// The pointer changed. Nearly always to one of Windows' own, which ends
    /// on the first few lines here.
    fn changed(&mut self, thread: u32) {
        let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        // SAFETY: fills a struct of the size it says.
        let showing = unsafe { GetCursorInfo(&mut info) }.is_ok() && info.flags == CURSOR_SHOWING;
        let handle = info.hCursor.0 as isize;
        let seen = if !showing || self.shared.contains(&handle) {
            Seen::Plain
        } else if self.is_ours(handle) {
            Seen::Ours
        } else {
            self.shape(info.hCursor, thread, info.ptScreenPos).map_or(Seen::Plain, Seen::Known)
        };
        let thread = if matches!(seen, Seen::Known(_)) { self.setter(thread, info.ptScreenPos) } else { thread };
        let now = Instant::now();
        match self.tether.next(seen, thread, PAUSED.load(Ordering::Acquire), now) {
            Step::Nothing => {}
            Step::LetGo(held) => self.release(held),
            Step::Show => self.show(seen),
            Step::Join { from, to } => {
                if let Some(held) = from {
                    self.release(held);
                }
                let worked = !off_limits(to, info.ptScreenPos) && self.attach(to);
                self.tether.joined(to, worked, now);
                if worked {
                    self.show(seen);
                }
            }
        }
    }

    fn attach(&self, thread: u32) -> bool {
        // SAFETY: this thread owns no windows. Windows refuses a thread it may
        // not join, such as an administrator window's.
        unsafe { AttachThreadInput(self.me, thread, true) }.as_bool()
    }

    fn release(&mut self, thread: u32) {
        self.showing = None;
        // SAFETY: undoes `attach`; a thread that has ended has undone it already.
        let _ = unsafe { AttachThreadInput(self.me, thread, false) };
    }

    fn show(&mut self, seen: Seen) {
        let Seen::Known(role) = seen else { return };
        if let Some((_, cursor)) = self.set.iter().find(|(ours, _)| *ours == role) {
            self.showing = Some(role);
            // SAFETY: this set stays alive until it's replaced, which puts up
            // the next one first, or until `part` has taken it down.
            unsafe { SetCursor(Some(cursor.handle())) };
        }
    }

    /// Lets go of any thread. The app's next move brings back its own pointer;
    /// until then it must not be left holding one that is about to go.
    fn part(&mut self) {
        if let Step::LetGo(held) = self.tether.let_go() {
            if self.showing.is_some() {
                // SAFETY: Windows' own arrow, which never goes away.
                unsafe { SetCursor(LoadCursorW(None, IDC_ARROW).ok()) };
            }
            self.release(held);
        }
    }

    /// Ours on screen moves to the new set before the old one goes.
    fn swap(&mut self, set: Vec<(Role, Cursor)>) {
        let _old = std::mem::replace(&mut self.set, set);
        self.shared = shared_pointers();
        if let Some(role) = self.showing {
            self.show(Seen::Known(role));
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.part();
    }
}

/// Runs on this thread, from inside its message loop.
unsafe extern "system" fn heard(_: HWINEVENTHOOK, _: u32, _: HWND, object: i32, _: i32, thread: u32, _: u32) {
    if object != OBJID_CURSOR.0 {
        return;
    }
    let _ = WATCH.try_with(|watch| {
        if let Ok(mut watch) = watch.try_borrow_mut()
            && let Some(watch) = watch.as_mut()
        {
            watch.changed(thread);
        }
    });
}

type Inbox = Arc<Mutex<Option<Vec<(Role, Cursor)>>>>;

fn run(inbox: &Inbox, note: fn(String), ready: &Sender<Option<u32>>) {
    let mut message = MSG::default();
    // SAFETY: gives this thread its message queue, which posting needs, and
    // keeps it ahead of the pointer it's answering.
    unsafe {
        let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let set = inbox.lock().unwrap_or_else(|p| p.into_inner()).take().unwrap_or_default();
    // SAFETY: `heard` stays for as long as the program does.
    let hook = unsafe { SetWinEventHook(EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT) };
    if hook.is_invalid() {
        let _ = ready.send(None);
        return;
    }
    let watch = Watch::new(set, note);
    let me = watch.me;
    WATCH.with_borrow_mut(|slot| *slot = Some(watch));
    let _ = ready.send(Some(me));
    // SAFETY: an ordinary message loop. A hook's calls arrive inside it.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            NEW_SET => {
                if let Some(set) = inbox.lock().unwrap_or_else(|p| p.into_inner()).take() {
                    WATCH.with_borrow_mut(|watch| {
                        if let Some(watch) = watch {
                            watch.swap(set);
                        }
                    });
                }
            }
            PAUSE_CHANGED if PAUSED.load(Ordering::Acquire) => WATCH.with_borrow_mut(|watch| {
                if let Some(watch) = watch {
                    watch.part();
                }
            }),
            _ => {}
        }
    }
    // SAFETY: the hook set above.
    let _ = unsafe { UnhookWinEvent(hook) };
    WATCH.with_borrow_mut(|slot| *slot = None);
}

/// The thread, while it runs.
struct Running {
    thread: u32,
    inbox: Inbox,
    /// Closes when the thread has ended.
    ended: Receiver<()>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|p| p.into_inner())
}

/// Starts theming apps' private pointers, or moves to this set if it's running
/// already. `note` hears about each new shape, on the thread that keeps the
/// pointers moving, so it must not wait on anything.
pub fn start(set: &[(Role, PathBuf)], note: fn(String)) -> Result<(), String> {
    let cursors = set.iter().map(|(role, path)| Cursor::load(path).map(|cursor| (*role, cursor)).map_err(|e| format!("{}: {e}", role.name()))).collect::<Result<Vec<_>, _>>()?;
    let mut running = running();
    if let Some(now) = running.as_ref() {
        *now.inbox.lock().unwrap_or_else(|p| p.into_inner()) = Some(cursors);
        // SAFETY: a thread of this process, with a queue since before it was recorded.
        return unsafe { PostThreadMessageW(now.thread, NEW_SET, WPARAM(0), LPARAM(0)) }.map_err(|e| e.to_string());
    }
    let inbox: Inbox = Arc::new(Mutex::new(Some(cursors)));
    let theirs = inbox.clone();
    let (ready, answer) = mpsc::channel();
    let (end, ended) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("app-pointers".into())
        .spawn(move || {
            let _end = end;
            run(&theirs, note, &ready);
        })
        .map_err(|e| e.to_string())?;
    let thread = answer.recv_timeout(Duration::from_secs(5)).ok().flatten().ok_or("the hook on pointer changes couldn't be set")?;
    *running = Some(Running { thread, inbox, ended });
    Ok(())
}

/// Stops, lets go of any thread and destroys the pointers it loaded. It doesn't
/// wait long: the end of the thread does the same if this gets no further.
pub fn stop() {
    let stopping = running().take();
    if let Some(now) = stopping {
        // SAFETY: as in `start`.
        if unsafe { PostThreadMessageW(now.thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
            let _ = now.ended.recv_timeout(Duration::from_secs(1));
        }
    }
}

/// Lets go while the PC is locked, and stays off until told otherwise.
pub fn pause(paused: bool) {
    PAUSED.store(paused, Ordering::Release);
    if let Some(now) = running().as_ref() {
        // SAFETY: as in `start`.
        let _ = unsafe { PostThreadMessageW(now.thread, PAUSE_CHANGED, WPARAM(0), LPARAM(0)) };
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use windows::Win32::Foundation::{HINSTANCE, HMODULE};
    use windows::Win32::System::LibraryLoader::{EnumResourceNamesW, LOAD_LIBRARY_FLAGS, LoadLibraryExW};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyCursor, IMAGE_CURSOR, IMAGE_FLAGS, LR_LOADFROMFILE, LoadImageW};
    use windows::core::{BOOL, HSTRING};

    use super::*;

    /// How close one copy has to be to stand for another in the table, by
    /// shape and bit by bit: the drag pointers differ by little else.
    const DUPLICATE: u32 = 3;
    const DUPLICATE_BITS: u32 = 48;

    fn references() -> Vec<(String, Vec<(u16, Role)>)> {
        use Role::*;
        let comctl = std::fs::read_dir(r"C:\Windows\WinSxS")
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("amd64_microsoft.windows.common-controls_6595b64144ccf1df_6"))
            .max()
            .unwrap()
            .join("comctl32.dll");
        vec![
            (
                r"C:\Program Files\WindowsApps\Claude_4.23118.0.0_x64__pzs8sxrjxfjjc\app\claude.exe".into(),
                vec![
                    (49580, Alias), (49581, Cell), (49582, ColResize), (49583, Copy), (49584, Grab), (49585, Grabbing), (49586, Pan), (49587, Pan), (49588, Pan), (49589, Pan), (49590, Pan), (49591, Pan), (49592, Pan), (49593, Pan), (49594, Pan), (49595, Pan), (49596, Pan), (49597, RowResize), (49598, VerticalText), (49599, ZoomIn), (49600, ZoomOut),
                ],
            ),
            (
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".into(),
                vec![
                    (60070, Alias), (60071, Cell), (60072, ColResize), (60073, Copy), (60074, Grab), (60075, Grabbing), (60076, Cross), (60077, Pan), (60078, Pan), (60079, Pan), (60080, Pan), (60081, Pan), (60082, Pan), (60083, Pan), (60084, Pan), (60085, Pan), (60086, Pan), (60087, Pan), (60088, RowResize), (60089, VerticalText), (60090, ZoomIn), (60091, ZoomOut),
                ],
            ),
            (
                r"C:\Program Files\Zen Browser\xul.dll".into(),
                vec![(4101, Grab), (4102, Grabbing), (4103, Cell), (4104, Copy), (4105, Alias), (4106, ZoomIn), (4107, ZoomOut), (4108, ColResize), (4109, RowResize), (4110, VerticalText)],
            ),
            (
                comctl.to_string_lossy().into_owned(),
                vec![(102, DragMove), (104, Copy), (106, ColResize), (107, ColResize), (108, Link), (109, Pan), (110, Pan), (111, Pan), (112, Pan), (113, Pan), (114, Pan), (115, Pan), (116, Pan), (117, Pan), (118, Pan), (119, Pan), (135, RowResize)],
            ),
            (r"C:\Windows\System32\ExplorerFrame.dll".into(), vec![(103, No), (512, ColResize)]),
            (r"C:\Windows\System32\ole32.dll".into(), vec![(1, No), (2, DragMove), (3, DragCopy), (4, DragLink), (5, DragMove), (6, DragCopy), (7, DragLink)]),
        ]
    }

    fn outline(module: HMODULE, id: u16, size: i32) -> Silhouette {
        // SAFETY: a resource of a loaded module; the copy is destroyed below.
        let image = unsafe { LoadImageW(Some(HINSTANCE(module.0)), PCWSTR(id as usize as *const u16), IMAGE_CURSOR, size, size, IMAGE_FLAGS(0)) }.unwrap();
        let picture = picture_of(HCURSOR(image.0)).unwrap();
        let _ = unsafe { DestroyCursor(HCURSOR(image.0)) };
        picture.outline
    }

    /// Stretched copies drift, so the table holds the sizes Windows really
    /// loads: 100% to 300% display scale, in the common steps.
    const MADE_AT: [i32; 6] = [32, 40, 48, 56, 64, 96];

    const NOW: u32 = 7;
    const OTHER: u32 = 8;

    #[test]
    fn a_known_shape_joins_the_thread_that_set_it() {
        let mut tether = Tether::default();
        let now = Instant::now();
        assert_eq!(tether.next(Seen::Known(Role::ColResize), NOW, false, now), Step::Join { from: None, to: NOW });
        tether.joined(NOW, true, now);
        assert_eq!(tether.held, Some(NOW));
    }

    #[test]
    fn while_the_pointer_stays_private_it_only_sets_ours_again() {
        let mut tether = Tether { held: Some(NOW), ..Default::default() };
        let now = Instant::now();
        for _ in 0..3 {
            assert_eq!(tether.next(Seen::Known(Role::ColResize), NOW, false, now), Step::Show);
            assert_eq!(tether.next(Seen::Ours, NOW, false, now), Step::Nothing);
        }
        assert_eq!(tether.held, Some(NOW));
    }

    #[test]
    fn a_shared_pointer_or_an_unknown_shape_lets_go_at_once() {
        let mut tether = Tether { held: Some(NOW), ..Default::default() };
        assert_eq!(tether.next(Seen::Plain, NOW, false, Instant::now()), Step::LetGo(NOW));
        assert_eq!(tether.held, None);
        assert_eq!(tether.next(Seen::Plain, NOW, false, Instant::now()), Step::Nothing);
    }

    #[test]
    fn another_thread_takes_over_from_the_first() {
        let mut tether = Tether { held: Some(NOW), ..Default::default() };
        assert_eq!(tether.next(Seen::Known(Role::Grab), OTHER, false, Instant::now()), Step::Join { from: Some(NOW), to: OTHER });
        assert_eq!(tether.held, None);
    }

    #[test]
    fn a_thread_that_refuses_is_left_alone_for_a_while() {
        let mut tether = Tether::default();
        let then = Instant::now();
        assert!(matches!(tether.next(Seen::Known(Role::Grab), NOW, false, then), Step::Join { .. }));
        tether.joined(NOW, false, then);
        assert_eq!(tether.held, None);
        assert_eq!(tether.next(Seen::Known(Role::Grab), NOW, false, then + LEFT_ALONE / 2), Step::Nothing);
        assert_eq!(tether.next(Seen::Known(Role::Grab), NOW, false, then + LEFT_ALONE), Step::Join { from: None, to: NOW });
    }

    #[test]
    fn being_refused_elsewhere_still_lets_go_of_the_last_thread() {
        let then = Instant::now();
        let mut tether = Tether { held: Some(NOW), refused: vec![(OTHER, then)] };
        assert_eq!(tether.next(Seen::Known(Role::Grab), OTHER, false, then), Step::LetGo(NOW));
    }

    #[test]
    fn refusals_are_forgotten_rather_than_kept_for_ever() {
        let then = Instant::now();
        let mut tether = Tether::default();
        for thread in 0..50 {
            tether.joined(thread, false, then);
        }
        tether.joined(99, false, then + LEFT_ALONE);
        assert_eq!(tether.refused.len(), 1);
    }

    #[test]
    fn nothing_is_joined_while_locked() {
        let mut tether = Tether::default();
        assert_eq!(tether.next(Seen::Known(Role::Grab), NOW, true, Instant::now()), Step::Nothing);
        let mut tether = Tether { held: Some(NOW), ..Default::default() };
        assert_eq!(tether.next(Seen::Known(Role::Grab), NOW, true, Instant::now()), Step::LetGo(NOW));
    }

    #[test]
    fn with_no_thread_to_go_on_it_keeps_what_it_has() {
        let mut tether = Tether { held: Some(NOW), ..Default::default() };
        assert_eq!(tether.next(Seen::Known(Role::Grab), 0, false, Instant::now()), Step::Show);
        assert_eq!(tether.held, Some(NOW));
        let mut tether = Tether::default();
        assert_eq!(tether.next(Seen::Known(Role::Grab), 0, false, Instant::now()), Step::Nothing);
    }

    /// Two rows of four pixels, as a mask of what's see-through over one of
    /// what's drawn: black, white, turned, see-through.
    #[test]
    fn a_two_colour_pointer_shows_what_it_draws_and_what_it_turns() {
        let rows = [0b0011_0000, 0b0011_0000, 0b0110_0000, 0b0110_0000];
        let outline = two_colour_outline(4, 2, &rows, 1);
        assert_eq!(outline.solid[..4], [true, true, true, false]);
        assert_eq!(outline.dark[..4], [true, false, false, false]);
    }

    #[test]
    fn a_colour_pointer_goes_by_its_see_through_levels() {
        let pixels = [0xFF00_0000, 0xFFFF_FFFF, 0x2000_0000, 0x0000_0000];
        let outline = colour_outline(4, 1, &pixels, &[0b1111_0000], 1);
        assert_eq!(outline.solid, [true, true, false, false]);
        assert_eq!(outline.dark, [true, false, false, false]);
    }

    #[test]
    fn a_colour_pointer_with_no_levels_goes_by_its_mask() {
        let pixels = [0x0000_0000, 0x00FF_FFFF, 0x00FF_FFFF, 0x0000_0000];
        let outline = colour_outline(4, 1, &pixels, &[0b0111_0000], 1);
        assert_eq!(outline.solid, [true, true, true, false]);
        assert_eq!(outline.dark, [true, false, false, false]);
    }

    /// Only ever between this test's own threads.
    #[test]
    fn parting_really_lets_go_of_a_thread() {
        let (told, thread) = mpsc::channel();
        let other = std::thread::spawn(move || {
            let mut message = MSG::default();
            // SAFETY: makes this thread's queue, and waits on it until told to stop.
            unsafe {
                let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
                told.send(GetCurrentThreadId()).unwrap();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
            }
        });
        let thread = thread.recv().unwrap();
        let mut message = MSG::default();
        // SAFETY: this thread's queue.
        let _ = unsafe { PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE) };
        let mut watch = Watch::new(Vec::new(), |_| {});
        assert!(watch.attach(thread));
        watch.tether.joined(thread, true, Instant::now());
        watch.part();
        assert_eq!(watch.tether.held, None);
        // SAFETY: only says whether anything was joined, and nothing was.
        assert!(!unsafe { AttachThreadInput(watch.me, thread, false) }.as_bool());
        // SAFETY: the thread above, with its queue made.
        unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        other.join().unwrap();
    }

    /// Goes through the whole of it once, without a pointer having to change.
    #[test]
    #[ignore = "hooks the desktop for a moment"]
    fn starts_swaps_pauses_and_stops() {
        let root = std::env::temp_dir().join(format!("nightsky-app-pointers-{}", std::process::id()));
        let theme = nightsky_theme::resolve("section", &[], nightsky_theme::Mode::Dark).0;
        let dir = nightsky_theme::pointer::set(&theme, &root, || ()).unwrap();
        let set: Vec<_> = shape::roles().into_iter().map(|role| (role, dir.join(role.file()))).collect();
        start(&set, |_| {}).unwrap();
        start(&set, |_| {}).unwrap();
        pause(true);
        pause(false);
        stop();
        assert!(running().is_none());
        stop();
        start(&[(Role::Grab, dir.join("missing.cur"))], |_| {}).unwrap_err();
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn opened(file: &str) -> Option<HMODULE> {
        // SAFETY: loaded as data only, nothing in it runs. It stays loaded for the test.
        unsafe { LoadLibraryExW(&HSTRING::from(file), None, LOAD_LIBRARY_FLAGS(2)) }.ok()
    }

    /// Every reference on this PC at `sizes`: where it's from, its size, role and shape.
    fn reference_shapes(sizes: &[i32]) -> Vec<(String, i32, Role, Signature)> {
        let mut all = Vec::new();
        for (file, ids) in references() {
            let module = opened(&file).unwrap_or_else(|| panic!("{file}"));
            let short = file.rsplit('\\').next().unwrap();
            for (id, role) in ids {
                for size in sizes {
                    all.push((format!("{short} #{id}"), *size, role, outline(module, id, *size).signature()));
                }
            }
        }
        all
    }

    /// Run by hand when a browser changes its pointers:
    /// `cargo test -p nightsky-win --lib writes_the_table -- --ignored`.
    #[test]
    #[ignore = "reads pointers from apps installed on the owner's PC"]
    fn writes_the_table_of_known_shapes() {
        let mut kept: Vec<(Role, Signature)> = Vec::new();
        for (_, _, role, signature) in reference_shapes(&MADE_AT) {
            if !kept.iter().any(|(same, known)| *same == role && known.distance(&signature) <= DUPLICATE && known.exact(&signature) <= DUPLICATE_BITS) {
                kept.push((role, signature));
            }
        }
        kept.sort_by_key(|(role, _)| role.name());
        let rows = |plane: &[u32]| plane.iter().map(|row| format!("{row:#x}")).collect::<Vec<_>>().join(", ");
        let mut out = String::from("//! Made by `writes_the_table_of_known_shapes`, a test in nightsky-win, from the\n//! pointers listed there. Nothing here reads those files when Project Night Sky runs.\n\nuse super::GRID;\nuse crate::pointer::Role;\n\n#[rustfmt::skip]\npub(super) const SHAPES: &[(Role, [u32; GRID], [u32; GRID])] = &[\n");
        for (role, signature) in &kept {
            out += &format!("    (Role::{role:?}, [{}], [{}]),\n", rows(&signature.solid), rows(&signature.dark));
        }
        out += "];\n";
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/../nightsky-theme/src/pointer/shape/table.rs"), out).unwrap();
        println!("{} shapes", kept.len());
    }

    #[test]
    #[ignore = "reads pointers from apps installed on the owner's PC"]
    fn every_reference_is_known_at_every_size() {
        let mut wrong = Vec::new();
        let mut tally: HashMap<&str, usize> = HashMap::new();
        for (name, size, role, signature) in reference_shapes(&[32, 40, 48]) {
            let found = shape::identify(&signature);
            if found != Some(role) {
                wrong.push(format!("{name} at {size}: {} but {found:?}", role.name()));
            }
            *tally.entry(role.name()).or_default() += 1;
        }
        let mut lines: Vec<_> = tally.into_iter().collect();
        lines.sort();
        println!("{lines:?}");
        for size in [36, 56, 72, 80, 128] {
            let shapes = reference_shapes(&[size]);
            let missed: Vec<_> = shapes.iter().filter(|(_, _, role, signature)| shape::identify(signature) != Some(*role)).map(|(name, _, role, signature)| format!("{name} {} {:?}", role.name(), shape::identify(signature))).collect();
            println!("at {size}, {} of {} missed: {missed:?}", missed.len(), shapes.len());
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    unsafe extern "system" fn found(_: HMODULE, _: PCWSTR, name: PCWSTR, list: isize) -> BOOL {
        let number = name.0 as usize;
        if number < 0x1_0000 {
            // SAFETY: the list given to the call below.
            unsafe { (*(list as *mut Vec<u16>)).push(number as u16) };
        }
        true.into()
    }

    fn cursors_in(file: &Path) -> Vec<u16> {
        let Some(module) = opened(&file.to_string_lossy()) else { return Vec::new() };
        let mut ids: Vec<u16> = Vec::new();
        // SAFETY: the list outlives the call, and 12 asks for groups of cursors.
        let _ = unsafe { EnumResourceNamesW(Some(module), PCWSTR(12 as *const u16), Some(found), &raw mut ids as isize) };
        ids
    }

    fn files_in(folder: &str, kinds: &[&str]) -> Vec<PathBuf> {
        std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| kinds.iter().any(|k| x.eq_ignore_ascii_case(k)))).collect()
    }

    /// Every other pointer on this PC. The arrows above all must not match,
    /// nor may anything but the plainly same shape.
    #[test]
    #[ignore = "reads every pointer on the owner's PC"]
    fn nothing_else_on_this_pc_is_mistaken_for_one() {
        let known: Vec<(String, Vec<u16>)> = references().into_iter().map(|(file, ids)| (file.rsplit('\\').next().unwrap().to_lowercase(), ids.iter().map(|(id, _)| *id).collect())).collect();
        let mut seen = 0;
        let mut matched = Vec::new();
        let mut near = Vec::new();
        let mut look = |name: String, signature: Signature| {
            seen += 1;
            if let Some(role) = shape::identify(&signature) {
                matched.push(format!("{name}: {}", role.name()));
            } else if let Some((role, far)) = shape::nearest(&signature)
                && far <= 40
            {
                near.push((far, name, role.name()));
            }
        };
        for file in files_in(r"C:\Windows\Cursors", &["cur", "ani"]) {
            for size in [32, 48] {
                // SAFETY: as in `Cursor::load`, destroyed below.
                let Ok(image) = (unsafe { LoadImageW(None, &HSTRING::from(file.as_os_str()), IMAGE_CURSOR, size, size, LR_LOADFROMFILE) }) else { continue };
                if let Some(picture) = picture_of(HCURSOR(image.0)) {
                    look(format!("{} at {size}", file.file_name().unwrap().to_string_lossy()), picture.outline.signature());
                }
                let _ = unsafe { DestroyCursor(HCURSOR(image.0)) };
            }
        }
        for folder in [r"C:\Windows\System32", r"C:\Windows", r"C:\Windows\SysWOW64"] {
            for file in files_in(folder, &["dll", "exe", "ocx"]) {
                let short = file.file_name().unwrap().to_string_lossy().to_lowercase();
                let ids = cursors_in(&file);
                if ids.is_empty() {
                    continue;
                }
                let module = opened(&file.to_string_lossy()).unwrap();
                for id in ids {
                    if known.iter().any(|(name, ids)| *name == short && ids.contains(&id)) {
                        continue;
                    }
                    for size in [32, 48] {
                        // SAFETY: a resource of a loaded module; the copy is destroyed below.
                        let Ok(image) = (unsafe { LoadImageW(Some(HINSTANCE(module.0)), PCWSTR(id as usize as *const u16), IMAGE_CURSOR, size, size, IMAGE_FLAGS(0)) }) else { continue };
                        if let Some(picture) = picture_of(HCURSOR(image.0)) {
                            look(format!("{short} #{id} at {size}"), picture.outline.signature());
                        }
                        let _ = unsafe { DestroyCursor(HCURSOR(image.0)) };
                    }
                }
            }
        }
        near.sort();
        println!("{seen} looked at; matched:\n{}\nnear:\n{}", matched.join("\n"), near.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join("\n"));
        assert!(seen > 500);
        assert!(!matched.iter().any(|name| name.contains("arrow") || name.contains("busy") || name.contains("beam")), "{matched:#?}");
        assert!(!near.iter().any(|(_, name, _)| name.contains("arrow")), "{near:#?}");
    }
}
