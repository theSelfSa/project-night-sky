//! The dashboard: one pane at a time of what plays, the time, the weather and
//! the system, which the wheel scrolls through.

use std::time::Instant;

use nightsky_win::stats::Load;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;

use super::Scene;
use super::content::Content;
use super::pictures::by_line;
use super::states::Spot;
use crate::island::form;
use crate::island::gfx::{Gfx, rect};
use crate::island::kit::{Line, status_line};
use crate::island::time::{clock, fmt_time, seconds_left, week};
use crate::island::{MediaCommand, NowPlaying};

// Its kicks: each one jolt, out and back within a Detent's time (DIPs).
/// Opened: taller for a moment.
const JOLT_OPEN: f32 = 2.9;
/// Paged at either end: the pane gives a little.
const JOLT_END: f32 = 10.7;
/// Play or pause: a nod.
const JOLT_PLAY: f32 = -1.0;

/// The dashboard shows one pane at a time, about the size of now playing.
pub(super) const PANE: (f32, f32) = (340.0, 84.0);

/// The dashboard's panes, top to bottom (the wheel scrolls through them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pane {
    /// Everything going on: downloads, calls, sessions, countdowns.
    Live,
    Media,
    /// Files held on the shelf.
    Shelf,
    Time,
    Weather,
    System,
}

impl Scene {
    /// Opens the dashboard; true when it should go on screen.
    pub fn open_dashboard(&mut self) -> bool {
        self.dashboard = true;
        self.peek = false;
        // Something that needs you comes first, then music that plays;
        // otherwise the pane you looked at last. Opened from the shelf's
        // word on the island, it opens on the shelf.
        if matches!(self.current, Some(Content::Shelf { .. })) && !self.shelf.is_empty() {
            self.pane = Pane::Shelf;
        } else if self.activities.iter().any(|a| a.phase == crate::island::Phase::NeedsYou) {
            self.pane = Pane::Live;
        } else if self.media.as_ref().is_some_and(|(m, _)| m.playing) {
            self.pane = Pane::Media;
        }
        if !self.panes().contains(&self.pane) {
            self.pane = Pane::Time;
        }
        self.page.snap(self.index() as f32 * PANE.1);
        self.hover = None;
        // It opens with a jolt: taller for a moment, once.
        self.h.jolt(JOLT_OPEN);
        self.retarget();
        true
    }

    pub fn close_dashboard(&mut self) {
        self.dashboard = false;
        self.hover = None;
        self.retarget();
    }

    pub(super) fn panes(&self) -> Vec<Pane> {
        let mut panes = Vec::with_capacity(5);
        if !self.activities.is_empty() {
            panes.push(Pane::Live);
        }
        if self.media.is_some() {
            panes.push(Pane::Media);
        }
        if !self.shelf.is_empty() {
            panes.push(Pane::Shelf);
        }
        panes.push(Pane::Time);
        if self.weather.is_some() || self.weather_news.is_some() {
            panes.push(Pane::Weather);
        }
        panes.push(Pane::System);
        panes
    }

    fn index(&self) -> usize {
        self.panes().iter().position(|p| *p == self.pane).unwrap_or(0)
    }

    /// Keeps the pane in view when panes come or go (music starts, weather arrives).
    pub(super) fn keep_page(&mut self) {
        if !self.panes().contains(&self.pane) {
            self.pane = Pane::Time;
        }
        let at = self.index() as f32 * PANE.1;
        self.page.rebase(at - self.page.target);
    }

    /// Moves `steps` panes along; true when the island has to redraw.
    pub fn scroll(&mut self, steps: i32) -> bool {
        if !self.dashboard || steps == 0 {
            return false;
        }
        let panes = self.panes();
        let from = self.index() as i32;
        let to = (from + steps).min(panes.len() as i32 - 1).max(0);
        if to == from {
            // At either end the pane gives a little and comes back: one jolt,
            // the body no longer bulging with it.
            self.page.jolt(steps.signum() as f32 * JOLT_END);
            return true;
        }
        self.pane = panes[to as usize];
        self.page.to(to as f32 * PANE.1);
        self.hover = None;
        true
    }

    /// The media pane is showing a song as it plays: its bar moves, a few
    /// times a second.
    pub(super) fn media_beat(&mut self, now: Instant) -> bool {
        let playing = self.dashboard && self.pane == Pane::Media && self.media.as_ref().is_some_and(|(m, _)| m.playing);
        if playing && now.saturating_duration_since(self.media_beat) >= std::time::Duration::from_millis(250) {
            self.media_beat = now;
            return true;
        }
        false
    }

    /// The media button under the pointer (canvas DIPs), if any.
    pub fn hit(&self, x: f32, y: f32) -> Option<MediaCommand> {
        if !matches!(self.current, Some(Content::Dashboard)) || self.pane != Pane::Media || self.media.is_none() {
            return None;
        }
        if (self.page.value - self.page.target).abs() > 6.0 {
            return None;
        }
        let well = form::well_rect(self.form, self.shape_now());
        let (ox, oy) = ((well.left + well.right - PANE.0) / 2.0, (well.top + well.bottom - PANE.1) / 2.0);
        media_buttons(ox, oy).into_iter().find(|(_, bx, by, r)| (x - bx).powi(2) + (y - by).powi(2) <= (r + 4.0).powi(2)).map(|(c, ..)| c)
    }

    /// Lights the button under the pointer; true when that changed.
    pub fn set_pointer(&mut self, at: Option<(f32, f32)>) -> bool {
        let hover = at.and_then(|(x, y)| self.hit(x, y));
        let changed = hover != self.hover;
        self.hover = hover;
        changed
    }

    /// A media button was clicked: it flashes, and play / pause flips at
    /// once (the player confirms it a moment later).
    pub fn press(&mut self, command: MediaCommand, now: Instant) {
        self.pressed = Some((command, now));
        if command == MediaCommand::Toggle {
            if let Some((m, at)) = &mut self.media {
                m.position = position_now(m, *at, now);
                m.playing = !m.playing;
                *at = now;
            }
        }
        self.h.jolt(JOLT_PLAY);
    }

    /// The dial's click on the dashboard: on the media pane it plays or pauses.
    pub fn nav_click(&mut self, now: Instant) -> Option<MediaCommand> {
        if self.pane != Pane::Media || self.media.is_none() {
            return None;
        }
        self.press(MediaCommand::Toggle, now);
        Some(MediaCommand::Toggle)
    }

    /// A reading of the system, or None when there can't be one.
    pub fn set_load(&mut self, load: Option<Load>) {
        self.load_failed = load.is_none();
        self.load = load.or(self.load);
    }

    /// The weather is off, or of another place: its pane goes until there's news.
    pub fn forget_weather(&mut self) {
        if self.weather.take().is_some() | self.weather_news.take().is_some() {
            self.keep_page();
        }
    }

    /// The weather is on its way, for the pane that's waiting for it.
    pub fn weather_asked(&mut self) {
        if self.weather.is_none() {
            self.weather_news = Some(Line::Waiting);
            self.keep_page();
        }
    }

    /// One pane at a time; the wheel slides the next one up, and the dots on
    /// the right say where you are.
    pub(super) fn dashboard(&mut self, g: &Gfx, s: Spot, now: Instant) {
        let Spot { x, y, w: tw, h: th, a } = s;
        let tk = g.theme.clone();
        let panes = self.panes();
        for (i, pane) in panes.iter().enumerate() {
            let dy = i as f32 * th - self.page.value;
            if dy.abs() >= th {
                continue;
            }
            let pa = a * (1.0 - (dy.abs() / th) * 0.8);
            let py = y + dy;
            match pane {
                Pane::Live => self.live_pane(g, Spot { y: py, a: pa, ..s }, now),
                Pane::Media => self.media_pane(g, Spot { y: py, a: pa, ..s }, now),
                Pane::Shelf => self.shelf_pane(g, Spot { y: py, a: pa, ..s }),
                Pane::Time => self.time_pane(g, Spot { y: py, a: pa, ..s }, now),
                Pane::Weather => self.weather_pane(g, Spot { y: py, a: pa, ..s }),
                Pane::System => self.system_pane(g, Spot { y: py, a: pa, ..s }),
            }
        }
        if panes.len() > 1 {
            // Ticks, with the current one a block that stretches as it slides.
            let gap = 11.0;
            let dx = x + tw - 15.0;
            let top = y + th / 2.0 - (panes.len() - 1) as f32 * gap / 2.0;
            for i in 0..panes.len() {
                g.fill_round(rect(dx - 3.0, top + i as f32 * gap - 1.0, 6.0, 2.0), 0.0, tk.ink, 0.28 * a);
            }
            let at = top + self.page.value / th * gap;
            let stretch = 10.0 + (self.page.velocity.abs() / th * gap * 0.06).min(10.0);
            g.fill_round(rect(dx - 2.5, at - stretch / 2.0, 5.0, stretch), 0.0, tk.signal, a);
        }
    }

    fn media_pane(&mut self, g: &Gfx, s: Spot, now: Instant) {
        let Spot { x, y, w: tw, h: th, a } = s;
        let tk = g.theme.clone();
        let Some((np, at)) = self.media.clone() else { return };
        let f = &g.fonts;
        let art = rect(x + 12.0, y + 12.0, th - 24.0, th - 24.0);
        // The cover comes in over the stand-in, never leaving a gap.
        let fade = self.cover_over(g, np.art.as_ref(), art, 22.0, a);
        if fade > 0.0 {
            g.stroke_round(art, 0.0, tk.ink, 0.10 * a * fade, 1.0);
        }
        let tx = art.right + 12.0;
        let text_w = x + tw - 32.0 - tx;
        // The spectrum at the end of the title's line, while it runs.
        let bars = self.bars(g, rect(tx + text_w - 26.0, y + 9.0, 26.0, 13.0), 5, a);
        g.left(&np.title, &f.label, rect(tx, y + 6.0, if bars { text_w - 32.0 } else { text_w }, 19.0), tk.ink, a);
        // With lyrics on, the line sung now in place of who it's by.
        match self.lyric_for(&np, now) {
            Some(line) => g.left(&line, &f.tiny, rect(tx, y + 24.0, text_w, 15.0), tk.accent, a),
            None => g.left(&by_line(&np), &f.tiny, rect(tx, y + 24.0, text_w, 15.0), tk.soft, a),
        }
        if let (Some(p), Some(d)) = (position_now(&np, at, now), np.duration.filter(|d| *d > 0.0)) {
            let done = (p / d).clamp(0.0, 1.0) as f32;
            form::meter(g, self.form, tx, y + 42.0, text_w, 3.0, done, 0.0, tk.ink, a);
            g.left(&fmt_time(p), &f.tiny, rect(tx, y + 54.0, 60.0, 14.0), tk.dim, a);
            g.text(&format!("-{}", fmt_time(d - p)), &f.tiny, rect(tx + text_w - 60.0, y + 54.0, 60.0, 14.0), tk.dim, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        // Play and pause turn into each other.
        if np.playing != self.toggle_playing {
            self.toggle_playing = np.playing;
            self.toggle.snap(0.0);
            self.toggle.to(1.0);
        }
        for (k, (command, bx, by, r)) in media_buttons(x, y).into_iter().enumerate() {
            let flash = match self.pressed {
                // A click lights it, decaying as light does.
                Some((c, when)) if c == command => crate::island::mass::light(now.duration_since(when).as_secs_f32() * 1000.0), // real time: a mass move, the feel in its time
                _ => 0.0,
            };
            self.media_lit[k].to(if self.hover == Some(command) { 1.0 } else { 0.0 });
            let lit = 0.10 * self.media_lit[k].value.clamp(0.0, 1.0);
            if lit + flash > 0.0 {
                g.fill_round(rect(bx - r, by - r, r * 2.0, r * 2.0), 0.0, tk.ink, (lit + 0.18 * flash) * a);
            }
            match command {
                MediaCommand::Previous => g.icon("previous", bx, by, 14.0, tk.ink, a),
                MediaCommand::Next => g.icon("next", bx, by, 14.0, tk.ink, a),
                _ => {
                    let t = self.toggle.value.clamp(0.0, 1.0);
                    let (now_icon, was) = if np.playing { ("pause", "play") } else { ("play", "pause") };
                    if t < 1.0 {
                        g.icon(was, bx, by, 16.0 * (0.7 + 0.3 * (1.0 - t)), tk.ink, a * (1.0 - t));
                    }
                    g.icon(now_icon, bx, by, 16.0 * (0.7 + 0.3 * t), tk.ink, a * t);
                }
            }
        }
    }

    /// Everything going on, a line each: its mark, what it is, where it's got to.
    fn live_pane(&mut self, g: &Gfx, s: Spot, now: Instant) {
        use crate::island::gfx::Face;
        use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING as RIGHT;
        let Spot { x, y, w: tw, h: th, a } = s;
        let tk = g.theme.clone();
        // Three lines: what's going on, each with its mark, its title, what it's
        // doing and where it's got to; with more, the last line says how many.
        const LINES: usize = 3;
        let more = self.activities.len() > LINES;
        let shown = if more { LINES - 1 } else { LINES };
        let list: Vec<crate::island::ActivityView> = self.activities.iter().take(shown).cloned().collect();
        let row = (th - 6.0) / LINES as f32;
        let (mx, tx, right) = (x + 26.0, x + 46.0, x + tw - 26.0);
        for (i, v) in list.iter().enumerate() {
            let ry = y + 3.0 + i as f32 * row;
            let cy = ry + row / 2.0;
            let mark = crate::island::ActivityView { progress: None, ..v.clone() };
            self.activity_mark(g, &mark, mx, cy, a);
            if let (Some(p), false) = (v.progress, matches!(v.phase, crate::island::Phase::Done | crate::island::Phase::Failed)) {
                super::states::ring(g, mx, cy, 10.5, 1.0, tk.line_strong, 0.6 * a, 1.6);
                super::states::ring(g, mx, cy, 10.5, p, tk.accent, a, 1.6);
            }
            // The value on the right, the title from the left, the detail in what's between.
            let value = v.value_at(now);
            let value_w = super::content::activity_value_room(v, &self.ruler).min(96.0);
            let room = right - value_w - 10.0 - tx;
            let title_w = self.ruler.width(Face::Small, &v.title).min(room * 0.62);
            g.left(&v.title, &g.fonts.small, rect(tx, ry, title_w + 2.0, row), tk.ink, a);
            let detail_x = tx + title_w + 10.0;
            if right - value_w - 10.0 - detail_x > 30.0 && !v.detail.is_empty() {
                g.left(&v.detail, &g.fonts.tiny, rect(detail_x, ry, right - value_w - 10.0 - detail_x, row), tk.soft, a);
            }
            g.text(&value, &g.fonts.mono, rect(right - value_w, ry, value_w, row), super::states::phase_ink(&tk, v.phase), a, RIGHT);
        }
        if more {
            let ry = y + 3.0 + shown as f32 * row;
            let words = format!("+{} more · Tools › Activities", self.activities.len() - shown);
            g.left(&words, &g.fonts.tiny, rect(tx, ry, right - tx, row), tk.soft, a);
        }
    }

    fn time_pane(&self, g: &Gfx, s: Spot, now: Instant) {
        let Spot { x, y, w: tw, a, .. } = s;
        let tk = g.theme.clone();
        let f = &g.fonts;
        let (time, date) = clock();
        g.left(&time, &f.clock, rect(x + 18.0, y + 6.0, 130.0, 46.0), tk.ink, a);
        g.left(&date, &f.tiny, rect(x + 20.0, y + 54.0, 140.0, 15.0), tk.soft, a);
        // Focus timer and the dial's battery, under the week.
        let right = rect(x + tw - 214.0, y + 56.0, 180.0, 16.0);
        let mut line = 0.0;
        // Ended is gone: until the app says so it would sit at 0:00. Up, as every timer rounds.
        if let Some(until) = self.timer_until.filter(|until| *until > now) {
            g.text(&format!("Focus {}", fmt_time(seconds_left(until, now) as f64)), &f.tiny, rect(right.left, right.top, 180.0, 16.0), tk.accent, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            line = 70.0;
        }
        if let Some(b) = self.dial_battery {
            g.text(&format!("Dial {b}%"), &f.tiny, rect(right.left - line, right.top, 180.0, 16.0), tk.dim, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        }
        // This week, today marked.
        let (days, today) = week();
        let (cols, col) = (x + 152.0, (tw - 152.0 - 30.0) / 7.0);
        for (i, (letter, day)) in days.iter().enumerate() {
            let cx = cols + col * i as f32 + col / 2.0;
            let is_today = i == today;
            g.center(letter, &f.tiny, rect(cx - 12.0, y + 12.0, 24.0, 14.0), tk.dim, a);
            if is_today {
                g.fill_round(rect(cx - 11.0, y + 28.0, 22.0, 20.0), 0.0, tk.accent, a);
            }
            let day_ink = if is_today { tk.on_accent } else { tk.soft };
            g.center(&day.to_string(), &f.tiny, rect(cx - 12.0, y + 28.0, 24.0, 20.0), day_ink, a);
        }
    }

    fn weather_pane(&self, g: &Gfx, s: Spot) {
        let Spot { x, y, w: tw, a, .. } = s;
        let tk = g.theme.clone();
        let Some(w) = &self.weather else {
            let (line, text) = if self.weather_news == Some(Line::Failed) { (Line::Failed, "Couldn't get the weather. It'll try again soon") } else { (Line::Waiting, "Getting the weather") };
            status_line(g, line, text, rect(x + 22.0, y, tw - 56.0, s.h), a);
            return;
        };
        let f = &g.fonts;
        g.icon(&w.icon, x + 36.0, y + 24.0, 26.0, tk.accent, a);
        g.left(&format!("{}°", w.temp_c), &f.clock, rect(x + 60.0, y + 2.0, 110.0, 46.0), tk.ink, a);
        let rx = x + tw - 34.0;
        g.text(&w.text, &f.label, rect(rx - 160.0, y + 8.0, 160.0, 20.0), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        g.text(&w.place, &f.tiny, rect(rx - 160.0, y + 27.0, 160.0, 15.0), tk.soft, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
        let pair = |hi: Option<i32>, lo: Option<i32>| match (hi, lo) {
            (Some(h), Some(l)) => format!("{h}° / {l}°"),
            _ => "–".into(),
        };
        let facts = [
            ("Feels like", format!("{}°", w.feels_c)),
            ("High / low", pair(w.high, w.low)),
            ("Humidity", w.humidity.map_or("–".into(), |h| format!("{h}%"))),
            ("Wind", w.wind_kmh.map_or("–".into(), |k| format!("{k} km/h"))),
        ];
        let (cols, col) = columns(x, tw, facts.len());
        for (i, (name, value)) in facts.iter().enumerate() {
            let mx = cols + col * i as f32;
            g.left(name, &f.tiny, rect(mx, y + 48.0, col - 6.0, 14.0), tk.dim, a);
            g.left(value, &f.tiny, rect(mx, y + 62.0, col - 6.0, 15.0), tk.ink, a);
        }
    }

    fn system_pane(&mut self, g: &Gfx, s: Spot) {
        let Spot { x, y, w: tw, a, .. } = s;
        let tk = g.theme.clone();
        let f = &g.fonts;
        let Some(load) = self.load else {
            let (line, text) = if self.load_failed { (Line::Failed, "System readings aren't available here") } else { (Line::Waiting, "Reading the system") };
            status_line(g, line, text, rect(x + 22.0, y, tw - 56.0, s.h), a);
            return;
        };
        let meters: [(&str, Option<f32>); 4] = [("CPU", Some(load.cpu)), ("RAM", Some(load.memory)), ("GPU", load.gpu), ("Disk", load.disk)];
        let (cols, col) = columns(x, tw, meters.len());
        for (i, (name, level)) in meters.iter().enumerate() {
            let mx = cols + col * i as f32;
            g.left(name, &f.tiny, rect(mx, y + 8.0, col - 14.0, 16.0), tk.dim, a);
            g.text(&level.map_or("–".into(), |l| format!("{l:.0}%")), &f.mono, rect(mx, y + 6.0, col - 18.0, 20.0), tk.ink, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            // Red only when the computer is struggling right now.
            let l = level.unwrap_or(0.0);
            let rgb = if l > 90.0 { tk.signal } else if l > 75.0 { tk.accent } else { tk.soft };
            // The bar glides to each reading rather than jumping once a second.
            self.meters[i].to(l / 100.0);
            form::meter(g, self.form, mx, y + 29.0, col - 18.0, 6.0, self.meters[i].value.clamp(0.0, 1.0), 0.0, rgb, a);
        }
        let net = |b: f64| if b >= 1e6 { format!("{:.1} MB/s", b / 1e6) } else { format!("{:.0} KB/s", b / 1e3) };
        let mut facts = vec![("Download", net(load.down)), ("Upload", net(load.up))];
        if let Some(b) = self.dial_battery {
            facts.push(("Dial", format!("{b}%")));
        }
        for (i, (name, value)) in facts.iter().enumerate() {
            let mx = cols + col * i as f32;
            g.left(name, &f.tiny, rect(mx, y + 44.0, col - 14.0, 14.0), tk.dim, a);
            g.left(value, &f.tiny, rect(mx, y + 58.0, col - 14.0, 15.0), tk.ink, a);
        }
    }
}

/// The media pane's buttons: what each does, its centre and radius.
pub(super) fn media_buttons(x: f32, y: f32) -> [(MediaCommand, f32, f32, f32); 3] {
    // Centred under the text, which starts right of the cover (as in `media_pane`).
    let tx = x + PANE.1;
    let cx = tx + (x + PANE.0 - 32.0 - tx) / 2.0;
    let cy = y + 61.0;
    [(MediaCommand::Previous, cx - 34.0, cy, 12.0), (MediaCommand::Toggle, cx, cy, 13.0), (MediaCommand::Next, cx + 34.0, cy, 12.0)]
}

/// Where a track is now: the last reading plus the time since, while it plays.
pub(super) fn position_now(np: &NowPlaying, at: Instant, now: Instant) -> Option<f64> {
    let p = np.position?;
    let p = if np.playing { p + now.saturating_duration_since(at).as_secs_f64() } else { p };
    Some(np.duration.map_or(p, |d| p.min(d)))
}

/// Left edge and width of `n` equal columns inside a pane (leaving room for the dots).
fn columns(x: f32, tw: f32, n: usize) -> (f32, f32) {
    let (left, right) = (x + 22.0, x + tw - 34.0);
    (left, (right - left) / n.max(1) as f32)
}
