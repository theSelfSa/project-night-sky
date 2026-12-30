//! Whether Project Night Sky still answers, asked from another process.

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClassNameW, GetPropW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetPropW, WM_NULL,
};
use windows_core::{BOOL, HSTRING};

/// The hidden window everything else hangs on, by its class.
const MAIN: &str = "Project Night Sky";
/// What our windows' classes start with.
const OURS: &str = "NightSky";
/// How long a window gets to say it's there. A busy moment is far shorter, and
/// one slow answer means nothing by itself.
const ANSWER_MS: u32 = 1000;

/// The main window of the Project Night Sky that runs, and its process.
pub fn main_window() -> Option<(isize, u32)> {
    // SAFETY: plain window queries.
    let window = unsafe { FindWindowExW(None, None, &HSTRING::from(MAIN), None) }.ok().filter(|h| !h.is_invalid())?;
    let mut pid = 0;
    // SAFETY: as above; `pid` is written by the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    Some((window.0 as isize, pid))
}

/// Notes on `window` that its message loop ran at `now` (`GetTickCount64`).
pub fn note(window: isize, now: u64) {
    // SAFETY: our own window; a stale handle only fails.
    let _ = unsafe { SetPropW(HWND(window as *mut _), crate::alt_tab::PUMPING, Some(HANDLE(now as usize as *mut _))) };
}

/// When its message loop last ran, as it notes there itself once a second: 0
/// before the first time, `None` once the window is gone.
pub fn beat(window: isize) -> Option<u64> {
    let window = HWND(window as *mut _);
    // SAFETY: plain window queries; a gone window only fails.
    unsafe { IsWindow(Some(window)).as_bool().then(|| GetPropW(window, crate::alt_tab::PUMPING).0 as usize as u64) }
}

/// Whether each thread of `pid` with one of our windows on the screen answers.
pub fn answers(pid: u32) -> bool {
    struct Look {
        pid: u32,
        asked: Vec<u32>,
        silent: bool,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the `Look` below, alive for the call.
        let look = unsafe { &mut *(l.0 as *mut Look) };
        let (mut pid, mut class) = (0, [0u16; 32]);
        // SAFETY: plain window queries into buffers of our own.
        let (thread, n) = unsafe { (GetWindowThreadProcessId(h, Some(&mut pid)), GetClassNameW(h, &mut class)) };
        // SAFETY: as above.
        if pid != look.pid || look.asked.contains(&thread) || !unsafe { IsWindowVisible(h) }.as_bool() || !String::from_utf16_lossy(&class[..n as usize]).starts_with(OURS) {
            return true.into();
        }
        look.asked.push(thread);
        // SAFETY: a message that does nothing, waited for no longer than this.
        look.silent = unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, ANSWER_MS, None) }.0 == 0;
        (!look.silent).into()
    }
    let mut look = Look { pid, asked: Vec::new(), silent: false };
    // SAFETY: the callback runs within this call; it stops early on purpose, which reads as an error.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut look as isize)) };
    !look.silent
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, RegisterClassW, WM_QUIT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_POPUP, WS_VISIBLE,
    };
    use windows::core::w;

    /// A window on a thread that stops taking messages doesn't answer; one that
    /// takes them does.
    #[test]
    fn a_thread_that_stopped_is_told_from_one_that_runs() {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
            // SAFETY: default handling for the test's own window.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let (up, is_up) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let (stuck, is_stuck) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            // SAFETY: a see-through window of this test's own, off every screen, gone before the thread ends.
            unsafe {
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("NightSky-answers-test"), ..Default::default() });
                let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("NightSky-answers-test"), w!(""), WS_POPUP | WS_VISIBLE, -30_000, -30_000, 1, 1, None, None, None, None).unwrap();
                up.send(windows::Win32::System::Threading::GetCurrentThreadId()).unwrap();
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
                stuck.send(()).unwrap();
                let _ = stopped.recv_timeout(Duration::from_secs(10));
                let _ = DestroyWindow(h);
            }
        });
        let id = is_up.recv().unwrap();
        assert!(answers(std::process::id()));
        // SAFETY: ends the test thread's loop, not the thread.
        unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        is_stuck.recv().unwrap();
        assert!(!answers(std::process::id()));
        stop.send(()).unwrap();
        thread.join().unwrap();
    }

    #[test]
    fn a_window_that_is_gone_has_no_beat() {
        assert_eq!(beat(0), None);
    }
}
