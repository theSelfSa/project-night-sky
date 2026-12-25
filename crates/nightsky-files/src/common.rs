//! What every window shares, and how the threads that help reach them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

use nightsky_paint::Look;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::data::Clip;
use crate::folder::{self, Entry, Sort, Trouble};
use crate::ops::Done;
use crate::pics::{self, Pixels};
use crate::place::View;
use crate::side::Place;

/// Something has come for the window's thread.
pub const WM_EVENT: u32 = WM_APP + 1;

/// What a read of a folder came to.
pub struct Read {
    pub tab: u64,
    /// Which read of that tab's it is: an older one's answer is let go.
    pub turn: u64,
    /// More is to come: the folder is slow.
    pub part: bool,
    pub what: Result<Vec<Entry>, Trouble>,
}

pub enum Event {
    Read(Read),
    /// Windows' names for some kinds of file have come.
    Kinds,
    Picture(u64, Option<Pixels>),
    Places(Vec<Place>),
    /// A job on files has ended, asked for by that window and tab.
    Done(isize, u64, Done),
    /// A file couldn't be opened, for that window's line at the bottom.
    Say(isize, String),
    /// The program that previews has ended: the one with this number.
    PeekGone(u32),
}

/// Hands events to the window's thread, from any.
#[derive(Clone)]
pub struct Post {
    to: Sender<Event>,
    window: isize,
}

impl Post {
    pub fn new(to: Sender<Event>, window: HWND) -> Post {
        Post { to, window: window.0 as isize }
    }
    pub fn send(&self, e: Event) {
        if self.to.send(e).is_ok() && self.window != 0 {
            // SAFETY: a message to our own window; harmless if it's gone.
            let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_EVENT, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// What Windows calls each kind of file, by its ending.
#[derive(Clone, Default)]
pub struct Kinds(Arc<Mutex<HashMap<String, Arc<str>>>>);

impl Kinds {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<str>>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Its name, or until that's known its ending.
    pub fn name(&self, ext: &str) -> Arc<str> {
        self.lock().get(ext).cloned().unwrap_or_else(|| ext.to_uppercase().into())
    }
    /// Asks Windows for those in `list` that aren't known. True if any weren't.
    fn learn(&self, list: &[Entry], stop: &AtomicBool) -> bool {
        let mut new: Vec<String> = Vec::new();
        {
            let known = self.lock();
            let mut seen = std::collections::HashSet::new();
            for e in list.iter().filter(|e| !e.folder()) {
                let ext = folder::ext(&e.name);
                if seen.insert(ext) {
                    let small = ext.to_lowercase();
                    if !known.contains_key(&small) && !new.contains(&small) {
                        new.push(small);
                    }
                }
            }
        }
        for ext in &new {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return false;
            }
            let name = pics::kind_name(ext).into();
            self.lock().insert(ext.clone(), name);
        }
        !new.is_empty()
    }
}

/// Reads a folder on a thread of its own.
pub fn read(common: &Common, path: &Path, tab: u64, turn: u64, stop: Arc<AtomicBool>, ready: std::sync::mpsc::SyncSender<()>) {
    let (post, kinds, path, hidden) = (common.post.clone(), common.kinds.clone(), path.to_path_buf(), common.habits.hidden);
    let _ = std::thread::Builder::new().name("nightsky-files-read".into()).spawn(move || {
        let said = folder::read(&path, hidden, &stop, |part| post.send(Event::Read(Read { tab, turn, part: true, what: Ok(part) })));
        let Some(what) = said else { return };
        // For the names of the kinds: one of each ending.
        let mut endings = std::collections::HashSet::new();
        let some: Vec<Entry> = what.iter().flatten().filter(|e| !e.folder() && endings.insert(folder::ext(&e.name).to_string())).cloned().collect();
        post.send(Event::Read(Read { tab, turn, part: false, what }));
        let _ = ready.try_send(());
        let _com = crate::shell::Com::new();
        if kinds.learn(&some, &stop) {
            post.send(Event::Kinds);
        }
    });
}

/// What was chosen last, for the next window: kept in a small file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Habits {
    pub view: View,
    pub sort: Sort,
    pub hidden: bool,
}

pub struct Common {
    pub post: Post,
    pub kinds: Kinds,
    pub clip: Clip,
    pub places: Vec<Place>,
    pub look: Look,
    pub habits: Habits,
    next_id: u64,
}

impl Common {
    pub fn new(post: Post) -> Common {
        Common { post, kinds: Kinds::default(), clip: Clip::default(), places: Vec::new(), look: Look::default(), habits: Habits::default(), next_id: 0 }
    }
    pub fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// `path` as it's typed: in quotes, with %names% in it, or with the other slash.
pub fn typed(text: &str) -> PathBuf {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows::core::HSTRING;
    let text = text.trim().trim_matches('"').trim();
    let mut full = [0u16; 4096];
    // SAFETY: writes into a local buffer.
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut full)) } as usize;
    let mut out = if n > 0 && n <= full.len() { String::from_utf16_lossy(&full[..n - 1]) } else { text.to_string() };
    out = out.replace('/', "\\");
    // "D:" is the drive itself, not wherever on it a program last was.
    if out.len() == 2 && out.ends_with(':') {
        out.push('\\');
    }
    while out.len() > 3 && out.ends_with('\\') {
        out.pop();
    }
    PathBuf::from(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_taken_as_people_type_it() {
        let windows = std::env::var("SystemRoot").unwrap();
        assert_eq!(typed(r#" "C:\a b\" "#), Path::new(r"C:\a b"));
        assert_eq!(typed("C:/a/b"), Path::new(r"C:\a\b"));
        assert_eq!(typed("d:"), Path::new(r"d:\"));
        assert_eq!(typed(r"D:\"), Path::new(r"D:\"));
        assert_eq!(typed(r"%SystemRoot%\x"), Path::new(&windows).join("x"));
        assert_eq!(typed(r"\\pc\share\"), Path::new(r"\\pc\share"));
    }
}
