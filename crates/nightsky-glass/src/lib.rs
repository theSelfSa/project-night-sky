//! Glass: see-through windows for other apps, as Windhawk's
//! translucent-windows did, done Project Night Sky's way.
//!
//! **The outside layer** works from Project Night Sky's own process and never enters
//! another: a backdrop (acrylic, mica, tabbed), the dark title, corners,
//! border and title colours, and the frame extended into the window, all
//! through DWM's own window attributes ([`dwm`]). Apps whose content is
//! transparent (Notepad, File Explorer and other XAML apps) turn glass
//! throughout; classic apps get a glass title and frame.
//!
//! **The inside layer**, only for apps you pick, is Project Night Sky's hook DLL
//! (`crates/nightsky-glass-hook`), loaded through a per-thread hook on the
//! app's window thread ([`inject`]), after the hard rules in [`deny`] said
//! yes. It makes the app's own classic content see-through.
//!
//! Which windows get what comes from `[glass]` ([`rule`]); [`keep`] holds
//! what each window had, so turning Glass off gives it back exactly.

#[path = "../../nightsky-glass-hook/src/shared.rs"]
pub mod shared;

pub mod deny;
pub mod dwm;
pub mod facts;
pub mod inject;
pub mod keep;
pub mod rule;
pub mod window;

/// The Windhawk mod Glass stands back for while it's on.
pub const WINDHAWK_MOD: &str = "translucent-windows";

/// Whether Windhawk's translucent-windows is installed and on: then Glass
/// does nothing at all, as both would change the same windows.
pub fn windhawk_on() -> bool {
    nightsky_win::window_motion::windhawk_on(WINDHAWK_MOD)
}
