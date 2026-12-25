//! How each state draws itself: in full, or at rest on one line.

use std::sync::Arc;
use std::time::Instant;

use nightsky_theme::Theme;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;

use super::Scene;
use super::content::{Content, has_small, joined, opens, size, unavailable, value_width};
use super::pictures::{by_line, cover, whole};
use crate::island::gfx::{Face, Gfx, rect};
use crate::island::time::{clock, ends_at, fmt_time, seconds_left, short_date};
use crate::island::{Art, NowPlaying, Tone, form, icons};

/// An opened activity's button `i`, in a state box at (x, y), `th` tall.
pub(super) fn activity_button(x: f32, y: f32, th: f32, i: usize) -> D2D_RECT_F {
    rect(x + 42.0 + i as f32 * 98.0, y + th - 27.0, 92.0, 22.0)
}

/// The colour an activity's value takes for where it's got to.
pub(super) fn phase_ink(tk: &Theme, phase: crate::island::Phase) -> u32 {
    use crate::island::Phase;
    match phase {
        Phase::NeedsYou | Phase::Failed => tk.signal,
        Phase::Done => tk.good,
        Phase::Paused => tk.soft,
        Phase::Running => tk.ink,
    }
}

/// Part of a ring round (x, y), from the top, clockwise, `share` of the way.
#[allow(clippy::too_many_arguments)]
pub(super) fn ring(g: &Gfx, x: f32, y: f32, r: f32, share: f32, rgb: u32, a: f32, width: f32) {
    let steps = (48.0 * share.clamp(0.0, 1.0)).ceil() as usize;
    let at = |k: f32| {
        let t = -std::f32::consts::FRAC_PI_2 + k * std::f32::consts::TAU;
        (x + r * t.cos(), y + r * t.sin())
    };
    for i in 0..steps {
        let (a0, a1) = (i as f32 / 48.0, ((i + 1) as f32 / 48.0).min(share));
        g.line(at(a0), at(a1), rgb, a, width);
    }
}

impl Scene {
    /// An activity's mark: its app's icon (or glyph) with a ring for how far
    /// it's got; a check when it's done, a warning when it failed.
    pub(super) fn activity_mark(&mut self, g: &Gfx, v: &crate::island::ActivityView, x: f32, y: f32, a: f32) {
        use crate::island::Phase;
        let tk = g.theme.clone();
        match v.phase {
            Phase::Done => g.icon("check", x, y, 15.0, tk.good, a),
            Phase::Failed => g.icon("warning", x, y, 15.0, tk.signal, a),
            _ => match v.art.as_ref().and_then(|k| self.icons.shown(g, k)) {
                Some((b, w, h, fade)) => {
                    if fade < 1.0 {
                        g.icon(&v.icon, x, y, 13.0, tk.accent, a * (1.0 - fade));
                    }
                    crate::island::kit::fitted(g, &b, w, h, rect(x - 8.0, y - 8.0, 16.0, 16.0), a * fade);
                }
                None => g.icon(&v.icon, x, y, 13.0, if v.phase == Phase::NeedsYou { tk.signal } else { tk.accent }, a),
            },
        }
        if v.progress.is_some() && !matches!(v.phase, Phase::Done | Phase::Failed) {
            ring(g, x, y, 12.5, 1.0, tk.line_strong, 0.6 * a, 2.0);
            ring(g, x, y, 12.5, self.progress.value, if v.phase == Phase::Paused { tk.soft } else { tk.accent }, a, 2.0);
        }
    }

    /// A song's cover in `r`, coming in over the last song's cover, or over a
    /// stand-in when there was none; how far in it is.
    pub(super) fn cover_over(&mut self, g: &Gfx, art: Option<&Arc<Art>>, r: D2D_RECT_F, glyph: f32, a: f32) -> f32 {
        let tk = g.theme.clone();
        let bitmap = art.and_then(|art| self.art_bitmap(g, art));
        let fade = bitmap.as_ref().map_or(0.0, |(_, f)| *f);
        if fade < 1.0 {
            let before = self.last_cover.clone().filter(|last| art.is_some_and(|now| !Arc::ptr_eq(now, last)));
            match before.and_then(|last| self.art_bitmap(g, &last)) {
                Some((b, _)) => cover(g, &b, r, a * (1.0 - fade)),
                None => {
                    g.fill_round(r, 0.0, tk.raise, a * (1.0 - fade));
                    g.icon("music", (r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0, glyph, tk.accent, a * (1.0 - fade));
                }
            }
        }
        if let Some((b, fade)) = bitmap {
            cover(g, &b, r, a * fade);
            if fade >= 1.0 {
                self.last_cover = art.cloned();
            }
        }
        fade
    }

    /// How this state is drawn: in full, or small.
    pub(super) fn full(&self, content: &Content) -> bool {
        // What's leaving keeps the layout it had.
        if let Some(full) = self.full_override {
            return full;
        }
        (self.expanded && opens(content)) || !has_small(content)
    }

    /// Draws one state centred in the island's current outline.
    /// Where a state's box goes in `shape`: (left, top, width, height), and
    /// where its tag goes when it has one.
    pub(super) fn content_origin(&self, content: &Content, shape: D2D_RECT_F) -> (f32, f32, f32, f32) {
        let full = self.full(content);
        let (tw, th) = size(content, full, &self.ruler);
        let (cx, cy) = ((shape.left + shape.right) / 2.0, (shape.top + shape.bottom) / 2.0);
        let tagged = !content.tag().0.is_empty();
        let tag_w = form::tag_width(th);
        let width = if tagged { tw + tag_w } else { tw };
        let x = cx - width / 2.0;
        (if tagged { x + tag_w - 8.0 } else { x }, cy - th / 2.0, tw, th)
    }

    pub(super) fn content(&mut self, g: &Gfx, content: &Content, shape: D2D_RECT_F, a: f32, now: Instant) {
        let tk = g.theme.clone();
        if a <= 0.01 {
            return;
        }
        let full = self.full(content);
        let (tw, th) = size(content, full, &self.ruler);
        let cx = (shape.left + shape.right) / 2.0;
        let cy = (shape.top + shape.bottom) / 2.0;
        let (code, kana) = content.tag();
        let tagged = !code.is_empty();
        let tag_w = form::tag_width(th);
        let width = if tagged { tw + tag_w } else { tw };
        let (x, y) = (cx - width / 2.0, cy - th / 2.0);
        if tagged {
            form::tag(g, x + 6.0, y, tag_w - 4.0, th, code, kana, a);
        }
        let x = if tagged { x + tag_w - 8.0 } else { x };
        let s = Spot { x, y, w: tw, h: th, a };
        if self.alike(g, content, s, full) {
            return;
        }
        if !full {
            self.small_state(g, content, s, now);
            return;
        }
        let f = &g.fonts;
        match content {
            // The desktops' chip is one line, opened or not.
            Content::Space { .. } => self.small_state(g, content, s, now),
            // Opened: the title and what it's doing, the bar, and its buttons.
            Content::Activity(v) => {
                self.activity_mark(g, v, x + 22.0, y + 21.0, a);
                let value = v.value_at(now);
                let room_v = super::content::activity_value_room(v, &self.ruler);
                g.left(&v.title, &f.label, rect(x + 42.0, y + 3.0, tw - 54.0 - room_v, 20.0), tk.ink, a);
                g.text(&value, &f.mono, rect(x + tw - 10.0 - room_v, y + 3.0, room_v, 20.0), phase_ink(&tk, v.phase), a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                g.left(&v.detail, &f.small, rect(x + 42.0, y + 23.0, tw - 54.0, 18.0), tk.soft, a);
                if v.progress.is_some() {
                    form::meter(g, self.form, x + 42.0, y + 45.0, tw - 54.0, 3.0, self.progress.value.clamp(0.0, 1.0), 0.0, phase_ink(&tk, v.phase), a);
                }
                for (i, (label, icon)) in v.actions.iter().enumerate() {
                    let r = activity_button(x, y, th, i);
                    if let Some(plate) = g.polygon(&crate::island::dock::cut_box(r)) {
                        g.fill(&plate, if i == 0 { tk.accent } else { tk.raise }, a);
                        g.stroke(&plate, tk.line_strong, a, 1.0);
                    }
                    let ink = if i == 0 { tk.on_accent } else { tk.ink };
                    g.icon(icon, r.left + 13.0, (r.top + r.bottom) / 2.0, 11.0, ink, a);
                    g.left(label, &f.tiny, rect(r.left + 24.0, r.top, r.right - r.left - 28.0, r.bottom - r.top), ink, a);
                }
            }
            Content::Failed { label, reason } => {
                g.icon("warning", x + 22.0, y + th / 2.0, 16.0, tk.signal, a);
                g.left(label, &f.label, rect(x + 42.0, y + 3.0, tw - 54.0, 20.0), tk.ink, a);
                g.left(reason, &f.small, rect(x + 42.0, y + 23.0, tw - 54.0, 18.0), tk.soft, a);
            }
            Content::Adjust { icon, label, value, detail } => {
                g.icon(icon, x + 20.0, y + th / 2.0, 16.0, tk.signal, a);
                let value_w = value.as_ref().map_or(70.0, |v| value_width(v, &self.ruler));
                g.left(label, &f.label, rect(x + 40.0, y + 3.0, tw - 52.0 - value_w, 20.0), tk.ink, a);
                match detail {
                    // What it's on: the tab you've reached.
                    Some(d) => g.left(d, &f.small, rect(x + 40.0, y + 23.0, tw - 52.0 - value_w, 16.0), tk.soft, a),
                    None => {
                        // The pointer clicks without finishing; everything else finishes on a click.
                        let hint = if label == "Pointer" { "turn ↔ · press and turn ↕ · click" } else { "turn · click to finish" };
                        g.left(hint, &f.tiny, rect(x + 40.0, y + 23.0, tw - 52.0 - value_w, 15.0), tk.dim, a);
                    }
                }
                match value {
                    Some(v) => g.text(v, &f.mono, rect(x + tw - 12.0 - value_w, y, value_w, th), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING),
                    None => chevrons(g, x + tw - 28.0, y + th / 2.0, true, a),
                }
            }
            Content::Confirm { icon, label, armed } => {
                g.icon(icon, x + 22.0, y + 20.0, 16.0, tk.signal, a);
                g.left(&format!("{label}?"), &f.label, rect(x + 42.0, y + 2.0, tw - 54.0, 20.0), tk.ink, a);
                g.left("click to confirm · turn to cancel", &f.tiny, rect(x + 42.0, y + 21.0, tw - 54.0, 15.0), tk.dim, a);
                armed.bar(g, x + 10.0, y + th - 5.0, tw - 20.0, 3.0, now, a * 0.9);
            }
            Content::NowPlaying(np) => self.now_playing(g, np, s, now),
            Content::Notice { icon, title, text } => {
                g.icon(icon, x + 22.0, y + th / 2.0, 16.0, tk.accent, a);
                g.left(title, &f.label, rect(x + 42.0, y + 3.0, tw - 54.0, 20.0), tk.ink, a);
                g.wrapped(text, &f.small, rect(x + 42.0, y + 23.0, tw - 54.0, th - 23.0), tk.soft, a);
            }
            Content::Context { icon, label } => {
                g.icon(icon, x + 18.0, y + th / 2.0, 13.0, tk.soft, a);
                g.left(label, &f.small, rect(x + 32.0, y, tw - 42.0, th), tk.soft, a);
            }
            Content::Chip { icon, label, tone } => {
                g.icon(icon, x + 18.0, y + th / 2.0, 14.0, tone_rgb(&tk, *tone), a);
                g.left(label, &f.label, rect(x + 34.0, y, tw - 44.0, th), tk.ink, a);
            }
            Content::Clipboard { text, image } => {
                let bitmap = image.as_ref().and_then(|art| self.art_bitmap(g, art));
                let tx = match bitmap {
                    Some((b, fade)) => {
                        let r = rect(x + 10.0, y + 5.0, th - 10.0, th - 10.0);
                        cover(g, &b, r, a * fade);
                        r.right + 10.0
                    }
                    None => {
                        g.icon("copy", x + 20.0, y + th / 2.0, 15.0, tk.ink, a);
                        x + 38.0
                    }
                };
                g.left(&one_line(text), &f.small, rect(tx, y, x + tw - tx - 12.0, th), tk.ink, a);
            }
            Content::Lyric { .. } | Content::Shelf { .. } | Content::Monitor => self.small_state(g, content, s, now),
            Content::Now | Content::Volume { .. } | Content::Level { .. } | Content::Did { .. } | Content::Unavailable { .. } | Content::Turn { .. } | Content::Scrub { .. } => {}
            Content::Timer { until } => {
                let left = seconds_left(*until, now);
                g.icon("timer", x + 22.0, y + th / 2.0, 16.0, tk.accent, a);
                g.left("Focus timer", &f.label, rect(x + 42.0, y + 3.0, tw - 124.0, 20.0), tk.ink, a);
                g.left(&format!("Ends at {}", ends_at(left)), &f.small, rect(x + 42.0, y + 23.0, tw - 124.0, 18.0), tk.soft, a);
                g.text(&fmt_time(left as f64), &f.mono, rect(x + tw - 80.0, y, 68.0, th), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
            Content::Dashboard => self.dashboard(g, s, now),
            Content::Tour { icon, title, text, step, steps } => {
                g.icon(icon, x + 24.0, y + th / 2.0, 18.0, tk.ink, a);
                g.left(title, &f.label, rect(x + 46.0, y + 4.0, tw - 110.0, 20.0), tk.ink, a);
                g.left(text, &f.small, rect(x + 46.0, y + 24.0, tw - 58.0, 18.0), tk.soft, a);
                // Progress: one small mark per step, the current one in ink.
                for i in 0..*steps {
                    let done = i <= *step;
                    let mx = x + tw - 20.0 - (*steps - i) as f32 * 11.0;
                    g.fill_round(rect(mx, y + 10.0, 7.0, 7.0), 0.0, if done { tk.ink } else { tk.line_strong }, a);
                }
            }
            Content::Awake { until } => {
                g.icon("awake", x + 14.0, cy, 12.0, tk.accent, a);
                g.left(until, &g.fonts.small, rect(x + 27.0, y, tw - 31.0, th), tk.ink, a);
            }
            Content::Dots => {
                let mut dx = cx - if self.mic && self.camera { 6.5 } else { 0.0 };
                for (on, rgb) in [(self.mic, tk.accent), (self.camera, tk.good)] {
                    if on {
                        g.circle(dx, cy, 4.5, rgb, a);
                        dx += 13.0;
                    }
                }
            }
        }
    }

    /// The states drawn alike small and in full, but for the room a name gets
    /// and where the arrows go. False for any other.
    fn alike(&self, g: &Gfx, content: &Content, s: Spot, full: bool) -> bool {
        let Spot { x, y, w: tw, h: th, a } = s;
        let tk = g.theme.clone();
        let f = &g.fonts;
        let cy = y + th / 2.0;
        let (ix, tx) = (x + 20.0, x + 38.0);
        let (room, arrows) = match content {
            Content::Volume { .. } if full => (tw - 84.0, x + tw - 30.0),
            _ if full => (tw - 80.0, x + tw - 28.0),
            _ => (tw - 50.0 - 26.0, x + tw - 28.0),
        };
        match content {
            Content::Volume { level, muted, label, right } => {
                g.icon(icons::volume(*muted, *level), ix, cy, 15.0, tk.ink, a);
                match level {
                    Some(_) => {
                        form::meter(g, self.form, tx, cy - 5.0, tw - 38.0 - 44.0, 10.0, self.level.value, self.trail.value, if *muted { tk.dim } else { tk.signal }, a);
                        g.text(&format!("{:.0}", self.level.target * 100.0), &f.mono, rect(x + tw - 40.0, y, 30.0, th), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                    }
                    None => {
                        g.left(label, &f.label, rect(tx, y, room, th), tk.ink, a);
                        chevrons(g, arrows, cy, *right, a);
                    }
                }
            }
            // As the volume's bar, with its own icon; nothing pulled it, so no ghost.
            Content::Level { icon, .. } => {
                g.icon(icon, ix, cy, 15.0, tk.ink, a);
                form::meter(g, self.form, tx, cy - 5.0, tw - 38.0 - 44.0, 10.0, self.level.value, self.level.value, tk.signal, a);
                g.text(&format!("{:.0}", self.level.target * 100.0), &f.mono, rect(x + tw - 40.0, y, 30.0, th), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
            Content::Did { icon, label } => {
                g.icon(icon, ix, cy, 15.0, tk.signal, a);
                g.left(label, &f.label, rect(tx, y, tw - 50.0, th), tk.ink, a);
            }
            Content::Unavailable { label, app } => {
                g.icon("unavailable", ix, cy, 15.0, tk.dim, a);
                g.left(&unavailable(label, app), if full { &f.small } else { &f.label }, rect(tx, y, tw - 50.0, th), tk.soft, a);
            }
            Content::Turn { icon, label, right } => {
                g.icon(icon, ix, cy, 15.0, tk.ink, a);
                g.left(label, &f.label, rect(tx, y, room, th), tk.ink, a);
                chevrons(g, arrows, cy, *right, a);
            }
            Content::Scrub { right, position, duration } => {
                g.icon(if *right { "forward" } else { "rewind" }, ix, cy, 15.0, tk.ink, a);
                match (position, duration) {
                    (Some(p), Some(d)) if *d > 0.0 => {
                        let text = format!("{} / {}", fmt_time(*p), fmt_time(*d));
                        let text_w = self.ruler.width(Face::Mono, &text) + 4.0;
                        let bw = tw - 38.0 - 22.0 - text_w;
                        let progress = self.progress.value.clamp(0.0, 1.0);
                        form::meter(g, self.form, tx, cy - 4.0, bw, 8.0, progress, 0.0, tk.ink, a);
                        g.fill_round(rect(tx + bw * progress - 1.5, cy - 7.0, 3.0, 14.0), 0.0, tk.signal, a);
                        g.text(&text, &f.mono, rect(x + tw - 10.0 - text_w, y, text_w, th), tk.soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                    }
                    _ => {
                        g.left("Scrub", &f.label, rect(tx, y, room, th), tk.ink, a);
                        chevrons(g, arrows, cy, *right, a);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// A state at rest: one line, built the same way whatever it says.
    fn small_state(&mut self, g: &Gfx, content: &Content, s: Spot, now: Instant) {
        let Spot { x, y, w: tw, h: th, a } = s;
        let tk = g.theme.clone();
        let f = &g.fonts;
        let cy = y + th / 2.0;
        let (ix, tx) = (x + 20.0, x + 38.0);
        let room = tw - 50.0;
        match content {
            Content::Activity(v) => {
                self.activity_mark(g, v, ix, cy, a);
                let value = v.value_at(now);
                let room_v = super::content::activity_value_room(v, &self.ruler);
                g.left(&v.title, &f.label, rect(tx + 4.0, y, tw - 54.0 - room_v, th), tk.ink, a);
                g.text(&value, &f.mono, rect(x + tw - 10.0 - room_v, y, room_v, th), phase_ink(&tk, v.phase), a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
            Content::Space { names, current, note, moved } => {
                // A moved window's icon sets off from where the desktops' mark is;
                // the mark comes back as it goes.
                let flight = moved.as_ref().filter(|(_, to)| *to < names.len() && names.len() <= super::content::SPACE_DOTS).zip(self.fly_at);
                let t = flight.map_or(1.0, |(_, at)| (crate::island::motion::feel().ms(now.saturating_duration_since(at).as_secs_f32() * 1000.0) / super::FLY_MS).clamp(0.0, 1.0));
                g.icon("desktops", ix, cy, 15.0, tk.signal, a * if flight.is_some() { t } else { 1.0 });
                let words = note.clone().unwrap_or_else(|| names.get(*current).cloned().unwrap_or_default());
                let dots = super::content::space_marks(names.len());
                g.left(&words, &f.label, rect(tx, y, room - dots - 8.0, th), tk.ink, a);
                let left = x + tw - 12.0 - dots;
                if names.len() > super::content::SPACE_DOTS {
                    // Too many for dots: where you are, of how many.
                    g.text(&format!("{}/{}", current + 1, names.len()), &f.mono, rect(left, y, dots, th), tk.signal, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
                } else {
                    // A dot for each desktop, and the light gliding to the one in front.
                    for i in 0..names.len() {
                        g.fill_round(rect(left + i as f32 * 10.0, cy - 2.5, 5.0, 5.0), 0.0, tk.dim, a);
                    }
                    let at = self.space_at.value.clamp(0.0, names.len().saturating_sub(1) as f32);
                    g.fill_round(rect(left + at * 10.0 - 2.0, cy - 2.5, 9.0, 5.0), 0.0, tk.signal, a);
                    if let Some(((key, to), since)) = flight {
                        let landing = (crate::island::motion::feel().ms(now.saturating_duration_since(since).as_secs_f32() * 1000.0) - super::FLY_MS) / super::LAND_MS;
                        let (from, end) = ((ix, cy), (left + *to as f32 * 10.0 + 2.5, cy));
                        let (x, y, side, alpha) = fly_path(from, end, t, landing, self.calm);
                        if alpha > 0.0 {
                            match self.icons.shown(g, key) {
                                Some((b, w, h, fade)) => crate::island::kit::fitted(g, &b, w, h, rect(x - side / 2.0, y - side / 2.0, side, side), a * alpha * fade),
                                None => g.icon("window", x, y, side * 0.8, tk.accent, a * alpha),
                            }
                        }
                        // It lands: the dot it went to answers with a ring.
                        if (0.0..1.0).contains(&landing) {
                            ring(g, end.0, end.1, 4.0 + 5.0 * landing, 1.0, tk.signal, a * (1.0 - landing), 1.2);
                        }
                    }
                }
            }
            Content::Failed { label, reason } => {
                g.icon("warning", ix, cy, 15.0, tk.signal, a);
                g.left(&joined(label, reason), &f.label, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Adjust { icon, label, value, detail } => {
                g.icon(icon, ix, cy, 15.0, tk.signal, a);
                let value_w = value.as_ref().map_or(30.0, |v| value_width(v, &self.ruler));
                g.left(&joined(label, detail.as_deref().unwrap_or_default()), &f.label, rect(tx, y, tw - 50.0 - value_w, th), tk.ink, a);
                match value {
                    Some(v) => g.text(v, &f.mono, rect(x + tw - 10.0 - value_w, y, value_w, th), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING),
                    None => chevrons(g, x + tw - 28.0, cy, true, a),
                }
            }
            Content::Confirm { icon, label, armed } => {
                g.icon(icon, ix, cy - 1.0, 15.0, tk.signal, a);
                g.left(&format!("{label}? · click to confirm · turn to cancel"), &f.label, rect(tx, y, room, th - 2.0), tk.ink, a);
                armed.bar(g, x + 10.0, y + th - 3.0, tw - 20.0, 2.0, now, a);
            }
            Content::NowPlaying(np) => {
                let art = rect(x + 9.0, y + 4.0, th - 8.0, th - 8.0);
                match np.art.as_ref().and_then(|art| self.art_bitmap(g, art)) {
                    Some((b, fade)) => {
                        if fade < 1.0 {
                            g.icon("music", ix, cy, 15.0, tk.accent, a * (1.0 - fade));
                        }
                        cover(g, &b, art, a * fade);
                    }
                    None => g.icon("music", ix, cy, 15.0, tk.accent, a),
                }
                g.left(&joined(&np.title, &np.artist), &f.label, rect(tx, y, room - 22.0, th), tk.ink, a);
                // Playing, the spectrum stands where pause would.
                if !(np.playing && self.bars(g, rect(x + tw - 35.0, cy - 7.0, 26.0, 14.0), 5, a)) {
                    g.icon(if np.playing { "pause" } else { "play" }, x + tw - 22.0, cy, 15.0, tk.ink, a);
                }
            }
            Content::Notice { icon, title, text } => {
                g.icon(icon, ix, cy, 15.0, tk.accent, a);
                g.left(&joined(title, text), &f.label, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Context { icon, label } => {
                g.icon(icon, ix, cy, 15.0, tk.soft, a);
                g.left(label, &f.label, rect(tx, y, room, th), tk.soft, a);
            }
            Content::Chip { icon, label, tone } => {
                g.icon(icon, ix, cy, 15.0, tone_rgb(&tk, *tone), a);
                g.left(label, &f.label, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Clipboard { text, image } => {
                let art = rect(x + 9.0, y + 4.0, th - 8.0, th - 8.0);
                match image.as_ref().and_then(|art| self.art_bitmap(g, art)) {
                    Some((b, fade)) => whole(g, &b, art, a * fade),
                    None => g.icon("copy", ix, cy, 15.0, tk.ink, a),
                }
                g.left(&one_line(text), &f.label, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Lyric { text } => {
                g.icon("music", ix, cy, 14.0, tk.accent, a);
                g.left(text, &f.label, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Monitor => {
                g.icon("chart", ix, cy, 15.0, tk.accent, a);
                g.left(&self.monitor_line(), &f.small, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Shelf { count, over } => {
                g.icon("shelf", ix, cy, 15.0, if *over { tk.accent } else { tk.soft }, a);
                g.left(&super::shelf_pane::shelf_words(*count, *over), &f.label, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Now => {
                g.icon("clock", ix, cy, 15.0, tk.soft, a);
                let (time, _) = clock();
                g.left(&format!("{time} · {}", short_date()), &f.label, rect(tx, y, room, th), tk.ink, a);
            }
            Content::Timer { until } => {
                g.icon("timer", ix, cy, 15.0, tk.accent, a);
                g.left("Focus timer", &f.label, rect(tx, y, room - 62.0, th), tk.ink, a);
                g.text(&fmt_time(seconds_left(*until, now) as f64), &f.mono, rect(x + tw - 78.0, y, 68.0, th), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
            Content::Dashboard | Content::Dots | Content::Awake { .. } | Content::Tour { .. } | Content::Volume { .. } | Content::Level { .. } | Content::Did { .. } | Content::Unavailable { .. } | Content::Turn { .. } | Content::Scrub { .. } => {}
        }
    }

    fn now_playing(&mut self, g: &Gfx, np: &NowPlaying, s: Spot, now: Instant) {
        let Spot { x, y, w: tw, h: th, a } = s;
        let tk = g.theme.clone();
        let f = &g.fonts;
        let art = rect(x + 8.0, y + 6.0, th - 12.0, th - 12.0);
        self.cover_over(g, np.art.as_ref(), art, 18.0, a);
        let tx = art.right + 12.0;
        let text_w = x + tw - 44.0 - tx;
        g.left(&np.title, &f.label, rect(tx, y + 4.0, text_w, 20.0), tk.ink, a);
        // With lyrics on, the line sung now in place of who it's by.
        match self.lyric_for(np, now) {
            Some(line) => g.left(&line, &f.small, rect(tx, y + 23.0, text_w, 17.0), tk.accent, a),
            None => g.left(&by_line(np), &f.small, rect(tx, y + 23.0, text_w, 17.0), tk.soft, a),
        }
        if np.duration.is_some_and(|d| d > 0.0) {
            let p = self.progress.value.clamp(0.0, 1.0);
            form::meter(g, self.form, tx, y + th - 8.0, text_w, 3.0, p, 0.0, tk.ink, a);
        }
        if !(np.playing && self.bars(g, rect(x + tw - 37.0, y + th / 2.0 - 9.0, 28.0, 18.0), 6, a)) {
            g.icon(if np.playing { "pause" } else { "play" }, x + tw - 22.0, y + th / 2.0, 16.0, tk.ink, a);
        }
    }
}

/// Where a state is drawn, and how solid.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub a: f32,
}

/// What a chip's tone colours its icon.
fn tone_rgb(tk: &Theme, tone: Tone) -> u32 {
    match tone {
        Tone::Plain => tk.ink,
        Tone::Warm => tk.accent,
        Tone::Good => tk.good,
        Tone::Alert => tk.signal,
    }
}

/// Copied text on one line.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Two small arrows pointing the way the knob turns.
fn chevrons(g: &Gfx, x: f32, y: f32, right: bool, a: f32) {
    let tk = g.theme.clone();
    let dir = if right { 1.0 } else { -1.0 };
    for i in 0..2 {
        let offset = i as f32 * 7.0 * dir;
        let cx = x + offset - 3.5 * dir;
        g.line((cx - 3.0 * dir, y - 5.0), (cx + 2.0 * dir, y), tk.soft, a * (0.5 + 0.5 * i as f32), 1.6);
        g.line((cx + 2.0 * dir, y), (cx - 3.0 * dir, y + 5.0), tk.soft, a * (0.5 + 0.5 * i as f32), 1.6);
    }
}

/// Where a moved window's icon is on its way to its desktop's dot, `t` of
/// the way there (0 to 1), then `landing` into it: (x, y, size, alpha). It
/// eases out along a low arc and shrinks as it goes. With less motion it
/// doesn't travel: it shows at the dot and fades.
pub(super) fn fly_path(from: (f32, f32), to: (f32, f32), t: f32, landing: f32, calm: bool) -> (f32, f32, f32, f32) {
    if calm {
        return (to.0, to.1, 9.0, 1.0 - t);
    }
    let e = super::super::mass::ease_out(t);
    let x = from.0 + (to.0 - from.0) * e;
    let y = from.1 + (to.1 - from.1) * e - (e * std::f32::consts::PI).sin() * 7.0;
    if t < 1.0 {
        return (x, y, 16.0 - 9.0 * e, 1.0);
    }
    let land = landing.clamp(0.0, 1.0);
    (to.0, to.1, 7.0 * (1.0 - land), 1.0 - land)
}

#[cfg(test)]
mod fly_tests {
    use super::fly_path;

    #[test]
    fn a_moved_icon_arcs_over_to_its_dot_and_shrinks_into_it() {
        let (from, to) = ((20.0, 20.0), (220.0, 20.0));
        assert_eq!(fly_path(from, to, 0.0, 0.0, false), (20.0, 20.0, 16.0, 1.0), "it sets off full size, where it was");
        let (x, y, side, _) = fly_path(from, to, 0.5, 0.0, false);
        assert!(x > 120.0, "eased out: well past halfway at half time ({x})");
        assert!(y < 20.0, "on a low arc ({y})");
        assert!(side < 16.0 && side > 7.0);
        assert_eq!(fly_path(from, to, 1.0, 0.0, false), (220.0, 20.0, 7.0, 1.0), "at the dot");
        assert_eq!(fly_path(from, to, 1.0, 1.0, false).3, 0.0, "landed, it's gone into the dot");
        // With less motion it doesn't travel.
        let (x, _, _, alpha) = fly_path(from, to, 0.5, 0.0, true);
        assert_eq!((x, alpha), (220.0, 0.5));
    }
}
