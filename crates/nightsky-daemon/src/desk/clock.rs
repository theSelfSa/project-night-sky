//! The desktop clock: six styles, its words in the user's own locale, sized
//! by a box of its own (so placement knows it before anything is drawn),
//! and its text fitted into that box at any scale.

use nightsky_theme::{ClockStyle, Theme};
use nightsky_win::locale::{self, Local};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};

use crate::island::gfx::{Gfx, rect};

/// What the clock says at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    /// "9:41", "21:41", with ":07" when seconds show.
    pub time: String,
    pub hours: String,
    pub minutes: String,
    pub seconds: Option<String>,
    /// The locale's AM or PM on a 12-hour clock; empty on a 24-hour one.
    pub am_pm: String,
    pub weekday: String,
    pub weekday_short: String,
    /// "March 5", "5 March", as the locale orders them.
    pub month_day: String,
    /// The day of the month.
    pub day: String,
}

/// The clock's words at `t`: `h24` a 24-hour clock, `seconds` with them.
pub fn words(t: &Local, h24: bool, seconds: bool) -> Words {
    let hour = locale::shown_hour(t.hour, h24);
    let hours = if h24 { format!("{hour:02}") } else { hour.to_string() };
    let minutes = format!("{:02}", t.minute);
    let secs = seconds.then(|| format!("{:02}", t.second));
    let time = match &secs {
        Some(s) => format!("{hours}:{minutes}:{s}"),
        None => format!("{hours}:{minutes}"),
    };
    Words {
        time,
        hours,
        minutes,
        seconds: secs,
        am_pm: if h24 { String::new() } else { locale::am_pm(t) },
        weekday: locale::weekday(t, false),
        weekday_short: locale::weekday(t, true),
        month_day: locale::month_day(t),
        day: t.day.to_string(),
    }
}

/// The clock's size at scale 1, in DIPs, for a style (wider with seconds).
pub fn natural(style: ClockStyle, seconds: bool) -> (f32, f32) {
    let (w, h) = match style {
        ClockStyle::Classic => (300.0, 132.0),
        ClockStyle::Bold => (360.0, 150.0),
        ClockStyle::Poster => (230.0, 230.0),
        ClockStyle::Stack => (190.0, 236.0),
        ClockStyle::Script => (330.0, 140.0),
        ClockStyle::Tech => (340.0, 116.0),
    };
    let wider = seconds && !matches!(style, ClockStyle::Poster | ClockStyle::Stack);
    (if wider { w * 1.3 } else { w }, h)
}

/// How a style sets its figures: the face, a fallback, and the weight.
fn face(style: ClockStyle, theme: &Theme) -> (String, &'static str, u16) {
    let clock = if theme.clock_font.trim().is_empty() { theme.font_display.clone() } else { theme.clock_font.clone() };
    match style {
        ClockStyle::Classic => (clock, "Segoe UI Variable Display", 300),
        ClockStyle::Bold => (clock, "Segoe UI Variable Display", 800),
        ClockStyle::Poster => (clock, "Segoe UI Variable Display", 700),
        ClockStyle::Stack => (clock, "Segoe UI Variable Display", 600),
        ClockStyle::Script => ("Segoe Script".into(), "Ink Free", 700),
        ClockStyle::Tech => (theme.font_mono.clone(), "Cascadia Mono", 500),
    }
}

/// Ink to draw with: its colour, a soft shadow's strength, and the accent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub ink: u32,
    pub shadow: f32,
    pub accent: u32,
    /// The whole clock's opacity (the curtain fades it).
    pub alpha: f32,
}

/// Text set at `size`, or smaller until it fits `max_w`.
fn fitted(g: &Gfx, text: &str, face: &str, fallback: &str, weight: u16, size: f32, max_w: f32) -> Option<(windows::Win32::Graphics::DirectWrite::IDWriteTextFormat, f32)> {
    let f = g.format(face, fallback, weight, false, size, 0.0)?;
    let (w, _) = g.size_of(text, &f);
    if w <= max_w || w <= 0.0 {
        return Some((f, size));
    }
    let s = (size * max_w / w * 0.98).max(6.0);
    Some((g.format(face, fallback, weight, false, s, 0.0)?, s))
}

/// Text with its soft shadow under it.
fn say(g: &Gfx, text: &str, f: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat, area: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, p: &Paint, align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT, size: f32) {
    if p.shadow > 0.0 {
        let o = (size / 40.0).clamp(1.0, 3.0);
        let dark = if luma(p.ink) > 0.5 { 0x000000 } else { 0xFFFFFF };
        let a2 = rect(area.left + o * 0.3, area.top + o, area.right - area.left, area.bottom - area.top);
        g.text(text, f, a2, dark, p.shadow * 0.55 * p.alpha, align);
    }
    g.text(text, f, area, p.ink, p.alpha, align);
}

fn luma(rgb: u32) -> f32 {
    let c = |s: u32| ((rgb >> s) & 0xFF) as f32 / 255.0;
    0.2126 * c(16) + 0.7152 * c(8) + 0.0722 * c(0)
}

/// Draws the clock in `style` into `(x, y, w, h)` (DIPs).
pub fn draw(g: &Gfx, style: ClockStyle, theme: &Theme, w: &Words, area: (f32, f32, f32, f32), p: &Paint) {
    let (x, y, bw, bh) = area;
    let (face, fallback, weight) = face(style, theme);
    let pad = bw.min(bh) * 0.06;
    let (ix, iw) = (x + pad, bw - 2.0 * pad);
    let small = |size: f32, wt: u16| g.format(&theme.font_ui, "Segoe UI Variable Text", wt, false, size, 0.0);
    match style {
        ClockStyle::Classic | ClockStyle::Bold | ClockStyle::Script => {
            let big = if style == ClockStyle::Bold { bh * 0.66 } else { bh * 0.56 };
            let suffix = if w.am_pm.is_empty() { String::new() } else { format!(" {}", w.am_pm) };
            let time_h = bh * 0.7;
            if let Some((f, s)) = fitted(g, &w.time, &face, fallback, weight, big, iw * if suffix.is_empty() { 1.0 } else { 0.8 }) {
                let (tw, _) = g.size_of(&w.time, &f);
                say(g, &w.time, &f, rect(ix, y, tw + 4.0, time_h), p, DWRITE_TEXT_ALIGNMENT_LEADING, s);
                if !suffix.is_empty()
                    && let Some(sf) = small(s * 0.28, 600)
                {
                    say(g, &w.am_pm, &sf, rect(ix + tw + s * 0.12, y + time_h * 0.5, iw, time_h * 0.4), p, DWRITE_TEXT_ALIGNMENT_LEADING, s * 0.28);
                }
            }
            let line = format!("{}, {}", w.weekday, w.month_day);
            if let Some((f, s)) = fitted(g, &line, &theme.font_ui, "Segoe UI Variable Text", 500, bh * 0.15, iw) {
                say(g, &line, &f, rect(ix, y + time_h - bh * 0.02, iw, bh - time_h), p, DWRITE_TEXT_ALIGNMENT_LEADING, s);
            }
        }
        ClockStyle::Poster => {
            // A giant day number, the weekday set up its side, the time under.
            let side = bw * 0.18;
            if let Some((f, s)) = fitted(g, &w.day, &face, fallback, weight, bh * 0.62, bw - side - pad * 2.0) {
                say(g, &w.day, &f, rect(x + side, y, bw - side - pad, bh * 0.7), p, DWRITE_TEXT_ALIGNMENT_CENTER, s);
            }
            let upright: String = w.weekday.to_uppercase().chars().flat_map(|c| [c, '\n']).collect::<String>().trim_end().to_string();
            if let Some(f) = small((bh * 0.7 / w.weekday.chars().count().max(1) as f32 * 0.8).min(side * 0.8), 700) {
                g.wrapped(&upright, &f, rect(x + pad, y + pad, side, bh * 0.75), p.accent, p.alpha);
            }
            let line = if w.am_pm.is_empty() { w.time.clone() } else { format!("{} {}", w.time, w.am_pm) };
            if let Some((f, s)) = fitted(g, &line, &face, fallback, 500, bh * 0.16, bw - side - pad) {
                say(g, &line, &f, rect(x + side, y + bh * 0.72, bw - side - pad, bh * 0.24), p, DWRITE_TEXT_ALIGNMENT_CENTER, s);
            }
        }
        ClockStyle::Stack => {
            // Hours over minutes, the date under them.
            let row = bh * 0.4;
            for (i, part) in [&w.hours, &w.minutes].into_iter().enumerate() {
                if let Some((f, s)) = fitted(g, part, &face, fallback, weight, row * 1.05, iw) {
                    let ink = if i == 1 { Paint { ink: p.accent, ..*p } } else { *p };
                    say(g, part, &f, rect(ix, y + row * i as f32 - row * 0.06, iw, row), &ink, DWRITE_TEXT_ALIGNMENT_CENTER, s);
                }
            }
            let line = if w.am_pm.is_empty() { format!("{} {}", w.weekday_short, w.day) } else { format!("{} {} · {}", w.weekday_short, w.day, w.am_pm) };
            if let Some((f, s)) = fitted(g, &line, &theme.font_ui, "Segoe UI Variable Text", 600, bh * 0.1, iw) {
                say(g, &line, &f, rect(ix, y + row * 2.0, iw, bh - row * 2.0), p, DWRITE_TEXT_ALIGNMENT_CENTER, s);
            }
        }
        ClockStyle::Tech => {
            // Mono figures between brackets, a tick for each second of the minute.
            let line = if w.am_pm.is_empty() { format!("[ {} ]", w.time) } else { format!("[ {} {} ]", w.time, w.am_pm) };
            if let Some((f, s)) = fitted(g, &line, &face, fallback, weight, bh * 0.42, iw) {
                say(g, &line, &f, rect(ix, y + pad, iw, bh * 0.55), p, DWRITE_TEXT_ALIGNMENT_LEADING, s);
            }
            let ticks = 30;
            let (ty, tw) = (y + bh * 0.66, iw / ticks as f32);
            for i in 0..ticks {
                let long = i % 5 == 0;
                let tx = ix + tw * i as f32 + tw / 2.0;
                g.line((tx, ty), (tx, ty + if long { bh * 0.08 } else { bh * 0.04 }), p.ink, p.alpha * if long { 0.9 } else { 0.5 }, 1.0);
            }
            let line = format!("{} // {}", w.weekday.to_uppercase(), w.month_day.to_uppercase());
            if let Some((f, s)) = fitted(g, &line, &theme.font_mono, "Cascadia Mono", 500, bh * 0.12, iw) {
                say(g, &line, &f, rect(ix, y + bh * 0.76, iw, bh * 0.2), &Paint { ink: p.accent, ..*p }, DWRITE_TEXT_ALIGNMENT_TRAILING, s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_and_twenty_four_hours() {
        let t = Local { year: 2026, month: 12, day: 16, weekday: 3, hour: 21, minute: 7, second: 4, ms: 0 };
        let a = words(&t, true, false);
        assert_eq!((a.time.as_str(), a.am_pm.as_str()), ("21:07", ""));
        let b = words(&t, false, true);
        assert_eq!((b.time.as_str(), b.hours.as_str(), b.seconds.as_deref()), ("9:07:04", "9", Some("04")));
        assert!(!b.am_pm.is_empty(), "a 12-hour clock says AM or PM in the locale's words");
        let midnight = words(&Local { hour: 0, ..t }, false, false);
        assert_eq!(midnight.time, "12:07");
        assert_eq!(words(&Local { hour: 0, ..t }, true, false).time, "00:07");
    }

    #[test]
    fn seconds_widen_the_wide_styles_only() {
        for s in ClockStyle::ALL {
            let (a, b) = (natural(s, false), natural(s, true));
            assert_eq!(a.1, b.1);
            assert!(b.0 >= a.0);
        }
        assert_eq!(natural(ClockStyle::Stack, true), natural(ClockStyle::Stack, false));
    }
}
