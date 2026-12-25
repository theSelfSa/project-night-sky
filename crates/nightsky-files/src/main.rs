//! Night Sky Files: a small, quick window on your files, in a process of its
//! own. It lists other people's folders and asks the shell about what's in
//! them: whatever goes wrong there never touches the background app.
//!
//! `nightsky-files.exe [folder]` opens a window, `--select <file>` one with
//! that file selected, and `--leave` asks the one that runs to end. Only one runs: a second hands over what it was asked
//! and ends. With its last window closed it stays a few minutes, at rest, so
//! that the next opens at once.

#![windows_subsystem = "windows"]

mod app;
mod bounds;
mod browser;
mod common;
mod data;
mod draw;
mod folder;
mod menu;
mod ops;
mod peek;
mod pick;
mod pics;
mod place;
mod shell;
mod side;
mod stage;
mod state;
mod tell;
#[cfg(test)]
mod testbox;
mod text;
mod watch;

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::HSTRING;

fn main() {
    nightsky_win::process::keep_hooks_out();
    let mut args = std::env::args_os().skip(1).peekable();
    if args.next_if(|a| a == "--leave").is_some() {
        return app::ask_to_leave();
    }
    let select = args.next_if(|a| a == "--select").is_some();
    let path = args.next().map(|a| common::typed(&a.to_string_lossy())).filter(|p| !p.as_os_str().is_empty()).map(|p| std::path::absolute(&p).unwrap_or(p));
    let host = app::host_class();
    // SAFETY: a name only we use; held as long as the program runs.
    let first = unsafe { CreateMutexW(None, false, &HSTRING::from(format!("Local\\{host}"))).is_ok() && GetLastError() != ERROR_ALREADY_EXISTS };
    if !first {
        // The one that runs may have only just started.
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until {
            if nightsky_win::files::ask(&host, path.as_deref().unwrap_or(Path::new("")), select) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    // SAFETY: this thread is the windows', and is joined to OLE for as long.
    let code = unsafe {
        let _ = OleInitialize(None);
        let code = app::run(path, select);
        OleUninitialize();
        code
    };
    std::process::exit(code);
}
