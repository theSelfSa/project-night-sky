//! The log: when things happened, and never what was in them.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::Win32::System::SystemInformation::GetLocalTime;

/// Past this, only the newer half is kept.
const MOST: u64 = 64 * 1024;

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Where to write from now on.
pub fn to(path: PathBuf) {
    if let Ok(about) = std::fs::metadata(&path)
        && about.len() > MOST
        && let Ok(text) = std::fs::read(&path)
    {
        let half = &text[text.len() / 2..];
        let from = half.iter().position(|b| *b == b'\n').map_or(0, |n| n + 1);
        let _ = std::fs::write(&path, &half[from..]);
    }
    let _ = FILE.set(path);
}

fn stamp() -> String {
    // SAFETY: a plain read of the clock.
    let t = unsafe { GetLocalTime() };
    format!("{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

pub fn note(line: &str) {
    if let Some(path) = FILE.get() {
        add(path, line);
    }
}

/// One line into a log that's another program's too.
pub fn add(path: &Path, line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        // In one write, so that two programs' lines don't mix.
        let _ = f.write_all(format!("{} {line}\n", stamp()).as_bytes());
    }
}
