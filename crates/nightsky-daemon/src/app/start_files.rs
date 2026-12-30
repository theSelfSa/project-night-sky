//! Files in Start's results: what the file finder (`nightsky-index.exe`) knows
//! of this PC's drives, and the folders of a path that's being typed.
//!
//! The finder is a program of its own, so what it holds and does is never
//! the background app's. It's started as Start opens, catches up with what
//! changed while Start comes up, and ends by itself a few minutes after the
//! last search. Apps and the rest don't wait for it: its files join their
//! rows a few milliseconds later, under them.
//!
//! A typed path needs no finder: its folder is listed on a thread of its
//! own, as a disk can be asleep.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use nightsky_search::names::{Place, rate};
use nightsky_search::{Act, Entry, Hit, Kind, Uses};
use serde_json::{Value, json};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::start_sources::{FILE, FOLDER, ROWS, place};
use super::{App, TIMER_FILES, channel::enqueue_files};
use crate::island::{Show, start_paths};
use crate::log;

/// Files keep at least this many rows when there are any, however much else
/// is found.
const FILE_ROWS: usize = 3;
/// The finder catches up this often with Start unopened, so a drive's change
/// journal never runs past it. It takes some milliseconds and ends again.
const KEEP_UP_MS: u32 = 2 * 60 * 60 * 1000;
/// Of files run through Start before, at most this many are looked up.
const OPENED: usize = 100;
/// This many ends in a row right after starting, and it's left alone.
const ENDS: usize = 3;

/// One thing found on the drives: its path, whether it's a folder, and how
/// well its name matched.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OnDisk {
    path: String,
    folder: bool,
    score: u32,
}

/// What came back, with the number of the question.
pub(super) enum Came {
    /// The last: no files are known yet, and what for.
    Files(u64, Vec<OnDisk>, Option<Waits>),
    Folder(u64, Vec<Hit>),
}

/// Why there are no files to find yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Waits {
    /// The drives are being gone through for the first time.
    First,
    /// They aren't while the battery is being saved.
    Battery,
}

impl Waits {
    /// Its row, last before the web: file search isn't broken, only early.
    fn row(self) -> Hit {
        let says = match self {
            Self::First => "They show here in a few minutes",
            Self::Battery => "It goes on once energy saver is off",
        };
        Hit { kind: Kind::Action, title: "Still learning your files".into(), subtitle: says.into(), target: format!("{}nightsky:settings", super::start_sources::ACTION), quality: None, act: Act::Entry(usize::MAX) }
    }
}

enum Ask {
    /// Catch up now, leaving these folders out.
    Fresh(Vec<String>),
    Find(u64, String),
}

#[derive(Default)]
pub(super) struct Files {
    /// To the thread that talks with the finder: none while it's off.
    tell: Option<Sender<Ask>>,
    /// The number of the newest question, and the line it was for.
    id: u64,
    line: String,
    /// What else was found for that line.
    others: Vec<Hit>,
    /// The files shown now.
    shown: Vec<Hit>,
    /// Enter came before the folder was listed: the row to run when it is.
    run_next: Option<(usize, bool)>,
}

impl Files {
    /// The rows for `line` until the finder answers: the others, and those
    /// of the files showing now that still match, so they don't blink.
    pub(super) fn ask(&mut self, line: &str, others: Vec<Hit>) -> Vec<Hit> {
        self.id += 1;
        self.line = line.to_string();
        self.run_next = None;
        if let Some(tell) = self.tell.as_ref().filter(|_| !line.trim().is_empty()) {
            let _ = tell.send(Ask::Find(self.id, line.to_string()));
            self.shown.retain(|h| rate(line, &h.title, false, Place::Other).is_some());
        } else {
            self.shown.clear();
        }
        self.others = others;
        joined(&self.others, &self.shown)
    }

    /// Lists the folder of a typed path. False when the line isn't one.
    pub(super) fn ask_folder(&mut self, line: &str) -> bool {
        let Some((dir, rest)) = start_paths::typed_here(line) else { return false };
        self.id += 1;
        self.line = line.to_string();
        self.run_next = None;
        self.shown.clear();
        let id = self.id;
        let _ = std::thread::Builder::new().name("nightsky-start-folder".into()).spawn(move || enqueue_files(Came::Folder(id, listed(&dir, &rest))));
        true
    }

    /// The line last asked about.
    pub(super) fn line(&self) -> &str {
        &self.line
    }

    /// A path's folder is being listed: the row waits for it.
    pub(super) fn run_later(&mut self, line: &str, row: usize, admin: bool) {
        if self.line == line && start_paths::typed_here(line).is_some() {
            self.run_next = Some((row, admin));
        }
    }
}

/// The rows with files in: the others first, then files, then the web. With
/// many others, the last of them make room.
fn joined(others: &[Hit], files: &[Hit]) -> Vec<Hit> {
    let web = others.last().filter(|h| h.kind == Kind::Web);
    let others = &others[..others.len() - usize::from(web.is_some())];
    let mut files: Vec<&Hit> = files.iter().filter(|f| !others.iter().any(|o| o.target.eq_ignore_ascii_case(&f.target))).collect();
    let room = ROWS - usize::from(web.is_some());
    let kept = others.len().min(room - files.len().min(FILE_ROWS));
    files.truncate(room - kept);
    others[..kept].iter().chain(files).chain(web).cloned().collect()
}

/// Files as hits, those you've opened through Start before first among
/// equally good matches.
fn hits(mut found: Vec<OnDisk>, uses: &Uses, now: u64, home: &str) -> Vec<Hit> {
    let target = |f: &OnDisk| format!("{}{}", if f.folder { FOLDER } else { FILE }, f.path);
    // The match itself is in the score's upper half.
    found.sort_by(|a, b| (b.score >> 16).cmp(&(a.score >> 16)).then_with(|| uses.score(&target(b), now).total_cmp(&uses.score(&target(a), now))).then(b.score.cmp(&a.score)));
    found.truncate(ROWS);
    found.iter().map(|f| hit(&f.path, f.folder, target(f), home)).collect()
}

fn hit(path: &str, folder: bool, target: String, home: &str) -> Hit {
    let p = Path::new(path);
    let name = p.file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    let at = p.parent().map(|f| place(&f.display().to_string(), home)).unwrap_or_default();
    Hit { kind: if folder { Kind::Folder } else { Kind::File }, title: name, subtitle: at, target, quality: None, act: Act::Entry(usize::MAX) }
}

/// What a typed path's folder holds that starts like `rest`, then what has
/// it inside; with nothing typed yet, the folder itself and what's in it.
fn listed(dir: &str, rest: &str) -> Vec<Hit> {
    const HIDDEN: u32 = 0x2;
    const IS_FOLDER: u32 = 0x10;
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let wanted = rest.to_lowercase();
    let mut all: Vec<(u8, bool, String, String)> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // From the listing itself: this reads no file.
            let attributes = e.metadata().map_or(0, |m| m.file_attributes());
            let lower = name.to_lowercase();
            let how = match () {
                () if wanted.is_empty() && attributes & HIDDEN != 0 => return None,
                () if lower == wanted => 0,
                () if lower.starts_with(&wanted) => 1,
                () if lower.contains(&wanted) => 2,
                () => return None,
            };
            Some((how, attributes & IS_FOLDER == 0, lower, name))
        })
        .collect();
    all.sort();
    let row = |path: String, folder: bool, subtitle: &str| {
        let target = format!("{}{path}", if folder { FOLDER } else { FILE });
        Hit { subtitle: subtitle.into(), ..hit(&path, folder, target, "") }
    };
    let itself = wanted.is_empty().then(|| row(dir.to_string(), true, "This folder"));
    itself.into_iter().chain(all.into_iter().map(|(_, file, _, name)| row(format!("{dir}{name}"), !file, if file { "File" } else { "Folder · Tab goes in" }))).take(ROWS).collect()
}

/// Files and folders run through Start before that are still there, the
/// most used first: they're found like an app, however many files are like
/// them. On the worker: it looks at the disk.
pub(super) fn opened(used: &[String]) -> Vec<(bool, String)> {
    used.iter()
        .filter_map(|t| t.strip_prefix(FILE).map(|p| (false, p)).or_else(|| t.strip_prefix(FOLDER).map(|p| (true, p))))
        .take(OPENED)
        .filter(|(_, p)| !p.starts_with("\\\\") && Path::new(p).exists())
        .map(|(folder, p)| (folder, p.to_string()))
        .collect()
}

/// Those, as entries.
pub(super) fn opened_entries(opened: &[(bool, String)], home: &str) -> Vec<Entry> {
    opened
        .iter()
        .map(|(folder, path)| {
            let h = hit(path, *folder, format!("{}{path}", if *folder { FOLDER } else { FILE }), home);
            Entry::new(h.kind, h.title, h.target).subtitle(h.subtitle)
        })
        .collect()
}

fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_default()
}

fn exe() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.with_file_name("nightsky-index.exe");
    p.is_file().then_some(p)
}

/// The finder while it runs. Closing its input ends it.
struct Running {
    child: Child,
    input: ChildStdin,
    since: Instant,
}

fn start(exe: &Path, off: &[String], came: fn(Came)) -> Option<Running> {
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new(exe).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_WINDOW).spawn().map_err(|e| log::warn(format!("file search: the finder didn't start: {e}"))).ok()?;
    let (input, output) = (child.stdin.take()?, child.stdout.take()?);
    let _ = std::thread::Builder::new().name("nightsky-files-hear".into()).spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(c) = heard(&line) {
                came(c);
            }
        }
    });
    let mut r = Running { child, input, since: Instant::now() };
    (say(&mut r, &json!({ "do": "off", "folders": off })) && say(&mut r, &json!({ "do": "fresh" }))).then_some(r)
}

fn say(r: &mut Running, v: &Value) -> bool {
    writeln!(r.input, "{v}").and_then(|()| r.input.flush()).is_ok()
}

/// A line from the finder.
fn heard(line: &str) -> Option<Came> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["said"].as_str()? {
        "found" => {
            let list = v["list"].as_array()?.iter().filter_map(|f| Some(OnDisk { path: f[0].as_str()?.into(), folder: f[1].as_bool()?, score: f[2].as_u64()? as u32 })).collect();
            let waits = match v["waits"].as_str() {
                Some("battery") => Some(Waits::Battery),
                Some(_) => Some(Waits::First),
                None => None,
            };
            Some(Came::Files(v["id"].as_u64()?, list, waits))
        }
        "ready" => {
            if let Some(n) = v["count"].as_u64() {
                log::info(format!("file search: {n} files and folders known"));
            }
            None
        }
        _ => None,
    }
}

/// Keeps the finder while there's something to ask, and starts it again
/// when it has ended (it does by itself after a while).
fn keep(exe: &Path, asks: &Receiver<Ask>, came: fn(Came)) {
    let mut running: Option<Running> = None;
    let mut off: Vec<String> = Vec::new();
    let mut ends = 0;
    while let Ok(ask) = asks.recv() {
        if let Ask::Fresh(folders) = &ask {
            off.clone_from(folders);
        }
        if let Some(r) = running.as_mut()
            && r.child.try_wait().is_ok_and(|s| s.is_some())
        {
            ends = if r.since.elapsed() < Duration::from_secs(20) { ends + 1 } else { 0 };
            running = None;
            if ends == ENDS {
                log::warn("file search: the finder keeps ending, so Start goes on without files");
            }
        }
        if ends >= ENDS {
            continue;
        }
        let new = running.is_none();
        if new {
            running = start(exe, &off, came);
        }
        let Some(r) = running.as_mut() else { continue };
        match ask {
            // Told to as it started.
            Ask::Fresh(_) if new => {}
            Ask::Fresh(_) => {
                let _ = say(r, &json!({ "do": "off", "folders": off })) && say(r, &json!({ "do": "fresh" }));
            }
            Ask::Find(id, text) => {
                let _ = say(r, &json!({ "do": "find", "id": id, "text": text }));
            }
        }
    }
    // The app is going, or it was switched off: its input closes, and it ends.
}

impl App {
    /// Starts or stops finding files, to match the settings.
    pub(super) fn sync_files(&mut self) {
        let on = self.engine.config().start.files;
        let files = &mut self.start_page.files;
        if !on {
            files.tell = None;
            // SAFETY: our own window's timer.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_FILES) };
            return;
        }
        if files.tell.is_none()
            && let Some(exe) = exe()
        {
            let (tell, asks) = channel();
            let kept = std::thread::Builder::new().name("nightsky-files".into()).spawn(move || keep(&exe, &asks, enqueue_files));
            files.tell = kept.is_ok().then_some(tell);
            // SAFETY: a timer on our own window.
            unsafe { SetTimer(Some(self.hwnd), TIMER_FILES, KEEP_UP_MS, None) };
        }
    }

    /// Start opens, or it's a while since it did: the finder catches up.
    pub(super) fn freshen_files(&mut self) {
        let off = self.engine.config().start.files_off.clone();
        if let Some(tell) = &self.start_page.files.tell {
            let _ = tell.send(Ask::Fresh(off));
        }
    }

    /// Now and then with Start unopened, once there's an index to keep, and
    /// never while the battery is being saved or a game runs.
    pub(super) fn files_tick(&mut self) {
        // A timer goes off once.
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), TIMER_FILES, KEEP_UP_MS, None) };
        let kept = crate::paths::log_file().with_file_name("files");
        if (0..2).any(|n| kept.join(format!("names-{n}.idx")).exists()) && !nightsky_win::power::saver_on() && !crate::fullscreen::busy() {
            self.freshen_files();
        }
    }

    /// The finder answered, or a folder was listed.
    pub(super) fn on_files(&mut self, came: Came) {
        let p = &mut self.start_page;
        let (Came::Files(id, ..) | Came::Folder(id, _)) = &came;
        // Something else has been typed since.
        if *id != p.files.id || !p.open {
            return;
        }
        let line = p.files.line.clone();
        let all = match came {
            Came::Folder(_, hits) => hits,
            Came::Files(_, found, waits) => {
                let mut found = hits(found, p.uses.get_or_insert_default(), crate::now::unix(), &home());
                if let Some(waits) = waits.filter(|_| found.is_empty()) {
                    found.push(waits.row());
                }
                // The same as shown: nothing to draw again.
                if p.files.shown == found {
                    return;
                }
                p.files.shown = found;
                joined(&p.files.others, &p.files.shown)
            }
        };
        let run = p.files.run_next.take();
        p.found = Some((line.clone(), all.clone()));
        let rows = self.start_rows(&all);
        self.island.show(Show::StartResults { line: line.clone(), rows });
        if let Some((row, admin)) = run {
            self.start_run(&line, row, admin);
        }
    }
}

#[cfg(test)]
#[path = "start_files_tests.rs"]
mod tests;
