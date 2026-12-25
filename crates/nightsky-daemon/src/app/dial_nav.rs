//! Who the dial belongs to. Most of the time that's the engine; while the dock,
//! a panel or the dashboard has it, its turns, clicks and Back go to the island
//! instead, and nothing reaches the engine by accident. The System wheel's key
//! always works, and being left alone for a while hands the dial back.

use nightsky_engine::{Hand, Item, Target};
use nightsky_protocol::Control;
use windows::Win32::UI::WindowsAndMessaging::KillTimer;

use super::{App, TIMER_NAV};
use crate::island::{Goal, Nav, Show};

/// How long the overlays keep the dial with nothing happening.
const IDLE_MS: u32 = 20_000;

/// Where one dial event goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Engine,
    Island(Nav),
    /// Taken, and nothing comes of it: the rest of the keys while the overlays have the dial.
    Swallowed,
    /// The overlays let go, and this goes to the engine.
    Leaves,
    /// Type opens over Start, its text going into Start's line.
    Type,
}

#[derive(Debug, Default)]
pub(super) struct DialNav {
    on: Option<Goal>,
    /// A box in a panel waits for text, which the Type wheel can bring.
    text: bool,
}

impl DialNav {
    pub(super) fn on(&self) -> bool {
        self.on.is_some()
    }

    pub(super) fn enter(&mut self, goal: Goal) {
        self.on = Some(goal);
    }

    pub(super) fn leave(&mut self) {
        self.on = None;
    }

    /// A box can be up with or without the dial: only the box says when it goes.
    pub(super) fn wants_text(&mut self, wanted: bool) {
        self.text = wanted;
    }

    /// Where a dial event goes. `held` is a key let go that went down before
    /// the overlays took the dial, and `engine_open` a wheel or typing that's up.
    pub(super) fn route(&mut self, control: Control, pressed: bool, held: bool, engine_open: bool) -> Route {
        if self.on.is_none() || held {
            return Route::Engine;
        }
        if self.on == Some(Goal::Start) {
            return start_route(control, pressed, engine_open);
        }
        if self.on == Some(Goal::Wall) {
            return wall_route(control, pressed);
        }
        // While a box waits for text, the wheel that brings it is left to work.
        if self.text && (engine_open || control == Control::SideLeftLower) {
            return Route::Engine;
        }
        match control {
            Control::SideLeftLower => {
                self.leave();
                Route::Leaves
            }
            Control::KnobLeft | Control::KnobPressLeft => Route::Island(Nav::Turn(false)),
            Control::KnobRight | Control::KnobPressRight => Route::Island(Nav::Turn(true)),
            // It arrives as a down and an up together, on release.
            Control::KnobPress if pressed => Route::Island(Nav::Click),
            Control::TopMiddle if pressed => Route::Island(Nav::Back),
            // The key that opens an app's actions elsewhere opens menus here.
            Control::SideRightLower if pressed => Route::Island(Nav::Menu),
            _ => Route::Swallowed,
        }
    }

    /// The idle time ran out: true if that hands the dial back. A box waiting
    /// for slow typing on the dial isn't idle, nor is a menu that's open.
    fn lapses(&self) -> bool {
        self.on() && !self.text && !matches!(self.on, Some(Goal::Start | Goal::Wall | Goal::Menu | Goal::Board))
    }

    /// Whether the arrows, Enter and Esc drive what the dial drives. Not Start:
    /// it has the keyboard, and those keys are its own.
    pub(super) fn takes_keys(&self) -> bool {
        self.on.is_some_and(|goal| !matches!(goal, Goal::Start | Goal::Wall | Goal::Menu | Goal::Board))
    }

    pub(super) fn on_start(&self) -> bool {
        self.on == Some(Goal::Start)
    }
}

/// Where a dial event goes while Start has the dial. Turning moves, the knob
/// runs, the lower right key opens the menu, the top left and right keys change
/// group and the top middle goes back (clears the line, then closes). The lower
/// left key opens Type straight away, and what's typed goes into the line. The
/// upper side keys do nothing here.
fn start_route(control: Control, pressed: bool, engine_open: bool) -> Route {
    match control {
        // The press that opened Type comes up once it's open: that's the end of it.
        Control::SideLeftLower if !pressed => Route::Swallowed,
        // Type is up, typing into the line: the whole dial is its own.
        _ if engine_open => Route::Engine,
        Control::SideLeftLower => Route::Type,
        Control::KnobLeft | Control::KnobPressLeft => Route::Island(Nav::Turn(false)),
        Control::KnobRight | Control::KnobPressRight => Route::Island(Nav::Turn(true)),
        Control::KnobPress if pressed => Route::Island(Nav::Click),
        Control::TopMiddle if pressed => Route::Island(Nav::Back),
        Control::SideRightLower if pressed => Route::Island(Nav::Menu),
        Control::TopLeft if pressed => Route::Island(Nav::Panel(false)),
        Control::TopRight if pressed => Route::Island(Nav::Panel(true)),
        _ => Route::Swallowed,
    }
}

/// Where a dial event goes while the wallpaper picker has the dial. Turning
/// moves a picture at a time, the knob sets the one in front, pressing and
/// turning changes the transition, and the top middle closes. The lower right
/// key held plays the transition until it's let go, and tapped opens the
/// card's menu; the other keys do what the picker's letter keys do: the top left and
/// right the source and the sort, the upper sides favourite and shuffle, the
/// lower left the target screen. The picker has the keyboard, so it doesn't
/// time out.
fn wall_route(control: Control, pressed: bool) -> Route {
    use crate::island::WallButton as B;
    match control {
        Control::KnobLeft => Route::Island(Nav::Turn(false)),
        Control::KnobRight => Route::Island(Nav::Turn(true)),
        Control::KnobPressLeft => Route::Island(Nav::Panel(false)),
        Control::KnobPressRight => Route::Island(Nav::Panel(true)),
        Control::KnobPress if pressed => Route::Island(Nav::Click),
        Control::TopMiddle if pressed => Route::Island(Nav::Back),
        Control::SideRightLower if pressed => Route::Island(Nav::Menu),
        Control::SideRightLower => Route::Island(Nav::MenuUp),
        Control::TopLeft if pressed => Route::Island(Nav::Button(B::Source)),
        Control::TopRight if pressed => Route::Island(Nav::Button(B::Sort)),
        Control::SideLeftUpper if pressed => Route::Island(Nav::Button(B::Favourite)),
        Control::SideRightUpper if pressed => Route::Island(Nav::Button(B::Shuffle)),
        Control::SideLeftLower if pressed => Route::Island(Nav::Button(B::Target)),
        _ => Route::Swallowed,
    }
}

/// The dial reports a knob click whenever the knob is let go, also after a press
/// and turn, when no click was meant. That one goes no further than here.
#[derive(Debug, Default)]
pub(super) struct PressTurn {
    /// The knob has been pressed and turned, and hasn't been let go.
    turned: bool,
    /// The click's down was dropped, so its up goes too.
    up_due: bool,
}

impl PressTurn {
    /// True when this event is the click that ends a press and turn.
    pub(super) fn ends_with(&mut self, control: Control, pressed: bool) -> bool {
        match control {
            Control::KnobPressLeft | Control::KnobPressRight => {
                self.turned = true;
                false
            }
            // A plain turn means the knob is up: the click never came, and the
            // next one is real.
            Control::KnobLeft | Control::KnobRight => {
                *self = Self::default();
                false
            }
            Control::KnobPress if pressed => {
                self.up_due = std::mem::take(&mut self.turned);
                self.up_due
            }
            Control::KnobPress => std::mem::take(&mut self.up_due),
            _ => false,
        }
    }

    /// The dial went away, and what it was about to say with it.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Whether a dial event goes out to Settings. Not while the overlays have the
/// dial, or a wheel or typing is up: whatever has it acts on it, and only that.
pub(super) fn reaches_settings(driving: bool, engine_open: bool) -> bool {
    !driving && !engine_open
}

/// Whether a dial event stops at Settings, which moves around itself with it.
/// The System wheel still opens, and everything goes to a wheel or typing that's
/// up. `held`: a key pressed before Settings came to front is let go.
pub(super) fn stays_with_settings(editing: bool, engine_open: bool, control: Control, held: bool) -> bool {
    editing && !engine_open && control != Control::SideLeftLower && !held
}

impl App {
    /// Gives the dial to the overlays.
    pub(super) fn nav_enter(&mut self, goal: Goal) {
        self.nav.enter(goal);
        self.island.show(Show::Nav(Nav::Enter(goal)));
        self.nav_awake();
        self.sync_open_keys();
    }

    /// Something happened: the wait to hand the dial back starts over.
    pub(super) fn nav_awake(&self) {
        self.later(TIMER_NAV, IDLE_MS);
    }

    /// The dial is the engine's again. `tell`: the island doesn't know yet.
    pub(super) fn nav_leave(&mut self, tell: bool) {
        if !self.nav.on() {
            return;
        }
        // Start went with Type still up: nothing is left for it to type into.
        if self.nav.on_start() && self.engine.typing_open() {
            let effects = self.engine.quiet();
            self.apply(effects);
        }
        self.nav.leave();
        // SAFETY: a timer on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_NAV) };
        if tell {
            self.island.show(Show::Nav(Nav::Leave));
        }
        self.sync_open_keys();
    }

    /// Opens Type over Start. Start has the keyboard, so what Type sends goes
    /// into its line, as it goes into a panel's password box.
    pub(super) fn start_type(&mut self, now: u64) {
        let item = Item { target: Target::Type(None), label: None, icon: None, feel: None, confirm: false, view: None, off: None, only: false, why: None };
        let down = self.engine.on_bound(Hand::Dial, &item, true, now);
        self.apply(down);
        let up = self.engine.on_bound(Hand::Dial, &item, false, now);
        self.apply(up);
    }

    pub(super) fn nav_tick(&mut self) {
        if self.nav.lapses() {
            self.nav_leave(true);
        } else if self.nav.on() {
            self.nav_awake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> DialNav {
        let mut nav = DialNav::default();
        nav.enter(Goal::Dock);
        nav
    }

    #[test]
    fn with_nothing_open_everything_is_the_engines() {
        let mut nav = DialNav::default();
        for control in [Control::KnobRight, Control::KnobPress, Control::TopMiddle, Control::SideLeftLower] {
            assert_eq!(nav.route(control, true, false, false), Route::Engine);
        }
    }

    #[test]
    fn the_knob_and_back_go_to_the_island_and_nothing_to_the_engine() {
        let mut nav = on();
        assert_eq!(nav.route(Control::KnobRight, true, false, false), Route::Island(Nav::Turn(true)));
        assert_eq!(nav.route(Control::KnobLeft, true, false, false), Route::Island(Nav::Turn(false)));
        assert_eq!(nav.route(Control::KnobPressRight, true, false, false), Route::Island(Nav::Turn(true)));
        assert_eq!(nav.route(Control::KnobPressLeft, true, false, false), Route::Island(Nav::Turn(false)));
        assert_eq!(nav.route(Control::KnobPress, true, false, false), Route::Island(Nav::Click));
        assert_eq!(nav.route(Control::TopMiddle, true, false, false), Route::Island(Nav::Back));
    }

    #[test]
    fn a_press_counts_once_and_other_keys_do_nothing() {
        let mut nav = on();
        assert_eq!(nav.route(Control::KnobPress, false, false, false), Route::Swallowed);
        assert_eq!(nav.route(Control::TopMiddle, false, false, false), Route::Swallowed);
        for control in [Control::TopLeft, Control::TopRight, Control::SideLeftUpper, Control::SideRightUpper] {
            assert_eq!(nav.route(control, true, false, false), Route::Swallowed);
            assert_eq!(nav.route(control, false, false, false), Route::Swallowed);
        }
        assert_eq!(nav.route(Control::SideRightLower, false, false, false), Route::Swallowed);
        assert!(nav.on());
    }

    #[test]
    fn the_lower_right_key_opens_menus_while_the_dial_drives_the_dock() {
        let mut nav = on();
        assert_eq!(nav.route(Control::SideRightLower, true, false, false), Route::Island(Nav::Menu));
        assert!(nav.on());
    }

    #[test]
    fn a_key_held_from_before_still_goes_up_where_it_went_down() {
        let mut nav = on();
        assert_eq!(nav.route(Control::SideRightLower, false, true, false), Route::Engine);
        assert!(nav.on());
    }

    #[test]
    fn the_system_wheel_always_works_and_takes_the_dial_back() {
        let mut nav = on();
        assert_eq!(nav.route(Control::SideLeftLower, true, false, false), Route::Leaves);
        assert!(!nav.on());
        assert_eq!(nav.route(Control::KnobRight, true, false, false), Route::Engine);
    }

    #[test]
    fn a_box_waiting_for_text_lets_the_type_wheel_work_and_keeps_its_place() {
        let mut nav = on();
        nav.wants_text(true);
        assert_eq!(nav.route(Control::SideLeftLower, true, false, false), Route::Engine);
        assert!(nav.on(), "the box is still there to type into");
        // With the wheel or typing up, all of the dial is theirs.
        assert_eq!(nav.route(Control::KnobRight, true, false, true), Route::Engine);
        assert_eq!(nav.route(Control::TopMiddle, true, false, true), Route::Engine);
        // Typing done, Back shuts the box.
        assert_eq!(nav.route(Control::TopMiddle, true, false, false), Route::Island(Nav::Back));
    }

    /// The click the dial reports when the knob is let go, as it arrives.
    fn release(press_turn: &mut PressTurn) -> (bool, bool) {
        (press_turn.ends_with(Control::KnobPress, true), press_turn.ends_with(Control::KnobPress, false))
    }

    #[test]
    fn a_click_of_its_own_goes_through() {
        let mut press_turn = PressTurn::default();
        assert_eq!(release(&mut press_turn), (false, false));
    }

    #[test]
    fn the_click_after_a_press_and_turn_goes_no_further_however_long_it_took() {
        for turn in [Control::KnobPressLeft, Control::KnobPressRight] {
            let mut press_turn = PressTurn::default();
            assert!(!press_turn.ends_with(turn, true), "the turn itself counts");
            assert!(!press_turn.ends_with(turn, true));
            assert_eq!(release(&mut press_turn), (true, true));
        }
    }

    #[test]
    fn only_the_one_click_goes() {
        let mut press_turn = PressTurn::default();
        press_turn.ends_with(Control::KnobPressRight, true);
        release(&mut press_turn);
        assert_eq!(release(&mut press_turn), (false, false));
    }

    #[test]
    fn keys_pass_while_the_knob_is_held() {
        let mut press_turn = PressTurn::default();
        press_turn.ends_with(Control::KnobPressRight, true);
        assert!(!press_turn.ends_with(Control::TopMiddle, true));
        assert!(!press_turn.ends_with(Control::TopMiddle, false));
        assert_eq!(release(&mut press_turn), (true, true));
    }

    #[test]
    fn a_click_that_never_came_doesnt_cost_the_next_one() {
        let mut press_turn = PressTurn::default();
        press_turn.ends_with(Control::KnobPressRight, true);
        press_turn.ends_with(Control::KnobRight, true);
        assert_eq!(release(&mut press_turn), (false, false));
        press_turn.ends_with(Control::KnobPressRight, true);
        press_turn.forget();
        assert_eq!(release(&mut press_turn), (false, false));
    }

    #[test]
    fn a_wheel_opened_over_settings_gets_the_knob_and_settings_doesnt() {
        for control in [Control::KnobRight, Control::KnobLeft, Control::KnobPress] {
            assert!(!stays_with_settings(true, true, control, false));
        }
        assert!(!reaches_settings(false, true));
    }

    #[test]
    fn with_nothing_open_settings_has_the_dial_but_for_the_system_key() {
        assert!(reaches_settings(false, false));
        assert!(stays_with_settings(true, false, Control::KnobRight, false));
        assert!(stays_with_settings(true, false, Control::TopLeft, false));
        assert!(!stays_with_settings(true, false, Control::SideLeftLower, false));
    }

    #[test]
    fn a_key_held_from_before_settings_came_up_is_still_let_go() {
        assert!(!stays_with_settings(true, false, Control::TopLeft, true));
    }

    #[test]
    fn without_settings_nothing_stops_there() {
        assert!(!stays_with_settings(false, false, Control::KnobRight, false));
    }

    #[test]
    fn settings_hears_nothing_while_the_overlays_drive() {
        assert!(!reaches_settings(true, false));
    }

    #[test]
    fn being_left_alone_hands_the_dial_back_unless_a_box_waits() {
        let mut nav = DialNav::default();
        assert!(!nav.lapses());
        nav.enter(Goal::Dashboard);
        assert!(nav.lapses());
        nav.wants_text(true);
        assert!(!nav.lapses());
        nav.leave();
        assert!(!nav.on());
    }

    fn on_start() -> DialNav {
        let mut nav = DialNav::default();
        nav.enter(Goal::Start);
        nav
    }

    #[test]
    fn the_wallpaper_picker_takes_turns_presses_and_press_turns() {
        let mut nav = DialNav::default();
        nav.enter(Goal::Wall);
        assert_eq!(nav.route(Control::KnobRight, true, false, false), Route::Island(Nav::Turn(true)));
        assert_eq!(nav.route(Control::KnobPressLeft, true, false, false), Route::Island(Nav::Panel(false)));
        assert_eq!(nav.route(Control::KnobPress, true, false, false), Route::Island(Nav::Click));
        assert_eq!(nav.route(Control::SideRightLower, true, false, false), Route::Island(Nav::Menu));
        assert_eq!(nav.route(Control::SideRightLower, false, false, false), Route::Island(Nav::MenuUp), "held, it previews until let go");
        assert_eq!(nav.route(Control::TopMiddle, true, false, false), Route::Island(Nav::Back));
        assert!(!nav.lapses(), "it has the keyboard: it never times out");
        assert!(!nav.takes_keys());
        use crate::island::WallButton as B;
        for (control, button) in [(Control::TopLeft, B::Source), (Control::TopRight, B::Sort), (Control::SideLeftUpper, B::Favourite), (Control::SideRightUpper, B::Shuffle), (Control::SideLeftLower, B::Target)] {
            assert_eq!(nav.route(control, true, false, false), Route::Island(Nav::Button(button)), "{control:?}");
            assert_eq!(nav.route(control, false, false, false), Route::Swallowed, "{control:?} let go");
        }
        assert!(nav.on(), "the picker keeps the dial until it closes");
    }

    /// Every button while Start has the dial, pressed and let go.
    #[test]
    fn start_has_a_job_for_every_button() {
        use Control as C;
        #[rustfmt::skip]
        let table = [
            (C::KnobRight, Route::Island(Nav::Turn(true)), Route::Island(Nav::Turn(true))),
            (C::KnobLeft, Route::Island(Nav::Turn(false)), Route::Island(Nav::Turn(false))),
            (C::KnobPressRight, Route::Island(Nav::Turn(true)), Route::Island(Nav::Turn(true))),
            (C::KnobPressLeft, Route::Island(Nav::Turn(false)), Route::Island(Nav::Turn(false))),
            (C::KnobPress, Route::Island(Nav::Click), Route::Swallowed),
            (C::SideRightLower, Route::Island(Nav::Menu), Route::Swallowed),
            (C::TopLeft, Route::Island(Nav::Panel(false)), Route::Swallowed),
            (C::TopRight, Route::Island(Nav::Panel(true)), Route::Swallowed),
            (C::SideLeftLower, Route::Type, Route::Swallowed),
            (C::TopMiddle, Route::Island(Nav::Back), Route::Swallowed),
            (C::SideLeftUpper, Route::Swallowed, Route::Swallowed),
            (C::SideRightUpper, Route::Swallowed, Route::Swallowed),
        ];
        for (control, down, up) in table {
            let mut nav = on_start();
            assert_eq!(nav.route(control, true, false, false), down, "{control:?} pressed");
            assert_eq!(nav.route(control, false, false, false), up, "{control:?} let go");
            assert!(nav.on(), "{control:?}: Start keeps the dial");
        }
    }

    #[test]
    fn the_lower_left_key_opens_type_into_start_and_then_the_dial_is_types() {
        let mut nav = on_start();
        assert_eq!(nav.route(Control::SideLeftLower, true, false, false), Route::Type);
        // Type is up now: its own press comes up and goes no further.
        assert_eq!(nav.route(Control::SideLeftLower, false, false, true), Route::Swallowed);
        // Everything else is Type's while it's up, Back and its delete key too.
        for control in [Control::KnobRight, Control::KnobPress, Control::TopMiddle, Control::TopLeft, Control::SideLeftUpper] {
            assert_eq!(nav.route(control, true, false, true), Route::Engine, "{control:?}");
        }
        assert_eq!(nav.route(Control::SideLeftLower, true, false, true), Route::Engine);
        // Its delete key went to Type, so its release does too.
        assert_eq!(nav.route(Control::SideLeftLower, false, true, true), Route::Engine);
        // Type done, the dial drives Start again.
        assert_eq!(nav.route(Control::KnobRight, true, false, false), Route::Island(Nav::Turn(true)));
        assert!(nav.on());
    }

    #[test]
    fn start_keeps_the_dial_however_long_it_sits_and_leaves_its_keys_alone() {
        let mut nav = on_start();
        assert!(!nav.lapses(), "Start lets the dial go itself, when it closes");
        assert!(!nav.takes_keys(), "the arrows, Enter and Esc are Start's own");
        nav.leave();
        assert!(!nav.on());
        nav.enter(Goal::Dock);
        assert!(nav.lapses());
        assert!(nav.takes_keys());
    }

    #[test]
    fn a_box_still_up_keeps_the_type_wheel_after_the_dial_left_and_came_back() {
        let mut nav = DialNav::default();
        nav.wants_text(true);
        nav.enter(Goal::Dock);
        nav.leave();
        nav.enter(Goal::Dock);
        assert_eq!(nav.route(Control::SideLeftLower, true, false, false), Route::Engine);
        assert!(nav.on());
        nav.wants_text(false);
        assert_eq!(nav.route(Control::SideLeftLower, true, false, false), Route::Leaves);
    }
}
