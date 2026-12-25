//! Wire protocol of the Ulanzi D100H dial.
//!
//! The dial talks on a vendor HID channel (usage page 0xFFFD, report ID 0xFB).
//! Every message is 16 plaintext bytes, sent as two TEA-encrypted 8-byte blocks
//! inside a 65-byte report. Short messages use only the first block; the second
//! block then carries encrypted zeros.
//!
//! This crate is pure logic (no I/O), so every rule here is covered by tests
//! built from traffic captured on a real dial.

#![forbid(unsafe_code)]

mod auth;
mod frame;
mod message;
mod tea;

pub use auth::Challenge;
pub use frame::{PLAIN_LEN, REPORT_ID, REPORT_LEN, decode_report, encode_report};
pub use message::{Command, Control, Message};
pub use tea::{decrypt_block, encrypt_block};
