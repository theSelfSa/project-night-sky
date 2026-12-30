//! Project Night Sky's themes. One list of tokens ([`TOKENS`]) is the only place a themeable
//! value is named: it makes the [`Theme`] struct every surface draws from, and
//! the checks, the docs and the AI prompt.
//!
//! A theme is a package: a `theme.json` that `extends` another theme and writes
//! only what differs. Built-in and custom themes are the same format, so there
//! is no limit to how many there can be.
//!
//! To theme something new: add its tokens here, with a default that refers to
//! an existing token (`"@panel"`). Every theme ever made then works with it,
//! and those that care can write their own value.

mod accent;
mod catalog;
mod colour;
pub mod desk;
mod derive;
mod glass;
mod docs;
mod hct;
pub mod look;
mod pack;
mod palette;
pub mod pointer;
mod resolve;
mod scheme;
mod tone;
mod wall;
pub mod store;

pub use accent::accent_of;
pub use glass::{CLEAR, FROSTED, Pane};
pub use catalog::{Atmosphere, Centre, Digits, Form, Kind, Material, Motion, PointerStyle, Spec, StartStyle, SwitchStyle, TOKENS, Theme};
pub use colour::{contrast, hex, luminance, mix, over, parse_hex, readable_on};
pub use derive::{Simple, derive};
pub use docs::{ai_prompt, reference};
pub use pack::{Accent, AccentSource, FORMAT, Mode, Pack, Problem, read_pack, valid_id};
pub use resolve::{Reading, builtin, builtins, by_id, fix, readability, resolve, resolve_for};
pub use scheme::Scheme;
pub use tone::mode_of;
pub use desk::{ClockStyle, WidgetFrame};
pub use wall::{MenuForm, WallPicker, WallTransition};
