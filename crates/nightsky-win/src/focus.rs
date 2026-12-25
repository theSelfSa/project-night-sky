//! The focused window: its executable name and title.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId};
use windows::core::{BOOL, PWSTR};

/// Full executable path of a process.
pub fn path_of(pid: u32) -> Option<String> {
    let path = image(pid)?;
    if !moved_away(&path) {
        return Some(path);
    }
    Some(crate::process::start_name(pid).map_or_else(|| path.clone(), |name| put_back(&path, &name)))
}

/// Where a process's file is now.
fn image(pid: u32) -> Option<String> {
    // SAFETY: limited-information access works on most processes, elevated ones
    // included; the handle is closed before returning.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// A process's file name, from the process alone: nothing when it can't be
/// opened, or its file was moved while it runs and so no longer says.
pub(crate) fn image_name(pid: u32) -> Option<String> {
    let path = image(pid).filter(|p| !moved_away(p))?;
    path.rsplit('\\').next().map(str::to_string)
}

/// A program that updated itself while it ran (Firefox, Zen, Thunderbird and
/// their kind) has its running file moved into a `tobedeleted` folder under a
/// made-up name such as `moz89e86223-…`, and Windows names that file until the
/// program restarts. Any running file not named `.exe` has been moved so.
fn moved_away(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.contains(r"\tobedeleted\") || !lower.ends_with(".exe")
}

/// Where the program's file is again: its name when it started, in the folder
/// it was moved out of (the one holding `tobedeleted`).
fn put_back(path: &str, name: &str) -> String {
    let lower = path.to_lowercase();
    let folder = match lower.rfind(r"\tobedeleted\") {
        Some(at) => &path[..at],
        None => path.rsplit_once('\\').map_or("", |(dir, _)| dir),
    };
    if folder.is_empty() { name.to_string() } else { format!("{folder}\\{name}") }
}

/// Asks whether the keyboard focus is in a password box, as UI Automation
/// reports it. An app can take its time answering or never answer, so that's
/// done on one thread kept for it: a hung app holds that thread and no other.
pub struct PasswordAsker {
    asks: std::sync::mpsc::Sender<usize>,
    /// The thread is still on the last question.
    waiting: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl PasswordAsker {
    /// `answer(question, password)` is called on that thread. Not knowing
    /// counts as a password: learning from one would be worse than missing a word.
    pub fn start(answer: impl Fn(usize, bool) + Send + 'static) -> Self {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
        use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
        let (asks, inbox) = std::sync::mpsc::channel();
        let waiting = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let free = waiting.clone();
        let _ = std::thread::Builder::new().name("nightsky-password".into()).spawn(move || {
            // SAFETY: COM for this thread, which keeps its object until it ends.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let automation = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER);
                for question in inbox {
                    let password = automation.clone().and_then(|uia| uia.GetFocusedElement()).and_then(|element| element.CurrentIsPassword()).map_or(true, |p| p.as_bool());
                    free.store(false, std::sync::atomic::Ordering::Release);
                    answer(question, password);
                }
            }
        });
        Self { asks, waiting }
    }

    /// Asks; false when it can't be asked, because the last question is still
    /// waiting on an app. Only one is ever out, so they can't pile up.
    pub fn ask(&self, question: usize) -> bool {
        !self.waiting.swap(true, std::sync::atomic::Ordering::AcqRel) && self.asks.send(question).is_ok()
    }
}

/// Executable file name of a process, e.g. `Code.exe`.
pub fn exe_of(pid: u32) -> Option<String> {
    path_of(pid).and_then(|p| p.rsplit('\\').next().map(str::to_string))
}

/// A full-screen window from a game library folder (Steam, Epic, Xbox…):
/// borderless games never report exclusive full screen.
pub fn looks_like_game(hwnd: isize) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: plain window and monitor queries with initialised out structs.
    let full_screen = unsafe {
        let mut window = RECT::default();
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetWindowRect(hwnd, &mut window).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
            && window.left <= info.rcMonitor.left
            && window.top <= info.rcMonitor.top
            && window.right >= info.rcMonitor.right
            && window.bottom >= info.rcMonitor.bottom
    };
    if !full_screen {
        return false;
    }
    let path = path_of(pid_of(hwnd)).unwrap_or_default().to_lowercase();
    ["\\steamapps\\common\\", "\\epic games\\", "\\xboxgames\\", "\\riot games\\", "\\gog galaxy\\games\\", "\\ea games\\", "\\ubisoft game launcher\\games\\", "\\battle.net\\", "\\games\\"]
        .iter()
        .any(|dir| path.contains(dir))
}

/// The name a program gives itself, as the taskbar shows it. Remembered, since
/// a program's file doesn't change while it runs.
pub fn description(path: &str) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static KNOWN: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let mut known = KNOWN.get_or_init(Mutex::default).lock().unwrap_or_else(|p| p.into_inner());
    known.entry(path.to_string()).or_insert_with(|| read_description(path)).clone()
}

fn read_description(path: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GET_FILE_VERSION_INFO_FLAGS, GetFileVersionInfoExW, GetFileVersionInfoSizeExW, VerQueryValueW};
    use windows::core::{HSTRING, w};
    const NEUTRAL: GET_FILE_VERSION_INFO_FLAGS = GET_FILE_VERSION_INFO_FLAGS(0x02); // FILE_VER_GET_NEUTRAL: every language
    let file = HSTRING::from(path);
    // SAFETY: the buffer is the size Windows asked for and outlives every
    // pointer VerQueryValueW returns into it, which are read within its lengths.
    unsafe {
        let size = GetFileVersionInfoSizeExW(NEUTRAL, &file, std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoExW(NEUTRAL, &file, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut found, mut len) = (std::ptr::null_mut(), 0u32);
        VerQueryValueW(data.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut found, &mut len).ok().ok()?;
        if (len as usize) < 4 {
            return None;
        }
        let pair = std::slice::from_raw_parts(found.cast::<u16>(), 2);
        let key = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", pair[0], pair[1]));
        VerQueryValueW(data.as_ptr().cast(), &key, &mut found, &mut len).ok().ok()?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(found.cast::<u16>(), len as usize));
        let name = text.trim_end_matches('\0').trim().to_string();
        (!name.is_empty()).then_some(name)
    }
}

/// The program that owns a window.
pub fn path_of_window(hwnd: isize) -> Option<String> {
    path_of(pid_of(HWND(hwnd as _)))
}

/// The process of the app in a window: a Store app's own, not the frame
/// Windows puts round it.
pub fn app_pid(hwnd: isize) -> u32 {
    app_process(HWND(hwnd as *mut _))
}

/// When a window's process started, as a count that only goes up.
pub fn started(hwnd: isize) -> Option<u64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    // SAFETY: limited-information access is enough for the times; the handle
    // is closed before returning.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid_of(HWND(hwnd as _))).ok()?;
        let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
    }
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: writes the window's process id into `pid`.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: the buffer length is passed with the buffer.
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

/// Store apps live inside ApplicationFrameHost; their real process owns a child window.
fn uwp_child_exe(frame: HWND, frame_pid: u32) -> Option<String> {
    uwp_child(frame, frame_pid).and_then(exe_of)
}

/// The process of the Store app a frame window holds.
fn uwp_child(frame: HWND, frame_pid: u32) -> Option<u32> {
    struct Search {
        frame_pid: u32,
        found: u32,
    }
    unsafe extern "system" fn visit(child: HWND, param: LPARAM) -> BOOL {
        // SAFETY: `param` points at the `Search` below for the whole enumeration.
        let search = unsafe { &mut *(param.0 as *mut Search) };
        let pid = pid_of(child);
        if pid != search.frame_pid {
            search.found = pid;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut search = Search { frame_pid, found: 0 };
    // SAFETY: the callback only touches `search`, which outlives the call.
    unsafe {
        let _ = EnumChildWindows(Some(frame), Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    (search.found != 0).then_some(search.found)
}

/// The app id Windows gives a packaged app's process (Store apps, and desktop
/// apps installed as packages, such as Slack or Spotify), as the taskbar
/// groups their windows by it.
pub fn package_app_id(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    // SAFETY: the buffer's length is passed with it; the handle is closed here.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let found = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buf.as_mut_ptr())));
        let _ = CloseHandle(process);
        (found == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1).min(buf.len())])).filter(|s| !s.is_empty())
    }
}

/// The process behind a window as the taskbar sees it: for a Store app's frame,
/// the app inside it, not the frame host.
fn app_process(hwnd: HWND) -> u32 {
    let pid = pid_of(hwnd);
    if exe_of(pid).is_some_and(|e| e.eq_ignore_ascii_case("ApplicationFrameHost.exe")) {
        return uwp_child(hwnd, pid).unwrap_or(pid);
    }
    pid
}

/// A window's app id as the taskbar finds it: the one the window names, else
/// its app's package, else File Explorer's for a folder window, which the shell
/// groups under Explorer's id without the window naming it.
pub fn app_id_of_window(hwnd: isize) -> Option<String> {
    window_app_id(hwnd).or_else(|| package_app_id(app_process(HWND(hwnd as *mut _)))).or_else(|| folder_window(hwnd).then(|| EXPLORER.to_string()))
}

/// A Store app's window on the taskbar, by its package's family name (as
/// Windows names it for the microphone): the window, and the app's full id.
pub fn package_window(family: &str) -> Option<(isize, String)> {
    let prefix = format!("{}!", family.to_ascii_lowercase());
    taskbar_windows().into_iter().find_map(|w| {
        let id = w.app_id.clone().filter(|id| id.to_ascii_lowercase().starts_with(&prefix))?;
        Some((w.hwnd, id))
    })
}

/// File Explorer's app id, as its pins and Start menu entry name it.
pub const EXPLORER: &str = "Microsoft.Windows.Explorer";

/// A File Explorer folder window: Explorer's own class, in Explorer.
fn folder_window(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut class = [0u16; 32];
    // SAFETY: the buffer's length is passed with it.
    let len = unsafe { GetClassNameW(HWND(hwnd as *mut _), &mut class) };
    String::from_utf16_lossy(&class[..len.max(0) as usize]) == "CabinetWClass" && exe_of(pid_of(HWND(hwnd as *mut _))).is_some_and(|e| e.eq_ignore_ascii_case("explorer.exe"))
}

/// A window's app id (AppUserModelID) as Windows media controls know it, if it
/// set one. Chrome, for example, uses a code like `F0DC299D809B9700`.
pub fn window_app_id(hwnd: isize) -> Option<String> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    // SAFETY: reads one property of a window; the returned string is freed here.
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(HWND(hwnd as *mut _)).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        id.filter(|s| !s.is_empty())
    }
}

/// Visible top-level windows of a process exe, as (handle, title, app id).
pub fn windows_of(exe: &str) -> Vec<(isize, String, Option<String>)> {
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible};
    struct Found {
        exe: String,
        list: Vec<(isize, String, Option<String>)>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> BOOL {
        // SAFETY: `param` points at the `Found` below for the whole enumeration.
        let found = unsafe { &mut *(param.0 as *mut Found) };
        // SAFETY: plain window queries.
        if unsafe { IsWindowVisible(hwnd) }.as_bool()
            && exe_of(pid_of(hwnd)).is_some_and(|e| e.eq_ignore_ascii_case(&found.exe))
        {
            let title = title_of(hwnd);
            if !title.is_empty() {
                found.list.push((hwnd.0 as isize, title, window_app_id(hwnd.0 as isize)));
            }
        }
        BOOL(1)
    }
    let mut found = Found { exe: exe.to_string(), list: Vec::new() };
    // SAFETY: the callback only touches `found`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut Found as isize));
    }
    found.list
}

/// A window Alt+Tab would offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchWindow {
    pub hwnd: isize,
    pub title: String,
    pub path: Option<String>,
    pub app_id: Option<String>,
    /// Its frame on screen, in pixels.
    pub at: (i32, i32, i32, i32),
    pub minimized: bool,
}

/// The windows you can switch to, the one you used last first.
pub fn switchable() -> Vec<SwitchWindow> {
    listed(false, false).into_iter().map(|(w, _)| w).collect()
}

/// The same on every virtual desktop: those on others are cloaked by the shell.
pub fn switchable_everywhere() -> Vec<SwitchWindow> {
    listed(false, true).into_iter().filter(|(w, here)| *here || crate::desktops::desktop_of(w.hwnd).is_some()).map(|(w, _)| w).collect()
}

/// The windows the taskbar has a button for, by its rule: visible, and either
/// asking for one (WS_EX_APPWINDOW) or owned by no other window and not a tool
/// window. A dialog over its window doesn't replace it, as it does in Alt+Tab.
/// https://learn.microsoft.com/en-us/windows/win32/shell/taskbar#managing-taskbar-buttons
pub fn taskbar_windows() -> Vec<SwitchWindow> {
    listed(true, false).into_iter().map(|(w, _)| w).collect()
}

/// The taskbar's windows on every virtual desktop, each with whether it's on
/// the one in front (or on all of them).
pub fn taskbar_windows_everywhere() -> Vec<(SwitchWindow, bool)> {
    listed(true, true)
        .into_iter()
        // Cloaked by the shell is on another desktop when Windows says which;
        // the shell cloaks a few other things too, which belong to none.
        .filter(|(w, here)| *here || crate::desktops::desktop_of(w.hwnd).is_some())
        .collect()
}

/// The window a Wallpaper Engine item poses in for its full-size picture
/// (the daemon's `wallpaper::pose`): past every screen's edge for a few
/// seconds, and never one of yours.
pub const POSING: &str = "Project Night Sky still";

pub fn posing(hwnd: HWND) -> bool {
    title_of(hwnd) == POSING
}

/// Windows as the taskbar or Alt+Tab lists them; with `everywhere`, those on
/// other desktops too (marked false).
fn listed(taskbar: bool, everywhere: bool) -> Vec<(SwitchWindow, bool)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetLastActivePopup, GetWindow, GetWindowLongW, IsIconic, IsWindowVisible, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    struct Found {
        taskbar: bool,
        everywhere: bool,
        list: Vec<(SwitchWindow, bool)>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> BOOL {
        // SAFETY: `param` points at the `Found` below for the whole enumeration.
        let found = unsafe { &mut *(param.0 as *mut Found) };
        // SAFETY: plain window queries with local out values.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let app = style & WS_EX_APPWINDOW.0 != 0;
            let tool = style & WS_EX_TOOLWINDOW.0 != 0 && !app;
            if tool || (style & WS_EX_NOACTIVATE.0 != 0 && !app) {
                return BOOL(1);
            }
            if found.taskbar {
                let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
                if owned && !app {
                    return BOOL(1);
                }
            } else {
                // As Alt+Tab does it: a window counts if it's the one its owner chain ends on.
                let mut walk = GetAncestor(hwnd, GA_ROOTOWNER);
                loop {
                    let popup = GetLastActivePopup(walk);
                    if popup == walk || IsWindowVisible(popup).as_bool() {
                        walk = popup;
                        break;
                    }
                    walk = popup;
                }
                if walk != hwnd {
                    return BOOL(1);
                }
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            // Cloaked by the shell (2) can be a window on another desktop.
            if cloaked != 0 && !(found.everywhere && cloaked == 2) {
                return BOOL(1);
            }
            let title = title_of(hwnd);
            if title.is_empty() || title == POSING {
                return BOOL(1);
            }
            let mut frame = RECT::default();
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut frame as *mut RECT).cast(), size_of::<RECT>() as u32);
            let window = SwitchWindow {
                hwnd: hwnd.0 as isize,
                title,
                path: path_of(app_process(hwnd)),
                app_id: app_id_of_window(hwnd.0 as isize),
                at: (frame.left, frame.top, frame.right, frame.bottom),
                minimized: IsIconic(hwnd).as_bool(),
            };
            found.list.push((window, cloaked == 0));
        }
        BOOL(1)
    }
    let mut found = Found { taskbar, everywhere, list: Vec::new() };
    // SAFETY: the callback only touches `found`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut Found as isize));
    }
    found.list
}

/// Visible, titled top-level windows as (exe, title), one per window.
pub fn top_windows() -> Vec<(String, String)> {
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GWL_EXSTYLE, GetWindowLongW, IsWindowVisible, WS_EX_TOOLWINDOW};
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> BOOL {
        // SAFETY: `param` points at the list below for the whole enumeration.
        let list = unsafe { &mut *(param.0 as *mut Vec<(String, String)>) };
        // SAFETY: plain window queries.
        let tool = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0 != 0;
        if unsafe { IsWindowVisible(hwnd) }.as_bool() && !tool {
            let title = title_of(hwnd);
            if !title.is_empty() {
                if let Some(exe) = exe_of(pid_of(hwnd)) {
                    list.push((exe, title));
                }
            }
        }
        BOOL(1)
    }
    let mut list = Vec::new();
    // SAFETY: the callback only touches `list`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// The front-most window of an app that is open: `target` is a program path
/// (matched by its file name), a shortcut (by the program and app id it gives
/// what it opens) or `shell:AppsFolder\<app id>` (by app id). Windows are
/// taken as the taskbar groups them, so a packaged app's window is found by its
/// package's app id even when the window names none. Shortcuts need COM on the
/// calling thread.
pub fn app_window(target: &str) -> Option<isize> {
    let (path, app_id) = what_opens(target);
    let exe = path.as_deref().and_then(|p| p.rsplit(['\\', '/']).next()).filter(|f| f.to_ascii_lowercase().ends_with(".exe")).map(str::to_string);
    if exe.is_none() && app_id.is_none() {
        return None;
    }
    taskbar_windows().into_iter().find(|w| is_of(w, app_id.as_deref(), exe.as_deref())).map(|w| w.hwnd)
}

/// The program and app id behind something an app is opened by.
fn what_opens(target: &str) -> (Option<String>, Option<String>) {
    let lower = target.to_ascii_lowercase();
    if lower.ends_with(".lnk") {
        return crate::dock::link_app(target);
    }
    // A program, even one listed as `shell:AppsFolder\{folder}\…\app.exe`.
    if lower.ends_with(".exe") {
        return (Some(target.to_string()), None);
    }
    (None, target.strip_prefix("shell:AppsFolder\\").map(str::to_string))
}

/// Whether a window is the app's: by app id, else by its program's file name.
fn is_of(window: &SwitchWindow, app_id: Option<&str>, exe: Option<&str>) -> bool {
    let by_id = app_id.is_some_and(|id| window.app_id.as_deref().is_some_and(|w| w.eq_ignore_ascii_case(id)));
    let by_exe = exe.is_some_and(|exe| window.path.as_deref().and_then(|p| p.rsplit(['\\', '/']).next()).is_some_and(|f| f.eq_ignore_ascii_case(exe)));
    by_id || by_exe
}

/// Brings a window to the front (restoring it when minimized), from a
/// process that is not in front itself: borrows the input state of the
/// window in front for the moment of the switch.
pub fn bring_forward(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    // A minimized window of another app flies out of the dock when window
    // motion takes it over, and is brought forward as it lands.
    // SAFETY: a plain query.
    let minimized = unsafe { IsIconic(HWND(hwnd as *mut _)) }.as_bool();
    if minimized && !crate::window::hung(HWND(hwnd as *mut _)) && !crate::window_motion::ours(hwnd) && crate::window_motion::ask(crate::window_motion::Ask::Restore(hwnd)) {
        return true;
    }
    bring_forward_now(hwnd)
}

/// Brings a window to the front as Project Night Sky's switcher and dock do: from
/// minimized it flies out of the dock ([`bring_forward`]); one that wasn't
/// minimized, and isn't in front already, arrives when window motion takes
/// it over (growing in and fading up as it comes to the front).
pub fn switch_to(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic};
    let window = HWND(hwnd as *mut _);
    // SAFETY: plain queries.
    let (minimized, front) = unsafe { (IsIconic(window).as_bool(), GetForegroundWindow() == window) };
    if !minimized && !front && !crate::window::hung(window) && !crate::window_motion::ours(hwnd) && crate::window_motion::ask(crate::window_motion::Ask::Arrive(hwnd)) {
        return true;
    }
    bring_forward(hwnd)
}

/// [`bring_forward`] at once, with no flight: for a caller that sends the
/// window keys or checks it's in front straight after (a flight lands only
/// after a third of a second).
pub fn bring_forward_now(hwnd: isize) -> bool {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, IsIconic, SW_RESTORE, SWP_ASYNCWINDOWPOS, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindowAsync, SwitchToThisWindow};
    let hwnd = HWND(hwnd as *mut _);
    if crate::window::hung(hwnd) {
        return false;
    }
    // SAFETY: window and thread-input calls on live handles; the threads are detached again.
    unsafe {
        // Windows refuses an ordinary program's restore of an administrator's
        // window (error 5). The switch the taskbar itself uses isn't refused,
        // and restores it as a click there would.
        if IsIconic(hwnd).as_bool() && !ShowWindowAsync(hwnd, SW_RESTORE).as_bool() {
            SwitchToThisWindow(hwnd, true);
        }
        let front = GetForegroundWindow();
        let front_thread = GetWindowThreadProcessId(front, None);
        let me = GetCurrentThreadId();
        // Joining the input of a hung window would hang this thread with it.
        let attached = front_thread != 0 && front_thread != me && !crate::window::hung(front) && AttachThreadInput(me, front_thread, true).as_bool();
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS);
        let ok = SetForegroundWindow(hwnd).as_bool();
        if attached {
            let _ = AttachThreadInput(me, front_thread, false);
        }
        ok
    }
}

/// Lets another program bring its own window to the front next, as far as
/// this one could itself.
pub fn let_forward(pid: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: a plain call with a process's number.
    pid != 0 && unsafe { AllowSetForegroundWindow(pid) }.is_ok()
}

/// Gives the keyboard to one of this program's own windows, already shown
/// at the top: as [`bring_forward`], without moving it in the order. (With
/// the front window's input joined, a move waits on that window's thread,
/// 8 to 26 ms; the window is already where it would go.) Called from
/// another thread than the window's, that thread's input is joined too:
/// Windows lets a program force the switch only once, after that only
/// within the input it's joined to.
pub fn take_forward(hwnd: isize) -> bool {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: window and thread-input calls on live handles; the threads are detached again.
    unsafe {
        let front = GetForegroundWindow();
        let front_thread = GetWindowThreadProcessId(front, None);
        let me = GetCurrentThreadId();
        let owner = GetWindowThreadProcessId(hwnd, None);
        // Joining the input of a hung window would hang this thread with it.
        let hung = crate::window::hung(front);
        let joins = |who: u32| who != 0 && front_thread != 0 && who != front_thread && !hung && AttachThreadInput(who, front_thread, true).as_bool();
        let attached = joins(me);
        let owner_attached = owner != me && joins(owner);
        let ok = SetForegroundWindow(hwnd).as_bool();
        if owner_attached {
            let _ = AttachThreadInput(owner, front_thread, false);
        }
        if attached {
            let _ = AttachThreadInput(me, front_thread, false);
        }
        ok
    }
}

/// A keyboard handover, as [`take_forward`], run on a thread of its own:
/// `done` gets its answer there. The switch waits on the thread of the
/// window in front (6 to 27 ms with a busy one), so this way the caller's
/// thread never waits on another program. Handovers run one at a time, in
/// the order they're asked. With no thread to run on, it's done here.
pub fn take_forward_soon(hwnd: isize, done: impl FnOnce(bool) + Send + 'static) {
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Mutex, OnceLock};
    type Job = (isize, Box<dyn FnOnce(bool) + Send>);
    static LANE: OnceLock<Option<Mutex<Sender<Job>>>> = OnceLock::new();
    let lane = LANE.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let spawned = std::thread::Builder::new().name("keyboard handover".into()).spawn(move || {
            // Joining another thread's input needs a message queue of its own.
            use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};
            let mut msg = MSG::default();
            // SAFETY: a local message, no window.
            let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
            for (hwnd, done) in rx {
                done(take_forward(hwnd));
            }
        });
        spawned.ok().map(|_| Mutex::new(tx))
    });
    let mut job: Job = (hwnd, Box::new(done));
    if let Some(Ok(tx)) = lane.as_ref().map(Mutex::lock) {
        match tx.send(job) {
            Ok(()) => return,
            Err(std::sync::mpsc::SendError(back)) => job = back,
        }
    }
    (job.1)(take_forward(job.0));
}

/// The focused window, if any: (handle as integer, exe, title).
pub fn foreground() -> Option<(isize, String, String)> {
    // SAFETY: no arguments.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    let pid = pid_of(hwnd);
    let mut exe = exe_of(pid).unwrap_or_default();
    if exe.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        if let Some(real) = uwp_child_exe(hwnd, pid) {
            exe = real;
        }
    }
    Some((hwnd.0 as isize, exe, title_of(hwnd)))
}

/// Process id of the focused window (0 if none).
pub fn foreground_pid() -> u32 {
    // SAFETY: no arguments.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() { 0 } else { pid_of(hwnd) }
}

/// A window's title now.
pub fn title(hwnd: isize) -> String {
    title_of(HWND(hwnd as *mut _))
}

/// The file name of the program a window belongs to (`chrome.exe`).
pub fn exe_of_window(hwnd: isize) -> String {
    exe_of(pid_of(HWND(hwnd as *mut _))).unwrap_or_default()
}

/// One program's visible windows with a title: (window, title, stays on top).
pub fn titled_windows_of(exe: &str) -> Vec<(isize, String, bool)> {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongW, WS_EX_TOPMOST};
    windows_of(exe)
        .into_iter()
        .map(|(hwnd, title, _)| {
            // SAFETY: a plain window query.
            let top = unsafe { GetWindowLongW(HWND(hwnd as *mut _), GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
            (hwnd, title, top)
        })
        .collect()
}

/// A window's class name (a Firefox or Zen pop-out is `MozillaDialogClass`,
/// every Chromium window `Chrome_WidgetWin_1`).
pub fn class(hwnd: isize) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 256];
    // SAFETY: the buffer outlives the call and its length is passed.
    let len = unsafe { GetClassNameW(HWND(hwnd as *mut _), &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

#[cfg(test)]
mod tests {
    use super::{SwitchWindow, is_of, what_opens};
    #[test]
    fn an_apps_window_is_found_by_app_id_or_program() {
        let window = |path: &str, id: Option<&str>| SwitchWindow { hwnd: 1, title: "t".into(), path: Some(path.into()), app_id: id.map(str::to_string), at: (0, 0, 0, 0), minimized: false };
        let slack = window("C:\\Program Files\\WindowsApps\\com.tinyspeck.slackdesktop_4.53.287.0_x64__8yrtsj140pw4g\\app\\Slack.exe", Some("com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack"));
        let (path, id) = what_opens("shell:AppsFolder\\com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack");
        assert_eq!(path, None);
        assert!(is_of(&slack, id.as_deref(), None), "a packaged app by its package's app id");
        let zen = window("C:\\Program Files\\Zen Browser\\zen.exe", None);
        assert!(is_of(&zen, None, Some("ZEN.exe")), "a program by its file name");
        assert!(!is_of(&zen, Some("com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack"), Some("vlc.exe")));
        assert_eq!(what_opens("C:\\Apps\\app.exe").0.as_deref(), Some("C:\\Apps\\app.exe"));
    }
    #[test]
    fn a_program_that_updated_while_running_keeps_its_name() {
        use super::{moved_away, put_back};
        let moved = r"C:\Program Files\Zen Browser\tobedeleted\moz89e86223-b9ae-4dcc-96e6-3b075bd8a109";
        assert!(moved_away(moved));
        assert_eq!(put_back(moved, "zen.exe"), r"C:\Program Files\Zen Browser\zen.exe");
        assert!(!moved_away(r"C:\Program Files\Zen Browser\zen.exe"));
        assert!(!moved_away(r"C:\Windows\System32\NOTEPAD.EXE"));
        assert_eq!(put_back(r"D:\apps\thing", "thing.exe"), r"D:\apps\thing.exe");
    }

    #[test]
    fn a_program_gives_its_own_name_and_a_missing_file_gives_none() {

        assert!(super::description(r"C:\Windows\explorer.exe").is_some());
        assert_eq!(super::description(r"C:\no\such\program.exe"), None);
    }

    #[test]
    #[ignore = "lists this PC's open windows"]
    fn windows_name_their_app_as_the_taskbar_does() {
        for w in super::switchable() {
            println!("{:?} | {:?} | {}", w.app_id, w.path.as_deref().and_then(|p| p.rsplit('\\').next()), w.title.chars().take(40).collect::<String>());
        }
    }
}

#[cfg(test)]
mod live_tests {
    #[test]
    #[ignore = "looks for this PC's open apps (prints only whether each was found)"]
    fn open_apps_are_found_as_the_apps_ring_asks_for_them() {
        // SAFETY: COM for this test thread, for shortcuts.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mut asks: Vec<String> = vec![r"shell:AppsFolder\com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack".into(), r"C:\Program Files\Zen Browser\zen.exe".into()];
        asks.extend(crate::dock::pinned().into_iter().map(|p| p.link));
        for ask in asks {
            let name = ask.rsplit(['\\', '!']).next().unwrap_or("").to_string();
            println!("{name}: {}", if super::app_window(&ask).is_some() { "found" } else { "not found" });
        }
    }
}
