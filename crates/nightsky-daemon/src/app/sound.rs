//! Volume, media keys and sound outputs.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use nightsky_engine::{Action, AudioTarget, Context};
use nightsky_win::audio::Audio;
use nightsky_win::media::Media;
use nightsky_win::volume_watch::{Origin, OutputWatch, VolumeWatch};
use nightsky_win::{focus, input};

use super::{App, WM_APP_SWITCH, exe_stem};
use super::actions::{Outcome, Ran};
use crate::island::{Island, Show};
use crate::log;
use crate::media_worker::MediaWorker;

/// Until when volume changes stay off the island (ms since 1970).
static HUSHED_UNTIL: AtomicU64 = AtomicU64::new(0);
/// How long the hush lasts.
const HUSH_MS: u64 = 500;
/// A run of volume changes with gaps shorter than this is logged once.
const BURST_QUIET_MS: u64 = 3000;

/// Windows' audio and media controls, and the watches on them.
pub(super) struct Sound {
    pub(super) audio: Option<Audio>,
    pub(super) media: Option<Media>,
    pub(super) worker: MediaWorker,
    volume_watch: Option<VolumeWatch>,
    _output_watch: Option<OutputWatch>,
    _audio_log: Option<nightsky_win::audio_log::AudioLog>,
    /// A player with its own volume answered the knob (its name).
    pub(super) own_volume_app: Option<String>,
}

impl Sound {
    pub(super) fn new(audio: Option<Audio>, media: Option<Media>, worker: MediaWorker, volume_watch: Option<VolumeWatch>, output_watch: Option<OutputWatch>, audio_log: Option<nightsky_win::audio_log::AudioLog>) -> Self {
        Self { audio, media, worker, volume_watch, _output_watch: output_watch, _audio_log: audio_log, own_volume_app: None }
    }
}

fn epoch_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The paused dial's Mute key is about to take effect. It goes to Windows
/// directly, so it can't carry Project Night Sky's mark, and only time tells it apart.
pub(super) fn hush_volume() {
    HUSHED_UNTIL.store(epoch_ms() + HUSH_MS, Ordering::Release);
}

/// Whether a change at `now` starts a burst, after the one before at `last`.
fn starts_burst(last: u64, now: u64) -> bool {
    now.saturating_sub(last) >= BURST_QUIET_MS
}

/// Adds the program's lowercase name, which players often go by.
fn push_stem(names: &mut Vec<String>, exe: &str) {
    let exe = exe.to_lowercase();
    let stem = exe_stem(&exe);
    if !stem.is_empty() {
        names.push(stem.to_string());
    }
}

impl App {
    /// Takes the volume keys while the island is there to answer them.
    pub(super) fn set_volume_keys(&self) {
        let island = &self.engine.config().island;
        let on = island.enabled && island.volume_keys && self.sound.audio.is_some();
        nightsky_win::alt_tab::set_volume(on, self.hwnd.0 as isize, WM_APP_SWITCH);
    }

    /// A volume key: the watch on the volume shows it everywhere. Up against
    /// either end nothing changes for it to see, so that's said here.
    pub(super) fn volume_key(&mut self, delta: i8) {
        let Some(audio) = &self.sound.audio else { return };
        let Ok((before, muted)) = audio.master() else {
            self.island.show(Show::Chip { icon: "warning".into(), label: "No sound output".into(), tone: crate::island::Tone::Plain });
            return;
        };
        let Ok(level) = audio.master_key_step(delta) else { return };
        if (level - before).abs() < 0.001 {
            self.island.show(Show::Volume { level: Some(level), muted, label: "Volume".into(), right: delta > 0, at_limit: true });
        }
    }

    /// Another output is the default now: follow its volume.
    pub(super) fn watch_output(&mut self) {
        if let Some(audio) = &self.sound.audio {
            audio.forget_output();
        }
        self.sound.volume_watch = None;
        self.sound.volume_watch = watch_volume(&self.island);
    }

    /// Whether the window in front plays media, and what kind. A browser
    /// counts only when the tab in front is the one playing (its title shows
    /// the track, or it is a known video or music site that plays).
    pub(super) fn playing_in(&self, exe: &str, title: &str, app_id: Option<&str>, browser: bool) -> Option<Context> {
        let mut names = self.engine.media_names_for_exe(exe);
        names.extend(app_id.map(str::to_lowercase));
        push_stem(&mut names, exe);
        // From the media worker's snapshot: never wait for a player here.
        let info = self.sound.worker.session_of(&names)?.info;
        if browser {
            let shown = !info.title.is_empty() && title.to_lowercase().contains(&info.title.to_lowercase());
            if !shown && !(info.playing && self.engine.known_site(title)) {
                return None;
            }
        }
        Some(if info.kind == Some(nightsky_win::media::Kind::Music) { Context::Music } else { Context::Video })
    }

    /// How the focused app names itself in Windows media controls.
    pub(super) fn media_names(&self) -> Vec<String> {
        let mut names = self.engine.focused_media_names();
        if let Some(id) = &self.focus.app_id {
            names.push(id.to_lowercase());
        }
        push_stem(&mut names, &self.focus.front.exe);
        names
    }

    /// Next, previous, stop: the focused app's media if it has any, else what
    /// Windows shows as current; the plain media key as a last resort. Never
    /// another app's track while a player that can't be asked is in front.
    pub(super) fn media_key(&self, vk: u16) -> bool {
        if self.front_player_alone().is_some() {
            return false;
        }
        if let Some(media) = &self.sound.media {
            if let Some(p) = media.for_control(&self.media_names()) {
                return match vk {
                    0xB0 => media.next(&p),
                    0xB1 => media.previous(&p),
                    _ => media.stop(&p),
                };
            }
        }
        input::combo(&[vk])
    }

    pub(super) fn seek(&self, seconds: i32) -> bool {
        if self.front_player_alone().is_some() {
            return false;
        }
        let Some(media) = &self.sound.media else { return false };
        media.for_control(&self.media_names()).is_some_and(|p| media.seek(&p, seconds))
    }

    /// Volume of what you hear. Apps that keep their own volume (exclusive-mode
    /// players) get their own keys; everything else moves Windows volume.
    pub(super) fn volume_playing(&mut self, delta: i8) -> Outcome {
        // From the media worker's snapshot: asking the media controls on every
        // notch is for when it can matter.
        let any_own = self.sound.worker.snapshot.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|s| self.engine.own_volume(&s.id).is_some());
        let own = if any_own { self.sound.media.as_ref().and_then(|m| m.for_listening(&self.media_names())).and_then(|p| self.engine.own_volume(&p.id)) } else { None };
        if let Some((down, up)) = own {
            let action = if delta > 0 { up } else { down };
            if !matches!(action, Action::Volume { target: AudioTarget::Playing, .. }) {
                for _ in 0..(delta.unsigned_abs() / 2).max(1) {
                    if let Ran::Failed(why) = self.run(action.clone(), None) {
                        return Err(why);
                    }
                }
                let player = self.sound.media.as_ref().and_then(|m| m.for_listening(&self.media_names()));
                self.sound.own_volume_app = player.and_then(|p| self.engine.media_app(&p.id).map(|a| a.name.clone()));
                return Ok(None);
            }
        }
        self.volume(&AudioTarget::Master, delta)
    }

    pub(super) fn volume(&self, target: &AudioTarget, delta: i8) -> Outcome {
        let Some(audio) = &self.sound.audio else { return Err(String::new()) };
        let level = match target {
            AudioTarget::Master | AudioTarget::Playing => audio.master_step(delta).ok(),
            // With nothing else playing there's nothing to change, which is fine.
            AudioTarget::Background => return audio.others_step(focus::foreground_pid(), delta).map_err(|_| String::new()),
            AudioTarget::App(exe) => audio.app_step(exe, delta).ok().flatten(),
            // The focused app if it has ever played sound, else master volume.
            AudioTarget::Focused => match audio.app_step(&self.focus.front.exe, delta) {
                Ok(Some(l)) => Some(l),
                _ => audio.master_step(delta).ok(),
            },
        };
        level.map(Some).ok_or_else(String::new)
    }

    /// Toggles mute; whether it is muted now, or `None` when nothing answered.
    pub(super) fn mute(&self, target: &AudioTarget) -> Option<bool> {
        let audio = self.sound.audio.as_ref()?;
        match target {
            AudioTarget::Master | AudioTarget::Playing | AudioTarget::Background => audio.master_mute_toggle().ok(),
            AudioTarget::App(exe) => audio.app_mute_toggle(exe).ok().flatten(),
            AudioTarget::Focused => match audio.app_mute_toggle(&self.focus.front.exe) {
                Ok(Some(muted)) => Some(muted),
                _ => audio.master_mute_toggle().ok(),
            },
        }
    }
}

/// Volume changes from anywhere on the default output, on the island. Made
/// again when another output becomes the default, and after sleep.
pub(super) fn watch_volume(island: &Island) -> Option<VolumeWatch> {
    let shown = island.clone();
    let previous = AtomicU32::new(f32::NAN.to_bits());
    let last_change = AtomicU64::new(0);
    nightsky_win::volume_watch::watch(move |level, muted, origin| {
        let before = f32::from_bits(previous.swap(level.to_bits(), Ordering::AcqRel));
        // Wherever it came from, the taskbar and its panel follow at once.
        shown.show(Show::Dock(crate::island::DockShow::Volume(level, muted)));
        // Project Night Sky's own changes are already on the island.
        let now = epoch_ms();
        if origin == Origin::Own || now < HUSHED_UNTIL.load(Ordering::Acquire) {
            return;
        }
        if origin == Origin::Elsewhere && !before.is_nan() && (before * 100.0).round() != (level * 100.0).round() && starts_burst(last_change.swap(now, Ordering::AcqRel), now) {
            log::info(format!("something outside Project Night Sky changed the volume, from {:.0}% to {:.0}%", before * 100.0, level * 100.0));
        }
        let right = before.is_nan() || level >= before;
        shown.show(Show::Volume { level: Some(level), muted, label: "Volume".into(), right, at_limit: false });
    })
    .map_err(|e| log::warn(format!("volume changes unavailable: {e}")))
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_of_changes_counts_as_one_until_it_stops() {
        assert!(starts_burst(0, 10_000));
        assert!(!starts_burst(10_000, 10_000 + BURST_QUIET_MS - 1));
        assert!(starts_burst(10_000, 10_000 + BURST_QUIET_MS));
    }
}
