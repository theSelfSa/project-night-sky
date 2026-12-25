//! Settings' side of the Windhawk import: reads Windhawk's mods (only read,
//! never written), lists each setting with the Project Night Sky setting it becomes
//! (`nightsky_engine::windhawk::plan`), and writes only the rows ticked. That
//! the import ran is kept beside nightsky.toml, so it isn't offered as new
//! again; it can always be run again by hand.

use std::path::{Path, PathBuf};

use nightsky_engine::Config;
use nightsky_engine::windhawk::{self, Found, Raw};
use serde_json::{Value, json};
use toml_edit::DocumentMut;

/// Where the record of the last import is kept.
fn record_file() -> PathBuf {
    crate::config::path().with_file_name("windhawk-import.json")
}

/// Windhawk's mods as the engine reads them.
fn found() -> Option<Vec<Found>> {
    let mods = nightsky_win::windhawk::mods()?;
    Some(
        mods.into_iter()
            .map(|m| Found {
                id: m.id,
                on: !m.disabled,
                version: m.version,
                settings: m
                    .settings
                    .into_iter()
                    .map(|(k, v)| {
                        let v = match v {
                            nightsky_win::windhawk::Value::Number(n) => Raw::Number(n),
                            nightsky_win::windhawk::Value::Text(t) => Raw::Text(t),
                        };
                        (k, v)
                    })
                    .collect(),
            })
            .collect(),
    )
}

/// The Windhawk mods Project Night Sky knows that are on now (read only).
pub fn on_now() -> Vec<&'static str> {
    windhawk::ids().filter(|id| nightsky_win::window_motion::windhawk_on(id)).collect()
}

/// What the import sheet shows: whether Windhawk is there, every mod with its
/// rows against Project Night Sky's settings now, and when the import last ran.
pub fn scan(doc: &DocumentMut) -> Value {
    scan_of(found(), doc, &record_file())
}

fn scan_of(found: Option<Vec<Found>>, doc: &DocumentMut, record: &Path) -> Value {
    let Some(found) = found else { return json!({ "installed": false }) };
    let config = Config::parse(&doc.to_string()).unwrap_or_else(|_| Config::defaults());
    let on: Vec<&str> = found.iter().filter(|f| f.on).map(|f| f.id.as_str()).collect();
    json!({
        "installed": true,
        "mods": windhawk::plan(&found, &config),
        "held": windhawk::held(&on),
        "record": read_record(record),
    })
}

fn read_record(path: &Path) -> Value {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

/// Writes the rows picked (`<mod>/<row id>`), each from a fresh read of
/// Windhawk's key, and keeps the record. A row that's gone or carries
/// nothing is passed over. Returns how many settings were written.
pub fn import(doc: &mut DocumentMut, picks: &[String]) -> Result<usize, String> {
    let found = found().ok_or("Windhawk isn't installed")?;
    import_of(&found, doc, picks, &record_file())
}

fn import_of(found: &[Found], doc: &mut DocumentMut, picks: &[String], record: &Path) -> Result<usize, String> {
    let config = Config::parse(&doc.to_string()).map_err(|e| e.to_string())?;
    let plans = windhawk::plan(found, &config);
    let mut written = 0;
    for pick in picks {
        let Some((mod_id, row_id)) = pick.split_once('/') else { continue };
        let Some(row) = plans.iter().find(|p| p.id == mod_id).and_then(|p| p.rows.iter().find(|r| r.id == row_id)) else { continue };
        let Some(change) = &row.to else { continue };
        let value = serde_json::to_value(&change.value).map_err(|e| e.to_string())?;
        match change.path.as_slice() {
            // A key of the keyboard map: saved as Keys saves it, checked the same.
            [controls, map, keys] if controls == "controls" && map == "map" => crate::config::set_mapping(doc, "", keys, Some(&value))?,
            path => crate::config::set_value(doc, path, Some(&value))?,
        }
        written += 1;
    }
    // What was written must still read as Project Night Sky's settings.
    Config::parse(&doc.to_string()).map_err(|e| format!("the import would leave nightsky.toml unreadable: {e}"))?;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mods: Vec<&str> = plans.iter().filter(|p| picks.iter().any(|k| k.split_once('/').is_some_and(|(m, _)| m == p.id))).map(|p| p.id.as_str()).collect();
    let note = json!({ "at": at, "written": written, "mods": mods });
    std::fs::write(record, note.to_string()).map_err(|e| format!("{}: {e}", record.display()))?;
    Ok(written)
}

/// A made-up mod: its name, whether it's on, and its settings.
#[cfg(test)]
type MadeUp<'a> = (&'a str, bool, &'a [(&'a str, Raw)]);

/// Plans for the browser preview, from made-up mods.
#[cfg(test)]
pub fn made_up() -> Vec<Found> {
    let mods: [MadeUp; 5] = [
        (
            "windows-animations",
            true,
            &[
                ("minimize_restore.minimize_animation", Raw::Number(1)),
                ("minimize_restore.effect_style", Raw::Text("windows10".into())),
                ("minimize_restore.duration_ms", Raw::Number(420)),
                ("minimize_restore.gpu_acceleration", Raw::Number(1)),
                ("close.close_animation", Raw::Number(1)),
                ("close.effect_style", Raw::Text("tv_off".into())),
                ("close.duration_ms", Raw::Number(700)),
                ("close.shatter_block_size", Raw::Number(6)),
                ("window_switch.switch_animation", Raw::Number(1)),
            ],
        ),
        (
            "slick-window-arrangement",
            false,
            &[("SnapWindowsWhenDragging", Raw::Number(1)), ("SnapWindowsDistance", Raw::Number(30)), ("KeysToDisableSnapping.Ctrl", Raw::Number(1)), ("KeysToDisableSnapping.Alt", Raw::Number(0)), ("KeysToDisableSnapping.Shift", Raw::Number(0)), ("SlidingAnimationSlowdown", Raw::Number(12))],
        ),
        (
            "translucent-windows",
            false,
            &[
                ("BackgroundEffects.type", Raw::Text("mica".into())),
                ("BackgroundEffects.AccentBlurBehind", Raw::Text("40102030".into())),
                ("RenderingMod.ThemeBackground", Raw::Number(1)),
                ("RuledPrograms[0].target", Raw::Text("notepad.exe".into())),
                ("RuledPrograms[0].BackgroundEffects.type", Raw::Text("none".into())),
            ],
        ),
        ("taskbar-icon-size", false, &[("TaskbarHeight", Raw::Number(56)), ("IconSize", Raw::Number(32)), ("TaskbarButtonWidth", Raw::Number(52)), ("IconSizeSmall", Raw::Number(16))]),
        ("dynamic-island-for-windows", false, &[("Appearance.Position", Raw::Text("top-left".into())), ("Modules.Lyrics", Raw::Number(1)), ("Modules.GameOverlay", Raw::Number(1)), ("Themes.ThemePreset", Raw::Text("nord".into()))]),
    ];
    mods.iter()
        .map(|(id, on, settings)| Found { id: id.to_string(), on: *on, version: "1.0".into(), settings: settings.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> PathBuf {
        std::env::temp_dir().join(format!("nightsky-windhawk-import-{}-{:?}.json", std::process::id(), std::thread::current().id()))
    }

    #[test]
    fn nothing_is_offered_without_windhawk() {
        assert_eq!(scan_of(None, &DocumentMut::new(), &record()), json!({ "installed": false }));
    }

    #[test]
    fn only_the_rows_ticked_are_written_and_the_record_kept() {
        let path = record();
        let _ = std::fs::remove_file(&path);
        let found = made_up();
        let mut doc = DocumentMut::new();
        let scan = scan_of(Some(found.clone()), &doc, &path);
        assert_eq!(scan["record"], Value::Null, "not run yet");
        assert_eq!(scan["held"]["nightsky-window-motion"], json!(["windows-animations"]), "the one on in Windhawk");
        let rows = |id: &str| scan["mods"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()["rows"].as_array().unwrap().clone();
        let row = |id: &str, path: &str| rows(id).into_iter().find(|r| r["to"]["path"].as_array().is_some_and(|p| p.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(".") == path)).unwrap()["id"].as_str().unwrap().to_string();
        let picks = [
            format!("windows-animations/{}", row("windows-animations", "motion.close")),
            format!("windows-animations/{}", row("windows-animations", "motion.minimize_ms")),
            format!("translucent-windows/{}", row("translucent-windows", "glass.apps.notepad.exe.on")),
            format!("taskbar-icon-size/{}", row("taskbar-icon-size", "dock.height")),
            // Gone, or carrying nothing: passed over.
            "taskbar-icon-size/99:nothing".to_string(),
            "not-a-pick".to_string(),
        ];
        let written = import_of(&found, &mut doc, &picks, &path).unwrap();
        assert_eq!(written, 4);
        let text = doc.to_string();
        let config = Config::parse(&text).unwrap();
        assert_eq!((config.motion.close.as_str(), config.motion.minimize_ms, config.dock.height), ("tv", 420, 56));
        assert_eq!(config.glass.apps["notepad.exe"].on, Some(false));
        // What wasn't ticked stays as Project Night Sky had it.
        assert_eq!(config.motion.minimize, Config::defaults().motion.minimize);
        assert_eq!(config.dock.icon, Config::defaults().dock.icon);
        assert!(!text.contains("snap"), "{text}");
        let record = read_record(&path);
        assert_eq!(record["written"], 4);
        assert_eq!(record["mods"], json!(["windows-animations", "translucent-windows", "taskbar-icon-size"]));
        // Run again by hand: the sheet now shows those as already so.
        let again = scan_of(Some(found), &doc, &path);
        assert_eq!(again["record"]["written"], 4);
        let close = again["mods"][0]["rows"].as_array().unwrap().iter().find(|r| r["to"]["path"] == json!(["motion", "close"])).unwrap().clone();
        assert_eq!(close["to"]["same"], true);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_hotkey_is_saved_as_keys_saves_it() {
        let path = record();
        let found = vec![Found {
            id: "dynamic-island-for-windows".into(),
            on: false,
            version: "1.0".into(),
            settings: [("Shortcuts.HideShowHotkeyEnabled", Raw::Number(1)), ("Shortcuts.HideShowModifiers", Raw::Text("ctrl_shift".into())), ("Shortcuts.HideShowKey", Raw::Text("I".into()))].into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }];
        let mut doc = DocumentMut::new();
        let plans = windhawk::plan(&found, &Config::defaults());
        let id = plans[0].rows.iter().find(|r| r.to.is_some()).unwrap().id.clone();
        assert_eq!(import_of(&found, &mut doc, &[format!("dynamic-island-for-windows/{id}")], &path).unwrap(), 1);
        let config = Config::parse(&doc.to_string()).unwrap();
        assert!(config.controls.map.contains_key("ctrl+shift+i"), "{doc}");
        let _ = std::fs::remove_file(&path);
    }

    /// Writes the import sheet the browser preview shows, from made-up mods.
    /// Put it in `apps/settings/preview` beside `model.json`.
    #[test]
    #[ignore = "writes a file"]
    fn preview_windhawk() {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/preview");
        std::fs::create_dir_all(&out).unwrap();
        let mut scan = scan_of(Some(made_up()), &DocumentMut::new(), &out.join("no-record.json"));
        scan["record"] = Value::Null;
        std::fs::write(out.join("windhawk.json"), scan.to_string()).unwrap();
    }
}
