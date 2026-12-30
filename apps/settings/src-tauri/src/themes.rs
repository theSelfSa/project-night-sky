//! The theme browser and Studio: your theme folders, the checks a theme is
//! held to while it's made, and what each is drawn with in a small picture.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nightsky_theme::{Accent, AccentSource, Material, Mode, Pack, Problem, Simple, TOKENS, Theme, derive, parse_hex, read_pack, readability, resolve, resolve_for, store};
use serde_json::{Value, json};

use crate::config;

type Reply = Result<Value, String>;

pub fn dir() -> PathBuf {
    config::path().with_file_name("themes")
}

pub fn mine() -> Vec<Pack> {
    store::packs(&dir())
}

/// Windows' light or dark choice for apps.
pub fn windows_mode() -> Mode {
    let key = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    match nightsky_win::registry::dword(key, "AppsUseLightTheme") {
        Some(1) => Mode::Light,
        _ => Mode::Dark,
    }
}

fn problems_json(problems: &[Problem]) -> Value {
    problems.iter().map(|p| json!({ "at": p.at, "message": p.message, "fatal": p.fatal })).collect()
}

fn readings_json(theme: &Theme) -> Value {
    readability(theme).iter().map(|r| json!({ "what": r.what, "token": r.token, "ratio": r.ratio, "least": r.least, "passes": r.passes() })).collect()
}

fn mode_name(mode: Mode) -> &'static str {
    if mode == Mode::Light { "light" } else { "dark" }
}

/// What a theme's card draws its small desktop from.
const DRAWN: [&str; 20] = [
    "panel", "line", "line-strong", "ink", "soft", "dim", "signal", "accent", "font-ui", "font-display", "clock-font", "outline-width", "widget-frame", "widget-ink", "widget-ink-dark", "island-form",
    "island-solid", "dock-form", "dock-solid", "dock-indicator",
];

fn drawn(theme: &Theme) -> BTreeMap<String, String> {
    theme.values().into_iter().filter(|(name, _)| DRAWN.contains(&name.as_str())).collect()
}

fn entry(pack: &Pack, all: &[Pack], mode: Mode, builtin: bool, json_text: Option<&str>, problems: &[Problem]) -> Value {
    let (theme, more) = resolve_for(&pack.id, all, mode);
    let accent = match pack.accent {
        Accent::Own => "theme",
        Accent::From(AccentSource::Cover) => "cover",
        Accent::From(AccentSource::Wallpaper) => "wallpaper",
    };
    json!({
        "id": pack.id,
        "name": pack.name,
        "author": pack.author,
        "description": pack.description,
        "builtin": builtin,
        "extends": pack.extends,
        "modes": pack.modes.iter().map(|m| mode_name(*m)).collect::<Vec<_>>(),
        "accent": accent,
        "values": drawn(&theme),
        "both": if pack.modes.len() > 1 { json!({ "light": drawn(&resolve(&pack.id, all, Mode::Light).0), "dark": drawn(&resolve(&pack.id, all, Mode::Dark).0) }) } else { Value::Null },
        "json": json_text,
        "problems": problems_json(&[problems, &more].concat()),
        "unread": readability(&theme).iter().filter(|r| !r.passes()).count(),
    })
}

/// Every theme, light or dark as it would be now, and how each value is shown
/// in the Studio.
pub fn list() -> Value {
    list_in(crate::look::mode_now())
}

fn list_in(mode: Mode) -> Value {
    let installed = store::list(&dir());
    let packs: Vec<Pack> = installed.iter().filter_map(|t| t.pack.clone()).collect();
    let mut themes: Vec<Value> = nightsky_theme::builtins().iter().map(|p| entry(p, &packs, mode, true, None, &[])).collect();
    for t in &installed {
        themes.push(match &t.pack {
            Some(pack) => entry(pack, &packs, mode, false, Some(&t.json), &t.problems),
            None => json!({ "id": t.id, "name": t.id, "builtin": false, "broken": true, "json": t.json, "modes": [], "problems": problems_json(&t.problems), "unread": 0 }),
        });
    }
    let tokens: Vec<Value> = TOKENS.iter().map(|t| json!({ "name": t.name(), "group": t.group, "kind": format!("{:?}", t.kind).to_lowercase(), "label": t.label })).collect();
    json!({ "themes": themes, "tokens": tokens, "mode": mode_name(windows_mode()) })
}

/// What a theme being edited comes to: every value, and how it reads.
pub fn check(id: &str, text: &str, mode: Option<&str>) -> Reply {
    let (pack, mut problems) = read_pack(text, id);
    let pack = pack.ok_or_else(|| problems.first().map_or("not a theme".to_string(), |p| p.message.clone()))?;
    let mut all = mine();
    all.retain(|p| p.id != id);
    all.insert(0, pack);
    let (theme, more) = match mode {
        Some("light") => resolve(id, &all, Mode::Light),
        Some("dark") => resolve(id, &all, Mode::Dark),
        _ => resolve_for(id, &all, windows_mode()),
    };
    problems.extend(more);
    Ok(json!({ "values": theme.values().into_iter().collect::<BTreeMap<_, _>>(), "readings": readings_json(&theme), "problems": problems_json(&problems) }))
}

/// The smallest change that makes a theme read.
pub fn fix(id: &str, text: &str, mode: Option<&str>) -> Reply {
    let (pack, problems) = read_pack(text, id);
    let pack = pack.ok_or_else(|| problems.first().map_or("not a theme".to_string(), |p| p.message.clone()))?;
    let mut all = mine();
    all.retain(|p| p.id != id);
    all.insert(0, pack);
    let mode = if mode == Some("light") { Mode::Light } else { Mode::Dark };
    Ok(json!(nightsky_theme::fix(id, &all, mode)))
}

/// A whole set of values from a few choices.
pub fn simple(choices: &Value) -> Reply {
    let colour = |key: &str| choices[key].as_str().and_then(parse_hex).ok_or_else(|| format!("{key} isn't a colour"));
    let material = choices["material"].as_str().and_then(Material::parse).unwrap_or_default();
    let tokens = derive(Simple { background: colour("background")?, armour: colour("armour")?, chosen: colour("chosen")?, signal: colour("signal")?, accent: colour("accent")?, text: colour("text")?, material });
    Ok(json!(tokens))
}

pub fn save(id: &str, text: &str) -> Reply {
    store::save(&dir(), id, text).map_err(|e| e.to_string())?;
    Ok(list())
}

pub fn create(from: &str, name: &str) -> Result<String, String> {
    store::duplicate(&dir(), from, name).map_err(|e| e.to_string())
}

fn aside_dir(themes: &Path) -> PathBuf {
    themes.with_file_name("themes-set-aside")
}

fn aside_folders(aside: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(aside) else { return Vec::new() };
    entries.flatten().filter(|e| e.path().join(store::MANIFEST).is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect()
}

/// Sets a theme aside; the list comes back with the folder it went to.
pub fn remove(id: &str) -> Reply {
    let aside = aside_dir(&dir());
    let before = aside_folders(&aside);
    store::remove(&dir(), id).map_err(|e| e.to_string())?;
    let folder = aside_folders(&aside).into_iter().find(|f| !before.contains(f));
    let mut out = list();
    out["set_aside"] = json!(folder);
    Ok(out)
}

/// Themes set aside, by name.
pub fn aside() -> Value {
    let aside = aside_dir(&dir());
    let mut found: Vec<Value> = aside_folders(&aside)
        .into_iter()
        .map(|folder| {
            let text = std::fs::read_to_string(aside.join(&folder).join(store::MANIFEST)).unwrap_or_default();
            let manifest: Value = serde_json::from_str(&text).unwrap_or_default();
            let name = manifest["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&folder).to_string();
            json!({ "folder": folder, "name": name })
        })
        .collect();
    found.sort_by_key(|t| t["name"].as_str().unwrap_or_default().to_lowercase());
    json!(found)
}

/// Moves a set-aside theme back; its id if it's free, a new one if not.
fn bring_back_to(themes: &Path, aside: &Path, folder: &str) -> Result<String, String> {
    if Path::new(folder).file_name().and_then(|n| n.to_str()) != Some(folder) {
        return Err("that isn't a theme set aside".into());
    }
    let from = aside.join(folder);
    let text = std::fs::read_to_string(from.join(store::MANIFEST)).map_err(|_| "that theme isn't there any more".to_string())?;
    let manifest: Value = serde_json::from_str(&text).unwrap_or_default();
    let id = store::fresh_id(themes, manifest["id"].as_str().unwrap_or(folder));
    std::fs::create_dir_all(themes).map_err(|e| e.to_string())?;
    std::fs::rename(from, themes.join(&id)).map_err(|e| e.to_string())?;
    Ok(id)
}

pub fn bring_back(folder: &str) -> Result<String, String> {
    let themes = dir();
    bring_back_to(&themes, &aside_dir(&themes), folder)
}

pub fn history(id: &str) -> Value {
    store::history(&dir(), id).into_iter().map(|(version, text)| json!({ "version": version, "json": text })).collect()
}

/// Saves a theme to Documents as one file, and says where.
pub fn export(id: &str, target: &str) -> Result<(), String> {
    let text = store::export(&dir(), id).map_err(|e| e.to_string())?;
    std::fs::write(target, text).map_err(|e| e.to_string())
}

pub fn import(text: &str) -> Result<String, String> {
    store::import(&dir(), text).map_err(|e| e.to_string())
}

pub fn prompt(mood: &str) -> String {
    nightsky_theme::ai_prompt(mood)
}

pub fn open_folder() {
    let dir = dir();
    let _ = std::fs::create_dir_all(&dir);
    nightsky_win::shell::open(&dir.display().to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("nightsky-themes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let themes = root.join("themes");
        std::fs::create_dir_all(&themes).unwrap();
        (themes.clone(), aside_dir(&themes))
    }

    fn put(dir: &Path, id: &str) {
        std::fs::create_dir_all(dir.join(id)).unwrap();
        std::fs::write(dir.join(id).join(store::MANIFEST), format!(r#"{{"format":1,"id":"{id}","name":"Theme {id}","tokens":{{}}}}"#)).unwrap();
    }

    #[test]
    fn every_theme_has_what_its_card_is_drawn_with_and_says_what_it_is() {
        for mode in [Mode::Dark, Mode::Light] {
            let packs = [];
            for pack in nightsky_theme::builtins() {
                let t = entry(pack, &packs, mode, true, None, &[]);
                let values = t["values"].as_object().unwrap();
                assert_eq!(values.len(), DRAWN.len(), "{}", pack.id);
                let light = parse_hex(values["panel"].as_str().unwrap()).is_some_and(|c| (c >> 8) & 0xff > 0x80);
                let wants = if pack.modes.contains(&mode) || pack.modes.is_empty() { mode } else { pack.modes[0] };
                assert_eq!(light, wants == Mode::Light, "{} is drawn as it would be", pack.id);
                let said = pack.description.split(". ").next().unwrap();
                assert!((10..=62).contains(&said.trim_end_matches('.').chars().count()), "{}: a card has room for one short sentence: {said}", pack.id);
            }
        }
    }

    #[test]
    fn a_theme_set_aside_comes_back_under_its_own_id() {
        let (themes, aside) = temp("back");
        put(&themes, "mine");
        store::remove(&themes, "mine").unwrap();
        assert_eq!(aside_folders(&aside), ["mine"]);
        assert_eq!(bring_back_to(&themes, &aside, "mine").unwrap(), "mine");
        assert!(themes.join("mine").join(store::MANIFEST).is_file());
        assert!(aside_folders(&aside).is_empty());
    }

    #[test]
    fn a_taken_id_gets_a_new_one_and_keeps_both() {
        let (themes, aside) = temp("taken");
        put(&themes, "mine");
        store::remove(&themes, "mine").unwrap();
        put(&themes, "mine");
        assert_eq!(bring_back_to(&themes, &aside, "mine").unwrap(), "mine-2");
        assert!(themes.join("mine").is_dir() && themes.join("mine-2").is_dir());
    }

    #[test]
    fn only_folders_set_aside_can_come_back() {
        let (themes, aside) = temp("paths");
        put(&themes, "mine");
        assert!(bring_back_to(&themes, &aside, "..\\themes\\mine").is_err());
        assert!(bring_back_to(&themes, &aside, "..").is_err());
        assert!(bring_back_to(&themes, &aside, "nothing").is_err());
    }
}
