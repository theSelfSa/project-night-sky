//! "Start with Windows": the scheduled task's logon trigger. A build that isn't
//! installed has no task, so it keeps using the per-user Run key.
//!
//! Asking Task Scheduler means running `schtasks.exe`, which is far too slow for
//! the UI thread, and the status reads this all the time. So the answer is kept
//! here, filled in at start and after each change, and the changes run aside.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use nightsky_win::{registry, task};

use super::{WM_APP_STATUS, post_to_app};
use crate::log;

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "Project Night Sky";

/// The last answer.
static ON: AtomicBool = AtomicBool::new(false);
/// One change at a time, so the last one asked for is the one that stays.
static CHANGING: Mutex<()> = Mutex::new(());

fn read() -> bool {
    if task::exists() { task::at_logon() } else { registry::has(RUN, NAME) }
}

fn change(on: bool) -> Result<(), String> {
    if task::exists() {
        // The task keeps the program it was made for: a build run from
        // somewhere else mustn't take over the installed one's start. If that
        // program isn't there, this one takes over: a task pointing at nothing
        // would never start Project Night Sky again.
        let exe = task::command().map_or_else(std::env::current_exe, Ok).map_err(|e| e.to_string())?;
        return task::install(&exe, on);
    }
    if !on {
        registry::delete(RUN, NAME);
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    registry::set(RUN, NAME, &format!("\"{}\"", exe.display())).map_err(|e| e.to_string())
}

/// Runs `job` aside, then says what's true now.
fn aside(job: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("nightsky-autostart".into()).spawn(move || {
        let _turn = CHANGING.lock().unwrap_or_else(|p| p.into_inner());
        job();
        ON.store(read(), Ordering::Release);
        post_to_app(WM_APP_STATUS);
    });
    if let Err(e) = spawned {
        log::warn(format!("could not reach start with Windows: {e}"));
    }
}

/// Looks up the answer, once when Project Night Sky starts.
pub(super) fn refresh() {
    aside(|| {});
}

pub(super) fn enabled() -> bool {
    ON.load(Ordering::Acquire)
}

pub(super) fn set(on: bool) {
    ON.store(on, Ordering::Release);
    aside(move || match change(on) {
        Ok(()) => log::info(if on { "will start with Windows" } else { "will not start with Windows" }),
        Err(e) => log::warn(format!("could not change start with Windows: {e}")),
    });
}
