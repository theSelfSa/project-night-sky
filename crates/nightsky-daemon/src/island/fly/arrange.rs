//! Arranging windows by hand: where a window dragged or sized would snap,
//! shown by an outline while it's dragged, and the snap as it's let go.
//!
//! The window itself is never moved while Windows' move loop holds it:
//! moved from outside, it shakes, a frame behind the pointer. So Project Night Sky
//! draws an outline where it would land, and puts it there once let go.

use nightsky_win::window_motion::{self as wm, Rect, Sides};
use windows::Win32::Foundation::HWND;

/// How a drag holds its window: moving it, or sizing it by these sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    Size(Sides),
}

/// How a drag that began with the window at `start` holds it, now it's at
/// `now` (both as you see them): moved if its size is the same, sized by the
/// sides that moved if one side of each pair stayed. None: both sides of a
/// pair moved, as only Windows does (snapping it, or bringing it back from
/// a snap): Windows' change, not one to snap.
pub fn grip(start: Rect, now: Rect) -> Option<Grip> {
    if start.width() == now.width() && start.height() == now.height() {
        return Some(Grip::Move);
    }
    let sides = Sides { left: now.left != start.left, top: now.top != start.top, right: now.right != start.right, bottom: now.bottom != start.bottom };
    if (sides.left && sides.right) || (sides.top && sides.bottom) {
        return None;
    }
    Some(Grip::Size(sides))
}

/// Which held keys stop a snap: Ctrl, Alt, Shift.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Keys {
    /// Whether any of them is held now.
    pub fn held(self) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT};
        // SAFETY: plain key state queries.
        let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8000 != 0;
        (self.ctrl && down(VK_CONTROL)) || (self.alt && down(VK_MENU)) || (self.shift && down(VK_SHIFT))
    }
}

/// Where the pointer is.
pub fn pointer() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    // SAFETY: reads the pointer into a local.
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

/// What a window dragged with Win held does at a screen's edge, as Windows
/// does for one dragged by its title bar: the top maximizes it, a side
/// gives it that half. With where you'd see it then.
pub fn zone(at: (i32, i32)) -> Option<(wm::Change, Rect)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: monitor queries with an initialised out struct.
    let known = unsafe { GetMonitorInfoW(MonitorFromPoint(POINT { x: at.0, y: at.1 }, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool();
    known.then(|| zone_in(at, info.rcMonitor.into(), info.rcWork.into())).flatten()
}

fn zone_in(at: (i32, i32), screen: Rect, work: Rect) -> Option<(wm::Change, Rect)> {
    let half = work.left + work.width() / 2;
    if at.1 <= screen.top {
        return Some((wm::Change::Maximize, work));
    }
    let r = if at.0 <= screen.left {
        Rect::new(work.left, work.top, half, work.bottom)
    } else if at.0 >= screen.right - 1 {
        Rect::new(half, work.top, work.right, work.bottom)
    } else {
        return None;
    };
    Some((wm::Change::Seen(r), r))
}

/// `outer` (the whole window) with each side moved as `seen` (as you see
/// it) moves to `to`: the window to put where it's seen at `to`.
pub fn outer_for(outer: Rect, seen: Rect, to: Rect) -> Rect {
    Rect::new(outer.left + to.left - seen.left, outer.top + to.top - seen.top, outer.right + to.right - seen.right, outer.bottom + to.bottom - seen.bottom)
}

/// The outline's corners, pixels at 100% (as Windows rounds a window's).
const CORNER: f32 = 8.0;

/// One pixel of an outline `w` x `h` at `scale`, as premultiplied BGRA: a
/// light line just inside its edge, a dark line either side of that so it
/// shows on light windows and dark, and a faint wash inside.
pub fn outline_pixel(x: i32, y: i32, w: i32, h: i32, scale: f32) -> [u8; 4] {
    let s = scale.max(1.0);
    let r = CORNER * s;
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    let (qx, qy) = (((x as f32 + 0.5) - hw).abs() - (hw - r), ((y as f32 + 0.5) - hh).abs() - (hh - r));
    // How far inside the rounded edge (negative outside).
    let d = -((qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - r);
    let band = |a: f32, b: f32| (d - a + 0.5).clamp(0.0, 1.0) * (b - d + 0.5).clamp(0.0, 1.0);
    let dark = band(0.0, s) + band(3.0 * s, 4.0 * s);
    let light = band(s, 3.0 * s);
    let wash = (d - 4.0 * s + 0.5).clamp(0.0, 1.0);
    let white = light * 0.9 + wash * 0.07;
    let alpha = (white + dark * 0.4).min(1.0);
    let c = (white * 255.0).round() as u8;
    [c, c, c, (alpha * 255.0).round() as u8]
}

/// An outline drawn over the screen where a dragged window would snap:
/// a layered window of its own that never takes a click.
pub struct Outline {
    hwnd: HWND,
    /// The size and scale it was last drawn at.
    drawn: Option<(i32, i32, u32)>,
    /// Where it shows now.
    pub at: Option<Rect>,
    /// How many times it has come up.
    pub shown: u64,
}

impl Outline {
    pub fn new() -> Option<Self> {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, RegisterClassW, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP};
        unsafe extern "system" fn proc(hwnd: HWND, message: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
            // SAFETY: passing on a message for our own window.
            unsafe { DefWindowProcW(hwnd, message, w, l) }
        }
        let class = windows::core::w!("NightSky-snap-outline");
        // SAFETY: window creation on this thread; the outline keeps the
        // window and destroys it in `drop`.
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(ex, class, windows::core::w!("Project Night Sky snap"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None).ok()?;
            Some(Self { hwnd, drawn: None, at: None, shown: 0 })
        }
    }

    /// Shows it at `r` (screen pixels), drawn for `scale`.
    pub fn show(&mut self, r: Rect, scale: f32) {
        use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SetWindowPos, ShowWindow};
        if self.at == Some(r) {
            return;
        }
        let (w, h) = (r.width().max(1), r.height().max(1));
        let key = (w, h, (scale * 100.0).round() as u32);
        if self.drawn != Some(key) {
            if !self.draw(r, scale) {
                return;
            }
            self.drawn = Some(key);
        } else {
            // SAFETY: our own window, moved.
            let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        if self.at.is_none() {
            // SAFETY: our own window, shown without taking anything.
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
            let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE) };
            self.shown += 1;
        }
        self.at = Some(r);
    }

    pub fn hide(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
        if self.at.take().is_some() {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// Draws it `r`'s size and puts it at `r`.
    fn draw(&mut self, r: Rect, scale: f32) -> bool {
        use windows::Win32::Foundation::{POINT, SIZE};
        use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BI_RGB, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject};
        use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
        let (w, h) = (r.width().max(1), r.height().max(1));
        let pixels = outline_pixels(w, h, scale);
        // SAFETY: a bitmap of our own, filled within its size, put on our own
        // layered window, and every GDI object let go of after.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                ReleaseDC(None, screen);
                return false;
            };
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
            let old = SelectObject(dc, bitmap.into());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let ok = UpdateLayeredWindow(self.hwnd, Some(screen), Some(&POINT { x: r.left, y: r.top }), Some(&SIZE { cx: w, cy: h }), Some(dc), Some(&POINT::default()), windows::Win32::Foundation::COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            ok
        }
    }
}

impl Drop for Outline {
    fn drop(&mut self) {
        // SAFETY: the window made in `new`.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.hwnd) };
    }
}

/// An outline `w` x `h` at `scale`, top row first, as premultiplied BGRA.
/// Only the band along its edge is worked out pixel by pixel; the middle
/// is the wash.
pub fn outline_pixels(w: i32, h: i32, scale: f32) -> Vec<u8> {
    let (wu, hu) = (w.max(1) as usize, h.max(1) as usize);
    let mut px = vec![0u8; wu * hu * 4];
    let band = ((CORNER + 5.0) * scale.max(1.0)).ceil() as i32 + 1;
    let wash = outline_pixel(w / 2, h / 2, w, h, scale);
    for y in 0..h {
        let edge_row = y < band || y >= h - band;
        for x in 0..w {
            let p = if edge_row || x < band || x >= w - band { outline_pixel(x, y, w, h, scale) } else { wash };
            let i = (y as usize * wu + x as usize) * 4;
            px[i..i + 4].copy_from_slice(&p);
        }
    }
    px
}

/// Where a window dragged (or sized, if `sizing` snaps) would snap now, as
/// you'd see it: None if it stays as it is.
pub fn target(grip: Grip, seen: Rect, edges: &wm::Edges, reach: i32, sizing: bool) -> Option<Rect> {
    let upright: Vec<wm::Line> = edges.upright.iter().map(|(_, l)| *l).collect();
    let level: Vec<wm::Line> = edges.level.iter().map(|(_, l)| *l).collect();
    let r = match grip {
        Grip::Move => {
            let (dx, dy) = wm::snap_to(seen, &upright, &level, edges.work, reach);
            seen.moved(dx, dy)
        }
        Grip::Size(sides) if sizing => wm::snap_sides(seen, sides, &upright, &level, edges.work, reach),
        Grip::Size(_) => seen,
    };
    (r != seen).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_moves_or_sizes_by_the_sides_that_moved() {
        let start = Rect::new(100, 100, 700, 500);
        assert_eq!(grip(start, Rect::new(160, 80, 760, 480)), Some(Grip::Move));
        assert_eq!(grip(start, Rect::new(100, 100, 740, 500)), Some(Grip::Size(Sides { right: true, ..Sides::default() })));
        assert_eq!(grip(start, Rect::new(60, 100, 700, 530)), Some(Grip::Size(Sides { left: true, bottom: true, ..Sides::default() })));
        assert_eq!(grip(start, Rect::new(0, 0, 1280, 1600)), None, "Windows snapped it to a half: not Project Night Sky's");
    }

    #[test]
    fn the_screens_edges_take_a_window_as_windows_does() {
        let (screen, work) = (Rect::new(0, 0, 2560, 1600), Rect::new(0, 0, 2560, 1540));
        assert_eq!(zone_in((1200, 0), screen, work), Some((wm::Change::Maximize, work)));
        assert_eq!(zone_in((0, 800), screen, work).unwrap().1, Rect::new(0, 0, 1280, 1540));
        assert_eq!(zone_in((2559, 800), screen, work).unwrap().1, Rect::new(1280, 0, 2560, 1540));
        assert_eq!(zone_in((1, 1), screen, work), None);
        assert_eq!(zone_in((1200, 1599), screen, work), None, "the bottom is only a place");
    }

    #[test]
    fn a_moved_window_is_put_where_it_is_seen_snapped() {
        // The whole window 7 px wider each side and below than where you see it.
        let (outer, seen) = (Rect::new(93, 100, 707, 507), Rect::new(100, 100, 700, 500));
        assert_eq!(outer_for(outer, seen, Rect::new(120, 90, 720, 490)), Rect::new(113, 90, 727, 497));
        assert_eq!(outer_for(outer, seen, Rect::new(100, 100, 740, 500)), Rect::new(93, 100, 747, 507), "sized: only its right side");
    }

    #[test]
    fn the_outline_is_a_light_line_with_dark_either_side_and_a_faint_wash() {
        let (w, h) = (400, 300);
        let px = outline_pixels(w, h, 1.0);
        let at = |x: i32, y: i32| px[((y * w + x) * 4) as usize..][..4].to_vec();
        // The middle: faint, never hiding what's under it.
        assert!(at(200, 150)[3] < 30 && at(200, 150)[3] > 5, "{:?}", at(200, 150));
        // Along the left side: dark at the very edge, light 2 px in.
        assert!(at(0, 150)[3] > 80 && at(0, 150)[0] < 30, "dark edge {:?}", at(0, 150));
        assert!(at(2, 150)[3] > 200 && at(2, 150)[0] > 200, "light line {:?}", at(2, 150));
        // The corner itself is rounded off: nothing there.
        assert_eq!(at(0, 0)[3], 0);
        // Premultiplied: no colour brighter than its alpha.
        assert!(px.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
        // At 200% the line is twice as thick.
        let px2 = outline_pixels(w, h, 2.0);
        assert!(px2[((150 * w + 4) * 4 + 3) as usize] > 200, "light 4 px in at 200%");
    }

    #[test]
    fn a_window_snaps_to_the_edges_it_can_see() {
        let edges = wm::Edges { upright: vec![(7, wm::Line { at: 1000, from: 0, to: 800 })], level: vec![], work: Rect::new(0, 0, 2560, 1600) };
        let seen = Rect::new(390, 200, 985, 600);
        assert_eq!(target(Grip::Move, seen, &edges, 25, true), Some(Rect::new(405, 200, 1000, 600)));
        let right = Grip::Size(Sides { right: true, ..Sides::default() });
        assert_eq!(target(right, seen, &edges, 25, true), Some(Rect::new(390, 200, 1000, 600)));
        assert_eq!(target(right, seen, &edges, 25, false), None, "sizing snaps off");
        assert_eq!(target(Grip::Move, Rect::new(500, 200, 900, 600), &edges, 25, true), None, "nothing near");
    }
}
