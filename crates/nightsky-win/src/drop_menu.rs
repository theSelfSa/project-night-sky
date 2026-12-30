//! The menu Windows opens where files dragged with the right button are let
//! go ("Copy here", "Move here"). It's still one of its old menus, in Explorer
//! itself, so it can be read, kept out of sight, and told which line to run.

use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

/// What a menu's own window answers and takes.
const MN_GETHMENU: u32 = 0x01E1;
const MN_SELECTITEM: u32 = 0x01E5;

/// A line of it. Its text is the user's own programs' and never logged.
#[derive(Clone, Default, PartialEq)]
pub struct Line {
    /// What Explorer calls it; 0 is a separator, or a line others open from.
    pub id: u32,
    pub text: String,
    pub off: bool,
    /// What letting go with the left button would have done.
    pub main: bool,
    pub behind: Option<Vec<Line>>,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Line({})", self.id)
    }
}

fn read_menu(menu: HMENU, depth: u8) -> Vec<Line> {
    // SAFETY: plain reads; a menu that's gone has no lines.
    unsafe {
        let main = GetMenuDefaultItem(menu, 1, GMDI_USEDISABLED);
        (0..GetMenuItemCount(Some(menu)).max(0))
            .map(|i| {
                let mut words = [0u16; 260];
                let n = GetMenuStringW(menu, i as u32, Some(&mut words), MF_BYPOSITION).max(0) as usize;
                let state = GetMenuState(menu, i as u32, MF_BYPOSITION);
                let sub = GetSubMenu(menu, i);
                let behind = (!sub.is_invalid() && depth < 3).then(|| read_menu(sub, depth + 1));
                let id = GetMenuItemID(menu, i);
                Line { id: if id == u32::MAX { 0 } else { id }, text: String::from_utf16_lossy(&words[..n]), off: state & (MF_GRAYED | MF_DISABLED).0 != 0, main: main == i as u32, behind }
            })
            .collect()
    }
}

fn window(h: isize) -> HWND {
    HWND(h as *mut _)
}

/// The menu a popup window shows.
fn menu_of(h: isize) -> Option<HMENU> {
    let mut menu = 0usize;
    // SAFETY: asks a menu's window, and waits only so long.
    unsafe { SendMessageTimeoutW(window(h), MN_GETHMENU, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 200, Some(&mut menu)) };
    (menu != 0).then_some(HMENU(menu as *mut _))
}

/// Its lines, in order.
pub fn read(h: isize) -> Vec<Line> {
    menu_of(h).map(|m| read_menu(m, 0)).unwrap_or_default()
}

/// Which line the keyboard is on.
pub fn highlighted(h: isize) -> Option<usize> {
    let menu = menu_of(h)?;
    // SAFETY: plain reads.
    unsafe { (0..GetMenuItemCount(Some(menu)).max(0)).position(|i| { let s = GetMenuState(menu, i as u32, MF_BYPOSITION); s != u32::MAX && s & MF_HILITE.0 != 0 }) }
}

/// Seen no more, and as open as before.
pub fn hide(h: isize) {
    // SAFETY: how another program's menu window is shown; it stays its own.
    unsafe {
        let ex = GetWindowLongW(window(h), GWL_EXSTYLE);
        // And the pointer goes through it.
        SetWindowLongW(window(h), GWL_EXSTYLE, ex | (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as i32);
        let _ = SetLayeredWindowAttributes(window(h), COLORREF(0), 0, LWA_ALPHA);
    }
}

/// As it was before [`hide`]: it's not one to stand in for after all.
pub fn unhide(h: isize) {
    // SAFETY: as above.
    unsafe {
        let _ = SetLayeredWindowAttributes(window(h), COLORREF(0), 255, LWA_ALPHA);
        let ex = GetWindowLongW(window(h), GWL_EXSTYLE);
        SetWindowLongW(window(h), GWL_EXSTYLE, ex & !(WS_EX_TRANSPARENT.0 as i32));
    }
}

/// Whether it's the one for files let go of: Copy, Move or Shortcut, as
/// Explorer numbers them whatever they're called, one of them the usual, and
/// Cancel, which has no number.
pub fn is_drop(lines: &[Line]) -> bool {
    lines.iter().any(|l| (1..=3).contains(&l.id)) && lines.iter().all(|l| l.id <= 3 || l.behind.is_none()) && lines.iter().any(|l| l.main) && lines.iter().any(|l| l.id == 0 && l.behind.is_none() && !l.text.is_empty())
}

pub fn is_open(h: isize) -> bool {
    // SAFETY: plain queries.
    unsafe { IsWindow(Some(window(h))).as_bool() && IsWindowVisible(window(h)).as_bool() }
}

fn post(h: isize, message: u32, w: usize, l: u32) {
    // SAFETY: to a menu's window; one that's gone only refuses it.
    let _ = unsafe { PostMessageW(Some(window(h)), message, WPARAM(w), LPARAM(l as i32 as isize)) };
}

/// Puts its highlight on a line.
pub fn point(h: isize, line: usize) {
    post(h, MN_SELECTITEM, line, 0);
}

/// Its highlight is on none, so Enter only closes it.
pub fn unpoint(h: isize) {
    // MFMWFP_NOITEM, as Windows itself says it.
    post(h, MN_SELECTITEM, u32::MAX as usize, 0);
}

/// Runs a line: one others open from opens them.
pub fn choose(h: isize, line: usize) {
    point(h, line);
    post(h, WM_KEYDOWN, 0x0D, 0x001C_0001);
    post(h, WM_KEYUP, 0x0D, 0xC01C_0001);
}

/// Nothing happens to the files.
pub fn cancel(h: isize) {
    post(h, WM_KEYDOWN, 0x1B, 0x0001_0001);
    post(h, WM_KEYUP, 0x1B, 0xC001_0001);
}

thread_local! {
    static HEARD: Cell<Option<fn(isize)>> = const { Cell::new(None) };
}

unsafe extern "system" fn opened(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    if let Some(f) = HEARD.get() {
        f(h.0 as isize);
    }
}

/// Listens for a program's menus until it's dropped, on a thread that does
/// nothing else: a menu is hidden before it has drawn only if nothing is in
/// the way of hearing of it.
pub struct Watch(u32);

impl Watch {
    /// `heard` runs on that thread.
    pub fn new(pid: u32, heard: fn(isize)) -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("nightsky-drop-menu".into())
            .spawn(move || {
                HEARD.set(Some(heard));
                let mut msg = MSG::default();
                // SAFETY: a hook of this thread's own, whose callback is a
                // plain function called on it, and this thread's own messages.
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                    let hook = SetWinEventHook(EVENT_SYSTEM_MENUPOPUPSTART, EVENT_SYSTEM_MENUPOPUPSTART, None, Some(opened), pid, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                    // It has a queue from here on, for the word to stop.
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                    let _ = tx.send((!hook.is_invalid()).then(|| GetCurrentThreadId()));
                    if hook.is_invalid() {
                        return;
                    }
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        DispatchMessageW(&msg);
                    }
                    let _ = UnhookWinEvent(hook);
                }
            })
            .ok()?;
        rx.recv().ok().flatten().map(Self)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: asks the thread above to end.
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// Dragging made-up files between folders of the test's own.
#[cfg(test)]
mod live {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    static OPENED: Mutex<Vec<(isize, Instant, Instant)>> = Mutex::new(Vec::new());

    fn heard_and_hidden(h: isize) {
        let at = Instant::now();
        hide(h);
        OPENED.lock().unwrap().push((h, at, Instant::now()));
    }

    fn heard_only(h: isize) {
        let at = Instant::now();
        OPENED.lock().unwrap().push((h, at, at));
    }

    fn button(flags: MOUSE_EVENT_FLAGS) {
        let i = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } }];
        // SAFETY: an input of the right size.
        unsafe { SendInput(&i, std::mem::size_of::<INPUT>() as i32) };
    }

    fn go(x: i32, y: i32) {
        // SAFETY: moves the pointer.
        let _ = unsafe { SetCursorPos(x, y) };
        button(MOUSEEVENTF_MOVE);
    }

    const W: i32 = 240;
    const H: i32 = 160;

    /// What a part of the test's own window looks like now.
    fn look(x: i32, y: i32) -> Vec<u32> {
        let mut out = vec![0u32; (W * H) as usize];
        // SAFETY: a copy of a small part of the screen into memory of our own.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, W, H);
            let old = SelectObject(dc, bmp.into());
            let _ = BitBlt(dc, 0, 0, W, H, Some(screen), x, y, SRCCOPY);
            SelectObject(dc, old);
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: W, biHeight: -H, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            GetDIBits(dc, bmp, 0, H as u32, Some(out.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
        }
        out
    }

    /// Where the test's files are in its window, by name.
    fn spots(own: isize, names: [&str; 2]) -> Option<[(i32, i32); 2]> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
        use windows::Win32::UI::Accessibility::*;
        // SAFETY: reads the test's own window.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let reader: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let root = reader.ElementFromHandle(window(own)).ok()?;
            let item = reader.CreatePropertyCondition(UIA_ClassNamePropertyId, &windows::Win32::System::Variant::VARIANT::from("UIItem")).ok()?;
            let all = root.FindAll(TreeScope_Descendants, &item).ok()?;
            let find = |name: &str| {
                (0..all.Length().ok()?).find_map(|i| {
                    let e = all.GetElement(i).ok()?;
                    let r = e.CurrentBoundingRectangle().ok()?;
                    e.CurrentName().ok()?.to_string().starts_with(name).then_some((r.left + 30, (r.top + r.bottom) / 2))
                })
            };
            Some([find(names[0])?, find(names[1])?])
        }
    }

    fn explorers() -> Vec<isize> {
        let mut all = Vec::new();
        let mut h = HWND::default();
        // SAFETY: walks the windows of a class.
        while let Ok(next) = unsafe { FindWindowExW(None, Some(h), windows::core::w!("CabinetWClass"), None) } {
            all.push(next.0 as isize);
            h = next;
        }
        all
    }

    #[test]
    #[ignore = "drags a file of its own over an Explorer window of its own"]
    fn the_drop_menu_is_never_seen() {
        // SAFETY: this program's own setting, and plain queries.
        let (idle, mut home) = unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let mut l = LASTINPUTINFO { cbSize: 8, dwTime: 0 };
            let _ = GetLastInputInfo(&mut l);
            (windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(l.dwTime), POINT::default())
        };
        assert!(idle > 60_000, "someone is at the PC ({idle} ms)");
        // SAFETY: fills a local point.
        let _ = unsafe { GetCursorPos(&mut home) };
        let name = format!("nightsky-drop-test-{}", std::process::id());
        let dir = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(dir.join("into")).unwrap();
        std::fs::write(dir.join("made.txt"), "made by a test").unwrap();
        let before = explorers();
        std::process::Command::new("explorer.exe").arg("/n,").arg(&dir).spawn().unwrap();
        let ms = |n| std::thread::sleep(Duration::from_millis(n));
        let mut own = 0;
        for _ in 0..150 {
            ms(100);
            own = explorers().into_iter().find(|h| !before.contains(h) && crate::focus::title(*h).starts_with(&name)).unwrap_or(0);
            if own != 0 {
                break;
            }
        }
        assert_ne!(own, 0, "the test's window");
        // SAFETY: places the test's own window.
        let _ = unsafe { SetWindowPos(window(own), None, 300, 250, 1100, 700, SWP_NOZORDER | SWP_NOACTIVATE) };
        ms(1500);
        let mut pid = 0;
        // SAFETY: fills a local number.
        unsafe { GetWindowThreadProcessId(window(own), Some(&mut pid)) };
        let outcome = std::panic::catch_unwind(|| {
            for (round, hidden) in [false, true, true, true, true, true, true, true, true].into_iter().enumerate() {
                button(MOUSEEVENTF_MOVE);
                crate::focus::bring_forward_now(own);
                ms(300);
                assert_eq!(crate::window::front(), Some(own), "the test's window is in front");
                let [from, to] = spots(own, ["made", "into"]).expect("the test's files on screen");
                OPENED.lock().unwrap().clear();
                let watch = Watch::new(pid, if hidden { heard_and_hidden } else { heard_only }).unwrap();
                go(from.0, from.1);
                ms(60);
                button(MOUSEEVENTF_RIGHTDOWN);
                for k in 1..=14 {
                    go(from.0 + (to.0 - from.0) * k / 14, from.1 + (to.1 - from.1) * k / 14);
                    ms(20);
                }
                ms(150);
                let let_go = Instant::now();
                button(MOUSEEVENTF_RIGHTUP);
                let mut seen: Vec<(f64, Vec<u32>)> = Vec::new();
                while let_go.elapsed() < Duration::from_millis(500) {
                    let picture = look(to.0 + 4, to.1 + 4);
                    if seen.last().is_none_or(|(_, p)| *p != picture) {
                        seen.push((let_go.elapsed().as_secs_f64() * 1000.0, picture));
                    }
                }
                let last = seen.last().unwrap().1.clone();
                let parts: Vec<String> = seen.iter().map(|(t, p)| format!("{t:.0} ms: {:.0}%", p.iter().zip(&last).filter(|(a, b)| a != b).count() as f64 * 100.0 / last.len() as f64)).collect();
                let opened = OPENED.lock().unwrap().clone();
                println!("round {round} hidden {hidden}: differs from the end by {}", parts.join(", "));
                for (h, at, done) in &opened {
                    let lines = read(*h);
                    println!("  heard {:.1} ms after letting go, hidden by {:.1}; open {}; {:?}", (*at - let_go).as_secs_f64() * 1000.0, (*done - let_go).as_secs_f64() * 1000.0, is_open(*h), lines.iter().map(|l| (l.id, l.off, l.main, l.behind.as_ref().map(Vec::len))).collect::<Vec<_>>());
                    point(*h, 1);
                    ms(30);
                    println!("  highlighted {:?}", highlighted(*h));
                    cancel(*h);
                }
                assert!(!opened.is_empty(), "a menu opened");
                ms(500);
                assert!(!is_open(opened[0].0), "and closed");
                drop(watch);
                assert!(dir.join("made.txt").exists() && !dir.join("into").join("made.txt").exists(), "nothing happened to the file");
            }
        });
        button(MOUSEEVENTF_RIGHTUP);
        // SAFETY: the pointer back, and the test's own window closed.
        unsafe {
            let _ = SetCursorPos(home.x, home.y);
            let _ = PostMessageW(Some(window(own)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..40 {
            ms(100);
            if std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
        }
        outcome.unwrap();
    }
}
