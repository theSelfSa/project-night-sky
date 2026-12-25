//! Sets up `nightsky-lock`, Project Night Sky's lock screen. A scheduled task of SYSTEM's
//! starts it when Windows locks, as only SYSTEM can put a window above
//! Windows' own lock screen, so the program it runs must be where an ordinary
//! program can't change it: a folder of its own in Program Files, set up the
//! way `keys` is, and checked the same.
//!
//! The administrator step is told one thing, whose lock screen it is, as the
//! administrator who agrees may be someone else. That's taken only as a SID.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::keys::{TOUCH_PAUSE, end_all, escape, genuine, once_let_go, tasks};

/// As in `nightsky_lock::place`; a test holds them together.
const TASK: &str = "Night Sky Lock";
const EXE: &str = "nightsky-lock.exe";
const FOLDER: &str = "Night Sky Lock";
/// The program a release ships: see `keys`.
const SHA256: Option<&str> = option_env!("NIGHTSKY_LOCK_SHA256");

/// How the administrator step failed, as its exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NoProgram = 30,
    NotOurs = 31,
    NoProgramFiles = 32,
    NoUser = 33,
    Copy = 34,
    Task = 35,
    Remove = 36,
}

impl Failure {
    const ALL: [Failure; 7] = [Failure::NoProgram, Failure::NotOurs, Failure::NoProgramFiles, Failure::NoUser, Failure::Copy, Failure::Task, Failure::Remove];

    fn say(self) -> &'static str {
        match self {
            Failure::NoProgram => "nightsky-lock.exe isn't beside this tool",
            Failure::NotOurs => "nightsky-lock.exe isn't the file this Project Night Sky came with, so it wasn't set up",
            Failure::NoProgramFiles => "Program Files wasn't found",
            Failure::NoUser => "your account wasn't found",
            Failure::Copy => "nightsky-lock.exe couldn't be put in Program Files",
            Failure::Task => "Windows wouldn't make the task that starts it",
            Failure::Remove => "the lock screen couldn't be removed completely",
        }
    }

    fn of_code(code: u32) -> Option<Failure> {
        Self::ALL.into_iter().find(|f| *f as u32 == code)
    }
}

pub fn exit_code(done: Result<(), Failure>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => ExitCode::from(failure as u8),
    }
}

fn folder() -> Option<PathBuf> {
    Some(nightsky_win::shell::program_files()?.join(FOLDER))
}

/// Whether `text` is the SID of a person's account: on this PC, in a domain or
/// a Microsoft account (S-1-5-21-…), or a work account (S-1-12-1-…). Only that
/// goes into the task, which SYSTEM reads.
fn person(text: &str) -> bool {
    let rest = text.strip_prefix("S-1-5-21-").or_else(|| text.strip_prefix("S-1-12-1-"));
    let number = |p: &str| (1..=10).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u32>().is_ok();
    rest.is_some_and(|r| r.split('-').count() == 4 && r.split('-').all(number))
}

/// The task: SYSTEM's, when `user` locks. Only SYSTEM and administrators can
/// change it; everyone may read it, so that Settings can say how it stands.
/// Without `AllowStartOnDemand` nothing starts it but a lock.
fn task_xml(user: &str, exe: &Path) -> String {
    let exe = escape(&exe.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Shows Project Night Sky's lock screen above Windows' own when you lock the PC.</Description>
    <SecurityDescriptor>D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;AU)</SecurityDescriptor>
  </RegistrationInfo>
  <Triggers><SessionStateChangeTrigger><Enabled>true</Enabled><StateChange>SessionLock</StateChange><UserId>{user}</UserId></SessionStateChangeTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>false</AllowStartOnDemand>
    <ExecutionTimeLimit>PT1M</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>start {user}</Arguments></Exec></Actions>
</Task>
"#
    )
}

fn elevate(step: &str) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    match nightsky_win::shell::run_as_admin(&me.to_string_lossy(), &format!("lock {step}"))? {
        0 => Ok(()),
        code => Err(Failure::of_code(code).map_or_else(|| format!("setup ended with code {code}"), |f| f.say().to_string())),
    }
}

/// What the task Windows has says of itself, for `status`.
fn standing(xml: Option<&str>, me: Option<&str>) -> &'static str {
    let Some(xml) = xml else { return "stopped" };
    if !me.is_some_and(|me| xml.contains(&format!("start {me}</Arguments>"))) {
        return "other";
    }
    if xml.contains("<Enabled>false</Enabled>") { "stopped" } else { "on" }
}

/// One word for Settings: off, on, stopped (set up, but Windows won't start
/// it), other (set up for another account on this PC), or update when this
/// Project Night Sky carries a different one from the one set up.
pub fn status() -> &'static str {
    let Some(set_up) = folder().map(|f| f.join(EXE)).filter(|f| f.exists()) else { return "off" };
    let me = nightsky_win::process::user_sid();
    let stands = standing(tasks(&["/Query", "/TN", TASK, "/XML"]).ok().as_deref(), me.as_deref());
    let beside = std::env::current_exe().ok().map(|me| me.with_file_name(EXE));
    let differs = || beside.and_then(|b| std::fs::read(b).ok()).is_some_and(|ours| std::fs::read(set_up).is_ok_and(|theirs| ours != theirs));
    if stands != "other" && differs() { "update" } else { stands }
}

pub fn installed() -> bool {
    folder().is_some_and(|f| f.exists())
}

/// Asks Windows for administrator rights once, and sets it up for you.
pub fn install() -> Result<(), String> {
    let me = nightsky_win::process::user_sid().filter(|s| person(s)).ok_or(Failure::NoUser.say())?;
    elevate(&format!("install-now {me}"))
}

pub fn remove() -> Result<(), String> {
    if installed() { elevate("remove-now") } else { Ok(()) }
}

/// After an upgrade, as `keys refresh`: one you never set up stays that way.
pub fn refresh() -> Result<(), String> {
    if status() == "update" { install() } else { Ok(()) }
}

/// Run as administrator.
pub fn install_now(user: &str) -> Result<(), Failure> {
    if !person(user) {
        return Err(Failure::NoUser);
    }
    let source = std::env::current_exe().map_err(|_| Failure::NoProgram)?.with_file_name(EXE);
    // Read once: what's checked is what's copied, whatever happens to the file.
    let program = std::fs::read(source).map_err(|_| Failure::NoProgram)?;
    if !genuine(&program, SHA256) {
        return Err(Failure::NotOurs);
    }
    let folder = folder().ok_or(Failure::NoProgramFiles)?;
    end_all(EXE);
    std::fs::create_dir_all(&folder).map_err(|_| Failure::Copy)?;
    let exe = folder.join(EXE);
    once_let_go(TOUCH_PAUSE, || std::fs::write(&exe, &program)).map_err(|_| Failure::Copy)?;
    // In the protected folder, where nothing can change it before it's read.
    let xml = folder.join("task.xml");
    std::fs::write(&xml, nightsky_win::task::utf16_file(&task_xml(user, &exe))).map_err(|_| Failure::Task)?;
    let made = tasks(&["/Create", "/F", "/TN", TASK, "/XML", &xml.to_string_lossy()]);
    let _ = std::fs::remove_file(&xml);
    made.map(|_| ()).map_err(|_| Failure::Task)
}

/// Run as administrator. The task goes first: what's left can't start.
pub fn remove_now() -> Result<(), Failure> {
    let gone = tasks(&["/Delete", "/F", "/TN", TASK]).is_ok() || tasks(&["/Query", "/TN", TASK]).is_err();
    end_all(EXE);
    if let Some(folder) = folder().filter(|f| f.exists()) {
        once_let_go(TOUCH_PAUSE, || std::fs::remove_dir_all(&folder)).map_err(|_| Failure::Remove)?;
    }
    if gone { Ok(()) } else { Err(Failure::Remove) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";

    #[test]
    fn the_names_are_the_window_s_own() {
        use nightsky_lock::place;
        assert_eq!((TASK, EXE), (place::TASK, place::EXE));
        assert_eq!(folder(), place::installed_folder());
    }

    #[test]
    fn only_a_person_s_sid_goes_into_the_task() {
        for ok in [ME, "S-1-12-1-1-2-3-4"] {
            assert!(person(ok), "{ok}");
        }
        for bad in ["", "robin", "S-1-5-18", "S-1-5-32-544", "S-1-5-21-1-2-3", "S-1-5-21-1-2-3-4-5", "S-1-5-21-1-2-3-", "S-1-5-21-1-2-3-4</Arguments>", "S-1-5-21-1-2-3-4 x", "S-1-5-21-1-2-3-99999999999", "S-1-5-21-1-2-3-+4", "s-1-5-21-1-2-3-4"] {
            assert!(!person(bad), "{bad}");
        }
        assert!(nightsky_win::process::user_sid().is_some_and(|s| person(&s)), "and this account's is one");
        assert_eq!(install_now("S-1-5-18"), Err(Failure::NoUser));
    }

    /// Task Scheduler itself reads the task, and nothing is registered.
    #[test]
    fn windows_reads_the_task_as_it_is_meant() {
        let file = std::env::temp_dir().join(format!("nightsky-lock-task-{}.xml", std::process::id()));
        std::fs::write(&file, nightsky_win::task::utf16_file(&task_xml(ME, Path::new(r"C:\Program Files\Night Sky Lock\nightsky-lock.exe")))).unwrap();
        let script = format!(
            r"$s=New-Object -ComObject Schedule.Service;$s.Connect();$t=$s.NewTask(0);$t.XmlText=[IO.File]::ReadAllText('{}');
$g=$t.Triggers.Item(1);$a=$t.Actions.Item(1);$x=$t.Settings
@($t.Principal.UserId,$g.Type,$g.StateChange,$g.UserId,$g.Enabled,$a.Path,$a.Arguments,$x.AllowDemandStart,$x.ExecutionTimeLimit,$x.MultipleInstances,$x.DisallowStartIfOnBatteries,$x.StopIfGoingOnBatteries,$x.RunOnlyIfIdle,$x.Priority,$t.RegistrationInfo.SecurityDescriptor) -join '|'",
            file.display()
        );
        let shell = nightsky_win::shell::system_folder().unwrap().join(r"WindowsPowerShell\v1.0\powershell.exe");
        let said = std::process::Command::new(shell).args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().unwrap();
        let _ = std::fs::remove_file(&file);
        let said = String::from_utf8_lossy(&said.stdout).trim().to_string() + &String::from_utf8_lossy(&said.stderr);
        // Trigger 11 is a change of session, and change 7 a lock.
        // It gives SYSTEM's SID back by its name.
        let (who, said) = said.split_once('|').unwrap();
        assert!(["S-1-5-18", "SYSTEM"].contains(&who), "{who}");
        let meant = format!(r"11|7|{ME}|True|C:\Program Files\Night Sky Lock\nightsky-lock.exe|start {ME}|False|PT1M|2|False|False|False|4|D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;AU)");
        assert_eq!(said, meant);
    }

    #[test]
    fn how_it_stands_is_read_from_the_task() {
        let xml = task_xml(ME, Path::new("x.exe"));
        assert_eq!(standing(Some(&xml), Some(ME)), "on");
        assert_eq!(standing(Some(&xml.replace("<Enabled>true", "<Enabled>false")), Some(ME)), "stopped");
        assert_eq!(standing(Some(&xml), Some("S-1-5-21-1-2-3-4")), "other");
        assert_eq!(standing(None, Some(ME)), "stopped");
    }

    #[test]
    fn every_failure_comes_back_from_its_exit_code() {
        for failure in Failure::ALL {
            assert_eq!(Failure::of_code(failure as u32), Some(failure));
        }
        assert_eq!(Failure::of_code(1), None);
    }
}
