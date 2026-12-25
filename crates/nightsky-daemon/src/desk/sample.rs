//! Something to show where there's nothing yet: the gallery's widgets stand
//! with made-up music, weather, meetings and meters until there are real
//! ones, so each is seen as it will be.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::feed::{Feed, Meet, Playing, Sky};
use super::pc::{Pc, Power};
use super::sky::{Day, Forecast, Hour};
use crate::island::spectrum::BANDS;
use crate::lyrics::{Found, Line, Lyrics};

fn forecast() -> Forecast {
    let hour = |hour, temp_c, icon| Hour { hour, temp_c, icon };
    Forecast {
        temp_c: 19,
        feels_c: 18,
        text: "Clear".into(),
        place: "Your city".into(),
        icon: "sun",
        high: Some(28),
        low: Some(13),
        hours: vec![hour(0, 17, "sun"), hour(3, 15, "sun"), hour(6, 14, "cloud"), hour(9, 20, "cloud"), hour(12, 26, "sun"), hour(15, 28, "sun")],
        days: vec![Day { high: 28, low: 13, icon: "sun" }, Day { high: 26, low: 14, icon: "cloud" }, Day { high: 23, low: 15, icon: "rain" }],
        sunrise: Some(418),
        sunset: Some(1078),
        next_sunrise: Some(419),
    }
}

/// Sound as loud as in the middle of a song.
pub fn levels() -> [f32; BANDS] {
    std::array::from_fn(|i| 0.25 + 0.6 * (i as f32 * 0.9).sin().abs())
}

/// `feed` with something made up for whatever it lacks, at `unix`.
pub fn feed(feed: &Feed, unix: i64) -> Feed {
    let mut f = feed.clone();
    let at = Instant::now();
    if f.playing.is_none() {
        let line = |at: f64, text: &str| Line { at, text: text.into() };
        let p = Playing { title: "Late train home".into(), artist: "The Window Seats".into(), app: "Player".into(), app_id: "player".into(), playing: true, position: Some(96.0), duration: Some(240.0), read: at, art: None };
        f.lyrics = Some(Arc::new(Lyrics { artist: p.artist.clone(), title: p.title.clone(), found: Found::Synced, lines: vec![line(80.0, "Lights along the river"), line(94.0, "counting every town"), line(101.0, "we never stop to see")] }));
        f.playing = Some(p);
    }
    if f.meetings.iter().all(|m| m.end <= unix) {
        let meet = |title: &str, start: i64, end: i64, link: bool| Meet { title: title.into(), start: unix + start * 60, end: unix + end * 60, link: link.then(|| "https://meet.example/x".into()) };
        f.meetings = vec![meet("Design review", 12, 42, true), meet("Call home", 60, 90, false)];
    }
    if !matches!(f.sky, Sky::Got { .. } | Sky::Failed { last: Some(_), .. }) {
        f.sky = Sky::Got { forecast: forecast(), at };
    }
    f
}

/// The same for what this PC says of itself.
pub fn pc(pc: &Pc) -> Pc {
    let mut p = pc.clone();
    if p.load.is_none() {
        for i in 0..50 {
            let v = (f64::from(i) * 0.4).sin().abs() * 2e6 + 3e5;
            p.read(nightsky_win::stats::Load { cpu: 24.0, memory: 58.0, down: v, up: 9e4, ..Default::default() });
        }
    }
    p.disk = p.disk.or(Some(71.0));
    p.power = p.power.or(Some(Power { percent: 82, charging: false, on_charger: false, left: Some(5 * 3600 + 1200) }));
    if p.devices.is_empty() {
        p.device("Headphones", true, Some(76));
        p.device("Mouse", true, Some(41));
    }
    p
}

/// What was read just now is read a moment later.
pub const LATER: Duration = Duration::from_millis(1);
