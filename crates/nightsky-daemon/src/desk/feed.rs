//! What the desk's widgets show besides the time: what plays (from the
//! media worker), its lyrics (from the lyrics worker), the next meetings
//! (from the calendar link) and the weather (fetched by the desk itself).
//! Workers write here from their own threads; the desk reads a copy when
//! woken, so nobody waits on anybody.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::island::Art;
use crate::island::MediaCommand;
use crate::lyrics::Lyrics;

use super::sky::Forecast;

/// What plays now, as the island's dashboard shows it.
#[derive(Clone)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    /// The app's name as shown.
    pub app: String,
    /// The media session's id: what the spectrum listens to.
    pub app_id: String,
    pub playing: bool,
    /// Seconds in, as of `read`, and the track's length.
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub read: Instant,
    pub art: Option<Arc<Art>>,
}

impl Playing {
    /// Seconds in at `now`: on from where it was read while it plays.
    pub fn position_at(&self, now: Instant) -> Option<f64> {
        let p = self.position?;
        let on = if self.playing { now.saturating_duration_since(self.read).as_secs_f64() } else { 0.0 };
        Some(match self.duration {
            Some(d) if d > 0.0 => (p + on).min(d),
            _ => p + on,
        })
    }

    /// Whether `later` says no more than this does by then: the same track,
    /// where it would be. One that began again from its start is news.
    fn goes_on_as(&self, later: &Self) -> bool {
        let of = |p: &Self| (p.title.clone(), p.artist.clone(), p.app.clone(), p.app_id.clone(), p.playing, p.duration, p.art.as_ref().map(Arc::as_ptr));
        let there = match (self.position_at(later.read), later.position) {
            (Some(a), Some(b)) => (a - b).abs() < 0.25,
            (a, b) => a.is_none() && b.is_none(),
        };
        there && of(self) == of(later)
    }
}

/// One meeting from the calendar link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meet {
    pub title: String,
    /// Seconds since 1970.
    pub start: i64,
    pub end: i64,
    /// Its video link, to join from.
    pub link: Option<String>,
}

/// The weather as the desk has it.
#[derive(Clone, Debug, Default)]
pub enum Sky {
    /// Not asked yet.
    #[default]
    Unknown,
    Got { forecast: Forecast, at: Instant },
    /// The last fetch failed: the last forecast, if any, shown as old.
    Failed { last: Option<(Forecast, Instant)>, at: Instant },
}

impl Sky {
    /// When it was last asked, and whether that worked.
    pub fn asked(&self) -> Option<(Instant, bool)> {
        match self {
            Sky::Unknown => None,
            Sky::Got { at, .. } => Some((*at, true)),
            Sky::Failed { at, .. } => Some((*at, false)),
        }
    }

    /// The forecast to show, and when it was fetched.
    pub fn shown(&self) -> Option<(&Forecast, Instant)> {
        match self {
            Sky::Got { forecast, at } => Some((forecast, *at)),
            Sky::Failed { last: Some((f, at)), .. } => Some((f, *at)),
            _ => None,
        }
    }
}

/// Everything at one moment; `generation` goes up with each change.
#[derive(Clone, Default)]
pub struct Feed {
    pub playing: Option<Playing>,
    pub lyrics: Option<Arc<Lyrics>>,
    pub meetings: Vec<Meet>,
    pub sky: Sky,
    pub generation: u64,
}

/// What a widget asks of the rest of Project Night Sky.
pub enum Ask {
    /// Play or pause, through the media worker (never a media key).
    Media(MediaCommand),
    /// Open a meeting's link.
    Open(String),
    /// Open the app, page, file or folder someone chose for a widget.
    Run { what: nightsky_widgets::options::Click, to: String },
    /// Open the editor's side panel, or bring it forward.
    Panel,
}

type Waker = Box<dyn Fn() + Send>;
type Asker = Box<dyn Fn(Ask) + Send>;

static FEED: Mutex<Option<Feed>> = Mutex::new(None);
static WAKE: Mutex<Option<Waker>> = Mutex::new(None);
static ASK: Mutex<Option<Asker>> = Mutex::new(None);

/// Changes what's known, and says so to whoever shows it, if `f` did.
fn change(f: impl FnOnce(&mut Feed) -> bool) {
    {
        let mut feed = FEED.lock().unwrap_or_else(|p| p.into_inner());
        let feed = feed.get_or_insert_with(Feed::default);
        if !f(feed) {
            return;
        }
        feed.generation += 1;
    }
    crate::lock::tell(crate::lock::Tell::Facts);
    if let Some(wake) = WAKE.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        wake();
    }
}

/// What plays now (none: nothing does).
pub fn set_playing(p: Option<Playing>) {
    change(|f| {
        // A refresh that changes nothing isn't news (the worker refreshes
        // on every event a player sends).
        let same = match (&f.playing, &p) {
            (Some(a), Some(b)) => a.goes_on_as(b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            f.playing = p;
        }
        !same
    });
}

pub fn set_lyrics(l: Option<Arc<Lyrics>>) {
    change(|f| {
        f.lyrics = l;
        true
    });
}

pub fn set_meetings(m: Vec<Meet>) {
    change(|f| {
        f.meetings = m;
        true
    });
}

pub fn set_sky(s: Sky) {
    change(|f| {
        f.sky = s;
        true
    });
}

/// A copy of everything now.
pub fn now() -> Feed {
    FEED.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or_default()
}

/// Wakes the desk's thread when anything changes.
pub fn on_change(wake: impl Fn() + Send + 'static) {
    *WAKE.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(wake));
}

/// Who answers widgets' asks (the app, with its media worker).
pub fn on_ask(answer: impl Fn(Ask) + Send + 'static) {
    *ASK.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(answer));
}

pub fn ask(a: Ask) {
    if let Some(answer) = ASK.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        answer(a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playing_track_moves_on_and_a_paused_one_stays() {
        let read = Instant::now();
        let p = Playing { title: "a".into(), artist: "b".into(), app: "c".into(), app_id: "c.exe".into(), playing: true, position: Some(10.0), duration: Some(11.0), read, art: None };
        let later = read + std::time::Duration::from_secs(3);
        assert_eq!(p.position_at(later), Some(11.0), "not past its end");
        let paused = Playing { playing: false, ..p.clone() };
        assert_eq!(paused.position_at(later), Some(10.0));
        assert_eq!(Playing { position: None, ..p }.position_at(later), None);
    }

    #[test]
    fn only_what_changes_what_shows_is_news() {
        let read = Instant::now();
        let after = |s: u64| read + std::time::Duration::from_secs(s);
        let p = Playing { title: "a".into(), artist: "b".into(), app: "c".into(), app_id: "c.exe".into(), playing: true, position: Some(0.0), duration: Some(180.0), read, art: None };
        let at = |position: f64, s: u64| Playing { position: Some(position), read: after(s), ..p.clone() };
        assert!(p.goes_on_as(&at(60.0, 60)), "where it would be");
        assert!(!p.goes_on_as(&at(0.0, 180)), "on repeat: from the start again");
        assert!(!p.goes_on_as(&at(90.0, 60)), "someone moved it on");
        assert!(!p.goes_on_as(&at(0.0, 30)), "it stood still while it loaded");
        assert!(!Playing { duration: None, ..p.clone() }.goes_on_as(&at(1.0, 1)), "its length is known now");
        assert!(!p.goes_on_as(&Playing { playing: false, ..at(1.0, 1) }));
    }
}
