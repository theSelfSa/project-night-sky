//! Windows' own names for files, which its file work, its drags and its menus
//! are asked with.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IShellFolder, IShellItem, IShellItemArray, SHBindToObject, SHCreateDataObject, SHCreateItemFromIDList, SHCreateShellItemArrayFromDataObject, SHCreateShellItemArrayFromIDLists, SHGetIDListFromObject, SHParseDisplayName, SIGDN, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Result};

/// This thread joined to COM, for as long as this lives.
pub struct Com(bool);

impl Com {
    pub fn new() -> Com {
        // SAFETY: joins this thread; undone on drop.
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs with the call above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// The shell's own name for something, freed with this.
pub struct Id(*mut ITEMIDLIST);

impl Id {
    pub fn of(path: &Path) -> Result<Id> {
        let mut list = std::ptr::null_mut();
        // SAFETY: the name outlives the call; the list is freed on drop.
        unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut list, 0, None)? };
        Ok(Id(list))
    }
    pub fn of_item(item: &IShellItem) -> Result<Id> {
        // SAFETY: the list is freed on drop.
        Ok(Id(unsafe { SHGetIDListFromObject(item)? }))
    }
    pub fn raw(&self) -> *const ITEMIDLIST {
        self.0
    }
    pub fn item(&self) -> Result<IShellItem> {
        // SAFETY: a list of ours.
        unsafe { SHCreateItemFromIDList(self.0) }
    }
}

// SAFETY: plain memory, freed once, from whichever thread has it.
unsafe impl Send for Id {}

impl Drop for Id {
    fn drop(&mut self) {
        // SAFETY: from the shell's allocator, freed once.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

pub fn item(path: &Path) -> Result<IShellItem> {
    Id::of(path)?.item()
}

/// What the shell calls `item`.
pub fn name(item: &IShellItem, how: SIGDN) -> Option<String> {
    // SAFETY: the shell allocates the text; it's read, then freed.
    unsafe {
        let text = item.GetDisplayName(how).ok()?;
        let out = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        out
    }
}

pub fn path(item: &IShellItem) -> Option<PathBuf> {
    name(item, SIGDN_FILESYSPATH).map(PathBuf::from)
}

/// A folder, and some of what's in it, as the shell names them. Naming them
/// by way of their folder is many times quicker than one by one.
pub struct Within {
    pub folder: IShellFolder,
    pub at: Id,
    pub children: Vec<Id>,
}

impl Within {
    pub fn new(folder: &Path, names: impl Iterator<Item = impl AsRef<str>>) -> Result<Within> {
        let at = Id::of(folder)?;
        // SAFETY: lists of ours; each child is freed with its Id.
        unsafe {
            let shell: IShellFolder = SHBindToObject(None, at.raw(), None)?;
            let mut children = Vec::new();
            for n in names {
                let mut child = std::ptr::null_mut();
                let mut attributes = 0;
                shell.ParseDisplayName(HWND::default(), None, &HSTRING::from(n.as_ref()), None, &mut child, &mut attributes)?;
                children.push(Id(child));
            }
            Ok(Within { folder: shell, at, children })
        }
    }
    pub fn raw(&self) -> Vec<*const ITEMIDLIST> {
        self.children.iter().map(Id::raw).collect()
    }
}

/// Where a shortcut goes. Nothing is looked for when that's gone.
pub fn target(link: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::Interface;
    // SAFETY: COM calls on this thread, and one into a local buffer.
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let mut to = [0u16; 1024];
        l.GetPath(&mut to, std::ptr::null_mut(), 0).ok()?;
        let n = to.iter().position(|c| *c == 0)?;
        (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&to[..n])))
    }
}

/// The shell's data for these files, as Explorer gives when you copy or drag
/// them. They're mostly from one folder, but needn't be.
pub fn data(paths: &[PathBuf]) -> Result<IDataObject> {
    let parent = paths.first().and_then(|p| p.parent()).filter(|f| paths.iter().all(|p| p.parent() == Some(f)));
    // SAFETY: lists that outlive the calls, which copy them.
    unsafe {
        if let Some(folder) = parent {
            let w = Within::new(folder, paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy()))?;
            return SHCreateDataObject(Some(w.at.raw()), Some(&w.raw()), None);
        }
        let ids = paths.iter().map(|p| Id::of(p)).collect::<Result<Vec<_>>>()?;
        let raw: Vec<*const ITEMIDLIST> = ids.iter().map(Id::raw).collect();
        let items: IShellItemArray = SHCreateShellItemArrayFromIDLists(&raw)?;
        items.BindToHandler(None, &windows::Win32::UI::Shell::BHID_DataObject)
    }
}

/// The files a data object holds: nothing when any of it isn't a file on a
/// disk (a phone's photo, a page's picture).
pub fn paths(data: &IDataObject) -> Vec<PathBuf> {
    // SAFETY: COM calls on this thread.
    unsafe {
        let Ok(items) = SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(data) else { return Vec::new() };
        let count = items.GetCount().unwrap_or(0);
        let out: Vec<PathBuf> = (0..count).filter_map(|i| items.GetItemAt(i).ok()).filter_map(|i| path(&i)).collect();
        if out.len() == count as usize { out } else { Vec::new() }
    }
}

