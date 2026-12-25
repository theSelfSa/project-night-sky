//! Tray icons for a dock that replaces the taskbar. Apps send their icons to
//! the window of class `Shell_TrayWnd` that's highest on screen, so a hidden one
//! of ours sees everything and passes it on to the real taskbar unchanged, which
//! stays in charge. If Project Night Sky stops the window goes, and nothing has changed.
//!
//! To learn what's already there, starting broadcasts TaskbarCreated, and every
//! app adds its icon again. That doesn't double anything: the taskbar refuses a
//! second add of the same icon, and the list here keeps one entry for each
//! window and id. An icon goes when its app says so, or when its window is
//! found to be gone, which is all a crashed app leaves.

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HGDIOBJ, SelectObject,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DI_NORMAL, DefWindowProcW, DispatchMessageW, DrawIconEx, GetCursorPos, GetMessageW, GetWindowThreadProcessId, HICON, HWND_BROADCAST, HWND_TOPMOST, IsWindow, MSG, PostMessageW,
    ChangeWindowMessageFilterEx, MSGFLT_ALLOW, PostThreadMessageW, RegisterClassW, WM_CLOSE, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW, SetWindowPos, TranslateMessage, WM_COMMAND,
    WM_CONTEXTMENU,
    WM_COPYDATA, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSCOMMAND, WM_USER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

/// One icon, as an app last sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayIcon {
    pub owner: isize,
    pub id: u32,
    pub tip: String,
    /// 32 × 32 premultiplied BGRA pixels.
    pub pixels: Vec<u8>,
    /// Its tip is for the tray to show. An app on the newest interface that
    /// doesn't ask for this draws its own popup instead.
    pub shows_tip: bool,
    callback: u32,
    version: u32,
    /// The GUID it names itself by, which stands in for its window and number.
    guid: Option<[u8; 16]>,
}

/// How an icon was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left,
    /// The second click of a double-click: the first went as `Left`.
    Double,
    Right,
    /// Chosen without the mouse, as Enter does on the taskbar: at the icon's
    /// point on screen.
    Key(i32, i32),
    /// Its menu, asked for without the mouse: told as a right-click, at the
    /// icon's point on screen.
    Menu(i32, i32),
}

const SIZE: u32 = 32;
const SIGNATURE: u32 = 0x3475_3423;
// Where things are in what Shell_NotifyIcon sends (32-bit handles, even on 64-bit Windows).
const AT_MESSAGE: usize = 4;
const AT_OWNER: usize = 12;
const AT_ID: usize = 16;
const AT_FLAGS: usize = 20;
const AT_CALLBACK: usize = 24;
const AT_ICON: usize = 28;
const AT_TIP: usize = 32;
const AT_STATE: usize = 288;
const AT_STATE_MASK: usize = 292;
const AT_VERSION: usize = 808;
const AT_GUID: usize = 944;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const NIF_STATE: u32 = 8;
const NIF_GUID: u32 = 0x20;
const NIF_SHOWTIP: u32 = 0x80;
const NIS_HIDDEN: u32 = 1;
const NIN_SELECT: u32 = WM_USER;
const NIN_KEYSELECT: u32 = WM_USER + 1;
const NIN_POPUPOPEN: u32 = WM_USER + 6;
const NIN_POPUPCLOSE: u32 = WM_USER + 7;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDBLCLK: u32 = 0x0203;

static ICONS: Mutex<Vec<TrayIcon>> = Mutex::new(Vec::new());
static HIDDEN: Mutex<Vec<(isize, u32)>> = Mutex::new(Vec::new());
/// Icons their apps deleted: changing one of these isn't adding it back.
static DELETED: Mutex<Vec<(isize, u32)>> = Mutex::new(Vec::new());
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Where the dock is, which our window reports as its own: apps that look for
/// the taskbar to place something above it find the dock.
static BOUNDS: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);
/// The TaskbarCreated message, once registered.
static CREATED: AtomicU32 = AtomicU32::new(0);

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// A 32-bit handle as it was sent, made whole again: Windows widens them by
/// sign, so one with its top bit set only equals the real handle that way.
/// https://learn.microsoft.com/en-us/windows/win32/winprog64/interprocess-communication
fn handle(value: u32) -> isize {
    value as i32 as isize
}

fn read_text(data: &[u8], at: usize, chars: usize) -> String {
    let Some(bytes) = data.get(at..at + chars * 2) else { return String::new() };
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&wide)
}

/// The icon's pixels, drawn with its own transparency.
fn pixels_of(icon: isize) -> Option<Vec<u8>> {
    // SAFETY: GDI objects made and deleted here; the DIB's bits stay valid until then.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: SIZE as i32, biHeight: -(SIZE as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let drawn = DrawIconEx(dc, 0, 0, HICON(icon as *mut _), SIZE as i32, SIZE as i32, 0, None, DI_NORMAL).is_ok();
        let pixels = drawn.then(|| std::slice::from_raw_parts(bits as *const u8, (SIZE * SIZE * 4) as usize).to_vec());
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        let mut pixels = pixels?;
        crate::thumbs::fix_alpha(&mut pixels);
        Some(pixels)
    }
}

fn changed() {
    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    // SAFETY: posts to our own window; a stale handle only fails.
    let _ = unsafe { PostMessageW(Some(target), MESSAGE.load(Ordering::Relaxed), WPARAM(0), LPARAM(0)) };
}

/// Takes in one Shell_NotifyIcon call.
fn took(data: &[u8]) {
    if read_u32(data, 0) != Some(SIGNATURE) {
        return;
    }
    let (Some(message), Some(owner), Some(id), Some(flags)) = (read_u32(data, AT_MESSAGE), read_u32(data, AT_OWNER), read_u32(data, AT_ID), read_u32(data, AT_FLAGS)) else { return };
    let (owner, mut icons) = (handle(owner), ICONS.lock().unwrap_or_else(|p| p.into_inner()));
    // A GUID, when one is given, names the icon instead of its window and number.
    let guid: Option<[u8; 16]> = if flags & NIF_GUID != 0 { data.get(AT_GUID..AT_GUID + 16).and_then(|g| g.try_into().ok()) } else { None };
    let at = match guid {
        Some(g) => icons.iter().position(|i| i.guid == Some(g)),
        None => icons.iter().position(|i| i.owner == owner && i.id == id),
    };
    let mut deleted = DELETED.lock().unwrap_or_else(|p| p.into_inner());
    match message {
        // Changing an icon its app deleted doesn't bring it back; Windows
        // refuses that. One never seen here is real: it was added before
        // Project Night Sky started, and it's welcome.
        NIM_MODIFY if at.is_none() && deleted.contains(&(owner, id)) => return,
        NIM_ADD | NIM_MODIFY => {
            deleted.retain(|k| *k != (owner, id));
            let at = at.unwrap_or_else(|| {
                icons.push(TrayIcon { owner, id, tip: String::new(), pixels: Vec::new(), shows_tip: true, callback: 0, version: 0, guid });
                icons.len() - 1
            });
            let icon = &mut icons[at];
            icon.owner = owner;
            icon.id = id;
            if flags & NIF_MESSAGE != 0 {
                icon.callback = read_u32(data, AT_CALLBACK).unwrap_or(0);
            }
            if flags & NIF_TIP != 0 {
                icon.tip = read_text(data, AT_TIP, 128);
                icon.shows_tip = flags & NIF_SHOWTIP != 0;
            }
            if flags & NIF_ICON != 0 {
                if let Some(pixels) = read_u32(data, AT_ICON).and_then(|h| pixels_of(handle(h))) {
                    icon.pixels = pixels;
                }
            }
            // The interface it wants is meant to come in a later NIM_SETVERSION,
            // but some apps only write it into the icon they add: Java's tray
            // does, and opens its menu on nothing but WM_CONTEXTMENU, which only
            // the newer interfaces are sent. The same field holds a balloon's
            // timeout in milliseconds, so only the two versions there are count.
            if icon.version == 0 {
                if let Some(version @ (3 | 4)) = read_u32(data, AT_VERSION) {
                    icon.version = version;
                }
            }
            // Only the state the mask names changes.
            let mask = read_u32(data, AT_STATE_MASK).unwrap_or(0);
            if flags & NIF_STATE != 0 && mask & NIS_HIDDEN != 0 {
                let mut hidden = HIDDEN.lock().unwrap_or_else(|p| p.into_inner());
                hidden.retain(|k| *k != (owner, id));
                if read_u32(data, AT_STATE).unwrap_or(0) & NIS_HIDDEN != 0 {
                    hidden.push((owner, id));
                }
            }
        }
        NIM_DELETE => {
            if let Some(at) = at {
                let gone = icons.remove(at);
                // Added again later, it starts shown, as Windows has it.
                HIDDEN.lock().unwrap_or_else(|p| p.into_inner()).retain(|k| *k != (gone.owner, gone.id));
                deleted.retain(|k| *k != (gone.owner, gone.id));
                deleted.push((gone.owner, gone.id));
                // Remembering every icon ever deleted would only grow.
                let excess = deleted.len().saturating_sub(64);
                deleted.drain(..excess);
            }
        }
        NIM_SETVERSION => {
            if let Some(at) = at {
                icons[at].version = read_u32(data, AT_VERSION).unwrap_or(0);
            }
        }
        _ => return,
    }
    drop(deleted);
    drop(icons);
    changed();
}

/// Explorer's taskbar on the main screen: the only one that keeps tray icons
/// and answers app bars. Another screen's taskbar ignores both.
fn real_taskbar() -> Option<HWND> {
    crate::dock::main_taskbar()
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let forward = || -> LRESULT {
        let Some(real) = real_taskbar() else { return LRESULT(0) };
        let mut result = 0usize;
        // SAFETY: passes the message on exactly as it came, with a limit on a hung Explorer.
        unsafe { SendMessageTimeoutW(real, msg, wparam, lparam, SMTO_ABORTIFHUNG, 800, Some(&mut result)) };
        LRESULT(result as isize)
    };
    if msg == WM_COPYDATA {
        // SAFETY: Windows hands over a valid struct for the length of this message.
        let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if copy.dwData == 1 && !copy.lpData.is_null() {
            // SAFETY: as above; the data is `cbData` bytes long.
            took(unsafe { std::slice::from_raw_parts(copy.lpData as *const u8, copy.cbData as usize) });
        }
        return forward();
    }
    // Our own announcement comes back to us too: Explorer gets its own copy.
    if msg != 0 && msg == CREATED.load(Ordering::Relaxed) {
        return LRESULT(0);
    }
    // Nothing closes the window that keeps the tray but Project Night Sky itself.
    if msg == WM_CLOSE {
        return LRESULT(0);
    }
    if msg == WM_COMMAND || msg == WM_SYSCOMMAND || msg >= WM_USER {
        return forward();
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Starts or stops collecting icons, telling `hwnd` with `message`.
pub fn set(on: bool, hwnd: isize, message: u32) {
    TARGET.store(hwnd, Ordering::Relaxed);
    MESSAGE.store(message, Ordering::Relaxed);
    let running = THREAD.load(Ordering::Acquire);
    if !on {
        if running != 0 {
            THREAD.store(0, Ordering::Release);
            // SAFETY: asks the thread to end, which takes its window with it.
            let _ = unsafe { PostThreadMessageW(running, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        return;
    }
    if running != 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("nightsky-tray".into()).spawn(|| {
        // SAFETY: a window of our own on this thread, which runs its messages.
        unsafe {
            THREAD.store(GetCurrentThreadId(), Ordering::Release);
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let class = w!("Shell_TrayWnd");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let Ok(window) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None) else {
                THREAD.store(0, Ordering::Release);
                return;
            };
            WINDOW.store(window.0 as isize, Ordering::Relaxed);
            // Apps at a lower integrity level, such as sandboxed ones, would
            // otherwise be stopped from sending their icons, as Explorer lets them.
            let _ = ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None);
            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            CREATED.store(created, Ordering::Relaxed);
            let _ = ChangeWindowMessageFilterEx(window, created, MSGFLT_ALLOW, None);
            place(window);
            // Every app that has an icon sends it again.
            announce();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            WINDOW.store(0, Ordering::Relaxed);
            ICONS.lock().unwrap_or_else(|p| p.into_inner()).clear();
        }
    });
}

/// Puts our window where the dock is, still hidden, and first among the windows
/// of its class.
fn place(window: HWND) {
    let (x, y, w, h) = BOUNDS.lock().unwrap_or_else(|p| p.into_inner()).unwrap_or((0, 0, 0, 0));
    // SAFETY: a window of ours; it isn't shown.
    let _ = unsafe { SetWindowPos(window, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
}

/// The dock's rectangle on screen, in pixels.
pub fn set_bounds(x: i32, y: i32, w: i32, h: i32) {
    let mut bounds = BOUNDS.lock().unwrap_or_else(|p| p.into_inner());
    if *bounds == Some((x, y, w, h)) {
        return;
    }
    *bounds = Some((x, y, w, h));
    drop(bounds);
    let window = WINDOW.load(Ordering::Relaxed);
    if window != 0 {
        place(HWND(window as *mut _));
    }
}

/// Asks every app with a tray icon to send it again, to us. After Explorer
/// starts over its new taskbar is the newest window of the class, so ours is
/// raised first.
pub fn announce() {
    let window = WINDOW.load(Ordering::Relaxed);
    let created = CREATED.load(Ordering::Relaxed);
    if window == 0 || created == 0 {
        return;
    }
    place(HWND(window as *mut _));
    // SAFETY: a broadcast of a registered message, posted.
    let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), created, WPARAM(0), LPARAM(0)) };
}

/// Keeps our window the one apps find.
pub fn stay_on_top() {
    let window = WINDOW.load(Ordering::Relaxed);
    if window != 0 {
        // SAFETY: a window of ours; a stale handle only fails.
        let _ = unsafe { SetWindowPos(HWND(window as *mut _), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
    }
}

fn owner_alive(owner: isize) -> bool {
    // SAFETY: a plain query; a stale handle is simply false.
    unsafe { IsWindow(Some(HWND(owner as *mut _))) }.as_bool()
}

/// Lets go of icons whose window is gone.
fn forget_dead(icons: &mut Vec<TrayIcon>, hidden: &mut Vec<(isize, u32)>, alive: impl Fn(isize) -> bool) {
    icons.retain(|i| alive(i.owner));
    hidden.retain(|(owner, _)| alive(*owner));
}

/// Whether an icon's app has gone without taking it away.
pub fn any_dead() -> bool {
    ICONS.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|i| !owner_alive(i.owner))
}

/// What the tray holds now, without the icons their apps have hidden or the
/// ones the bar already shows.
pub fn icons() -> Vec<TrayIcon> {
    let mut icons = ICONS.lock().unwrap_or_else(|p| p.into_inner());
    let mut hidden = HIDDEN.lock().unwrap_or_else(|p| p.into_inner());
    forget_dead(&mut icons, &mut hidden, owner_alive);
    icons.iter().filter(|i| !hidden.contains(&(i.owner, i.id)) && !i.pixels.is_empty() && !on_the_bar(i.id, || crate::focus::path_of_window(i.owner))).cloned().collect()
}

/// Windows' own Sound and Battery icons, which keep these ids.
fn on_the_bar(id: u32, owner: impl FnOnce() -> Option<String>) -> bool {
    const SOUND: u32 = 100;
    const BATTERY: u32 = 1225;
    matches!(id, SOUND | BATTERY) && owner().is_some_and(|path| path.to_lowercase().ends_with("\\explorer.exe"))
}

/// Everything known about each icon, shown or not, for a diagnosis:
/// (owner window, id, tip, callback message, version, hidden, has a picture).
pub fn report() -> Vec<(isize, u32, String, u32, u32, bool, bool)> {
    let icons = ICONS.lock().unwrap_or_else(|p| p.into_inner());
    let hidden = HIDDEN.lock().unwrap_or_else(|p| p.into_inner());
    icons.iter().map(|i| (i.owner, i.id, i.tip.clone(), i.callback, i.version, hidden.contains(&(i.owner, i.id)), !i.pixels.is_empty())).collect()
}

/// What an app is told, as the taskbar tells it: for the newest interface the
/// point goes in wParam and the event with the icon's number in lParam;
/// before it, the number goes in wParam and the event in lParam.
fn told(icon: &TrayIcon, what: u32, at: (i32, i32)) -> (usize, isize) {
    let place = (at.0 as u16 as usize) | ((at.1 as u16 as usize) << 16);
    if icon.version >= 4 { (place, (what as usize | ((icon.id as usize) << 16)) as isize) } else { (icon.id as usize, what as isize) }
}

/// The events a click is, in the order the taskbar sends them.
fn events(click: Click, version: u32) -> Vec<u32> {
    match click {
        Click::Left if version >= 3 => vec![WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
        Click::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
        Click::Double => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        Click::Right | Click::Menu(..) if version >= 3 => vec![WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
        Click::Right | Click::Menu(..) => vec![WM_RBUTTONDOWN, WM_RBUTTONUP],
        Click::Key(..) if version >= 3 => vec![NIN_KEYSELECT],
        Click::Key(..) => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
    }
}

fn find(owner: isize, id: u32) -> Option<TrayIcon> {
    ICONS.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|i| i.owner == owner && i.id == id).cloned()
}

/// A click on an icon, told to its app the way the taskbar tells it.
pub fn click(owner: isize, id: u32, how: Click) {
    let Some(icon) = find(owner, id) else { return };
    let hwnd = HWND(owner as *mut _);
    let mut at = windows::Win32::Foundation::POINT::default();
    // SAFETY: plain queries and posts; a window that went away only fails.
    unsafe {
        let at = match how {
            Click::Key(x, y) | Click::Menu(x, y) => (x, y),
            _ => {
                let _ = GetCursorPos(&mut at);
                (at.x, at.y)
            }
        };
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // Its menu or window has to be able to come to the front.
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
        for what in events(how, icon.version) {
            let (w, l) = told(&icon, what, at);
            let _ = PostMessageW(Some(hwnd), icon.callback, WPARAM(w), LPARAM(l));
        }
    }
}

/// The pointer came onto an icon (`on`) or left it, told as the taskbar tells
/// it: a move, and for an app that draws its own popup, the popup's cue.
pub fn hover(owner: isize, id: u32, on: bool) {
    let Some(icon) = find(owner, id) else { return };
    let mut at = windows::Win32::Foundation::POINT::default();
    // SAFETY: plain queries and posts; a window that went away only fails.
    unsafe {
        let _ = GetCursorPos(&mut at);
        let mut tell = Vec::new();
        if on {
            tell.push(WM_MOUSEMOVE);
        }
        if icon.version >= 4 && !icon.shows_tip {
            tell.push(if on { NIN_POPUPOPEN } else { NIN_POPUPCLOSE });
        }
        for what in tell {
            let (w, l) = told(&icon, what, (at.x, at.y));
            let _ = PostMessageW(Some(HWND(owner as *mut _)), icon.callback, WPARAM(w), LPARAM(l));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(message: u32, owner: u32, id: u32, flags: u32) -> Vec<u8> {
        let mut data = vec![0u8; 964];
        data[0..4].copy_from_slice(&SIGNATURE.to_le_bytes());
        data[AT_MESSAGE..AT_MESSAGE + 4].copy_from_slice(&message.to_le_bytes());
        data[AT_OWNER..AT_OWNER + 4].copy_from_slice(&owner.to_le_bytes());
        data[AT_ID..AT_ID + 4].copy_from_slice(&id.to_le_bytes());
        data[AT_FLAGS..AT_FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
        for (i, c) in "Sync".encode_utf16().enumerate() {
            data[AT_TIP + i * 2..AT_TIP + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
        data
    }

    #[test]
    fn only_windows_own_sound_and_battery_are_left_to_the_bar() {
        let explorer = || Some(r"C:\Windows\explorer.exe".to_string());
        assert!(on_the_bar(100, explorer));
        assert!(on_the_bar(1225, explorer));
        assert!(!on_the_bar(1, explorer));
        assert!(!on_the_bar(100, || Some(r"C:\Apps\player.exe".to_string())));
    }

    /// A window standing in for a tray app hears a click and a double-click as
    /// real messages, packed for its interface.
    #[test]
    fn an_app_hears_its_clicks_as_the_taskbar_sends_them() {
        use std::sync::Mutex;
        use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, PM_REMOVE, PeekMessageW, WINDOW_EX_STYLE};
        static HEARD: Mutex<Vec<(usize, isize)>> = Mutex::new(Vec::new());
        const CALLBACK: u32 = 0x8001;
        unsafe extern "system" fn app(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if m == CALLBACK {
                HEARD.lock().unwrap().push((w.0, l.0));
            }
            // SAFETY: default handling for the test's window.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        // SAFETY: a window of this test's own, destroyed at the end.
        unsafe {
            let class = w!("nightsky-test-tray-app");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(app), lpszClassName: class, ..Default::default() });
            let window = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
            let owner = window.0 as isize as u32;
            for version in [0u32, 4] {
                HEARD.lock().unwrap().clear();
                let mut add = call(NIM_ADD, owner, 5, NIF_MESSAGE);
                add[AT_CALLBACK..AT_CALLBACK + 4].copy_from_slice(&CALLBACK.to_le_bytes());
                took(&add);
                let mut set = call(NIM_SETVERSION, owner, 5, 0);
                set[AT_VERSION..AT_VERSION + 4].copy_from_slice(&version.to_le_bytes());
                took(&set);
                click(handle(owner), 5, Click::Left);
                click(handle(owner), 5, Click::Double);
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, Some(window), 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                let events: Vec<u32> = HEARD.lock().unwrap().iter().map(|(w, l)| if version >= 4 { *l as u32 & 0xFFFF } else { assert_eq!(*w, 5); *l as u32 }).collect();
                let left = if version >= 4 { vec![WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT] } else { vec![WM_LBUTTONDOWN, WM_LBUTTONUP] };
                assert_eq!(events, [left, vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP]].concat(), "version {version}");
                took(&call(NIM_DELETE, owner, 5, 0));
            }
            let _ = DestroyWindow(window);
        }
    }

    #[test]
    fn clicks_are_told_in_the_taskbars_order_for_each_interface() {
        assert_eq!(events(Click::Left, 0), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(events(Click::Left, 4), [WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT]);
        assert_eq!(events(Click::Double, 0), [WM_LBUTTONDBLCLK, WM_LBUTTONUP]);
        assert_eq!(events(Click::Double, 4), [WM_LBUTTONDBLCLK, WM_LBUTTONUP]);
        assert_eq!(events(Click::Right, 3), [WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU]);
        assert_eq!(events(Click::Key(5, 6), 4), [NIN_KEYSELECT]);
        assert_eq!(events(Click::Key(5, 6), 0), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(events(Click::Menu(5, 6), 4), events(Click::Right, 4));
        assert_eq!(events(Click::Menu(5, 6), 0), events(Click::Right, 0));
    }

    #[test]
    fn the_newest_interface_gets_the_point_and_the_rest_the_number() {
        let icon = |version| TrayIcon { owner: 1, id: 7, tip: String::new(), pixels: Vec::new(), shows_tip: true, callback: 0x8001, version, guid: None };
        assert_eq!(told(&icon(0), WM_LBUTTONUP, (10, 20)), (7, WM_LBUTTONUP as isize));
        assert_eq!(told(&icon(4), WM_LBUTTONUP, (10, 20)), (10 | (20 << 16), (WM_LBUTTONUP | (7 << 16)) as isize));
    }

    #[test]
    fn a_handle_with_its_top_bit_set_is_widened_by_sign() {
        assert_eq!(handle(0x0002_0138), 0x0002_0138);
        assert_eq!(handle(0x8000_1234), 0x8000_1234u32 as i32 as isize);
        assert!(handle(0x8000_1234) < 0);
    }

    #[test]
    fn a_hidden_icon_deleted_and_added_again_shows() {
        let mut hide = call(NIM_ADD, 21, 1, NIF_STATE);
        hide[AT_STATE..AT_STATE + 4].copy_from_slice(&NIS_HIDDEN.to_le_bytes());
        hide[AT_STATE_MASK..AT_STATE_MASK + 4].copy_from_slice(&NIS_HIDDEN.to_le_bytes());
        took(&hide);
        assert!(HIDDEN.lock().unwrap().contains(&(21, 1)));
        took(&call(NIM_DELETE, 21, 1, 0));
        took(&call(NIM_ADD, 21, 1, NIF_TIP));
        assert!(!HIDDEN.lock().unwrap().contains(&(21, 1)));
        took(&call(NIM_DELETE, 21, 1, 0));
    }

    #[test]
    fn only_the_state_the_mask_names_changes() {
        let mut hide = call(NIM_ADD, 22, 1, NIF_STATE);
        hide[AT_STATE..AT_STATE + 4].copy_from_slice(&NIS_HIDDEN.to_le_bytes());
        hide[AT_STATE_MASK..AT_STATE_MASK + 4].copy_from_slice(&NIS_HIDDEN.to_le_bytes());
        took(&hide);
        // A change to another state bit, with NIS_HIDDEN out of the mask.
        let shared = call(NIM_MODIFY, 22, 1, NIF_STATE);
        took(&shared);
        assert!(HIDDEN.lock().unwrap().contains(&(22, 1)));
        took(&call(NIM_DELETE, 22, 1, 0));
    }

    #[test]
    fn changing_a_deleted_icon_doesnt_bring_it_back_but_an_unseen_one_is_real() {
        took(&call(NIM_ADD, 23, 1, NIF_TIP));
        took(&call(NIM_DELETE, 23, 1, 0));
        took(&call(NIM_MODIFY, 23, 1, NIF_TIP));
        assert!(ICONS.lock().unwrap().iter().all(|i| i.owner != 23));
        took(&call(NIM_MODIFY, 24, 1, NIF_TIP));
        assert!(ICONS.lock().unwrap().iter().any(|i| i.owner == 24));
        took(&call(NIM_DELETE, 24, 1, 0));
    }

    #[test]
    fn an_icon_named_by_guid_is_one_icon_whatever_window_sends_it() {
        let guid = |owner| {
            let mut data = call(NIM_ADD, owner, 9, NIF_TIP | NIF_GUID);
            data[AT_GUID..AT_GUID + 16].copy_from_slice(&[7u8; 16]);
            data
        };
        took(&guid(25));
        took(&guid(26));
        assert_eq!(ICONS.lock().unwrap().iter().filter(|i| i.guid == Some([7u8; 16])).count(), 1);
        let mut delete = call(NIM_DELETE, 26, 0, NIF_GUID);
        delete[AT_GUID..AT_GUID + 16].copy_from_slice(&[7u8; 16]);
        took(&delete);
        assert!(ICONS.lock().unwrap().iter().all(|i| i.guid != Some([7u8; 16])));
    }

    #[test]
    fn it_follows_what_apps_send() {
        took(&call(NIM_ADD, 7, 1, NIF_TIP));
        let icons = ICONS.lock().unwrap().clone();
        let icon = icons.iter().find(|i| i.owner == 7).unwrap();
        assert_eq!(icon.tip, "Sync");
        took(&call(NIM_DELETE, 7, 1, 0));
        assert!(ICONS.lock().unwrap().iter().all(|i| i.owner != 7));
    }

    #[test]
    fn an_app_that_names_its_interface_when_adding_its_icon_is_told_as_it_asked() {
        let mut java = call(NIM_ADD, 9, 1, NIF_MESSAGE | NIF_TIP);
        java[AT_VERSION..AT_VERSION + 4].copy_from_slice(&3u32.to_le_bytes());
        took(&java);
        let mut balloon = call(NIM_ADD, 10, 1, NIF_TIP);
        balloon[AT_VERSION..AT_VERSION + 4].copy_from_slice(&10_000u32.to_le_bytes());
        took(&balloon);
        let icons = ICONS.lock().unwrap().clone();
        assert_eq!(icons.iter().find(|i| i.owner == 9).unwrap().version, 3);
        assert_eq!(icons.iter().find(|i| i.owner == 10).unwrap().version, 0, "a balloon's timeout isn't a version");
        took(&call(NIM_DELETE, 9, 1, 0));
        took(&call(NIM_DELETE, 10, 1, 0));
    }

    #[test]
    fn a_dead_apps_icon_goes_and_the_living_stay() {
        let icon = |owner| TrayIcon { owner, id: 1, tip: String::new(), pixels: Vec::new(), shows_tip: true, callback: 0, version: 0, guid: None };
        let (mut icons, mut hidden) = (vec![icon(1), icon(2)], vec![(1, 1), (2, 1)]);
        forget_dead(&mut icons, &mut hidden, |owner| owner == 2);
        assert_eq!(icons.iter().map(|i| i.owner).collect::<Vec<_>>(), [2]);
        assert_eq!(hidden, [(2, 1)]);
    }

    #[test]
    fn what_isnt_from_the_tray_is_ignored() {
        let mut data = call(NIM_ADD, 8, 1, NIF_TIP);
        data[0] = 0;
        took(&data);
        assert!(ICONS.lock().unwrap().iter().all(|i| i.owner != 8));
    }
}
