//! What's in a folder: read, put in order, and narrowed by a filter. No
//! window and no drawing here.

use std::cmp::Ordering;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering as Order};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, GetLastError, HANDLE, LPARAM};
use windows::Win32::Globalization::{LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE, NORM_IGNOREWIDTH, SORT_DIGITSASNUMBERS};
use windows::Win32::Storage::FileSystem::{FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, WIN32_FIND_DATAW};
use windows::core::{HSTRING, PCWSTR};

const READONLY: u32 = 0x1;
const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const DIRECTORY: u32 = 0x10;
const OFFLINE: u32 = 0x1000;
const RECALL_ON_OPEN: u32 = 0x4_0000;
const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

/// A file or folder, as the folder it's in says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: Box<str>,
    pub size: u64,
    /// When it was last written to, in Windows' own count.
    pub time: u64,
    pub attributes: u32,
}

impl Entry {
    pub fn folder(&self) -> bool {
        self.attributes & DIRECTORY != 0
    }
    pub fn hidden(&self) -> bool {
        self.attributes & HIDDEN != 0
    }
    /// Its contents aren't on this PC: reading them would fetch them.
    pub fn online_only(&self) -> bool {
        self.attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
    }
    /// A folder that can have an icon of its own.
    pub fn dressed(&self) -> bool {
        self.folder() && self.attributes & (READONLY | SYSTEM) != 0
    }
    /// Its extension without the dot, in small letters; none for a folder.
    pub fn ext(&self) -> String {
        if self.folder() { String::new() } else { ext(&self.name).to_lowercase() }
    }
}

/// The part of a file's name after its last dot, or nothing.
pub fn ext(name: &str) -> &str {
    name.rfind('.').map_or("", |dot| &name[dot + 1..])
}

/// How much of a name F2 selects: all but the extension.
pub fn stem(name: &str, folder: bool) -> usize {
    match name.rfind('.') {
        Some(dot) if dot > 0 && !folder => dot,
        _ => name.len(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Name,
    Date,
    Kind,
    Size,
}

impl By {
    pub const ALL: [By; 4] = [By::Name, By::Date, By::Kind, By::Size];
    pub fn word(self) -> &'static str {
        match self {
            By::Name => "name",
            By::Date => "date",
            By::Kind => "type",
            By::Size => "size",
        }
    }
    pub fn read(word: &str) -> By {
        By::ALL.into_iter().find(|b| b.word() == word).unwrap_or_default()
    }
    /// Which way it goes when first asked for: the newest and the largest first.
    pub fn starts_down(self) -> bool {
        matches!(self, By::Date | By::Size)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sort {
    pub by: By,
    pub down: bool,
}

/// Why a folder can't be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Gone,
    Denied,
    /// Windows' number for anything else.
    Other(u32),
}

impl Trouble {
    fn from(code: u32) -> Trouble {
        match code {
            // Not there: the file, its path, the drive, the disk in it, the PC on the network.
            2 | 3 | 15 | 21 | 53 | 67 | 267 | 1112 | 1231 => Trouble::Gone,
            5 | 1314 => Trouble::Denied,
            other => Trouble::Other(other),
        }
    }
    pub fn words(self) -> String {
        match self {
            Trouble::Gone => "This folder isn't there any more".into(),
            Trouble::Denied => "You don't have permission to see this folder".into(),
            Trouble::Other(code) => windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code)).message().trim().to_string(),
        }
    }
}

/// `path` as the file functions take it, however long it is.
pub fn long(path: &Path) -> String {
    let s = path.to_string_lossy();
    if s.len() < 240 || s.starts_with(r"\\?\") {
        s.into_owned()
    } else if let Some(share) = s.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{share}")
    } else {
        format!(r"\\?\{s}")
    }
}

/// The first part of a slow folder shows after this long, and more after
/// twice as long each time.
const PART: Duration = Duration::from_millis(150);

/// Reads the folder: what's in it in order of name, folders first. A slow
/// one hands over what there is so far through `part`. None when `stop` was set.
pub fn read(path: &Path, hidden: bool, stop: &AtomicBool, mut part: impl FnMut(Vec<Entry>)) -> Option<Result<Vec<Entry>, Trouble>> {
    struct Find(HANDLE);
    impl Drop for Find {
        fn drop(&mut self) {
            // SAFETY: opened by us, closed once.
            let _ = unsafe { FindClose(self.0) };
        }
    }
    let mut pattern = long(path);
    if !pattern.ends_with('\\') {
        pattern.push('\\');
    }
    pattern.push('*');
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: fills our own struct; the handle is closed on drop.
    let find = match unsafe { FindFirstFileExW(&HSTRING::from(pattern), FindExInfoBasic, (&raw mut data).cast(), FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) } {
        Ok(h) => Find(h),
        // SAFETY: the last call's error.
        Err(_) => {
            let code = unsafe { GetLastError() };
            // An empty drive has not even "." in it.
            return Some(if code == ERROR_FILE_NOT_FOUND && path.parent().is_none() { Ok(Vec::new()) } else { Err(Trouble::from(code.0)) });
        }
    };
    let mut out = Vec::new();
    let (began, mut next) = (Instant::now(), PART);
    loop {
        let len = data.cFileName.iter().position(|c| *c == 0).unwrap_or(data.cFileName.len());
        let name = &data.cFileName[..len];
        // "." and "..", and what Windows itself keeps out of sight.
        let dots = matches!(name, [46] | [46, 46]);
        let secret = data.dwFileAttributes & (HIDDEN | SYSTEM) == HIDDEN | SYSTEM;
        if !dots && !secret && (hidden || data.dwFileAttributes & HIDDEN == 0) {
            out.push(Entry {
                name: String::from_utf16_lossy(name).into_boxed_str(),
                size: u64::from(data.nFileSizeHigh) << 32 | u64::from(data.nFileSizeLow),
                time: u64::from(data.ftLastWriteTime.dwHighDateTime) << 32 | u64::from(data.ftLastWriteTime.dwLowDateTime),
                attributes: data.dwFileAttributes,
            });
        }
        if out.len() % 256 == 0 {
            if stop.load(Order::Relaxed) {
                return None;
            }
            if began.elapsed() > next && !out.is_empty() {
                next = began.elapsed() * 2;
                part(by_name(out.clone()));
            }
        }
        // SAFETY: as above.
        if unsafe { FindNextFileW(find.0, &mut data) }.is_err() {
            // SAFETY: the last call's error.
            let code = unsafe { GetLastError() };
            if code != ERROR_NO_MORE_FILES {
                return Some(Err(Trouble::from(code.0)));
            }
            break;
        }
    }
    drop(find);
    if stop.load(Order::Relaxed) {
        return None;
    }
    Some(Ok(by_name(out)))
}

/// What a name is put in order by: letters as your language has them, and
/// "2" before "10", as in Explorer.
fn key(name: &str, units: &mut Vec<u16>, out: &mut Vec<u8>) {
    units.clear();
    units.extend(name.encode_utf16());
    out.clear();
    if units.is_empty() {
        return;
    }
    let flags = LCMAP_SORTKEY | NORM_IGNORECASE.0 | NORM_IGNOREWIDTH.0 | SORT_DIGITSASNUMBERS.0;
    // For a sort key Windows takes the length for bytes, so it fills half of
    // this at most: still twice what the longest name needs.
    let mut room = [0u16; 2048];
    // SAFETY: both slices outlive the call; no name means your own language.
    let n = unsafe { LCMapStringEx(PCWSTR::null(), flags, units, Some(&mut room), None, None, LPARAM(0)) };
    if n > 0 {
        // SAFETY: that many bytes were written.
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(room.as_ptr().cast::<u8>(), n as usize) });
    } else {
        out.extend_from_slice(name.to_lowercase().as_bytes());
    }
}

/// In order of name, folders first.
fn by_name(list: Vec<Entry>) -> Vec<Entry> {
    let threads = if list.len() < 2000 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) };
    let chunk = list.len().div_ceil(threads).max(1);
    let keyed = |list: &[Entry]| {
        let (mut units, mut k) = (Vec::new(), Vec::new());
        list.iter()
            .map(|e| {
                key(&e.name, &mut units, &mut k);
                k.clone().into_boxed_slice()
            })
            .collect::<Vec<_>>()
    };
    let keys: Vec<Box<[u8]>> = if threads == 1 {
        keyed(&list)
    } else {
        std::thread::scope(|s| {
            let parts: Vec<_> = list.chunks(chunk).map(|c| s.spawn(move || keyed(c))).collect();
            parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
        })
    };
    let mut both: Vec<(Box<[u8]>, Entry)> = keys.into_iter().zip(list).collect();
    both.sort_unstable_by(|a, b| b.1.folder().cmp(&a.1.folder()).then_with(|| a.0.cmp(&b.0)).then_with(|| a.1.name.cmp(&b.1.name)));
    both.into_iter().map(|(_, e)| e).collect()
}

/// Which entries show, in order: `list` is in order of name. `kind` says
/// what a file's extension is called.
pub fn arrange(list: &[Entry], sort: Sort, filter: &str, kind: &dyn Fn(&str) -> String) -> Vec<u32> {
    let mut out: Vec<u32> = match Filter::new(filter) {
        Some(f) => (0..list.len() as u32).filter(|i| f.takes(&list[*i as usize].name)).collect(),
        None => (0..list.len() as u32).collect(),
    };
    let folders = out.partition_point(|i| list[*i as usize].folder());
    let at = |i: &u32| &list[*i as usize];
    // Stable, so that what's alike stays in order of name.
    let down = |o: Ordering| if sort.down { o.reverse() } else { o };
    match sort.by {
        By::Name if sort.down => {
            out[..folders].reverse();
            out[folders..].reverse();
        }
        By::Name => {}
        By::Date => {
            let (a, b) = out.split_at_mut(folders);
            for part in [a, b] {
                part.sort_by(|x, y| down(at(x).time.cmp(&at(y).time)));
            }
        }
        // Folders have neither: theirs stay in order of name.
        By::Size => out[folders..].sort_by(|x, y| down(at(x).size.cmp(&at(y).size))),
        By::Kind => {
            let mut names = std::collections::HashMap::new();
            let mut ranks: Vec<(u32, u32)> = Vec::with_capacity(out.len() - folders);
            let mut words: Vec<String> = Vec::new();
            for i in &out[folders..] {
                let e = at(i).ext();
                let n = *names.entry(e).or_insert_with_key(|e| {
                    words.push(kind(e).to_lowercase());
                    words.len() as u32 - 1
                });
                ranks.push((n, *i));
            }
            ranks.sort_by(|x, y| down(words[x.0 as usize].cmp(&words[y.0 as usize])));
            for (to, (_, i)) in out[folders..].iter_mut().zip(ranks) {
                *to = i;
            }
        }
    }
    out
}

/// What's typed in the filter: every word of it is somewhere in the name.
struct Filter(Vec<String>);

impl Filter {
    fn new(text: &str) -> Option<Filter> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        (!words.is_empty()).then_some(Filter(words))
    }
    fn takes(&self, name: &str) -> bool {
        if name.is_ascii() {
            return self.0.iter().all(|w| within(name.as_bytes(), w.as_bytes()));
        }
        let name = name.to_lowercase();
        self.0.iter().all(|w| name.contains(w.as_str()))
    }
}

/// Whether `word`, in small letters, is in `name`, in any.
fn within(name: &[u8], word: &[u8]) -> bool {
    name.len() >= word.len() && name.windows(word.len()).any(|w| w.eq_ignore_ascii_case(word))
}

/// The next entry shown whose name starts with what was typed, from place
/// `from` on and round the end.
pub fn jump(list: &[Entry], shown: &[u32], from: usize, typed: &str) -> Option<usize> {
    let typed = typed.to_lowercase();
    if typed.is_empty() || shown.is_empty() {
        return None;
    }
    let starts = |at: usize| {
        let name = &list[shown[at] as usize].name;
        let mut letters = name.chars().flat_map(char::to_lowercase);
        typed.chars().all(|c| letters.next() == Some(c))
    };
    (0..shown.len()).map(|k| (from + k) % shown.len()).find(|at| starts(*at))
}

/// A size as Explorer's columns don't say it: in the unit that suits it.
pub fn size_words(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut n = bytes as f64 / 1024.0;
    let mut unit = 0;
    while n >= 999.5 && unit < UNITS.len() - 1 {
        n /= 1024.0;
        unit += 1;
    }
    if n < 9.95 { format!("{n:.1} {}", UNITS[unit]) } else { format!("{n:.0} {}", UNITS[unit]) }
}

/// 1234567 as "1,234,567".
pub fn count_words(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn entry(name: &str, size: u64, time: u64) -> Entry {
        Entry { name: name.into(), size, time, attributes: if name.ends_with('/') { DIRECTORY } else { 0x20 } }
    }

    fn names(list: &[Entry], shown: &[u32]) -> Vec<String> {
        shown.iter().map(|i| list[*i as usize].name.to_string()).collect()
    }

    fn list() -> Vec<Entry> {
        by_name(vec![entry("file 10.txt", 5, 9), entry("File 2.txt", 900, 1), entry("zoo/", 0, 3), entry("a.png", 70, 5), entry("Apples/", 0, 8), entry("b.PNG", 70, 6), entry("élan.txt", 1, 2)])
    }

    #[test]
    fn names_go_as_in_explorer() {
        let l = list();
        let all = arrange(&l, Sort::default(), "", &|e| e.into());
        assert_eq!(names(&l, &all), ["Apples/", "zoo/", "a.png", "b.PNG", "élan.txt", "File 2.txt", "file 10.txt"]);
        let down = arrange(&l, Sort { by: By::Name, down: true }, "", &|e| e.into());
        assert_eq!(names(&l, &down)[..3], ["zoo/", "Apples/", "file 10.txt"]);
    }

    /// Times, from `cargo test --release`.
    #[test]
    #[ignore = "makes a hundred thousand files and times them"]
    fn how_quick_the_list_is() {
        use std::time::Instant;
        let b = crate::testbox::Box::new("times");
        for n in [1_000usize, 10_000, 100_000] {
            let dir = b.folder(&n.to_string());
            for i in 0..n {
                std::fs::write(dir.join(format!("file {:06}.{}", i * 7919 % n, ["txt", "png", "pdf"][i % 3])), vec![b'x'; i % 50]).unwrap();
            }
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            let (began, mut first) = (Instant::now(), None);
            let l = read(&dir, false, &AtomicBool::new(false), |_| {
                first.get_or_insert(ms(began));
            }).unwrap().ok().unwrap();
            println!("{n}: read and in order {:.1} ms, first part {first:?}", ms(began));
            assert_eq!(l.len(), n);
            for (by, down, filter) in [(By::Name, true, ""), (By::Date, true, ""), (By::Size, true, ""), (By::Kind, false, ""), (By::Name, false, "7"), (By::Size, true, "file 00 t")] {
                let t = Instant::now();
                let shown = arrange(&l, Sort { by, down }, filter, &|e| e.into()).len();
                println!("  by {} filter \"{filter}\": {:.2} ms, {shown} shown", by.word(), ms(t));
            }
        }
    }

    #[test]
    fn each_column_sorts_with_names_among_equals() {
        let l = list();
        let by = |by, down| names(&l, &arrange(&l, Sort { by, down }, "", &|e| if e == "txt" { "A text".into() } else { "Picture".into() }));
        assert_eq!(by(By::Size, true), ["Apples/", "zoo/", "File 2.txt", "a.png", "b.PNG", "file 10.txt", "élan.txt"]);
        assert_eq!(by(By::Date, false), ["zoo/", "Apples/", "File 2.txt", "élan.txt", "a.png", "b.PNG", "file 10.txt"]);
        assert_eq!(by(By::Kind, false), ["Apples/", "zoo/", "élan.txt", "File 2.txt", "file 10.txt", "a.png", "b.PNG"]);
    }

    #[test]
    fn a_filter_wants_every_word_whatever_its_case() {
        let l = list();
        let f = |t: &str| names(&l, &arrange(&l, Sort::default(), t, &|e| e.into()));
        assert_eq!(f("FILE"), ["File 2.txt", "file 10.txt"]);
        assert_eq!(f("txt 1"), ["file 10.txt"]);
        assert_eq!(f("ÉL"), ["élan.txt"]);
        assert_eq!(f("  "), f(""));
        assert!(f("nothing like it").is_empty());
    }

    #[test]
    fn typing_jumps_and_goes_round() {
        let l = list();
        let all = arrange(&l, Sort::default(), "", &|e| e.into());
        assert_eq!(jump(&l, &all, 0, "f"), Some(5));
        assert_eq!(jump(&l, &all, 6, "f"), Some(6));
        assert_eq!(jump(&l, &all, 6, "a"), Some(0));
        assert_eq!(jump(&l, &all, 0, "ÉL"), Some(4));
        assert_eq!(jump(&l, &all, 0, "q"), None);
    }

    #[test]
    fn sizes_and_counts_read_well() {
        assert_eq!([0, 999, 1000, 1536, 10_300, 5 << 20, 1023 << 20, 3 << 40].map(size_words), ["0 B", "999 B", "1.0 KB", "1.5 KB", "10 KB", "5.0 MB", "1.0 GB", "3.0 TB"]);
        assert_eq!([0, 999, 1000, 1_234_567].map(count_words), ["0", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn f2_takes_the_name_without_its_ending() {
        assert_eq!(stem("photo.final.jpg", false), 11);
        assert_eq!(stem("a.folder", true), 8);
        assert_eq!(stem(".gitignore", false), 10);
        assert_eq!(stem("plain", false), 5);
    }

    #[test]
    fn long_paths_are_told_apart() {
        let deep = format!(r"C:\{}", "a\\".repeat(200));
        assert!(long(Path::new(&deep)).starts_with(r"\\?\C:\a"));
        let share = format!(r"\\pc\share\{}", "a\\".repeat(200));
        assert!(long(Path::new(&share)).starts_with(r"\\?\UNC\pc\share\a"));
        assert_eq!(long(Path::new(r"C:\a")), r"C:\a");
    }

    #[test]
    fn a_folder_is_read_whole_and_hidden_files_only_when_asked() {
        let b = crate::testbox::Box::new("read");
        for n in ["b.txt", "a.txt", "hid.txt"] {
            b.file(n, b"12345");
        }
        b.folder("in it");
        b.hide("hid.txt");
        let go = |hidden| read(&b.dir, hidden, &AtomicBool::new(false), |_| {}).unwrap().unwrap().iter().map(|e| (e.name.to_string(), e.size)).collect::<Vec<_>>();
        assert_eq!(go(false), [("in it".to_string(), 0), ("a.txt".into(), 5), ("b.txt".into(), 5)]);
        assert_eq!(go(true).len(), 4);
        assert_eq!(read(&b.dir.join("nope"), false, &AtomicBool::new(false), |_| {}), Some(Err(Trouble::Gone)));
        assert_eq!(read(&b.dir, false, &AtomicBool::new(true), |_| {}), None);
    }
}
