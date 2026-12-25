//! Windows' own menu for what was found: built, read as data, filled in and
//! run. Its lines' numbers are the ones Windows gave them; a line with more
//! behind it gets one past those.

use std::collections::VecDeque;

use nightsky_ipc::menu::{Line, Picture};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, GetDIBits, GetObjectW, HBITMAP};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCSTR, PCWSTR, PSTR, PWSTR, Result};

use crate::look::{Found, item};

/// The first and last number Windows' menu may use.
pub(crate) const FIRST: u32 = 1;
pub(crate) const LAST: u32 = 0x7FFF;
/// Lines with more behind them are numbered from here.
const BEHIND: u32 = 0x1_0000;
/// The most lines read of one menu, and how deep: a broken one ends.
const MOST: i32 = 400;
const DEEP: usize = 3;

pub(crate) enum Next {
    Lines(u32, Vec<Line>),
    Full,
    Icon(u32, Picture),
}

struct Behind {
    line: u32,
    menu: HMENU,
    /// Where its line is in the menu it's in.
    at: usize,
    depth: usize,
}

pub(crate) struct ShellMenu {
    shell: IContextMenu,
    three: Option<IContextMenu3>,
    menu: HMENU,
    /// The folder's own menu, with New in it.
    pub background: bool,
    pub lines: Vec<Line>,
    behind: VecDeque<Behind>,
    full_said: bool,
    icons: VecDeque<(u32, HBITMAP)>,
    verbs: Vec<(u32, String)>,
    last: u32,
}

impl Drop for ShellMenu {
    fn drop(&mut self) {
        // SAFETY: our own menu.
        let _ = unsafe { DestroyMenu(self.menu) };
    }
}

/// What runs a thing's verbs: the shell's handler for it, before its menu is built.
pub(crate) fn handler(found: &Found, owner: HWND) -> Result<IContextMenu> {
    // SAFETY: shell objects of our own making.
    unsafe {
        match &found.items {
            Some(items) => items.BindToHandler(None, &BHID_SFUIObject),
            None => SHBindToObject::<_, _, IShellFolder>(None, found.folder.0, None)?.CreateViewObject(owner),
        }
    }
}

impl ShellMenu {
    pub(crate) fn read(found: &Found, owner: HWND) -> Result<Self> {
        let rename = if found.place().can.rename { CMF_CANRENAME } else { 0 };
        Self::of(handler(found, owner)?, found.items.is_none(), rename)
    }

    fn of(shell: IContextMenu, background: bool, flags: u32) -> Result<Self> {
        // SAFETY: a menu of our own, which the shell fills in.
        let menu = unsafe { CreatePopupMenu()? };
        let three = shell.cast().ok();
        let mut it = Self { shell, three, menu, background, lines: Vec::new(), behind: VecDeque::new(), full_said: false, icons: VecDeque::new(), verbs: Vec::new(), last: BEHIND };
        // SAFETY: the menu above, with numbers of our choosing.
        unsafe { it.shell.QueryContextMenu(menu, 0, FIRST, LAST, CMF_NORMAL | CMF_EXPLORE | flags) }.ok()?;
        it.lines = it.lines_of(menu, 0);
        Ok(it)
    }

    /// What's read next: what's behind the lines comes before any picture.
    pub(crate) fn next(&mut self) -> Option<Next> {
        if let Some(b) = self.behind.pop_front() {
            if let Some(three) = &self.three {
                let mut answer = LRESULT(0);
                // SAFETY: the message Windows sends as it opens one.
                let _ = unsafe { three.HandleMenuMsg2(WM_INITMENUPOPUP, WPARAM(b.menu.0 as usize), LPARAM(b.at as isize), Some(&mut answer)) };
            }
            return Some(Next::Lines(b.line, self.lines_of(b.menu, b.depth)));
        }
        if !self.full_said {
            self.full_said = true;
            return Some(Next::Full);
        }
        while let Some((line, bitmap)) = self.icons.pop_front() {
            if let Some(p) = picture(bitmap) {
                return Some(Next::Icon(line, p));
            }
        }
        None
    }

    fn lines_of(&mut self, menu: HMENU, depth: usize) -> Vec<Line> {
        // SAFETY: a plain read.
        let n = unsafe { GetMenuItemCount(Some(menu)) }.clamp(0, MOST);
        let mut lines: Vec<Line> = (0..n).filter_map(|i| self.line(menu, i as u32, depth)).collect();
        // One that Project Night Sky does itself, and ones that can't be run from here.
        lines.retain(|l| !matches!(l.verb.as_str(), "copyaspath" | "windows.share" | "windows.modernshare"));
        lines
    }

    fn line(&mut self, menu: HMENU, at: u32, depth: usize) -> Option<Line> {
        let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_BITMAP, ..Default::default() };
        // SAFETY: reads our own menu; the text's buffer is sized by the first ask.
        let text = unsafe {
            GetMenuItemInfoW(menu, at, true, &mut info).ok()?;
            let mut text = vec![0u16; info.cch as usize + 1];
            if info.cch > 0 {
                info.dwTypeData = PWSTR(text.as_mut_ptr());
                info.cch += 1;
                GetMenuItemInfoW(menu, at, true, &mut info).ok()?;
            }
            String::from_utf16_lossy(&text[..text.iter().position(|c| *c == 0).unwrap_or(0)])
        };
        if info.fType.contains(MFT_SEPARATOR) {
            return Some(Line::default());
        }
        // One an app draws itself says nothing here.
        if text.trim().is_empty() {
            return None;
        }
        let more = !info.hSubMenu.is_invalid();
        let id = if more {
            self.last += 1;
            if depth < DEEP {
                self.behind.push_back(Behind { line: self.last, menu: info.hSubMenu, at: at as usize, depth: depth + 1 });
            }
            self.last
        } else {
            info.wID
        };
        if !more && !(FIRST..=LAST).contains(&id) {
            return None;
        }
        let verb = if more { String::new() } else { self.verb_of(id) };
        if !verb.is_empty() {
            self.verbs.push((id, verb.clone()));
        }
        // The low numbers are Windows' own little marks, not bitmaps.
        if info.hbmpItem.0 as isize > 12 {
            self.icons.push_back((id, info.hbmpItem));
        }
        let on = info.fState.contains(MFS_CHECKED);
        let round = info.fType.contains(MFT_RADIOCHECK);
        Some(Line { id, text, verb, off: info.fState.contains(MFS_DISABLED), tick: on && !round, dot: on && round, more })
    }

    fn verb_of(&self, id: u32) -> String {
        let mut name = [0u16; 260];
        // SAFETY: fills a local buffer; asked for wide text, its length is in characters.
        let said = unsafe { self.shell.GetCommandString((id - FIRST) as usize, GCS_VERBW, None, PSTR(name.as_mut_ptr().cast()), name.len() as u32 - 1) };
        if said.is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)]).to_lowercase()
    }

    /// What Windows calls what a line does.
    pub(crate) fn verb(&self, line: u32) -> &str {
        self.verbs.iter().find(|(id, _)| *id == line).map_or("", |(_, v)| v)
    }

    pub(crate) fn run(&self, line: u32, folder: &str, owner: HWND) -> Result<()> {
        if !(FIRST..=LAST).contains(&line) {
            return Err(E_INVALIDARG.into());
        }
        invoke(&self.shell, What::Line(line), folder, owner)
    }
}

pub(crate) enum What<'a> {
    Line(u32),
    Verb(&'a str),
}

/// Runs a line, or a verb by its name, of a menu handler.
pub(crate) fn invoke(shell: &IContextMenu, what: What, folder: &str, owner: HWND) -> Result<()> {
    const UNICODE: u32 = 0x4000;
    const ON_ITS_OWN_THREAD: u32 = 0x10_0000;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let folder = wide(folder);
    let name = if let What::Verb(v) = what { v } else { "" };
    let (narrow_name, wide_name) = (format!("{name}\0"), wide(name));
    let (verb, verb_w) = match what {
        // A number in a pointer's place: the line counted from the first.
        What::Line(line) => (PCSTR((line - FIRST) as usize as *const u8), PCWSTR((line - FIRST) as usize as *const u16)),
        What::Verb(_) => (PCSTR(narrow_name.as_ptr()), PCWSTR(wide_name.as_ptr())),
    };
    let info = CMINVOKECOMMANDINFOEX { cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32, fMask: UNICODE | ON_ITS_OWN_THREAD, hwnd: owner, lpVerb: verb, lpVerbW: verb_w, lpDirectoryW: PCWSTR(folder.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default() };
    // SAFETY: the texts live for the call; the larger structure says its size.
    unsafe { shell.InvokeCommand((&raw const info).cast()) }
}

/// A menu's picture as premultiplied BGRA.
fn picture(bitmap: HBITMAP) -> Option<Picture> {
    // SAFETY: reads a bitmap the menu keeps, into a buffer of its size.
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut b).cast())) == 0 {
            return None;
        }
        let (w, h) = (b.bmWidth, b.bmHeight.abs());
        if !(1..=256).contains(&w) || !(1..=256).contains(&h) {
            return None;
        }
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let read = GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if read == 0 {
            return None;
        }
        whole(&mut pixels);
        Some(Picture { width: w as u32, height: h as u32, pixels })
    }
}

/// A picture made without any see-through part is solid; one with a colour
/// stronger than its own alpha wasn't premultiplied.
fn whole(pixels: &mut [u8]) {
    let seen = pixels.chunks_exact(4).any(|p| p[3] != 0);
    let plain = pixels.chunks_exact(4).any(|p| p[..3].iter().any(|c| *c > p[3]));
    for p in pixels.chunks_exact_mut(4) {
        if !seen {
            p[3] = 255;
        } else if plain {
            let a = u16::from(p[3]);
            for c in &mut p[..3] {
                *c = (u16::from(*c) * a / 255) as u8;
            }
        }
    }
}

/// Reads the menus of a file and a folder of our own and throws them away: the
/// first menu of a program loads what every app has put there (0.7 to 1.2 s
/// measured), and the next takes some 50 ms.
pub(crate) fn warm(owner: HWND) {
    let folder = std::env::temp_dir().join(format!("nightsky-menu-{}", std::process::id()));
    let file = folder.join("Project Night Sky.txt");
    if std::fs::create_dir_all(&folder).is_ok() && std::fs::write(&file, b"").is_ok() {
        let menu = |path: &std::path::Path| -> Result<ShellMenu> {
            // SAFETY: the shell's handler for a file of our own.
            ShellMenu::of(unsafe { item(&path.display().to_string())?.BindToHandler(None, &BHID_SFUIObject)? }, false, CMF_CANRENAME)
        };
        let inside = || -> Result<ShellMenu> {
            // SAFETY: the shell's handler for a folder of our own.
            let shell = unsafe { item(&folder.display().to_string())?.BindToHandler::<_, IShellFolder>(None, &BHID_SFObject)?.CreateViewObject(owner)? };
            ShellMenu::of(shell, true, 0)
        };
        for mut m in [menu(&file), menu(&folder), inside()].into_iter().flatten() {
            while m.next().is_some() {}
        }
    }
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_dir(&folder);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_comes_out_premultiplied_whatever_it_was() {
        let mut solid = [10, 20, 30, 0, 40, 50, 60, 0];
        whole(&mut solid);
        assert_eq!(solid, [10, 20, 30, 255, 40, 50, 60, 255]);
        let mut plain = [255, 255, 255, 128, 0, 0, 0, 0];
        whole(&mut plain);
        assert_eq!(plain, [128, 128, 128, 128, 0, 0, 0, 0]);
        let mut ready = [100, 0, 0, 128, 0, 0, 0, 0];
        whole(&mut ready);
        assert_eq!(ready, [100, 0, 0, 128, 0, 0, 0, 0]);
    }
}
