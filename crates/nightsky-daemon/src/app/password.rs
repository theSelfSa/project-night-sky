//! Keeping typing from learning what goes into a password box. The question is
//! asked on a thread of its own, and again when focus moves inside the app, and
//! until the answer comes typing carries on as it was.

use nightsky_win::focus::{self, PasswordAsker};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_FOCUS, KillTimer, SetTimer, WINEVENT_OUTOFCONTEXT};

use super::{App, TIMER_PASSWORD_ASK, TIMER_PASSWORD_LATE, WINDOW, WM_APP_PASSWORD, post_to_app_with};
use crate::log;

/// How long an answer gets before typing goes private anyway.
const ANSWER_MS: u32 = 300;
/// Focus moves in small runs: ask once it has landed.
const FOCUS_SETTLE_MS: u32 = 50;

pub(super) struct PasswordWatch {
    asker: PasswordAsker,
    /// The question out now. An answer to any other is about a field left behind.
    asked: usize,
    private: bool,
    /// One of Project Night Sky's own panels has a password box up, which nothing can ask about.
    own_box: bool,
    /// Follows the keyboard focus inside the app in front while typing is open.
    hook: Option<HWINEVENTHOOK>,
}

impl PasswordWatch {
    pub(super) fn new() -> Self {
        let asker = PasswordAsker::start(|question, password| post_to_app_with(WM_APP_PASSWORD, WPARAM(question), LPARAM(password as isize)));
        Self { asker, asked: 0, private: false, own_box: false, hook: None }
    }
}

/// Whether an answer is about what's being typed into now.
fn counts(asked: usize, question: usize, typing: bool) -> bool {
    typing && question == asked
}

unsafe extern "system" fn focus_moved(_hook: HWINEVENTHOOK, _event: u32, _hwnd: HWND, _object: i32, _child: i32, _thread: u32, _time: u32) {
    let window = HWND(WINDOW.load(std::sync::atomic::Ordering::Acquire) as *mut _);
    // SAFETY: a timer on our own window.
    unsafe { SetTimer(Some(window), TIMER_PASSWORD_ASK, FOCUS_SETTLE_MS, None) };
}

impl App {
    /// A panel's text box came up or went. It took the keyboard, so the window
    /// in front has changed, and Windows doesn't say so for one of our own. All
    /// the box ever takes is a password, so typing learns nothing from it.
    pub(super) fn panel_box(&mut self, up: bool) {
        self.nav.wants_text(up);
        self.password.own_box = up;
        self.update_focus(false);
        if self.engine.typing_open() {
            self.set_private(up);
        }
    }

    /// Typing came up on the island.
    pub(super) fn typing_opened(&mut self) {
        self.password.private = false;
        if self.password.own_box {
            self.set_private(true);
        }
        // SAFETY: our own out-of-context hook, removed in `typing_closed`.
        let hook = unsafe { SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, None, Some(focus_moved), focus::foreground_pid(), 0, WINEVENT_OUTOFCONTEXT) };
        self.password.hook = (!hook.is_invalid()).then_some(hook);
        self.ask_password();
    }

    pub(super) fn typing_closed(&mut self) {
        // SAFETY: our own hook and timers.
        unsafe {
            if let Some(hook) = self.password.hook.take() {
                let _ = UnhookWinEvent(hook);
            }
            let _ = KillTimer(Some(self.hwnd), TIMER_PASSWORD_ASK);
            let _ = KillTimer(Some(self.hwnd), TIMER_PASSWORD_LATE);
        }
    }

    pub(super) fn ask_password(&mut self) {
        if !self.engine.typing_open() {
            return;
        }
        self.password.asked = self.password.asked.wrapping_add(1);
        if self.password.asker.ask(self.password.asked) {
            self.later(TIMER_PASSWORD_LATE, ANSWER_MS);
        } else {
            log::warn("an app isn't answering about password boxes, so typing learns nothing");
            self.set_private(true);
        }
    }

    pub(super) fn password_answer(&mut self, question: usize, password: bool) {
        if counts(self.password.asked, question, self.engine.typing_open()) {
            // SAFETY: our own timer.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_PASSWORD_LATE) };
            self.set_private(password || self.password.own_box);
        }
    }

    /// No answer in time. Not knowing counts as a password.
    pub(super) fn password_late(&mut self) {
        if self.engine.typing_open() {
            self.set_private(true);
        }
    }

    fn set_private(&mut self, on: bool) {
        if std::mem::replace(&mut self.password.private, on) != on {
            let effects = self.engine.set_typing_private(on);
            self.apply(effects);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::counts;

    #[test]
    fn only_the_answer_to_the_last_question_counts() {
        assert!(counts(3, 3, true));
        assert!(!counts(3, 2, true));
        assert!(!counts(3, 3, false));
    }
}
