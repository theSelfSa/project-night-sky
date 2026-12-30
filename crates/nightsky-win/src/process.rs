//! Who started this process, and whether it can be taken down with them. A
//! process normally outlives its parent, unless the parent put it in a job that
//! kills everything when it closes, as terminals and app hosts often do.

use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_NONE};
use windows::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, MINIDUMP_EXCEPTION_INFORMATION, MiniDumpNormal, MiniDumpWriteDump, SetUnhandledExceptionFilter};
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::JobObjects::{IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, QueryInformationJobObject};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId};
use windows_core::{BOOL, HSTRING, PWSTR};

/// Whether a program with this file name is running.
pub fn running(exe: &str) -> bool {
    crate::programs::any_running(&[exe])
}

/// Whether the process with this id is still running.
pub fn alive(pid: u32) -> bool {
    use windows::Win32::Foundation::STILL_ACTIVE;
    use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: limited access is enough for the exit code; the handle is closed here.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(process, &mut code).is_ok();
        let _ = CloseHandle(process);
        ok && code == STILL_ACTIVE.0 as u32
    }
}

/// Ends a process at once, as Task Manager's End task does: nothing is
/// saved. Never this process itself.
pub fn end(pid: u32) -> Result<(), String> {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: a plain query.
    if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
        return Err("not this one".into());
    }
    // SAFETY: the handle is closed here, whatever happens.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| e.message())?;
        let ended = TerminateProcess(process, 1).map_err(|e| e.message());
        let _ = CloseHandle(process);
        ended
    }
}

/// When a process started, in seconds since 1970.
pub fn started_unix(pid: u32) -> Option<i64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: limited access is enough for the times; the handle is closed here.
    let created = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        ok.ok()?;
        u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)
    };
    filetime_to_unix(created)
}

/// Windows' file time (100 ns steps since 1601) in seconds since 1970.
pub fn filetime_to_unix(ft: u64) -> Option<i64> {
    const SINCE_1601: i64 = 11_644_473_600;
    (ft > 0).then(|| (ft / 10_000_000) as i64 - SINCE_1601)
}

/// The earliest-started process whose program is in `dir` (or a folder in
/// it): a game, found by where it's installed.
pub fn started_in(dir: &str) -> Option<u32> {
    let dir = dir.trim_end_matches('\\').to_lowercase() + "\\";
    let mut found: Vec<(i64, u32)> = Vec::new();
    // SAFETY: the snapshot is closed here and `entry` is sized as the API asks.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return None };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let pid = entry.th32ProcessID;
            if crate::focus::path_of(pid).is_some_and(|p| p.to_lowercase().starts_with(&dir)) {
                found.push((started_unix(pid).unwrap_or(i64::MAX), pid));
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found.into_iter().min().map(|(_, pid)| pid)
}

/// One running process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub pid: u32,
    pub parent: u32,
    /// Its file name (`chrome.exe`).
    pub exe: String,
}

/// Every running process, as one snapshot.
pub fn list() -> Vec<Entry> {
    let mut all = Vec::new();
    // SAFETY: the snapshot is closed here and `entry` is sized as the API asks.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            all.push(Entry { pid: entry.th32ProcessID, parent: entry.th32ParentProcessID, exe: String::from_utf16_lossy(&name[..len]) });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// A process's file name as it was when it started, which stays the same
/// when the running file is moved or renamed (an update while it runs).
pub fn start_name(pid: u32) -> Option<String> {
    // SAFETY: the snapshot is closed here and `entry` is sized as the API asks.
    unsafe {
        let snapshot: HANDLE = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        let mut found = None;
        while more && found.is_none() {
            if entry.th32ProcessID == pid {
                let name = &entry.szExeFile;
                let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                found = Some(String::from_utf16_lossy(&name[..len])).filter(|n| !n.is_empty());
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

/// The parent's file name, if it can still be found.
pub fn parent() -> Option<String> {
    // SAFETY: the snapshot is closed here and `entry` is sized as the API asks.
    unsafe {
        let snapshot: HANDLE = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut all = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            all.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(&name[..len])));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        let me = GetCurrentProcessId();
        // Past a command prompt that only started it (Chrome starts its
        // native hosts through cmd.exe), to the program that asked.
        let mut at = all.iter().find(|(id, ..)| *id == me)?.1;
        for _ in 0..4 {
            let (_, up, name) = all.iter().find(|(id, ..)| *id == at)?;
            if !name.eq_ignore_ascii_case("cmd.exe") && !name.eq_ignore_ascii_case("conhost.exe") {
                return Some(name.clone());
            }
            at = *up;
        }
        None
    }
}

static DUMP: OnceLock<HSTRING> = OnceLock::new();

/// Keeps out the DLLs other programs hook into every program with a window, as
/// browsers do. An on-screen display such as RivaTuner's writes its own jumps
/// over the graphics functions while this program's threads run them, and one
/// that is in there just then crashes (dxgi.dll, seen 2026-12-25). Called before
/// anything else: what's loaded already stays. Hooks this program sets, here
/// and in others, work as before.
pub fn keep_hooks_out() {
    use windows::Win32::System::SystemServices::PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY;
    use windows::Win32::System::Threading::{ProcessExtensionPointDisablePolicy, SetProcessMitigationPolicy};
    let mut hooks = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY::default();
    hooks.Anonymous.Flags = 1; // DisableExtensionPoints
    // SAFETY: a process-wide setting, a plain set of flags of the size given.
    unsafe {
        let _ = SetProcessMitigationPolicy(ProcessExtensionPointDisablePolicy, (&raw const hooks).cast(), size_of_val(&hooks));
    }
}

/// Writes a small crash dump to `path` if the process ever faults. Panics go to
/// the log instead.
pub fn dump_crashes(path: &std::path::Path) {
    let _ = DUMP.set(HSTRING::from(path.as_os_str()));
    // SAFETY: installs a handler that stays valid for the life of the process.
    unsafe { SetUnhandledExceptionFilter(Some(on_crash)) };
}

unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    const CONTINUE_SEARCH: i32 = 0;
    let Some(path) = DUMP.get() else { return CONTINUE_SEARCH };
    // SAFETY: Windows hands over valid exception details for this thread, and
    // the file is closed before returning.
    unsafe {
        let Ok(file) = CreateFileW(path, FILE_GENERIC_WRITE.0, FILE_SHARE_NONE, None, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, None) else { return CONTINUE_SEARCH };
        let details = MINIDUMP_EXCEPTION_INFORMATION { ThreadId: GetCurrentThreadId(), ExceptionPointers: info.cast_mut(), ClientPointers: false.into() };
        let _ = MiniDumpWriteDump(GetCurrentProcess(), GetCurrentProcessId(), file, MiniDumpNormal, Some(&details), None, None);
        let _ = CloseHandle(file);
    }
    CONTINUE_SEARCH
}

/// Writes a small dump of another process of yours to `path`: what each of its
/// threads is doing.
pub fn dump(pid: u32, path: &std::path::Path) -> Result<(), String> {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
    // SAFETY: both handles are closed here.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_DUP_HANDLE, false, pid).map_err(|e| e.message())?;
        let done = CreateFileW(&HSTRING::from(path.as_os_str()), FILE_GENERIC_WRITE.0, FILE_SHARE_NONE, None, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, None).and_then(|file| {
            let done = MiniDumpWriteDump(process, pid, file, MiniDumpNormal, None, None, None);
            let _ = CloseHandle(file);
            done
        });
        let _ = CloseHandle(process);
        done.map_err(|e| e.message())
    }
}

/// Your account as Windows names it, `PC\you`.
pub fn user() -> Option<String> {
    let mut name = [0u16; 512];
    let mut len = name.len() as u32;
    // SAFETY: the buffer and its length go together.
    unsafe {
        if !GetUserNameExW(NameSamCompatible, Some(PWSTR(name.as_mut_ptr())), &mut len) {
            return None;
        }
    }
    Some(String::from_utf16_lossy(&name[..len as usize]))
}

/// Whether your account is one of this PC's administrators, held back or not:
/// only those can run something as administrator that is still theirs.
pub fn administrator() -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TokenElevationType, TokenElevationTypeDefault};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let (mut kind, mut size, mut token) = (TOKEN_ELEVATION_TYPE::default(), 0u32, HANDLE::default());
    // SAFETY: our own token, closed here; the buffer and its size go together.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return true;
        }
        let read = GetTokenInformation(token, TokenElevationType, Some((&mut kind as *mut TOKEN_ELEVATION_TYPE).cast()), size_of::<TOKEN_ELEVATION_TYPE>() as u32, &mut size);
        let _ = CloseHandle(token);
        // A split token is an administrator's. With one token only, it has the
        // rights already or the account never will.
        read.is_err() || kind != TokenElevationTypeDefault || windows::Win32::UI::Shell::IsUserAnAdmin().as_bool()
    }
}

/// Your account's SID as text, `S-1-5-21-…`, from this process's own token.
pub fn user_sid() -> Option<String> {
    use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // Room for the structure and the longest SID there can be, aligned for it.
    let mut room = [0u64; 32];
    let (mut size, mut token, mut text) = (0u32, HANDLE::default(), PWSTR::null());
    // SAFETY: our own token, closed here; the buffer and its size go together,
    // the SID points into it, and the text is freed once copied.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let read = GetTokenInformation(token, TokenUser, Some(room.as_mut_ptr().cast()), size_of_val(&room) as u32, &mut size);
        let _ = CloseHandle(token);
        read.ok()?;
        ConvertSidToStringSidW((*room.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text).ok()?;
        let sid = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.0.cast())));
        sid
    }
}

/// Starts `command` outside any job this process is in, so that it can outlive
/// that job. A job can refuse that, and then it's started the plain way.
pub fn spawn_beyond_job(command: &mut Command) -> std::io::Result<Child> {
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    command.creation_flags(CREATE_BREAKAWAY_FROM_JOB).spawn().or_else(|_| command.creation_flags(0).spawn())
}

/// Whether this process is in a job, and whether closing that job would kill it.
pub fn job() -> (bool, bool) {
    // SAFETY: out-pointers to stack values of the sizes passed.
    unsafe {
        let mut inside = BOOL(0);
        if IsProcessInJob(GetCurrentProcess(), None, &mut inside).is_err() || !inside.as_bool() {
            return (false, false);
        }
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let read = QueryInformationJobObject(None, JobObjectExtendedLimitInformation, (&raw mut info).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32, None);
        (true, read.is_ok() && info.BasicLimitInformation.LimitFlags.0 & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE.0 != 0)
    }
}
