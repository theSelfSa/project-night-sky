//! Every change to files: copy, move, rename, delete, new folder, and taking
//! them back. All of it is done by Windows' own file work (`IFileOperation`),
//! with its questions, its progress and its permission prompt, on a thread
//! of its own for each job.
//!
//! Undo is kept here, from what Windows says it did as it did it: its own
//! list belongs to Explorer and can't be asked. A file that took another's
//! place is never taken back, as the one it replaced is gone either way.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{
    COPYENGINE_E_CANCELLED, COPYENGINE_E_USER_CANCELLED, COPYENGINE_S_PENDING, COPYENGINE_S_USER_IGNORED, FILEOPERATION_FLAGS, FOF_ALLOWUNDO, FOF_NO_UI, FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, FOF_SILENT, FOF_WANTNUKEWARNING, FOFX_PRESERVEFILEEXTENSIONS,
    FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateDirectoryExW, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

use crate::bounds;
use crate::shell::{self, Com, Id};

const DIRECTORY: u32 = 0x10;
/// `DRIVE_FIXED`, which the crate keeps with much else.
const FIXED: u32 = 3;

pub enum What {
    Copy { from: Vec<PathBuf>, to: PathBuf },
    Move { from: Vec<PathBuf>, to: PathBuf },
    /// To the Recycle Bin. What can't go there, Windows asks about.
    Bin(Vec<PathBuf>),
    /// For good. Windows asks first.
    Erase(Vec<PathBuf>),
    Rename { path: PathBuf, name: String },
    Folder { at: PathBuf, name: String },
    Undo(Record),
}

/// One thing that was done, and what's needed to take it back.
enum Step {
    /// Moved or renamed.
    Moved { old: PathBuf, new: PathBuf },
    /// A copy, or a new folder.
    Made(PathBuf),
    /// In the Recycle Bin, under the bin's own name for it.
    Binned { item: Id, old: PathBuf },
}

impl Step {
    /// What this put where something else could be.
    fn place(&self) -> Option<&Path> {
        match self {
            Step::Moved { new, .. } => Some(new),
            Step::Made(p) => Some(p),
            Step::Binned { .. } => None,
        }
    }
}

/// What one job did, to take back.
pub struct Record {
    steps: Vec<Step>,
    /// "Copy", "Move": what Undo says it took back.
    pub was: &'static str,
}

/// How a job ended.
pub struct Done {
    /// Why not all of it was done, for the line at the bottom. Windows has
    /// shown its own message by then. None too when you said no.
    pub trouble: Option<String>,
    /// What's new or has another name now, for selecting it.
    pub made: Vec<PathBuf>,
    pub undo: Option<Record>,
    /// What was taken back, after an Undo.
    pub undone: Option<&'static str>,
}

/// What Windows tells as it works.
#[derive(Default)]
struct Heard {
    /// Places that had something in them before anything was put there.
    taken: HashSet<PathBuf>,
    /// Put there whole: what's inside goes back with it.
    whole: HashSet<PathBuf>,
    steps: Vec<Step>,
    made: Vec<PathBuf>,
}

impl Heard {
    fn before(&mut self, item: Option<&IShellItem>, to: Option<&IShellItem>, name: &PCWSTR) {
        // SAFETY: Windows' own text, for the length of the call.
        let name = unsafe { text(name) }.or_else(|| item.and_then(|i| shell::name(i, SIGDN_PARENTRELATIVEPARSING)));
        if let (Some(dir), Some(name)) = (to.and_then(shell::path), name) {
            let place = dir.join(name);
            if place.symlink_metadata().is_ok() {
                self.taken.insert(place);
            }
        }
    }

    /// `step` was done. What's inside a folder that was itself moved or
    /// copied goes back with it.
    fn did(&mut self, step: Step) {
        if let Some(place) = step.place() {
            if self.taken.contains(place) {
                return;
            }
            // Windows tells of a folder before what's in it, or after.
            if place.ancestors().skip(1).any(|p| self.whole.contains(p)) {
                return;
            }
            let inside = |p: &Path| p != place && p.starts_with(place);
            if self.made.last().is_some_and(|p| inside(p)) {
                self.steps.retain(|s| !s.place().is_some_and(inside));
                self.made.retain(|p| !inside(p));
            }
            self.whole.insert(place.to_path_buf());
            self.made.push(place.to_path_buf());
        }
        self.steps.push(step);
    }
}

/// # Safety
/// `p` is null or a string that's there for the length of the call.
unsafe fn text(p: &PCWSTR) -> Option<String> {
    // SAFETY: as said.
    (!p.is_null()).then(|| unsafe { p.to_string() }.ok()).flatten().filter(|s| !s.is_empty())
}

/// Whether Windows did it, and not just went past it because you said Skip.
fn done(hr: HRESULT) -> bool {
    hr.is_ok() && hr != COPYENGINE_S_USER_IGNORED && hr != COPYENGINE_S_PENDING
}

#[implement(IFileOperationProgressSink)]
struct Sink(Rc<RefCell<Heard>>);

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(old), Some(new)) = (done(hr), item.as_ref().and_then(shell::path), new.as_ref().and_then(shell::path)) {
            self.0.borrow_mut().did(Step::Moved { old, new });
        }
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, item: Ref<IShellItem>, to: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        self.0.borrow_mut().before(item.as_ref(), to.as_ref(), name);
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(old), Some(new)) = (done(hr), item.as_ref().and_then(shell::path), new.as_ref().and_then(shell::path)) {
            self.0.borrow_mut().did(Step::Moved { old, new });
        }
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, item: Ref<IShellItem>, to: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        self.0.borrow_mut().before(item.as_ref(), to.as_ref(), name);
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(new)) = (done(hr), new.as_ref().and_then(shell::path)) {
            self.0.borrow_mut().did(Step::Made(new));
        }
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, hr: HRESULT, bin: Ref<IShellItem>) -> Result<()> {
        // With no item in the bin it's gone for good, and there's no way back.
        if let (true, Some(old), Some(Ok(item))) = (done(hr), item.as_ref().and_then(shell::path), bin.as_ref().map(Id::of_item)) {
            self.0.borrow_mut().did(Step::Binned { item, old });
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, to: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        self.0.borrow_mut().before(None, to.as_ref(), name);
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(new)) = (done(hr), new.as_ref().and_then(shell::path)) {
            self.0.borrow_mut().did(Step::Made(new));
        }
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

/// A name a file can have, as typed, or why it can't.
pub fn fit_name(typed: &str) -> std::result::Result<String, &'static str> {
    let name = typed.trim_start_matches(' ').trim_end_matches([' ', '.']);
    if name.is_empty() {
        return Err("A name needs at least one letter or number");
    }
    if name.contains(|c: char| c < ' ' || r#"\/:*?"<>|"#.contains(c)) {
        return Err(r#"A name can't have any of \ / : * ? " < > |"#);
    }
    Ok(name.into())
}

/// "New folder", or "New folder (2)" and on, whichever isn't there yet.
pub fn new_name(at: &Path) -> String {
    const NAME: &str = "New folder";
    (1..).map(|n| if n == 1 { NAME.to_string() } else { format!("{NAME} ({n})") }).find(|n| at.join(n).symlink_metadata().is_err()).unwrap_or_default()
}

/// Whether `from` can go into `to`: not into itself, or anything inside it.
pub fn fits(from: &Path, to: &Path) -> bool {
    let (a, b) = (from.to_string_lossy().to_lowercase(), to.to_string_lossy().to_lowercase());
    !Path::new(&b).starts_with(Path::new(&a))
}

fn refused() -> windows::core::Error {
    windows::core::Error::new(windows::Win32::Foundation::E_ACCESSDENIED, "outside the test's folder")
}

fn allowed<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Result<()> {
    if paths.into_iter().all(bounds::may_change) { Ok(()) } else { Err(refused()) }
}

/// Whether it's over before anyone could read how far it is: a few files,
/// not much in them, on drives in this PC. Windows' progress is then left
/// out, whose window, not shown yet, has the keyboard for half a second.
fn brief(what: &What) -> bool {
    let (items, to): (Vec<&Path>, Option<&Path>) = match what {
        What::Copy { from, to } | What::Move { from, to } => (from.iter().map(PathBuf::as_path).collect(), Some(to)),
        What::Bin(paths) | What::Erase(paths) => (paths.iter().map(PathBuf::as_path).collect(), None),
        What::Rename { .. } | What::Folder { .. } => return true,
        What::Undo(record) => (record.steps.iter().filter_map(Step::place).collect(), None),
    };
    let (mut left, mut files) = (64u64 << 20, 500);
    let mut look: Vec<PathBuf> = items.iter().map(|p| p.to_path_buf()).collect();
    if !items.into_iter().chain(to).all(here) {
        return false;
    }
    while let Some(p) = look.pop() {
        // A link is copied or gone as itself: what it leads to isn't looked at.
        let Ok(m) = p.symlink_metadata() else { continue };
        files -= 1;
        left = left.saturating_sub(m.len());
        if files == 0 || left == 0 {
            return false;
        }
        if m.is_dir() {
            let inside = std::fs::read_dir(&p).into_iter().flatten().flatten();
            look.extend(inside.take(files).map(|e| e.path()));
        }
    }
    true
}

/// On a drive in this PC.
fn here(p: &Path) -> bool {
    let root: PathBuf = p.components().take(2).collect();
    // SAFETY: a plain query.
    unsafe { GetDriveTypeW(&HSTRING::from(root.as_path())) == FIXED }
}

struct Work {
    op: IFileOperation,
    flags: FILEOPERATION_FLAGS,
}

impl Work {
    fn new(owner: HWND, quiet: bool) -> Result<Work> {
        // SAFETY: a COM object on this thread, which is joined to COM.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            if !owner.is_invalid() {
                op.SetOwnerWindow(owner)?;
            }
            Ok(Work { op, flags: if quiet { FOF_NO_UI } else { FOF_NOCONFIRMMKDIR } })
        }
    }

    fn perform(&self, flags: FILEOPERATION_FLAGS, heard: &Rc<RefCell<Heard>>) -> Result<()> {
        let sink: IFileOperationProgressSink = Sink(heard.clone()).into();
        // SAFETY: the sink lives through the work, and is let go of after.
        unsafe {
            self.op.SetOperationFlags(self.flags | flags)?;
            let cookie = self.op.Advise(&sink)?;
            let did = self.op.PerformOperations();
            let _ = self.op.Unadvise(cookie);
            did
        }
    }
}

/// Adds the work to `op`, and gives the flags it needs.
fn lay_out(op: &IFileOperation, what: &What) -> Result<FILEOPERATION_FLAGS> {
    let none = || windows::core::Error::new(windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult(), "");
    // What's still there: something may have gone since it was selected.
    let there = |paths: &[PathBuf]| -> Result<Vec<PathBuf>> {
        let list: Vec<PathBuf> = paths.iter().filter(|p| p.symlink_metadata().is_ok()).cloned().collect();
        if list.is_empty() { Err(none()) } else { Ok(list) }
    };
    // SAFETY: COM calls on this thread with our own arguments.
    unsafe {
        match what {
            What::Copy { from, to } => {
                allowed(from.iter().map(PathBuf::as_path).chain([to.as_path()]))?;
                let from = there(from)?;
                // Beside itself a copy gets a name of its own.
                let beside = from.iter().any(|p| p.parent() == Some(to));
                op.CopyItems(&shell::data(&from)?, &shell::item(to)?)?;
                Ok(FOF_ALLOWUNDO | FOFX_PRESERVEFILEEXTENSIONS | if beside { FOF_RENAMEONCOLLISION } else { FILEOPERATION_FLAGS(0) })
            }
            What::Move { from, to } => {
                allowed(from.iter().map(PathBuf::as_path).chain([to.as_path()]))?;
                op.MoveItems(&shell::data(&there(from)?)?, &shell::item(to)?)?;
                Ok(FOF_ALLOWUNDO | FOFX_PRESERVEFILEEXTENSIONS)
            }
            What::Bin(paths) => {
                allowed(paths.iter().map(PathBuf::as_path))?;
                op.DeleteItems(&shell::data(&there(paths)?)?)?;
                Ok(FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING)
            }
            What::Erase(paths) => {
                allowed(paths.iter().map(PathBuf::as_path))?;
                op.DeleteItems(&shell::data(&there(paths)?)?)?;
                Ok(FILEOPERATION_FLAGS(0))
            }
            What::Rename { path, name } => {
                allowed([path.as_path()])?;
                op.RenameItem(&shell::item(path)?, &HSTRING::from(name.as_str()), None)?;
                // FOFX_PRESERVEFILEEXTENSIONS would keep the old ending.
                Ok(FOF_ALLOWUNDO)
            }
            What::Folder { at, name } => {
                allowed([at.join(name).as_path()])?;
                op.NewItem(&shell::item(at)?, DIRECTORY, &HSTRING::from(name.as_str()), None, None)?;
                Ok(FOF_ALLOWUNDO)
            }
            What::Undo(record) => {
                let mut any = false;
                for step in record.steps.iter().rev() {
                    match step {
                        Step::Made(p) if p.symlink_metadata().is_ok() => {
                            allowed([p.as_path()])?;
                            op.DeleteItem(&shell::item(p)?, None)?;
                        }
                        Step::Moved { old, new } if new.symlink_metadata().is_ok() => {
                            allowed([old.as_path(), new.as_path()])?;
                            let (Some(dir), Some(name)) = (old.parent(), old.file_name()) else { continue };
                            let name = HSTRING::from(name);
                            if new.parent() == Some(dir) {
                                op.RenameItem(&shell::item(new)?, &name, None)?;
                            } else {
                                op.MoveItem(&shell::item(new)?, &again(dir)?, &name, None)?;
                            }
                        }
                        Step::Binned { item, old } => {
                            allowed([old.as_path()])?;
                            let (Some(dir), Some(name)) = (old.parent(), old.file_name()) else { continue };
                            // Gone from the bin since: emptied, or put back by hand.
                            let Ok(item) = item.item() else { continue };
                            if shell::path(&item).is_none_or(|p| p.symlink_metadata().is_err()) {
                                continue;
                            }
                            op.MoveItem(&item, &again(dir)?, &HSTRING::from(name), None)?;
                        }
                        Step::Made(_) | Step::Moved { .. } => continue,
                    }
                    any = true;
                }
                if any { Ok(FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE) } else { Err(none()) }
            }
        }
    }
}

/// The folder something goes back to, made again if it has gone.
fn again(dir: &Path) -> Result<IShellItem> {
    if !dir.is_dir() {
        allowed([dir])?;
        // SAFETY: a path of ours; the shell makes the folders above it too.
        unsafe { SHCreateDirectoryExW(None, &HSTRING::from(dir), None) };
    }
    shell::item(dir)
}

/// Does it, on this thread, which has to be joined to COM. `quiet` (tests)
/// asks nothing and shows nothing.
pub fn run(what: What, owner: HWND, quiet: bool) -> Done {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let was = match &what {
        What::Copy { .. } => "Copy",
        What::Move { .. } => "Move",
        What::Bin(_) => "Delete",
        What::Rename { .. } => "Rename",
        What::Folder { .. } => "New folder",
        What::Erase(_) | What::Undo(_) => "",
    };
    let did = Work::new(owner, quiet).and_then(|w| {
        let flags = lay_out(&w.op, &what)?;
        // Its questions are asked all the same.
        let shown = if brief(&what) { FOF_SILENT } else { FILEOPERATION_FLAGS(0) };
        w.perform(flags | shown, &heard)
    });
    let Heard { steps, mut made, .. } = heard.take();
    let cancelled = |hr: HRESULT| hr == COPYENGINE_E_USER_CANCELLED || hr == COPYENGINE_E_CANCELLED || hr == ERROR_CANCELLED.to_hresult();
    let trouble = match &did {
        Err(e) if cancelled(e.code()) => None,
        Err(e) if e.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() && matches!(what, What::Undo(_)) => Some("There's nothing left to undo".into()),
        Err(e) => Some(e.message().trim().to_string()).filter(|m| !m.is_empty()).or(Some("Windows couldn't do that".into())),
        Ok(()) => None,
    };
    if let What::Undo(record) = &what {
        // Back in the folder: what had gone, and what had another name.
        made = record.steps.iter().filter_map(|s| match s {
            Step::Binned { old, .. } | Step::Moved { old, .. } => Some(old.clone()),
            Step::Made(_) => None,
        }).collect();
        return Done { undone: did.is_ok().then_some(record.was), trouble, made, undo: None };
    }
    let undo = (!steps.is_empty() && !matches!(what, What::Erase(_))).then_some(Record { steps, was });
    Done { trouble, made, undo, undone: None }
}

/// Does it on a thread of its own, and hands over how it ended.
pub fn start(what: What, owner: HWND, quiet: bool, ended: impl FnOnce(Done) + Send + 'static) {
    let owner = owner.0 as isize;
    let _ = std::thread::Builder::new().name("nightsky-files-work".into()).spawn(move || {
        let _com = Com::new();
        ended(run(what, HWND(owner as *mut _), quiet));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testbox::Box;

    fn go(what: What) -> Done {
        let d = run(what, HWND::default(), true);
        assert!(d.trouble.is_none(), "{:?}", d.trouble);
        d
    }

    fn undo(d: Done) -> Done {
        go(What::Undo(d.undo.expect("something to undo")))
    }

    #[test]
    fn a_copy_and_its_undo() {
        let _com = Com::new();
        let b = Box::new("copy");
        b.folder("to");
        b.folder("things/deep");
        let one = b.file("one.txt", b"one");
        b.file("things/two.txt", b"two");
        b.file("things/deep/three.txt", b"three");
        let before = b.all();
        let d = go(What::Copy { from: vec![one, b.dir.join("things")], to: b.dir.join("to") });
        assert!(b.names().contains(&"to/things/deep/three.txt".to_string()) && b.names().contains(&"to/one.txt".to_string()));
        let mut made = d.made.clone();
        made.sort();
        assert_eq!(made, [b.dir.join("to").join("one.txt"), b.dir.join("to").join("things")], "only what's at the top");
        undo(d);
        assert_eq!(b.all(), before);
    }

    // Windows' progress is for what takes a while.
    #[test]
    fn what_is_soon_over_shows_no_progress() {
        let b = Box::new("brief");
        let few = b.folder("few");
        b.file("few/a.txt", b"a");
        assert!(brief(&What::Bin(vec![few.clone()])));
        let many = b.folder("many");
        (0..600).for_each(|i| drop(b.file(&format!("many/{i}"), b"")));
        assert!(!brief(&What::Copy { from: vec![few.clone(), many], to: b.dir.clone() }));
        let large = b.file("large", b"");
        std::fs::File::options().write(true).open(&large).unwrap().set_len(65 << 20).unwrap();
        assert!(!brief(&What::Bin(vec![large])));
        // Another PC's drive is slow whatever is on it.
        assert!(!brief(&What::Copy { from: vec![few], to: r"\\nowhere.invalid\share".into() }));
    }

    #[test]
    fn a_copy_beside_itself_has_its_own_name() {
        let _com = Com::new();
        let b = Box::new("beside");
        let a = b.file("a.txt", b"a");
        let d = go(What::Copy { from: vec![a], to: b.dir.clone() });
        assert_eq!((b.names().len(), d.made.len()), (2, 1));
        assert_ne!(d.made[0], b.dir.join("a.txt"));
        undo(d);
        assert_eq!(b.names(), ["a.txt"]);
    }

    #[test]
    fn a_move_and_its_undo() {
        let _com = Com::new();
        let b = Box::new("move");
        b.folder("to");
        b.folder("from/inner");
        b.file("from/inner/x.txt", b"x");
        let before = b.all();
        let d = go(What::Move { from: vec![b.dir.join("from")], to: b.dir.join("to") });
        assert_eq!(b.names(), ["to/", "to/from/", "to/from/inner/", "to/from/inner/x.txt"]);
        undo(d);
        assert_eq!(b.all(), before);
    }

    #[test]
    fn what_was_replaced_isnt_taken_back() {
        let _com = Com::new();
        let b = Box::new("replace");
        b.folder("to");
        b.file("to/same.txt", b"old");
        let (same, other) = (b.file("same.txt", b"new"), b.file("other.txt", b"other"));
        // Asking nothing, Windows replaces.
        let d = go(What::Copy { from: vec![same, other], to: b.dir.join("to") });
        assert!(b.all().contains(&("to/same.txt".into(), Some("new".into()))));
        undo(d);
        let names = b.names();
        assert!(names.contains(&"to/same.txt".into()), "the copy that replaced another stays");
        assert!(!names.contains(&"to/other.txt".into()));
    }

    #[test]
    fn folders_that_merge_come_apart_again() {
        let _com = Com::new();
        let b = Box::new("merge");
        b.folder("to/same");
        b.folder("same");
        b.file("to/same/old.txt", b"old");
        b.file("same/new.txt", b"new");
        let d = go(What::Move { from: vec![b.dir.join("same")], to: b.dir.join("to") });
        assert!(b.names().contains(&"to/same/new.txt".into()));
        undo(d);
        assert_eq!(b.names(), ["same/", "same/new.txt", "to/", "to/same/", "to/same/old.txt"]);
    }

    #[test]
    fn a_rename_and_its_undo() {
        let _com = Com::new();
        let b = Box::new("rename");
        let a = b.file("a.txt", b"a");
        let d = go(What::Rename { path: a, name: "b.md".into() });
        assert_eq!((b.names(), &d.made), (vec!["b.md".to_string()], &vec![b.dir.join("b.md")]));
        undo(d);
        assert_eq!(b.names(), ["a.txt"]);
        // Only its letters' size.
        go(What::Rename { path: b.dir.join("a.txt"), name: "A.txt".into() });
        assert_eq!(b.names(), ["A.txt"]);
    }

    #[test]
    fn a_new_folder_and_its_undo() {
        let _com = Com::new();
        let b = Box::new("folder");
        assert_eq!(new_name(&b.dir), "New folder");
        let d = go(What::Folder { at: b.dir.clone(), name: new_name(&b.dir) });
        assert_eq!((b.names(), new_name(&b.dir)), (vec!["New folder/".to_string()], "New folder (2)".to_string()));
        undo(d);
        assert!(b.names().is_empty());
    }

    #[test]
    fn the_recycle_bin_gives_back() {
        let _com = Com::new();
        let b = Box::new("bin");
        b.folder("full");
        b.file("full/in.txt", b"in");
        let a = b.file("a.txt", b"a");
        let before = b.all();
        let d = go(What::Bin(vec![a, b.dir.join("full")]));
        assert!(b.names().is_empty());
        // Both are in the bin, under the bin's names: nothing was destroyed.
        let steps = &d.undo.as_ref().unwrap().steps;
        assert_eq!(steps.len(), 2);
        for s in steps {
            let Step::Binned { item, .. } = s else { panic!("not in the bin") };
            assert!(shell::path(&item.item().unwrap()).unwrap().to_string_lossy().contains("$R"));
        }
        undo(d);
        assert_eq!(b.all(), before);
    }

    #[test]
    fn for_good_is_for_good() {
        let _com = Com::new();
        let b = Box::new("erase");
        let a = b.file("a.txt", b"a");
        let d = go(What::Erase(vec![a]));
        assert!(b.names().is_empty() && d.undo.is_none());
    }

    #[test]
    fn nothing_outside_the_box_is_touched() {
        let _com = Com::new();
        let b = Box::new("guard");
        let a = b.file("a.txt", b"a");
        let outside = std::env::temp_dir();
        let had = outside.join("a.txt").metadata().is_ok();
        for what in [
            What::Copy { from: vec![a.clone()], to: outside.clone() },
            What::Move { from: vec![a.clone()], to: outside.clone() },
            What::Bin(vec![outside.join("made-up-not-there.txt")]),
            What::Folder { at: outside.clone(), name: "made-up".into() },
            What::Rename { path: b.dir.join("..").join("x"), name: "y".into() },
        ] {
            let d = run(what, HWND::default(), true);
            assert!(d.trouble.is_some() && d.undo.is_none());
        }
        assert_eq!(b.names(), ["a.txt"]);
        assert!(outside.join("a.txt").metadata().is_ok() == had && !outside.join("made-up").exists());
    }

    #[test]
    fn whats_gone_says_so() {
        let _com = Com::new();
        let b = Box::new("gone");
        b.file("a.txt", b"a");
        let d = run(What::Copy { from: vec![b.dir.join("never.txt")], to: b.dir.clone() }, HWND::default(), true);
        assert!(d.trouble.is_some());
        // Undone after the copy was itself deleted: nothing left to do.
        let d = go(What::Copy { from: vec![b.dir.join("a.txt")], to: b.folder("to") });
        std::fs::remove_file(b.dir.join("to").join("a.txt")).unwrap();
        let d = run(What::Undo(d.undo.unwrap()), HWND::default(), true);
        assert_eq!(d.trouble.as_deref(), Some("There's nothing left to undo"));
    }

    #[test]
    fn names_are_checked_as_typed() {
        assert_eq!(fit_name("  a b.txt . ").as_deref(), Ok("a b.txt"));
        assert_eq!(fit_name(".gitignore").as_deref(), Ok(".gitignore"));
        assert!(fit_name(" . ").is_err() && fit_name("a/b").is_err() && fit_name("what?").is_err());
    }

    #[test]
    fn a_folder_never_goes_into_itself() {
        let p = Path::new;
        assert!(!fits(p(r"C:\a"), p(r"C:\A\b")) && !fits(p(r"C:\a"), p(r"C:\a")));
        assert!(fits(p(r"C:\a"), p(r"C:\ab")) && fits(p(r"C:\a\b"), p(r"C:\a")));
    }
}
