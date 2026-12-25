//! Project Night Sky's lock screen, as far as the rest of Project Night Sky needs it: the folder the
//! background app prepares and the window reads, and where the window is set up.
//!
//! The window itself is `nightsky-lock.exe` (`main.rs`). It has more rights over
//! other windows than an ordinary program, so it takes nothing on trust: this
//! folder is all it's told, in one strict format, and it accepts no commands.

pub mod behind;
pub mod fit;
pub mod note;
pub mod pack;
pub mod place;
