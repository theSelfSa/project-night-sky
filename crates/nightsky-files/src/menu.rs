//! The right-click menu. All of it is behind [`show`]: what shows now is
//! Windows' own menu for the files, with everything other programs add to it.

use std::cell::RefCell;
use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, CMF_CANRENAME, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_CONTROL_DOWN, CMIC_MASK_PTINVOKE, CMIC_MASK_SHIFT_DOWN, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, GCS_VERBW, IContextMenu, IContextMenu2, IContextMenu3, IShellFolder,
    SHBindToObject,
};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR};
use windows::core::{HSTRING, Interface, PCSTR, PCWSTR, PSTR, Result};

use crate::browser::{Ask, Chosen};
use crate::shell::{self, Id, Within};

/// The struct's wide letters count.
const UNICODE: u32 = 0x4000;

thread_local! {
    /// The menu that's open: it draws some of its own lines.
    static OPEN: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

/// Shows the menu for what was asked about, at `at` on the screen, and waits
/// until it's gone. What's ours to do comes back; the rest is done.
pub fn show(window: HWND, ask: &Ask, at: POINT, has_folder: bool) -> Chosen {
    run(window, ask, at, has_folder).unwrap_or(Chosen::Nothing)
}

/// Windows' menu for some files in a folder, or for the folder's own ground.
fn menu_of(window: HWND, ask: &Ask) -> Result<IContextMenu> {
    // SAFETY: COM calls on this thread, with lists that outlive them.
    unsafe {
        if !ask.ours {
            return shell::item(&ask.folder)?.BindToHandler(None, &BHID_SFUIObject);
        }
        if ask.items.is_empty() {
            let id = Id::of(&ask.folder)?;
            let folder: IShellFolder = SHBindToObject(None, id.raw(), None)?;
            return folder.CreateViewObject(window);
        }
        let names = ask.items.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        let w = Within::new(&ask.folder, names)?;
        w.folder.GetUIObjectOf(window, &w.raw(), None)
    }
}

fn run(window: HWND, ask: &Ask, at: POINT, has_folder: bool) -> Result<Chosen> {
    let menu = menu_of(window, ask)?;
    // SAFETY: the menu is ours and destroyed here; the calls are on the
    // thread the menu's handlers were made on.
    unsafe {
        let held = |k: u16| GetKeyState(i32::from(k)) < 0;
        let (shift, ctrl) = (held(VK_SHIFT.0), held(VK_CONTROL.0));
        let popup = CreatePopupMenu()?;
        let mut flags = CMF_NORMAL;
        if ask.ours && ask.items.len() == 1 {
            flags |= CMF_CANRENAME;
        }
        if shift {
            flags |= CMF_EXTENDEDVERBS;
        }
        let filled = menu.QueryContextMenu(popup, 0, 1, 0x7FFF, flags).ok();
        OPEN.set(Some(menu.clone()));
        let id = if filled.is_ok() { TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, window, None).0 as usize } else { 0 };
        OPEN.set(None);
        let did = if id == 0 { Ok(Chosen::Nothing) } else { chosen(window, ask, &menu, id - 1, at, (shift, ctrl), has_folder) };
        let _ = DestroyMenu(popup);
        did
    }
}

/// # Safety
/// `id` is one the menu was filled with, on this thread.
unsafe fn chosen(window: HWND, ask: &Ask, menu: &IContextMenu, id: usize, at: POINT, (shift, ctrl): (bool, bool), has_folder: bool) -> Result<Chosen> {
    let mut verb = [0u16; 128];
    // SAFETY: writes into a local buffer, whose length in letters is told.
    let named = unsafe { menu.GetCommandString(id, GCS_VERBW, None, PSTR(verb.as_mut_ptr().cast()), verb.len() as u32) }.is_ok();
    let verb = if named { String::from_utf16_lossy(&verb[..verb.iter().position(|c| *c == 0).unwrap_or(0)]).to_lowercase() } else { String::new() };
    if let Some(ours) = ours(&verb, ask, shift, has_folder) {
        return Ok(ours);
    }
    // Under test nothing is run that could reach beyond the made-up files.
    if crate::bounds::boxed().is_some() {
        return Ok(Chosen::Nothing);
    }
    let dir = HSTRING::from(Path::new(&ask.folder));
    let number = id as u16 as usize;
    let mut info = CMINVOKECOMMANDINFOEX {
        cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: UNICODE | CMIC_MASK_PTINVOKE,
        hwnd: window,
        lpVerb: PCSTR(number as *const u8),
        lpVerbW: PCWSTR(number as *const u16),
        lpDirectoryW: PCWSTR(dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ptInvoke: at,
        ..Default::default()
    };
    if shift {
        info.fMask |= CMIC_MASK_SHIFT_DOWN;
    }
    if ctrl {
        info.fMask |= CMIC_MASK_CONTROL_DOWN;
    }
    // SAFETY: the struct and the folder's name outlive the call.
    unsafe { menu.InvokeCommand((&raw const info).cast::<CMINVOKECOMMANDINFO>()) }?;
    Ok(Chosen::Nothing)
}

/// The lines this window does itself: so that they can be undone here, and a
/// folder opens here.
fn ours(verb: &str, ask: &Ask, shift: bool, has_folder: bool) -> Option<Chosen> {
    let some = !ask.items.is_empty();
    Some(match verb {
        "open" if !ask.ours || has_folder => Chosen::Open,
        "opennewtab" if ask.items.len() == 1 => Chosen::OpenTab,
        "opennewwindow" if ask.items.len() == 1 => Chosen::OpenWindow,
        _ if !ask.ours => return None,
        "rename" if some => Chosen::Rename,
        "delete" if some => Chosen::Delete { good: shift },
        "cut" if some => Chosen::Cut,
        "copy" if some => Chosen::Copy,
        "paste" if !some => Chosen::Paste,
        "newfolder" if !some => Chosen::NewFolder,
        _ => return None,
    })
}

/// The open menu's own messages: it draws some of its lines, and fills
/// others in only when they're opened.
pub fn message(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !matches!(message, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return None;
    }
    let menu = OPEN.with_borrow(Clone::clone)?;
    // SAFETY: passes on what Windows sent, on the menu's own thread.
    unsafe {
        if let Ok(m) = menu.cast::<IContextMenu3>() {
            let mut out = LRESULT(0);
            return m.HandleMenuMsg2(message, wparam, lparam, Some(&mut out)).is_ok().then_some(out);
        }
        let m = menu.cast::<IContextMenu2>().ok()?;
        if message == WM_MENUCHAR {
            return None;
        }
        m.HandleMenuMsg(message, wparam, lparam).is_ok().then_some(LRESULT(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use windows::Win32::UI::WindowsAndMessaging::GetMenuItemCount;

    fn ask(ours: bool, items: usize) -> Ask {
        Ask { folder: PathBuf::from(r"C:\made up"), items: (0..items).map(|i| PathBuf::from(format!(r"C:\made up\{i}"))).collect(), at: (0.0, 0.0), ours }
    }

    #[test]
    fn what_can_be_undone_is_done_here() {
        assert_eq!(ours("delete", &ask(true, 2), false, false), Some(Chosen::Delete { good: false }));
        assert_eq!(ours("delete", &ask(true, 2), true, false), Some(Chosen::Delete { good: true }));
        assert_eq!(ours("open", &ask(true, 1), false, true), Some(Chosen::Open));
        assert_eq!(ours("open", &ask(true, 1), false, false), None, "a file's own program");
        assert_eq!(ours("paste", &ask(true, 1), false, true), None, "into that folder, which Windows does");
        assert_eq!(ours("paste", &ask(true, 0), false, false), Some(Chosen::Paste));
        assert_eq!(ours("delete", &ask(false, 1), false, false), None);
        assert_eq!(ours("properties", &ask(true, 1), false, false), None);
    }

    /// Windows' menu is asked for and filled for each way, and never shown.
    #[test]
    fn windows_has_a_menu_for_files_a_folder_and_its_ground() {
        let _com = shell::Com::new();
        let b = crate::testbox::Box::new("menu");
        let files = vec![b.file("one.txt", b"1"), b.file("two.txt", b"2")];
        let asks = [
            Ask { folder: b.dir.clone(), items: files, at: (0.0, 0.0), ours: true },
            Ask { folder: b.dir.clone(), items: Vec::new(), at: (0.0, 0.0), ours: true },
            Ask { folder: b.dir.clone(), items: vec![b.dir.clone()], at: (0.0, 0.0), ours: false },
        ];
        for (i, a) in asks.iter().enumerate() {
            let menu = menu_of(HWND::default(), a).unwrap_or_else(|e| panic!("{i}: {e}"));
            // SAFETY: a menu of the test's own.
            unsafe {
                let popup = CreatePopupMenu().unwrap();
                menu.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL).ok().unwrap();
                assert!(GetMenuItemCount(Some(popup)) > 0, "{i}");
                DestroyMenu(popup).unwrap();
            }
        }
    }
}
