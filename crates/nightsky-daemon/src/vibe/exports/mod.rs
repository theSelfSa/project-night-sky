//! Other apps in Project Night Sky's colours, each off until asked for: a colour scheme
//! for Windows Terminal, a marked part of VS Code's settings, a theme in
//! Windows' own list. Each writes only what's its own, and turning it off
//! leaves things as they were.

mod vscode;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nightsky_engine::vibe_config::ExportSettings;
use nightsky_theme::{Scheme, Theme, hex};
use serde_json::{Value, json};

/// A look still being chosen isn't written to three apps at every step.
const SETTLE: Duration = Duration::from_secs(2);
/// Says in a file that Project Night Sky made it.
const OURS: &str = "Made by Project Night Sky";

/// Where everything is, so that a test has a world of its own.
pub struct Roots {
    /// %LOCALAPPDATA% and %APPDATA%.
    pub local: PathBuf,
    pub roaming: PathBuf,
    /// What Project Night Sky keeps of it: what's on, what it wrote, your files as they were.
    pub kept: PathBuf,
}

impl Roots {
    fn real() -> Option<Self> {
        let dir = |v: &str| std::env::var_os(v).map(PathBuf::from);
        Some(Self { local: dir("LOCALAPPDATA")?, roaming: dir("APPDATA")?, kept: crate::paths::local_dir().join("exports") })
    }
}

/// What the apps get: the colours, and whether they're dark.
#[derive(Clone, PartialEq)]
struct Wants {
    on: ExportSettings,
    theme: Arc<Theme>,
    dark: bool,
}

struct State {
    /// What was last asked for.
    wants: Option<Wants>,
    /// A thread is waiting to write it.
    writing: bool,
    said: BTreeMap<&'static str, String>,
}

static STATE: Mutex<State> = Mutex::new(State { wants: None, writing: false, said: BTreeMap::new() });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How each went: "on", or why not.
pub fn status() -> Value {
    json!(state().said)
}

/// The apps asked for follow this look, a moment after it settles.
pub fn follow(on: ExportSettings, theme: &Arc<Theme>, dark: bool) {
    let Some(roots) = Roots::real() else { return };
    let mut s = state();
    let wants = Wants { on, theme: theme.clone(), dark };
    if s.wants.as_ref() == Some(&wants) || (!on.any() && !s.writing && !roots.kept.join("on.json").exists()) {
        return;
    }
    s.wants = Some(wants);
    if std::mem::replace(&mut s.writing, true) {
        return;
    }
    drop(s);
    let started = std::thread::Builder::new().name("nightsky-exports".into()).spawn(move || {
        loop {
            std::thread::sleep(SETTLE);
            let Some(wants) = state().wants.clone() else { break };
            let said = apply(&roots, wants.on, &wants.theme, wants.dark);
            for (app, how) in said.iter().filter(|(_, how)| *how != "on") {
                crate::log::warn(format!("colours for {app}: {how}"));
            }
            let mut s = state();
            s.said = said;
            if s.wants.as_ref() == Some(&wants) {
                s.writing = false;
                break;
            }
        }
    });
    if started.is_err() {
        state().writing = false;
    }
}

/// Takes everything back out, now: Project Night Sky is being removed.
pub fn let_go() {
    if let Some(roots) = Roots::real().filter(|r| r.kept.join("on.json").exists()) {
        apply(&roots, ExportSettings::default(), &nightsky_theme::by_id("graphite"), true);
    }
}

type Step<'a> = &'a dyn Fn() -> Result<(), String>;

fn apply(roots: &Roots, on: ExportSettings, theme: &Theme, dark: bool) -> BTreeMap<&'static str, String> {
    let scheme = theme.scheme();
    let mut said = BTreeMap::new();
    let on_file = roots.kept.join("on.json");
    let was: ExportSettings = std::fs::read_to_string(&on_file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    // Written down first, so a stop halfway still gets cleaned up.
    save_on(&on_file, ExportSettings { terminal: on.terminal || was.terminal, vscode: on.vscode || was.vscode, windows_theme: on.windows_theme || was.windows_theme });
    let mut one = |app: &'static str, on: bool, was: bool, write: Step, remove: Step| -> bool {
        if !on && !was {
            return false;
        }
        match if on { write() } else { remove() } {
            Ok(()) => {
                if on {
                    said.insert(app, "on".to_string());
                }
                on
            }
            // What couldn't come out yet is tried again the next time.
            Err(e) => {
                said.insert(app, e);
                true
            }
        }
    };
    let terminal = roots.local.join("Microsoft\\Windows Terminal\\Fragments\\Project Night Sky\\nightsky.json");
    let windows = roots.local.join("Microsoft\\Windows\\Themes\\Project Night Sky.theme");
    let now = ExportSettings {
        terminal: one("terminal", on.terminal, was.terminal, &|| whole(&terminal, &terminal_fragment(&scheme)), &|| gone(&terminal)),
        vscode: one("vscode", on.vscode, was.vscode, &|| vscode::write(roots, &scheme, theme), &|| vscode::remove(roots)),
        windows_theme: one("windows_theme", on.windows_theme, was.windows_theme, &|| whole(&windows, &windows_theme(theme, dark)), &|| gone(&windows)),
    };
    save_on(&on_file, now);
    said
}

fn save_on(file: &Path, on: ExportSettings) {
    if !on.any() {
        let _ = std::fs::remove_file(file);
        return;
    }
    if let Err(e) = serde_json::to_vec(&on).map_err(std::io::Error::from).and_then(|t| super::write_whole(file, &t)) {
        crate::log::warn(format!("exports: {e}"));
    }
}

/// A file that's all Project Night Sky's: written whole, unless something else has its name.
fn whole(file: &Path, text: &str) -> Result<(), String> {
    match std::fs::read_to_string(file) {
        Ok(there) if there == text => return Ok(()),
        Ok(there) if !there.contains(OURS) => return Err(format!("{} isn't Project Night Sky's, left alone", file.display())),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{} can't be read ({e}), left alone", file.display())),
        _ => {}
    }
    super::write_whole(file, text.as_bytes()).map_err(|e| format!("{}: {e}", file.display()))
}

fn gone(file: &Path) -> Result<(), String> {
    match std::fs::read_to_string(file) {
        Ok(there) if there.contains(OURS) => std::fs::remove_file(file).map_err(|e| format!("{}: {e}", file.display()))?,
        _ => return Ok(()),
    }
    // Its folder was made for it: an empty one goes too, any other stays.
    if file.parent().and_then(Path::file_name).is_some_and(|n| n == "Project Night Sky") {
        let _ = file.parent().map(std::fs::remove_dir);
    }
    Ok(())
}

const NAMES: [&str; 16] = ["black", "red", "green", "yellow", "blue", "purple", "cyan", "white", "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue", "brightPurple", "brightCyan", "brightWhite"];

/// A fragment: Windows Terminal reads these beside its own settings, which
/// are never touched.
fn terminal_fragment(s: &Scheme) -> String {
    let mut scheme = json!({ "name": "Project Night Sky", "background": hex(s.background), "foreground": hex(s.foreground), "cursorColor": hex(s.cursor), "selectionBackground": hex(s.selection) });
    for (name, c) in NAMES.iter().zip(s.colours) {
        scheme[*name] = json!(hex(c));
    }
    // Terminal reads comments in its JSON.
    format!("// {OURS}, and made again when its look changes.\n{}\n", serde_json::to_string_pretty(&json!({ "schemes": [scheme] })).unwrap_or_default())
}

/// Windows' own kind of theme file: its accent, light or dark, and nothing
/// about the wallpaper, sounds or pointers.
fn windows_theme(t: &Theme, dark: bool) -> String {
    let mode = if dark { "Dark" } else { "Light" };
    [
        &format!("; {OURS}, and made again when its look changes."),
        "[Theme]",
        "DisplayName=Project Night Sky",
        "",
        "[VisualStyles]",
        "Path=%SystemRoot%\\resources\\themes\\Aero\\Aero.msstyles",
        "ColorStyle=NormalColor",
        "Size=NormalSize",
        "AutoColorization=0",
        &format!("ColorizationColor=0XC4{:06X}", t.signal),
        &format!("SystemMode={mode}"),
        &format!("AppMode={mode}"),
        "",
        "[MasterThemeSelector]",
        "MTSM=RJSPBS",
        "",
    ]
    .join("\r\n")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub struct World(pub Roots, PathBuf);
    impl World {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nightsky-exports-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Self(Roots { local: dir.join("local"), roaming: dir.join("roaming"), kept: dir.join("kept") }, dir)
        }
        pub fn files(&self) -> Vec<PathBuf> {
            fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
                for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                    if e.path().is_dir() { walk(&e.path(), out) } else { out.push(e.path()) }
                }
            }
            let mut out = Vec::new();
            walk(&self.1, &mut out);
            out
        }
    }
    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    const ALL: ExportSettings = ExportSettings { terminal: true, vscode: true, windows_theme: true };

    #[test]
    fn everything_goes_out_follows_the_theme_and_comes_back_without_a_trace() {
        let w = World::new("all");
        let settings = w.0.roaming.join("Code\\User\\settings.json");
        let yours = "{\r\n  // mine\r\n  \"editor.fontSize\": 14,\r\n}\r\n";
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, yours).unwrap();
        let said = apply(&w.0, ALL, &nightsky_theme::by_id("graphite"), true);
        assert!(said.len() == 3 && said.values().all(|s| s == "on"), "{said:?}");
        let fragment = w.0.local.join("Microsoft\\Windows Terminal\\Fragments\\Project Night Sky\\nightsky.json");
        let first = std::fs::read_to_string(&fragment).unwrap();
        let parsed: Value = serde_json::from_str(first.split_once('\n').unwrap().1).unwrap();
        assert_eq!((parsed["schemes"][0]["name"].as_str(), parsed["schemes"][0].as_object().unwrap().len()), (Some("Project Night Sky"), 21));
        let theme = std::fs::read_to_string(w.0.local.join("Microsoft\\Windows\\Themes\\Project Night Sky.theme")).unwrap();
        assert!(theme.contains("AppMode=Dark\r\n") && !theme.contains("Wallpaper"));
        apply(&w.0, ALL, &nightsky_theme::by_id("washi"), false);
        assert_ne!(std::fs::read_to_string(&fragment).unwrap(), first, "it follows");
        assert!(std::fs::read_to_string(&settings).unwrap().contains("editor.fontSize"));
        let said = apply(&w.0, ExportSettings::default(), &nightsky_theme::by_id("washi"), false);
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), yours, "byte for byte");
        assert!(!fragment.parent().unwrap().exists());
        // Your settings, and the copy kept of them in case.
        let left = w.files();
        assert_eq!(left.len(), 2, "{left:?}");
    }

    #[test]
    fn a_file_that_isnt_nightskys_is_left_alone() {
        let w = World::new("theirs");
        let theme = w.0.local.join("Microsoft\\Windows\\Themes\\Project Night Sky.theme");
        std::fs::create_dir_all(theme.parent().unwrap()).unwrap();
        std::fs::write(&theme, "[Theme]\nDisplayName=Mine\n").unwrap();
        let on = ExportSettings { windows_theme: true, ..Default::default() };
        let said = apply(&w.0, on, &nightsky_theme::by_id("graphite"), true);
        assert!(said["windows_theme"].contains("left alone"), "{said:?}");
        apply(&w.0, ExportSettings::default(), &nightsky_theme::by_id("graphite"), true);
        assert_eq!(std::fs::read_to_string(&theme).unwrap(), "[Theme]\nDisplayName=Mine\n");
    }

    #[test]
    fn off_writes_nothing_at_all() {
        let w = World::new("off");
        assert!(apply(&w.0, ExportSettings::default(), &nightsky_theme::by_id("graphite"), true).is_empty());
        assert!(w.files().is_empty());
    }
}
