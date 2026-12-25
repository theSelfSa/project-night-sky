//! Type to do: a verb first, as in "timer 10 tea", "desktop 2" or "volume 40".
//!
//! Each command names something the daemon already does (a quick timer,
//! the focus timer, the stopwatch, a desktop, the volume, the media keys,
//! the sound output, a power action, Settings) or that it learns when
//! Start is wired in (setting the volume to a level, a timer in seconds
//! with a name, a theme by name, a Settings page).

/// A typed command, ready to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub task: Task,
    /// Asks before it runs: restart and shut down.
    pub confirm: bool,
}

/// What a command does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// A quick timer. No length yet asks how long.
    Timer { seconds: Option<u32>, name: Option<String> },
    /// The focus timer, for this many minutes. No length yet asks how long.
    Focus { minutes: Option<u16> },
    /// Starts the stopwatch, or pauses it, or goes on.
    Stopwatch,
    Desktop(DesktopTo),
    Volume(Volume),
    /// Mutes the sound, or brings it back.
    Mute,
    /// Plays sound through the output whose name is like this one.
    Output(String),
    Media(Media),
    /// A theme by name, and dark or light; at least one of them.
    Theme { name: Option<String>, mode: Option<Mode> },
    /// Settings, at the page whose name is like this one.
    Settings(Option<String>),
    Power(Power),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopTo {
    /// Desktop N, counted from 1 as Windows shows them.
    Number(u8),
    /// The desktop whose name is like this one.
    Named(String),
    New,
    /// "desktop" alone: the desktops, to pick one.
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Volume {
    /// To this level, 0 to 100.
    Set(u8),
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    ShutDown,
}

/// The longest timer: a day, as the daemon's quick timer allows.
pub const LONGEST_SECS: u32 = 24 * 60 * 60;

/// The command the text is, or `None` when it isn't one. Words after a
/// command that it doesn't take make it not a command, so the text is
/// searched instead.
pub fn parse(text: &str) -> Option<Command> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let lower: Vec<&str> = lower.iter().map(String::as_str).collect();
    let (&verb, rest) = lower.split_first()?;
    let typed = &words[1..];
    let alone = |task: Task| rest.is_empty().then_some(task);
    let task = match verb {
        "timer" | "countdown" => {
            if rest.is_empty() {
                Task::Timer { seconds: None, name: None }
            } else {
                let (seconds, used) = duration(rest)?;
                let name = (used < typed.len()).then(|| typed[used..].join(" "));
                Task::Timer { seconds: Some(seconds), name }
            }
        }
        "focus" => {
            if rest.is_empty() {
                Task::Focus { minutes: None }
            } else {
                let (seconds, used) = duration(rest)?;
                if used < rest.len() || seconds % 60 != 0 {
                    return None;
                }
                Task::Focus { minutes: Some(u16::try_from(seconds / 60).ok()?) }
            }
        }
        "stopwatch" => alone(Task::Stopwatch)?,
        "desktop" | "desk" => Task::Desktop(match rest {
            [] => DesktopTo::List,
            ["new"] => DesktopTo::New,
            [n] if n.chars().all(|c| c.is_ascii_digit()) => DesktopTo::Number(n.parse().ok().filter(|n| (1..=99).contains(n))?),
            _ => DesktopTo::Named(typed.join(" ")),
        }),
        "volume" | "vol" => Task::Volume(match rest {
            ["up"] => Volume::Up,
            ["down"] => Volume::Down,
            [n] => Volume::Set(n.strip_suffix('%').unwrap_or(n).parse().ok().filter(|n| *n <= 100)?),
            _ => return None,
        }),
        "mute" => alone(Task::Mute)?,
        "output" if !rest.is_empty() => Task::Output(typed.join(" ")),
        "play" => alone(Task::Media(Media::Play))?,
        "pause" => alone(Task::Media(Media::Pause))?,
        "next" => alone(Task::Media(Media::Next))?,
        "previous" | "prev" => alone(Task::Media(Media::Previous))?,
        "theme" => {
            let mode = match rest.last() {
                Some(&"dark") => Some(Mode::Dark),
                Some(&"light") => Some(Mode::Light),
                _ => None,
            };
            let named = &rest[..rest.len() - usize::from(mode.is_some())];
            if named.is_empty() && mode.is_none() {
                return None;
            }
            Task::Theme { name: (!named.is_empty()).then(|| named.join(" ")), mode }
        }
        "settings" | "setting" => Task::Settings((!rest.is_empty()).then(|| typed.join(" "))),
        "lock" => alone(Task::Power(Power::Lock))?,
        "sleep" => alone(Task::Power(Power::Sleep))?,
        "restart" | "reboot" => alone(Task::Power(Power::Restart))?,
        "shutdown" => alone(Task::Power(Power::ShutDown))?,
        "shut" if rest == ["down"] => Task::Power(Power::ShutDown),
        _ => return None,
    };
    let confirm = matches!(task, Task::Power(Power::Restart | Power::ShutDown));
    Some(Command { task, confirm })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Unit {
    S,
    M,
    H,
}

impl Unit {
    fn of(word: &str) -> Option<Unit> {
        Some(match word {
            "h" | "hr" | "hrs" | "hour" | "hours" => Unit::H,
            "m" | "min" | "mins" | "minute" | "minutes" => Unit::M,
            "s" | "sec" | "secs" | "second" | "seconds" => Unit::S,
            _ => return None,
        })
    }

    fn secs(self) -> f64 {
        match self {
            Unit::H => 3600.0,
            Unit::M => 60.0,
            Unit::S => 1.0,
        }
    }

    /// The unit a bare number after this one is in: "1h30" is 1 hour 30
    /// minutes, "2m30" is 2 minutes 30 seconds.
    fn below(self) -> Option<Unit> {
        match self {
            Unit::H => Some(Unit::M),
            Unit::M => Some(Unit::S),
            Unit::S => None,
        }
    }
}

/// A word's numbers and units: "1h30m" is 1 h and 30 m, "10" is 10 and no unit.
fn pieces(word: &str) -> Option<Vec<(f64, Option<Unit>)>> {
    let mut out = Vec::new();
    let mut rest = word;
    while !rest.is_empty() {
        let n_end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
        if n_end == 0 {
            return None;
        }
        let n: f64 = rest[..n_end].parse().ok()?;
        rest = &rest[n_end..];
        let u_end = rest.find(|c: char| c.is_ascii_digit() || c == '.').unwrap_or(rest.len());
        let unit = if u_end == 0 { None } else { Some(Unit::of(&rest[..u_end])?) };
        rest = &rest[u_end..];
        out.push((n, unit));
    }
    Some(out)
}

/// A length of time at the start of these words, in seconds, with how many
/// words it took. A bare number is minutes: "10", "10m", "10 min", "90s",
/// "1h30", "1 hour 30 minutes", "2m30s", "1.5h".
fn duration(words: &[&str]) -> Option<(u32, usize)> {
    let mut found: Vec<(f64, Option<Unit>)> = Vec::new();
    let mut used = 0;
    while used < words.len() {
        let Some(mut more) = pieces(words[used]) else { break };
        // Another word only goes on after an hour: "1h 30", "1 hour 30 min".
        if let Some(&(_, last)) = found.last()
            && last != Some(Unit::H)
            && !(more.first().is_some_and(|p| p.1.is_some()) && last.is_some())
        {
            break;
        }
        let mut took = 1;
        if more.last().is_some_and(|p| p.1.is_none())
            && let Some(unit) = words.get(used + 1).and_then(|w| Unit::of(w))
        {
            more.last_mut()?.1 = Some(unit);
            took = 2;
        }
        found.extend(more);
        used += took;
    }
    if found.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let mut above: Option<Unit> = None;
    for (n, unit) in found {
        let unit = match (unit, above) {
            (Some(u), _) => u,
            (None, None) => Unit::M,
            (None, Some(a)) => a.below()?,
        };
        // Units go down: hours, then minutes, then seconds.
        if above.is_some_and(|a| unit >= a) {
            return None;
        }
        above = Some(unit);
        total += n * unit.secs();
    }
    if total.fract() != 0.0 || total < 1.0 || total > f64::from(LONGEST_SECS) {
        return None;
    }
    Some((total as u32, used))
}

/// A length of time as words: "10 minute", or "10 minutes" when `plural`.
fn spoken(secs: u32, plural: bool) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    let mut parts = Vec::new();
    let mut part = |n: u32, unit: &str| {
        if n > 0 {
            parts.push(format!("{n} {unit}{}", if plural && n != 1 { "s" } else { "" }));
        }
    };
    if secs < 120 && s != 0 {
        // Under two minutes, seconds read better: "90 second".
        part(secs, "second");
    } else {
        part(h, "hour");
        part(m, "minute");
        part(s, "second");
    }
    parts.join(" ")
}

/// "a" or "an" before a number said aloud: an 8, an 11, an 18, an 80.
fn article(words: &str) -> &'static str {
    let n: String = words.chars().take_while(char::is_ascii_digit).collect();
    if n.starts_with('8') || n == "11" || n == "18" { "an" } else { "a" }
}

impl Command {
    /// The line Start shows for it, e.g. "Start a 10 minute timer: tea".
    pub fn title(&self) -> String {
        match &self.task {
            Task::Timer { seconds: None, .. } => "Start a timer: how long?".into(),
            Task::Timer { seconds: Some(s), name } => {
                let long = spoken(*s, false);
                let named = name.as_ref().map(|n| format!(": {n}")).unwrap_or_default();
                format!("Start {} {long} timer{named}", article(&long))
            }
            Task::Focus { minutes: None } => "Focus: how long?".into(),
            Task::Focus { minutes: Some(m) } => format!("Focus for {}", spoken(u32::from(*m) * 60, true)),
            Task::Stopwatch => "Start or pause the stopwatch".into(),
            Task::Desktop(DesktopTo::Number(n)) => format!("Go to desktop {n}"),
            Task::Desktop(DesktopTo::Named(name)) => format!("Go to the desktop {name}"),
            Task::Desktop(DesktopTo::New) => "Make a new desktop".into(),
            Task::Desktop(DesktopTo::List) => "Choose a desktop".into(),
            Task::Volume(Volume::Set(n)) => format!("Set the volume to {n}%"),
            Task::Volume(Volume::Up) => "Turn the volume up".into(),
            Task::Volume(Volume::Down) => "Turn the volume down".into(),
            Task::Mute => "Mute or unmute the sound".into(),
            Task::Output(name) => format!("Play sound through {name}"),
            Task::Media(Media::Play) => "Play".into(),
            Task::Media(Media::Pause) => "Pause".into(),
            Task::Media(Media::Next) => "Next track".into(),
            Task::Media(Media::Previous) => "Previous track".into(),
            Task::Theme { name: Some(name), mode: Some(mode) } => format!("Use the theme {name}, {}", if *mode == Mode::Dark { "dark" } else { "light" }),
            Task::Theme { name: Some(name), mode: None } => format!("Use the theme {name}"),
            Task::Theme { name: None, mode } => format!("Switch to {} mode", if *mode == Some(Mode::Light) { "light" } else { "dark" }),
            Task::Settings(None) => "Open Settings".into(),
            Task::Settings(Some(page)) => format!("Open Settings: {page}"),
            Task::Power(Power::Lock) => "Lock the PC".into(),
            Task::Power(Power::Sleep) => "Put the PC to sleep".into(),
            Task::Power(Power::Restart) => "Restart the PC".into(),
            Task::Power(Power::ShutDown) => "Shut down the PC".into(),
        }
    }

    /// What it still needs to know before it can run, if anything.
    pub fn question(&self) -> Option<&'static str> {
        match self.task {
            Task::Timer { seconds: None, .. } | Task::Focus { minutes: None } => Some("How long?"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(text: &str) -> Option<Task> {
        parse(text).map(|c| c.task)
    }

    fn timer(seconds: u32, name: Option<&str>) -> Option<Task> {
        Some(Task::Timer { seconds: Some(seconds), name: name.map(str::to_string) })
    }

    #[test]
    fn the_parsing_table() {
        let table: Vec<(&str, Option<Task>)> = vec![
            ("timer 10", timer(600, None)),
            ("timer 10 tea", timer(600, Some("tea"))),
            ("Timer 10 Green Tea", timer(600, Some("Green Tea"))),
            ("timer 10m", timer(600, None)),
            ("timer 10min eggs", timer(600, Some("eggs"))),
            ("timer 10 min eggs", timer(600, Some("eggs"))),
            ("timer 1h30", timer(5400, None)),
            ("timer 1h30m bread", timer(5400, Some("bread"))),
            ("timer 1h 30", timer(5400, None)),
            ("timer 1 hour 30 minutes", timer(5400, None)),
            ("timer 90s", timer(90, None)),
            ("timer 90 sec", timer(90, None)),
            ("timer 2m30s", timer(150, None)),
            ("timer 2m30", timer(150, None)),
            ("timer 1.5h", timer(5400, None)),
            ("timer 24h", timer(86_400, None)),
            ("timer 5 2", timer(300, Some("2"))),
            ("countdown 3", timer(180, None)),
            ("timer", Some(Task::Timer { seconds: None, name: None })),
            ("focus 25", Some(Task::Focus { minutes: Some(25) })),
            ("focus 1h", Some(Task::Focus { minutes: Some(60) })),
            ("focus", Some(Task::Focus { minutes: None })),
            ("stopwatch", Some(Task::Stopwatch)),
            ("desktop 2", Some(Task::Desktop(DesktopTo::Number(2)))),
            ("desktop work", Some(Task::Desktop(DesktopTo::Named("work".into())))),
            ("desktop Side Project", Some(Task::Desktop(DesktopTo::Named("Side Project".into())))),
            ("desktop new", Some(Task::Desktop(DesktopTo::New))),
            ("desktop", Some(Task::Desktop(DesktopTo::List))),
            ("desk 3", Some(Task::Desktop(DesktopTo::Number(3)))),
            ("volume 40", Some(Task::Volume(Volume::Set(40)))),
            ("volume 40%", Some(Task::Volume(Volume::Set(40)))),
            ("vol 0", Some(Task::Volume(Volume::Set(0)))),
            ("volume 100", Some(Task::Volume(Volume::Set(100)))),
            ("volume up", Some(Task::Volume(Volume::Up))),
            ("volume down", Some(Task::Volume(Volume::Down))),
            ("mute", Some(Task::Mute)),
            ("output Headphones", Some(Task::Output("Headphones".into()))),
            ("output AirPods Pro", Some(Task::Output("AirPods Pro".into()))),
            ("play", Some(Task::Media(Media::Play))),
            ("pause", Some(Task::Media(Media::Pause))),
            ("next", Some(Task::Media(Media::Next))),
            ("previous", Some(Task::Media(Media::Previous))),
            ("prev", Some(Task::Media(Media::Previous))),
            ("theme washi", Some(Task::Theme { name: Some("washi".into()), mode: None })),
            ("theme washi light", Some(Task::Theme { name: Some("washi".into()), mode: Some(Mode::Light) })),
            ("theme Neo Tokyo dark", Some(Task::Theme { name: Some("neo tokyo".into()), mode: Some(Mode::Dark) })),
            ("theme dark", Some(Task::Theme { name: None, mode: Some(Mode::Dark) })),
            ("settings", Some(Task::Settings(None))),
            ("settings pointer", Some(Task::Settings(Some("pointer".into())))),
            ("settings Mouse pointers", Some(Task::Settings(Some("Mouse pointers".into())))),
            ("lock", Some(Task::Power(Power::Lock))),
            ("sleep", Some(Task::Power(Power::Sleep))),
            ("restart", Some(Task::Power(Power::Restart))),
            ("shut down", Some(Task::Power(Power::ShutDown))),
            ("shutdown", Some(Task::Power(Power::ShutDown))),
            ("  LOCK  ", Some(Task::Power(Power::Lock))),
        ];
        for (typed, want) in table {
            assert_eq!(task(typed), want, "typed {typed:?}");
        }
    }

    #[test]
    fn junk_is_not_a_command() {
        for typed in [
            "",
            "   ",
            "timer tea",
            "timer 0",
            "timer 25h",
            "timer 10x",
            "timer m",
            "timer 30m 1h",
            "timer 10s5",
            "focus 25 writing",
            "focus 90s",
            "focus 0",
            "stopwatch now",
            "desktop 0",
            "desktop 100",
            "volume",
            "volume loud",
            "volume -5",
            "volume 40 50",
            "mute everything",
            "output",
            "playlist",
            "play music",
            "pause please",
            "next door",
            "theme",
            "lock screen",
            "shut",
            "shut up",
            "restart now",
            "terminal",
            "2+2",
        ] {
            assert_eq!(parse(typed), None, "typed {typed:?}");
        }
    }

    #[test]
    fn a_volume_over_100_is_refused() {
        assert_eq!(parse("volume 140"), None);
        assert_eq!(parse("volume 101%"), None);
        assert_eq!(parse("volume 100").unwrap().task, Task::Volume(Volume::Set(100)));
    }

    #[test]
    fn restart_and_shut_down_ask_first() {
        assert!(parse("restart").unwrap().confirm);
        assert!(parse("shut down").unwrap().confirm);
        assert!(parse("shutdown").unwrap().confirm);
        for typed in ["lock", "sleep", "timer 10", "volume 40", "desktop new", "theme dark"] {
            assert!(!parse(typed).unwrap().confirm, "typed {typed:?}");
        }
    }

    #[test]
    fn a_timer_alone_asks_how_long() {
        let timer = parse("timer").unwrap();
        assert_eq!(timer.question(), Some("How long?"));
        assert_eq!(timer.title(), "Start a timer: how long?");
        assert_eq!(parse("focus").unwrap().question(), Some("How long?"));
        assert_eq!(parse("timer 10").unwrap().question(), None);
    }

    #[test]
    fn titles() {
        let table = [
            ("timer 10 tea", "Start a 10 minute timer: tea"),
            ("timer 10", "Start a 10 minute timer"),
            ("timer 8", "Start an 8 minute timer"),
            ("timer 11", "Start an 11 minute timer"),
            ("timer 90s", "Start a 90 second timer"),
            ("timer 1h30 bread", "Start a 1 hour 30 minute timer: bread"),
            ("timer 2m30s", "Start a 2 minute 30 second timer"),
            ("timer 1h", "Start a 1 hour timer"),
            ("focus 25", "Focus for 25 minutes"),
            ("focus 1h", "Focus for 1 hour"),
            ("focus 61", "Focus for 1 hour 1 minute"),
            ("stopwatch", "Start or pause the stopwatch"),
            ("desktop 2", "Go to desktop 2"),
            ("desktop Work", "Go to the desktop Work"),
            ("desktop new", "Make a new desktop"),
            ("desktop", "Choose a desktop"),
            ("volume 40", "Set the volume to 40%"),
            ("volume up", "Turn the volume up"),
            ("mute", "Mute or unmute the sound"),
            ("output Headphones", "Play sound through Headphones"),
            ("next", "Next track"),
            ("theme washi dark", "Use the theme washi, dark"),
            ("theme washi", "Use the theme washi"),
            ("theme light", "Switch to light mode"),
            ("settings", "Open Settings"),
            ("settings pointer", "Open Settings: pointer"),
            ("lock", "Lock the PC"),
            ("sleep", "Put the PC to sleep"),
            ("restart", "Restart the PC"),
            ("shut down", "Shut down the PC"),
        ];
        for (typed, want) in table {
            assert_eq!(parse(typed).unwrap().title(), want, "typed {typed:?}");
        }
    }
}
