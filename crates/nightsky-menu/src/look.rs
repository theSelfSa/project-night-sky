//! What's at a point of an Explorer window or the desktop, or selected there.

use nightsky_ipc::menu::{Can, Column, Kind, Place, View};
use windows::Win32::Foundation::{HWND, POINT, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{PKEY_DateModified, PKEY_ItemNameDisplay, PKEY_ItemTypeText, PKEY_Size};
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDataObject, IDispatch, IServiceProvider};
use windows::Win32::System::SystemServices::{SFGAO_CANCOPY, SFGAO_CANDELETE, SFGAO_CANMOVE, SFGAO_CANRENAME, SFGAO_FILESYSTEM, SFGAO_FLAGS, SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetClassNameW, IsChild, IsWindowVisible, WindowFromPoint};
use windows::core::{HSTRING, Interface, PWSTR, Result};

/// "This PC", as the shell writes it.
const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";

/// An item list the shell gave, freed with this.
pub(crate) struct Pidl(pub *mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        // SAFETY: the shell allocated it for us.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

/// A text the shell gave, freed once it's read.
pub(crate) fn text(p: PWSTR) -> String {
    // SAFETY: a string the shell allocated for us.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

pub(crate) struct Found {
    pub view: IFolderView2,
    /// The window's own automation; the desktop has none.
    pub browser: Option<IWebBrowser2>,
    pub desktop: bool,
    /// The folder on show. This PC has no path.
    pub folder: Pidl,
    pub folder_path: String,
    /// What's selected; none is the folder's background.
    pub items: Option<IShellItemArray>,
    pub kind: Kind,
    pub count: u32,
    pub first: String,
    attributes: SFGAO_FLAGS,
}

impl Found {
    /// Where everything selected is (the folder itself for its background).
    pub fn paths(&self) -> Vec<String> {
        let Some(items) = &self.items else { return vec![self.folder_path.clone()] };
        // SAFETY: plain reads of an array of our own.
        (0..self.count).filter_map(|i| unsafe { items.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok() }).map(text).collect()
    }

    /// Whether what it's for has gone meanwhile. Only the first few are looked at.
    pub fn gone(&self) -> bool {
        let missing = |p: &str| std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if self.items.is_none() {
            return missing(&self.folder_path);
        }
        missing(&self.first) || (self.count <= 64 && self.paths().iter().any(|p| missing(p)))
    }

    pub fn place(&self) -> Place {
        let has = |f: SFGAO_FLAGS| self.items.is_some() && self.attributes.0 & f.0 != 0;
        Place {
            kind: self.kind,
            count: self.count,
            path: self.first.clone(),
            folder: self.folder_path.clone(),
            desktop: self.desktop,
            can: Can { copy: has(SFGAO_CANCOPY), cut: has(SFGAO_CANMOVE), delete: has(SFGAO_CANDELETE), rename: self.count == 1 && has(SFGAO_CANRENAME), paste: !self.folder_path.is_empty() && files_copied() },
            view: view_of(&self.view),
            sort: sort_of(&self.view),
        }
    }
}

/// Whether the clipboard has files: only what kind of thing is on it, never
/// the thing.
fn files_copied() -> bool {
    use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
    use windows::Win32::System::Ole::CF_HDROP;
    // SAFETY: a plain query.
    unsafe { IsClipboardFormatAvailable(CF_HDROP.0.into()) }.is_ok()
}

const VIEWS: [(View, FOLDERVIEWMODE, i32); 8] = [
    (View::ExtraLarge, FVM_ICON, 256),
    (View::Large, FVM_ICON, 96),
    (View::Medium, FVM_ICON, 48),
    (View::Small, FVM_SMALLICON, 16),
    (View::List, FVM_LIST, 16),
    (View::Details, FVM_DETAILS, 16),
    (View::Tiles, FVM_TILE, 48),
    (View::Content, FVM_CONTENT, 32),
];

fn view_of(view: &IFolderView2) -> Option<View> {
    let (mut mode, mut size) = (FVM_AUTO, 0);
    // SAFETY: fills two local values.
    unsafe { view.GetViewModeAndIconSize(&mut mode, &mut size) }.ok()?;
    if mode == FVM_ICON || mode == FVM_THUMBNAIL {
        return Some(match size {
            ..=48 => View::Medium,
            49..=96 => View::Large,
            _ => View::ExtraLarge,
        });
    }
    VIEWS.iter().find(|(_, m, _)| *m == mode).map(|(v, ..)| *v)
}

pub(crate) fn set_view(view: &IFolderView2, to: View) -> Result<()> {
    let (_, mode, size) = VIEWS.iter().find(|(v, ..)| *v == to).copied().unwrap_or(VIEWS[5]);
    // SAFETY: plain call.
    unsafe { view.SetViewModeAndIconSize(mode, size) }
}

const COLUMNS: [(Column, PROPERTYKEY); 4] = [(Column::Name, PKEY_ItemNameDisplay), (Column::Date, PKEY_DateModified), (Column::Type, PKEY_ItemTypeText), (Column::Size, PKEY_Size)];

fn sort_of(view: &IFolderView2) -> Option<(Column, bool)> {
    let mut now = [SORTCOLUMN::default()];
    // SAFETY: fills one local column.
    unsafe { view.GetSortColumns(&mut now) }.ok()?;
    COLUMNS.iter().find(|(_, k)| k.fmtid == now[0].propkey.fmtid && k.pid == now[0].propkey.pid).map(|(c, _)| (*c, now[0].direction == SORT_DESCENDING))
}

pub(crate) fn set_sort(view: &IFolderView2, by: Column, down: bool) -> Result<()> {
    let key = COLUMNS.iter().find(|(c, _)| *c == by).map_or(PKEY_ItemNameDisplay, |(_, k)| *k);
    // SAFETY: reads one local column.
    unsafe { view.SetSortColumns(&[SORTCOLUMN { propkey: key, direction: if down { SORT_DESCENDING } else { SORT_ASCENDING } }]) }
}

pub(crate) fn class_of(h: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: fills a local buffer.
    let n = unsafe { GetClassNameW(h, &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

#[derive(Default)]
pub(crate) struct Looker {
    windows: Option<IShellWindows>,
    reader: Option<IUIAutomation>,
}

/// What's under the pointer, as a screen reader would say.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Under {
    Item,
    Background,
    /// A header, a scroll bar, a group's name: Windows' own menu is right there.
    Other,
}

impl Looker {
    fn windows(&mut self) -> Option<IShellWindows> {
        if self.windows.is_none() {
            // SAFETY: an ordinary COM object.
            self.windows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL) }.ok();
        }
        self.windows.clone()
    }

    fn reader(&mut self) -> Option<IUIAutomation> {
        if self.reader.is_none() {
            // SAFETY: an ordinary COM object.
            self.reader = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok();
            if let Some(two) = self.reader.as_ref().and_then(|r| r.cast::<IUIAutomation2>().ok()) {
                // A window that doesn't answer is given up on soon.
                // SAFETY: plain settings.
                unsafe {
                    let _ = two.SetAutoSetFocus(false);
                    let _ = two.SetConnectionTimeout(500);
                    let _ = two.SetTransactionTimeout(500);
                }
            }
        }
        self.reader.clone()
    }

    pub(crate) fn warm(&mut self) {
        let _ = self.windows();
        if let Some(r) = self.reader() {
            // SAFETY: a plain read.
            let _ = unsafe { r.GetRootElement() };
        }
    }

    pub(crate) fn look(&mut self, top: HWND, at: Option<(i32, i32)>) -> Option<Found> {
        let desktop = matches!(class_of(top).as_str(), "Progman" | "WorkerW");
        // SAFETY: a plain query.
        let under = at.map(|(x, y)| unsafe { WindowFromPoint(POINT { x, y }) });
        let (browser, dispatch) = if desktop { (self.desktop()?, None) } else { self.window(top, under)? };
        // SAFETY: shell objects of that window, each checked as it comes; names
        // are read of the folder's own item list.
        let (view, folder, folder_path, parsing) = unsafe {
            let view: IFolderView2 = browser.QueryActiveShellView().ok()?.cast().ok()?;
            let folder = Pidl(view.GetFolder::<IPersistFolder2>().ok()?.GetCurFolder().ok()?);
            let name = |how| SHGetNameFromIDList(folder.0, how).map(text).unwrap_or_default();
            let (path, parsing) = (name(SIGDN_FILESYSPATH), name(SIGDN_DESKTOPABSOLUTEPARSING));
            (view, folder, path, parsing)
        };
        let this_pc = parsing.eq_ignore_ascii_case(THIS_PC);
        if !this_pc && !ordinary(&folder_path) {
            return None;
        }
        let there = at.map(|at| self.select_at(at).unwrap_or(Under::Other));
        let items = match there {
            Some(Under::Other) => return None,
            Some(Under::Background) => {
                // A press beside the items lets them go, as Windows' own does.
                // SAFETY: plain call on the view.
                let _ = unsafe { view.cast::<IShellView>().and_then(|v| v.SelectItem(std::ptr::null(), SVSI_DESELECTOTHERS.0 as u32)) };
                None
            }
            // SAFETY: the view's own selection, copied into this program.
            _ => unsafe { view.Items::<IDataObject>(SVGIO_SELECTION).and_then(|d| SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(&d)) }.ok(),
        };
        // SAFETY: a plain read.
        let items = items.filter(|i| unsafe { i.GetCount() }.unwrap_or(0) > 0);
        if there == Some(Under::Item) && items.is_none() {
            return None;
        }
        let browser = dispatch.and_then(|d: IDispatch| d.cast::<IWebBrowser2>().ok());
        let Some(items) = items else {
            if this_pc {
                return None;
            }
            return Some(Found { view, browser, desktop, folder, first: folder_path.clone(), folder_path, items: None, kind: Kind::Background, count: 0, attributes: SFGAO_FLAGS(0) });
        };
        // SAFETY: plain reads of an array of our own.
        let (count, attributes, first) = unsafe {
            let mask = SFGAO_FLAGS(SFGAO_CANCOPY.0 | SFGAO_CANMOVE.0 | SFGAO_CANDELETE.0 | SFGAO_CANRENAME.0 | SFGAO_FOLDER.0 | SFGAO_STREAM.0 | SFGAO_FILESYSTEM.0);
            let first = items.GetItemAt(0).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(text)?;
            (items.GetCount().ok()?, items.GetAttributes(SIATTRIBFLAGS_AND, mask).ok()?, first)
        };
        // The Recycle Bin, This PC and the like on the desktop aren't files.
        if attributes.0 & SFGAO_FILESYSTEM.0 == 0 || (this_pc && !is_root(&first)) {
            return None;
        }
        let kind = kind_of(&first, count, attributes.0 & SFGAO_FOLDER.0 != 0 && attributes.0 & SFGAO_STREAM.0 == 0);
        if kind == Kind::Drive && count > 1 {
            return None;
        }
        Some(Found { view, browser, desktop, folder, folder_path, items: Some(items), kind, count, first, attributes })
    }

    /// The desktop's own view.
    fn desktop(&mut self) -> Option<IShellBrowser> {
        let windows = self.windows()?;
        let (empty, mut h) = (VARIANT::default(), 0);
        // SAFETY: asks for the desktop's window among Explorer's.
        unsafe {
            let d = windows.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH).ok()?;
            d.cast::<IServiceProvider>().ok()?.QueryService::<IShellBrowser>(&SID_STopLevelBrowser).ok()
        }
    }

    /// The view on show in an Explorer window: its tab that `under` is in, or
    /// the one in front.
    fn window(&mut self, top: HWND, under: Option<HWND>) -> Option<(IShellBrowser, Option<IDispatch>)> {
        let windows = self.windows()?;
        // SAFETY: walks Explorer's own list of its windows.
        unsafe {
            for i in 0..windows.Count().ok()? {
                let Ok(d) = windows.Item(&VARIANT::from(i)) else { continue };
                let Ok(browser) = d.cast::<IServiceProvider>().and_then(|s| s.QueryService::<IShellBrowser>(&SID_STopLevelBrowser)) else { continue };
                let Ok(tab) = browser.GetWindow() else { continue };
                if GetAncestor(tab, GA_ROOT) != top || !IsWindowVisible(tab).as_bool() {
                    continue;
                }
                if under.is_none_or(|u| u == tab || IsChild(tab, u).as_bool()) {
                    return Some((browser, Some(d)));
                }
            }
        }
        None
    }

    /// What's at a point; an item there is selected, unless it's one of the
    /// selected already.
    fn select_at(&mut self, (x, y): (i32, i32)) -> Option<Under> {
        let reader = self.reader()?;
        // SAFETY: reads what's on screen there, and selects the one item.
        unsafe {
            let mut at = reader.ElementFromPoint(POINT { x, y }).ok()?;
            let walker = reader.ControlViewWalker().ok()?;
            // A few steps up from a name or an icon to the item it's part of.
            for _ in 0..6 {
                let what = at.CurrentControlType().ok()?;
                if what == UIA_ListItemControlTypeId {
                    let item: IUIAutomationSelectionItemPattern = at.GetCurrentPatternAs(UIA_SelectionItemPatternId).ok()?;
                    if !item.CurrentIsSelected().ok()?.as_bool() {
                        item.Select().ok()?;
                    }
                    return Some(Under::Item);
                }
                if what == UIA_ListControlTypeId || what == UIA_PaneControlTypeId {
                    return Some(Under::Background);
                }
                if [UIA_HeaderControlTypeId, UIA_HeaderItemControlTypeId, UIA_ScrollBarControlTypeId, UIA_GroupControlTypeId].contains(&what) {
                    return Some(Under::Other);
                }
                at = walker.GetParentElement(&at).ok()?;
            }
        }
        Some(Under::Other)
    }
}

/// A folder on a disk: not the inside of an archive, a library or the bin.
fn ordinary(path: &str) -> bool {
    !path.is_empty() && !path.to_lowercase().contains("\\$recycle.bin") && std::path::Path::new(path).is_dir()
}

fn is_root(path: &str) -> bool {
    path.len() <= 3 && path.as_bytes().get(1) == Some(&b':')
}

fn kind_of(first: &str, count: u32, folders: bool) -> Kind {
    if is_root(first) {
        Kind::Drive
    } else if count == 1 && folders {
        Kind::Folder
    } else {
        Kind::Files
    }
}

/// A shell item by its path.
pub(crate) fn item(path: &str) -> Result<IShellItem> {
    // SAFETY: the text lives for the call.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_told_by_what_is_selected() {
        assert_eq!(kind_of("C:\\", 1, true), Kind::Drive);
        assert_eq!(kind_of("C:\\made up", 1, true), Kind::Folder);
        assert_eq!(kind_of("C:\\made up", 2, true), Kind::Files);
        assert_eq!(kind_of("C:\\made up\\a.txt", 1, false), Kind::Files);
    }

    #[test]
    fn only_a_folder_on_a_disk_is_ours() {
        assert!(ordinary(&std::env::temp_dir().display().to_string()));
        assert!(!ordinary("") && !ordinary("C:\\$Recycle.Bin\\S-1-5-21") && !ordinary("C:\\no such folder here"));
        assert!(!ordinary(&std::env::current_exe().unwrap().display().to_string()), "an archive is a file");
    }
}
