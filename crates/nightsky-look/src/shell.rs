//! What's selected in Explorer, or on the desktop, and where it is on the
//! screen. Asked of Explorer from a thread of its own: it can take its time,
//! and the preview goes on moving meanwhile.
//!
//! The keyboard stays Explorer's. While a preview is open this hears what
//! Explorer tells assistive apps (a new item has the focus), and reads the
//! selection again each time.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, IServiceProvider};
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::System::Threading::SetEvent;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{CUIAutomation8, HWINEVENTHOOK, IUIAutomation, IUIAutomation6, IUIAutomationElement, SetWinEventHook, UIA_ListItemControlTypeId, UnhookWinEvent};
use windows::Win32::UI::Shell::{
    IFolderView2, IShellBrowser, IShellItem, IShellWindows, SID_STopLevelBrowser, SIGDN, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SVGIO_ALLVIEW, SVGIO_SELECTION, SVSI_DESELECTOTHERS, SVSI_ENSUREVISIBLE,
    SVSI_FOCUSED, SVSI_SELECT, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_FOCUS, EVENT_OBJECT_SELECTIONREMOVE, EVENT_SYSTEM_FOREGROUND, GUITHREADINFO, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowThreadProcessId, IsChild, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::core::Interface;

use crate::page::{Com, Item};

/// What the window's thread asks.
pub enum Ask {
    /// What's selected now, and tell of every change until [`Ask::Rest`].
    Look,
    /// Where that item is now, for closing back into it.
    Where,
    /// Select the next item, or the one before.
    Step(i32),
    Rest,
}

/// The item selected, and its rectangle on the screen if that's known.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub item: Item,
    pub at: Option<RECT>,
}

pub enum Told {
    /// What's selected, or nothing.
    Picked(Option<Picked>),
    Where(Option<RECT>),
    /// Explorer isn't in front any more, or something else in it has the keyboard.
    Left,
}

/// A long wait for Explorer is given up.
const PATIENCE: u32 = 600;
/// The focus moves before the selection is written down.
const SETTLES: Duration = Duration::from_millis(4);
/// Another window in front is sure after this.
const APART: Duration = Duration::from_millis(30);
/// Mostly, that is: now and then it takes Windows longer, with no more news of
/// it. So it's looked at this often, each time after twice as long.
const LOOKS: u32 = 6;

thread_local! {
    /// What happened since last looked: the front window changed, the item did.
    static HEARD: RefCell<(bool, bool)> = const { RefCell::new((false, false)) };
}

unsafe extern "system" fn hear(_: HWINEVENTHOOK, event: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    HEARD.with(|h| {
        let mut h = h.borrow_mut();
        if event == EVENT_SYSTEM_FOREGROUND { h.0 = true } else { h.1 = true }
    });
}

/// Hooks that live while a preview does.
struct Ears(Vec<HWINEVENTHOOK>);

impl Ears {
    fn new(process: u32) -> Ears {
        // The second range: an item has the focus, is selected, or isn't any more.
        let on = |from, to, process| {
            // SAFETY: called back on this thread, out of context; unhooked on drop.
            unsafe { SetWinEventHook(from, to, None, Some(hear), process, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
        };
        Ears([on(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0), on(EVENT_OBJECT_FOCUS, EVENT_OBJECT_SELECTIONREMOVE, process)].into_iter().filter(|h| !h.is_invalid()).collect())
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            // SAFETY: set by us, on this thread.
            let _ = unsafe { UnhookWinEvent(h) };
        }
    }
}

fn class(h: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: writes into a local buffer.
    let len = unsafe { GetClassNameW(h, &mut name) };
    String::from_utf16_lossy(&name[..len.max(0) as usize])
}

/// Explorer's window in front, and the list of items in it that has the
/// keyboard. None when anything else has: a name being typed, the address or
/// the search box, a menu, the folder tree.
pub fn list_in_front() -> Option<(HWND, HWND)> {
    // SAFETY: plain queries, into our own struct.
    unsafe {
        let top = GetForegroundWindow();
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(GetWindowThreadProcessId(top, None), &mut info).ok()?;
        nightsky_win::look::on_items(&class(top), &class(info.hwndFocus), !info.hwndCaret.is_invalid(), info.flags.0).then_some((top, info.hwndFocus))
    }
}

struct Explorer {
    windows: IShellWindows,
    uia: IUIAutomation,
}

impl Explorer {
    fn new() -> windows::core::Result<Explorer> {
        // SAFETY: creates two COM objects on this thread, joined to COM.
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_ALL)?;
            if let Ok(u) = uia.cast::<IUIAutomation6>() {
                let _ = u.SetConnectionTimeout(PATIENCE);
                let _ = u.SetTransactionTimeout(PATIENCE);
            }
            Ok(Explorer { windows: CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?, uia })
        }
    }

    /// The view the list in front belongs to: a window can have many tabs.
    fn view(&self, top: HWND, list: HWND) -> Option<IFolderView2> {
        // SAFETY: COM calls on this thread with our own arguments.
        unsafe {
            let view_of = |d: &windows::Win32::System::Com::IDispatch| -> Option<(IFolderView2, HWND)> {
                let browser: IShellBrowser = d.cast::<IServiceProvider>().ok()?.QueryService(&SID_STopLevelBrowser).ok()?;
                let view = browser.QueryActiveShellView().ok()?;
                Some((view.cast().ok()?, view.GetWindow().ok()?))
            };
            if class(top) != "CabinetWClass" {
                let mut hwnd = 0;
                let d = self.windows.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH).ok()?;
                return view_of(&d).map(|v| v.0);
            }
            (0..self.windows.Count().ok()?).filter_map(|i| self.windows.Item(&VARIANT::from(i)).ok()).filter_map(|d| view_of(&d)).find(|(_, h)| IsChild(*h, list).as_bool()).map(|v| v.0)
        }
    }

    /// The rectangle of the item with the focus, if it's an item that has it.
    fn focused(&self) -> Result<Option<RECT>, ()> {
        // SAFETY: COM calls on this thread.
        unsafe {
            let Ok(mut e) = self.uia.GetFocusedElement() else { return Ok(None) };
            let class = |e: &IUIAutomationElement| e.CurrentClassName().map(|c| c.to_string()).unwrap_or_default();
            if class(&e) == "UIRenameTextElement" {
                return Err(());
            }
            // In Details a cell of the row can have it.
            if class(&e) == "UIProperty"
                && let Ok(up) = self.uia.ControlViewWalker().and_then(|w| w.GetParentElement(&e))
            {
                e = up;
            }
            let item = e.CurrentControlType().is_ok_and(|t| t == UIA_ListItemControlTypeId);
            Ok(if item { e.CurrentBoundingRectangle().ok().filter(|r| r.right > r.left && r.bottom > r.top) } else { None })
        }
    }

    /// What's selected. An error when something else has the keyboard.
    fn picked(&self) -> Result<Option<Picked>, ()> {
        let Some((top, list)) = list_in_front() else { return Err(()) };
        let at = self.focused()?;
        let Some(view) = self.view(top, list) else { return Ok(None) };
        // SAFETY: COM calls on this thread with our own arguments.
        unsafe {
            // The one the keyboard is on, if it's among those selected. With none
            // selected it's that one too: the same Space selects it.
            let none = view.ItemCount(SVGIO_SELECTION).unwrap_or(0) < 1;
            let on = view.GetFocusedItem().ok().filter(|i| *i >= 0 && if none { at.is_some() } else { selected(&view, *i) });
            let Some(on) = on.or_else(|| view.GetSelectedItem(0).ok().filter(|_| !none)) else { return Ok(None) };
            let Ok(item) = view.GetItem::<IShellItem>(on) else { return Ok(None) };
            Ok(Some(Picked { item: about(&item), at }))
        }
    }

    fn step(&self, by: i32) {
        let Some(view) = list_in_front().and_then(|(top, list)| self.view(top, list)) else { return };
        // SAFETY: COM calls on this thread.
        unsafe {
            let count = view.ItemCount(SVGIO_ALLVIEW).unwrap_or(0);
            let now = view.GetFocusedItem().or_else(|_| view.GetSelectedItem(0)).unwrap_or(-1);
            let to = (now + by).clamp(0, (count - 1).max(0));
            if count > 0 && to != now {
                let _ = view.SelectItem(to, (SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_FOCUSED.0 | SVSI_ENSUREVISIBLE.0) as u32);
            }
        }
    }
}

/// Whether item `i` of the view is among those selected.
fn selected(view: &IFolderView2, i: i32) -> bool {
    // SAFETY: the shell allocates the id; it's used, then freed.
    unsafe {
        let Ok(id) = view.Item(i) else { return false };
        let state = view.GetSelectionState(id);
        CoTaskMemFree(Some(id.cast()));
        state.is_ok_and(|s| s & SVSI_SELECT.0 as u32 != 0)
    }
}

fn about(item: &IShellItem) -> Item {
    let name = |how: SIGDN| {
        // SAFETY: the shell allocates the text; it's read, then freed.
        unsafe {
            let text = item.GetDisplayName(how).ok()?;
            let out = text.to_string().ok();
            CoTaskMemFree(Some(text.0.cast()));
            out
        }
    };
    // SAFETY: a query on the item; these three are known without opening it.
    let is = unsafe { item.GetAttributes(SFGAO_FILESYSTEM | SFGAO_FOLDER | SFGAO_STREAM) }.unwrap_or_default();
    Item {
        path: if is.contains(SFGAO_FILESYSTEM) { name(SIGDN_FILESYSPATH).unwrap_or_default() } else { String::new() },
        name: name(SIGDN_NORMALDISPLAY).unwrap_or_default(),
        // A zip is a folder to the shell, and a file too.
        folder: is.contains(SFGAO_FOLDER) && !is.contains(SFGAO_STREAM),
    }
}

/// The thread's work: answers until the other side goes. `wake` is set when
/// something was asked.
pub fn run(asks: &Receiver<Ask>, wake: HANDLE, tell: &Sender<crate::Event>, rouse: &dyn Fn()) {
    let _com = Com::new(true);
    let explorer = match Explorer::new() {
        Ok(e) => e,
        Err(_) => return,
    };
    let say = |t: Told| {
        let _ = tell.send(crate::Event::Shell(t));
        rouse();
    };
    // While a preview is open: the hooks, the window it's for and what was last told.
    let mut open: Option<(Ears, Option<Picked>)> = None;
    let mut again: Option<Instant> = None;
    // The looks done since another window was said to come to the front.
    let mut looks = LOOKS;
    loop {
        loop {
            match asks.try_recv() {
                Ok(Ask::Look) => match explorer.picked() {
                    Ok(picked) => {
                        let mut process = 0;
                        // SAFETY: a plain query.
                        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
                        open = picked.is_some().then(|| (Ears::new(process), picked.clone()));
                        say(Told::Picked(picked));
                    }
                    Err(()) => say(Told::Left),
                },
                Ok(Ask::Where) => {
                    open = None;
                    say(Told::Where(list_in_front().and_then(|_| explorer.focused().ok().flatten())));
                }
                Ok(Ask::Step(by)) => {
                    explorer.step(by);
                    again = Some(Instant::now());
                }
                Ok(Ask::Rest) => open = None,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        // SAFETY: this thread's own messages, which bring the hooks' calls.
        unsafe {
            let wait = again.map_or(u32::MAX, |t| t.saturating_duration_since(Instant::now()).as_millis() as u32);
            MsgWaitForMultipleObjectsEx(Some(&[wake]), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        let (front, moved) = HEARD.with(|h| std::mem::take(&mut *h.borrow_mut()));
        let Some((_, last)) = open.as_mut() else {
            again = None;
            continue;
        };
        if front && list_in_front().is_none() {
            open = None;
            say(Told::Left);
            continue;
        }
        // The news can come before Windows has changed its mind about who's in
        // front, so that's looked at again a little later.
        if front {
            looks = 0;
        }
        if (moved || front) && again.is_none() {
            again = Some(Instant::now() + if front { APART } else { SETTLES });
        }
        if again.is_some_and(|t| t <= Instant::now()) {
            again = None;
            match explorer.picked() {
                Ok(p) if p != *last => {
                    last.clone_from(&p);
                    say(Told::Picked(p));
                }
                Ok(_) => {}
                Err(()) => {
                    open = None;
                    say(Told::Left);
                    continue;
                }
            }
            if looks + 1 < LOOKS {
                looks += 1;
                again = Some(Instant::now() + APART * 2u32.pow(looks));
            }
        }
    }
}

/// Wakes the thread that waits on `event`.
pub fn set(event: HANDLE) {
    // SAFETY: an event of ours, there as long as the program.
    let _ = unsafe { SetEvent(event) };
}

/// Where the item's icon is within its rectangle: at the left of a row, or
/// at the top of a tile with its name under it.
pub fn icon_in(r: RECT) -> RECT {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w > h * 2 {
        return RECT { right: r.left + h, ..r };
    }
    let side = (h * 2 / 3).min(w);
    let left = r.left + (w - side) / 2;
    RECT { left, top: r.top, right: left + side, bottom: r.top + side }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "asks the real desktop how many items it has"]
    fn the_desktops_view_is_found() {
        let _com = Com::new(true);
        let view = Explorer::new().unwrap().view(HWND::default(), HWND::default()).expect("the desktop's view");
        // SAFETY: a COM call on this thread.
        println!("{} items on the desktop", unsafe { view.ItemCount(SVGIO_ALLVIEW) }.unwrap());
    }

    #[test]
    fn the_icon_is_found_in_a_row_and_in_a_tile() {
        let r = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        assert_eq!(icon_in(r(100, 50, 900, 74)), r(100, 50, 124, 74));
        assert_eq!(icon_in(r(0, 0, 100, 150)), r(0, 0, 100, 100));
        assert_eq!(icon_in(r(0, 0, 76, 84)), r(10, 0, 66, 56));
    }
}
