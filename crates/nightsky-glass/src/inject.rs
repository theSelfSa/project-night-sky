//! Project Night Sky's side of the inside layer: brings its hook DLL into one app's
//! window thread and talks to it there.
//!
//! The route, proven by measurement and the same as nightsky-shell's: a
//! per-thread `WH_GETMESSAGE` hook on the window's thread loads the DLL, a
//! registered thread message makes it attach (pin itself, map the block shared
//! with Project Night Sky, start its worker), and the hook comes out at once. Nothing goes
//! into any other thread or process.
//!
//! The DLL Project Night Sky loads is a copy named for its contents, made only from a
//! file whose SHA-256 is the one this Project Night Sky was built with ([`prepare`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, ResetEvent, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::{HOOKPROC, IsHungAppWindow, PostThreadMessageW, RegisterWindowMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_GETMESSAGE};
use windows::core::{HSTRING, PCSTR};

use crate::shared::*;
use crate::window::{pid_of, tid_of};

/// The DLL's SHA-256 as this Project Night Sky was built with it (`tools/release.ps1`
/// sets it); None in a development build.
pub const PINNED: Option<&str> = option_env!("NIGHTSKY_GLASS_SHA256");

/// How long the DLL gets to attach.
const ATTACH_WAIT: Duration = Duration::from_secs(3);

/// A file's SHA-256, in lower-case hex.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The copy of the DLL to load, after checking it's the one `pinned` names:
/// `glass\nightsky-glass-<hash>.dll` beside it. An app keeps the copy it
/// loaded while it runs, so an update never has to replace a loaded file;
/// older copies go once nothing holds them.
pub fn prepare(dll: &Path, pinned: Option<&str>) -> Result<PathBuf, String> {
    let bytes = std::fs::read(dll).map_err(|e| format!("{} can't be read: {e}", dll.display()))?;
    let hash = sha256(&bytes);
    if let Some(want) = pinned.filter(|p| !p.eq_ignore_ascii_case(&hash)) {
        return Err(format!("{} isn't the DLL this Project Night Sky was built with (SHA-256 {hash}, not {want})", dll.display()));
    }
    let dir = dll.parent().unwrap_or(Path::new(".")).join("glass");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{} can't be made: {e}", dir.display()))?;
    let copy = dir.join(format!("nightsky-glass-{}.dll", &hash[..16]));
    if std::fs::read(&copy).map(|was| was != bytes).unwrap_or(true) {
        std::fs::write(&copy, &bytes).map_err(|e| format!("{} can't be written: {e}", copy.display()))?;
    }
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p != copy && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("nightsky-glass-") && n.ends_with(".dll")) {
                // One an app still holds stays until it closes.
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    Ok(copy)
}

/// The global kill switch: a named manual-reset event every DLL waits on.
pub struct KillSwitch(HANDLE);
// SAFETY: an event handle, usable from any thread.
unsafe impl Send for KillSwitch {}

impl KillSwitch {
    pub fn new() -> Result<Self, String> {
        // SAFETY: a named event in this session.
        unsafe { CreateEventW(None, true, false, &HSTRING::from(KILL_EVENT)) }.map(Self).map_err(|e| format!("the kill switch can't be made: {e}"))
    }
    /// Every DLL takes its hooks out and leaves.
    pub fn fire(&self) {
        // SAFETY: our own event.
        let _ = unsafe { SetEvent(self.0) };
    }
    /// Armed again, before a DLL comes back in.
    pub fn reset(&self) {
        // SAFETY: our own event.
        let _ = unsafe { ResetEvent(self.0) };
    }
}

impl Drop for KillSwitch {
    fn drop(&mut self) {
        // SAFETY: our own handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The DLL in one app: the block shared with it.
pub struct Inside {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    mapping: HANDLE,
    wake: HANDLE,
    pub pid: u32,
    /// When it attached.
    pub since: Instant,
    /// From the attach message to its hooks in, ms.
    pub attach_ms: f64,
}
// SAFETY: the view and handles are only used through atomics and kernel calls.
unsafe impl Send for Inside {}

impl Inside {
    pub fn s(&self) -> &Shared {
        // SAFETY: mapped for as long as self lives.
        unsafe { &*(self.view.Value as *const Shared) }
    }

    /// Asks the DLL for something ([`WANT_OFF`] and the rest).
    pub fn want(&self, bits: u32) {
        self.s().want.fetch_or(bits, SeqCst);
        // SAFETY: our own event.
        let _ = unsafe { SetEvent(self.wake) };
    }

    pub fn state(&self) -> u32 {
        self.s().state.load(SeqCst)
    }

    /// Whether its hooks are in.
    pub fn hooked(&self) -> bool {
        self.state() == ST_HOOKED
    }

    /// Whether it has gone, or stayed with its hooks out.
    pub fn gone(&self) -> bool {
        matches!(self.state(), ST_UNLOADING | ST_STAYED | ST_FAILED)
    }

    /// The windows the recipes apply to now; they redraw.
    pub fn set_roots(&self, roots: &[isize]) {
        let s = self.s();
        for (i, slot) in s.roots.iter().enumerate() {
            slot.store(roots.get(i).map_or(0, |h| *h as u64), SeqCst);
        }
        self.want(WANT_REDRAW);
    }

    /// Waits up to `limit` for its state to satisfy `done`.
    pub fn wait(&self, limit: Duration, done: impl Fn(u32) -> bool) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < limit {
            if done(self.state()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        done(self.state())
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        // SAFETY: our own view and handles; the DLL holds its own.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
            let _ = CloseHandle(self.wake);
        }
    }
}

pub fn state_name(s: u32) -> &'static str {
    match s {
        ST_NONE => "not attached",
        ST_ATTACHING => "attaching",
        ST_HOOKED => "hooked",
        ST_OFF => "hooks out",
        ST_UNLOADING => "unloaded",
        ST_STAYED => "loaded, hooks out",
        ST_FAILED => "failed",
        _ => "unknown",
    }
}

/// Brings the DLL (a [`prepare`]d copy) into `hwnd`'s thread, with these
/// recipes on these windows. The caller has checked the process with
/// [`crate::deny::inside_verdict`].
pub fn attach(hwnd: isize, dll: &Path, recipes: u32, roots: &[isize]) -> Result<Inside, String> {
    let (tid, pid) = (tid_of(hwnd), pid_of(hwnd));
    if tid == 0 || pid == 0 {
        return Err("the window is gone".into());
    }
    // SAFETY: a plain query; a hung app would never take the message.
    if unsafe { IsHungAppWindow(HWND(hwnd as *mut _)) }.as_bool() {
        return Err("the app isn't answering".into());
    }
    // SAFETY: our own mapping, view, events and hook, each checked; the hook
    // comes out before this returns.
    unsafe {
        let me = GetCurrentProcessId();
        let mapping = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size_of::<Shared>() as u32, &HSTRING::from(mapping_name(me, pid))).map_err(|e| format!("no shared memory: {e}"))?;
        let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<Shared>());
        if view.Value.is_null() {
            let _ = CloseHandle(mapping);
            return Err("no shared memory view".into());
        }
        let wake = match CreateEventW(None, false, false, &HSTRING::from(wake_name(me, pid))) {
            Ok(w) => w,
            Err(e) => {
                let _ = UnmapViewOfFile(view);
                let _ = CloseHandle(mapping);
                return Err(format!("no wake event: {e}"));
            }
        };
        let raw = view.Value as *mut Shared;
        std::ptr::write_bytes(raw as *mut u8, 0, size_of::<Shared>());
        (*raw).magic = MAGIC;
        (*raw).layout = LAYOUT;
        (*raw).injector_pid = me;
        (*raw).target_pid = pid;
        let mut inside = Inside { view, mapping, wake, pid, since: Instant::now(), attach_ms: 0.0 };
        inside.s().recipes.store(recipes, SeqCst);
        for (i, slot) in inside.s().roots.iter().enumerate() {
            slot.store(roots.get(i).map_or(0, |h| *h as u64), SeqCst);
        }
        let module = LoadLibraryW(&HSTRING::from(dll.as_os_str())).map_err(|e| format!("{} won't load: {e}", dll.display()))?;
        let name = std::ffi::CString::new(HOOK_PROC).unwrap_or_default();
        let Some(proc_) = GetProcAddress(module, PCSTR(name.as_ptr().cast())) else {
            let _ = FreeLibrary(module);
            return Err(format!("{} has no {HOOK_PROC}", dll.display()));
        };
        let proc_: HOOKPROC = Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(i32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT>(proc_));
        let hook = match SetWindowsHookExW(WH_GETMESSAGE, proc_, Some(module.into()), tid) {
            Ok(h) => h,
            Err(e) => {
                let _ = FreeLibrary(module);
                return Err(format!("the hook can't be set: {e}"));
            }
        };
        let t0 = Instant::now();
        let msg = RegisterWindowMessageW(&HSTRING::from(ATTACH_MESSAGE));
        let _ = PostThreadMessageW(tid, msg, WPARAM(me as usize), LPARAM(MAGIC as isize));
        let got = inside.wait(ATTACH_WAIT, |s| s != ST_NONE && s != ST_ATTACHING);
        let _ = UnhookWindowsHookEx(hook);
        // Loaded here only to hand user32 the module.
        let _ = FreeLibrary(module);
        inside.attach_ms = t0.elapsed().as_secs_f64() * 1000.0;
        inside.since = Instant::now();
        match (got, inside.state()) {
            (true, ST_HOOKED) => Ok(inside),
            (true, s) => Err(format!("the DLL says {} (error {})", state_name(s), inside.s().error.load(SeqCst))),
            (false, s) => {
                inside.want(WANT_UNLOAD);
                Err(format!("no attach within 3 s ({})", state_name(s)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_made_only_of_the_pinned_dll_and_named_for_it() {
        let dir = std::env::temp_dir().join(format!("nightsky-glass-prepare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dll = dir.join("nightsky-glass.dll");
        std::fs::write(&dll, b"made-up DLL bytes").unwrap();
        let hash = sha256(b"made-up DLL bytes");
        assert_eq!(hash.len(), 64);
        let copy = prepare(&dll, Some(&hash.to_uppercase())).unwrap();
        assert_eq!(copy, dir.join("glass").join(format!("nightsky-glass-{}.dll", &hash[..16])));
        assert_eq!(std::fs::read(&copy).unwrap(), b"made-up DLL bytes");
        assert_eq!(prepare(&dll, None).unwrap(), copy, "unpinned: a development build");
        let wrong = prepare(&dll, Some("00")).unwrap_err();
        assert!(wrong.contains("isn't the DLL this Project Night Sky was built with"), "{wrong}");
        // An update: the old copy goes.
        std::fs::write(&dll, b"made-up DLL bytes, newer").unwrap();
        let newer = prepare(&dll, None).unwrap();
        assert_ne!(newer, copy);
        assert!(!copy.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shared_block_is_the_same_on_both_sides() {
        assert_eq!(KILL_EVENT, "Local\\NightSky.Glass.Kill");
        assert_eq!(mapping_name(10, 20), "Local\\NightSky.Glass.Map.10.20");
        assert!(size_of::<Shared>() < 4096);
    }
}
