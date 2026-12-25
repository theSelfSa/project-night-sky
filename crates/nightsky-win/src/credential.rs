//! Secrets in Windows Credential Manager, which keeps them encrypted for your
//! account, rather than in a settings file anyone can read.

use windows::Win32::Security::Credentials::{CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};
use windows::core::{HSTRING, PWSTR};

/// The OBS WebSocket password.
pub const OBS: &str = "Project Night Sky/OBS";

/// The secret kept under `target`.
pub fn read(target: &str) -> Option<String> {
    let mut found = std::ptr::null_mut();
    // SAFETY: Windows hands over a block, read within its length and then freed.
    unsafe {
        CredReadW(&HSTRING::from(target), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let credential = &*found;
        let bytes = std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize);
        let secret = String::from_utf8_lossy(bytes).into_owned();
        CredFree(found.cast());
        Some(secret)
    }
}

/// Keeps `secret` under `target`, replacing what was there.
pub fn write(target: &str, secret: &str) -> Result<(), String> {
    let mut name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let credential = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: the name and the secret outlive the call, which only reads them.
    unsafe { CredWriteW(&credential, 0) }.map_err(|e| e.to_string())
}

/// Removes what's kept under `target`, if there is anything.
pub fn delete(target: &str) {
    // SAFETY: the name outlives the call.
    let _ = unsafe { CredDeleteW(&HSTRING::from(target), CRED_TYPE_GENERIC, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes to Credential Manager under another name and removes it.
    #[test]
    #[ignore = "writes a credential and removes it"]
    fn a_secret_comes_back() {
        let target = "Project Night Sky/test";
        write(target, "pässword").unwrap();
        assert_eq!(read(target).as_deref(), Some("pässword"));
        delete(target);
        assert_eq!(read(target), None);
    }
}
