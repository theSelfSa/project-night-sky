//! Custom themes on disk: `themes/<id>/theme.json`. Nothing is ever destroyed:
//! every save keeps the version before it, and a removed theme moves to
//! `themes-set-aside`. A theme carries no code.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::Mode;
use crate::pack::{Pack, Problem, read_pack, valid_id};
use crate::resolve::builtin;

pub const MANIFEST: &str = "theme.json";
const HISTORY: &str = ".history";
/// A theme file can't be larger than this.
const MAX_TEXT: u64 = 512 * 1024;

/// One custom theme as found on disk.
#[derive(Clone, Debug)]
pub struct Installed {
    pub id: String,
    pub json: String,
    /// `None` when it can't be used; `problems` says why.
    pub pack: Option<Pack>,
    pub problems: Vec<Problem>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

/// Every custom theme in `dir`, by id.
pub fn list(dir: &Path) -> Vec<Installed> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Installed> = entries
        .flatten()
        .filter(|e| e.path().join(MANIFEST).is_file())
        .map(|e| {
            let id = e.file_name().to_string_lossy().to_string();
            let file = e.path().join(MANIFEST);
            match fs::metadata(&file).map(|m| m.len()) {
                Ok(n) if n > MAX_TEXT => Installed { id: id.clone(), json: String::new(), pack: None, problems: vec![Problem::fatal(id, "theme.json is too large")] },
                _ => match fs::read_to_string(&file) {
                    Ok(json) => {
                        let (pack, problems) = read_pack(&json, &id);
                        Installed { id, json, pack, problems }
                    }
                    Err(e) => Installed { id: id.clone(), json: String::new(), pack: None, problems: vec![Problem::fatal(id, e.to_string())] },
                },
            }
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// The custom themes that can be used.
pub fn packs(dir: &Path) -> Vec<Pack> {
    list(dir).into_iter().filter_map(|t| t.pack.or_else(|| last_good(dir, &t.id))).collect()
}

/// A theme whose file doesn't load runs on its newest version that does.
fn last_good(dir: &Path, id: &str) -> Option<Pack> {
    history(dir, id).into_iter().find_map(|(_, json)| read_pack(&json, id).0)
}

/// An unused id made from `name`.
pub fn fresh_id(dir: &Path, name: &str) -> String {
    let mut stem: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while stem.contains("--") {
        stem = stem.replace("--", "-");
    }
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "theme" } else { stem };
    let taken = |id: &str| dir.join(id).exists() || builtin(id).is_some();
    if !taken(stem) {
        return stem.to_string();
    }
    (2..).map(|n| format!("{stem}-{n}")).find(|id| !taken(id)).unwrap_or_default()
}

/// Saves a theme, keeping the version before it.
pub fn save(dir: &Path, id: &str, json: &str) -> io::Result<()> {
    if !valid_id(id) {
        return Err(invalid("a theme's id uses lowercase letters, digits and dashes"));
    }
    let (pack, problems) = read_pack(json, id);
    if pack.is_none() {
        return Err(invalid(problems.first().map_or("not a theme".to_string(), |p| p.message.clone())));
    }
    let folder = dir.join(id);
    fs::create_dir_all(&folder)?;
    let file = folder.join(MANIFEST);
    if let Ok(before) = fs::read_to_string(&file) {
        if before == json {
            return Ok(());
        }
        let history = folder.join(HISTORY);
        fs::create_dir_all(&history)?;
        let next = fs::read_dir(&history).map_or(0, |d| d.count()) + 1;
        fs::write(history.join(format!("{next:05}.json")), before)?;
    }
    // Whole or not at all: a half-written theme would drop you to another one.
    let saving = file.with_extension("saving");
    fs::write(&saving, json)?;
    fs::rename(saving, file)
}

/// Earlier versions of a theme, newest first.
pub fn history(dir: &Path, id: &str) -> Vec<(String, String)> {
    let Ok(entries) = fs::read_dir(dir.join(id).join(HISTORY)) else { return Vec::new() };
    let mut out: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|e| Some((e.file_name().to_string_lossy().trim_end_matches(".json").to_string(), fs::read_to_string(e.path()).ok()?)))
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

fn set_aside_dir(dir: &Path) -> PathBuf {
    dir.with_file_name("themes-set-aside")
}

/// Moves a theme out of the way; nothing is deleted.
pub fn remove(dir: &Path, id: &str) -> io::Result<()> {
    if !valid_id(id) {
        return Err(invalid("not a theme"));
    }
    let aside = set_aside_dir(dir);
    fs::create_dir_all(&aside)?;
    let target = (0..).map(|n| if n == 0 { aside.join(id) } else { aside.join(format!("{id}-{n}")) }).find(|p| !p.exists()).unwrap_or_else(|| aside.join(id));
    fs::rename(dir.join(id), target)
}

/// A copy of any theme, built-in or custom, as a new one extending it.
pub fn duplicate(dir: &Path, id: &str, name: &str) -> io::Result<String> {
    let new = fresh_id(dir, name);
    let from = packs(dir).into_iter().find(|p| p.id == id).or_else(|| builtin(id).cloned());
    let modes = from.map_or_else(|| vec![Mode::Dark], |p| p.modes);
    let modes: Vec<&str> = modes.iter().map(|m| if *m == Mode::Light { "light" } else { "dark" }).collect();
    save(dir, &new, &serde_json::to_string_pretty(&json!({ "format": 1, "id": new, "name": name, "extends": id, "modes": modes, "tokens": {} })).unwrap_or_default())?;
    Ok(new)
}

fn tokens_json(tokens: &BTreeMap<String, String>) -> Value {
    let map: Map<String, Value> = tokens.iter().map(|(k, v)| (k.replace('_', "-"), Value::String(v.replace('_', "-")))).collect();
    Value::Object(map)
}

/// A theme as one file to share (`.nightsky-theme`). What it takes from other
/// custom themes is written into it, so it stands alone.
pub fn export(dir: &Path, id: &str) -> io::Result<String> {
    let mine = packs(dir);
    let Some(pack) = mine.iter().find(|p| p.id == id) else { return Err(invalid("not one of your themes")) };
    let (mut tokens, mut dark, mut light) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    let mut chain = vec![pack];
    let mut base = pack.extends.clone();
    while let Some(next) = base.take().and_then(|b| mine.iter().find(|p| p.id == b && chain.iter().all(|c| c.id != p.id))) {
        chain.push(next);
        base = next.extends.clone();
    }
    let root = chain.last().and_then(|p| p.extends.clone());
    for p in chain.iter().rev() {
        tokens.extend(p.tokens.clone());
        dark.extend(p.dark.clone());
        light.extend(p.light.clone());
    }
    let modes: Vec<&str> = pack.modes.iter().map(|m| if *m == crate::Mode::Dark { "dark" } else { "light" }).collect();
    let mut out = json!({ "format": 1, "id": id, "name": pack.name, "author": pack.author, "description": pack.description, "modes": modes, "tokens": tokens_json(&tokens) });
    if let Some(root) = root.filter(|r| builtin(r).is_some()) {
        out["extends"] = Value::String(root);
    }
    if !dark.is_empty() {
        out["dark"] = json!({ "tokens": tokens_json(&dark) });
    }
    if !light.is_empty() {
        out["light"] = json!({ "tokens": tokens_json(&light) });
    }
    if let crate::Accent::From(source) = pack.accent {
        out["accent"] = json!({ "from": if source == crate::AccentSource::Cover { "cover" } else { "wallpaper" } });
    }
    serde_json::to_string_pretty(&out).map_err(|e| invalid(e.to_string()))
}

/// Adds a shared theme (or a bare theme.json) under an unused id.
pub fn import(dir: &Path, text: &str) -> io::Result<String> {
    let mut root: Value = serde_json::from_str(text).map_err(|e| invalid(format!("not a theme: {e}")))?;
    let Some(map) = root.as_object_mut() else { return Err(invalid("not a theme")) };
    let name = map.get("name").and_then(Value::as_str).unwrap_or("Imported theme").to_string();
    let id = fresh_id(dir, &name);
    map.insert("id".to_string(), Value::String(id.clone()));
    save(dir, &id, &serde_json::to_string_pretty(&root).unwrap_or_default())?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nightsky-theme-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("themes")).unwrap();
            Self(dir)
        }
        fn themes(&self) -> PathBuf {
            self.0.join("themes")
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_save_keeps_the_version_before_it() {
        let t = Temp::new("history");
        let dir = t.themes();
        save(&dir, "mine", r#"{"name":"One"}"#).unwrap();
        save(&dir, "mine", r#"{"name":"Two"}"#).unwrap();
        save(&dir, "mine", r#"{"name":"Three"}"#).unwrap();
        save(&dir, "mine", r#"{"name":"Three"}"#).unwrap();
        assert_eq!(list(&dir)[0].pack.as_ref().unwrap().name, "Three");
        let earlier = history(&dir, "mine");
        assert_eq!(earlier.len(), 2);
        assert!(earlier[0].1.contains("Two") && earlier[1].1.contains("One"));
    }

    #[test]
    fn a_broken_theme_is_listed_with_why_and_never_saved_over() {
        let t = Temp::new("broken");
        let dir = t.themes();
        fs::create_dir_all(dir.join("bad")).unwrap();
        fs::write(dir.join("bad").join(MANIFEST), "not json").unwrap();
        let found = list(&dir);
        assert!(found[0].pack.is_none() && found[0].problems[0].fatal);
        assert!(packs(&dir).is_empty());
        assert!(save(&dir, "good", "not json").is_err());
        assert!(save(&dir, "../escape", "{}").is_err());
    }

    #[test]
    fn removing_sets_aside() {
        let t = Temp::new("aside");
        let dir = t.themes();
        save(&dir, "mine", "{}").unwrap();
        remove(&dir, "mine").unwrap();
        assert!(list(&dir).is_empty());
        assert!(t.0.join("themes-set-aside").join("mine").join(MANIFEST).is_file());
        save(&dir, "mine", "{}").unwrap();
        remove(&dir, "mine").unwrap();
        assert!(t.0.join("themes-set-aside").join("mine-1").is_dir());
    }

    #[test]
    fn ids_never_clash() {
        let t = Temp::new("ids");
        let dir = t.themes();
        assert_eq!(fresh_id(&dir, "Midnight Sakura!"), "midnight-sakura");
        assert_eq!(fresh_id(&dir, "Sumi"), "sumi-2");
        assert_eq!(fresh_id(&dir, "!!!"), "theme");
    }

    #[test]
    fn a_shared_theme_stands_alone() {
        let t = Temp::new("share");
        let dir = t.themes();
        save(&dir, "base", r##"{"name":"Base","extends":"sumi","tokens":{"ink":"#111111"}}"##).unwrap();
        save(&dir, "top", r##"{"name":"Top","extends":"base","tokens":{"soft":"@ink"}}"##).unwrap();
        let shared = export(&dir, "top").unwrap();
        let other = Temp::new("share-2");
        let there = other.themes();
        let id = import(&there, &shared).unwrap();
        assert_eq!(id, "top");
        let pack = packs(&there).remove(0);
        assert_eq!(pack.extends.as_deref(), Some("sumi"));
        assert_eq!(pack.tokens["ink"], "#111111");
        assert_eq!(pack.tokens["soft"], "@ink");
    }

    #[test]
    fn duplicates_extend_what_they_copy() {
        let t = Temp::new("copy");
        let dir = t.themes();
        let id = duplicate(&dir, "arc", "Arc copy").unwrap();
        assert_eq!(id, "arc-copy");
        assert_eq!(packs(&dir)[0].extends.as_deref(), Some("arc"));
    }

    #[test]
    fn a_copy_keeps_both_light_and_dark() {
        let t = Temp::new("modes");
        let dir = t.themes();
        let both = builtin("washi").unwrap();
        assert!(both.modes.contains(&Mode::Light) && both.modes.contains(&Mode::Dark));
        duplicate(&dir, "washi", "Washi copy").unwrap();
        assert_eq!(packs(&dir)[0].modes, both.modes);
    }

    #[test]
    fn a_broken_theme_runs_on_its_last_good_version() {
        let t = Temp::new("good");
        let dir = t.themes();
        let id = duplicate(&dir, "arc", "Arc copy").unwrap();
        let good = fs::read_to_string(dir.join(&id).join(MANIFEST)).unwrap();
        save(&dir, &id, &good.replace("Arc copy", "Second")).unwrap();
        fs::write(dir.join(&id).join(MANIFEST), "{ half a file").unwrap();
        let pack = packs(&dir).into_iter().find(|p| p.id == id).expect("kept");
        assert_eq!(pack.name, "Arc copy");
    }
}
