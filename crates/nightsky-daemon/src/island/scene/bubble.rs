//! The second activity, in the bubble beside the island: which activity leads,
//! where the bubble sits, and the timer it may be counting.

use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::Scene;
use super::content::{Content, LOW};
use super::pictures::cover;
use crate::island::form;
use crate::island::gfx::{Gfx, rect};
use crate::island::time::{seconds_left, short_time};

/// The room between the island and the bubble beside it.
const BUBBLE_GAP: f32 = 8.0;

impl Scene {
    /// The music that's playing, as a state.
    fn music(&self) -> Option<Content> {
        self.media.as_ref().filter(|(np, _)| np.playing).map(|(np, _)| Content::NowPlaying(np.clone()))
    }

    /// The focus timer while it runs, as a state.
    fn timer(&self) -> Option<Content> {
        self.timer_until.filter(|until| *until > Instant::now()).map(|until| Content::Timer { until })
    }

    /// The activity in front when the pointer comes to the top edge.
    pub(super) fn leading(&self) -> Option<Content> {
        let (music, timer) = (self.music(), self.timer());
        if self.timer_leads { timer.or(music) } else { music.or(timer) }
    }

    /// The other activity, for the bubble beside this state. Only activities
    /// get one: a quick answer to the dial stays on its own.
    pub(super) fn second(&self, content: &Content) -> Option<Content> {
        match content {
            Content::NowPlaying(_) => self.timer(),
            Content::Timer { .. } => self.music(),
            // Beside an activity, the next one, else the music.
            Content::Activity(a) => self.activities.iter().filter(|b| b.on_island && b.id != a.id).map(|b| Content::Activity(b.clone())).next().or_else(|| self.music()),
            _ => None,
        }
    }

    /// Puts the activity in the bubble in front, and the one in front in the bubble.
    pub fn swap(&mut self) {
        let Some(second) = self.current.as_ref().and_then(|c| self.second(c)) else { return };
        self.timer_leads = matches!(second, Content::Timer { .. });
        if let Some((content, at)) = self.passing.as_mut().filter(|(c, _)| matches!(c, Content::NowPlaying(_) | Content::Timer { .. })) {
            *content = second;
            *at = Instant::now();
        }
        self.expanded = false;
        // They change places where they are: the bubble doesn't vanish and come out again.
        // One jolt: a little way back in, and out again.
        self.bubble.jolt(-0.06);
        self.retarget();
    }

    /// The bubble's size: a square at rest, in the body's own frame.
    fn bubble_size(&self) -> (f32, f32) {
        let c = form::chrome(self.form);
        (LOW + c.left + c.right, LOW + c.top + c.bottom)
    }

    /// Where the bubble sits beside `shape`, `out` of the way from behind it.
    pub(super) fn bubble_at(&self, shape: D2D_RECT_F, out: f32) -> D2D_RECT_F {
        let (w, h) = self.bubble_size();
        rect(shape.right + BUBBLE_GAP - (1.0 - out) * (w + BUBBLE_GAP), shape.top, w, h)
    }

    /// How far the bubble reaches past the island's right edge, when there is one.
    pub fn bubble_room(&self) -> f32 {
        if self.bubble.target > 0.5 { BUBBLE_GAP + self.bubble_size().0 } else { 0.0 }
    }

    /// Whether this point in the window is on the bubble.
    pub fn on_bubble(&self, x: f32, y: f32) -> bool {
        let r = self.bubble_at(self.shape_now(), 1.0);
        self.bubble.target > 0.5 && x >= r.left - BUBBLE_GAP && x <= r.right && y <= r.bottom
    }

    /// Lights the bubble under the pointer; true when that changed.
    pub fn set_bubble_pointer(&mut self, at: Option<(f32, f32)>) -> bool {
        let hot = at.is_some_and(|(x, y)| self.on_bubble(x, y));
        std::mem::replace(&mut self.bubble_hot, hot) != hot
    }

    /// A live activity on show with a clock.
    fn activity_clock(&self) -> bool {
        [&self.current, &self.beside].iter().any(|c| matches!(c, Some(Content::Activity(a)) if a.clock.is_some())) || (self.dashboard && self.activities.iter().any(|a| a.clock.is_some()))
    }

    fn counting_to(&self) -> Option<Instant> {
        let timer = |c: &Option<Content>| match c {
            Some(Content::Timer { until }) => Some(*until),
            _ => None,
        };
        // The dashboard shows it too, on its time pane.
        timer(&self.current).or(timer(&self.beside).filter(|_| self.bubble.target > 0.5)).or(self.timer_until.filter(|_| self.dashboard))
    }

    /// A timer, or an activity's clock (a call, a recording), is on show, so
    /// it has to be drawn again each second.
    pub fn counting(&self) -> bool {
        self.counting_to().is_some() || self.activity_clock()
    }

    /// True when the timer on show has reached a new second.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut beat = self.media_beat(now);
        if self.follow_lyrics(now) {
            self.retarget();
            beat = true;
        }
        if self.activity_clock() {
            let second = now.duration_since(self.media_beat).as_secs();
            beat |= std::mem::replace(&mut self.activity_second, second) != second;
        }
        let Some(until) = self.counting_to() else { return beat };
        let left = seconds_left(until, now);
        // Done, it goes rather than sitting at nothing while the app catches up.
        if left == 0 {
            self.timer_until = None;
            self.retarget();
            return true;
        }
        std::mem::replace(&mut self.counted, left) != left || beat
    }

    /// What's in the bubble: the music's cover, or the time left.
    pub(super) fn bubble_content(&mut self, g: &Gfx, r: D2D_RECT_F, a: f32, now: Instant) {
        let tk = g.theme.clone();
        let well = form::well_rect(self.form, r);
        let (cx, cy) = ((well.left + well.right) / 2.0, (well.top + well.bottom) / 2.0);
        match self.beside.clone() {
            Some(Content::NowPlaying(np)) => match np.art.as_ref().and_then(|art| self.art_bitmap(g, art)) {
                Some((b, fade)) => {
                    if fade < 1.0 {
                        g.icon("music", cx, cy, 15.0, tk.accent, a * (1.0 - fade));
                    }
                    let area = rect(cx - 11.0, cy - 11.0, 22.0, 22.0);
                    cover(g, &b, area, a * fade);
                }
                None => g.icon("music", cx, cy, 15.0, tk.accent, a),
            },
            Some(Content::Timer { until }) => g.center(&short_time(seconds_left(until, now)), &g.fonts.mono, well, tk.ink, a),
            Some(Content::Activity(v)) => {
                // Its icon, and its ring drawn from its own measure.
                let p = v.progress;
                let v = crate::island::ActivityView { progress: None, ..v };
                self.activity_mark(g, &v, cx, cy, a);
                if let Some(p) = p {
                    super::states::ring(g, cx, cy, 12.5, p, tk.accent, a, 2.0);
                }
            }
            _ => {}
        }
        if self.bubble_hot {
            form::rim(g, self.form, r, a);
        }
    }
}
