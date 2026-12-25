//! Project Night Sky's own sounds: none until a pack is chosen. Windows plays each one
//! and lets go of the speakers as it ends, so no device is held between.

pub mod synth;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};

use nightsky_engine::vibe_config::SoundSettings;

use self::synth::{Event, Pack};
use crate::island::Show;

/// A pack is chosen. Silent, this is all a message costs.
static ON: AtomicBool = AtomicBool::new(false);
/// A wheel is up: it's told again with every turn, and opens only once.
static WHEEL: AtomicBool = AtomicBool::new(false);
static SET: Mutex<Option<(Pack, f32)>> = Mutex::new(None);
static TO: Mutex<Option<Sender<Event>>> = Mutex::new(None);

/// What `[sounds]` says now.
pub fn set(settings: &SoundSettings) {
    let set = Pack::parse(&settings.pack).filter(|_| settings.volume > 0).map(|p| (p, settings.volume.min(100) as f32 / 100.0));
    *SET.lock().unwrap_or_else(PoisonError::into_inner) = set;
    ON.store(set.is_some(), Ordering::Release);
    if set.is_none() {
        // The player has nothing more to wait for, and leaves.
        *TO.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Everything Project Night Sky shows passes here on its way to the screen.
pub fn heard(show: &Show) {
    if let Some(event) = event_of(show, &WHEEL) {
        play(event);
    }
}

fn event_of(show: &Show, wheel: &AtomicBool) -> Option<Event> {
    match show {
        Show::Wheel(_) => (!wheel.swap(true, Ordering::AcqRel)).then_some(Event::Open),
        Show::WheelEnd { chosen } => wheel.swap(false, Ordering::AcqRel).then_some(if *chosen { Event::Choose } else { Event::Close }),
        Show::Notice { .. } => Some(Event::Notice),
        Show::Failed { .. } | Show::Unavailable { .. } => Some(Event::Failed),
        _ => None,
    }
}

/// Plays one sound, if this is a moment for it.
pub fn play(event: Event) {
    if !ON.load(Ordering::Acquire) {
        return;
    }
    let mut to = TO.lock().unwrap_or_else(PoisonError::into_inner);
    if to.is_none() {
        let (tx, rx) = channel();
        if std::thread::Builder::new().name("nightsky-sounds".into()).spawn(move || player(&rx)).is_ok() {
            *to = Some(tx);
        }
    }
    if let Some(tx) = to.as_ref() {
        let _ = tx.send(event);
    }
}

/// What's going on that a sound could get in the way of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Around {
    /// An app has the microphone: a call, or a recording.
    mic: bool,
    /// A game, a film or a presentation has the screen.
    full_screen: bool,
    do_not_disturb: bool,
    locked: bool,
    /// Sound goes to a Bluetooth headset on its call side, or to Bluetooth at all.
    calls_side: bool,
    bluetooth: bool,
}

impl Around {
    fn now() -> Self {
        // SAFETY: no arguments.
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        let bus = nightsky_win::bt_audio::output_bus().unwrap_or_default();
        Self {
            mic: !nightsky_win::privacy::users("microphone").is_empty(),
            full_screen: crate::fullscreen::taken(Some(front.0 as isize).filter(|w| *w != 0)),
            do_not_disturb: nightsky_win::privacy::dnd(),
            locked: nightsky_win::power::session_locked(),
            calls_side: bus.eq_ignore_ascii_case("BTHHFENUM"),
            bluetooth: bus.to_ascii_uppercase().starts_with("BTH"),
        }
    }

    fn lets(self, event: Event) -> bool {
        if self.mic || self.full_screen || self.locked || self.calls_side {
            return false;
        }
        match event {
            Event::Notice => !self.do_not_disturb,
            // Bluetooth wakes for each sound, late and with a gap in front:
            // only what has something to say is worth that.
            Event::Open | Event::Choose | Event::Close => !self.bluetooth,
            Event::Failed => true,
        }
    }
}

fn player(rx: &Receiver<Event>) {
    // SAFETY: COM on this thread, to ask what the sound comes out of.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    while let Ok(mut event) = rx.recv() {
        // The newest only: a late sound is worse than none.
        while let Ok(newer) = rx.try_recv() {
            event = newer;
        }
        let Some((pack, volume)) = *SET.lock().unwrap_or_else(PoisonError::into_inner) else { continue };
        if Around::now().lets(event) {
            nightsky_win::shell::play_wav(&synth::wav(pack, event, volume));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [Event; 5] = synth::EVENTS;

    #[test]
    fn nothing_sounds_in_a_call_a_game_or_a_locked_session() {
        let quiet = Around::default();
        assert!(EVERY.iter().all(|e| quiet.lets(*e)));
        for around in [Around { mic: true, ..quiet }, Around { full_screen: true, ..quiet }, Around { locked: true, ..quiet }, Around { calls_side: true, bluetooth: true, ..quiet }] {
            assert!(EVERY.iter().all(|e| !around.lets(*e)), "{around:?}");
        }
        let held = Around { do_not_disturb: true, ..quiet };
        assert!(!held.lets(Event::Notice) && held.lets(Event::Choose));
        let headphones = Around { bluetooth: true, ..quiet };
        assert_eq!(EVERY.map(|e| headphones.lets(e)), [false, false, false, true, true]);
    }

    #[test]
    fn a_wheel_opens_once_however_often_it_turns() {
        let up = AtomicBool::new(false);
        let end = |chosen| Show::WheelEnd { chosen };
        assert_eq!(event_of(&end(false), &up), None, "nothing was open");
        let wheel = Show::Wheel(crate::island::sample_wheel(&nightsky_engine::Config::defaults()));
        assert_eq!([event_of(&wheel, &up), event_of(&wheel, &up), event_of(&wheel, &up)], [Some(Event::Open), None, None]);
        assert_eq!(event_of(&end(true), &up), Some(Event::Choose));
        assert_eq!([event_of(&wheel, &up), event_of(&end(false), &up)], [Some(Event::Open), Some(Event::Close)]);
        assert_eq!(event_of(&Show::Toggle, &up), None);
    }

    #[test]
    fn silent_by_default() {
        assert!(Pack::parse(&SoundSettings::default().pack).is_none());
    }
}
