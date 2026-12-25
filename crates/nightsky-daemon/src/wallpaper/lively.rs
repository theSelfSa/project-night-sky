//! Lively Wallpaper, thinly: found, its library listed, and driven through
//! `Lively.exe`'s own commands (its wiki, "Command-Line-Controls").
//!
//! Lively isn't installed on the PC this was written on, so all of this is
//! unit-tested only. Two things are guesses, marked where used: where the
//! library lives, and how `--monitor` counts screens (the wiki says only "the
//! screen number as seen in Lively control panel"; taken as 1, 2, … in
//! Windows' own order). Lively's `setprop` is left out: without reading
//! each wallpaper's `LivelyProperties.json` there's nothing to offer. As with Wallpaper Engine, nothing is sent unless
//! Lively is running (a call to a stopped `Lively.exe` would start it), and
//! calls are never waited on.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub kind: &'static str,
    /// What `setwp --file` takes: the wallpaper's folder.
    pub folder: PathBuf,
    pub preview: Option<PathBuf>,
}

/// `Lively.exe`, from where its installer puts it.
pub fn find_exe() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    [env("LOCALAPPDATA").map(|d| d.join("Programs")), env("ProgramFiles"), env("ProgramFiles(x86)")]
        .into_iter()
        .flatten()
        .map(|d| d.join("Lively Wallpaper").join("Lively.exe"))
        .find(|p| p.is_file())
}

pub fn running() -> bool {
    nightsky_win::process::running("Lively.exe")
}

/// The library folder (a guess from Lively's layout; Store builds differ).
pub fn library_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Lively Wallpaper").join("Library").join("wallpapers");
    d.is_dir().then_some(d)
}

/// Lively's wallpaper types, by the number `LivelyInfo.json` stores (its
/// `WallpaperType` order; anything else is "other").
fn kind_of(n: i64) -> &'static str {
    match n {
        0 => "app",
        1 | 3 => "unity",
        2 => "godot",
        4 => "bizhawk",
        5 | 6 => "web",
        7 => "url",
        8 => "video",
        9 => "gif",
        10 => "stream",
        11 => "picture",
        _ => "other",
    }
}

/// One wallpaper from its `LivelyInfo.json` text.
pub fn parse_info(text: &str, folder: &Path) -> Option<Item> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    // A preview is only ever a file inside the wallpaper's own folder.
    let inside = |name: String| Some(name).filter(|n| !n.is_empty() && !n.contains("..") && !Path::new(n).is_absolute()).map(|n| folder.join(n)).filter(|p| p.is_file());
    let id = folder.file_name()?.to_string_lossy().into_owned();
    Some(Item {
        title: Some(s("Title")).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| id.clone()),
        id,
        kind: kind_of(v.get("Type").and_then(Value::as_i64).unwrap_or(-1)),
        folder: folder.to_path_buf(),
        preview: inside(s("Thumbnail")).or_else(|| inside(s("Preview"))),
    })
}

pub fn library() -> Vec<Item> {
    let Some(dir) = library_dir() else { return Vec::new() };
    let mut items: Vec<Item> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let folder = e.path();
            parse_info(&std::fs::read_to_string(folder.join("LivelyInfo.json")).ok()?, &folder)
        })
        .collect();
    items.sort_by_key(|i| i.title.to_lowercase());
    items
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// `screen`: 1, 2, … (see the module notes).
    Set { folder: PathBuf, screen: u32 },
    /// `None`: every screen.
    Close { screen: Option<u32> },
    Play(bool),
}

/// The arguments after `Lively.exe`, exactly as written.
pub fn arguments(c: &Control) -> Option<String> {
    let plain = |t: &str| !t.is_empty() && !t.contains(['"', '\r', '\n', '\0']);
    match c {
        Control::Set { folder, screen } => {
            let f = folder.to_string_lossy();
            (plain(&f) && *screen >= 1).then(|| format!("setwp --file \"{f}\" --monitor {screen}"))
        }
        Control::Close { screen: Some(s) } => (*s >= 1).then(|| format!("closewp --monitor {s}")),
        Control::Close { screen: None } => Some("closewp --monitor -1".into()),
        Control::Play(on) => Some(format!("--play {on}")),
    }
}

/// Sends one call while Lively runs; never waits.
pub fn send(exe: &Path, c: &Control) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let args = arguments(c).ok_or("not something that can be sent safely")?;
    if !running() {
        return Err("Lively isn't running".into());
    }
    std::process::Command::new(exe)
        .raw_arg(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Lively's screen number for one of Windows' screens (a guess: 1-based,
/// Windows' order).
pub fn screen_number(screens: &[String], screen: &str) -> Option<u32> {
    screens.iter().position(|s| nightsky_win::wallpaper::same_screen(s, screen)).map(|i| i as u32 + 1)
}

/// What Settings shows.
pub fn status_json(exe: Option<&Path>, items: &[Item]) -> Value {
    match exe {
        None => json!({ "installed": false }),
        Some(_) => json!({
            "installed": true,
            "running": running(),
            "items": items.iter().map(|i| json!({ "id": i.id, "title": i.title, "kind": i.kind, "preview": i.preview.as_ref().map(|p| p.to_string_lossy().into_owned()) })).collect::<Vec<_>>(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_written_exactly() {
        let set = Control::Set { folder: PathBuf::from(r"C:\L\wallpapers\abc"), screen: 2 };
        assert_eq!(arguments(&set).unwrap(), r#"setwp --file "C:\L\wallpapers\abc" --monitor 2"#);
        assert_eq!(arguments(&Control::Close { screen: None }).unwrap(), "closewp --monitor -1");
        assert_eq!(arguments(&Control::Close { screen: Some(1) }).unwrap(), "closewp --monitor 1");
        assert_eq!(arguments(&Control::Play(false)).unwrap(), "--play false");
    }

    #[test]
    fn unsafe_commands_are_refused() {
        assert!(arguments(&Control::Set { folder: PathBuf::from("a\" --x \"b"), screen: 1 }).is_none());
        assert!(arguments(&Control::Set { folder: PathBuf::from("a"), screen: 0 }).is_none());
        assert!(arguments(&Control::Close { screen: Some(0) }).is_none());
    }

    #[test]
    fn info_is_read_and_previews_stay_inside() {
        let dir = std::env::temp_dir().join(format!("nightsky-lively-{}", std::process::id()));
        let folder = dir.join("w1");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("thumb.jpg"), b"x").unwrap();
        let it = parse_info(r#"{"Title":"Rain","Type":8,"Thumbnail":"thumb.jpg","Preview":"..\\other.gif"}"#, &folder).unwrap();
        assert_eq!((it.id.as_str(), it.title.as_str(), it.kind), ("w1", "Rain", "video"));
        assert_eq!(it.preview, Some(folder.join("thumb.jpg")));
        let escape = parse_info(r#"{"Title":"","Type":99,"Thumbnail":"..\\x.jpg"}"#, &folder).unwrap();
        assert_eq!((escape.title.as_str(), escape.kind, escape.preview), ("w1", "other", None));
        assert!(parse_info("nope", &folder).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screens_count_from_one() {
        let s = vec![r"\\?\DISPLAY#A".to_string(), r"\\?\DISPLAY#B".to_string()];
        assert_eq!(screen_number(&s, "//?/display#b"), Some(2));
        assert_eq!(screen_number(&s, "x"), None);
    }
}
