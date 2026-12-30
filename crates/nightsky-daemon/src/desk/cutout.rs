//! Your own cutout: a transparent PNG of a wallpaper's subject that you
//! choose, per wallpaper, kept by the picture's content key (the one pins
//! and readings use, so a renamed or moved picture keeps it). No model:
//! without a cutout every effect plays its plain form.
//!
//! Choosing one copies it into `%LOCALAPPDATA%\Project Night Sky\cutouts\` once,
//! scaled to the picture's size (never larger than the PNG you gave):
//! `<key>.cutout.png`, the subject's own pixels, for a clock drawn behind
//! the subject, and `<key>.mask.png`, its coverage as 8-bit grey at most
//! [`MASK_LONG`] on the long side, which the desk's placement and the
//! wallpaper's transitions read (a small file, quick enough for a
//! transition to ask as it starts).
//!
//! The PNG must have the wallpaper's shape (within 3%) and be clear where
//! the subject isn't.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::wall::mask::Mask;

/// The mask's long side, at most.
pub const MASK_LONG: u32 = 1024;
/// A cutout's shape may differ from its wallpaper's by this much.
const SHAPE_SLACK: f64 = 0.03;
/// The tag written into the masks Project Night Sky makes.
const TAG: &str = "nightsky-cutout";

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn dir() -> PathBuf {
    DIR.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or_else(|| crate::paths::local_dir().join("cutouts"))
}

/// Another folder for the cutouts (a check's own).
#[cfg(test)]
pub fn use_dir(dir: PathBuf) {
    *DIR.lock().unwrap_or_else(|p| p.into_inner()) = Some(dir);
}

/// A content key as a file name's stem (keys may hold ':').
fn stem(key: &str) -> String {
    key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

pub fn cutout_file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.cutout.png", stem(key)))
}

pub fn mask_file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.mask.png", stem(key)))
}

// ------------------------------------------------------------ which picture

/// The picture as chosen (a file, `we:<id>` or a video) behind the file
/// the wallpaper draws: a Wallpaper Engine item's still, a video's first
/// frame or one of Project Night Sky's exact copies stand for their original.
pub fn original_of(drawn: &str) -> String {
    crate::wallpaper::engine_still::original_of_still(drawn)
        .or_else(|| crate::everyday::video::original_of_still(drawn))
        .unwrap_or_else(|| crate::wall::bake::original(drawn))
}

/// A picture's content key: a file's by its bytes, a Wallpaper Engine
/// item's by its id and still, a video's by the video's bytes.
pub fn key_of(original: &str) -> Option<String> {
    if let Some(id) = original.strip_prefix("we:") {
        let still = crate::wallpaper::engine_still::for_id(id).ok();
        return Some(super::key::of_engine(id, still.as_deref()));
    }
    super::key::of_file(Path::new(original))
}

/// The file a picture is drawn from: its still for a Wallpaper Engine item
/// or a video, else itself.
fn drawn_file(original: &str) -> Option<String> {
    if let Some(id) = original.strip_prefix("we:") {
        return crate::wallpaper::engine_still::for_id(id).ok().map(|p| p.display().to_string());
    }
    let p = Path::new(original);
    if crate::everyday::library::is_video(p) {
        return crate::everyday::video::made_still(p).map(|p| p.display().to_string());
    }
    Some(original.to_string())
}

/// What `screen` shows now: the file drawn and the picture as chosen.
pub fn shown_on(screen: &str) -> Option<(String, String)> {
    if let Some(item) = crate::wallpaper::engine_still::playing_on(Some(screen)) {
        let id = item.strip_prefix("we:")?;
        let still = crate::wallpaper::engine_still::for_id(id).ok()?;
        return Some((still.display().to_string(), item));
    }
    let file = nightsky_win::wallpaper::current_on(screen)?;
    let original = original_of(&file);
    Some((file, original))
}

// ------------------------------------------------------------------ reading

/// Whether `key` has a cutout.
pub fn has(key: &str) -> bool {
    mask_file(&dir(), key).is_file()
}

/// When `key`'s cutout was last made (none without one): readings kept
/// from before it aren't the ones wanted now.
pub fn stamp(key: &str) -> Option<u128> {
    let m = std::fs::metadata(mask_file(&dir(), key)).ok()?;
    Some(m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos())
}

/// `key`'s subject as coverage, from `dir`.
pub fn mask_in(dir: &Path, key: &str) -> Option<Mask> {
    let bytes = std::fs::read(mask_file(dir, key)).ok()?;
    let (mask, tag) = png::read_grey(&bytes)?;
    (tag == TAG).then_some(mask)
}

pub fn mask(key: &str) -> Option<Mask> {
    mask_in(&dir(), key)
}

/// The subject's own pixels (premultiplied BGRA, upright) at most `long`
/// pixels on the long side: on a COM thread.
pub fn pixels(key: &str, long: u32) -> Option<nightsky_win::picture::Decoded> {
    let file = cutout_file(&dir(), key);
    nightsky_win::picture::decode(file.to_str()?, |w, h| fit_long(w, h, long)).ok()
}

/// `w` × `h` shrunk to at most `long` on its long side.
pub fn fit_long(w: u32, h: u32, long: u32) -> (u32, u32) {
    let k = (f64::from(long) / f64::from(w.max(h).max(1))).min(1.0);
    (((f64::from(w) * k).round() as u32).max(1), ((f64::from(h) * k).round() as u32).max(1))
}

/// The wallpaper's mask source ([`crate::wall::mask::set_source`]): the
/// mask of the picture drawn from `path`, when you chose a cutout for it.
/// A file read, never a decode of the cutout itself.
pub fn for_wall(path: &Path) -> Option<Mask> {
    let original = original_of(path.to_str()?);
    mask(&key_of(&original)?)
}

// ----------------------------------------------------------------- choosing

/// Chooses `png` as the cutout of `picture` (a file, `we:<id>` or a video,
/// as chosen): checked, scaled to the picture's size and kept. Blocking (a
/// big PNG takes a moment): call it on a thread with COM, never the UI's.
pub fn choose(picture: &str, png: &Path) -> Result<(), String> {
    let key = key_of(picture).ok_or("The wallpaper can't be read")?;
    let drawn = drawn_file(picture).ok_or("The wallpaper's picture isn't there yet")?;
    let facts = nightsky_win::picture::facts(&drawn)?;
    choose_in(&dir(), &key, (facts.width, facts.height), png)?;
    changed();
    Ok(())
}

/// Forgets `picture`'s cutout; whether it had one.
pub fn forget(picture: &str) -> Result<bool, String> {
    let key = key_of(picture).ok_or("The wallpaper can't be read")?;
    let had = forget_in(&dir(), &key).map_err(|e| e.to_string())?;
    if had {
        changed();
    }
    Ok(had)
}

/// Keeps `png` as `key`'s cutout in `dir`, for a picture of `size`.
pub fn choose_in(dir: &Path, key: &str, size: (u32, u32), png: &Path) -> Result<(), String> {
    let path = png.to_str().ok_or("The cutout's name can't be read")?;
    let facts = nightsky_win::picture::facts(path).map_err(|_| "The cutout isn't a picture Windows can open".to_string())?;
    let (pw, ph) = (size.0.max(1), size.1.max(1));
    let (cw, ch) = (facts.width.max(1), facts.height.max(1));
    let shape = (f64::from(pw) / f64::from(ph)) / (f64::from(cw) / f64::from(ch));
    if (shape - 1.0).abs() > SHAPE_SLACK {
        return Err(format!("The cutout is {cw} × {ch} and the wallpaper {pw} × {ph}: it needs the wallpaper's shape"));
    }
    // The picture's size, never more than the cutout has.
    let k = (f64::from(cw) / f64::from(pw)).min(1.0);
    let want = (((f64::from(pw) * k).round() as u32).max(1), ((f64::from(ph) * k).round() as u32).max(1));
    let d = nightsky_win::picture::decode(path, |_, _| want)?;
    let alpha: Vec<u8> = d.pixels.chunks_exact(4).map(|p| p[3]).collect();
    if alpha.iter().all(|a| *a == 255) {
        return Err("The cutout has nothing clear in it: it should be the subject alone, the rest transparent".into());
    }
    if alpha.iter().all(|a| *a == 0) {
        return Err("The cutout is all clear".into());
    }
    let mask = shrink(&alpha, d.width, d.height, MASK_LONG);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (cut, masked) = (cutout_file(dir, key), mask_file(dir, key));
    let (cut_part, mask_part) = (cut.with_extension("png.part"), masked.with_extension("png.part"));
    nightsky_win::image::save_png(&cut_part, &straight(&d.pixels), d.width, d.height).map_err(|e| format!("The cutout wasn't kept ({e})"))?;
    std::fs::write(&mask_part, png::write_grey(&mask, TAG)).map_err(|e| e.to_string())?;
    // The picture first, then the mask: a mask is only there with its picture.
    std::fs::rename(&cut_part, &cut).map_err(|e| e.to_string())?;
    std::fs::rename(&mask_part, &masked).map_err(|e| e.to_string())
}

pub fn forget_in(dir: &Path, key: &str) -> std::io::Result<bool> {
    let mut had = false;
    for f in [mask_file(dir, key), cutout_file(dir, key)] {
        if f.is_file() {
            std::fs::remove_file(f)?;
            had = true;
        }
    }
    Ok(had)
}

/// Premultiplied BGRA to straight.
pub(crate) fn straight(px: &[u8]) -> Vec<u8> {
    let mut out = px.to_vec();
    for p in out.chunks_exact_mut(4) {
        let a = u16::from(p[3]);
        if a != 0 && a != 255 {
            for c in p.iter_mut().take(3) {
                *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    out
}

/// Coverage box-averaged down to at most `long` on the long side.
pub fn shrink(alpha: &[u8], w: u32, h: u32, long: u32) -> Mask {
    let (dw, dh) = fit_long(w, h, long);
    let mut out = vec![0u8; (dw * dh) as usize];
    if w == 0 || h == 0 || alpha.len() < (w * h) as usize {
        return Mask { width: dw, height: dh, alpha: out };
    }
    for y in 0..dh {
        let (y0, y1) = (y * h / dh, ((y + 1) * h).div_ceil(dh).clamp(1, h));
        for x in 0..dw {
            let (x0, x1) = (x * w / dw, ((x + 1) * w).div_ceil(dw).clamp(1, w));
            let (mut sum, mut n) = (0u32, 0u32);
            for sy in y0..y1.max(y0 + 1) {
                for sx in x0..x1.max(x0 + 1) {
                    sum += u32::from(alpha[(sy * w + sx) as usize]);
                    n += 1;
                }
            }
            out[(y * dw + x) as usize] = (sum / n.max(1)) as u8;
        }
    }
    Mask { width: dw, height: dh, alpha: out }
}

// ------------------------------------------------- telling the desk, Settings

static CHANGED: AtomicBool = AtomicBool::new(false);
#[allow(clippy::type_complexity)]
static WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

/// Calls `wake` when a cutout is chosen or forgotten (the desk then reads
/// its pictures again).
pub fn on_change(wake: impl Fn() + Send + 'static) {
    *WAKE.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(wake));
}

fn changed() {
    crate::wall::mask::changed();
    CHANGED.store(true, Ordering::Relaxed);
    crate::lock::tell(crate::lock::Tell::Look);
    if let Some(wake) = WAKE.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        wake();
    }
}

pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::Relaxed)
}

/// What the last choice or forget came to, for Settings.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Last {
    pub what: &'static str,
    pub picture: String,
    pub error: Option<String>,
    /// Whether a cutout was kept or forgotten (forgetting none changes nothing).
    pub changed: bool,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);
static WORKING: AtomicBool = AtomicBool::new(false);

/// Which pictures an IPC ask is about: one named, one screen's, or every
/// screen's.
pub enum Target {
    Picture(String),
    Screen(String),
    Shown,
}

fn pictures_of(target: &Target) -> Vec<String> {
    match target {
        Target::Picture(p) => vec![p.clone()],
        Target::Screen(s) => shown_on(s).map(|(_, o)| o).into_iter().collect(),
        Target::Shown => {
            let mut out: Vec<String> = Vec::new();
            for m in nightsky_win::wallpaper::monitors() {
                if let Some((_, o)) = shown_on(&m.id)
                    && !out.contains(&o)
                {
                    out.push(o);
                }
            }
            out
        }
    }
}

/// Chooses (`png` given) or forgets the cutout of `target`'s pictures on
/// a thread of its own; Settings sees how it went in the status.
pub fn ask(target: Target, png: Option<PathBuf>) {
    let _ = std::thread::Builder::new().name("nightsky-cutout".into()).spawn(move || {
        // SAFETY: COM for WIC and the shell's wallpaper object on this thread.
        let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        settle(target, png.as_deref());
    });
}

/// What [`ask`] does, on the calling thread (COM ready, never the UI's):
/// how it went, also kept for Settings.
pub fn settle(target: Target, png: Option<&Path>) -> Last {
    WORKING.store(true, Ordering::Relaxed);
    let pictures = pictures_of(&target);
    let what = if png.is_some() { "choose" } else { "forget" };
    let mut last = Last { what, picture: String::new(), error: pictures.is_empty().then(|| "No wallpaper shows".to_string()), changed: false };
    for p in pictures {
        last.picture = name_of(&p);
        let done = match png {
            Some(png) => choose(&p, png).map(|()| true),
            None => forget(&p),
        };
        match done {
            Ok(changed) => {
                last.changed |= changed;
                crate::log::info(format!("cutout: {what} for {}{}", last.picture, if changed { "" } else { " (it had none)" }));
            }
            Err(e) => {
                crate::log::warn(format!("cutout: not {what} for {} ({e})", last.picture));
                last.error = Some(e);
            }
        }
    }
    *LAST.lock().unwrap_or_else(|p| p.into_inner()) = Some(last.clone());
    WORKING.store(false, Ordering::Relaxed);
    last
}

/// A picture's name for people: its file name, or the item's id.
fn name_of(original: &str) -> String {
    if original.starts_with("we:") {
        return original.to_string();
    }
    Path::new(original).file_name().map_or_else(|| original.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Keys of pictures already worked out, by what they were worked out from
/// (the file drawn, its length and time), so the status reads no picture
/// twice.
#[allow(clippy::type_complexity)]
static KEYS: Mutex<Vec<(String, u64, u128, Option<String>)>> = Mutex::new(Vec::new());

fn key_known(original: &str) -> Option<String> {
    let drawn = drawn_file(original)?;
    let m = std::fs::metadata(&drawn).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let mut keys = KEYS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((_, _, _, k)) = keys.iter().find(|(o, l, at, _)| o == original && *l == m.len() && *at == t) {
        return k.clone();
    }
    let k = key_of(original);
    keys.retain(|(o, ..)| o != original);
    keys.push((original.to_string(), m.len(), t, k.clone()));
    if keys.len() > 16 {
        keys.remove(0);
    }
    k
}

/// `status.cutout`: each screen's picture and whether it has a cutout, how
/// many are kept, and how the last choice went.
pub fn status_json() -> Value {
    let screens: Vec<Value> = nightsky_win::wallpaper::monitors()
        .iter()
        .filter_map(|m| {
            let (_, original) = shown_on(&m.id)?;
            let has = key_known(&original).is_some_and(|k| has(&k));
            Some(json!({ "screen": m.id, "picture": original, "name": name_of(&original), "has": has }))
        })
        .collect();
    let kept = std::fs::read_dir(dir()).map_or(0, |d| d.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".mask.png")).count());
    json!({
        "screens": screens,
        "kept": kept,
        "working": WORKING.load(Ordering::Relaxed),
        "last": LAST.lock().unwrap_or_else(|p| p.into_inner()).clone(),
    })
}

// ---------------------------------------------------------------- tidying up

/// What an earlier build's subject depth fetched into `models\`: each file's
/// name and size, and the wheel it came in.
const DEPTH_PARTS: [(&str, u64); 4] = [
    ("BiRefNet_lite_fp16.onnx", 114_538_221),
    ("onnxruntime.dll", 21_111_840),
    ("DirectML.dll", 18_527_776),
    ("onnxruntime_directml-1.24.4-cp314-cp314-win_amd64.whl", 25_571_098),
];
/// The tag that earlier build wrote into its masks.
const DEPTH_TAG: &str = "birefnet-lite-fp16-1024";

/// Takes away what an earlier build's subject depth left: `models\` when it
/// holds nothing but its parts (by name and size, a half-fetched one no
/// bigger than its part, and its `checked.txt`), and the masks it made in
/// `cutouts\` (grey PNGs carrying its tag). Anything else stays.
pub fn tidy() {
    let local = crate::paths::local_dir();
    match tidy_models_in(&local.join("models")) {
        Ok(true) => crate::log::info("cutout: removed the depth model an earlier version fetched"),
        Ok(false) => {}
        Err(e) => crate::log::warn(format!("cutout: the earlier depth model wasn't removed ({e})")),
    }
    let gone = tidy_masks_in(&dir());
    if gone > 0 {
        crate::log::info(format!("cutout: removed {gone} masks an earlier version's depth model made"));
    }
}

/// Removes `dir` when only depth's parts are in it; whether it did.
pub fn tidy_models_in(dir: &Path) -> std::io::Result<bool> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(false) };
    let mut files = Vec::new();
    for e in entries {
        let e = e?;
        let meta = e.metadata()?;
        let name = e.file_name().to_string_lossy().into_owned();
        let pinned = DEPTH_PARTS.iter().any(|(n, size)| (name == *n && meta.len() == *size) || (name == format!("{n}.part") && meta.len() <= *size));
        let checked = name == "checked.txt" && meta.len() <= 4096;
        if !meta.is_file() || !(pinned || checked) {
            return Ok(false);
        }
        files.push(e.path());
    }
    for f in &files {
        std::fs::remove_file(f)?;
    }
    std::fs::remove_dir(dir)?;
    Ok(true)
}

/// Removes depth's masks from `dir`; how many.
pub fn tidy_masks_in(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut gone = 0;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".png") || name.ends_with(".cutout.png") || name.ends_with(".mask.png") || e.metadata().map_or(true, |m| m.len() > 16 << 20) {
            continue;
        }
        let ours = std::fs::read(e.path()).ok().and_then(|b| png::read_grey(&b)).is_some_and(|(_, tag)| tag == DEPTH_TAG);
        if ours && std::fs::remove_file(e.path()).is_ok() {
            gone += 1;
        }
    }
    gone
}

/// Just enough PNG for masks: 8-bit grey, one IDAT, no filtering, and a tag
/// in a tEXt chunk (what made it).
pub mod png {
    use super::Mask;

    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    const KEYWORD: &[u8] = b"Model\0";

    fn crc(bytes: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for b in bytes {
            c ^= u32::from(*b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let c = crc(&out[start..]);
        out.extend_from_slice(&c.to_be_bytes());
    }

    pub fn write_grey(m: &Mask, tag: &str) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&m.width.to_be_bytes());
        ihdr.extend_from_slice(&m.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        let mut text = KEYWORD.to_vec();
        text.extend_from_slice(tag.as_bytes());
        chunk(&mut out, b"tEXt", &text);
        let mut raw = Vec::with_capacity((m.width as usize + 1) * m.height as usize);
        for row in m.alpha.chunks(m.width.max(1) as usize) {
            raw.push(0);
            raw.extend_from_slice(row);
        }
        chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
        chunk(&mut out, b"IEND", &[]);
        out
    }

    /// A grey PNG as `write_grey` makes them, and its tag; None for anything else.
    pub fn read_grey(bytes: &[u8]) -> Option<(Mask, String)> {
        if bytes.get(..8)? != SIGNATURE {
            return None;
        }
        let (mut at, mut size, mut tag, mut idat) = (8usize, None, String::new(), Vec::new());
        while at + 12 <= bytes.len() {
            let len = u32::from_be_bytes(bytes[at..at + 4].try_into().ok()?) as usize;
            let kind = &bytes[at + 4..at + 8];
            let data = bytes.get(at + 8..at + 8 + len)?;
            let sum = u32::from_be_bytes(bytes.get(at + 8 + len..at + 12 + len)?.try_into().ok()?);
            if crc(&bytes[at + 4..at + 8 + len]) != sum {
                return None;
            }
            match kind {
                b"IHDR" => {
                    let (w, h) = (u32::from_be_bytes(data.get(0..4)?.try_into().ok()?), u32::from_be_bytes(data.get(4..8)?.try_into().ok()?));
                    if data.get(8..13)? != [8, 0, 0, 0, 0] || w == 0 || h == 0 || w > 8192 || h > 8192 {
                        return None;
                    }
                    size = Some((w, h));
                }
                b"tEXt" => {
                    if let Some(v) = data.strip_prefix(KEYWORD) {
                        tag = String::from_utf8_lossy(v).into_owned();
                    }
                }
                b"IDAT" => idat.extend_from_slice(data),
                b"IEND" => break,
                _ => {}
            }
            at += 12 + len;
        }
        let (w, h) = size?;
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&idat, (w as usize + 1) * h as usize).ok()?;
        if raw.len() != (w as usize + 1) * h as usize {
            return None;
        }
        let mut alpha = Vec::with_capacity((w * h) as usize);
        for row in raw.chunks(w as usize + 1) {
            if row[0] != 0 {
                return None;
            }
            alpha.extend_from_slice(&row[1..]);
        }
        Some((Mask { width: w, height: h, alpha }, tag))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nightsky-cutout-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn com() {
        // SAFETY: COM for WIC on this test's thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    }

    /// A straight-alpha BGRA picture with a disc of subject at (cx, cy)
    /// (fractions), `r` of the height across; the rest clear.
    pub(crate) fn disc_png(path: &Path, w: u32, h: u32, cx: f32, cy: f32, r: f32) {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let dx = (x as f32 + 0.5 - cx * w as f32) / h as f32;
                let dy = (y as f32 + 0.5) / h as f32 - cy;
                if (dx * dx + dy * dy).sqrt() < r {
                    px[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize].copy_from_slice(&[40, 80, 200, 255]);
                }
            }
        }
        nightsky_win::image::save_png(path, &px, w, h).unwrap();
    }

    #[test]
    fn masks_go_to_disk_and_back_as_grey_pngs() {
        let m = Mask { width: 37, height: 21, alpha: (0..37 * 21).map(|i| if i % 3 == 0 { 255 } else { 0 }).collect() };
        let bytes = png::write_grey(&m, TAG);
        assert_eq!(&bytes[1..4], b"PNG");
        let (back, tag) = png::read_grey(&bytes).expect("reads");
        assert_eq!((back, tag.as_str()), (m.clone(), TAG));
        let mut broken = bytes.clone();
        let n = broken.len();
        broken[n / 2] ^= 0x40;
        assert!(png::read_grey(&broken).is_none(), "a damaged file is no mask");
    }

    #[test]
    fn a_chosen_cutout_is_kept_at_the_pictures_size_with_its_mask() {
        com();
        let d = temp("choose");
        let png = d.join("subject.png");
        // A cutout twice the picture's size, the same shape.
        disc_png(&png, 800, 500, 0.7, 0.4, 0.2);
        let out = d.join("cutouts");
        choose_in(&out, "we:1:abc", (400, 250), &png).expect("kept");
        let kept = nightsky_win::picture::facts(cutout_file(&out, "we:1:abc").to_str().unwrap()).unwrap();
        assert_eq!((kept.width, kept.height), (400, 250), "scaled once to the picture");
        let m = mask_in(&out, "we:1:abc").expect("a mask");
        assert_eq!((m.width, m.height), (400, 250));
        let s = m.subject().expect("a subject");
        assert!((s.x - 0.7).abs() < 0.02 && (s.y - 0.4).abs() < 0.02, "{s:?}");
        assert!(m.usable(), "the transitions take it");
        // A smaller cutout stays its own size: never blown up.
        disc_png(&png, 200, 125, 0.3, 0.5, 0.2);
        choose_in(&out, "k", (1600, 1000), &png).expect("kept");
        assert_eq!(mask_in(&out, "k").map(|m| (m.width, m.height)), Some((200, 125)));
        // A big one's mask is at most MASK_LONG.
        disc_png(&png, 2400, 1500, 0.5, 0.5, 0.2);
        choose_in(&out, "big", (2400, 1500), &png).expect("kept");
        assert_eq!(mask_in(&out, "big").map(|m| (m.width, m.height)), Some((1024, 640)));
        // Forgotten, both files go.
        assert!(forget_in(&out, "we:1:abc").unwrap());
        assert!(!cutout_file(&out, "we:1:abc").exists() && mask_in(&out, "we:1:abc").is_none());
        assert!(!forget_in(&out, "we:1:abc").unwrap(), "nothing left to forget");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The wall's transitions (Ink bleed, Dust) get the subject of a
    /// picture you gave a cutout, by its content, and none without one.
    #[test]
    fn the_wall_gets_the_mask_of_a_picture_with_a_cutout() {
        com();
        let d = temp("wall");
        use_dir(d.join("cutouts"));
        let picture = d.join("sea.png");
        nightsky_win::image::save_png(&picture, &vec![200u8; 320 * 200 * 4], 320, 200).unwrap();
        let png = d.join("subject.png");
        disc_png(&png, 640, 400, 0.25, 0.5, 0.2);
        let path = picture.to_str().unwrap();
        crate::wall::mask::set_source(for_wall);
        assert_eq!(crate::wall::mask::lookup(path), None, "no cutout: the plain form");
        choose(path, &png).expect("kept");
        assert!(take_changed(), "the desk is told");
        let m = crate::wall::mask::lookup(path).expect("the cutout's mask");
        assert_eq!((m.width, m.height), (320, 200), "at the picture's size");
        let s = m.subject().expect("a subject");
        assert!((s.x - 0.25).abs() < 0.02 && (s.y - 0.5).abs() < 0.02, "{s:?}");
        // A copy under another name keeps it: it goes by content.
        let copy = d.join("renamed.png");
        std::fs::copy(&picture, &copy).unwrap();
        assert!(crate::wall::mask::lookup(copy.to_str().unwrap()).is_some());
        assert!(forget(path).unwrap());
        assert_eq!(crate::wall::mask::lookup(path), None, "forgotten");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_cutout_of_another_shape_or_without_clear_parts_is_refused() {
        com();
        let d = temp("refuse");
        let png = d.join("subject.png");
        disc_png(&png, 500, 500, 0.5, 0.5, 0.2);
        let e = choose_in(&d, "k", (1600, 1000), &png).unwrap_err();
        assert!(e.contains("shape"), "{e}");
        let opaque = vec![255u8; 160 * 100 * 4];
        nightsky_win::image::save_png(&png, &opaque, 160, 100).unwrap();
        let e = choose_in(&d, "k", (1600, 1000), &png).unwrap_err();
        assert!(e.contains("nothing clear"), "{e}");
        nightsky_win::image::save_png(&png, &vec![0u8; 160 * 100 * 4], 160, 100).unwrap();
        assert!(choose_in(&d, "k", (1600, 1000), &png).is_err(), "all clear");
        std::fs::write(&png, b"not a picture").unwrap();
        assert!(choose_in(&d, "k", (1600, 1000), &png).is_err());
        assert!(!mask_file(&d, "k").exists(), "nothing kept");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn coverage_shrinks_by_its_mean() {
        let m = shrink(&[0, 255, 255, 255, 0, 0, 0, 0], 4, 2, 2);
        assert_eq!((m.width, m.height, m.alpha.clone()), (2, 1, vec![63, 127]));
        assert_eq!(fit_long(3000, 1000, 1024), (1024, 341));
        assert_eq!(fit_long(300, 100, 1024), (300, 100), "never larger");
        assert_eq!(straight(&[50, 100, 0, 128, 9, 9, 9, 0]), vec![100, 199, 0, 128, 9, 9, 9, 0]);
    }

    #[test]
    fn the_depth_models_folder_goes_only_when_it_holds_only_its_parts() {
        let d = temp("models");
        let models = d.join("models");
        std::fs::create_dir_all(&models).unwrap();
        let sized = |name: &str, len: u64| std::fs::File::create(models.join(name)).unwrap().set_len(len).unwrap();
        for (n, size) in DEPTH_PARTS {
            sized(n, size);
        }
        sized("BiRefNet_lite_fp16.onnx.part", 1000);
        std::fs::write(models.join("checked.txt"), "onnxruntime.dll 1:2").unwrap();
        // Something else in it: all of it stays.
        std::fs::write(models.join("mine.onnx"), b"yours").unwrap();
        assert!(!tidy_models_in(&models).unwrap());
        assert!(models.join("DirectML.dll").exists() && models.join("mine.onnx").exists());
        std::fs::remove_file(models.join("mine.onnx")).unwrap();
        // A part of another size: it stays.
        sized("DirectML.dll", 5);
        assert!(!tidy_models_in(&models).unwrap());
        sized("DirectML.dll", DEPTH_PARTS[2].1);
        // Only its parts: gone.
        assert!(tidy_models_in(&models).unwrap());
        assert!(!models.exists());
        assert!(!tidy_models_in(&models).unwrap(), "no folder, nothing to do");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_the_depth_models_masks_leave_the_cutouts_folder() {
        com();
        let d = temp("masks");
        let m = Mask { width: 4, height: 2, alpha: vec![255; 8] };
        std::fs::write(d.join("0123456789abcdef.png"), png::write_grey(&m, DEPTH_TAG)).unwrap();
        std::fs::write(d.join("other.png"), png::write_grey(&m, "someone-else")).unwrap();
        std::fs::write(d.join("photo.png"), b"not grey").unwrap();
        let png = d.join("subject.png");
        disc_png(&png, 160, 100, 0.5, 0.5, 0.2);
        choose_in(&d, "k", (160, 100), &png).unwrap();
        assert_eq!(tidy_masks_in(&d), 1);
        assert!(!d.join("0123456789abcdef.png").exists());
        assert!(d.join("other.png").exists() && d.join("photo.png").exists() && png.exists());
        assert!(mask_in(&d, "k").is_some() && cutout_file(&d, "k").exists(), "a cutout you chose stays");
        let _ = std::fs::remove_dir_all(&d);
    }
}
