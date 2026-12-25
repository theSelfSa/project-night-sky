//! A window sent to another screen from all windows, dropped there with the
//! pointer: the same part of that screen's free area, as big to the eye as it
//! was, and maximized there if it was maximized. Where it will stand is known
//! before it goes ([`landing`]), so its picture can land right there.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, IsIconic, IsZoomed, SET_WINDOW_POS_FLAGS, SW_MAXIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindowAsync, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};

use crate::window_motion::{Rect, border_of, frame_of, on_screen, picture_place, screen_of, visible};

/// A screen by its handle: all of it, its free area, and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub whole: Rect,
    pub free: Rect,
    pub scale: f32,
}

pub fn screen(monitor: isize) -> Option<Screen> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    let (_, scale) = crate::window::screen_at(monitor)?;
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: a monitor query with an initialised out struct.
    unsafe { GetMonitorInfoW(HMONITOR(monitor as *mut _), &mut info) }.as_bool().then(|| Screen { whole: info.rcMonitor.into(), free: info.rcWork.into(), scale })
}

/// The screen a point is on, by its handle; none past every edge.
pub fn screen_under(x: i32, y: i32) -> Option<isize> {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
    // SAFETY: a plain query.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    (!monitor.is_invalid()).then_some(monitor.0 as isize)
}

/// Where a window at `at` stands once it's on another screen: as big to the
/// eye (`k`: the scales' ratio), never bigger than the free area, and with
/// the same share of the room left over on each side of it.
fn there(at: Rect, from: Rect, to: Rect, k: f32) -> Rect {
    let across = |a: i32, size: i32, from: (i32, i32), to: (i32, i32)| {
        let new = ((size as f32 * k).round() as i32).clamp(1, (to.1 - to.0).max(1));
        let (room, new_room) = ((from.1 - from.0) - size, (to.1 - to.0) - new);
        let share = if room > 0 { ((a - from.0) as f32 / room as f32).clamp(0.0, 1.0) } else { 0.0 };
        let start = to.0 + (new_room as f32 * share).round() as i32;
        (start, start + new)
    };
    let (left, right) = across(at.left, at.width(), (from.left, from.right), (to.left, to.right));
    let (top, bottom) = across(at.top, at.height(), (from.top, from.bottom), (to.top, to.bottom));
    Rect::new(left, top, right, bottom)
}

/// How a window is now: maximized (or minimized from it), and what you see
/// of it when it isn't.
fn stands(hwnd: isize) -> Option<(bool, Rect)> {
    let window = HWND(hwnd as *mut _);
    // SAFETY: plain queries.
    let (minimized, maximized) = unsafe { (IsIconic(window).as_bool(), IsZoomed(window).as_bool()) };
    if !minimized && !maximized {
        return Some((false, visible(hwnd)?));
    }
    let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: read into a local struct sized as told.
    unsafe { GetWindowPlacement(window, &mut place) }.ok()?;
    let (_, whole, free) = screen_of(hwnd)?;
    // Windows keeps its place with the border nobody sees.
    let normal = picture_place(on_screen(place.rcNormalPosition.into(), false, whole, free), false, frame_of(hwnd)).0;
    Some((maximized || place.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0, normal))
}

/// A window's whole rectangle, border and all, for one seen at `r`.
fn whole_of(r: Rect, frame: i32) -> Rect {
    let (left, top, right, bottom) = border_of(frame);
    Rect::new(r.left - left, r.top - top, r.right + right, r.bottom + bottom)
}

/// Where a window lands on the screen `to`, as you'll see it.
pub fn landing(hwnd: isize, to: isize) -> Option<Rect> {
    let to = screen(to)?;
    let (maximized, at) = stands(hwnd)?;
    if maximized {
        return Some(to.free);
    }
    let (from, _, free) = screen_of(hwnd)?;
    Some(there(at, free, to.free, to.scale / screen(from)?.scale))
}

/// Sends a window to the screen `to`. False when Windows won't let us move
/// it (an administrator's window), or it doesn't answer.
pub fn send(hwnd: isize, to: isize) -> bool {
    let window = HWND(hwnd as *mut _);
    if crate::window::hung(window) {
        return false;
    }
    let (Some(target), Some((maximized, at)), Some((from, _, free))) = (screen(to), stands(hwnd), screen_of(hwnd)) else { return false };
    let Some(from) = screen(from) else { return false };
    let r = there(at, free, target.free, target.scale / from.scale);
    // SAFETY: requests queued for the window's own thread, done in turn.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_SHOWNOACTIVATE);
        }
        if maximized || IsZoomed(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let flags: SET_WINDOW_POS_FLAGS = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        let put = |r: Rect| SetWindowPos(window, None, r.left, r.top, r.width(), r.height(), flags).is_ok();
        let r = whole_of(r, frame_of(hwnd));
        if !put(r) {
            return false;
        }
        // On a screen of another scale the window sizes itself again as it
        // gets there; the second time it stays where it's put.
        put(r);
        if maximized {
            let _ = ShowWindowAsync(window, SW_MAXIMIZE);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Rect = Rect::new(0, 0, 2560, 1540);
    const RIGHT: Rect = Rect::new(2560, 0, 4480, 1040);

    #[test]
    fn a_window_keeps_its_share_of_the_screen_and_its_size_to_the_eye() {
        // In the middle stays in the middle, half as many pixels at half the scale.
        let r = there(Rect::new(780, 370, 1780, 1170), LEFT, RIGHT, 0.5);
        assert_eq!((r.width(), r.height()), (500, 400));
        assert_eq!((r.left + r.right) / 2, (2560 + 4480) / 2);
        assert_eq!((r.top + r.bottom) / 2, 520);
        // Against an edge stays against it.
        let r = there(Rect::new(0, 0, 1000, 800), LEFT, RIGHT, 1.0);
        assert_eq!((r.left, r.top), (2560, 0));
        let r = there(Rect::new(1560, 740, 2560, 1540), LEFT, RIGHT, 1.0);
        assert_eq!((r.right, r.bottom), (4480, 1040));
    }

    #[test]
    fn a_maximized_window_sent_there_and_back_keeps_its_own_size() {
        // As Windows keeps its place: with its unseen border.
        let kept = Rect::new(293, 200, 1307, 907);
        let mut now = kept;
        for (from, to) in [(LEFT, RIGHT), (RIGHT, LEFT)] {
            let seen = picture_place(now, false, 8).0;
            assert_eq!((seen.width(), seen.height()), (1000, 700));
            now = whole_of(there(seen, from, to, 1.0), 8);
        }
        assert_eq!((now.width(), now.height()), (kept.width(), kept.height()), "no bigger for it");
    }

    /// What a window of another program does as it's sent: whether it wakes
    /// up, how big it comes back, and where Windows says it is minimized.
    #[test]
    #[ignore = "live: opens a small window of its own and takes the keyboard for some seconds, with nobody at the PC"]
    fn live_a_maximized_window_is_sent() {
        use std::os::windows::process::CommandExt;
        use std::time::{Duration, Instant};
        use windows::Win32::Foundation::{LPARAM, RECT};
        use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::{BOOL, w};
        let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: fills a local of the size it's told.
        let idle = unsafe {
            let _ = GetLastInputInfo(&mut l);
            GetTickCount().wrapping_sub(l.dwTime)
        };
        if idle < 300_000 {
            return println!("somebody is at the PC: not now");
        }
        let pump = |ms: u64, each: &mut dyn FnMut()| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                let mut msg = MSG::default();
                // SAFETY: the usual message pump, on this thread.
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    // SAFETY: as above.
                    unsafe { DispatchMessageW(&msg) };
                }
                each();
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
            // SAFETY: the list the caller passed, on this thread.
            unsafe { &mut *(to.0 as *mut Vec<isize>) }.push(m.0 as isize);
            true.into()
        }
        let mut screens: Vec<isize> = Vec::new();
        // SAFETY: the list outlives the call.
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut screens as *mut _ as isize)) };
        // SAFETY: a plain query.
        let was = unsafe { GetForegroundWindow() };
        let script = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object Windows.Forms.Form; $f.Text = 'nightsky test: sent'; $f.StartPosition = 'Manual'; $f.SetBounds(293, 200, 1014, 707); [Windows.Forms.Application]::Run($f)";
        let mut other = std::process::Command::new("powershell").args(["-NoProfile", "-STA", "-Command", script]).creation_flags(0x0800_0000).spawn().unwrap();
        let mut sent = None;
        for _ in 0..100 {
            pump(100, &mut || ());
            // SAFETY: looks up the window just opened.
            sent = unsafe { FindWindowW(None, w!("nightsky test: sent")) }.ok();
            if sent.is_some() {
                break;
            }
        }
        let sent = sent.expect("its window");
        pump(500, &mut || ());
        let hwnd = sent.0 as isize;
        // SAFETY: a window of the test's own.
        let ours = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!("nightsky test: in front"), WS_POPUP | WS_VISIBLE, 40, 40, 200, 100, None, None, None, None) }.unwrap();
        let from = screen_of(hwnd).unwrap().0;
        println!("{} screens; seen at {:?}", screens.len(), visible(hwnd));
        for round in 0..3 {
            // SAFETY: asks the test's own window.
            let _ = unsafe { ShowWindowAsync(sent, SW_MAXIMIZE) };
            pump(600, &mut || ());
            println!("ours in front: {}", crate::focus::take_forward(ours.0 as isize));
            pump(200, &mut || ());
            let to = screens.iter().copied().find(|s| *s != from && round % 2 == 0).unwrap_or(from);
            let t = Instant::now();
            println!("sent: {}", send(hwnd, to));
            let mut woke = None;
            pump(900, &mut || {
                // SAFETY: a plain query.
                if unsafe { GetForegroundWindow() } == sent {
                    woke.get_or_insert(t.elapsed().as_millis());
                }
            });
            // SAFETY: a plain query.
            println!("woke after {woke:?} ms; maximized {}; its own size {:?}", unsafe { IsZoomed(sent) }.as_bool(), stands(hwnd).map(|s| (s.1.width(), s.1.height())));
            println!("ours takes the keyboard back: {}", crate::focus::take_forward(ours.0 as isize));
        }
        for how in [SW_RESTORE, SW_MAXIMIZE] {
            // SAFETY: asks the test's own window.
            unsafe {
                let _ = ShowWindowAsync(sent, how);
                pump(600, &mut || ());
                println!("before {:?}", visible(hwnd));
                let _ = ShowWindowAsync(sent, SW_MINIMIZE);
            }
            pump(900, &mut || ());
            println!("minimized: Windows says {:?}, it was at {:?}", crate::window::frame(hwnd), crate::window_motion::minimized_place(hwnd).map(|p| p.0));
        }
        let _ = other.kill();
        // SAFETY: the test's own window, and the keyboard back where it was.
        unsafe {
            let _ = DestroyWindow(ours);
        }
        let _ = crate::focus::take_forward(was.0 as isize);
    }

    #[test]
    fn a_window_too_big_for_the_screen_fills_it_and_one_off_the_edge_comes_in() {
        let r = there(Rect::new(10, 10, 2500, 1500), LEFT, RIGHT, 1.5);
        assert_eq!(r, RIGHT);
        let r = there(Rect::new(-400, -90, 600, 710), LEFT, RIGHT, 1.0);
        assert_eq!((r.left, r.top, r.width(), r.height()), (2560, 0, 1000, 800));
        let back = there(there(Rect::new(300, 200, 1300, 900), LEFT, RIGHT, 0.5), RIGHT, LEFT, 2.0);
        assert!((back.left - 300).abs() <= 2 && (back.top - 200).abs() <= 2, "there and back: {back:?}");
    }
}
