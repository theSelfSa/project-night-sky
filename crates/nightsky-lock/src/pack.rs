//! The prepared folder: `scene.bin`, the design and the wallpaper it shows, and
//! `facts.bin`, what it says besides the time.
//!
//! Any program of yours can write there, so the reader takes nothing it isn't
//! sure of: a fixed layout, a limit on every size, the whole file accounted
//! for, and raw pixels rather than a picture file, which would need a decoder.
//! What it refuses isn't shown, and Windows' own lock screen is there instead.

use std::io::{Read, Write};
use std::os::windows::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use nightsky_lockart::{Design, Ground, Layers, Pixels, Song, Weather};

pub const SCENE: &str = "scene.bin";
pub const FACTS: &str = "facts.bin";

const SCENE_MARK: &[u8; 8] = b"CHKLKS02";
const FACTS_MARK: &[u8; 8] = b"CHKLKF02";
/// A picture's side is at most this: more than any screen it's drawn on needs.
pub const MOST_SIDE: u32 = 4096;
/// The mark, the design, what it stands on, and how many pictures: each has
/// its size after it.
const SCENE_HEAD: usize = 8 + 1 + 1 + 1;
const SCENE_MOST: u64 = SCENE_HEAD as u64 + 2 * (8 + MOST_SIDE as u64 * MOST_SIDE as u64 * 4);
const FACTS_MOST: u64 = 2048;
/// Letters in one line of text.
pub const MOST_TEXT: usize = 100;

#[derive(Clone, Debug)]
pub struct Prepared {
    pub design: Design,
    pub layers: Layers,
}

/// Something to say until `until` (seconds since 1970): with the background app
/// gone, an old song or yesterday's weather must not stay up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Until<T> {
    pub what: T,
    pub until: u64,
}

impl<T> Until<T> {
    pub fn at(&self, now: u64) -> Option<&T> {
        (now < self.until).then_some(&self.what)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub hour24: bool,
    /// Nothing moves.
    pub still: bool,
    /// The battery shows; the window reads it from Windows.
    pub battery: bool,
    pub weather: Option<Until<Weather>>,
    pub song: Option<Until<Song>>,
    /// A time, "11:00", never what the meeting is about.
    pub meeting: Option<Until<String>>,
    /// The background app has just seen the wallpaper move, with nothing of
    /// yours on the desktop. The window looks for itself as well.
    pub moves: Option<Until<()>>,
}

/// Why a file was refused, for the log: never what was in it.
pub type Refused = &'static str;

// ------------------------------------------------------------------- reading

/// Reads a whole file of at most `most` bytes: an ordinary file, not a link, a
/// pipe or a device.
fn whole(path: &Path, most: u64) -> Result<Vec<u8>, Refused> {
    /// FILE_FLAG_OPEN_REPARSE_POINT: a link is opened itself, not followed.
    const NOT_THROUGH_LINKS: u32 = 0x0020_0000;
    const LINK: u32 = 0x400;
    let mut file = std::fs::OpenOptions::new().read(true).custom_flags(NOT_THROUGH_LINKS).open(path).map_err(|_| "it isn't there")?;
    let about = file.metadata().map_err(|_| "it can't be read")?;
    let kind = about.file_type();
    if !about.is_file() || about.file_attributes() & LINK != 0 || kind.is_symlink_file() {
        return Err("it isn't an ordinary file");
    }
    if about.len() > most {
        return Err("it's too large");
    }
    let mut bytes = vec![0; about.len() as usize];
    file.read_exact(&mut bytes).map_err(|_| "it can't be read")?;
    Ok(bytes)
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Refused> {
        let (now, rest) = self.0.split_at_checked(n).ok_or("it ends too soon")?;
        self.0 = rest;
        Ok(now)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Refused> {
        self.take(N)?.try_into().map_err(|_| "it ends too soon")
    }
    fn byte(&mut self) -> Result<u8, Refused> {
        Ok(self.array::<1>()?[0])
    }
    fn yes(&mut self) -> Result<bool, Refused> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("a yes or no is neither"),
        }
    }
    fn u32(&mut self) -> Result<u32, Refused> {
        self.array().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Result<u64, Refused> {
        self.array().map(u64::from_le_bytes)
    }
    fn text(&mut self) -> Result<String, Refused> {
        let len = usize::from(u16::from_le_bytes(self.array()?));
        if len > MOST_TEXT * 4 {
            return Err("a text is too long");
        }
        let text = std::str::from_utf8(self.take(len)?).map_err(|_| "a text isn't text")?;
        if text.chars().count() > MOST_TEXT || text.chars().any(odd) {
            return Err("a text has what it shouldn't");
        }
        Ok(text.to_string())
    }
    fn maybe<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T, Refused>) -> Result<Option<Until<T>>, Refused> {
        if !self.yes()? {
            return Ok(None);
        }
        let until = self.u64()?;
        Ok(Some(Until { what: read(self)?, until }))
    }
    fn end(&self) -> Result<(), Refused> {
        if self.0.is_empty() { Ok(()) } else { Err("there's more than there should be") }
    }
}

/// Control characters, and the ones that turn the reading direction around.
fn odd(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FFF9}'..='\u{FFFB}')
}

fn pixels(b: &mut Bytes) -> Result<Pixels, Refused> {
    let (w, h) = (b.u32()?, b.u32()?);
    if !(1..=MOST_SIDE).contains(&w) || !(1..=MOST_SIDE).contains(&h) {
        return Err("a picture's size is wrong");
    }
    let bgra = b.take(w as usize * h as usize * 4)?.to_vec();
    Ok(Pixels { w, h, bgra })
}

/// As they're written, by number.
const GROUNDS: [Ground; 3] = [Ground::Own, Ground::Wallpaper, Ground::Clear];

pub fn scene_of(bytes: &[u8]) -> Result<Prepared, Refused> {
    let mut b = Bytes(bytes);
    if &b.array::<8>()? != SCENE_MARK {
        return Err("it isn't from this version");
    }
    let design = *Design::ALL.get(usize::from(b.byte()?)).ok_or("there's no such design")?;
    let ground = *GROUNDS.get(usize::from(b.byte()?)).ok_or("there's nothing like that to stand on")?;
    let layers = match b.byte()? {
        // A design that stands on the wallpaper has it.
        0 if ground != Ground::Own => return Err("the wallpaper isn't there"),
        0 => Layers::default(),
        1 => Layers { back: Some(pixels(&mut b)?), front: None, ground },
        2 => {
            let (back, front) = (pixels(&mut b)?, pixels(&mut b)?);
            if (back.w, back.h) != (front.w, front.h) {
                return Err("the cutout isn't the picture's size");
            }
            Layers { back: Some(back), front: Some(front), ground }
        }
        _ => return Err("there are too many pictures"),
    };
    b.end()?;
    Ok(Prepared { design, layers })
}

pub fn facts_of(bytes: &[u8]) -> Result<Told, Refused> {
    let mut b = Bytes(bytes);
    if &b.array::<8>()? != FACTS_MARK {
        return Err("it isn't from this version");
    }
    let (hour24, still, battery) = (b.yes()?, b.yes()?, b.yes()?);
    let weather = b.maybe(|b| {
        let degrees = i32::from_le_bytes(b.array()?);
        if !(-200..=300).contains(&degrees) {
            return Err("the temperature can't be right");
        }
        Ok(Weather { degrees, sky: b.text()? })
    })?;
    let song = b.maybe(|b| Ok(Song { title: b.text()?, artist: b.text()? }))?;
    let meeting = b.maybe(Bytes::text)?;
    let moves = b.maybe(|_| Ok(()))?;
    b.end()?;
    Ok(Told { hour24, still, battery, weather, song, meeting, moves })
}

pub fn read_scene(folder: &Path) -> Result<Prepared, Refused> {
    scene_of(&whole(&folder.join(SCENE), SCENE_MOST)?)
}

pub fn read_facts(folder: &Path) -> Result<Told, Refused> {
    facts_of(&whole(&folder.join(FACTS), FACTS_MOST)?)
}

// ------------------------------------------------------------------- writing

/// Text as the reader takes it: one line, no control characters, not too long.
pub fn tidy(text: &str) -> String {
    let line: String = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !odd(*c)).collect();
    let line = line.trim();
    if line.chars().count() <= MOST_TEXT {
        return line.to_string();
    }
    line.chars().take(MOST_TEXT - 1).collect::<String>().trim_end().to_string() + "…"
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    let text = tidy(text);
    out.extend((text.len() as u16).to_le_bytes());
    out.extend(text.as_bytes());
}

fn put_maybe<T>(out: &mut Vec<u8>, what: &Option<Until<T>>, put: impl FnOnce(&mut Vec<u8>, &T)) {
    out.push(u8::from(what.is_some()));
    if let Some(w) = what {
        out.extend(w.until.to_le_bytes());
        put(out, &w.what);
    }
}

pub fn facts_bytes(t: &Told) -> Vec<u8> {
    let mut out = FACTS_MARK.to_vec();
    out.extend([t.hour24, t.still, t.battery].map(u8::from));
    put_maybe(&mut out, &t.weather, |out, w| {
        out.extend(w.degrees.clamp(-200, 300).to_le_bytes());
        put_text(out, &w.sky);
    });
    put_maybe(&mut out, &t.song, |out, s| {
        put_text(out, &s.title);
        put_text(out, &s.artist);
    });
    put_maybe(&mut out, &t.meeting, |out, m| put_text(out, m));
    put_maybe(&mut out, &t.moves, |_, ()| {});
    out
}

/// Writes it beside its place, then moves it there: a reader sees the old one
/// or the new one, never half of one.
fn put(folder: &Path, name: &str, parts: &[&[u8]]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let part = folder.join(format!("{name}.part"));
    let done = (|| {
        let mut file = std::fs::File::create(&part)?;
        for p in parts {
            file.write_all(p)?;
        }
        drop(file);
        std::fs::rename(&part, folder.join(name))
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

pub fn write_facts(folder: &Path, told: &Told) -> std::io::Result<()> {
    put(folder, FACTS, &[&facts_bytes(told)])
}

/// Pictures the reader wouldn't take are an error here, not a surprise later.
pub fn write_scene(folder: &Path, design: Design, layers: &Layers) -> std::io::Result<()> {
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, why.to_string());
    let shown: Vec<&Pixels> = match (&layers.back, &layers.front) {
        (Some(b), Some(f)) if (b.w, b.h) == (f.w, f.h) => vec![b, f],
        (Some(b), None) => vec![b],
        (None, None) => vec![],
        _ => return Err(bad("the cutout and the picture don't go together")),
    };
    if shown.is_empty() && layers.ground != Ground::Own {
        return Err(bad("there's no wallpaper to stand on"));
    }
    if shown.iter().any(|p| !p.sound() || p.w > MOST_SIDE || p.h > MOST_SIDE) {
        return Err(bad("a picture's size is wrong"));
    }
    let at = Design::ALL.iter().position(|d| *d == design).unwrap_or(0) as u8;
    let mut head = SCENE_MARK.to_vec();
    let ground = GROUNDS.iter().position(|g| *g == layers.ground).unwrap_or(0) as u8;
    head.extend([at, ground, shown.len() as u8]);
    let sizes: Vec<[u8; 8]> = shown.iter().map(|p| (u64::from(p.w) | u64::from(p.h) << 32).to_le_bytes()).collect();
    let mut parts: Vec<&[u8]> = vec![&head];
    for (size, p) in sizes.iter().zip(&shown) {
        parts.push(size);
        parts.push(&p.bgra);
    }
    put(folder, SCENE, &parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let f = std::env::temp_dir().join(format!("nightsky-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&f);
        std::fs::create_dir_all(&f).unwrap();
        f
    }

    fn picture(w: u32, h: u32, n: u8) -> Pixels {
        Pixels { w, h, bgra: vec![n; (w * h * 4) as usize] }
    }

    fn told() -> Told {
        Told {
            hour24: true,
            still: false,
            battery: true,
            weather: Some(Until { what: Weather { degrees: -4, sky: "Light rain".into() }, until: 100 }),
            song: Some(Until { what: Song { title: "夜に駆ける".into(), artist: "YOASOBI".into() }, until: 200 }),
            meeting: Some(Until { what: "11:00".into(), until: 300 }),
            moves: Some(Until { what: (), until: 400 }),
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        let f = folder("round");
        write_facts(&f, &told()).unwrap();
        assert_eq!(read_facts(&f).unwrap(), told());
        write_facts(&f, &Told::default()).unwrap();
        assert_eq!(read_facts(&f).unwrap(), Told::default());
        for (i, design) in Design::ALL.into_iter().enumerate() {
            let layers = match i % 3 {
                0 => Layers::default(),
                1 => Layers { back: Some(picture(5, 3, 7)), ground: GROUNDS[i / 3 % 3], ..Default::default() },
                _ => Layers { back: Some(picture(5, 3, 7)), front: Some(picture(5, 3, 9)), ground: GROUNDS[i / 3 % 3] },
            };
            write_scene(&f, design, &layers).unwrap();
            let got = read_scene(&f).unwrap();
            assert_eq!((got.design, got.layers.back, got.layers.front, got.layers.ground), (design, layers.back, layers.front, layers.ground));
        }
        assert_eq!(std::fs::read_dir(&f).unwrap().count(), 2, "nothing half written stays");
        std::fs::remove_dir_all(f).unwrap();
    }

    #[test]
    fn a_file_cut_short_or_with_more_in_it_is_refused() {
        let whole = facts_bytes(&told());
        for n in 0..whole.len() {
            assert!(facts_of(&whole[..n]).is_err(), "{n} bytes of {}", whole.len());
        }
        assert!(facts_of(&[&whole[..], &[0]].concat()).is_err());
        let f = folder("short");
        write_scene(&f, Design::Hatch, &Layers { back: Some(picture(4, 4, 1)), front: Some(picture(4, 4, 2)), ..Default::default() }).unwrap();
        let whole = std::fs::read(f.join(SCENE)).unwrap();
        for n in 0..whole.len() {
            assert!(scene_of(&whole[..n]).is_err(), "{n}");
        }
        assert!(scene_of(&[&whole[..], &[0]].concat()).is_err());
        std::fs::remove_dir_all(f).unwrap();
    }

    /// Any byte changed to anything: refused or read, never a panic, and what
    /// is read keeps to the limits.
    #[test]
    fn changed_bytes_never_break_it() {
        let whole = facts_bytes(&told());
        for at in 0..whole.len() {
            for to in 0..=255u8 {
                let mut b = whole.clone();
                b[at] = to;
                if let Ok(t) = facts_of(&b) {
                    let texts = [t.weather.map(|w| w.what.sky), t.song.map(|s| s.what.title), t.meeting.map(|m| m.what)];
                    assert!(texts.into_iter().flatten().all(|t| t.chars().count() <= MOST_TEXT && !t.chars().any(odd)));
                }
            }
        }
        let mut head = SCENE_MARK.to_vec();
        head.extend([1, 0, 1]);
        for (w, h) in [(0, 1), (1, 0), (MOST_SIDE + 1, 1), (u32::MAX, u32::MAX), (MOST_SIDE, MOST_SIDE)] {
            let b = [&head[..], &w.to_le_bytes(), &h.to_le_bytes(), &[0; 64]].concat();
            assert!(scene_of(&b).is_err(), "{w} x {h}");
        }
    }

    #[test]
    fn a_large_file_a_folder_and_a_missing_one_are_refused() {
        let f = folder("odd");
        assert_eq!(read_facts(&f), Err("it isn't there"));
        std::fs::write(f.join(FACTS), vec![0; FACTS_MOST as usize + 1]).unwrap();
        assert_eq!(read_facts(&f), Err("it's too large"));
        std::fs::remove_file(f.join(FACTS)).unwrap();
        std::fs::create_dir(f.join(FACTS)).unwrap();
        assert!(read_facts(&f).is_err());
        std::fs::remove_dir_all(f).unwrap();
    }

    /// The longest facts there can be still fit what the reader takes.
    #[test]
    fn the_longest_facts_fit() {
        let long = "𠮷".repeat(500);
        let t = Told {
            weather: Some(Until { what: Weather { degrees: 9999, sky: long.clone() }, until: u64::MAX }),
            song: Some(Until { what: Song { title: long.clone(), artist: long.clone() }, until: 1 }),
            meeting: Some(Until { what: long, until: 1 }),
            ..told()
        };
        let bytes = facts_bytes(&t);
        assert!(bytes.len() as u64 <= FACTS_MOST, "{}", bytes.len());
        let back = facts_of(&bytes).unwrap();
        assert_eq!(back.weather.unwrap().what.degrees, 300);
        assert!(back.song.unwrap().what.title.ends_with('…'));
    }

    #[test]
    fn text_is_one_plain_line() {
        assert_eq!(tidy("  a\nb\t\u{202E}c\u{7}  "), "a b c");
        assert_eq!(tidy(""), "");
    }

    #[test]
    fn what_has_gone_by_is_not_said() {
        let u = Until { what: 1, until: 10 };
        assert_eq!((u.at(9), u.at(10)), (Some(&1), None));
    }

    #[test]
    fn a_picture_the_reader_would_refuse_is_not_written() {
        let f = folder("refuse");
        let wrong = Pixels { w: 4, h: 4, bgra: vec![0; 3] };
        assert!(write_scene(&f, Design::Quiet, &Layers { back: Some(wrong), ..Default::default() }).is_err());
        assert!(write_scene(&f, Design::Depth, &Layers { back: Some(picture(4, 4, 0)), front: Some(picture(2, 2, 0)), ..Default::default() }).is_err());
        assert!(write_scene(&f, Design::Depth, &Layers { front: Some(picture(2, 2, 0)), ..Default::default() }).is_err());
        assert!(write_scene(&f, Design::Dial, &Layers { ground: Ground::Clear, ..Default::default() }).is_err());
        assert!(!f.join(SCENE).exists());
        assert!(scene_of(&[&SCENE_MARK[..], &[3, 2, 0]].concat()).is_err(), "nor read");
        assert!(scene_of(&[&SCENE_MARK[..], &[3, 3, 0]].concat()).is_err());
        assert!(scene_of(&[&SCENE_MARK[..], &[3, 0, 0]].concat()).is_ok());
        std::fs::remove_dir_all(f).unwrap();
    }
}
