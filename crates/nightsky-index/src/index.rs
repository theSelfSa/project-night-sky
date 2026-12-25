//! The index of this PC's file names, kept in one file: walked once in the
//! background, and from then on brought up to date from each drive's change
//! journal when Start opens. A drive whose journal no longer goes back far
//! enough is walked again while the old index goes on answering.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, SystemTime};

use nightsky_search::names::{At, Builder, Found, Names, Place};
use serde_json::{Value, json};

use crate::disk::{self, Map};
use crate::rules::Rules;

/// This much changed, and the changes go into the next snapshot.
const MANY: usize = 20_000;
/// A drive without a journal is walked again after this long.
const STALE: u64 = 24 * 60 * 60;
/// A folder that came with this many folders in it is a drive's worth of
/// work: past it the walk goes on, but looks whether it should stop.
const LOOK: usize = 256;

/// Where one drive was when it was walked, or last brought up to date.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub root: String,
    pub serial: u32,
    /// Its journal's id (0: it has none) and how far it's been read.
    pub journal: u64,
    pub next: i64,
    /// When it was walked, in seconds since 1970.
    pub walked: u64,
}

/// What's kept in the snapshot beside the names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    /// Which of the two files is newer.
    pub turn: u64,
    /// The rules it was made by.
    pub rules: String,
    pub drives: Vec<Drive>,
}

impl Meta {
    fn bytes(&self) -> Vec<u8> {
        let drives: Vec<Value> = self.drives.iter().map(|d| json!({ "root": d.root, "serial": d.serial, "journal": d.journal, "next": d.next, "walked": d.walked })).collect();
        json!({ "turn": self.turn, "rules": self.rules, "drives": drives }).to_string().into_bytes()
    }

    fn read(bytes: &[u8]) -> Option<Meta> {
        let v: Value = serde_json::from_slice(bytes).ok()?;
        let drives = v["drives"].as_array()?.iter().filter_map(|d| Some(Drive { root: d["root"].as_str()?.into(), serial: d["serial"].as_u64()? as u32, journal: d["journal"].as_u64()?, next: d["next"].as_i64()?, walked: d["walked"].as_u64()? })).collect();
        Some(Meta { turn: v["turn"].as_u64()?, rules: v["rules"].as_str()?.into(), drives })
    }
}

pub struct Index {
    dir: PathBuf,
    rules: RwLock<Rules>,
    names: RwLock<Option<Names<Map>>>,
    /// Where the index is now, which can be further than the file says.
    meta: Mutex<Meta>,
    /// Drives that were there when last looked.
    here: RwLock<Vec<String>>,
    /// How many have been walked so far, for what's said meanwhile.
    pub walked: AtomicUsize,
    /// Set to leave off: the program is ending.
    pub stop: AtomicBool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file(dir: &Path, turn: u64) -> PathBuf {
    dir.join(format!("names-{}.idx", turn % 2))
}

/// The newer of the two files that opens.
fn load(dir: &Path) -> Option<(Names<Map>, Meta)> {
    let open = |n: u64| {
        let names = Names::open(Map::open(&file(dir, n))?)?;
        let meta = Meta::read(names.meta())?;
        Some((names, meta))
    };
    [open(0), open(1)].into_iter().flatten().max_by_key(|(_, m)| m.turn)
}

impl Index {
    pub fn open(dir: PathBuf, rules: Rules) -> Index {
        let _ = std::fs::create_dir_all(&dir);
        let (names, meta) = load(&dir).map_or((None, Meta::default()), |(n, m)| (Some(n), m));
        Index { dir, rules: RwLock::new(rules), names: RwLock::new(names), here: RwLock::new(meta.drives.iter().map(|d| d.root.clone()).collect()), meta: Mutex::new(meta), walked: AtomicUsize::new(0), stop: AtomicBool::new(false) }
    }

    fn rules(&self) -> Rules {
        self.rules.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn set_rules(&self, rules: Rules) {
        *self.rules.write().unwrap_or_else(|p| p.into_inner()) = rules;
    }

    /// How many files and folders it knows: none before the first walk is done.
    pub fn len(&self) -> Option<usize> {
        self.names.read().unwrap_or_else(|p| p.into_inner()).as_ref().map(Names::len)
    }

    /// The best `most` for what's typed. What's in a folder left out since,
    /// or on a drive that's been taken out, isn't shown.
    pub fn find(&self, text: &str, most: usize, stop: &AtomicBool) -> Vec<Found> {
        let names = self.names.read().unwrap_or_else(|p| p.into_inner());
        let Some(names) = names.as_ref() else { return Vec::new() };
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8);
        let rules = self.rules();
        let here = self.here.read().unwrap_or_else(|p| p.into_inner());
        let mut found = names.find(text, most * 2, workers, stop);
        found.retain(|f| here.iter().any(|r| f.path.starts_with(r.as_str())) && !rules.inside_off(&f.path));
        found.truncate(most);
        found
    }

    /// Brings the index up to date with `drives` (each with its volume's
    /// number). What can't be caught up with is walked, which takes a while.
    pub fn freshen(&self, drives: &[(String, u32)]) -> Did {
        *self.here.write().unwrap_or_else(|p| p.into_inner()) = drives.iter().map(|d| d.0.clone()).collect();
        let rules = self.rules();
        let mut meta = self.meta.lock().unwrap_or_else(|p| p.into_inner());
        let same_rules = meta.rules == rules.mark();
        let mut walk: Vec<(String, u32)> = Vec::new();
        let mut far = false;
        let mut folders = 0;
        for (root, serial) in drives {
            let caught = meta.drives.iter_mut().find(|d| d.root == *root && d.serial == *serial && same_rules).is_some_and(|d| self.catch_up(d, &rules, &mut folders, &mut far));
            if !caught {
                walk.push((root.clone(), *serial));
            }
        }
        if self.stop.load(Ordering::Relaxed) {
            return Did { walked: 0, folders };
        }
        let changes = self.names.read().unwrap_or_else(|p| p.into_inner()).as_ref().map_or(0, Names::changes);
        if !walk.is_empty() || changes > MANY || (far && changes > 0) {
            self.remake(&mut meta, &rules, &walk);
        }
        Did { walked: walk.len(), folders }
    }

    /// Reads a drive's journal from where it was left. False when the drive
    /// has to be walked instead. `far` is set when the file's own place in
    /// the journal is getting old: the next start should not have to walk.
    fn catch_up(&self, d: &mut Drive, rules: &Rules, folders: &mut usize, far: &mut bool) -> bool {
        if d.journal == 0 {
            return now().saturating_sub(d.walked) < STALE;
        }
        let Some((changed, next)) = disk::changed(&d.root, d.journal, d.next) else { return false };
        for path in changed {
            if self.stop.load(Ordering::Relaxed) {
                return true;
            }
            *folders += usize::from(self.list_again(&path, rules));
        }
        // Where the file itself was: half the journal on, it's made again.
        let saved = self.names.read().unwrap_or_else(|p| p.into_inner()).as_ref().and_then(|n| Meta::read(n.meta())).and_then(|m| m.drives.into_iter().find(|s| s.root == d.root));
        let size = disk::journal(&d.root).map_or(0, |j| j.size as i64);
        *far |= saved.is_some_and(|s| next - s.next > size / 2);
        d.next = next;
        true
    }

    /// Lists one folder again, and walks any that came with it. False when
    /// the index doesn't have that folder (it's left out).
    fn list_again(&self, path: &str, rules: &Rules) -> bool {
        let at = self.names.read().unwrap_or_else(|p| p.into_inner()).as_ref().and_then(|n| n.resolve(path));
        let Some(at) = at else { return false };
        let mut todo: Vec<(At, String)> = vec![(at, path.to_string())];
        while let Some((at, path)) = todo.pop() {
            let Some(listing) = disk::list(&path, rules) else { continue };
            let mut names = self.names.write().unwrap_or_else(|p| p.into_inner());
            let Some(names) = names.as_mut() else { return false };
            for came in names.relist(at, &listing) {
                todo.push((came, names.path(came)));
            }
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
        }
        true
    }

    /// Makes the next file: the index as it is, with the drives in `walk`
    /// walked anew, each on its own thread.
    fn remake(&self, meta: &mut Meta, rules: &Rules, walk: &[(String, u32)]) {
        let mut next = Meta { turn: meta.turn + 1, rules: rules.mark(), drives: meta.drives.iter().filter(|d| meta.rules == rules.mark() && !walk.iter().any(|w| w.0 == d.root)).cloned().collect() };
        let mut builder = Builder::new();
        if let Some(names) = self.names.read().unwrap_or_else(|p| p.into_inner()).as_ref() {
            names.copy_into(&mut builder, |root| !next.drives.iter().any(|d| d.root == root));
        }
        self.walked.store(builder.len(), Ordering::Relaxed);
        let builder = Mutex::new(builder);
        std::thread::scope(|s| {
            let walking: Vec<_> = walk
                .iter()
                .map(|(root, serial)| {
                    // Where the journal is before the walk: what changes
                    // during it is read after.
                    let j = disk::journal(root);
                    next.drives.push(Drive { root: root.clone(), serial: *serial, journal: j.map_or(0, |j| j.id), next: j.map_or(0, |j| j.next), walked: now() });
                    s.spawn(|| self.walk(root, rules, &builder))
                })
                .collect();
            for w in walking {
                let _ = w.join();
            }
        });
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        let bytes = builder.into_inner().unwrap_or_else(|p| p.into_inner()).finish(&next.bytes());
        // The file not in use now, so nothing has it mapped.
        let to = file(&self.dir, next.turn);
        let kept = disk::write_whole(&to, &bytes).is_ok();
        drop(bytes);
        if let Some(names) = kept.then(|| Map::open(&to)).flatten().and_then(Names::open) {
            *self.names.write().unwrap_or_else(|p| p.into_inner()) = Some(names);
            let _ = std::fs::remove_file(file(&self.dir, meta.turn));
            *meta = next;
        }
    }

    /// Walks a whole drive, quietly: background priority, and waiting while
    /// the PC is saving its battery or a game has the screen.
    fn walk(&self, root: &str, rules: &Rules, builder: &Mutex<Builder>) {
        let _quiet = crate::quiet::Quiet::begin();
        let lock = || builder.lock().unwrap_or_else(|p| p.into_inner());
        let id = {
            let mut b = lock();
            let id = b.root(root);
            b.place(id, rules.place(root).unwrap_or(Place::Other));
            id
        };
        let mut todo = vec![(id, root.to_string())];
        let mut seen = 0usize;
        while let Some((id, path)) = todo.pop() {
            seen += 1;
            if seen.is_multiple_of(LOOK) {
                while !self.stop.load(Ordering::Relaxed) && crate::quiet::busy() {
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let Some(listing) = disk::list(&path, rules) else { continue };
            let mut b = lock();
            for (name, folder) in &listing {
                let child = b.add(id, name, *folder);
                if *folder {
                    let path = if path.ends_with('\\') { format!("{path}{name}") } else { format!("{path}\\{name}") };
                    if let Some(place) = rules.place(&path) {
                        b.place(child, place);
                    }
                    todo.push((child, path));
                }
            }
            self.walked.store(b.len(), Ordering::Relaxed);
        }
    }
}

/// What bringing it up to date took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Did {
    /// Drives walked whole.
    pub walked: usize,
    /// Folders listed again.
    pub folders: usize,
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
