//! A window the overlay draws on, with what the five of them have in common:
//! its graphics, whether it's up, and how it's shown, hidden, drawn and let go.
//! They don't all do these the same way, so what differs is said where each one
//! is made or used.

use std::sync::Arc;
use std::time::{Duration, Instant};

use nightsky_theme::Theme;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetWindowPos, ShowWindow};
use windows::core::Result;

use super::gfx::{Gfx, Kept};

/// Moves a window and puts it up, over everything, without taking the focus.
pub(super) fn show_window(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    // SAFETY: our own window.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub(super) fn hide_window(hwnd: HWND) {
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
}

/// A rectangle in DIPs as whole pixels.
pub(super) fn pixels(r: D2D_RECT_F, scale: f32) -> (i32, i32, i32, i32) {
    ((r.left * scale) as i32, (r.top * scale) as i32, (r.right * scale) as i32, (r.bottom * scale) as i32)
}

/// What a surface draws with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Device {
    /// The renderer every window on the thread shares.
    Shared,
    /// A renderer of its own in software with every core to draw with, while it's in use.
    Motion,
    /// A device of its own on the graphics card.
    Card,
}

/// What Start's sheet draws with: the graphics card while it moves, and the
/// renderer every window shares when it's calm (one still frame, then only
/// what ticks) or when the card couldn't be had.
pub(super) fn start_device(calm: bool, card_failed: bool) -> Device {
    if calm || card_failed { Device::Shared } else { Device::Card }
}

/// How long after failing to make its graphics a surface tries again.
pub(super) const RETRY: Duration = Duration::from_secs(2);

/// When a surface may next try to make its graphics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Backoff(Option<Instant>);

impl Backoff {
    fn ready(&self, now: Instant) -> bool {
        self.0.is_none_or(|at| now >= at)
    }

    fn until(&mut self, at: Instant) {
        self.0 = Some(at);
    }

    fn clear(&mut self) {
        self.0 = None;
    }
}

pub(super) struct Surface {
    /// How it's named in the log.
    name: &'static str,
    pub hwnd: Option<HWND>,
    /// A window that can go up under this one and come down after it.
    under: Option<HWND>,
    /// It's in use, so it's up whenever this one is.
    under_up: bool,
    /// Where it was last put.
    at: (i32, i32, i32, i32),
    device: Device,
    backoff: Backoff,
    pub gfx: Option<Gfx>,
    pub shown: bool,
    /// The part of the window that takes the pointer, in pixels.
    pub area: Option<(i32, i32, i32, i32)>,
    /// Taking the pointer's clicks instead of letting them through.
    takes_pointer: bool,
    /// A renderer kept from before, drawn with instead of a new one.
    kept: Option<Kept>,
}

impl Surface {
    pub fn new(name: &'static str, hwnd: Option<HWND>) -> Self {
        Self { name, hwnd, under: None, under_up: false, at: (0, 0, 0, 0), device: Device::Shared, backoff: Backoff::default(), gfx: None, shown: false, area: None, takes_pointer: false, kept: None }
    }

    /// Takes the pointer's clicks, or lets them through to what's underneath.
    /// Never the focus: the window stays one that can't be activated.
    pub fn take_pointer(&mut self, take: bool) {
        use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_TRANSPARENT};
        let Some(hwnd) = self.hwnd.filter(|_| take != self.takes_pointer) else { return };
        self.takes_pointer = take;
        // SAFETY: our own window, changing one style bit.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let through = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if take { style & !through } else { style | through });
        }
    }

    pub fn under(mut self, hwnd: Option<HWND>) -> Self {
        self.under = hwnd;
        self
    }

    pub fn on(mut self, device: Device) -> Self {
        self.device = device;
        self
    }

    /// Draws with a renderer kept from an earlier window, when there is one.
    pub fn with_kept(mut self, kept: Option<Kept>) -> Self {
        self.kept = kept;
        self
    }

    /// Makes its graphics if it has none, in `theme` if it's given one. Having
    /// failed, it waits a while: a failure can pass, but not within a frame.
    pub fn open(&mut self, w: u32, h: u32, scale: f32, theme: Option<&Arc<Theme>>) {
        let now = Instant::now();
        let Some(hwnd) = self.hwnd.filter(|_| self.gfx.is_none() && self.backoff.ready(now)) else { return };
        let made = match (&self.kept, self.device) {
            (Some(k), _) => Gfx::on_kept(k, hwnd, w, h, scale),
            (None, Device::Shared) => Gfx::new(hwnd, w, h, scale),
            (None, Device::Motion) => Gfx::for_motion(hwnd, w, h, scale).or_else(|_| Gfx::new(hwnd, w, h, scale)),
            (None, Device::Card) => Gfx::on_graphics_card(hwnd, w, h, scale),
        };
        match made {
            Ok(mut g) => {
                if let Some(theme) = theme {
                    g.set_theme(theme.clone());
                }
                self.gfx = Some(g);
                self.backoff.clear();
            }
            Err(e) => {
                crate::log::warn(format!("{} graphics unavailable: {e}", self.name));
                self.backoff.until(now + RETRY);
            }
        }
    }

    /// When it can next try, if it's waiting to.
    pub fn retry_at(&self) -> Option<Instant> {
        self.backoff.0
    }

    /// Takes down its windows and lets go of its graphics, and doesn't make
    /// new ones until `at`.
    pub fn lose(&mut self, at: Instant) {
        self.hide();
        self.gfx = None;
        self.shown = false;
        self.area = None;
        self.backoff.until(at);
    }

    pub fn set_theme(&mut self, theme: &Arc<Theme>) {
        if let Some(g) = self.gfx.as_mut().filter(|g| !Arc::ptr_eq(&g.theme, theme)) {
            g.set_theme(theme.clone());
        }
    }

    /// Takes a new size; false if it couldn't.
    pub fn resize(&mut self, w: u32, h: u32, scale: f32) -> bool {
        self.gfx.as_mut().is_some_and(|g| g.resize(w, h, scale).is_ok())
    }

    /// The same, and if it couldn't it lets go of its graphics.
    pub fn fit(&mut self, w: u32, h: u32, scale: f32) -> bool {
        let fitted = self.resize(w, h, scale);
        if !fitted {
            self.gfx = None;
        }
        fitted
    }

    /// The window under this one, if it's in use.
    fn lower(&self) -> Option<HWND> {
        self.under.filter(|_| self.under_up)
    }

    /// Puts its windows up, the lower one first.
    pub fn show_at(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.at = (x, y, w, h);
        for hwnd in self.lower().into_iter().chain(self.hwnd) {
            show_window(hwnd, x, y, w, h);
        }
    }

    /// Takes its windows down, the lower one last.
    pub fn hide(&self) {
        for hwnd in self.hwnd.into_iter().chain(self.lower()) {
            hide_window(hwnd);
        }
    }

    /// Whether the window under this one is in use. It's left down otherwise:
    /// what it last showed would show again.
    pub fn use_under(&mut self, on: bool) {
        if on == self.under_up {
            return;
        }
        if !on && self.shown {
            self.under.into_iter().for_each(hide_window);
        }
        self.under_up = on;
        if on && self.shown {
            let (x, y, w, h) = self.at;
            self.show_at(x, y, w, h);
        }
    }

    /// Draws a frame with `paint`, when it has graphics. An error means the
    /// frame was lost; what that costs differs by surface.
    pub fn draw(&self, paint: impl FnOnce(&Gfx)) -> Result<()> {
        match &self.gfx {
            Some(g) => {
                paint(g);
                g.end()
            }
            None => Ok(()),
        }
    }

    /// The first frame of a window that's about to go up, which doesn't wait.
    pub fn draw_hidden(&self, paint: impl FnOnce(&Gfx)) -> Result<()> {
        match &self.gfx {
            Some(g) => {
                paint(g);
                g.end_hidden()
            }
            None => Ok(()),
        }
    }

    /// Lets go of its graphics; the next `open` makes new ones.
    pub fn release(&mut self) {
        self.gfx = None;
    }

    /// The window takes the pointer only inside `bounds`, in pixels.
    pub fn take_pointer_in(&mut self, bounds: (i32, i32, i32, i32)) {
        if Some(bounds) != self.area {
            self.area = Some(bounds);
            if let Some(hwnd) = self.hwnd {
                // SAFETY: Windows owns the region once set.
                unsafe {
                    let region = CreateRectRgn(bounds.0, bounds.1, bounds.2, bounds.3);
                    let _ = SetWindowRgn(hwnd, Some(region), true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_waits_and_then_it_tries_again() {
        let now = Instant::now();
        let mut backoff = Backoff::default();
        assert!(backoff.ready(now));
        backoff.until(now + RETRY);
        assert!(!backoff.ready(now));
        assert!(!backoff.ready(now + RETRY - Duration::from_millis(1)));
        assert!(backoff.ready(now + RETRY));
        backoff.clear();
        assert!(backoff.ready(now));
    }

    #[test]
    fn losing_its_graphics_leaves_it_ready_to_come_back_later() {
        let now = Instant::now();
        let mut surface = Surface::new("test", None);
        surface.shown = true;
        surface.area = Some((0, 0, 1, 1));
        surface.lose(now + RETRY);
        assert!(!surface.shown && surface.gfx.is_none() && surface.area.is_none());
        assert_eq!(surface.retry_at(), Some(now + RETRY));
    }
}
