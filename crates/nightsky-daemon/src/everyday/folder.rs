//! Folders of wallpapers: choosing one, and what there is to show when none
//! is chosen.

use std::path::{Path, PathBuf};

use nightsky_engine::Config;

/// Windows' own wallpapers.
fn windows_own() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from).join("Web").join("Wallpaper")
}

/// Whether `folder` is where Windows keeps its own wallpapers: the one shown
/// now being there doesn't make it a folder of yours.
pub fn is_windows_own(folder: &Path) -> bool {
    super::library::in_folder(&folder.join("x").display().to_string(), &windows_own().display().to_string(), true)
}

/// What to show with no folder chosen: a Wallpapers folder in Pictures, when
/// there's something in it, else Windows' own wallpapers.
pub fn spare() -> Vec<PathBuf> {
    let own = nightsky_win::shell::pictures().into_iter().flat_map(|p| [p.join("Wallpapers"), p.join("Wallpaper")]);
    own.chain([windows_own()]).map(|f| super::library::files_in(&[f], true)).find(|v| !v.is_empty()).unwrap_or_default()
}

/// Whether `found` wallpapers want [`spare`]'s beside them: none at all, or, with
/// no folder chosen, only the one that's up. There would be nothing to change to.
pub fn wants_spare(found: usize, chosen: bool) -> bool {
    found == 0 || (found == 1 && !chosen)
}

/// `text` (nightsky.toml) with `folder` among the wallpaper folders, the rest
/// as it was, comments too. None when it's there already.
pub fn with_folder(text: &str, folder: &str) -> Result<Option<String>, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("nightsky.toml: {e}"))?;
    let sources = doc.entry("wallpaper_sources").or_insert(toml_edit::table());
    let sources = sources.as_table_like_mut().ok_or("nightsky.toml: [wallpaper_sources] isn't a table")?;
    let list = sources.entry("folders").or_insert(toml_edit::value(toml_edit::Array::new()));
    let list = list.as_array_mut().ok_or("nightsky.toml: the wallpaper folders aren't a list")?;
    let key = |f: &str| super::library::norm(f).trim_end_matches('\\').to_string();
    if list.iter().any(|f| f.as_str().is_some_and(|f| key(f) == key(folder))) {
        return Ok(None);
    }
    list.push(folder);
    let text = doc.to_string();
    Config::parse(&text)?;
    Ok(Some(text))
}

/// Keeps `folder` among the wallpaper folders.
pub fn keep(folder: &Path) -> Result<(), String> {
    let file = crate::paths::config_file();
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    match with_folder(&text, &folder.display().to_string())? {
        Some(new) => super::state::write_whole(&file, new.as_bytes()).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(text: &str) -> Vec<String> {
        Config::parse(text).unwrap().wallpaper_sources.folders
    }

    #[test]
    fn a_folder_goes_in_once_and_the_rest_of_the_file_stays() {
        let before = "# mine\n[island]\ndock = true # keep\n";
        let one = with_folder(before, "D:\\Walls").unwrap().unwrap();
        assert!(one.starts_with(before), "{one}");
        assert_eq!(folders(&one), ["D:\\Walls"]);
        assert_eq!(with_folder(&one, "d:/walls/").unwrap(), None, "there already, in another hand");
        let two = with_folder(&one, "E:\\It's \"more\"").unwrap().unwrap();
        assert_eq!(folders(&two), ["D:\\Walls", "E:\\It's \"more\""]);
        let inline = with_folder("wallpaper_sources = { subfolders = false }\n", "D:\\Walls").unwrap().unwrap();
        assert!(!Config::parse(&inline).unwrap().wallpaper_sources.subfolders && folders(&inline) == ["D:\\Walls"]);
        assert!(with_folder("not toml [", "D:\\Walls").is_err(), "a file with an error is left alone");
        assert!(with_folder("", "D:\\Walls").unwrap().is_some());
    }

    #[test]
    fn windows_own_folder_is_never_yours() {
        assert!(is_windows_own(&windows_own()) && is_windows_own(&windows_own().join("ThemeA")));
        assert!(!is_windows_own(Path::new("D:\\Walls")));
    }
}
