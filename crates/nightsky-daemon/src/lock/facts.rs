//! What the lock screen says besides the time, each with when it stops being
//! true: the window goes on without Project Night Sky, and must never show an old song.

use std::time::Instant;

use nightsky_engine::lock_config::LockSettings;
use nightsky_lock::pack::{Told, Until, tidy};
use nightsky_lockart::{Song, Weather};

use crate::desk::feed::Feed;
use crate::desk::sky;

/// A song whose length isn't known stays this long unless it's said again.
const SONG_OF_NO_LENGTH: u64 = 10 * 60;
/// Past its end by the clock, for a pause nobody heard of.
const SONG_MARGIN: u64 = 20;
/// The next meeting is shown from this long before until shortly after it began.
const MEETING_AHEAD: i64 = 16 * 3600;
const MEETING_BEGUN: i64 = 5 * 60;

/// Now, on the clocks the facts are kept by.
#[derive(Clone, Copy)]
pub struct Now {
    pub at: Instant,
    /// Seconds since 1970.
    pub unix: u64,
}

pub fn told(s: &LockSettings, feed: &Feed, now: Now, hour24: bool, still: bool, time: impl Fn(i64) -> Option<String>) -> Told {
    let weather = feed.sky.shown().filter(|_| s.weather).and_then(|(f, at)| {
        let left = sky::STALE.checked_sub(now.at.saturating_duration_since(at))?;
        Some(Until { what: Weather { degrees: f.temp_c, sky: tidy(&f.text) }, until: now.unix + left.as_secs() })
    });
    let song = feed.playing.as_ref().filter(|p| s.song && p.playing && !p.title.trim().is_empty()).map(|p| {
        let left = match (p.position_at(now.at), p.duration) {
            (Some(at), Some(all)) if all > 0.0 => (all - at).max(0.0) as u64 + SONG_MARGIN,
            _ => SONG_OF_NO_LENGTH,
        };
        Until { what: Song { title: tidy(&p.title), artist: tidy(&p.artist) }, until: now.unix + left }
    });
    // Its time and nothing else: anyone can read a lock screen.
    let unix = now.unix as i64;
    let next = feed.meetings.iter().filter(|m| m.start > unix - MEETING_BEGUN && m.start < unix + MEETING_AHEAD).map(|m| m.start).min();
    let meeting = next.filter(|_| s.meeting).and_then(|start| Some(Until { what: tidy(&time(start)?), until: (start + MEETING_BEGUN) as u64 }));
    Told { hour24, still, battery: s.battery, weather, song, meeting, moves: None }
}

/// Whether `new` says something `old` doesn't, or what's written runs out so
/// soon that it must be said again: a song's end moves by a second at every look.
pub fn worth_writing(old: &Told, new: &Told, unix: u64) -> bool {
    fn differs<T: PartialEq>(a: &Option<Until<T>>, b: &Option<Until<T>>, unix: u64) -> bool {
        match (a, b) {
            (None, None) => false,
            (Some(a), Some(b)) => a.what != b.what || (a.until != b.until && (a.until.abs_diff(b.until) > 30 || a.until < unix + 120 && a.until.abs_diff(b.until) > 5)),
            _ => true,
        }
    }
    (old.hour24, old.still, old.battery) != (new.hour24, new.still, new.battery) || differs(&old.weather, &new.weather, unix) || differs(&old.song, &new.song, unix) || differs(&old.meeting, &new.meeting, unix) || differs(&old.moves, &new.moves, unix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::feed::{Meet, Playing, Sky};
    use std::time::Duration;

    const UNIX: u64 = 1_800_000_000;

    fn feed(at: Instant) -> Feed {
        let forecast = sky::Forecast { temp_c: 14, feels_c: 13, text: "Light rain".into(), place: "Somewhere".into(), icon: "rain", high: None, low: None, hours: vec![], days: vec![], sunrise: None, sunset: None, next_sunrise: None };
        let meet = |start: i64| Meet { title: "Secret".into(), start: UNIX as i64 + start, end: UNIX as i64 + start + 1800, link: None };
        Feed {
            playing: Some(Playing { title: "A\nsong".into(), artist: "Someone".into(), app: "".into(), app_id: "".into(), playing: true, position: Some(60.0), duration: Some(200.0), read: at, art: None }),
            meetings: vec![meet(7200), meet(3600), meet(-3600)],
            sky: Sky::Got { forecast, at },
            ..Default::default()
        }
    }

    fn at(t: i64) -> Option<String> {
        Some(format!("+{}", t - UNIX as i64))
    }

    #[test]
    fn everything_ends_when_it_stops_being_true() {
        let now = Now { at: Instant::now(), unix: UNIX };
        let t = told(&LockSettings::default(), &feed(now.at), now, true, false, at);
        assert_eq!(t.weather, Some(Until { what: Weather { degrees: 14, sky: "Light rain".into() }, until: UNIX + 3 * 3600 }));
        assert_eq!(t.song, Some(Until { what: Song { title: "A song".into(), artist: "Someone".into() }, until: UNIX + 160 }));
        assert_eq!(t.meeting, Some(Until { what: "+3600".into(), until: UNIX + 3900 }), "the next, by its time alone");
        assert!(t.battery && t.hour24 && !t.still);
    }

    #[test]
    fn what_is_off_or_old_or_paused_is_not_said() {
        let now = Now { at: Instant::now(), unix: UNIX };
        let off = LockSettings { weather: false, song: false, meeting: false, battery: false, ..Default::default() };
        assert_eq!(told(&off, &feed(now.at), now, true, true, at), Told { hour24: true, still: true, ..Default::default() });
        let mut f = feed(now.at);
        f.playing.as_mut().unwrap().playing = false;
        f.meetings.retain(|m| m.start < UNIX as i64);
        let later = Now { at: now.at + Duration::from_secs(4 * 3600), unix: UNIX };
        let t = told(&LockSettings::default(), &f, later, true, false, at);
        assert_eq!((t.weather, t.song, t.meeting), (None, None, None));
        assert_eq!(told(&LockSettings::default(), &Feed::default(), now, true, false, at).song, None);
    }

    #[test]
    fn a_song_playing_on_is_not_written_again() {
        let now = Now { at: Instant::now(), unix: UNIX };
        let t = |f: &Feed| told(&LockSettings::default(), f, now, true, false, at);
        let mut f = feed(now.at);
        let first = t(&f);
        f.playing.as_mut().unwrap().position = Some(61.5);
        assert!(!worth_writing(&first, &t(&f), UNIX));
        f.playing.as_mut().unwrap().position = Some(120.0);
        assert!(worth_writing(&first, &t(&f), UNIX), "moved on by hand");
        f.playing.as_mut().unwrap().title = "Next".into();
        assert!(worth_writing(&first, &t(&f), UNIX));
        assert!(!worth_writing(&first, &first, UNIX + 1000));
        assert!(worth_writing(&first, &Told::default(), UNIX));
    }
}
