//! How Project Night Sky gets started: a scheduled task of your own, which needs no
//! administrator rights. Task Scheduler is the parent, so Project Night Sky never belongs
//! to whatever asked for it and can't be taken down with a terminal or an app
//! that closes. The task starts it at sign-in if you want that, and again if it
//! fails.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Globalization::{CP_OEMCP, MB_PRECOMPOSED, MultiByteToWideChar};

const NAME: &str = "Project Night Sky";
const NO_WINDOW: u32 = 0x0800_0000;

fn schtasks(args: &[&str]) -> Result<String, String> {
    let tool = crate::shell::system_folder().ok_or("the Windows system folder wasn't found")?.join("schtasks.exe");
    let done = Command::new(tool).args(args).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    if done.status.success() { Ok(printed(&done.stdout)) } else { Err(printed(&done.stderr).trim().to_string()) }
}

/// What a console tool printed. Its XML says UTF-16 whatever it really is, and a
/// tool writing to a pipe uses the console's code page unless it was told
/// otherwise, so that's what's left when the bytes are neither kind of Unicode.
fn printed(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest),
        [_, 0, ..] => wide(bytes),
        _ => std::str::from_utf8(bytes).map_or_else(|_| from_code_page(bytes, CP_OEMCP), |text| text.trim_start_matches('\u{FEFF}').to_string()),
    }
}

fn wide(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    String::from_utf16_lossy(&units)
}

fn from_code_page(bytes: &[u8], page: u32) -> String {
    // SAFETY: the first call only measures; the second fills a buffer of that size.
    unsafe {
        let mut units = vec![0u16; MultiByteToWideChar(page, MB_PRECOMPOSED, bytes, None).max(0) as usize];
        let len = MultiByteToWideChar(page, MB_PRECOMPOSED, bytes, Some(&mut units)).max(0) as usize;
        String::from_utf16_lossy(&units[..len])
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `Priority` 4 is normal: left out, a task runs below normal, and Project Night Sky is
/// handling your input.
fn xml(user: &str, exe: &Path, at_logon: bool) -> String {
    let (user, exe) = (escape(user), escape(&exe.to_string_lossy()));
    let trigger = if at_logon { format!("<LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger>") } else { String::new() };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>{trigger}</Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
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

/// The file Windows reads a task from: UTF-16 with its mark.
pub fn utf16_file(text: &str) -> Vec<u8> {
    std::iter::once(0xFEFFu16).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
}

/// Makes or replaces the task, which runs `exe`.
pub fn install(exe: &Path, at_logon: bool) -> Result<(), String> {
    let user = crate::process::user().ok_or("your account's name wasn't found")?;
    let file = std::env::temp_dir().join(format!("nightsky-task-{}.xml", std::process::id()));
    std::fs::write(&file, utf16_file(&xml(&user, exe, at_logon))).map_err(|e| e.to_string())?;
    let made = schtasks(&["/Create", "/F", "/TN", NAME, "/XML", &file.to_string_lossy()]);
    let _ = std::fs::remove_file(&file);
    made.map(|_| ())
}

/// Whether you have the task. Its name is the whole PC's: one another account
/// made isn't yours to start or change.
pub fn exists() -> bool {
    schtasks(&["/Query", "/TN", NAME, "/XML"]).is_ok_and(|xml| crate::process::user_sid().is_none_or(|me| !someone_elses(&xml, &me)))
}

/// Whether the task runs as an account other than `me`. Windows gives accounts
/// back as SIDs; one it left as a name is taken as yours.
fn someone_elses(xml: &str, me: &str) -> bool {
    let who = xml.split_once("<Principal ").and_then(|(_, rest)| rest.split_once("<UserId>")).and_then(|(_, rest)| rest.split_once("</UserId>")).map(|(who, _)| who.trim());
    who.is_some_and(|who| who.starts_with("S-1-") && !who.eq_ignore_ascii_case(me))
}

/// True if the task starts Project Night Sky when you sign in.
pub fn at_logon() -> bool {
    schtasks(&["/Query", "/TN", NAME, "/XML"]).is_ok_and(|text| text.contains("<LogonTrigger>"))
}

/// The program the task runs, as it was set up. Read back through a code page, a
/// path can come out wrong: one that isn't there is no answer, and must never be
/// made into the task, which would then fail at every start.
pub fn command() -> Option<PathBuf> {
    runnable_in(&schtasks(&["/Query", "/TN", NAME, "/XML"]).ok()?)
}

fn runnable_in(xml: &str) -> Option<PathBuf> {
    command_in(xml).filter(|program| program.is_file())
}

fn command_in(xml: &str) -> Option<PathBuf> {
    let (_, rest) = xml.split_once("<Command>")?;
    let (text, _) = rest.split_once("</Command>")?;
    let text = text.trim().trim_matches('"').replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Starts the task. If it's already running this does nothing.
pub fn start() -> Result<(), String> {
    schtasks(&["/Run", "/TN", NAME]).map(|_| ())
}

pub fn remove() -> Result<(), String> {
    schtasks(&["/Delete", "/F", "/TN", NAME]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_runs_as_you_at_normal_priority_and_escapes_paths() {
        let text = xml("PC&\\sky", Path::new(r"C:\A&B\nightskyd.exe"), true);
        assert!(text.contains("<UserId>PC&amp;\\sky</UserId>"));
        assert!(text.contains(r"<Command>C:\A&amp;B\nightskyd.exe</Command>"));
        assert!(text.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(text.contains("<Priority>4</Priority>"));
    }

    /// Windows is the judge of the XML: makes both forms under another name and removes them.
    #[test]
    #[ignore = "makes and removes a scheduled task"]
    fn windows_accepts_the_task() {
        let user = crate::process::user().unwrap();
        for at_logon in [false, true] {
            let file = std::env::temp_dir().join(format!("nightsky-check-{at_logon}.xml"));
            std::fs::write(&file, utf16_file(&xml(&user, Path::new(r"C:\Windows\notepad.exe"), at_logon))).unwrap();
            let made = schtasks(&["/Create", "/F", "/TN", "Project Night Sky check", "/XML", &file.to_string_lossy()]);
            let shown = schtasks(&["/Query", "/TN", "Project Night Sky check", "/XML"]);
            let _ = schtasks(&["/Delete", "/F", "/TN", "Project Night Sky check"]);
            let _ = std::fs::remove_file(&file);
            made.unwrap();
            assert_eq!(shown.unwrap().contains("<LogonTrigger>"), at_logon);
        }
    }

    #[test]
    fn the_program_comes_back_out_of_the_task() {
        let text = xml("u", Path::new(r"C:\A&B\nightskyd.exe"), false);
        assert_eq!(command_in(&text), Some(PathBuf::from(r"C:\A&B\nightskyd.exe")));
        assert_eq!(command_in("<Task></Task>"), None);
    }

    #[test]
    fn a_task_another_account_made_isnt_yours() {
        let of = |who: &str| xml(who, Path::new("c"), true);
        let me = "S-1-5-21-1-2-3-1001";
        assert!(!someone_elses(&of(me), me));
        assert!(someone_elses(&of("S-1-5-21-1-2-3-1002"), me));
        assert!(!someone_elses(&of("PC\\robin"), me), "a name is taken as yours");
        assert!(!someone_elses("", me));
    }

    #[test]
    fn a_program_that_isnt_there_is_no_answer() {
        let here = std::env::current_exe().unwrap();
        assert_eq!(runnable_in(&xml("u", &here, false)), Some(here));
        assert_eq!(runnable_in(&xml("u", Path::new(r"C:\Users\Jos?\nothing-here.exe"), false)), None);
    }

    const SAYS: &str = "<Command>C:\\Users\\Jos\u{e9}\\nightskyd.exe</Command>";

    #[test]
    fn utf16_comes_through_with_its_mark_or_without_it() {
        assert_eq!(printed(&utf16_file(SAYS)), SAYS);
        let bare: Vec<u8> = SAYS.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(printed(&bare), SAYS);
    }

    #[test]
    fn utf8_comes_through_with_its_mark_or_without_it() {
        assert_eq!(printed(SAYS.as_bytes()), SAYS);
        assert_eq!(printed(format!("\u{FEFF}{SAYS}").as_bytes()), SAYS);
    }

    #[test]
    fn a_code_page_is_read_as_one() {
        // Page 437 has e-acute at 0x82.
        assert_eq!(from_code_page(b"Jos\x82", 437), "Jos\u{e9}");
        let ascii = "<Command>C:\\nightskyd.exe</Command>";
        assert_eq!(printed(ascii.as_bytes()), ascii);
    }

    #[test]
    fn bytes_in_no_unicode_arent_lost() {
        assert!(!printed(b"<Command>C:\\Jos\x82\\nightskyd.exe</Command>").contains('\u{FFFD}'));
        assert_eq!(printed(b""), "");
    }

    #[test]
    fn starting_at_sign_in_is_the_trigger() {
        assert!(xml("u", Path::new("c"), true).contains("<LogonTrigger>"));
        assert!(!xml("u", Path::new("c"), false).contains("<LogonTrigger>"));
    }
}
