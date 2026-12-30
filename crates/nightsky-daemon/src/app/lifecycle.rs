//! Pause and resume, reloads, sleep and wake, and the status the tray shows.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use nightsky_engine::Hand;
use nightsky_protocol::Command;
use nightsky_win::{input, power};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SetTimer};

use super::sound::hush_volume;
use super::switcher::VK_ALT;
use super::work::{Job, Said};
use super::{App, TIMER_TRY, autostart, from_dial, island_options, settings_exe, short};
use crate::island::looks::Looks;
use crate::island::{Options, Show, Tone};
use crate::media_worker::Job as MediaJob;
use crate::tray::{self, MenuState};
use crate::{log, paths};

/// How long a tried theme stays on screen after the last change.
const TRY_MS: u32 = 10_000;
/// Two knob clicks closer than this resume a paused dial.
const DOUBLE_MUTE: Duration = Duration::from_millis(700);
/// A burst of volume reports is logged once.
const VOLUME_REPORT_QUIET: Duration = Duration::from_secs(3);

/// What's kept about the dial between its messages.
pub(super) struct DialState {
    /// Click strength the engine wants for what the knob turns now.
    pub(super) feel: u8,
    /// The knob sits at a volume limit (0% or 100%) with a firm end-stop click.
    at_limit: bool,
    /// The last dial session seen, and whether it was up.
    link: (u64, bool),
    /// Its low battery was said, and it hasn't been charged since.
    low_said: bool,
    /// When the paused dial's knob was last clicked (its own shortcut is Mute).
    mute_clicked: Option<Instant>,
    volume_report: Option<Instant>,
}

impl Default for DialState {
    fn default() -> Self {
        Self { feel: 255, at_limit: false, link: (0, false), low_said: false, mute_clicked: None, volume_report: None }
    }
}

impl DialState {
    /// A new look at the link: was a session lost, and is a new one up.
    fn saw_link(&mut self, link: (u64, bool)) -> (bool, bool) {
        let change = link_change(self.link, link);
        self.link = link;
        change
    }

    /// A session came up. Gives the click strength to set on the knob.
    fn regained(&mut self) -> u8 {
        self.at_limit = false;
        self.feel
    }

    /// True when the battery has only now run low; charging it lets that be
    /// said again.
    fn battery_ran_low(&mut self, battery: u8) -> bool {
        if battery <= 15 && !self.low_said {
            self.low_said = true;
            return true;
        }
        if (30..=100).contains(&battery) {
            self.low_said = false;
        }
        false
    }

    /// What the knob turns changed.
    fn set_feel(&mut self, feel: u8) {
        self.feel = feel;
        self.at_limit = false;
    }

    /// The click strength to send for a volume at `level`, if it changes:
    /// firm at 0% and 100%.
    fn end_stop(&mut self, level: f32) -> Option<u8> {
        let at_limit = level <= 0.001 || level >= 0.999;
        if at_limit == self.at_limit {
            return None;
        }
        self.at_limit = at_limit;
        Some(if at_limit { 255 } else { self.feel })
    }

    /// A knob click on the paused dial. True when it's the second of two
    /// close together.
    fn mute_click(&mut self, now: Instant) -> bool {
        let double = self.mute_clicked.is_some_and(|at| now - at < DOUBLE_MUTE);
        self.mute_clicked = if double { None } else { Some(now) };
        double
    }

    /// A volume report, unless it's part of a burst already seen.
    fn volume_report_is_news(&mut self, now: Instant) -> bool {
        if self.volume_report.is_some_and(|at| now - at < VOLUME_REPORT_QUIET) {
            return false;
        }
        self.volume_report = Some(now);
        true
    }
}

/// What happened between two looks at the link: was a session lost, and is a
/// new one up. A drop and reconnect between the looks is both.
fn link_change(was: (u64, bool), now: (u64, bool)) -> (bool, bool) {
    let another = was.0 != now.0;
    (was.1 && (another || !now.1), now.1 && (another || !was.1))
}

/// The status line, for the tray and the log.
fn status_line(state: &str, context: &str, profile: &str, battery: u8) -> String {
    let mut status = format!("Project Night Sky · {state} · {context}");
    if profile != context {
        status.push_str(&format!(" ({profile})"));
    }
    if battery <= 100 {
        status.push_str(&format!(" · battery {battery}%"));
    }
    status
}

impl App {
    pub(super) fn reload(&mut self) {
        match paths::load_config() {
            Ok(mut config) => {
                // What a Windhawk mod on does, Project Night Sky leaves to it.
                super::windhawk_hold::apply(&mut config);
                for key in &config.ignored {
                    log::warn(format!("not a setting, ignored: {key}"));
                }
                // Island settings apply at once.
                self.signals.set(&config.island);
                super::island_windhawk::apply(&self.island, config.island.enabled);
                crate::vibe::kept(&config);
                let options = island_options(&config);
                let look = options.looks.all().clone();
                self.pointers.sync(options.looks.all(), config.themed_pointers(), false);
                self.fly.update(crate::island::fly::Settings::of(&config, options.calm, options.looks.all().motion));
                self.wall.update(super::wall_look(&config, &options));
                self.desk.update(super::desk_settings(&config, &options));
                crate::desk::idle::set(super::idle_settings(&config, &options), &self.desk);
                crate::lock::tell(crate::lock::Tell::Settings(Box::new(crate::lock::settings_of(&config, options.calm))));
                self.glass.update(super::modding::with_mods(&config.glass, &self.modding.glass));
                crate::mod_overlays::set_theme(options.looks.all().clone());
                self.mods.send(crate::mods::Event::Theme { dark: crate::paths::mode(&config) == nightsky_theme::Mode::Dark, accent: format!("#{:06X}", options.looks.all().accent & 0xFF_FFFF) });
                self.island.show(Show::Options(options));
                self.set_volume_keys();
                self.sync_win_drag();
                self.signals.show_dots(|dots| self.island.show(dots));
                let app_names = config.apps.iter().map(|a| (a.media_names(), a.name.clone())).collect();
                self.sound.worker.send(MediaJob::Names(app_names));
                // Lyrics turned on: the song playing is looked up now.
                let lyrics_were = self.sound.worker.lyrics.on();
                self.sound.worker.lyrics.set_on(config.island.enabled && config.island.lyrics);
                if !lyrics_were && self.sound.worker.lyrics.on() {
                    self.sound.worker.send(MediaJob::Refresh);
                }
                self.tally.usage.set_on(config.settings.count_use);
                // Activities on or off, a source of them, the dock's rings.
                let activities_were = super::activities::activity_settings(&self.engine.config().island);
                let activities_are = super::activities::activity_settings(&config.island);
                // What was open on the old mapping closes, on the island too.
                let effects = self.engine.set_config(config);
                self.mods.sync(self.engine.config());
                self.look_changed(&look);
                if activities_were != activities_are {
                    self.activities_setting_changed();
                }
                self.sources_reloaded();
                self.awake_settings_changed();
                self.copies_settings_changed();
                self.sync_shortcuts();
                self.apply(effects);
                self.wall_sources_reloaded();
                self.sync_dock();
                self.sync_win_key();
                self.sync_files();
                self.sync_look();
                self.set_switch_keys();
                log::info(format!("settings reloaded; now: {}", self.engine.profile_name()));
                self.update_focus(true);
                self.sync_feel();
                self.update_tip();
            }
            Err(e) => {
                log::error(format!("settings not reloaded: {e}"));
                self.tray.notify("Project Night Sky: nightsky.toml has an error", &short(&e), true);
            }
        }
    }

    /// An import replaced the dock's pins and what typing learned. Nothing else
    /// reads them after the start, and the old ones would be saved over the new.
    pub(super) fn reload_data(&mut self) {
        self.reload_pins();
        let effects = self.engine.set_typing_memory(paths::load_typing());
        self.apply(effects);
        log::info("dock pins and typing memory reloaded");
    }

    pub(super) fn paused(&self) -> bool {
        self.device.paused.load(Ordering::Acquire)
    }

    pub(super) fn pause(&mut self) {
        // Never leave the switcher open, or Alt held for it.
        self.quiet();
        self.let_sleep("paused");
        input::key_up(VK_ALT);
        self.device.pause();
        // Glass's DLL leaves every app while paused.
        self.glass.pause(true);
        self.sync_look();
        self.sync_shortcuts();
        self.sync_win_drag();
        self.sync_shell_pass();
        log::info("paused: dial handed back");
        self.island.show(Show::Notice {
            icon: "pause".into(),
            title: "Project Night Sky paused".into(),
            text: if self.uses_dial() { "The dial is on its own keys · double-click the knob to resume".into() } else { "Your keys and buttons are free · resume from the tray".into() },
        });
        self.update_tip();
    }

    pub(super) fn resume(&mut self) {
        self.device.resume();
        self.glass.pause(false);
        self.sync_look();
        self.sync_shortcuts();
        self.sync_win_drag();
        self.sync_shell_pass();
        log::info("resumed");
        let text = if self.uses_dial() { "The dial is back on Project Night Sky" } else { "Your keys and buttons are back" };
        self.island.show(Show::Notice { icon: "dial".into(), title: "Project Night Sky resumed".into(), text: text.into() });
        self.update_tip();
    }

    /// Paused, the dial sends its stored shortcuts; its knob click is Mute.
    /// Two clicks close together resume: the two mutes cancel out, so nothing
    /// else changes.
    pub(super) fn on_dial_mute(&mut self) {
        if !self.paused() {
            return;
        }
        log::info("paused dial: knob click");
        if self.dial.mute_click(Instant::now()) {
            // The second click's unmute would cover the message with the
            // volume; it only undoes the first, so it isn't shown.
            hush_volume();
            self.resume();
        }
    }

    /// A volume key report from any device. The dial sends none during a
    /// session, so one from it while connected means the session lapsed, and a
    /// heartbeat brings it back.
    pub(super) fn on_volume_report(&mut self, device: &str) {
        if !self.dial.volume_report_is_news(Instant::now()) {
            return;
        }
        let connected = self.device.connected.load(Ordering::Acquire);
        if from_dial(device) && connected && !self.paused() {
            log::warn("the dial sent a volume key during a session, sending a heartbeat");
            self.device.send(Command::Heartbeat { online: true });
        } else {
            log::info(format!("volume key from {device}"));
        }
    }

    /// Puts the computer to sleep. The dial is handed back first: while the
    /// sleep call runs, this thread can't take Windows' going-to-sleep message.
    pub(super) fn sleep(&mut self) -> bool {
        log::info("power: Sleep");
        self.device.suspend();
        let slept = power::sleep();
        if !slept {
            self.device.wake();
        }
        slept
    }

    /// Back from sleep: the volume watch and the screens' brightness handles
    /// may belong to devices that went away.
    pub(super) fn on_wake(&mut self) {
        self.audio.forget_busy();
        log::info("awake");
        self.reassert_taskbar();
        nightsky_win::alt_tab::rearm();
        nightsky_win::mouse::rearm();
        nightsky_win::hold::rearm();
        self.show_pointers();
        self.watch_output();
        self.actions.brightness = None;
        self.light_dark_due();
        self.awake_due();
        self.update_focus(true);
        self.sources_woke();
    }

    /// Connection changed: on a loss, nothing the dial held stays held; on
    /// (re)connect, give the knob its feel again.
    pub(super) fn on_status(&mut self) {
        self.drain();
        let link = (self.device.session.load(Ordering::Acquire), self.device.connected.load(Ordering::Acquire));
        let (lost, gained) = self.dial.saw_link(link);
        if lost {
            self.keys_down.retain(|(hand, _)| *hand != Hand::Dial);
            self.press_turn.forget();
            self.nav_leave(true);
            let effects = self.engine.dial_lost();
            self.apply(effects);
            self.schedule_tick();
        }
        if gained {
            let feel = self.dial.regained();
            self.device.send(Command::SetMotorStrength(feel));
            self.dial_arrived();
        }
        let battery = self.device.battery.load(Ordering::Acquire);
        if self.dial.battery_ran_low(battery) {
            self.island.show(Show::Chip { icon: "battery".into(), label: format!("Dial battery {battery}% · charge it soon"), tone: Tone::Alert });
        }
        self.push_status();
        self.update_tip();
    }

    /// A dial is here. On a first run that's when its tour can start. If you said
    /// you hadn't got one, it's offered once and never asked for.
    fn dial_arrived(&mut self) {
        if std::mem::take(&mut self.tour_due) {
            self.tour_step(Some(0));
        } else if !self.engine.config().controls.dial && !std::mem::replace(&mut self.dial_noted, true) {
            self.island.show(Show::Notice { icon: "dial".into(), title: "A dial is here".into(), text: "It works now · its keys are in Settings › Dial".into() });
        }
    }

    /// Sends the knob's click strength when what it turns changed.
    pub(super) fn sync_feel(&mut self) {
        if let Some(feel) = self.engine.take_feel_change() {
            self.dial.set_feel(feel);
            self.device.send(Command::SetMotorStrength(feel));
        }
    }

    /// A firm click at 0% and 100%: an end stop you can feel.
    pub(super) fn end_stop(&mut self, level: f32) {
        if let Some(strength) = self.dial.end_stop(level) {
            self.device.send(Command::SetMotorStrength(strength));
        }
    }

    /// You said you use a dial, or there's one here whatever you said.
    pub(super) fn uses_dial(&self) -> bool {
        self.engine.config().controls.dial || self.device.connected.load(Ordering::Acquire)
    }

    pub(super) fn status(&self) -> String {
        let state = state_word(self.paused(), self.device.connected.load(Ordering::Acquire), self.engine.config().controls.dial);
        status_line(state, self.engine.context_name(), self.engine.profile_name(), self.device.battery.load(Ordering::Acquire))
    }

    pub(super) fn update_tip(&self) {
        if self.listened_to("status") {
            self.broadcast("status", &self.status_json());
        }
        self.tray.set_tip(&self.status());
    }

    /// The dashboard's background facts.
    pub(super) fn push_status(&self) {
        let battery = self.device.battery.load(Ordering::Acquire);
        let dial_battery = (battery <= 100).then_some(battery);
        self.island.show(Show::Status { dial_battery, timer_until: self.focus_for_island() });
    }

    pub(super) fn menu_state(&self) -> MenuState {
        MenuState { status: self.status(), paused: self.paused(), autostart: autostart::enabled(), dial: self.uses_dial() }
    }

    pub(super) fn on_command(&mut self, command: Option<tray::Command>) {
        match command {
            Some(tray::Command::PauseResume) if self.paused() => self.resume(),
            Some(tray::Command::PauseResume) => self.pause(),
            Some(tray::Command::EditProfiles) => self.notepad(),
            Some(tray::Command::OpenFolder) => self.open_aside(&paths::config_dir().display().to_string()),
            Some(tray::Command::Reload) => self.reload(),
            Some(tray::Command::Settings) => self.open_settings(),
            Some(tray::Command::Autostart) => {
                autostart::set(!autostart::enabled());
                self.update_tip();
            }
            Some(tray::Command::Quit) => {
                // SAFETY: destroying our own window ends the message loop.
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            None => {}
        }
    }

    /// The settings app next to this one; the profiles file in Notepad without it.
    pub(super) fn open_settings(&mut self) {
        match settings_exe() {
            Some(exe) => self.open_aside(&exe.display().to_string()),
            None => self.notepad(),
        }
    }

    /// The settings app at one of its pages, or a row on one.
    pub(super) fn open_settings_at(&mut self, route: &str) {
        match settings_exe() {
            Some(exe) => self.work.send(Job::Open { target: exe.display().to_string(), args: Some(format!("--page \"{route}\"")), said: Said::default() }),
            None => self.notepad(),
        }
    }

    /// Opens the widget editor on the desktop; widgets are switched on for it.
    pub(super) fn edit_widgets(&mut self) {
        if !self.engine.config().desk.on {
            if let Err(e) = crate::desk::store::switch_on(&paths::config_file()) {
                log::warn(format!("widgets aren't switched on: {e}"));
                self.island.show(Show::Chip { icon: "alert".into(), label: "Couldn't switch widgets on".into(), tone: crate::island::Tone::Alert });
                return;
            }
            // The settings are read again in a moment; the editor opens now.
            let mut config = self.engine.config().clone();
            config.desk.on = true;
            let options = island_options(&config);
            self.desk.update(super::desk_settings(&config, &options));
        }
        self.desk.edit();
    }

    /// The editor's side panel: a window of the settings app.
    pub(super) fn widgets_panel(&self) {
        if let Some(exe) = settings_exe() {
            self.work.send(Job::Open { target: exe.display().to_string(), args: Some("--widgets".into()), said: Said::default() });
        }
    }

    /// Opens what someone chose for a widget: an app, a web page, a file or
    /// a folder.
    pub(super) fn widget_opens(&mut self, what: &str, to: &str) {
        let action = match what {
            _ if to.is_empty() => return,
            "app" => nightsky_engine::Action::Launch(to.into()),
            // A page is a page: nothing else is opened by its address.
            "web" if to.starts_with("https://") || to.starts_with("http://") => nightsky_engine::Action::Run(to.into()),
            "web" if !to.contains(':') => nightsky_engine::Action::Run(format!("https://{to}")),
            "file" if std::path::Path::new(to).exists() => nightsky_engine::Action::Run(to.into()),
            _ => {
                self.island.show(Show::Chip { icon: "alert".into(), label: format!("Couldn't open {to}"), tone: crate::island::Tone::Alert });
                return;
            }
        };
        self.run(action, None);
    }

    /// Opens something on the worker: the shell can take its time.
    pub(super) fn open_aside(&self, target: &str) {
        self.work.send(Job::Open { target: target.to_string(), args: None, said: Said::default() });
    }

    fn notepad(&self) {
        let args = format!("\"{}\"", paths::config_file().display());
        self.work.send(Job::Open { target: "notepad.exe".into(), args: Some(args), said: Said::default() });
    }

    /// Light or dark, the wallpaper, animation or transparency changed in Windows.
    pub(super) fn repaint(&mut self) {
        let options = island_options(self.engine.config());
        crate::mod_overlays::set_theme(options.looks.all().clone());
        self.mods.send(crate::mods::Event::Theme { dark: crate::paths::mode(self.engine.config()) == nightsky_theme::Mode::Dark, accent: format!("#{:06X}", options.looks.all().accent & 0xFF_FFFF) });
        self.pointers.sync(options.looks.all(), self.engine.config().themed_pointers(), false);
        self.wall.update(super::wall_look(self.engine.config(), &options));
        self.desk.update(super::desk_settings(self.engine.config(), &options));
        crate::desk::idle::set(super::idle_settings(self.engine.config(), &options), &self.desk);
        // The wallpaper may have changed by other means: the widgets read it again.
        self.desk.repaint();
        self.look_changed(options.looks.all());
        self.island.show(Show::Options(options));
        self.sync_look();
        // Light or dark may have turned: a set's rotation may follow it.
        self.everyday_reloaded();
    }

    /// The screens changed: the overlays move to where they now belong.
    pub(super) fn displays_changed(&mut self) {
        // A screen plugged in comes with a taskbar of its own.
        self.reassert_taskbar();
        self.wall.abrupt();
        self.desk.displays();
        crate::lock::tell(crate::lock::Tell::Look);
        // All windows at once was laid out for the screens there were.
        if self.switcher.is_over() {
            self.switch_close(false);
        }
        self.set_corner();
        self.island.show(Show::Displays);
        self.dock_changed();
    }

    /// Puts the theme's pointers on screen, whatever Windows has done to them.
    pub(super) fn show_pointers(&mut self) {
        self.pointers.again(self.engine.config().themed_pointers());
    }

    /// A theme on the real screen while it's being made. Calling again updates
    /// it; it ends by itself so a closed Settings can't leave it up.
    pub(super) fn try_theme(&mut self, json: &str) {
        // The sample would land on what's in use; the Studio's next send tries again.
        if self.engine.wheel_open() || self.engine.typing_open() {
            return;
        }
        let Some(theme) = paths::trial_theme(json) else { return };
        self.island.show(Show::Options(Options { looks: Looks::alike(theme), ..island_options(self.engine.config()) }));
        self.island.show(Show::Wheel(crate::island::sample_wheel(self.engine.config())));
        self.trying = true;
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), TIMER_TRY, TRY_MS, None) };
    }

    pub(super) fn end_try(&mut self) {
        if std::mem::take(&mut self.trying) {
            self.island.show(Show::WheelEnd { chosen: false });
            self.repaint();
        }
    }
}

/// How things stand, in words. Without a dial nothing is being waited for.
fn state_word(paused: bool, connected: bool, dial: bool) -> &'static str {
    match (paused, connected, dial) {
        (true, ..) => "paused",
        (_, true, _) => "connected",
        (_, false, true) => "waiting for the dial",
        (_, false, false) => "ready",
    }
}

#[cfg(test)]
mod word_tests {
    use super::state_word;

    #[test]
    fn nothing_waits_for_a_dial_nobody_has() {
        assert_eq!(state_word(false, false, false), "ready");
        assert_eq!(state_word(false, false, true), "waiting for the dial");
        assert_eq!(state_word(false, true, false), "connected", "one that turns up counts");
        assert_eq!(state_word(true, false, false), "paused");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dial_seen_for_the_first_time_counts_as_gained() {
        let mut dial = DialState::default();
        assert_eq!(dial.saw_link((1, true)), (false, true));
        assert_eq!(dial.saw_link((1, true)), (false, false));
    }

    #[test]
    fn a_session_that_came_and_went_between_looks_is_no_news() {
        let mut dial = DialState::default();
        assert_eq!(dial.saw_link((2, false)), (false, false));
    }

    #[test]
    fn a_drop_then_a_return_each_read_once() {
        let mut dial = DialState::default();
        dial.saw_link((1, true));
        assert_eq!(dial.saw_link((1, false)), (true, false));
        assert_eq!(dial.saw_link((1, false)), (false, false));
        assert_eq!(dial.saw_link((2, true)), (false, true));
    }

    #[test]
    fn a_return_gives_the_knob_its_feel_not_the_end_stop() {
        let mut dial = DialState::default();
        dial.set_feel(40);
        assert_eq!(dial.end_stop(1.0), Some(255));
        assert_eq!(dial.regained(), 40);
        // The firmness has gone from the knob, so the next limit sets it again.
        assert_eq!(dial.end_stop(1.0), Some(255));
    }

    #[test]
    fn the_knob_clicks_firmly_only_at_the_limits() {
        let mut dial = DialState::default();
        dial.set_feel(40);
        assert_eq!(dial.end_stop(0.5), None);
        assert_eq!(dial.end_stop(0.0), Some(255));
        assert_eq!(dial.end_stop(0.0005), None);
        assert_eq!(dial.end_stop(0.5), Some(40));
        assert_eq!(dial.end_stop(0.9995), Some(255));
    }

    #[test]
    fn a_new_feel_ends_the_end_stop() {
        let mut dial = DialState::default();
        dial.end_stop(1.0);
        dial.set_feel(90);
        assert_eq!(dial.end_stop(0.5), None);
        assert_eq!(dial.end_stop(1.0), Some(255));
    }

    #[test]
    fn low_battery_is_said_once_until_it_has_been_charged() {
        let mut dial = DialState::default();
        assert!(!dial.battery_ran_low(16));
        assert!(dial.battery_ran_low(15));
        assert!(!dial.battery_ran_low(14));
        // A little charge isn't enough to say it again.
        assert!(!dial.battery_ran_low(29));
        assert!(!dial.battery_ran_low(15));
        assert!(!dial.battery_ran_low(30));
        assert!(dial.battery_ran_low(15));
    }

    #[test]
    fn an_unknown_battery_says_nothing_and_changes_nothing() {
        let mut dial = DialState::default();
        assert!(!dial.battery_ran_low(u8::MAX));
        assert!(dial.battery_ran_low(0));
        assert!(!dial.battery_ran_low(u8::MAX));
        assert!(!dial.battery_ran_low(0));
    }

    #[test]
    fn two_clicks_close_together_resume_and_a_third_starts_over() {
        let mut dial = DialState::default();
        let now = Instant::now();
        assert!(!dial.mute_click(now));
        assert!(dial.mute_click(now + DOUBLE_MUTE / 2));
        assert!(!dial.mute_click(now + DOUBLE_MUTE));
    }

    #[test]
    fn two_clicks_far_apart_are_two_first_clicks() {
        let mut dial = DialState::default();
        let now = Instant::now();
        assert!(!dial.mute_click(now));
        assert!(!dial.mute_click(now + DOUBLE_MUTE));
        assert!(dial.mute_click(now + DOUBLE_MUTE * 3 / 2));
    }

    #[test]
    fn a_burst_of_volume_reports_counts_once() {
        let mut dial = DialState::default();
        let now = Instant::now();
        assert!(dial.volume_report_is_news(now));
        assert!(!dial.volume_report_is_news(now + VOLUME_REPORT_QUIET / 2));
        // The quiet is measured from the first of the burst.
        assert!(dial.volume_report_is_news(now + VOLUME_REPORT_QUIET));
    }

    #[test]
    fn the_status_line_leaves_out_what_adds_nothing() {
        assert_eq!(status_line("connected", "Code", "Code", u8::MAX), "Project Night Sky · connected · Code");
        assert_eq!(status_line("paused", "Web", "Zen", 80), "Project Night Sky · paused · Web (Zen) · battery 80%");
        assert_eq!(status_line("connected", "Web", "Web", 100), "Project Night Sky · connected · Web · battery 100%");
    }

    #[test]
    fn a_quick_drop_and_reconnect_counts_as_both() {
        assert_eq!(link_change((1, true), (2, true)), (true, true));
    }

    #[test]
    fn plain_changes_read_as_they_look() {
        assert_eq!(link_change((0, false), (1, true)), (false, true));
        assert_eq!(link_change((1, true), (1, false)), (true, false));
        assert_eq!(link_change((1, false), (2, true)), (false, true));
        assert_eq!(link_change((1, true), (1, true)), (false, false));
    }
}
