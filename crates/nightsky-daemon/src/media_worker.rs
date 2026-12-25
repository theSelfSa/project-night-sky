//! Everything that has to wait for a media app runs here, never on the UI
//! thread: asking a player for its track, cover or timeline can block until
//! that app answers, and some only answer on a thread that is not busy
//! waiting. Windows' change events keep a snapshot of every session up to
//! date, which the UI thread reads without waiting.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use nightsky_win::media::{Info, Media, best_fit, matches};

use crate::island::start_parts::LastPlayer;
use crate::island::{Art, Island, MediaCommand, NowPlaying, Show};
use crate::log;

/// Cover art pixels: the dashboard shows covers 96 DIPs wide, so this stays
/// sharp up to 200% display scaling.
const COVER_PX: u32 = 192;

/// What a media app shows Windows: its id and its track.
#[derive(Clone, Debug, Default)]
pub struct Session {
    pub id: String,
    pub info: Info,
}

pub enum Job {
    /// Re-read every session (sent by Windows' change events).
    Refresh,
    /// Sessions came or went: refreshes, and listens to them all afresh.
    Sessions,
    /// Show the track that plays for an app known by these names.
    NowPlaying { names: Vec<String> },
    /// Show where the track is, after a scrub.
    Scrub { names: Vec<String>, right: bool },
    Shuffle { names: Vec<String> },
    Repeat { names: Vec<String> },
    /// Whatever is playing stops, and what's paused stays paused.
    PauseAll,
    /// A button on the dashboard (acts on the track it shows).
    Control(MediaCommand),
    /// App names from a reloaded mapping.
    Names(Vec<(Vec<String>, String)>),
    /// The session with this id plays again, through its own play (Start's
    /// Resume): never a media key or an app command, and never VLC's.
    Resume(String),
}

#[derive(Clone)]
pub struct MediaWorker {
    tx: Sender<Job>,
    /// Every session as of the last change event.
    pub snapshot: Arc<Mutex<Vec<Session>>>,
    /// The player heard last, kept in `player.json` on this PC.
    pub last: Arc<Mutex<Option<LastPlayer>>>,
    /// Live lyrics, told each song the dashboard shows.
    pub lyrics: Arc<crate::lyrics::LyricsWorker>,
    /// What plays now, as mods see it (`nightsky.media()`); mods listening for
    /// `media` are told when it changes.
    pub now: Arc<Mutex<Option<crate::mods::MediaNow>>>,
}

impl MediaWorker {
    /// `app_names` maps a media id to a display name (from the mapping).
    pub fn start(island: Island, app_names: Vec<(Vec<String>, String)>) -> Self {
        let (tx, rx) = channel();
        let snapshot = Arc::new(Mutex::new(Vec::new()));
        let last = Arc::new(Mutex::new(read_last(&last_file())));
        let lyrics = Arc::new(crate::lyrics::LyricsWorker::start(island.clone()));
        let now = Arc::new(Mutex::new(None));
        let worker = Self { tx: tx.clone(), snapshot: snapshot.clone(), last: last.clone(), lyrics: lyrics.clone(), now: now.clone() };
        let buttons = tx.clone();
        island.on_media(move |command| {
            let _ = buttons.send(if command == MediaCommand::Refresh { Job::Refresh } else { Job::Control(command) });
        });
        let _ = std::thread::Builder::new().name("nightsky-media".into()).spawn(move || run(rx, tx, snapshot, last, island, app_names, lyrics, now));
        worker
    }

    pub fn send(&self, job: Job) {
        let _ = self.tx.send(job);
    }

    /// The player heard last.
    pub fn last_player(&self) -> Option<LastPlayer> {
        self.last.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Whether a session with this id is there now, from the snapshot.
    pub fn has_session(&self, id: &str) -> bool {
        self.snapshot.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|s| s.id == id)
    }

    /// The session of an app known by `names`, from the snapshot.
    pub fn session_of(&self, names: &[String]) -> Option<Session> {
        let list = self.snapshot.lock().unwrap_or_else(|p| p.into_inner());
        best_fit(list.iter().map(|s| s.id.as_str()), names).map(|at| list[at].clone())
    }
}

type ForMods = Arc<Mutex<Option<crate::mods::MediaNow>>>;

#[allow(clippy::too_many_arguments)]
fn run(rx: Receiver<Job>, tx: Sender<Job>, snapshot: Arc<Mutex<Vec<Session>>>, last: Arc<Mutex<Option<LastPlayer>>>, island: Island, app_names: Vec<(Vec<String>, String)>, lyrics: Arc<crate::lyrics::LyricsWorker>, for_mods: ForMods) {
    // SAFETY: COM for this thread only (multithreaded, so waits never deadlock).
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let media = match Media::new() {
        Ok(m) => m,
        Err(e) => {
            log::warn(format!("media worker unavailable: {e}"));
            return;
        }
    };
    let wake = {
        let tx = tx.clone();
        move || {
            let _ = tx.send(Job::Refresh);
        }
    };
    media.on_sessions_changed({
        let tx = tx.clone();
        move || {
            let _ = tx.send(Job::Sessions);
        }
    });
    let mut watched: HashMap<String, nightsky_win::media::Watch> = HashMap::new();
    // Recent covers by track, so neither the dashboard nor now playing decodes one twice.
    let mut covers: Vec<(String, Arc<Art>)> = Vec::new();
    let mut cover = |media: &Media, p: &nightsky_win::media::Playing, info: &Info| -> Option<Arc<Art>> {
        let key = format!("{}\u{1}{}\u{1}{}\u{1}{}", p.id, info.title, info.artist, info.album);
        if let Some((_, a)) = covers.iter().find(|(k, _)| *k == key) {
            return Some(a.clone());
        }
        let decoded = media.thumbnail(p).and_then(|bytes| nightsky_win::image::decode(&bytes, COVER_PX))?;
        let a = Arc::new(Art { pixels: decoded.0, width: decoded.1, height: decoded.2 });
        covers.insert(0, (key, a.clone()));
        covers.truncate(4);
        Some(a)
    };
    let app_names = std::cell::RefCell::new(app_names);
    let app_name = |id: &str| app_names.borrow().iter().find(|(names, _)| matches(id, names)).map(|(_, n)| n.clone()).unwrap_or_else(|| pretty(id));
    // The track the dashboard shows, by session id.
    let mut shown: Option<String> = None;
    let _ = tx.send(Job::Refresh);

    while let Ok(job) = rx.recv() {
        // Coalesce a burst of change events into one refresh.
        let mut jobs = vec![job];
        jobs.extend(rx.try_iter());
        let refresh = jobs.iter().any(|j| matches!(j, Job::Refresh | Job::Sessions));
        if refresh {
            if jobs.iter().any(|j| matches!(j, Job::Sessions)) {
                watched.clear();
            }
            let sessions = media.all();
            for p in &sessions {
                if !watched.contains_key(&p.id) {
                    if let Some(watch) = Media::watch(p, wake.clone()) {
                        watched.insert(p.id.clone(), watch);
                    }
                }
            }
            let list: Vec<Session> = sessions.iter().map(|p| Session { id: p.id.clone(), info: media.info(p) }).collect();
            // The dashboard shows what you hear, else what Windows offers to play.
            let pick = media.for_listening(&[]).or_else(|| media.for_control(&[]));
            let mut track = None;
            let state = pick.and_then(|p| {
                let info = list.iter().find(|s| s.id == p.id).map(|s| s.info.clone()).unwrap_or_default();
                if info.title.is_empty() {
                    return None;
                }
                shown = Some(p.id.clone());
                let mut kept = last.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(now) = heard(kept.as_ref(), &p.id, &info, &app_name(&p.id)) {
                    write_last(&last_file(), &now);
                    *kept = Some(now);
                }
                drop(kept);
                track = Some(crate::lyrics::Track { artist: info.artist.clone(), title: info.title.clone(), album: info.album.clone(), duration: info.duration });
                Some(NowPlaying {
                    art: cover(&media, &p, &info),
                    title: info.title,
                    artist: info.artist,
                    app: app_name(&p.id),
                    playing: info.playing,
                    position: info.position,
                    duration: info.duration,
                })
            });
            if state.is_none() {
                shown = None;
            }
            // The desk's media widget shows the same, and listens to its app.
            crate::desk::feed::set_playing(state.as_ref().map(|n| crate::desk::feed::Playing {
                title: n.title.clone(),
                artist: n.artist.clone(),
                app: n.app.clone(),
                app_id: shown.clone().unwrap_or_default(),
                playing: n.playing,
                position: n.position,
                duration: n.duration,
                read: std::time::Instant::now(),
                art: n.art.clone(),
            }));
            island.show(Show::Media(state));
            // Looked up only while lyrics are on, and only when the song changed.
            lyrics.heard(track);
            // Mods: the session playing, else the first; told only when the
            // track, the app or playing changed (where it is isn't news).
            let now = list.iter().find(|s| s.info.playing).or(list.first()).map(|s| crate::mods::MediaNow {
                app: app_name(&s.id),
                title: s.info.title.clone(),
                artist: s.info.artist.clone(),
                album: s.info.album.clone(),
                playing: s.info.playing,
                position: s.info.position,
                duration: s.info.duration,
            });
            let news = {
                let mut was = for_mods.lock().unwrap_or_else(|p| p.into_inner());
                let same = |a: &crate::mods::MediaNow, b: &crate::mods::MediaNow| (&a.app, &a.title, &a.artist, &a.album, a.playing) == (&b.app, &b.title, &b.artist, &b.album, b.playing);
                let changed = match (&*was, &now) {
                    (Some(a), Some(b)) => !same(a, b),
                    (None, None) => false,
                    _ => true,
                };
                *was = now.clone();
                changed
            };
            if news {
                crate::mods::tell(crate::mods::Event::Media(now));
            }
            *snapshot.lock().unwrap_or_else(|p| p.into_inner()) = list;
        }
        for job in jobs {
            match job {
                Job::Refresh | Job::Sessions => {}
                Job::Names(names) => *app_names.borrow_mut() = names,
                Job::NowPlaying { names } => {
                    let Some(p) = media.for_control(&names) else { continue };
                    let info = media.info(&p);
                    if info.title.is_empty() {
                        continue;
                    }
                    let art = cover(&media, &p, &info);
                    island.show(Show::NowPlaying(NowPlaying {
                        title: info.title,
                        artist: info.artist,
                        app: app_name(&p.id),
                        playing: info.playing,
                        position: info.position,
                        duration: info.duration,
                        art,
                    }));
                }
                Job::Scrub { names, right } => {
                    let info = media.for_control(&names).map(|p| media.info(&p));
                    island.show(Show::Scrub { right, position: info.as_ref().and_then(|i| i.position), duration: info.and_then(|i| i.duration) });
                }
                Job::Shuffle { names } => {
                    if let Some(on) = media.for_control(&names).and_then(|p| media.shuffle(&p)) {
                        island.show(Show::Did { icon: "shuffle".into(), label: if on { "Shuffle on" } else { "Shuffle off" }.into() });
                    }
                }
                Job::PauseAll => {
                    for player in media.all() {
                        media.pause(&player);
                    }
                }
                Job::Control(command) => {
                    let Some(p) = media.all().into_iter().find(|p| Some(&p.id) == shown.as_ref()) else { continue };
                    match command {
                        MediaCommand::Previous => media.previous(&p),
                        MediaCommand::Toggle => media.toggle(&p),
                        MediaCommand::Next => media.next(&p),
                        MediaCommand::Refresh => true,
                    };
                }
                Job::Resume(id) => {
                    let Some(p) = media.all().into_iter().find(|p| p.id == id && !is_vlc(&p.id)) else { continue };
                    if !media.play(&p) {
                        log::warn("media: the last player didn't take play");
                    }
                }
                Job::Repeat { names } => {
                    if let Some(name) = media.for_control(&names).and_then(|p| media.repeat(&p)) {
                        island.show(Show::Did { icon: "repeat".into(), label: name.into() });
                    }
                }
            }
        }
    }
}

/// VLC is never sent anything (an app command once closed it): it isn't
/// kept as the last player, so Resume never reaches it.
pub fn is_vlc(id: &str) -> bool {
    id.to_ascii_lowercase().contains("vlc")
}

/// The last player, if the session shown now (`id`, with `info`) changes
/// it: a track with a title, from any player but VLC.
fn heard(kept: Option<&LastPlayer>, id: &str, info: &Info, app: &str) -> Option<LastPlayer> {
    if info.title.is_empty() || is_vlc(id) {
        return None;
    }
    let now = LastPlayer { id: id.to_string(), title: info.title.clone(), artist: info.artist.clone(), app: app.to_string() };
    (kept != Some(&now)).then_some(now)
}

/// `%LOCALAPPDATA%\\Project Night Sky\\player.json`: the player heard last (it stays on this PC).
fn last_file() -> std::path::PathBuf {
    crate::paths::log_file().with_file_name("player.json")
}

fn read_last(path: &std::path::Path) -> Option<LastPlayer> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let text = |k: &str| v.get(k).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
    let last = LastPlayer { id: text("id"), title: text("title"), artist: text("artist"), app: text("app") };
    (!last.id.is_empty() && !last.title.is_empty() && !is_vlc(&last.id)).then_some(last)
}

fn write_last(path: &std::path::Path, last: &LastPlayer) {
    let text = serde_json::json!({ "id": last.id, "title": last.title, "artist": last.artist, "app": last.app }).to_string();
    let part = path.with_extension("json.part");
    if std::fs::write(&part, text).and_then(|_| std::fs::rename(&part, path)).is_err() {
        log::warn("media: couldn't keep the last player");
    }
}

/// What opens the last player's app when its session has gone: a packaged
/// or named app by its AUMID, a program by its name. None for the bare
/// numbers some browsers use, and never VLC.
pub fn resume_target(id: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() || is_vlc(id) {
        return None;
    }
    if id.contains('!') {
        return Some(format!("shell:AppsFolder\\{id}"));
    }
    id.to_ascii_lowercase().ends_with(".exe").then(|| id.to_string())
}

/// A readable name for a media app Windows knows only by id
/// ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify" → "Spotify", "vlc.exe" → "Vlc");
/// nothing for the opaque numbers some browsers use.
fn pretty(id: &str) -> String {
    if id.len() >= 12 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    let name = id.rsplit('!').next().unwrap_or(id);
    let name = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name);
    let name = name.split('_').next().unwrap_or(name);
    let name = name.rsplit('.').next().unwrap_or(name);
    let mut chars = name.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(title: &str, playing: bool) -> Info {
        Info { title: title.into(), artist: "Harbour Lights".into(), playing, ..Info::default() }
    }

    // With no session, nothing plays and the last player stays: a track heard
    // is kept, a refresh with nothing shown keeps it, and Start offers to
    // resume it.
    #[test]
    fn with_no_session_nothing_plays_and_the_last_player_is_kept() {
        use crate::island::start_parts::{SideAct, StartData};
        let id = "Example.Radio_abc123!App";
        let kept = heard(None, id, &info("Low Tide", true), "Radio").unwrap();
        assert_eq!(kept, LastPlayer { id: id.into(), title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Radio".into() });
        // The same track again (paused, say) changes nothing to keep.
        assert_eq!(heard(Some(&kept), id, &info("Low Tide", false), "Radio"), None);
        // A new track is kept.
        assert_eq!(heard(Some(&kept), id, &info("Night Swim", true), "Radio").map(|l| l.title), Some("Night Swim".to_string()));
        // No session: Start has nothing playing, and the last player to resume.
        let mut d = StartData { last_player: Some(kept.clone()), ..StartData::default() };
        d.fill(None, None);
        assert_eq!(d.playing, None);
        assert_eq!(d.last_player, Some(kept));
        assert_eq!(d.now_actions().first(), Some(&("Resume Low Tide".to_string(), SideAct::Resume)));
        // Something playing has its own buttons instead.
        let np = NowPlaying { title: "Night Swim".into(), artist: String::new(), app: "Radio".into(), playing: true, position: None, duration: None, art: None };
        d.fill(Some(&np), None);
        assert!(d.now_actions().iter().all(|(_, a)| *a != SideAct::Resume));
    }

    #[test]
    fn vlc_is_never_kept_or_resumed() {
        assert_eq!(heard(None, "vlc.exe", &info("Film", true), "Vlc"), None);
        assert_eq!(heard(None, "VideoLAN.VLC_xyz!App", &info("Film", true), "VLC"), None);
        assert_eq!(resume_target("vlc.exe"), None);
        assert_eq!(resume_target("VideoLAN.VLC_xyz!App"), None);
    }

    #[test]
    fn resume_opens_the_app_by_its_id() {
        assert_eq!(resume_target("Example.Radio_abc123!App").as_deref(), Some("shell:AppsFolder\\Example.Radio_abc123!App"));
        assert_eq!(resume_target("player.exe").as_deref(), Some("player.exe"));
        assert_eq!(resume_target("F0DC299D809B9700"), None);
        assert_eq!(resume_target(""), None);
    }

    #[test]
    fn the_last_player_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("nightsky-player-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("player.json");
        let last = LastPlayer { id: "player.exe".into(), title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Player".into() };
        write_last(&path, &last);
        assert_eq!(read_last(&path), Some(last));
        std::fs::write(&path, r#"{"id":"vlc.exe","title":"Film"}"#).unwrap();
        assert_eq!(read_last(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn media_ids_read_as_app_names() {
        assert_eq!(pretty("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(pretty("vlc.exe"), "Vlc");
        assert_eq!(pretty("F0DC299D809B9700"), "");
        assert_eq!(pretty("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "ZuneMusic");
    }
}