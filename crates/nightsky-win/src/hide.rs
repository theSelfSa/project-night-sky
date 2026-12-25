//! Another app's window hidden for a moment while Project Night Sky shows its picture
//! (a maximize growing, a window opening), and always brought back.
//!
//! Two ways, as measured on build 26300:
//! - **Cloak**, asked of Explorer through its application-view collection
//!   (`SetCloak(1, 2)`, back with `SetCloak(1, 0)`). Explorer does it, so it
//!   works on an administrator's window too; the window keeps its place in
//!   the z-order, its focus and its clicks, and goes on painting, so its
//!   thumbnail stays live.
//! - **See-through** (`WS_EX_LAYERED` at alpha 0), for a UWP app's frame:
//!   those stop painting while cloaked, and come back showing an old
//!   picture. Skipped for a window that's already layered, refused by an
//!   administrator's window (then it's cloaked); the old style comes back
//!   exactly.
//!
//! Neither goes away when the program that hid the window dies, so every
//! hidden window is written down first, in a table on disk shared with a
//! guard process. The guard reveals what's in it when Project Night Sky ends, and any
//! window hidden longer than [`DEADLINE_MS`]; a new run reveals what an
//! earlier one left.

// Explorer's interface keeps its own method names.
#![allow(non_snake_case)]

use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, IServiceProvider};
use windows::core::{GUID, HRESULT, Interface, PCWSTR};

/// The longest a window stays hidden, whatever happens to its flight.
pub const DEADLINE_MS: u64 = 1000;
/// How many windows can be hidden at once.
pub const SLOTS: usize = 64;

/// Explorer's collection of app views (undocumented, in the shell since
/// Windows 10), its methods named as Explorer names them.
#[windows::core::interface("1841C6D7-4F9D-42C0-AF41-8747538F10E5")]
unsafe trait IApplicationViewCollection: windows::core::IUnknown {
    fn GetViews(&self, views: *mut *mut c_void) -> HRESULT;
    fn GetViewsByZOrder(&self, views: *mut *mut c_void) -> HRESULT;
    fn GetViewsByAppUserModelId(&self, id: PCWSTR, views: *mut *mut c_void) -> HRESULT;
    fn GetViewForHwnd(&self, hwnd: HWND, view: *mut *mut c_void) -> HRESULT;
}

const IMMERSIVE_SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
/// The view's slots: IUnknown 0-2, IInspectable 3-5, SetFocus 6, SwitchTo 7,
/// TryInvokeBack 8, GetThumbnailWindow 9, GetMonitor 10, GetVisibility 11,
/// SetCloak 12 (the same on 24H2, 25H2 and 26300).
const SLOT_SET_CLOAK: usize = 12;
/// The cloak's kind. Kinds are separate reasons: a window cloaked as one
/// comes back only when that one is lifted, so it's always this one.
const CLOAK_KIND: u32 = 1;

/// How a window was hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Explorer's cloak, of kind [`CLOAK_KIND`].
    Cloak,
    /// See-through: layered at alpha 0; its old extended style is kept.
    Layered,
}

/// How a window may be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// As suits it: see-through for a UWP frame that can be, else cloaked.
    Suited,
    /// A window just shown: Explorer has no view of it for a few ms, so the
    /// cloak is asked again every half ms for a while; see-through if
    /// that never works (not for an administrator's window). Windows lifts
    /// its own brief cloak of a new window a few ms later, and ours with it:
    /// [`Hider::cloak_again`] puts it back.
    ///
    /// Not see-through first: that changes the window's style, which waits
    /// for its app, and a new File Explorer window kept it waiting 32-35 ms
    /// (the cloak: about 4).
    New,
    /// See-through whatever it is (as a UWP frame is): for checks of that route.
    SeeThrough,
}

/// Explorer's view collection, for cloaking.
pub struct Views {
    views: IApplicationViewCollection,
}

impl Views {
    /// Explorer's collection, asked for on this thread (COM must be set up on it).
    pub fn new() -> Option<Self> {
        // SAFETY: COM object creation; the collection is owned here.
        unsafe {
            let provider: IServiceProvider = CoCreateInstance(&IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER).ok()?;
            let views: IApplicationViewCollection = provider.QueryService(&IApplicationViewCollection::IID).ok()?;
            Some(Self { views })
        }
    }

    /// `SetCloak(kind, flags)` on the window's view.
    fn set_cloak(&self, hwnd: isize, kind: u32, flags: i32) -> HRESULT {
        let mut view: *mut c_void = std::ptr::null_mut();
        // SAFETY: asks for the view; a window Explorer doesn't know fails.
        let found = unsafe { self.views.GetViewForHwnd(HWND(hwnd as *mut _), &mut view) };
        if found.is_err() || view.is_null() {
            return if found.is_err() { found } else { windows::Win32::Foundation::E_FAIL };
        }
        // SAFETY: the view's vtable, called by slot (SetCloak and Release), as
        // komorebi does; the view is let go of after.
        unsafe {
            let table = *(view as *const *const usize);
            let set: extern "system" fn(*mut c_void, u32, i32) -> HRESULT = std::mem::transmute(*table.add(SLOT_SET_CLOAK));
            let done = set(view, kind, flags);
            let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*table.add(2));
            release(view);
            done
        }
    }

    /// Whether the Explorer that gave this collection is still there: one
    /// that restarted leaves it answering every call with an RPC error.
    pub fn connected(&self) -> bool {
        let mut view: *mut c_void = std::ptr::null_mut();
        // SAFETY: asks for no window's view; only the error matters.
        let asked = unsafe { self.views.GetViewForHwnd(HWND(std::ptr::null_mut()), &mut view) };
        if !view.is_null() {
            // SAFETY: a view handed back is released, as in `set_cloak`.
            unsafe {
                let table = *(view as *const *const usize);
                let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*table.add(2));
                release(view);
            }
        }
        !gone(asked)
    }

    pub fn uncloak(&self, hwnd: isize) -> bool {
        self.set_cloak(hwnd, CLOAK_KIND, 0).is_ok()
    }
}

/// The errors of a collection whose Explorer has gone (restarted): asked
/// for again, it works; any other error is the window's own.
fn gone(error: HRESULT) -> bool {
    matches!(
        error.0 as u32,
        0x8001_0108 // RPC_E_DISCONNECTED
            | 0x8001_0007 // RPC_E_SERVER_DIED
            | 0x8001_0012 // RPC_E_SERVER_DIED_DNE
            | 0x8004_01FD // CO_E_OBJNOTCONNECTED
            | 0x8007_06BA // RPC_S_SERVER_UNAVAILABLE
            | 0x8007_06BE // RPC_S_CALL_FAILED
            | 0x8007_06BF // RPC_S_CALL_FAILED_DNE
    )
}

/// How long a hider without Explorer's collection (Explorer wasn't up)
/// waits before asking for it again.
const VIEWS_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

/// One hidden window, as written down.
#[repr(C)]
struct Entry {
    /// [`FREE`], [`WRITING`], [`HIDDEN`] or [`REVEALING`].
    state: AtomicU32,
    /// 0 cloak, 1 layered.
    route: u32,
    hwnd: u64,
    /// Its extended style before (layered only).
    old_ex: i64,
    /// Its process, and when that started (so a handle used again by
    /// another window after a restart is never touched).
    pid: u32,
    _pad: u32,
    born: u64,
    /// When it must be back, on `GetTickCount64`'s clock.
    deadline: u64,
}

const FREE: u32 = 0;
const WRITING: u32 = 1;
const HIDDEN: u32 = 2;
const REVEALING: u32 = 3;

#[repr(C)]
struct Shared {
    magic: u32,
    _pad: u32,
    entries: [Entry; SLOTS],
}

const MAGIC: u32 = 0x4348_4844;

/// The table of hidden windows: a file mapped into every process that
/// uses it, so it outlives them all.
pub struct Table {
    file: HANDLE,
    mapping: HANDLE,
    shared: *mut Shared,
    /// Set when an entry changes, for the guard to look again.
    changed: HANDLE,
}

// SAFETY: the mapping is shared memory changed only through atomics, and
// the handles can be used from any thread.
unsafe impl Send for Table {}
// SAFETY: as above: shared use only goes through the entries' atomic states.
unsafe impl Sync for Table {}

impl Table {
    /// The table in `path` (made if it isn't there), with its mapping and
    /// change event named after `name`.
    pub fn open(path: &Path, name: &str) -> Option<Self> {
        use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS};
        use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE};
        use windows::Win32::System::Threading::CreateEventW;
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let size = size_of::<Shared>();
        // SAFETY: a file, a mapping of it and an event, all owned by the
        // table and closed on drop; the view is as large as the mapping.
        unsafe {
            let file = CreateFileW(&windows::core::HSTRING::from(path.as_os_str()), (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            let mapping = match CreateFileMappingW(file, None, PAGE_READWRITE, 0, size as u32, &windows::core::HSTRING::from(format!("Local\\{name}"))) {
                Ok(m) => m,
                Err(_) => {
                    let _ = CloseHandle(file);
                    return None;
                }
            };
            let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size);
            if view.Value.is_null() {
                let _ = CloseHandle(mapping);
                let _ = CloseHandle(file);
                return None;
            }
            let shared = view.Value as *mut Shared;
            // A new file is all zeros: free. Anything else not ours is cleared.
            let magic = std::ptr::addr_of_mut!((*shared).magic);
            if magic.read_volatile() != MAGIC {
                std::ptr::write_bytes(shared as *mut u8, 0, size);
                magic.write_volatile(MAGIC);
            }
            let changed = CreateEventW(None, false, false, &windows::core::HSTRING::from(format!("Local\\{name}-changed"))).unwrap_or_default();
            Some(Self { file, mapping, shared, changed })
        }
    }

    fn entries(&self) -> &[Entry; SLOTS] {
        // SAFETY: the view lives as long as the table; entries are only
        // changed through their atomic state, or by whoever holds WRITING
        // or REVEALING.
        unsafe { &(*self.shared).entries }
    }

    fn entry_mut(&self, slot: usize) -> *mut Entry {
        // SAFETY: in the view, the slot checked by the caller.
        unsafe { std::ptr::addr_of_mut!((*self.shared).entries[slot]) }
    }

    fn tell(&self) {
        if !self.changed.is_invalid() {
            // SAFETY: our own event.
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(self.changed) };
        }
    }

    /// The event set when anything changes.
    pub fn changed(&self) -> HANDLE {
        self.changed
    }

    /// Writes `hwnd` down as hidden by `route` until `deadline`; its slot.
    fn record(&self, hwnd: isize, route: Route, old_ex: isize, deadline: u64) -> Option<usize> {
        let (pid, born) = identity(hwnd)?;
        let slot = self.entries().iter().position(|e| e.state.compare_exchange(FREE, WRITING, Ordering::AcqRel, Ordering::Relaxed).is_ok())?;
        // SAFETY: the slot is ours while it's WRITING.
        unsafe {
            let e = self.entry_mut(slot);
            (*e).route = u32::from(route == Route::Layered);
            (*e).hwnd = hwnd as u64;
            (*e).old_ex = old_ex as i64;
            (*e).pid = pid;
            (*e).born = born;
            (*e).deadline = deadline;
        }
        self.entries()[slot].state.store(HIDDEN, Ordering::Release);
        self.tell();
        Some(slot)
    }

    /// Takes `slot` off the table without revealing (its hide failed).
    fn forget(&self, slot: usize) {
        self.entries()[slot].state.store(FREE, Ordering::Release);
        self.tell();
    }

    /// Reveals the window in `slot` if it's still hidden and nobody else is
    /// revealing it: true if this did.
    fn reveal_slot(&self, slot: usize, views: Option<&Views>) -> bool {
        let e = &self.entries()[slot];
        if e.state.compare_exchange(HIDDEN, REVEALING, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            return false;
        }
        let (hwnd, route, old_ex, pid, born) = (e.hwnd as isize, e.route, e.old_ex as isize, e.pid, e.born);
        if identity(hwnd) == Some((pid, born)) {
            if route == 1 {
                restore_style(hwnd, old_ex);
            } else if let Some(views) = views {
                views.uncloak(hwnd);
            }
        }
        e.state.store(FREE, Ordering::Release);
        self.tell();
        true
    }

    /// Reveals every window written down; how many.
    pub fn reveal_all(&self, views: Option<&Views>) -> usize {
        (0..SLOTS).filter(|&slot| self.reveal_slot(slot, views)).count()
    }

    /// Reveals every window past its deadline at `now` (`GetTickCount64`);
    /// how many, and the next deadline still to come.
    pub fn reveal_overdue(&self, views: Option<&Views>, now: u64) -> (usize, Option<u64>) {
        let mut revealed = 0;
        let mut next: Option<u64> = None;
        for (slot, e) in self.entries().iter().enumerate() {
            if e.state.load(Ordering::Acquire) != HIDDEN {
                continue;
            }
            let deadline = e.deadline;
            if deadline <= now {
                revealed += usize::from(self.reveal_slot(slot, views));
            } else {
                next = Some(next.map_or(deadline, |n| n.min(deadline)));
            }
        }
        (revealed, next)
    }

    /// How many windows are written down as hidden.
    pub fn hidden(&self) -> usize {
        self.entries().iter().filter(|e| e.state.load(Ordering::Acquire) == HIDDEN).count()
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        use windows::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        // SAFETY: handles and the view made in `open`, let go of once.
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.shared as *mut c_void });
            let _ = CloseHandle(self.mapping);
            let _ = CloseHandle(self.file);
            if !self.changed.is_invalid() {
                let _ = CloseHandle(self.changed);
            }
        }
    }
}

/// `GetTickCount64`: the clock deadlines are on, the same in every process.
pub fn ticks() -> u64 {
    // SAFETY: no arguments.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// A window's process and when that process started (100 ns since 1601).
fn identity(hwnd: isize) -> Option<(u32, u64)> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};
    let window = HWND(hwnd as *mut _);
    let mut pid = 0u32;
    // SAFETY: plain queries and a process handle closed here.
    unsafe {
        if !IsWindow(Some(window)).as_bool() {
            return None;
        }
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut made, mut ended, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let read = GetProcessTimes(process, &mut made, &mut ended, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(process);
        read.then(|| (pid, (u64::from(made.dwHighDateTime) << 32) | u64::from(made.dwLowDateTime)))
    }
}

fn ex_style(hwnd: isize) -> isize {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW};
    // SAFETY: a plain query.
    unsafe { GetWindowLongPtrW(HWND(hwnd as *mut _), GWL_EXSTYLE) }
}

const LAYERED: isize = windows::Win32::UI::WindowsAndMessaging::WS_EX_LAYERED.0 as isize;

/// The extended style to put back on a window made see-through from `old`,
/// now `now`: `old` itself if nothing else changed, else what it is now
/// without the layering Project Night Sky added (the app changed something meanwhile,
/// and that stays).
pub fn style_back(old: isize, now: isize) -> isize {
    if now == old | LAYERED { old } else { now & !LAYERED }
}

fn restore_style(hwnd: isize, old: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, SetWindowLongPtrW};
    let back = style_back(old, ex_style(hwnd));
    // SAFETY: a style change on a window whose identity was checked.
    unsafe { SetWindowLongPtrW(HWND(hwnd as *mut _), GWL_EXSTYLE, back) };
}

/// Whether a window is a UWP app's frame, which stops painting while cloaked.
pub fn is_frame(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut name = [0u16; 32];
    // SAFETY: reads the class name into a local buffer.
    let n = unsafe { GetClassNameW(HWND(hwnd as *mut _), &mut name) } as usize;
    String::from_utf16_lossy(&name[..n]) == "ApplicationFrameWindow"
}

/// Whether a window is cloaked by anyone (another desktop, the app itself).
pub fn cloaked(hwnd: isize) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut cloaked = 0u32;
    // SAFETY: reads into a local.
    unsafe {
        let _ = DwmGetWindowAttribute(HWND(hwnd as *mut _), DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
    }
    cloaked != 0
}

/// Whether a window is cloaked only as Windows cloaks every window for a
/// few ms as it first shows (the shell's reason alone, on this desktop),
/// not because it's on another desktop or its app is keeping it hidden.
pub fn launching(hwnd: isize) -> bool {
    use windows::Win32::Graphics::Dwm::{DWM_CLOAKED_SHELL, DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut cloaked = 0u32;
    // SAFETY: reads into a local.
    unsafe {
        let _ = DwmGetWindowAttribute(HWND(hwnd as *mut _), DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
    }
    cloaked == DWM_CLOAKED_SHELL && crate::desktops::on_this_desktop(hwnd)
}

/// A window hidden by [`Hider::hide`], until [`Hider::reveal`].
#[derive(Debug)]
pub struct Hidden {
    pub hwnd: isize,
    pub route: Route,
    slot: usize,
    old_ex: isize,
}

/// Hides windows and reveals them, writing each down first.
pub struct Hider {
    views: Option<Views>,
    /// When Explorer's collection was last asked for.
    asked: std::time::Instant,
    table: Option<Table>,
}

impl Hider {
    /// With Explorer's views (made on this thread: COM must be set up on
    /// it) and the table at `path`, named `name`.
    pub fn new(path: &Path, name: &str) -> Self {
        Self { views: Views::new(), asked: std::time::Instant::now(), table: Table::open(path, name) }
    }

    /// Whether anything can be hidden: the table is there (nothing is hidden
    /// without being written down).
    pub fn ready(&self) -> bool {
        self.table.is_some()
    }

    pub fn table(&self) -> Option<&Table> {
        self.table.as_ref()
    }

    /// Hides `hwnd` for at most `limit_ms` (never more than [`DEADLINE_MS`]):
    /// written down first, then hidden. None if it can't be (no table, a
    /// window already cloaked or gone, or both routes refused).
    pub fn hide(&mut self, hwnd: isize, how: How, limit_ms: u64) -> Option<Hidden> {
        let table = self.table.as_ref()?;
        // A window just shown may still be under the shell's brief cloak:
        // see-through, it stays hidden after that lifts.
        if cloaked(hwnd) && !(how == How::New && launching(hwnd)) {
            return None;
        }
        let deadline = ticks() + limit_ms.min(DEADLINE_MS);
        let old_ex = ex_style(hwnd);
        let layered_ok = old_ex & LAYERED == 0;
        let try_layered = |table: &Table| -> Option<Hidden> {
            if !layered_ok {
                return None;
            }
            let slot = table.record(hwnd, Route::Layered, old_ex, deadline)?;
            if see_through(hwnd, old_ex) {
                Some(Hidden { hwnd, route: Route::Layered, slot, old_ex })
            } else {
                table.forget(slot);
                None
            }
        };
        if how == How::SeeThrough || (how == How::Suited && is_frame(hwnd)) {
            if let Some(hidden) = try_layered(table) {
                return Some(hidden);
            }
        }
        // Explorer wasn't up when the collection was asked for: again, now
        // and then.
        if how != How::SeeThrough && self.views.is_none() && self.asked.elapsed() >= VIEWS_AGAIN {
            self.asked = std::time::Instant::now();
            self.views = Views::new();
        }
        if self.views.is_some() && how != How::SeeThrough {
            let slot = table.record(hwnd, Route::Cloak, old_ex, deadline)?;
            let tries = if how == How::New { 20 } else { 1 };
            let mut asked_again = false;
            let mut i = 0;
            while i < tries {
                let Some(views) = self.views.as_ref() else { break };
                let done = views.set_cloak(hwnd, CLOAK_KIND, 2);
                if done.is_ok() {
                    return Some(Hidden { hwnd, route: Route::Cloak, slot, old_ex });
                }
                if gone(done) && !asked_again {
                    // Explorer restarted since: a new collection, and the
                    // same try again with it.
                    asked_again = true;
                    self.asked = std::time::Instant::now();
                    self.views = Views::new();
                    continue;
                }
                i += 1;
                if i < tries {
                    spin_us(500);
                }
            }
            table.forget(slot);
        }
        if how == How::New { try_layered(table) } else { None }
    }

    /// Cloaks a window hidden by the cloak again, when something else lifted
    /// it (Windows' end of its own brief cloak of a new window lifts ours
    /// too). False if it isn't hidden by us any more, or wasn't cloaked.
    pub fn cloak_again(&mut self, hidden: &Hidden) -> bool {
        if hidden.route != Route::Cloak || cloaked(hidden.hwnd) {
            return false;
        }
        let Some(table) = self.table.as_ref() else { return false };
        if table.entries()[hidden.slot].state.load(Ordering::Acquire) != HIDDEN {
            return false;
        }
        self.views.as_ref().is_some_and(|views| views.set_cloak(hidden.hwnd, CLOAK_KIND, 2).is_ok())
    }

    /// Brings a hidden window back the way it was hidden. False if it was
    /// already back (the guard's deadline came first).
    pub fn reveal(&mut self, hidden: Hidden) -> bool {
        let Some(table) = self.table.as_ref() else { return false };
        let e = &table.entries()[hidden.slot];
        if e.hwnd as isize != hidden.hwnd || e.state.compare_exchange(HIDDEN, REVEALING, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            return false;
        }
        match hidden.route {
            Route::Layered => restore_style(hidden.hwnd, hidden.old_ex),
            Route::Cloak => {
                if let Some(views) = self.views.as_ref() {
                    if !views.uncloak(hidden.hwnd) {
                        // Explorer restarted since: a new collection, and again.
                        self.views = Views::new();
                        if let Some(views) = self.views.as_ref() {
                            views.uncloak(hidden.hwnd);
                        }
                    }
                }
            }
        }
        e.state.store(FREE, Ordering::Release);
        table.tell();
        true
    }

    /// Reveals whatever an earlier run left hidden (it died, and so did its
    /// guard); how many.
    pub fn sweep(&self) -> usize {
        self.table.as_ref().map_or(0, |t| t.reveal_all(self.views.as_ref()))
    }

    /// Reveals what's past its deadline; how many.
    pub fn overdue(&self) -> usize {
        self.table.as_ref().map_or(0, |t| t.reveal_overdue(self.views.as_ref(), ticks()).0)
    }
}

/// Makes `hwnd` see-through from `old` (not layered): true if it took.
fn see_through(hwnd: isize, old: isize) -> bool {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW};
    let window = HWND(hwnd as *mut _);
    // SAFETY: style and layering calls on another app's window; an
    // administrator's refuses them (error 5) and nothing changes.
    unsafe {
        SetWindowLongPtrW(window, GWL_EXSTYLE, old | LAYERED);
        if ex_style(hwnd) & LAYERED == 0 {
            return false;
        }
        if SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA).is_err() {
            SetWindowLongPtrW(window, GWL_EXSTYLE, old);
            return false;
        }
    }
    true
}

/// Waits `us` microseconds, spinning (a retry within one frame).
fn spin_us(us: u64) {
    let until = std::time::Instant::now() + std::time::Duration::from_micros(us);
    while std::time::Instant::now() < until {
        std::hint::spin_loop();
    }
}

/// Reveals every window written down in the table at `path` (an earlier
/// run's, or a run that just ended); how many. Nothing is made when there's
/// no table yet. Explorer's views are asked for on a thread of its own, so
/// the caller's COM is left as it is.
pub fn reveal_left(path: &Path, name: &str) -> usize {
    if !path.exists() {
        return 0;
    }
    let Some(table) = Table::open(path, name) else { return 0 };
    if table.hidden() == 0 {
        return 0;
    }
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: COM for this short thread, for Explorer's views.
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
            let views = Views::new();
            let revealed = table.reveal_all(views.as_ref());
            drop(views);
            revealed
        })
        .join()
        .unwrap_or(0)
    })
}

/// The guard: reveals what the process `pid` hid once it's gone, and any
/// window it left hidden past its deadline meanwhile. Explorer's views are
/// made first, so nothing waits on them when it counts. Returns how many it
/// revealed at the end.
pub fn guard(path: &Path, name: &str, pid: u32) -> usize {
    use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForMultipleObjects};
    // SAFETY: COM for this thread, for Explorer's views.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Some(table) = Table::open(path, name) else { return 0 };
    let mut views = Views::new();
    // SAFETY: a handle to wait on, closed at the end.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return table.reveal_all(views.as_ref());
    };
    // Explorer may have restarted since its views were had: new ones.
    let fresh = |views: &mut Option<Views>| {
        if views.as_ref().is_none_or(|v| !v.connected()) {
            *views = Views::new();
        }
    };
    loop {
        if table.hidden() > 0 {
            fresh(&mut views);
        }
        let (_, next) = table.reveal_overdue(views.as_ref(), ticks());
        let wait = next.map_or(INFINITE, |at| at.saturating_sub(ticks()).clamp(1, u64::from(u32::MAX - 1)) as u32);
        let handles = [process, table.changed()];
        let count = if table.changed().is_invalid() { 1 } else { 2 };
        // SAFETY: waits on our own handles.
        let woke = unsafe { WaitForMultipleObjects(&handles[..count], false, wait) };
        if woke == WAIT_OBJECT_0 {
            break;
        }
        if woke != WAIT_TIMEOUT && woke.0 != WAIT_OBJECT_0.0 + 1 {
            break;
        }
    }
    // SAFETY: our own handle.
    let _ = unsafe { CloseHandle(process) };
    if table.hidden() > 0 {
        fresh(&mut views);
    }
    let revealed = table.reveal_all(views.as_ref());
    if revealed > 0 && views.is_none() {
        // Explorer's views were never had: once more with new ones.
        return revealed + table.reveal_all(Views::new().as_ref());
    }
    revealed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("nightsky-hide-{name}-{}.bin", std::process::id()))
    }

    /// A collection whose Explorer restarted answers with RPC errors: those
    /// ask for a new one. A window Explorer has no view of, or a bad
    /// argument, is the window's own failure and never does.
    #[test]
    fn only_a_gone_explorer_asks_for_its_views_again() {
        for code in [0x8001_0108u32, 0x8001_0007, 0x8001_0012, 0x8004_01FD, 0x8007_06BA, 0x8007_06BE, 0x8007_06BF] {
            assert!(gone(HRESULT(code as i32)), "{code:#x}");
        }
        for code in [0x8000_4005u32, 0x8007_0057, 0x8000_4002, 0x8002_802B, 0] {
            assert!(!gone(HRESULT(code as i32)), "{code:#x}");
        }
    }

    /// Explorer here answers a live collection: connected, and a window it
    /// has no view of fails without looking gone.
    #[test]
    #[ignore = "live: asks Explorer"]
    fn a_live_collection_is_connected() {
        // SAFETY: COM for this test thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let views = Views::new().expect("Explorer's views");
        assert!(views.connected());
        let missing = views.set_cloak(0x0BAD_0BAD, CLOAK_KIND, 0);
        assert!(missing.is_err() && !gone(missing), "{missing:?}");
    }

    #[test]
    fn a_see_through_window_gets_its_own_style_back() {
        let old = 0x0000_0100;
        assert_eq!(style_back(old, old | LAYERED), old, "nothing else changed: exactly the old style");
        // The app took on the topmost style meanwhile: that stays, the layering goes.
        assert_eq!(style_back(old, old | LAYERED | 0x8), old | 0x8);
        // Somebody already took the layering off.
        assert_eq!(style_back(old, old), old);
    }

    /// The table: written before a hide, freed by a reveal, deadlines
    /// reported, and nothing left for a window that's gone. No window is
    /// touched (the handles are made up, and none of them is a window).
    #[test]
    fn hidden_windows_are_written_down_and_let_go() {
        let path = scratch("table");
        let name = format!("NightSky-hide-check-{}", std::process::id());
        let table = Table::open(&path, &name).expect("the table opens");
        assert_eq!(table.hidden(), 0);
        // A made-up handle is no window: nothing is written for it.
        assert!(table.record(0x1234_5678, Route::Cloak, 0, ticks() + 1000).is_none());
        // Our own console-less test has no window; write an entry by hand.
        let e = table.entry_mut(3);
        // SAFETY: a slot of the check's own table.
        unsafe {
            (*e).hwnd = 0x1111;
            (*e).deadline = 500;
            (*e).pid = 1;
        }
        table.entries()[3].state.store(HIDDEN, Ordering::Release);
        let e = table.entry_mut(9);
        // SAFETY: as above.
        unsafe {
            (*e).hwnd = 0x2222;
            (*e).deadline = 900;
        }
        table.entries()[9].state.store(HIDDEN, Ordering::Release);
        assert_eq!(table.hidden(), 2);
        // Another process sees the same table.
        let again = Table::open(&path, &name).expect("opened twice");
        assert_eq!(again.hidden(), 2);
        // At 600 the first is overdue: let go (its window is gone, so nothing
        // is done to any window), the second's deadline is next.
        assert_eq!(again.reveal_overdue(None, 600), (1, Some(900)));
        assert_eq!(table.hidden(), 1);
        assert_eq!(table.reveal_all(None), 1);
        assert_eq!(table.hidden(), 0);
        assert_eq!(table.reveal_all(None), 0, "nothing twice");
        drop(again);
        drop(table);
        let _ = std::fs::remove_file(path);
    }

    /// Live (run by hand): a window just shown is cloaked; when Windows
    /// lifts its own brief cloak of a new window and ours with it, it's
    /// cloaked again, and it comes back as it was. One plain window of this
    /// check's own, for a moment.
    #[test]
    #[ignore = "shows a window on the real screen"]
    fn a_new_window_stays_hidden_and_comes_back_as_it_was() {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SW_SHOWNOACTIVATE, ShowWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
        use windows::core::w;
        // SAFETY: COM on this thread for the views; one window of ours, destroyed at the end.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("Project Night Sky hide check"), WS_OVERLAPPEDWINDOW, 300, 300, 500, 360, None, None, None, None).expect("a window");
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let hwnd = window.0 as isize;
            let before = ex_style(hwnd);
            let path = scratch("new");
            let mut hider = Hider::new(&path, &format!("NightSky-hide-new-{}", std::process::id()));
            let hidden = hider.hide(hwnd, How::New, 500).expect("hidden");
            assert_eq!(hidden.route, Route::Cloak, "cloaked: quick, and the app isn't waited for");
            // Windows' own cloak of a window just shown lifts by itself.
            // (Its first paint is what lifts it: the window's messages are read meanwhile.)
            let until = std::time::Instant::now() + std::time::Duration::from_millis(300);
            let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
            while std::time::Instant::now() < until {
                while windows::Win32::UI::WindowsAndMessaging::PeekMessageW(&mut msg, None, 0, 0, windows::Win32::UI::WindowsAndMessaging::PM_REMOVE).as_bool() {
                    let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                    windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let lifted = !cloaked(hwnd);
            eprintln!("Windows lifted ours with its own: {lifted}");
            if lifted {
                assert!(hider.cloak_again(&hidden), "cloaked again");
            }
            assert!(cloaked(hwnd), "hidden till it's revealed");
            assert!(!hider.cloak_again(&hidden), "nothing to do while it's cloaked");
            assert!(hider.reveal(hidden));
            assert_eq!(ex_style(hwnd), before, "its own style back");
            let _ = DestroyWindow(window);
            drop(hider);
            let _ = std::fs::remove_file(path);
        }
    }

    /// Live (run by hand): a File Explorer window, hidden as it shows as
    /// Project Night Sky's open does, stays hidden when Explorer lifts the cloak a few
    /// ms in: it's cloaked again. Opens one Explorer window of an empty
    /// folder of the check's own, and closes it.
    #[test]
    #[ignore = "opens a File Explorer window on the real screen"]
    fn an_explorer_window_stays_hidden_through_its_start() {
        use crate::window_motion::{Happened, heard_now, watch_shows};
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetClassNameW, InternalGetWindowText, MSG, PM_REMOVE, PeekMessageW, PostMessageW, TranslateMessage, WM_CLOSE};
        let name = format!("nightsky-hide-check-{}", std::process::id());
        let folder = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(&folder).unwrap();
        // SAFETY: COM on this thread for the views.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let path = scratch("explorer");
        let mut hider = Hider::new(&path, &format!("NightSky-hide-explorer-{}", std::process::id()));
        let _shows = watch_shows(false);
        std::process::Command::new("explorer.exe").arg(&folder).spawn().unwrap();
        let pump = || {
            let mut msg = MSG::default();
            // SAFETY: this thread's own queue.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        };
        let ours = |hwnd: isize| {
            let (mut class, mut title) = ([0u16; 64], [0u16; 256]);
            // SAFETY: reads into local buffers.
            let (c, t) = unsafe { (GetClassNameW(HWND(hwnd as *mut _), &mut class), InternalGetWindowText(HWND(hwnd as *mut _), &mut title)) };
            String::from_utf16_lossy(&class[..c as usize]) == "CabinetWClass" && String::from_utf16_lossy(&title[..t as usize]).starts_with(&name)
        };
        let started = std::time::Instant::now();
        let mut hidden = None;
        while hidden.is_none() && started.elapsed() < std::time::Duration::from_secs(90) {
            pump();
            for e in heard_now() {
                if e.what == Happened::Shown && hidden.is_none() && ours(e.hwnd) {
                    hidden = Some(hider.hide(e.hwnd, How::New, 900).expect("hidden as it shows"));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let hidden = hidden.expect("the Explorer window showed");
        let hwnd = hidden.hwnd;
        eprintln!("route {:?}", hidden.route);
        let (mut again, mut seen_bare) = (0, 0);
        let held = std::time::Instant::now();
        while held.elapsed() < std::time::Duration::from_millis(500) {
            pump();
            for e in heard_now() {
                if e.what == Happened::Uncloaked && e.hwnd == hwnd && hider.cloak_again(&hidden) {
                    again += 1;
                }
            }
            if hidden.route == Route::Cloak && !cloaked(hwnd) {
                seen_bare += 1;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        eprintln!("cloaked again {again} times; seen uncloaked in {seen_bare} samples (2 ms apart)");
        let still = cloaked(hwnd);
        assert!(hider.reveal(hidden));
        // SAFETY: asks the check's own Explorer window to close.
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        drop(hider);
        let _ = std::fs::remove_file(path);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _ = std::fs::remove_dir(&folder);
        assert!(still, "still hidden at the end of its hold");
        assert!(seen_bare <= 2, "uncloaked for at most a moment: {seen_bare} samples");
    }

    /// An earlier run's table survives it, on disk.
    #[test]
    fn the_table_outlives_the_run_that_wrote_it() {
        let path = scratch("outlives");
        let name = format!("NightSky-hide-outlives-{}", std::process::id());
        {
            let table = Table::open(&path, &name).unwrap();
            let e = table.entry_mut(0);
            // SAFETY: a slot of the check's own table.
            unsafe { (*e).hwnd = 0x3333 };
            table.entries()[0].state.store(HIDDEN, Ordering::Release);
        }
        let table = Table::open(&path, &name).unwrap();
        assert_eq!(table.hidden(), 1, "still written down after every handle closed");
        assert_eq!(table.reveal_all(None), 1);
        drop(table);
        let _ = std::fs::remove_file(path);
    }
}
