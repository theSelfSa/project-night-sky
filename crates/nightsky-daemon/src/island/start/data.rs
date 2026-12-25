//! What Start shows besides the search line: the rows found for what's typed,
//! and the side data (NOW and AROUND), each with what choosing it does.
//!
//! The app gathers both and sends them over; the island only draws them and
//! says what was chosen. A side item's action is the command the island or a
//! dock panel already sends for the same thing (an activity's button, a
//! notification, a desktop, the media keys), so Start adds no new way of
//! doing any of it.

use nightsky_search::Kind;

use super::super::{ActivityView, Art, DeskAsk, DockCommand, MediaCommand, NowPlaying, Phase, Weather};

/// One row of what's found, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    pub kind: Kind,
    pub title: String,
    pub subtitle: String,
    /// What its icon loads from (an app's `shell:` name or a path), on the
    /// shelf the dock's icons come from; none for kinds drawn with a glyph.
    pub icon: Option<String>,
}

/// The rows' icons as they've come in, known by a count that goes up with each.
#[derive(Clone, Default)]
pub struct Icons {
    pub art: std::sync::Arc<std::collections::HashMap<String, std::sync::Arc<Art>>>,
    pub turn: u64,
}

impl Icons {
    /// Keeps `art` for `key`; true when it's new.
    pub fn put(&mut self, key: &str, art: std::sync::Arc<Art>) -> bool {
        if self.art.get(key).is_some_and(|a| std::sync::Arc::ptr_eq(a, &art)) {
            return false;
        }
        std::sync::Arc::make_mut(&mut self.art).insert(key.to_string(), art);
        self.turn += 1;
        true
    }

    pub fn get(&self, key: &str) -> Option<&std::sync::Arc<Art>> {
        self.art.get(key)
    }
}

impl std::fmt::Debug for Icons {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icons({} as of {})", self.art.len(), self.turn)
    }
}

impl PartialEq for Icons {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

impl Eq for Icons {}

impl std::hash::Hash for Icons {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.turn.hash(state);
    }
}

impl Row {
    /// The word on its button: what choosing it does.
    pub fn verb(&self) -> &'static str {
        match self.kind {
            Kind::App | Kind::File | Kind::Folder => "Open",
            Kind::Game => "Play",
            Kind::Action => "Run",
            Kind::Desktop | Kind::Setting => "Go",
            Kind::Window => "Switch",
            Kind::Answer => "Copy",
            Kind::Web => "Search",
        }
    }

    /// Its kind as a short word, for the placeholder's left column.
    pub fn group(&self) -> &'static str {
        match self.kind {
            Kind::App => "App",
            Kind::Game => "Game",
            Kind::Action => "Action",
            Kind::Desktop => "Desktop",
            Kind::Window => "Window",
            Kind::File => "File",
            Kind::Folder => "Folder",
            Kind::Setting => "Setting",
            Kind::Answer => "Answer",
            Kind::Web => "Web",
        }
    }
}

/// What the island tells the app about Start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartCommand {
    /// The line now reads this: rows for it are wanted.
    Query(String),
    /// Run the row at `row` of those found for `line`, as administrator
    /// when `admin` (Ctrl+Shift+Enter).
    Run { line: String, row: usize, admin: bool },
    /// Open an address: a meeting's Join.
    Open(String),
    /// Open or bring forward the dock's pin with this key, as the dock does.
    Pin(String),
    /// Open the dock's pin with this key as administrator.
    PinAdmin(String),
    /// The row at `row` of those found for `line`: open the folder it's in,
    /// with it selected.
    Folder { line: String, row: usize },
    /// The same row in a window of Night Sky Files: selected in its folder, or
    /// `inside` the folder it is.
    InFiles { line: String, row: usize, inside: bool },
    /// The same row: its path onto the clipboard.
    CopyPath { line: String, row: usize },
    /// The same row: onto the dock's pins.
    PinRow { line: String, row: usize },
    /// Copy these words (a meeting's link).
    Copy(String),
    /// The volume, up or down by this many points.
    Volume(i8),
    /// The next sound output (`true`), or the one before.
    Output(bool),
    /// A focus timer of this many minutes, from now.
    Focus(u16),
    /// A quick timer of this many minutes, from now.
    Timer(u16),
    /// The last player plays again: its own session if it's still there,
    /// else its app opens.
    Resume,
    /// The stopwatch starts (or pauses, or goes on).
    Stopwatch,
    /// Open the folder this file is in, with it selected.
    ShowFile(String),
    /// The same in a window of Night Sky Files.
    ShowInFiles(String),
    /// This file's path onto the clipboard.
    FilePath(String),
    /// The clipboard history's text with this id back on the clipboard.
    ClipCopy(String),
    /// The same, then Start closes and it's pasted into the window in front.
    ClipPaste(String),
    /// The same text pinned at the top of the list, in memory; or let go.
    ClipPin(String),
    /// Project Night Sky's Settings, open at this page ("connections#integrations.calendar.url").
    Setting(String),
    /// The Downloads folder opens, where Windows says it is now.
    OpenDownloads,
    /// The "Link a calendar" row goes for good.
    CalendarHintOff,
    /// Start closed: the side data can stop.
    Closed,
}

/// What choosing a side item does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideAct {
    /// A live activity's button (answer or decline a call, pause or stop a
    /// timer, stop a recording): its id and which button.
    Activity(String, usize),
    /// Opens the app a notification is from, and clears it.
    Note(u32),
    /// Goes to the desktop with this id.
    Desktop(u128),
    /// Play or pause, next, previous.
    Media(MediaCommand),
    /// Joins a meeting at this address.
    Join(String),
    /// The volume, by this many points: a value the dial turns.
    Volume(i8),
    /// Mutes the sound, or lets it play again.
    Mute,
    /// The next sound output (`true`), or the one before.
    Output(bool),
    /// The focus length to start, by this many minutes: what turning the
    /// focus start does. It stays in Start until the start is pressed.
    FocusMinutes(i8),
    /// Starts a focus timer of this many minutes: a value the dial turns
    /// (by `FocusMinutes`) before a press starts it.
    StartFocus(u16),
    /// Starts a quick timer of this many minutes.
    StartTimer(u16),
    /// A new desktop.
    NewDesktop,
    /// Connects a Bluetooth device by its name (`true`), or lets it go.
    Pair(String, bool),
    /// The last player plays again.
    Resume,
    /// The stopwatch starts.
    Stopwatch,
    /// Opens this file (a recent one or a download).
    File(String),
    /// Opens Project Night Sky's Settings at the calendar: no calendar is linked.
    LinkCalendar,
    /// Opens Windows' power settings, from the battery's row.
    Power,
    /// Opens Windows' Wi-Fi settings, from the network's row.
    Wifi,
    /// Opens Project Night Sky's Settings at the dial, from its row.
    Dial,
    /// Puts a text from the clipboard history back on the clipboard.
    Clip(String),
    /// Opens the Downloads folder, from an otherwise empty Today.
    OpenDownloads,
    /// Opens Windows' sound settings: no sound device or player is heard.
    SoundSettings,
    /// Opens Windows' Bluetooth & devices: nothing is linked.
    Devices,
}

/// Where the rows of Links open: Windows' own pages for the battery and the
/// Wi-Fi, Project Night Sky's Settings for a calendar and the dial.
pub const POWER_PAGE: &str = "ms-settings:batterysaver";
pub const WIFI_PAGE: &str = "ms-settings:network-wifi";
/// Windows' own pages for a Start with no sound device, or nothing linked.
pub const SOUND_PAGE: &str = "ms-settings:sound";
pub const DEVICES_PAGE: &str = "ms-settings:bluetooth";
pub const CALENDAR_ROUTE: &str = "connections#integrations.calendar.url";
pub const DIAL_ROUTE: &str = "dial";
/// The quick timers offered beside the focus start.
pub const QUICK_TIMERS: [u16; 3] = [5, 10, 15];
/// Files shown in Today: the newest recent files and downloads.
pub const TODAY_FILES: usize = 4;

/// A turn of the dial on the volume: this many points.
pub const VOLUME_STEP: i8 = 2;
/// A turn on the focus start: this many minutes, between these.
pub const FOCUS_STEP: i8 = 5;
pub const FOCUS_LEAST: u16 = 5;
pub const FOCUS_MOST: u16 = 90;
/// The focus length offered before one has been chosen.
pub const FOCUS_FIRST: u16 = 25;

/// Where a side item's action goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Sent {
    Dock(DockCommand),
    Media(MediaCommand),
    Start(StartCommand),
}

impl SideAct {
    /// The command the island or a panel already sends for it, or the app
    /// for what only it knows (the volume as it is, the outputs, the
    /// timers). None for what Start keeps itself (the focus length turned).
    pub fn sent(&self) -> Option<Sent> {
        Some(match self {
            SideAct::Activity(id, button) => Sent::Dock(DockCommand::Act(id.clone(), *button)),
            SideAct::Note(id) => Sent::Dock(DockCommand::OpenNote(*id)),
            SideAct::Desktop(id) => Sent::Dock(DockCommand::Desk(DeskAsk::Go(*id))),
            SideAct::Media(m) => Sent::Media(*m),
            SideAct::Join(link) => Sent::Start(StartCommand::Open(link.clone())),
            SideAct::Volume(by) => Sent::Start(StartCommand::Volume(*by)),
            SideAct::Mute => Sent::Dock(DockCommand::Mute),
            SideAct::Output(next) => Sent::Start(StartCommand::Output(*next)),
            SideAct::FocusMinutes(_) => return None,
            SideAct::StartFocus(minutes) => Sent::Start(StartCommand::Focus(*minutes)),
            SideAct::StartTimer(minutes) => Sent::Start(StartCommand::Timer(*minutes)),
            SideAct::NewDesktop => Sent::Dock(DockCommand::Desk(DeskAsk::New)),
            SideAct::Pair(name, on) => Sent::Dock(DockCommand::Pair(name.clone(), *on)),
            SideAct::Resume => Sent::Start(StartCommand::Resume),
            SideAct::Stopwatch => Sent::Start(StartCommand::Stopwatch),
            SideAct::File(path) => Sent::Start(StartCommand::Open(path.clone())),
            SideAct::LinkCalendar => Sent::Start(StartCommand::Setting(CALENDAR_ROUTE.into())),
            SideAct::Power => Sent::Start(StartCommand::Open(POWER_PAGE.into())),
            SideAct::Wifi => Sent::Start(StartCommand::Open(WIFI_PAGE.into())),
            SideAct::Dial => Sent::Start(StartCommand::Setting(DIAL_ROUTE.into())),
            SideAct::Clip(id) => Sent::Start(StartCommand::ClipCopy(id.clone())),
            SideAct::OpenDownloads => Sent::Start(StartCommand::OpenDownloads),
            SideAct::SoundSettings => Sent::Start(StartCommand::Open(SOUND_PAGE.into())),
            SideAct::Devices => Sent::Start(StartCommand::Open(DEVICES_PAGE.into())),
        })
    }

    /// It holds a value the dial turns: a press locks on, turning changes it,
    /// and a press or a pause lets go.
    pub fn is_value(&self) -> bool {
        matches!(self, SideAct::Volume(_) | SideAct::Output(_) | SideAct::FocusMinutes(_) | SideAct::StartFocus(_))
    }

    /// What one turn up (or down) does to it while it's locked on.
    pub fn turned(&self, up: bool) -> Option<SideAct> {
        match self {
            SideAct::Volume(_) => Some(SideAct::Volume(if up { VOLUME_STEP } else { -VOLUME_STEP })),
            SideAct::FocusMinutes(_) | SideAct::StartFocus(_) => Some(SideAct::FocusMinutes(if up { FOCUS_STEP } else { -FOCUS_STEP })),
            SideAct::Output(_) => Some(SideAct::Output(up)),
            _ => None,
        }
    }
}

/// The focus length `minutes` turned by `by`, kept between its least and most.
pub fn focus_turned(minutes: u16, by: i8) -> u16 {
    (i32::from(minutes) + i32::from(by)).clamp(i32::from(FOCUS_LEAST), i32::from(FOCUS_MOST)) as u16
}

/// A side section, each of which can be hidden, as `[start.sections]` names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Needs,
    Timers,
    Playing,
    Running,
    Desktops,
    Events,
    Notices,
    System,
    Dial,
    Weather,
}

/// One of the dock's pins, for the pinned row: the dock's key for it, its
/// name, and what its icon loads from on the dock's icon shelf.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pin {
    pub key: String,
    pub name: String,
    pub icon: Option<String>,
}

/// A desktop, for NOW.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desk {
    pub id: u128,
    pub name: String,
    /// The apps open on it, by name.
    pub apps: Vec<String>,
    pub current: bool,
}

/// One of today's (or tomorrow's) events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// "16:30".
    pub at: String,
    pub title: String,
    /// "in 1 h 20 min", "now", "tomorrow".
    pub when: String,
    /// Where to join it, when it has a link.
    pub join: Option<String>,
}

/// A notification by the clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub app: String,
    /// Its line: its text, or its title where it has none.
    pub text: String,
    /// Its title and all its text after it, for a notice shown whole.
    pub title: String,
    pub body: String,
    /// When it came ("14:05"), where Windows says.
    pub at: String,
}

/// The battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Power {
    pub percent: u8,
    pub charging: bool,
    /// Minutes left (or to full), when Windows knows.
    pub minutes: Option<u32>,
}

/// The network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// The Wi-Fi network's name, or "Wired".
    pub name: String,
    /// The signal, 0 to 4 bars; 4 for a cable.
    pub bars: u8,
}

/// The sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    pub percent: u8,
    pub muted: bool,
    /// The output it plays through.
    pub output: String,
}

/// A Bluetooth device connected now: its name, and its battery when it says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BtDevice {
    pub name: String,
    pub battery: Option<u8>,
}

/// A file for Today: a recent one or a download. Its name, its whole path
/// (to open it, or its folder), and the line under it: where it is and what
/// opened it, or when it came.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileItem {
    pub name: String,
    pub path: String,
    pub detail: String,
}

/// A text from Windows' clipboard history: its id there, its words as one line,
/// and whether it's pinned (in memory only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clip {
    pub id: String,
    pub text: String,
    pub pinned: bool,
}

/// The dial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dial {
    pub linked: bool,
    pub battery: Option<u8>,
    /// The profile it's on.
    pub profile: String,
}

impl Dial {
    /// What it's on, said so a reader gets it ("Profile · Media"): only
    /// while it's linked, since unlinked the profile only follows the app in
    /// front and the dial isn't on anything (the design's row: "linked, the
    /// wheel and profile it is on").
    pub fn on(&self) -> Option<String> {
        (self.linked && !self.profile.trim().is_empty()).then(|| format!("Profile · {}", self.profile.trim()))
    }
}

/// The player heard last, kept for when nothing plays: its id with Windows
/// (an AUMID or a program's name), its last track and its app's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LastPlayer {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub app: String,
}

/// What plays now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    /// Seconds in, and the length, when the player says.
    pub position: Option<u32>,
    pub length: Option<u32>,
}

impl Playing {
    pub fn of(np: &NowPlaying) -> Playing {
        let secs = |s: Option<f64>| s.filter(|s| s.is_finite() && *s >= 0.0).map(|s| s as u32);
        Playing { title: np.title.clone(), artist: np.artist.clone(), app: np.app.clone(), playing: np.playing, position: secs(np.position), length: secs(np.duration) }
    }

    /// Its buttons: play or pause, next.
    pub fn acts(&self) -> [(&'static str, SideAct); 2] {
        [(if self.playing { "Pause" } else { "Play" }, SideAct::Media(MediaCommand::Toggle)), ("Next", SideAct::Media(MediaCommand::Next))]
    }
}

/// Everything the side panels show: NOW (what's moving) and AROUND (the
/// world round you).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartData {
    /// Live activities waiting on you: a call ringing, a question.
    pub needs: Vec<ActivityView>,
    /// The focus timer, the quick timer and the stopwatch.
    pub timers: Vec<ActivityView>,
    /// Today's focus, hour by hour: the minutes focused in each hour so far,
    /// the last this hour (Flight Deck's TODAY). Empty until the focus
    /// timer keeps a history; then the block is left out.
    pub focus_today: Vec<u8>,
    /// The focus sessions counted today.
    pub focus_sessions: u16,
    /// The focus length set last, in minutes; 0 before any.
    pub focus_last: u16,
    /// What plays now. The island fills it in from what it already hears.
    pub playing: Option<Playing>,
    /// The player heard last, offered to resume while nothing plays.
    pub last_player: Option<LastPlayer>,
    /// Other live activities: copies, downloads, recordings, games.
    pub running: Vec<ActivityView>,
    pub desktops: Vec<Desk>,
    pub events: Vec<Event>,
    pub notices: Vec<Notice>,
    /// The clipboard history's last texts, pins first: only with its switch on,
    /// and shown only while the Inbox is otherwise empty.
    pub clips: Vec<Clip>,
    pub power: Option<Power>,
    pub network: Option<Network>,
    /// Bluetooth devices connected now, with their batteries.
    pub bluetooth: Vec<BtDevice>,
    pub sound: Option<Sound>,
    /// The sound outputs, by name, in Windows' order; the one playing is
    /// the sound's `output`.
    pub outputs: Vec<String>,
    /// Files opened lately, the first few.
    pub recent: Vec<FileItem>,
    /// The newest files done in Downloads, newest first: never where they came
    /// from.
    pub downloads: Vec<FileItem>,
    pub dial: Option<Dial>,
    /// "18° light rain". The island fills it in from what it already has.
    pub weather: Option<String>,
    /// The weather's glyph ("rain", "sun"), for a crown that shows it small.
    pub weather_icon: Option<String>,
    /// No calendar is linked and the row offering one hasn't been put away for
    /// good: Today offers "Link a calendar".
    pub calendar_hint: bool,
    /// The dock's first pins, in its order: the pinned row.
    pub pins: Vec<Pin>,
    /// The sections switched off (`hide`): what the island adds itself
    /// (what plays, the weather) stays out of them too.
    pub hidden: Vec<Section>,
}

impl StartData {
    /// Puts each live activity where it belongs: waiting on you, a timer, or
    /// running. Activities that are done or failed stay on the island only.
    pub fn sort_activities(&mut self, views: Vec<ActivityView>) {
        for v in views {
            match v.phase {
                Phase::NeedsYou => self.needs.push(v),
                Phase::Running | Phase::Paused if is_timer(&v.id) => self.timers.push(v),
                Phase::Running | Phase::Paused => self.running.push(v),
                Phase::Done | Phase::Failed => {}
            }
        }
    }

    /// Empties the sections that are hidden.
    pub fn hide(&mut self, hidden: &[Section]) {
        for s in hidden {
            if !self.hidden.contains(s) {
                self.hidden.push(*s);
            }
            match s {
                Section::Needs => self.needs.clear(),
                Section::Timers => {
                    self.timers.clear();
                    self.focus_today.clear();
                    self.focus_sessions = 0;
                }
                Section::Playing => {
                    self.playing = None;
                    self.last_player = None;
                }
                // The copies switch hides File Explorer's copies, not
                // everything else that runs.
                Section::Running => self.running.retain(|a| !a.id.starts_with("copy:")),
                Section::Desktops => self.desktops.clear(),
                Section::Events => {
                    self.events.clear();
                    self.calendar_hint = false;
                }
                Section::Notices => self.notices.clear(),
                Section::System => {
                    self.power = None;
                    self.network = None;
                    self.bluetooth.clear();
                    self.sound = None;
                    self.outputs.clear();
                }
                Section::Dial => self.dial = None,
                Section::Weather => {
                    self.weather = None;
                    self.weather_icon = None;
                }
            }
        }
    }

    /// What the island adds from what it already hears: what plays, and the weather.
    pub fn fill(&mut self, media: Option<&NowPlaying>, weather: Option<&Weather>) {
        self.playing = media.filter(|_| !self.hidden.contains(&Section::Playing)).map(Playing::of);
        let weather = weather.filter(|_| self.wants_weather());
        self.weather = weather.map(weather_line);
        self.weather_icon = weather.map(|w| w.icon.clone()).filter(|i| !i.is_empty());
    }

    /// The clipboard's texts for the Inbox: only while nothing needs you and
    /// there are no notices.
    pub fn inbox_clips(&self) -> &[Clip] {
        if self.needs.is_empty() && self.notices.is_empty() { &self.clips } else { &[] }
    }

    /// Today's files: the newest recent files and downloads, each once, a
    /// recent one then a download in turn, the first few.
    pub fn today_files(&self) -> Vec<&FileItem> {
        let mut out: Vec<&FileItem> = Vec::new();
        let (mut r, mut dl) = (self.recent.iter(), self.downloads.iter());
        while out.len() < TODAY_FILES {
            let (a, b) = (r.next(), dl.next());
            if a.is_none() && b.is_none() {
                break;
            }
            for f in [a, b].into_iter().flatten() {
                if out.len() < TODAY_FILES && !out.iter().any(|o| o.path.eq_ignore_ascii_case(&f.path)) {
                    out.push(f);
                }
            }
        }
        out
    }

    /// The focus timer runs now.
    pub fn focus_runs(&self) -> bool {
        self.timers.iter().any(|t| t.id == "clock:focus")
    }

    /// Whether the weather is wanted: its section is on.
    pub fn wants_weather(&self) -> bool {
        !self.hidden.contains(&Section::Weather)
    }

    /// Leaves out of what runs the activities already listed elsewhere
    /// (a meeting that's also an event): each thing once.
    pub fn drop_listed(&mut self, ids: &[String]) {
        self.running.retain(|a| !ids.contains(&a.id));
    }

    /// Every side item's action, in the order the sides list them, with its label.
    #[cfg(test)]
    pub fn actions(&self) -> Vec<(String, SideAct)> {
        let mut all = self.now_actions();
        all.extend(self.around_actions());
        all
    }

    /// NOW's actions, top to bottom: the rows the highlight moves through there.
    pub fn now_actions(&self) -> Vec<(String, SideAct)> {
        let mut out = Vec::new();
        let buttons = |list: &[ActivityView], out: &mut Vec<(String, SideAct)>| {
            for a in list {
                for (i, (label, _)) in a.actions.iter().enumerate() {
                    out.push((format!("{}: {label}", a.title), SideAct::Activity(a.id.clone(), i)));
                }
            }
        };
        buttons(&self.needs, &mut out);
        buttons(&self.timers, &mut out);
        match (&self.playing, &self.last_player) {
            (Some(p), _) => out.extend(p.acts().into_iter().map(|(l, a)| (l.to_string(), a))),
            // Nothing plays: the player heard last can go on.
            (None, Some(last)) => out.push((format!("Resume {}", last.title), SideAct::Resume)),
            (None, None) => {}
        }
        buttons(&self.running, &mut out);
        out.extend(self.desktops.iter().filter(|d| !d.current).map(|d| (d.name.clone(), SideAct::Desktop(d.id))));
        // Then what's new, each where a style draws it: a new desktop, the
        // volume and the output, and a focus to start when none runs. A new
        // desktop, even before any are heard of (Desktops is never empty).
        if !self.hidden.contains(&Section::Desktops) {
            out.push(("New desktop".into(), SideAct::NewDesktop));
        }
        if self.sound.is_some() {
            out.push(("Volume".into(), SideAct::Volume(0)));
            out.push(("Output".into(), SideAct::Output(true)));
        }
        // No sound device and no player: Windows' sound settings, so
        // Sound is never a dead end.
        if self.no_sound() {
            out.push(("Sound settings".into(), SideAct::SoundSettings));
        }
        if !self.focus_runs() && !self.hidden.contains(&Section::Timers) {
            out.push(("Start focus".into(), SideAct::StartFocus(self.focus_length())));
            // Beside it, the quick timers and the stopwatch.
            out.extend(QUICK_TIMERS.iter().map(|m| (format!("Timer {m} min"), SideAct::StartTimer(*m))));
            if !self.timers.iter().any(|t| t.id == "clock:stopwatch") {
                out.push(("Stopwatch".into(), SideAct::Stopwatch));
            }
        }
        out
    }

    /// The focus length offered: the last one set, else 25 minutes.
    pub fn focus_length(&self) -> u16 {
        if self.focus_last == 0 { FOCUS_FIRST } else { self.focus_last.clamp(FOCUS_LEAST, FOCUS_MOST) }
    }

    /// Where `act` is among NOW's actions, for the tests.
    #[cfg(test)]
    pub fn now_at(&self, act: &SideAct) -> Option<usize> {
        self.now_actions().iter().position(|(_, a)| a == act)
    }

    /// AROUND's actions, top to bottom: joining an event, opening a notification.
    pub fn around_actions(&self) -> Vec<(String, SideAct)> {
        let mut out = Vec::new();
        out.extend(self.events.iter().filter_map(|e| Some((format!("Join {}", e.title), SideAct::Join(e.join.clone()?)))));
        out.extend(self.notices.iter().map(|n| (n.app.clone(), SideAct::Note(n.id))));
        // An empty Inbox: the clipboard's texts.
        out.extend(self.inbox_clips().iter().map(|c| (c.text.clone(), SideAct::Clip(c.id.clone()))));
        // Each Bluetooth device connected: a press lets it go.
        out.extend(self.bluetooth.iter().map(|b| (b.name.clone(), SideAct::Pair(b.name.clone(), false))));
        // Today without a calendar's events: the files, and a calendar to link;
        // then Links' rows.
        if self.events.is_empty() {
            out.extend(self.today_files().into_iter().map(|f| (f.name.clone(), SideAct::File(f.path.clone()))));
            if self.calendar_hint {
                out.push(("Link a calendar".into(), SideAct::LinkCalendar));
            }
            // With no files either, the Downloads folder.
            if self.today_files().is_empty() {
                out.push(("Open Downloads".into(), SideAct::OpenDownloads));
            }
        }
        if self.power.is_some() {
            out.push(("Power".into(), SideAct::Power));
        }
        if let Some(n) = &self.network {
            out.push((format!("Wi-Fi {}", n.name), SideAct::Wifi));
        }
        if self.dial.is_some() {
            out.push(("Dial".into(), SideAct::Dial));
        }
        // Nothing linked: Windows' Bluetooth & devices.
        if self.no_links() {
            out.push(("Bluetooth & devices".into(), SideAct::Devices));
        }
        out
    }

    /// Sound has nothing of its own: no sound device and no player.
    pub fn no_sound(&self) -> bool {
        self.playing.is_none() && self.last_player.is_none() && self.sound.is_none()
    }

    /// Links has nothing: no battery, network, Bluetooth device or dial.
    pub fn no_links(&self) -> bool {
        self.power.is_none() && self.network.is_none() && self.bluetooth.is_empty() && self.dial.is_none()
    }

    /// Today offers the Downloads folder: no events and no files.
    pub fn wants_downloads(&self) -> bool {
        self.events.is_empty() && self.today_files().is_empty()
    }
}

/// The side data as the sheet holds it, with a count that goes up each time
/// it changes: the parts that draw it are known by the count.
#[derive(Clone, Debug, Default)]
pub struct Side {
    pub data: std::sync::Arc<StartData>,
    pub turn: u64,
}

impl Side {
    /// Takes `data` if it's new; true when it was.
    pub fn take(&mut self, data: StartData) -> bool {
        if *self.data == data {
            return false;
        }
        self.data = std::sync::Arc::new(data);
        self.turn += 1;
        true
    }
}

impl PartialEq for Side {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

impl Eq for Side {}

impl std::hash::Hash for Side {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.turn.hash(state);
    }
}

/// The quick timer, the focus timer and the stopwatch, by their activity ids
/// (`clock:timer`, `clock:focus`, `clock:stopwatch`).
fn is_timer(id: &str) -> bool {
    id.starts_with("clock:")
}

/// "18° Light rain".
pub fn weather_line(w: &Weather) -> String {
    if w.text.is_empty() { format!("{}°", w.temp_c) } else { format!("{}° {}", w.temp_c, w.text) }
}

/// Made-up side data for previews and tests: nobody's real calendar.
pub fn sample_data() -> StartData {
    use super::super::Clock;
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let view = |id: &str, icon: &str, title: &str, detail: &str, phase: Phase, clock: Option<Clock>, progress: Option<f32>, actions: &[&str]| ActivityView {
        id: id.into(),
        icon: icon.into(),
        art: None,
        title: title.into(),
        detail: detail.into(),
        progress,
        value: String::new(),
        clock,
        phase,
        actions: actions.iter().map(|a| (a.to_string(), String::new())).collect(),
        on_island: true,
    };
    let mut d = StartData::default();
    d.sort_activities(vec![
        view("call:sample", "call", "Sam is calling", "WhatsApp", Phase::NeedsYou, None, None, &["Answer", "Decline"]),
        view("clock:focus", "focus", "Deep work", "Focus", Phase::Running, Some(Clock::Until(now + Duration::from_secs(18 * 60 + 42))), Some(0.25), &["+5 min", "Stop"]),
        view("clock:timer", "timer", "Tea", "Timer", Phase::Running, Some(Clock::Until(now + Duration::from_secs(190))), Some(0.78), &["Stop"]),
        view("copy:sample", "copy", "Copying 2 files to D:\\", "64%", Phase::Running, None, Some(0.64), &["Cancel"]),
    ]);
    // The time left as the app reads it each second, fixed here so a picture
    // is the same every time it's drawn.
    d.timers[0].value = "18:42".into();
    d.timers[1].value = "3:10".into();
    // A made-up day of focus, from 05:00 to this hour.
    d.focus_today = vec![0, 0, 0, 25, 50, 45, 10, 0, 35, 55, 60, 20];
    d.playing = Some(Playing { title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Zen".into(), playing: true, position: Some(134), length: Some(242) });
    d.desktops = vec![
        Desk { id: 1, name: "Work".into(), apps: vec!["VS Code".into(), "Terminal".into(), "Zen".into()], current: true },
        Desk { id: 2, name: "Play".into(), apps: vec!["Steam".into(), "Discord".into()], current: false },
        Desk { id: 3, name: "Watch".into(), apps: vec!["Stremio".into()], current: false },
    ];
    d.events = vec![
        Event { at: "16:30".into(), title: "Dentist".into(), when: "in 1 h 20 min".into(), join: None },
        Event { at: "19:00".into(), title: "Football".into(), when: "tonight".into(), join: None },
        Event { at: "09:30".into(), title: "Stand-up".into(), when: "tomorrow".into(), join: Some("https://example.com/standup".into()) },
    ];
    d.notices = vec![
        Notice { id: 1, app: "Discord".into(), text: "3 new in #general".into(), title: "3 new in #general".into(), body: "Sam: still on for Friday? Ana: I'll bring the dial and the long cable".into(), at: "14:05".into() },
        Notice { id: 2, app: "Windows Update".into(), text: "Restart tonight".into(), title: "Restart tonight".into(), body: "Updates are ready. Your PC will restart outside active hours".into(), at: "13:40".into() },
    ];
    d.power = Some(Power { percent: 76, charging: true, minutes: Some(65) });
    d.network = Some(Network { name: "Home 5G".into(), bars: 4 });
    d.bluetooth = vec![BtDevice { name: "AirPods Pro".into(), battery: None }];
    d.sound = Some(Sound { percent: 42, muted: false, output: "AirPods Pro".into() });
    d.outputs = vec!["Speakers".into(), "AirPods Pro".into()];
    d.recent = vec![
        FileItem { name: "Garden plan.pdf".into(), path: "C:\\Users\\Sample\\Documents\\Garden plan.pdf".into(), detail: "Documents · Reader".into() },
        FileItem { name: "Song list.txt".into(), path: "C:\\Users\\Sample\\Documents\\Song list.txt".into(), detail: "Documents · Notepad".into() },
    ];
    d.dial = Some(Dial { linked: true, battery: Some(82), profile: "Media".into() });
    d.downloads = vec![FileItem { name: "Holiday photos.zip".into(), path: "C:\\Users\\Sample\\Downloads\\Holiday photos.zip".into(), detail: "Downloads · 5 min ago".into() }];
    d.weather = Some("18° Light rain".into());
    d.weather_icon = Some("rain".into());
    d.pins = ["Zen", "Terminal", "Files", "Code", "Steam", "Discord", "Mail", "Notes"].iter().map(|n| Pin { key: n.to_lowercase(), name: n.to_string(), icon: None }).collect();
    d
}

/// Made-up rows for previews and tests, as typing "ter" finds them.
pub fn sample_rows() -> Vec<Row> {
    let row = |kind, title: &str, subtitle: &str| Row { kind, title: title.into(), subtitle: subtitle.into(), icon: None };
    vec![
        row(Kind::App, "Windows Terminal", "App"),
        row(Kind::Action, "Open Terminal in nightsky", "Recent folder"),
        row(Kind::File, "terminal-notes.md", "E:\\Notes"),
        row(Kind::Setting, "Over admin windows too", "Night Sky Settings · Desktop"),
        row(Kind::Web, "Search the web for \"ter\"", "Bing"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    // With nothing at all, Sound offers its settings, Today the Downloads
    // folder, Links Bluetooth & devices; with something there, none of them.
    #[test]
    fn nothing_at_all_still_offers_a_way_in() {
        let d = StartData::default();
        let has = |acts: Vec<(String, SideAct)>, want: &SideAct| acts.iter().any(|(_, a)| a == want);
        assert!(has(d.now_actions(), &SideAct::SoundSettings));
        assert!(has(d.around_actions(), &SideAct::OpenDownloads));
        assert!(has(d.around_actions(), &SideAct::Devices));
        assert_eq!(SideAct::SoundSettings.sent(), Some(Sent::Start(StartCommand::Open("ms-settings:sound".into()))));
        assert_eq!(SideAct::Devices.sent(), Some(Sent::Start(StartCommand::Open("ms-settings:bluetooth".into()))));
        assert_eq!(SideAct::OpenDownloads.sent(), Some(Sent::Start(StartCommand::OpenDownloads)));
        let full = sample_data();
        assert!(!has(full.now_actions(), &SideAct::SoundSettings));
        assert!(!has(full.around_actions(), &SideAct::Devices), "only when every link is missing");
        let mut some = StartData { power: full.power, ..StartData::default() };
        assert!(!has(some.around_actions(), &SideAct::Devices), "a battery alone is enough");
        some.recent = full.recent.clone();
        assert!(!has(some.around_actions(), &SideAct::OpenDownloads), "files to show");
    }

    // The clipboard's texts are AROUND's only while the Inbox is otherwise
    // empty, and a press copies one again. Made-up texts.
    #[test]
    fn clips_are_in_the_inbox_only_while_it_is_empty() {
        let mut d = sample_data();
        d.clips = vec![Clip { id: "sample-1".into(), text: "Made-up copy".into(), pinned: false }];
        let has = |d: &StartData| d.around_actions().iter().any(|(_, a)| *a == SideAct::Clip("sample-1".into()));
        assert!(!d.needs.is_empty() && !d.notices.is_empty());
        assert!(!has(&d) && d.inbox_clips().is_empty(), "a call and notices: no clips");
        d.needs.clear();
        assert!(!has(&d), "notices: no clips");
        d.notices.clear();
        assert!(has(&d) && d.inbox_clips().len() == 1, "an empty Inbox: the clips");
        d.needs = sample_data().needs;
        assert!(!has(&d), "something needs you: no clips");
        assert_eq!(SideAct::Clip("sample-1".into()).sent(), Some(Sent::Start(StartCommand::ClipCopy("sample-1".into()))));
        assert!(!SideAct::Clip("sample-1".into()).is_value());
    }

    #[test]
    fn each_side_action_is_the_command_the_island_already_sends() {
        assert_eq!(SideAct::Activity("call:1".into(), 0).sent(), Some(Sent::Dock(DockCommand::Act("call:1".into(), 0))));
        assert_eq!(SideAct::Note(7).sent(), Some(Sent::Dock(DockCommand::OpenNote(7))));
        assert_eq!(SideAct::Desktop(42).sent(), Some(Sent::Dock(DockCommand::Desk(DeskAsk::Go(42)))));
        assert_eq!(SideAct::Media(MediaCommand::Toggle).sent(), Some(Sent::Media(MediaCommand::Toggle)));
        assert_eq!(SideAct::Media(MediaCommand::Next).sent(), Some(Sent::Media(MediaCommand::Next)));
        assert_eq!(SideAct::Join("https://example.com/m".into()).sent(), Some(Sent::Start(StartCommand::Open("https://example.com/m".into()))));
        // The sound and a new desktop as the dock's panels send them; what only
        // the app knows to it; the focus length kept in Start.
        assert_eq!(SideAct::Mute.sent(), Some(Sent::Dock(DockCommand::Mute)));
        assert_eq!(SideAct::NewDesktop.sent(), Some(Sent::Dock(DockCommand::Desk(DeskAsk::New))));
        assert_eq!(SideAct::Pair("Buds".into(), false).sent(), Some(Sent::Dock(DockCommand::Pair("Buds".into(), false))));
        assert_eq!(SideAct::Volume(-2).sent(), Some(Sent::Start(StartCommand::Volume(-2))));
        assert_eq!(SideAct::Output(true).sent(), Some(Sent::Start(StartCommand::Output(true))));
        assert_eq!(SideAct::StartFocus(30).sent(), Some(Sent::Start(StartCommand::Focus(30))));
        assert_eq!(SideAct::StartTimer(5).sent(), Some(Sent::Start(StartCommand::Timer(5))));
        // The stopwatch, a file, and Links' rows, each to its page.
        assert_eq!(SideAct::Stopwatch.sent(), Some(Sent::Start(StartCommand::Stopwatch)));
        assert_eq!(SideAct::File("C:\\Sample\\a.pdf".into()).sent(), Some(Sent::Start(StartCommand::Open("C:\\Sample\\a.pdf".into()))));
        assert_eq!(SideAct::LinkCalendar.sent(), Some(Sent::Start(StartCommand::Setting("connections#integrations.calendar.url".into()))));
        assert_eq!(SideAct::Dial.sent(), Some(Sent::Start(StartCommand::Setting("dial".into()))));
        assert_eq!(SideAct::Wifi.sent(), Some(Sent::Start(StartCommand::Open("ms-settings:network-wifi".into()))));
        assert_eq!(SideAct::Power.sent(), Some(Sent::Start(StartCommand::Open("ms-settings:batterysaver".into()))));
        assert_eq!(SideAct::FocusMinutes(5).sent(), None);
        assert_eq!((focus_turned(25, 5), focus_turned(5, -5), focus_turned(90, 5)), (30, 5, 90));
    }

    #[test]
    fn activities_go_where_they_belong_and_every_side_item_has_its_action() {
        let d = sample_data();
        assert_eq!(d.needs.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["call:sample"]);
        assert_eq!(d.timers.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["clock:focus", "clock:timer"]);
        assert_eq!(d.running.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["copy:sample"]);
        let acts = d.actions();
        let has = |want: &SideAct| acts.iter().any(|(_, a)| a == want);
        // Answer or decline the call; pause or stop a timer.
        assert!(has(&SideAct::Activity("call:sample".into(), 0)) && has(&SideAct::Activity("call:sample".into(), 1)));
        assert!(has(&SideAct::Activity("clock:focus".into(), 1)) && has(&SideAct::Activity("clock:timer".into(), 0)));
        // Play or pause, next; another desktop; a meeting with a link; a notice.
        assert!(has(&SideAct::Media(MediaCommand::Toggle)) && has(&SideAct::Media(MediaCommand::Next)));
        assert!(has(&SideAct::Desktop(2)) && !has(&SideAct::Desktop(1)), "the desktop you're on isn't a place to go");
        assert!(has(&SideAct::Join("https://example.com/standup".into())));
        assert_eq!(acts.iter().filter(|(_, a)| matches!(a, SideAct::Join(_))).count(), 1, "only events with a link can be joined");
        assert!(has(&SideAct::Note(1)) && has(&SideAct::Note(2)));
    }

    #[test]
    fn a_hidden_section_shows_nothing_and_the_rest_stay() {
        use Section as S;
        let download = ActivityView { id: "dl:zen.exe:3".into(), title: "report.pdf".into(), ..sample_data().running[0].clone() };
        for s in [S::Needs, S::Timers, S::Playing, S::Running, S::Desktops, S::Events, S::Notices, S::System, S::Dial, S::Weather] {
            let mut d = sample_data();
            d.running.push(download.clone());
            d.hide(&[s]);
            let mut full = sample_data();
            full.running.push(download.clone());
            let empty = match s {
                Section::Needs => d.needs.is_empty() && !d.timers.is_empty(),
                Section::Timers => d.timers.is_empty() && !d.needs.is_empty(),
                Section::Playing => d.playing.is_none(),
                // Only the copies: a download still runs.
                Section::Running => d.running.iter().map(|a| a.id.as_str()).collect::<Vec<_>>() == ["dl:zen.exe:3"],
                Section::Desktops => d.desktops.is_empty(),
                Section::Events => d.events.is_empty(),
                Section::Notices => d.notices.is_empty(),
                Section::System => d.power.is_none() && d.network.is_none() && d.sound.is_none() && d.bluetooth.is_empty() && d.dial.is_some(),
                Section::Dial => d.dial.is_none() && d.power.is_some(),
                Section::Weather => d.weather.is_none() && d.dial.is_some(),
            };
            assert!(empty, "{s:?}");
            assert_ne!(d, full, "{s:?}");
        }
    }

    #[test]
    fn the_island_adds_what_plays_and_the_weather() {
        let mut d = StartData::default();
        let np = NowPlaying { title: "Song".into(), artist: "Band".into(), app: "Player".into(), playing: false, position: Some(10.4), duration: Some(f64::NAN), art: None };
        let w = Weather { temp_c: 18, feels_c: 17, text: "Light rain".into(), place: "Town".into(), icon: "rain".into(), humidity: None, wind_kmh: None, high: None, low: None };
        d.fill(Some(&np), Some(&w));
        let p = d.playing.clone().unwrap();
        assert_eq!((p.title.as_str(), p.position, p.length), ("Song", Some(10), None));
        assert_eq!(p.acts()[0].0, "Play", "paused, its button plays");
        assert_eq!(d.weather.as_deref(), Some("18° Light rain"));
        d.fill(None, None);
        assert!(d.playing.is_none() && d.weather.is_none());
        // A section switched off stays off, whatever the island hears.
        d.hide(&[Section::Weather, Section::Playing]);
        assert!(!d.wants_weather());
        d.fill(Some(&np), Some(&w));
        assert!(d.playing.is_none() && d.weather.is_none());
    }

    #[test]
    fn each_row_says_what_choosing_it_does() {
        let verbs: Vec<&str> = sample_rows().iter().map(Row::verb).collect();
        assert_eq!(verbs, ["Open", "Run", "Open", "Go", "Search"]);
    }
}
