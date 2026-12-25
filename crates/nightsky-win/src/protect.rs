//! Seals bytes so only this Windows user, on this PC, can read them back
//! (Windows' own data protection, with no key of Project Night Sky's to lose).

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

fn blob(bytes: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
    Some(CRYPT_INTEGER_BLOB { cbData: u32::try_from(bytes.len()).ok()?, pbData: bytes.as_ptr().cast_mut() })
}

/// Copies what Windows made and frees it.
unsafe fn taken(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: (for the caller) a block Windows made and handed over.
    unsafe {
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        std::ptr::write_bytes(out.pbData, 0, out.cbData as usize);
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        bytes
    }
}

pub fn seal(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the bytes outlive the call, and the answer is freed once copied.
    unsafe {
        CryptProtectData(&blob(bytes)?, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        Some(taken(out))
    }
}

/// None when it isn't this user's, or was changed.
pub fn open(sealed: &[u8]) -> Option<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `seal`.
    unsafe {
        CryptUnprotectData(&blob(sealed)?, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        Some(taken(out))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_sealed_opens_again_and_shows_nothing_of_itself() {
        let words = b"made-up words worth keeping";
        let sealed = super::seal(words).unwrap();
        assert!(!sealed.windows(7).any(|w| w == &words[..7]), "nothing to read in it");
        assert_eq!(super::open(&sealed).as_deref(), Some(&words[..]));
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(super::open(&changed), None);
        assert_eq!(super::open(b"not sealed"), None);
    }
}
