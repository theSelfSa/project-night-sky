//! A small append-only log file, moved aside to `.old` when it passes 1 MB, so
//! there's never more than two. Only connection changes, profile switches and
//! errors are written, never every key.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::Win32::System::SystemInformation::GetLocalTime;

static FILE: OnceLock<Mutex<Sink>> = OnceLock::new();
const MAX_BYTES: u64 = 1 << 20;

/// The open log, and how much it holds.
struct Sink {
    path: PathBuf,
    file: File,
    size: u64,
    limit: u64,
}

impl Sink {
    fn open(path: &Path, limit: u64) -> std::io::Result<Self> {
        let size = fs::metadata(path).map_or(0, |m| m.len());
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let mut sink = Self { path: path.to_path_buf(), file, size, limit };
        sink.rotate_if_full();
        Ok(sink)
    }

    fn write(&mut self, line: &[u8]) {
        if self.file.write_all(line).is_ok() {
            self.size += line.len() as u64;
        }
        self.rotate_if_full();
    }

    fn rotate_if_full(&mut self) {
        if self.size <= self.limit {
            return;
        }
        let mut old = self.path.clone().into_os_string();
        old.push(".old");
        let _ = fs::rename(&self.path, &old);
        // Windows lets a file move while it's open, so this only fails on a
        // full disk or the like, and then the old file carries on.
        if let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&self.path) {
            self.file = file;
            self.size = 0;
        }
    }
}

pub fn init(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(sink) = Sink::open(path, MAX_BYTES) {
        let _ = FILE.set(Mutex::new(sink));
    }
}

fn write(level: &str, message: &str) {
    let Some(file) = FILE.get() else { return };
    // SAFETY: no arguments.
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {level} {message}\n",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    );
    if let Ok(mut f) = file.lock() {
        f.write(line.as_bytes());
    }
}

/// Puts panics in the log. They abort the process, so nothing else records them.
pub fn catch_panics() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        error(format!("panic on {}: {}", thread.name().unwrap_or("a thread"), info.to_string().replace("\n", " ")));
    }));
}

/// Leaves a mark for as long as the app runs, and says if the last run left one:
/// that run ended with no chance to stop, whether crashed or killed.
pub fn began(mark: &Path) {
    if let Ok(pid) = fs::read_to_string(mark) {
        warn(format!("the last run (process {}) ended without stopping", pid.trim()));
    }
    let _ = fs::write(mark, std::process::id().to_string());
}

pub fn ended(mark: &Path) {
    let _ = fs::remove_file(mark);
}

pub fn info(message: impl AsRef<str>) {
    write("INFO ", message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    write("WARN ", message.as_ref());
}

pub fn error(message: impl AsRef<str>) {
    write("ERROR", message.as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_reaches_the_log_with_its_place() {
        let path = std::env::temp_dir().join(format!("nightsky-log-{}.log", std::process::id()));
        init(&path);
        catch_panics();
        let _ = std::panic::catch_unwind(|| panic!("the wheel fell off"));
        let _ = std::panic::take_hook();
        let text = fs::read_to_string(&path).unwrap_or_default();
        assert!(text.contains("the wheel fell off") && text.contains("log.rs"), "{text}");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn the_mark_reports_a_run_that_never_stopped() {
        let mark = std::env::temp_dir().join(format!("nightsky-mark-{}", std::process::id()));
        began(&mark);
        assert!(mark.exists());
        ended(&mark);
        assert!(!mark.exists());
    }

    #[test]
    fn a_full_log_moves_aside_while_it_runs() {
        let path = std::env::temp_dir().join(format!("nightsky-rotate-{}.log", std::process::id()));
        let old = path.with_extension("log.old");
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&old);
        let mut sink = Sink::open(&path, 10).unwrap();
        sink.write(b"short\n");
        assert!(!old.exists());
        sink.write(b"long enough now\n");
        assert_eq!(fs::read_to_string(&old).unwrap(), "short\nlong enough now\n");
        sink.write(b"next\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "next\n");
        drop(sink);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&old);
    }
}
