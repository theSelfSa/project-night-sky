//! Pictures for rotating rings (game covers, wallpapers, app icons) and app
//! icons for the dock and the switcher, loaded on a thread of their own so
//! turning the knob never waits for a disk.

use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use super::{Art, Island, Shelf, Show};

/// Longest side of a cover: sharp on the wheel's screen, full-screen at 150%.
const COVER_PX: u32 = 400;
/// Longest side of an app's icon: the most it's drawn at, on the stack's cards.
const ICON_PX: u32 = 96;
/// The largest an icon is drawn on the dock or the rail as it came, in DIPs.
const ICON_DIPS: f32 = 36.0;
/// The largest the dock draws an icon now ([dock] icon and magnify), DIPs as f32 bits.
static DOCK_ICON: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The dock now draws icons at most `dips` big: true when that changes the
/// size they're made at, so they're loaded again.
pub(super) fn set_dock_icon(dips: f32) -> bool {
    let was = icon_dips();
    DOCK_ICON.store(dips.to_bits(), std::sync::atomic::Ordering::Release);
    icon_dips() != was
}

/// The largest an icon is drawn on the dock or the rail, in DIPs.
pub(super) fn icon_dips() -> f32 {
    ICON_DIPS.max(f32::from_bits(DOCK_ICON.load(std::sync::atomic::Ordering::Acquire)))
}

/// How big an icon is loaded: as before, larger by as much as the dock draws
/// it larger, so it's never scaled up. Windows keeps 256 at most.
fn icon_px() -> u32 {
    ((icon_dips() / ICON_DIPS * ICON_PX as f32).ceil() as u32).clamp(ICON_PX, 256)
}

/// Starts the loader; send it a picture's name (a path, or `shell:` name) and
/// where it goes, and the island gets a [`Show::Art`] for it.
pub fn start(island: Island) -> Sender<(String, Shelf)> {
    let (tx, rx) = channel::<(String, Shelf)>();
    let _ = std::thread::Builder::new().name("nightsky-art".into()).spawn(move || {
        // SAFETY: COM for this thread, which only loads pictures.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for (key, shelf) in rx {
            let px = match shelf {
                Shelf::Icons => icon_px(),
                Shelf::Covers => COVER_PX,
            };
            let art = nightsky_win::thumbs::load(&key, px).map(|(pixels, width, height)| Arc::new(Art { pixels, width, height }));
            island.show(Show::Art { key, art, shelf });
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An icon is loaded and made at least as big as the dock ever draws it,
    /// swollen: never scaled up. As it came, as before.
    #[test]
    fn icons_are_made_as_big_as_the_dock_draws_them() {
        assert!(!set_dock_icon(28.0 * 1.24), "as it came: nothing changes");
        assert_eq!((icon_dips(), icon_px()), (ICON_DIPS, ICON_PX));
        assert!(set_dock_icon(64.0));
        assert_eq!(icon_dips(), 64.0);
        assert!(icon_px() as f32 >= 64.0 * 2.5, "sharp at 250%: {}", icon_px());
        assert!(set_dock_icon(48.0 * 2.0));
        assert_eq!(icon_px(), 256, "Windows keeps no bigger");
        assert!(set_dock_icon(0.0));
        assert_eq!((icon_dips(), icon_px()), (ICON_DIPS, ICON_PX));
    }
}
