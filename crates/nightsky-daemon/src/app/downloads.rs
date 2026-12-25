//! The Downloads folder for Start's Today: the newest few files that have
//! finished, watched only while Start is open. Windows says where the folder
//! is each time Start opens, so one that's been moved is followed. Only names,
//! paths and times are read: never what a file holds, where it came from or
//! its Zone.Identifier.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use crate::island::start_parts::FileItem;

/// How many downloads Today shows.
pub(super) const SHOWN: usize = 4;

/// The endings of a download still coming, or a browser's scratch file.
const PARTIAL: [&str; 3] = ["crdownload", "part", "tmp"];

/// How often the watch looks whether Start has closed.
const WATCH_TICK: u32 = 500;

/// A burst of changes wakes Start at most this often.
const WAKE_EVERY: Duration = Duration::from_secs(1);

/// Whether `name` is a file to show: not one still coming, not a scratch
/// or a hidden folder setting.
fn complete(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let ending = lower.rsplit_once('.').map(|(_, e)| e);
    !(ending.is_some_and(|e| PARTIAL.contains(&e)) || lower == "desktop.ini" || lower.starts_with("~$"))
}

/// The newest `n` complete files right in `dir`, newest first: name, path
/// and when each came.
fn newest(dir: &Path, n: usize) -> Vec<(String, PathBuf, SystemTime)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut all: Vec<(String, PathBuf, SystemTime)> = read
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let at = e.metadata().ok()?.modified().ok()?;
            complete(&name).then(|| (name, e.path(), at))
        })
        .collect();
    all.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    all.truncate(n);
    all
}

/// "just now", "5 min ago", "3 h ago", "yesterday", "4 days ago".
fn ago(secs: u64) -> String {
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        86_400..172_800 => "yesterday".into(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// The watch on one folder: it stops when dropped.
struct Watch {
    stop: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Calls `wake` when a file in `dir` is added, renamed or removed (a
/// finished download is renamed from its partial name), at most once a
/// second, until the result is dropped.
fn watch(dir: &Path, wake: impl Fn() + Send + 'static) -> Option<Watch> {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_FILE_NAME, FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification};
    use windows::Win32::System::Threading::WaitForSingleObject;
    // SAFETY: a plain call; the handle is closed by the thread that uses it.
    let change = unsafe { FindFirstChangeNotificationW(&windows::core::HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_FILE_NAME) }.ok()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let raw = change.0 as isize;
    let spawned = std::thread::Builder::new().name("nightsky-downloads".into()).stack_size(64 * 1024).spawn(move || {
        let change = windows::Win32::Foundation::HANDLE(raw as *mut _);
        // SAFETY: the handle is this thread's alone, closed once it's done.
        unsafe {
            let (mut pending, mut woke) = (false, None::<std::time::Instant>);
            while !stopped.load(Ordering::Acquire) {
                if WaitForSingleObject(change, WATCH_TICK) == WAIT_OBJECT_0 {
                    pending = true;
                    if FindNextChangeNotification(change).is_err() {
                        break;
                    }
                }
                if pending && !stopped.load(Ordering::Acquire) && woke.is_none_or(|at| at.elapsed() >= WAKE_EVERY) {
                    wake();
                    (pending, woke) = (false, Some(std::time::Instant::now()));
                }
            }
            let _ = FindCloseChangeNotification(change);
        }
    });
    if spawned.is_err() {
        // SAFETY: no thread took it.
        let _ = unsafe { FindCloseChangeNotification(change) };
        return None;
    }
    Some(Watch { stop })
}

/// Start's Downloads: where the folder is, its newest files, and its watch
/// while Start is open.
#[derive(Default)]
pub(super) struct Downloads {
    dir: Option<PathBuf>,
    files: Vec<(String, PathBuf, SystemTime)>,
    watch: Option<Watch>,
}

impl Downloads {
    /// Start opened, and Windows says Downloads is at `dir` now: its files
    /// are read, and it's watched (`wake` on a change) until Start closes.
    /// A folder that's moved is followed from here on.
    pub(super) fn open(&mut self, dir: Option<PathBuf>, wake: impl Fn() + Send + 'static) {
        if dir != self.dir || self.watch.is_none() {
            self.watch = dir.as_deref().and_then(|d| watch(d, wake));
            self.dir = dir;
        }
        self.read();
    }

    /// Something changed in the folder: its files are read again.
    pub(super) fn read(&mut self) {
        self.files = self.dir.as_deref().map(|d| newest(d, SHOWN)).unwrap_or_default();
    }

    /// Start closed: the watch stops.
    pub(super) fn close(&mut self) {
        self.watch = None;
    }

    /// The newest files as of `now`, for Today.
    pub(super) fn list(&self, now: SystemTime) -> Vec<FileItem> {
        self.files
            .iter()
            .map(|(name, path, at)| FileItem { name: name.clone(), path: path.display().to_string(), detail: format!("Downloads · {}", ago(now.duration_since(*at).unwrap_or(Duration::ZERO).as_secs())) })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up Downloads folder: `files` written, each this many seconds old.
    fn folder(tag: &str, files: &[(&str, u64)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nightsky-downloads-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = SystemTime::now();
        for (name, age) in files {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            f.set_modified(now - Duration::from_secs(*age)).unwrap();
        }
        dir
    }

    fn names(d: &Downloads) -> Vec<String> {
        d.list(SystemTime::now()).into_iter().map(|f| f.name).collect()
    }

    // Newest first, and a download still coming (or a scratch file) isn't
    // listed: only the newest four complete files.
    #[test]
    fn newest_first_and_partial_files_skipped() {
        let dir = folder(
            "newest",
            &[
                ("garden-plan.pdf", 10),
                ("song-draft.mp3", 60),
                ("holiday-photos.zip", 300),
                ("big-film.mkv.crdownload", 1),
                ("disc-image.iso.part", 2),
                ("scratch.TMP", 3),
                ("desktop.ini", 4),
                ("setup-sample.exe", 7200),
                ("old-list.txt", 200_000),
            ],
        );
        std::fs::create_dir(dir.join("A folder")).unwrap();
        let mut d = Downloads::default();
        d.open(Some(dir.clone()), || {});
        assert_eq!(names(&d), ["garden-plan.pdf", "song-draft.mp3", "holiday-photos.zip", "setup-sample.exe"]);
        let list = d.list(SystemTime::now());
        assert_eq!(list[0].detail, "Downloads · just now");
        assert_eq!(list[2].detail, "Downloads · 5 min ago");
        assert_eq!(list[3].detail, "Downloads · 2 h ago");
        assert_eq!(list[0].path, dir.join("garden-plan.pdf").display().to_string());
        d.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Downloads moved: the next open reads and watches where Windows says it is
    // now.
    #[test]
    fn a_moved_downloads_folder_is_followed() {
        let old = folder("old", &[("before-move.pdf", 30)]);
        let new = folder("new", &[("after-move.pdf", 30)]);
        let mut d = Downloads::default();
        d.open(Some(old.clone()), || {});
        assert_eq!(names(&d), ["before-move.pdf"]);
        d.close();
        d.open(Some(new.clone()), || {});
        assert_eq!(names(&d), ["after-move.pdf"]);
        // And with no Downloads folder at all, nothing.
        d.open(None, || {});
        assert!(names(&d).is_empty());
        let _ = std::fs::remove_dir_all(&old);
        let _ = std::fs::remove_dir_all(&new);
    }

    // While Start is open, a new file wakes it; once it's closed, nothing does.
    #[test]
    fn the_watch_wakes_on_a_new_file_and_stops_on_close() {
        use std::sync::atomic::AtomicUsize;
        let dir = folder("watch", &[]);
        let woke = Arc::new(AtomicUsize::new(0));
        let mut d = Downloads::default();
        let w = woke.clone();
        d.open(Some(dir.clone()), move || {
            w.fetch_add(1, Ordering::AcqRel);
        });
        std::fs::write(dir.join("new-arrival.pdf"), b"made up").unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while woke.load(Ordering::Acquire) == 0 && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(woke.load(Ordering::Acquire) > 0, "a new file wakes Start");
        d.read();
        assert_eq!(names(&d), ["new-arrival.pdf"]);
        d.close();
        // Its thread sees the close within a tick.
        std::thread::sleep(Duration::from_millis(u64::from(WATCH_TICK) + 200));
        let after = woke.load(Ordering::Acquire);
        std::fs::write(dir.join("later.pdf"), b"made up").unwrap();
        std::thread::sleep(Duration::from_millis(u64::from(WATCH_TICK) + 200));
        assert_eq!(woke.load(Ordering::Acquire), after, "closed, nothing wakes it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ages_read_short() {
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(61), "1 min ago");
        assert_eq!(ago(3 * 3600 + 5), "3 h ago");
        assert_eq!(ago(90_000), "yesterday");
        assert_eq!(ago(4 * 86_400), "4 days ago");
    }
}
