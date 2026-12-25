//! Which wallpapers a set holds: its folders, the library's entries with one
//! of its tags, and its picks, less its excludes and anything hidden.

use std::collections::HashSet;
use std::path::Path;

use nightsky_engine::wall_config::WallSet;

use super::library::{Entry, in_folder, norm};

/// The set's members, in the library's order; picks not in the library come
/// last, in the order they were picked.
pub fn members(set: &WallSet, library: &[Entry], hidden: &HashSet<String>, favourites: &HashSet<String>) -> Vec<Entry> {
    let excluded: HashSet<String> = set.exclude.iter().map(|k| norm(k)).collect();
    let picks: Vec<String> = set.items.iter().map(|k| norm(k)).collect();
    let everything = set.is_everything();
    let mut out: Vec<Entry> = Vec::new();
    let mut taken: HashSet<String> = HashSet::new();
    for e in library {
        let k = norm(&e.key);
        if hidden.contains(&k) || excluded.contains(&k) {
            continue;
        }
        let fav = favourites.contains(&k);
        let wanted = everything || picks.contains(&k) || set.folders.iter().any(|f| in_folder(&e.key, f, set.subfolders)) || set.tags.iter().any(|t| e.has_tag(t, fav));
        if wanted && taken.insert(k) {
            out.push(e.clone());
        }
    }
    // A pick that isn't in the library (a file elsewhere) is still a member
    // while it's there.
    for (raw, k) in set.items.iter().zip(&picks) {
        if taken.contains(k) || hidden.contains(k) || excluded.contains(k) {
            continue;
        }
        if let Some(kind) = Entry::kind_of_key(raw)
            && kind.is_file()
            && Path::new(raw).is_file()
            && taken.insert(k.clone())
        {
            out.push(Entry::of_file(Path::new(raw), kind));
        }
    }
    out
}

/// The set by name (case doesn't matter); the whole library when there's
/// none by that name and it's "Everything" or empty.
pub fn find<'a>(sets: &'a [WallSet], name: &str) -> Option<&'a WallSet> {
    sets.iter().find(|s| s.name.trim().eq_ignore_ascii_case(name.trim()))
}

/// The built-in whole library, with a rotation every `seconds` (0: none).
pub fn everything(seconds: u32) -> WallSet {
    use nightsky_engine::wall_config::{Rotation, When};
    WallSet {
        name: nightsky_engine::wall_config::EVERYTHING.into(),
        rotation: Rotation { when: if seconds > 0 { When::Minutes } else { When::Off }, minutes: (seconds / 60).max(1), seconds, ..Default::default() },
        ..Default::default()
    }
}

/// The sets as they apply: yours, and Everything (yours if you wrote one,
/// else built in, rotating as `wallpaper_seconds` or `wallpaper_minutes` asks).
pub fn all(sets: &[WallSet], legacy_seconds: u32) -> Vec<WallSet> {
    let mut out: Vec<WallSet> = sets.iter().filter(|s| !s.name.trim().is_empty()).cloned().collect();
    if !out.iter().any(WallSet::is_everything) {
        out.push(everything(legacy_seconds));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::everyday::library::Kind;

    fn e(key: &str, kind: Kind) -> Entry {
        Entry { key: key.into(), name: key.into(), folder: String::new(), kind, tags: Vec::new(), colour: None, modified: 0, thumb: None }
    }

    fn library() -> Vec<Entry> {
        let mut we = e("we:7", Kind::Engine);
        we.tags = vec!["Nature".into()];
        let mut red = e("D:\\Pics\\red.jpg", Kind::Still);
        red.colour = Some(0xD02020);
        vec![e("D:\\Calm\\a.jpg", Kind::Still), e("D:\\Calm\\deep\\b.jpg", Kind::Still), e("D:\\Calm\\sea.mp4", Kind::Video), red, we, e("lively:x", Kind::Lively)]
    }

    fn keys(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.key.as_str()).collect()
    }

    fn set(name: &str) -> WallSet {
        WallSet { name: name.into(), ..Default::default() }
    }

    #[test]
    fn folders_tags_and_picks_make_a_set() {
        let none = HashSet::new();
        let s = WallSet { folders: vec!["d:/calm".into()], ..set("Calm") };
        assert_eq!(keys(&members(&s, &library(), &none, &none)), ["D:\\Calm\\a.jpg", "D:\\Calm\\deep\\b.jpg", "D:\\Calm\\sea.mp4"]);
        let shallow = WallSet { subfolders: false, ..s.clone() };
        assert_eq!(keys(&members(&shallow, &library(), &none, &none)), ["D:\\Calm\\a.jpg", "D:\\Calm\\sea.mp4"]);
        let tagged = WallSet { tags: vec!["nature".into(), "red".into()], ..set("Mixed") };
        assert_eq!(keys(&members(&tagged, &library(), &none, &none)), ["D:\\Pics\\red.jpg", "we:7"], "Wallpaper Engine's tag and a colour");
        let picked = WallSet { items: vec!["WE:7".into(), "lively:x".into()], ..set("Live") };
        assert_eq!(keys(&members(&picked, &library(), &none, &none)), ["we:7", "lively:x"], "stills and live items share a set");
        let kinds = WallSet { tags: vec!["video".into(), "live".into()], ..set("Moving") };
        assert_eq!(keys(&members(&kinds, &library(), &none, &none)), ["D:\\Calm\\sea.mp4", "we:7", "lively:x"]);
    }

    #[test]
    fn excludes_and_hidden_leave_and_nothing_twice() {
        let s = WallSet { folders: vec!["D:\\Calm".into()], tags: vec!["still".into()], exclude: vec!["d:\\calm\\a.jpg".into()], ..set("Calm") };
        let hidden: HashSet<String> = [norm("D:\\Calm\\sea.mp4")].into();
        assert_eq!(keys(&members(&s, &library(), &hidden, &HashSet::new())), ["D:\\Calm\\deep\\b.jpg", "D:\\Pics\\red.jpg"]);
    }

    #[test]
    fn favourites_and_everything() {
        let favs: HashSet<String> = [norm("we:7")].into();
        let s = WallSet { tags: vec!["favourite".into()], ..set("Loved") };
        assert_eq!(keys(&members(&s, &library(), &HashSet::new(), &favs)), ["we:7"]);
        let hidden: HashSet<String> = [norm("lively:x")].into();
        assert_eq!(members(&set("everything"), &library(), &hidden, &favs).len(), 5, "the whole library but what's hidden");
    }

    #[test]
    fn a_pick_elsewhere_counts_while_it_exists() {
        let dir = std::env::temp_dir().join(format!("nightsky-sets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("own.png");
        std::fs::write(&file, b"x").unwrap();
        let s = WallSet { items: vec![file.display().to_string(), dir.join("gone.png").display().to_string()], ..set("Mine") };
        let m = members(&s, &library(), &HashSet::new(), &HashSet::new());
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].kind, m[0].name.as_str()), (Kind::Still, "own"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn everything_is_always_there_and_takes_the_old_rotation() {
        let a = all(&[set("Calm"), set("  ")], 1200);
        assert_eq!(a.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Calm", "Everything"]);
        assert_eq!(a[1].rotation.when, nightsky_engine::wall_config::When::Minutes);
        assert_eq!((a[1].rotation.minutes, a[1].rotation.every_s()), (20, 1200));
        assert_eq!(all(&[], 30)[0].rotation.every_s(), 30, "as quick as 30 seconds");
        assert_eq!(all(&[], 0)[0].rotation.when, nightsky_engine::wall_config::When::Off);
        let own = WallSet { tags: vec!["x".into()], ..set("EVERYTHING") };
        assert_eq!(all(std::slice::from_ref(&own), 20), vec![own], "yours wins");
        assert!(find(&a, "calm").is_some() && find(&a, "nope").is_none());
    }
}
