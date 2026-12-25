//! Live lyrics, when you turn them on: timed lines from LRCLIB, a free lyrics
//! service, kept on this PC so a song is asked for once.
//!
//! Only a song's artist, title, album and length are sent, and only when
//! lyrics are on and the song changes. Nothing else goes: no account, no
//! history, nothing about you. A song it doesn't know is kept as "not found"
//! for a week, so it isn't asked again with every play.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::island::Show;
use crate::log;

/// Where lyrics come from.
const HOST: &str = "lrclib.net";
/// The longest answer taken: a song's lyrics are a few kilobytes.
const MOST_BYTES: usize = 256 * 1024;
/// How long "not found" (or found without timing) is kept before it's asked again.
const NOT_FOUND_FOR: Duration = Duration::from_secs(7 * 24 * 3600);
/// The most songs kept; past it the oldest go.
const MOST_KEPT: usize = 1500;

/// A song, as it's asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub artist: String,
    pub title: String,
    pub album: String,
    /// Seconds, when the player says.
    pub duration: Option<f64>,
}

/// One timed line: from `at` seconds into the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: f64,
    pub text: String,
}

/// What was found for a song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Timed lines, which follow the song.
    Synced,
    /// Words without times: nothing to follow along with.
    Plain,
    Instrumental,
    Missing,
    /// The service couldn't be reached (kept for this play only).
    Failed,
}

/// A song's lyrics, as the island reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Lyrics {
    pub artist: String,
    pub title: String,
    pub found: Found,
    pub lines: Vec<Line>,
}

impl Lyrics {
    /// Whether these are the lyrics of the song with this title and artist.
    pub fn of(&self, title: &str, artist: &str) -> bool {
        self.title == title && self.artist == artist
    }

    /// The line sung `position` seconds in, `offset` seconds later than its
    /// time (less than nothing: sooner); none before the first, and none for
    /// a pause between lines.
    pub fn line_at(&self, position: f64, offset: f64) -> Option<&str> {
        let at = line_index(&self.lines, position - offset)?;
        Some(self.lines[at].text.as_str()).filter(|t| !t.is_empty())
    }

    /// Seconds from `position` until the line changes, with the same offset.
    pub fn next_change(&self, position: f64, offset: f64) -> Option<f64> {
        let t = position - offset;
        self.lines.iter().find(|l| l.at > t).map(|l| l.at - t)
    }
}

/// The last line started at or before `t`.
fn line_index(lines: &[Line], t: f64) -> Option<usize> {
    lines.iter().rposition(|l| l.at <= t)
}

/// Reads LRC text: `[mm:ss.xx]words`, more than one time on a line for a
/// line sung again, and an `[offset:±ms]` tag if there is one. Word timings
/// inside a line (`<mm:ss.xx>`) and other tags are left out.
pub fn parse_lrc(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut offset = 0.0;
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(tag) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let (inside, after) = tag;
            if let Some(ms) = inside.strip_prefix("offset:") {
                offset = ms.trim().trim_start_matches('+').parse::<f64>().unwrap_or(0.0) / 1000.0;
            } else if let Some(t) = time_of(inside) {
                times.push(t);
            }
            rest = after;
        }
        let words = strip_word_times(rest).trim().to_string();
        for t in times {
            lines.push(Line { at: t, text: words.clone() });
        }
    }
    // An LRC offset makes every line sooner by that much.
    for l in &mut lines {
        l.at = (l.at - offset).max(0.0);
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    lines
}

/// `mm:ss`, `mm:ss.xx`, `mm:ss.xxx` or `mm:ss:xx`, in seconds.
fn time_of(tag: &str) -> Option<f64> {
    let (minutes, rest) = tag.split_once(':')?;
    let minutes: u32 = minutes.trim().parse().ok()?;
    let rest = rest.replacen(':', ".", 1);
    let seconds: f64 = rest.trim().parse().ok()?;
    (0.0..60.0).contains(&seconds).then_some(f64::from(minutes) * 60.0 + seconds)
}

/// Words without their `<mm:ss.xx>` timings.
fn strip_word_times(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        match rest[open..].find('>') {
            Some(close) if time_of(&rest[open + 1..open + close]).is_some() => {
                out.push_str(&rest[..open]);
                rest = &rest[open + close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Track {
    /// The address asked: the song's artist, title, album and whole seconds,
    /// those it has, and nothing else.
    pub fn query(&self) -> String {
        let mut q = format!("/api/get?artist_name={}&track_name={}", encode(&self.artist), encode(&self.title));
        if !self.album.trim().is_empty() {
            q.push_str(&format!("&album_name={}", encode(&self.album)));
        }
        if let Some(d) = self.duration.filter(|d| *d > 0.0) {
            q.push_str(&format!("&duration={}", d.round() as u64));
        }
        q
    }

    /// Whether it's worth asking about: a title and an artist.
    pub fn askable(&self) -> bool {
        !self.title.trim().is_empty() && !self.artist.trim().is_empty()
    }

    /// The same song, whichever player plays it.
    fn key(&self) -> String {
        format!("{}\u{1}{}\u{1}{}\u{1}{}", self.artist.to_lowercase(), self.title.to_lowercase(), self.album.to_lowercase(), self.duration.map_or(0, |d| d.round() as u64))
    }

    /// Its file in the cache: a hash of the song, so no name is a path.
    fn file(&self) -> String {
        // FNV-1a, 64 bits: stable across versions, unlike the standard hasher.
        let hash = self.key().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        format!("{hash:016x}.json")
    }
}

/// Text made safe for an address: letters, digits and `-_.~` as they are,
/// anything else as its UTF-8 bytes in `%XX`.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.trim().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// What an answer says: lyrics, or that there are none, or nothing to go
/// on (no answer, or one that isn't understood).
fn from_answer(track: &Track, answer: Option<(u32, Vec<u8>)>) -> Lyrics {
    let mut lyrics = Lyrics { artist: track.artist.clone(), title: track.title.clone(), found: Found::Failed, lines: Vec::new() };
    match answer {
        Some((404, _)) => lyrics.found = Found::Missing,
        Some((200, body)) => {
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else { return lyrics };
            let text = |k: &str| v.get(k).and_then(serde_json::Value::as_str).unwrap_or_default();
            let lines = parse_lrc(text("syncedLyrics"));
            lyrics.found = if !lines.is_empty() {
                Found::Synced
            } else if v.get("instrumental").and_then(serde_json::Value::as_bool) == Some(true) {
                Found::Instrumental
            } else if !text("plainLyrics").trim().is_empty() {
                Found::Plain
            } else {
                Found::Missing
            };
            lyrics.lines = lines;
        }
        _ => {}
    }
    lyrics
}

fn found_name(found: Found) -> &'static str {
    match found {
        Found::Synced => "synced",
        Found::Plain => "plain",
        Found::Instrumental => "instrumental",
        Found::Missing => "none",
        Found::Failed => "failed",
    }
}

fn found_from(name: &str) -> Option<Found> {
    Some(match name {
        "synced" => Found::Synced,
        "plain" => Found::Plain,
        "instrumental" => Found::Instrumental,
        "none" => Found::Missing,
        _ => return None,
    })
}

/// `%LOCALAPPDATA%\\Project Night Sky\\lyrics`.
pub fn cache_dir() -> PathBuf {
    crate::paths::log_file().with_file_name("lyrics")
}

/// Lyrics kept for `track`: timed ones always, the rest for a week.
fn read_kept(dir: &Path, track: &Track, now: u64) -> Option<Lyrics> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(track.file())).ok()?).ok()?;
    let found = found_from(v.get("found")?.as_str()?)?;
    let at = v.get("at").and_then(serde_json::Value::as_u64).unwrap_or(0);
    if found != Found::Synced && now.saturating_sub(at) > NOT_FOUND_FOR.as_secs() {
        return None;
    }
    let lines = v.get("lines").and_then(serde_json::Value::as_array).map_or_else(Vec::new, |list| {
        list.iter().filter_map(|l| Some(Line { at: l.get(0)?.as_f64()?, text: l.get(1)?.as_str()?.to_string() })).collect()
    });
    Some(Lyrics { artist: track.artist.clone(), title: track.title.clone(), found, lines })
}

/// Keeps what was found (never a failure), and lets the oldest go past the most kept.
fn keep(dir: &Path, track: &Track, lyrics: &Lyrics, now: u64) {
    if lyrics.found == Found::Failed || std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let lines: Vec<serde_json::Value> = lyrics.lines.iter().map(|l| serde_json::json!([l.at, l.text])).collect();
    let text = serde_json::json!({ "v": 1, "found": found_name(lyrics.found), "at": now, "lines": lines }).to_string();
    let path = dir.join(track.file());
    let part = path.with_extension("json.part");
    if std::fs::write(&part, text).and_then(|_| std::fs::rename(&part, &path)).is_err() {
        log::warn("lyrics: couldn't keep a song's lyrics");
        return;
    }
    prune(dir, MOST_KEPT);
}

/// The oldest files go once there are more than `most`.
fn prune(dir: &Path, most: usize) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, PathBuf)> = list.filter_map(|e| e.ok()).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if files.len() <= most {
        return;
    }
    files.sort();
    for (_, path) in files.iter().take(files.len() - most) {
        let _ = std::fs::remove_file(path);
    }
}

/// How a song's lyrics are asked for: the path, and the status and body.
pub type Fetch = Box<dyn Fn(&str) -> Option<(u32, Vec<u8>)> + Send>;
/// Where what's found goes.
pub type Sink = Box<dyn Fn(Show) + Send>;

/// Looks lyrics up on its own thread as songs change, while they're on.
pub struct LyricsWorker {
    tx: Sender<Option<Track>>,
    on: Arc<AtomicBool>,
    /// The song last passed on, so a song is looked up once per change.
    last: Mutex<Option<Track>>,
    tell: Arc<Mutex<Sink>>,
}

impl LyricsWorker {
    /// Asks LRCLIB, keeping lyrics in [`cache_dir`].
    pub fn start(island: crate::island::Island) -> Self {
        let tell = move |show: crate::island::Show| {
            // The desk's media widget sings along too.
            if let crate::island::Show::Lyrics(l) = &show {
                crate::desk::feed::set_lyrics(l.clone());
            }
            island.show(show);
        };
        Self::start_with(Box::new(tell), cache_dir(), Box::new(|path| nightsky_win::http::fetch(HOST, path, MOST_BYTES)))
    }

    pub fn start_with(sink: Sink, dir: PathBuf, fetch: Fetch) -> Self {
        let (tx, rx) = channel::<Option<Track>>();
        let tell = Arc::new(Mutex::new(sink));
        let told = tell.clone();
        let _ = std::thread::Builder::new().name("nightsky-lyrics".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                // Songs skipped through quickly: only the last one is looked up.
                let track = rx.try_iter().last().unwrap_or(first);
                let show = track.map(|t| {
                    let lyrics = read_kept(&dir, &t, crate::now::unix()).unwrap_or_else(|| {
                        let found = from_answer(&t, fetch(&t.query()));
                        keep(&dir, &t, &found, crate::now::unix());
                        found
                    });
                    Arc::new(lyrics)
                });
                (told.lock().unwrap_or_else(|p| p.into_inner()))(Show::Lyrics(show));
            }
        });
        Self { tx, on: Arc::new(AtomicBool::new(false)), last: Mutex::new(None), tell }
    }

    /// Lyrics on or off. Off, the island lets go of what it had; on again,
    /// the song playing is looked up at the next look.
    pub fn set_on(&self, on: bool) {
        if self.on.swap(on, Ordering::AcqRel) != on {
            *self.last.lock().unwrap_or_else(|p| p.into_inner()) = None;
            if !on {
                (self.tell.lock().unwrap_or_else(|p| p.into_inner()))(Show::Lyrics(None));
            }
        }
    }

    pub fn on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// The song the island shows now (none: nothing plays). Looked up only
    /// while lyrics are on, and only when it changed.
    pub fn heard(&self, track: Option<Track>) {
        if !self.on() {
            return;
        }
        let track = track.filter(Track::askable);
        let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
        if last.as_ref().map(Track::key) == track.as_ref().map(Track::key) {
            return;
        }
        last.clone_from(&track);
        let _ = self.tx.send(track);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    fn song(title: &str) -> Track {
        Track { artist: "Harbour Lights".into(), title: title.into(), album: "Tide Tables".into(), duration: Some(201.4) }
    }

    /// A made-up song's answer, as LRCLIB writes it.
    const ANSWER: &str = r#"{"id":1,"trackName":"Low Tide","artistName":"Harbour Lights","albumName":"Tide Tables","duration":201.0,"instrumental":false,"plainLyrics":"First line\nSecond line","syncedLyrics":"[00:12.50] First line\n[00:15.00]\n[00:17.25][01:02.00] Second line"}"#;

    #[test]
    fn timed_lines_are_read_in_order_with_repeats_and_gaps() {
        let lines = parse_lrc("[ar:Harbour Lights]\n[00:17.25][01:02.00] Second <00:17.80>line\n[00:12.50]First line\n[00:15.00]\n[1:05.5]Last");
        let at: Vec<(f64, &str)> = lines.iter().map(|l| (l.at, l.text.as_str())).collect();
        assert_eq!(at, vec![(12.5, "First line"), (15.0, ""), (17.25, "Second line"), (62.0, "Second line"), (65.5, "Last")]);
        // An offset tag makes every line sooner.
        assert_eq!(parse_lrc("[offset:+500]\n[00:10.00]Hi")[0].at, 9.5);
        assert!(parse_lrc("plain words, no times").is_empty());
    }

    #[test]
    fn the_line_follows_the_song_and_the_offset_moves_it() {
        let l = from_answer(&song("Low Tide"), Some((200, ANSWER.as_bytes().to_vec())));
        assert_eq!(l.found, Found::Synced);
        assert_eq!(l.line_at(5.0, 0.0), None, "before the first line");
        assert_eq!(l.line_at(13.0, 0.0), Some("First line"));
        assert_eq!(l.line_at(15.5, 0.0), None, "a pause between lines");
        assert_eq!(l.line_at(20.0, 0.0), Some("Second line"));
        // Half a second later than its time: at 12.8 s it hasn't come yet.
        assert_eq!(l.line_at(12.8, 0.5), None);
        assert_eq!(l.line_at(12.8, -0.5), Some("First line"));
        assert_eq!(l.next_change(13.0, 0.0), Some(2.0));
        assert_eq!(l.next_change(70.0, 0.0), None, "after the last");
        assert!(l.of("Low Tide", "Harbour Lights") && !l.of("Low Tide", "Someone Else"));
    }

    #[test]
    fn an_answer_says_found_not_found_or_failed() {
        let t = song("Low Tide");
        assert_eq!(from_answer(&t, Some((404, br#"{"name":"TrackNotFound","statusCode":404}"#.to_vec()))).found, Found::Missing);
        assert_eq!(from_answer(&t, None).found, Found::Failed, "no answer");
        assert_eq!(from_answer(&t, Some((500, Vec::new()))).found, Found::Failed);
        assert_eq!(from_answer(&t, Some((200, b"not json".to_vec()))).found, Found::Failed);
        assert_eq!(from_answer(&t, Some((200, br#"{"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#.to_vec()))).found, Found::Instrumental);
        assert_eq!(from_answer(&t, Some((200, br#"{"instrumental":false,"plainLyrics":"words","syncedLyrics":null}"#.to_vec()))).found, Found::Plain);
    }

    #[test]
    fn only_the_song_is_sent() {
        let q = Track { artist: "Harbour Lights".into(), title: "Low Tide (Live)".into(), album: "Tide & Tables".into(), duration: Some(201.4) }.query();
        assert_eq!(q, "/api/get?artist_name=Harbour%20Lights&track_name=Low%20Tide%20%28Live%29&album_name=Tide%20%26%20Tables&duration=201");
        // Without an album or a length, those are left out rather than sent empty.
        let bare = Track { artist: "Harbour Lights".into(), title: "Low Tide".into(), album: String::new(), duration: None }.query();
        assert_eq!(bare, "/api/get?artist_name=Harbour%20Lights&track_name=Low%20Tide");
        assert_eq!(encode("Café"), "Caf%C3%A9");
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nightsky-lyrics-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn what_was_found_is_kept_and_not_found_only_for_a_week() {
        let dir = temp("keep");
        let t = song("Low Tide");
        let l = from_answer(&t, Some((200, ANSWER.as_bytes().to_vec())));
        keep(&dir, &t, &l, 1000);
        assert_eq!(read_kept(&dir, &t, 1000 + 400 * 24 * 3600), Some(l), "timed lyrics stay");
        let gone = song("Night Swim");
        let none = from_answer(&gone, Some((404, Vec::new())));
        keep(&dir, &gone, &none, 1000);
        assert_eq!(read_kept(&dir, &gone, 1000 + 3600).map(|l| l.found), Some(Found::Missing));
        assert_eq!(read_kept(&dir, &gone, 1000 + 8 * 24 * 3600), None, "asked again after a week");
        let failed = song("Undertow");
        keep(&dir, &failed, &from_answer(&failed, None), 1000);
        assert_eq!(read_kept(&dir, &failed, 1000), None, "a failure is never kept");
        // Names are hashes: nothing of the song is a file name.
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| e.unwrap().file_name().to_string_lossy().len() == 21));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn past_the_most_kept_the_oldest_go() {
        let dir = temp("prune");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..5 {
            std::fs::write(dir.join(format!("{i}.json")), "{}").unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        prune(&dir, 3);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["2.json", "3.json", "4.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A worker with a made-up server: the paths it was asked, and what it said.
    fn worker(dir: &Path) -> (LyricsWorker, Arc<Mutex<Vec<String>>>, Receiver<Show>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let w = LyricsWorker::start_with(
            Box::new(move |show| {
                let _ = tx.lock().unwrap().send(show);
            }),
            dir.to_path_buf(),
            Box::new(move |path| {
                log.lock().unwrap().push(path.to_string());
                Some(if path.contains("Low%20Tide") { (200, ANSWER.as_bytes().to_vec()) } else { (404, Vec::new()) })
            }),
        );
        (w, asked, rx)
    }

    fn next(rx: &Receiver<Show>) -> Option<Arc<Lyrics>> {
        match rx.recv_timeout(Duration::from_secs(5)).expect("an answer") {
            Show::Lyrics(l) => l,
            _ => panic!("lyrics"),
        }
    }

    #[test]
    fn asked_only_while_on_once_a_song_and_then_from_the_cache() {
        let dir = temp("worker");
        let (w, asked, rx) = worker(&dir);
        // Off (as it starts): nothing is asked.
        w.heard(Some(song("Low Tide")));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(asked.lock().unwrap().is_empty());
        w.set_on(true);
        w.heard(Some(song("Low Tide")));
        assert_eq!(next(&rx).map(|l| l.found), Some(Found::Synced));
        // The same song heard again (another look, a pause): not asked again.
        w.heard(Some(song("Low Tide")));
        w.heard(Some(song("Night Swim")));
        assert_eq!(next(&rx).map(|l| l.found), Some(Found::Missing), "graceful: said, not failed");
        assert_eq!(asked.lock().unwrap().len(), 2);
        // Back to the first song: from the cache, not the server.
        w.heard(Some(song("Low Tide")));
        assert_eq!(next(&rx).map(|l| l.title.clone()), Some("Low Tide".to_string()));
        assert_eq!(asked.lock().unwrap().len(), 2, "kept on disk");
        // Nothing playing: the island lets go.
        w.heard(None);
        assert_eq!(next(&rx), None);
        // Off: the island lets go, and nothing more is asked.
        w.set_on(false);
        assert_eq!(next(&rx), None);
        w.heard(Some(song("Undertow")));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert_eq!(asked.lock().unwrap().len(), 2);
        // A song without an artist isn't worth asking about.
        w.set_on(true);
        w.heard(Some(Track { artist: String::new(), ..song("Undertow") }));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert_eq!(asked.lock().unwrap().len(), 2);
        drop(w);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
