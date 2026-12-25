//! Settings' side of mods: reads the mods folder with the same checks the
//! daemon makes (`nightsky_engine::mods`), and saves a mod's settings only once
//! they fit its schema. What's saved goes under `[mods.<id>]` in nightsky.toml.

use std::path::{Path, PathBuf};

use nightsky_engine::Config;
use nightsky_engine::mods::{BUILTINS, Builtin, Manifest, PERMISSIONS, Version, toml, valid_id};
use serde_json::{Value, json};
use toml_edit::DocumentMut;

/// The most a mod's saved settings may take in nightsky.toml.
const MOST_SETTINGS_BYTES: usize = 64 * 1024;

pub fn folder() -> PathBuf {
    crate::config::path().with_file_name("mods")
}

/// Every mod in the folder as the Mods page shows it: its manifest (or what's
/// wrong with it), whether this Project Night Sky can run it, on or off, what was
/// granted, and its settings with the defaults filled in.
pub fn list(doc: &DocumentMut) -> Vec<Value> {
    list_in(&folder(), doc)
}

fn list_in(root: &Path, doc: &DocumentMut) -> Vec<Value> {
    let config = Config::parse(&doc.to_string()).unwrap_or_else(|_| Config::defaults());
    let here = Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0));
    let mut ids: Vec<String> = std::fs::read_dir(root)
        // A folder starting with `.` is an import on its way in (or out): not a mod.
        .map(|dir| dir.flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|n| !n.starts_with('.')).collect())
        .unwrap_or_default();
    ids.sort();
    ids.into_iter()
        .map(|id| {
            let entry = config.mods.get(&id).cloned().unwrap_or_default();
            let base = json!({ "id": id, "on": entry.on, "granted": entry.granted, "stored": serde_json::to_value(&entry.settings).unwrap_or_default() });
            let mut out = base;
            match read(root, &id) {
                Err(problems) => out["problems"] = json!(problems),
                Ok(m) => {
                    let values = m.values(Some(&entry.settings));
                    out["problems"] = json!([]);
                    out["compatible"] = json!(m.compatible(here).err());
                    out["permissions"] = json!(
                        m.permissions
                            .iter()
                            .map(|p| {
                                let (_, words, strong) = PERMISSIONS.iter().find(|(n, ..)| n == p).copied().unwrap_or(("", "", false));
                                json!({ "name": p, "words": words, "strong": strong, "granted": entry.granted.contains(p) })
                            })
                            .collect::<Vec<_>>()
                    );
                    out["values"] = serde_json::to_value(&values.values).unwrap_or_default();
                    out["notes"] = json!(values.notes);
                    out["manifest"] = serde_json::to_value(&m).unwrap_or_default();
                }
            }
            out
        })
        .collect()
}

fn read(root: &Path, id: &str) -> Result<Manifest, Vec<String>> {
    if !valid_id(id) {
        return Err(vec![format!("\"{id}\" isn't a mod id: 3 to 40 of a-z, 0-9 and -, from a letter")]);
    }
    let text = std::fs::read_to_string(root.join(id).join("mod.toml")).map_err(|e| vec![format!("mod.toml: {e}")])?;
    Manifest::parse(&text, id)
}

/// Turns a mod on, with the permissions the user agreed to, or off. Only
/// permissions the mod asks for can be granted.
pub fn set_on(doc: &mut DocumentMut, id: &str, on: bool, granted: &[String]) -> Result<(), String> {
    set_on_in(&folder(), doc, id, on, granted)
}

fn set_on_in(root: &Path, doc: &mut DocumentMut, id: &str, on: bool, granted: &[String]) -> Result<(), String> {
    let m = read(root, id).map_err(|p| p.join("; "))?;
    if let Some(extra) = granted.iter().find(|g| !m.permissions.contains(g)) {
        return Err(format!("{} doesn't ask for {extra}", m.name));
    }
    let path = |key: &str| ["mods".to_string(), id.to_string(), key.to_string()];
    crate::config::set_value(doc, &path("on"), Some(&json!(on)))?;
    crate::config::set_value(doc, &path("granted"), Some(&json!(granted)))
}

/// Saves one setting once it fits the schema; `None` puts the default back.
/// Returns a note when the value was changed to fit (a number brought into range).
pub fn set_value(doc: &mut DocumentMut, id: &str, key: &str, value: Option<&Value>) -> Result<Option<String>, String> {
    set_value_in(&folder(), doc, id, key, value)
}

fn set_value_in(root: &Path, doc: &mut DocumentMut, id: &str, key: &str, value: Option<&Value>) -> Result<Option<String>, String> {
    let m = read(root, id).map_err(|p| p.join("; "))?;
    let path = ["mods".to_string(), id.to_string(), "settings".to_string(), key.to_string()];
    let Some(value) = value else {
        m.field(key).ok_or_else(|| format!("{} has no setting \"{key}\"", m.name))?;
        crate::config::set_value(doc, &path, None)?;
        return Ok(None);
    };
    let typed = toml::Value::try_from(value).map_err(|_| format!("{key}: that isn't a value a setting can hold"))?;
    let (kept, note) = m.check_value(key, &typed).map_err(|why| format!("{}: {why}", m.field(key).map_or(key, |f| f.label.as_str())))?;
    let kept = serde_json::to_value(&kept).map_err(|e| e.to_string())?;
    crate::config::set_value(doc, &path, Some(&kept))?;
    let size = doc.get("mods").and_then(|m| m.get(id)).and_then(|m| m.get("settings")).map_or(0, |s| s.to_string().len());
    if size > MOST_SETTINGS_BYTES {
        return Err(format!("{}'s settings would take more than 64 KB of nightsky.toml", m.name));
    }
    Ok(note)
}

/// Where the daemon keeps what each mod stored (`<id>\store.json`).
fn stores() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky").join("mods")
}

/// Takes a mod out: its folder and what it stored go to the recycle bin, and
/// its settings leave nightsky.toml. Only a mod's own folder in the mods folder.
pub fn remove(doc: &mut DocumentMut, id: &str) -> Result<(), String> {
    remove_in(&folder(), &stores(), doc, id, &nightsky_win::shell::to_recycle_bin)
}

fn remove_in(root: &Path, stores: &Path, doc: &mut DocumentMut, id: &str, recycle: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    if !valid_id(id) {
        return Err(format!("\"{id}\" isn't a mod id"));
    }
    let dir = root.join(id);
    if !dir.is_dir() {
        return Err(format!("{id} isn't in the mods folder"));
    }
    recycle(&dir)?;
    crate::config::set_value(doc, &["mods".to_string(), id.to_string()], None)?;
    let data = stores.join(id);
    if data.is_dir() {
        recycle(&data).map_err(|e| format!("{id} is out, but what it stored is still there: {e}"))?;
    }
    Ok(())
}

/// Project Night Sky's own features, as the Mods page lists them above the mods: on or
/// off as the setting on each one's own page has it.
pub fn builtins(doc: &DocumentMut) -> Vec<Value> {
    let config = Config::parse(&doc.to_string()).unwrap_or_else(|_| Config::defaults());
    // Windhawk's mods that are on hold some of them off (read only).
    let held = nightsky_engine::windhawk::held(&crate::windhawk::on_now());
    BUILTINS
        .iter()
        .map(|b| json!({ "id": b.id, "name": b.name, "about": b.about, "page": b.page, "windhawk": b.windhawk, "on": b.is_on(&config), "held_by": held.get(b.id).cloned().unwrap_or_default() }))
        .collect()
}

/// Turns one of Project Night Sky's own features on or off by its own settings: the
/// switch on the Mods page and the one on its page are the same values.
pub fn set_builtin(doc: &mut DocumentMut, id: &str, on: bool) -> Result<(), String> {
    let b = Builtin::find(id).ok_or_else(|| format!("Project Night Sky has no feature \"{id}\""))?;
    let config = Config::parse(&doc.to_string()).map_err(|e| e.to_string())?;
    for (path, value) in b.flip(&config, on) {
        let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
        crate::config::set_value(doc, &path, Some(&serde_json::to_value(&value).map_err(|e| e.to_string())?))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHIME_TOML: &str = include_str!("../../../../examples/mods/focus-chime/mod.toml");

    fn root() -> PathBuf {
        let root = std::env::temp_dir().join(format!("nightsky-settings-mods-{}-{:?}", std::process::id(), std::thread::current().id()));
        let dir = root.join("focus-chime");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mod.toml"), CHIME_TOML).unwrap();
        std::fs::create_dir_all(root.join("Broken")).unwrap();
        root
    }

    #[test]
    fn removing_a_mod_bins_its_folder_and_data_and_forgets_its_settings() {
        let root = root();
        let stores = root.join("stores");
        std::fs::create_dir_all(stores.join("focus-chime")).unwrap();
        let mut doc = DocumentMut::new();
        set_on_in(&root, &mut doc, "focus-chime", true, &["island".to_string()]).unwrap();
        set_value_in(&root, &mut doc, "focus-chime", "style", Some(&json!("notice"))).unwrap();
        let binned = std::cell::RefCell::new(Vec::new());
        let bin = |p: &Path| {
            binned.borrow_mut().push(p.to_path_buf());
            std::fs::remove_dir_all(p).map_err(|e| e.to_string())
        };
        assert!(remove_in(&root, &stores, &mut doc, "../evil", &bin).is_err(), "never outside the mods folder");
        assert!(remove_in(&root, &stores, &mut doc, "not-there", &bin).is_err());
        assert!(binned.borrow().is_empty());
        remove_in(&root, &stores, &mut doc, "focus-chime", &bin).unwrap();
        assert_eq!(*binned.borrow(), vec![root.join("focus-chime"), stores.join("focus-chime")]);
        assert!(!doc.to_string().contains("focus-chime"), "{doc}");
        assert!(list_in(&root, &doc).iter().all(|m| m["id"] != "focus-chime"));
        // A refused bin leaves the settings as they were.
        let refused = |_: &Path| Err("left where it is".to_string());
        std::fs::create_dir_all(root.join("app-tint")).unwrap();
        crate::config::set_value(&mut doc, &["mods".into(), "app-tint".into(), "on".into()], Some(&json!(true))).unwrap();
        assert!(remove_in(&root, &stores, &mut doc, "app-tint", &refused).is_err());
        assert!(doc.to_string().contains("app-tint"));
    }

    #[test]
    fn a_value_is_saved_only_once_it_fits() {
        let root = root();
        let mut doc = DocumentMut::new();
        assert_eq!(set_value_in(&root, &mut doc, "focus-chime", "style", Some(&json!("notice"))).unwrap(), None);
        let clamped = set_value_in(&root, &mut doc, "focus-chime", "quiet_ms", Some(&json!(99999))).unwrap();
        assert!(clamped.unwrap().contains("so 5000 is used"));
        assert!(set_value_in(&root, &mut doc, "focus-chime", "style", Some(&json!("loud"))).unwrap_err().contains("Show it as: \"loud\" isn't one of chip, notice"));
        assert!(set_value_in(&root, &mut doc, "focus-chime", "apps", Some(&json!(["C:\\x.exe"]))).is_err());
        assert!(set_value_in(&root, &mut doc, "focus-chime", "nope", Some(&json!(1))).unwrap_err().contains("no setting"));
        assert!(set_value_in(&root, &mut doc, "../evil", "style", Some(&json!("chip"))).is_err());
        let text = doc.to_string();
        assert!(text.contains("[mods.focus-chime.settings]") && text.contains("style = \"notice\"") && text.contains("quiet_ms = 5000"), "{text}");
        // Reset takes the key away again.
        set_value_in(&root, &mut doc, "focus-chime", "style", None).unwrap();
        assert!(!doc.to_string().contains("style"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn turning_on_grants_only_what_is_asked_for_and_the_list_shows_it() {
        let root = root();
        let mut doc = DocumentMut::new();
        assert!(set_on_in(&root, &mut doc, "focus-chime", true, &["programs".into()]).unwrap_err().contains("doesn't ask for programs"));
        set_on_in(&root, &mut doc, "focus-chime", true, &["windows.read".into(), "island".into()]).unwrap();
        let list = list_in(&root, &doc);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(list.len(), 2);
        assert!(list[0]["problems"][0].as_str().unwrap().contains("isn't a mod id"), "{}", list[0]);
        let chime = &list[1];
        assert_eq!((chime["id"].as_str(), chime["on"].as_bool()), (Some("focus-chime"), Some(true)));
        assert_eq!(chime["permissions"][0], json!({ "name": "windows.read", "words": "See which apps and windows are open, and their titles", "strong": false, "granted": true }));
        assert_eq!(chime["values"]["quiet_ms"], json!(600));
        assert_eq!(chime["manifest"]["settings"][4]["show_if"], json!({ "key": "style", "equals": "notice" }));
        assert_eq!(chime["manifest"]["settings"][5]["type"], "number");
        // Whether this build can run it is the manifest's own answer.
        let here = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(chime["compatible"].as_str(), Manifest::parse(CHIME_TOML, "focus-chime").unwrap().compatible(here).err().as_deref());
    }

    #[test]
    fn a_built_in_switch_is_the_feature_s_own_setting() {
        let mut doc = DocumentMut::new();
        let on = |doc: &DocumentMut, id: &str| builtins(doc).into_iter().find(|b| b["id"] == id).unwrap()["on"].as_bool().unwrap();
        assert_eq!(builtins(&doc).len(), 9);
        assert!(on(&doc, "nightsky-island"));
        set_builtin(&mut doc, "nightsky-island", false).unwrap();
        assert!(doc.to_string().contains("enabled = false"), "{doc}");
        assert!(!on(&doc, "nightsky-island"));
        set_builtin(&mut doc, "nightsky-window-motion", false).unwrap();
        assert!(!on(&doc, "nightsky-window-motion"));
        set_builtin(&mut doc, "nightsky-window-motion", true).unwrap();
        assert!(on(&doc, "nightsky-window-motion"));
        assert!(set_builtin(&mut doc, "windhawk", true).is_err());
    }

    /// Writes the mods the browser preview lists: the two examples, both on.
    /// Put the files in `apps/settings/preview` beside `model.json`.
    #[test]
    #[ignore = "writes a file"]
    fn preview_mods() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/mods");
        let doc: DocumentMut = "[mods.focus-chime]
on = true
granted = [\"windows.read\", \"island\"]

[mods.app-tint]
on = true
granted = [\"windows.read\", \"overlay\"]
".parse().unwrap();
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/preview");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("mods.json"), Value::from(list_in(&examples, &doc)).to_string()).unwrap();
        std::fs::write(out.join("builtins.json"), Value::from(builtins(&DocumentMut::new())).to_string()).unwrap();
    }

    #[test]
    fn every_built_in_feature_has_its_row_in_the_list() {
        let list: Value = serde_json::from_str(include_str!("../../src/settings.json")).unwrap();
        let settings = list["settings"].as_array().unwrap();
        for b in BUILTINS {
            let (page, id) = b.page.split_once('#').unwrap();
            assert!(settings.iter().any(|s| s["page"] == page && s["id"] == id), "{}'s row is \"{}\", which isn't in the list", b.name, b.page);
        }
    }
}
