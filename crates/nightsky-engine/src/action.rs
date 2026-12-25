//! Actions and their text form in profiles, e.g. `keys:ctrl+c` or `volume:focused`.

use crate::keys::{parse_combo, vk};

/// Whose volume an action changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioTarget {
    /// The app in focus (falls back to master when it plays no audio).
    Focused,
    Master,
    /// Whatever is playing now: the focused app's media if it plays, else the
    /// app Windows shows in its media controls. Apps that keep their own volume
    /// (like Venuta in exclusive mode) are driven through their own keys.
    Playing,
    /// An app by executable name, e.g. `vlc.exe`.
    App(String),
    /// What plays in the background (not the app in front), e.g. music
    /// while a game has focus.
    Background,
}

/// Media controls beyond the media keys, through Windows media controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaOp {
    Shuffle,
    Repeat,
}

/// Power and session actions. Only reachable through a picker or a profile
/// that asks for them explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemOp {
    Lock,
    Sleep,
    Restart,
    ShutDown,
    SignOut,
    /// Empties the recycle bin.
    EmptyBin,
}

/// The dial driving the Alt+Tab switcher (whichever one Windows has, so a
/// Windhawk Flip 3D shows its own animation): Alt stays held while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchOp {
    Open,
    Next,
    Previous,
    /// Lets go of Alt: the window in front is chosen.
    Pick,
    /// Esc, then lets go: back where you were.
    Cancel,
}

/// Arranging the window in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOp {
    /// Steps through its shapes (small … full screen), keeping where it is.
    Size(i8),
    /// Steps round the places on screen (centre, left, top left …), keeping its shape.
    Move(i8),
    /// Maximised, or back from it.
    Maximize,
    Minimize,
    Close,
    /// One of the ready-made layouts (shape and place together).
    Layout(u8),
    /// Back where it was before layouts were tried on it.
    Restore,
    /// A video popped out of a browser goes back into its tab: the pop-out's
    /// own Back to tab button, which also selects the tab and its window.
    BackToTab,
    /// The pop-out in front closes by its own Close button (Firefox's by
    /// Ctrl+W); a video pauses as it goes.
    ClosePopOut,
    /// Above all the others, or no longer.
    Top,
    /// More or less of it shows, in percent.
    Opacity(i8),
    /// Its program ends at once, after asking: the same again does it.
    End,
    /// Its live picture small in a corner, or away again.
    Pip,
    /// Every window at once, in rows.
    All,
}

/// A quick timer, a stopwatch and the focus timer, each a live activity on
/// the island.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockOp {
    /// A quick timer of this many minutes; again while one runs adds them.
    Countdown(u16),
    /// Stops the quick timer (or puts away one that's done).
    CountdownStop,
    /// Starts the stopwatch, or pauses it, or goes on.
    Stopwatch,
    /// Stops the stopwatch and clears it.
    StopwatchStop,
    /// Minutes more on the focus timer (its activity's +5 min); one that's
    /// done starts again from now. The knob sets it with `Action::Timer`.
    Focus(u16),
    /// Stops the focus timer (or puts away one that's done).
    FocusStop,
}

/// Keeping the PC awake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AwakeOp {
    /// On for as long as Settings says, or off.
    Toggle,
    /// On until you turn it off.
    On,
    Off,
    /// On for this many minutes from now.
    For(u16),
    /// This many minutes longer.
    More(u16),
    /// While this program runs, by its file name; none is the app in front.
    While(Option<String>),
}

/// The longest it's kept awake for by the clock, in minutes.
pub const MOST_AWAKE_MINUTES: u16 = 24 * 60;

/// `awake:toggle`, `on`, `off`, minutes, `more:60`, `app` (the one in front) or `app:blender.exe`.
fn parse_awake(arg: &str) -> Result<AwakeOp, String> {
    let minutes = |n: &str| n.parse::<u16>().ok().filter(|n| (1..=MOST_AWAKE_MINUTES).contains(n)).ok_or(format!("bad keep awake minutes \"{n}\" (1 to {MOST_AWAKE_MINUTES}; or toggle, on, off, app)"));
    Ok(match arg.split_once(':') {
        Some(("app", exe)) if !exe.trim().is_empty() => AwakeOp::While(Some(exe.trim().to_string())),
        Some(("more", n)) => AwakeOp::More(minutes(n)?),
        _ => match arg {
            "" | "toggle" => AwakeOp::Toggle,
            "on" => AwakeOp::On,
            "off" => AwakeOp::Off,
            "app" => AwakeOp::While(None),
            n => AwakeOp::For(minutes(n)?),
        },
    })
}

/// The longest quick timer, in minutes.
pub const MOST_COUNTDOWN_MINUTES: u16 = 24 * 60;

fn parse_clock(kind: &str, arg: &str) -> Result<ClockOp, String> {
    Ok(match (kind, arg) {
        ("countdown", "stop") => ClockOp::CountdownStop,
        ("countdown", n) => ClockOp::Countdown(n.parse::<u16>().ok().filter(|n| (1..=MOST_COUNTDOWN_MINUTES).contains(n)).ok_or(format!("bad timer minutes \"{n}\" (1 to {MOST_COUNTDOWN_MINUTES}, or stop)"))?),
        (_, "" | "toggle") => ClockOp::Stopwatch,
        (_, "stop") => ClockOp::StopwatchStop,
        (_, other) => return Err(format!("unknown stopwatch action \"{other}\" (toggle, stop)")),
    })
}

/// The wallpaper switcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallOp {
    /// The picker.
    Pick,
    /// Chooses a folder of wallpapers, and shows one of them.
    Folder,
    /// The next wallpaper.
    Next,
    /// The wallpaper before it.
    Previous,
    /// Any other picture.
    Random,
    /// Keep the wallpaper shown: rotation pauses until it's asked again.
    Keep,
    /// Never show this wallpaper again (rotation and the picker), and move on.
    Never,
    /// The wallpaper shown before, from any source.
    Back,
}

/// Windows' virtual desktops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopOp {
    /// A new desktop, switched to.
    New,
    /// Closes the desktop in front; its windows go to the one beside it.
    Close,
    /// The next (1) or previous (-1) desktop.
    Step(i8),
    /// Desktop N, from 0.
    Go(u8),
    /// The window in front to another desktop; `follow` goes with it.
    Move { to: DeskTo, follow: bool },
    /// The window in front on every desktop, or back to this one.
    Pin,
    /// The Desktops panel on the dock.
    Panel,
}

/// Where a window goes: the desktop beside this one, desktop N, or a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeskTo {
    Step(i8),
    At(u8),
    New,
}

/// Project Night Sky's own overlays and windows, from the dial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayOp {
    /// The dock: the dial moves round it and its panels.
    Dock,
    /// The dashboard: the dial goes through its panes.
    Dashboard,
    /// Opens what's on the island to its full detail, or lets it go small again.
    Expand,
    /// Puts the activity in the bubble in front.
    Swap,
    /// The Settings app.
    Settings,
    /// Project Night Sky's own Start: from the dial, the dial then drives it.
    Start,
    /// Looks up the words selected in the app in front (or the word at the
    /// caret) in the browser, with quick lookup on.
    Lookup,
    /// Shows or hides the hardware monitor on the island.
    Monitor,
    /// Hides what lasts on the island, or shows it again (with nothing
    /// there, the time for a moment).
    Island,
    /// Everything in plain Graphite, for a look that can't be read; again,
    /// your own look is back.
    Plain,
    /// What was copied, to paste again.
    Clipboard,
    /// The shortcuts of the app in front, Project Night Sky's and the dial's.
    Keys,
}

/// Something Project Night Sky does in response to a gesture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Explicitly does nothing (blocks an inherited binding).
    None,
    /// Presses keys in order and releases them in reverse (a shortcut).
    Keys(Vec<u16>),
    Text(String),
    /// Changes volume by `delta` percent.
    Volume { target: AudioTarget, delta: i8 },
    Mute(AudioTarget),
    MicToggle,
    /// Mouse wheel; 120 is one classic notch, smaller values scroll smoothly.
    Scroll { horizontal: bool, delta: i32 },
    /// Jumps the playing media by this many seconds (through Windows media controls).
    Seek(i32),
    /// Opens a program, file or URL.
    Run(String),
    /// Pauses Project Night Sky and hands the dial back to its stored shortcuts.
    HandBack,
    /// Sets the knob's haptic click strength.
    ClickStrength(u8),
    Media(MediaOp),
    /// Screen brightness by `delta` percent (laptop panel and DDC/CI monitors).
    Brightness(i8),
    /// Focus timer: adds minutes to the timer being set (it starts on its own).
    Timer(i32),
    /// Handled by a connection: `vscode`, `browser`, `obs`, `govee`,
    /// `signalrgb`, `script` or `exec` (see docs/INTEGRATIONS.md).
    Plugin { kind: String, arg: String },
    System(SystemOp),
    Switch(SwitchOp),
    /// Brings an open window of this app to the front, or opens it: a path,
    /// a shortcut or `shell:AppsFolder\<app id>`.
    Launch(String),
    /// Desktop picture: this file, or `None` for a random one from the
    /// wallpaper folders.
    Wallpaper(Option<String>),
    /// The wallpaper picker, or the next, previous or a random picture
    /// from the wallpaper folders, with a transition.
    Wall(WallOp),
    /// Use this wallpaper set (by name): its rotation, and a picture from it now.
    WallSet(String),
    /// Makes a sound device (by endpoint id) the default output.
    Output(String),
    /// Connects a Bluetooth audio device by name, or lets it go.
    AudioDevice { name: String, connect: bool },
    /// Several actions in a row (a menu's access keys, a reply typed and sent).
    Steps(Vec<Action>),
    Window(WindowOp),
    /// Moves the mouse pointer by this many pixels.
    Pointer { dx: i32, dy: i32 },
    /// A mouse click where the pointer is (`right` for the right button).
    Click { right: bool },
    Overlay(OverlayOp),
    Desktop(DesktopOp),
    Clock(ClockOp),
    Awake(AwakeOp),
    /// Copies the sign-in code on the island.
    CopyCode,
    Widgets(WidgetsOp),
    /// The menu for what's selected in File Explorer or on the desktop:
    /// `menu:context`.
    ContextMenu,
    /// A window of Night Sky Files: `files:open`, or on a folder,
    /// `files:open:D:\Pictures`.
    Files(Option<String>),
}

/// Desktop widgets: `widgets:edit` opens the editor, `widgets:curtain`
/// draws the privacy curtain over them or takes it away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetsOp {
    Edit,
    Curtain,
    /// The idle screen, now.
    Idle,
}

impl Action {
    /// What sort of action this is, for the log. Says nothing of what it holds:
    /// text is what you typed, and paths and keys are yours as well.
    pub fn kind(&self) -> &'static str {
        match self {
            Action::None => "none",
            Action::Keys(_) => "keys",
            Action::Text(_) => "text",
            Action::Volume { .. } => "volume",
            Action::Mute(_) => "mute",
            Action::MicToggle => "microphone",
            Action::Scroll { .. } => "scroll",
            Action::Seek(_) => "seek",
            Action::Run(_) => "run",
            Action::HandBack => "hand back",
            Action::ClickStrength(_) => "click strength",
            Action::Media(_) => "media",
            Action::Brightness(_) => "brightness",
            Action::Timer(_) => "timer",
            Action::Plugin { .. } => "plugin",
            Action::System(_) => "system",
            Action::Switch(_) => "switch",
            Action::Launch(_) => "launch",
            Action::Wallpaper(_) | Action::Wall(_) | Action::WallSet(_) => "wallpaper",
            Action::Output(_) => "output",
            Action::AudioDevice { .. } => "audio",
            Action::Steps(_) => "steps",
            Action::Window(_) => "window",
            Action::Pointer { .. } => "pointer",
            Action::Click { .. } => "click",
            Action::Overlay(_) => "overlay",
            Action::Desktop(_) => "desktop",
            Action::Clock(_) => "clock",
            Action::Awake(_) => "awake",
            Action::CopyCode => "code",
            Action::Widgets(_) => "widgets",
            Action::ContextMenu => "menu",
            Action::Files(_) => "files",
        }
    }

    /// Whether this may run while the PC is locked: sound and nothing else.
    pub fn runs_while_locked(&self) -> bool {
        match self {
            Action::None | Action::Volume { .. } | Action::Mute(_) | Action::Media(_) | Action::Seek(_) => true,
            // These let go of Alt, which must not stay held.
            Action::Switch(SwitchOp::Pick | SwitchOp::Cancel) => true,
            // The media and volume keys.
            Action::Keys(keys) => matches!(keys.as_slice(), [0xAD..=0xB3]),
            Action::Steps(steps) => steps.iter().all(Action::runs_while_locked),
            _ => false,
        }
    }

    /// This action as the trace may show it: with no typed text in it.
    pub fn without_text(&self) -> Action {
        match self {
            Action::Text(_) => Action::Text("...".into()),
            Action::Steps(steps) => Action::Steps(steps.iter().map(Action::without_text).collect()),
            other => other.clone(),
        }
    }
}

/// `desktop:new`, `close`, `next`, `previous`, `go:N` (from 1), `move:next|previous|N|new`
/// (the window in front, following it), `send:...` (without following), `pin`, `panel`.
fn parse_desktop(arg: &str) -> Result<DesktopOp, String> {
    let to = |s: &str| -> Result<DeskTo, String> {
        Ok(match s {
            "next" => DeskTo::Step(1),
            "previous" => DeskTo::Step(-1),
            "new" => DeskTo::New,
            n => DeskTo::At(n.parse::<u8>().ok().and_then(|n| n.checked_sub(1)).ok_or(format!("bad desktop \"{n}\" (next, previous, new or a number from 1)"))?),
        })
    };
    Ok(match arg.split_once(':') {
        Some(("go", n)) => match to(n)? {
            DeskTo::At(n) => DesktopOp::Go(n),
            DeskTo::Step(s) => DesktopOp::Step(s),
            DeskTo::New => DesktopOp::New,
        },
        Some(("move", t)) => DesktopOp::Move { to: to(t)?, follow: true },
        Some(("send", t)) => DesktopOp::Move { to: to(t)?, follow: false },
        _ => match arg {
            "new" => DesktopOp::New,
            "close" => DesktopOp::Close,
            "next" => DesktopOp::Step(1),
            "previous" => DesktopOp::Step(-1),
            "pin" => DesktopOp::Pin,
            "panel" => DesktopOp::Panel,
            _ => return Err(format!("unknown desktop action \"{arg}\" (new, close, next, previous, go:N, move:..., send:..., pin, panel)")),
        },
    })
}

fn target(s: &str) -> AudioTarget {
    match s {
        "" | "focused" => AudioTarget::Focused,
        "master" => AudioTarget::Master,
        "playing" => AudioTarget::Playing,
        "background" => AudioTarget::Background,
        exe => AudioTarget::App(exe.to_string()),
    }
}

fn media(name: &str) -> Result<u16, String> {
    let key = match name {
        "play_pause" => "media_play_pause",
        "next" => "media_next",
        "previous" => "media_previous",
        "stop" => "media_stop",
        "volume_up" | "volume_down" => name,
        "mute" => "volume_mute",
        _ => return Err(format!("unknown media key \"{name}\"")),
    };
    vk(key).ok_or_else(|| format!("unknown media key \"{name}\""))
}

impl Action {
    /// Parses the text form used for key and knob-click slots.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let (kind, arg) = text.split_once(':').unwrap_or((text, ""));
        Ok(match kind {
            "none" => Self::None,
            "keys" => Self::Keys(parse_combo(arg)?),
            "media" if arg.starts_with("seek:") => {
                let secs = &arg[5..];
                Self::Seek(secs.trim_start_matches('+').parse().map_err(|_| format!("bad seek seconds \"{secs}\""))?)
            }
            "media" if arg == "shuffle" => Self::Media(MediaOp::Shuffle),
            "media" if arg == "repeat" => Self::Media(MediaOp::Repeat),
            "media" => Self::Keys(vec![media(arg)?]),
            "brightness" => Self::Brightness(arg.trim_start_matches('+').parse().map_err(|_| format!("bad brightness step \"{arg}\""))?),
            "timer" => Self::Timer(arg.trim_start_matches('+').parse().map_err(|_| format!("bad timer minutes \"{arg}\""))?),
            "text" => Self::Text(arg.to_string()),
            "volume" => {
                let (who, amount) = arg.rsplit_once(':').ok_or("volume needs a target and amount, e.g. volume:master:+5")?;
                let delta = amount.trim_start_matches('+').parse().map_err(|_| format!("bad volume amount \"{amount}\""))?;
                Self::Volume { target: target(who), delta }
            }
            "mute" => Self::Mute(target(arg)),
            "mic" if arg == "toggle" => Self::MicToggle,
            "scroll" => {
                let (axis, amount) = arg.split_once(':').unwrap_or((arg, "120"));
                let delta = amount.parse().map_err(|_| format!("bad scroll amount \"{amount}\""))?;
                Self::Scroll { horizontal: axis == "horizontal", delta }
            }
            "run" if !arg.is_empty() => Self::Run(arg.to_string()),
            "launch" if !arg.is_empty() => Self::Launch(arg.to_string()),
            "wallpaper" if arg == "shuffle" => Self::Wallpaper(None),
            "wallpaper" if arg == "pick" => Self::Wall(WallOp::Pick),
            "wallpaper" if arg == "folder" => Self::Wall(WallOp::Folder),
            "wallpaper" if arg == "next" => Self::Wall(WallOp::Next),
            "wallpaper" if arg == "previous" || arg == "prev" => Self::Wall(WallOp::Previous),
            "wallpaper" if arg == "random" => Self::Wall(WallOp::Random),
            "wallpaper" if arg == "keep" => Self::Wall(WallOp::Keep),
            "wallpaper" if arg == "never" => Self::Wall(WallOp::Never),
            "wallpaper" if arg == "back" => Self::Wall(WallOp::Back),
            "wallpaper" if arg.starts_with("set:") && !arg[4..].trim().is_empty() => Self::WallSet(arg[4..].trim().to_string()),
            "wallpaper" if !arg.is_empty() => Self::Wallpaper(Some(arg.to_string())),
            "output" if !arg.is_empty() => Self::Output(arg.to_string()),
            "audio" if arg.starts_with("connect:") => Self::AudioDevice { name: arg["connect:".len()..].to_string(), connect: true },
            "audio" if arg.starts_with("disconnect:") => Self::AudioDevice { name: arg["disconnect:".len()..].to_string(), connect: false },
            "countdown" | "stopwatch" => Self::Clock(parse_clock(kind, arg)?),
            "awake" => Self::Awake(parse_awake(arg)?),
            "code" if arg == "copy" => Self::CopyCode,
            "nightsky" => match arg {
                "handback" => Self::HandBack,
                "dock" => Self::Overlay(OverlayOp::Dock),
                "dashboard" => Self::Overlay(OverlayOp::Dashboard),
                "expand" => Self::Overlay(OverlayOp::Expand),
                "swap" => Self::Overlay(OverlayOp::Swap),
                "settings" => Self::Overlay(OverlayOp::Settings),
                "start" => Self::Overlay(OverlayOp::Start),
                "lookup" => Self::Overlay(OverlayOp::Lookup),
                "monitor" => Self::Overlay(OverlayOp::Monitor),
                "island" => Self::Overlay(OverlayOp::Island),
                "plain" => Self::Overlay(OverlayOp::Plain),
                "clipboard" => Self::Overlay(OverlayOp::Clipboard),
                "keys" => Self::Overlay(OverlayOp::Keys),
                _ => return Err(format!("unknown nightsky action \"{arg}\" (handback, dock, dashboard, expand, swap, settings, start)")),
            },
            "vscode" | "browser" | "obs" | "govee" | "signalrgb" | "script" | "exec" | "activity" if !arg.is_empty() => {
                Self::Plugin { kind: kind.to_string(), arg: arg.to_string() }
            }
            // A mod's command: `mod:<id>:<name>[:input]`, its `command` event.
            "mod" => match arg.split_once(':') {
                Some((id, rest)) if crate::mods::valid_id(id) && !rest.is_empty() => Self::Plugin { kind: kind.to_string(), arg: arg.to_string() },
                _ => return Err(format!("a mod's command is mod:<mod id>:<name>, not \"{text}\"")),
            },
            "system" => Self::System(match arg {
                "lock" => SystemOp::Lock,
                "sleep" => SystemOp::Sleep,
                "restart" => SystemOp::Restart,
                "shutdown" => SystemOp::ShutDown,
                "signout" => SystemOp::SignOut,
                "empty_bin" => SystemOp::EmptyBin,
                _ => return Err(format!("unknown system action \"{arg}\" (lock, sleep, restart, shutdown, signout, empty_bin)")),
            }),
            "window" => {
                let step = |s: &str| s.trim_start_matches('+').parse::<i8>().map_err(|_| format!("bad window step \"{s}\""));
                Self::Window(match arg.split_once(':') {
                    Some(("size", n)) => WindowOp::Size(step(n)?),
                    Some(("move", n)) => WindowOp::Move(step(n)?),
                    Some(("opacity", n)) => WindowOp::Opacity(step(n)?),
                    Some(("layout", n)) => WindowOp::Layout(n.parse().map_err(|_| format!("bad layout \"{n}\""))?),
                    _ => match arg {
                        "maximize" => WindowOp::Maximize,
                        "minimize" => WindowOp::Minimize,
                        "close" => WindowOp::Close,
                        "restore" => WindowOp::Restore,
                        "back_to_tab" => WindowOp::BackToTab,
                        "close_pop_out" => WindowOp::ClosePopOut,
                        "top" => WindowOp::Top,
                        "end" => WindowOp::End,
                        "pip" => WindowOp::Pip,
                        "all" => WindowOp::All,
                        _ => return Err(format!("unknown window action \"{arg}\" (size:±1, move:±1, opacity:±10, top, pip, all, end, maximize, minimize, close, back_to_tab, close_pop_out)")),
                    },
                })
            }
            "desktop" => Self::Desktop(parse_desktop(arg)?),
            "widgets" => Self::Widgets(match arg {
                "edit" => WidgetsOp::Edit,
                "curtain" => WidgetsOp::Curtain,
                "idle" => WidgetsOp::Idle,
                _ => return Err(format!("unknown widgets action \"{arg}\" (edit, curtain, idle)")),
            }),
            "menu" if arg == "context" => Self::ContextMenu,
            "files" => Self::Files(match arg.split_once(':') {
                Some(("open", folder)) if !folder.trim().is_empty() => Some(folder.trim().to_string()),
                None if arg == "open" => None,
                _ => return Err(format!("files opens a window, files:open, or one on a folder, files:open:D:\\\\Pictures, not \"{text}\"")),
            }),
            "pointer" => {
                let (axis, amount) = arg.split_once(':').ok_or("pointer needs an axis and pixels, e.g. pointer:x:+16")?;
                let px: i32 = amount.trim_start_matches('+').parse().map_err(|_| format!("bad pointer pixels \"{amount}\""))?;
                if axis == "y" { Self::Pointer { dx: 0, dy: px } } else { Self::Pointer { dx: px, dy: 0 } }
            }
            "click" => Self::Click { right: arg == "right" },
            "strength" => Self::ClickStrength(arg.parse().map_err(|_| format!("bad strength \"{arg}\" (0-255)"))?),
            _ => return Err(format!("unknown action \"{text}\"")),
        })
    }

    /// Parses a knob-turn preset into its (left, right) actions:
    /// `volume:<target>[:step]`, `scroll[:vertical|horizontal][:amount]`, `none`.
    pub fn parse_turn(text: &str) -> Result<(Self, Self), String> {
        let text = text.trim();
        let mut parts = text.split(':');
        match parts.next().unwrap_or("") {
            "none" => Ok((Self::None, Self::None)),
            // A mod's command, turned: its `command` event gets -1 or +1.
            "mod" => {
                let (id, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                if !crate::mods::valid_id(id) || name.is_empty() {
                    return Err(format!("a mod's knob preset is mod:<mod id>:<name>, not \"{text}\""));
                }
                let plugin = |step: &str| Self::Plugin { kind: "mod".into(), arg: format!("{id}:{name}:{step}") };
                Ok((plugin("-1"), plugin("+1")))
            }
            "browser" | "govee" | "script" => {
                let plugin = |arg: String| Self::Plugin { kind: text.split(':').next().unwrap_or_default().to_string(), arg };
                let what = parts.next().unwrap_or("");
                let pair = |step: &str| (plugin(format!("{what}:-{step}")), plugin(format!("{what}:+{step}")));
                match (text.split(':').next(), what) {
                    (Some("browser"), "seek") => Ok(pair(parts.next().unwrap_or("5"))),
                    (Some("browser"), "speed") => Ok(pair(parts.next().unwrap_or("0.25"))),
                    (Some("browser"), "chapter") => Ok(pair("1")),
                    (Some("govee"), "brightness" | "temperature") => Ok(pair(parts.next().unwrap_or("10"))),
                    (Some("script"), name) if !name.is_empty() => Ok(pair("1")),
                    _ => Err(format!("unknown knob preset \"{text}\"")),
                }
            }
            "seek" => {
                let secs: i32 = parts.next().map_or(Ok(5), str::parse).map_err(|_| format!("bad seek seconds in \"{text}\""))?;
                Ok((Self::Seek(-secs), Self::Seek(secs)))
            }
            "volume" => {
                let who = target(parts.next().unwrap_or(""));
                let step: i8 = parts.next().map_or(Ok(2), str::parse).map_err(|_| format!("bad volume step in \"{text}\""))?;
                Ok((Self::Volume { target: who.clone(), delta: -step }, Self::Volume { target: who, delta: step }))
            }
            "scroll" => {
                let horizontal = parts.next() == Some("horizontal");
                let amount: i32 = parts.next().map_or(Ok(120), str::parse).map_err(|_| format!("bad scroll amount in \"{text}\""))?;
                // Turning right scrolls down (or right), as on a mouse wheel.
                let sign = if horizontal { 1 } else { -1 };
                Ok((Self::Scroll { horizontal, delta: -sign * amount }, Self::Scroll { horizontal, delta: sign * amount }))
            }
            _ => Err(format!("unknown knob preset \"{text}\" (use volume, scroll, seek, none, or {{ left = …, right = … }})")),
        }
    }

    /// Left and right of a single action used on the knob: the same step in
    /// both directions where it has one (volume, scroll, seek, brightness).
    pub fn as_turn(&self) -> (Self, Self) {
        match self {
            Self::Volume { target, delta } => (Self::Volume { target: target.clone(), delta: -delta.abs() }, Self::Volume { target: target.clone(), delta: delta.abs() }),
            Self::Scroll { horizontal, delta } => (Self::Scroll { horizontal: *horizontal, delta: -delta }, Self::Scroll { horizontal: *horizontal, delta: *delta }),
            Self::Seek(s) => (Self::Seek(-s.abs()), Self::Seek(s.abs())),
            Self::Brightness(d) => (Self::Brightness(-d.abs()), Self::Brightness(d.abs())),
            Self::Wall(WallOp::Next | WallOp::Previous) => (Self::Wall(WallOp::Previous), Self::Wall(WallOp::Next)),
            other => (Self::None, other.clone()),
        }
    }

    /// An amount, which a spin can make bigger; anything else is a step.
    pub fn is_amount(&self) -> bool {
        matches!(
            self,
            Self::Volume { .. } | Self::Scroll { .. } | Self::Seek(_) | Self::Brightness(_) | Self::Timer(_) | Self::Pointer { .. }
        )
    }

    /// The action scaled by `gain` (1 for one notch, more when spinning).
    /// Amounts are rounded; anything else repeats a whole number of times.
    pub fn scaled(&self, gain: f32) -> Vec<Self> {
        let by = |n: i32| (n as f32 * gain).round() as i32;
        match self {
            Self::Volume { target, delta } => {
                vec![Self::Volume { target: target.clone(), delta: by(*delta as i32).clamp(-100, 100) as i8 }]
            }
            Self::Scroll { horizontal, delta } => vec![Self::Scroll { horizontal: *horizontal, delta: by(*delta) }],
            Self::Seek(secs) => vec![Self::Seek(by(*secs))],
            Self::Brightness(d) => vec![Self::Brightness(by(*d as i32).clamp(-100, 100) as i8)],
            Self::Timer(m) => vec![Self::Timer(by(*m))],
            Self::Pointer { dx, dy } => vec![Self::Pointer { dx: by(*dx), dy: by(*dy) }],
            // A window steps one shape or place a notch, however fast you turn.
            Self::Window(_) => vec![self.clone()],
            Self::None => vec![],
            other => vec![other.clone(); (gain.round() as usize).max(1)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sound_runs_on_a_locked_pc() {
        for allowed in ["volume:master:+2", "mute", "media:next", "media:play_pause", "media:seek:+10", "media:shuffle"] {
            assert!(Action::parse(allowed).unwrap().runs_while_locked(), "{allowed}");
        }
        for held in ["run:notepad.exe", "launch:notepad.exe", "exec:cmd /c dir", "script:date", "window:close", "system:shutdown", "keys:ctrl+c", "text:hello", "scroll:+120"] {
            assert!(!Action::parse(held).unwrap().runs_while_locked(), "{held}");
        }
        assert!(!Action::Steps(vec![Action::Keys(vec![0xB3]), Action::Run("x".into())]).runs_while_locked());
    }

    #[test]
    fn typed_text_stays_out_of_what_is_shown() {
        let typed = Action::Steps(vec![Action::Text("my secret".into()), Action::Keys(vec![0x0D])]);
        assert_eq!(typed.kind(), "steps");
        assert_eq!(Action::Text("my secret".into()).kind(), "text");
        assert!(!format!("{:?}", typed.without_text()).contains("secret"));
        assert_eq!(Action::Keys(vec![0x0D]).without_text(), Action::Keys(vec![0x0D]));
    }

    #[test]
    fn parses_slot_actions() {
        assert_eq!(Action::parse("keys:ctrl+c").unwrap(), Action::Keys(vec![0xA2, 0x43]));
        assert_eq!(Action::parse("media:play_pause").unwrap(), Action::Keys(vec![0xB3]));
        assert_eq!(
            Action::parse("volume:master:+5").unwrap(),
            Action::Volume { target: AudioTarget::Master, delta: 5 }
        );
        assert_eq!(Action::parse("mute:TIDAL.exe").unwrap(), Action::Mute(AudioTarget::App("TIDAL.exe".into())));
        assert_eq!(Action::parse("mic:toggle").unwrap(), Action::MicToggle);
        assert_eq!(Action::parse("run:https://example.com").unwrap(), Action::Run("https://example.com".into()));
        assert_eq!(Action::parse("nightsky:handback").unwrap(), Action::HandBack);
        assert_eq!(Action::parse("nightsky:dock").unwrap(), Action::Overlay(OverlayOp::Dock));
        assert_eq!(Action::parse("nightsky:dashboard").unwrap(), Action::Overlay(OverlayOp::Dashboard));
        assert_eq!(Action::parse("nightsky:expand").unwrap(), Action::Overlay(OverlayOp::Expand));
        assert_eq!(Action::parse("nightsky:swap").unwrap(), Action::Overlay(OverlayOp::Swap));
        assert_eq!(Action::parse("nightsky:settings").unwrap(), Action::Overlay(OverlayOp::Settings));
        assert_eq!(Action::parse("nightsky:start").unwrap(), Action::Overlay(OverlayOp::Start));
        assert_eq!(Action::parse("nightsky:lookup").unwrap(), Action::Overlay(OverlayOp::Lookup));
        assert_eq!(Action::parse("nightsky:monitor").unwrap(), Action::Overlay(OverlayOp::Monitor));
        assert_eq!(Action::parse("nightsky:island").unwrap(), Action::Overlay(OverlayOp::Island));
        assert_eq!(Action::parse("nightsky:plain").unwrap(), Action::Overlay(OverlayOp::Plain));
        assert_eq!(Action::parse("nightsky:clipboard").unwrap(), Action::Overlay(OverlayOp::Clipboard));
        assert_eq!(Action::parse("nightsky:keys").unwrap(), Action::Overlay(OverlayOp::Keys));
        assert!(Action::parse("nightsky:starts").unwrap_err().contains("start)"), "the error lists it");
        assert!(Action::parse("nightsky:explode").is_err());
        assert!(!Action::parse("nightsky:dock").unwrap().runs_while_locked());
        assert_eq!(Action::parse("media:seek:-10").unwrap(), Action::Seek(-10));
        assert_eq!(Action::parse("media:shuffle").unwrap(), Action::Media(MediaOp::Shuffle));
        assert_eq!(Action::parse("brightness:-5").unwrap(), Action::Brightness(-5));
        assert_eq!(Action::parse("volume:background:+2").unwrap(), Action::Volume { target: AudioTarget::Background, delta: 2 });
        assert_eq!(Action::parse("system:shutdown").unwrap(), Action::System(SystemOp::ShutDown));
        assert_eq!(Action::parse("volume:playing:+4").unwrap(), Action::Volume { target: AudioTarget::Playing, delta: 4 });
        assert_eq!(Action::parse("launch:shell:AppsFolder\\App!Id").unwrap(), Action::Launch("shell:AppsFolder\\App!Id".into()));
        assert_eq!(Action::parse("wallpaper:shuffle").unwrap(), Action::Wallpaper(None));
        assert_eq!(Action::parse("wallpaper:pick").unwrap(), Action::Wall(WallOp::Pick));
        assert_eq!(Action::parse("widgets:edit").unwrap(), Action::Widgets(WidgetsOp::Edit));
        assert_eq!(Action::parse("widgets:curtain").unwrap(), Action::Widgets(WidgetsOp::Curtain));
        assert_eq!(Action::parse("menu:context").unwrap(), Action::ContextMenu);
        assert!(Action::parse("menu:other").is_err() && !Action::ContextMenu.runs_while_locked());
        assert!(Action::parse("widgets:dance").is_err());
        assert_eq!(Action::parse("files:open").unwrap(), Action::Files(None));
        assert_eq!(Action::parse(r"files:open:D:\My pictures").unwrap(), Action::Files(Some(r"D:\My pictures".into())));
        assert!(Action::parse("files:close").is_err() && Action::parse("files").is_err());
        assert_eq!(Action::parse("wallpaper:folder").unwrap(), Action::Wall(WallOp::Folder));
        assert_eq!(Action::parse("wallpaper:next").unwrap(), Action::Wall(WallOp::Next));
        assert_eq!(Action::parse("wallpaper:previous").unwrap(), Action::Wall(WallOp::Previous));
        assert_eq!(Action::parse("wallpaper:random").unwrap(), Action::Wall(WallOp::Random));
        assert_eq!(Action::parse("wallpaper:keep").unwrap(), Action::Wall(WallOp::Keep));
        assert_eq!(Action::parse("wallpaper:never").unwrap(), Action::Wall(WallOp::Never));
        assert_eq!(Action::parse("wallpaper:back").unwrap(), Action::Wall(WallOp::Back));
        assert_eq!(Action::parse("wallpaper:set:Calm evenings").unwrap(), Action::WallSet("Calm evenings".into()));
        assert_eq!(Action::parse("wallpaper:set:").unwrap(), Action::Wallpaper(Some("set:".into())), "no name: as before");
        assert_eq!(Action::parse("wallpaper:next").unwrap().as_turn(), (Action::Wall(WallOp::Previous), Action::Wall(WallOp::Next)));
        assert_eq!(Action::parse("window:size:+1").unwrap(), Action::Window(WindowOp::Size(1)));
        assert_eq!(Action::parse("desktop:new").unwrap(), Action::Desktop(DesktopOp::New));
        assert_eq!(Action::parse("desktop:go:2").unwrap(), Action::Desktop(DesktopOp::Go(1)));
        assert_eq!(Action::parse("desktop:previous").unwrap(), Action::Desktop(DesktopOp::Step(-1)));
        assert_eq!(Action::parse("desktop:move:next").unwrap(), Action::Desktop(DesktopOp::Move { to: DeskTo::Step(1), follow: true }));
        assert_eq!(Action::parse("desktop:send:3").unwrap(), Action::Desktop(DesktopOp::Move { to: DeskTo::At(2), follow: false }));
        assert_eq!(Action::parse("desktop:move:new").unwrap(), Action::Desktop(DesktopOp::Move { to: DeskTo::New, follow: true }));
        assert!(Action::parse("desktop:go:0").is_err());
        assert_eq!(Action::parse("window:move:-1").unwrap(), Action::Window(WindowOp::Move(-1)));
        assert_eq!(Action::parse("window:back_to_tab").unwrap(), Action::Window(WindowOp::BackToTab));
        assert_eq!(Action::parse("window:close_pop_out").unwrap(), Action::Window(WindowOp::ClosePopOut));
        assert_eq!(Action::parse("window:top").unwrap(), Action::Window(WindowOp::Top));
        assert_eq!(Action::parse("window:pip").unwrap(), Action::Window(WindowOp::Pip));
        assert_eq!(Action::parse("window:end").unwrap(), Action::Window(WindowOp::End));
        assert_eq!(Action::parse("window:opacity:-10").unwrap(), Action::Window(WindowOp::Opacity(-10)));
        assert_eq!(Action::parse("pointer:y:+16").unwrap(), Action::Pointer { dx: 0, dy: 16 });
        assert_eq!(Action::parse("system:empty_bin").unwrap(), Action::System(SystemOp::EmptyBin));
        assert_eq!(Action::parse("wallpaper:E:\\b\\a.jpg").unwrap(), Action::Wallpaper(Some("E:\\b\\a.jpg".into())));
        assert!(Action::parse("explode").is_err());
    }

    #[test]
    fn parses_the_quick_timer_and_the_stopwatch() {
        assert_eq!(Action::parse("countdown:5").unwrap(), Action::Clock(ClockOp::Countdown(5)));
        assert_eq!(Action::parse("countdown:stop").unwrap(), Action::Clock(ClockOp::CountdownStop));
        assert_eq!(Action::parse("stopwatch").unwrap(), Action::Clock(ClockOp::Stopwatch));
        assert_eq!(Action::parse("stopwatch:toggle").unwrap(), Action::Clock(ClockOp::Stopwatch));
        assert_eq!(Action::parse("stopwatch:stop").unwrap(), Action::Clock(ClockOp::StopwatchStop));
        assert!(Action::parse("countdown:0").is_err());
        assert!(Action::parse("countdown:soon").is_err());
        assert!(Action::parse("stopwatch:lap").is_err());
        assert_eq!(crate::describe(&Action::Clock(ClockOp::Countdown(5))), "Timer 5 min");
        assert_eq!(crate::describe(&Action::Clock(ClockOp::Focus(5))), "Focus timer +5 min");
        assert_eq!(crate::describe(&Action::Clock(ClockOp::FocusStop)), "Stop focus timer");
    }

    #[test]
    fn parses_keep_awake() {
        for (text, op) in [
            ("awake", AwakeOp::Toggle),
            ("awake:toggle", AwakeOp::Toggle),
            ("awake:on", AwakeOp::On),
            ("awake:off", AwakeOp::Off),
            ("awake:120", AwakeOp::For(120)),
            ("awake:more:60", AwakeOp::More(60)),
            ("awake:app", AwakeOp::While(None)),
            ("awake:app:blender.exe", AwakeOp::While(Some("blender.exe".into()))),
        ] {
            assert_eq!(Action::parse(text).unwrap(), Action::Awake(op), "{text}");
        }
        assert_eq!(Action::parse("code:copy").unwrap(), Action::CopyCode);
        assert!(Action::parse("code").is_err());
        for bad in ["awake:0", "awake:1441", "awake:soon", "awake:more:x"] {
            assert!(Action::parse(bad).is_err(), "{bad}");
        }
        assert!(!Action::parse("awake:on").unwrap().runs_while_locked());
        assert_eq!(crate::describe(&Action::Awake(AwakeOp::For(120))), "Keep awake 2 h");
        assert_eq!(crate::describe(&Action::Awake(AwakeOp::For(45))), "Keep awake 45 min");
    }

    #[test]
    fn parses_turn_presets() {
        let (l, r) = Action::parse_turn("volume:focused").unwrap();
        assert_eq!(l, Action::Volume { target: AudioTarget::Focused, delta: -2 });
        assert_eq!(r, Action::Volume { target: AudioTarget::Focused, delta: 2 });
        let (l, r) = Action::parse_turn("scroll:vertical:60").unwrap();
        assert_eq!(l, Action::Scroll { horizontal: false, delta: 60 });
        assert_eq!(r, Action::Scroll { horizontal: false, delta: -60 });
        assert_eq!(Action::parse_turn("seek:10").unwrap(), (Action::Seek(-10), Action::Seek(10)));
        let plugin = |kind: &str, arg: &str| Action::Plugin { kind: kind.into(), arg: arg.into() };
        assert_eq!(Action::parse_turn("browser:seek").unwrap(), (plugin("browser", "seek:-5"), plugin("browser", "seek:+5")));
        assert_eq!(Action::parse_turn("govee:brightness:5").unwrap(), (plugin("govee", "brightness:-5"), plugin("govee", "brightness:+5")));
        assert_eq!(Action::parse("vscode:editor.action.marker.next").unwrap(), plugin("vscode", "editor.action.marker.next"));
    }

    #[test]
    fn locked_the_switcher_can_only_let_go_of_alt() {
        assert!(Action::Switch(SwitchOp::Pick).runs_while_locked());
        assert!(Action::Switch(SwitchOp::Cancel).runs_while_locked());
        assert!(!Action::Switch(SwitchOp::Open).runs_while_locked());
        assert!(!Action::Switch(SwitchOp::Next).runs_while_locked());
        assert!(!Action::Switch(SwitchOp::Previous).runs_while_locked());
    }

    #[test]
    fn scales_for_acceleration() {
        let v = Action::Volume { target: AudioTarget::Master, delta: 2 };
        assert_eq!(v.scaled(3.0), vec![Action::Volume { target: AudioTarget::Master, delta: 6 }]);
        assert_eq!(v.scaled(1.5), vec![Action::Volume { target: AudioTarget::Master, delta: 3 }]);
        assert_eq!(Action::Keys(vec![0x25]).scaled(2.0).len(), 2);
        assert_eq!(Action::Keys(vec![0x25]).scaled(1.2).len(), 1);
    }

    #[test]
    fn a_mods_command_is_a_plugin_action_and_a_knob_preset() {
        assert_eq!(Action::parse("mod:focus-chime:again").unwrap(), Action::Plugin { kind: "mod".into(), arg: "focus-chime:again".into() });
        assert_eq!(Action::parse("mod:focus-chime:jump:3").unwrap(), Action::Plugin { kind: "mod".into(), arg: "focus-chime:jump:3".into() });
        for bad in ["mod:", "mod:focus-chime", "mod:focus-chime:", "mod:../x:go", "mod:X:go"] {
            assert!(Action::parse(bad).is_err(), "{bad}");
        }
        let (left, right) = Action::parse_turn("mod:app-tint:step").unwrap();
        assert_eq!(left, Action::Plugin { kind: "mod".into(), arg: "app-tint:step:-1".into() });
        assert_eq!(right, Action::Plugin { kind: "mod".into(), arg: "app-tint:step:+1".into() });
        assert!(Action::parse_turn("mod:app-tint").is_err());
    }
}
