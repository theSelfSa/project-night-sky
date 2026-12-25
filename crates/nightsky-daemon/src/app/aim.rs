//! A wheel driven by a pointer: following where it goes, and what it clicks.

use nightsky_engine::Hand;
use nightsky_protocol::Control;

use super::App;
use crate::island::WheelPointer;

/// How often the pointer is read while a wheel is up.
pub(super) const EVERY_MS: u32 = 16;
/// A notch of a mouse wheel.
const NOTCH: i32 = 120;
/// Pixels the pointer has to move to count: a resting hand isn't aiming.
const STILL_PX: i32 = 2;

/// Where the pointer was when the wheel came up, and when it was last looked at.
#[derive(Debug, Default)]
pub(super) struct Aim {
    /// None until the next look: the wheel has only just come up.
    from: Option<(i32, i32)>,
    last: (i32, i32),
    on: bool,
    /// Scrolling not yet a whole notch, from a touchpad.
    scrolled: i32,
}

impl Aim {
    pub(super) fn on(&self) -> bool {
        self.on
    }

    pub(super) fn sync(&mut self, aiming: bool) {
        if !aiming {
            *self = Self::default();
        }
        self.on = aiming;
    }

    /// Aiming is from here: where the button went down.
    pub(super) fn start_at(&mut self, at: (i32, i32)) {
        self.from = Some(at);
    }

    /// Aiming starts over from where the pointer is now.
    fn restart(&mut self) {
        self.from = None;
    }

    /// How far the pointer is from where it started, if it moved since last time.
    fn moved(&mut self, now: (i32, i32)) -> Option<(f32, f32)> {
        let from = *self.from.get_or_insert(now);
        if self.last != (0, 0) && (now.0 - self.last.0).abs().max((now.1 - self.last.1).abs()) < STILL_PX {
            return None;
        }
        self.last = now;
        Some(((now.0 - from.0) as f32, (now.1 - from.1) as f32))
    }

    /// Adds scrolling, and gives back whole notches: positive is up.
    fn notches(&mut self, delta: i32) -> i32 {
        self.scrolled += delta;
        let whole = self.scrolled / NOTCH;
        self.scrolled -= whole * NOTCH;
        whole
    }
}

impl App {
    pub(super) fn aim_tick(&mut self) {
        if !self.aim.on() {
            return;
        }
        let mut at = windows::Win32::Foundation::POINT::default();
        // SAFETY: fills a local point.
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) }.is_ok() {
            if let Some((dx, dy)) = self.aim.moved((at.x, at.y)) {
                let now = self.now();
                let effects = self.engine.aim(dx, dy, now);
                self.apply(effects);
                self.schedule_tick();
            }
        }
        self.sync_aim();
    }

    /// A click or a scroll on the wheel's window.
    pub(super) fn on_wheel_pointer(&mut self, what: WheelPointer) {
        let now = self.now();
        match what {
            WheelPointer::Left => self.press_for(Hand::Mouse, Control::KnobPress, now),
            WheelPointer::Right => {
                let effects = self.engine.swap_wheel(Hand::Mouse, now);
                self.apply(effects);
                self.aim.restart();
            }
            WheelPointer::Middle => self.put_wheel_away(),
            WheelPointer::Scroll(delta) => self.scroll_notches(delta, now),
        }
        self.schedule_tick();
    }

    /// The mouse wheel as the knob: up is a turn left, as on a wheel of items.
    pub(super) fn scroll_notches(&mut self, delta: i32, now: u64) {
        let notches = self.aim.notches(delta);
        let control = if notches > 0 { Control::KnobLeft } else { Control::KnobRight };
        for _ in 0..notches.abs() {
            self.on_hand(Hand::Mouse, control, true, now);
        }
    }

    fn put_wheel_away(&mut self) {
        let effects = self.engine.quiet();
        self.apply(effects);
    }
}

#[cfg(test)]
mod tests {
    use super::Aim;

    #[test]
    fn it_measures_from_where_the_wheel_came_up() {
        let mut aim = Aim::default();
        aim.sync(true);
        assert_eq!(aim.moved((500, 500)), Some((0.0, 0.0)));
        assert_eq!(aim.moved((540, 470)), Some((40.0, -30.0)));
    }

    #[test]
    fn a_resting_hand_is_not_aiming() {
        let mut aim = Aim::default();
        aim.sync(true);
        aim.moved((500, 500));
        assert_eq!(aim.moved((501, 500)), None);
        assert_eq!(aim.moved((502, 500)), Some((2.0, 0.0)));
    }

    #[test]
    fn a_new_wheel_starts_over() {
        let mut aim = Aim::default();
        aim.sync(true);
        aim.moved((500, 500));
        aim.moved((600, 500));
        aim.restart();
        aim.moved((650, 500));
        assert_eq!(aim.moved((660, 500)), Some((10.0, 0.0)));
        aim.sync(false);
        assert!(!aim.on());
        assert_eq!(aim.from, None);
    }

    #[test]
    fn scrolling_adds_up_to_whole_notches() {
        let mut aim = Aim::default();
        assert_eq!(aim.notches(40), 0);
        assert_eq!(aim.notches(40), 0);
        assert_eq!(aim.notches(40), 1);
        assert_eq!(aim.notches(-240), -2);
    }
}
