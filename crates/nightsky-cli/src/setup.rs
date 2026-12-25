//! The scheduled task that starts the background app (see `nightsky_win::task`).

use std::process::{Command, ExitCode, Stdio};

use nightsky_win::{registry, task};

/// Where versions before the task kept "start with Windows".
const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "Project Night Sky";

fn background_app() -> Result<std::path::PathBuf, String> {
    let app = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("nightskyd.exe");
    if app.is_file() { Ok(app) } else { Err("nightskyd.exe isn't beside this tool".into()) }
}

/// Whether to start at sign-in: what the task says, or yes when there's no task.
/// That goes for a new install, and for one over a version that kept this in the
/// Run key, whose uninstaller has deleted it by the time this runs. It can't be
/// read sooner: the installer has no hook before that uninstaller.
fn wanted(task_starts_at_logon: Option<bool>) -> bool {
    task_starts_at_logon.unwrap_or(true)
}

fn outcome(done: Result<(), String>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("nightsky: {why}");
            ExitCode::FAILURE
        }
    }
}

pub fn install() -> ExitCode {
    let done = background_app().and_then(|app| task::install(&app, wanted(task::exists().then(task::at_logon))));
    if done.is_ok() {
        registry::delete(RUN, NAME);
    }
    outcome(done)
}

pub fn remove() -> ExitCode {
    registry::delete(RUN, NAME);
    // What Project Night Sky's look changed in Windows and other apps goes back.
    if let Ok(app) = background_app() {
        let _ = Command::new(app).arg("--let-go").status();
    }
    if task::exists() { outcome(task::remove()) } else { ExitCode::SUCCESS }
}

/// Brings back the taskbar a Project Night Sky that was forced to stop left hidden, as its
/// guard would have. A running Project Night Sky has it put away on purpose.
pub fn restore() -> ExitCode {
    if nightsky_ipc::Client::connect("cli").is_ok() {
        return outcome(Err("Project Night Sky is running, and it puts the taskbar back when it stops".into()));
    }
    match nightsky_win::dock::taskbar_original() {
        Some(autohid) if !nightsky_win::dock::put_taskbar_back(autohid) => outcome(Err("Windows' taskbar isn't up yet: try again once it is".into())),
        Some(_) => ExitCode::SUCCESS,
        None => {
            nightsky_win::dock::show_taskbars();
            ExitCode::SUCCESS
        }
    }
}

/// Through the task when there is one, so it belongs to nothing that's running
/// now. Otherwise, for a build that isn't installed, directly. It gets none of
/// this tool's pipes: whoever waits for this tool's output would wait for it too.
pub fn start() -> ExitCode {
    if task::exists() {
        return outcome(task::start());
    }
    outcome(background_app().and_then(|app| Command::new(app).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ()).map_err(|e| e.to_string())))
}

#[cfg(test)]
mod tests {
    use super::wanted;

    #[test]
    fn a_task_keeps_what_you_chose_and_with_none_it_starts_at_sign_in() {
        assert!(wanted(Some(true)));
        assert!(!wanted(Some(false)));
        assert!(wanted(None));
    }
}
