//! Windows gliding: one let go while it moved slides on and slows to a stop,
//! landing on the edge it snaps to; one the dial arranges glides there.
//!
//! The window is moved from outside, one `SetWindowPos` a frame that Windows
//! hands to the window's own thread without waiting for it.

use std::time::Instant;

use nightsky_win::window_motion::{self as wm, Rect};

use super::super::mass::Move;

/// How quickly a thrown window slows by default (per second): it travels
/// its release speed divided by this.
pub const FRICTION: f32 = 9.0;
/// The slowest release that throws, in pixels a second at 100%.
pub const THROW_SPEED: f32 = 900.0;
/// How far back the release speed is read, in ms.
pub const RELEASE_MS: f32 = 60.0;
/// The longest a slide takes, in ms.
pub const SLIDE_MS: f32 = 450.0;
/// How much of a window's title bar stays on its screen, in pixels at 100%.
pub const KEEP: f32 = 64.0;

/// Speed at release (pixels a second each way), from where the window was
/// when (ms, x, y): the last `RELEASE_MS` of the drag.
pub fn release_speed(samples: &[(f32, f32, f32)]) -> (f32, f32) {
    let Some(&(end, x1, y1)) = samples.last() else { return (0.0, 0.0) };
    let Some(&(start, x0, y0)) = samples.iter().find(|s| end - s.0 <= RELEASE_MS) else { return (0.0, 0.0) };
    let dt = (end - start) / 1000.0;
    if dt < 0.008 {
        return (0.0, 0.0);
    }
    ((x1 - x0) / dt, (y1 - y0) / dt)
}

/// Where a window thrown at `speed` from `at` comes to rest, slowing by `friction`.
pub fn rest_of(at: (f32, f32), speed: (f32, f32), friction: f32) -> (f32, f32) {
    (at.0 + speed.0 / friction, at.1 + speed.1 / friction)
}

/// How far along a slide is `t` ms into one of `ms`: slowing as `friction`
/// slows it (fast at first, easing to nothing), and there exactly at `ms`.
pub fn slide(t: f32, ms: f32, friction: f32) -> f32 {
    if t >= ms || ms <= 0.0 {
        return 1.0;
    }
    if t <= 0.0 {
        return 0.0;
    }
    let k = friction.max(0.1) / 1000.0;
    (1.0 - (-k * t).exp()) / (1.0 - (-k * ms).exp())
}

/// The window `r` (as you see it) moved as little as needed so its top
/// stays on the free area `work` and `keep` pixels of it stay across.
pub fn kept_on(r: Rect, work: Rect, keep: i32) -> Rect {
    let keep = keep.min(r.width());
    let dx = if r.right < work.left + keep {
        work.left + keep - r.right
    } else if r.left > work.right - keep {
        work.right - keep - r.left
    } else {
        0
    };
    let dy = if r.top < work.top {
        work.top - r.top
    } else if r.top > work.bottom - keep {
        work.bottom - keep - r.top
    } else {
        0
    };
    r.moved(dx, dy)
}

/// How a window let go of goes on: thrown (`glide`), slowing by
/// `friction`, and snapping where it rests (`snap_thrown`) or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    pub glide: bool,
    pub friction: f32,
    pub snap_thrown: bool,
}

impl Default for Feel {
    fn default() -> Self {
        Self { glide: true, friction: FRICTION, snap_thrown: true }
    }
}

/// Where a window let go of at `v` (as you see it) lands, and whether it
/// was thrown: on along its release `speed` if that's fast enough and
/// gliding is on, then onto the nearest of the edges `upright` and `level`
/// (or the free area's) within `reach` (0: no snap; a thrown one only if
/// it snaps where it rests), and a thrown one is kept on its screen. None:
/// it stays where it is.
#[allow(clippy::too_many_arguments)]
pub fn landing(v: Rect, speed: (f32, f32), scale: f32, feel: Feel, upright: &[wm::Line], level: &[wm::Line], work: Rect, reach: i32) -> Option<(Rect, bool)> {
    let thrown = feel.glide && speed.0.hypot(speed.1) >= THROW_SPEED * scale;
    let mut r = v;
    if thrown {
        let (x, y) = rest_of((v.left as f32, v.top as f32), speed, feel.friction);
        r = v.moved(x.round() as i32 - v.left, y.round() as i32 - v.top);
    }
    let reach = if thrown && !feel.snap_thrown { 0 } else { reach };
    let (dx, dy) = wm::snap_to(r, upright, level, work, reach);
    r = r.moved(dx, dy);
    if thrown {
        r = kept_on(r, work, (KEEP * scale).round() as i32);
    }
    (r != v).then_some((r, thrown))
}

/// How a glide goes: a throw slowing as friction slows it, or a move of
/// the motion language.
#[derive(Clone, Copy, Debug)]
pub enum Pace {
    /// Slowing by this friction.
    Slide(f32),
    Move(Move),
}

/// A window moving on its own, one `SetWindowPos` a frame.
pub struct Glide {
    pub hwnd: isize,
    from: (i32, i32),
    to: (i32, i32),
    /// Its new size, set on the first frame.
    size: Option<(i32, i32)>,
    born: Instant,
    ms: f32,
    pace: Pace,
    /// The last place sent.
    sent: Option<(i32, i32)>,
    pub frames: u32,
}

impl Glide {
    /// From `from` to `to`, both the whole window as `SetWindowPos` takes it.
    pub fn new(hwnd: isize, from: Rect, to: Rect, pace: Pace, now: Instant) -> Self {
        let ms = match pace {
            Pace::Slide(_) => SLIDE_MS,
            Pace::Move(m) => m.ms,
        };
        let size = (to.width() != from.width() || to.height() != from.height()).then_some((to.width(), to.height()));
        Self { hwnd, from: (from.left, from.top), to: (to.left, to.top), size, born: now, ms, pace, sent: None, frames: 0 }
    }

    /// Puts the window where it's going at once.
    pub fn land(&self) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos};
        let (w, h, size) = match self.size {
            Some((w, h)) => (w, h, Default::default()),
            None => (0, 0, SWP_NOSIZE),
        };
        // SAFETY: only queues the move for the window's own thread.
        let _ = unsafe { SetWindowPos(HWND(self.hwnd as *mut _), None, self.to.0, self.to.1, w, h, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | size) };
    }

    /// How far along it is, 0 to 1.
    fn along(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.born).as_secs_f32() * 1000.0;
        match self.pace {
            Pace::Slide(friction) => slide(t, self.ms, friction),
            Pace::Move(m) => m.at(t),
        }
    }

    /// Moves the window on to where it is `now`; false once it's there, or
    /// once it's not ours to move: minimized, maximized, closed, or put
    /// somewhere else (grabbed again, or moved by someone else).
    pub fn step(&mut self, now: Instant) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, IsZoomed, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos};
        let hwnd = HWND(self.hwnd as *mut _);
        // SAFETY: plain queries; a stale handle is simply not a window.
        if unsafe { !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() } {
            return false;
        }
        // Windows applies a move when the window's own thread gets to it,
        // a frame or so late: anywhere between where it started and the
        // last place sent is ours; anywhere else, someone else moved it.
        if let (Some(sent), Some(now_at)) = (self.sent, wm::outer(self.hwnd)) {
            let (x0, x1) = (self.from.0.min(sent.0) - 2, self.from.0.max(sent.0) + 2);
            let (y0, y1) = (self.from.1.min(sent.1) - 2, self.from.1.max(sent.1) + 2);
            if now_at.left < x0 || now_at.left > x1 || now_at.top < y0 || now_at.top > y1 {
                return false;
            }
        }
        let a = self.along(now);
        let at = ((self.from.0 as f32 + (self.to.0 - self.from.0) as f32 * a).round() as i32, (self.from.1 as f32 + (self.to.1 - self.from.1) as f32 * a).round() as i32);
        if self.sent != Some(at) || self.frames == 0 {
            let (w, h, size) = match self.size.take() {
                Some((w, h)) => (w, h, Default::default()),
                None => (0, 0, SWP_NOSIZE),
            };
            // SAFETY: only queues the move for the window's own thread.
            let _ = unsafe { SetWindowPos(hwnd, None, at.0, at.1, w, h, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | size) };
            self.sent = Some(at);
        }
        self.frames += 1;
        a < 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_speed_is_read_from_the_last_moment_of_the_drag() {
        // Slow, then 2000 px/s over the last 60 ms.
        let mut samples = vec![(0.0, 0.0, 0.0), (100.0, 10.0, 0.0), (200.0, 20.0, 0.0)];
        for k in 1..=6 {
            samples.push((200.0 + k as f32 * 10.0, 20.0 + k as f32 * 20.0, -(k as f32) * 5.0));
        }
        let (vx, vy) = release_speed(&samples);
        assert!((vx - 2000.0).abs() < 1.0 && (vy + 500.0).abs() < 1.0, "{vx} {vy}");
        assert_eq!(release_speed(&[(0.0, 5.0, 5.0)]), (0.0, 0.0), "one sample: still");
        assert_eq!(release_speed(&[]), (0.0, 0.0));
    }

    #[test]
    fn a_slide_starts_fast_slows_and_lands_exactly_on_time() {
        assert_eq!(slide(0.0, SLIDE_MS, FRICTION), 0.0);
        assert_eq!(slide(SLIDE_MS, SLIDE_MS, FRICTION), 1.0);
        assert_eq!(slide(SLIDE_MS + 50.0, SLIDE_MS, FRICTION), 1.0);
        let steps: Vec<f32> = (0..=45).map(|k| slide(k as f32 * 10.0, SLIDE_MS, FRICTION)).collect();
        for pair in steps.windows(2) {
            assert!(pair[1] >= pair[0], "it never goes back");
        }
        let (first, last) = (steps[1] - steps[0], steps[45] - steps[44]);
        assert!(first > 5.0 * last, "slowing: {first} then {last}");
        // A throw at 2000 px/s goes 2000/9 px, about 222.
        let (x, _) = rest_of((100.0, 0.0), (2000.0, 0.0), FRICTION);
        assert!((x - 322.2).abs() < 0.5);
    }

    /// [`landing`] with other windows seen whole, and the default feel.
    fn land(v: Rect, speed: (f32, f32), scale: f32, glide: bool, others: &[Rect], work: Rect, reach: i32) -> Option<(Rect, bool)> {
        landed(v, speed, scale, Feel { glide, ..Feel::default() }, others, work, reach)
    }

    fn landed(v: Rect, speed: (f32, f32), scale: f32, feel: Feel, others: &[Rect], work: Rect, reach: i32) -> Option<(Rect, bool)> {
        let upright: Vec<wm::Line> = others.iter().flat_map(|o| [wm::Line { at: o.left, from: o.top, to: o.bottom }, wm::Line { at: o.right, from: o.top, to: o.bottom }]).collect();
        let level: Vec<wm::Line> = others.iter().flat_map(|o| [wm::Line { at: o.top, from: o.left, to: o.right }, wm::Line { at: o.bottom, from: o.left, to: o.right }]).collect();
        landing(v, speed, scale, feel, &upright, &level, work, reach)
    }

    #[test]
    fn a_window_let_go_is_thrown_snapped_or_left() {
        let work = Rect::new(0, 0, 1920, 1040);
        let v = Rect::new(500, 300, 1100, 700);
        // Let go of still, far from anything: it stays.
        assert_eq!(land(v, (0.0, 0.0), 1.0, true, &[], work, 25), None);
        // Still, 20 px from another window's left side: it snaps beside it.
        let other = Rect::new(1120, 250, 1600, 800);
        assert_eq!(land(v, (0.0, 0.0), 1.0, true, &[other], work, 25), Some((Rect::new(520, 300, 1120, 700), false)));
        // No reach (Alt held, or snap off): it stays.
        assert_eq!(land(v, (0.0, 0.0), 1.0, true, &[other], work, 0), None);
        // Thrown at 1800 px/s to the right: 200 px on, then onto the free
        // area's edge 20 px further.
        assert_eq!(land(v, (1800.0, 0.0), 1.0, true, &[], Rect::new(0, 0, 1320, 1040), 25), Some((Rect::new(720, 300, 1320, 700), true)));
        // Too slow to throw at 200%: snapped only.
        assert_eq!(land(v, (1700.0, 0.0), 2.0, true, &[], work, 25), None);
        // Glide off: never thrown.
        assert_eq!(land(v, (5000.0, 0.0), 1.0, false, &[], work, 25), None);
        // Thrown hard off the bottom: its top comes back on screen.
        let (r, thrown) = land(v, (0.0, 9000.0), 1.0, true, &[], work, 25).unwrap();
        assert!(thrown && r.top == work.bottom - 64, "{r:?}");
        // Not snapping where it rests: it stops 20 px short of the edge.
        let off = Feel { snap_thrown: false, ..Feel::default() };
        assert_eq!(landed(v, (1800.0, 0.0), 1.0, off, &[], Rect::new(0, 0, 1320, 1040), 25), Some((Rect::new(700, 300, 1300, 700), true)));
        // Slowing twice as fast: it goes half as far.
        let slow = Feel { friction: 2.0 * FRICTION, snap_thrown: false, ..Feel::default() };
        assert_eq!(landed(v, (1800.0, 0.0), 1.0, slow, &[], work, 25), Some((Rect::new(600, 300, 1200, 700), true)));
    }

    #[test]
    fn a_thrown_window_keeps_its_title_bar_on_the_screen() {
        let work = Rect::new(0, 0, 1920, 1040);
        assert_eq!(kept_on(Rect::new(100, 100, 700, 500), work, 64), Rect::new(100, 100, 700, 500));
        assert_eq!(kept_on(Rect::new(1900, 100, 2500, 500), work, 64), Rect::new(1856, 100, 2456, 500), "off the right: 64 px stay");
        assert_eq!(kept_on(Rect::new(-700, -50, -100, 350), work, 64), Rect::new(-536, 0, 64, 400), "off the left and the top");
        assert_eq!(kept_on(Rect::new(300, 1100, 900, 1500), work, 64), Rect::new(300, 976, 900, 1376), "below the screen: its top comes back");
    }
}
