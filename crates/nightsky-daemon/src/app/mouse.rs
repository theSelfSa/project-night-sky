//! Mouse buttons. A button mapped to a wheel has two jobs: tapped it's the button
//! it always was, and held it opens the wheel. Mapped to anything else it just does
//! that. Holding one and scrolling straight away makes it the knob.

use nightsky_engine::{Binding, Hand};
use nightsky_protocol::Control;
use nightsky_win::mouse::{self, Button, Event};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, WM_APP};

use super::{App, TIMER_HOLD};

/// How the hook reaches the app.
pub(super) const WM_APP_MOUSE: u32 = WM_APP + 23;

/// Where a mapped button has got to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Press {
    #[default]
    Up,
    /// Down, and too soon to say what for.
    Waiting(Button, Binding),
    /// Held long enough, and what it's mapped to has gone down.
    Holding(Button, Binding),
    /// Scrolled while down, so it's the knob until it's let go.
    Turning(Button),
    /// Mapped to something that isn't a wheel, which happened on the way down.
    Done(Button, Binding),
}

/// What happens next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Nothing,
    /// Wait to see if it's held.
    Wait,
    /// Press what it's mapped to.
    Press(Binding),
    /// Let go of what it's mapped to.
    Release(Binding),
    /// It was only a tap: the click goes out.
    Replay(Button),
    Turn(i32),
}

impl Press {
    /// A mapped button went down. `dual`: it opens a wheel, so a tap stays a click.
    pub(super) fn down(&mut self, button: Button, binding: Binding, dual: bool) -> Step {
        if dual {
            *self = Self::Waiting(button, binding);
            Step::Wait
        } else {
            *self = Self::Done(button, binding.clone());
            Step::Press(binding)
        }
    }

    /// It's been down long enough to be a hold.
    pub(super) fn held(&mut self) -> Step {
        match std::mem::take(self) {
            Self::Waiting(button, binding) => {
                *self = Self::Holding(button, binding.clone());
                Step::Press(binding)
            }
            other => {
                *self = other;
                Step::Nothing
            }
        }
    }

    pub(super) fn up(&mut self, button: Button) -> Step {
        let was = std::mem::take(self);
        match was {
            Self::Waiting(b, _) if b == button => Step::Replay(button),
            Self::Holding(b, binding) | Self::Done(b, binding) if b == button => Step::Release(binding),
            Self::Turning(b) if b == button => Step::Nothing,
            other => {
                *self = other;
                Step::Nothing
            }
        }
    }

    pub(super) fn scroll(&mut self, far: i32) -> Step {
        match self {
            Self::Waiting(button, _) => {
                *self = Self::Turning(*button);
                Step::Turn(far)
            }
            _ => Step::Turn(far),
        }
    }
}

impl App {
    /// Watches what's mapped for the app in front, unless it's a game.
    pub(super) fn sync_mouse(&mut self) {
        let on = self.engine.config().controls.mouse && !self.paused();
        let buttons: Vec<Button> = if on { self.engine.bindings().keys().filter_map(|name| Button::parse(name)).collect() } else { Vec::new() };
        mouse::watch_buttons(&buttons, self.hwnd.0 as isize, WM_APP_MOUSE);
        mouse::stand_aside(self.focus.front.game && self.engine.config().settings.game_guard);
    }

    /// An adjuster or a confirm is up, with no window of its own to take the mouse.
    pub(super) fn sync_mouse_capture(&self) {
        mouse::capture(self.engine.hand() == Hand::Mouse && self.engine.modal() && !self.engine.wheel_open());
    }

    pub(super) fn on_mouse(&mut self, event: Event) {
        let now = self.now();
        let step = match event {
            Event::Down(button) => {
                let name = button_name(button);
                match self.engine.bindings().remove(name) {
                    Some(binding) => {
                        let dual = self.engine.opens_wheel(&binding);
                        self.press.down(button, binding, dual)
                    }
                    // Mapped when it went down, and not any more.
                    None => Step::Replay(button),
                }
            }
            Event::Up(button) => {
                self.cancel_hold_timer();
                self.press.up(button)
            }
            Event::Scroll(far) => self.press.scroll(far),
            Event::Left => {
                self.press_for(Hand::Mouse, Control::KnobPress, now);
                Step::Nothing
            }
            Event::Right => {
                let effects = self.engine.quiet();
                self.apply(effects);
                Step::Nothing
            }
        };
        self.mouse_step(step, now);
        self.schedule_tick();
    }

    pub(super) fn hold_elapsed(&mut self) {
        let now = self.now();
        let step = self.press.held();
        self.mouse_step(step, now);
        self.schedule_tick();
    }

    fn cancel_hold_timer(&self) {
        // SAFETY: a timer on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_HOLD) };
    }

    fn mouse_step(&mut self, step: Step, now: u64) {
        match step {
            Step::Nothing => {}
            Step::Wait => self.later(TIMER_HOLD, self.engine.config().settings.mouse_hold_ms as u32),
            Step::Replay(button) => mouse::replay(button),
            Step::Press(Binding::Control(control)) if control.is_rotation() => self.on_hand(Hand::Mouse, control, true, now),
            Step::Press(Binding::Control(control)) => self.on_hand(Hand::Mouse, control, true, now),
            Step::Release(Binding::Control(control)) if control.is_rotation() => {}
            Step::Release(Binding::Control(control)) => self.on_hand(Hand::Mouse, control, false, now),
            Step::Press(Binding::Item(item)) => {
                let effects = self.engine.on_bound(Hand::Mouse, &item, true, now);
                self.apply(effects);
            }
            Step::Release(Binding::Item(item)) => {
                let effects = self.engine.on_bound(Hand::Mouse, &item, false, now);
                self.apply(effects);
            }
            Step::Turn(far) => {
                self.cancel_hold_timer();
                self.scroll_notches(far, now);
            }
        }
    }
}

fn button_name(button: Button) -> &'static str {
    match button {
        Button::Middle => "mouse3",
        Button::Back => "mouse4",
        Button::Forward => "mouse5",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel() -> Binding {
        Binding::Control(Control::SideLeftLower)
    }

    #[test]
    fn a_tap_stays_the_click_it_always_was() {
        let mut p = Press::default();
        assert_eq!(p.down(Button::Back, wheel(), true), Step::Wait);
        assert_eq!(p.up(Button::Back), Step::Replay(Button::Back));
        assert_eq!(p, Press::Up);
    }

    #[test]
    fn a_hold_opens_the_wheel_and_nothing_is_clicked() {
        let mut p = Press::default();
        p.down(Button::Back, wheel(), true);
        assert_eq!(p.held(), Step::Press(wheel()));
        assert_eq!(p.up(Button::Back), Step::Release(wheel()));
        assert_eq!(p, Press::Up);
    }

    #[test]
    fn a_scroll_while_waiting_makes_it_the_knob_and_no_wheel_opens() {
        let mut p = Press::default();
        p.down(Button::Back, wheel(), true);
        assert_eq!(p.scroll(120), Step::Turn(120));
        assert_eq!(p.held(), Step::Nothing, "the timer that was running does nothing");
        assert_eq!(p.scroll(-120), Step::Turn(-120));
        assert_eq!(p.up(Button::Back), Step::Nothing, "no click either");
        assert_eq!(p, Press::Up);
    }

    #[test]
    fn with_a_wheel_up_scrolling_still_turns_and_letting_go_still_lets_go() {
        let mut p = Press::default();
        p.down(Button::Back, wheel(), true);
        p.held();
        assert_eq!(p.scroll(120), Step::Turn(120));
        assert_eq!(p.up(Button::Back), Step::Release(wheel()));
    }

    #[test]
    fn a_button_mapped_to_an_action_acts_at_once_and_is_never_a_click() {
        let mut p = Press::default();
        let copy = Binding::Control(Control::TopRight);
        assert_eq!(p.down(Button::Forward, copy.clone(), false), Step::Press(copy.clone()));
        assert_eq!(p.up(Button::Forward), Step::Release(copy));
    }

    #[test]
    fn another_buttons_release_changes_nothing() {
        let mut p = Press::default();
        p.down(Button::Back, wheel(), true);
        assert_eq!(p.up(Button::Forward), Step::Nothing);
        assert_eq!(p.held(), Step::Press(wheel()));
    }
}
