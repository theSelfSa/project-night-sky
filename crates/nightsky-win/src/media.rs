//! Windows media controls (the media flyout): which apps play, and play/pause,
//! skip and seek aimed at one chosen app instead of whichever Windows picks.

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::{MediaPlaybackAutoRepeatMode as Repeat, MediaPlaybackType};
use windows::core::Result;

/// What a session plays, as the app tells Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Music,
    Video,
    Unknown,
}

/// A session's track and where it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub kind: Option<Kind>,
    pub playing: bool,
    /// Seconds in and the track's length, when the app reports them.
    pub position: Option<f64>,
    pub duration: Option<f64>,
}

pub struct Media {
    manager: Manager,
    /// The last seek: (app, target in 100 ns, when). Players report their
    /// new position late, so quick notches add up from here instead.
    last_seek: std::cell::Cell<Option<(u64, i64, std::time::Instant)>>,
}

/// One app's media session.
pub struct Playing {
    session: Session,
    /// How the app names itself to Windows, e.g. `Chrome` or a full exe path.
    pub id: String,
    pub playing: bool,
}

/// The words of an app id or a name.
fn segments(text: &str) -> Vec<&str> {
    text.split(['.', '_', '!', '\\', '/', ' ', '-']).filter(|s| !s.is_empty()).collect()
}

/// How well a session's id fits `names` (which are lowercase): the length of
/// the longest name found as whole segments of it. Store apps nearly all end
/// in `!App`, which says nothing about which one it is.
pub fn fit(id: &str, names: &[String]) -> Option<usize> {
    let id = id.to_lowercase();
    let words = segments(id.strip_suffix("!app").unwrap_or(&id));
    let holds = |name: &str| {
        let wanted = segments(name);
        id == name || (!wanted.is_empty() && words.windows(wanted.len()).any(|run| run == wanted))
    };
    names.iter().filter(|n| holds(n)).map(String::len).max()
}

/// Whether a session's id holds one of `names`.
pub fn matches(id: &str, names: &[String]) -> bool {
    fit(id, names).is_some()
}

/// Which of these ids fits `names` best. The first wins a tie.
pub fn best_fit<'a>(ids: impl Iterator<Item = &'a str>, names: &[String]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (at, id) in ids.enumerate() {
        if let Some(length) = fit(id, names) {
            if best.is_none_or(|(_, longest)| length > longest) {
                best = Some((at, length));
            }
        }
    }
    best.map(|(at, _)| at)
}

/// A session being listened to. Windows gives a player that reopens a new
/// session under the same name, so these go when the list of sessions changes.
pub struct Watch {
    session: Session,
    properties: i64,
    playback: i64,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.properties);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback);
    }
}

impl Media {
    pub fn new() -> Result<Self> {
        Ok(Self { manager: Manager::RequestAsync()?.join()?, last_seek: std::cell::Cell::new(None) })
    }

    fn sessions(&self) -> Vec<Playing> {
        let Ok(list) = self.manager.GetSessions() else { return Vec::new() };
        list.into_iter()
            .filter_map(|session| {
                let id = session.SourceAppUserModelId().ok()?.to_string();
                let playing =
                    session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == Status::Playing);
                Some(Playing { session, id, playing })
            })
            .collect()
    }

    /// Every session as (id, playing, is Windows' current one), for diagnostics.
    pub fn list(&self) -> Vec<(String, bool, bool)> {
        let current = self.current_id();
        self.sessions().into_iter().map(|p| (p.id.clone(), p.playing, Some(&p.id) == current.as_ref())).collect()
    }

    fn current_id(&self) -> Option<String> {
        Some(self.manager.GetCurrentSession().ok()?.SourceAppUserModelId().ok()?.to_string())
    }

    /// The session of an app known by `names`, even paused.
    pub fn own(&self, names: &[String]) -> Option<Playing> {
        let mut all = self.sessions();
        best_fit(all.iter().map(|p| p.id.as_str()), names).map(|i| all.swap_remove(i))
    }

    /// The session to control while looking at an app known by `names`: its
    /// own if it has one, else the one Windows shows as current.
    pub fn for_control(&self, names: &[String]) -> Option<Playing> {
        self.own(names).or_else(|| {
            let current = self.current_id()?;
            self.sessions().into_iter().find(|p| p.id == current)
        })
    }

    /// Every session (for the media worker's snapshot).
    pub fn all(&self) -> Vec<Playing> {
        self.sessions()
    }

    /// Calls `wake` when apps start or stop offering media controls.
    pub fn on_sessions_changed(&self, wake: impl Fn() + Send + Sync + 'static) {
        use windows::Foundation::TypedEventHandler;
        use windows::Media::Control::SessionsChangedEventArgs;
        let _ = self.manager.SessionsChanged(&TypedEventHandler::<Manager, SessionsChangedEventArgs>::new(move |_, _| {
            wake();
            Ok(())
        }));
    }

    /// Calls `wake` when a session's track or play state changes, until the
    /// result is dropped.
    pub fn watch(p: &Playing, wake: impl Fn() + Send + Sync + Clone + 'static) -> Option<Watch> {
        use windows::Foundation::TypedEventHandler;
        use windows::Media::Control::{MediaPropertiesChangedEventArgs, PlaybackInfoChangedEventArgs};
        let again = wake.clone();
        let properties = p
            .session
            .MediaPropertiesChanged(&TypedEventHandler::<Session, MediaPropertiesChangedEventArgs>::new(move |_, _| {
                again();
                Ok(())
            }))
            .ok()?;
        let playback = p
            .session
            .PlaybackInfoChanged(&TypedEventHandler::<Session, PlaybackInfoChangedEventArgs>::new(move |_, _| {
                wake();
                Ok(())
            }))
            .ok()?;
        Some(Watch { session: p.session.clone(), properties, playback })
    }

    /// Track, kind and position of a session.
    pub fn info(&self, p: &Playing) -> Info {
        let mut info = Info { playing: p.playing, ..Info::default() };
        if let Ok(props) = p.session.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
            info.title = props.Title().map(|s| s.to_string()).unwrap_or_default();
            info.artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
            info.album = props.AlbumTitle().map(|s| s.to_string()).unwrap_or_default();
            info.kind = props.PlaybackType().ok().and_then(|t| t.Value().ok()).map(|t| match t {
                MediaPlaybackType::Music => Kind::Music,
                MediaPlaybackType::Video => Kind::Video,
                _ => Kind::Unknown,
            });
        }
        if let Ok(t) = p.session.GetTimelineProperties() {
            if let (Ok(pos), Ok(start), Ok(end)) = (t.Position(), t.StartTime(), t.EndTime()) {
                let length = (end.Duration - start.Duration) as f64 / 1e7;
                if length > 0.0 {
                    info.position = Some(((pos.Duration - start.Duration) as f64 / 1e7).clamp(0.0, length));
                    info.duration = Some(length);
                }
            }
        }
        info
    }

    /// The cover picture's bytes (PNG or JPEG), when the app gives one.
    pub fn thumbnail(&self, p: &Playing) -> Option<Vec<u8>> {
        use windows::Storage::Streams::{DataReader, InputStreamOptions};
        let props = p.session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()? as u32;
        if size == 0 || size > 8 * 1024 * 1024 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        reader.SetInputStreamOptions(InputStreamOptions::ReadAhead).ok()?;
        let loaded = reader.LoadAsync(size).ok()?.join().ok()?;
        let mut bytes = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        Some(bytes)
    }

    /// Turns shuffle on or off; returns the new state.
    pub fn shuffle(&self, p: &Playing) -> Option<bool> {
        let on = p.session.GetPlaybackInfo().ok()?.IsShuffleActive().ok().and_then(|v| v.Value().ok()).unwrap_or(false);
        p.session.TryChangeShuffleActiveAsync(!on).ok()?.join().ok()?.then_some(!on)
    }

    /// Repeat off → all → one → off; returns a name for the new mode.
    pub fn repeat(&self, p: &Playing) -> Option<&'static str> {
        let mode = p.session.GetPlaybackInfo().ok()?.AutoRepeatMode().ok().and_then(|v| v.Value().ok()).unwrap_or(Repeat::None);
        let (next, name) = match mode {
            Repeat::None => (Repeat::List, "Repeat all"),
            Repeat::List => (Repeat::Track, "Repeat one"),
            _ => (Repeat::None, "Repeat off"),
        };
        p.session.TryChangeAutoRepeatModeAsync(next).ok()?.join().ok()?.then_some(name)
    }

    /// The session you hear: the focused app's if it plays, else Windows'
    /// current one if it plays, else any that plays.
    pub fn for_listening(&self, names: &[String]) -> Option<Playing> {
        let mut all = self.sessions();
        all.retain(|p| p.playing);
        let current = self.current_id();
        let index = best_fit(all.iter().map(|p| p.id.as_str()), names).or_else(|| all.iter().position(|p| Some(&p.id) == current.as_ref())).or((!all.is_empty()).then_some(0))?;
        all.into_iter().nth(index)
    }

    /// Stops it if it's playing. Pausing what's paused does nothing.
    pub fn pause(&self, p: &Playing) -> bool {
        p.session.TryPauseAsync().and_then(|a| a.join()).unwrap_or(false)
    }

    /// Plays it, if it's paused: its own session's play, never a media key.
    pub fn play(&self, p: &Playing) -> bool {
        p.session.TryPlayAsync().is_ok()
    }

    pub fn toggle(&self, p: &Playing) -> bool {
        p.session.TryTogglePlayPauseAsync().is_ok()
    }

    pub fn next(&self, p: &Playing) -> bool {
        p.session.TrySkipNextAsync().is_ok()
    }

    pub fn previous(&self, p: &Playing) -> bool {
        p.session.TrySkipPreviousAsync().is_ok()
    }

    pub fn stop(&self, p: &Playing) -> bool {
        p.session.TryStopAsync().is_ok()
    }

    /// Jumps by `seconds` within the track, kept inside its start and end.
    pub fn seek(&self, p: &Playing, seconds: i32) -> bool {
        let Ok(timeline) = p.session.GetTimelineProperties() else { return false };
        let (Ok(position), Ok(start), Ok(end)) = (timeline.Position(), timeline.StartTime(), timeline.EndTime()) else {
            return false;
        };
        // Where the track is now: the reported position is from when the
        // player last said, so add the time since while it plays.
        // A time that makes no sense (unset, or longer ago than the track is
        // long) is left out rather than trusted.
        let mut now = position.Duration;
        if p.playing {
            if let Ok(at) = timeline.LastUpdatedTime().map(|t| t.UniversalTime) {
                let gap = now_filetime() - at;
                if at > 0 && (0..end.Duration - start.Duration).contains(&gap) {
                    now += gap;
                }
            }
        }
        let app = hash(&p.id);
        if let Some((last_app, target, at)) = self.last_seek.get() {
            if last_app == app && at.elapsed() < std::time::Duration::from_secs(3) {
                let moved = if p.playing { at.elapsed().as_nanos() as i64 / 100 } else { 0 };
                now = target + moved;
            }
        }
        let target = (now + seconds as i64 * 10_000_000).clamp(start.Duration, end.Duration.max(start.Duration));
        self.last_seek.set(Some((app, target, std::time::Instant::now())));
        p.session.TryChangePlaybackPositionAsync(target).is_ok()
    }
}

/// Now, in Windows file time (100 ns since 1601), as players report times.
fn now_filetime() -> i64 {
    // SAFETY: fills a local struct.
    let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    ((t.dwHighDateTime as i64) << 32) | t.dwLowDateTime as i64
}

fn hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    const APPLE: &str = "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App";

    #[test]
    fn a_stem_inside_a_longer_word_or_a_generic_ending_is_no_match() {
        assert!(!matches(APPLE, &names(&["app"])));
        assert!(!matches("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", &names(&["zune"])));
    }

    #[test]
    fn whole_segments_match_in_every_shape_of_id() {
        assert!(matches(r"E:\Apps\Venuta\app.exe", &names(&["app"])));
        assert!(matches("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", &names(&["spotify"])));
        assert!(matches("mpc-hc64.exe", &names(&["mpc-hc64"])));
        assert!(matches("Chrome", &names(&["chrome"])));
        assert!(matches(r"E:\Apps\Venuta\app.exe", &names(&["app.exe"])));
    }

    #[test]
    fn a_full_app_id_counts_even_with_its_ending() {
        assert!(matches(APPLE, &names(&["appleinc.applemusicwin_nzyj5cx40ttqa!app"])));
    }

    #[test]
    fn the_longest_name_wins_and_the_first_wins_a_tie() {
        let ids = ["vlc.exe", "Music.Player", "player.music.deluxe"];
        assert_eq!(best_fit(ids.iter().copied(), &names(&["music", "music.deluxe"])), Some(2));
        assert_eq!(best_fit(ids.iter().copied(), &names(&["music"])), Some(1));
        assert_eq!(best_fit(ids.iter().copied(), &names(&["nothing"])), None);
    }
}
