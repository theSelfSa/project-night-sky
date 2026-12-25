//! Where things go on screen, and where the pointer is against them.

use std::mem::size_of;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::{CANVAS_H, CANVAS_W, dock, scene};

#[derive(Clone, Copy)]
pub(super) struct Place {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f32,
    /// The top edge of the screen the island is on.
    pub top: i32,
    pub centre: i32,
    /// How tall the screen is, in DIPs at this scale.
    pub tall: f32,
}

/// The top of the screen the island is on (the one the user works on, unless
/// another is chosen), and its scale: the screen's own, times how big the
/// overlays were asked to be and the island with them. Everything is laid out
/// in DIPs, so that one number makes the windows, their pictures and the
/// pointer's place on them all follow.
pub(super) fn placement(options: &super::Options, docked: bool) -> Place {
    use super::IslandScreen;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::MonitorFromPoint;
    let look = options.look;
    // SAFETY: monitor queries with initialised out structs.
    unsafe {
        let monitor = match look.screen {
            IslandScreen::Active => MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY),
            IslandScreen::Primary => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
            IslandScreen::Pointer => {
                let (x, y) = cursor().unwrap_or((0, 0));
                MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTOPRIMARY)
            }
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx as f32 / 96.0 * options.ui * look.size;
        let (w, h) = ((CANVAS_W * scale).round() as u32, (CANVAS_H * scale).round() as u32);
        let work: RECT = info.rcWork;
        let centre = island_centre(work.left, work.right, scale, look.at, look.shift);
        let x = centre - w as i32 / 2;
        // A docked body hangs from the top edge of the screen itself.
        let y = if docked { info.rcMonitor.top } else { work.top + (options.offset_y as f32 * scale).round() as i32 - (scene::TOP_MARGIN * scale) as i32 };
        Place { x, y, w, h, scale, top: info.rcMonitor.top, centre, tall: (info.rcMonitor.bottom - info.rcMonitor.top) as f32 / scale }
    }
}

/// How near an edge the island's middle comes: half its window, which holds
/// the widest state, so the island never leaves the screen.
const EDGE_REACH: f32 = CANVAS_W / 2.0;

/// Where the island's middle stands between a screen's `left` and `right`:
/// its middle, or near its left or right edge, then `shift` DIPs along; it
/// never goes so far that the widest state would leave the screen.
pub(super) fn island_centre(left: i32, right: i32, scale: f32, at: nightsky_engine::Along, shift: i32) -> i32 {
    use nightsky_engine::Along;
    let reach = (EDGE_REACH * scale).round() as i32;
    let base = match at {
        Along::Left => left + reach,
        Along::Right => right - reach,
        Along::Part | Along::Centre => left + (right - left) / 2,
    };
    let at = base + (shift as f32 * scale).round() as i32;
    at.clamp(left + reach, (right - reach).max(left + reach))
}

/// The whole screen the user works on: the wheel is an overlay on all of it.
pub(super) fn screen_place(ui: f32) -> Place {
    // SAFETY: monitor queries with initialised out structs.
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let screen: RECT = info.rcMonitor;
        let (w, h) = ((screen.right - screen.left) as u32, (screen.bottom - screen.top) as u32);
        let scale = dx as f32 / 96.0 * ui;
        Place { x: screen.left, y: screen.top, w, h, scale, top: screen.top, centre: screen.left + w as i32 / 2, tall: h as f32 / scale }
    }
}

/// The bottom of the primary screen, where the dock lives.
pub(super) fn dock_place(ui: f32) -> Place {
    screen_dock_place(nightsky_win::window::main_screen(), ui)
}

/// The bottom of a screen, for its dock.
pub(super) fn screen_dock_place(screen: isize, ui: f32) -> Place {
    // SAFETY: monitor queries with initialised out structs.
    unsafe {
        let monitor = windows::Win32::Graphics::Gdi::HMONITOR(screen as *mut _);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx as f32 / 96.0 * ui;
        let screen: RECT = info.rcMonitor;
        let w = (screen.right - screen.left) as u32;
        let h = (dock::tall() * scale) as u32;
        Place { x: screen.left, y: screen.bottom - h as i32, w, h, scale, top: screen.top, centre: screen.left + w as i32 / 2, tall: (screen.bottom - screen.top) as f32 / scale }
    }
}

/// The panel's window, in pixels, for a panel `left` DIPs along the bar: it ends
/// just above the bar.
pub(super) fn panel_window(left: f32, dock: &Place) -> (i32, i32, u32, u32) {
    let (w, h) = super::panel::Panel::canvas(dock.scale);
    (dock.x + (left * dock.scale) as i32, dock.y + dock.h as i32 - h as i32 - ((dock::bar() + 10.0) * dock.scale) as i32, w, h)
}

/// Whether `point` is in the rectangle `(left, top, right, bottom)`.
fn within_rect((x, y): (i32, i32), (left, top, right, bottom): (i32, i32, i32, i32)) -> bool {
    x >= left && x < right && y >= top && y < bottom
}

/// A rectangle in a window's pixels, as it is on screen.
pub(super) fn on_screen((left, top, right, bottom): (i32, i32, i32, i32), (x, y): (i32, i32)) -> (i32, i32, i32, i32) {
    (left + x, top + y, right + x, bottom + y)
}

/// A button is down, or was pressed a moment ago, somewhere outside `panel`:
/// beside it, or on another window over it, such as an app's menu opened from
/// its tray icon.
pub(super) fn outside(panel: (i32, i32, i32, i32), window: Option<HWND>) -> bool {
    cursor().is_some_and(|p| !(within_rect(p, panel) && on_top(p, window)))
}

/// Whether a mouse button is down now, and whether one went down and up since
/// the last look (a click quicker than two looks). Both buttons are read every
/// time, so neither look is skipped.
pub(super) fn buttons() -> (bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    // SAFETY: plain key state queries.
    let (left, right) = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16, GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16) };
    ((left | right) & 0x8000 != 0, (left | right) & 0x0001 != 0)
}

/// A press that's new: the button went down since the last look, or came and
/// went between two. A button still held from a press before (a slider
/// dragged out of its panel) isn't one.
pub(super) fn new_press(was_down: bool, down: bool, quick: bool) -> bool {
    (down && !was_down) || (quick && !down)
}

/// The pointer is on the bar, not on something over it: its own click decides.
pub(super) fn dock_pressed(bar: (i32, i32, i32, i32), window: Option<HWND>) -> bool {
    cursor().is_some_and(|p| within_rect(p, bar) && on_top(p, window))
}

/// `window` is what's under the point, and not some other window over it.
fn on_top((x, y): (i32, i32), window: Option<HWND>) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
    let Some(window) = window else { return true };
    // SAFETY: plain queries.
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == window }
}

/// How long the pointer rests at the top edge before the dashboard opens.
pub(super) const DWELL_MS: u64 = 160;

/// The pointer is on the hover strip at the top centre (with a little slack).
pub(super) fn pointer_on_strip(place: &Place) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    // SAFETY: fills a local point.
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return false;
    }
    let half = (120.0 * place.scale) as i32;
    // Only this screen's top edge: a screen above starts just over it.
    p.y >= place.top && p.y <= place.top + 4 && (p.x - place.centre).abs() <= half
}

/// The pointer in screen pixels.
pub(super) fn cursor() -> Option<(i32, i32)> {
    let mut p = windows::Win32::Foundation::POINT::default();
    // SAFETY: fills a local point.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

/// Which window the pointer is over now, if it's on the screen.
pub(super) fn window_under_pointer() -> Option<isize> {
    let (x, y) = cursor()?;
    // SAFETY: a plain query at a point.
    let hwnd = unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(windows::Win32::Foundation::POINT { x, y }) };
    (!hwnd.is_invalid()).then_some(hwnd.0 as isize)
}

/// Where a window heard the pointer last, kept only while the pointer is
/// really over that window (`under` is the window it's over now). Windows
/// says the pointer left once, when it's tracking: a leave not heard would
/// leave the pointer resting there for good, a part named and lit with
/// nothing on it.
pub(super) fn still_over(heard: Option<(i32, i32)>, under: Option<isize>, window: Option<isize>) -> Option<(i32, i32)> {
    heard.filter(|_| under.is_some() && under == window)
}

/// A point on the screen, in the island window's DIPs.
pub(super) fn to_canvas(place: &Place, (x, y): (i32, i32)) -> (f32, f32) {
    ((x - place.x) as f32 / place.scale, (y - place.y) as f32 / place.scale)
}

/// The pointer is over the dashboard (with a little slack).
pub(super) fn pointer_inside(place: &Place, scene: &scene::Scene) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    // SAFETY: fills a local point.
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return true;
    }
    let (w, h) = scene.outline();
    let slack = 24.0;
    let left = place.x as f32 + ((CANVAS_W - w) / 2.0 - slack) * place.scale;
    let right = place.x as f32 + ((CANVAS_W + w) / 2.0 + scene.bubble_room() + slack) * place.scale;
    // From the screen's top edge (the hover strip) to the island's bottom.
    let top = place.top as f32 - 1.0;
    let bottom = place.y as f32 + (scene::TOP_MARGIN + h + slack) * place.scale;
    (p.x as f32) >= left && (p.x as f32) <= right && (p.y as f32) >= top && (p.y as f32) <= bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_island_stands_in_the_middle_unless_asked_and_stays_on_its_screen() {
        use nightsky_engine::Along;
        // A 1920-pixel screen at 100%.
        assert_eq!(island_centre(0, 1920, 1.0, Along::Part, 0), 960, "the middle, as it always was");
        assert_eq!(island_centre(0, 1920, 1.0, Along::Centre, 40), 1000);
        assert_eq!(island_centre(0, 1920, 1.0, Along::Left, 0), 320);
        assert_eq!(island_centre(0, 1920, 1.0, Along::Right, 0), 1920 - 320);
        assert_eq!(island_centre(0, 1920, 1.0, Along::Left, -500), 320, "never off its screen");
        assert_eq!(island_centre(1920, 3840, 1.5, Along::Right, 100), 3840 - 480, "a second screen at 150%");
        assert_eq!(island_centre(0, 1920, 1.0, Along::Centre, 120), 1080);
    }

    #[test]
    fn a_pointer_heard_last_is_kept_only_while_it_is_really_over_the_window() {
        let dock = Some(0x10);
        assert_eq!(still_over(Some((120, 30)), dock, dock), Some((120, 30)), "on the dock");
        assert_eq!(still_over(Some((120, 30)), Some(0x20), dock), None, "over Start's sheet, with the leave never heard");
        assert_eq!(still_over(Some((120, 30)), None, dock), None, "off every window");
        assert_eq!(still_over(None, dock, dock), None, "not heard there yet");
    }

    #[test]
    fn only_a_fresh_press_counts_never_a_button_held_from_before() {
        assert!(new_press(false, true, false), "it just went down");
        assert!(new_press(false, false, true), "down and up between two looks");
        assert!(!new_press(true, true, true), "still held: a slider dragged out of its panel");
        assert!(!new_press(true, false, false), "let go");
        assert!(!new_press(false, false, false));
    }

    #[test]
    fn a_rectangle_on_screen_has_a_top_and_a_bottom_as_well_as_sides() {
        let panel = on_screen((10, 20, 110, 220), (1000, 300));
        assert_eq!(panel, (1010, 320, 1110, 520));
        assert!(within_rect((1050, 400), panel));
        // Above and below it, level with its sides: outside.
        assert!(!within_rect((1050, 319), panel));
        assert!(!within_rect((1050, 520), panel));
        assert!(!within_rect((1009, 400), panel));
        assert!(!within_rect((1110, 400), panel));
    }
}
