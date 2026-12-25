//! Quick Look's keys: Space on a file selected in Explorer or on the
//! desktop, and Esc, Enter and the like while its preview is open.
//!
//! They're heard by the keyboard hook Project Night Sky has already
//! ([`crate::alt_tab`]). Space is never taken from Explorer, which does
//! nothing with it on a file that's selected; only Esc is, while a preview
//! is open. Whatever else has the keyboard (a name being typed, the address
//! and search boxes, a menu) keeps every key, and a Space typed within a
//! second of a letter belongs to the name being searched for in the list.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_F2, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW};

/// What a key means for the preview: the message's `WPARAM`.
pub const TOGGLE: usize = 0;
pub const CLOSE: usize = 1;

/// Typing a name in the list goes on for this long after a letter.
const TYPING_MS: u64 = 1000;

static ON: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);
static KEYS: Mutex<Keys> = Mutex::new(Keys { typed_at: None, space: false, esc: false });

/// Listens for the keys, telling `hwnd` with `message`, or stops.
pub fn set(on: bool, hwnd: isize, message: u32) {
    TARGET.store(hwnd, Ordering::Relaxed);
    MESSAGE.store(message, Ordering::Relaxed);
    if ON.swap(on, Ordering::Relaxed) != on {
        crate::alt_tab::sync_look();
    }
}

/// A preview is open, or not any more.
pub fn set_open(open: bool) {
    OPEN.store(open, Ordering::Relaxed);
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

pub(crate) fn listening() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether a list of items in Explorer, or the desktop's, has the keyboard:
/// the window in front, what has the focus in it, whether a caret blinks
/// there, and the thread's state (`GUITHREADINFO`'s flags). Explorer's
/// address and search boxes have no caret Windows knows of, so it goes by
/// what has the focus, never by the caret alone.
pub fn on_items(front: &str, focus: &str, caret: bool, flags: u32) -> bool {
    /// `GUI_CARETBLINKING`, `GUI_INMOVESIZE`, `GUI_INMENUMODE`,
    /// `GUI_SYSTEMMENUMODE` and `GUI_POPUPMENUMODE`.
    const BUSY: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10;
    let list = match front {
        "CabinetWClass" => focus == "DirectUIHWND",
        "Progman" | "WorkerW" => focus == "SysListView32",
        _ => false,
    };
    list && !caret && flags & BUSY == 0
}

/// Whether the window in front is Explorer's, or the desktop.
pub fn explorer_in_front() -> bool {
    // SAFETY: a plain query.
    let class = class(unsafe { GetForegroundWindow() });
    matches!(class.as_str(), "CabinetWClass" | "Progman" | "WorkerW")
}

fn class(h: HWND) -> String {
    let mut name = [0u16; 32];
    // SAFETY: writes into a local buffer.
    let len = unsafe { GetClassNameW(h, &mut name) };
    String::from_utf16_lossy(&name[..len.max(0) as usize])
}

fn items_have_the_keyboard() -> bool {
    // SAFETY: plain queries, into our own struct.
    unsafe {
        let top = GetForegroundWindow();
        let front = class(top);
        // Most keys are typed elsewhere: they're let go after one question.
        if !matches!(front.as_str(), "CabinetWClass" | "Progman" | "WorkerW") {
            return false;
        }
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(GetWindowThreadProcessId(top, None), &mut info).is_ok() && on_items(&front, &class(info.hwndFocus), !info.hwndCaret.is_invalid(), info.flags.0)
    }
}

/// What's been pressed lately.
#[derive(Debug, Default)]
struct Keys {
    /// When a letter was last typed into the list.
    typed_at: Option<u64>,
    /// Held down: each counts once.
    space: bool,
    /// Esc went down here, so its coming up is taken too.
    esc: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Does {
    tell: Option<usize>,
    take: bool,
}

impl Keys {
    /// A key at `now` (ms). `plain`: no Ctrl, Alt or Win with it, nor Shift
    /// unless that's let.
    /// `items` says whether the list has the keyboard; it's asked only when
    /// the key matters.
    fn press(&mut self, vk: u16, down: bool, now: u64, open: bool, plain: impl Fn(bool) -> bool, items: impl Fn() -> bool) -> Does {
        let tell = |what| Does { tell: Some(what), take: false };
        if vk == VK_SPACE.0 {
            let held = std::mem::replace(&mut self.space, down);
            let first = down && !held;
            let typing = self.typed_at.is_some_and(|at| now.saturating_sub(at) < TYPING_MS);
            if !first || !plain(false) || !items() {
                return Does::default();
            }
            if typing {
                // The name goes on after it.
                self.typed_at = Some(now);
                return Does::default();
            }
            return tell(TOGGLE);
        }
        if vk == VK_ESCAPE.0 {
            if !down {
                return Does { tell: None, take: std::mem::take(&mut self.esc) };
            }
            if self.esc {
                return Does { tell: None, take: true };
            }
            self.esc = open && plain(false) && items();
            return Does { tell: self.esc.then_some(CLOSE), take: self.esc };
        }
        if !down {
            return Does::default();
        }
        // Enter opens the file itself, and F2 types its name.
        if open && (vk == VK_RETURN.0 || vk == VK_F2.0) && items() {
            return tell(CLOSE);
        }
        // Letters, digits, and the keys with signs on.
        let letter = matches!(vk, 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2);
        if letter && plain(true) && items() {
            self.typed_at = Some(now);
        }
        Does::default()
    }
}

fn held(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
}

fn plain(shift: bool) -> bool {
    ![VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(held) && (shift || !held(VK_SHIFT))
}

/// A key the hook heard. True when it's taken. Called inside the hook, for
/// every key: what isn't about Explorer is let go at once.
pub(crate) fn heard_key(vk: u16, down: bool) -> bool {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_millis() as u64 + TYPING_MS;
    let does = KEYS.lock().unwrap_or_else(|p| p.into_inner()).press(vk, down, now, is_open(), plain, items_have_the_keyboard);
    if let Some(what) = does.tell {
        let hwnd = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
        // SAFETY: posts to our own window; a stale handle only fails.
        let _ = unsafe { PostMessageW(Some(hwnd), MESSAGE.load(Ordering::Relaxed), WPARAM(what), LPARAM(0)) };
    }
    does.take
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_list_of_items_counts() {
        assert!(on_items("CabinetWClass", "DirectUIHWND", false, 0));
        assert!(on_items("Progman", "SysListView32", false, 0));
        assert!(on_items("WorkerW", "SysListView32", false, 0));
        // The address and search boxes, the folder tree, a rename.
        assert!(!on_items("CabinetWClass", "Microsoft.UI.Content.DesktopChildSiteBridge", false, 0));
        assert!(!on_items("CabinetWClass", "InputSiteWindowClass", false, 0));
        assert!(!on_items("CabinetWClass", "SysTreeView32", false, 0));
        assert!(!on_items("CabinetWClass", "Edit", true, 1));
        assert!(!on_items("CabinetWClass", "DirectUIHWND", true, 0), "a caret in it");
        assert!(!on_items("CabinetWClass", "DirectUIHWND", false, 0x4), "a menu");
        // A file dialog, and everything else.
        assert!(!on_items("#32770", "DirectUIHWND", false, 0));
        assert!(!on_items("Notepad", "Edit", false, 0));
    }

    fn press(k: &mut Keys, vk: u16, down: bool, now: u64, open: bool) -> Does {
        k.press(vk, down, now, open, |_| true, || true)
    }

    const NOTHING: Does = Does { tell: None, take: false };
    const TOGGLES: Does = Does { tell: Some(TOGGLE), take: false };

    #[test]
    fn space_opens_and_closes_and_is_never_taken() {
        let mut k = Keys::default();
        assert_eq!(press(&mut k, VK_SPACE.0, true, 5000, false), TOGGLES);
        assert_eq!(press(&mut k, VK_SPACE.0, true, 5030, true), NOTHING, "held down, it counts once");
        assert_eq!(press(&mut k, VK_SPACE.0, false, 5100, true), NOTHING);
        assert_eq!(press(&mut k, VK_SPACE.0, true, 5200, true), TOGGLES);
        press(&mut k, VK_SPACE.0, false, 5300, false);
        // Elsewhere, or with Ctrl, it's only a space.
        assert_eq!(k.press(VK_SPACE.0, true, 6000, false, |_| true, || false), NOTHING);
        press(&mut k, VK_SPACE.0, false, 6010, false);
        assert_eq!(k.press(VK_SPACE.0, true, 6100, false, |_| false, || true), NOTHING);
    }

    #[test]
    fn a_space_in_a_name_being_typed_is_the_names() {
        let mut k = Keys::default();
        press(&mut k, 0x4D, true, 5000, false);
        assert_eq!(press(&mut k, VK_SPACE.0, true, 5400, false), NOTHING);
        press(&mut k, VK_SPACE.0, false, 5450, false);
        assert_eq!(press(&mut k, VK_SPACE.0, true, 6200, false), NOTHING, "the space went on with it");
        press(&mut k, VK_SPACE.0, false, 6250, false);
        assert_eq!(press(&mut k, VK_SPACE.0, true, 7300, false), TOGGLES);
    }

    #[test]
    fn esc_is_taken_only_while_open() {
        let mut k = Keys::default();
        assert_eq!(press(&mut k, VK_ESCAPE.0, true, 1, false), NOTHING);
        assert_eq!(press(&mut k, VK_ESCAPE.0, false, 2, false), NOTHING);
        assert_eq!(press(&mut k, VK_ESCAPE.0, true, 3, true), Does { tell: Some(CLOSE), take: true });
        assert_eq!(press(&mut k, VK_ESCAPE.0, true, 4, false), Does { tell: None, take: true }, "held on");
        assert_eq!(press(&mut k, VK_ESCAPE.0, false, 5, false), Does { tell: None, take: true });
        assert_eq!(press(&mut k, VK_ESCAPE.0, true, 6, false), NOTHING);
        // In another window it's that window's.
        assert_eq!(Keys::default().press(VK_ESCAPE.0, true, 7, true, |_| true, || false), NOTHING);
    }

    #[test]
    fn enter_and_a_rename_close_it_and_go_on() {
        let mut k = Keys::default();
        for vk in [VK_RETURN.0, VK_F2.0] {
            assert_eq!(press(&mut k, vk, true, 1, true), Does { tell: Some(CLOSE), take: false });
            assert_eq!(press(&mut k, vk, true, 1, false), NOTHING);
        }
        // Arrows are Explorer's: the preview follows its selection.
        assert_eq!(press(&mut k, 0x28, true, 1, true), NOTHING);
    }
}
