//! Files dragged out of a window of ours, as from Explorer: dropped on a
//! folder they're copied there (never moved), dropped on an app it opens them.

use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHParseDisplayName};
use windows::core::{BOOL, HRESULT, HSTRING, implement};

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// The shell's own data for these files, as Explorer gives when you drag them.
/// None when none of them is there any more.
fn data_of(paths: &[String]) -> Option<IDataObject> {
    let mut lists: Vec<*mut ITEMIDLIST> = Vec::new();
    for path in paths {
        let mut list = std::ptr::null_mut();
        // SAFETY: the name outlives the call; the list is freed below.
        if unsafe { SHParseDisplayName(&HSTRING::from(path.as_str()), None, &mut list, 0, None) }.is_ok() && !list.is_null() {
            lists.push(list);
        }
    }
    let data = if lists.is_empty() {
        None
    } else {
        let views: Vec<*const ITEMIDLIST> = lists.iter().map(|l| *l as *const ITEMIDLIST).collect();
        // SAFETY: the lists live until freed below; the array copies them.
        unsafe { SHCreateShellItemArrayFromIDLists(&views).and_then(|items: IShellItemArray| items.BindToHandler(None, &BHID_DataObject)) }.ok()
    };
    for list in lists {
        // SAFETY: each came from SHParseDisplayName, freed once.
        unsafe { CoTaskMemFree(Some(list as *const _)) };
    }
    data
}

/// Drags `paths` out from under the pointer, its left button held, until it's
/// let go: true when they were dropped somewhere. Only copying or a shortcut
/// is offered, so nothing held is ever moved away. Runs Windows' own drag
/// loop on this thread, which keeps its windows' messages going meanwhile.
pub fn files(paths: &[String]) -> bool {
    // SAFETY: OLE for this thread, as `drop::accept` starts it too.
    let _ = unsafe { OleInitialize(None) };
    let Some(data) = data_of(paths) else { return false };
    let source: IDropSource = Source.into();
    let mut effect = DROPEFFECT(0);
    // SAFETY: both objects live through the call; the effect is written to a local.
    let done = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY | DROPEFFECT_LINK, &mut effect) };
    done == DRAGDROP_S_DROP && effect.0 != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_are_gone_give_nothing_to_drag() {
        assert!(data_of(&[r"Z:\not\here\made-up-file.txt".to_string()]).is_none());
        assert!(data_of(&[]).is_none());
    }

    #[test]
    fn a_file_that_is_there_gives_the_shells_data() {
        let dir = std::env::temp_dir().join("nightsky-drag-out-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("made-up note.txt");
        std::fs::write(&file, b"made-up").unwrap();
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        assert!(data_of(&[file.to_string_lossy().into_owned(), r"Z:\gone.txt".into()]).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
