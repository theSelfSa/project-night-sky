//! The picker's backdrop: the desktop's own wallpaper layer, live, under the
//! cards. skwd-wall's picker is a transparent overlay over the real wallpaper;
//! on Windows the same is a DWM thumbnail of Progman (the one top-level window
//! that holds the wallpaper layer, Wallpaper Engine's window and Project Night Sky's paper
//! included), drawn sharp at 1:1 by DWM at no cost to us (exact to the pixel, 0
//! ms of our time). App windows stay behind it, out of the way.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};
use windows::core::w;

/// The part of Progman that is the screen at `screen` (x, y, w, h in
/// screen pixels), in Progman's own coordinates: Progman spans every
/// screen, from its own top left.
pub(crate) fn source_rect(screen: (i32, i32, i32, i32), progman: (i32, i32)) -> RECT {
    let (x, y, w, h) = screen;
    RECT { left: x - progman.0, top: y - progman.1, right: x - progman.0 + w, bottom: y - progman.1 + h }
}

/// The thumbnail's opacity for the picker's fade (0 to 1).
pub(crate) fn opacity(on: f32) -> u8 {
    (on.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A live thumbnail of the wallpaper layer in a window; let go when dropped.
pub(crate) struct Thumb {
    id: isize,
    props: DWM_THUMBNAIL_PROPERTIES,
}

impl Thumb {
    /// Shows the screen at `screen` (screen pixels) in all of `dest`, which
    /// covers it; none when Progman can't be had (the cards then sit over
    /// the screen as it is, as skwd-wall's do).
    pub(crate) fn show(dest: HWND, screen: (i32, i32, i32, i32), on: f32) -> Option<Self> {
        // SAFETY: plain queries and DWM calls on our own window and Progman.
        unsafe {
            let progman = FindWindowW(w!("Progman"), None).ok()?;
            let mut r = RECT::default();
            GetWindowRect(progman, &mut r).ok()?;
            let id = DwmRegisterThumbnail(dest, progman).ok()?;
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT { left: 0, top: 0, right: screen.2, bottom: screen.3 },
                rcSource: source_rect(screen, (r.left, r.top)),
                opacity: opacity(on),
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
            };
            let thumb = Self { id, props };
            if DwmUpdateThumbnailProperties(id, &thumb.props).is_err() {
                return None;
            }
            Some(thumb)
        }
    }

    /// Fades it with the cards.
    pub(crate) fn fade(&mut self, on: f32) {
        let o = opacity(on);
        if o == self.props.opacity {
            return;
        }
        self.props.opacity = o;
        self.props.dwFlags = DWM_TNP_OPACITY;
        // SAFETY: our own thumbnail.
        let _ = unsafe { DwmUpdateThumbnailProperties(self.id, &self.props) };
    }
}

impl Drop for Thumb {
    fn drop(&mut self) {
        // SAFETY: registered by `show`, let go once.
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_screen_shows_its_own_part_of_the_wallpaper_layer() {
        // Progman from the left screen's top left: the right screen is offset.
        let r = source_rect((2560, 0, 1920, 1080), (0, 0));
        assert_eq!((r.left, r.top, r.right, r.bottom), (2560, 0, 4480, 1080));
        // A screen left of the main one: Progman starts there.
        let r = source_rect((0, 0, 2560, 1600), (-1920, -200));
        assert_eq!((r.left, r.top, r.right, r.bottom), (1920, 200, 4480, 1800));
        assert_eq!((opacity(0.0), opacity(0.5), opacity(1.0), opacity(2.0)), (0, 128, 255, 255));
    }
}
