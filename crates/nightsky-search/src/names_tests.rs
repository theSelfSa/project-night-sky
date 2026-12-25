use super::*;

fn find<B: AsRef<[u8]> + Sync>(n: &Names<B>, text: &str) -> Vec<String> {
    n.find(text, 10, 2, &AtomicBool::new(false)).into_iter().map(|f| f.path).collect()
}

/// Two drives with a home, a program's folder and some other things.
fn small() -> Names<Vec<u8>> {
    let mut b = Builder::new();
    let c = b.root("C:\\");
    let e = b.root("E:\\");
    let users = b.add(c, "Users", true);
    let me = b.add(users, "me", true);
    b.place(me, Place::Yours);
    let docs = b.add(me, "Documents", true);
    b.add(docs, "Budget 2026.xlsx", false);
    b.add(docs, "Café menu.pdf", false);
    b.add(docs, "report.docx", false);
    b.add(docs, "meeting-notes.md", false);
    let programs = b.add(c, "Program Files", true);
    b.place(programs, Place::Programs);
    let app = b.add(programs, "Reporter", true);
    b.add(app, "report.dll", false);
    let work = b.add(e, "Work", true);
    b.add(work, "report.txt", false);
    b.add(work, "İstanbul.txt", false);
    b.add(work, "東京の写真.jpg", false);
    b.add(work, "MyCoolProject", true);
    b.add(e, "pagefile.old", false);
    Names::open(b.finish(b"meta here")).expect("a snapshot it made itself")
}

#[test]
fn a_snapshot_gives_back_every_path() {
    let n = small();
    assert_eq!(n.meta(), b"meta here");
    assert_eq!(n.len(), 16);
    for path in ["C:\\Users\\me\\Documents\\Budget 2026.xlsx", "E:\\Work\\東京の写真.jpg", "C:\\", "E:\\Work\\MyCoolProject", "C:\\Program Files\\Reporter\\report.dll"] {
        let at = n.resolve(path).unwrap_or_else(|| panic!("{path} is there"));
        assert_eq!(n.path(at), path);
    }
    assert_eq!(n.resolve("c:\\users\\ME\\documents\\REPORT.docx").map(|a| n.path(a)).as_deref(), Some("C:\\Users\\me\\Documents\\report.docx"), "any case");
    assert_eq!(n.resolve("C:\\Users\\you"), None);
    assert_eq!(n.resolve("D:\\"), None);
    let root = n.resolve("E:").expect("a drive with no slash");
    assert_eq!(n.inside(root).len(), 2);
}

#[test]
fn finds_by_word_start_capital_and_inside() {
    let n = small();
    assert_eq!(find(&n, "budget"), ["C:\\Users\\me\\Documents\\Budget 2026.xlsx"]);
    assert_eq!(find(&n, "2026 bud"), ["C:\\Users\\me\\Documents\\Budget 2026.xlsx"], "words in any order");
    assert_eq!(find(&n, "budget.xlsx"), ["C:\\Users\\me\\Documents\\Budget 2026.xlsx"], "an extension is a word too");
    assert_eq!(find(&n, "notes"), ["C:\\Users\\me\\Documents\\meeting-notes.md"]);
    assert_eq!(find(&n, "cool proj"), ["E:\\Work\\MyCoolProject"], "a capital starts a word");
    assert_eq!(find(&n, "gefil"), ["E:\\pagefile.old"], "three letters and up match inside a word");
    assert!(find(&n, "ge").is_empty(), "two letters only at the start of one");
    assert!(find(&n, "p").is_empty(), "one letter is too little");
    assert!(find(&n, "  . ").is_empty());
    assert!(find(&n, "budget nothing").is_empty(), "every word must match");
}

#[test]
fn accents_and_other_scripts() {
    let n = small();
    assert_eq!(find(&n, "cafe"), ["C:\\Users\\me\\Documents\\Café menu.pdf"]);
    assert_eq!(find(&n, "Café"), ["C:\\Users\\me\\Documents\\Café menu.pdf"]);
    assert_eq!(find(&n, "東京"), ["E:\\Work\\東京の写真.jpg"]);
    assert_eq!(find(&n, "istanbul"), ["E:\\Work\\İstanbul.txt"], "the dotted capital");
}

#[test]
fn yours_first_then_others_then_programs() {
    let n = small();
    // Exact ones by place; "Reporter" only starts with it, so it's after.
    assert_eq!(find(&n, "report"), ["C:\\Users\\me\\Documents\\report.docx", "E:\\Work\\report.txt", "C:\\Program Files\\Reporter\\report.dll", "C:\\Program Files\\Reporter"]);
}

#[test]
fn only_the_best_few_are_kept() {
    let mut b = Builder::new();
    let c = b.root("C:\\");
    for i in 0..500 {
        let d = b.add(c, &format!("d{i}"), true);
        for j in 0..20 {
            b.add(d, &format!("note {i} {j}.txt"), false);
        }
    }
    b.add(c, "note", false);
    let n = Names::open(b.finish(b"")).unwrap();
    let found = n.find("note", 5, 4, &AtomicBool::new(false));
    assert_eq!(found.len(), 5);
    assert_eq!(found[0].path, "C:\\note");
    assert!(found.windows(2).all(|w| w[0].score >= w[1].score));
    assert_eq!(found, n.find("note", 5, 1, &AtomicBool::new(false)), "however many threads");
    assert!(n.find("note", 5, 2, &AtomicBool::new(true)).is_empty(), "stopped");
}

#[test]
fn a_folder_listed_again_shows_what_came_and_went() {
    let mut n = small();
    let docs = n.resolve("C:\\Users\\me\\Documents").unwrap();
    let list = |l: &[(&str, bool)]| l.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>();
    // The budget went, a letter and a folder came, the rest stayed.
    let came = n.relist(docs, &list(&[("Café menu.pdf", false), ("report.docx", false), ("meeting-notes.md", false), ("letter.txt", false), ("Trip", true)]));
    assert_eq!(came.len(), 1);
    assert!(find(&n, "budget").is_empty());
    assert_eq!(find(&n, "letter"), ["C:\\Users\\me\\Documents\\letter.txt"]);
    // What's in the new folder comes the same way.
    assert!(n.relist(came[0], &list(&[("Tickets.pdf", false)])).is_empty());
    assert_eq!(find(&n, "tickets"), ["C:\\Users\\me\\Documents\\Trip\\Tickets.pdf"]);
    assert_eq!(n.resolve("C:\\Users\\me\\Documents\\trip\\tickets.pdf").map(|a| n.path(a)).as_deref(), Some("C:\\Users\\me\\Documents\\Trip\\Tickets.pdf"));
    // Listed the same again, nothing changes.
    let before = n.changes();
    n.relist(came[0], &list(&[("Tickets.pdf", false)]));
    assert_eq!(n.changes(), before);
    // A folder that goes takes everything in it, old and new.
    let me = n.resolve("C:\\Users\\me").unwrap();
    n.relist(me, &[]);
    assert!(find(&n, "tickets").is_empty() && find(&n, "letter").is_empty() && find(&n, "cafe").is_empty());
    assert_eq!(find(&n, "report").len(), 3, "the others stay");
}

#[test]
fn the_next_snapshot_holds_the_changes() {
    let mut n = small();
    let work = n.resolve("E:\\Work").unwrap();
    let came = n.relist(work, &[("New".to_string(), true), ("report.txt".to_string(), false)]);
    n.relist(came[0], &[("plan.md".to_string(), false)]);
    let mut b = Builder::new();
    n.copy_into(&mut b, |_| false);
    let m = Names::open(b.finish(b"2")).unwrap();
    assert_eq!(m.changes(), 0);
    assert_eq!(find(&m, "plan"), ["E:\\Work\\New\\plan.md"]);
    assert!(find(&m, "istanbul").is_empty());
    assert_eq!(find(&m, "report"), find(&n, "report"), "places are kept too");
    // A drive that's walked again is left out.
    let mut b = Builder::new();
    n.copy_into(&mut b, |r| r == "E:\\");
    let m = Names::open(b.finish(b"")).unwrap();
    assert!(find(&m, "plan").is_empty());
    assert_eq!(find(&m, "budget").len(), 1);
}

#[test]
fn a_spoilt_file_is_refused_or_harmless() {
    let mut b = Builder::new();
    let c = b.root("C:\\");
    let d = b.add(c, "one", true);
    b.add(d, "two.txt", false);
    let good = b.finish(b"m");
    assert!(Names::open(&good[..good.len() - 1]).is_none(), "cut short");
    assert!(Names::open(&b""[..]).is_none());
    assert!(Names::open(&b"not an index at all, only some text"[..]).is_none());
    // Every byte changed in turn: nothing may end the program.
    for i in 8..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0xFF;
        if let Some(n) = Names::open(bad) {
            let _ = find(&n, "two");
            let _ = n.resolve("C:\\one\\two.txt");
            let mut again = Builder::new();
            if n.parts.folders < 10 && n.parts.entries < 10 {
                n.copy_into(&mut again, |_| false);
            }
        }
    }
}

#[test]
fn an_empty_index_finds_nothing() {
    let n = Names::open(Builder::new().finish(b"")).unwrap();
    assert!(n.is_empty());
    assert!(find(&n, "anything").is_empty());
}

/// As many entries as a full PC has, with made-up names: how long a key takes.
#[test]
#[ignore = "measures speed on four million made-up entries"]
fn four_million_entries_answer_in_time() {
    let words = ["report", "budget", "photo", "scan", "draft", "index", "main", "config", "music", "video", "backup", "notes", "holiday", "invoice", "letter", "model"];
    let mut x = 88172645463325252u64;
    let mut rand = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let t = std::time::Instant::now();
    let mut b = Builder::new();
    let mut folders = vec![b.root("C:\\")];
    while b.len() < 4_000_000 {
        let parent = folders[rand(folders.len())];
        if rand(8) == 0 {
            let f = b.add(parent, &format!("{} {}", words[rand(16)], rand(60_000)), true);
            folders.push(f);
        } else {
            let name = if rand(3) == 0 { format!("{}_{}_{}.txt", words[rand(16)], words[rand(16)], rand(1_000_000)) } else { format!("{}{}.dat", words[rand(16)], rand(2000)) };
            b.add(parent, &name, false);
        }
    }
    println!("added in {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let bytes = b.finish(b"");
    println!("snapshot of {:.1} MB in {:?}", bytes.len() as f64 / 1e6, t.elapsed());
    let n = Names::open(bytes).unwrap();
    let stop = AtomicBool::new(false);
    let mut worst = std::time::Duration::ZERO;
    for q in ["re", "rep", "report", "report budget", "zzzz", "holiday 12", "dat", "e", "photo_scan_99"] {
        let t = std::time::Instant::now();
        let found = n.find(q, 40, 8, &stop);
        let took = t.elapsed();
        worst = worst.max(took);
        println!("{q:?}: {} in {took:?}", found.len());
    }
    assert!(worst < std::time::Duration::from_millis(30), "{worst:?}");
}
