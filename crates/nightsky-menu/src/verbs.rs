//! What a place on the wheel or a line of the list does to what was found.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use nightsky_ipc::menu::{Kind, Out, Verb};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, HWND};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, GMDI_USEDISABLED, GUITHREADINFO, GetClassNameW, GetGUIThreadInfo, GetMenuDefaultItem, GetWindowThreadProcessId};
use windows::core::{HSTRING, Interface, Result};

use crate::Session;
use crate::look::{Found, Pidl, item, set_sort, set_view};
use crate::recycle::recycle;
use crate::shell_menu::{FIRST, LAST, What, handler, invoke};

fn out(r: Result<()>) -> Out {
    const CANCELLED: i32 = 0x8007_04C7_u32 as i32;
    match r {
        Ok(()) => Out::Done,
        Err(e) if e.code().0 == CANCELLED || e.code() == E_ABORT => Out::Stopped,
        Err(e) => Out::Failed(e.code().0),
    }
}

/// A line of Windows' own menu. Deleting and renaming go Project Night Sky's way, as they
/// do from the wheel.
pub(crate) fn run(s: &mut Session, line: u32, owner: HWND) -> Out {
    let Some(menu) = &s.menu else { return Out::Gone };
    if s.found.gone() {
        return Out::Gone;
    }
    match menu.verb(line) {
        "delete" if !menu.background => act(s, Verb::Delete, owner),
        "rename" if !menu.background => act(s, Verb::Rename, owner),
        verb => {
            let copies = matches!(verb, "copy" | "cut");
            // A new folder or file: its name is asked for, as Explorer does.
            let before = (menu.background && makes_something(verb)).then(|| names(&s.found.folder_path));
            let r = menu.run(line, &s.found.folder_path, owner);
            if copies && r.is_ok() {
                keep_copied();
            }
            if let (Some(before), Ok(())) = (before, &r) {
                name_the_new_one(&s.found, &before);
            }
            out(r)
        }
    }
}

pub(crate) fn act(s: &mut Session, verb: Verb, owner: HWND) -> Out {
    let f = &s.found;
    if f.gone() {
        return Out::Gone;
    }
    let named = |v: &str| handler(f, owner).and_then(|h| invoke(&h, What::Verb(v), &f.folder_path, owner));
    match verb {
        Verb::Open => out(open(f, owner)),
        Verb::Copy | Verb::Cut => {
            let r = named(if verb == Verb::Copy { "copy" } else { "cut" });
            if r.is_ok() {
                keep_copied();
            }
            out(r)
        }
        Verb::Paste => out(paste(&f.folder_path, owner)),
        Verb::Delete => f.items.as_ref().map_or(Out::Gone, |i| recycle(i, owner)),
        Verb::Rename => out(rename(f)),
        Verb::Eject => out(named("eject")),
        Verb::Properties => out(named("properties")),
        // SAFETY: plain call on the view.
        Verb::Refresh => out(f.view.cast::<IShellView>().and_then(|v| unsafe { v.Refresh() })),
        Verb::View(v) => out(set_view(&f.view, v)),
        Verb::Sort(by, down) => out(set_sort(&f.view, by, down)),
    }
}

/// What was copied is put on the clipboard whole, so it's there even when
/// this program isn't.
fn keep_copied() {
    // SAFETY: a plain call; it does nothing for a clipboard that isn't ours.
    let _ = unsafe { windows::Win32::System::Ole::OleFlushClipboard() };
}

/// Opens it as a double-click does: a folder in the window it's in, the rest
/// with what they open with.
fn open(f: &Found, owner: HWND) -> Result<()> {
    if let (Kind::Folder | Kind::Drive, Some(browser)) = (f.kind, &f.browser) {
        // SAFETY: the window's own automation.
        return unsafe { browser.Navigate2(&VARIANT::from(f.first.as_str()), None, None, None, None) };
    }
    let shell = handler(f, owner)?;
    // SAFETY: a menu of our own, only to ask which line is the double-click's.
    let line = unsafe {
        let menu = CreatePopupMenu()?;
        let read = shell.QueryContextMenu(menu, 0, FIRST, LAST, CMF_DEFAULTONLY | CMF_OPTIMIZEFORINVOKE);
        let line = GetMenuDefaultItem(menu, 0, GMDI_USEDISABLED);
        let _ = DestroyMenu(menu);
        read.ok()?;
        line
    };
    let what = if (FIRST..=LAST).contains(&line) { What::Line(line) } else { What::Verb("open") };
    invoke(&shell, what, &f.folder_path, owner)
}

pub(crate) fn paste(folder: &str, owner: HWND) -> Result<()> {
    // SAFETY: the shell's handler for the folder.
    let shell: IContextMenu = unsafe { item(folder)?.BindToHandler(None, &BHID_SFUIObject)? };
    invoke(&shell, What::Verb("paste"), folder, owner)
}

const NAME_IT: u32 = (SVSI_EDIT.0 | SVSI_DESELECTOTHERS.0 | SVSI_ENSUREVISIBLE.0 | SVSI_FOCUSED.0) as u32;

/// Puts the name of the selected item up to be typed over, in Explorer itself.
fn rename(f: &Found) -> Result<()> {
    let items = f.items.as_ref().ok_or(E_FAIL)?;
    // SAFETY: an item list of our own, read by the view during the call.
    unsafe {
        let whole = Pidl(SHGetIDListFromObject(&items.GetItemAt(0)?)?);
        let view = f.view.cast::<IShellView>()?;
        let window = view.GetWindow()?;
        let another = typing_a_name(window);
        view.SelectItem(ILFindLastID(whole.0), NAME_IT)?;
        if another {
            // Another name was up to be typed: that only ended it.
            let until = Instant::now() + Duration::from_millis(120);
            while Instant::now() < until {
                crate::pump();
                std::thread::sleep(Duration::from_millis(10));
            }
            if !typing_a_name(window) {
                view.SelectItem(ILFindLastID(whole.0), NAME_IT)?;
            }
        }
        Ok(())
    }
}

/// Whether the box a name is typed in has the keyboard, in a view's window.
fn typing_a_name(view: HWND) -> bool {
    let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let mut class = [0u16; 8];
    // SAFETY: plain queries that fill what's local.
    unsafe {
        let n = if GetGUIThreadInfo(GetWindowThreadProcessId(view, None), &mut g).is_ok() { GetClassNameW(g.hwndFocus, &mut class) } else { 0 };
        String::from_utf16_lossy(&class[..n.max(0) as usize]) == "Edit"
    }
}

/// What New makes is named after its ending (".txt"), or is a folder.
fn makes_something(verb: &str) -> bool {
    verb == "newfolder" || verb.starts_with('.')
}

fn names(folder: &str) -> HashSet<OsString> {
    std::fs::read_dir(folder).map(|all| all.flatten().map(|e| e.file_name()).collect()).unwrap_or_default()
}

fn name_the_new_one(f: &Found, before: &HashSet<OsString>) {
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        crate::pump();
        if let Some(name) = names(&f.folder_path).into_iter().find(|n| !before.contains(n)) {
            // Explorer hears of it a moment after it's made.
            if edit(f, &Path::new(&f.folder_path).join(name).display().to_string()).is_ok() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn edit(f: &Found, path: &str) -> Result<()> {
    // SAFETY: an item list of our own, read by the view during the call.
    unsafe {
        let mut whole = std::ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(path), None, &mut whole, 0, None)?;
        let whole = Pidl(whole);
        f.view.cast::<IShellView>()?.SelectItem(ILFindLastID(whole.0), NAME_IT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_new_makes_is_named() {
        assert!(makes_something("newfolder") && makes_something(".txt"));
        assert!(!makes_something("") && !makes_something("properties") && !makes_something("{1234}"));
    }
}
