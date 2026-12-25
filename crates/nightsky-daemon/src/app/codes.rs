//! Sign-in codes, from notifications: one that comes with a message is on the
//! island with Copy, for a couple of minutes. `nightsky_engine::codes` tells a
//! code from the numbers that look like one.
//!
//! A code is a secret. It's kept only while it's on the island, in memory;
//! it's never logged, and nothing that prints here can say it. The island
//! stays out of screen sharing while it shows one, whatever the setting says.
//! A copied one is marked for clipboard histories to leave alone, and it's
//! taken off the clipboard after a minute if it's still there.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nightsky_engine::{Action, codes};
use nightsky_win::clipboard;
use nightsky_win::system::Note;

use super::actions::Outcome;
use super::activities::{Activity, Button, Does, Kind};
use super::{App, TIMER_CODE, WM_APP_CODE};
use crate::island::Phase;
use crate::log;

/// The one code on show: a newer one takes its place. The island knows by
/// this that what it draws is a secret.
pub(super) const ID: &str = crate::island::SECRET;
/// How long it's offered: most codes are used at once or not at all.
const OFFERED: Duration = Duration::from_secs(150);
/// How long a copied one stays on the clipboard.
const ON_CLIPBOARD_MS: u32 = 60_000;
/// A notification older than this isn't news (seconds): Windows gives them
/// all again after a restart or a sign-in.
const NEWS_S: i64 = 120;

/// A code that came: no `Debug`, so nothing can print it.
#[derive(Clone)]
struct Came {
    code: String,
    app: String,
    app_id: String,
}

/// Which notifications have been looked at. What was there before it started
/// isn't offered.
#[derive(Default)]
struct Seen(Option<HashSet<u32>>);

impl Seen {
    /// The code in the newest of the new notifications that have one: what
    /// else came since doesn't hide it.
    fn look(&mut self, notes: &[Note], now: i64) -> Option<Came> {
        let before = self.0.replace(notes.iter().map(|n| n.id).collect())?;
        notes
            .iter()
            .filter(|n| !before.contains(&n.id) && n.at.is_none_or(|at| (now - at).abs() <= NEWS_S))
            .filter_map(|n| Some((n, codes::find([n.title.as_str(), &n.text, &n.more])?)))
            .max_by_key(|(n, _)| (n.at, n.id))
            .map(|(n, code)| Came { code, app: n.app.clone(), app_id: n.app_id.clone() })
    }
}

#[derive(Default)]
pub(super) struct Codes {
    came: Arc<Mutex<Option<Came>>>,
    wanted: Arc<AtomicBool>,
    /// The copied one's mark on the clipboard.
    copied: Option<clipboard::Mark>,
}

impl Codes {
    /// What the watch on notifications asks and tells (`sources.rs`).
    pub fn ear(&self, hwnd: isize) -> nightsky_win::calls::Ear {
        let (wanted, came) = (self.wanted.clone(), self.came.clone());
        let mut seen = Seen::default();
        nightsky_win::calls::Ear {
            wanted: Box::new(move || wanted.load(Ordering::Acquire)),
            heard: Box::new(move |notes| {
                let Some(notes) = notes else {
                    seen = Seen::default();
                    return;
                };
                let now = crate::now::unix() as i64;
                let Some(found) = seen.look(notes, now) else { return };
                *came.lock().unwrap_or_else(|p| p.into_inner()) = Some(found);
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                // SAFETY: posts to our own window.
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_CODE, WPARAM(0), LPARAM(0)) };
            }),
        }
    }
}

fn offered(came: &Came) -> Activity {
    let mut a = Activity::new(ID, Kind::Call, "Sign-in code");
    a.app = (!came.app_id.is_empty()).then(|| came.app_id.clone());
    a.icon = "lock".into();
    a.detail = came.app.clone();
    a.value = came.code.clone();
    a.stale = OFFERED;
    a.buttons = vec![Button::new("Copy", "copy", Does::Run(Action::CopyCode)), Button::new("Hide", "close", Does::Hide)];
    a
}

/// The same once it's copied: the code itself is gone from it.
fn copied(mut a: Activity) -> Activity {
    a.title = "Code copied".into();
    a.detail = "Leaves the clipboard in a minute".into();
    a.value = "Copied".into();
    a.phase = Phase::Done;
    a.buttons.clear();
    a
}

/// Does it until it works, after each of these waits (ms).
fn tried(waits: impl IntoIterator<Item = u64>, mut does: impl FnMut() -> bool) -> bool {
    waits.into_iter().any(|ms| {
        std::thread::sleep(Duration::from_millis(ms));
        does()
    })
}

impl App {
    /// Whether codes are looked for: live activities and this one on, and
    /// notifications yours to let Project Night Sky read.
    pub(super) fn codes_setting_changed(&mut self) {
        let island = &self.engine.config().island;
        let wanted = island.activities && island.activity_codes && island.notifications;
        self.codes.wanted.store(wanted, Ordering::Release);
    }

    /// A message brought a code.
    pub(super) fn on_code(&mut self) {
        let came = self.codes.came.lock().unwrap_or_else(|p| p.into_inner()).take();
        let Some(came) = came.filter(|_| !self.paused()) else { return };
        // A new one is news though the last was put away.
        self.activity_gone(ID);
        self.activity(offered(&came));
        log::info("codes: one came with a notification");
    }

    /// Copies the code on show.
    pub(super) fn copy_code(&mut self) -> Outcome {
        let Some(a) = self.activity_like(ID).filter(|a| a.phase != Phase::Done) else { return Err("No sign-in code has come".into()) };
        let Some(mark) = clipboard::set_secret(&a.value) else { return Err("The clipboard is busy. Try again".into()) };
        self.codes.copied = Some(mark);
        self.later(TIMER_CODE, ON_CLIPBOARD_MS);
        self.activity(copied(a));
        Ok(None)
    }

    /// Its minute is up, or Project Night Sky ends: off the clipboard, unless something
    /// was copied since. Busy, it's tried again (`again`).
    pub(super) fn clear_code(&mut self, again: bool) {
        let Some(mark) = self.codes.copied.take() else { return };
        if !again {
            // Project Night Sky is ending, so there's no later: whoever has the
            // clipboard seldom keeps it for longer than this.
            if !tried([0, 15, 30, 60, 100], || clipboard::clear_secret(&mark)) {
                log::warn("codes: the clipboard was busy, so a copied code may still be on it");
            }
            return;
        }
        if clipboard::clear_secret(&mark) {
            return;
        }
        self.codes.copied = Some(mark);
        self.later(TIMER_CODE, 500);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, text: &str, at: Option<i64>) -> Note {
        Note { id, app: "Messages".into(), app_id: "Example.Messages".into(), title: "Example".into(), text: text.into(), at, ..Note::default() }
    }

    #[test]
    fn only_a_new_message_offers_its_code() {
        let old = note(1, "Your verification code is 111111", Some(1000));
        let mut seen = Seen::default();
        assert!(seen.look(std::slice::from_ref(&old), 1001).is_none(), "it was there before");
        let new = note(2, "Your verification code is 222222", Some(1010));
        let list = [old.clone(), new.clone()];
        assert_eq!(seen.look(&list, 1011).map(|c| c.code).as_deref(), Some("222222"));
        assert!(seen.look(&list, 1012).is_none(), "once");
        assert!(seen.look(std::slice::from_ref(&old), 1013).is_none(), "dismissed");
        let late = note(3, "Your verification code is 333333", Some(1010));
        assert!(seen.look(&[old.clone(), late], 1010 + NEWS_S + 1).is_none(), "an old one given again");
        assert!(seen.look(&[old, note(4, "See you at 18:30", Some(1500))], 1500).is_none());
    }

    #[test]
    fn the_newest_of_two_is_offered_and_one_with_no_time_counts() {
        let mut seen = Seen(Some(HashSet::new()));
        let both = [note(8, "Your code is 888888", Some(2000)), note(7, "Your code is 777777", Some(2003))];
        assert_eq!(seen.look(&both, 2004).map(|c| c.code).as_deref(), Some("777777"));
        assert_eq!(Seen(Some(HashSet::new())).look(&[note(9, "Your code is 999999", None)], 5).map(|c| c.code).as_deref(), Some("999999"));
    }

    #[test]
    fn a_message_after_the_code_doesnt_hide_it() {
        let both = [note(7, "Your code is 777777", Some(2000)), note(8, "See you at 18:30", Some(2003)), note(9, "No time on this one", None)];
        assert_eq!(Seen(Some(HashSet::new())).look(&both, 2004).map(|c| c.code).as_deref(), Some("777777"));
    }

    #[test]
    fn a_busy_clipboard_is_tried_again_and_not_for_ever() {
        let mut n = 0;
        assert!(tried([0, 1, 1], || { n += 1; n == 2 }) && n == 2, "it stops once it works");
        let mut n = 0;
        assert!(!tried([0, 1, 1], || { n += 1; false }) && n == 3);
    }

    #[test]
    fn the_offer_has_the_code_and_the_copied_one_doesnt() {
        let a = offered(&Came { code: "482910".into(), app: "Messages".into(), app_id: String::new() });
        assert_eq!((a.value.as_str(), a.buttons[0].does.clone()), ("482910", Does::Run(Action::CopyCode)));
        assert!(a.prominent && a.stale <= Duration::from_secs(180));
        let a = copied(a);
        assert!(!format!("{a:?}").contains("482910") && a.phase == Phase::Done);
    }
}
