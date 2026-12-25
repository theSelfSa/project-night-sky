//! A small HTTPS GET through WinHTTP (Windows' own client, proxy settings
//! included). Blocking: call it from a worker thread.

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WinHttpCloseHandle, WinHttpConnect,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::core::{HSTRING, PCWSTR, w};

struct Handle(*mut std::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a handle from WinHttpOpen / Connect / OpenRequest.
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// The body of `https://{host}{path}`, or None on any failure.
pub fn get(host: &str, path: &str) -> Option<Vec<u8>> {
    get_up_to(host, path, 512 * 1024)
}

/// The same, for a body of up to `most` bytes: one that's longer, or an
/// answer other than 200 OK, is None (never a part taken for the whole).
pub fn get_up_to(host: &str, path: &str, most: usize) -> Option<Vec<u8>> {
    fetch(host, path, most).and_then(|(status, body)| (status == 200).then_some(body))
}

/// The answer's status and body, whatever the status (a 404 says "not
/// there", which a failure to connect doesn't); None when there was no
/// answer, or its body was longer than `most`.
pub fn fetch(host: &str, path: &str, most: usize) -> Option<(u32, Vec<u8>)> {
    // SAFETY: WinHTTP calls on handles owned by this function.
    unsafe {
        let session = Handle(WinHttpOpen(w!("Project Night Sky"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return None;
        }
        WinHttpSetTimeouts(session.0, 5000, 5000, 8000, 8000).ok()?;
        let connect = Handle(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0));
        if connect.0.is_null() {
            return None;
        }
        let request = Handle(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_OPEN_REQUEST_FLAGS(WINHTTP_FLAG_SECURE.0),
        ));
        if request.0.is_null() {
            return None;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let mut status = 0u32;
        let mut size = 4u32;
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&mut status as *mut u32).cast()), &mut size, std::ptr::null_mut()).ok()?;
        let mut body = Vec::new();
        loop {
            let mut available = 0;
            WinHttpQueryDataAvailable(request.0, &mut available).ok()?;
            if available == 0 {
                break;
            }
            if body.len() + available as usize > most {
                return None;
            }
            let mut chunk = vec![0u8; available as usize];
            let mut read = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), available, &mut read).ok()?;
            body.extend_from_slice(&chunk[..read as usize]);
        }
        Some((status, body))
    }
}
