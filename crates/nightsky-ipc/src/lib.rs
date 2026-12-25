//! The local channel between Project Night Sky's background app and everything that talks
//! to it: the settings app, the VS Code and browser extensions, Claude Code
//! hooks and the `nightsky` command line. See docs/IPC.md.
//!
//! JSON objects, one per line, over the named pipe `\\.\pipe\nightsky-<session>`,
//! which only the signed-in user (and SYSTEM) may open.

#![cfg(windows)]

mod client;
pub mod menu;
mod server;

pub use client::Client;
pub use server::{ClientId, Server};
pub use serde_json::{Value, json};

use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;

/// The channel of this Windows session. Pipes are shared by the whole machine
/// and Project Night Sky runs once a session, so each signed-in user's has a name of its own.
pub fn pipe_name() -> String {
    // A development build can be tried beside the Project Night Sky that runs.
    #[cfg(debug_assertions)]
    if let Ok(name) = std::env::var("NIGHTSKY_PIPE") {
        return format!(r"\\.\pipe\nightsky-{name}");
    }
    let mut session = 0;
    // SAFETY: writes the session id into `session`.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    pipe_in(session)
}

fn pipe_in(session: u32) -> String {
    format!(r"\\.\pipe\nightsky-{session}")
}

#[cfg(test)]
mod tests {
    use super::{pipe_in, pipe_name};

    #[test]
    fn each_session_has_a_pipe_of_its_own() {
        assert_eq!(pipe_in(2), r"\\.\pipe\nightsky-2");
        assert_ne!(pipe_in(2), pipe_in(3));
    }

    #[test]
    fn this_process_has_a_session() {
        assert!(pipe_name().starts_with(r"\\.\pipe\nightsky-"));
    }
}
