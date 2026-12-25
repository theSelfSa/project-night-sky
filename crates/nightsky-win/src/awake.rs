//! Keeping the PC awake, by Windows' own power requests (`powercfg
//! /requests` lists them), and following a program until it ends.

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Power::{PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenProcess, POWER_REQUEST_CONTEXT_SIMPLE_STRING, PROCESS_SYNCHRONIZE, REASON_CONTEXT, REASON_CONTEXT_0, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::PWSTR;

/// `POWER_REQUEST_CONTEXT_VERSION`.
const CONTEXT_VERSION: u32 = 0;

/// The PC stays awake while this lives. Windows lets go of it by itself when
/// the program ends, however it ends.
pub struct Held {
    request: HANDLE,
    screen: bool,
}

// SAFETY: a power request's handle may be used and closed from any thread.
unsafe impl Send for Held {}

impl Held {
    /// Asks Windows to keep the PC awake, and with `screen` its display on.
    /// `why` is what Windows shows whoever asks what's keeping it up.
    pub fn new(screen: bool, why: &str) -> Result<Self, String> {
        let mut why: Vec<u16> = why.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT { Version: CONTEXT_VERSION, Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING, Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(why.as_mut_ptr()) } };
        // SAFETY: Windows copies the words; the handle is closed as this is dropped.
        let request = unsafe { PowerCreateRequest(&context) }.map_err(|e| e.message())?;
        let mut held = Self { request, screen: false };
        // SAFETY: our own request's handle.
        unsafe { PowerSetRequest(request, PowerRequestSystemRequired) }.map_err(|e| e.message())?;
        held.set_screen(screen);
        Ok(held)
    }

    /// The display too, or no longer.
    pub fn set_screen(&mut self, on: bool) {
        if self.screen != on {
            // SAFETY: our own request's handle.
            let done = unsafe { if on { PowerSetRequest(self.request, PowerRequestDisplayRequired) } else { PowerClearRequest(self.request, PowerRequestDisplayRequired) } };
            if done.is_ok() {
                self.screen = on;
            }
        }
    }

    pub fn screen(&self) -> bool {
        self.screen
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: our own request, let go of and closed once.
        unsafe {
            if self.screen {
                let _ = PowerClearRequest(self.request, PowerRequestDisplayRequired);
            }
            let _ = PowerClearRequest(self.request, PowerRequestSystemRequired);
            let _ = CloseHandle(self.request);
        }
    }
}

/// A program that starts again (an update, a restart) within this is the
/// same one going on.
const BACK_WITHIN_MS: u32 = 3000;
/// One that can't be waited for (it runs as administrator) is looked at this
/// often instead.
const LOOK_MS: u32 = 10_000;

/// Following a program; dropped, it stops, and `ended` isn't called.
pub struct Following {
    stop: HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
    told: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

// SAFETY: an event's handle may be used from any thread.
unsafe impl Send for Following {}

impl Following {
    /// It has ended, and said so.
    pub fn done(&self) -> bool {
        self.told.load(std::sync::atomic::Ordering::Acquire)
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        // SAFETY: our own event, closed once the thread that waits on it has gone.
        unsafe {
            let _ = SetEvent(self.stop);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            let _ = CloseHandle(self.stop);
        }
    }
}

/// Calls `ended` when no program with this file name runs any more. None when
/// none runs now. It waits on Windows, so it costs nothing meanwhile.
pub fn follow(exe: &str, ended: impl FnOnce() + Send + 'static) -> Option<Following> {
    pid_of(exe)?;
    let exe = exe.to_string();
    // SAFETY: an event of our own, by nobody's name.
    let stop = unsafe { CreateEventW(None, true, false, None) }.ok()?;
    let waits = stop.0 as usize;
    let told = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let tells = told.clone();
    let thread = std::thread::Builder::new()
        .name("nightsky-follow".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            if wait_for_end(&exe, HANDLE(waits as *mut _)) {
                tells.store(true, std::sync::atomic::Ordering::Release);
                ended();
            }
        })
        .ok()?;
    Some(Following { stop, thread: Some(thread), told })
}

fn pid_of(exe: &str) -> Option<u32> {
    crate::process::list().into_iter().find(|p| p.exe.eq_ignore_ascii_case(exe)).map(|p| p.pid)
}

/// True when the last of them ended; false when told to stop.
fn wait_for_end(exe: &str, stop: HANDLE) -> bool {
    loop {
        let Some(pid) = pid_of(exe) else {
            // SAFETY: the event outlives this thread (see `Following::drop`).
            if unsafe { WaitForSingleObject(stop, BACK_WITHIN_MS) } != WAIT_TIMEOUT {
                return false;
            }
            if pid_of(exe).is_none() {
                return true;
            }
            continue;
        };
        // SAFETY: the process handle is closed here; the event outlives us.
        let stopped = unsafe {
            match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                Ok(process) => {
                    let first = WaitForMultipleObjects(&[stop, process], false, INFINITE);
                    let _ = CloseHandle(process);
                    first == WAIT_OBJECT_0
                }
                Err(_) => WaitForSingleObject(stop, LOOK_MS) != WAIT_TIMEOUT,
            }
        };
        if stopped {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn a_request_is_taken_and_let_go() {
        let mut held = Held::new(false, "Project Night Sky test").unwrap();
        assert!(!held.screen());
        held.set_screen(true);
        assert!(held.screen());
        // Windows itself says the display is wanted now.
        assert!(crate::idle::display_wanted());
        held.set_screen(false);
        assert!(!held.screen());
    }

    #[test]
    fn a_program_is_followed_to_its_end_and_no_further() {
        assert!(follow("nothing-of-this-name-runs.exe", || ()).is_none());
        // A copy of a small program, so its name is ours alone.
        let dir = std::env::temp_dir().join(format!("nightsky-follow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("nightsky-followed.exe");
        std::fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
        let start = || std::process::Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let mut one = start();
        let (told, heard) = channel();
        let following = follow("NightSky-followed.EXE", move || told.send(()).unwrap()).unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(300)).is_err(), "it still runs");
        // Another of the same name goes on: so does the following.
        let mut two = start();
        one.kill().unwrap();
        one.wait().unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(500)).is_err(), "the other one runs");
        two.kill().unwrap();
        two.wait().unwrap();
        heard.recv_timeout(Duration::from_secs(8)).expect("told once the last ended");
        drop(following);
        // Dropped while it runs: it isn't told.
        let mut three = start();
        let (told, heard) = channel::<()>();
        drop(follow("nightsky-followed.exe", move || told.send(()).unwrap()).unwrap());
        assert!(heard.recv_timeout(Duration::from_millis(200)).is_err());
        three.kill().unwrap();
        three.wait().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
