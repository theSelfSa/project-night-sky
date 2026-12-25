//! What was copied, for the clipboard panel: the newest first, up to a count
//! and a size, with the ones you pinned kept.
//!
//! It's in memory only, and gone with Project Night Sky, unless you ask for it to be
//! kept: then each copy is a file of its own under `%LOCALAPPDATA%\Project Night Sky\
//! clipboard`, sealed for this Windows user ([`nightsky_win::protect`]). What a
//! program marks as private never gets here. Nothing of a copy is ever logged.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nightsky_win::clipboard::whole::Whole;

use crate::island::Art;

/// The most pictures kept, and what all of them may take, packed.
const MOST_PICTURES: usize = 20;
const MOST_PICTURE_BYTES: usize = 32 * 1024 * 1024;
/// What all the words may take, with their formatting.
const MOST_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// Pinned ones are never dropped and don't count above, so pinning has limits
/// of its own: how many, and what all of them may take.
const MOST_PINS: usize = 50;
const MOST_PIN_BYTES: usize = 16 * 1024 * 1024;
/// The small picture on a row is made once, for the sharpest screen: 2x.
const SMALL: (u32, u32) = (232, 112);

/// One copy. No `Debug`: nothing can print it.
#[derive(Clone)]
pub(super) struct Copy {
    pub id: u64,
    /// When it was copied, or last used: seconds since 1970.
    pub at: u64,
    pub pinned: bool,
    /// The program it came from (`chrome.exe`), or nothing.
    pub from: String,
    pub whole: Arc<Whole>,
    /// The small picture on its row.
    pub small: Option<Arc<Art>>,
    hash: u64,
}

fn number() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// Tells one copy from another: its words, or its picture.
fn hash_of(whole: &Whole) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match whole {
        Whole::Text { text, .. } => text.hash(&mut h),
        Whole::Picture(png) => png.hash(&mut h),
    }
    h.finish()
}

fn small_of(whole: &Whole) -> Option<Arc<Art>> {
    let Whole::Picture(png) = whole else { return None };
    let (pixels, width, height) = nightsky_win::image::decode_whole(png, Some(SMALL))?;
    Some(Arc::new(Art { pixels, width, height }))
}

impl Copy {
    /// Makes a picture's small one, so not for the UI thread.
    pub(super) fn new(whole: Whole, from: String) -> Self {
        Self { id: number(), at: crate::now::unix(), pinned: false, from, small: small_of(&whole), hash: hash_of(&whole), whole: Arc::new(whole) }
    }

    fn is_picture(&self) -> bool {
        matches!(*self.whole, Whole::Picture(_))
    }
}

/// What a change means for the files.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Changed {
    /// These are new or not as they were.
    pub save: Vec<u64>,
    pub gone: Vec<u64>,
}

/// How much may be kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Limits {
    pub items: usize,
    pub pictures: bool,
}

#[derive(Default)]
pub(super) struct Copies(Vec<Copy>);

impl Copies {
    /// Newest first.
    pub(super) fn all(&self) -> &[Copy] {
        &self.0
    }

    pub(super) fn get(&self, id: u64) -> Option<&Copy> {
        self.0.iter().find(|c| c.id == id)
    }

    /// The pinned first, and then the rest, each newest first.
    pub(super) fn shown(&self) -> impl Iterator<Item = &Copy> {
        self.0.iter().filter(|c| c.pinned).chain(self.0.iter().filter(|c| !c.pinned))
    }

    /// Drops the oldest that's past the limits. A pinned one stays and doesn't
    /// count, or enough of them would leave no room for anything new.
    fn trim(&mut self, limits: Limits, changed: &mut Changed) {
        let (mut items, mut pictures, mut picture_bytes, mut text_bytes) = (0, 0, 0, 0);
        self.0.retain(|c| {
            if c.pinned {
                return true;
            }
            let size = c.whole.size();
            let fits = items < limits.items
                && if c.is_picture() {
                    limits.pictures && pictures < MOST_PICTURES && picture_bytes + size <= MOST_PICTURE_BYTES
                } else {
                    text_bytes + size <= MOST_TEXT_BYTES
                };
            if fits {
                items += 1;
                pictures += usize::from(c.is_picture());
                *(if c.is_picture() { &mut picture_bytes } else { &mut text_bytes }) += size;
            } else {
                changed.gone.push(c.id);
            }
            fits
        });
    }

    /// A copy came. One that's here already moves to the top, with what it
    /// holds now.
    pub(super) fn add(&mut self, mut new: Copy, limits: Limits) -> Changed {
        let mut changed = Changed::default();
        if let Some(i) = self.0.iter().position(|c| c.hash == new.hash && c.is_picture() == new.is_picture()) {
            let old = self.0.remove(i);
            (new.id, new.pinned) = (old.id, old.pinned);
        }
        let id = new.id;
        self.0.insert(0, new);
        self.trim(limits, &mut changed);
        if self.get(id).is_some() {
            changed.save.push(id);
        }
        changed
    }

    /// One was pasted: it's the newest again.
    pub(super) fn used(&mut self, id: u64) -> Changed {
        let Some(i) = self.0.iter().position(|c| c.id == id) else { return Changed::default() };
        let mut c = self.0.remove(i);
        c.at = crate::now::unix();
        self.0.insert(0, c);
        Changed { save: vec![id], gone: Vec::new() }
    }

    /// Pins one, or unpins it. None when there's no room for another pin.
    pub(super) fn pin(&mut self, id: u64, limits: Limits) -> Option<Changed> {
        let Some(i) = self.0.iter().position(|c| c.id == id) else { return Some(Changed::default()) };
        if self.0[i].pinned {
            // The newest of the rest now: it isn't the one to go, however old.
            let mut c = self.0.remove(i);
            c.pinned = false;
            self.0.insert(0, c);
        } else {
            let (pins, bytes) = self.0.iter().filter(|c| c.pinned).fold((0, 0), |(n, b), c| (n + 1, b + c.whole.size()));
            if pins >= MOST_PINS || bytes + self.0[i].whole.size() > MOST_PIN_BYTES {
                return None;
            }
            self.0[i].pinned = true;
        }
        let mut changed = Changed { save: vec![id], gone: Vec::new() };
        self.trim(limits, &mut changed);
        changed.save.retain(|id| !changed.gone.contains(id));
        Some(changed)
    }

    pub(super) fn delete(&mut self, id: u64) -> Changed {
        let was = self.0.len();
        self.0.retain(|c| c.id != id);
        Changed { save: Vec::new(), gone: if self.0.len() < was { vec![id] } else { Vec::new() } }
    }

    /// Everything but the pinned.
    pub(super) fn clear(&mut self) -> Changed {
        let gone = self.0.iter().filter(|c| !c.pinned).map(|c| c.id).collect();
        self.0.retain(|c| c.pinned);
        Changed { save: Vec::new(), gone }
    }

    /// What was kept on the disk comes in under what was copied since. One
    /// copied again meanwhile is the kept one, with its file and its pin.
    pub(super) fn load(&mut self, mut kept: Vec<Copy>, limits: Limits) -> Changed {
        let mut changed = Changed::default();
        let since = self.0.len();
        kept.sort_by_key(|c| std::cmp::Reverse(c.at));
        for k in kept {
            if self.0.iter().any(|c| c.id == k.id) {
                continue;
            }
            let Some(i) = self.0.iter().position(|c| c.hash == k.hash && c.is_picture() == k.is_picture()) else {
                self.0.push(k);
                continue;
            };
            let c = &mut self.0[i];
            c.pinned |= k.pinned;
            // A second file of the same goes. For one copied since, that's the
            // file it may have got under its own number.
            let spare = if i < since && !changed.save.contains(&c.id) { std::mem::replace(&mut c.id, k.id) } else { k.id };
            changed.gone.push(spare);
            if !changed.save.contains(&c.id) {
                changed.save.push(c.id);
            }
        }
        self.trim(limits, &mut changed);
        changed.save.retain(|id| !changed.gone.contains(id));
        changed
    }

    /// New limits, from Settings.
    pub(super) fn limit(&mut self, limits: Limits) -> Changed {
        let mut changed = Changed::default();
        self.trim(limits, &mut changed);
        changed
    }

    pub(super) fn forget(&mut self) {
        self.0 = Vec::new();
    }
}

/// The words of a copy on one line, as its row shows them.
pub(super) fn one_line(text: &str, most: usize) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().take(most));
        if out.len() > most * 4 || out.chars().count() >= most {
            break;
        }
    }
    out.chars().filter(|c| !c.is_control()).take(most).collect()
}

/// How long ago, in a word or two.
pub(super) fn ago(at: u64, now: u64) -> String {
    let s = now.saturating_sub(at);
    match s {
        0..60 => "now".into(),
        60..3600 => format!("{} min", s / 60),
        3600..86_400 => format!("{} h", s / 3600),
        86_400..172_800 => "1 day".into(),
        _ => format!("{} days", s / 86_400),
    }
}

/// What the files are asked to do, on the worker, one after another.
pub(super) enum Disk {
    /// Reads them all.
    Load,
    Change { save: Vec<Copy>, gone: Vec<u64> },
    /// Nothing is kept any more.
    Clear,
}

pub(super) fn folder() -> PathBuf {
    crate::paths::local_dir().join("clipboard")
}

const MARK: &[u8; 4] = b"CLP1";

fn packed(c: &Copy) -> Vec<u8> {
    let mut out = Vec::with_capacity(c.whole.size() + 64);
    out.extend_from_slice(MARK);
    out.extend_from_slice(&c.at.to_le_bytes());
    out.push(u8::from(c.pinned));
    let mut part = |bytes: Option<&[u8]>| {
        // One more than its length; 0 is none.
        out.extend_from_slice(&(bytes.map_or(0, |b| b.len() as u32 + 1)).to_le_bytes());
        out.extend_from_slice(bytes.unwrap_or_default());
    };
    part(Some(c.from.as_bytes()));
    match &*c.whole {
        Whole::Text { text, html, rtf } => {
            part(Some(text.as_bytes()));
            part(html.as_deref());
            part(rtf.as_deref());
            part(None);
        }
        Whole::Picture(png) => {
            (0..3).for_each(|_| part(None));
            part(Some(png));
        }
    }
    out
}

fn unpacked(id: u64, bytes: &[u8]) -> Option<Copy> {
    let mut rest = bytes.strip_prefix(MARK)?;
    let mut take = |n: usize| -> Option<&[u8]> {
        let (part, after) = rest.split_at_checked(n)?;
        rest = after;
        Some(part)
    };
    let at = u64::from_le_bytes(take(8)?.try_into().ok()?);
    let pinned = take(1)?[0] == 1;
    let mut part = || -> Option<Option<Vec<u8>>> {
        let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        if n == 0 { Some(None) } else { Some(Some(take(n - 1)?.to_vec())) }
    };
    let from = String::from_utf8(part()??).ok()?;
    let (text, html, rtf, png) = (part()?, part()?, part()?, part()?);
    let whole = match (text, png) {
        (Some(text), None) => Whole::Text { text: String::from_utf8(text).ok()?, html, rtf },
        (None, Some(png)) => Whole::Picture(png),
        _ => return None,
    };
    Some(Copy { id, at, pinned, from, small: small_of(&whole), hash: hash_of(&whole), whole: Arc::new(whole) })
}

fn file(folder: &Path, id: u64) -> PathBuf {
    folder.join(format!("{id:016x}.clip"))
}

/// Its files, by their numbers. Nothing else in the folder is touched.
fn files(folder: &Path) -> Vec<(u64, PathBuf)> {
    let Ok(all) = std::fs::read_dir(folder) else { return Vec::new() };
    all.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "clip" || x == "new"))
        .filter_map(|p| Some((u64::from_str_radix(p.file_stem()?.to_str()?, 16).ok()?, p)))
        .collect()
}

/// Deletes these, trying again those something else has open for a moment (a
/// virus scan, a backup). How many are still there.
fn remove(mut paths: Vec<PathBuf>) -> usize {
    for wait in [0, 20, 60, 150] {
        if paths.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(wait));
        paths.retain(|p| std::fs::remove_file(p).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound));
    }
    paths.len()
}

fn not_deleted(left: usize) {
    if left > 0 {
        crate::log::warn(format!("clipboard: {left} files of copies couldn't be deleted"));
    }
}

/// Windows seals and opens at all now: what doesn't open then never will.
fn opens_its_own() -> bool {
    nightsky_win::protect::seal(MARK).and_then(|b| nightsky_win::protect::open(&b)).as_deref() == Some(MARK)
}

impl Disk {
    /// Does it; what [`Disk::Load`] read comes back. Only how many failed is
    /// said, never what they were.
    pub(super) fn run(self, folder: &Path) -> Option<Vec<Copy>> {
        match self {
            Disk::Load => {
                let (mut kept, mut half, mut bad, mut busy) = (Vec::new(), Vec::new(), Vec::new(), 0);
                for (id, path) in files(folder) {
                    if path.extension().is_some_and(|x| x == "new") {
                        // Project Night Sky ended while it wrote this: there's only half.
                        half.push(path);
                        continue;
                    }
                    match std::fs::read(&path) {
                        Ok(b) => match nightsky_win::protect::open(&b).and_then(|b| unpacked(id, &b)) {
                            Some(copy) => kept.push(copy),
                            None => bad.push(path),
                        },
                        // Something has it open: it's there the next time.
                        Err(_) => busy += 1,
                    }
                }
                crate::log::info(format!("clipboard: {} kept copies read, {} couldn't be", kept.len(), bad.len() + busy));
                // They'd stay for good: nothing shows them to delete. But only
                // if it's them, and not Windows that opens nothing now.
                if !bad.is_empty() && opens_its_own() {
                    half.append(&mut bad);
                }
                not_deleted(remove(half));
                return Some(kept);
            }
            Disk::Change { save, gone } => {
                let mut failed = 0;
                if !save.is_empty() && std::fs::create_dir_all(folder).is_err() {
                    failed = save.len();
                } else {
                    for c in save {
                        let (to, part) = (file(folder, c.id), file(folder, c.id).with_extension("new"));
                        // Whole or not at all: written beside it, then put in its place.
                        let ok = nightsky_win::protect::seal(&packed(&c)).is_some_and(|b| std::fs::write(&part, b).is_ok() && std::fs::rename(&part, &to).is_ok());
                        failed += usize::from(!ok);
                    }
                }
                if failed > 0 {
                    crate::log::warn(format!("clipboard: {failed} copies couldn't be kept on the disk"));
                }
                not_deleted(remove(gone.into_iter().map(|id| file(folder, id)).collect()));
            }
            Disk::Clear => {
                not_deleted(remove(files(folder).into_iter().map(|(_, path)| path).collect()));
                // Only if nothing else is in it.
                let _ = std::fs::remove_dir(folder);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits { items: 5, pictures: true };

    fn words(text: &str) -> Copy {
        Copy::new(Whole::Text { text: text.into(), html: None, rtf: None }, "made-up.exe".into())
    }

    fn picture(size: usize, seed: u8) -> Copy {
        Copy::new(Whole::Picture(vec![seed; size]), String::new())
    }

    fn texts(c: &Copies) -> Vec<String> {
        c.all().iter().map(|c| match &*c.whole { Whole::Text { text, .. } => text.clone(), Whole::Picture(p) => format!("picture {}", p[0]) }).collect()
    }

    #[test]
    fn the_newest_is_first_and_the_oldest_goes() {
        let mut c = Copies::default();
        for n in 1..=7 {
            c.add(words(&format!("words {n}")), LIMITS);
        }
        assert_eq!(texts(&c), ["words 7", "words 6", "words 5", "words 4", "words 3"]);
        // The same again moves up and is there once.
        let id = c.all()[3].id;
        let changed = c.add(words("words 4"), LIMITS);
        assert_eq!(texts(&c), ["words 4", "words 7", "words 6", "words 5", "words 3"]);
        assert_eq!((changed.save, changed.gone), (vec![id], vec![]), "it's the same file");
        // Used again, the same.
        let id = c.all()[2].id;
        c.used(id);
        assert_eq!(texts(&c)[0], "words 6");
        assert_eq!(c.used(1).save, [0; 0], "one that's gone does nothing");
    }

    #[test]
    fn a_pinned_one_stays_and_shows_first() {
        let mut c = Copies::default();
        c.add(words("an address"), LIMITS);
        let id = c.all()[0].id;
        c.pin(id, LIMITS).unwrap();
        for n in 1..=9 {
            c.add(words(&format!("words {n}")), LIMITS);
        }
        assert_eq!(c.all().len(), 6, "five, and the pinned one beside them");
        let first = c.shown().next().unwrap();
        assert!(first.pinned && first.id == id);
        // Delete all leaves it; by itself it can go.
        assert_eq!(c.clear().gone.len(), 5);
        assert_eq!(texts(&c), ["an address"]);
        assert_eq!(c.delete(id).gone, [id]);
        assert!(c.all().is_empty());
        assert_eq!(c.delete(id), Changed::default());
        // Copied again, a pinned one stays pinned.
        c.add(words("an address"), LIMITS);
        c.pin(c.all()[0].id, LIMITS).unwrap();
        c.add(words("an address"), LIMITS);
        assert!(c.all().len() == 1 && c.all()[0].pinned);
    }

    #[test]
    fn pins_leave_room_for_whats_new_and_have_a_cap_of_their_own() {
        let mut c = Copies::default();
        for n in 0..MOST_PINS {
            c.add(words(&format!("pin {n}")), LIMITS);
            c.pin(c.all()[0].id, LIMITS).unwrap();
        }
        c.add(words("new"), LIMITS);
        assert_eq!((texts(&c)[0].as_str(), c.all().len()), ("new", MOST_PINS + 1));
        // No room for one more, until one is unpinned.
        let new = c.all()[0].id;
        assert!(c.pin(new, LIMITS).is_none() && !c.get(new).unwrap().pinned);
        let old = c.shown().filter(|c| c.pinned).last().unwrap().id;
        assert_eq!(c.pin(old, LIMITS).unwrap(), Changed { save: vec![old], gone: vec![] });
        assert_eq!(c.all()[0].id, old, "the newest of the rest, not the one to go");
        assert!(c.pin(new, LIMITS).is_some());
        assert_eq!(c.pin(1, LIMITS), Some(Changed::default()), "one that's gone does nothing");
        // And by size.
        let mut c = Copies::default();
        for n in 0..3 {
            c.add(picture(6 * 1024 * 1024, n), LIMITS);
        }
        let ids: Vec<u64> = c.all().iter().map(|c| c.id).collect();
        let pins: Vec<bool> = ids.iter().map(|id| c.pin(*id, LIMITS).is_some()).collect();
        assert_eq!(pins, [true, true, false], "sixteen megabytes of them");
    }

    #[test]
    fn a_kept_copy_thats_copied_again_keeps_its_file_and_its_pin() {
        let mut kept = words("an address");
        kept.pinned = true;
        let (id, mut older) = (kept.id, words("an address"));
        older.at = kept.at - 60;
        let mut c = Copies::default();
        c.add(words("an address"), LIMITS);
        c.add(words("new"), LIMITS);
        let was = c.all()[1].id;
        let spare = older.id;
        let mut changed = c.load(vec![older, kept, words("only kept")], LIMITS);
        changed.gone.sort_unstable();
        let mut gone = vec![was, spare];
        gone.sort_unstable();
        assert_eq!((changed.save, changed.gone), (vec![id], gone), "one file of it, and no other left behind");
        assert_eq!(texts(&c), ["new", "an address", "only kept"]);
        assert!(c.get(id).is_some_and(|c| c.pinned));
    }

    #[test]
    fn a_file_thats_open_elsewhere_is_tried_again_and_counted() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = std::env::temp_dir().join(format!("nightsky-clips-test-{}", number()));
        std::fs::create_dir_all(&folder).unwrap();
        let (busy, free) = (folder.join("1.clip"), folder.join("2.clip"));
        std::fs::write(&busy, b"x").unwrap();
        std::fs::write(&free, b"x").unwrap();
        // Shared with nobody, as a scan may have it.
        let open = |p: &Path| std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
        let held = open(&busy);
        assert_eq!(remove(vec![busy.clone(), free.clone(), folder.join("3.clip")]), 1, "one that's gone already is no failure");
        assert!(busy.exists() && !free.exists());
        drop(held);
        let held = open(&busy);
        let lets_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            drop(held);
        });
        assert_eq!(remove(vec![busy.clone()]), 0);
        lets_go.join().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pictures_are_held_to_a_count_and_a_size() {
        let mut c = Copies::default();
        let many = Limits { items: 100, pictures: true };
        for n in 0..30 {
            c.add(picture(1000, n), many);
        }
        assert_eq!(c.all().len(), MOST_PICTURES);
        // Nine of four megabytes are too much: the oldest go.
        for n in 100..109 {
            c.add(picture(4 * 1024 * 1024, n), many);
        }
        let bytes: usize = c.all().iter().map(|c| c.whole.size()).sum();
        assert!(bytes <= MOST_PICTURE_BYTES, "{bytes}");
        assert_eq!(texts(&c)[0], "picture 108");
        // Words don't push a picture out, nor a picture words.
        c.add(words("words"), many);
        c.add(picture(10, 200), many);
        assert!(texts(&c).contains(&"words".to_string()));
        // Pictures off: they go, and none is taken.
        let none = Limits { pictures: false, ..many };
        c.limit(none);
        assert_eq!(texts(&c), ["words"]);
        assert_eq!(c.add(picture(10, 1), none).save, [0; 0]);
        assert_eq!(texts(&c), ["words"]);
        // Words have a size of their own.
        for n in 0..9 {
            c.add(words(&format!("{n}{}", "x".repeat(1024 * 1024))), many);
        }
        // Seven of them, and the few old words there's still room for.
        assert_eq!(c.all().len(), 8);
    }

    /// What the fullest list holds in memory, with a real screenshot's worth of
    /// made-up picture in each.
    #[test]
    #[ignore = "measures"]
    fn what_a_full_list_holds() {
        // SAFETY: COM for this test's thread, as the worker has.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mb = || super::super::channel::private_kb().unwrap() as f64 / 1024.0;
        let (w, h) = (3840u32, 2160u32);
        // Windows with words in them: flat parts, and parts that pack badly.
        let picture = |n: u32| {
            let mut x = n + 1;
            let pixels: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let (col, row) = (i % w, i / w);
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let v = if row / 24 % 2 == 0 && col % 1200 < 700 && x >> 30 == 0 { 40 } else { 230 - (n % 20 * 5) as u8 };
                    [v, v, v, 255]
                })
                .collect();
            nightsky_win::image::png_of(&pixels, w, h).unwrap()
        };
        let first = picture(99);
        println!("one 4K picture: {:.2} MB", first.len() as f64 / 1048576.0);
        let many = Limits { items: 50, pictures: true };
        let empty = mb();
        let mut c = Copies::default();
        for n in 0..30u32 {
            c.add(words(&format!("{n} {}", "made-up words ".repeat(20))), many);
        }
        println!("30 of words: {:.2} MB more", mb() - empty);
        for n in 0..20u32 {
            c.add(Copy::new(Whole::Picture(picture(n)), String::new()), many);
        }
        let held: usize = c.all().iter().map(|c| c.whole.size()).sum();
        println!("and 20 of 4K pictures: {:.2} MB more, {:.2} MB of copies in {}", mb() - empty, held as f64 / 1048576.0, c.all().len());
        c.forget();
        println!("forgotten: {:.2} MB more", mb() - empty);
    }

    #[test]
    fn a_row_says_its_words_on_one_line_and_how_long_ago() {
        assert_eq!(one_line("  two\r\n\tlines   here ", 40), "two lines here");
        assert_eq!(one_line(&"long ".repeat(10_000), 12), "long long lo");
        assert_eq!(one_line(&"x".repeat(100_000), 5), "xxxxx");
        assert_eq!(one_line("a\u{7}b", 9), "ab");
        assert_eq!([0, 59, 60, 3600, 7300, 90_000, 400_000].map(|s| ago(1_000_000 - s, 1_000_000)), ["now", "now", "1 min", "1 h", "2 h", "1 day", "4 days"]);
        assert_eq!(ago(10, 5), "now", "the clock went back");
    }

    #[test]
    fn whats_kept_on_the_disk_is_sealed_and_comes_back() {
        // SAFETY: COM for this test's thread, as the worker has.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let folder = std::env::temp_dir().join(format!("nightsky-clips-test-{}", number()));
        let mut c = Copies::default();
        c.add(Copy::new(Whole::Text { text: "made-up words worth keeping".into(), html: Some(b"<b>made-up</b>".to_vec()), rtf: None }, "made-up.exe".into()), LIMITS);
        c.add(Copy::new(Whole::Picture(nightsky_win::image::png_of(&[200; 4 * 60 * 40], 60, 40).unwrap()), String::new()), LIMITS);
        c.pin(c.all()[1].id, LIMITS).unwrap();
        Disk::Change { save: c.all().to_vec(), gone: vec![] }.run(&folder);
        for (_, path) in files(&folder) {
            let bytes = std::fs::read(path).unwrap();
            assert!(!bytes.windows(7).any(|w| w == b"made-up" || w == b"\x89PNG\r\n\x1a"), "nothing to read in it");
        }
        std::fs::write(folder.join("00000000000000aa.new"), b"half of one").unwrap();
        std::fs::write(folder.join("00000000000000ab.clip"), b"another user's").unwrap();
        std::fs::write(folder.join("yours.txt"), b"not Project Night Sky's").unwrap();
        let mut back = Copies::default();
        back.add(words("copied since"), LIMITS);
        back.load(Disk::Load.run(&folder).unwrap(), LIMITS);
        assert_eq!(back.all().len(), 3);
        let first = back.shown().next().unwrap();
        assert!(first.pinned && *first.whole == *c.all()[1].whole && first.from == "made-up.exe" && first.id == c.all()[1].id);
        let small = back.all().iter().find_map(|c| c.small.clone()).unwrap();
        assert_eq!((small.width, small.height), (60, 40));
        // One deleted goes from the disk; and everything, when it's turned off.
        Disk::Change { save: vec![], gone: vec![first.id] }.run(&folder);
        assert_eq!(files(&folder).len(), 1, "one kept; the half and the one that never opens are gone");
        Disk::Clear.run(&folder);
        assert!(files(&folder).is_empty());
        assert!(folder.join("yours.txt").exists(), "what isn't its own stays");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(Disk::Load.run(&folder).unwrap().is_empty());
    }

    #[test]
    fn a_file_cut_anywhere_is_refused() {
        let whole = packed(&words("made-up words"));
        assert!(unpacked(1, &whole).is_some());
        for n in 0..whole.len() {
            assert!(unpacked(1, &whole[..n]).is_none(), "{n}");
        }
    }
}
