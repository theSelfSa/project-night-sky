//! What each part is drawn in: one look for all of them, and the ones some
//! keep for themselves (`[appearance.parts]`).

use std::sync::Arc;

use nightsky_theme::Theme;

/// A part that can keep a look of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Island,
    Wheel,
    /// The dock and the panels it opens.
    Dock,
    /// The right-click menu, and every other menu of ours.
    Menu,
    Start,
    /// Alt+Tab.
    Switcher,
}

impl Part {
    pub const ALL: [Self; 6] = [Self::Island, Self::Wheel, Self::Dock, Self::Menu, Self::Start, Self::Switcher];

    /// Its name in the settings.
    pub fn id(self) -> &'static str {
        match self {
            Self::Island => "island",
            Self::Wheel => "wheel",
            Self::Dock => "dock",
            Self::Menu => "menu",
            Self::Start => "start",
            Self::Switcher => "switcher",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Looks {
    all: Arc<Theme>,
    own: [Option<Arc<Theme>>; Part::ALL.len()],
}

impl Looks {
    pub fn new(all: Arc<Theme>, own: impl Fn(Part) -> Option<Arc<Theme>>) -> Self {
        Self { all, own: Part::ALL.map(own) }
    }

    /// One look for everything.
    pub fn alike(all: Arc<Theme>) -> Self {
        Self::new(all, |_| None)
    }

    /// What everything without a look of its own is drawn in.
    pub fn all(&self) -> &Arc<Theme> {
        &self.all
    }

    pub fn of(&self, part: Part) -> &Arc<Theme> {
        self.own[part as usize].as_ref().unwrap_or(&self.all)
    }

    /// Each of them changed by `f`.
    pub fn map(&self, f: impl Fn(&Arc<Theme>) -> Arc<Theme>) -> Self {
        Self { all: f(&self.all), own: self.own.each_ref().map(|own| own.as_ref().map(&f)) }
    }

    /// `by` (0 to 1) of the way from one to the other. A part that starts or
    /// stops having its own goes over like the rest; one that stays as it is
    /// keeps the very theme it had, so nothing of it is drawn again.
    pub fn between(from: &Self, to: &Self, by: f32) -> Self {
        let mix = |a: &Arc<Theme>, b: &Arc<Theme>| if Arc::ptr_eq(a, b) || a == b { a.clone() } else { Arc::new(Theme::between(a, b, by)) };
        Self::new(mix(&from.all, &to.all), |part| {
            let i = part as usize;
            (from.own[i].is_some() || to.own[i].is_some()).then(|| mix(from.of(part), to.of(part)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(id: &str) -> Arc<Theme> {
        Arc::new(nightsky_theme::by_id(id))
    }

    #[test]
    fn a_part_with_its_own_look_stays_while_the_rest_turns() {
        let own = theme("sortie");
        let looks = |all: &str| Looks::new(theme(all), |p| (p == Part::Menu).then(|| own.clone()));
        let (from, to) = (looks("graphite"), looks("washi"));
        let half = Looks::between(&from, &to, 0.5);
        assert!(Arc::ptr_eq(half.of(Part::Menu), &own));
        assert_eq!(half.of(Part::Dock).ink, nightsky_theme::mix(to.all().ink, from.all().ink, 0.5));
        assert!(Arc::ptr_eq(half.of(Part::Dock), half.all()));
    }

    #[test]
    fn a_part_that_gets_or_loses_its_own_goes_over_with_the_rest() {
        let shared = Looks::alike(theme("graphite"));
        let own = Looks::new(theme("graphite"), |p| (p == Part::Wheel).then(|| theme("washi")));
        for (from, to) in [(&shared, &own), (&own, &shared)] {
            let half = Looks::between(from, to, 0.5);
            assert_eq!(half.of(Part::Wheel).ink, nightsky_theme::mix(to.of(Part::Wheel).ink, from.of(Part::Wheel).ink, 0.5));
            assert_eq!(half.of(Part::Island), shared.all());
        }
    }

    /// The order they're kept in is the order of `ALL`.
    #[test]
    fn each_part_finds_its_own() {
        for part in Part::ALL {
            let looks = Looks::new(theme("graphite"), |p| (p == part).then(|| theme("washi")));
            for other in Part::ALL {
                assert_eq!(looks.of(other).id == "washi", other == part, "{part:?} and {other:?}");
            }
        }
    }
}
