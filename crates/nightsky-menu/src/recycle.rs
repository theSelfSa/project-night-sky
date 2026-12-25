//! Deleting into the Recycle Bin, and only there. Where Windows would delete
//! for good instead (a network folder, a stick, a file too big for the bin),
//! nothing more is deleted and that's said.

use std::cell::Cell;
use std::rc::Rc;

use nightsky_ipc::menu::Out;
use windows::Win32::Foundation::{E_ABORT, HWND};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::*;
use windows::core::{HRESULT, PCWSTR, Ref, Result, implement};

/// Hears of each item just before it goes.
#[implement(IFileOperationProgressSink)]
struct Guard {
    refused: Rc<Cell<bool>>,
}

/// Windows says with each item whether it goes into the bin.
fn into_the_bin(flags: u32) -> bool {
    flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0
}

impl IFileOperationProgressSink_Impl for Guard_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if into_the_bin(flags) {
            return Ok(());
        }
        self.refused.set(true);
        Err(E_ABORT.into())
    }

    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

pub(crate) fn recycle(items: &IShellItemArray, owner: HWND) -> Out {
    let refused = Rc::new(Cell::new(false));
    let run = || -> Result<bool> {
        // SAFETY: an ordinary COM object, used on this thread.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            // No question is asked: what's in the bin comes back with Ctrl+Z
            // in Explorer, and what can't go there is stopped above.
            op.SetOperationFlags(FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOF_NOCONFIRMATION)?;
            op.SetOwnerWindow(owner)?;
            let guard: IFileOperationProgressSink = Guard { refused: refused.clone() }.into();
            let heard = op.Advise(&guard)?;
            op.DeleteItems(items)?;
            let done = op.PerformOperations();
            let stopped = op.GetAnyOperationsAborted().is_ok_and(|b| b.as_bool());
            let _ = op.Unadvise(heard);
            done.map(|()| stopped)
        }
    };
    match run() {
        _ if refused.get() => Out::CantRecycle,
        Ok(false) => Out::Done,
        Ok(true) => Out::Stopped,
        Err(e) => Out::Failed(e.code().0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_that_would_go_for_good_stops_it_all() {
        let refused = Rc::new(Cell::new(false));
        let guard: IFileOperationProgressSink = Guard { refused: refused.clone() }.into();
        // SAFETY: our own object; no item is touched.
        unsafe {
            assert!(guard.PreDeleteItem(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 | 2, None).is_ok());
            assert!(!refused.get());
            assert!(guard.PreDeleteItem(2, None).is_err());
        }
        assert!(refused.get());
    }
}
