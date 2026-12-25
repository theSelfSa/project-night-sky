//! Bringing a mod in, from a folder or a `.zip`: every file's path and size
//! checked (`nightsky_engine::mods::check_files`) before a byte is unpacked or
//! copied, the manifest read with the daemon's own checks, then written to a
//! new folder beside the mods and put in place in one rename. Nothing outside
//! the mods folder is ever written, and a zip's sizes are held to what it
//! says before inflating, so a zip bomb stops at its declared size.

use std::path::{Path, PathBuf};

use nightsky_engine::mods::{MOST_FILE_BYTES, MOST_FILES, Manifest, check_files, toml, valid_id};
use serde_json::{Value, json};

/// The most a zip may be on disk.
const MOST_ZIP_BYTES: u64 = 8 << 20;

/// A mod's files, by their path inside it.
type Files = Vec<(String, Vec<u8>)>;

/// Imports the mod at `source` (a folder holding `mod.toml`, or a `.zip`)
/// into `root`. One already there is replaced only with `replace`; without
/// it the error is `exists:<name>`, for Settings to ask.
pub fn import(source: &Path, root: &Path, replace: bool) -> Result<Value, String> {
    let files = if source.is_dir() { from_folder(source)? } else { from_zip(source)? };
    let text = files.iter().find(|(p, _)| p == "mod.toml").map(|(_, b)| String::from_utf8_lossy(b).to_string()).unwrap_or_default();
    let id = text.parse::<toml::Table>().ok().and_then(|t| t.get("id").and_then(toml::Value::as_str).map(str::to_string)).unwrap_or_default();
    if !valid_id(&id) {
        return Err(format!("mod.toml has no id Project Night Sky can use (\"{id}\"): 3 to 40 of a-z, 0-9 and -, from a letter"));
    }
    let manifest = Manifest::parse(&text, &id).map_err(|p| format!("mod.toml: {}", p.join("; ")))?;
    for (path, bytes) in &files {
        if (path.ends_with(".luau") || path.ends_with(".toml")) && std::str::from_utf8(bytes).is_err() {
            return Err(format!("{path} isn't text (UTF-8)"));
        }
    }
    let dest = root.join(&id);
    let replaced = dest.exists();
    if replaced && !replace {
        return Err(format!("exists:{}", manifest.name));
    }
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let fresh = root.join(format!(".import-{id}"));
    let old = root.join(format!(".old-{id}"));
    let _ = std::fs::remove_dir_all(&fresh);
    let _ = std::fs::remove_dir_all(&old);
    let written = write_all(&fresh, &files).and_then(|_| {
        if replaced {
            std::fs::rename(&dest, &old).map_err(|e| format!("{} is in use: {e}", manifest.name))?;
        }
        std::fs::rename(&fresh, &dest).map_err(|e| {
            let _ = std::fs::rename(&old, &dest);
            e.to_string()
        })
    });
    let _ = std::fs::remove_dir_all(&fresh);
    let _ = std::fs::remove_dir_all(&old);
    written?;
    Ok(json!({ "id": id, "name": manifest.name, "replaced": replaced }))
}

fn write_all(dir: &Path, files: &Files) -> Result<(), String> {
    for (path, bytes) in files {
        // Each path is checked already: relative, plain names, no `..`.
        let target: PathBuf = path.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn problems(p: Vec<String>) -> String {
    p.into_iter().take(5).collect::<Vec<_>>().join("; ")
}

/// A folder's files, sizes checked before any is read. Files Project Night Sky never
/// reads (other kinds) are left behind; links aren't followed.
fn from_folder(dir: &Path) -> Result<Files, String> {
    let mut found = Vec::new();
    let mut walk = vec![(dir.to_path_buf(), String::new(), 0usize)];
    while let Some((at, prefix, depth)) = walk.pop() {
        for entry in std::fs::read_dir(&at).map_err(|e| e.to_string())?.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().to_string();
            let path = format!("{prefix}{name}");
            if kind.is_symlink() || name.starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                if depth < 3 {
                    walk.push((entry.path(), format!("{path}/"), depth + 1));
                }
            } else if kind.is_file() {
                found.push((path, entry.metadata().map_or(u64::MAX, |m| m.len())));
            }
            if found.len() > MOST_FILES * 4 {
                return Err("that folder has far too many files to be a mod".into());
            }
        }
    }
    let kept = check_files(&found, false).map_err(problems)?;
    kept.into_iter()
        .map(|(path, size)| {
            let bytes = std::fs::read(path.split('/').fold(dir.to_path_buf(), |p, part| p.join(part))).map_err(|e| format!("{path}: {e}"))?;
            if bytes.len() as u64 != size {
                return Err(format!("{path} changed while it was read"));
            }
            Ok((path, bytes))
        })
        .collect()
}

fn from_zip(file: &Path) -> Result<Files, String> {
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if size > MOST_ZIP_BYTES {
        return Err("that zip is over 8 MB; a mod is at most 4 MB".into());
    }
    unzip(&std::fs::read(file).map_err(|e| e.to_string())?)
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as u64)
}

/// One file in a zip's central directory.
struct Entry {
    name: String,
    method: usize,
    packed: u64,
    size: u64,
    at: u64,
}

/// A zip's files: stored or deflated, no encryption, no zip64. A zip whose
/// files all sit in one folder (as zipping a folder makes) counts from inside it.
pub fn unzip(b: &[u8]) -> Result<Files, String> {
    let bad = || "that isn't a zip Project Night Sky can read".to_string();
    // The end record, within the last 64 KB (its comment may come after it).
    let from = b.len().saturating_sub(22 + 65535);
    let end = (from..b.len().saturating_sub(21)).rev().find(|&i| u32_at(b, i) == Some(0x0605_4b50)).ok_or_else(bad)?;
    let count = u16_at(b, end + 10).ok_or_else(bad)?;
    let mut at = u32_at(b, end + 16).ok_or_else(bad)? as usize;
    if count > MOST_FILES * 2 {
        return Err(format!("that zip has {count} files; a mod has at most {MOST_FILES}"));
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        if u32_at(b, at) != Some(0x0201_4b50) {
            return Err(bad());
        }
        let flags = u16_at(b, at + 8).ok_or_else(bad)?;
        let (n, extra, comment) = (u16_at(b, at + 28).ok_or_else(bad)?, u16_at(b, at + 30).ok_or_else(bad)?, u16_at(b, at + 32).ok_or_else(bad)?);
        let name = b.get(at + 46..at + 46 + n).ok_or_else(bad)?;
        let name = String::from_utf8(name.to_vec()).map_err(|_| "a name in that zip isn't text".to_string())?;
        let e = Entry { name, method: u16_at(b, at + 10).ok_or_else(bad)?, packed: u32_at(b, at + 20).ok_or_else(bad)?, size: u32_at(b, at + 24).ok_or_else(bad)?, at: u32_at(b, at + 42).ok_or_else(bad)? };
        if flags & 1 != 0 {
            return Err(format!("{} is encrypted", e.name));
        }
        if e.packed == 0xFFFF_FFFF || e.size == 0xFFFF_FFFF || e.at == 0xFFFF_FFFF {
            return Err(bad());
        }
        at += 46 + n + extra + comment;
        if !e.name.ends_with('/') {
            entries.push(e);
        }
    }
    // One folder holding everything: count from inside it.
    let top = entries.first().and_then(|e| e.name.split_once('/')).map(|(t, _)| format!("{t}/"));
    if let Some(top) = top.filter(|t| entries.iter().all(|e| e.name.starts_with(t.as_str())) && !entries.iter().any(|e| e.name == "mod.toml")) {
        for e in &mut entries {
            e.name = e.name[top.len()..].to_string();
        }
    }
    let listed: Vec<(String, u64)> = entries.iter().map(|e| (e.name.clone(), e.size)).collect();
    check_files(&listed, true).map_err(problems)?;
    entries
        .into_iter()
        .map(|e| {
            let local = e.at as usize;
            if u32_at(b, local) != Some(0x0403_4b50) {
                return Err(bad());
            }
            let start = local + 30 + u16_at(b, local + 26).ok_or_else(bad)? + u16_at(b, local + 28).ok_or_else(bad)?;
            let packed = b.get(start..start + e.packed as usize).ok_or_else(bad)?;
            let bytes = match e.method {
                0 => packed.to_vec(),
                8 => miniz_oxide::inflate::decompress_to_vec_with_limit(packed, e.size.min(MOST_FILE_BYTES) as usize).map_err(|_| format!("{} is bigger than the zip says, or broken", e.name))?,
                _ => return Err(format!("{} is packed in a way Project Night Sky can't read (only stored or deflated)", e.name)),
            };
            if bytes.len() as u64 != e.size {
                return Err(format!("{} isn't the size the zip says", e.name));
            }
            Ok((inner(&e.name)?, bytes))
        })
        .collect()
}

fn inner(name: &str) -> Result<String, String> {
    nightsky_engine::mods::inner_path(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHIME_TOML: &str = include_str!("../../../../examples/mods/focus-chime/mod.toml");
    const CHIME: &str = include_str!("../../../../examples/mods/focus-chime/main.luau");

    /// A zip as Windows' "Send to compressed folder" makes one, near enough:
    /// each file stored or deflated, with the sizes each says (or made-up ones).
    fn zip(files: &[(&str, &[u8], bool)], lie_size: Option<u32>, flags: u16) -> Vec<u8> {
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for (name, data, deflate) in files {
            let packed = if *deflate { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
            let size = if *deflate { lie_size.unwrap_or(data.len() as u32) } else { data.len() as u32 };
            let method: u16 = if *deflate { 8 } else { 0 };
            let at = out.len() as u32;
            out.extend(0x0403_4b50u32.to_le_bytes());
            out.extend(20u16.to_le_bytes());
            out.extend(flags.to_le_bytes());
            out.extend(method.to_le_bytes());
            out.extend([0u8; 8]); // time, date, crc
            out.extend((packed.len() as u32).to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(0u16.to_le_bytes());
            out.extend(name.as_bytes());
            out.extend(&packed);
            central.extend(0x0201_4b50u32.to_le_bytes());
            central.extend(20u16.to_le_bytes());
            central.extend(20u16.to_le_bytes());
            central.extend(flags.to_le_bytes());
            central.extend(method.to_le_bytes());
            central.extend([0u8; 8]);
            central.extend((packed.len() as u32).to_le_bytes());
            central.extend(size.to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend([0u8; 12]); // extra, comment, disk, attributes
            central.extend(at.to_le_bytes());
            central.extend(name.as_bytes());
        }
        let (cd_at, cd_len) = (out.len() as u32, central.len() as u32);
        out.extend(&central);
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend([0u8; 4]);
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend(cd_len.to_le_bytes());
        out.extend(cd_at.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out
    }

    fn place() -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("nightsky-import-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn import_zip(bytes: &[u8], root: &Path, replace: bool) -> Result<Value, String> {
        let file = root.with_extension("zip");
        std::fs::write(&file, bytes).unwrap();
        let result = import(&file, root, replace);
        let _ = std::fs::remove_file(&file);
        result
    }

    #[test]
    fn a_zip_of_a_mods_folder_is_imported_and_replaced_only_when_asked() {
        let root = place();
        let z = zip(&[("focus-chime/mod.toml", CHIME_TOML.as_bytes(), true), ("focus-chime/main.luau", CHIME.as_bytes(), false), ("focus-chime/lib/words.luau", b"return {}", true)], None, 0);
        assert_eq!(import_zip(&z, &root, false).unwrap(), json!({ "id": "focus-chime", "name": "Focus chime", "replaced": false }));
        assert_eq!(std::fs::read_to_string(root.join("focus-chime").join("main.luau")).unwrap(), CHIME);
        assert!(root.join("focus-chime").join("lib").join("words.luau").exists());
        assert_eq!(import_zip(&z, &root, false).unwrap_err(), "exists:Focus chime", "Settings asks first");
        assert_eq!(import_zip(&z, &root, true).unwrap()["replaced"], true);
        let left: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left, ["focus-chime"], "nothing half-done is left beside it");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_zip_is_checked_before_anything_is_unpacked() {
        let root = place();
        let good = |extra: (&'static str, &'static [u8], bool)| zip(&[("mod.toml", CHIME_TOML.as_bytes(), false), ("main.luau", CHIME.as_bytes(), false), extra], None, 0);
        for (name, why) in [("../evil.luau", "isn't a path inside"), ("C:/Windows/evil.luau", "isn't a path inside"), ("lib/../../x.luau", "isn't a path inside"), ("run.exe", "isn't one of the files"), ("lib/con.luau", "device"), ("MAIN.luau", "there twice")] {
            let err = import_zip(&good((Box::leak(name.to_string().into_boxed_str()), b"x", false)), &root, false).unwrap_err();
            assert!(err.contains(why), "{name}: {err}");
        }
        // Sizes are what the zip says, and a file says at most 1 MB.
        let big = vec![b'-'; 2 << 20];
        let err = import_zip(&zip(&[("mod.toml", CHIME_TOML.as_bytes(), false), ("main.luau", &big, true)], None, 0), &root, false).unwrap_err();
        assert!(err.contains("main.luau is over 1 MB"), "{err}");
        // A bomb that lies about its size stops at the size it gave.
        let err = import_zip(&zip(&[("mod.toml", CHIME_TOML.as_bytes(), false), ("main.luau", &big, true)], Some(100), 0), &root, false).unwrap_err();
        assert!(err.contains("bigger than the zip says"), "{err}");
        let err = import_zip(&zip(&[("mod.toml", CHIME_TOML.as_bytes(), false), ("main.luau", CHIME.as_bytes(), false)], None, 1), &root, false).unwrap_err();
        assert!(err.contains("encrypted"), "{err}");
        let err = import_zip(&zip(&[("main.luau", CHIME.as_bytes(), false)], None, 0), &root, false).unwrap_err();
        assert!(err.contains("no mod.toml"), "{err}");
        let err = import_zip(&zip(&[("mod.toml", b"id = \"Bad Id\"", false), ("main.luau", b"", false)], None, 0), &root, false).unwrap_err();
        assert!(err.contains("no id Project Night Sky can use"), "{err}");
        let err = import_zip(&zip(&[("mod.toml", CHIME_TOML.replace("name = \"Focus chime\"\n", "").as_bytes(), false), ("main.luau", b"", false)], None, 0), &root, false).unwrap_err();
        assert!(err.starts_with("mod.toml:"), "{err}");
        assert!(import_zip(b"not a zip at all", &root, false).unwrap_err().contains("isn't a zip"));
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "nothing was written");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_is_imported_with_only_the_files_a_mod_has() {
        let root = place();
        let from = place().join("my-copy");
        std::fs::create_dir_all(from.join("lib")).unwrap();
        std::fs::write(from.join("mod.toml"), CHIME_TOML).unwrap();
        std::fs::write(from.join("main.luau"), CHIME).unwrap();
        std::fs::write(from.join("lib").join("util.luau"), "return 1").unwrap();
        std::fs::write(from.join("notes.docx"), "left behind").unwrap();
        std::fs::create_dir_all(from.join(".git")).unwrap();
        std::fs::write(from.join(".git").join("config"), "x").unwrap();
        assert_eq!(import(&from, &root, false).unwrap()["id"], "focus-chime", "the id is the manifest's, not the folder's");
        let dest = root.join("focus-chime");
        assert!(dest.join("lib").join("util.luau").exists());
        assert!(!dest.join("notes.docx").exists() && !dest.join(".git").exists());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(from.parent().unwrap());
    }
}
