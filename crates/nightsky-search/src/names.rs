//! Finding files by name among millions of them.
//!
//! A [`Builder`] takes a walk of the drives and makes a snapshot: plain bytes,
//! saved to a file and mapped back as they are. [`Names`] answers from those
//! bytes, with what has changed since kept beside them until the next snapshot.
//!
//! How the snapshot is laid out, so it stays small and quick:
//! - each different name is kept once (a third of all names are different);
//! - entries stand in tree order, a folder's own together, so a parent needs
//!   no number of its own: the folder table says where each folder's start;
//! - a search first marks the names that match, then passes over the entries
//!   once, so ten thousand `index.js` cost one comparison.
//!
//! Nothing here touches the disk: the caller walks, maps and saves.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::index::{fold, term_words};

const MAGIC: &[u8; 8] = b"CHKNAME1";
/// Magic, eight counts, and room kept for later.
const HEAD: usize = 8 + 10 * 4;
/// In an entry's number: it's a folder.
const FOLDER: u32 = 1 << 31;
/// How deep a path may go before it's taken for a loop.
const DEEPEST: usize = 256;

/// How likely things in a place are what's looked for: your own folders,
/// then other folders, then installed programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Programs = 0,
    Other = 1,
    Yours = 2,
}

impl Place {
    fn of(n: u8) -> Place {
        match n {
            0 => Place::Programs,
            1 => Place::Other,
            _ => Place::Yours,
        }
    }
}

/// Takes a walk of the drives in any order, as long as a folder comes before
/// what's in it, and makes the snapshot.
#[derive(Default)]
pub struct Builder {
    blob: Vec<u8>,
    /// Where each name starts in `blob`, and the end of the last.
    starts: Vec<u32>,
    /// Open addressing over `starts`, by the name's hash.
    table: Vec<u32>,
    parent: Vec<u32>,
    name: Vec<u32>,
    roots: Vec<u32>,
    places: HashMap<u32, Place>,
}

/// The parent of a drive, and an empty place in the table.
const NONE: u32 = u32::MAX;

/// Quick and good enough to spread names over a table.
fn hash(bytes: &[u8]) -> usize {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ bytes.len() as u64;
    let mut parts = bytes.chunks_exact(8);
    for p in &mut parts {
        h = (h ^ u64::from_le_bytes(p.try_into().unwrap_or_default())).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }
    for b in parts.remainder() {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    h ^= h >> 32;
    (h.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 16) as usize
}

impl Builder {
    pub fn new() -> Builder {
        Builder { starts: vec![0], table: vec![NONE; 1 << 12], ..Builder::default() }
    }

    /// A drive, as its paths start: `C:\`.
    pub fn root(&mut self, path: &str) -> u32 {
        let id = self.add(NONE, path, true);
        self.roots.push(id);
        id
    }

    /// Something in the folder `parent`.
    pub fn add(&mut self, parent: u32, name: &str, folder: bool) -> u32 {
        let id = self.name.len() as u32;
        let name = self.intern(name.as_bytes());
        self.parent.push(parent);
        self.name.push(name | if folder { FOLDER } else { 0 });
        id
    }

    /// What's in this folder, and in its own, counts as being in `place`.
    pub fn place(&mut self, folder: u32, place: Place) {
        self.places.insert(folder, place);
    }

    /// How many things it has taken, drives included.
    pub fn len(&self) -> usize {
        self.name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
    }

    fn name_at(&self, n: u32) -> &[u8] {
        &self.blob[self.starts[n as usize] as usize..self.starts[n as usize + 1] as usize]
    }

    fn intern(&mut self, name: &[u8]) -> u32 {
        let count = self.starts.len() - 1;
        if count * 2 >= self.table.len() {
            let mut table = vec![NONE; self.table.len() * 2];
            let mask = table.len() - 1;
            for n in 0..count as u32 {
                let mut at = hash(self.name_at(n)) & mask;
                while table[at] != NONE {
                    at = (at + 1) & mask;
                }
                table[at] = n;
            }
            self.table = table;
        }
        let mask = self.table.len() - 1;
        let mut at = hash(name) & mask;
        loop {
            match self.table[at] {
                NONE => break,
                n if self.name_at(n) == name => return n,
                _ => at = (at + 1) & mask,
            }
        }
        self.table[at] = count as u32;
        self.blob.extend_from_slice(name);
        self.starts.push(self.blob.len() as u32);
        count as u32
    }

    /// The snapshot, with `meta` kept in it for the caller (where each
    /// drive's change journal had got to).
    pub fn finish(mut self, meta: &[u8]) -> Vec<u8> {
        self.table = Vec::new();
        let n = self.name.len();
        // Who is in each folder, by counting: two passes and no sorting.
        let mut first = vec![0u32; n + 1];
        for &p in self.parent.iter().filter(|&&p| p != NONE) {
            first[p as usize + 1] += 1;
        }
        for i in 0..n {
            first[i + 1] += first[i];
        }
        let mut next = first.clone();
        let mut inside = vec![0u32; first[n] as usize];
        for (id, &p) in self.parent.iter().enumerate().filter(|(_, p)| **p != NONE) {
            inside[next[p as usize] as usize] = id as u32;
            next[p as usize] += 1;
        }
        drop(next);
        // Tree order: the drives, then each folder's own as it's reached.
        let mut order: Vec<u32> = Vec::with_capacity(n);
        order.extend(&self.roots);
        let mut folders: Vec<u8> = Vec::new();
        let mut kinds: Vec<u8> = Vec::new();
        // The place of everything, by its new number, while it's needed.
        let mut place_of: Vec<u8> = self.roots.iter().map(|r| self.places.get(r).copied().unwrap_or(Place::Other) as u8).collect();
        let mut at = 0;
        while at < order.len() {
            let id = order[at] as usize;
            let own = &inside[first[id] as usize..first[id + 1] as usize];
            let place = place_of[at];
            if !own.is_empty() {
                folders.extend((at as u32).to_le_bytes());
                folders.extend((order.len() as u32).to_le_bytes());
                kinds.push(place);
                for &c in own {
                    order.push(c);
                    let own_place = if self.name[c as usize] & FOLDER != 0 { self.places.get(&c) } else { None };
                    place_of.push(own_place.map_or(place, |p| *p as u8));
                }
            }
            at += 1;
        }
        drop((inside, first, place_of));
        // Names with letters outside ASCII are searched by how they're typed.
        let mut folded: Vec<u8> = Vec::new();
        let mut folded_at: Vec<u8> = Vec::new();
        for i in 0..self.starts.len() as u32 - 1 {
            let name = self.name_at(i);
            if !name.is_ascii() {
                folded_at.extend(i.to_le_bytes());
                folded_at.extend((folded.len() as u32).to_le_bytes());
                folded.extend(fold(&String::from_utf8_lossy(name)).as_bytes());
            }
        }
        let counts = [meta.len(), self.roots.len(), self.starts.len() - 1, order.len(), kinds.len(), folded_at.len() / 8, folded.len(), self.blob.len()];
        let mut out = Vec::with_capacity(HEAD + meta.len() + self.starts.len() * 4 + order.len() * 4 + folders.len() + folded_at.len() + kinds.len() + folded.len() + self.blob.len());
        out.extend(MAGIC);
        for c in counts {
            out.extend((c as u32).to_le_bytes());
        }
        out.extend([0u8; 8]);
        out.extend(meta);
        for s in &self.starts {
            out.extend(s.to_le_bytes());
        }
        for &id in &order {
            out.extend(self.name[id as usize].to_le_bytes());
        }
        out.extend(&folders);
        out.extend(&folded_at);
        out.extend(&kinds);
        out.extend(&folded);
        out.extend(&self.blob);
        out
    }
}

/// Where the parts of a snapshot are.
#[derive(Clone, Copy, Debug, Default)]
struct Parts {
    meta: (usize, usize),
    roots: usize,
    names: usize,
    entries: usize,
    folders: usize,
    folded: usize,
    starts_at: usize,
    entries_at: usize,
    folders_at: usize,
    folded_at: usize,
    kinds_at: usize,
    folded_text: (usize, usize),
    blob: (usize, usize),
}

/// A number in the bytes; 0 past their end, so a spoilt file finds nonsense
/// but never ends the program.
fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).and_then(|x| x.try_into().ok()).map_or(0, u32::from_le_bytes)
}

impl Parts {
    /// Reads the head, and says no to anything whose size doesn't add up.
    fn read(b: &[u8]) -> Option<Parts> {
        if b.get(..8)? != MAGIC {
            return None;
        }
        let c = |i: usize| u32_at(b, 8 + i * 4) as usize;
        let (meta, roots, names, entries, folders, folded, folded_len, blob) = (c(0), c(1), c(2), c(3), c(4), c(5), c(6), c(7));
        let mut at = HEAD;
        let mut take = |len: usize| {
            let was = at;
            at += len;
            was
        };
        let p = Parts {
            meta: (take(meta), meta),
            roots,
            names,
            entries,
            folders,
            folded,
            starts_at: take((names + 1) * 4),
            entries_at: take(entries * 4),
            folders_at: take(folders * 8),
            folded_at: take(folded * 8),
            kinds_at: take(folders),
            folded_text: (take(folded_len), folded_len),
            blob: (take(blob), blob),
        };
        (at == b.len() && roots <= entries && u32_at(b, p.starts_at + names * 4) as usize == blob).then_some(p)
    }
}

/// Something in the index: in the snapshot, or come since.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum At {
    Kept(u32),
    New(u32),
}

/// Something that came since the snapshot.
struct More {
    parent: At,
    name: String,
    folder: bool,
    place: u8,
    gone: bool,
}

/// One thing found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    pub name: String,
    pub folder: bool,
    /// How it ranks: higher is better, and only the order means anything.
    pub score: u32,
}

/// The index: a snapshot (owned bytes or a mapped file) and what has changed
/// since it was made.
pub struct Names<B> {
    bytes: B,
    parts: Parts,
    /// Entries of the snapshot that are no longer there. A gone folder's own
    /// folders are all in it too, so a search can pass over them.
    gone: HashSet<u32>,
    more: Vec<More>,
    /// What's new in each folder.
    inside: HashMap<At, Vec<u32>>,
}

impl<B: AsRef<[u8]> + Sync> Names<B> {
    /// Opens a snapshot; none when it isn't one, or is cut short.
    pub fn open(bytes: B) -> Option<Names<B>> {
        let parts = Parts::read(bytes.as_ref())?;
        Some(Names { bytes, parts, gone: HashSet::new(), more: Vec::new(), inside: HashMap::new() })
    }

    fn b(&self) -> &[u8] {
        self.bytes.as_ref()
    }

    pub fn meta(&self) -> &[u8] {
        let (at, len) = self.parts.meta;
        &self.b()[at..at + len]
    }

    /// About how many files and folders are in it.
    pub fn len(&self) -> usize {
        (self.parts.entries + self.more.iter().filter(|m| !m.gone).count()).saturating_sub(self.parts.roots + self.gone.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How much has changed since the snapshot.
    pub fn changes(&self) -> usize {
        self.gone.len() + self.more.len()
    }

    fn entry(&self, e: u32) -> u32 {
        u32_at(self.b(), self.parts.entries_at + e as usize * 4)
    }

    fn name_of(&self, n: u32) -> &[u8] {
        let n = (n & !FOLDER) as usize;
        if n >= self.parts.names {
            return b"";
        }
        let at = |i: usize| u32_at(self.b(), self.parts.starts_at + i * 4) as usize;
        let (blob, len) = self.parts.blob;
        self.b()[blob..blob + len].get(at(n)..at(n + 1)).unwrap_or_default()
    }

    /// The folder table's row `i`: whose it is, and where its own start
    /// (never past the last entry, whatever a spoilt file says).
    fn folder(&self, i: usize) -> (u32, u32) {
        let at = self.parts.folders_at + i * 8;
        (u32_at(self.b(), at), u32_at(self.b(), at + 4).min(self.parts.entries as u32))
    }

    /// Where row `i`'s own end.
    fn folder_end(&self, i: usize) -> u32 {
        if i + 1 < self.parts.folders { self.folder(i + 1).1 } else { self.parts.entries as u32 }
    }

    fn place_of_row(&self, i: usize) -> u8 {
        self.b()[self.parts.kinds_at + i]
    }

    /// The last row of the folder table for which `right` holds: both of its
    /// columns only go up.
    fn row(&self, right: impl Fn((u32, u32)) -> bool) -> Option<usize> {
        let (mut lo, mut hi) = (0, self.parts.folders);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if right(self.folder(mid)) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo.checked_sub(1)
    }

    /// The row of the folder that entry `e` is in: none for a drive.
    fn row_holding(&self, e: u32) -> Option<usize> {
        if (e as usize) < self.parts.roots { None } else { self.row(|(_, first)| first <= e) }
    }

    /// Entry `e`'s own row: none for a file or an empty folder.
    fn row_of(&self, e: u32) -> Option<usize> {
        self.row(|(folder, _)| folder <= e).filter(|&i| self.folder(i).0 == e)
    }

    /// The snapshot's own in folder `e`.
    fn kept_in(&self, e: u32) -> std::ops::Range<u32> {
        self.row_of(e).map_or(0..0, |i| self.folder(i).1..self.folder_end(i))
    }

    fn name(&self, at: At) -> &[u8] {
        match at {
            At::Kept(e) => self.name_of(self.entry(e)),
            At::New(i) => self.more.get(i as usize).map_or(b"", |m| m.name.as_bytes()),
        }
    }

    pub fn is_folder(&self, at: At) -> bool {
        match at {
            At::Kept(e) => self.entry(e) & FOLDER != 0,
            At::New(i) => self.more.get(i as usize).is_some_and(|m| m.folder),
        }
    }

    fn parent(&self, at: At) -> Option<At> {
        match at {
            At::Kept(e) => self.row_holding(e).map(|i| At::Kept(self.folder(i).0)),
            At::New(i) => self.more.get(i as usize).map(|m| m.parent),
        }
    }

    fn place(&self, at: At) -> u8 {
        match at {
            At::Kept(e) => self.row_of(e).or_else(|| self.row_holding(e)).map_or(Place::Other as u8, |i| self.place_of_row(i)),
            At::New(i) => self.more.get(i as usize).map_or(Place::Other as u8, |m| m.place),
        }
    }

    /// The whole path of something.
    pub fn path(&self, at: At) -> String {
        let mut parts = Vec::new();
        let mut now = Some(at);
        while let Some(a) = now.filter(|_| parts.len() < DEEPEST) {
            parts.push(self.name(a));
            now = self.parent(a);
        }
        let mut out = String::new();
        for p in parts.iter().rev() {
            if !out.is_empty() && !out.ends_with('\\') {
                out.push('\\');
            }
            out.push_str(&String::from_utf8_lossy(p));
        }
        out
    }

    /// What's in a folder now.
    pub fn inside(&self, at: At) -> Vec<At> {
        let mut out = Vec::new();
        if let At::Kept(e) = at {
            out.extend(self.kept_in(e).filter(|c| !self.gone.contains(c)).map(At::Kept));
        }
        out.extend(self.inside.get(&at).into_iter().flatten().filter(|&&i| !self.more[i as usize].gone).map(|&i| At::New(i)));
        out
    }

    /// The drives.
    pub fn roots(&self) -> Vec<(At, String)> {
        (0..self.parts.roots as u32).map(|e| (At::Kept(e), String::from_utf8_lossy(self.name_of(self.entry(e))).into_owned())).collect()
    }

    /// Finds a path, whatever its case.
    pub fn resolve(&self, path: &str) -> Option<At> {
        let same = |a: &[u8], b: &str| a.eq_ignore_ascii_case(b.as_bytes()) || (!b.is_ascii() && String::from_utf8_lossy(a).to_lowercase() == b.to_lowercase());
        let drive = |r: &str| r.trim_end_matches('\\').len();
        let (mut at, root) = self.roots().into_iter().find(|(_, r)| path.get(..drive(r)).is_some_and(|p| p.eq_ignore_ascii_case(&r[..drive(r)])))?;
        for part in path[drive(&root)..].split('\\').filter(|p| !p.is_empty()) {
            at = self.inside(at).into_iter().find(|&c| same(self.name(c), part))?;
        }
        Some(at)
    }

    /// Something has gone, with everything in it.
    fn remove(&mut self, at: At) {
        let mut todo = vec![at];
        while let Some(a) = todo.pop() {
            if self.is_folder(a) {
                // Only its folders, and what's new: a search passes over the
                // rest with the folder that holds them.
                todo.extend(self.inside(a).into_iter().filter(|&c| self.is_folder(c) || matches!(c, At::New(_))));
            }
            match a {
                At::Kept(e) => {
                    self.gone.insert(e);
                }
                At::New(i) => self.more[i as usize].gone = true,
            }
        }
    }

    /// Puts something new in a folder.
    pub fn add(&mut self, parent: At, name: &str, folder: bool) -> At {
        let i = self.more.len() as u32;
        let place = self.place(parent);
        self.more.push(More { parent, name: name.to_string(), folder, place, gone: false });
        self.inside.entry(parent).or_default().push(i);
        At::New(i)
    }

    /// A folder was listed again: what's no longer in it goes, and what's new
    /// comes. Returns the folders that came, for the caller to walk.
    pub fn relist(&mut self, at: At, listing: &[(String, bool)]) -> Vec<At> {
        let now: HashMap<&str, bool> = listing.iter().map(|(n, f)| (n.as_str(), *f)).collect();
        let mut had: HashSet<String> = HashSet::new();
        for c in self.inside(at) {
            let name = String::from_utf8_lossy(self.name(c)).into_owned();
            // Still there, and still a file or a folder as it was.
            if now.get(name.as_str()) == Some(&self.is_folder(c)) {
                had.insert(name);
            } else {
                self.remove(c);
            }
        }
        let mut came = Vec::new();
        for (name, folder) in listing.iter().filter(|(n, _)| !had.contains(n)) {
            let new = self.add(at, name, *folder);
            if *folder {
                came.push(new);
            }
        }
        came
    }

    /// Takes everything into `builder` for the next snapshot, but for the
    /// drives `skip` names (they're walked again).
    pub fn copy_into(&self, builder: &mut Builder, skip: impl Fn(&str) -> bool) {
        // Folders only, so it stays small: files are nobody's parent.
        let mut new_of: HashMap<At, u32> = HashMap::new();
        for (at, name) in self.roots() {
            if !skip(&name) {
                let id = builder.root(&name);
                builder.place(id, Place::of(self.place(at)));
                new_of.insert(at, id);
            }
        }
        for i in 0..self.parts.folders {
            let (folder, first) = self.folder(i);
            let Some(&parent) = new_of.get(&At::Kept(folder)) else { continue };
            let place = self.place_of_row(i);
            for e in (first..self.folder_end(i)).filter(|e| !self.gone.contains(e)) {
                let is_folder = self.entry(e) & FOLDER != 0;
                let id = builder.add(parent, &String::from_utf8_lossy(self.name_of(self.entry(e))), is_folder);
                if is_folder {
                    new_of.insert(At::Kept(e), id);
                    let own = self.place(At::Kept(e));
                    if own != place {
                        builder.place(id, Place::of(own));
                    }
                }
            }
        }
        for (i, m) in self.more.iter().enumerate().filter(|(_, m)| !m.gone) {
            let Some(&parent) = new_of.get(&m.parent) else { continue };
            let id = builder.add(parent, &m.name, m.folder);
            if m.folder {
                new_of.insert(At::New(i as u32), id);
            }
        }
    }

    /// The best `most` things named like `text`, best first, with `workers`
    /// threads. Finds nothing when `stop` is set on the way (more was typed).
    pub fn find(&self, text: &str, most: usize, workers: usize, stop: &AtomicBool) -> Vec<Found> {
        let Some(query) = Wanted::new(text).filter(|_| most > 0) else { return Vec::new() };
        let workers = workers.clamp(1, 16);
        let marks = self.mark(&query, workers, stop);
        let mut best = self.collect(&marks, most, workers, stop);
        for (i, m) in self.more.iter().enumerate().filter(|(_, m)| !m.gone) {
            let how = query.name(m.name.as_bytes()).max(if m.name.is_ascii() { 0 } else { query.name(fold(&m.name).as_bytes()) });
            if how > 0 {
                best.push((score(how, m.place, m.folder, m.name.len()), At::New(i as u32)));
            }
        }
        if stop.load(Ordering::Relaxed) {
            return Vec::new();
        }
        best.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        best.truncate(most);
        best.into_iter().map(|(score, at)| Found { path: self.path(at), name: String::from_utf8_lossy(self.name(at)).into_owned(), folder: self.is_folder(at), score }).collect()
    }

    /// How well each name matches, 0 when it doesn't.
    fn mark(&self, query: &Wanted, workers: usize, stop: &AtomicBool) -> Vec<u8> {
        let mut marks = vec![0u8; self.parts.names];
        let each = self.parts.names.div_ceil(workers).max(1);
        std::thread::scope(|s| {
            for (k, part) in marks.chunks_mut(each).enumerate() {
                s.spawn(move || {
                    for (j, mark) in part.iter_mut().enumerate() {
                        if j % 4096 == 0 && stop.load(Ordering::Relaxed) {
                            return;
                        }
                        *mark = query.name(self.name_of((k * each + j) as u32));
                    }
                });
            }
        });
        // Names with other letters, as they'd be typed.
        let (text_at, text_len) = self.parts.folded_text;
        let text = &self.b()[text_at..text_at + text_len];
        for i in 0..self.parts.folded {
            let row = self.parts.folded_at + i * 8;
            let (name, from) = (u32_at(self.b(), row) as usize, u32_at(self.b(), row + 4) as usize);
            let to = if i + 1 < self.parts.folded { u32_at(self.b(), row + 12) as usize } else { text.len() };
            if let (Some(mark), Some(t)) = (marks.get_mut(name), text.get(from..to)) {
                *mark = (*mark).max(query.name(t));
            }
        }
        marks
    }

    /// Passes over the entries, keeping the best of those whose name is marked.
    fn collect(&self, marks: &[u8], most: usize, workers: usize, stop: &AtomicBool) -> Vec<(u32, At)> {
        if marks.iter().all(|&m| m == 0) {
            return Vec::new();
        }
        /// Folders a thread takes at a time.
        const ROWS: usize = 2048;
        let next = AtomicUsize::new(0);
        let work = || {
            let mut best = Best::new(most);
            loop {
                let from = next.fetch_add(ROWS, Ordering::Relaxed);
                if from >= self.parts.folders || stop.load(Ordering::Relaxed) {
                    return best.seen;
                }
                for i in from..(from + ROWS).min(self.parts.folders) {
                    let (folder, first) = self.folder(i);
                    if !self.gone.is_empty() && self.gone.contains(&folder) {
                        continue;
                    }
                    let at = |e: u32| self.parts.entries_at + e as usize * 4;
                    let rows = self.b().get(at(first)..at(self.folder_end(i))).unwrap_or_default();
                    for (e, row) in (first..).zip(rows.chunks_exact(4)) {
                        let entry = u32_at(row, 0);
                        let how = marks.get((entry & !FOLDER) as usize).copied().unwrap_or(0);
                        if how > 0 && (self.gone.is_empty() || !self.gone.contains(&e)) {
                            best.offer(score(how, self.place_of_row(i), entry & FOLDER != 0, self.name_of(entry).len()), e);
                        }
                    }
                }
            }
        };
        let all: Vec<(u32, u32)> = std::thread::scope(|s| {
            let others: Vec<_> = (1..workers).map(|_| s.spawn(work)).collect();
            let mut all = work();
            for o in others {
                all.extend(o.join().unwrap_or_default());
            }
            all
        });
        all.into_iter().map(|(s, e)| (s, At::Kept(e))).collect()
    }
}

/// How well the name matched, then where it is, then folders before files,
/// then the shorter name.
fn score(how: u8, place: u8, folder: bool, length: usize) -> u32 {
    u32::from(how) << 16 | u32::from(place) << 12 | u32::from(folder) << 11 | (255 - length.min(255) as u32)
}

/// How a name found elsewhere (by Everything) ranks for what's typed, as
/// [`Names::find`] ranks its own; none when it doesn't match by our rules.
pub fn rate(text: &str, name: &str, folder: bool, place: Place) -> Option<u32> {
    let how = Wanted::new(text)?.name(fold(name).as_bytes());
    (how > 0).then(|| score(how, place as u8, folder, name.len()))
}

/// The best seen so far, cut down now and then, so a search for one common
/// word never holds a million of them.
struct Best {
    seen: Vec<(u32, u32)>,
    most: usize,
    /// Nothing below this gets in once there are enough.
    least: u32,
}

impl Best {
    fn new(most: usize) -> Best {
        Best { seen: Vec::with_capacity(most * 2), most, least: 0 }
    }

    fn offer(&mut self, score: u32, e: u32) {
        if score < self.least {
            return;
        }
        self.seen.push((score, e));
        if self.seen.len() >= self.most * 2 {
            let last = self.most - 1;
            self.seen.select_nth_unstable_by(last, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            self.seen.truncate(self.most);
            self.least = self.seen[last].0;
        }
    }
}

/// What's typed, ready to compare with a name's bytes.
struct Wanted {
    terms: Vec<Vec<u8>>,
}

/// How a name matched, worst first; 0 is not at all.
const INSIDE: u8 = 1;
const WORDS: u8 = 2;
const STARTS: u8 = 3;
const EXACT: u8 = 4;

impl Wanted {
    /// None when there's too little typed to look through whole drives for:
    /// one plain letter.
    fn new(text: &str) -> Option<Wanted> {
        let terms: Vec<Vec<u8>> = term_words(text).into_iter().map(String::into_bytes).collect();
        (terms.iter().map(Vec::len).sum::<usize>() >= 2).then_some(Wanted { terms })
    }

    /// How well `name` matches: the typed words are all in it, each at the
    /// start of a word (or, three letters and up, anywhere).
    fn name(&self, name: &[u8]) -> u8 {
        let mut how = WORDS;
        for t in &self.terms {
            match place_of(name, t) {
                None => return 0,
                Some(true) => {}
                Some(false) if t.len() >= 3 => how = INSIDE,
                Some(false) => return 0,
            }
        }
        how.max(self.whole(name))
    }

    /// The typed words are the name, or how it starts, with only
    /// punctuation between them. A name counts without its extension too.
    fn whole(&self, name: &[u8]) -> u8 {
        let mut at = 0;
        for (i, t) in self.terms.iter().enumerate() {
            if i > 0 {
                let gap = name[at..].iter().take_while(|b| !is_letter(**b)).count();
                if gap == 0 {
                    return 0;
                }
                at += gap;
            }
            if !starts(&name[at..], t) {
                return 0;
            }
            at += t.len();
        }
        let rest = &name[at..];
        let extension = rest.first() == Some(&b'.') && rest.len() <= 6 && rest[1..].iter().all(|b| is_letter(*b));
        if rest.is_empty() || extension { EXACT } else { STARTS }
    }
}

fn is_letter(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b >= 0x80
}

/// Whether two bytes are the same letter. What's typed has only small
/// letters, digits and other scripts' bytes, so one bit settles the case.
fn same(have: u8, want: u8) -> bool {
    have == want || (want < 0x80 && have | 0x20 == want)
}

fn starts(have: &[u8], want: &[u8]) -> bool {
    have.len() >= want.len() && have.iter().zip(want).all(|(h, w)| same(*h, *w))
}

/// Whether `term` is in `name`: `Some(true)` at the start of a word there,
/// `Some(false)` only inside one.
fn place_of(name: &[u8], term: &[u8]) -> Option<bool> {
    let first = *term.first()?;
    let last = name.len().checked_sub(term.len())?;
    let mut inside = None;
    for at in 0..=last {
        if same(name[at], first) && starts(&name[at + 1..], &term[1..]) {
            // After punctuation, at a capital after a small letter, or where
            // digits begin or end.
            let word = match at.checked_sub(1).map(|b| name[b]) {
                None => true,
                Some(b) => !is_letter(b) || (b.is_ascii_lowercase() && name[at].is_ascii_uppercase()) || (b.is_ascii_digit() != name[at].is_ascii_digit()),
            };
            if word {
                return Some(true);
            }
            inside = Some(false);
        }
    }
    inside
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
