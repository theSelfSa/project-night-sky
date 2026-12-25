//! Glass's inside layer: Project Night Sky's hook DLL, loaded only into an app you
//! picked, and only after Project Night Sky's hard rules said yes.
//!
//! Project Night Sky sets a per-thread `WH_GETMESSAGE` hook on the window's thread,
//! which loads this DLL there. On Project Night Sky's attach message it pins itself,
//! maps what Project Night Sky shares and starts a worker thread; Project Night Sky takes its hook
//! out at once. The worker hooks a few exported functions with MinHook
//! (which patches with the app's other threads suspended) and then waits for
//! the kill switch, Project Night Sky asking, Project Night Sky going, or an anti-cheat module
//! loading. Leaving: hooks out, calls drained, `FreeLibraryAndExitThread`;
//! if calls never drain, it stays loaded with its hooks out.
//!
//! Every entry from the app is wrapped in `catch_unwind`: a panic falls back
//! to the app's own call. Built with `--profile shell`, where panics unwind.
//!
//! The recipes, written for Project Night Sky from what they should do, apply only to
//! the windows Project Night Sky lists in [`Shared::roots`]:
//! - backgrounds: a classic background fill is cleared to glass, and other
//!   plain fills are drawn opaque (GDI leaves alpha 0, which shows as light
//!   added onto the glass);
//! - text: drawn into a 32-bit DIB, its coverage made alpha, blended back in
//!   its colour, so it's solid on glass. The DIB is kept per thread;
//! - themed parts (buttons, tabs, panes): drawn into the DIB and blended
//!   back 60% opaque;
//! - dark: Windows' classic colours, as `GetSysColor` and `GetSysColorBrush`
//!   give them, dark for this app;
//! - keeping: the app's own changes to its backdrop, dark title and frame
//!   are kept off its glassed windows, so Project Night Sky's backdrop stays.
//!
//! Only exported functions are hooked: `gdi32!ExtTextOutW`, `user32!FillRect`,
//! `user32!GetSysColor`, `user32!GetSysColorBrush`,
//! `uxtheme!DrawThemeBackground`, `dwmapi!DwmSetWindowAttribute` and
//! `dwmapi!DwmExtendFrameIntoClientArea`. An anti-cheat module loading later
//! is heard through `ntdll!LdrRegisterDllNotification`.
#![allow(non_snake_case, non_camel_case_types, clippy::missing_safety_doc, clippy::upper_case_acronyms)]

mod shared;

use shared::*;
use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, AtomicU32, AtomicUsize};

type HANDLE = *mut c_void;
type HWND = isize;
type HDC = isize;
type HBRUSH = isize;
type HMODULE = isize;
type BOOL = i32;
type HRESULT = i32;
type LPARAM = isize;
type WPARAM = usize;
type LRESULT = isize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[repr(C)]
#[derive(Default)]
struct SIZE {
    cx: i32,
    cy: i32,
}
#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wParam: WPARAM,
    lParam: LPARAM,
    time: u32,
    pt: [i32; 2],
}
#[repr(C)]
#[derive(Default)]
struct BITMAPINFOHEADER {
    biSize: u32,
    biWidth: i32,
    biHeight: i32,
    biPlanes: u16,
    biBitCount: u16,
    biCompression: u32,
    biSizeImage: u32,
    biXPelsPerMeter: i32,
    biYPelsPerMeter: i32,
    biClrUsed: u32,
    biClrImportant: u32,
}
#[repr(C)]
struct BLENDFUNCTION {
    op: u8,
    flags: u8,
    alpha: u8,
    format: u8,
}
#[repr(C)]
#[derive(Default)]
struct LOGBRUSH {
    style: u32,
    color: u32,
    hatch: usize,
}
#[repr(C)]
struct MARGINS {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}
#[repr(C)]
struct UNICODE_STRING {
    length: u16,
    max: u16,
    buffer: *const u16,
}
#[repr(C)]
struct DLL_LOADED {
    flags: u32,
    full: *const UNICODE_STRING,
    base: *const UNICODE_STRING,
    at: *mut c_void,
    size: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> HMODULE;
    fn GetModuleHandleExW(flags: u32, name: *const u16, out: *mut HMODULE) -> BOOL;
    fn LoadLibraryW(name: *const u16) -> HMODULE;
    fn GetProcAddress(m: HMODULE, name: *const u8) -> *mut c_void;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn CreateThread(attr: *const c_void, stack: usize, f: unsafe extern "system" fn(*mut c_void) -> u32, p: *mut c_void, flags: u32, tid: *mut u32) -> HANDLE;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn FreeLibraryAndExitThread(m: HMODULE, code: u32) -> !;
    fn ExitThread(code: u32) -> !;
    fn WaitForMultipleObjects(n: u32, h: *const HANDLE, all: BOOL, ms: u32) -> u32;
    fn CreateEventW(attr: *const c_void, manual: BOOL, initial: BOOL, name: *const u16) -> HANDLE;
    fn OpenEventW(access: u32, inherit: BOOL, name: *const u16) -> HANDLE;
    fn SetEvent(h: HANDLE) -> BOOL;
    fn OpenProcess(access: u32, inherit: BOOL, pid: u32) -> HANDLE;
    fn OpenFileMappingW(access: u32, inherit: BOOL, name: *const u16) -> HANDLE;
    fn MapViewOfFile(h: HANDLE, access: u32, hi: u32, lo: u32, n: usize) -> *mut c_void;
    fn UnmapViewOfFile(p: *const c_void) -> BOOL;
    fn Sleep(ms: u32);
    fn QueryPerformanceCounter(v: *mut i64) -> BOOL;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn CallNextHookEx(h: isize, code: i32, w: WPARAM, l: LPARAM) -> LRESULT;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn WindowFromDC(dc: HDC) -> HWND;
    fn GetAncestor(h: HWND, flags: u32) -> HWND;
    fn GetClassLongPtrW(h: HWND, index: i32) -> usize;
    fn IsWindow(h: HWND) -> BOOL;
    fn RedrawWindow(h: HWND, r: *const RECT, rgn: isize, flags: u32) -> BOOL;
    fn GetClientRect(h: HWND, r: *mut RECT) -> BOOL;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(dc: HDC) -> HDC;
    fn DeleteDC(dc: HDC) -> BOOL;
    fn CreateDIBSection(dc: HDC, bi: *const BITMAPINFOHEADER, usage: u32, bits: *mut *mut c_void, sec: HANDLE, off: u32) -> isize;
    fn SelectObject(dc: HDC, o: isize) -> isize;
    fn DeleteObject(o: isize) -> BOOL;
    fn GetCurrentObject(dc: HDC, kind: u32) -> isize;
    fn GetObjectW(o: isize, n: i32, out: *mut c_void) -> i32;
    fn SetTextColor(dc: HDC, c: u32) -> u32;
    fn GetTextColor(dc: HDC) -> u32;
    fn GetBkColor(dc: HDC) -> u32;
    fn SetBkMode(dc: HDC, m: i32) -> i32;
    fn GetTextAlign(dc: HDC) -> u32;
    fn GetMapMode(dc: HDC) -> i32;
    fn GetTextExtentPoint32W(dc: HDC, s: *const u16, c: i32, sz: *mut SIZE) -> BOOL;
    fn GdiAlphaBlend(d: HDC, x: i32, y: i32, w: i32, h: i32, s: HDC, sx: i32, sy: i32, sw: i32, sh: i32, f: BLENDFUNCTION) -> BOOL;
    fn GdiFlush() -> BOOL;
    fn CreateSolidBrush(c: u32) -> isize;
    fn PatBlt(dc: HDC, x: i32, y: i32, w: i32, h: i32, rop: u32) -> BOOL;
    fn SaveDC(dc: HDC) -> i32;
    fn RestoreDC(dc: HDC, n: i32) -> BOOL;
    fn IntersectClipRect(dc: HDC, l: i32, t: i32, r: i32, b: i32) -> i32;
}

type ExtTextOutWFn = unsafe extern "system" fn(HDC, i32, i32, u32, *const RECT, *const u16, u32, *const i32) -> BOOL;
type DrawThemeBackgroundFn = unsafe extern "system" fn(isize, HDC, i32, i32, *const RECT, *const RECT) -> HRESULT;
type FillRectFn = unsafe extern "system" fn(HDC, *const RECT, HBRUSH) -> i32;
type GetSysColorFn = unsafe extern "system" fn(i32) -> u32;
type GetSysColorBrushFn = unsafe extern "system" fn(i32) -> HBRUSH;
type DwmSetWindowAttributeFn = unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> HRESULT;
type DefWindowProcFn = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
type DwmExtendFrameFn = unsafe extern "system" fn(HWND, *const MARGINS) -> HRESULT;
type DllNotifyFn = unsafe extern "system" fn(u32, *const DLL_LOADED, *mut c_void);
type LdrRegisterFn = unsafe extern "system" fn(u32, DllNotifyFn, *mut c_void, *mut *mut c_void) -> i32;
type LdrUnregisterFn = unsafe extern "system" fn(*mut c_void) -> i32;

static SHM: AtomicPtr<Shared> = AtomicPtr::new(std::ptr::null_mut());
static SHM_HANDLE: AtomicUsize = AtomicUsize::new(0);
static SELF: AtomicIsize = AtomicIsize::new(0);
static ATTACH_MSG: AtomicU32 = AtomicU32::new(0);
static INIT: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicUsize = AtomicUsize::new(0);
static NIGHTSKY: AtomicUsize = AtomicUsize::new(0);
/// An anti-cheat module loaded: leave.
static LATE: AtomicBool = AtomicBool::new(false);
static NOTIFY_COOKIE: AtomicUsize = AtomicUsize::new(0);

/// One hooked function: where it is, and the trampoline to the original.
struct Hook {
    module: &'static str,
    name: &'static [u8],
    target: AtomicUsize,
    real: AtomicUsize,
}
impl Hook {
    const fn new(module: &'static str, name: &'static [u8]) -> Self {
        Self { module, name, target: AtomicUsize::new(0), real: AtomicUsize::new(0) }
    }
}

static TEXT: Hook = Hook::new("gdi32.dll", b"ExtTextOutW\0");
static THEME: Hook = Hook::new("uxtheme.dll", b"DrawThemeBackground\0");
static FILL: Hook = Hook::new("user32.dll", b"FillRect\0");
static SYSCOLOR: Hook = Hook::new("user32.dll", b"GetSysColor\0");
static SYSBRUSH: Hook = Hook::new("user32.dll", b"GetSysColorBrush\0");
static DWMATTR: Hook = Hook::new("dwmapi.dll", b"DwmSetWindowAttribute\0");
static DWMFRAME: Hook = Hook::new("dwmapi.dll", b"DwmExtendFrameIntoClientArea\0");
static DEFPROC_W: Hook = Hook::new("user32.dll", b"DefWindowProcW\0");
static DEFPROC_A: Hook = Hook::new("user32.dll", b"DefWindowProcA\0");

/// Each hook and its detour, in the order they go in.
fn hooks() -> [(&'static Hook, usize); 9] {
    [
        (&TEXT, det_text as *const () as usize),
        (&THEME, det_theme as *const () as usize),
        (&FILL, det_fill as *const () as usize),
        (&SYSCOLOR, det_syscolor as *const () as usize),
        (&SYSBRUSH, det_sysbrush as *const () as usize),
        (&DWMATTR, det_dwmattr as *const () as usize),
        (&DWMFRAME, det_dwmframe as *const () as usize),
        (&DEFPROC_W, det_defproc_w as *const () as usize),
        (&DEFPROC_A, det_defproc_a as *const () as usize),
    ]
}

thread_local! {
    static IN_RECIPE: Cell<bool> = const { Cell::new(false) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn qpc() -> u64 {
    let mut v = 0i64;
    // SAFETY: plain counter read.
    unsafe { QueryPerformanceCounter(&mut v) };
    v as u64
}
fn shm() -> Option<&'static Shared> {
    let p = SHM.load(SeqCst);
    // SAFETY: mapped for as long as the DLL is loaded with hooks in.
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}

/// The hook proc Project Night Sky sets on the window's thread. The only export.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn nightsky_glass_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == 0 && w == 1 && l != 0 {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: for HC_ACTION with PM_REMOVE, `l` points at the message being taken.
            let m = unsafe { &mut *(l as *mut MSG) };
            let mut id = ATTACH_MSG.load(SeqCst);
            if id == 0 {
                // SAFETY: a 0-ended name.
                id = unsafe { RegisterWindowMessageW(wide(ATTACH_MESSAGE).as_ptr()) };
                ATTACH_MSG.store(id, SeqCst);
            }
            if m.hwnd == 0 && m.message == id && m.lParam == MAGIC as LPARAM {
                m.message = 0;
                if !INIT.swap(true, SeqCst) {
                    // SAFETY: once per load, on the window's thread.
                    unsafe { init(m.wParam as u32) };
                }
            }
        }));
    }
    // SAFETY: passes the message on.
    unsafe { CallNextHookEx(0, code, w, l) }
}

unsafe fn init(nightsky: u32) {
    // SAFETY: plain kernel calls, each result checked.
    unsafe {
        let me = GetCurrentProcessId();
        let h = OpenFileMappingW(0x6 /* FILE_MAP_READ|WRITE */, 0, wide(&mapping_name(nightsky, me)).as_ptr());
        if h.is_null() {
            return;
        }
        let p = MapViewOfFile(h, 0x6, 0, 0, size_of::<Shared>()) as *mut Shared;
        if p.is_null() {
            CloseHandle(h);
            return;
        }
        let s = &*p;
        if s.magic != MAGIC || s.layout != LAYOUT || s.injector_pid != nightsky || s.target_pid != me {
            UnmapViewOfFile(p as *const c_void);
            CloseHandle(h);
            return;
        }
        s.state.store(ST_ATTACHING, SeqCst);
        s.t_attach.store(qpc(), SeqCst);
        s.ui_tid.store(GetCurrentThreadId(), SeqCst);
        // Pinned by a reference of its own: Project Night Sky unhooks right after.
        let mut module: HMODULE = 0;
        GetModuleHandleExW(4 /* FROM_ADDRESS */, nightsky_glass_hook as *const () as *const u16, &mut module);
        SELF.store(module, SeqCst);
        SHM.store(p, SeqCst);
        SHM_HANDLE.store(h as usize, SeqCst);
        let mut tid = 0;
        let th = CreateThread(std::ptr::null(), 0, worker, std::ptr::null_mut(), 0, &mut tid);
        if th.is_null() {
            s.error.store(1, SeqCst);
            s.state.store(ST_FAILED, SeqCst);
            return;
        }
        CloseHandle(th);
    }
}

fn hooks_on(s: &Shared) -> Result<(), String> {
    // SAFETY: MinHook suspends the process's other threads while it patches.
    unsafe {
        for (hook, detour) in hooks() {
            if hook.real.load(SeqCst) != 0 {
                continue;
            }
            let name = wide(hook.module);
            let mut m = GetModuleHandleW(name.as_ptr());
            if m == 0 {
                // uxtheme and dwmapi: system DLLs, loaded to be hooked.
                m = LoadLibraryW(name.as_ptr());
            }
            let f = if m == 0 { std::ptr::null_mut() } else { GetProcAddress(m, hook.name.as_ptr()) };
            if f.is_null() {
                continue;
            }
            let t = minhook::MinHook::create_hook(f, detour as *mut c_void).map_err(|e| format!("{}: {e:?}", hook.module))?;
            hook.real.store(t as usize, SeqCst);
            hook.target.store(f as usize, SeqCst);
        }
        minhook::MinHook::enable_all_hooks().map_err(|e| format!("enable: {e:?}"))?;
    }
    s.t_hooked.store(qpc(), SeqCst);
    s.state.store(ST_HOOKED, SeqCst);
    redraw(s);
    Ok(())
}

fn hooks_off(s: &Shared) {
    // SAFETY: as in hooks_on; a thread caught in a trampoline is moved back.
    let _ = unsafe { minhook::MinHook::disable_all_hooks() };
    s.t_off.store(qpc(), SeqCst);
    s.state.store(ST_OFF, SeqCst);
    redraw(s);
}

/// The glassed windows draw again, with the recipes or without.
fn redraw(s: &Shared) {
    for r in &s.roots {
        let h = r.load(SeqCst) as HWND;
        // SAFETY: invalidation only; the window's own thread paints.
        if h != 0 && unsafe { IsWindow(h) } != 0 {
            // RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN
            unsafe { RedrawWindow(h, std::ptr::null(), 0, 0x1 | 0x4 | 0x400 | 0x80) };
        }
    }
}

/// Hears modules loading, for an anti-cheat that comes after the DLL.
unsafe extern "system" fn on_module(reason: u32, data: *const DLL_LOADED, _: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(s) = shm() else { return };
        let _g = Inflight::new(s);
        if reason != 1 || data.is_null() {
            return;
        }
        // SAFETY: the loader's own notification data, valid for this call.
        let name = unsafe {
            let base = (*data).base;
            if base.is_null() || (*base).buffer.is_null() {
                return;
            }
            std::slice::from_raw_parts((*base).buffer, ((*base).length / 2) as usize)
        };
        let text = String::from_utf16_lossy(name);
        if !is_anti_cheat(&text) {
            return;
        }
        for (i, pair) in name.chunks(2).take(s.late_module.len() - 1).enumerate() {
            let v = u32::from(pair[0]) | (u32::from(*pair.get(1).unwrap_or(&0)) << 16);
            s.late_module[i].store(v, SeqCst);
        }
        LATE.store(true, SeqCst);
        // SAFETY: an event handle of the worker's, open while the DLL is.
        unsafe { SetEvent(WAKE.load(SeqCst) as HANDLE) };
    }));
}

unsafe fn listen_for_modules() {
    // SAFETY: documented ntdll exports, found by name.
    unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        let f = GetProcAddress(ntdll, c"LdrRegisterDllNotification".as_ptr().cast());
        if f.is_null() {
            return;
        }
        let register: LdrRegisterFn = std::mem::transmute(f);
        let mut cookie = std::ptr::null_mut();
        if register(0, on_module, std::ptr::null_mut(), &mut cookie) >= 0 {
            NOTIFY_COOKIE.store(cookie as usize, SeqCst);
        }
    }
}

unsafe fn stop_listening() {
    let cookie = NOTIFY_COOKIE.swap(0, SeqCst);
    if cookie == 0 {
        return;
    }
    // SAFETY: as in listen_for_modules; the cookie is the one it gave.
    unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        let f = GetProcAddress(ntdll, c"LdrUnregisterDllNotification".as_ptr().cast());
        if !f.is_null() {
            let unregister: LdrUnregisterFn = std::mem::transmute(f);
            unregister(cookie as *mut c_void);
        }
    }
}

unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    let Some(s) = shm() else { return 0 };
    // SAFETY: plain kernel calls; every handle checked.
    unsafe {
        let kill = CreateEventW(std::ptr::null(), 1, 0, wide(KILL_EVENT).as_ptr());
        let wake = OpenEventW(0x0010_0002 /* SYNCHRONIZE|EVENT_MODIFY_STATE */, 0, wide(&wake_name(s.injector_pid, s.target_pid)).as_ptr());
        let nightsky = OpenProcess(0x0010_0000 /* SYNCHRONIZE */, 0, s.injector_pid);
        NIGHTSKY.store(nightsky as usize, SeqCst);
        WAKE.store(wake as usize, SeqCst);
        if kill.is_null() || wake.is_null() || nightsky.is_null() {
            s.error.store(2, SeqCst);
            s.state.store(ST_FAILED, SeqCst);
            leave(s, false, [kill, wake]);
        }
        listen_for_modules();
        if catch_unwind(AssertUnwindSafe(|| hooks_on(s))).unwrap_or_else(|_| Err("panic".into())).is_err() {
            s.error.store(3, SeqCst);
            s.state.store(ST_FAILED, SeqCst);
            leave(s, true, [kill, wake]);
        }
        let handles = [kill, wake, nightsky];
        loop {
            if LATE.load(SeqCst) {
                s.left.store(LEFT_ANTI_CHEAT, SeqCst);
                break;
            }
            match WaitForMultipleObjects(3, handles.as_ptr(), 0, 0xFFFF_FFFF) {
                0 => {
                    s.t_kill_seen.store(qpc(), SeqCst);
                    s.left.store(LEFT_KILL, SeqCst);
                    break;
                }
                1 => {
                    let want = s.want.swap(0, SeqCst);
                    if want & WANT_UNLOAD != 0 {
                        s.left.store(LEFT_ASKED, SeqCst);
                        break;
                    }
                    if want & WANT_OFF != 0 && s.state.load(SeqCst) == ST_HOOKED {
                        hooks_off(s);
                    }
                    if want & WANT_ON != 0 && s.state.load(SeqCst) == ST_OFF {
                        let _ = catch_unwind(AssertUnwindSafe(|| hooks_on(s)));
                    }
                    if want & WANT_REDRAW != 0 {
                        redraw(s);
                    }
                }
                2 => {
                    s.left.store(LEFT_NIGHTSKY_GONE, SeqCst);
                    break;
                }
                _ => Sleep(100),
            }
        }
        leave(s, true, [kill, wake])
    }
}

/// Hooks out, calls drained, unloaded; or loaded on with its hooks out.
unsafe fn leave(s: &Shared, hooked: bool, events: [HANDLE; 2]) -> ! {
    // SAFETY: the last thing the worker does.
    unsafe {
        stop_listening();
        if hooked {
            hooks_off(s);
        }
        // Drained: no thread in a detour, twice, 50 ms apart.
        let mut drained = false;
        for _ in 0..200 {
            if s.inflight.load(SeqCst) == 0 {
                Sleep(50);
                if s.inflight.load(SeqCst) == 0 {
                    drained = true;
                    break;
                }
            }
            Sleep(10);
        }
        if !drained {
            s.state.store(ST_STAYED, SeqCst);
            ExitThread(0);
        }
        // Trampolines are freed here; nothing can be in one now.
        let _ = catch_unwind(minhook::MinHook::uninitialize);
        DIBS.lock().unwrap_or_else(|p| p.into_inner()).clear();
        s.t_drained.store(qpc(), SeqCst);
        s.state.store(ST_UNLOADING, SeqCst);
        for e in events {
            if !e.is_null() {
                CloseHandle(e);
            }
        }
        WAKE.store(0, SeqCst);
        let nightsky = NIGHTSKY.swap(0, SeqCst);
        if nightsky != 0 {
            CloseHandle(nightsky as HANDLE);
        }
        let p = SHM.swap(std::ptr::null_mut(), SeqCst);
        // A short grace, so a thread just out of a detour is past its last instruction.
        Sleep(20);
        UnmapViewOfFile(p as *const c_void);
        CloseHandle(SHM_HANDLE.swap(0, SeqCst) as HANDLE);
        FreeLibraryAndExitThread(SELF.load(SeqCst), 0)
    }
}

/// Counts a call inside a detour, so leaving waits for it.
struct Inflight<'a>(&'a Shared);
impl<'a> Inflight<'a> {
    fn new(s: &'a Shared) -> Self {
        let n = s.inflight.fetch_add(1, SeqCst) + 1;
        s.max_inflight.fetch_max(n, SeqCst);
        s.calls.fetch_add(1, SeqCst);
        Inflight(s)
    }
}
impl Drop for Inflight<'_> {
    fn drop(&mut self) {
        self.0.inflight.fetch_sub(1, SeqCst);
    }
}

fn on(s: &Shared, recipe: u32) -> bool {
    s.recipes.load(SeqCst) & recipe != 0
}

/// Whether a window is one of the glassed ones, or inside one.
fn glassed(s: &Shared, hwnd: HWND) -> bool {
    if hwnd == 0 {
        return false;
    }
    // SAFETY: a plain window query.
    let root = unsafe { GetAncestor(hwnd, 2 /* GA_ROOT */) } as u64;
    root != 0 && s.roots.iter().any(|r| r.load(SeqCst) == root)
}

/// The window a DC draws on, if it's glassed. Memory DCs have none.
fn target(dc: HDC, s: &Shared) -> Option<HWND> {
    // SAFETY: a plain query; GetMapMode checks the DC is plain pixels.
    let w = unsafe { WindowFromDC(dc) };
    (glassed(s, w) && unsafe { GetMapMode(dc) } == 1).then_some(w)
}

/// Runs a recipe once, guarded: not inside another, and a panic falls back.
fn recipe<T>(s: &Shared, f: impl FnOnce() -> Option<T>) -> Option<T> {
    if IN_RECIPE.get() {
        return None;
    }
    IN_RECIPE.set(true);
    let r = catch_unwind(AssertUnwindSafe(f));
    IN_RECIPE.set(false);
    r.unwrap_or_else(|_| {
        s.panics.fetch_add(1, SeqCst);
        None
    })
}

fn real<F: Copy>(hook: &Hook) -> F {
    let p = hook.real.load(SeqCst);
    // SAFETY: the trampoline was stored before the hook was enabled, and is
    // a function of type F.
    unsafe { std::mem::transmute_copy(&p) }
}

// ---- Dark colours -------------------------------------------------------

/// Windows' classic colours made dark, as `COLORREF`s; None keeps Windows'.
pub fn dark_colour(index: i32) -> Option<u32> {
    let grey = |v: u32| v | (v << 8) | (v << 16);
    Some(match index {
        0 => grey(0x2B),  // scroll bar
        4 => grey(0x2B),  // menu
        5 => grey(0x20),  // window
        6 => grey(0x3C),  // window frame
        7 => grey(0xE6),  // menu text
        8 => grey(0xE6),  // window text
        12 => grey(0x1C), // app workspace
        15 => grey(0x2B), // button face
        16 => grey(0x1A), // button shadow
        17 => grey(0x8C), // grey text
        18 => grey(0xE6), // button text
        20 => grey(0x4A), // button highlight
        21 => grey(0x10), // 3D dark shadow
        22 => grey(0x3A), // 3D light
        23 => grey(0xE6), // tooltip text
        24 => grey(0x2B), // tooltip background
        30 => grey(0x2B), // menu bar
        _ => return None,
    })
}

/// The colours that are a background: window, button face, app workspace,
/// menu, tooltip and menu bar.
pub const BACKGROUNDS: [i32; 6] = [5, 15, 12, 4, 24, 30];

/// The dark brushes handed out, made once, never deleted: the app may keep them.
static BRUSHES: [AtomicIsize; 31] = [const { AtomicIsize::new(0) }; 31];

unsafe extern "system" fn det_syscolor(index: i32) -> u32 {
    let real: GetSysColorFn = real(&SYSCOLOR);
    let Some(s) = shm() else { return unsafe { real(index) } };
    let _g = Inflight::new(s);
    if on(s, R_DARK) {
        if let Some(c) = dark_colour(index) {
            s.recipe_dark.fetch_add(1, SeqCst);
            return c;
        }
    }
    // SAFETY: the app's own call.
    unsafe { real(index) }
}

unsafe extern "system" fn det_sysbrush(index: i32) -> HBRUSH {
    let real: GetSysColorBrushFn = real(&SYSBRUSH);
    let Some(s) = shm() else { return unsafe { real(index) } };
    let _g = Inflight::new(s);
    if on(s, R_DARK) && (0..31).contains(&index) {
        if let Some(c) = dark_colour(index) {
            let slot = &BRUSHES[index as usize];
            let mut b = slot.load(SeqCst);
            if b == 0 {
                // SAFETY: a plain solid brush.
                let made = unsafe { CreateSolidBrush(c) };
                b = match slot.compare_exchange(0, made, SeqCst, SeqCst) {
                    Ok(_) => made,
                    Err(other) => {
                        // SAFETY: ours, never handed out.
                        unsafe { DeleteObject(made) };
                        other
                    }
                };
            }
            if b != 0 {
                s.recipe_dark.fetch_add(1, SeqCst);
                return b;
            }
        }
    }
    // SAFETY: the app's own call.
    unsafe { real(index) }
}

// ---- Fills --------------------------------------------------------------

/// Whether a brush paints a background: a system colour's pseudo-brush, the
/// window class's own, or a plain brush in a background colour (Windows' or
/// the dark one). Then also its colour, for a plain brush.
fn background(brush: HBRUSH, hwnd: HWND) -> (bool, Option<u32>) {
    if (1..=31).contains(&brush) {
        let index = brush as i32 - 1;
        return (BACKGROUNDS.contains(&index), None);
    }
    // SAFETY: plain queries on a window and a brush.
    unsafe {
        if GetClassLongPtrW(hwnd, -10 /* GCLP_HBRBACKGROUND */) as isize == brush {
            return (true, None);
        }
        let mut lb = LOGBRUSH::default();
        if GetObjectW(brush, size_of::<LOGBRUSH>() as i32, &mut lb as *mut _ as *mut c_void) != size_of::<LOGBRUSH>() as i32 || lb.style != 0 {
            return (false, None);
        }
        let windows: GetSysColorFn = real(&SYSCOLOR);
        let bg = BACKGROUNDS.iter().any(|&i| lb.color == windows(i) || Some(lb.color) == dark_colour(i)) || BRUSHES.iter().any(|b| b.load(SeqCst) == brush);
        (bg, Some(lb.color))
    }
}

/// A 1×1 32-bit DIB of one premultiplied colour, stretched over a rect:
/// GDI's own fills leave alpha at 0, this writes it.
unsafe fn fill_alpha(dc: HDC, r: RECT, rgb: u32, alpha: u8) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return true;
    }
    // SAFETY: our own small DIB, blended onto the caller's DC.
    unsafe {
        let Some(mut dib) = Dib::new(dc, 1, 1) else { return false };
        let a = u32::from(alpha);
        let (cr, cg, cb) = (rgb & 0xFF, (rgb >> 8) & 0xFF, (rgb >> 16) & 0xFF);
        let px = dib.px();
        px[0] = (cb * a / 255) as u8;
        px[1] = (cg * a / 255) as u8;
        px[2] = (cr * a / 255) as u8;
        px[3] = alpha;
        GdiAlphaBlend(dc, r.left, r.top, w, h, dib.dc, 0, 0, 1, 1, BLENDFUNCTION { op: 0, flags: 0, alpha: 255, format: 1 }) != 0
    }
}

/// Clears a rect to glass: black with alpha 0, which shows the backdrop.
unsafe fn clear(dc: HDC, r: RECT) -> bool {
    // SAFETY: a fill on the caller's DC, inside its clip.
    unsafe { PatBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, 0x0000_0042 /* BLACKNESS */) != 0 }
}

unsafe extern "system" fn det_fill(dc: HDC, rc: *const RECT, brush: HBRUSH) -> i32 {
    let real: FillRectFn = real(&FILL);
    let Some(s) = shm() else { return unsafe { real(dc, rc, brush) } };
    let _g = Inflight::new(s);
    if on(s, R_FILL) && !rc.is_null() {
        if let Some(hwnd) = target(dc, s) {
            // SAFETY: the caller's rect.
            let r = unsafe { *rc };
            let done = recipe(s, || {
                let (bg, colour) = background(brush, hwnd);
                // SAFETY: fills on the caller's DC.
                unsafe {
                    if bg {
                        clear(dc, r).then_some(1)
                    } else if let Some(c) = colour {
                        fill_alpha(dc, r, c, 255).then_some(1)
                    } else {
                        None
                    }
                }
            });
            if let Some(v) = done {
                s.recipe_fill.fetch_add(1, SeqCst);
                return v;
            }
        }
    }
    // SAFETY: the app's own call.
    unsafe { real(dc, rc, brush) }
}

/// The class background Windows erases with (`DefWindowProc`'s
/// WM_ERASEBKGND, which doesn't go through FillRect): cleared to glass
/// when it's a background colour.
unsafe fn erase(hook: &Hook, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let real: DefWindowProcFn = real(hook);
    const WM_ERASEBKGND: u32 = 0x0014;
    if msg != WM_ERASEBKGND || w == 0 {
        // SAFETY: the app's own call.
        return unsafe { real(hwnd, msg, w, l) };
    }
    let Some(s) = shm() else { return unsafe { real(hwnd, msg, w, l) } };
    let _g = Inflight::new(s);
    if on(s, R_FILL) && glassed(s, hwnd) {
        let done = recipe(s, || {
            // SAFETY: plain queries, and a fill on the DC Windows handed the app.
            unsafe {
                let brush = GetClassLongPtrW(hwnd, -10 /* GCLP_HBRBACKGROUND */) as HBRUSH;
                if brush == 0 || !background(brush, hwnd).0 {
                    return None;
                }
                let mut r = RECT::default();
                (GetClientRect(hwnd, &mut r) != 0 && clear(w as HDC, r)).then_some(1)
            }
        });
        if let Some(v) = done {
            s.recipe_fill.fetch_add(1, SeqCst);
            return v;
        }
    }
    // SAFETY: the app's own call.
    unsafe { real(hwnd, msg, w, l) }
}

unsafe extern "system" fn det_defproc_w(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: passes the app's own call on.
    unsafe { erase(&DEFPROC_W, hwnd, msg, w, l) }
}

unsafe extern "system" fn det_defproc_a(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: passes the app's own call on.
    unsafe { erase(&DEFPROC_A, hwnd, msg, w, l) }
}

// ---- Text ---------------------------------------------------------------

/// A 32-bit top-down DIB in a memory DC.
struct Dib {
    dc: HDC,
    bmp: isize,
    old: isize,
    bits: *mut u8,
    w: i32,
    h: i32,
}
// SAFETY: GDI memory DCs and DIBs may be used and freed from any thread; the
// cache hands each to one thread at a time.
unsafe impl Send for Dib {}
impl Dib {
    unsafe fn new(like: HDC, w: i32, h: i32) -> Option<Dib> {
        // SAFETY: GDI objects made here and released in Drop.
        unsafe {
            let dc = CreateCompatibleDC(like);
            if dc == 0 {
                return None;
            }
            let bi = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &bi, 0, &mut bits, std::ptr::null_mut(), 0);
            if bmp == 0 || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bmp);
            Some(Dib { dc, bmp, old, bits: bits as *mut u8, w, h })
        }
    }
    fn px(&mut self) -> &mut [u8] {
        // SAFETY: the DIB's own w*h*4 bytes.
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }
    /// Each row of the top-left w×h, cleared.
    fn rows(&mut self, w: i32, h: i32) -> impl Iterator<Item = &mut [u8]> {
        let stride = (self.w * 4) as usize;
        let used = (w * 4) as usize;
        self.px().chunks_exact_mut(stride).take(h as usize).map(move |row| &mut row[..used])
    }
    fn clear(&mut self, w: i32, h: i32) {
        for row in self.rows(w, h) {
            row.fill(0);
        }
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: the objects made in new.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

/// One DIB kept per thread, big enough for what it last drew.
static DIBS: Mutex<Vec<(u32, Dib)>> = Mutex::new(Vec::new());

/// The largest DIB a recipe takes.
const MOST: i32 = 4096;

/// This thread's DIB, at least w×h and cleared there; given back with [`put`].
unsafe fn take(like: HDC, w: i32, h: i32) -> Option<Dib> {
    if w <= 0 || h <= 0 || w > MOST || h > MOST {
        return None;
    }
    // SAFETY: a thread id.
    let tid = unsafe { GetCurrentThreadId() };
    let kept = {
        let mut all = DIBS.lock().unwrap_or_else(|p| p.into_inner());
        all.iter().position(|(t, _)| *t == tid).map(|i| all.swap_remove(i).1)
    };
    let mut dib = match kept {
        Some(d) if d.w >= w && d.h >= h => d,
        Some(d) => {
            let (nw, nh) = (round(w.max(d.w)), round(h.max(d.h)));
            drop(d);
            // SAFETY: as in Dib::new.
            unsafe { Dib::new(like, nw, nh)? }
        }
        // SAFETY: as in Dib::new.
        None => unsafe { Dib::new(like, round(w), round(h))? },
    };
    dib.clear(w, h);
    Some(dib)
}

fn round(n: i32) -> i32 {
    ((n + 63) / 64 * 64).min(MOST)
}

fn put(dib: Dib) {
    // SAFETY: a thread id.
    let tid = unsafe { GetCurrentThreadId() };
    DIBS.lock().unwrap_or_else(|p| p.into_inner()).push((tid, dib));
}

unsafe extern "system" fn det_text(dc: HDC, x: i32, y: i32, opts: u32, rc: *const RECT, text: *const u16, n: u32, dx: *const i32) -> BOOL {
    let real: ExtTextOutWFn = real(&TEXT);
    let Some(s) = shm() else { return unsafe { real(dc, x, y, opts, rc, text, n, dx) } };
    let _g = Inflight::new(s);
    // SAFETY: a thread id.
    if unsafe { GetCurrentThreadId() } != s.ui_tid.load(SeqCst) {
        s.calls_off_ui.fetch_add(1, SeqCst);
    }
    if on(s, R_TEXT) && target(dc, s).is_some() {
        let t0 = qpc();
        // SAFETY: the caller's arguments, passed on as they came.
        if let Some(v) = recipe(s, || unsafe { glass_text(real, dc, x, y, opts, rc, text, n, dx) }) {
            s.recipe_text.fetch_add(1, SeqCst);
            s.recipe_ticks.fetch_add(qpc() - t0, SeqCst);
            return v;
        }
    }
    // SAFETY: as above.
    unsafe { real(dc, x, y, opts, rc, text, n, dx) }
}

#[allow(clippy::too_many_arguments)]
unsafe fn glass_text(draw: ExtTextOutWFn, dc: HDC, x: i32, y: i32, opts: u32, rc: *const RECT, text: *const u16, n: u32, dx: *const i32) -> Option<BOOL> {
    const ETO_OPAQUE: u32 = 2;
    const ETO_CLIPPED: u32 = 4;
    const ETO_GLYPH_INDEX: u32 = 0x10;
    // SAFETY: GDI calls on the caller's DC and our own DIB.
    unsafe {
        if opts & ETO_GLYPH_INDEX != 0 || GetTextAlign(dc) != 0 {
            return None;
        }
        let saved = SaveDC(dc);
        if opts & ETO_CLIPPED != 0 && !rc.is_null() {
            let r = *rc;
            IntersectClipRect(dc, r.left, r.top, r.right, r.bottom);
        }
        // The opaque rect: a background colour becomes glass, any other is
        // drawn opaque.
        if opts & ETO_OPAQUE != 0 && !rc.is_null() {
            let bk = GetBkColor(dc);
            let windows: GetSysColorFn = real(&SYSCOLOR);
            if BACKGROUNDS.iter().any(|&i| bk == windows(i) || Some(bk) == dark_colour(i)) {
                clear(dc, *rc);
            } else {
                fill_alpha(dc, *rc, bk, 255);
            }
        }
        let mut ok = 1;
        if !text.is_null() && n > 0 {
            let mut sz = SIZE::default();
            if GetTextExtentPoint32W(dc, text, n as i32, &mut sz) == 0 || sz.cx <= 0 || sz.cy <= 0 {
                RestoreDC(dc, saved);
                return None;
            }
            let mut w = sz.cx + sz.cy / 4;
            if !dx.is_null() {
                let mut sum = 0;
                for i in 0..n as usize {
                    sum += *dx.add(i);
                }
                w = w.max(sum + sz.cy / 4);
            }
            let h = sz.cy;
            let Some(mut dib) = take(dc, w, h) else {
                RestoreDC(dc, saved);
                return None;
            };
            let font = SelectObject(dib.dc, GetCurrentObject(dc, 6 /* OBJ_FONT */));
            SetTextColor(dib.dc, 0x00FF_FFFF);
            SetBkMode(dib.dc, 1 /* TRANSPARENT */);
            draw(dib.dc, 0, 0, 0, std::ptr::null(), text, n, dx);
            GdiFlush();
            SelectObject(dib.dc, font);
            let c = GetTextColor(dc);
            let (cr, cg, cb) = (c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF);
            for row in dib.rows(w, h) {
                for p in row.chunks_exact_mut(4) {
                    let a = u32::from(p[0].max(p[1]).max(p[2]));
                    p[0] = (cb * a / 255) as u8;
                    p[1] = (cg * a / 255) as u8;
                    p[2] = (cr * a / 255) as u8;
                    p[3] = a as u8;
                }
            }
            ok = GdiAlphaBlend(dc, x, y, w, h, dib.dc, 0, 0, w, h, BLENDFUNCTION { op: 0, flags: 0, alpha: 255, format: 1 });
            put(dib);
        }
        RestoreDC(dc, saved);
        Some(if ok != 0 { 1 } else { 0 })
    }
}

// ---- Themed parts -------------------------------------------------------

unsafe extern "system" fn det_theme(theme: isize, dc: HDC, part: i32, state: i32, rc: *const RECT, clip: *const RECT) -> HRESULT {
    let real: DrawThemeBackgroundFn = real(&THEME);
    let Some(s) = shm() else { return unsafe { real(theme, dc, part, state, rc, clip) } };
    let _g = Inflight::new(s);
    if on(s, R_THEME) && !rc.is_null() && target(dc, s).is_some() {
        let t0 = qpc();
        // SAFETY: the caller's arguments, passed on as they came.
        if let Some(v) = recipe(s, || unsafe { see_through(real, theme, dc, part, state, rc, clip) }) {
            s.recipe_theme.fetch_add(1, SeqCst);
            s.recipe_ticks.fetch_add(qpc() - t0, SeqCst);
            return v;
        }
    }
    // SAFETY: as above.
    unsafe { real(theme, dc, part, state, rc, clip) }
}

/// How opaque a themed part is drawn: 60%.
const PART_ALPHA: u32 = 153;

unsafe fn see_through(real: DrawThemeBackgroundFn, theme: isize, dc: HDC, part: i32, state: i32, rc: *const RECT, clip: *const RECT) -> Option<HRESULT> {
    // SAFETY: GDI calls on the caller's DC and our own DIB.
    unsafe {
        let r = *rc;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut dib = take(dc, w, h)?;
        let local = RECT { left: 0, top: 0, right: w, bottom: h };
        let hr = real(theme, dib.dc, part, state, &local, std::ptr::null());
        GdiFlush();
        if hr < 0 {
            put(dib);
            return None;
        }
        for row in dib.rows(w, h) {
            for p in row.chunks_exact_mut(4) {
                // Theme images come premultiplied where they have alpha;
                // plain GDI drawing in them leaves 0.
                let a = if p[3] == 0 && (p[0] | p[1] | p[2]) != 0 { 255u32 } else { u32::from(p[3]) };
                p[0] = (u32::from(p[0]) * PART_ALPHA / 255) as u8;
                p[1] = (u32::from(p[1]) * PART_ALPHA / 255) as u8;
                p[2] = (u32::from(p[2]) * PART_ALPHA / 255) as u8;
                p[3] = (a * PART_ALPHA / 255) as u8;
            }
        }
        let saved = SaveDC(dc);
        if !clip.is_null() {
            let c = *clip;
            IntersectClipRect(dc, c.left, c.top, c.right, c.bottom);
        }
        GdiAlphaBlend(dc, r.left, r.top, w, h, dib.dc, 0, 0, w, h, BLENDFUNCTION { op: 0, flags: 0, alpha: 255, format: 1 });
        RestoreDC(dc, saved);
        put(dib);
        Some(0)
    }
}

// ---- Keeping the backdrop -----------------------------------------------

/// `DWMWA_USE_IMMERSIVE_DARK_MODE` (and its older number) and
/// `DWMWA_SYSTEMBACKDROP_TYPE`: what Project Night Sky set from outside and keeps.
const KEPT_ATTRIBUTES: [u32; 3] = [19, 20, 38];

unsafe extern "system" fn det_dwmattr(hwnd: HWND, attr: u32, value: *const c_void, size: u32) -> HRESULT {
    let real: DwmSetWindowAttributeFn = real(&DWMATTR);
    let Some(s) = shm() else { return unsafe { real(hwnd, attr, value, size) } };
    let _g = Inflight::new(s);
    if on(s, R_KEEP) && KEPT_ATTRIBUTES.contains(&attr) && catch_unwind(AssertUnwindSafe(|| glassed(s, hwnd))).unwrap_or(false) {
        s.recipe_keep.fetch_add(1, SeqCst);
        return 0;
    }
    // SAFETY: the app's own call.
    unsafe { real(hwnd, attr, value, size) }
}

unsafe extern "system" fn det_dwmframe(hwnd: HWND, margins: *const MARGINS) -> HRESULT {
    let real: DwmExtendFrameFn = real(&DWMFRAME);
    let Some(s) = shm() else { return unsafe { real(hwnd, margins) } };
    let _g = Inflight::new(s);
    if on(s, R_KEEP) && catch_unwind(AssertUnwindSafe(|| glassed(s, hwnd))).unwrap_or(false) {
        s.recipe_keep.fetch_add(1, SeqCst);
        let all = MARGINS { left: -1, right: -1, top: -1, bottom: -1 };
        // SAFETY: the app's call, with the whole window as glass.
        return unsafe { real(hwnd, &all) };
    }
    // SAFETY: the app's own call.
    unsafe { real(hwnd, margins) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_colours_are_dark_behind_and_light_in_front() {
        let lum = |c: u32| (c & 0xFF) + ((c >> 8) & 0xFF) + ((c >> 16) & 0xFF);
        for bg in BACKGROUNDS {
            assert!(lum(dark_colour(bg).unwrap()) < 3 * 0x40, "background {bg} is dark");
        }
        for fg in [7, 8, 18, 23] {
            assert!(lum(dark_colour(fg).unwrap()) > 3 * 0xC0, "text {fg} is light");
        }
        assert_eq!(dark_colour(13), None, "the selection keeps Windows' accent");
        assert_eq!(dark_colour(14), None);
    }

    #[test]
    fn a_kept_dib_grows_in_steps_and_never_past_the_limit() {
        assert_eq!(round(1), 64);
        assert_eq!(round(64), 64);
        assert_eq!(round(65), 128);
        assert_eq!(round(5000), MOST);
    }

    #[test]
    fn late_anti_cheat_names_match_nightskys() {
        assert!(is_anti_cheat("BEClient_x64.dll"));
        assert!(is_anti_cheat("easyanticheat_eos.dll"));
        assert!(!is_anti_cheat("uxtheme.dll"));
    }

    #[test]
    fn the_shared_layout_says_what_left_it() {
        // SAFETY: an all-zero Shared is valid: atomics and integers.
        let s: Shared = unsafe { std::mem::zeroed() };
        let name: Vec<u16> = "vgc.dll".encode_utf16().collect();
        for (i, pair) in name.chunks(2).enumerate() {
            s.late_module[i].store(u32::from(pair[0]) | (u32::from(*pair.get(1).unwrap_or(&0)) << 16), SeqCst);
        }
        assert_eq!(s.late_module(), "vgc.dll");
    }
}
