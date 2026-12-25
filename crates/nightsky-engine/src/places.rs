//! A wheel whose places the app sets: the menu for what's selected in
//! Explorer. Every place is always in the same direction. One with nothing in
//! it stays empty, so the others never move; turning passes over it, and
//! pointing at it is Cancel.

use super::{Choice, Effect, Engine, Hand, ItemKind, KeyId, OpenWheel};

/// What a place must have been lit for before letting go of the button takes
/// it, when it's one to be careful with: a flick goes through in less.
const SURE_MS: u64 = 250;

/// One place of the wheel, clockwise from Cancel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub label: String,
    pub icon: String,
    /// Why it can't be done now; it's greyed then.
    pub why_not: Option<String>,
    /// A flick never takes it (Delete).
    pub careful: bool,
}

impl Engine {
    /// Opens a wheel of fixed places; `None` is an empty one. With `held`, the
    /// button that opened it is still down, and [`Engine::let_go`] ends it.
    /// Choosing one is [`Effect::Placed`].
    pub fn open_places(&mut self, hand: Hand, title: &str, places: Vec<Option<Place>>, held: bool, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        self.hand = hand;
        if self.wheel.take().is_some() {
            out.push(Effect::WheelClosed);
        }
        self.close_adjust_and_confirm(&mut out);
        let careful = places.iter().position(|p| p.as_ref().is_some_and(|p| p.careful));
        let items = places
            .into_iter()
            .enumerate()
            .map(|(i, place)| {
                let Some(p) = place else { return Choice::new(String::new(), String::new(), ItemKind::Empty, false) };
                let kind = if p.why_not.is_some() { ItemKind::Unavailable } else { ItemKind::Place(i) };
                Choice { detail: p.why_not.unwrap_or_default(), ..Choice::new(p.label, p.icon, kind, false) }
            })
            .collect();
        self.wheel = Some(OpenWheel {
            name: String::new(),
            title: title.into(),
            hand: self.hand,
            items,
            rotating: false,
            global: true,
            index: None,
            held: held.then_some(KeyId::Bound),
            opened_by: None,
            opened_at: now,
            moved: false,
            sticky: !held,
            deadline: now + self.config.settings.wheel_idle_ms,
            live: None,
            places: true,
            careful,
            lit_at: now,
        });
        out.extend(self.view(now).map(Effect::Wheel));
        out
    }

    /// Whether the wheel of places is up.
    pub fn places_open(&self) -> bool {
        self.wheel.as_ref().is_some_and(|w| w.places)
    }

    /// The button that opened the wheel of places came up: what's lit is
    /// chosen. With nothing pointed at yet, or a careful place only just lit,
    /// the wheel stays for a click.
    pub fn let_go(&mut self, now: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        let idle = self.config.settings.wheel_idle_ms;
        let Some(w) = self.wheel.as_mut().filter(|w| w.places && w.held.is_some()) else { return out };
        w.held = None;
        let flicked = w.careful.is_some() && w.index == w.careful && now.saturating_sub(w.lit_at) < SURE_MS;
        if w.moved && !flicked {
            self.activate(now, &mut out);
            return out;
        }
        w.sticky = true;
        w.deadline = now + idle;
        out.extend(self.view(now).map(Effect::Wheel));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightsky_protocol::Control;

    fn place(label: &str) -> Option<Place> {
        Some(Place { label: label.into(), icon: "copy".into(), ..Place::default() })
    }

    /// Seven places as the menu has them: one empty, one greyed, Delete.
    fn open(held: bool) -> Engine {
        let mut e = Engine::new(crate::config::Config::defaults());
        let grey = Some(Place { why_not: Some("Nothing copied".into()), ..place("Paste").unwrap() });
        let delete = Some(Place { careful: true, ..place("Delete").unwrap() });
        let out = e.open_places(Hand::Mouse, "File", vec![place("Open"), place("Copy"), grey, place("More"), delete, place("Cut"), None], held, 1000);
        assert!(matches!(out.last(), Some(Effect::Wheel(v)) if v.index.is_none() && v.items[6].empty && !v.items[2].enabled && v.pointer));
        e
    }

    fn chosen(out: &[Effect]) -> Option<usize> {
        out.iter().find_map(|e| if let Effect::Placed(i) = e { Some(*i) } else { None })
    }

    #[test]
    fn pointing_and_letting_go_takes_the_place() {
        let mut e = open(true);
        e.aim(100.0, 0.0, 1050);
        let out = e.let_go(1100);
        assert_eq!(chosen(&out), Some(1), "right is Copy");
        assert!(out.contains(&Effect::WheelClosed) && out.contains(&Effect::WheelChose) && !e.wheel_open());
    }

    #[test]
    fn letting_go_before_pointing_keeps_it_open_for_a_click() {
        let mut e = open(true);
        e.aim(10.0, 5.0, 1050);
        assert!(chosen(&e.let_go(1100)).is_none());
        assert!(e.places_open() && e.let_go(1200).is_empty(), "only the first counts");
        assert!(e.next_deadline().is_some(), "it closes by itself now");
        e.aim(0.0, 100.0, 1300);
        assert_eq!(chosen(&e.on_input_from(Hand::Mouse, Control::KnobPress, true, 1400)), Some(3));
    }

    #[test]
    fn coming_back_to_the_middle_cancels() {
        let mut e = open(true);
        e.aim(100.0, 0.0, 1050);
        e.aim(3.0, 0.0, 1500);
        let out = e.let_go(1600);
        assert!(chosen(&out).is_none() && !e.wheel_open());
    }

    #[test]
    fn a_flick_never_deletes() {
        let mut e = open(true);
        e.aim(-100.0, 100.0, 1050);
        assert!(chosen(&e.let_go(1100)).is_none(), "lit for 50 ms");
        assert!(e.places_open());
        assert_eq!(chosen(&e.on_input_from(Hand::Mouse, Control::KnobPress, true, 1500)), Some(4), "a click is meant");

        let mut e = open(true);
        e.aim(-100.0, 100.0, 1050);
        assert_eq!(chosen(&e.let_go(1050 + SURE_MS)), Some(4), "so is staying on it");
    }

    #[test]
    fn an_empty_place_is_passed_over_and_pointing_at_it_is_cancel() {
        let mut e = open(false);
        e.on_input_from(Hand::Mouse, Control::KnobLeft, true, 1100);
        assert_eq!(e.wheel.as_ref().unwrap().index, Some(5), "past the empty one, to Cut");
        e.on_input_from(Hand::Mouse, Control::KnobRight, true, 1200);
        assert_eq!(e.wheel.as_ref().unwrap().index, None, "and back to Cancel");
        e.aim(100.0, 0.0, 1300);
        e.aim(-100.0, -100.0, 1400);
        assert_eq!(e.wheel.as_ref().unwrap().index, None);
    }

    #[test]
    fn a_greyed_place_says_why_and_a_right_click_puts_the_wheel_away() {
        let mut e = open(true);
        e.aim(100.0, 100.0, 1050);
        let out = e.let_go(1400);
        assert!(chosen(&out).is_none() && out.contains(&Effect::NotNow { label: "Paste".into(), reason: "Nothing copied".into() }));

        let mut e = open(false);
        assert_eq!(e.swap_wheel(Hand::Mouse, 1100), vec![Effect::WheelClosed]);
        assert!(!e.wheel_open());
    }

    #[test]
    fn a_held_button_keeps_it_open() {
        let mut e = open(true);
        assert!(e.tick(1000 + 60_000).is_empty() && e.wheel_open());
    }
}
