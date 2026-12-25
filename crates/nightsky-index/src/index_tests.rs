use super::*;
use std::time::Instant;

/// A folder of our own that stands for a drive: its drive's real journal,
/// and nothing of yours.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("nightsky-index-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("drive")).unwrap();
        // As Windows writes it, so the journal's paths are the same.
        let dir = PathBuf::from(dir.canonicalize().unwrap().display().to_string().trim_start_matches("\\\\?\\"));
        Scratch { dir }
    }
    fn root(&self) -> String {
        format!("{}\\", self.dir.join("drive").display())
    }
    fn put(&self, path: &str) {
        let p = self.dir.join("drive").join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }
    fn at(&self, path: &str) -> PathBuf {
        self.dir.join("drive").join(path)
    }
    fn index(&self, off: &[String]) -> Index {
        Index::open(self.dir.join("data"), Rules::new(off, "C:\\Windows", "C:\\nobody", &[]))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn find(i: &Index, s: &Scratch, text: &str) -> Vec<String> {
    i.find(text, 20, &AtomicBool::new(false)).into_iter().map(|f| f.path.strip_prefix(&s.root()).expect("in our folder").to_string()).collect()
}

#[test]
fn walks_catches_up_and_starts_again_from_its_file() {
    let s = Scratch::new("life");
    s.put("Letters\\to the bank.txt");
    s.put("Letters\\to the school.txt");
    s.put("node_modules\\thing\\bank.js");
    s.put("Old\\bank 2019.txt");
    let drives = vec![(s.root(), 1)];
    let i = s.index(&[]);
    assert_eq!(i.len(), None);
    assert!(find(&i, &s, "bank").is_empty());
    assert_eq!(i.freshen(&drives).walked, 1);
    assert_eq!(find(&i, &s, "bank"), ["Old\\bank 2019.txt", "Letters\\to the bank.txt"]);
    assert_eq!(i.len(), Some(5));

    // Files and a folder of files come, one goes, one is renamed, and a
    // folder is renamed with everything in it.
    s.put("New\\Deeper\\bank holiday.txt");
    std::fs::remove_file(s.at("Letters\\to the bank.txt")).unwrap();
    std::fs::rename(s.at("Letters\\to the school.txt"), s.at("Letters\\to the bank again.txt")).unwrap();
    std::fs::rename(s.at("Old"), s.at("Older")).unwrap();
    let did = i.freshen(&drives);
    assert_eq!(did.walked, 0, "caught up, not walked");
    let now = ["Older\\bank 2019.txt", "New\\Deeper\\bank holiday.txt", "Letters\\to the bank again.txt"];
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    assert_eq!(sorted(find(&i, &s, "bank")), sorted(now.map(String::from).to_vec()));

    // Started again, from the file: the same once it has caught up.
    drop(i);
    let i = s.index(&[]);
    assert!(i.len().is_some(), "the file was kept");
    assert_eq!(i.freshen(&drives).walked, 0);
    assert_eq!(sorted(find(&i, &s, "bank")), sorted(now.map(String::from).to_vec()));
    // A drive that's gone shows nothing, and is still there when it's back.
    i.freshen(&[]);
    assert!(find(&i, &s, "bank").is_empty());
    assert_eq!(i.freshen(&drives).walked, 0);
    assert_eq!(find(&i, &s, "bank").len(), 3);
    // Another disk under the same letter is walked.
    assert_eq!(i.freshen(&[(s.root(), 2)]).walked, 1);
}

#[test]
fn a_folder_left_out_goes_at_once_and_is_never_walked() {
    let s = Scratch::new("off");
    s.put("Games\\save one.dat");
    s.put("Work\\save two.dat");
    let drives = vec![(s.root(), 1)];
    let i = s.index(&[]);
    i.freshen(&drives);
    assert_eq!(find(&i, &s, "save").len(), 2);
    i.set_rules(Rules::new(&[s.at("Games").display().to_string()], "C:\\Windows", "C:\\nobody", &[]));
    assert_eq!(find(&i, &s, "save"), ["Work\\save two.dat"], "before it's walked again");
    assert_eq!(i.freshen(&drives).walked, 1, "other rules, another index");
    assert_eq!(find(&i, &s, "save"), ["Work\\save two.dat"]);
    assert_eq!(i.len(), Some(2));
}

#[test]
fn a_spoilt_file_is_walked_again() {
    let s = Scratch::new("spoilt");
    s.put("a file.txt");
    let drives = vec![(s.root(), 1)];
    s.index(&[]).freshen(&drives);
    for n in 0..2 {
        let f = file(&s.dir.join("data"), n);
        if f.exists() {
            std::fs::write(&f, b"CHKNAME1 but no more than that").unwrap();
        }
    }
    let i = s.index(&[]);
    assert_eq!(i.len(), None);
    assert_eq!(i.freshen(&drives).walked, 1);
    assert_eq!(find(&i, &s, "file"), ["a file.txt"]);
}

/// On this PC's own drives, into a scratch folder that's removed after:
/// counts and times only, never a name. Run with `--ignored --nocapture`.
#[test]
#[ignore = "walks the real drives: counts and times only"]
fn real_drives_in_numbers() {
    let dir = std::env::temp_dir().join(format!("nightsky-index-real-{}", std::process::id()));
    let drives = disk::drives();
    let i = Index::open(dir.clone(), Rules::here(&[]));
    let t = Instant::now();
    let did = i.freshen(&drives);
    println!("walked {} drives in {:.1} s: {} files and folders", did.walked, t.elapsed().as_secs_f64(), i.len().unwrap_or(0));
    let size: u64 = std::fs::read_dir(&dir).unwrap().flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
    println!("the file is {:.1} MB", size as f64 / 1e6);
    let t = Instant::now();
    let did = i.freshen(&drives);
    println!("caught up right after: {:?}, {} folders", t.elapsed(), did.folders);
    drop(i);
    let t = Instant::now();
    let i = Index::open(dir.clone(), Rules::here(&[]));
    println!("opened from the file in {:?}", t.elapsed());
    let mut times = Vec::new();
    for q in ["re", "rep", "repo", "report", "readme", "in", "index", "config json", "photo 20", "zzqx", "s", "main rs"] {
        let t = Instant::now();
        let n = i.find(q, 40, &AtomicBool::new(false)).len();
        times.push((t.elapsed(), n));
    }
    for (k, (t, n)) in times.iter().enumerate() {
        println!("query {}: {n} found in {:.1} ms", k + 1, t.as_secs_f64() * 1000.0);
    }
    drop(i);
    let _ = std::fs::remove_dir_all(&dir);
}
