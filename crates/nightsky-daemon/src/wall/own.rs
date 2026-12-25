//! What one wallpaper keeps of its own, from the picker's This wallpaper
//! page: the transition it comes in with and how it fills the screen. One
//! small file per picture, kept by its content key (as cutouts are, so a
//! renamed or moved picture keeps it): `%LOCALAPPDATA%\Project Night Sky\wallpapers\
//! <key>.json`. A picture with nothing of its own has no file.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::effects::{self, Effect};
use super::fit::Fit;

/// A wallpaper's own choices; none of either is the usual one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The transition it comes in with.
    pub effect: Option<Effect>,
    pub fit: Option<Fit>,
}

pub fn dir() -> PathBuf {
    crate::paths::local_dir().join("wallpapers")
}

/// A content key as a file name (keys may hold ':').
fn file(dir: &Path, key: &str) -> PathBuf {
    let stem: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    dir.join(format!("{stem}.json"))
}

pub fn read_in(dir: &Path, key: &str) -> Own {
    let m = record(&file(dir, key));
    let text = |k: &str| m.get(k).and_then(Value::as_str);
    // Older records name Project Night Sky's own transition ids: skwd's of the same
    // name where there is one, else Project Night Sky's.
    Own { effect: text("effect").and_then(effects::read).or_else(|| text("transition").and_then(effects::read)), fit: text("fit").and_then(Fit::from_name) }
}

/// The record as it stands on disk (empty when there is none).
fn record(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

/// Writes `own` over the record, keeping what else it holds; a record left
/// with nothing goes.
pub fn write_in(dir: &Path, key: &str, own: &Own) -> std::io::Result<()> {
    let path = file(dir, key);
    let mut m = record(&path);
    m.remove("transition");
    match own.effect {
        Some(e) => m.insert("effect".into(), e.name().into()),
        None => m.remove("effect"),
    };
    match own.fit {
        Some(f) => m.insert("fit".into(), f.name().into()),
        None => m.remove("fit"),
    };
    save(dir, &path, m)
}

fn save(dir: &Path, path: &Path, m: Map<String, Value>) -> std::io::Result<()> {
    if m.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default())?;
    std::fs::rename(&tmp, path)
}

/// The usual fit's file: no content key makes this name.
fn usual_file(dir: &Path) -> PathBuf {
    dir.join("usual-fit.json")
}

/// The fit Windows had before a picture's own fit first replaced it, while
/// one is kept.
pub fn usual_in(dir: &Path) -> Option<Fit> {
    let t = std::fs::read_to_string(usual_file(dir)).ok()?;
    serde_json::from_str::<Value>(&t).ok()?["fit"].as_str().and_then(Fit::from_name)
}

pub fn keep_usual_in(dir: &Path, fit: Option<Fit>) -> std::io::Result<()> {
    let path = usual_file(dir);
    let Some(fit) = fit else {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::json!({ "fit": fit.name() }).to_string())?;
    std::fs::rename(&tmp, &path)
}

pub fn usual() -> Option<Fit> {
    usual_in(&dir())
}

pub fn keep_usual(fit: Option<Fit>) {
    if let Err(e) = keep_usual_in(&dir(), fit) {
        crate::log::warn(format!("the usual wallpaper fit not kept: {e}"));
    }
}

/// What a set asks Windows for as the fit (none leaves Windows' own), and
/// the usual fit kept after it.
///
/// A picture with a fit of its own gets it, and the fit Windows had before
/// (`before`, under a copy shown with Fill, else Windows' own) is kept as
/// the usual one unless one is kept already: Windows' fit then is the last
/// picture's own, not the usual. A picture with none gets the user's fit,
/// else that usual one, else the one from before copies, and the usual one
/// goes: so one picture's fit never stays on the next, a Wallpaper Engine
/// item's still included.
pub fn fit_for_set(own: Option<Fit>, look: Option<Fit>, usual: Option<Fit>, before: Option<Fit>, shell: Fit) -> (Option<Fit>, Option<Fit>) {
    match own {
        Some(f) => (Some(f), usual.or(Some(before.unwrap_or(shell)))),
        None => (look.or(usual).or(before), None),
    }
}

/// What the picture (a file or `we:<id>`, as chosen) keeps of its own.
pub fn of(original: &str) -> Own {
    crate::desk::cutout::key_of(original).map(|k| read_in(&dir(), &k)).unwrap_or_default()
}

/// Changes what the picture keeps, by `edit`; false if it couldn't be kept.
pub fn change(original: &str, edit: impl FnOnce(&mut Own)) -> bool {
    let Some(key) = crate::desk::cutout::key_of(original) else { return false };
    let dir = dir();
    let mut own = read_in(&dir, &key);
    edit(&mut own);
    match write_in(&dir, &key, &own) {
        Ok(()) => true,
        Err(e) => {
            crate::log::warn(format!("wallpaper's own choices not kept: {e}"));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wallpapers_own_choices_are_kept_by_its_content_and_go_when_cleared() {
        let dir = std::env::temp_dir().join(format!("nightsky-wall-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = "we:123:abc";
        assert_eq!(read_in(&dir, key), Own::default(), "nothing kept yet");
        let own = Own { effect: Some(Effect::Skwd("sand-galaxy")), fit: Some(Fit::Centre) };
        write_in(&dir, key, &own).unwrap();
        assert_eq!(read_in(&dir, key), own);
        assert!(file(&dir, key).ends_with("we_123_abc.json"), "a key with ':' is a file name");
        write_in(&dir, key, &Own { effect: None, fit: Some(Fit::Fit) }).unwrap();
        assert_eq!(read_in(&dir, key), Own { effect: None, fit: Some(Fit::Fit) });
        write_in(&dir, key, &Own::default()).unwrap();
        assert!(!file(&dir, key).exists(), "nothing of its own: no file");
        // A file that won't read is nothing of its own.
        std::fs::write(file(&dir, "bad"), "{ not json").unwrap();
        assert_eq!(read_in(&dir, "bad"), Own::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_older_record_reads_by_skwds_name_and_is_written_anew() {
        let dir = std::env::temp_dir().join(format!("nightsky-wall-effect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = |t: &str| std::fs::write(file(&dir, "k"), format!(r#"{{"transition":"{t}","fit":"centre","more":1}}"#)).unwrap();
        old("iris");
        assert_eq!(read_in(&dir, "k"), Own { effect: Some(Effect::Skwd("iris")), fit: Fit::from_name("centre") });
        old("ink-bleed");
        let own = read_in(&dir, "k");
        assert_eq!(own.effect, Some(Effect::NightSky(nightsky_theme::WallTransition::InkBleed)));
        write_in(&dir, "k", &own).unwrap();
        let m = record(&file(&dir, "k"));
        assert!(m["effect"] == "nightsky:ink-bleed" && !m.contains_key("transition") && m["more"] == 1, "{m:?}");
        assert_eq!(read_in(&dir, "k"), own);
        // A name nothing knows is none.
        std::fs::write(file(&dir, "k"), r#"{"effect":"nonsense"}"#).unwrap();
        assert_eq!(read_in(&dir, "k"), Own::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The live bug: Fill as Windows' fit, B set with its own Centre, then
    /// C with none stayed centred, and so did a Wallpaper Engine item's still.
    #[test]
    fn a_pictures_own_fit_goes_back_to_the_usual_one_on_the_next() {
        let dir = std::env::temp_dir().join(format!("nightsky-wall-usual-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // B, its own Centre: Windows' Fill is kept as the usual fit.
        let (send, usual) = fit_for_set(Some(Fit::Centre), None, usual_in(&dir), None, Fit::Fill);
        assert_eq!((send, usual), (Some(Fit::Centre), Some(Fit::Fill)));
        keep_usual_in(&dir, usual).unwrap();
        // D, its own Fit: Windows shows B's Centre now, which is not the usual.
        let (send, usual) = fit_for_set(Some(Fit::Fit), None, usual_in(&dir), None, Fit::Centre);
        assert_eq!((send, usual), (Some(Fit::Fit), Some(Fit::Fill)), "the first usual stays");
        keep_usual_in(&dir, usual).unwrap();
        // C, none of its own: Fill comes back and the usual goes.
        let (send, usual) = fit_for_set(None, None, usual_in(&dir), None, Fit::Fit);
        assert_eq!((send, usual), (Some(Fit::Fill), None));
        keep_usual_in(&dir, usual).unwrap();
        assert!(!usual_file(&dir).exists(), "nothing kept once given back");
        // Then a Wallpaper Engine item (none of its own): Windows' own stays.
        assert_eq!(fit_for_set(None, None, usual_in(&dir), None, Fit::Fill), (None, None));
        // After own Centre, a Wallpaper Engine item gets the usual fit back too.
        let (_, usual) = fit_for_set(Some(Fit::Centre), None, None, None, Fit::Fill);
        assert_eq!(fit_for_set(None, None, usual, None, Fit::Centre), (Some(Fit::Fill), None));
        // Under a copy (shown with Fill) the usual is the fit from before copies.
        assert_eq!(fit_for_set(Some(Fit::Centre), None, None, Some(Fit::Span), Fit::Fill), (Some(Fit::Centre), Some(Fit::Span)));
        // The user's fit in Settings wins over the usual one.
        assert_eq!(fit_for_set(None, Some(Fit::Stretch), Some(Fit::Fill), None, Fit::Centre), (Some(Fit::Stretch), None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
