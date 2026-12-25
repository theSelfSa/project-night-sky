//! Hiding when idle: a lasting state (an activity going on, the line sung
//! now, the hardware monitor) tucks away after a while with nothing new, and
//! anything new brings the island back. The show/hide key does it at once.

use std::time::{Duration, Instant};

use super::Scene;
use super::content::{Content, new_words};

/// A state that stays on the island by itself, so it can be tucked away.
/// What needs you, what passes, and the privacy dots never are.
pub(super) fn lingers(content: &Content) -> bool {
    match content {
        Content::Activity(a) => a.phase != crate::island::Phase::NeedsYou,
        Content::Lyric { .. } | Content::Monitor => true,
        _ => false,
    }
}

/// Something new came, as against the same thing going on: another kind of
/// state, or the same kind saying something else. A lyric moving to its next
/// line is the song going on.
fn is_news(was: Option<&Content>, now: Option<&Content>) -> bool {
    match (was, now) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(a), Some(b)) => a.kind() != b.kind() || (new_words(a, b) && !matches!(b, Content::Lyric { .. })),
    }
}

impl Scene {
    pub fn set_idle_hide(&mut self, after: Option<Duration>) {
        if self.idle_hide != after {
            self.idle_hide = after;
            self.news_at = Instant::now();
            if after.is_none() && self.tucked {
                self.tucked = false;
                self.retarget();
            }
        }
    }

    /// Takes note of what's there to show: anything new untucks the island.
    pub(super) fn note_news(&mut self) {
        let raw = self.top_raw();
        if is_news(self.seen.as_ref(), raw.as_ref()) {
            self.news_at = Instant::now();
            self.tucked = false;
        }
        self.seen = raw;
    }

    /// When what lasts on the island tucks away, if it does.
    pub(super) fn tuck_due(&self) -> Option<Instant> {
        let after = self.idle_hide?;
        (!self.tucked && self.seen.as_ref().is_some_and(lingers)).then(|| self.news_at + after)
    }

    pub(super) fn tuck_if_idle(&mut self, now: Instant) {
        if self.tuck_due().is_some_and(|at| now >= at) {
            self.tucked = true;
            self.retarget();
        }
    }

    /// The show/hide key on a lasting state: it tucks away, or comes back.
    /// False when there's no lasting state, for the caller to show the time.
    pub fn toggle_shown(&mut self) -> bool {
        if !self.seen.as_ref().is_some_and(lingers) {
            return false;
        }
        self.tucked = !self.tucked;
        self.news_at = Instant::now();
        self.retarget();
        true
    }

    /// Whether what lasts on the island is tucked away now.
    #[cfg(test)]
    pub(super) fn tucked(&self) -> bool {
        self.tucked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lasts_tucks_away_after_its_time_and_comes_back_with_news() {
        let mut scene = Scene::new();
        scene.set_idle_hide(Some(Duration::from_secs(5)));
        scene.set_monitor(true);
        assert_eq!(scene.top(), Some(Content::Monitor));
        let due = scene.next_expiry().expect("it wakes to tuck away");
        scene.expire(due - Duration::from_millis(10));
        assert!(!scene.tucked(), "not before its time");
        scene.expire(due);
        assert!(scene.tucked());
        assert_eq!(scene.top(), None, "tucked away: nothing on show");
        assert_eq!(scene.tuck_due(), None, "and nothing more to wake for");
        // Something new: a chip passes, and the island is back.
        scene.apply(crate::island::Show::Chip { icon: "keyboard".into(), label: "Made-up chip".into(), tone: crate::island::Tone::Plain }, Instant::now());
        assert!(!scene.tucked());
    }

    #[test]
    fn the_key_tucks_and_brings_back_at_once_and_hides_nothing_when_off() {
        let mut scene = Scene::new();
        assert!(!scene.toggle_shown(), "nothing lasting: the caller shows the time");
        scene.set_monitor(true);
        assert!(scene.toggle_shown());
        assert_eq!(scene.top(), None);
        assert!(scene.toggle_shown());
        assert_eq!(scene.top(), Some(Content::Monitor));
        // With no idle time set, it never tucks by itself.
        assert_eq!(scene.tuck_due(), None);
    }

    #[test]
    fn a_lyric_going_on_is_no_news_but_a_new_state_is() {
        let line = |t: &str| Content::Lyric { text: t.into() };
        assert!(!is_news(Some(&line("one")), Some(&line("two"))));
        assert!(is_news(Some(&line("one")), Some(&Content::Monitor)));
        assert!(is_news(None, Some(&Content::Monitor)));
        assert!(!is_news(Some(&Content::Monitor), None));
        assert!(!lingers(&Content::Dots), "the privacy dots never hide");
    }
}
