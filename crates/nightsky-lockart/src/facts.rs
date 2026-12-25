//! What a design shows, and how it is written out.

/// A moment of local time. The caller reads it from Windows once a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub year: u16,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    /// 0 is Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub ms: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Weather {
    /// In whichever unit the user has chosen; only the degree sign is added.
    pub degrees: i32,
    /// "Clear", "Light rain". May be empty.
    pub sky: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    /// May be empty.
    pub artist: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

/// What the design shows. Anything missing is left out and the layout closes up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub now: Clock,
    pub hour24: bool,
    pub weather: Option<Weather>,
    pub song: Option<Song>,
    /// A time only ("11:00"), never a title.
    pub meeting: Option<String>,
    pub battery: Option<Battery>,
}

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const KANJI: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
const DAY_KANJI: [char; 7] = ['日', '月', '火', '水', '木', '金', '土'];

/// Facts come from another program, so a line of them is only ever this long.
const LONGEST: usize = 120;

fn tidy(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LONGEST).collect::<String>().trim().to_owned()
}

impl Facts {
    /// Whether `other` would be drawn just the same: everything but the
    /// seconds. No strings are made, so it is asked every frame.
    pub fn looks_like(&self, other: &Facts) -> bool {
        let (a, b) = (self.now, other.now);
        (a.minute, a.hour, a.day, a.month, a.weekday) == (b.minute, b.hour, b.day, b.month, b.weekday)
            && self.hour24 == other.hour24
            && self.weather == other.weather
            && self.song == other.song
            && self.meeting == other.meeting
            && self.battery == other.battery
    }

    fn shown_hour(&self) -> u8 {
        let h = self.now.hour % 24;
        if self.hour24 { h } else { (h + 11) % 12 + 1 }
    }
    /// "9" and "10" by twelve hours, "09" and "22" by twenty-four.
    pub fn hour(&self) -> String {
        if self.hour24 { self.two() } else { self.shown_hour().to_string() }
    }
    /// The hour as two digits.
    pub fn two(&self) -> String {
        format!("{:02}", self.shown_hour())
    }
    pub fn minute(&self) -> String {
        format!("{:02}", self.now.minute % 60)
    }
    pub fn time(&self) -> String {
        format!("{}:{}", self.hour(), self.minute())
    }
    pub fn day(&self) -> &'static str {
        DAYS[self.now.weekday as usize % 7]
    }
    fn month(&self) -> &'static str {
        MONTHS[(self.now.month.max(1) as usize - 1) % 12]
    }
    /// "22 December"
    pub fn date(&self) -> String {
        format!("{} {}", self.now.day, self.month())
    }
    /// "Tuesday, 22 December"
    pub fn day_date(&self) -> String {
        format!("{}, {}", self.day(), self.date())
    }
    /// "22 DEC"
    pub fn short_date(&self) -> String {
        format!("{} {}", self.now.day, self.month()[..3].to_uppercase())
    }
    /// 火曜日
    pub fn day_kanji(&self) -> String {
        format!("{}曜日", DAY_KANJI[self.now.weekday as usize % 7])
    }
    /// The time in kanji: 午前十時 and 二十四分. By twenty-four hours there's
    /// no 午前.
    pub fn time_kanji(&self) -> (String, String) {
        let h = self.now.hour % 24;
        let hour = if self.hour24 { format!("{}時", kanji(h)) } else { format!("{}{}時", if h < 12 { "午前" } else { "午後" }, kanji(h % 12)) };
        (hour, if self.now.minute == 0 { "丁度".into() } else { format!("{}分", kanji(self.now.minute % 60)) })
    }
    /// 十二月二十二日 火曜日
    pub fn date_kanji(&self) -> String {
        format!("{}月{}日 {}", kanji(self.now.month), kanji(self.now.day), self.day_kanji())
    }
    pub fn degrees(&self) -> Option<String> {
        self.weather.as_ref().map(|w| format!("{}°", w.degrees.clamp(-999, 999)))
    }
    pub fn sky(&self) -> Option<String> {
        self.weather.as_ref().map(|w| tidy(&w.sky)).filter(|s| !s.is_empty())
    }
    /// "14° Clear"
    pub fn outside(&self) -> Option<String> {
        self.degrees().map(|d| self.sky().map(|s| format!("{d} {s}")).unwrap_or(d))
    }
    /// "Title, Artist"
    pub fn playing(&self) -> Option<String> {
        let s = self.song.as_ref()?;
        let (title, artist) = (tidy(&s.title), tidy(&s.artist));
        match (title.is_empty(), artist.is_empty()) {
            (true, true) => None,
            (false, false) => Some(format!("{title}, {artist}")),
            _ => Some(title + &artist),
        }
    }
    pub fn meeting(&self) -> Option<String> {
        self.meeting.as_ref().map(|m| tidy(m)).filter(|m| !m.is_empty())
    }
    pub fn charge(&self) -> Option<String> {
        self.battery.map(|b| format!("{}%", b.percent.min(100)))
    }
}

/// 0 to 99 in kanji.
fn kanji(n: u8) -> String {
    let (tens, ones) = (n / 10 % 10, n % 10);
    if n < 10 {
        return KANJI[ones as usize].into();
    }
    let mut s = String::new();
    if tens > 1 {
        s.push(KANJI[tens as usize]);
    }
    s.push('十');
    if ones > 0 {
        s.push(KANJI[ones as usize]);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u8, minute: u8, hour24: bool) -> Facts {
        Facts { now: Clock { year: 2026, month: 12, day: 22, weekday: 2, hour, minute, second: 5, ms: 0 }, hour24, ..Default::default() }
    }

    #[test]
    fn hours_both_ways() {
        let t = |h, m, w| at(h, m, w).time();
        assert_eq!((t(0, 5, false), t(9, 0, false), t(12, 30, false), t(22, 24, false)), ("12:05".into(), "9:00".into(), "12:30".into(), "10:24".into()));
        assert_eq!((t(0, 5, true), t(9, 0, true), t(22, 24, true)), ("00:05".into(), "09:00".into(), "22:24".into()));
        assert_eq!(at(9, 0, false).two(), "09");
    }

    #[test]
    fn dates() {
        let f = at(10, 24, false);
        assert_eq!((f.day_date(), f.short_date(), f.day_kanji()), ("Tuesday, 22 December".into(), "22 DEC".into(), "火曜日".into()));
        assert_eq!(f.date_kanji(), "十二月二十二日 火曜日");
    }

    #[test]
    fn the_time_in_kanji() {
        let k = |h, m, w| at(h, m, w).time_kanji();
        assert_eq!(k(10, 24, false), ("午前十時".into(), "二十四分".into()));
        assert_eq!(k(12, 0, false), ("午後〇時".into(), "丁度".into()));
        assert_eq!(k(21, 10, true), ("二十一時".into(), "十分".into()));
    }

    #[test]
    fn what_is_missing_is_left_out() {
        let mut f = at(10, 24, false);
        assert_eq!((f.outside(), f.playing(), f.meeting(), f.charge()), (None, None, None, None));
        f.weather = Some(Weather { degrees: -4, sky: String::new() });
        f.song = Some(Song { title: "Song\n".into(), artist: String::new() });
        f.meeting = Some("  ".into());
        f.battery = Some(Battery { percent: 250, charging: false });
        assert_eq!((f.outside(), f.playing(), f.meeting(), f.charge()), (Some("-4°".into()), Some("Song".into()), None, Some("100%".into())));
        f.song = Some(Song { title: "x".repeat(5000), artist: String::new() });
        assert_eq!(f.playing().unwrap().len(), LONGEST);
    }

    #[test]
    fn hostile_clocks_do_not_panic() {
        let f = Facts { now: Clock { year: 0, month: 0, day: 255, weekday: 255, hour: 255, minute: 255, second: 255, ms: 65535 }, ..Default::default() };
        let _ = (f.time(), f.day_date(), f.short_date(), f.time_kanji(), f.date_kanji());
    }

    #[test]
    fn seconds_do_not_change_the_look() {
        let (a, mut b) = (at(10, 24, false), at(10, 24, false));
        b.now.second = 50;
        assert!(a.looks_like(&b));
        b.now.minute = 25;
        assert!(!a.looks_like(&b));
    }
}
