//! Opening programs, files and URLs.

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

/// How many things are in the recycle bin (on every drive).
pub fn recycle_bin_items() -> Option<i64> {
    use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: fills a local struct; a null path means every drive.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info).ok().map(|_| info.i64NumItems) }
}

/// Empties the recycle bin on every drive, quietly (the dial asked first).
pub fn empty_recycle_bin() -> bool {
    use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW};
    // SAFETY: no window, every drive.
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND).is_ok() }
}

/// Opens a program, file, folder or URL the way Explorer would.
pub fn open(target: &str) -> bool {
    open_with(target, None)
}

/// Windows' own notification sound, as you have it set (none if you turned
/// it off), without waiting for it to finish.
pub fn notification_sound() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
    // SAFETY: a static name; Windows copies what it needs before returning.
    let _ = unsafe { PlaySoundW(w!("Notification.Default"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
}

/// Plays a whole WAV file from memory and comes back once it's over, the
/// speakers let go of again.
pub fn play_wav(wav: &[u8]) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
    // SAFETY: with SND_MEMORY the "name" is the file's bytes, and they outlive
    // a call that waits for the end (SND_SYNC).
    let _ = unsafe { PlaySoundW(windows::core::PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT) };
}

/// A plain Windows message, for when nothing else can show one.
pub fn alert(title: &str, text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    // SAFETY: both strings outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(title), MB_OK | MB_ICONERROR) };
}

/// Runs `program` as administrator, unseen, after Windows has asked you, and
/// waits for it. Gives its exit code, or why it didn't run.
pub fn run_as_admin(program: &str, args: &str) -> Result<u32, String> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError};
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let (file, args) = (HSTRING::from(program), HSTRING::from(args));
    let mut run = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: both strings outlive the call; the process handle is closed here.
    unsafe {
        if ShellExecuteExW(&mut run).is_err() {
            let error = GetLastError();
            return Err(if error == ERROR_CANCELLED { "the Windows prompt was declined".into() } else { format!("Windows error {}", error.0) });
        }
        let _ = WaitForSingleObject(run.hProcess, INFINITE);
        let mut code = 0;
        let read = GetExitCodeProcess(run.hProcess, &mut code);
        let _ = CloseHandle(run.hProcess);
        read.map(|()| code).map_err(|e| e.to_string())
    }
}

/// Opens a program or shortcut as administrator, as the taskbar's Ctrl+Shift
/// and a click does, without waiting for it. Windows asks first, so this waits
/// for that answer: call it off the thread the dial uses.
pub fn open_as_admin(target: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file = HSTRING::from(target);
    let mut run = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the string outlives the call.
    unsafe {
        if ShellExecuteExW(&mut run).is_err() {
            let error = GetLastError();
            return Err(if error == ERROR_CANCELLED { "the Windows prompt was declined".into() } else { format!("Windows error {}", error.0) });
        }
    }
    Ok(())
}

/// Where a known Windows folder is, asked of Windows rather than read from the
/// environment, which anything can set.
fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: Windows hands over the string, and it's freed once copied.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(path.as_ptr() as *const _));
        text.map(Into::into)
    }
}

pub fn program_files() -> Option<std::path::PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_ProgramFiles)
}

pub fn system_folder() -> Option<std::path::PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_System)
}

/// Where Downloads is now, wherever it's been moved to.
pub fn downloads_folder() -> Option<std::path::PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Downloads)
}

/// The user's Pictures folder, moved or not.
pub fn pictures() -> Option<std::path::PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures)
}

/// Opens `target`, passing `args` (e.g. `notepad.exe` with a file path).
pub fn open_with(target: &str, args: Option<&str>) -> bool {
    let file = HSTRING::from(target);
    let args = args.map(HSTRING::from);
    let params = args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr()));
    // SAFETY: both strings outlive the call; ShellExecute returns a value > 32 on success.
    let result = unsafe { ShellExecuteW(None, w!("open"), &file, params, None, SW_SHOWNORMAL) };
    result.0 as isize > 32
}

/// Moves a file or folder to the recycle bin, quietly. Where the bin can't
/// take it (a drive without one, or too big for it), Windows asks before it
/// would delete it for good; saying no leaves it where it is, and is an error.
pub fn to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    // A list of paths, each ended by a nul, the list by another.
    let mut from: Vec<u16> = path.as_os_str().encode_wide_lossy();
    from.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: PCWSTR(from.as_ptr()), fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_WANTNUKEWARNING).0 as u16, ..Default::default() };
    // SAFETY: `from` is double-nul ended and outlives the call; no window.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!("Windows couldn't move {} to the recycle bin (error {code:#x})", path.display()));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err(format!("{} was left where it is", path.display()));
    }
    Ok(())
}

trait Wide {
    fn encode_wide_lossy(&self) -> Vec<u16>;
}

impl Wide for std::ffi::OsStr {
    fn encode_wide_lossy(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().collect()
    }
}
