//! Live lyrics on the island: the line sung now, from the lyrics the app
//! looked up for the song that plays, following where the player is.

use std::time::{Duration, Instant};

use super::Scene;
use super::dashboard::position_now;
use crate::island::NowPlaying;

impl Scene {
    /// How much later than their times lines come (seconds; less than nothing: sooner).
    pub fn set_lyrics_offset(&mut self, offset: f32) {
        self.lyrics_offset = offset;
        self.lyric_due = None;
    }

    /// The line sung now in the song with this title and artist, while it's
    /// the one that plays and its lyrics are timed.
    pub(super) fn lyric_of(&self, title: &str, artist: &str, now: Instant) -> Option<String> {
        let (np, at) = self.media.as_ref().filter(|(np, _)| np.title == title && np.artist == artist)?;
        let lyrics = self.lyrics.as_ref().filter(|l| l.of(title, artist))?;
        lyrics.line_at(position_now(np, *at, now)?, f64::from(self.lyrics_offset)).map(str::to_string)
    }

    /// The line for a now-playing state, in place of its artist.
    pub(super) fn lyric_for(&self, np: &NowPlaying, now: Instant) -> Option<String> {
        self.lyric_of(&np.title, &np.artist, now)
    }

    /// Moves the island's line on to the one sung now; true when it changed.
    /// The next change is kept, for the island to wake for it and no sooner.
    pub(super) fn follow_lyrics(&mut self, now: Instant) -> bool {
        if self.lyric_due.is_some_and(|due| now < due) {
            return false;
        }
        let playing = self.media.as_ref().filter(|(np, _)| np.playing);
        let line = playing.and_then(|(np, _)| self.lyric_of(&np.title, &np.artist, now));
        self.lyric_due = playing.and_then(|(np, at)| {
            let lyrics = self.lyrics.as_ref().filter(|l| l.of(&np.title, &np.artist))?;
            let next = lyrics.next_change(position_now(np, *at, now)?, f64::from(self.lyrics_offset))?;
            // A hair past the line's time, so the look lands after it, not on it.
            Some(now + Duration::from_secs_f64(next + 0.02))
        });
        std::mem::replace(&mut self.lyric_now, line) != self.lyric_now
    }

    /// Something new about what plays (a song, a seek, a pause, its
    /// lyrics): the line is worked out again now.
    pub(super) fn lyrics_moved(&mut self, now: Instant) {
        self.lyric_due = None;
        self.follow_lyrics(now);
    }

    /// When the line changes next, while one is followed.
    pub(super) fn lyric_due(&self) -> Option<Instant> {
        self.lyric_due
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::super::Scene;
    use super::super::content::Content;
    use crate::island::{NowPlaying, Show};
    use crate::lyrics::{Found, Line, Lyrics};

    fn song(playing: bool, position: f64) -> Show {
        Show::Media(Some(NowPlaying { title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Radio".into(), playing, position: Some(position), duration: Some(201.0), art: None }))
    }

    fn lyrics(title: &str) -> Show {
        let line = |at: f64, text: &str| Line { at, text: text.into() };
        Show::Lyrics(Some(Arc::new(Lyrics { artist: "Harbour Lights".into(), title: title.into(), found: Found::Synced, lines: vec![line(10.0, "First line"), line(14.0, "Second line"), line(18.0, "")] })))
    }

    fn line(s: &Scene) -> Option<String> {
        match &s.current {
            Some(Content::Lyric { text }) => Some(text.clone()),
            _ => None,
        }
    }

    #[test]
    fn the_island_follows_the_song_a_line_at_a_time_and_wakes_only_for_the_next() {
        let now = Instant::now();
        let mut s = Scene::new();
        s.apply(song(true, 11.0), now);
        assert_eq!(line(&s), None, "no lyrics yet");
        s.apply(lyrics("Low Tide"), now);
        assert_eq!(line(&s).as_deref(), Some("First line"));
        // It wakes when the next line comes, three seconds on, and not before.
        let due = s.next_expiry().expect("a wake for the next line");
        assert!((due - now).as_secs_f64() > 2.9 && (due - now).as_secs_f64() < 3.1, "{:?}", due - now);
        assert!(!s.tick(now + Duration::from_secs(1)), "nothing new a second on");
        assert!(s.tick(due));
        assert_eq!(line(&s).as_deref(), Some("Second line"));
        // A pause between lines leaves nothing up.
        let due = s.next_expiry().unwrap();
        s.tick(due);
        assert_eq!(line(&s), None);
        assert!(s.next_expiry().is_none(), "after the last line, nothing to wake for");
    }

    #[test]
    fn paused_another_song_or_lyrics_off_show_no_line() {
        let now = Instant::now();
        let mut s = Scene::new();
        s.apply(lyrics("Low Tide"), now);
        s.apply(song(false, 11.0), now);
        assert_eq!(line(&s), None, "paused");
        s.apply(song(true, 11.0), now);
        assert_eq!(line(&s).as_deref(), Some("First line"));
        s.apply(lyrics("Night Swim"), now);
        assert_eq!(line(&s), None, "another song's lyrics");
        s.apply(lyrics("Low Tide"), now);
        s.apply(Show::Lyrics(None), now);
        assert_eq!(line(&s), None, "off");
    }

    #[test]
    fn the_offset_brings_lines_later_or_sooner() {
        let now = Instant::now();
        let mut s = Scene::new();
        s.set_lyrics_offset(1.5);
        s.apply(song(true, 11.0), now);
        s.apply(lyrics("Low Tide"), now);
        assert_eq!(line(&s), None, "a second and a half later: not yet");
        s.set_lyrics_offset(-3.5);
        s.apply(song(true, 11.0), now);
        assert_eq!(line(&s).as_deref(), Some("Second line"), "sooner");
    }

    #[test]
    fn something_passing_comes_over_the_line_and_the_line_comes_back() {
        let now = Instant::now();
        let mut s = Scene::new();
        s.apply(song(true, 11.0), now);
        s.apply(lyrics("Low Tide"), now);
        s.apply(Show::Chip { icon: "caps".into(), label: "Caps Lock on".into(), tone: crate::island::Tone::Warm }, now);
        assert!(matches!(s.current, Some(Content::Chip { .. })));
        s.expire(now + Duration::from_millis(2500));
        assert_eq!(line(&s).as_deref(), Some("First line"));
    }
}
