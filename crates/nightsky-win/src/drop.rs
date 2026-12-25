//! Files dragged onto a window of ours, as the taskbar takes them: hovering
//! over an app brings it up, and dropping on it opens the files with it.

use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Ref, Result, implement};

/// What a drag over the window is doing, at a point on screen in pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dragging {
    Over(i32, i32),
    Left,
    Dropped(i32, i32, Vec<String>),
}

#[implement(IDropTarget)]
struct Target {
    tell: Box<dyn Fn(Dragging)>,
}

/// Files, the only thing taken: the effect says they'll be opened, not moved.
fn take(effect: *mut DROPEFFECT) {
    if !effect.is_null() {
        // SAFETY: Windows hands over where to write the answer.
        unsafe { *effect = DROPEFFECT_COPY };
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, _data: Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        (self.tell)(Dragging::Over(at.x, at.y));
        take(effect);
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        (self.tell)(Dragging::Over(at.x, at.y));
        take(effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        (self.tell)(Dragging::Left);
        Ok(())
    }

    fn Drop(&self, data: Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let files = data.as_ref().map(files_of).unwrap_or_default();
        (self.tell)(Dragging::Dropped(at.x, at.y, files));
        take(effect);
        Ok(())
    }
}

/// The paths of the files being dropped.
fn files_of(data: &IDataObject) -> Vec<String> {
    let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let mut files = Vec::new();
    // SAFETY: the medium is released here; each buffer is sized by the first ask.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else { return files };
        let drop = HDROP(medium.u.hGlobal.0);
        for i in 0..DragQueryFileW(drop, u32::MAX, None) {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(drop, i, Some(&mut buf));
            files.push(String::from_utf16_lossy(&buf[..len]));
        }
        ReleaseStgMedium(&mut medium);
    }
    files
}

/// Stops taking files dragged onto `hwnd`.
pub fn refuse(hwnd: HWND) {
    // SAFETY: our own window; harmless when it took none.
    let _ = unsafe { windows::Win32::System::Ole::RevokeDragDrop(hwnd) };
}

/// Takes files dragged onto `hwnd`, telling `tell` on this thread, which has
/// to be the window's and run its messages. Starts OLE on it.
pub fn accept(hwnd: HWND, tell: impl Fn(Dragging) + 'static) -> bool {
    // SAFETY: OLE for this thread; the target lives as long as Windows holds it.
    unsafe {
        let _ = OleInitialize(None);
        let target: IDropTarget = Target { tell: Box::new(tell) }.into();
        RegisterDragDrop(hwnd, &target).is_ok()
    }
}
