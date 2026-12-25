//! What the engine asked for: effects on the island, the first-run tour and
//! the rotating rings.

use nightsky_engine::{Action, Effect, ListEntry, Target, TurnKind, WindowOp};
use nightsky_win::brightness::Brightness;
use windows::Win32::UI::WindowsAndMessaging::KillTimer;

use nightsky_ipc::json;

use super::actions::{Ran, arrangement_name};
use super::work::Job;
use super::{App, TIMER_TOUR, locked};
use crate::island::Show;
use crate::media_worker::Job as MediaJob;
use crate::{launch, log, paths, script};

/// A tour step nobody follows ends quietly after this long.
const TOUR_IDLE_MS: u32 = 120_000;

impl App {
    pub(super) fn apply(&mut self, effects: Vec<Effect>) {
        self.tour_check(&effects);
        let place = match self.engine.profile_name() {
            app if app != self.engine.context_name() => format!("{} · {app}", self.engine.context_name()),
            _ => self.engine.context_name().to_string(),
        };
        self.tally.effects(&place, &effects);

        let mut turned = None;
        let mut level = None;
        // A key's name waits for its action: the island says it was done only
        // once it was, and what stood in the way when it was not.
        let mut did: Option<(String, String)> = None;
        // A wheel that closed by choosing fires its item at the island; a cancel just shuts.
        let chose = effects.contains(&Effect::WheelChose);
        let wheel_closed = super::context::touches_wheel(&effects);
        let tracing = self.listened_to("trace");
        for effect in effects {
            if tracing {
                self.broadcast("trace", &json!({ "type": "trace", "profile": self.engine.profile_name(), "text": effect.traced() }));
            }
            match effect {
                Effect::Run(action) => {
                    let name = did.as_ref().map_or_else(|| action_name(&action).to_string(), |(label, _)| label.clone());
                    match self.run(action, did.clone()) {
                        Ran::Done(l) => {
                            if let Some(l) = l {
                                level = Some(l);
                            }
                            if let Some((label, icon)) = did.take() {
                                self.island.show(Show::Did { icon, label });
                            }
                        }
                        Ran::Shown | Ran::Later => did = None,
                        Ran::Failed(reason) => {
                            did = None;
                            self.island.show(Show::Failed { label: name, reason });
                        }
                    }
                }
                Effect::Turned { label, icon, kind, right } => turned = Some((label, icon, kind, right)),
                Effect::Did { label, icon } => {
                    if let Some((label, icon)) = did.replace((label, icon)) {
                        self.island.show(Show::Did { icon, label });
                    }
                }
                Effect::NotNow { label, reason } => self.island.show(Show::Failed { label, reason }),
                Effect::Unavailable { label } => {
                    let app = self.engine.profile_name().to_string();
                    self.island.show(Show::Unavailable { label, app });
                }
                // Nothing can be drawn over an exclusive game or a presentation, and
                // a wheel nobody can see would take the next press.
                Effect::Wheel(_) if crate::fullscreen::busy() => {
                    let closed = self.engine.quiet();
                    self.apply(closed);
                }
                Effect::Wheel(view) => {
                    // The dial takes over from a theme being tried.
                    if std::mem::take(&mut self.trying) {
                        self.repaint();
                    }
                    // Read the screen's brightness early, so its adjuster opens showing it.
                    if view.items.iter().any(|i| i.label == "Brightness") {
                        self.actions.brightness.get_or_insert_with(Brightness::start);
                    }
                    let opened = typing_came_up(&mut self.typing_shown, view.typing.is_some());
                    self.island.show(Show::Wheel(view));
                    // Typing into a password box learns nothing.
                    if opened {
                        self.typing_opened();
                    } else if !self.typing_shown {
                        self.typing_closed();
                    }
                }
                Effect::WheelClosed => {
                    self.typing_shown = false;
                    self.typing_closed();
                    self.island.show(Show::WheelEnd { chosen: chose });
                }
                Effect::WheelChose => {}
                Effect::Placed(place) => self.context_placed(place),
                Effect::ListWanted { name, title } => {
                    if !locked() {
                        self.open_list(&name, &title);
                    }
                }
                Effect::Adjusting { label, icon, action } => {
                    self.actions.adjust_value = self.actions.list_levels.iter().find(|(n, _)| *n == label).map(|(_, v)| v.clone());
                    match action {
                        // What the timer has left; turning sets a new time, a
                        // click without turning leaves it as it is.
                        Action::Timer(_) => {
                            self.actions.timer_draft = None;
                            let minutes = self.timer_left_minutes();
                            self.actions.adjust_value = Some(if minutes == 0 { "off".into() } else { format!("{minutes} min") });
                        }
                        Action::Brightness(_) => {
                            let b = self.actions.brightness.get_or_insert_with(Brightness::start);
                            self.actions.adjust_value = b.level().map(|l| format!("{l}%"));
                        }
                        Action::Window(op @ (WindowOp::Size(_) | WindowOp::Move(_))) => {
                            // The window's shape and place as they are now.
                            self.actions.arranging = nightsky_win::window::front().map(|w| {
                                let (size, place) = nightsky_win::window::current(w);
                                (w, size, place)
                            });
                            let sizing = matches!(op, WindowOp::Size(_));
                            self.actions.adjust_value = self.actions.arranging.map(|(_, size, place)| arrangement_name(size, place, sizing));
                        }
                        _ => {}
                    }
                    self.actions.adjust_detail = self.tab_title(&icon);
                    self.island.show(Show::Adjust { icon, label, value: self.actions.adjust_value.clone(), detail: self.actions.adjust_detail.clone() });
                }
                Effect::AdjustClosed => {
                    self.actions.adjust_detail = None;
                    self.island.show(Show::AdjustEnd);
                    // Say once what the knob does again (a key that ended it
                    // shows its own name over this).
                    if let Some((_, r)) = self.engine.describe(self.engine.context()).into_iter().find(|(name, _)| name == "knob_turn") {
                        self.island.show(Show::Turn { icon: r.icon, label: r.label, right: true });
                    }
                    self.start_focus_timer();
                }
                Effect::Confirm { label, icon, ms } => self.island.show(Show::Confirm { icon, label, until: std::time::Instant::now() + std::time::Duration::from_millis(ms) }),
                Effect::ConfirmClosed => self.island.show(Show::ConfirmEnd),
                Effect::ContextChanged { name, app, .. } => {
                    let label = match &app {
                        Some(app) if app != &name => format!("{name} · {app}"),
                        _ => name.clone(),
                    };
                    // Logged, not shown: the island speaks when you use the dial,
                    // not every time you switch windows.
                    log::info(format!("context: {label}"));
                    self.update_tip();
                }
                Effect::HandBack => {
                    if !locked() {
                        self.pause();
                    }
                }
            }
        }
        if let Some((label, icon)) = did {
            self.island.show(Show::Did { icon, label });
        }
        if let Some((label, icon, kind, right)) = turned {
            self.show_turn(label, icon, kind, right, level);
        }
        // Typing closed having learned something: keep it for next time.
        if let Some(memory) = self.engine.take_typing_memory() {
            if let Err(e) = paths::save_typing(&memory) {
                log::warn(format!("typing: {e}"));
            }
        }
        if wheel_closed {
            self.context_tidy();
        }
        self.sync_feel();
        self.sync_aim();
        self.sync_open_keys();
    }

    /// The tab in front, for a Tabs adjuster in a browser: its page's title.
    pub(super) fn tab_title(&self, icon: &str) -> Option<String> {
        let front = &self.focus.front;
        (icon == "next_tab" && self.engine.is_browser(&front.exe)).then(|| page_title(&front.title)).filter(|t| !t.is_empty())
    }

    /// The window in front changed while the knob moves through tabs: the
    /// island follows the tab.
    pub(super) fn follow_tab(&mut self) {
        let Some((label, icon)) = self.engine.adjusting().map(|(l, i)| (l.to_string(), i.to_string())) else { return };
        let detail = self.tab_title(&icon);
        if detail.is_some() && detail != self.actions.adjust_detail {
            self.actions.adjust_detail = detail.clone();
            self.island.show(Show::Adjust { icon, label, value: self.actions.adjust_value.clone(), detail });
        }
    }

    /// The island for a knob turn: the level it reached, where the track is,
    /// or just what turned.
    fn show_turn(&mut self, label: String, icon: String, kind: TurnKind, right: bool, level: Option<f32>) {
        let show = match kind {
            TurnKind::Volume => match (level, self.sound.own_volume_app.take()) {
                (Some(l), _) => {
                    let muted = self.sound.audio.as_ref().and_then(|a| a.master().ok()).is_some_and(|(_, m)| m);
                    Show::Volume { level: Some(l), muted, label, right, at_limit: l <= 0.0 || l >= 1.0 }
                }
                (None, Some(app)) => Show::Volume { level: None, muted: false, label: format!("{app} volume"), right, at_limit: false },
                (None, None) => Show::Turn { icon, label, right },
            },
            TurnKind::Scrub => {
                // The worker reads the new position and shows it.
                self.sound.worker.send(MediaJob::Scrub { names: self.media_names(), right });
                return;
            }
            TurnKind::Adjust => Show::Adjust { icon, label, value: self.actions.adjust_value.clone(), detail: self.actions.adjust_detail.clone() },
            TurnKind::Scroll | TurnKind::Other => {
                let label = self.window_tools.said.take().map_or(label.clone(), |said| format!("{label} \u{00b7} {said}"));
                Show::Turn { icon, label, right }
            }
        };
        self.island.show(show);
    }

    /// The track that plays now, with its cover, on the island (read by the
    /// media worker, which can wait for the player).
    pub(super) fn show_now_playing(&mut self) {
        self.sound.worker.send(MediaJob::NowPlaying { names: self.media_names() });
    }

    /// Finds what a rotating ring holds and opens it. Most have folders to look
    /// through, which the worker does.
    fn open_list(&mut self, name: &str, title: &str) {
        let entries = match name {
            // The old Wallpaper ring: the picker has taken its place.
            "wallpapers" => {
                let _ = self.wall_pick();
                return;
            }
            "apps" | "games" => {
                self.actions.list_asked += 1;
                let launch = self.engine.config().launch.clone();
                let dock = if name == "apps" && launch.apps.is_empty() { self.dock_launchers() } else { Vec::new() };
                return self.work.send(Job::List { id: self.actions.list_asked, name: name.into(), title: title.into(), launch, dock });
            }
            // Every live activity's buttons.
            "activities" => self.activity_entries(),
            // Every desktop, by name, to go to; then a new one.
            "desktops" => {
                let d = self.desktops_now();
                let mut entries: Vec<ListEntry> = d
                    .list
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        let detail = match x.windows {
                            _ if i == d.current => "Here".to_string(),
                            0 => "Empty".to_string(),
                            1 => "1 window".to_string(),
                            n => format!("{n} windows"),
                        };
                        ListEntry { label: x.title(i), detail, icon: "desktops".into(), art: x.apps.first().cloned(), active: i == d.current, target: Target::Action(Action::Desktop(nightsky_engine::DesktopOp::Go(i as u8))) }
                    })
                    .collect();
                entries.push(ListEntry { label: "New desktop".into(), detail: String::new(), icon: "add".into(), art: None, active: false, target: Target::Action(Action::Desktop(nightsky_engine::DesktopOp::New)) });
                entries
            }
            "layouts" => {
                // The window is remembered as it was when the first layout
                // goes on it (Cancel puts it back): right after picking it in
                // the switcher, it may not be in front yet.
                self.actions.layout_saved = None;
                if nightsky_win::window::front().is_some() { launch::layouts() } else { Vec::new() }
            }
            "sound" => match &self.sound.audio {
                Some(audio) => {
                    let names = |exe: &str| self.app_name(exe);
                    let (mut entries, levels) = launch::sound(audio, names);
                    self.actions.list_levels = levels;
                    let paired = nightsky_win::bt_audio::list().unwrap_or_default();
                    entries.extend(super::audio_devices::connect_entries(paired.iter().map(|d| (d.name.as_str(), d.connected))));
                    entries
                }
                None => Vec::new(),
            },
            other => {
                log::warn(format!("unknown list \"{other}\""));
                Vec::new()
            }
        };
        self.show_list(name, title, entries);
    }

    /// Opens a ring with what it holds, or says where to add things.
    pub(super) fn show_list(&mut self, name: &str, title: &str, entries: Vec<ListEntry>) {
        if entries.is_empty() {
            let hint = match name {
                "apps" => "Pin apps on the dock, or add them in Settings › Wheels › Apps and games",
                "games" => "Add games in Settings › Wheels › Apps and games",
                "activities" => "Nothing going on right now",
                _ => "Nothing to show right now",
            };
            self.island.show(Show::Notice { icon: "info".into(), title: format!("No {}", title.to_lowercase()), text: hint.into() });
            return;
        }
        let undo = (name == "layouts").then_some(Action::Window(WindowOp::Restore));
        let effects = self.engine.open_live_list(title, entries, undo, self.now());
        self.apply(effects);
        self.schedule_tick();
    }

    /// First start: a scripts folder with examples and a hello on the island.
    pub(super) fn welcome(&mut self) {
        let scripts = script::folder();
        if std::fs::create_dir_all(&scripts).is_ok() {
            for (name, text) in script::EXAMPLES {
                let _ = std::fs::write(scripts.join(name), text);
            }
        }
        // Welcome is the way in for everyone, and the installer doesn't open it.
        // The tour is about a dial, so it waits for one.
        log::info("first run: opening Settings");
        self.tour_due = true;
        self.open_settings();
    }

    /// The first-run tour: four steps on the island, each waiting for you to
    /// do it on the dial. `None` ends it (done or ignored).
    pub(super) fn tour_step(&mut self, step: Option<u8>) {
        const STEPS: [(&str, &str, &str); 4] = [
            ("volume", "Turn the knob", "It changes the volume of whatever is playing"),
            ("play", "Click the knob", "Play or pause, in any app"),
            ("wheel", "Hold the lower left key", "Keep holding, turn the knob, then let go"),
            ("apps", "Now the lower right key", "It opens actions for the app in front"),
        ];
        self.tour = step.filter(|s| (*s as usize) < STEPS.len());
        match self.tour {
            Some(s) => {
                let (icon, title, text) = STEPS[s as usize];
                self.island.show(Show::Tour(Some((icon.into(), title.into(), text.into(), s, STEPS.len() as u8))));
                self.later(TIMER_TOUR, TOUR_IDLE_MS);
            }
            None => {
                self.island.show(Show::Tour(None));
                if step.is_some() {
                    self.island.show(Show::Notice { icon: "check".into(), title: "You're set".into(), text: "Everything else is in Project Night Sky settings (click the tray icon)".into() });
                }
                // SAFETY: a timer on our own window.
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_TOUR);
                }
            }
        }
    }

    /// Moves the tour on when what it asked for happened.
    fn tour_check(&mut self, effects: &[Effect]) {
        let Some(step) = self.tour else { return };
        let done = effects.iter().any(|e| match (step, e) {
            (0, Effect::Turned { kind: TurnKind::Volume, .. }) => true,
            (1, Effect::Did { icon, .. }) => icon == "play",
            (2, Effect::WheelClosed) | (3, Effect::WheelClosed) => true,
            _ => false,
        });
        if done {
            self.tour_step(Some(step + 1));
        }
    }
}

/// Notes whether a view is typing; true when typing has only now come up.
fn typing_came_up(shown: &mut bool, typing: bool) -> bool {
    !std::mem::replace(shown, typing) && typing
}

/// A browser window's title without the browser's name: the tab's page, cut
/// short to fit the island. Empty when the title is only the browser's.
pub(super) fn page_title(title: &str) -> String {
    const BROWSERS: [&str; 8] = ["zen", "firefox", "chrome", "edge", "brave", "opera", "vivaldi", "chromium"];
    let is_browser = |s: &str| {
        let s = s.to_lowercase();
        BROWSERS.iter().any(|b| s.contains(b))
    };
    let page = [" \u{2014} ", " \u{2013} ", " - "]
        .iter()
        .filter_map(|sep| title.rfind(sep).map(|at| (at, sep.len())))
        .max_by_key(|(at, _)| *at)
        .filter(|(at, len)| is_browser(&title[at + len..]))
        .map_or(title, |(at, _)| &title[..at])
        .trim();
    if is_browser(page) && page.split_whitespace().count() <= 2 {
        return String::new();
    }
    const MOST: usize = 48;
    if page.chars().count() > MOST {
        format!("{}…", page.chars().take(MOST - 1).collect::<String>().trim_end())
    } else {
        page.to_string()
    }
}

/// What the island calls an action that failed without a key's name (a knob
/// turn, typing).
pub(super) fn action_name(action: &Action) -> &'static str {
    match action {
        Action::Text(_) => "Typing",
        Action::Keys(_) | Action::Steps(_) => "Keys",
        Action::Scroll { .. } => "Scroll",
        Action::Volume { .. } => "Volume",
        Action::Mute(_) => "Mute",
        Action::Seek(_) => "Seek",
        Action::Brightness(_) => "Brightness",
        Action::Pointer { .. } | Action::Click { .. } => "Pointer",
        Action::Window(_) => "Window",
        Action::Switch(_) => "Switch",
        Action::Run(_) | Action::Launch(_) => "Open",
        _ => "That",
    }
}

#[cfg(test)]
mod tests {
    use super::{page_title, typing_came_up};

    #[test]
    fn a_tab_is_named_by_its_page() {
        assert_eq!(page_title("Rust docs \u{2014} Zen Browser"), "Rust docs");
        assert_eq!(page_title("A talk - YouTube \u{2014} Zen Browser"), "A talk - YouTube");
        assert_eq!(page_title("A talk - YouTube - Zen Browser"), "A talk - YouTube");
        assert_eq!(page_title("Inbox - Personal - Microsoft\u{200b} Edge"), "Inbox - Personal");
        assert_eq!(page_title("New Tab - Google Chrome"), "New Tab");
        assert_eq!(page_title("Zen Browser"), "");
        assert_eq!(page_title("Mozilla Firefox"), "");
        assert_eq!(page_title("Plain title"), "Plain title");
        let long = page_title(&format!("{} - Zen Browser", "word ".repeat(30)));
        assert!(long.ends_with('…') && long.chars().count() <= 48, "{long}");
    }

    #[test]
    fn a_view_without_typing_clears_the_flag() {
        let mut shown = false;
        assert!(typing_came_up(&mut shown, true));
        assert!(!typing_came_up(&mut shown, true));
        assert!(!typing_came_up(&mut shown, false));
        assert!(typing_came_up(&mut shown, true));
    }
}
