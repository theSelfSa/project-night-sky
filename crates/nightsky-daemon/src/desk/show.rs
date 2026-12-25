//! What each kind of widget shows: its words, lines and small drawings,
//! from what's known at one moment. Only what it says is decided here; how
//! it's set is [`super::pen`]'s, what it stands on [`super::skin`]'s.

use std::time::{Duration, Instant};

use nightsky_widgets::kinds::Kind;
use nightsky_widgets::options::{DateAs, Look};
use nightsky_widgets::time::{civil_from_days, day_of_year, days_from_civil, days_in, in_words, lit, moon, moon_name, weekday};
use nightsky_win::locale::{self, Local};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use super::feed::{Feed, Meet, Playing, Sky};
use super::pc::Pc;
use super::pen::{Grid, Hit, Node, Role, arc, column, drawing, large, left, row, words};
use super::sky::Forecast;
use crate::island::spectrum::BANDS;

/// Everything widgets may show, at one moment.
pub struct Facts<'a> {
    pub local: Local,
    /// Seconds since 1970.
    pub unix: i64,
    pub instant: Instant,
    /// What Windows says: a 24-hour clock, weeks from Monday.
    pub h24: bool,
    pub monday: bool,
    pub feed: &'a Feed,
    pub pc: &'a Pc,
    pub levels: [f32; BANDS],
    /// The cover, made for the renderer drawn on.
    pub art: Option<&'a ID2D1Bitmap1>,
    pub lyrics_offset: f64,
    /// A calendar link is set.
    pub calendar_set: bool,
    /// The privacy curtain is drawn: nothing of one's own is told.
    pub private: bool,
    /// Battery saver: no seconds.
    pub saver: bool,
}

/// Titles and names are cut short at this many ems.
const LONG: f32 = 17.0;
/// A forecast this old is told from a fresh one.
const STALE: Duration = Duration::from_secs(3 * 3600);
/// Notes go on to the next line at this many.
const WIDE: f32 = 21.0;

impl Facts<'_> {
    fn h24(&self, look: &Look) -> bool {
        look.h12.map_or(self.h24, |h12| !h12)
    }

    /// The hour's figures, the minutes', and what comes after them.
    fn clock(&self, t: &Local, look: &Look) -> (String, String, String) {
        let h24 = self.h24(look);
        let h = locale::shown_hour(t.hour, h24);
        (if h24 { format!("{h:02}") } else { h.to_string() }, format!("{:02}", t.minute), if h24 { String::new() } else { locale::am_pm(t) })
    }

    /// A time of the day in words: "21:41", "9:41 PM".
    fn at(&self, t: &Local, look: &Look) -> String {
        let (h, m, half) = self.clock(t, look);
        if half.is_empty() { format!("{h}:{m}") } else { format!("{h}:{m} {half}") }
    }

    fn minutes(&self, minutes: u16, look: &Look) -> String {
        self.at(&Local { hour: minutes / 60 % 24, minute: minutes % 60, ..self.local }, look)
    }

    /// Days from now as a date.
    fn day(&self, on: i64) -> Local {
        let (year, month, day) = civil_from_days(days_from_civil(self.local.year, self.local.month, self.local.day) + on);
        Local { year, month, day, weekday: weekday(year, month, day), ..self.local }
    }

    fn date(&self, look: &Look) -> String {
        let t = &self.local;
        match look.date {
            DateAs::Full => format!("{}, {}", locale::weekday(t, false), locale::month_day(t)),
            DateAs::Month => locale::month_day(t),
            DateAs::Short => format!("{} {} {}", locale::weekday(t, true), t.day, locale::month(t, true)),
            DateAs::Numbers => locale::in_figures(t),
        }
    }

    /// How far into the week today is, and the week's days by letter.
    fn week(&self, look: &Look) -> (i64, Vec<String>) {
        let monday = look.monday.unwrap_or(self.monday);
        let today = i64::from((self.local.weekday + if monday { 6 } else { 0 }) % 7);
        (today, (0..7).map(|i| locale::weekday(&self.day(i - today), true).chars().take(1).collect::<String>().to_uppercase()).collect())
    }

    fn sky(&self) -> Option<&Forecast> {
        self.feed.sky.shown().map(|(f, _)| f)
    }

    fn playing(&self) -> Option<&Playing> {
        self.feed.playing.as_ref().filter(|_| !self.private)
    }

    /// Meetings not over yet, the next first.
    fn ahead(&self) -> Vec<&Meet> {
        let mut m: Vec<&Meet> = self.feed.meetings.iter().filter(|m| m.end > self.unix && !self.private).collect();
        m.sort_by_key(|m| m.start);
        m
    }

    fn unix_day(&self, unix: i64) -> Option<(Local, bool)> {
        locale::from_unix(unix).map(|l| (l, (l.year, l.month, l.day) == (self.local.year, self.local.month, self.local.day)))
    }

    /// The lines before, at and after what's sung now.
    fn sung(&self) -> Option<[String; 3]> {
        let p = self.playing()?;
        let l = self.feed.lyrics.as_ref().filter(|l| l.of(&p.title, &p.artist))?;
        let at = p.position_at(self.instant)? - self.lyrics_offset;
        let said: Vec<_> = l.lines.iter().filter(|l| !l.text.is_empty()).collect();
        if said.is_empty() {
            return None;
        }
        let i = said.iter().rposition(|l| l.at <= at);
        let line = |i: Option<usize>| i.and_then(|i| said.get(i)).map(|l| l.text.clone()).unwrap_or_default();
        Some([line(i.and_then(|i| i.checked_sub(1))), line(i), line(Some(i.map_or(0, |i| i + 1)))])
    }
}

/// Degrees as they're shown.
fn degrees(c: i32, look: &Look) -> String {
    format!("{}°", if look.fahrenheit { (c as f32 * 1.8 + 32.0).round() as i32 } else { c })
}

/// What a kind shows, or a word about why it can't.
pub fn content<'a>(kind: &'static Kind, look: &'a Look, f: &'a Facts) -> Node<'a> {
    let t = &f.local;
    let (h, m, half) = f.clock(t, look);
    let time = if look.seconds && !f.saver { format!("{h}:{m}:{:02}", t.second) } else { format!("{h}:{m}") };
    // AM or PM after large figures, small.
    let big = |size: f32, line: f32| {
        let figures = large(time.clone(), size, line);
        if half.is_empty() { figures } else { row(size * 0.08, vec![figures, large(half.clone(), size * 0.32, 1.0)]) }
    };
    match kind.id {
        "clock/plain" => big(6.6, 0.84),
        "clock/date" => column(0.35, vec![big(5.6, 0.9), words(f.date(look), 1.2)]),
        "clock/stacked" => column(0.0, vec![large(h, 7.0, 0.82), large(m, 7.0, 0.82).hot()]),
        "clock/day" => column(0.0, vec![large(locale::weekday(t, false), 4.6, 1.05), words(format!("{}, {}", locale::month_day(t), f.at(t, look)), 1.2)]),
        "clock/words" => {
            let (a, b) = in_words(t.hour, t.minute);
            large(format!("{a}\n{b}"), 3.6, 1.0)
        }
        "clock/hands" => hands(t),
        "clock/outline" => {
            let figures = large(time, 7.0, 0.88).hollow();
            if half.is_empty() { figures } else { row(0.5, vec![figures, large(half, 2.2, 1.0).hollow()]) }
        }
        "clock/line" => column(0.45, vec![big(4.0, 1.0), Node::Bar(16.0, f32::from(t.hour * 60 + t.minute) / 1440.0)]),
        "date/today" => row(0.8, vec![large(t.day.to_string(), 5.4, 0.86).hot(), left(0.1, vec![words(locale::weekday(t, false), 1.3).strong(), words(locale::month(t, false), 1.3).soft()])]),
        "date/week" => week(look, f),
        "date/month" => month(look, f),
        "date/year" => year(t),
        "weather/now" | "weather/hours" | "weather/days" | "weather/sun" | "weather/sentence" => match f.sky() {
            Some(sky) => {
                let node = weather(kind.id, look, f, sky);
                // An old forecast says how old it is.
                match f.feed.sky.shown().map(|(_, at)| f.instant.saturating_duration_since(at)).filter(|d| *d >= STALE) {
                    Some(d) => column(0.35, vec![node, words(format!("From {} h ago", d.as_secs() / 3600), 0.85).soft()]),
                    None => node,
                }
            }
            None => match f.feed.sky {
                Sky::Unknown => says("Looking up the weather", ""),
                _ => says("The weather can't be reached", "It's tried again in a few minutes"),
            },
        },
        "music/words" if f.playing().is_some() => match f.sung() {
            Some([a, b, c]) => {
                let quiet = |s: String| words(if s.is_empty() { " ".into() } else { s }, 1.25).soft().cut(LONG * 1.25);
                column(0.45, vec![quiet(a), words(if b.is_empty() { "…".into() } else { b }, 1.55).strong().hot().cut(LONG * 1.25), quiet(c)])
            }
            None => says("No words for this song", f.playing().map_or("", |p| p.title.as_str())),
        },
        "music/title" | "music/cover" | "music/buttons" | "music/words" => music(kind.id, f),
        "sound/bars" | "sound/line" | "sound/mirror" | "sound/dots" | "sound/ring" => sound(kind.id, look, f.levels),
        "day/next" => next(look, f),
        "day/today" => today(look, f),
        "day/todo" if f.private => says("To do", "Hidden"),
        "day/todo" if look.list.is_empty() => says("Nothing to do", "Write your list under Content"),
        "day/todo" => left(0.45, look.list.iter().enumerate().map(|(i, (text, done))| {
            let line = words(text.clone(), 1.0).cut(LONG).struck(*done);
            row(0.6, vec![tick(*done), if *done { line.soft() } else { line }]).does(Hit::Tick(i))
        }).collect()),
        "day/countdown" => countdown(look, f),
        "day/note" if f.private => says("Note", "Hidden"),
        "day/note" => large(blank(&look.note), 1.5, 1.3).wrap(WIDE),
        "pc/rings" => row(1.4, parts(look, f.pc).into_iter().map(|(n, v)| column(0.35, vec![ring(v), words(n, 0.85).soft()])).map(centred).collect()),
        "pc/lines" => bars(parts(look, f.pc), 9.0),
        "pc/network" => network(f.pc),
        "pc/battery" => battery(f.pc),
        "pc/devices" if f.pc.devices.is_empty() => says("No devices with a battery", "They show here once they're connected"),
        "pc/devices" => bars(f.pc.devices.iter().take(6).map(|(n, v)| (n.clone(), Some(f32::from(*v)))).collect(), 7.0),
        "more/clocks" => {
            let one = |city: &String| {
                let there = nightsky_win::zones::time_in(city, f.unix);
                centred(column(0.0, vec![large(there.map_or("–".into(), |t| f.at(&t, look)), 1.7, 1.2), words(city.clone(), 1.0).soft().cut(8.0)]))
            };
            row(1.6, look.cities.iter().filter(|c| !c.is_empty()).map(one).collect())
        }
        "more/moon" => {
            // By the minute, as it's drawn: again within one, it's the same.
            let phase = moon((f.unix / 60 * 60) as f64 / 86_400.0);
            row(1.0, vec![moon_drawing(phase), left(0.0, vec![words(moon_name(phase), 1.0), words(format!("{} % lit", (lit(phase) * 100.0).round()), 1.0).soft()])])
        }
        "more/words" => large(blank(&look.words), 2.6, 1.05).wrap(WIDE * 1.3),
        // The panel itself.
        _ => Node::Space(look.width / nightsky_widgets::EM, look.height / nightsky_widgets::EM),
    }
}

/// Something to see where nothing was written.
fn blank(s: &str) -> &str {
    if s.trim().is_empty() { "…" } else { s }
}

fn says<'a>(head: &str, more: &str) -> Node<'a> {
    let mut of = vec![words(head, 1.2).cut(LONG * 1.2)];
    if !more.is_empty() {
        of.push(words(more, 0.95).soft().cut(LONG * 1.2));
    }
    column(0.1, of)
}

fn centred(n: Node) -> Node {
    match n {
        Node::Column(gap, _, of) => Node::Column(gap, Some(nightsky_widgets::options::Align::Centre), of),
        n => n,
    }
}

fn hands<'a>(t: &Local) -> Node<'a> {
    let (m, h) = (f32::from(t.minute), f32::from(t.hour % 12) + f32::from(t.minute) / 60.0);
    drawing(9.0, 9.0, (200.0, 200.0), move |p| {
        let at = |turn: f32, r: f32| {
            let (s, c) = (turn * std::f32::consts::TAU).sin_cos();
            (100.0 + r * s, 100.0 - r * c)
        };
        for i in 0..12 {
            let long = i % 3 == 0;
            let turn = i as f32 / 12.0;
            p.stroke(&[at(turn, if long { 94.0 } else { 90.0 }), at(turn, if long { 76.0 } else { 83.0 })], false, 2.0, Role::Ink, if long { 1.0 } else { 0.7 });
        }
        p.stroke(&[(100.0, 100.0), at(h / 12.0, 48.0)], false, 7.0, Role::Ink, 1.0);
        p.stroke(&[(100.0, 100.0), at(m / 60.0, 74.0)], false, 4.0, Role::Hot, 1.0);
        p.dot(100.0, 100.0, 6.0, Role::Ink, 1.0);
    })
}

fn week<'a>(look: &Look, f: &Facts) -> Node<'a> {
    let (today, letters) = f.week(look);
    let letter = |(i, l): (usize, String)| if i as i64 == today { words(l, 1.0).strong().hot() } else { words(l, 1.0).soft() };
    let day = |i: i64| {
        let n = words(f.day(i - today).day.to_string(), 1.0);
        if i == today { n.strong().hot() } else { n }
    };
    let cells = letters.into_iter().enumerate().map(letter).chain((0..7).map(day)).collect();
    Node::Grid(Grid { columns: vec![Some(2.2); 7], gap: (0.0, 0.2), centred: true, cells })
}

fn month<'a>(look: &Look, f: &Facts) -> Node<'a> {
    let t = &f.local;
    let (today, letters) = f.week(look);
    // How far into its week the first of the month is.
    let first = (today - i64::from(t.day - 1)).rem_euclid(7) as usize;
    let mut cells: Vec<Node> = letters.into_iter().map(|l| words(l, 1.0).soft()).collect();
    cells.extend((0..first).map(|_| Node::Space(0.0, 1.2)));
    let busy: Vec<u16> = if f.private { Vec::new() } else { f.feed.meetings.iter().filter_map(|m| locale::from_unix(m.start)).filter(|l| (l.year, l.month) == (t.year, t.month)).map(|l| l.day).collect() };
    cells.extend((1..=days_in(t.year, t.month)).map(|d| {
        let n = words(d.to_string(), 1.0);
        let n = match d.cmp(&t.day) {
            std::cmp::Ordering::Equal => n.strong().hot(),
            std::cmp::Ordering::Less => n.soft(),
            _ => n,
        };
        // A day with something on it has a dot under it.
        if busy.contains(&d) && d >= t.day { centred(column(-0.12, vec![n, drawing(0.25, 0.25, (8.0, 8.0), |p| p.dot(4.0, 4.0, 3.2, Role::Hot, 1.0))])) } else { n }
    }));
    left(0.5, vec![words(format!("{} {}", locale::month(t, false), t.year), 1.3).strong(), Node::Grid(Grid { columns: vec![Some(1.9); 7], gap: (0.0, 0.3), centred: true, cells })])
}

fn year<'a>(t: &Local) -> Node<'a> {
    let (n, all) = day_of_year(t.year, t.month, t.day);
    let dots = drawing(16.0, 2.18, (530.0, 72.0), move |p| {
        for i in 0..all {
            let (x, y) = (f32::from(i / 7) * 10.0 + 5.0, f32::from(i % 7) * 10.0 + 6.0);
            if i + 1 == n {
                p.dot(x, y, 5.0, Role::Hot, 1.0);
            } else {
                p.dot(x, y, 3.0, Role::Ink, if i < n { 1.0 } else { 0.3 });
            }
        }
    });
    column(0.5, vec![dots, words(format!("Day {n} of {all}"), 1.0).soft()])
}

/// Whether the sun is up at `minutes` past midnight.
fn light(sky: &Forecast, minutes: u16) -> bool {
    match (sky.sunrise, sky.sunset) {
        (Some(rise), Some(set)) => (rise..set).contains(&minutes),
        _ => (6 * 60..19 * 60).contains(&minutes),
    }
}

/// A drawing of the weather, `size` ems; the moon for a clear night.
fn icon<'a>(name: &'static str, day: bool, size: f32) -> Node<'a> {
    const CLOUD: &str = "M12 25h17a7 7 0 0 0 1-14 10 10 0 0 0-19-1 7.6 7.6 0 0 0 1 15z";
    let below: &[&str] = match name {
        "sun" if !day => &["M31 25A13 13 0 1 1 18 9a10 10 0 0 0 13 16z"],
        "sun" => &["M20 13A7 7 0 1 1 20 27A7 7 0 1 1 20 13z", "M20 4v4", "M20 32v4", "M4 20h4", "M32 20h4", "M8.7 8.7l2.8 2.8", "M28.5 28.5l2.8 2.8", "M31.3 8.7l-2.8 2.8", "M11.5 28.5l-2.8 2.8"],
        "cloud" => &["M12 30h17a7 7 0 0 0 1-14 10 10 0 0 0-19-1 7.6 7.6 0 0 0 1 15z"],
        "snow" => &[CLOUD, "M13 31v0.1", "M21 31v0.1", "M29 31v0.1", "M17 36v0.1", "M25 36v0.1"],
        "storm" => &[CLOUD, "M21 25l-4 6h6l-4 6"],
        "fog" => &[CLOUD, "M9 31h22", "M13 36h14"],
        _ => &[CLOUD, "M14 30l-2 5", "M21 30l-2 5", "M28 30l-2 5"],
    };
    drawing(size, size, (40.0, 40.0), move |p| {
        for d in below {
            for (line, closed) in svg(d) {
                p.stroke(&line, closed, if *d == "M13 31v0.1" || d.ends_with("v0.1") { 3.0 } else { 2.0 }, Role::Ink, 1.0);
            }
        }
    })
}

/// The weather in a word, for a sentence: "clear", "raining".
fn plainly(icon: &str, day: bool) -> &'static str {
    match icon {
        "sun" if day => "sunny",
        "sun" => "clear",
        "cloud" => "cloudy",
        "storm" => "stormy",
        "snow" => "snowing",
        "fog" => "foggy",
        _ => "raining",
    }
}

fn weather<'a>(id: &str, look: &'a Look, f: &'a Facts, sky: &'a Forecast) -> Node<'a> {
    let now = f.local.hour * 60 + f.local.minute;
    let day = light(sky, now);
    match id {
        "weather/now" => {
            let more = match (sky.high, sky.low) {
                (Some(h), Some(_)) if now < 14 * 60 => format!("Up to {}", degrees(h, look)),
                (_, Some(l)) => format!("{} tonight", degrees(l, look)),
                _ => format!("Feels like {}", degrees(sky.feels_c, look)),
            };
            row(0.9, vec![icon(sky.icon, day, 3.0), large(degrees(sky.temp_c, look), 3.6, 0.95), left(0.0, vec![words(sky.text.clone(), 1.0).cut(9.0), words(more, 1.0).soft()])])
        }
        "weather/hours" => {
            let hours = &sky.hours;
            if hours.len() < 2 {
                return says("No hours to show", "");
            }
            let each = 2.4;
            let (lo, hi) = hours.iter().fold((i32::MAX, i32::MIN), |(a, b), h| (a.min(h.temp_c), b.max(h.temp_c)));
            let span = (hi - lo).max(4) as f32;
            let n = hours.len() as f32;
            let line = drawing(each * n, 3.0, (each * n * 24.0, 72.0), move |p| {
                let points: Vec<(f32, f32)> = hours.iter().enumerate().map(|(i, h)| ((i as f32 + 0.5) * each * 24.0, 66.0 - (h.temp_c - lo) as f32 / span * 58.0)).collect();
                p.stroke(&points, false, 3.0, Role::Hot, 1.0);
            });
            let hour = |h: u8| {
                let t = Local { hour: u16::from(h), minute: 0, ..f.local };
                let (hh, _, half) = f.clock(&t, look);
                words(if half.is_empty() { hh } else { format!("{hh} {half}") }, 0.75).soft()
            };
            let cells = hours.iter().map(|h| words(degrees(h.temp_c, look), 1.0)).chain(hours.iter().map(|h| hour(h.hour))).collect();
            left(0.25, vec![line, Node::Grid(Grid { columns: vec![Some(each); hours.len()], gap: (0.0, 0.0), centred: true, cells })])
        }
        "weather/days" => {
            let name = |i: usize| if i == 0 { "Today".to_string() } else { locale::weekday(&f.day(i as i64), true) };
            row(1.7, sky.days.iter().enumerate().map(|(i, d)| centred(column(0.3, vec![words(name(i), 1.0).soft(), icon(d.icon, true, 1.9), row(0.4, vec![words(degrees(d.high, look), 1.0), words(degrees(d.low, look), 1.0).soft()])]))).collect())
        }
        "weather/sun" => {
            let (Some(rise), Some(set)) = (sky.sunrise, sky.sunset) else { return says("No sunrise or sunset today", "") };
            let k = (f32::from(now) - f32::from(rise)) / f32::from(set.saturating_sub(rise).max(1));
            let up = (0.0..=1.0).contains(&k);
            let path = move |a: f32| (20.0 + a * 280.0, 96.0 - (a * std::f32::consts::PI).sin() * 80.0);
            let sun = drawing(13.3, 4.33, (320.0, 104.0), move |p| {
                p.stroke(&(0..=40).map(|i| path(i as f32 / 40.0)).collect::<Vec<_>>(), false, 2.0, Role::Ink, 0.5);
                p.stroke(&[(1.0, 96.0), (319.0, 96.0)], false, 2.0, Role::Faint, 1.0);
                let (x, y) = path(k.clamp(0.0, 1.0));
                if up { p.dot(x, y, 9.0, Role::Hot, 1.0) } else { p.ring(x, y, 7.0, 2.0, Role::Ink, 0.7) }
            });
            let (a, b) = (words(f.minutes(rise, look), 1.0), words(f.minutes(set, look), 1.0));
            left(0.2, vec![sun, Node::Grid(Grid { columns: vec![Some(3.9), Some(5.5), Some(3.9)], gap: (0.0, 0.0), centred: true, cells: vec![a, words("sunrise, sunset", 0.85).soft(), b] })])
        }
        _ => large(sentence(look, f, sky, day), 1.9, 1.2),
    }
}

/// The weather as one would say it.
fn sentence(look: &Look, f: &Facts, sky: &Forecast, day: bool) -> String {
    let now = format!("{} and {}", degrees(sky.temp_c, look), plainly(sky.icon, day));
    let then = |icon: &str| match icon {
        "sun" => "Clear after that.",
        "cloud" => "Cloudy after that.",
        "storm" => "Storms after that.",
        "snow" => "Snow after that.",
        "fog" => "Fog after that.",
        _ => "Rain after that.",
    };
    // What the next half day brings.
    match sky.hours.iter().take(4).find(|h| h.icon != sky.icon) {
        Some(h) => {
            let at = Local { hour: u16::from(h.hour), minute: 0, ..f.local };
            let (hh, _, half) = f.clock(&at, look);
            let at = if half.is_empty() { format!("{hh}:00") } else { format!("{hh} {half}") };
            format!("{now} until {at}.\n{}", then(h.icon))
        }
        None => match sky.low {
            Some(low) if sky.temp_c - low >= 5 => format!("{now} for now.\nDown to {} later.", degrees(low, look)),
            _ => format!("{now} for now.\nIt feels like {}.", degrees(sky.feels_c, look)),
        },
    }
}

fn music<'a>(id: &str, f: &'a Facts) -> Node<'a> {
    let p = f.playing();
    let title = p.map_or(if f.private { "Music" } else { "Nothing playing" }, |p| p.title.as_str());
    let by = p.map_or("", |p| if p.artist.is_empty() { p.app.as_str() } else { p.artist.as_str() });
    let named = |size: f32| {
        let mut of = vec![words(title, size).strong().cut(LONG)];
        if !by.is_empty() {
            of.push(words(by, 1.0).soft().cut(LONG));
        }
        of
    };
    let cover = |s: f32| drawing(s, s, (80.0, 80.0), move |p| p.cover(f.art.filter(|_| !f.private), 80.0, 9.0));
    match id {
        "music/cover" => row(1.0, vec![cover(4.6), left(0.0, named(1.3))]),
        "music/buttons" => {
            let button = |size: f32, d: &'static [&'static str]| {
                drawing(size, size, (24.0, 24.0), move |p| {
                    for d in d {
                        for (line, _) in svg(d) {
                            p.fill(&line, Role::Ink, 1.0);
                        }
                    }
                })
            };
            let on = p.is_some_and(|p| p.playing);
            let play: &'static [&'static str] = if on { &["M6 4h4v16H6z", "M14 4h4v16h-4z"] } else { &["M7 4v16l13-8z"] };
            let buttons = row(0.8, vec![
                button(1.5, &["M19 5v14L9 12z", "M5 5h2.5v14H5z"]).does(Hit::Previous),
                button(1.9, play).does(Hit::Play),
                button(1.5, &["M5 5v14l10-7z", "M16.5 5H19v14h-2.5z"]).does(Hit::Next),
            ]);
            let mut of = named(1.3);
            of.push(Node::Space(0.0, 0.3));
            of.push(buttons);
            row(1.0, vec![cover(6.0), left(0.0, of)])
        }
        _ => {
            let mut of = vec![large(title, 2.0, 1.15).cut(LONG)];
            if !by.is_empty() {
                of.push(words(by, 1.0).soft().cut(LONG));
            }
            if let Some((at, long)) = p.and_then(|p| Some((p.position_at(f.instant)?, p.duration.filter(|d| *d > 0.0)?))) {
                of.push(Node::Space(0.0, 0.6));
                of.push(Node::Bar(14.0, (at / long) as f32));
            }
            column(0.0, of)
        }
    }
}

/// The levels as `n` values, one flowing into the next.
fn spread(levels: &[f32; BANDS], n: usize, gain: f32) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let at = i as f32 / n.max(2) as f32 * (BANDS - 1) as f32;
            let (a, k) = (at as usize, at.fract());
            ((levels[a] * (1.0 - k) + levels[(a + 1).min(BANDS - 1)] * k) * gain).clamp(0.0, 1.0)
        })
        .collect()
}

fn sound<'a>(id: &str, look: &Look, levels: [f32; BANDS]) -> Node<'a> {
    let (n, gain) = (look.detail, look.lively);
    let count = move |c: f32| (c * n).round().max(3.0) as usize;
    match id {
        "sound/bars" => drawing(16.0, 4.2, (410.0, 108.0), move |p| {
            let c = count(32.0);
            let s = 416.0 / c as f32;
            for (i, v) in spread(&levels, c, gain).into_iter().enumerate() {
                let h = v * 100.0;
                p.block((i as f32 * s, 104.0 - h, s * 0.54, h + 4.0), s * 0.27, if (i as f32) < c as f32 * 0.37 { Role::Hot } else { Role::Ink }, 1.0);
            }
        }),
        "sound/line" => drawing(17.0, 4.4, (410.0, 108.0), move |p| {
            let c = count(40.0);
            let v = spread(&levels, c, gain);
            let points: Vec<(f32, f32)> = v.iter().enumerate().map(|(i, v)| {
                let k = i as f32 / (c - 1) as f32;
                (k * 410.0, 54.0 + if i % 2 == 1 { 1.0 } else { -1.0 } * v * 44.0 * (k * std::f32::consts::PI).sin())
            }).collect();
            p.stroke(&smooth(&points), false, 3.0, Role::Ink, 1.0);
        }),
        "sound/mirror" => drawing(17.0, 4.4, (412.0, 108.0), move |p| {
            let c = count(36.0);
            let s = 412.0 / c as f32;
            for (i, v) in spread(&levels, c, gain).into_iter().enumerate() {
                p.block((i as f32 * s, 54.0 - v * 50.0, s * 0.4, v * 100.0 + 3.0), s * 0.2, Role::Ink, 1.0);
            }
        }),
        "sound/dots" => drawing(16.0, 4.2, (414.0, 108.0), move |p| {
            let c = count(24.0);
            let s = 414.0 / c as f32;
            for (i, v) in spread(&levels, c, gain).into_iter().enumerate() {
                for k in 0..7 {
                    p.dot(i as f32 * s + 4.0, 104.0 - k as f32 * 16.0, (s * 0.3).min(3.6), Role::Ink, if (k as f32) < v * 7.0 { 1.0 } else { 0.22 });
                }
            }
        }),
        _ => drawing(9.0, 9.0, (200.0, 200.0), move |p| {
            let c = count(30.0) * 2;
            let v = spread(&levels, c / 2 + 1, gain);
            for i in 0..c {
                // The same both ways round from the top.
                let level = v[i.min(c - i)];
                let (s, co) = (i as f32 / c as f32 * std::f32::consts::TAU).sin_cos();
                let far = 62.0 + 1.0 + level * 34.0;
                p.stroke(&[(100.0 + s * 62.0, 100.0 - co * 62.0), (100.0 + s * far, 100.0 - co * far)], false, 3.0, Role::Ink, 1.0);
            }
        }),
    }
}

/// A line through the middles of `points`, bent at each of them.
fn smooth(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mut out = vec![points[0]];
    for w in points.windows(3) {
        let (a, b) = (mid(w[0], w[1]), mid(w[1], w[2]));
        for i in 0..=6 {
            let t = i as f32 / 6.0;
            let (p, q) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t));
            out.push((p * a.0 + q * w[1].0 + t * t * b.0, p * a.1 + q * w[1].1 + t * t * b.1));
        }
    }
    out.push(points[points.len() - 1]);
    out
}

/// How long until something, as one would say it.
fn until(seconds: i64) -> String {
    let m = (seconds + 59) / 60;
    match m {
        ..=0 => "Now".into(),
        1 => "In a minute".into(),
        2..=59 => format!("In {m} minutes"),
        60..=119 => "In an hour".into(),
        _ => format!("In {} hours", m / 60),
    }
}

/// Join shows from a quarter of an hour before a meeting with a link until
/// it ends.
pub fn joinable(m: &Meet, unix: i64) -> bool {
    m.link.is_some() && m.start - 15 * 60 <= unix && unix < m.end
}

/// The meeting a widget's Join is for.
pub fn joins<'a>(f: &Facts<'a>) -> Option<&'a Meet> {
    f.feed.meetings.iter().filter(|m| m.end > f.unix && joinable(m, f.unix)).min_by_key(|m| m.start)
}

fn next<'a>(look: &'a Look, f: &'a Facts) -> Node<'a> {
    let ahead = f.ahead();
    let Some(m) = ahead.first() else { return nothing(f) };
    let when = match f.unix_day(m.start) {
        _ if m.start <= f.unix => f.unix_day(m.end).map_or("Now".into(), |(l, _)| format!("Now, until {}", f.at(&l, look))),
        Some((_, true)) => until(m.start - f.unix),
        Some((l, false)) => format!("{}, {}", locale::weekday(&l, false), f.at(&l, look)),
        None => String::new(),
    };
    let mut of = vec![words(when, 1.0).soft(), large(m.title.clone(), 2.0, 1.15).cut(LONG)];
    if joinable(m, f.unix) {
        of.push(Node::Space(0.0, 0.2));
        of.push(words("Join", 1.1).strong().hot().does(Hit::Join));
    }
    column(0.0, of)
}

fn nothing<'a>(f: &Facts) -> Node<'a> {
    match (f.private, f.calendar_set) {
        (true, _) => says("Your day", "Hidden"),
        (_, true) => says("Nothing more today", ""),
        _ => says("No calendar yet", "Add its link in Settings"),
    }
}

fn today<'a>(look: &'a Look, f: &'a Facts) -> Node<'a> {
    let mut all: Vec<(&Meet, Local)> = f.feed.meetings.iter().filter(|_| !f.private).filter_map(|m| f.unix_day(m.start).filter(|(_, today)| *today).map(|(l, _)| (m, l))).collect();
    all.sort_by_key(|(m, _)| m.start);
    if all.is_empty() {
        return nothing(f);
    }
    // What's ahead, and what was, where there's room for it.
    let next = all.iter().position(|(m, _)| m.end > f.unix).unwrap_or(all.len());
    let from = next.min(all.len().saturating_sub(look.rows));
    let mut cells = Vec::new();
    for (i, (m, l)) in all.iter().enumerate().skip(from).take(look.rows) {
        let (time, title) = (words(f.at(l, look), 1.0), words(m.title.clone(), 1.0).cut(LONG));
        let (time, title) = match i.cmp(&next) {
            std::cmp::Ordering::Less => (time.soft(), title.soft()),
            std::cmp::Ordering::Equal => (time.strong().hot(), title.strong()),
            std::cmp::Ordering::Greater => (time.soft(), title),
        };
        cells.extend([time, title]);
    }
    Node::Grid(Grid { columns: vec![None, None], gap: (1.0, 0.4), centred: false, cells })
}

fn tick<'a>(done: bool) -> Node<'a> {
    drawing(1.1, 1.1, (24.0, 24.0), move |p| {
        p.ring(12.0, 12.0, 10.5, 2.0, Role::Ink, 0.9);
        if done {
            p.stroke(&[(7.0, 12.5), (10.5, 16.0), (17.0, 8.5)], false, 3.0, Role::Hot, 1.0);
        }
    })
}

fn countdown<'a>(look: &Look, f: &Facts) -> Node<'a> {
    let t = &f.local;
    let (y, m, d) = look.day.unwrap_or((t.year + 1, 1, 1));
    let n = (days_from_civil(y, m, d) - days_from_civil(t.year, t.month, t.day)).max(0);
    let name = if f.private { "the day" } else { blank(&look.day_name) };
    row(0.9, vec![large(n.to_string(), 4.2, 0.95).hot(), left(0.0, vec![words(if n == 1 { "day to" } else { "days to" }, 1.0), words(name, 1.0).strong().cut(LONG)])])
}

fn parts(look: &Look, pc: &Pc) -> Vec<(String, Option<f32>)> {
    let value = |p: &str| match p {
        "CPU" => pc.load.map(|l| l.cpu),
        "Memory" => pc.load.map(|l| l.memory),
        _ => pc.disk,
    };
    look.parts.iter().map(|p| (p.clone(), value(p))).collect()
}

fn ring<'a>(v: Option<f32>) -> Node<'a> {
    drawing(3.9, 3.9, (80.0, 80.0), move |p| {
        p.ring(40.0, 40.0, 35.0, 5.0, Role::Faint, 0.9);
        let full = v.unwrap_or(0.0).clamp(0.0, 100.0);
        if full >= 99.9 {
            p.ring(40.0, 40.0, 35.0, 5.0, Role::Hot, 1.0);
        } else if full >= 0.5 {
            p.stroke(&arc((40.0, 40.0), (35.0, 35.0), 0.0, full * 3.6), false, 5.0, Role::Hot, 1.0);
        }
        p.label(&v.map_or("–".into(), |v| format!("{}", v.round())), 40.0, 40.0, 23.0, Role::Ink);
    })
}

fn bars<'a>(of: Vec<(String, Option<f32>)>, wide: f32) -> Node<'a> {
    let cells = of.into_iter().flat_map(|(n, v)| [words(n, 1.0).soft().cut(10.0), Node::Bar(wide, v.unwrap_or(0.0) / 100.0), words(v.map_or("–".into(), |v| format!("{} %", v.round())), 1.0)]).collect();
    // The last as wide as "100 %", so nothing moves as it fills.
    Node::Grid(Grid { columns: vec![None, None, Some(2.6)], gap: (0.9, 0.4), centred: false, cells })
}

/// A speed as one would say it: "24 Mb/s".
fn speed(bytes: f64) -> String {
    let bits = bytes * 8.0;
    match bits {
        b if b >= 9.95e8 => format!("{:.1} Gb/s", b / 1e9),
        b if b >= 9.95e6 => format!("{:.0} Mb/s", b / 1e6),
        b if b >= 9.95e4 => format!("{:.1} Mb/s", b / 1e6),
        b => format!("{:.0} Kb/s", b / 1e3),
    }
}

fn network<'a>(pc: &'a Pc) -> Node<'a> {
    let line = drawing(15.0, 2.9, (360.0, 70.0), move |p| {
        // Against the most of late, but a trickle is a trickle.
        let most = pc.down.iter().copied().fold(125_000.0, f32::max);
        let from = super::pc::KEPT - pc.down.len().min(super::pc::KEPT);
        let mut points: Vec<(f32, f32)> = pc.down.iter().enumerate().map(|(i, v)| ((from + i) as f32 * 8.0, 66.0 - v / most * 60.0)).collect();
        if points.len() < 2 {
            points = vec![(0.0, 66.0), (360.0, 66.0)];
        }
        p.stroke(&points, false, 3.0, Role::Hot, 1.0);
    });
    let (down, up) = pc.load.map_or((0.0, 0.0), |l| (l.down, l.up));
    left(0.4, vec![line, row(0.6, vec![words(format!("{} down", speed(down)), 1.0), words(format!("{} up", speed(up)), 1.0).soft()])])
}

fn battery<'a>(pc: &Pc) -> Node<'a> {
    let Some(b) = pc.power else { return says("No battery", "This PC runs on power") };
    let long = |s: u64| match (s / 3600, s % 3600 / 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    };
    let more = match (b.on_charger, b.charging, b.left) {
        (true, true, Some(s)) => format!("Full in {}", long(s)),
        (true, true, None) => "Charging".into(),
        (true, false, _) => "Plugged in".into(),
        (false, _, Some(s)) => format!("{} left", long(s)),
        (false, _, None) => "On battery".into(),
    };
    column(0.35, vec![large(format!("{} %", b.percent), 3.0, 1.0), Node::Bar(9.0, f32::from(b.percent) / 100.0), words(more, 1.0).soft()])
}

fn moon_drawing<'a>(phase: f32) -> Node<'a> {
    drawing(4.0, 4.0, (80.0, 80.0), move |p| {
        p.ring(40.0, 40.0, 36.0, 2.0, Role::Ink, 0.4);
        let k = (phase * std::f32::consts::TAU).cos();
        let waxing = phase < 0.5;
        // The lit edge, then back along the line between light and dark.
        let mut shape = arc((40.0, 40.0), (36.0, 36.0), 0.0, if waxing { 180.0 } else { -180.0 });
        let bulge = 36.0 * k * if waxing { 1.0 } else { -1.0 };
        shape.extend((0..=45).map(|i| {
            let a = (180.0 - i as f32 * 4.0).to_radians();
            (40.0 + bulge * a.sin(), 40.0 - 36.0 * a.cos())
        }));
        if lit(phase) > 0.01 {
            p.fill(&shape, Role::Ink, 1.0);
        }
    })
}

/// How soon a widget's own time moves on, besides the clock's minute: the
/// next line sung, a song's line moving a step.
pub fn moves_in(kind: &'static Kind, f: &Facts) -> Option<Duration> {
    let p = f.playing().filter(|p| p.playing)?;
    let at = p.position_at(f.instant)?;
    let s = match kind.id {
        "music/words" => f.feed.lyrics.as_ref().filter(|l| l.of(&p.title, &p.artist))?.next_change(at, f.lyrics_offset)?,
        // As far as one sees it move: a hundredth of the song at a time.
        "music/title" => p.duration.filter(|d| *d > 0.0)? / 100.0,
        _ => return None,
    };
    Some(Duration::from_secs_f64(s.clamp(0.1, 3600.0)))
}

/// A path as SVG writes it (M L H V A Z and small letters), in straight
/// pieces: each line, and whether it closes.
fn svg(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut out: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    for c in d.chars() {
        match c {
            c if c.is_ascii_alphabetic() => words.push(c.into()),
            '-' => words.push("-".into()),
            '0'..='9' | '.' => match words.last_mut() {
                Some(w) if w.ends_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-') => w.push(c),
                _ => words.push(c.into()),
            },
            _ => words.push(String::new()),
        }
    }
    let mut it = words.into_iter().filter(|w| !w.is_empty()).peekable();
    let (mut x, mut y, mut op) = (0.0f32, 0.0f32, 'M');
    while let Some(w) = it.peek() {
        if let Some(c) = w.chars().next().filter(char::is_ascii_alphabetic) {
            op = c;
            it.next();
            if c == 'z' || c == 'Z' {
                if let Some(l) = out.last_mut() {
                    l.1 = true;
                }
                continue;
            }
        }
        let mut n = || it.next().and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
        let (ox, oy) = if op.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        match op.to_ascii_uppercase() {
            'M' => {
                (x, y) = (ox + n(), oy + n());
                out.push((vec![(x, y)], false));
                op = if op == 'm' { 'l' } else { 'L' };
                continue;
            }
            'H' => x = ox + n(),
            'V' => y = oy + n(),
            'A' => {
                let (r, _, _, large, sweep) = (n(), n(), n(), n() > 0.5, n() > 0.5);
                let to = (ox + n(), oy + n());
                if let Some(l) = out.last_mut() {
                    l.0.extend(bend((x, y), to, r, large, sweep));
                }
                (x, y) = to;
                continue;
            }
            _ => (x, y) = (ox + n(), oy + n()),
        }
        if let Some(l) = out.last_mut() {
            l.0.push((x, y));
        }
    }
    out
}

/// The points of a circle's arc between two points, without the first.
fn bend(a: (f32, f32), b: (f32, f32), r: f32, large: bool, sweep: bool) -> Vec<(f32, f32)> {
    let (dx, dy) = ((b.0 - a.0) / 2.0, (b.1 - a.1) / 2.0);
    let half = (dx * dx + dy * dy).sqrt().max(1e-6);
    let r = r.max(half);
    let off = (r * r - half * half).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let c = (a.0 + dx - dy / half * off, a.1 + dy + dx / half * off);
    let angle = |p: (f32, f32)| (p.1 - c.1).atan2(p.0 - c.0);
    let from = angle(a);
    let mut turn = angle(b) - from;
    if sweep && turn < 0.0 {
        turn += std::f32::consts::TAU;
    } else if !sweep && turn > 0.0 {
        turn -= std::f32::consts::TAU;
    }
    let n = (turn.abs() / 0.12).ceil().max(2.0) as usize;
    (1..=n).map(|i| (from + turn * i as f32 / n as f32).sin_cos()).map(|(s, co)| (c.0 + r * co, c.1 + r * s)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_read_as_svg_writes_them() {
        assert_eq!(svg("M7 4v16l13-8z"), [(vec![(7.0, 4.0), (7.0, 20.0), (20.0, 12.0)], true)]);
        assert_eq!(svg("M5 5h2.5v14H5z")[0].0, [(5.0, 5.0), (7.5, 5.0), (7.5, 19.0), (5.0, 19.0)]);
        let circle = &svg("M20 13A7 7 0 1 1 20 27A7 7 0 1 1 20 13z")[0].0;
        assert!(circle.iter().all(|(x, y)| ((x - 20.0).hypot(y - 20.0) - 7.0).abs() < 0.01));
        let cloud = &svg("M12 30h17a7 7 0 0 0 1-14 10 10 0 0 0-19-1 7.6 7.6 0 0 0 1 15z")[0].0;
        assert!(cloud.iter().all(|(x, y)| (3.0..38.0).contains(x) && (5.0..30.1).contains(y)), "{cloud:?}");
    }

    #[test]
    fn times_and_speeds_are_said_plainly() {
        assert_eq!([0, 60, 47 * 60, 3700, 3 * 3600].map(until), ["Now", "In a minute", "In 47 minutes", "In an hour", "In 3 hours"]);
        assert_eq!([0.0, 9_000.0, 412_000.0, 3e6, 3e8].map(speed), ["0 Kb/s", "72 Kb/s", "3.3 Mb/s", "24 Mb/s", "2.4 Gb/s"]);
    }
}
