//! Installed apps as the Start menu lists them (desktop programs and Store
//! apps alike), and Windows' own file and folder picker.
//!
//! Needs COM (single-threaded) on the calling thread.

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IEnumShellItems, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
    SIGDN, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{HSTRING, PWSTR};

/// The files an app opened lately, as its jump list shows them: (name,
/// path), newest first. Only an app with an app id it names, or a package, has
/// a list another program can read. Needs COM on the calling thread.
/// https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-iapplicationdocumentlists
pub fn recent(app_id: &str, most: u32) -> Vec<(String, String)> {
    use windows::Win32::UI::Shell::Common::IObjectArray;
    use windows::Win32::UI::Shell::{ADLT_RECENT, ApplicationDocumentLists, IApplicationDocumentLists, SIGDN_DESKTOPABSOLUTEPARSING};
    let mut out = Vec::new();
    // SAFETY: COM objects on this thread; every string is copied, then freed.
    unsafe {
        let Ok(lists) = CoCreateInstance::<_, IApplicationDocumentLists>(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER) else { return out };
        if lists.SetAppID(&HSTRING::from(app_id)).is_err() {
            return out;
        }
        let Ok(items) = lists.GetList::<IObjectArray>(ADLT_RECENT, most) else { return out };
        for i in 0..items.GetCount().unwrap_or(0) {
            // A link in the list isn't a file of its own: left out.
            let Ok(item) = items.GetAt::<IShellItem>(i) else { continue };
            if let (Some(name), Some(path)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_DESKTOPABSOLUTEPARSING)) {
                out.push((name, path));
            }
        }
    }
    out
}

/// (name, `shell:AppsFolder\<id>`) for every app in the Start menu's list,
/// sorted by name; uninstallers and help files are left out.
pub fn installed() -> Vec<(String, String)> {
    let mut apps = Vec::new();
    // SAFETY: shell calls on this thread (COM joined here if it was not yet);
    // every returned string is copied, then freed.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from("shell:AppsFolder"), None) else { return apps };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return apps };
        loop {
            let mut batch = [None];
            let mut fetched = 0;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else { break };
            let (Some(name), Some(id)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_PARENTRELATIVEPARSING)) else { continue };
            let lower = format!("{name} {id}").to_lowercase();
            if ["uninstall", "readme", ".chm", ".txt", ".pdf", ".html", "http://", "https://"].iter().any(|w| lower.contains(w)) {
                continue;
            }
            apps.push((name, format!("shell:AppsFolder\\{id}")));
        }
    }
    apps.sort_by_key(|(n, _)| n.to_lowercase());
    apps.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    apps
}

unsafe fn text(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: (for the caller) a live item; the string is copied, then freed.
    unsafe {
        let p: PWSTR = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty())
    }
}

/// Windows' Open dialog for a file, or a folder; `None` when cancelled.
pub fn pick(folder: bool, owner: Option<isize>) -> Option<String> {
    // SAFETY: the dialog is created, shown and read on this thread.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut options = dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM;
        if folder {
            options |= FOS_PICKFOLDERS;
        }
        dialog.SetOptions(options).ok()?;
        let owner = owner.map(|h| windows::Win32::Foundation::HWND(h as *mut _));
        dialog.Show(owner).ok()?;
        text(&dialog.GetResult().ok()?, SIGDN_FILESYSPATH)
    }
}

/// Windows' Open dialog for one PNG picture, titled `title`; `None` when
/// cancelled.
pub fn pick_png(title: &str, owner: Option<isize>) -> Option<String> {
    // SAFETY: the dialog is created, shown and read on this thread, and the
    // strings outlive the calls that take them.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST).ok()?;
        let (name, spec) = (HSTRING::from("PNG pictures"), HSTRING::from("*.png"));
        let types = [windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC { pszName: windows::core::PCWSTR(name.as_ptr()), pszSpec: windows::core::PCWSTR(spec.as_ptr()) }];
        dialog.SetFileTypes(&types).ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
        let owner = owner.map(|h| windows::Win32::Foundation::HWND(h as *mut _));
        dialog.Show(owner).ok()?;
        text(&dialog.GetResult().ok()?, SIGDN_FILESYSPATH)
    }
}

/// Windows' Save dialog, offering `name`; the chosen path, `None` when cancelled.
pub fn pick_save(name: &str, owner: Option<isize>) -> Option<String> {
    // SAFETY: the dialog is created, shown and read on this thread, and the
    // strings outlive the calls that take them.
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM).ok()?;
        dialog.SetFileName(&HSTRING::from(name)).ok()?;
        let owner = owner.map(|h| windows::Win32::Foundation::HWND(h as *mut _));
        dialog.Show(owner).ok()?;
        text(&dialog.GetResult().ok()?, SIGDN_FILESYSPATH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads this PC's Start menu"]
    fn lists_installed_apps() {
        // SAFETY: COM for the test thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let apps = installed();
        for (name, path) in apps.iter().take(400) {
            println!("{name} = {path}");
        }
        assert!(!apps.is_empty());
    }

    #[test]
    #[ignore = "reads this PC's recent files (prints only counts and kinds)"]
    fn recent_files_come_back_by_app_id() {
        // SAFETY: COM for this test thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for id in ["Microsoft.Windows.Explorer", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "F0DC299D809B9700"] {
            let files = super::recent(id, 6);
            let kinds: Vec<String> = files.iter().map(|(_, p)| p.rsplit('.').next().unwrap_or("").to_lowercase()).collect();
            println!("{id}: {} recent {:?}", files.len(), kinds);
        }
    }
}
