//! Windows transport for the Ulanzi D100H: finds the dial's vendor HID channel,
//! does the handshake that starts a connected-mode session, keeps it alive with a heartbeat and hands
//! the dial back to its stored shortcuts when the session ends.

#![cfg(windows)]

mod arrival;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod hid;
mod session;

pub use arrival::ArrivalWatcher;
pub use hid::{OwnedHandle, PRODUCT_ID, VENDOR_ID};
pub use session::{Dial, DialEvent, DialHandle, Error, Hid, Transport, timed_out};
