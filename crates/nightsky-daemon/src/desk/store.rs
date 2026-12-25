//! `%LOCALAPPDATA%\Project Night Sky\desk\widgets.json`: each screen's widgets and the
//! desktops saved by name, written whole (a temporary file and a rename) by
//! the desk alone. A file that won't read is set aside as
//! `widgets.json.bad`, so a bad edit never stops the widgets. The first time
//! there's none, the arrangement Project Night Sky had before (`layouts.json`, which is
//! left as it is) is moved over.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nightsky_widgets::file::File;
use nightsky_widgets::moving::{self, Before};

/// `%LOCALAPPDATA%\Project Night Sky\desk`.
pub fn dir() -> PathBuf {
    crate::paths::local_dir().join("desk")
}

pub fn file_in(dir: &Path) -> PathBuf {
    dir.join("widgets.json")
}

/// What `[desk]` and the theme said of widgets before there was one list.
#[derive(Clone, Default)]
pub struct Was {
    pub on: Vec<String>,
    pub styles: BTreeMap<String, String>,
    pub seconds: bool,
    pub hour24: Option<bool>,
    pub theme: String,
    pub clock: String,
}

/// The widgets kept in `dir`; the old arrangement's, moved over and saved,
/// where there are none yet. `sizes`: the screens', in DIPs, by id.
pub fn load(dir: &Path, was: &Was, sizes: &BTreeMap<String, (f32, f32)>) -> File {
    let path = file_in(dir);
    match std::fs::read_to_string(&path) {
        Ok(text) => match File::read(&text) {
            Ok((f, left)) => {
                if !left.is_empty() {
                    crate::log::warn(format!("desk: left out of the widgets, not readable: {}", left.join(", ")));
                    let _ = std::fs::copy(&path, path.with_extension("json.bad"));
                }
                return f;
            }
            Err(e) => {
                crate::log::warn(format!("desk: {} won't read ({e}); set aside as .bad", path.display()));
                let _ = std::fs::rename(&path, path.with_extension("json.bad"));
            }
        },
        // There, but not to be read now: never written over.
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            crate::log::warn(format!("desk: {} can't be opened ({e})", path.display()));
            return File::default();
        }
        Err(_) => {}
    }
    let old = std::fs::read_to_string(dir.join("layouts.json")).ok();
    let names = |id: &str| {
        let t = nightsky_theme::by_id(id);
        if t.id == id { t.name } else { id.to_string() }
    };
    let f = moving::over(old.as_deref(), &Before { on: &was.on, styles: &was.styles, seconds: was.seconds, hour24: was.hour24, theme: &was.theme, clock: &was.clock, names: &names, sizes });
    crate::log::info(format!("desk: widgets moved over: {} screens, {} saved desktops", f.screens.len().max(f.shapes.len()), f.saved.len()));
    if let Err(e) = save(dir, &f) {
        crate::log::warn(format!("desk: widgets not saved ({e})"));
    }
    f
}

pub fn save(dir: &Path, f: &File) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::everyday::state::write_whole(&file_in(dir), f.write().as_bytes())
}

/// Writes `[desk] on = true` into the settings, the rest as it was.
pub fn switch_on(config: &Path) -> Result<(), String> {
    let text = match std::fs::read_to_string(config) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let text = switched_on(&text)?;
    crate::everyday::state::write_whole(config, text.as_bytes()).map_err(|e| e.to_string())
}

fn switched_on(text: &str) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("nightsky.toml: {e}"))?;
    let desk = doc.entry("desk").or_insert(toml_edit::table());
    desk.as_table_like_mut().ok_or("nightsky.toml: [desk] isn't a table")?.insert("on", toml_edit::value(true));
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_on_leaves_the_other_settings_alone() {
        let text = "# mine\n[island]\nenabled = true # yes\n\n[desk]\non = false\nidle = false\n";
        assert_eq!(switched_on(text).unwrap(), text.replace("on = false", "on = true"));
        assert!(switched_on("").unwrap().contains("[desk]\non = true"));
        assert!(switched_on("desk = 3").is_err());
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nightsky-desk-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn was() -> Was {
        Was { on: vec!["clock".into(), "weather".into()], theme: "ghost".into(), ..Was::default() }
    }

    #[test]
    fn the_old_arrangement_moves_over_once_and_is_left_alone() {
        let d = temp("moves");
        let old = r#"{"version":1,"screens":{"ghost|D1":[{"widget":"clock","zone":"bottom-left","offset":[0,0],"scale":1.0,"hidden":true}]}}"#;
        std::fs::write(d.join("layouts.json"), old).unwrap();
        let sizes = [("D1".to_string(), (2048.0, 1280.0))].into();
        let f = load(&d, &was(), &sizes);
        let kinds: Vec<&str> = f.screens["D1"].items.iter().map(|i| i.kind.as_str()).collect();
        assert_eq!(kinds, ["clock/date", "weather/now"], "what the settings said was on is there, hidden or not");
        assert_eq!(std::fs::read_to_string(d.join("layouts.json")).unwrap(), old);
        // From now on the settings of before say nothing.
        assert_eq!(load(&d, &Was::default(), &sizes), f);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_file_is_set_aside() {
        let d = temp("bad");
        std::fs::write(file_in(&d), "{ not json").unwrap();
        let f = load(&d, &was(), &BTreeMap::new());
        assert!(d.join("widgets.json.bad").exists() && file_in(&d).exists());
        assert_eq!(f.shapes["landscape"].items.len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
