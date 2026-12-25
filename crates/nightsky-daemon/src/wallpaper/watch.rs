//! Watching wallpaper folders: `ReadDirectoryChangesW` on local drives, one
//! thread each, blocked until something changes (nothing ticks at rest);
//! network drives are looked at every 10 minutes instead. Changes are
//! gathered for 500 ms before the owner hears one "changed".

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows::Win32::System::IO::CancelIoEx;
use windows::core::HSTRING;

/// How long changes gather before one note.
pub const SETTLE: Duration = Duration::from_millis(500);
/// How often network folders are looked at.
pub const NETWORK_EVERY: Duration = Duration::from_secs(600);

/// The watcher: dropping it stops every thread.
pub struct Watcher {
    stop: Arc<AtomicBool>,
    handles: Arc<Mutex<Vec<Arc<AtomicIsize>>>>,
    tx: Option<mpsc::Sender<()>>,
}

impl Watcher {
    pub fn start(folders: &[PathBuf], deep: bool, changed: impl Fn() + Send + 'static) -> Watcher {
        let stop = Arc::new(AtomicBool::new(false));
        let handles = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel::<()>();
        // The settler: one note per quiet 500 ms.
        let s = stop.clone();
        let _ = std::thread::Builder::new().name("nightsky-wall-settle".into()).spawn(move || {
            while rx.recv().is_ok() {
                while rx.recv_timeout(SETTLE).is_ok() {}
                if s.load(Ordering::Acquire) {
                    return;
                }
                changed();
            }
        });
        for f in folders {
            let (f, tx, s, hs) = (f.clone(), tx.clone(), stop.clone(), handles.clone());
            if super::index::on_network(&f) {
                let _ = std::thread::Builder::new().name("nightsky-wall-poll".into()).spawn(move || poll(f, deep, tx, s));
            } else {
                let _ = std::thread::Builder::new().name("nightsky-wall-watch".into()).spawn(move || watch(f, deep, tx, s, hs));
            }
        }
        Watcher { stop, handles, tx: Some(tx) }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for h in self.handles.lock().unwrap_or_else(|p| p.into_inner()).iter() {
            let raw = h.load(Ordering::Acquire);
            if raw != 0 {
                // SAFETY: wakes the blocked read on a handle we opened; the
                // watching thread closes it.
                let _ = unsafe { CancelIoEx(HANDLE(raw as *mut _), None) };
            }
        }
        self.tx.take();
    }
}

fn watch(folder: PathBuf, deep: bool, tx: mpsc::Sender<()>, stop: Arc<AtomicBool>, handles: Arc<Mutex<Vec<Arc<AtomicIsize>>>>) {
    // SAFETY: opens the folder for change notifications; closed below.
    let h = unsafe {
        CreateFileW(&HSTRING::from(folder.as_os_str()), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None)
    };
    let Ok(h) = h else { return };
    let slot = Arc::new(AtomicIsize::new(h.0 as isize));
    handles.lock().unwrap_or_else(|p| p.into_inner()).push(slot.clone());
    let mut buf = vec![0u8; 16 * 1024];
    while !stop.load(Ordering::Acquire) {
        let mut got = 0u32;
        // SAFETY: a blocking read into our buffer; CancelIoEx ends it on stop.
        let ok = unsafe {
            ReadDirectoryChangesW(
                h,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                deep,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
                Some(&mut got),
                None,
                None,
            )
        };
        if ok.is_err() || stop.load(Ordering::Acquire) {
            break;
        }
        // Overflow (got == 0) also means "look again".
        if tx.send(()).is_err() {
            break;
        }
    }
    slot.store(0, Ordering::Release);
    // SAFETY: our own handle.
    let _ = unsafe { CloseHandle(h) };
}

fn poll(folder: PathBuf, deep: bool, tx: mpsc::Sender<()>, stop: Arc<AtomicBool>) {
    let sum = |f: &PathBuf| super::index::scan(std::slice::from_ref(f), deep, true).iter().map(|p| p.modified ^ p.bytes).fold(0u64, |a, x| a.wrapping_mul(31).wrapping_add(x));
    let mut last = sum(&folder);
    loop {
        // Sleep in short steps so a stop is seen within a second.
        let mut slept = Duration::ZERO;
        while slept < NETWORK_EVERY {
            if stop.load(Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
            slept += Duration::from_secs(1);
        }
        let now = sum(&folder);
        if now != last {
            last = now;
            if tx.send(()).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_burst_of_changes_is_one_note() {
        let root = std::env::temp_dir().join(format!("nightsky-watch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (tx, rx) = mpsc::channel();
        let w = Watcher::start(std::slice::from_ref(&root), true, move || {
            let _ = tx.send(Instant::now());
        });
        std::thread::sleep(Duration::from_millis(150));
        let t0 = Instant::now();
        for i in 0..5 {
            std::fs::write(root.join(format!("{i}.jpg")), b"x").unwrap();
            std::thread::sleep(Duration::from_millis(40));
        }
        let at = rx.recv_timeout(Duration::from_secs(5)).expect("one note");
        assert!(at - t0 >= SETTLE);
        assert!(rx.recv_timeout(Duration::from_millis(900)).is_err(), "only one note");
        drop(w);
        let _ = std::fs::remove_dir_all(&root);
    }
}
