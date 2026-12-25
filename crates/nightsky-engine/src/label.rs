//! Short human names for actions, shown in the overlay when a profile gives
//! no label of its own.

use crate::action::{Action, AudioTarget, AwakeOp, ClockOp, DeskTo, DesktopOp, MediaOp, OverlayOp, SystemOp, WallOp, WindowOp};
use crate::keys::display;

pub fn describe(action: &Action) -> String {
    match action {
        Action::None => String::new(),
        Action::Keys(keys) if keys.len() == 1 => match keys[0] {
            0xB3 => "Play / pause".into(),
            0xB0 => "Next".into(),
            0xB1 => "Previous".into(),
            0xB2 => "Stop".into(),
            0xAD => "Mute all".into(),
            0xAF => "Volume up".into(),
            0xAE => "Volume down".into(),
            vk => display(vk),
        },
        Action::Keys(keys) => keys.iter().map(|&k| display(k)).collect::<Vec<_>>().join("+"),
        Action::Text(_) => "Type text".into(),
        Action::Volume { target, .. } => volume_name(target),
        Action::Mute(AudioTarget::Master | AudioTarget::Playing) => "Mute all".into(),
        Action::Mute(_) => "Mute app".into(),
        Action::MicToggle => "Microphone".into(),
        Action::Scroll { horizontal: false, .. } => "Scroll".into(),
        Action::Scroll { horizontal: true, .. } => "Scroll sideways".into(),
        Action::Seek(_) => "Seek".into(),
        Action::Run(target) => target.rsplit(['\\', '/']).next().unwrap_or(target).to_string(),
        Action::HandBack => "Pause dial".into(),
        Action::ClickStrength(_) => "Click feel".into(),
        Action::Media(MediaOp::Shuffle) => "Shuffle".into(),
        Action::Media(MediaOp::Repeat) => "Repeat".into(),
        Action::Brightness(_) => "Brightness".into(),
        Action::Timer(_) => "Focus timer".into(),
        Action::Plugin { kind, arg } => plugin_label(kind, arg),
        Action::System(op) => match op {
            SystemOp::Lock => "Lock",
            SystemOp::Sleep => "Sleep",
            SystemOp::Restart => "Restart",
            SystemOp::ShutDown => "Shut down",
            SystemOp::SignOut => "Sign out",
            SystemOp::EmptyBin => "Empty recycle bin",
        }
        .into(),
        Action::Switch(_) => "Switch".into(),
        Action::Launch(path) => path.rsplit(['\\', '/', '!']).next().unwrap_or(path).trim_end_matches(".exe").to_string(),
        Action::Wallpaper(None) => "Shuffle wallpaper".into(),
        Action::Wallpaper(Some(_)) => "Wallpaper".into(),
        Action::Wall(WallOp::Pick) => "Choose wallpaper".into(),
        Action::Wall(WallOp::Folder) => "Choose a wallpaper folder".into(),
        Action::Wall(WallOp::Next) => "Next wallpaper".into(),
        Action::Wall(WallOp::Previous) => "Previous wallpaper".into(),
        Action::Wall(WallOp::Random) => "Random wallpaper".into(),
        Action::Wall(WallOp::Keep) => "Keep wallpaper".into(),
        Action::Wall(WallOp::Never) => "Never show this wallpaper".into(),
        Action::Wall(WallOp::Back) => "Wallpaper before".into(),
        Action::WallSet(name) => format!("Wallpapers: {name}"),
        Action::Output(_) => "Sound output".into(),
        Action::AudioDevice { name, connect: true } => format!("Connect {name}"),
        Action::AudioDevice { name, connect: false } => format!("Disconnect {name}"),
        Action::Steps(steps) => steps.iter().map(describe).find(|s| !s.is_empty()).unwrap_or_default(),
        Action::Window(op) => match op {
            WindowOp::Size(_) => "Size",
            WindowOp::Move(_) => "Position",
            WindowOp::Maximize => "Maximise",
            WindowOp::Minimize => "Minimise",
            WindowOp::Close => "Close window",
            WindowOp::Layout(_) => "Layout",
            WindowOp::Restore => "Back where it was",
            WindowOp::BackToTab => "Back to tab",
            WindowOp::ClosePopOut => "Close pop-out",
            WindowOp::Top => "Keep on top",
            WindowOp::Opacity(_) => "See-through",
            WindowOp::End => "End this program",
            WindowOp::Pip => "Picture in picture",
            WindowOp::All => "All windows",
        }
        .into(),
        Action::Pointer { .. } => "Pointer".into(),
        Action::Click { right: false } => "Click".into(),
        Action::Click { right: true } => "Right click".into(),
        Action::ContextMenu => "Menu for the selection".into(),
        Action::Widgets(crate::WidgetsOp::Edit) => "Edit widgets".into(),
        Action::Widgets(crate::WidgetsOp::Curtain) => "Widget curtain".into(),
        Action::Widgets(crate::WidgetsOp::Idle) => "Idle clock".into(),
        Action::Files(_) => "Files".into(),
        Action::Clock(op) => match op {
            ClockOp::Countdown(n) => format!("Timer {n} min"),
            ClockOp::CountdownStop => "Stop timer".into(),
            ClockOp::Stopwatch => "Stopwatch".into(),
            ClockOp::StopwatchStop => "Stop stopwatch".into(),
            ClockOp::Focus(n) => format!("Focus timer +{n} min"),
            ClockOp::FocusStop => "Stop focus timer".into(),
        },
        Action::CopyCode => "Copy the code".into(),
        Action::Awake(op) => match op {
            AwakeOp::Toggle | AwakeOp::On => "Keep awake".into(),
            AwakeOp::Off => "Let it sleep".into(),
            AwakeOp::For(n) if n % 60 == 0 => format!("Keep awake {} h", n / 60),
            AwakeOp::For(n) => format!("Keep awake {n} min"),
            AwakeOp::More(n) => format!("Keep awake +{n} min"),
            AwakeOp::While(_) => "Awake while it runs".into(),
        },
        Action::Desktop(op) => match op {
            DesktopOp::New => "New desktop".into(),
            DesktopOp::Close => "Close desktop".into(),
            DesktopOp::Step(s) if *s > 0 => "Next desktop".into(),
            DesktopOp::Step(_) => "Previous desktop".into(),
            DesktopOp::Go(n) => format!("Desktop {}", n + 1),
            DesktopOp::Move { to: DeskTo::New, .. } => "To a new desktop".into(),
            DesktopOp::Move { to: DeskTo::Step(s), .. } if *s > 0 => "To the next desktop".into(),
            DesktopOp::Move { to: DeskTo::Step(_), .. } => "To the previous desktop".into(),
            DesktopOp::Move { to: DeskTo::At(n), .. } => format!("To desktop {}", n + 1),
            DesktopOp::Pin => "On every desktop".into(),
            DesktopOp::Panel => "Desktops".into(),
        },
        Action::Overlay(op) => match op {
            OverlayOp::Dock => "Taskbar",
            OverlayOp::Dashboard => "Dashboard",
            OverlayOp::Expand => "Island detail",
            OverlayOp::Swap => "Swap activities",
            OverlayOp::Settings => "Settings",
            OverlayOp::Start => "Start",
            OverlayOp::Lookup => "Look up",
            OverlayOp::Monitor => "Hardware monitor",
            OverlayOp::Island => "Show or hide island",
            OverlayOp::Plain => "Plain look",
            OverlayOp::Clipboard => "Clipboard",
            OverlayOp::Keys => "Shortcuts",
        }
        .into(),
    }
}

fn plugin_label(kind: &str, arg: &str) -> String {
    let what = arg.split(':').next().unwrap_or(arg);
    let word = |s: &str| {
        let mut c = s.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default().replace('_', " ")
    };
    match kind {
        "vscode" => format!("VS Code: {}", arg.rsplit('.').next().unwrap_or(arg)),
        "browser" => word(what),
        "govee" => format!("Lights: {}", word(what)),
        "signalrgb" => format!("RGB: {}", word(what)),
        "obs" => format!("OBS: {}", word(what)),
        "exec" => arg.split_whitespace().next().unwrap_or(arg).rsplit(['\\', '/']).next().unwrap_or(arg).to_string(),
        _ => word(what),
    }
}

fn volume_name(target: &AudioTarget) -> String {
    match target {
        AudioTarget::Playing => "Volume".into(),
        AudioTarget::Master => "Windows volume".into(),
        AudioTarget::Focused => "App volume".into(),
        AudioTarget::App(exe) => format!("{} volume", exe.trim_end_matches(".exe")),
        AudioTarget::Background => "Music volume".into(),
    }
}

/// A name for a knob turn: the right-hand action's, or both when they differ in kind.
pub fn describe_turn(left: &Action, right: &Action) -> String {
    match (left, right) {
        (Action::Volume { target, .. }, _) => volume_name(target),
        (Action::Scroll { .. } | Action::Seek(_) | Action::Plugin { .. }, _) => describe(right),
        _ => {
            let (l, r) = (describe(left), describe(right));
            if l.is_empty() { r } else if r.is_empty() { l } else { format!("{l} / {r}") }
        }
    }
}

/// Default haptic click strength for a turn, by what it does: smooth for
/// continuous things, soft for levels, firm for discrete steps.
pub fn default_feel(right: &Action) -> u8 {
    match right {
        Action::Scroll { .. } => 0,
        Action::Seek(_) => 60,
        Action::Plugin { kind, arg } if kind == "browser" && arg.starts_with("seek") => 60,
        Action::Plugin { kind, .. } if kind == "govee" => 110,
        Action::Volume { .. } => 110,
        Action::Brightness(_) | Action::Window(WindowOp::Opacity(_)) => 110,
        Action::Timer(_) => 220,
        Action::None => 255,
        _ => 220,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::parse_combo;

    #[test]
    fn names_common_actions() {
        assert_eq!(describe(&Action::Keys(vec![0xB3])), "Play / pause");
        assert_eq!(describe(&Action::Keys(parse_combo("win+shift+s").unwrap())), "Win+Shift+S");
        assert_eq!(describe(&Action::MicToggle), "Microphone");
        let up = Action::Volume { target: AudioTarget::Playing, delta: 2 };
        assert_eq!(describe_turn(&up, &up), "Volume");
        let (l, r) = (Action::Keys(parse_combo("shift+f8").unwrap()), Action::Keys(parse_combo("f8").unwrap()));
        assert_eq!(describe_turn(&l, &r), "Shift+F8 / F8");
    }

    #[test]
    fn nightskys_own_start_has_a_name() {
        assert_eq!(describe(&Action::parse("nightsky:start").unwrap()), "Start");
    }

    /// Start is on the Tools wheel's ring next to the dashboard and the
    /// taskbar; the activities, which Start shows too, are one notch in, first
    /// behind More. The System wheel keeps its eight.
    #[test]
    fn the_defaults_put_start_on_the_tools_wheel() {
        use crate::config::{Config, Target};
        let c = Config::defaults();
        let tools = &c.wheels["tools"].items;
        let at = |action: &str| tools.iter().position(|i| i.target == Target::Action(Action::parse(action).unwrap()));
        let start = at("nightsky:start").expect("Start on the Tools wheel");
        assert!(start < 8, "on the ring");
        assert_eq!(Some(start), at("nightsky:dock").map(|dock| dock + 1));
        assert_eq!(tools[start].name(), "Start");
        assert_eq!(tools[start].icon.as_deref(), Some("apps"));
        assert_eq!(tools.iter().position(|i| i.target == Target::List("activities".into())), Some(8));
        assert_eq!(c.wheels["system"].items.len(), 9);
        assert!(!c.wheels["system"].items.iter().any(|i| i.target == Target::Action(Action::parse("nightsky:start").unwrap())));
    }
}
