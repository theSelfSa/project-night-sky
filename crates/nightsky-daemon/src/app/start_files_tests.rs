use super::*;

const NOW: u64 = 1_796_000_000;
const HOME: &str = "C:\\Users\\me";

fn other(kind: Kind, title: &str) -> Hit {
    Hit { kind, title: title.into(), subtitle: String::new(), target: format!("x:{title}"), quality: None, act: Act::Entry(0) }
}

fn others(n: usize, web: bool) -> Vec<Hit> {
    let mut v: Vec<Hit> = (0..n).map(|i| other(Kind::App, &format!("App {i}"))).collect();
    if web {
        v.push(other(Kind::Web, "Search the web"));
    }
    v
}

fn file(path: &str) -> Hit {
    hit(path, false, format!("{FILE}{path}"), HOME)
}

fn titles(v: &[Hit]) -> Vec<&str> {
    v.iter().map(|h| h.title.as_str()).collect()
}

#[test]
fn files_come_under_the_rest_and_over_the_web() {
    let files: Vec<Hit> = (0..6).map(|i| file(&format!("E:\\f{i}.txt"))).collect();
    assert_eq!(titles(&joined(&others(1, true), &files)), ["App 0", "f0.txt", "f1.txt", "f2.txt", "f3.txt", "f4.txt", "f5.txt", "Search the web"]);
    // Full of others: files keep three rows.
    assert_eq!(titles(&joined(&others(7, true), &files)), ["App 0", "App 1", "App 2", "App 3", "f0.txt", "f1.txt", "f2.txt", "Search the web"]);
    assert_eq!(titles(&joined(&others(7, true), &files[..1])).len(), ROWS);
    // No files: as it was.
    assert_eq!(joined(&others(7, true), &[]), others(7, true));
    assert_eq!(joined(&others(8, false), &[]), others(8, false));
    assert_eq!(joined(&[], &files).len(), 6);
    // A recent file that's found on the drive too shows once.
    let recent = vec![file("E:\\F0.txt")];
    assert_eq!(titles(&joined(&recent, &files[..2])), ["F0.txt", "f1.txt"]);
}

#[test]
fn what_you_open_comes_first_among_equals() {
    let on = |path: &str, score: u32| OnDisk { path: path.into(), folder: false, score };
    let mut uses = Uses::new();
    uses.record("file:E:\\b\\plan.md", NOW);
    uses.record("file:E:\\c\\my plan.md", NOW);
    let found = vec![on("E:\\a\\plan.md", 3 << 16 | 90), on("E:\\b\\plan.md", 3 << 16 | 80), on("E:\\c\\my plan.md", 2 << 16 | 99)];
    let got = hits(found, &uses, NOW, HOME);
    assert_eq!(got.iter().map(|h| h.target.as_str()).collect::<Vec<_>>(), ["file:E:\\b\\plan.md", "file:E:\\a\\plan.md", "file:E:\\c\\my plan.md"]);
    assert_eq!(got[0].subtitle, "E:\\b");
    assert_eq!(got[0].act, Act::Entry(usize::MAX));
}

#[test]
fn files_showing_stay_while_they_still_match() {
    let (tell, asked) = channel();
    let mut f = Files { tell: Some(tell), ..Files::default() };
    f.ask("pl", others(1, true));
    f.shown = vec![file("E:\\plan.md"), file("E:\\place.md")];
    assert_eq!(titles(&f.ask("pla", others(1, true))), ["App 0", "plan.md", "place.md", "Search the web"]);
    assert_eq!(titles(&f.ask("plan", others(1, true))), ["App 0", "plan.md", "Search the web"]);
    assert!(f.ask("", others(2, false)).len() == 2, "nothing typed, no files");
    let ids: Vec<u64> = asked.try_iter().map(|a| if let Ask::Find(id, _) = a { id } else { 0 }).collect();
    assert_eq!(ids, [1, 2, 3], "each line asked once, and the empty one not at all");
    // Off, there are no files.
    let mut f = Files::default();
    assert_eq!(f.ask("plan", others(2, true)), others(2, true));
}

#[test]
fn a_typed_folder_is_listed() {
    let dir = std::env::temp_dir().join(format!("nightsky-start-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Letters")).unwrap();
    std::fs::create_dir_all(dir.join("Archive")).unwrap();
    std::fs::write(dir.join("a list.txt"), b"x").unwrap();
    let at = format!("{}\\", dir.display());
    let all = listed(&at, "");
    assert_eq!(titles(&all)[1..], ["Archive", "Letters", "a list.txt"]);
    assert_eq!((all[0].subtitle.as_str(), all[0].target.as_str()), ("This folder", format!("folder:{at}").as_str()));
    assert_eq!(all[2].target, format!("folder:{at}Letters"));
    assert_eq!(titles(&listed(&at, "L")), ["Letters", "a list.txt"], "what starts with it, then what has it in");
    assert!(listed(&at, "zz").is_empty());
    assert!(listed("Q:\\nothing\\here\\", "").is_empty());
    let seen = opened(&[format!("file:{at}a list.txt"), format!("folder:{at}Letters"), format!("file:{at}gone.txt"), "app:x".into()]);
    assert_eq!(seen.len(), 2, "only what's still there");
    let e = opened_entries(&seen, HOME);
    assert_eq!((e[0].title.as_str(), e[0].kind, e[1].kind), ("a list.txt", Kind::File, Kind::Folder));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_finders_lines_are_read() {
    let Some(Came::Files(7, list, None)) = heard(r#"{"said":"found","id":7,"list":[["E:\\a.txt",false,196700],["E:\\b",true,5]]}"#) else { panic!("not read") };
    assert_eq!(list, [OnDisk { path: "E:\\a.txt".into(), folder: false, score: 196_700 }, OnDisk { path: "E:\\b".into(), folder: true, score: 5 }]);
    let waits = |why: &str| match heard(&format!(r#"{{"said":"found","id":1,"list":[],"waits":{why}}}"#)) {
        Some(Came::Files(1, _, w)) => w,
        _ => panic!("not read"),
    };
    assert_eq!((waits(r#""first""#), waits(r#""battery""#), waits("null")), (Some(Waits::First), Some(Waits::Battery), None));
    let rows = joined(&[], &[Waits::First.row()]);
    assert_eq!((rows.len(), rows[0].title.as_str()), (1, "Still learning your files"));
    assert!(heard(r#"{"said":"ready","count":3}"#).is_none() && heard("?").is_none());
}
