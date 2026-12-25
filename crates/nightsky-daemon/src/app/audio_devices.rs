//! Audio devices: the one place that follows each from being asked for to sound
//! really reaching it (see `nightsky_win::audio_link`). The panels, the island and
//! the tray all read this, so they can't tell different stories.

use nightsky_win::audio::Mic;
use std::collections::HashMap;
use std::sync::Mutex;

use nightsky_win::audio_link::{Do, Link, Seen, Stage, Why};
use nightsky_win::bluetooth::Change;
use nightsky_win::bt_audio;

use super::activities::{Activity, Button, Does, Kind};
use super::{App, TIMER_AUDIO, TIMER_OUTPUTS, TIMER_STRANDED};
use crate::island::{Clock, LinkLine, Phase, Show, Tone};
use crate::media_worker::Job as MediaJob;
use crate::log;

/// Outputs can come and go several times in a moment: a look waits for quiet.
pub(super) const OUTPUTS_SETTLE_MS: u32 = 150;
/// How long programs get to follow sound to a new output.
const STRANDED_MS: u32 = 1500;
/// How long a radio that's just been switched on gets before it's asked.
const RADIO_WAIT_MS: u64 = 2500;

/// Links that changed, from Windows' thread, for the app's thread to pick up.
static LINK_NEWS: Mutex<Vec<Change>> = Mutex::new(Vec::new());

/// Passes a Bluetooth change on from the thread Windows reports it on.
pub(super) fn link_news(change: Change) {
    LINK_NEWS.lock().unwrap_or_else(|p| p.into_inner()).push(change);
}

/// Every audio device being followed, by its plain name.
#[derive(Debug, Default)]
pub(super) struct AudioDevices {
    links: HashMap<String, Link>,
    /// The paired devices, to know which output is whose.
    known: Vec<bt_audio::BtAudio>,
    /// Battery levels, from the devices that report one.
    pub(super) battery: HashMap<String, u8>,
    /// The microphone in use before earbuds took over as Windows' default.
    call_mic: Option<String>,
}

impl AudioDevices {
    /// What the panels show for each device.
    pub(super) fn lines(&self) -> Vec<LinkLine> {
        self.links.iter().map(|(name, link)| LinkLine { name: name.clone(), words: with_battery(words(link.stage), link.stage, self.battery.get(name).copied()), busy: link.busy(), repair: link.stage == Stage::Failed(Why::Refused { repairable: true }) }).collect()
    }

    /// Nothing can be under way across a sleep.
    pub(super) fn forget_busy(&mut self) {
        self.links.retain(|_, link| !link.busy());
    }
}

/// A stage in the panel's few words.
fn words(stage: Stage) -> &'static str {
    match stage {
        Stage::Asking => "Connecting",
        Stage::Linked | Stage::Opening => "Opening sound",
        Stage::Ready | Stage::Blinking => "In use",
        Stage::Lost => "Disconnected",
        Stage::Failed(Why::NoAnswer) => "No answer",
        Stage::Failed(Why::NoOutput) => "No sound output",
        Stage::Failed(Why::Refused { repairable: true }) => "Repair",
        Stage::Failed(Why::Refused { repairable: false }) => "Refuses sound",
    }
}

/// The battery goes beside a device that's working, if it says.
fn with_battery(words: &str, stage: Stage, battery: Option<u8>) -> String {
    match battery.filter(|_| stage == Stage::Ready) {
        Some(level) => format!("{words} · {level}%"),
        None => words.to_string(),
    }
}

/// A device's live activity, by its plain name.
fn link_id(name: &str) -> String {
    format!("bt:{}", name.to_lowercase())
}

/// A device on its way to working, as a live activity: "Connecting Buds",
/// the stage it's at, and how long it's taken so far (`since`: the clock it
/// already has, so it doesn't start again with each stage).
fn connecting(name: &str, stage: Stage, since: Option<Clock>) -> Activity {
    let mut a = Activity::new(link_id(name), Kind::Progress, format!("Connecting {name}"));
    a.icon = "headphones".into();
    a.detail = words(stage).into();
    a.clock = Some(since.unwrap_or_else(|| Clock::Since(std::time::Instant::now())));
    // A link can take most of a minute; past its limits it has failed or gone.
    a.stale = std::time::Duration::from_secs(150);
    a.buttons = vec![
        Button::new("Cancel", "close", Does::Run(nightsky_engine::Action::AudioDevice { name: name.to_string(), connect: false })),
        Button::new("Put away", "close", Does::Hide),
    ];
    a
}

/// What a device that's working says, with its battery when it has one.
fn connected_words(battery: Option<u8>) -> String {
    match battery {
        Some(level) => format!("Connected · {level}%"),
        None => "Connected".into(),
    }
}

/// The call profile's output, which isn't the stereo one you'd want for sound.
fn is_call_output(name: &str) -> bool {
    name.contains("Hands-Free")
}

/// The microphone calls should use while earbuds play, if they've taken over.
/// Any app opening earbuds' microphone drops them to call quality, for music too,
/// so calls keep the one they had: the one remembered, or failing that one you can
/// speak into. The PC's own and a virtual one share a container, so go by bus.
fn call_mic_for(mics: &[Mic], earbuds: Option<&str>, remembered: Option<&str>) -> Option<String> {
    let theirs = |mic: &Mic| mic.container.is_some() && mic.container.as_deref() == earbuds;
    if !mics.iter().any(|m| m.default && theirs(m)) {
        return None;
    }
    let others = || mics.iter().filter(|m| !theirs(m));
    others().find(|m| Some(m.id.as_str()) == remembered).or_else(|| others().find(|m| m.hardware())).or_else(|| others().next()).map(|m| m.id.clone())
}

/// The ring's lines for paired devices that aren't connected: one turn from working.
pub(super) fn connect_entries<'a>(devices: impl Iterator<Item = (&'a str, bool)>) -> Vec<nightsky_engine::ListEntry> {
    devices
        .filter(|(_, connected)| !connected)
        .map(|(name, _)| nightsky_engine::ListEntry {
            label: name.to_string(),
            detail: "Connect".into(),
            icon: "headphones".into(),
            art: None,
            active: false,
            target: nightsky_engine::Target::Action(nightsky_engine::Action::AudioDevice { name: name.to_string(), connect: true }),
        })
        .collect()
}

/// What to tell you when it didn't work, and what to do about it.
fn failure(name: &str, why: Why) -> (String, &'static str) {
    match why {
        Why::NoAnswer => (format!("{name} didn't answer"), "Take it out of its case, near this PC, and check nothing else is using it"),
        Why::NoOutput => (format!("{name} linked, with no sound"), "Disconnect it and try again. If this keeps happening, remove it and pair it again in Windows"),
        Why::Refused { repairable: true } => (format!("Windows is refusing sound on {name}"), "Its sound format is out of date · choose Repair in the Sound panel"),
        Why::Refused { repairable: false } => (format!("Windows is refusing sound on {name}"), "Check it in Settings › Sound"),
    }
}

/// Asks Windows, on a thread of its own: earbuds can take most of a minute.
fn ask_windows(name: String, connect: bool) {
    ask_windows_after(name, connect, 0);
}

/// The same after a wait, for a radio that's just been switched on.
fn ask_windows_after(name: String, connect: bool, wait_ms: u64) {
    let _ = std::thread::Builder::new().name("nightsky-bluetooth".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(wait_ms));
        // SAFETY: COM for this thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        if let Err(why) = bt_audio::set_connected(&name, connect) {
            log::warn(format!("audio: asking {} failed: {why}", nightsky_win::audio_log::device(&name)));
        }
    });
}

impl App {
    /// You asked for it: connect, and don't stop until sound can reach it.
    pub(super) fn audio_connect(&mut self, name: &str) {
        let name = bt_audio::plain(name);
        log::info(format!("audio: asked to connect {}", nightsky_win::audio_log::device(&name)));
        self.audio.links.insert(name.clone(), Link::asked(self.now()));
        self.know_devices();
        // Already here, as earbuds that came back by themselves are: no output
        // will arrive to say so, and there's nothing to ask Windows for.
        let outputs = self.sound.audio.as_ref().and_then(|a| a.outputs().ok()).unwrap_or_default();
        if self.output_of(&outputs, &name).is_some() {
            self.audio_seen(&name, Seen::Output(true));
            self.audio_changed();
            return;
        }
        // Asking to connect is asking for Bluetooth to be on.
        if nightsky_win::system::bluetooth_on() == Some(false) {
            if let Some(system) = &self.dock.system {
                system.set_bluetooth(true);
            }
            ask_windows_after(name, true, RADIO_WAIT_MS);
        } else {
            ask_windows(name, true);
        }
        self.audio_changed();
    }

    /// Notes the microphone in use, unless it's a Bluetooth device's own.
    pub(super) fn remember_call_mic(&mut self) {
        let Some(mics) = self.sound.audio.as_ref().and_then(|a| a.mics().ok()) else { return };
        if let Some(mic) = mics.iter().find(|m| m.default && !m.bluetooth()) {
            self.audio.call_mic = Some(mic.id.clone());
        }
    }

    /// Windows hands calls to earbuds as they arrive. Unless you want that, calls
    /// keep the microphone they had, and the earbuds stay in high quality.
    fn keep_call_mic(&self, name: &str) {
        if self.engine.config().audio.calls_follow {
            return;
        }
        let Some(audio) = &self.sound.audio else { return };
        let earbuds = self.audio.known.iter().find(|d| bt_audio::same(&d.name, name)).and_then(|d| d.container.as_deref());
        let mics = audio.mics().unwrap_or_default();
        if let Some(mic) = call_mic_for(&mics, earbuds, self.audio.call_mic.as_deref()) {
            log::info(format!("audio: calls keep their microphone, not {}", nightsky_win::audio_log::device(name)));
            let _ = audio.set_mic(&mic);
        }
    }

    fn know_devices(&mut self) {
        if let Ok(known) = bt_audio::list() {
            self.audio.known = known;
        }
    }

    /// This device's output, if it has one now.
    fn output_of(&self, outputs: &[nightsky_win::audio::Output], name: &str) -> Option<nightsky_win::audio::Output> {
        self.owned(outputs, name).find(|o| !is_call_output(&o.name)).cloned()
    }

    /// Every output of this device, stereo and calls.
    fn owned<'a>(&'a self, outputs: &'a [nightsky_win::audio::Output], name: &'a str) -> impl Iterator<Item = &'a nightsky_win::audio::Output> {
        let device = self.audio.known.iter().find(move |d| bt_audio::same(&d.name, name));
        outputs.iter().filter(move |o| device.map_or_else(|| bt_audio::is_output(&o.name, name), |d| bt_audio::owns(d, &o.name, o.container.as_deref())))
    }

    /// You asked it to go, so its going isn't a loss to protect you from.
    pub(super) fn audio_disconnect(&mut self, name: &str) {
        let name = bt_audio::plain(name);
        log::info(format!("audio: asked to disconnect {}", nightsky_win::audio_log::device(&name)));
        self.audio.links.remove(&name);
        self.move_away(&name);
        ask_windows(name, false);
        self.audio_changed();
    }

    /// Before a device goes, sound stops and moves on, so nothing jumps.
    fn move_away(&mut self, name: &str) {
        let Some(outputs) = self.sound.audio.as_ref().and_then(|a| a.outputs().ok()) else { return };
        let Some(output) = self.output_of(&outputs, name).filter(|o| o.default) else { return };
        let settings = self.engine.config().audio.clone();
        if settings.pause_on_drop {
            self.sound.worker.send(MediaJob::PauseAll);
        }
        // Somewhere that stays: not another pair of Bluetooth earbuds about to go.
        let next = outputs.iter().filter(|o| o.id != output.id).min_by_key(|o| o.headphones);
        if let (Some(next), Some(audio)) = (next, &self.sound.audio) {
            let _ = audio.set_output_for(&next.id, settings.calls_follow);
        }
    }

    /// Bluetooth devices that connected or dropped.
    pub(super) fn on_links(&mut self) {
        let news = std::mem::take(&mut *LINK_NEWS.lock().unwrap_or_else(|p| p.into_inner()));
        for change in news {
            let name = bt_audio::plain(&change.name);
            self.desk.device(name.clone(), change.connected || change.battery_only, change.battery);
            // A connected device's battery level changed: only that, no news of it coming or going.
            if change.battery_only {
                if let Some(level) = change.battery {
                    log::info(format!("audio: battery {} {level}%", nightsky_win::audio_log::device(&change.name)));
                    let before = self.audio.battery.insert(name.clone(), level);
                    if super::signals::Signals::on(&self.signals.bluetooth) && before.is_some_and(|b| super::signals::ran_low(b, level)) {
                        self.island.show(Show::Chip { icon: "battery".into(), label: format!("{name} low · {level}%"), tone: Tone::Alert });
                    }
                }
                continue;
            }
            log::info(format!("audio: link {} {}", nightsky_win::audio_log::device(&change.name), if change.connected { "up" } else { "down" }));
            if let Some(level) = change.battery {
                self.audio.battery.insert(name.clone(), level);
            }
            if self.audio.links.contains_key(&name) {
                self.audio_seen(&name, Seen::Link(change.connected));
            } else if !self.makes_sound(&name) {
                self.bluetooth_chip(&change);
            }
        }
        self.audio_changed();
    }

    /// One that doesn't make sound just comes and goes on the island.
    fn bluetooth_chip(&self, change: &Change) {
        if !super::signals::Signals::on(&self.signals.bluetooth) {
            return;
        }
        let label = match (change.connected, change.battery) {
            (true, Some(b)) => format!("{} · {b}%", change.name),
            (true, None) => format!("{} connected", change.name),
            (false, _) => format!("{} disconnected", change.name),
        };
        let tone = if change.connected { Tone::Good } else { Tone::Plain };
        self.island.show(Show::Chip { icon: "bluetooth".into(), label, tone });
    }

    fn makes_sound(&self, name: &str) -> bool {
        self.dock.system.as_ref().is_some_and(|s| s.status().paired.iter().any(|p| p.audio && bt_audio::same(&p.name, name)))
    }

    /// Outputs came or went: wait for the quiet, then look.
    pub(super) fn on_outputs(&self) {
        self.later(TIMER_OUTPUTS, OUTPUTS_SETTLE_MS);
    }

    pub(super) fn outputs_settled(&mut self) {
        let Some(outputs) = self.sound.audio.as_ref().and_then(|a| a.outputs().ok()) else { return };
        self.know_devices();
        self.remember_call_mic();
        for name in self.audio.links.keys().cloned().collect::<Vec<_>>() {
            let there = self.output_of(&outputs, &name).is_some();
            self.audio_seen(&name, Seen::Output(there));
        }
        // Earbuds often connect by themselves. Windows moves the sound, so all
        // that's left is finding out if it'll work.
        let paired = self.dock.system.as_ref().map(|s| s.status().paired).unwrap_or_default();
        for device in paired.iter().filter(|p| p.audio) {
            let name = bt_audio::plain(&device.name);
            if self.audio.links.contains_key(&name) {
                continue;
            }
            if self.output_of(&outputs, &name).is_some() {
                let (link, todo) = Link::arrived(self.now());
                self.audio.links.insert(name.clone(), link);
                self.audio_do(&name, todo);
            } else if self.owned(&outputs, &name).next().is_some() {
                // Back on its call profile alone: stereo is one request away.
                self.audio.links.insert(name, Link::joined_for_calls(self.now()));
            }
        }
        self.audio_changed();
    }

    fn audio_seen(&mut self, name: &str, seen: Seen) {
        let now = self.now();
        let Some(link) = self.audio.links.get_mut(name) else { return };
        let todo = link.seen(seen, now);
        self.audio_do(name, todo);
    }

    /// A stage's time ran out.
    pub(super) fn audio_tick(&mut self) {
        let now = self.now();
        for name in self.audio.links.keys().cloned().collect::<Vec<_>>() {
            let todo = self.audio.links.get_mut(&name).map(|l| l.tick(now)).unwrap_or_default();
            self.audio_do(&name, todo);
        }
        self.audio_changed();
    }

    fn audio_do(&mut self, name: &str, todo: Vec<Do>) {
        for what in todo {
            match what {
                Do::AskAgain => ask_windows(name.to_string(), true),
                Do::MoveSound => self.move_sound(name),
                Do::CheckStream => self.check_stream(name),
                Do::SayReady => {
                    self.keep_call_mic(name);
                    let battery = self.audio.battery.get(name).copied();
                    // One that took a while is on the island already: it ends there.
                    // One that came at once just says so in passing.
                    match self.activity_like(&link_id(name)).filter(|a| !matches!(a.phase, Phase::Done | Phase::Failed)) {
                        Some(mut a) => {
                            a.title = name.to_string();
                            self.activity(a);
                            self.activity_ends(&link_id(name), false, Some(connected_words(battery)));
                        }
                        None => {
                            let label = match battery {
                                Some(level) => format!("Sound on {name} · {level}%"),
                                None => format!("Sound on {name}"),
                            };
                            self.island.show(Show::Chip { icon: "headphones".into(), label, tone: Tone::Good });
                        }
                    }
                    self.later(TIMER_STRANDED, STRANDED_MS);
                }
                Do::SayFailed => self.say_failed(name),
                Do::Protect => self.protect(name),
            }
        }
    }

    /// Sound goes to it, which is why you connected it. Calls stay where they
    /// are unless you say: Bluetooth earbuds drop to low quality for a call.
    fn move_sound(&self, name: &str) {
        let Some(audio) = &self.sound.audio else { return };
        let settings = &self.engine.config().audio;
        if !settings.move_on_connect {
            return;
        }
        let output = audio.outputs().ok().and_then(|o| self.output_of(&o, name));
        if let Some(output) = output {
            let _ = audio.set_output_for(&output.id, settings.calls_follow);
        }
    }

    fn check_stream(&mut self, name: &str) {
        let Some(audio) = &self.sound.audio else { return };
        let Some(id) = audio.outputs().ok().and_then(|o| self.output_of(&o, name)).map(|o| o.id) else { return };
        let health = audio.output_health().unwrap_or_default();
        let Some(output) = health.iter().find(|h| h.id == id) else { return };
        if !output.opens {
            log::warn(format!("audio: {} refuses streams (device {} Hz, mixer {} Hz)", nightsky_win::audio_log::device(&output.name), output.device_hz, output.mixer_hz));
        }
        self.audio_seen(name, Seen::Stream { opens: output.opens, repairable: output.repairable() });
    }

    fn say_failed(&mut self, name: &str) {
        let Some(Stage::Failed(why)) = self.audio.links.get(name).map(|l| l.stage) else { return };
        let (title, text) = failure(name, why);
        log::warn(format!("audio: {}", failure(&nightsky_win::audio_log::device(name), why).0));
        // On the island already, it fails there, and stays until you look.
        match self.activity_like(&link_id(name)).filter(|a| !matches!(a.phase, Phase::Done | Phase::Failed)) {
            Some(mut a) => {
                a.title = title;
                a.detail = text.into();
                a.clock = None;
                a.phase = Phase::Failed;
                a.buttons = match why {
                    Why::Refused { repairable: true } => vec![Button::new("Repair", "refresh", Does::Repair(name.to_string()))],
                    _ => vec![Button::new("Try again", "headphones", Does::Run(nightsky_engine::Action::AudioDevice { name: name.to_string(), connect: true }))],
                };
                a.buttons.push(Button::new("Put away", "close", Does::Hide));
                self.activity(a);
            }
            None => self.island.show(Show::Notice { icon: "headphones".into(), title, text: text.into() }),
        }
    }

    /// A device on its way to working is a live activity while it takes its
    /// time: Connecting, then Opening sound. It ends as ready or failed (see
    /// `audio_do`), or goes when the link does.
    fn link_activities(&mut self) {
        let on = self.engine.config().island.activities && super::signals::Signals::on(&self.signals.bluetooth);
        let busy: Vec<(String, Stage)> = if on { self.audio.links.iter().filter(|(_, l)| l.busy()).map(|(n, l)| (n.clone(), l.stage)).collect() } else { Vec::new() };
        for old in self.activities_from("bt:") {
            if self.activity_running(&old) && !busy.iter().any(|(n, _)| link_id(n) == old) {
                self.activity_gone(&old);
            }
        }
        for (name, stage) in busy {
            let since = self.activity_clock(&link_id(&name)).filter(|_| self.activity_running(&link_id(&name)));
            self.activity(connecting(&name, stage, since));
        }
    }

    /// It went from under what was playing. Sound shouldn't jump out of the
    /// speakers, so playing stops, as a phone does, and it's tried once more.
    fn protect(&mut self, name: &str) {
        log::info(format!("audio: lost {}", nightsky_win::audio_log::device(name)));
        let settings = self.engine.config().audio.clone();
        if settings.pause_on_drop {
            self.sound.worker.send(MediaJob::PauseAll);
        }
        let text = if settings.pause_on_drop { "Paused so it doesn't play from the speakers" } else { "Sound moved to another output" };
        self.island.show(Show::Notice { icon: "headphones".into(), title: format!("{name} disconnected"), text: text.into() });
        if settings.reconnect {
            self.audio.links.insert(name.to_string(), Link::rejoin(self.now()));
            ask_windows(name.to_string(), true);
        }
    }

    /// Runs the repair you chose, then finds out if it worked.
    pub(super) fn audio_repair(&mut self, name: &str) {
        let Some(audio) = &self.sound.audio else { return };
        let Some(id) = audio.outputs().ok().and_then(|o| self.output_of(&o, name)).map(|o| o.id) else { return };
        match audio.repair_output(&id) {
            Ok(_) => log::info(format!("audio: repaired {}", nightsky_win::audio_log::device(name))),
            Err(e) => log::warn(format!("audio: repairing {} failed: {e}", nightsky_win::audio_log::device(name))),
        }
        let now = self.now();
        if let Some(link) = self.audio.links.get_mut(&bt_audio::plain(name)) {
            let todo = link.recheck(now);
            self.audio_do(&bt_audio::plain(name), todo);
        }
        self.audio_changed();
    }

    /// Sound has moved: says if a program didn't come with it. An app can stay on
    /// an output of its own on purpose, so this is only said, never undone.
    pub(super) fn audio_stranded(&mut self) {
        let Some(audio) = &self.sound.audio else { return };
        for (app, output) in audio.stranded().unwrap_or_default() {
            log::warn(format!("audio: {app} stayed on {}", nightsky_win::audio_log::device(&output)));
            self.island.show(Show::Chip { icon: "speaker".into(), label: format!("{} stayed on {output}", app.trim_end_matches(".exe")), tone: Tone::Plain });
        }
    }

    /// Everything that shows this gets told, and the next deadline is set.
    fn audio_changed(&mut self) {
        self.link_activities();
        let now = self.now();
        let next = self.audio.links.values().filter_map(Link::deadline).min();
        if let Some(at) = next {
            self.later(TIMER_AUDIO, at.saturating_sub(now).clamp(50, 60_000) as u32);
        }
        self.dock_status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stage_has_words_and_only_a_stale_mixer_offers_repair() {
        let mut devices = AudioDevices::default();
        devices.links.insert("Buds".into(), Link::asked(0));
        let lines = devices.lines();
        assert_eq!(lines[0].words, "Connecting");
        assert_eq!(with_battery("In use", Stage::Ready, Some(80)), "In use · 80%");
        assert_eq!(with_battery("Connecting", Stage::Asking, Some(80)), "Connecting", "only once it's working");
        assert!(lines[0].busy);
        assert!(!lines[0].repair);
        assert_eq!(words(Stage::Failed(Why::Refused { repairable: true })), "Repair");
        assert_eq!(words(Stage::Failed(Why::Refused { repairable: false })), "Refuses sound");
    }

    #[test]
    fn a_device_taking_its_time_is_an_activity_that_keeps_its_clock() {
        let a = connecting("Buds", Stage::Asking, None);
        assert_eq!((a.id.as_str(), a.title.as_str(), a.detail.as_str()), ("bt:buds", "Connecting Buds", "Connecting"));
        assert_eq!(a.buttons[0].does, Does::Run(nightsky_engine::Action::AudioDevice { name: "Buds".into(), connect: false }), "Cancel lets it go");
        let start = Clock::Since(std::time::Instant::now() - std::time::Duration::from_secs(9));
        let later = connecting("Buds", Stage::Opening, Some(start));
        assert_eq!(later.detail, "Opening sound");
        assert_eq!(later.clock, Some(start), "the next stage keeps counting from the start");
        assert_eq!(connected_words(Some(80)), "Connected · 80%");
        assert_eq!(connected_words(None), "Connected");
    }

    #[test]
    fn the_ring_offers_what_is_paired_and_not_connected() {
        let entries = connect_entries([("Buds", false), ("Speaker", true)].into_iter());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label, "Buds");
        assert_eq!(entries[0].target, nightsky_engine::Target::Action(nightsky_engine::Action::AudioDevice { name: "Buds".into(), connect: true }));
    }

    fn mic(id: &str, container: &str, default: bool) -> Mic {
        Mic { id: id.into(), default, container: Some(container.into()), bus: "USB".into(), ..Mic::default() }
    }

    #[test]
    fn calls_go_back_to_the_microphone_they_had() {
        let mics = [mic("laptop", "pc", false), mic("camera", "cam", false), mic("buds", "b", true)];
        assert_eq!(call_mic_for(&mics, Some("b"), Some("camera")).as_deref(), Some("camera"));
    }

    #[test]
    fn with_nothing_remembered_any_microphone_that_is_not_theirs_will_do() {
        let mics = [mic("buds", "b", true), mic("laptop", "pc", false)];
        assert_eq!(call_mic_for(&mics, Some("b"), None).as_deref(), Some("laptop"));
        assert_eq!(call_mic_for(&mics, Some("b"), Some("gone")).as_deref(), Some("laptop"));
    }

    #[test]
    fn the_pcs_own_microphone_comes_before_a_virtual_one() {
        let virtual_one = Mic { bus: "ROOT".into(), ..mic("virtual", "pc", false) };
        let mics = [mic("buds", "b", true), virtual_one, mic("laptop", "pc", false)];
        assert_eq!(call_mic_for(&mics, Some("b"), None).as_deref(), Some("laptop"));
    }

    #[test]
    fn a_virtual_microphone_you_chose_is_still_yours() {
        let virtual_one = Mic { bus: "ROOT".into(), ..mic("virtual", "pc", false) };
        let mics = [mic("buds", "b", true), virtual_one, mic("laptop", "pc", false)];
        assert_eq!(call_mic_for(&mics, Some("b"), Some("virtual")).as_deref(), Some("virtual"));
    }

    #[test]
    fn the_call_profile_is_not_the_output_you_want_for_sound() {
        assert!(is_call_output("Headset (Buds Hands-Free)"));
        assert!(!is_call_output("Headphones (Buds)"));
    }

    #[test]
    fn nothing_changes_unless_the_earbuds_took_the_microphone() {
        let mics = [mic("buds", "b", false), mic("laptop", "pc", true)];
        assert_eq!(call_mic_for(&mics, Some("b"), Some("laptop")), None);
    }

    #[test]
    fn earbuds_with_the_only_microphone_keep_it() {
        assert_eq!(call_mic_for(&[mic("buds", "b", true)], Some("b"), None), None);
    }

    #[test]
    fn a_failure_says_what_to_do_about_it() {
        for why in [Why::NoAnswer, Why::NoOutput, Why::Refused { repairable: true }, Why::Refused { repairable: false }] {
            let (title, text) = failure("Buds", why);
            assert!(title.contains("Buds"));
            assert!(!text.is_empty());
        }
    }

    #[test]
    fn sleep_clears_what_was_under_way_and_keeps_what_was_settled() {
        let mut devices = AudioDevices::default();
        devices.links.insert("Busy".into(), Link::asked(0));
        let mut settled = Link::asked(0);
        settled.seen(Seen::Output(true), 1);
        settled.seen(Seen::Stream { opens: true, repairable: false }, 2);
        devices.links.insert("Ready".into(), settled);
        devices.forget_busy();
        assert!(devices.links.contains_key("Ready"));
        assert!(!devices.links.contains_key("Busy"));
    }
}
