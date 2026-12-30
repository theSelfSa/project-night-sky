//! Sets up `nightsky-keys`, which needs administrator rights, so that it starts
//! at sign-in with no prompt. It lives in Program Files rather than beside the
//! rest of Project Night Sky: that folder can be written without administrator rights,
//! and a task running a file there would hand those rights to anything.
//!
//! The step that runs as administrator trusts nothing in that folder. It checks
//! the helper against a hash built into this program, and it says how it went
//! with its exit code rather than a file. This program sits in that folder too,
//! and only a signature could vouch for it, so this raises the bar and doesn't
//! close the hole: see the README.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use sha2::{Digest, Sha256};

const TASK: &str = "Night Sky Keys";
const EXE: &str = "nightsky-keys.exe";
const TOUCH_TRIES: u32 = 20;
pub(crate) const TOUCH_PAUSE: Duration = Duration::from_millis(100);
/// The helper a release ships, as lowercase hex, from `tools\release.ps1`, which
/// builds the helper first. A build script can't do this: cargo builds the two
/// side by side. A build without it, such as a dev build, doesn't check.
const HELPER_SHA256: Option<&str> = option_env!("NIGHTSKY_KEYS_SHA256");

/// How the administrator step failed, as its exit code: it has no console, and
/// nothing it writes where an ordinary program can reach is safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NoHelper = 20,
    NotOurs = 21,
    NoProgramFiles = 22,
    NoUser = 23,
    Copy = 24,
    Task = 25,
    Remove = 26,
}

impl Failure {
    const ALL: [Failure; 7] = [Failure::NoHelper, Failure::NotOurs, Failure::NoProgramFiles, Failure::NoUser, Failure::Copy, Failure::Task, Failure::Remove];

    fn say(self) -> &'static str {
        match self {
            Failure::NoHelper => "nightsky-keys.exe isn't beside this tool",
            Failure::NotOurs => "nightsky-keys.exe isn't the file this Project Night Sky came with, so it wasn't set up",
            Failure::NoProgramFiles => "Program Files wasn't found",
            Failure::NoUser => "your account's name wasn't found",
            Failure::Copy => "nightsky-keys.exe couldn't be put in Program Files",
            Failure::Task => "Windows wouldn't make the task that starts it",
            Failure::Remove => "nightsky-keys.exe couldn't be removed from Program Files",
        }
    }

    fn of_code(code: u32) -> Option<Failure> {
        Self::ALL.into_iter().find(|f| *f as u32 == code)
    }
}

/// What an administrator step comes to, for the process to exit with.
pub fn exit_code(done: Result<(), Failure>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => ExitCode::from(failure as u8),
    }
}

/// Whether `bytes` are the helper this build expects.
pub(crate) fn genuine(bytes: &[u8], expected: Option<&str>) -> bool {
    expected.is_none_or(|hash| Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>() == hash)
}

fn folder() -> Option<PathBuf> {
    Some(nightsky_win::shell::program_files()?.join("Project Night Sky"))
}

/// Runs schtasks; what it printed.
pub(crate) fn tasks(args: &[&str]) -> Result<String, String> {
    let tool = nightsky_win::shell::system_folder().ok_or("the Windows system folder wasn't found")?.join("schtasks.exe");
    let done = Command::new(tool).args(args).output().map_err(|e| e.to_string())?;
    if done.status.success() { Ok(String::from_utf8_lossy(&done.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&done.stderr).trim().to_string()) }
}

fn stop() {
    let _ = tasks(&["/End", "/TN", TASK]);
    end_all(EXE);
}

/// Ends every program called `exe`.
pub(crate) fn end_all(exe: &str) {
    if let Some(tool) = nightsky_win::shell::system_folder().map(|f| f.join("taskkill.exe")) {
        let _ = Command::new(tool).args(["/F", "/IM", exe]).output();
    }
}

/// Windows lets go of a killed program's file a moment after it's gone, so what
/// touches the file right after `stop` gets a few tries, this far apart.
pub(crate) fn once_let_go<T, E>(pause: Duration, mut touch: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 1..TOUCH_TRIES {
        if let Ok(done) = touch() {
            return Ok(done);
        }
        std::thread::sleep(pause);
    }
    touch()
}

/// Asks Windows for administrator rights to run `nightsky keys <step>`, and says
/// how it went.
pub fn elevate(step: &str) -> Result<(), String> {
    // It runs as you with your administrator rights. Someone else's password at
    // the prompt would set it up for them.
    if step == "install-now" && !nightsky_win::process::administrator() {
        return Err("this needs an administrator account, and yours isn't one".into());
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    match nightsky_win::shell::run_as_admin(&me.to_string_lossy(), &format!("keys {step}"))? {
        0 => Ok(()),
        code => Err(Failure::of_code(code).map_or_else(|| format!("setup ended with code {code}"), |f| f.say().to_string())),
    }
}

/// One word for Settings: off, on, stopped, or update when this Project Night Sky carries
/// a different helper from the one set up.
pub fn status() -> &'static str {
    let Some(set_up) = folder().map(|f| f.join(EXE)).filter(|f| f.exists()) else { return "off" };
    let beside = std::env::current_exe().ok().map(|me| me.with_file_name(EXE));
    if beside.and_then(|b| std::fs::read(b).ok()).is_some_and(|ours| std::fs::read(set_up).is_ok_and(|theirs| ours != theirs)) {
        return "update";
    }
    if nightsky_win::admin_keys::running() {
        "on"
    } else if nightsky_win::process::administrator() {
        "stopped"
    } else {
        // Another account's: nothing here to start.
        "off"
    }
}

/// After an upgrade: brings a helper you set up up to date, which needs the
/// Windows prompt again. A helper you never set up stays that way.
pub fn refresh() -> Result<(), String> {
    if status() == "update" { elevate("install-now") } else { Ok(()) }
}

/// True once set up.
pub fn installed() -> bool {
    folder().is_some_and(|f| f.join(EXE).exists())
}

pub(crate) fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The task: at your sign-in, as administrator, for as long as you're signed in.
fn task_xml(user: &str, exe: &Path) -> String {
    let (user, exe) = (escape(user), escape(&exe.to_string_lossy()));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
    <RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>
"#
    )
}

/// Run as administrator. The task's file stays in the protected folder, where
/// nothing can change it between writing and reading.
pub fn install_now() -> Result<(), Failure> {
    let source = std::env::current_exe().map_err(|_| Failure::NoHelper)?.with_file_name(EXE);
    // Read once: what's checked is what's copied, whatever happens to the file.
    let helper = std::fs::read(source).map_err(|_| Failure::NoHelper)?;
    if !genuine(&helper, HELPER_SHA256) {
        return Err(Failure::NotOurs);
    }
    let folder = folder().ok_or(Failure::NoProgramFiles)?;
    let user = nightsky_win::process::user().ok_or(Failure::NoUser)?;
    stop();
    std::fs::create_dir_all(&folder).map_err(|_| Failure::Copy)?;
    let exe = folder.join(EXE);
    once_let_go(TOUCH_PAUSE, || std::fs::write(&exe, &helper)).map_err(|_| Failure::Copy)?;
    let xml = folder.join("task.xml");
    std::fs::write(&xml, nightsky_win::task::utf16_file(&task_xml(&user, &exe))).map_err(|_| Failure::Task)?;
    let made = tasks(&["/Create", "/F", "/TN", TASK, "/XML", &xml.to_string_lossy()]);
    let _ = std::fs::remove_file(&xml);
    made.map_err(|_| Failure::Task)?;
    tasks(&["/Run", "/TN", TASK]).map(|_| ()).map_err(|_| Failure::Task)
}

/// Run as administrator.
pub fn remove_now() -> Result<(), Failure> {
    stop();
    let gone = tasks(&["/Delete", "/F", "/TN", TASK]);
    if let Some(folder) = folder() {
        once_let_go(TOUCH_PAUSE, || std::fs::remove_dir_all(&folder)).map_err(|_| Failure::Remove)?;
    }
    gone.map(|_| ()).map_err(|_| Failure::Task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_is_escaped_and_marked_as_utf16() {
        let xml = task_xml("PC&\\robin", Path::new(r"C:\Program Files\Project Night Sky\nightsky-keys.exe"));
        assert!(xml.contains("<UserId>PC&amp;\\robin</UserId>"));
        assert!(xml.contains(r"<Command>C:\Program Files\Project Night Sky\nightsky-keys.exe</Command>"));
        assert_eq!(&nightsky_win::task::utf16_file("A")[..4], &[0xFF, 0xFE, b'A', 0]);
        assert!(xml.contains("<Priority>4</Priority>") && xml.contains("<RestartOnFailure>"));
    }

    #[test]
    fn only_the_file_with_the_built_in_hash_passes() {
        // The hash of "abc", from the SHA-256 standard.
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(genuine(b"abc", Some(hash)));
        assert!(!genuine(b"abd", Some(hash)));
        assert!(genuine(b"anything", None));
    }

    #[test]
    fn a_file_still_held_gets_more_tries_and_one_that_stays_held_fails() {
        let mut tries = 0;
        let touched: Result<u32, ()> = once_let_go(Duration::ZERO, || {
            tries += 1;
            if tries < 3 { Err(()) } else { Ok(tries) }
        });
        assert_eq!(touched, Ok(3));
        let mut tries = 0;
        let held: Result<(), ()> = once_let_go(Duration::ZERO, || {
            tries += 1;
            Err(())
        });
        assert_eq!((held, tries), (Err(()), TOUCH_TRIES));
    }

    #[test]
    fn every_failure_comes_back_from_its_exit_code() {
        for failure in Failure::ALL {
            assert_eq!(Failure::of_code(failure as u32), Some(failure));
        }
        assert_eq!(Failure::of_code(1), None);
    }
}
