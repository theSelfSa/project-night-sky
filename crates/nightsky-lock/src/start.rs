//! SYSTEM's half: started by the task when Windows locks, it starts the window
//! as the signed-in user, and ends. Only SYSTEM can give a window the right to
//! stand above Windows' lock screen.
//!
//! Nothing here comes from where an ordinary program can write: not a file, not
//! a setting, not the user's environment. The window gets Windows' own variables
//! and where the user's profile is. The one thing it's told is whose lock
//! screen this is, in the task, which only an administrator can change. The
//! window gets the user's own rights and no more, plus that one.

use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE, HLOCAL, LUID, LocalFree, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{
    AdjustTokenPrivileges, DuplicateTokenEx, EqualSid, GetTokenInformation, IsWellKnownSid, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, PSID, SE_ASSIGNPRIMARYTOKEN_NAME, SE_INCREASE_QUOTA_NAME, SE_PRIVILEGE_ENABLED, SE_TCB_NAME,
    SID_AND_ATTRIBUTES, SecurityIdentification, SetTokenInformation, TOKEN_ADJUST_PRIVILEGES, TOKEN_ALL_ACCESS, TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenIntegrityLevel,
    TokenPrimary, TokenUIAccess, TokenUser, WinLocalSystemSid,
};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
    WaitForSingleObject,
};
use windows::Win32::UI::Shell::GetUserProfileDirectoryW;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::session;

/// Just above an ordinary program's, as Windows itself gives a program with UI
/// access: others of the user's can't open this one to borrow its rights.
const LEVEL: PCWSTR = w!("S-1-16-8208");
/// Windows starts the task as it locks: it may say so a moment later.
const LOCK_TRIES: u32 = 20;
const LOCK_PAUSE: Duration = Duration::from_millis(25);
/// A window that ends this soon never showed anything: that's put on record.
const AT_ONCE: Duration = Duration::from_millis(1000);

/// A handle closed when it goes.
struct Held(HANDLE);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: a handle of our own, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A SID Windows made from text, freed when it goes.
struct Sid(PSID);

impl Sid {
    fn of(text: PCWSTR) -> Option<Sid> {
        let mut sid = PSID::default();
        // SAFETY: Windows allocates the SID, which Drop frees.
        unsafe { ConvertStringSidToSidW(text, &mut sid) }.ok().map(|()| Sid(sid))
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSidToSidW, freed once.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

fn enable(token: HANDLE, name: PCWSTR) {
    let mut luid = LUID::default();
    // SAFETY: plain calls on our own token, with a structure of our own.
    unsafe {
        if LookupPrivilegeValueW(None, name, &mut luid).is_ok() {
            let on = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            let _ = AdjustTokenPrivileges(token, false, Some(&on), 0, None, None);
        }
    }
}

pub fn flag(token: HANDLE, what: TOKEN_INFORMATION_CLASS) -> windows::core::Result<u32> {
    let (mut value, mut size) = (0u32, 0u32);
    // SAFETY: a number of our own, of the size given.
    unsafe { GetTokenInformation(token, what, Some((&raw mut value).cast()), 4, &mut size) }?;
    Ok(value)
}

/// Whose token it is, as told to `ask`.
fn whose<T>(token: HANDLE, ask: impl FnOnce(PSID) -> T) -> Option<T> {
    // Room for the structure and the longest SID there can be, aligned for it.
    let mut room = [0u64; 32];
    let mut size = 0u32;
    // SAFETY: a buffer of our own, of the size given; the SID points into it.
    unsafe {
        GetTokenInformation(token, TokenUser, Some(room.as_mut_ptr().cast()), size_of_val(&room) as u32, &mut size).ok()?;
        Some(ask((*room.as_ptr().cast::<TOKEN_USER>()).User.Sid))
    }
}

/// The variables the window gets, as Windows wants them: "name=value" after
/// "name=value", each ended by a zero and all by one more. They are Windows' own,
/// for any program can set the user's; but those say the profile is the one new
/// users get, and by it Windows finds the user's folders. So that one is asked
/// for, and Windows keeps it where only administrators write.
fn variables(token: HANDLE) -> Result<Vec<u16>, String> {
    let at = |what: &'static str| move |e: windows::core::Error| format!("{what}: {:08X}", e.code().0);
    let mut profile = [0u16; 260];
    let mut size = profile.len() as u32;
    let mut all = Vec::new();
    // SAFETY: a buffer of the size given; Windows' own block is read up to the
    // empty text it ends with, and freed here.
    unsafe {
        GetUserProfileDirectoryW(token, Some(PWSTR(profile.as_mut_ptr())), &mut size).map_err(at("the user's profile"))?;
        let mut block = std::ptr::null_mut();
        CreateEnvironmentBlock(&mut block, None, false).map_err(at("environment"))?;
        let mut next = block.cast::<u16>().cast_const();
        loop {
            let text = PCWSTR(next);
            let one = text.as_wide();
            if one.is_empty() {
                break;
            }
            if !String::from_utf16_lossy(one).to_ascii_uppercase().starts_with("USERPROFILE=") {
                all.push(one.to_vec());
            }
            next = next.add(one.len() + 1);
        }
        let _ = DestroyEnvironmentBlock(block);
    }
    let len = profile.iter().position(|c| *c == 0).unwrap_or(profile.len());
    if len == 0 {
        return Err("the user's profile has no folder".into());
    }
    all.push("USERPROFILE=".encode_utf16().chain(profile[..len].iter().copied()).collect());
    // Windows looks them up by name, and wants them in that order.
    all.sort_by_key(|v| String::from_utf16_lossy(v).split_once('=').map(|(name, _)| name.to_uppercase()));
    Ok(all.into_iter().flat_map(|v| v.into_iter().chain([0])).chain([0]).collect())
}

/// The window as it was started.
pub struct Started {
    process: Held,
    pub id: u32,
}

impl Started {
    /// What it ended with, if it did so at once.
    pub fn ended(&self) -> Option<u32> {
        let mut code = 0;
        // SAFETY: a process handle of our own.
        unsafe {
            let ended = WaitForSingleObject(self.process.0, AT_ONCE.as_millis() as u32) == WAIT_OBJECT_0;
            (ended && GetExitCodeProcess(self.process.0, &mut code).is_ok()).then_some(code)
        }
    }
}

/// Starts the window for `user` (a SID), or says why not.
pub fn start(me: &Path, user: &str) -> Result<Started, String> {
    let at = |what: &'static str| move |e: windows::core::Error| format!("{what}: {:08X}", e.code().0);
    let wanted = Sid::of(PCWSTR(HSTRING::from(user).as_ptr())).ok_or("whose lock screen this is can't be read")?;
    // SAFETY: tokens and handles of our own, each closed when it goes; every
    // structure and string outlives the call it's given to.
    unsafe {
        let mut own = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut own).map_err(at("own token"))?;
        let own = Held(own);
        if whose(own.0, |sid| IsWellKnownSid(sid, WinLocalSystemSid).as_bool()) != Some(true) {
            return Err("only Windows' own task can do this".into());
        }
        for name in [SE_TCB_NAME, SE_ASSIGNPRIMARYTOKEN_NAME, SE_INCREASE_QUOTA_NAME] {
            enable(own.0, name);
        }
        let session = WTSGetActiveConsoleSessionId();
        if session == u32::MAX {
            return Err("nobody is at the screen".into());
        }
        let mut signed_in = HANDLE::default();
        WTSQueryUserToken(session, &mut signed_in).map_err(at("the user's token"))?;
        let signed_in = Held(signed_in);
        if whose(signed_in.0, |sid| EqualSid(sid, wanted.0).is_ok()) != Some(true) {
            return Err("someone else is at the screen".into());
        }
        // Only ever the user's ordinary rights.
        if flag(signed_in.0, TokenElevation).map_err(at("reading the token"))? != 0 {
            return Err("the user's token has administrator rights".into());
        }
        let mut tries = 0;
        while session::locked(session) != Some(true) {
            tries += 1;
            if tries == LOCK_TRIES {
                return Err("Windows doesn't say it's locked".into());
            }
            std::thread::sleep(LOCK_PAUSE);
        }
        let mut token = HANDLE::default();
        DuplicateTokenEx(signed_in.0, TOKEN_ALL_ACCESS, None, SecurityIdentification, TokenPrimary, &mut token).map_err(at("copying the token"))?;
        let token = Held(token);
        let yes = 1u32;
        SetTokenInformation(token.0, TokenUIAccess, (&raw const yes).cast(), 4).map_err(at("UI access"))?;
        let level = Sid::of(LEVEL).ok_or("no such level")?;
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: level.0, Attributes: SE_GROUP_INTEGRITY as u32 } };
        SetTokenInformation(token.0, TokenIntegrityLevel, (&raw const label).cast(), size_of_val(&label) as u32).map_err(at("the level"))?;

        let mut folder = [0u16; 260];
        if !(1..260).contains(&GetSystemDirectoryW(Some(&mut folder))) {
            return Err("the system folder wasn't found".into());
        }
        let env = variables(signed_in.0)?;
        let exe = HSTRING::from(me);
        let mut desktop: Vec<u16> = "winsta0\\default\0".encode_utf16().collect();
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
        let mut started = PROCESS_INFORMATION::default();
        let mut go = |more: PROCESS_CREATION_FLAGS| {
            // Windows may write in it, so each try has its own.
            let mut line: Vec<u16> = format!("\"{}\" show\0", me.display()).encode_utf16().collect();
            CreateProcessAsUserW(
                Some(token.0),
                PCWSTR(exe.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_UNICODE_ENVIRONMENT | more,
                Some(env.as_ptr().cast()),
                PCWSTR(folder.as_ptr()),
                &startup,
                &mut started,
            )
        };
        // Out of the task's job where that's allowed: the task ends, this stays.
        let done = go(CREATE_BREAKAWAY_FROM_JOB).or_else(|e| if e.code() == ERROR_ACCESS_DENIED.to_hresult() { go(PROCESS_CREATION_FLAGS(0)) } else { Err(e) });
        done.map_err(at("starting the window"))?;
        let _thread = Held(started.hThread);
        Ok(Started { process: Held(started.hProcess), id: started.dwProcessId })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run as anyone but SYSTEM it does nothing, whatever it's told.
    #[test]
    fn it_refuses_everyone_but_system() {
        let me = std::env::current_exe().unwrap();
        let why = |user| start(&me, user).err();
        assert_eq!(why("S-1-5-21-1-2-3-1001"), Some("only Windows' own task can do this".into()));
        for odd in ["", "sky", "S-1", "S-1-5-21-1-2-3-1001 show", "../x"] {
            assert_eq!(why(odd), Some("whose lock screen this is can't be read".into()), "{odd:?}");
        }
    }

    /// Not a test: what the one below runs, with the window's variables.
    #[test]
    #[ignore = "started by the test beside it"]
    fn says_where() {
        println!("<{}>", nightsky_lock::place::prepared_folder().unwrap().display());
    }

    /// Windows' own variables name the profile new users get, and with them the
    /// window looked for its picture there, found none, and was gone.
    #[test]
    fn the_window_finds_the_users_own_folder() {
        let mut token = HANDLE::default();
        // SAFETY: our own token, closed when it goes.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.unwrap();
        let block = variables(Held(token).0).unwrap();
        assert!(block.ends_with(&[0, 0]));
        let all: Vec<String> = block[..block.len() - 2].split(|c| *c == 0).map(String::from_utf16_lossy).collect();
        assert_eq!(all.iter().filter(|v| v.to_uppercase().starts_with("USERPROFILE=")).count(), 1);
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture", "start::tests::says_where"])
            .env_clear()
            .envs(all.iter().filter_map(|v| v.split_once('=')).filter(|(name, _)| !name.is_empty()))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout);
        let here = nightsky_lock::place::prepared_folder().unwrap();
        assert!(said.contains(&format!("<{}>", here.display())), "{here:?}, but it said: {said}");
    }
}
