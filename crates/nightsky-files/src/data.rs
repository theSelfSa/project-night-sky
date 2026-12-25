//! Files on the clipboard, and files dragged: in from other programs and out
//! to them, with the shell's own data for them, so Explorer and everything
//! that takes files from it takes them from here too.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{GlobalFree, HWND, POINT, POINTL};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::{GetClipboardSequenceNumber, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleFlushClipboard, OleGetClipboard, OleIsCurrentClipboard, OleSetClipboard, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{CFSTR_LOGICALPERFORMEDDROPEFFECT, CFSTR_PERFORMEDDROPEFFECT, CFSTR_PREFERREDDROPEFFECT, CLSID_DragDropHelper, IDropTargetHelper, SHDoDragDrop};
use windows::core::{PCWSTR, Ref, Result, implement};

use crate::{bounds, shell};

fn format(name: PCWSTR) -> FORMATETC {
    // SAFETY: a name that's there as long as the program.
    let id = unsafe { RegisterClipboardFormatW(name) };
    FORMATETC { cfFormat: id as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// Puts a number on the data under one of the shell's names.
fn put(data: &IDataObject, name: PCWSTR, value: u32) -> Result<()> {
    // SAFETY: the memory is ours until the data object has taken it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, 4)?;
        GlobalLock(memory).cast::<u32>().write_unaligned(value);
        let _ = GlobalUnlock(memory);
        let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: memory }, ..Default::default() };
        data.SetData(&format(name), &medium, true).inspect_err(|_| {
            let _ = GlobalFree(Some(memory));
        })
    }
}

fn read(data: &IDataObject, name: PCWSTR) -> Option<u32> {
    // SAFETY: the medium is released here, after it's been read.
    unsafe {
        let mut medium = data.GetData(&format(name)).ok()?;
        let memory = medium.u.hGlobal;
        let out = if GlobalSize(memory) >= 4 {
            let at = GlobalLock(memory).cast::<u32>();
            let value = (!at.is_null()).then(|| at.read_unaligned());
            let _ = GlobalUnlock(memory);
            value
        } else {
            None
        };
        ReleaseStgMedium(&mut medium);
        out
    }
}

/// The data for these files, to be copied or, with `cut`, moved by whoever
/// takes it.
pub fn object(paths: &[PathBuf], cut: bool) -> Result<IDataObject> {
    let data = shell::data(paths)?;
    // As Explorer says it: a copy can also be taken as a link.
    const LINK: u32 = 4;
    put(&data, CFSTR_PREFERREDDROPEFFECT, if cut { DROPEFFECT_MOVE.0 } else { DROPEFFECT_COPY.0 | LINK })?;
    Ok(data)
}

/// The files in `data`, and whether they were cut.
pub fn files(data: &IDataObject) -> Option<(Vec<PathBuf>, bool)> {
    let paths = shell::paths(data);
    let cut = read(data, CFSTR_PREFERREDDROPEFFECT).is_some_and(|e| e & DROPEFFECT_MOVE.0 != 0 && e & DROPEFFECT_COPY.0 == 0);
    (!paths.is_empty()).then_some((paths, cut))
}

/// The clipboard: Windows' own, or under test one that only this program has.
#[derive(Default)]
pub struct Clip {
    own: Option<IDataObject>,
    /// What was cut here, and the clipboard's number then: it's shown faint
    /// until something else is on the clipboard.
    cut: Option<(u32, Vec<PathBuf>)>,
    /// What was last put there, if by us.
    last: Option<IDataObject>,
    count: u32,
}

impl Clip {
    fn made_up() -> bool {
        cfg!(test) || bounds::boxed().is_some()
    }

    fn number(&self) -> u32 {
        if Self::made_up() {
            return self.count;
        }
        // SAFETY: a plain query.
        unsafe { GetClipboardSequenceNumber() }
    }

    pub fn set(&mut self, paths: Vec<PathBuf>, cut: bool) -> Result<()> {
        let data = object(&paths, cut)?;
        if Self::made_up() {
            self.own = Some(data);
            self.count += 1;
        } else {
            // SAFETY: a data object of ours; this thread has OLE.
            unsafe { OleSetClipboard(&data)? };
            self.last = Some(data);
        }
        self.cut = cut.then(|| (self.number(), paths));
        Ok(())
    }

    /// The files there, and whether they're to be moved.
    pub fn get(&self) -> Option<(Vec<PathBuf>, bool)> {
        if Self::made_up() {
            return files(self.own.as_ref()?);
        }
        // SAFETY: as above.
        files(&unsafe { OleGetClipboard() }.ok()?)
    }

    /// What was cut has been moved: it can't be pasted twice.
    pub fn moved(&mut self) {
        self.cut = None;
        if Self::made_up() {
            self.own = None;
        } else {
            self.last = None;
            // SAFETY: as above.
            let _ = unsafe { OleSetClipboard(None) };
        }
    }

    pub fn any_cut(&self) -> bool {
        self.cut.is_some()
    }

    pub fn is_cut(&self, path: &Path) -> bool {
        self.cut.as_ref().is_some_and(|(_, list)| list.iter().any(|p| p == path))
    }

    /// Something else may be on the clipboard now. True when what was faint isn't.
    pub fn changed(&mut self) -> bool {
        let stale = self.cut.as_ref().is_some_and(|(n, _)| *n != self.number());
        if stale {
            self.cut = None;
        }
        stale
    }

    /// The program ends: what it put on the clipboard stays there.
    pub fn leave(&mut self) {
        if let Some(d) = self.last.take() {
            // SAFETY: as above.
            unsafe {
                if OleIsCurrentClipboard(&d).is_ok() {
                    let _ = OleFlushClipboard();
                }
            }
        }
    }
}

/// What dropping on us would do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Nothing,
    Copy,
    Move,
}

/// What a drop of `from` into `to` does, as Explorer has it: Ctrl copies,
/// Shift moves, and else it's a move on the same drive and a copy to another.
/// `can` is what the program they come from allows: (copy, move).
pub fn effect(from: &[PathBuf], to: &Path, ctrl: bool, shift: bool, can: (bool, bool)) -> Effect {
    let into_itself = from.iter().any(|p| !crate::ops::fits(p, to));
    let same_folder = from.iter().all(|p| p.parent() == Some(to));
    let drive = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
    let same_drive = from.iter().all(|p| drive(p) == drive(to));
    if from.is_empty() || into_itself {
        return Effect::Nothing;
    }
    let wants_move = match (ctrl, shift) {
        // With both, Explorer makes a shortcut: not here.
        (true, true) => return Effect::Nothing,
        (true, false) => false,
        (false, true) => true,
        (false, false) => same_drive,
    };
    match (wants_move, can) {
        // Moved to where it is: nothing.
        (true, (_, true)) if !same_folder => Effect::Move,
        (true, (_, true)) => Effect::Nothing,
        (true, (true, false)) if !shift && !same_folder => Effect::Copy,
        (false, (true, _)) => Effect::Copy,
        (false, (false, true)) if !ctrl && !same_folder => Effect::Move,
        _ => Effect::Nothing,
    }
}

/// Files over the window, at a point on the screen.
pub enum Drag<'a> {
    /// The last drop's files are only there until the source hears it's done.
    Finish,
    Over { at: POINT, files: &'a [PathBuf], ctrl: bool, shift: bool, can: (bool, bool) },
    Drop { at: POINT, files: &'a [PathBuf], ctrl: bool, shift: bool, can: (bool, bool) },
    Left,
}

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    tell: Box<dyn Fn(Drag) -> Effect>,
    files: RefCell<Vec<PathBuf>>,
    picture: Option<IDropTargetHelper>,
}

impl Target {
    /// Over us, or dropped: tells the window and gives Windows its answer.
    fn ask(&self, at: &POINTL, keys: MODIFIERKEYS_FLAGS, effect: *mut DROPEFFECT, drop: bool) -> Effect {
        // SAFETY: Windows hands over what the source allows, and takes the answer there.
        let allowed = if effect.is_null() { DROPEFFECT_NONE } else { unsafe { *effect } };
        let can = (allowed.contains(DROPEFFECT_COPY), allowed.contains(DROPEFFECT_MOVE));
        let (at, files) = (POINT { x: at.x, y: at.y }, self.files.borrow());
        let (ctrl, shift) = (keys.0 & MK_CONTROL.0 != 0, keys.0 & MK_SHIFT.0 != 0);
        // The right button asks what to do, in Explorer: not here.
        let does = if files.is_empty() || (!drop && keys.0 & MK_RBUTTON.0 != 0) {
            (self.tell)(Drag::Left);
            Effect::Nothing
        } else if drop {
            (self.tell)(Drag::Drop { at, files: &files, ctrl, shift, can })
        } else {
            (self.tell)(Drag::Over { at, files: &files, ctrl, shift, can })
        };
        if !effect.is_null() {
            // SAFETY: as above.
            unsafe {
                *effect = match does {
                    Effect::Nothing => DROPEFFECT_NONE,
                    Effect::Copy => DROPEFFECT_COPY,
                    Effect::Move => DROPEFFECT_MOVE,
                }
            };
        }
        does
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let right = keys.0 & MK_RBUTTON.0 != 0;
        *self.files.borrow_mut() = data.as_ref().filter(|_| !right).map(shell::paths).unwrap_or_default();
        self.ask(at, keys, effect, false);
        if let Some(p) = &self.picture {
            // SAFETY: passes Windows' own arguments on.
            let _ = unsafe { p.DragEnter(self.window, data.as_ref(), &POINT { x: at.x, y: at.y }, if effect.is_null() { DROPEFFECT_NONE } else { *effect }) };
        }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.ask(at, keys, effect, false);
        if let Some(p) = &self.picture {
            // SAFETY: as above.
            let _ = unsafe { p.DragOver(&POINT { x: at.x, y: at.y }, if effect.is_null() { DROPEFFECT_NONE } else { *effect }) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        (self.tell)(Drag::Left);
        self.files.borrow_mut().clear();
        if let Some(p) = &self.picture {
            // SAFETY: as above.
            let _ = unsafe { p.DragLeave() };
        }
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // Out of an archive or a letter: the source takes them away again once
        // it hears they were dropped.
        let passing = self.files.borrow().iter().any(|f| bounds::inside(f, &std::env::temp_dir()));
        let does = self.ask(at, keys, effect, true);
        if let Some(p) = &self.picture {
            // SAFETY: as above.
            let _ = unsafe { p.Drop(data.as_ref(), &POINT { x: at.x, y: at.y }, if effect.is_null() { DROPEFFECT_NONE } else { *effect }) };
        }
        self.files.borrow_mut().clear();
        if passing && does != Effect::Nothing {
            (self.tell)(Drag::Finish);
        }
        // We move the files ourselves. A source told "moved" would delete
        // them as well, so it's told, as the shell does, that nothing is
        // left for it to do.
        if does == Effect::Move && !effect.is_null() {
            if let Some(d) = data.as_ref() {
                let _ = put(d, CFSTR_PERFORMEDDROPEFFECT, DROPEFFECT_NONE.0);
                let _ = put(d, CFSTR_LOGICALPERFORMEDDROPEFFECT, DROPEFFECT_MOVE.0);
            }
            // SAFETY: as above.
            unsafe { *effect = DROPEFFECT_NONE };
        }
        Ok(())
    }
}

/// Takes files dragged onto `window`. OLE has to be started on this thread,
/// which is the window's.
pub fn accept(window: HWND, tell: impl Fn(Drag) -> Effect + 'static) -> Result<()> {
    // SAFETY: the target lives as long as Windows holds it.
    unsafe {
        let picture = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_ALL).ok();
        let target: IDropTarget = Target { window, tell: Box::new(tell), files: RefCell::default(), picture }.into();
        RegisterDragDrop(window, &target)
    }
}

pub fn refuse(window: HWND) {
    // SAFETY: our own window.
    let _ = unsafe { RevokeDragDrop(window) };
}

/// Drags these out from under the pointer until the button's let go, with
/// the shell's picture of them. Whoever takes them does the copying or the
/// moving: nothing is ever deleted here, whatever they say they did.
pub fn drag(window: HWND, paths: &[PathBuf]) {
    let Ok(data) = shell::data(paths) else { return };
    // SAFETY: Windows' own drag loop on this thread, which keeps our
    // messages going.
    let _ = unsafe { SHDoDragDrop(Some(window), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | windows::Win32::System::Ole::DROPEFFECT_LINK) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{self, What};
    use crate::testbox;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn copied_and_cut_files_come_back_out_of_the_data() {
        let _com = crate::shell::Com::new();
        let b = testbox::Box::new("data");
        let two = vec![b.file("a.txt", b"a"), b.folder("f")];
        for cut in [false, true] {
            let d = object(&two, cut).unwrap();
            assert_eq!(files(&d), Some((two.clone(), cut)));
        }
        // From two folders.
        let apart = vec![b.dir.join("a.txt"), { b.file("f/b.txt", b"b"); b.dir.join("f").join("b.txt") }];
        assert_eq!(files(&object(&apart, false).unwrap()), Some((apart, false)));
        assert!(object(&[b.dir.join("never")], false).is_err());
    }

    #[test]
    fn a_paste_from_data_handed_over() {
        let _com = crate::shell::Com::new();
        let b = testbox::Box::new("paste");
        let a = b.file("a.txt", b"a");
        let to = b.folder("to");
        let mut clip = Clip::default();
        clip.set(vec![a.clone()], true).unwrap();
        assert!(clip.is_cut(&a));
        let (from, cut) = clip.get().unwrap();
        assert!(cut);
        assert!(ops::run(What::Move { from, to }, HWND::default(), true).trouble.is_none());
        clip.moved();
        assert!(clip.get().is_none() && !clip.is_cut(&a));
        assert_eq!(b.names(), ["to/", "to/a.txt"]);
        clip.set(vec![b.dir.join("to").join("a.txt")], true).unwrap();
        clip.set(vec![b.dir.join("to")], false).unwrap();
        assert!(!clip.is_cut(&b.dir.join("to").join("a.txt")), "copying something else lets go of what was cut");
    }

    #[test]
    fn a_drop_does_what_explorers_does() {
        let from = paths(&[r"C:\a\x.txt", r"C:\a\y"]);
        let all = (true, true);
        let e = |to: &str, ctrl, shift, can| effect(&from, Path::new(to), ctrl, shift, can);
        assert_eq!(e(r"C:\b", false, false, all), Effect::Move);
        assert_eq!(e(r"D:\b", false, false, all), Effect::Copy);
        assert_eq!(e(r"D:\b", false, true, all), Effect::Move);
        assert_eq!(e(r"C:\b", true, false, all), Effect::Copy);
        assert_eq!(e(r"C:\a", false, false, all), Effect::Nothing, "it's there already");
        assert_eq!(e(r"C:\a", true, false, all), Effect::Copy, "a copy beside itself");
        assert_eq!(e(r"C:\a\y\in", false, false, all), Effect::Nothing, "never into itself");
        assert_eq!(e(r"C:\a\Y", true, false, all), Effect::Nothing);
        assert_eq!(e(r"C:\b", false, false, (true, false)), Effect::Copy, "a source that only lets its files be copied");
        assert_eq!(e(r"C:\b", false, true, (true, false)), Effect::Nothing);
        assert_eq!(e(r"C:\b", true, true, all), Effect::Nothing);
        assert_eq!(effect(&[], Path::new(r"C:\b"), false, false, all), Effect::Nothing);
    }
}
