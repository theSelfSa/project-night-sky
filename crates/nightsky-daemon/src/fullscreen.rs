//! What Windows says about full-screen apps.

use windows::Win32::UI::Shell::{QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};

use nightsky_engine::DockHide;

use crate::island::Cover;

/// True while a game runs in exclusive full screen (not a browser's full screen).
pub fn exclusive() -> bool {
    // SAFETY: no arguments.
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// True when an exclusive full-screen game or a presentation runs: the island
/// stays out of the way.
pub fn busy() -> bool {
    // SAFETY: no arguments.
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE)
}

/// True while a game or a presentation has the screen, one without a border
/// too: those say nothing to Windows, and are told by where they're installed.
pub fn game(front: Option<isize>) -> bool {
    busy() || front.is_some_and(nightsky_win::focus::looks_like_game)
}

/// Something has the screen to itself: an exclusive game or a presentation, or
/// a window in front that fills its screen. Our own window over a whole screen
/// must never count (the wallpaper picker would quiet itself the moment it took
/// the keyboard), so neither Windows' wider `QUNS_BUSY` nor our own windows are.
pub fn taken(front: Option<isize>) -> bool {
    busy() || front.is_some_and(|w| !ours(w) && nightsky_win::window::full_screen(w))
}

/// Whether a window is one of this process's own.
fn ours(hwnd: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    // SAFETY: plain queries into a local.
    unsafe {
        GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid));
        pid != 0 && pid == GetCurrentProcessId()
    }
}

/// Presentation mode is on: you turned it on, and the dock goes as it does
/// for a maximized window. What Windows says about full screen is for the
/// whole session, not one screen, so a video on the TV leaves the main dock
/// where it is: only each screen's own windows count (see [`screen_cover`]).
pub fn presenting() -> bool {
    // SAFETY: no arguments.
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(s) if s == QUNS_PRESENTATION_MODE)
}

/// When the docks slide away, from `[dock]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub mode: DockHide,
    /// Only the window in front decides (the top one on another screen).
    pub front_only: bool,
    /// Each screen's dock decides from its own windows.
    pub each_screen: bool,
    /// A snapped window counts as maximized.
    pub snapped: bool,
    /// Task View keeps the docks up.
    pub task_view_shows: bool,
}

impl Rules {
    pub fn of(dock: &nightsky_engine::DockSettings) -> Self {
        Self { mode: dock.hide_mode(), front_only: dock.front_only(), each_screen: dock.hide_each_screen, snapped: dock.hide_snapped, task_view_shows: dock.task_view_shows }
    }
}

impl Default for Rules {
    fn default() -> Self {
        Self::of(&nightsky_engine::DockSettings::default())
    }
}

/// What the rules need of one window, read once: not minimized, on the
/// taskbar, on this desktop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub hwnd: isize,
    pub screen: isize,
    pub maximized: bool,
    pub full_screen: bool,
    /// Snapped to a side or corner.
    pub arranged: bool,
    /// Its frame reaches into its screen's dock.
    pub touches: bool,
    /// One of the apps you said never puts the dock away.
    pub excluded: bool,
}

impl Seen {
    /// Read from Windows. `bar` is the dock's place on the window's screen.
    pub fn read(hwnd: isize, frame: (i32, i32, i32, i32), excluded: bool, bar: impl Fn(isize) -> Option<(i32, i32, i32, i32)>) -> Self {
        use nightsky_win::window;
        let screen = window::monitor_of(hwnd);
        let maximized = window::maximized(hwnd);
        Self {
            hwnd,
            screen,
            maximized,
            full_screen: window::full_screen(hwnd),
            arranged: !maximized && window::arranged(hwnd),
            touches: bar(screen).is_some_and(|b| meets(frame, b)),
            excluded,
        }
    }
}

/// Whether two rectangles (left, top, right, bottom) share any area.
pub fn meets(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Whether a window is one of `except`: its program's name (with or without
/// `.exe`), its full path, or its AppUserModelID, any case.
pub fn excepted(except: &[String], path: Option<&str>, app_id: Option<&str>) -> bool {
    let file = path.and_then(|p| p.rsplit(['\\', '/']).next());
    except.iter().map(|e| e.trim()).filter(|e| !e.is_empty()).any(|e| {
        let same = |x: Option<&str>| x.is_some_and(|x| x.eq_ignore_ascii_case(e));
        same(app_id) || same(path) || same(file) || file.is_some_and(|f| f.len() > 4 && f[f.len() - 4..].eq_ignore_ascii_case(".exe") && f[..f.len() - 4].eq_ignore_ascii_case(e))
    })
}

/// What `screen`'s dock does. `windows` top first, `front` the window in
/// front (anywhere), `main` whether this is the main screen. Task View in
/// front and presentation mode are `task_view` and `presenting`.
pub fn screen_cover(rules: &Rules, screen: isize, main: bool, windows: &[Seen], front: Option<isize>, task_view: bool, presenting: bool) -> Cover {
    if task_view {
        return if rules.task_view_shows || rules.mode == DockHide::Never { Cover::Open } else { Cover::Maximized };
    }
    let here = |w: &&Seen| !rules.each_screen || w.screen == screen;
    // The one window that decides alone: in front (on the main screen, the
    // window in front if it's there; elsewhere the top one there).
    let deciding: Vec<&Seen> = if rules.front_only {
        let top = if rules.each_screen && !main { windows.iter().find(|w| w.screen == screen) } else { front.and_then(|f| windows.iter().find(|w| w.hwnd == f)).filter(|w| here(w)) };
        top.into_iter().filter(|w| !w.excluded).collect()
    } else {
        windows.iter().filter(here).filter(|w| !w.excluded).collect()
    };
    // Something with the screen to itself on top: away, and nothing at the
    // edge brings it over what you watch. Further down, it only covers.
    let top = deciding.first();
    if top.is_some_and(|w| w.full_screen && (rules.front_only || windows.iter().find(|x| x.screen == w.screen).map(|x| x.hwnd) == Some(w.hwnd))) {
        return Cover::FullScreen;
    }
    let hides = match rules.mode {
        DockHide::Never => false,
        DockHide::Always => true,
        DockHide::Maximized => deciding.iter().any(|w| w.maximized || w.full_screen || (rules.snapped && w.arranged)),
        DockHide::Touches => deciding.iter().any(|w| w.touches || w.full_screen),
    };
    let cover = if hides { Cover::Maximized } else { Cover::Open };
    if rules.mode == DockHide::Never { cover } else { with_presenting(cover, presenting) }
}

/// Presentation mode puts the dock away as a maximized window does: you turned
/// it on, and the dock is still there at the edge.
fn with_presenting(front: Cover, presenting: bool) -> Cover {
    if presenting && front == Cover::Open { Cover::Maximized } else { front }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_full_screen_is_full_screen_though_its_window_is_still_maximized() {
        let cover_of = |maximized: bool, full_screen: bool| screen_cover(&Rules::default(), 1, true, &[Seen { hwnd: 7, screen: 1, maximized, full_screen, ..Seen::default() }], Some(7), false, false);
        assert_eq!(cover_of(true, true), Cover::FullScreen);
        assert_eq!(cover_of(false, true), Cover::FullScreen);
        assert_eq!(cover_of(true, false), Cover::Maximized);
        assert_eq!(cover_of(false, false), Cover::Open);
    }

    /// The wallpaper picker fills its screen and takes the keyboard: counted,
    /// it quieted every overlay, itself first, and the keyboard went back.
    #[test]
    fn our_own_window_over_the_whole_screen_never_takes_it() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN, WINDOW_EX_STYLE, WS_POPUP};
        use windows::core::w;
        // SAFETY: a hidden window of this thread, made and destroyed here.
        unsafe {
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("nightsky full screen test"), WS_POPUP, 0, 0, w, h, None, None, None, None).expect("a test window");
            let id = hwnd.0 as isize;
            assert!(nightsky_win::window::full_screen(id), "it fills the main screen");
            assert!(ours(id));
            assert_eq!(taken(Some(id)), busy(), "only a game or a presentation could count now");
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn presentation_mode_puts_the_dock_away_and_full_screen_stays_full_screen() {
        assert_eq!(with_presenting(Cover::Open, true), Cover::Maximized);
        assert_eq!(with_presenting(Cover::FullScreen, true), Cover::FullScreen);
        assert_eq!(with_presenting(Cover::Open, false), Cover::Open);
    }

    const MAIN: isize = 1;
    const SIDE: isize = 2;

    fn seen(hwnd: isize, screen: isize) -> Seen {
        Seen { hwnd, screen, ..Seen::default() }
    }

    fn rules(mode: DockHide) -> Rules {
        Rules { mode, ..Rules::default() }
    }

    #[test]
    fn by_default_the_window_in_front_on_the_main_screen_decides_as_before() {
        let r = Rules::default();
        let zoomed = Seen { maximized: true, ..seen(10, MAIN) };
        let plain = seen(11, MAIN);
        assert_eq!(screen_cover(&r, MAIN, true, &[zoomed.clone(), plain.clone()], Some(10), false, false), Cover::Maximized);
        assert_eq!(screen_cover(&r, MAIN, true, &[plain.clone(), zoomed.clone()], Some(11), false, false), Cover::Open, "a maximized window behind doesn't count");
        assert_eq!(screen_cover(&r, MAIN, true, &[Seen { full_screen: true, maximized: true, ..seen(10, MAIN) }], Some(10), false, false), Cover::FullScreen);
        // The front window on another screen leaves the main dock up.
        assert_eq!(screen_cover(&r, MAIN, true, &[Seen { maximized: true, ..seen(20, SIDE) }, plain.clone()], Some(20), false, false), Cover::Open);
        // Another screen's dock goes by the top window there, wherever the front is.
        assert_eq!(screen_cover(&r, SIDE, false, &[plain.clone(), Seen { maximized: true, ..seen(20, SIDE) }], Some(11), false, false), Cover::Maximized);
        assert_eq!(screen_cover(&r, MAIN, true, &[plain], Some(11), false, true), Cover::Maximized, "presentation mode");
        // A snapped window doesn't count unless asked.
        let snapped = Seen { arranged: true, ..seen(12, MAIN) };
        assert_eq!(screen_cover(&r, MAIN, true, std::slice::from_ref(&snapped), Some(12), false, false), Cover::Open);
        assert_eq!(screen_cover(&Rules { snapped: true, ..r }, MAIN, true, &[snapped], Some(12), false, false), Cover::Maximized);
    }

    #[test]
    fn touches_hides_only_for_a_window_that_reaches_into_the_dock() {
        let r = rules(DockHide::Touches);
        let near = Seen { touches: true, ..seen(10, MAIN) };
        assert_eq!(screen_cover(&r, MAIN, true, &[near], Some(10), false, false), Cover::Maximized);
        assert_eq!(screen_cover(&r, MAIN, true, &[seen(10, MAIN)], Some(10), false, false), Cover::Open, "a window clear of it");
        // A maximized window that doesn't reach it (another taskbar keeps the room) doesn't count.
        assert_eq!(screen_cover(&r, MAIN, true, &[Seen { maximized: true, ..seen(10, MAIN) }], Some(10), false, false), Cover::Open);
        // The real rect: a frame that ends one pixel above the bar's top misses it.
        let bar = (900, 1382, 1660, 1432);
        assert!(!meets((0, 0, 2560, 1382), bar));
        assert!(meets((0, 0, 2560, 1383), bar));
        assert!(!meets((1660, 1300, 2000, 1440), bar), "beside it, touching edge to edge");
        assert!(meets((1659, 1300, 2000, 1440), bar));
        assert!(!meets((0, 1433, 2560, 1440), bar), "below it");
    }

    #[test]
    fn any_window_counts_when_asked_and_each_screen_or_every_screen_decides() {
        let any = Rules { front_only: false, ..rules(DockHide::Maximized) };
        let behind = Seen { maximized: true, ..seen(11, MAIN) };
        let windows = [seen(10, MAIN), behind, Seen { maximized: true, ..seen(20, SIDE) }];
        assert_eq!(screen_cover(&any, MAIN, true, &windows, Some(10), false, false), Cover::Maximized, "a maximized window behind the front one");
        // Per screen: the main screen's windows don't put the other dock away.
        assert_eq!(screen_cover(&any, SIDE, false, &[seen(10, MAIN), Seen { maximized: true, ..seen(11, MAIN) }], Some(10), false, false), Cover::Open);
        // Every screen as one: a maximized window anywhere puts every dock away.
        let one = Rules { each_screen: false, ..any };
        assert_eq!(screen_cover(&one, SIDE, false, &[seen(10, MAIN), Seen { maximized: true, ..seen(11, MAIN) }], Some(10), false, false), Cover::Maximized);
        // Front only, every screen as one: the front window decides for all.
        let front_all = Rules { each_screen: false, ..rules(DockHide::Maximized) };
        assert_eq!(screen_cover(&front_all, SIDE, false, &[Seen { maximized: true, ..seen(10, MAIN) }, seen(20, SIDE)], Some(10), false, false), Cover::Maximized);
        assert_eq!(screen_cover(&front_all, MAIN, true, &[Seen { maximized: true, ..seen(20, SIDE) }, seen(10, MAIN)], Some(20), false, false), Cover::Maximized);
        // A full-screen window behind another only covers: the edge still brings the dock.
        let fs_behind = [seen(10, MAIN), Seen { full_screen: true, ..seen(11, MAIN) }];
        assert_eq!(screen_cover(&any, MAIN, true, &fs_behind, Some(10), false, false), Cover::Maximized);
        assert_eq!(screen_cover(&any, MAIN, true, &[Seen { full_screen: true, ..seen(11, MAIN) }, seen(10, MAIN)], Some(11), false, false), Cover::FullScreen);
    }

    #[test]
    fn excluded_apps_never_put_it_away_and_always_never_and_task_view_do_as_they_say() {
        let r = Rules::default();
        let excluded = Seen { maximized: true, excluded: true, ..seen(10, MAIN) };
        assert_eq!(screen_cover(&r, MAIN, true, std::slice::from_ref(&excluded), Some(10), false, false), Cover::Open);
        assert_eq!(screen_cover(&r, MAIN, true, &[Seen { full_screen: true, ..excluded.clone() }], Some(10), false, false), Cover::Open);
        let any = Rules { front_only: false, ..r.clone() };
        assert_eq!(screen_cover(&any, MAIN, true, &[excluded, Seen { maximized: true, ..seen(11, MAIN) }], Some(10), false, false), Cover::Maximized, "the next window still counts");
        assert_eq!(screen_cover(&rules(DockHide::Always), MAIN, true, &[], None, false, false), Cover::Maximized);
        assert_eq!(screen_cover(&rules(DockHide::Never), MAIN, true, &[Seen { maximized: true, ..seen(10, MAIN) }], Some(10), false, true), Cover::Open, "not even for presentation mode");
        assert_eq!(screen_cover(&rules(DockHide::Never), MAIN, true, &[Seen { full_screen: true, ..seen(10, MAIN) }], Some(10), false, false), Cover::FullScreen, "full screen still has the screen");
        // Task View: up while it's open, or away if you'd rather.
        let zoomed = [Seen { maximized: true, ..seen(11, MAIN) }];
        assert_eq!(screen_cover(&any, MAIN, true, &zoomed, None, true, false), Cover::Open);
        assert_eq!(screen_cover(&Rules { task_view_shows: false, ..any }, MAIN, true, &zoomed, None, true, false), Cover::Maximized);
    }

    #[test]
    fn an_excluded_app_is_known_by_its_name_path_or_app_id() {
        let except = ["VLC".to_string(), r"C:\Games\Thing\thing.exe".to_string(), "Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo".to_string(), " ".to_string()];
        assert!(excepted(&except, Some(r"C:\Program Files\VideoLAN\VLC\vlc.exe"), None));
        assert!(excepted(&["vlc.exe".to_string()], Some(r"C:\Program Files\VideoLAN\VLC\vlc.exe"), None));
        assert!(excepted(&except, Some(r"c:\games\thing\THING.exe"), None));
        assert!(excepted(&except, None, Some("microsoft.zunevideo_8wekyb3d8bbwe!microsoft.zunevideo")));
        assert!(!excepted(&except, Some(r"C:\Program Files\Zen Browser\zen.exe"), Some("F0DC299D809B9700")));
        assert!(!excepted(&except, Some(r"C:\Tools\vlc-helper.exe"), None), "a name is the whole name");
        assert!(!excepted(&[], Some(r"C:\x\vlc.exe"), None));
    }
}
