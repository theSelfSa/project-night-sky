//! Everything of yours as one file, to keep or to move to another PC: settings,
//! themes, scripts, dock pins and what typing learned. Your OBS password stays
//! behind, and importing says what the file would run before anything changes.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};
use toml_edit::DocumentMut;

use crate::config;

const FORMAT: u64 = 1;
const SETTINGS: &str = "roaming/nightsky.toml";
/// What a backup may hold: folders are taken whole, and nothing else is written back.
const PLACES: [&str; 6] = [SETTINGS, "roaming/dock.json", "roaming/themes", "roaming/scripts", "local/typing.json", WIDGETS];
/// The widgets on each screen, and the saved desktops.
const WIDGETS: &str = "local/desk/widgets.json";

fn root(place: &str) -> Option<PathBuf> {
    let var = match place {
        "roaming" => "APPDATA",
        "local" => "LOCALAPPDATA",
        _ => return None,
    };
    Some(PathBuf::from(std::env::var_os(var)?).join("Project Night Sky"))
}

/// Where a name in a backup lives on this PC. Anything outside [`PLACES`], or
/// reaching out of it, has no place.
fn location(name: &str) -> Option<PathBuf> {
    let inside = PLACES.iter().any(|p| name == *p || name.strip_prefix(p).is_some_and(|rest| rest.starts_with('/')));
    let plain = Path::new(name).components().all(|c| matches!(c, Component::Normal(_)));
    if !inside || !plain {
        return None;
    }
    let (place, rest) = name.split_once('/')?;
    Some(root(place)?.join(rest))
}

fn gather(name: String, path: &Path, files: &mut Map<String, Value>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().to_string();
            // Old versions of themes stay behind.
            if file != ".history" {
                gather(format!("{name}/{file}"), &entry.path(), files);
            }
        }
    } else if let Ok(text) = fs::read_to_string(path) {
        files.insert(name, Value::String(text));
    }
}

/// The settings with the OBS password taken out.
fn without_secrets(text: &str) -> Option<String> {
    let mut doc: DocumentMut = text.parse().ok()?;
    if let Some(obs) = doc.get_mut("integrations").and_then(|i| i.get_mut("obs")).and_then(|o| o.as_table_like_mut()) {
        obs.remove("password");
    }
    Some(doc.to_string())
}

pub fn pack() -> Result<String, String> {
    let mut files = Map::new();
    for place in PLACES {
        if let Some(path) = location(place) {
            gather(place.to_string(), &path, &mut files);
        }
    }
    if let Some(Value::String(text)) = files.get(SETTINGS) {
        let safe = without_secrets(text).ok_or("your settings file has a problem, so fix that first")?;
        files.insert(SETTINGS.to_string(), Value::String(safe));
    }
    serde_json::to_string(&json!({ "nightsky_backup": FORMAT, "files": files })).map_err(|e| e.to_string())
}

/// The files in a backup, or `None` when `text` is a plain `nightsky.toml`.
fn files(text: &str) -> Option<Map<String, Value>> {
    let backup: Value = serde_json::from_str(text).ok()?;
    if backup.get("nightsky_backup").and_then(Value::as_u64)? > FORMAT {
        return None;
    }
    backup.get("files")?.as_object().cloned()
}

/// Every action in a settings file that runs something.
fn commands(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(s) if ["exec:", "run:", "script:", "launch:"].iter().any(|p| s.trim_start().starts_with(p)) => found.push(s.trim().to_string()),
        Value::Array(items) => items.iter().for_each(|v| commands(v, found)),
        Value::Object(fields) => fields.values().for_each(|v| commands(v, found)),
        _ => {}
    }
}

/// What the Apps and Games rings would open: plain paths, so not actions.
fn launchers(settings: &Value, found: &mut Vec<String>) {
    for ring in ["apps", "games"] {
        let entries = settings["launch"][ring].as_array().into_iter().flatten();
        found.extend(entries.filter_map(|entry| entry["path"].as_str()).map(|path| format!("launch:{}", path.trim())));
    }
}

/// What an import would run: commands in its settings, and its scripts.
pub fn preview(text: &str) -> Result<Vec<String>, String> {
    let backup = files(text);
    let settings = match &backup {
        Some(files) => files.get(SETTINGS).and_then(Value::as_str).unwrap_or_default(),
        None => text,
    };
    let doc: DocumentMut = settings.parse().map_err(|e| format!("not a Project Night Sky settings file: {e}"))?;
    let mut found = Vec::new();
    let settings = config::item_json(doc.as_item());
    commands(&settings, &mut found);
    launchers(&settings, &mut found);
    let scripts = backup.iter().flatten().filter_map(|(name, _)| name.strip_prefix("roaming/scripts/"));
    found.extend(scripts.map(|s| format!("script {s}")));
    if let Some((widgets, _)) = backup.iter().flatten().find_map(|(name, text)| (name == WIDGETS).then(|| nightsky_widgets::file::File::read(text.as_str()?).ok()).flatten()) {
        found.extend(widgets.opens().into_iter().map(|w| format!("widget click {w}")));
    }
    found.sort();
    found.dedup();
    Ok(found)
}

/// Replaces your settings with `text`, a backup or a plain `nightsky.toml`, once
/// it's been checked. Your OBS password stays as it was.
pub fn restore(text: &str) -> Result<DocumentMut, String> {
    let backup = files(text);
    let settings = match &backup {
        Some(files) => files.get(SETTINGS).and_then(Value::as_str).ok_or("this backup has no settings in it")?,
        None => text,
    };
    let mut doc: DocumentMut = settings.parse().map_err(|e| format!("not a valid settings file: {e}"))?;
    // First: it also proves `integrations` and `obs` are tables.
    nightsky_engine::Config::parse(&doc.to_string())?;
    keep_password(&mut doc);
    config::back_up("import")?;
    config::save(&doc)?;
    for (name, content) in backup.iter().flatten().filter(|(name, _)| *name != SETTINGS) {
        let (Some(path), Some(content)) = (location(name), content.as_str()) else { continue };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        fs::write(path, content).map_err(|e| e.to_string())?;
    }
    Ok(doc)
}

fn keep_password(doc: &mut DocumentMut) {
    let Ok(now) = config::load() else { return };
    if let Some(password) = now.get("integrations").and_then(|i| i.get("obs")).and_then(|o| o.get("password")).cloned() {
        put_password(doc, password);
    }
}

/// Into a file that has none. A file with a different shape stays as it is.
fn put_password(doc: &mut DocumentMut, password: toml_edit::Item) {
    let integrations = doc.as_table_mut().entry("integrations").or_insert(toml_edit::table());
    let Some(integrations) = integrations.as_table_like_mut() else { return };
    let Some(obs) = integrations.entry("obs").or_insert(toml_edit::table()).as_table_like_mut() else { return };
    if !obs.contains_key("password") {
        obs.insert("password", password);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_can_only_write_where_it_belongs() {
        assert!(location(SETTINGS).is_some());
        assert!(location("roaming/themes/mine/theme.json").is_some());
        assert!(location("local/typing.json").is_some());
        for bad in ["roaming/themes/../../evil.exe", "roaming/nightsky.exe", "local/../x", "C:/Windows/x", "roaming/themes-other/x", "other/nightsky.toml"] {
            assert!(location(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_password_goes_back_only_where_it_fits() {
        for odd in ["integrations = 1\n", "[[integrations]]\nobs = 1\n", "[integrations]\nobs = 1\n"] {
            let mut doc: DocumentMut = odd.parse().unwrap();
            put_password(&mut doc, toml_edit::value("hunter2"));
            assert!(!doc.to_string().contains("hunter2"), "{odd}");
        }
        let mut doc = DocumentMut::new();
        put_password(&mut doc, toml_edit::value("hunter2"));
        assert!(doc.to_string().contains("hunter2"));
    }

    #[test]
    fn the_obs_password_stays_behind() {
        let text = without_secrets("[integrations.obs]\nport = 4455\npassword = \"hunter2\"\n").unwrap();
        assert!(text.contains("4455") && !text.contains("hunter2"));
    }

    #[test]
    fn an_import_names_what_it_would_run() {
        let settings = "[contexts.work]\nbase = \"keys:ctrl+c\"\n[wheels.tools]\nitems = [{ action = \"exec:calc.exe\" }]\n";
        assert_eq!(preview(settings).unwrap(), ["exec:calc.exe"]);
        let backup = json!({ "nightsky_backup": 1, "files": { SETTINGS: settings, "roaming/scripts/date.luau": "x" } }).to_string();
        assert_eq!(preview(&backup).unwrap(), ["exec:calc.exe", "script date.luau"]);
        assert!(preview("not [ toml").is_err());
    }

    #[test]
    fn an_import_names_what_a_widget_opens() {
        let widgets = json!({ "version": 2, "screens": { "A": { "items": [{ "id": 1, "kind": "clock/date", "own": { "click": "app", "to": "calc.exe" } }] } } }).to_string();
        let backup = json!({ "nightsky_backup": 1, "files": { SETTINGS: "", WIDGETS: widgets } }).to_string();
        assert_eq!(preview(&backup).unwrap(), ["widget click calc.exe"]);
        assert!(location(WIDGETS).is_some());
    }

    #[test]
    fn an_import_names_what_its_launchers_open() {
        let settings = "[wheels.tools]\nitems = [{ action = \"launch:C:\\\\Tools\\\\a.exe\" }]\n[[launch.apps]]\nname = \"B\"\npath = \"C:\\\\Tools\\\\b.exe\"\n[[launch.games]]\nname = \"C\"\npath = \"D:\\\\Games\\\\c.exe\"\n[launch]\nwallpapers = [\"E:\\\\Pictures\"]\n";
        assert_eq!(preview(settings).unwrap(), [r"launch:C:\Tools\a.exe", r"launch:C:\Tools\b.exe", r"launch:D:\Games\c.exe"]);
    }
}
