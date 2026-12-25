//! Reads what [`crate::deny`] decides from: a process's program, token,
//! protection, mitigations and modules. Only queries, with the least access
//! that answers each; what can't be read stays None, which the rules count
//! as a no.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenElevation, TokenIntegrityLevel, TokenIsAppContainer};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE;
use windows::Win32::System::SystemServices::{PROCESS_MITIGATION_BINARY_SIGNATURE_POLICY, PROCESS_MITIGATION_DYNAMIC_CODE_POLICY};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessInformation, GetProcessMitigationPolicy, IsWow64Process2, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_PROTECTION_LEVEL_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROTECTION_LEVEL_NONE, ProcessDynamicCodePolicy, ProcessProtectionLevelInfo, ProcessSignaturePolicy, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

use crate::deny::Facts;

fn token_u32(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Option<u32> {
    let mut v = 0u32;
    let mut n = 0u32;
    // SAFETY: a 4-byte answer into a local.
    unsafe { GetTokenInformation(token, class, Some(&mut v as *mut u32 as *mut _), 4, &mut n) }.ok().map(|_| v)
}

fn integrity(token: HANDLE) -> Option<u32> {
    // SAFETY: the label is read from our own buffer, which the call filled.
    unsafe {
        let mut buf = [0u64; 16];
        let mut n = 0u32;
        GetTokenInformation(token, TokenIntegrityLevel, Some(buf.as_mut_ptr() as *mut _), size_of_val(&buf) as u32, &mut n).ok()?;
        let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let sid = label.Label.Sid;
        let count = *GetSidSubAuthorityCount(sid);
        Some(*GetSidSubAuthority(sid, u32::from(count).checked_sub(1)?))
    }
}

/// Project Night Sky's own integrity level.
pub fn my_integrity() -> u32 {
    let mut token = HANDLE::default();
    // SAFETY: our own process's token, closed after.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return 0;
        }
        let v = integrity(token).unwrap_or(0);
        let _ = CloseHandle(token);
        v
    }
}

/// A process's program path, if it can be read.
pub fn exe_of(pid: u32) -> Option<String> {
    // SAFETY: limited query access, closed after.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&b[..n as usize]))
    }
}

/// Everything the rules need to know about a process.
pub fn facts(pid: u32) -> Facts {
    let mut f = Facts { pid, ..Facts::default() };
    // SAFETY: queries only, each into locals; the handles are closed.
    unsafe {
        let mut session = 0u32;
        if ProcessIdToSessionId(pid, &mut session).is_ok() {
            f.session = Some(session);
        }
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return f };
        f.open = true;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() {
            f.exe = String::from_utf16_lossy(&b[..n as usize]);
            f.name = f.exe.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
        }
        let mut protection = PROCESS_PROTECTION_LEVEL_INFORMATION::default();
        if GetProcessInformation(h, ProcessProtectionLevelInfo, &mut protection as *mut _ as *mut _, size_of::<PROCESS_PROTECTION_LEVEL_INFORMATION>() as u32).is_ok() {
            f.protected = Some(protection.ProtectionLevel != PROTECTION_LEVEL_NONE);
        }
        let (mut process, mut native) = (IMAGE_FILE_MACHINE(0), IMAGE_FILE_MACHINE(0));
        if IsWow64Process2(h, &mut process, Some(&mut native)).is_ok() {
            f.wow64 = Some(process.0 != 0);
        }
        let mut signature = PROCESS_MITIGATION_BINARY_SIGNATURE_POLICY::default();
        if GetProcessMitigationPolicy(h, ProcessSignaturePolicy, &mut signature as *mut _ as *mut _, 4).is_ok() {
            f.ms_signed_only = Some(signature.Anonymous.Flags & 1 != 0);
        }
        let mut code = PROCESS_MITIGATION_DYNAMIC_CODE_POLICY::default();
        if GetProcessMitigationPolicy(h, ProcessDynamicCodePolicy, &mut code as *mut _ as *mut _, 4).is_ok() {
            f.dyn_code_blocked = Some(code.Anonymous.Flags & 1 != 0);
        }
        let mut token = HANDLE::default();
        if OpenProcessToken(h, TOKEN_QUERY, &mut token).is_ok() {
            f.elevated = token_u32(token, TokenElevation).map(|v| v != 0);
            f.app_container = token_u32(token, TokenIsAppContainer).map(|v| v != 0);
            f.integrity = integrity(token);
            let _ = CloseHandle(token);
        }
        let _ = CloseHandle(h);
    }
    f.modules = modules(pid);
    if let Some(dir) = Path::new(&f.exe).parent().filter(|_| !f.exe.is_empty()) {
        f.web_shell = dir.join("resources").join("app.asar").exists() || dir.join("chrome_100_percent.pak").exists();
    }
    f
}

/// The file names of a process's modules (lower case), or None if they
/// can't be read. A snapshot taken while the process's loader is busy (it
/// has just started) can fail for a moment, so it's tried a few times.
pub fn modules(pid: u32) -> Option<Vec<String>> {
    for i in 0..5 {
        if let Some(m) = modules_once(pid) {
            return Some(m);
        }
        if i < 4 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    None
}

fn modules_once(pid: u32) -> Option<Vec<String>> {
    let mut out = Vec::new();
    // SAFETY: a snapshot read into a local entry, closed after.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid).ok()?;
        let mut e = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
        if Module32FirstW(snap, &mut e).is_ok() {
            loop {
                let end = e.szModule.iter().position(|&c| c == 0).unwrap_or(e.szModule.len());
                out.push(String::from_utf16_lossy(&e.szModule[..end]).to_ascii_lowercase());
                if Module32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    (!out.is_empty()).then_some(out)
}
