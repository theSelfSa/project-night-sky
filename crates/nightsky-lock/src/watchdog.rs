//! A thread of its own that ends the program when the window is stuck, so that
//! Windows' lock screen is there again. It counts its own looks, not a clock:
//! with the PC asleep neither the window nor this moves.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, TerminateProcess};

const LOOK: Duration = Duration::from_millis(250);
/// Looks with no sign of life: 2 seconds.
const STUCK: u32 = 8;
/// What the program ends with then.
pub const CODE: u32 = 3;

static BEAT: AtomicU32 = AtomicU32::new(0);

/// The window is alive: said at every turn of its loop, at least once a second.
pub fn beat() {
    BEAT.fetch_add(1, Ordering::Relaxed);
}

#[derive(Default)]
struct Watch {
    seen: u32,
    still: u32,
}

impl Watch {
    /// A look: true when it has been stuck for too long.
    fn look(&mut self, beat: u32) -> bool {
        self.still = if beat == self.seen { self.still + 1 } else { 0 };
        self.seen = beat;
        self.still >= STUCK
    }
}

/// Ends the program now. Not ExitProcess: that waits for locks the stuck
/// thread may hold.
fn end() -> ! {
    // SAFETY: ends this very process.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), CODE);
    }
    std::process::abort()
}

/// Starts watching. Without it there must be no window.
pub fn start() -> bool {
    let watching = std::thread::Builder::new().name("nightsky-lock-watch".into()).spawn(|| {
        // SAFETY: this thread's own priority: a busy PC mustn't hold it up.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        let mut watch = Watch::default();
        loop {
            std::thread::sleep(LOOK);
            if watch.look(BEAT.load(Ordering::Relaxed)) {
                end();
            }
            if watch.still == STUCK / 2 {
                // On a thread of its own: writing could be what's stuck.
                let _ = std::thread::Builder::new().spawn(|| nightsky_lock::note::note("nothing has moved for a second"));
            }
        }
    });
    watching.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_seconds_without_a_beat_is_stuck_and_any_beat_is_not() {
        let mut w = Watch::default();
        assert!((1..100).all(|n| !w.look(n)));
        assert_eq!((0..20).position(|_| w.look(99)), Some(STUCK as usize - 1));
        assert!(!w.look(100));
        assert_eq!(LOOK * STUCK, Duration::from_secs(2));
    }

    /// Not a test: what the one below runs, a program whose window is stuck.
    #[test]
    #[ignore = "started by the test beside it"]
    fn stuck() {
        assert!(start());
        for _ in 0..5 {
            beat();
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn a_stuck_program_is_ended() {
        let began = std::time::Instant::now();
        let ended = std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "watchdog::tests::stuck"]).stdout(std::process::Stdio::null()).status().unwrap();
        assert_eq!(ended.code(), Some(CODE as i32));
        assert!(began.elapsed() < Duration::from_secs(8), "after {:?}", began.elapsed());
    }
}
