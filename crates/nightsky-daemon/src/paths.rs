//! Where Project Night Sky keeps its files, and loading the configuration.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use nightsky_engine::vibe_config::LightDark;
use nightsky_engine::{Config, STARTER};
use nightsky_theme::look::{Look, Source};

/// A new install assumes no dial: most people haven't got one. Welcome asks, and a
/// dial that turns up works anyway. A file from before this was asked keeps its dial.
const NEW_INSTALL: &str = "[controls]\ndial = false\n";

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Project Night Sky")
}

/// `%LOCALAPPDATA%\\Project Night Sky`: what stays on this PC.
pub fn local_dir() -> PathBuf {
    env_dir("LOCALAPPDATA")
}

/// `%APPDATA%\\Project Night Sky`: settings, which roam with the user.
pub fn config_dir() -> PathBuf {
    env_dir("APPDATA")
}

pub fn config_file() -> PathBuf {
    config_dir().join("nightsky.toml")
}

/// `%APPDATA%\\Project Night Sky\\themes`: your own themes, a folder each.
pub fn themes_dir() -> PathBuf {
    config_dir().join("themes")
}

/// Windows' light or dark choice for apps.
fn windows_mode() -> nightsky_theme::Mode {
    let key = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    match nightsky_win::registry::dword(key, "AppsUseLightTheme") {
        Some(1) => nightsky_theme::Mode::Light,
        _ => nightsky_theme::Mode::Dark,
    }
}

/// What a whole look takes from a picture with no colour.
pub const GREY: u32 = 0x808080;

/// A colour a look can be drawn from; `all` when all of it follows.
fn colour_from(source: Source, all: bool) -> Option<u32> {
    match source {
        Source::Follow(nightsky_theme::AccentSource::Wallpaper) => crate::vibe::colours::wallpaper().and_then(|k| k.colour.or(all.then_some(GREY))),
        Source::Windows => nightsky_win::system::accent_colour(),
        _ => None,
    }
}

/// The look `appearance` says, among the built-in themes and your own, with
/// `extra` over them.
fn themed(appearance: &nightsky_engine::Appearance, extra: Option<nightsky_theme::Pack>, mode: nightsky_theme::Mode) -> nightsky_theme::Theme {
    let id = appearance.drawn();
    let mut mine = nightsky_theme::store::packs(&themes_dir());
    if let Some(pack) = extra {
        mine.insert(0, pack);
    }
    let look = Look { theme: id, layers: &appearance.layers, source: Source::read(appearance.colour.as_deref().unwrap_or_default()), all: appearance.colour_all, turn: appearance.light_dark() == LightDark::Wallpaper };
    let (theme, problems) = nightsky_theme::look::draw(look, &mine, mode, |source| colour_from(source, appearance.colour_all));
    for p in problems {
        crate::log::warn(format!("theme {id}: {}: {}", p.at, p.message));
    }
    theme
}

/// Light or dark: what was chosen, the time of day's, the wallpaper's, or else what Windows has.
fn mode_from(chosen: LightDark, clock: impl FnOnce() -> Option<nightsky_theme::Mode>, wallpaper: impl FnOnce() -> Option<nightsky_theme::Mode>, windows: impl FnOnce() -> nightsky_theme::Mode) -> nightsky_theme::Mode {
    match chosen {
        LightDark::Light => nightsky_theme::Mode::Light,
        LightDark::Dark => nightsky_theme::Mode::Dark,
        LightDark::Sun | LightDark::Hours { .. } => clock().unwrap_or_else(windows),
        // With no picture, as Windows is.
        LightDark::Wallpaper => wallpaper().unwrap_or_else(windows),
        LightDark::Windows => windows(),
    }
}

/// Light or dark, for these settings.
pub fn mode(config: &Config) -> nightsky_theme::Mode {
    let how = crate::vibe::look(config).light_dark();
    mode_from(how, || crate::vibe::schedule::mode(how, crate::vibe::schedule::Clock::now(config)), || crate::vibe::colours::wallpaper().map(|k| k.mode()), windows_mode)
}

/// Light or dark for what picks the wallpaper by it: with a look that goes
/// by the wallpaper that would go round in circles, so it's Windows' then.
pub fn mode_for_pictures(config: &Config) -> nightsky_theme::Mode {
    if crate::vibe::look(config).light_dark() == LightDark::Wallpaper { windows_mode() } else { mode(config) }
}

/// The theme everything is drawn in.
pub fn theme(config: &Config) -> Arc<nightsky_theme::Theme> {
    let look = crate::vibe::look(config);
    let mut theme = themed(&look, None, mode(config));
    your_styles(&mut theme, &look);
    Arc::new(theme)
}

/// Alt+Tab's and Start's styles are your choice, whatever the theme would pick.
pub(crate) fn your_styles(theme: &mut nightsky_theme::Theme, appearance: &nightsky_engine::Appearance) {
    if let Some(style) = appearance.switcher.as_deref().and_then(nightsky_theme::SwitchStyle::parse) {
        theme.switcher_style = style;
    }
    if let Some(style) = appearance.start.as_deref().and_then(nightsky_theme::StartStyle::parse) {
        theme.start_style = style;
    }
}

/// A theme that isn't saved yet, from the Studio.
pub fn trial_theme(json: &str) -> Option<Arc<nightsky_theme::Theme>> {
    let (pack, _) = nightsky_theme::read_pack(json, "trial");
    let pack = pack?;
    let look = nightsky_engine::Appearance { theme: pack.id.clone(), ..Default::default() };
    Some(Arc::new(themed(&look, Some(pack), windows_mode())))
}

/// `%LOCALAPPDATA%\\Project Night Sky\\pointers`: painted pointers, which can always be painted again.
pub fn pointers_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").join("pointers")
}

/// There while the app runs: see [`crate::log::began`].
pub fn running_mark() -> PathBuf {
    log_file().with_file_name("running")
}

/// Left for a moment when a run hands over to the scheduled task, so that the
/// new run doesn't try the same if the task lands in a job too.
pub fn left_job_mark() -> PathBuf {
    log_file().with_file_name("left-job")
}

/// `%LOCALAPPDATA%\\Project Night Sky\\nightsky.log`.
pub fn log_file() -> PathBuf {
    env_dir("LOCALAPPDATA").join("nightsky.log")
}

/// `%LOCALAPPDATA%\\Project Night Sky\\hidden-windows.bin`: other apps' windows hidden
/// for a moment by window motion, written down before each is hidden, so
/// the guard or the next run can bring them back.
pub fn hidden_file() -> PathBuf {
    env_dir("LOCALAPPDATA").join("hidden-windows.bin")
}

/// The name the hidden-windows table and its change event go by.
pub const HIDDEN_TABLE: &str = "NightSky-hidden-windows";

/// `%LOCALAPPDATA%\\Project Night Sky\\typing.json`: the words typing learned (they stay on this PC).
pub fn typing_file() -> PathBuf {
    env_dir("LOCALAPPDATA").join("typing.json")
}

/// `%LOCALAPPDATA%\\Project Night Sky\\shelf.json`: where the files held on the island's
/// shelf are (their paths only; the files stay where they are).
pub fn shelf_file() -> PathBuf {
    env_dir("LOCALAPPDATA").join("shelf.json")
}

/// What typing learned before; nothing when there is no file yet or it cannot be read.
pub fn load_typing() -> nightsky_engine::TypingMemory {
    fs::read_to_string(typing_file()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub fn save_typing(memory: &nightsky_engine::TypingMemory) -> Result<(), String> {
    let path = typing_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string(memory).map_err(|e| e.to_string())?;
    // Written whole, then moved into place, so a crash never leaves half a file.
    let part = path.with_extension("json.part");
    fs::write(&part, text).map_err(|e| format!("cannot write {}: {e}", part.display()))?;
    fs::rename(&part, &path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Reads the configuration, writing the starter file on first run.
pub fn load_config() -> Result<Config, String> {
    let path = config_file();
    if !path.exists() {
        fs::create_dir_all(config_dir()).map_err(|e| format!("cannot create {}: {e}", config_dir().display()))?;
        fs::write(&path, format!("{STARTER}\n{NEW_INSTALL}")).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let config = Config::parse(&text)?;
    let good = last_good_file();
    if fs::read_to_string(&good).ok().as_deref() != Some(text.as_str()) {
        let _ = fs::write(good, &text);
    }
    Ok(config)
}

/// The newest `nightsky.toml` that loaded, for when one doesn't.
fn last_good_file() -> PathBuf {
    config_file().with_extension("toml.good")
}

/// What to run on when your file doesn't load, rather than losing all of it.
pub fn last_good_config() -> Option<Config> {
    Config::parse(&fs::read_to_string(last_good_file()).ok()?).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mode_is_yours_to_choose_and_otherwise_windows() {
        use nightsky_theme::Mode;
        use nightsky_engine::vibe_config::LightDark;
        let never = || panic!("the clock isn't asked");
        assert_eq!(super::mode_from(LightDark::Light, never, never, || Mode::Dark), Mode::Light);
        assert_eq!(super::mode_from(LightDark::Dark, never, never, || Mode::Light), Mode::Dark);
        assert_eq!(super::mode_from(LightDark::Windows, never, never, || Mode::Light), Mode::Light);
        assert_eq!(super::mode_from(LightDark::Sun, || Some(Mode::Light), never, || Mode::Dark), Mode::Light);
        assert_eq!(super::mode_from(LightDark::Wallpaper, never, || Some(Mode::Light), || Mode::Dark), Mode::Light);
        assert_eq!(super::mode_from(LightDark::Wallpaper, never, || None, || Mode::Light), Mode::Light, "no picture: as Windows is");
    }

    #[test]
    fn your_start_style_beats_the_themes() {
        use nightsky_theme::{StartStyle, SwitchStyle};
        let appearance = |text: &str| nightsky_engine::Config::parse(text).unwrap().appearance;
        let washi = || nightsky_theme::by_id("washi");
        assert_eq!(washi().start_style, StartStyle::Folding);

        let mut theme = washi();
        super::your_styles(&mut theme, &appearance("[appearance]
start = \"hive\"
"));
        assert_eq!(theme.start_style, StartStyle::Hive);
        assert_eq!(theme.switcher_style, washi().switcher_style, "Alt+Tab keeps the theme's");

        let mut theme = washi();
        super::your_styles(&mut theme, &appearance("[appearance]
switcher = \"rail\"
"));
        assert_eq!((theme.switcher_style, theme.start_style), (SwitchStyle::Rail, StartStyle::Folding));

        for unset in ["", "[appearance]
start = \"nonsense\"
"] {
            let mut theme = washi();
            super::your_styles(&mut theme, &appearance(unset));
            assert_eq!(theme, washi(), "{unset:?}");
        }
    }

    #[test]
    fn the_starter_file_changes_nothing() {
        let new_install = nightsky_engine::Config::parse(&format!("{}\n{}", nightsky_engine::STARTER, super::NEW_INSTALL)).unwrap();
        assert!(!new_install.controls.dial, "a new install assumes no dial");
        assert!(nightsky_engine::Config::parse("").unwrap().controls.dial, "an older file keeps its dial");
        let config = nightsky_engine::Config::parse(nightsky_engine::STARTER).unwrap();
        assert_eq!(config.wheels["system"].items.len(), nightsky_engine::Config::defaults().wheels["system"].items.len());
    }
}
