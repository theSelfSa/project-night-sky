//! What the dock needs from Windows: the apps pinned to the taskbar, and the
//! taskbar out of the way. It's hidden for real, because auto-hide alone can be
//! overridden and still slides over the dock. A small guard process brings it
//! back if Project Night Sky ever stops without doing so.
//!
//! Explorer's auto-hide puts its taskbar back where it rests, shown and slid
//! down to the screen's edge, on a timer of its own: in pairs five seconds
//! apart, every twenty seconds (seen on build 26300, from Explorer's own
//! thread, with nothing on the PC changing). Shells that replace the taskbar
//! all live with it and hide it again. So the taskbar is hidden at the bottom
//! of the windows, where it stays (Explorer doesn't make it topmost again when
//! it shows it): shown for that moment, it's behind everything.

use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_NEW, ABM_REMOVE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, IShellLinkW, SHAppBarMessage, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOPMOST, IsWindowVisible, SWP_ASYNCWINDOWPOS,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, WS_EX_TOPMOST,
};
use windows::core::{BOOL, HSTRING, Interface};

/// An app pinned to the taskbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub name: String,
    /// The shortcut, which opens it and has its icon.
    pub link: String,
    /// The program it starts, to match its windows (Store apps have none).
    pub target: Option<String>,
    /// The app id it gives the windows it opens, when it names one.
    pub app_id: Option<String>,
}

/// A Start menu shortcut, as the taskbar finds it for a window by app id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub name: String,
    pub link: String,
}

/// The app id a shortcut gives what it opens, if it sets one.
fn app_id_of(link: &str) -> Option<String> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::UI::Shell::PropertiesSystem::{GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName};
    // SAFETY: reads one property of a file; the returned string is freed here.
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(link), None, GPS_DEFAULT).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        id.filter(|s| !s.is_empty())
    }
}

/// Every Start menu shortcut that names an app id, by that id. Needs COM on the
/// calling thread.
pub fn shortcuts() -> std::collections::HashMap<String, Shortcut> {
    fn walk(dir: &std::path::Path, depth: u8, found: &mut std::collections::HashMap<String, Shortcut>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 {
                    walk(&path, depth + 1, found);
                }
            } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                let link = path.display().to_string();
                if let Some(id) = app_id_of(&link) {
                    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    found.entry(id.to_lowercase()).or_insert(Shortcut { name, link });
                }
            }
        }
    }
    let mut found = std::collections::HashMap::new();
    for root in ["APPDATA", "PROGRAMDATA"] {
        if let Some(base) = std::env::var_os(root) {
            walk(&PathBuf::from(base).join("Microsoft\\Windows\\Start Menu\\Programs"), 0, &mut found);
        }
    }
    found
}

/// Where the taskbar keeps its pins, those that aren't shortcuts among them.
const TASKBAND: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Taskband";

/// The taskbar's pin list as Windows stores it. It changes whenever a pin does.
pub fn taskband() -> Vec<u8> {
    crate::registry::binary(TASKBAND, "Favorites").unwrap_or_default()
}

/// Which of `ids` (installed packaged apps) the taskbar has pinned. Windows
/// keeps no shortcut for these, only their app id in its pin list.
pub fn pinned_packages<'a>(taskband: &[u8], ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    ids.into_iter()
        .filter(|id| {
            let wide: Vec<u8> = id.encode_utf16().flat_map(u16::to_le_bytes).collect();
            !wide.is_empty() && taskband.windows(wide.len()).any(|w| w == wide.as_slice())
        })
        .collect()
}

fn pins_folder() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar"))
}

/// When the pinned apps last changed.
pub fn pins_changed() -> Option<std::time::SystemTime> {
    std::fs::metadata(pins_folder()?).ok()?.modified().ok()
}

fn target_of(link: &str) -> Option<String> {
    // SAFETY: COM objects on the calling (COM-initialised) thread; the buffer's length is passed with it.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = shell.cast().ok()?;
        file.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let mut path = [0u16; 512];
        let mut find = WIN32_FIND_DATAW::default();
        shell.GetPath(&mut path, &mut find, 0).ok()?;
        let len = path.iter().position(|c| *c == 0).unwrap_or(path.len());
        (len > 0).then(|| String::from_utf16_lossy(&path[..len]))
    }
}

/// What a shortcut opens: its program and the app id it gives its windows.
/// Needs COM on the calling thread.
pub fn link_app(link: &str) -> (Option<String>, Option<String>) {
    (target_of(link), app_id_of(link))
}

/// The taskbar's pinned apps, by name. Needs COM on the calling thread.
pub fn pinned() -> Vec<Pin> {
    let Some(folder) = pins_folder() else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut pins: Vec<Pin> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .map(|e| {
            let link = e.path().display().to_string();
            let name = e.path().file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            Pin { name, target: target_of(&link), app_id: app_id_of(&link), link }
        })
        .collect();
    pins.sort_by_key(|p| p.name.to_lowercase());
    pins
}

/// A shortcut read as the taskbar reads its pins: what it starts, and the
/// app id it gives its windows.
pub fn pin_of(name: String, link: String) -> Pin {
    Pin { name, target: target_of(&link), app_id: app_id_of(&link), link }
}

/// The main screen's taskbar, the one apps send their tray icons to.
const MAIN: &str = "Shell_TrayWnd";
/// The taskbar on each other screen.
const OTHER: &str = "Shell_SecondaryTrayWnd";

fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: writes the window's process id into `pid`.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Whether `hwnd` belongs to the shell, the process that draws the desktop and
/// the taskbars. Project Night Sky's tray has a window of the taskbar's own class, so that
/// apps send it their icons; it, or one from any other program, is never one
/// of Windows' taskbars.
fn shells(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;
    // SAFETY: a plain query.
    let shell = unsafe { GetShellWindow() };
    !shell.is_invalid() && process_of(shell) == process_of(hwnd)
}

/// Whether `hwnd` is one of Windows' taskbars.
pub fn is_taskbar(hwnd: HWND) -> bool {
    let class = crate::focus::class(hwnd.0 as isize);
    (class == MAIN || class == OTHER) && shells(hwnd)
}

/// Whether `hwnd` is Windows' taskbar on the main screen.
pub fn is_main_taskbar(hwnd: HWND) -> bool {
    crate::focus::class(hwnd.0 as isize) == MAIN && shells(hwnd)
}

/// Windows' taskbar on the main screen.
pub fn main_taskbar() -> Option<HWND> {
    taskbars().into_iter().find(|h| crate::focus::class(h.0 as isize) == MAIN)
}

/// Every one of Windows' taskbars, one on each screen.
pub fn taskbars() -> Vec<HWND> {
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> BOOL {
        // SAFETY: `param` points at the list below for the whole enumeration.
        let list = unsafe { &mut *(param.0 as *mut Vec<HWND>) };
        if is_taskbar(hwnd) {
            list.push(hwnd);
        }
        BOOL(1)
    }
    let mut list = Vec::new();
    // SAFETY: the callback only touches `list`, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut list as *mut Vec<HWND> as isize));
    }
    list
}

/// The process the taskbars belong to, the one that shows them: 0 if there's none.
pub fn taskbar_process() -> u32 {
    let mut pid = 0;
    if let Some(taskbar) = main_taskbar() {
        // SAFETY: writes the window's process id into `pid`.
        unsafe { GetWindowThreadProcessId(taskbar, Some(&mut pid)) };
    }
    pid
}

/// Shows a taskbar (topmost, as Windows has it), or hides it at the bottom of
/// the windows. Asynchronous, so a busy Explorer can't hold Project Night Sky up. True if
/// it changed anything: it was shown, or still in front of other windows.
fn show(hwnd: HWND, visible: bool) -> bool {
    // SAFETY: plain window calls; a window that went away only fails.
    unsafe {
        let shown = IsWindowVisible(hwnd).as_bool();
        let topmost = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        if visible == shown && (visible || !topmost) {
            return false;
        }
        let (after, flag) = if visible { (HWND_TOPMOST, SWP_SHOWWINDOW) } else { (HWND_BOTTOM, SWP_HIDEWINDOW) };
        SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, flag | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).is_ok()
    }
}

/// Hides the main screen's taskbar, where the dock is. The other screens'
/// taskbars go too when `others`, and otherwise stay or come back.
pub fn hide_taskbars(others: bool) {
    for hwnd in taskbars() {
        let _ = show(hwnd, crate::focus::class(hwnd.0 as isize) == OTHER && !others);
    }
}

/// What became of a window shown by the taskbars' process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameBack {
    /// Not a taskbar that's kept away.
    Other,
    /// A kept-away taskbar, already hidden again by the time it was looked at.
    Gone,
    /// A kept-away taskbar on show, put away again.
    PutAway,
}

/// Puts one taskbar that came back away again, if it should be away.
pub fn hide_again(hwnd: HWND, others: bool) -> CameBack {
    if !(is_main_taskbar(hwnd) || (others && is_taskbar(hwnd))) {
        return CameBack::Other;
    }
    if show(hwnd, false) { CameBack::PutAway } else { CameBack::Gone }
}

/// Brings every taskbar back.
pub fn show_taskbars() {
    for hwnd in taskbars() {
        let _ = show(hwnd, true);
    }
}

fn appbar() -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: HWND::default(), ..Default::default() }
}

/// What Windows sends `hwnd`, as `wparam`, when a window takes a screen or gives
/// it back.
pub const FULL_SCREEN_NEWS: usize = 2;
/// What Windows sends `hwnd`, as `wparam`, when the taskbar's auto-hide or
/// always-on-top changes (ABN_STATECHANGE).
pub const STATE_NEWS: usize = 0;

/// Has `hwnd` told in `message` when something goes full screen, which no other
/// news covers: a browser's F11 changes neither the front window nor its title.
/// It's only an entry on Windows' list of app bars, and takes up no room.
pub fn hear_full_screen(hwnd: HWND, message: u32) {
    let mut data = APPBARDATA { hWnd: hwnd, uCallbackMessage: message, ..appbar() };
    // SAFETY: the struct is initialised and sized.
    unsafe { SHAppBarMessage(ABM_NEW, &mut data) };
}

pub fn stop_hearing_full_screen(hwnd: HWND) {
    let mut data = APPBARDATA { hWnd: hwnd, ..appbar() };
    // SAFETY: the struct is initialised and sized.
    unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
}

/// Whether the taskbar auto-hides.
pub fn taskbar_autohides() -> bool {
    let mut data = appbar();
    // SAFETY: the struct is initialised and sized.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    state as u32 & ABS_AUTOHIDE != 0
}

/// Sets the taskbar's auto-hide, as its own settings page does.
pub fn set_taskbar_autohide(on: bool) {
    let mut data = appbar();
    data.lParam = windows::Win32::Foundation::LPARAM(if on { ABS_AUTOHIDE as isize } else { 0 });
    // SAFETY: the struct is initialised and sized.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

/// `%LOCALAPPDATA%\Project Night Sky\taskbar`: whether the taskbar auto-hid before the dock
/// took over. Written before anything changes and cleared once it's back, so
/// that a run that never got to put it back can't pass its own change off as
/// what you had.
fn original_file() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky").join("taskbar")
}

fn read_flag(text: &str) -> Option<bool> {
    match text.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// What the taskbar was, if it hasn't been put back.
pub fn taskbar_original() -> Option<bool> {
    read_flag(&std::fs::read_to_string(original_file()).ok()?)
}

pub fn save_taskbar_original(autohid: bool) -> std::io::Result<()> {
    let file = original_file();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, if autohid { "1" } else { "0" })
}

pub fn clear_taskbar_original() {
    let _ = std::fs::remove_file(original_file());
}

/// The taskbar as it was before the dock. The note of how it was goes only
/// once Windows says it's back that way: with Explorer away (restarting, or
/// gone at sign-out) nothing hears the change, and the note is all that keeps
/// your setting. True when it's back.
pub fn put_taskbar_back(autohid: bool) -> bool {
    set_taskbar_autohide(autohid);
    show_taskbars();
    let back = main_taskbar().is_some() && taskbar_autohides() == autohid;
    if back {
        clear_taskbar_original();
    }
    back
}

/// Whether Windows is ending the session, when a taskbar put back would only be
/// lost with Explorer, and the note of how it was has to stay for next time.
pub fn session_ending() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: a plain query.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

#[cfg(test)]
mod pin_tests {
    #[test]
    fn a_packaged_pin_is_found_by_its_app_id_in_the_pin_list() {
        let mut list = vec![0x14u8, 0, 0x1f, 0];
        list.extend("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".encode_utf16().flat_map(u16::to_le_bytes));
        list.extend([0, 0, 7, 9]);
        let ids = ["SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "com.tinyspeck.slackdesktop_8yrtsj140pw4g!Slack"];
        assert_eq!(super::pinned_packages(&list, ids), ["SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"]);
        assert!(super::pinned_packages(&[], ids).is_empty());
    }
}

#[cfg(test)]
mod taskbar_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_POPUP};
    use windows::core::w;

    /// A window of the taskbar's class made here, as Project Night Sky's tray makes one, is
    /// never taken for Windows' taskbar: the watch would be set on ourselves.
    #[test]
    fn our_own_window_of_the_taskbar_class_is_never_the_taskbar() {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
            // SAFETY: default handling for the test's own window.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        // SAFETY: a window of this test's own, destroyed before it ends.
        unsafe {
            let class = w!("Shell_TrayWnd");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() });
            let ours = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
            assert!(!is_taskbar(ours) && !is_main_taskbar(ours));
            assert!(!taskbars().contains(&ours));
            assert_ne!(main_taskbar(), Some(ours));
            if let Some(main) = main_taskbar() {
                assert!(is_main_taskbar(main));
                let mut pid = 0;
                GetWindowThreadProcessId(main, Some(&mut pid));
                assert_eq!(taskbar_process(), pid);
                assert_ne!(pid, std::process::id());
            }
            let _ = DestroyWindow(ours);
        }
    }

    /// The watch the dock sets, on the process this finds, hears Explorer's
    /// taskbar being shown. Leaves it hidden, as it is with the dock up.
    #[test]
    #[ignore = "shows and hides this PC's real taskbar"]
    fn a_watch_on_the_taskbars_process_hears_it_come_back() {
        use std::sync::atomic::{AtomicIsize, Ordering};
        use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, OBJID_WINDOW, PM_REMOVE, PeekMessageW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS};
        static HEARD: AtomicIsize = AtomicIsize::new(0);
        unsafe extern "system" fn shown(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, _: i32, _: u32, _: u32) {
            if object == OBJID_WINDOW.0 && is_main_taskbar(hwnd) {
                HEARD.store(hwnd.0 as isize, Ordering::SeqCst);
            }
        }
        let pump = |ms: u64| {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            let mut msg = MSG::default();
            while std::time::Instant::now() < end {
                // SAFETY: this thread's own queue.
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let main = main_taskbar().expect("Explorer's taskbar");
        // SAFETY: a hook of this test's own, removed before it ends.
        let hook = unsafe { SetWinEventHook(0x8002, 0x8002, None, Some(shown), taskbar_process(), 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        hide_taskbars(false);
        pump(400);
        HEARD.store(0, Ordering::SeqCst);
        show(main, true);
        pump(800);
        let heard = HEARD.load(Ordering::SeqCst);
        hide_taskbars(false);
        pump(300);
        // SAFETY: the hook set above.
        let _ = unsafe { UnhookWinEvent(hook) };
        println!("taskbar {:?} in process {}; heard {:#x}", main.0, taskbar_process(), heard);
        assert_eq!(heard, main.0 as isize);
        // SAFETY: a plain query.
        assert!(!unsafe { IsWindowVisible(main) }.as_bool());
    }
}

#[cfg(test)]
mod tests {
    use super::read_flag;

    #[test]
    fn only_a_clear_answer_counts_as_the_taskbar_original() {
        assert_eq!(read_flag("1\n"), Some(true));
        assert_eq!(read_flag("0"), Some(false));
        assert_eq!(read_flag(""), None);
        assert_eq!(read_flag("yes"), None);
    }
}

#[cfg(test)]
mod shortcut_probe {
    #[test]
    #[ignore = "reads this machine's Start menu"]
    fn shortcuts_probe() {
        // SAFETY: COM for this test thread.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let list = super::shortcuts();
        println!("{} shortcuts name an app id", list.len());
        for (id, s) in list.iter().filter(|(id, _)| id.contains("windhawk") || id.contains("chrome") || id.contains("zen")) {
            println!("{id} -> {} ({})", s.name, s.link);
        }
        for p in super::pinned() {
            println!("pin {} app id {:?}", p.name, p.app_id);
        }
    }
}
