//! Running actions: what the dial asked for, and how it went.

use std::time::Duration;

use nightsky_engine::{Action, AudioTarget, Context, Hand, MediaOp, OverlayOp, SystemOp, WallOp, WindowOp};
use nightsky_protocol::Command;
use nightsky_win::audio::Audio;
use nightsky_win::brightness::Brightness;
use nightsky_win::{input, power};

use nightsky_ipc::{Value, json};

use super::work::{Job, Said};
use super::{App, TIMER_NOW_PLAYING, locked};
use crate::fullscreen;
use crate::island::{Goal, Show, StartSource};
use crate::log;
use crate::media_worker::Job as MediaJob;

/// Players need a moment after a skip before they report the new track.
const NOW_PLAYING_AFTER_MS: u32 = 650;
/// The longest focus timer, wherever it's set from.
pub(super) const MOST_TIMER_MINUTES: i32 = 240;

/// What an action did: the new level (0..=1) when it changed one; Err when it
/// failed, with why when that is known (empty: `why` says it in general).
pub(super) type Outcome = std::result::Result<Option<f32>, String>;

/// How an action went, for the island.
pub(super) enum Ran {
    /// It worked; the new level (0..=1) when it changed one.
    Done(Option<f32>),
    /// It put its own result on the island (microphone on).
    Shown,
    /// A worker took it and says on the island how it went.
    Later,
    /// It did not happen, and why.
    Failed(String),
}

/// What actions keep between dial events.
#[derive(Default)]
pub(super) struct ActionState {
    pub(super) brightness: Option<Brightness>,
    /// Minutes being set on the focus timer (the timer itself is in clocks.rs).
    pub(super) timer_draft: Option<i32>,
    /// What the last adjuster turn changed, for the island.
    pub(super) adjust_value: Option<String>,
    /// What the adjuster is on: the tab's title while it moves through tabs.
    pub(super) adjust_detail: Option<String>,
    /// Each app's volume as the Sound ring last read it (shown when its
    /// adjuster opens).
    pub(super) list_levels: Vec<(String, String)>,
    /// The window being arranged from the dial: (handle, shape, place).
    pub(super) arranging: Option<(isize, usize, usize)>,
    /// Where the window was before the Layout ring tried layouts on it.
    pub(super) layout_saved: Option<nightsky_win::window::Saved>,
    /// Game guard already logged for the current game.
    guard_logged: bool,
    /// Inside Steps, which go in order: nothing goes off to the worker.
    in_steps: u32,
    /// The last rotating ring asked of the worker.
    pub(super) list_asked: u64,
}

impl App {
    /// Runs one action and says how it went. `did` is the name the island
    /// gives it once it worked (handed on to the workers that finish later).
    pub(super) fn run(&mut self, action: Action, did: Option<(String, String)>) -> Ran {
        let done = |ok: bool| if ok { Ok(None) } else { Err(String::new()) };
        if locked() && !action.runs_while_locked() {
            log::info(format!("held back while locked: {}", action.kind()));
            return Ran::Shown;
        }
        if self.guarded(&action) {
            return Ran::Failed("Held back while a full-screen game runs".into());
        }
        let outcome: Outcome = match &action {
            Action::Keys(keys) if keys[..] == [0xB3] => return self.play_pause(),
            Action::Keys(keys) if keys.len() == 1 && (0xB0..=0xB2).contains(&keys[0]) => {
                let ok = self.media_key(keys[0]);
                if ok && keys[0] != 0xB2 {
                    self.later(TIMER_NOW_PLAYING, NOW_PLAYING_AFTER_MS);
                }
                done(ok)
            }
            Action::Keys(keys) => done(input::combo(keys)),
            Action::Seek(seconds) => done(self.seek(*seconds)),
            Action::Volume { target: AudioTarget::Playing, delta } => self.volume_playing(*delta),
            Action::Volume { target, delta } => self.volume(target, *delta),
            Action::Text(text) => done(input::text(text)),
            Action::Scroll { horizontal, delta } => done(input::wheel_in_front(*horizontal, *delta)),
            Action::Mute(target) => match self.mute(target) {
                // Says which way it went: a toggle alone does not.
                Some(muted) => {
                    let (icon, label) = if muted { ("mute", "Muted") } else { ("volume", "Sound on") };
                    self.island.show(Show::Did { icon: icon.into(), label: label.into() });
                    return Ran::Shown;
                }
                None => Err(String::new()),
            },
            Action::MicToggle => match self.sound.audio.as_ref().map(Audio::mic_toggle) {
                Some(Ok(muted)) => {
                    log::info(if muted { "microphone muted" } else { "microphone on" });
                    let (icon, label) = if muted { ("mic_off", "Microphone off") } else { ("mic", "Microphone on") };
                    self.island.show(Show::Did { icon: icon.into(), label: label.into() });
                    return Ran::Shown;
                }
                _ => Err("No microphone answered".into()),
            },
            Action::AudioDevice { name, connect } => {
                if *connect { self.audio_connect(name) } else { self.audio_disconnect(name) }
                return Ran::Shown;
            }
            Action::Media(op) => {
                let names = self.media_names();
                self.sound.worker.send(if *op == MediaOp::Shuffle { MediaJob::Shuffle { names } } else { MediaJob::Repeat { names } });
                Ok(None)
            }
            Action::Brightness(delta) => {
                let b = self.actions.brightness.get_or_insert_with(Brightness::start);
                b.step(*delta as i32);
                self.actions.adjust_value = b.level().map(|l| format!("{l}%"));
                // The level gives a firm click at 0% and 100%.
                Ok(b.level().map(|l| l as f32 / 100.0))
            }
            Action::Timer(minutes) => {
                let draft = (self.actions.timer_draft.unwrap_or_else(|| self.timer_left_minutes()) + minutes).clamp(0, MOST_TIMER_MINUTES);
                self.actions.timer_draft = Some(draft);
                self.actions.adjust_value = Some(if draft == 0 { "off".into() } else { format!("{draft} min") });
                Ok(None)
            }
            Action::Run(target) => return self.hand_over(Job::Open { target: target.clone(), args: None, said: Said::naming(did, &action) }),
            Action::ClickStrength(value) => {
                self.dial.feel = *value;
                self.device.send(Command::SetMotorStrength(*value));
                Ok(None)
            }
            Action::System(SystemOp::EmptyBin) => return self.hand_over(Job::EmptyBin),
            Action::System(SystemOp::Sleep) => done(self.sleep()),
            Action::System(op) => {
                log::info(format!("power: {op:?}"));
                done(match op {
                    SystemOp::Lock => power::lock(),
                    SystemOp::Sleep => true,
                    SystemOp::Restart => power::restart(),
                    SystemOp::ShutDown => power::shut_down(),
                    SystemOp::SignOut => power::sign_out(),
                    SystemOp::EmptyBin => true,
                })
            }
            Action::Plugin { kind, arg } => return self.plugin(kind, arg, did),
            Action::HandBack | Action::None => Ok(None),
            Action::Switch(op) => done(self.switch_op(*op)),
            Action::Launch(target) => return self.hand_over(Job::Launch { target: target.clone(), said: Said::naming(did, &action) }),
            Action::Wallpaper(None) => return self.everyday_op(crate::everyday::Op::Random),
            // A video or an app's item: the everyday thread makes its still
            // first; the picture path below decodes pictures only.
            Action::Wallpaper(Some(arg)) if crate::everyday::library::not_a_picture(arg) => return self.everyday_op(crate::everyday::Op::Go(arg.clone())),
            Action::Wallpaper(Some(path)) => {
                let at = self.wall_from();
                let job = Job::Wallpaper { path: path.clone(), said: Said::naming(did, &action), wall: self.wall.clone(), at, pressed: std::time::Instant::now() };
                return self.hand_over(job);
            }
            Action::Wall(WallOp::Pick) => return self.wall_pick(),
            Action::Wall(WallOp::Keep) => return self.everyday_op(crate::everyday::Op::Keep),
            Action::Wall(WallOp::Never) => return self.everyday_op(crate::everyday::Op::Never),
            Action::Wall(WallOp::Back) => return self.everyday_op(crate::everyday::Op::Back),
            Action::WallSet(name) => return self.everyday_op(crate::everyday::Op::UseSet(name.clone())),
            // The set in use, or everything the picker shows.
            Action::Wall(WallOp::Next) => return self.everyday_op(crate::everyday::Op::Next),
            Action::Wall(WallOp::Previous) => return self.everyday_op(crate::everyday::Op::Previous),
            Action::Wall(WallOp::Random) => return self.everyday_op(crate::everyday::Op::Random),
            Action::Wall(WallOp::Folder) => return self.wallpaper_folder(None),
            Action::Output(id) => done(self.sound.audio.as_ref().is_some_and(|a| a.set_default_output(id).is_ok())),
            Action::Steps(steps) => {
                // A short pause between steps: a menu opened by Alt, or a box
                // that takes typing, needs a moment to appear.
                let mut failed = None;
                self.actions.in_steps += 1;
                for (i, step) in steps.iter().enumerate() {
                    if i > 0 {
                        std::thread::sleep(Duration::from_millis(70));
                    }
                    if let Ran::Failed(why) = self.run(step.clone(), None) {
                        failed.get_or_insert(why);
                    }
                }
                self.actions.in_steps -= 1;
                failed.map_or(Ok(None), Err)
            }
            Action::Window(WindowOp::BackToTab) => done(self.back_to_tab()),
            Action::Window(WindowOp::ClosePopOut) => done(self.close_pop_out()),
            Action::Window(op) => match self.window_tool(*op) {
                Some(Ok(_)) => return Ran::Shown,
                Some(Err(why)) => Err(why),
                None => done(self.arrange(*op)),
            },
            Action::Desktop(op) => done(self.desktop(*op)),
            Action::Clock(op) => self.clock(*op),
            Action::CopyCode => match self.copy_code() {
                Ok(_) => return Ran::Shown,
                Err(why) => Err(why),
            },
            Action::Awake(op) => match self.keep_awake(op) {
                Ok(_) => return Ran::Shown,
                Err(why) => Err(why),
            },
            Action::Widgets(op) => {
                match op {
                    nightsky_engine::WidgetsOp::Edit => self.edit_widgets(),
                    nightsky_engine::WidgetsOp::Curtain => self.desk.curtain(None),
                    nightsky_engine::WidgetsOp::Idle => crate::desk::idle::turn(),
                }
                done(true)
            }
            Action::ContextMenu => match self.context_for_selection() {
                Ok(()) => return Ran::Shown,
                Err(why) => Err(why),
            },
            Action::Files(path) => self.files_open(path.as_deref(), false).map(|()| None),
            Action::Pointer { dx, dy } => done(input::pointer(*dx, *dy)),
            Action::Click { right } => done(input::click(*right)),
            Action::Overlay(op) => return self.overlay(*op),
        };
        if let (Ok(Some(level)), Action::Volume { target: AudioTarget::App(_), .. }) = (&outcome, &action) {
            self.actions.adjust_value = Some(format!("{:.0}%", level * 100.0));
        }
        match outcome {
            Ok(level) => {
                if let Some(l) = level {
                    self.end_stop(l);
                }
                Ran::Done(level)
            }
            Err(why) => {
                log::warn(format!("action failed: {} {why}", action.kind()));
                Ran::Failed(if why.is_empty() { self.why(&action) } else { why })
            }
        }
    }

    /// Project Night Sky's own overlays, which say what they did by coming up.
    fn overlay(&mut self, op: OverlayOp) -> Ran {
        let config = self.engine.config();
        match op {
            OverlayOp::Dock if !config.island.dock => return Ran::Failed("Project Night Sky's dock is off. Turn it on in Settings › Dock".into()),
            OverlayOp::Dashboard if !config.island.enabled => return Ran::Failed("The island is off. Turn it on in Settings › Island".into()),
            OverlayOp::Dock => self.nav_enter(Goal::Dock),
            OverlayOp::Dashboard => self.nav_enter(Goal::Dashboard),
            OverlayOp::Expand => self.island.show(Show::Expand),
            OverlayOp::Swap => self.island.show(Show::Swap),
            OverlayOp::Settings => self.open_settings(),
            // From the dial it opens, and stays open if it is. From a key or a
            // button the same again puts it away.
            OverlayOp::Start if self.engine.hand() == Hand::Dial => {
                self.start(StartSource::Dial, None, false);
                self.nav_enter(Goal::Start);
            }
            OverlayOp::Start => self.start(StartSource::Asked, None, true),
            OverlayOp::Monitor if !config.island.enabled => return Ran::Failed("The island is off. Turn it on in Settings › Island".into()),
            OverlayOp::Monitor => self.island.show(Show::Monitor(None)),
            OverlayOp::Island if !config.island.enabled => return Ran::Failed("The island is off. Turn it on in Settings › Island".into()),
            OverlayOp::Island => self.island.show(Show::Toggle),
            OverlayOp::Plain => self.plain_look(None),
            OverlayOp::Clipboard => return self.clipboard_panel(),
            OverlayOp::Keys => return self.key_sheet(),
            OverlayOp::Lookup if !config.island.lookup => return Ran::Failed("Quick lookup is off. Turn it on in Settings › Island › What it shows".into()),
            OverlayOp::Lookup => {
                look_up(self.island.clone(), config.island.clone());
                return Ran::Later;
            }
        }
        Ran::Shown
    }

    /// Gives a slow action to the worker. Inside Steps the next step waits for
    /// it, so there it runs in place.
    fn hand_over(&mut self, job: Job) -> Ran {
        if self.actions.in_steps > 0 {
            if let Some(done) = job.run() {
                self.finished(done);
            }
            return Ran::Shown;
        }
        self.work.send(job);
        Ran::Later
    }

    /// What most likely stood in the way of an action that failed without
    /// saying why.
    fn why(&self, action: &Action) -> String {
        if let (Action::Keys(_) | Action::Seek(_), Some(player)) = (action, self.front_player_alone()) {
            return format!("{} doesn't offer this", player.name);
        }
        match action {
            Action::Keys(keys) if keys.len() == 1 && (0xB0..=0xB3).contains(&keys[0]) => "No player answered".into(),
            // Windows drops made-up input aimed at a program run as administrator.
            Action::Keys(_) | Action::Text(_) | Action::Scroll { .. } | Action::Pointer { .. } | Action::Click { .. } => {
                "The app in front didn't take it (it may run as administrator)".into()
            }
            Action::Seek(_) => "Nothing here plays that can seek".into(),
            Action::Volume { target: AudioTarget::App(exe), .. } | Action::Mute(AudioTarget::App(exe)) => format!("{} isn't playing sound", self.app_name(exe)),
            Action::Volume { .. } | Action::Mute(_) => "No sound device answered".into(),
            Action::Switch(_) => "The window switcher didn't open".into(),
            Action::Output(_) => "Windows didn't switch the output".into(),
            Action::Window(WindowOp::Restore) => "Nothing to put back".into(),
            Action::Window(WindowOp::BackToTab | WindowOp::ClosePopOut) => "No pop-out in front, or it has no such button".into(),
            Action::Window(_) => "No window to arrange".into(),
            Action::Desktop(nightsky_engine::DesktopOp::Close) => "There's only one desktop".into(),
            Action::Desktop(nightsky_engine::DesktopOp::Move { .. }) => "No window to move, or no desktop there".into(),
            Action::Desktop(_) => "There's no desktop there".into(),
            Action::System(_) => "Windows didn't allow it".into(),
            _ => "It didn't work".into(),
        }
    }

    /// Actions handled by a connected app or an integration.
    fn plugin(&mut self, kind: &str, arg: &str, did: Option<(String, String)>) -> Ran {
        match kind {
            "vscode" => self.send_to("vscode", json!({ "type": "command", "command": arg })),
            "browser" => {
                let (command, value) = arg.split_once(':').unwrap_or((arg, ""));
                let value: Value = value.trim_start_matches('+').parse::<f64>().map(Value::from).unwrap_or(Value::Null);
                self.send_to("browser", json!({ "type": "command", "command": command, "value": value }))
            }
            "obs" | "govee" | "signalrgb" | "exec" => {
                let mut settings = self.engine.integrations().clone();
                // Settings keeps it in Credential Manager; an older file may still have it.
                if kind == "obs" && settings.obs.password.is_empty() {
                    settings.obs.password = nightsky_win::credential::read(nightsky_win::credential::OBS).unwrap_or_default();
                }
                self.integrations.run(kind, arg, &settings, did);
                Ran::Later
            }
            // A button on a live activity, from the dial's ring: "id\nlabel".
            "activity" => {
                if let Some((id, label)) = arg.rsplit_once('\n') {
                    self.act_named(id, label);
                }
                Ran::Done(None)
            }
            "script" if self.scripts.run(arg) => Ran::Done(None),
            "script" => Ran::Failed(format!("The script {arg} couldn't start")),
            // A mod's command (`mod:<id>:<name>[:input]`) or its activity's button.
            "mod" if self.mods.command(arg) => Ran::Done(None),
            "mod" => Ran::Failed(format!("No mod is running for {}", arg.split(':').next().unwrap_or_default())),
            _ => Ran::Failed(format!("Project Night Sky doesn't know {kind}")),
        }
    }

    fn send_to(&mut self, kind: &str, message: Value) -> Ran {
        if self.ipc.as_ref().is_some_and(|ipc| ipc.send_to_kind(kind, &message)) {
            return Ran::Done(None);
        }
        let name = if kind == "vscode" { "VS Code" } else { "browser" };
        Ran::Failed(format!("The Project Night Sky {name} extension isn't connected"))
    }

    /// Game guard: no keystrokes, text or scrolling into an exclusive
    /// full-screen game, except what the game's own keys are for (the Game
    /// context's mapping) and Windows-key shortcuts (Game Bar, captures).
    fn guarded(&mut self, action: &Action) -> bool {
        const WIN: [u16; 2] = [0x5B, 0x5C];
        let types_into_app = match action {
            Action::Keys(keys) => !(keys.len() == 1 && (0xAD..=0xB3).contains(&keys[0])) && !keys.iter().any(|k| WIN.contains(k)),
            Action::Text(_) | Action::Scroll { .. } => true,
            _ => false,
        };
        let types_into_app = types_into_app && self.engine.context() != Context::Game;
        if !(types_into_app && self.engine.settings().game_guard && fullscreen::exclusive()) {
            self.actions.guard_logged = false;
            return false;
        }
        if !self.actions.guard_logged {
            log::info("game guard: keystrokes held back while a full-screen game runs");
            self.actions.guard_logged = true;
        }
        true
    }

    /// The pop-out in front goes back into its tab through its own Back to
    /// tab button, which selects the video's tab and brings its window
    /// forward (proved in a test Zen and a test Chrome). In Zen, Shift+Esc
    /// only closes the pop-out and leaves the browser on whatever tab it
    /// shows (Zen's player.js), so the key is only the way when the button
    /// can't be found. Chromium's pop-outs have no key for it.
    fn back_to_tab(&mut self) -> bool {
        self.press_pop_out(nightsky_win::pop_out::back_to_tab_buttons, Some("keys:shift+escape"), "Back to tab")
    }

    /// The pop-out in front closes. Firefox's by Ctrl+W (it pauses); a
    /// Chromium one by its own Close button (a video's pauses too), else
    /// Alt+F4, which its window takes for the same.
    fn close_pop_out(&mut self) -> bool {
        let Some(hwnd) = nightsky_win::window::front() else { return false };
        match nightsky_win::pop_out::of(hwnd, &self.engine.config().settings.browsers).map(|p| p.family) {
            Some(nightsky_win::pop_out::Family::Firefox) => self.run_keys("ctrl+w"),
            Some(nightsky_win::pop_out::Family::Chromium) => self.press_pop_out(|_| &[nightsky_win::pop_out::CHROMIUM_CLOSE_BUTTON], Some("keys:alt+f4"), "Close"),
            None => false,
        }
    }

    /// Presses one of the pop-out in front's own buttons. Chromium shows them
    /// only while its controls do: on a hover, a key, or when the window gets
    /// focus. Once they've hidden again, a Ctrl tap (which the pop-out does
    /// nothing else with) brings them back. `keys` is the way when there's
    /// no such button.
    fn press_pop_out(&mut self, buttons: impl Fn(nightsky_win::pop_out::Family) -> &'static [&'static str], keys: Option<&str>, what: &str) -> bool {
        let Some(hwnd) = nightsky_win::window::front() else { return false };
        let Some(pop_out) = nightsky_win::pop_out::of(hwnd, &self.engine.config().settings.browsers) else { return false };
        let names = buttons(pop_out.family);
        let limit = Duration::from_millis(800);
        let mut pressed = nightsky_win::window::press_button(hwnd, names, limit);
        if pressed == Some(false) && pop_out.family == nightsky_win::pop_out::Family::Chromium && self.run_keys("ctrl") {
            std::thread::sleep(Duration::from_millis(150));
            pressed = nightsky_win::window::press_button(hwnd, names, limit);
        }
        match pressed {
            Some(true) => true,
            // Asked, but the browser is busy: the press lands when it gets to it.
            None => {
                log::warn(format!("the pop-out didn't answer {what} in time"));
                true
            }
            // The key goes only to the pop-out: it must still be in front.
            Some(false) => match keys {
                Some(keys) if nightsky_win::window::front() == Some(hwnd) => match Action::parse(keys) {
                    Ok(keys) => matches!(self.run(keys, None), Ran::Done(_)),
                    Err(_) => false,
                },
                _ => false,
            },
        }
    }

    /// Keys to the window in front, now.
    fn run_keys(&mut self, combo: &str) -> bool {
        match Action::parse(&format!("keys:{combo}")) {
            Ok(keys) => matches!(self.run(keys, None), Ran::Done(_)),
            Err(_) => false,
        }
    }

    /// The window in front gets the next shape or place (each keeps the other);
    /// the island names where it is now.
    fn arrange(&mut self, op: WindowOp) -> bool {
        use nightsky_win::window;
        let Some(hwnd) = window::front() else { return false };
        let (_, mut size, mut place) = match self.actions.arranging {
            Some(state) if state.0 == hwnd => state,
            _ => {
                let (size, place) = window::current(hwnd);
                (hwnd, size, place)
            }
        };
        let full = window::SIZES.len() - 1;
        let ok = match op {
            WindowOp::Size(step) => {
                size = (size as i32 + step as i32).clamp(0, full as i32) as usize;
                self.actions.adjust_value = Some(arrangement_name(size, place, true));
                window::arrange(hwnd, size, place)
            }
            WindowOp::Move(step) => {
                // A full-screen window moves as a large one.
                if size == full {
                    size = full - 1;
                }
                for _ in 0..step.unsigned_abs() {
                    place = window::next_place(size, place, step as i32);
                }
                self.actions.adjust_value = Some(arrangement_name(size, place, false));
                window::arrange(hwnd, size, place)
            }
            WindowOp::Maximize => window::toggle_maximize(hwnd),
            WindowOp::Minimize => window::minimize(hwnd),
            WindowOp::Close => window::close(hwnd),
            WindowOp::Layout(i) => {
                if self.actions.layout_saved.as_ref().is_none_or(|s| s.hwnd != hwnd) {
                    self.actions.layout_saved = Some(window::save(hwnd));
                }
                window::lay_out(hwnd, i as usize)
            }
            WindowOp::Restore => self.actions.layout_saved.as_ref().is_some_and(window::restore),
            // Not arrangements: run() takes them to the pop-out's buttons.
            WindowOp::BackToTab | WindowOp::ClosePopOut => false,
            // Nor these (window_tools.rs).
            WindowOp::Top | WindowOp::Opacity(_) | WindowOp::End | WindowOp::Pip | WindowOp::All => false,
        };
        self.actions.arranging = Some((hwnd, size, place));
        ok
    }

    pub(super) fn timer_left_minutes(&self) -> i32 {
        self.focus_left_minutes()
    }

    /// The knob set the focus timer: start it (or stop it at zero). It's kept
    /// with the other timers (clocks.rs), and is a live activity there.
    pub(super) fn start_focus_timer(&mut self) {
        let Some(minutes) = self.actions.timer_draft.take() else { return };
        let minutes = minutes.clamp(0, MOST_TIMER_MINUTES);
        self.set_focus(minutes as u16);
        if minutes == 0 {
            self.island.show(Show::Did { icon: "timer".into(), label: "Focus timer off".into() });
            return;
        }
        log::info(format!("focus timer: {minutes} min"));
        self.island.show(Show::Did { icon: "timer".into(), label: format!("Focus · {minutes} min") });
    }
}

/// "Half · Left": the shape first while sizing, the place first while moving.
pub(super) fn arrangement_name(size: usize, place: usize, sizing: bool) -> String {
    let shape = nightsky_win::window::SIZES[size.min(nightsky_win::window::SIZES.len() - 1)].0;
    if size == nightsky_win::window::SIZES.len() - 1 {
        return shape.to_string();
    }
    let at = nightsky_win::window::PLACES[place.min(nightsky_win::window::PLACES.len() - 1)].0;
    if sizing { format!("{shape} · {at}") } else { format!("{at} · {shape}") }
}

/// Reads the words chosen in the app in front (never the clipboard) and opens
/// them where `island` says to look them up: the browser goes there, and
/// Project Night Sky itself sends nothing. Off this thread, as another app is asked.
fn look_up(island: crate::island::Island, settings: nightsky_engine::IslandSettings) {
    let asked = std::thread::Builder::new().name("nightsky-lookup".into()).spawn(move || {
        let words = nightsky_win::selection::chosen_words();
        match words.as_deref().and_then(|w| settings.lookup_url(w)) {
            Some(url) if nightsky_win::shell::open(&url) => {
                log::info("lookup: opened in the browser");
                island.show(Show::Did { icon: "search".into(), label: format!("Looking up {}", words.unwrap_or_default()) });
            }
            Some(_) => island.show(Show::Failed { label: "Look up".into(), reason: "The browser didn't open".into() }),
            None => island.show(Show::Failed { label: "Look up".into(), reason: "Nothing selected here, and no word at the caret".into() }),
        }
    });
    if asked.is_err() {
        log::warn("lookup: couldn't start");
    }
}
