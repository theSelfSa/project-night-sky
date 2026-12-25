//! Desktop widgets: what is on each screen, drawn on the desktop in the
//! wallpaper's colours, edited there or from the settings app. What there is
//! and how it goes is `nightsky-widgets`'; this draws it and tells it what to
//! show. And the idle screen and cutouts, which share the pieces.

pub mod cutout;
pub mod feed;
pub mod glide;
pub mod idle;
pub mod key;
pub mod read;
pub mod reader;
pub mod sample;
pub mod scene;
pub mod sky;
pub mod store;
pub mod time;
pub mod clock;
pub mod host;
pub mod overlay;
pub mod pc;
pub mod pen;
pub mod show;
pub mod skin;
pub mod whole;

#[cfg(test)]
mod live;

pub use host::{Ask, Aside, Desk, Settings};
