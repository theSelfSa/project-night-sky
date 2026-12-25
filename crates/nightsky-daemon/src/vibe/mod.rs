//! The look as it is now: what `[appearance]` says, unless another is being
//! tried or the plain one was asked for, and what follows it (Windows' light
//! and dark, other apps' colours, sounds).

pub mod colours;
pub mod exports;
pub mod schedule;
pub mod sounds;
pub mod windows_mode;

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use nightsky_engine::{Appearance, Config};
use serde_json::{Value, json};

use crate::paths;

/// How long a look being tried stays before it goes back by itself.
pub const TRY_FOR: Duration = Duration::from_secs(15);

struct Trying {
    look: Appearance,
    until: Instant,
}

static TRYING: Mutex<Option<Trying>> = Mutex::new(None);

fn trying() -> std::sync::MutexGuard<'static, Option<Trying>> {
    TRYING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The look to draw now.
pub fn look(config: &Config) -> Appearance {
    in_force(config.look(), trying().as_ref().map(|t| &t.look), plain())
}

fn in_force(yours: Appearance, tried: Option<&Appearance>, plain: bool) -> Appearance {
    match tried {
        Some(tried) => tried.clone(),
        // Plain Graphite, as light or dark as you have it.
        None if plain => Appearance { theme: "graphite".into(), mode: yours.mode, light_from: yours.light_from, dark_from: yours.dark_from, pointers: yours.pointers, ui_scale: yours.ui_scale, ..Appearance::default() },
        None => yours,
    }
}

/// Draws `look` from now on, for [`TRY_FOR`]; nothing is written.
pub fn try_look(look: Appearance) {
    *trying() = Some(Trying { look, until: Instant::now() + TRY_FOR });
}

/// Back to the look in the file. Says whether one was being tried.
pub fn end_try() -> bool {
    trying().take().is_some()
}

/// The file now says what was being tried: it was kept.
pub fn kept(config: &Config) {
    let mut t = trying();
    if t.as_ref().is_some_and(|t| t.look == config.look()) {
        *t = None;
    }
}

pub fn being_tried() -> bool {
    trying().is_some()
}

/// What Settings can't know by itself, for drawing its own window the same:
/// whether it's dark now, the wallpaper's colour, and whether the wallpaper
/// asks for dark. Says whether that's news.
pub fn tell_settings(mode: nightsky_theme::Mode, theme: &nightsky_theme::Theme) -> bool {
    static TOLD: Mutex<String> = Mutex::new(String::new());
    let key = colours::last();
    let wallpaper = key.filter(|_| theme.accent_from == Some(nightsky_theme::AccentSource::Wallpaper)).and_then(|k| k.colour.or(theme.accent_all.then_some(paths::GREY)));
    let now = json!({ "dark": mode == nightsky_theme::Mode::Dark, "wallpaper": wallpaper.map(nightsky_theme::hex), "wallpaper_dark": key.map(|k| k.dark), "plain": plain() }).to_string();
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if *told == now || cfg!(test) {
        return false;
    }
    let _ = write_whole(&paths::local_dir().join("look-now.json"), now.as_bytes());
    *told = now;
    true
}

/// There while the plain look is on, so it outlives a restart: a look that
/// can't be read must not come back by itself.
fn plain_mark() -> std::path::PathBuf {
    paths::local_dir().join("plain-look")
}

pub fn plain() -> bool {
    !cfg!(test) && plain_mark().exists()
}

pub fn set_plain(on: bool) {
    let mark = plain_mark();
    let done = if on { std::fs::create_dir_all(paths::local_dir()).and_then(|()| std::fs::write(&mark, "")) } else { std::fs::remove_file(&mark) };
    if let Err(e) = done
        && on
    {
        crate::log::warn(format!("plain look: {e}"));
    }
}

/// Replaces a file whole, so a crash never leaves half of it.
pub fn write_whole(path: &std::path::Path, text: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, text)?;
    std::fs::rename(&part, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// For `nightsky status` and Settings.
pub fn status_json(config: &Config) -> Value {
    let left = trying().as_ref().map(|t| t.until.saturating_duration_since(Instant::now()).as_secs());
    json!({
        "trying_s": left,
        "plain": plain(),
        "dark": paths::mode(config) == nightsky_theme::Mode::Dark,
        "wallpaper": colours::last().and_then(|k| k.colour).map(nightsky_theme::hex),
        "windows_mode": windows_mode::status(),
        "exports": exports::status(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tried_look_goes_first_then_the_plain_one_then_yours() {
        let yours = Config::parse("[appearance]\ntheme = \"washi\"\nmode = \"light\"\nglass = true\ncolour = \"windows\"\n[appearance.layers]\nmotion = \"sumi\"\n").unwrap().look();
        let tried = Appearance { theme: "phosphor".into(), ..Appearance::default() };
        assert_eq!(in_force(yours.clone(), None, false), yours);
        assert_eq!(in_force(yours.clone(), Some(&tried), true), tried, "a try shows, even over the plain look");
        let plain = in_force(yours.clone(), None, true);
        assert_eq!((plain.drawn(), plain.mode.as_deref()), ("graphite", Some("light")));
        assert!(plain.colour.is_none() && plain.layers.is_empty());
    }

    #[test]
    fn a_file_is_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("nightsky-vibe-{}", std::process::id()));
        let file = dir.join("a").join("b.json");
        write_whole(&file, b"one").unwrap();
        write_whole(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
