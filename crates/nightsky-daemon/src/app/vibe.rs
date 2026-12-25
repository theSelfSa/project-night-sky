//! The look's part of the app: trying one, the plain one, and what follows
//! when the look or the time of day changes.

use std::sync::Arc;

use nightsky_engine::Appearance;
use nightsky_engine::vibe_config::LightDark;
use nightsky_ipc::Value;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::{App, TIMER_LIGHT_DARK, TIMER_LOOK};
use crate::island::Show;
use crate::vibe::{self, schedule};
use crate::{log, paths};

/// With a game or a film over the whole screen, light and dark wait this long
/// before looking again.
const LATER_MS: u32 = 60_000;

impl App {
    /// `{"op": "look", "do": "try", "appearance": {...}}`, then "end"; "plain" with "on".
    pub(super) fn on_look_ipc(&mut self, message: &Value) {
        match message.get("do").and_then(Value::as_str).unwrap_or_default() {
            "try" => match serde_json::from_value::<Appearance>(message.get("appearance").cloned().unwrap_or_default()) {
                Ok(look) => self.try_look(look),
                Err(e) => log::warn(format!("a look to try: {e}")),
            },
            "end" => self.end_look(),
            "plain" => self.plain_look(message.get("on").and_then(Value::as_bool)),
            // A sound asked for in Settings, to hear what a pack is like.
            "sound" => vibe::sounds::play(vibe::sounds::synth::Event::Choose),
            "again" => self.repaint(),
            _ => {}
        }
    }

    fn try_look(&mut self, look: Appearance) {
        vibe::try_look(look);
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), TIMER_LOOK, vibe::TRY_FOR.as_millis() as u32, None) };
        self.repaint();
    }

    /// The look being tried goes back to yours.
    pub(super) fn end_look(&mut self) {
        // SAFETY: a timer on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_LOOK) };
        if vibe::end_try() {
            self.repaint();
        }
    }

    /// Plain Graphite, or your own look again; with neither said, the other one.
    pub(super) fn plain_look(&mut self, on: Option<bool>) {
        let on = on.unwrap_or(!vibe::plain());
        vibe::end_try();
        vibe::set_plain(on);
        log::info(if on { "the plain look is on" } else { "your look is back" });
        self.repaint();
        self.island.show(Show::Did { icon: "color_filters".into(), label: if on { "Plain look".into() } else { "Your look".into() } });
    }

    /// The settings or the look changed: what follows them does.
    pub(super) fn look_changed(&mut self, theme: &Arc<nightsky_theme::Theme>) {
        let config = self.engine.config();
        vibe::sounds::set(&config.sounds);
        self.follow_the_clock();
        let mode = paths::mode(config);
        if vibe::tell_settings(mode, theme) && self.listened_to("status") {
            self.broadcast("status", &self.status_json());
        }
        // A look that may go back in a moment isn't given to other apps.
        if vibe::being_tried() {
            return;
        }
        let config = self.engine.config();
        vibe::exports::follow(config.exports, theme, mode == nightsky_theme::Mode::Dark);
        let yours = config.look();
        vibe::windows_mode::follow((yours.mode_windows && yours.light_dark() != LightDark::Windows).then_some(mode));
    }

    /// Waits for the next turn between light and dark; nothing is set when
    /// the mode doesn't follow the clock.
    fn follow_the_clock(&self) {
        let config = self.engine.config();
        let plan = schedule::plan(vibe::look(config).light_dark(), schedule::Clock::now(config));
        // SAFETY: a timer on our own window.
        unsafe {
            match plan {
                Some((_, secs)) => {
                    SetTimer(Some(self.hwnd), TIMER_LIGHT_DARK, secs.saturating_mul(1000).saturating_add(500), None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_LIGHT_DARK);
                }
            }
        }
    }

    /// The time for light or dark came, or the clock or the place changed.
    pub(super) fn light_dark_due(&mut self) {
        let config = self.engine.config();
        let how = vibe::look(config).light_dark();
        let Some((wants, _)) = schedule::plan(how, schedule::Clock::now(config)) else { return };
        if schedule::mode(how, schedule::Clock::now(config)) != Some(wants) {
            if self.full_screen || crate::fullscreen::busy() {
                // SAFETY: a timer on our own window.
                unsafe { SetTimer(Some(self.hwnd), TIMER_LIGHT_DARK, LATER_MS, None) };
                return;
            }
            schedule::turn(how, wants);
            log::info(format!("the time of day turned: {wants:?}"));
            self.repaint();
        } else {
            self.follow_the_clock();
        }
    }
}
