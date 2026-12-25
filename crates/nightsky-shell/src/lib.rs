//! `nightsky-shell.dll`: loaded into explorer.exe by Project Night Sky's daemon, through
//! a `WH_GETMESSAGE` hook on the taskbar's thread. It takes Start from
//! Windows where Windows decides to open it, not at the key:
//!
//! - it patches the imports of `ShellRegisterHotKey` (user32 #2671),
//!   `RegisterHotKey` and `UnregisterHotKey` in explorer's modules, so that
//!   twinui's Win alone and Ctrl+Esc, explorer's Win+S and Win+number, and
//!   SystemTray's Win+N, are refused while Project Night Sky holds them, each call kept
//!   to be made again;
//! - it removes the ones already registered, on the threads that own them
//!   (an APC on twinui's thread, a one-off message hook on the taskbar's);
//! - Win alone and Ctrl+Esc then come to the shell as `SC_TASKLIST`, which
//!   it swallows and tells Project Night Sky's window, unless Project Night Sky is passing (a
//!   game, or paused) or its window is gone or stuck: then Windows' Start
//!   opens as ever;
//! - it lets go of everything, exactly as it was, when Project Night Sky asks, when
//!   Project Night Sky's process ends (a crash included), or when anything fails, and
//!   then unloads; if something might still call into it, it stays loaded
//!   instead.
//!
//! Every entry from explorer catches panics, and nothing allocates on the
//! message path. The daemon's side is `nightsky_win::shell_start`.
#![allow(non_snake_case, clippy::missing_safety_doc, clippy::declare_interior_mutable_const, clippy::upper_case_acronyms)]

mod shared;

use shared::*;
use std::ffi::c_void;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicPtr, AtomicU32, AtomicUsize, Ordering::SeqCst};

type HWND = isize;
type HANDLE = isize;
type HMODULE = isize;
type HHOOK = isize;
type BOOL = i32;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type HookProc = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;
type ThreadProc = unsafe extern "system" fn(*mut c_void) -> u32;
type ApcProc = unsafe extern "system" fn(usize);
type LdrCallback = unsafe extern "system" fn(u32, *const LdrData, *mut c_void);
type ShellRegFn = unsafe extern "system" fn(HWND, i32, u32, u32, HWND) -> BOOL;
type RegFn = unsafe extern "system" fn(HWND, i32, u32, u32) -> BOOL;
type UnregFn = unsafe extern "system" fn(HWND, i32) -> BOOL;
type EnumProc = unsafe extern "system" fn(HWND, LPARAM) -> BOOL;

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wParam: WPARAM,
    lParam: LPARAM,
    time: u32,
    pt: [i32; 2],
    lPrivate: u32,
}

#[repr(C)]
#[derive(Default)]
struct SYSTEMTIME {
    y: u16,
    mo: u16,
    dow: u16,
    d: u16,
    h: u16,
    mi: u16,
    s: u16,
    ms: u16,
}

#[repr(C)]
struct MBI {
    base: usize,
    alloc_base: usize,
    alloc_protect: u32,
    partition: u16,
    region: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

#[repr(C)]
struct UnicodeString {
    len: u16,
    max: u16,
    buf: *const u16,
}

#[repr(C)]
struct LdrData {
    flags: u32,
    full: *const UnicodeString,
    base_name: *const UnicodeString,
    base: usize,
    size: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> HMODULE;
    fn GetModuleHandleExW(flags: u32, name: *const u16, out: *mut HMODULE) -> BOOL;
    fn GetModuleFileNameW(m: HMODULE, buf: *mut u16, n: u32) -> u32;
    fn GetProcAddress(m: HMODULE, name: *const u8) -> usize;
    fn FreeLibrary(m: HMODULE) -> BOOL;
    fn VirtualProtect(addr: *mut c_void, size: usize, prot: u32, old: *mut u32) -> BOOL;
    fn VirtualQuery(addr: *const c_void, mbi: *mut MBI, n: usize) -> usize;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentProcess() -> HANDLE;
    fn OpenThread(access: u32, inherit: BOOL, tid: u32) -> HANDLE;
    fn OpenProcess(access: u32, inherit: BOOL, pid: u32) -> HANDLE;
    fn QueueUserAPC(f: ApcProc, thread: HANDLE, data: usize) -> u32;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn CreateThread(attr: *const c_void, stack: usize, f: ThreadProc, p: *mut c_void, flags: u32, tid: *mut u32) -> HANDLE;
    fn FreeLibraryAndExitThread(m: HMODULE, code: u32) -> !;
    fn ExitThread(code: u32) -> !;
    fn WaitForMultipleObjects(n: u32, h: *const HANDLE, all: BOOL, ms: u32) -> u32;
    fn OpenEventW(access: u32, inherit: BOOL, name: *const u16) -> HANDLE;
    fn CreateMutexW(attr: *const c_void, owner: BOOL, name: *const u16) -> HANDLE;
    fn OpenFileMappingW(access: u32, inherit: BOOL, name: *const u16) -> HANDLE;
    fn MapViewOfFile(h: HANDLE, access: u32, hi: u32, lo: u32, n: usize) -> *mut c_void;
    fn UnmapViewOfFile(p: *const c_void) -> BOOL;
    fn Sleep(ms: u32);
    fn GetTickCount64() -> u64;
    fn GetLocalTime(t: *mut SYSTEMTIME);
    fn GetLastError() -> u32;
    fn SetLastError(e: u32);
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn K32EnumProcessModules(p: HANDLE, mods: *mut HMODULE, cb: u32, needed: *mut u32) -> BOOL;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowsHookExW(id: i32, f: HookProc, m: HMODULE, tid: u32) -> HHOOK;
    fn UnhookWindowsHookEx(h: HHOOK) -> BOOL;
    fn CallNextHookEx(h: HHOOK, code: i32, w: WPARAM, l: LPARAM) -> LRESULT;
    fn FindWindowW(class: *const u16, title: *const u16) -> HWND;
    fn FindWindowExW(parent: HWND, after: HWND, class: *const u16, title: *const u16) -> HWND;
    fn EnumChildWindows(parent: HWND, f: EnumProc, l: LPARAM) -> BOOL;
    fn GetClassNameW(h: HWND, buf: *mut u16, n: i32) -> i32;
    fn GetWindowThreadProcessId(h: HWND, pid: *mut u32) -> u32;
    fn GetShellWindow() -> HWND;
    fn IsWindow(h: HWND) -> BOOL;
    fn GetPropW(h: HWND, name: *const u16) -> HANDLE;
    fn PostMessageW(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> BOOL;
    fn PostThreadMessageW(tid: u32, msg: u32, w: WPARAM, l: LPARAM) -> BOOL;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
}

const WH_GETMESSAGE: i32 = 3;
const PM_REMOVE: usize = 1;
const WM_NULL: u32 = 0;
const WM_SYSCOMMAND: u32 = 0x0112;
const SC_TASKLIST: usize = 0xF130;
const SYNCHRONIZE: u32 = 0x0010_0000;
const FILE_MAP_RW: u32 = 0x0002 | 0x0004;
const ERROR_ALREADY_EXISTS: u32 = 183;
const WAIT_OBJECT_0: u32 = 0;
/// Hooks that haven't returned yet get this long before the DLL unloads (ms).
const GRACE_MS: u32 = 300;

/// `NightSky-pump`, for `GetPropW` on the message path without allocating.
const PUMP_W: [u16; PUMPING.len() + 1] = {
    let s = PUMPING.as_bytes();
    let mut w = [0u16; PUMPING.len() + 1];
    let mut i = 0;
    while i < s.len() {
        w[i] = s[i] as u16;
        i += 1;
    }
    w
};

/// [`SYSTRAY_CLASS`], to compare a class name without allocating.
const SYSTRAY_W: [u16; 27] = {
    let s = SYSTRAY_CLASS.as_bytes();
    let mut w = [0u16; 27];
    let mut i = 0;
    while i < s.len() {
        w[i] = s[i] as u16;
        i += 1;
    }
    w
};

// ---------------------------------------------------------------- state

static SHM: AtomicPtr<Shared> = AtomicPtr::new(std::ptr::null_mut());
static SHM_HANDLE: AtomicIsize = AtomicIsize::new(0);
static OWNER: AtomicIsize = AtomicIsize::new(0);
static SELF: AtomicIsize = AtomicIsize::new(0);
static SELF_SIZE: AtomicUsize = AtomicUsize::new(0);
/// Taken by the first attach: one owner per load.
static INIT: AtomicBool = AtomicBool::new(false);
/// Calls into this DLL under way.
static INFLIGHT: AtomicI32 = AtomicI32::new(0);
/// Something may still call in: never unload.
static NEVER_FREE: AtomicBool = AtomicBool::new(false);
static LDR_COOKIE: AtomicUsize = AtomicUsize::new(0);
static ATTACH_MSG: AtomicU32 = AtomicU32::new(0);
static RUN_MSG: AtomicU32 = AtomicU32::new(0);
static REAL_SHELL_REG: AtomicUsize = AtomicUsize::new(0);
static REAL_REG: AtomicUsize = AtomicUsize::new(0);
static REAL_UNREG: AtomicUsize = AtomicUsize::new(0);
/// explorer's own `Shell_TrayWnd`, and the daemon's window.
static TRAY: AtomicIsize = AtomicIsize::new(0);
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// The `SC_TASKLIST` watch: (hook, thread).
static WATCH: Mutex<Vec<(HHOOK, u32)>> = Mutex::new(Vec::new());
static PATCHED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static LOG: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

/// A hotkey refused or removed, to be made again on its thread as it was.
#[derive(Clone, Copy, Debug)]
struct Held {
    known: usize,
    tid: u32,
    hwnd: HWND,
    id: i32,
    mods: u32,
    vk: u32,
    target: HWND,
    removed: bool,
}
static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

const KIND_SHELLREG: u32 = 0;
const KIND_REG: u32 = 1;
const KIND_UNREG: u32 = 2;
const NSLOT: usize = 32;

struct Slot {
    addr: AtomicUsize,
    orig: AtomicUsize,
    next: AtomicUsize,
    hook: AtomicUsize,
    kind: AtomicU32,
    active: AtomicBool,
}
const EMPTY_SLOT: Slot = Slot { addr: AtomicUsize::new(0), orig: AtomicUsize::new(0), next: AtomicUsize::new(0), hook: AtomicUsize::new(0), kind: AtomicU32::new(0), active: AtomicBool::new(false) };
static SLOTS: [Slot; NSLOT] = [EMPTY_SLOT; NSLOT];
static NSLOTS: AtomicUsize = AtomicUsize::new(0);

/// Jobs run on one of explorer's threads: remove or restore some groups.
const JOB_FREE: u32 = 0;
const JOB_QUEUED: u32 = 1;
const JOB_RUNNING: u32 = 2;
const JOB_DONE: u32 = 3;
const JOB_CANCELLED: u32 = 4;
/// Being set up by `on_thread`.
const JOB_CLAIMED: u32 = 5;
const DO_REMOVE: u32 = 1;
const DO_RESTORE: u32 = 2;
struct Job {
    state: AtomicU32,
    action: AtomicU32,
    groups: AtomicU32,
    tid: AtomicU32,
    /// An APC for it is still queued: the slot isn't reused, and the DLL
    /// never unloads while one is.
    apc: AtomicBool,
}
const EMPTY_JOB: Job = Job { state: AtomicU32::new(JOB_FREE), action: AtomicU32::new(0), groups: AtomicU32::new(0), tid: AtomicU32::new(0), apc: AtomicBool::new(false) };
static JOBS: [Job; 16] = [EMPTY_JOB; 16];

// ---------------------------------------------------------------- helpers

fn guard<R: Default>(f: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        if let Some(s) = shm() {
            s.error.store(ERR_PANIC, SeqCst);
        }
        R::default()
    })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn log(s: &str) {
    let Some(path) = lock(&LOG).clone() else { return };
    let mut t = SYSTEMTIME::default();
    // SAFETY: fills a local.
    unsafe { GetLocalTime(&mut t) };
    let line = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} t{} {s}\r\n", t.y, t.mo, t.d, t.h, t.mi, t.s, t.ms, unsafe { GetCurrentThreadId() });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn shm() -> Option<&'static Shared> {
    let p = SHM.load(SeqCst);
    // SAFETY: mapped until `finish`, which first waits for every call in.
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}

fn tid_of(h: HWND) -> u32 {
    // SAFETY: a plain window query; a stale handle gives 0.
    if h == 0 { 0 } else { unsafe { GetWindowThreadProcessId(h, std::ptr::null_mut()) } }
}

/// The first top-level window of `class` that this process owns: Project Night Sky's
/// daemon has a `Shell_TrayWnd` of its own, found first by `FindWindow`.
fn find_own(class: &str) -> HWND {
    let w = wide(class);
    // SAFETY: plain window queries.
    unsafe {
        let me = GetCurrentProcessId();
        let mut h = 0;
        loop {
            h = FindWindowExW(0, h, w.as_ptr(), std::ptr::null());
            if h == 0 {
                return 0;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == me {
                return h;
            }
        }
    }
}

fn tick() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() }
}

unsafe fn cstr(p: usize) -> String {
    let mut n = 0;
    // SAFETY: the caller passes a 0-ended string inside a loaded image.
    unsafe {
        while n < 256 && *((p + n) as *const u8) != 0 {
            n += 1;
        }
        String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, n)).into_owned()
    }
}

fn kind_name(k: u32) -> &'static str {
    match k {
        KIND_SHELLREG => "ShellRegisterHotKey",
        KIND_REG => "RegisterHotKey",
        _ => "UnregisterHotKey",
    }
}

/// Whether `h` is of [`SYSTRAY_CLASS`].
fn systray_class(h: HWND) -> bool {
    let mut b = [0u16; 64];
    // SAFETY: the buffer's size is passed along; a gone window gives 0.
    let n = unsafe { GetClassNameW(h, b.as_mut_ptr(), b.len() as i32) } as usize;
    n == SYSTRAY_CLASS.len() && b[..=n] == SYSTRAY_W
}

/// SystemTray's XAML window in explorer's taskbar, which registers Win+N:
/// the [`SYSTRAY_CLASS`] window inside `tray`, on the taskbar's thread.
fn systray(tray: HWND) -> HWND {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        if !systray_class(h) {
            return 1;
        }
        // SAFETY: `l` is `found` below, alive for the call.
        unsafe { *(l as *mut HWND) = h };
        0
    }
    if tray == 0 {
        return 0;
    }
    let mut found: HWND = 0;
    // SAFETY: `each` only writes `found`, which outlives the call.
    unsafe { EnumChildWindows(tray, each, &mut found as *mut HWND as LPARAM) };
    if found != 0 && tid_of(found) == tid_of(tray) { found } else { 0 }
}

/// Who a `RegisterHotKey` on `hwnd` is: explorer on its taskbar, SystemTray
/// on its window there (asked only for the keys SystemTray's hotkeys have).
/// Anything else is no caller the DLL knows, and is let through.
fn reg_by(hwnd: HWND, mods: u32, vk: u32) -> u32 {
    let tray = TRAY.load(SeqCst);
    if hwnd != 0 && hwnd != tray && known_for(BY_SYSTRAY, mods, vk).is_some() && systray_class(hwnd) && tid_of(hwnd) == tid_of(tray) { BY_SYSTRAY } else { BY_TRAY }
}

/// A global atom's value, 0 when there's none.
fn find_atom(name: &str) -> u16 {
    let w = wide(name);
    // SAFETY: a 0-ended name.
    unsafe { GlobalFindAtomW(w.as_ptr()) }
}

/// The groups of the known hotkeys `by` registers.
fn groups_by(by: u32) -> u32 {
    KNOWN.iter().filter(|k| k.by == by).fold(0, |g, k| g | k.group)
}

fn note(known: usize, flag: u32, id: i32) {
    if let Some(n) = shm().and_then(|s| s.notes.get(known)) {
        n.flags.fetch_or(flag, SeqCst);
        n.id.store(id, SeqCst);
    }
}

// ---------------------------------------------------------------- refusing

/// A registration of a known hotkey whose group Project Night Sky holds now: kept, to
/// be made again on detach, and told to the caller as done. That is the
/// state a removal leaves too: the caller thinks it has its hotkey.
fn refuse(by: u32, hwnd: HWND, id: i32, mods: u32, vk: u32, target: HWND) -> bool {
    let Some(s) = shm() else { return false };
    let Some(known) = known_for(by, mods, vk) else { return false };
    if KNOWN[known].group & s.applied.load(SeqCst) == 0 {
        return false;
    }
    if by == BY_TRAY && hwnd != TRAY.load(SeqCst) {
        return false;
    }
    // SAFETY: no arguments.
    let tid = unsafe { GetCurrentThreadId() };
    hold(Held { known, tid, hwnd, id, mods, vk, target, removed: false });
    note(known, NOTE_REFUSED, id);
    log(&format!("refused {} (id {id}, mods {mods:#x}, target {target:#x})", combo(known)));
    true
}

/// Keeps `h`, in place of an older one for the same hotkey: the newest
/// arguments are the ones put back.
fn hold(h: Held) {
    let mut held = lock(&HELD);
    held.retain(|o| !replaces(&h, o));
    held.push(h);
}

/// Whether holding `new` drops `old`: the same registration, or SystemTray's
/// same hotkey on a newer window (XAML made its window again; the old one's
/// hotkey went with it).
fn replaces(new: &Held, old: &Held) -> bool {
    let systray = KNOWN.get(new.known).is_some_and(|k| k.by == BY_SYSTRAY);
    (old.hwnd == new.hwnd && old.id == new.id && old.tid == new.tid) || (systray && old.known == new.known)
}

unsafe extern "system" fn shell_reg<const I: usize>(hwnd: HWND, id: i32, mods: u32, vk: u32, target: HWND) -> BOOL {
    INFLIGHT.fetch_add(1, SeqCst);
    let r = if guard(|| refuse(BY_SHELL, hwnd, id, mods, vk, target)) {
        // SAFETY: no arguments.
        unsafe { SetLastError(0) };
        1
    } else {
        match SLOTS[I].next.load(SeqCst) {
            0 => 0,
            // SAFETY: the function this slot held before, same signature.
            next => unsafe { std::mem::transmute::<usize, ShellRegFn>(next)(hwnd, id, mods, vk, target) },
        }
    };
    INFLIGHT.fetch_sub(1, SeqCst);
    r
}

unsafe extern "system" fn reg<const I: usize>(hwnd: HWND, id: i32, mods: u32, vk: u32) -> BOOL {
    INFLIGHT.fetch_add(1, SeqCst);
    let r = if guard(|| refuse(reg_by(hwnd, mods, vk), hwnd, id, mods, vk, 0)) {
        // SAFETY: no arguments.
        unsafe { SetLastError(0) };
        1
    } else {
        match SLOTS[I].next.load(SeqCst) {
            0 => 0,
            // SAFETY: the function this slot held before, same signature.
            next => unsafe { std::mem::transmute::<usize, RegFn>(next)(hwnd, id, mods, vk) },
        }
    };
    INFLIGHT.fetch_sub(1, SeqCst);
    r
}

/// Explorer letting go of a hotkey Project Night Sky holds for it: it's no longer
/// kept, so it isn't made again on detach.
unsafe extern "system" fn unreg<const I: usize>(hwnd: HWND, id: i32) -> BOOL {
    INFLIGHT.fetch_add(1, SeqCst);
    let dropped = guard(|| {
        // SAFETY: no arguments.
        let tid = unsafe { GetCurrentThreadId() };
        let mut held = lock(&HELD);
        let before = held.len();
        held.retain(|h| !(h.hwnd == hwnd && h.id == id && (hwnd != 0 || h.tid == tid)));
        let dropped = held.len() != before;
        drop(held);
        if dropped {
            log(&format!("explorer let go of id {id} on {hwnd:#x}, which Project Night Sky held: no longer kept"));
        }
        dropped
    });
    let r = if dropped {
        // SAFETY: no arguments.
        unsafe { SetLastError(0) };
        1
    } else {
        match SLOTS[I].next.load(SeqCst) {
            0 => 0,
            // SAFETY: the function this slot held before, same signature.
            next => unsafe { std::mem::transmute::<usize, UnregFn>(next)(hwnd, id) },
        }
    };
    INFLIGHT.fetch_sub(1, SeqCst);
    r
}

macro_rules! slot_fns {
    ($($i:literal),*) => {
        fn hook_for(kind: u32, i: usize) -> usize {
            match (kind, i) {
                $( (KIND_SHELLREG, $i) => shell_reg::<$i> as *const () as usize,
                   (KIND_REG, $i) => reg::<$i> as *const () as usize,
                   (KIND_UNREG, $i) => unreg::<$i> as *const () as usize, )*
                _ => 0,
            }
        }
    };
}
slot_fns!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31);

// ---------------------------------------------------------------- patching

fn real_for(kind: u32) -> usize {
    match kind {
        KIND_SHELLREG => REAL_SHELL_REG.load(SeqCst),
        KIND_REG => REAL_REG.load(SeqCst),
        _ => REAL_UNREG.load(SeqCst),
    }
}

unsafe fn write_slot(slot: usize, val: usize) -> bool {
    let mut mbi = MBI { base: 0, alloc_base: 0, alloc_protect: 0, partition: 0, region: 0, state: 0, protect: 0, kind: 0 };
    // SAFETY: `slot` is an import slot of a loaded image; its protection is
    // changed for the one write and put back.
    unsafe {
        if VirtualQuery(slot as *const c_void, &mut mbi, size_of::<MBI>()) == 0 {
            return false;
        }
        let exec = mbi.protect & 0xF0 != 0;
        let mut old = 0u32;
        if VirtualProtect(slot as *mut c_void, 8, if exec { 0x40 } else { 0x04 }, &mut old) == 0 {
            return false;
        }
        (*(slot as *const AtomicUsize)).store(val, SeqCst);
        let mut ignored = 0u32;
        VirtualProtect(slot as *mut c_void, 8, old, &mut ignored);
    }
    true
}

fn user32ish(dll: &str) -> bool {
    let d = dll.to_ascii_lowercase();
    d == "user32.dll" || d.starts_with("ext-ms-win-ntuser") || d.starts_with("api-ms-win-ntuser")
}

/// Every import slot of `base` for the three calls: (slot, kind), from
/// both the import and the delay-load tables.
unsafe fn import_slots(base: usize) -> Vec<(usize, u32)> {
    let mut out = Vec::new();
    // SAFETY: `base` is a loaded image; its headers are read as the loader does.
    unsafe {
        if *(base as *const u16) != 0x5A4D {
            return out;
        }
        let nt = base + *((base + 0x3c) as *const u32) as usize;
        if *(nt as *const u32) != 0x4550 || *((nt + 24) as *const u16) != 0x20b {
            return out;
        }
        let dd = nt + 24 + 112;
        let want = |thunk: u64, dll: &str| -> Option<u32> {
            if thunk >> 63 != 0 {
                (dll.eq_ignore_ascii_case("user32.dll") && thunk & 0xffff == 2671).then_some(KIND_SHELLREG)
            } else {
                match cstr(base + (thunk & 0x7fff_ffff) as usize + 2).as_str() {
                    "RegisterHotKey" => Some(KIND_REG),
                    "UnregisterHotKey" => Some(KIND_UNREG),
                    _ => None,
                }
            }
        };
        let imp = *((dd + 8) as *const u32) as usize;
        if imp != 0 {
            let mut d = base + imp;
            loop {
                let oft = *(d as *const u32) as usize;
                let name = *((d + 12) as *const u32) as usize;
                let ft = *((d + 16) as *const u32) as usize;
                if name == 0 && ft == 0 {
                    break;
                }
                let dll = cstr(base + name);
                if user32ish(&dll) && oft != 0 {
                    let mut i = 0;
                    loop {
                        let t = *((base + oft + i * 8) as *const u64);
                        if t == 0 {
                            break;
                        }
                        if let Some(k) = want(t, &dll) {
                            out.push((base + ft + i * 8, k));
                        }
                        i += 1;
                    }
                }
                d += 20;
            }
        }
        let delay = *((dd + 13 * 8) as *const u32) as usize;
        if delay != 0 {
            let mut d = base + delay;
            loop {
                let attrs = *(d as *const u32);
                let name = *((d + 4) as *const u32) as usize;
                let iat = *((d + 12) as *const u32) as usize;
                let int = *((d + 16) as *const u32) as usize;
                if name == 0 {
                    break;
                }
                let dll = cstr(base + name);
                if attrs & 1 != 0 && user32ish(&dll) && int != 0 {
                    let mut i = 0;
                    loop {
                        let t = *((base + int + i * 8) as *const u64);
                        if t == 0 {
                            break;
                        }
                        if let Some(k) = want(t, &dll) {
                            out.push((base + iat + i * 8, k));
                        }
                        i += 1;
                    }
                }
                d += 32;
            }
        }
    }
    out
}

unsafe fn image_size(base: usize) -> usize {
    // SAFETY: `base` is a loaded image.
    unsafe {
        let nt = base + *((base + 0x3c) as *const u32) as usize;
        *((nt + 24 + 56) as *const u32) as usize
    }
}

/// Patches `base`'s slots, once. False when a slot couldn't be written.
unsafe fn patch_module(base: usize, name: &str) -> bool {
    let me = SELF.load(SeqCst) as usize;
    if base == me {
        return true;
    }
    let mut done = lock(&PATCHED);
    if done.contains(&base) {
        return true;
    }
    done.push(base);
    // SAFETY: a loaded image, held loaded by the loader lock or the notification.
    let slots = unsafe { import_slots(base) };
    if slots.is_empty() {
        return true;
    }
    // SAFETY: as above.
    let size = unsafe { image_size(base) };
    let me_size = SELF_SIZE.load(SeqCst);
    let mut all = true;
    for (slot, kind) in slots {
        // SAFETY: an import slot of a loaded image.
        let cur = unsafe { *(slot as *const usize) };
        if cur >= me && cur < me + me_size {
            continue;
        }
        // A delay-load slot not yet bound points at the module's own stub:
        // calls go to user32 directly instead.
        let stub = cur >= base && cur < base + size;
        let next = if stub { real_for(kind) } else { cur };
        let i = NSLOTS.fetch_add(1, SeqCst);
        let Some(s) = SLOTS.get(i) else {
            log(&format!("no slot left for {name} {}", kind_name(kind)));
            all = false;
            continue;
        };
        let hook = hook_for(kind, i);
        s.addr.store(slot, SeqCst);
        s.orig.store(cur, SeqCst);
        s.next.store(next, SeqCst);
        s.hook.store(hook, SeqCst);
        s.kind.store(kind, SeqCst);
        // SAFETY: as above.
        let ok = unsafe { write_slot(slot, hook) };
        s.active.store(ok, SeqCst);
        all &= ok;
        if let Some(sh) = shm() {
            if ok {
                sh.slots.fetch_add(1, SeqCst);
                if kind == KIND_SHELLREG {
                    sh.shell_slots.fetch_add(1, SeqCst);
                }
            }
        }
        log(&format!("patch {name} {}{} -> {}", kind_name(kind), if stub { " (delay stub)" } else { "" }, if ok { "ok" } else { "FAILED" }));
    }
    all
}

unsafe extern "system" fn on_dll(reason: u32, data: *const LdrData, _ctx: *mut c_void) {
    INFLIGHT.fetch_add(1, SeqCst);
    if reason == 1 && !data.is_null() {
        guard(|| {
            // SAFETY: the loader's own notification data, valid for the call.
            unsafe {
                let d = &*data;
                let n = &*d.base_name;
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(n.buf, (n.len / 2) as usize));
                if !patch_module(d.base, &name) {
                    NEVER_FREE.store(true, SeqCst);
                }
            }
        });
    }
    INFLIGHT.fetch_sub(1, SeqCst);
}

unsafe fn patch_all() -> bool {
    let mut mods = vec![0 as HMODULE; 1024];
    let mut need = 0u32;
    // SAFETY: the buffer's size is passed along.
    if unsafe { K32EnumProcessModules(GetCurrentProcess(), mods.as_mut_ptr(), (mods.len() * 8) as u32, &mut need) } == 0 {
        return false;
    }
    let n = (need as usize / 8).min(mods.len());
    let mut all = true;
    for &m in &mods[..n] {
        let mut b = [0u16; 260];
        // SAFETY: the buffer's size is passed along.
        let l = (unsafe { GetModuleFileNameW(m, b.as_mut_ptr(), 260) } as usize).min(260);
        let full = String::from_utf16_lossy(&b[..l]);
        let name = full.rsplit('\\').next().unwrap_or(&full).to_string();
        // SAFETY: a module of this process, held by the loader lock.
        all &= unsafe { patch_module(m as usize, &name) };
    }
    all
}

// ---------------------------------------------------------------- SC_TASKLIST

/// Whether the daemon's window is there and its message loop ran lately.
fn alive(target: HWND) -> bool {
    // SAFETY: plain window queries; a gone window gives 0.
    unsafe {
        if target == 0 || IsWindow(target) == 0 {
            return false;
        }
        let beat = GetPropW(target, PUMP_W.as_ptr()) as u64;
        beat != 0 && tick().saturating_sub(beat) <= STALE_MS
    }
}

/// On the shell window's and the taskbar's threads: Win alone and Ctrl+Esc,
/// their hotkeys gone, arrive as a posted `SC_TASKLIST`. Taken, it's told
/// to Project Night Sky's window and becomes `WM_NULL`. Nothing here allocates.
unsafe extern "system" fn watch(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    INFLIGHT.fetch_add(1, SeqCst);
    if code == 0 && w == PM_REMOVE && l != 0 {
        // SAFETY: for HC_ACTION, `l` points at the message being taken.
        let m = unsafe { &mut *(l as *mut MSG) };
        if m.message == WM_SYSCOMMAND && (m.wParam & 0xFFF0) == SC_TASKLIST {
            guard(|| on_tasklist(m));
        }
    }
    // SAFETY: passes the message on.
    let r = unsafe { CallNextHookEx(0, code, w, l) };
    INFLIGHT.fetch_sub(1, SeqCst);
    r
}

fn on_tasklist(m: &mut MSG) {
    let Some(s) = shm() else { return };
    s.tasklist_seen.fetch_add(1, SeqCst);
    s.last_tasklist.store(tick(), SeqCst);
    if s.applied.load(SeqCst) & WANT_START == 0 || s.mode.load(SeqCst) != MODE_TAKE {
        return;
    }
    let target = TARGET.load(SeqCst);
    // SAFETY: posts to a window that may be gone, which only fails.
    if alive(target) && unsafe { PostMessageW(target, START_MESSAGE, FROM_SHELL, m.time as LPARAM) } != 0 {
        m.message = WM_NULL;
        s.tasklist_taken.fetch_add(1, SeqCst);
    } else {
        // Project Night Sky's window is gone or stuck: Windows' Start opens instead.
        s.tasklist_stale.fetch_add(1, SeqCst);
    }
}

/// Puts the watch on the shell window's and the taskbar's threads, where
/// it isn't yet: either may come later than the DLL.
fn watch_threads() {
    let me = SELF.load(SeqCst);
    let mut watching = lock(&WATCH);
    // SAFETY: no arguments.
    let shell = unsafe { GetShellWindow() };
    for t in [tid_of(shell), tid_of(TRAY.load(SeqCst))] {
        if t == 0 || watching.iter().any(|w| w.1 == t) {
            continue;
        }
        // SAFETY: a hook on a thread of this process, with this module's procedure.
        let h = unsafe { SetWindowsHookExW(WH_GETMESSAGE, watch, me, t) };
        log(&format!("SC_TASKLIST watch on t{t}: {}", if h != 0 { "on" } else { "FAILED" }));
        if h != 0 {
            watching.push((h, t));
        }
    }
    if let Some(s) = shm() {
        s.watched.store(watching.len() as u32, SeqCst);
    }
}

// ---------------------------------------------------------------- jobs on a thread

fn run_job(job: usize, by_apc: bool) {
    let Some(j) = JOBS.get(job) else { return };
    // SAFETY: no arguments.
    if j.tid.load(SeqCst) != unsafe { GetCurrentThreadId() } || j.state.compare_exchange(JOB_QUEUED, JOB_RUNNING, SeqCst, SeqCst).is_err() {
        return;
    }
    let how = if by_apc { "APC" } else { "message hook" };
    let groups = j.groups.load(SeqCst);
    if j.action.load(SeqCst) == DO_REMOVE {
        remove(groups, how);
    } else {
        restore(groups, how);
    }
    j.state.store(JOB_DONE, SeqCst);
}

unsafe extern "system" fn apc_job(job: usize) {
    INFLIGHT.fetch_add(1, SeqCst);
    guard(|| run_job(job, true));
    if let Some(j) = JOBS.get(job) {
        j.apc.store(false, SeqCst);
    }
    INFLIGHT.fetch_sub(1, SeqCst);
}

unsafe extern "system" fn job_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    INFLIGHT.fetch_add(1, SeqCst);
    if code == 0 && w == PM_REMOVE && l != 0 {
        // SAFETY: for HC_ACTION, `l` points at the message being taken.
        let m = unsafe { &mut *(l as *mut MSG) };
        let run = RUN_MSG.load(SeqCst);
        if run != 0 && m.message == run && m.hwnd == 0 {
            let job = m.wParam;
            m.message = WM_NULL;
            guard(|| run_job(job, false));
        }
    }
    // SAFETY: passes the message on.
    let r = unsafe { CallNextHookEx(0, code, w, l) };
    INFLIGHT.fetch_sub(1, SeqCst);
    r
}

/// Runs `action` for `groups` on thread `tid`: by APC first when `apc`,
/// else (or when the APC hasn't run in 1.5 s) by a one-off message hook.
fn on_thread(tid: u32, action: u32, groups: u32, apc: bool) -> bool {
    let Some((job, j)) = JOBS.iter().enumerate().find(|(_, j)| {
        !j.apc.load(SeqCst) && [JOB_FREE, JOB_DONE, JOB_CANCELLED].into_iter().any(|was| j.state.compare_exchange(was, JOB_CLAIMED, SeqCst, SeqCst).is_ok())
    }) else {
        log("no job slot left");
        return false;
    };
    j.tid.store(tid, SeqCst);
    j.action.store(action, SeqCst);
    j.groups.store(groups, SeqCst);
    j.state.store(JOB_QUEUED, SeqCst);
    let wait = |ms: u32| -> bool {
        for _ in 0..ms / 10 {
            if j.state.load(SeqCst) == JOB_DONE {
                return true;
            }
            // SAFETY: no arguments.
            unsafe { Sleep(10) };
        }
        j.state.load(SeqCst) == JOB_DONE
    };
    if apc {
        // SAFETY: THREAD_SET_CONTEXT on a thread of this process.
        let h = unsafe { OpenThread(0x10, 0, tid) };
        if h != 0 {
            j.apc.store(true, SeqCst);
            // SAFETY: the APC procedure lives as long as the DLL, which stays
            // loaded while `apc` is set.
            let queued = unsafe { QueueUserAPC(apc_job, h, job) };
            unsafe { CloseHandle(h) };
            if queued == 0 {
                j.apc.store(false, SeqCst);
            } else if wait(1500) {
                return true;
            } else {
                log(&format!("the APC on t{tid} hasn't run in 1.5 s: a message hook instead"));
            }
        }
    }
    // SAFETY: a hook on a thread of this process, with this module's procedure.
    let hook = unsafe { SetWindowsHookExW(WH_GETMESSAGE, job_hook, SELF.load(SeqCst), tid) };
    if hook == 0 {
        log(&format!("no job hook on t{tid} (error {})", unsafe { GetLastError() }));
        let _ = j.state.compare_exchange(JOB_QUEUED, JOB_CANCELLED, SeqCst, SeqCst);
        return false;
    }
    // SAFETY: a thread message with no pointers.
    unsafe { PostThreadMessageW(tid, RUN_MSG.load(SeqCst), job, 0) };
    let ok = wait(2000);
    // SAFETY: our own hook.
    unsafe { UnhookWindowsHookEx(hook) };
    if !ok {
        let _ = j.state.compare_exchange(JOB_QUEUED, JOB_CANCELLED, SeqCst, SeqCst);
        log(&format!("a job on t{tid} didn't run"));
    }
    ok
}

/// The thread that owns twinui's shell hotkeys.
fn immersive_tid() -> u32 {
    tid_of(find_own("ApplicationManager_ImmersiveShellWindow"))
}

/// Takes away the known hotkeys of `groups` registered by this thread.
fn remove(groups: u32, how: &str) {
    // SAFETY: no arguments.
    let tid = unsafe { GetCurrentThreadId() };
    let tray = TRAY.load(SeqCst);
    let unregister = REAL_UNREG.load(SeqCst);
    if unregister == 0 {
        return;
    }
    // SAFETY: user32's own UnregisterHotKey.
    let unregister = unsafe { std::mem::transmute::<usize, UnregFn>(unregister) };
    for (known, k) in KNOWN.iter().enumerate() {
        if k.group & groups == 0 {
            continue;
        }
        // SystemTray's window, or with none, the taskbar's thread, to say so.
        let (hwnd, owner) = match k.by {
            BY_TRAY => (tray, tid_of(tray)),
            BY_SYSTRAY => match systray(tray) {
                0 => (0, tid_of(tray)),
                w => (w, tid_of(w)),
            },
            _ => (0, immersive_tid()),
        };
        if owner != tid {
            continue;
        }
        // Refused before it was made: there's nothing to take away.
        if lock(&HELD).iter().any(|h| h.known == known && h.tid == tid) {
            continue;
        }
        let id = id_of(k, find_atom);
        let (Some(id), false) = (id, k.by == BY_SYSTRAY && hwnd == 0) else {
            note(known, NOTE_MISSING, id.unwrap_or(0));
            log(&format!("remove ({how}) {} -> not there: {}", combo(known), if hwnd == 0 { "no SystemTray window in the taskbar" } else { "no atom for its id" }));
            continue;
        };
        if !k.atom.is_empty() {
            log(&format!("{} is atom {} {id} on {hwnd:#x}", combo(known), k.atom));
        }
        // SAFETY: as explorer would call it, on the owning thread.
        let r = unsafe { unregister(hwnd, id) };
        let err = unsafe { GetLastError() };
        if r != 0 {
            // twinui's go to SearchHost's "Search" window; 0 when it's not there,
            // as twinui itself first registers them.
            let target = if k.by == BY_SHELL {
                let (c, t) = (wide("Windows.UI.Core.CoreWindow"), wide("Search"));
                // SAFETY: a plain window query.
                unsafe { FindWindowW(c.as_ptr(), t.as_ptr()) }
            } else {
                0
            };
            hold(Held { known, tid, hwnd, id, mods: k.mods, vk: k.vk, target, removed: true });
            note(known, NOTE_REMOVED, id);
        } else if k.by != BY_SHELL && remake(known, tid, hwnd, id, unregister) {
            log(&format!("remove ({how}) {} id {id} -> not there (error {err}), and free: made for explorer and taken", combo(known)));
            continue;
        } else {
            note(known, NOTE_MISSING, id);
        }
        log(&format!("remove ({how}) {} id {id} -> {}", combo(known), if r != 0 { "removed".to_string() } else { format!("not there (error {err})") }));
    }
}

/// A taskbar hotkey explorer should hold and doesn't, with its keys free:
/// a new explorer that registered it while Project Night Sky's own was still in place
/// (the old explorer had just gone) lost it with 1409, and only an explorer
/// restart would make it again. It's made here as explorer makes it, on the
/// taskbar's thread (SystemTray's on its window, with its atom's id), and
/// taken away at once, so detach puts it back as it does any removed one.
/// Keys still held by something (explorer under an id of a newer build, or
/// another program) can't be made, and stay missing.
fn remake(known: usize, tid: u32, hwnd: HWND, id: i32, unregister: UnregFn) -> bool {
    let Some(k) = KNOWN.get(known) else { return false };
    let reg = REAL_REG.load(SeqCst);
    if reg == 0 || hwnd == 0 {
        return false;
    }
    // SAFETY: user32's own RegisterHotKey, called as explorer calls it, on
    // the thread that owns `hwnd`.
    let made = unsafe { std::mem::transmute::<usize, RegFn>(reg)(hwnd, id, k.mods, k.vk) } != 0;
    // SAFETY: as above; the one just made.
    if !made || unsafe { unregister(hwnd, id) } == 0 {
        return false;
    }
    hold(Held { known, tid, hwnd, id, mods: k.mods, vk: k.vk, target: 0, removed: true });
    note(known, NOTE_REMOVED | NOTE_REMADE, id);
    true
}

/// Makes again, as they were, the held hotkeys of `groups` on this thread.
fn restore(groups: u32, how: &str) {
    // SAFETY: no arguments.
    let tid = unsafe { GetCurrentThreadId() };
    let mine: Vec<Held> = {
        let mut held = lock(&HELD);
        let mine = held.iter().copied().filter(|h| h.tid == tid && KNOWN.get(h.known).is_some_and(|k| k.group & groups != 0)).collect();
        held.retain(|h| !(h.tid == tid && KNOWN.get(h.known).is_some_and(|k| k.group & groups != 0)));
        mine
    };
    for h in mine {
        let (shell, reg) = (REAL_SHELL_REG.load(SeqCst), REAL_REG.load(SeqCst));
        let by = KNOWN.get(h.known).map_or(0, |k| k.by);
        // SAFETY: a plain window query.
        if by == BY_SYSTRAY && unsafe { IsWindow(h.hwnd) } == 0 {
            // Its hotkeys went with the window: as without Project Night Sky.
            log(&format!("restore ({how}) {} id {}: its window {:#x} is gone, and its hotkey with it", combo(h.known), h.id, h.hwnd));
            continue;
        }
        // SAFETY: user32's own functions, called as explorer called them.
        let r = unsafe {
            match by {
                BY_SHELL if shell != 0 => std::mem::transmute::<usize, ShellRegFn>(shell)(h.hwnd, h.id, h.mods, h.vk, h.target),
                BY_TRAY | BY_SYSTRAY if reg != 0 => std::mem::transmute::<usize, RegFn>(reg)(h.hwnd, h.id, h.mods, h.vk),
                _ => 0,
            }
        };
        let err = unsafe { GetLastError() };
        note(h.known, if r != 0 { NOTE_RESTORED } else { NOTE_RESTORE_FAILED }, h.id);
        log(&format!(
            "restore ({how}) {} id {} mods {:#x} target {:#x} [{}] -> {}",
            combo(h.known),
            h.id,
            h.mods,
            h.target,
            if h.removed { "was removed" } else { "was refused" },
            if r != 0 { "ok".to_string() } else { format!("FAILED (error {err})") }
        ));
    }
}

/// Puts in place what the daemon asks for now: the groups it wants, all
/// of them taking, only Start's passing.
fn reconcile(s: &Shared) {
    let generation = s.generation.load(SeqCst);
    let want = s.want.load(SeqCst) & GROUPS;
    let effective = if s.mode.load(SeqCst) == MODE_TAKE { want } else { want & WANT_START };
    let applied = s.applied.load(SeqCst);
    let (add, gone) = (effective & !applied, applied & !effective);
    if gone != 0 {
        // Refusing stops first, then what was taken goes back.
        s.applied.fetch_and(!gone, SeqCst);
        let mut tids: Vec<u32> = lock(&HELD).iter().filter(|h| KNOWN.get(h.known).is_some_and(|k| k.group & gone != 0)).map(|h| h.tid).collect();
        tids.sort_unstable();
        tids.dedup();
        for t in tids {
            on_thread(t, DO_RESTORE, gone, false);
        }
    }
    if add != 0 {
        // Refusing starts first, so nothing slips in before the removal.
        s.applied.fetch_or(add, SeqCst);
        let shell_groups = groups_by(BY_SHELL);
        let imm = immersive_tid();
        if add & shell_groups != 0 && imm != 0 {
            on_thread(imm, DO_REMOVE, add & shell_groups, true);
        }
        // SystemTray's go to its window's thread: the taskbar's, as found,
        // or the taskbar's anyway when there's no window, to note it missing.
        let tray = TRAY.load(SeqCst);
        let tray_tid = tid_of(tray);
        let systray_tid = match tid_of(systray(tray)) {
            0 => tray_tid,
            t => t,
        };
        let rest = add & !shell_groups;
        let (on_tray, on_systray) = if systray_tid == tray_tid { (rest, 0) } else { (rest & !groups_by(BY_SYSTRAY), rest & groups_by(BY_SYSTRAY)) };
        if on_tray != 0 && tray_tid != 0 {
            on_thread(tray_tid, DO_REMOVE, on_tray, false);
        }
        if on_systray != 0 {
            on_thread(systray_tid, DO_REMOVE, on_systray, false);
        }
    }
    s.done.store(generation, SeqCst);
}

// ---------------------------------------------------------------- attach / detach

/// The daemon's `WH_GETMESSAGE` hook on the taskbar's thread: the DLL is in
/// explorer once this runs. It acts on [`ATTACH_MESSAGE`] alone.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn nightsky_shell_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == 0 && w == PM_REMOVE && l != 0 {
        guard(|| {
            // SAFETY: for HC_ACTION, `l` points at the message being taken.
            let m = unsafe { &mut *(l as *mut MSG) };
            let attach = ATTACH_MSG.load(SeqCst);
            let attach = if attach != 0 {
                attach
            } else {
                // SAFETY: a 0-ended name.
                let id = unsafe { RegisterWindowMessageW(wide(ATTACH_MESSAGE).as_ptr()) };
                ATTACH_MSG.store(id, SeqCst);
                id
            };
            if m.hwnd == 0 && m.message == attach && m.lParam == MAGIC as LPARAM {
                m.message = WM_NULL;
                if !INIT.swap(true, SeqCst) {
                    // SAFETY: once per load.
                    unsafe { init(m.wParam as u32) };
                }
            }
        });
    }
    // SAFETY: passes the message on.
    unsafe { CallNextHookEx(0, code, w, l) }
}

/// On the taskbar's thread: maps what the daemon shares, pins the DLL and
/// starts the watchdog, which does everything else off this thread.
unsafe fn init(pid: u32) {
    let name = wide(&mapping_name(pid));
    // SAFETY: plain kernel calls; every result is checked.
    unsafe {
        let h = OpenFileMappingW(FILE_MAP_RW, 0, name.as_ptr());
        if h == 0 {
            return;
        }
        let p = MapViewOfFile(h, FILE_MAP_RW, 0, 0, size_of::<Shared>()) as *mut Shared;
        if p.is_null() {
            CloseHandle(h);
            return;
        }
        let s = &*p;
        if s.magic != MAGIC || s.daemon_pid != pid || s.layout != LAYOUT {
            if s.magic == MAGIC {
                s.error.store(ERR_LAYOUT, SeqCst);
                s.state.store(ST_FAILED, SeqCst);
            }
            UnmapViewOfFile(p as *const c_void);
            CloseHandle(h);
            return;
        }
        s.state.store(ST_ATTACHING, SeqCst);
        let path: Vec<u16> = s.log_path.iter().copied().take_while(|&c| c != 0).collect();
        if !path.is_empty() {
            use std::os::windows::ffi::OsStringExt;
            *lock(&LOG) = Some(std::ffi::OsString::from_wide(&path).into());
        }
        // Pinned: the daemon unhooks as soon as the DLL is in.
        let mut me: HMODULE = 0;
        GetModuleHandleExW(4, nightsky_shell_hook as *const () as *const u16, &mut me);
        SELF.store(me, SeqCst);
        SELF_SIZE.store(image_size(me as usize), SeqCst);
        TARGET.store(s.target as HWND, SeqCst);
        SHM.store(p, SeqCst);
        SHM_HANDLE.store(h, SeqCst);
        let mut tid = 0u32;
        let th = CreateThread(std::ptr::null(), 0, watchdog, std::ptr::null_mut(), 0, &mut tid);
        if th == 0 {
            s.error.store(ERR_THREAD, SeqCst);
            s.state.store(ST_FAILED, SeqCst);
            SHM.store(std::ptr::null_mut(), SeqCst);
            UnmapViewOfFile(p as *const c_void);
            CloseHandle(h);
            // Still loaded by the daemon's hook, so this doesn't unload it.
            FreeLibrary(me);
            return;
        }
        CloseHandle(th);
    }
}

/// Stops attaching: `error` is said, everything undone, and the DLL goes.
fn fail(s: &Shared, error: u32, code: u32) -> ! {
    s.error.store(error, SeqCst);
    s.error_code.store(code, SeqCst);
    log(&format!("not attaching: {} (error {code})", error_name(error)));
    guard(detach);
    s.state.store(ST_FAILED, SeqCst);
    // SAFETY: on the watchdog thread, the last thing it does.
    unsafe { finish(&[]) }
}

unsafe extern "system" fn watchdog(_: *mut c_void) -> u32 {
    let Some(s) = shm() else { return 0 };
    log(&format!("attaching for Project Night Sky (pid {}), explorer pid {}", s.daemon_pid, unsafe { GetCurrentProcessId() }));
    // SAFETY: plain kernel and window calls; every result is checked.
    unsafe {
        s.explorer_pid.store(GetCurrentProcessId(), SeqCst);
        let mut b = [0u16; 260];
        let l = (GetModuleFileNameW(0, b.as_mut_ptr(), 260) as usize).min(260);
        let exe = String::from_utf16_lossy(&b[..l]).to_ascii_lowercase();
        let tray = find_own("Shell_TrayWnd");
        if !exe.ends_with("\\explorer.exe") || tray == 0 {
            fail(s, ERR_NOT_EXPLORER, 0);
        }
        TRAY.store(tray, SeqCst);
        let owner = CreateMutexW(std::ptr::null(), 0, wide(OWNER_MUTEX).as_ptr());
        let busy = GetLastError() == ERROR_ALREADY_EXISTS;
        if owner == 0 || busy {
            if owner != 0 {
                CloseHandle(owner);
            }
            fail(s, ERR_BUSY, 0);
        }
        OWNER.store(owner, SeqCst);
        let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
        REAL_SHELL_REG.store(GetProcAddress(user32, 2671usize as *const u8), SeqCst);
        REAL_REG.store(GetProcAddress(user32, c"RegisterHotKey".as_ptr().cast()), SeqCst);
        REAL_UNREG.store(GetProcAddress(user32, c"UnregisterHotKey".as_ptr().cast()), SeqCst);
        if REAL_SHELL_REG.load(SeqCst) == 0 || REAL_REG.load(SeqCst) == 0 || REAL_UNREG.load(SeqCst) == 0 {
            fail(s, ERR_NO_2671, 0);
        }
        RUN_MSG.store(RegisterWindowMessageW(wide(RUN_MESSAGE).as_ptr()), SeqCst);
        let daemon = OpenProcess(SYNCHRONIZE, 0, s.daemon_pid);
        let wake = OpenEventW(SYNCHRONIZE, 0, wide(&wake_name(s.daemon_pid)).as_ptr());
        if daemon == 0 || wake == 0 {
            let code = GetLastError();
            for h in [daemon, wake] {
                if h != 0 {
                    CloseHandle(h);
                }
            }
            fail(s, ERR_DAEMON, code);
        }
        let handles = [daemon, wake];

        // Imports first, under the loader lock (the load notification runs
        // under it too, so the locks are always taken in that order).
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        let lock_fn = GetProcAddress(ntdll, c"LdrLockLoaderLock".as_ptr().cast());
        let unlock_fn = GetProcAddress(ntdll, c"LdrUnlockLoaderLock".as_ptr().cast());
        let notify = GetProcAddress(ntdll, c"LdrRegisterDllNotification".as_ptr().cast());
        let mut cookie = 0usize;
        let locked = lock_fn != 0 && unlock_fn != 0 && std::mem::transmute::<usize, unsafe extern "system" fn(u32, *mut u32, *mut usize) -> i32>(lock_fn)(0, std::ptr::null_mut(), &mut cookie) >= 0;
        let patched = guard(|| patch_all());
        if notify != 0 {
            let mut ldr = 0usize;
            if std::mem::transmute::<usize, unsafe extern "system" fn(u32, LdrCallback, *mut c_void, *mut usize) -> i32>(notify)(0, on_dll, std::ptr::null_mut(), &mut ldr) >= 0 {
                LDR_COOKIE.store(ldr, SeqCst);
            }
        }
        if locked {
            std::mem::transmute::<usize, unsafe extern "system" fn(u32, usize) -> i32>(unlock_fn)(0, cookie);
        }
        if !patched {
            finish_handles(&handles);
            fail(s, ERR_PATCH, 0);
        }
        // twinui loaded with no #2671 import: this Windows takes Start some
        // other way. Not loaded yet (explorer starting), it's patched as it loads.
        if GetModuleHandleW(wide("twinui.dll").as_ptr()) != 0 && s.shell_slots.load(SeqCst) == 0 {
            finish_handles(&handles);
            fail(s, ERR_NO_IMPORT, 0);
        }
        watch_threads();
        guard(|| reconcile(s));
        s.state.store(ST_ATTACHED, SeqCst);
        log(&format!("attached: {} import slots ({} ShellRegisterHotKey), watching {} threads", s.slots.load(SeqCst), s.shell_slots.load(SeqCst), s.watched.load(SeqCst)));

        let why = loop {
            let w = WaitForMultipleObjects(2, handles.as_ptr(), 0, 500);
            if w == WAIT_OBJECT_0 {
                break "Project Night Sky's process ended";
            }
            if s.want.load(SeqCst) & WANT_DETACH != 0 {
                break "Project Night Sky asked";
            }
            if w > WAIT_OBJECT_0 + 1 && w != 0x102 {
                break "the wait failed";
            }
            if s.generation.load(SeqCst) != s.done.load(SeqCst) {
                guard(|| reconcile(s));
            }
            guard(watch_threads);
        };
        log(&format!("detaching: {why}"));
        guard(detach);
        finish(&handles)
    }
}

fn finish_handles(handles: &[HANDLE]) {
    for &h in handles {
        // SAFETY: handles this thread opened.
        unsafe { CloseHandle(h) };
    }
}

/// Undoes everything: refusing stops, the watch goes, the imports are put
/// back, and every held hotkey is made again on its own thread.
fn detach() {
    let Some(s) = shm() else { return };
    s.state.store(ST_DETACHING, SeqCst);
    s.applied.store(0, SeqCst);
    for j in &JOBS {
        let _ = j.state.compare_exchange(JOB_QUEUED, JOB_CANCELLED, SeqCst, SeqCst);
    }
    for (h, t) in lock(&WATCH).drain(..) {
        // SAFETY: our own hook.
        let r = unsafe { UnhookWindowsHookEx(h) };
        log(&format!("watch off t{t}: {r}"));
    }
    s.watched.store(0, SeqCst);
    let cookie = LDR_COOKIE.swap(0, SeqCst);
    if cookie != 0 {
        // SAFETY: ntdll's own call, with the cookie it gave.
        unsafe {
            let unreg = GetProcAddress(GetModuleHandleW(wide("ntdll.dll").as_ptr()), c"LdrUnregisterDllNotification".as_ptr().cast());
            if unreg != 0 {
                std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> i32>(unreg)(cookie);
            }
        }
    }
    let n = NSLOTS.load(SeqCst).min(NSLOT);
    let mut put_back = 0;
    for slot in &SLOTS[..n] {
        if !slot.active.load(SeqCst) {
            continue;
        }
        let addr = slot.addr.load(SeqCst);
        // SAFETY: a slot this DLL patched, in an image still loaded (a
        // module unloading takes its slots with it, and never calls them).
        let cur = unsafe { *(addr as *const usize) };
        if cur == slot.hook.load(SeqCst) {
            // SAFETY: as above.
            let ok = unsafe { write_slot(addr, slot.orig.load(SeqCst)) };
            slot.active.store(!ok, SeqCst);
            put_back += ok as u32;
            if !ok {
                NEVER_FREE.store(true, SeqCst);
            }
        } else {
            // Another tool hooked over ours: it may call in, so the DLL stays.
            log(&format!("slot {addr:#x} changed by someone else; the DLL stays loaded"));
            NEVER_FREE.store(true, SeqCst);
        }
    }
    log(&format!("{put_back} import slots put back"));
    let mut tids: Vec<u32> = lock(&HELD).iter().map(|h| h.tid).collect();
    tids.sort_unstable();
    tids.dedup();
    for t in tids {
        if !on_thread(t, DO_RESTORE, GROUPS, false) {
            // The thread is gone (explorer is closing): nothing to put back.
            lock(&HELD).retain(|h| h.tid != t);
        }
    }
    for _ in 0..200 {
        if INFLIGHT.load(SeqCst) == 0 {
            break;
        }
        // SAFETY: no arguments.
        unsafe { Sleep(10) };
    }
    // SAFETY: no arguments.
    unsafe { Sleep(GRACE_MS) };
}

/// Closes all the DLL opened and unloads it; or, if something may still
/// call in, stays loaded with nothing done.
unsafe fn finish(handles: &[HANDLE]) -> ! {
    finish_handles(handles);
    let leaked = NEVER_FREE.load(SeqCst) || JOBS.iter().any(|j| j.apc.load(SeqCst)) || INFLIGHT.load(SeqCst) != 0;
    // SAFETY: handles and the view this DLL opened; nothing reads them after.
    unsafe {
        let owner = OWNER.swap(0, SeqCst);
        if owner != 0 {
            CloseHandle(owner);
        }
        if let Some(s) = shm() {
            if s.state.load(SeqCst) != ST_FAILED {
                s.state.store(if leaked { ST_LEAKED } else { ST_DETACHED }, SeqCst);
            }
        }
        let p = SHM.swap(std::ptr::null_mut(), SeqCst);
        if !p.is_null() {
            UnmapViewOfFile(p as *const c_void);
        }
        CloseHandle(SHM_HANDLE.swap(0, SeqCst));
        if leaked {
            log("done; staying loaded, as something may still call in");
            ExitThread(0)
        }
        log("done; unloading");
        // Should the module stay mapped a moment (the daemon's hook still
        // holds it), a new attach finds it as new.
        NSLOTS.store(0, SeqCst);
        lock(&PATCHED).clear();
        lock(&HELD).clear();
        INIT.store(false, SeqCst);
        FreeLibraryAndExitThread(SELF.load(SeqCst), 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pump_name_is_spelled_without_allocating() {
        assert_eq!(String::from_utf16_lossy(&PUMP_W[..PUMPING.len()]), PUMPING);
        assert_eq!(PUMP_W[PUMPING.len()], 0);
    }

    #[test]
    fn the_systray_class_is_spelled_without_allocating() {
        assert_eq!(String::from_utf16_lossy(&SYSTRAY_W[..SYSTRAY_CLASS.len()]), SYSTRAY_CLASS);
        assert_eq!(SYSTRAY_W[SYSTRAY_CLASS.len()], 0);
        assert_eq!(SYSTRAY_W.len(), SYSTRAY_CLASS.len() + 1);
    }

    #[test]
    fn groups_go_by_their_caller() {
        assert_eq!(groups_by(BY_SHELL), WANT_START);
        assert_eq!(groups_by(BY_TRAY), WANT_SEARCH | WANT_NUMBERS);
        assert_eq!(groups_by(BY_SYSTRAY), WANT_NOTIFY);
    }

    fn held(known: usize, hwnd: HWND, id: i32) -> Held {
        Held { known, tid: 7, hwnd, id, mods: KNOWN[known].mods, vk: KNOWN[known].vk, target: 0, removed: false }
    }

    #[test]
    fn a_newer_systray_window_replaces_the_old_ones_hotkey() {
        // The same registration again: the newest arguments are kept.
        assert!(replaces(&held(2, 0x10, 507), &held(2, 0x10, 507)));
        // The taskbar's are kept per window and id.
        assert!(!replaces(&held(2, 0x20, 507), &held(2, 0x10, 507)));
        assert!(!replaces(&held(3, 0x10, 517), &held(2, 0x10, 507)));
        // SystemTray made its window again: only the new one goes back.
        assert!(replaces(&held(23, 0x30, 49270), &held(23, 0x20, 49270)));
        assert!(replaces(&held(23, 0x30, 49271), &held(23, 0x20, 49270)));
        assert!(!replaces(&held(23, 0x30, 49270), &held(2, 0x30, 507)));
    }

    #[test]
    fn user32_and_its_api_sets_are_patched() {
        assert!(user32ish("USER32.dll"));
        assert!(user32ish("ext-ms-win-ntuser-window-l1-1-0.dll"));
        assert!(!user32ish("kernel32.dll"));
    }
}
