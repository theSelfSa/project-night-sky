//! When the lock screen shows, opens, steps aside and goes: all of it decided
//! here, from what was heard and what Windows says, with nothing of Windows'
//! in it, so that every way through can be tested.
//!
//! The rule above all others: it never stands between you and signing in.
//! Whatever is unclear ends it, and Windows' own lock screen is there.

use std::time::Duration;

/// Letting go of Win+L is input too: not counted this soon after showing.
pub const GRACE: Duration = Duration::from_millis(900);
/// Windows is back from its PIN page: this long, so that an unlock, which
/// passes through here too, is told apart.
pub const BACK: Duration = Duration::from_millis(600);
/// Every key, click and touch goes straight to Windows, which brings its PIN
/// page when it's ready: the opening plays for as long as that takes, and its
/// last picture, the PIN page's own, waits for it. No page this long after the
/// press, and it was no press Windows cared for: back to rest.
pub const NO_SWITCH: Duration = Duration::from_millis(1500);
/// How fast every opening plays, 1 as drawn: the one place to change if the PIN
/// page turns out to come sooner than they last.
pub const OPENING_SPEED: f32 = 1.0;
/// Windows says the session isn't locked, for this long: it isn't.
pub const UNLOCKED: Duration = Duration::from_millis(1500);
/// It said it's unlocked, and its desktop never came: signing in takes a while
/// the first time, with the window out of sight on the desktop to come.
pub const NO_DESKTOP: Duration = Duration::from_secs(15);
/// The way in is over by then, whatever happens.
pub const ENTERED: Duration = Duration::from_millis(1500);
/// Windows won't say at all.
pub const NO_WORD: Duration = Duration::from_secs(5);

/// What Windows says, at one look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Whether the session is locked; none when Windows won't say.
    pub locked: Option<bool>,
    /// Whether the desktop this window is on is the one on the screen: on the
    /// PIN page it isn't.
    pub here: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// Play the opening.
    Open,
    /// Windows went to its PIN page: out of the way. What stays on this desktop,
    /// out of sight, is that page's own picture, to be there when it's back.
    Gone,
    /// You've signed in and the desktop is on the screen: open onto it.
    Enter,
    /// Windows is back at its lock screen, or never left it: from the beginning.
    Show,
    End(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Shown(Duration),
    Opening(Duration),
    /// The PIN page is there. `back`: since when this desktop has been on the
    /// screen again. `signed`: when Windows said it's unlocked.
    Away { back: Option<Duration>, signed: Option<Duration> },
    /// Opening onto the desktop.
    Entering(Duration),
}

pub struct Flow {
    state: State,
    unlocked_since: Option<Duration>,
    no_word_since: Option<Duration>,
}

/// Since when `yes` has held.
fn since(mark: &mut Option<Duration>, yes: bool, now: Duration) -> Duration {
    if !yes {
        *mark = None;
        return Duration::ZERO;
    }
    now.saturating_sub(*mark.get_or_insert(now))
}

impl Flow {
    pub fn new(now: Duration) -> Flow {
        Flow { state: State::Shown(now), unlocked_since: None, no_word_since: None }
    }

    pub fn showing(&self) -> bool {
        matches!(self.state, State::Shown(_) | State::Opening(_))
    }

    /// Out of the way, but the desktop is on the screen: whether it's unlocked
    /// is worth asking at every turn.
    pub fn waiting(&self) -> bool {
        matches!(self.state, State::Away { back: Some(_), .. })
    }

    /// Windows said it's unlocked. Only after its PIN page is there a way in.
    pub fn unlocked(&mut self, now: Duration) -> Do {
        match &mut self.state {
            State::Away { signed, .. } => {
                signed.get_or_insert(now);
                Do::Nothing
            }
            State::Entering(_) => Do::Nothing,
            State::Shown(_) | State::Opening(_) => Do::End("unlocked"),
        }
    }

    /// Windows said it locked: again, if it had been unlocked. That one has a
    /// window of its own.
    pub fn locked(&mut self) -> Do {
        match self.state {
            State::Away { signed: Some(_), .. } | State::Entering(_) => Do::End("locked again"),
            _ => Do::Nothing,
        }
    }

    /// A key, a click or a touch.
    pub fn press(&mut self, now: Duration) -> Do {
        match self.state {
            State::Shown(at) if now.saturating_sub(at) >= GRACE => {
                self.state = State::Opening(now);
                Do::Open
            }
            _ => Do::Nothing,
        }
    }

    pub fn look(&mut self, now: Duration, seen: &Seen) -> Do {
        match self.state {
            State::Entering(at) if now.saturating_sub(at) >= ENTERED => return Do::End("unlocked"),
            // A question of Windows' own, or its lock screen again.
            State::Entering(_) if !seen.here => return Do::End("unlocked, and another desktop came"),
            State::Entering(_) => return Do::Nothing,
            State::Away { signed, .. } if seen.here && (signed.is_some() || seen.locked == Some(false)) => {
                self.state = State::Entering(now);
                return Do::Enter;
            }
            // It may be the user's desktop that the picture is on.
            State::Away { .. } if seen.here && seen.locked.is_none() => return Do::End("Windows won't say whether it's locked"),
            // Nothing of it can be seen until the desktop comes.
            State::Away { signed: Some(at), .. } => {
                return if now.saturating_sub(at) >= NO_DESKTOP { Do::End("unlocked, and the desktop never came") } else { Do::Nothing };
            }
            State::Away { .. } if seen.locked == Some(false) => {
                self.unlocked(now);
                return Do::Nothing;
            }
            _ => {}
        }
        if since(&mut self.unlocked_since, seen.locked == Some(false), now) >= UNLOCKED {
            return Do::End("Windows says it isn't locked");
        }
        if since(&mut self.no_word_since, seen.locked.is_none(), now) >= NO_WORD {
            return Do::End("Windows won't say whether it's locked");
        }
        match self.state {
            // Windows goes by its PIN page's desktop on the way to locking.
            State::Shown(at) if !seen.here && now.saturating_sub(at) >= GRACE => self.gone(),
            State::Opening(_) if !seen.here => self.gone(),
            State::Shown(_) => Do::Nothing,
            State::Opening(at) if now.saturating_sub(at) >= NO_SWITCH => self.show(now),
            State::Opening(_) => Do::Nothing,
            State::Entering(_) => Do::Nothing,
            State::Away { mut back, signed } => {
                let here = since(&mut back, seen.here, now);
                self.state = State::Away { back, signed };
                if here >= BACK && seen.locked == Some(true) { self.show(now) } else { Do::Nothing }
            }
        }
    }

    fn show(&mut self, now: Duration) -> Do {
        self.state = State::Shown(now);
        Do::Show
    }

    fn gone(&mut self) -> Do {
        self.state = State::Away { back: None, signed: None };
        Do::Gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCKED: Seen = Seen { locked: Some(true), here: true };
    const PIN: Seen = Seen { here: false, ..LOCKED };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn flow() -> Flow {
        Flow::new(Duration::ZERO)
    }

    /// Looks every 50 ms; what it did, and when.
    fn run(f: &mut Flow, from: u64, to: u64, seen: Seen) -> Vec<(u64, Do)> {
        (from..to).step_by(50).filter_map(|t| Some((t, f.look(ms(t), &seen))).filter(|(_, d)| *d != Do::Nothing)).collect()
    }

    #[test]
    fn it_stays_until_something_is_pressed() {
        let mut f = flow();
        assert_eq!(run(&mut f, 0, 60_000, LOCKED), []);
        assert!(f.showing());
    }

    #[test]
    fn letting_go_of_win_l_does_not_open_it() {
        let mut f = flow();
        assert_eq!(f.press(ms(200)), Do::Nothing);
        assert_eq!(f.press(ms(900)), Do::Open);
        assert_eq!(f.press(ms(950)), Do::Nothing, "once");
    }

    #[test]
    fn a_pin_page_ends_the_opening_whenever_it_comes() {
        for at in [1000, 1200, 2450] {
            let mut f = flow();
            f.press(ms(1000));
            assert_eq!(run(&mut f, 1000, at, LOCKED), []);
            assert_eq!(f.look(ms(at), &PIN), Do::Gone);
            assert!(!f.showing());
        }
    }

    /// A volume key: Windows stays at its lock screen.
    #[test]
    fn a_press_windows_does_not_care_for_brings_the_design_back() {
        let mut f = flow();
        f.press(ms(1000));
        assert_eq!(run(&mut f, 1000, 5000, LOCKED), [(2500, Do::Show)]);
        assert!(f.showing());
        assert_eq!(f.press(ms(5000)), Do::Open);
    }

    /// Windows heard a key this window missed.
    #[test]
    fn a_pin_page_that_comes_by_itself_is_noticed() {
        let mut f = flow();
        assert_eq!(run(&mut f, 0, 800, PIN), [], "not on the way to locking");
        assert_eq!(run(&mut f, 1000, 3000, PIN), [(1000, Do::Gone)]);
    }

    #[test]
    fn it_comes_back_when_windows_does() {
        let mut f = flow();
        f.press(ms(1000));
        assert_eq!(f.look(ms(2000), &PIN), Do::Gone);
        assert_eq!(run(&mut f, 2000, 30_000, PIN), [], "never while the PIN page is up");
        assert_eq!(run(&mut f, 30_000, 31_000, LOCKED), [(30_600, Do::Show)]);
        assert!(f.showing());
        assert_eq!(f.press(ms(30_700)), Do::Nothing, "its own grace again");
        assert_eq!(f.press(ms(31_600)), Do::Open);
    }

    #[test]
    fn signing_in_opens_it_onto_the_desktop() {
        // The word comes with the desktop, a moment after it, or before it.
        for (word, desktop) in [(5000, 5000), (5300, 5000), (5000, 5900)] {
            let mut f = flow();
            f.press(ms(1000));
            let mut done = Vec::new();
            for t in (1500..8000).step_by(20) {
                if t == word {
                    assert_eq!(f.unlocked(ms(t)), Do::Nothing);
                }
                let did = f.look(ms(t), &Seen { locked: Some(true), here: t >= desktop });
                if did != Do::Nothing && did != Do::Gone {
                    done.push((t, did));
                }
            }
            assert_eq!(done[0], (word.max(desktop), Do::Enter), "never the lock screen again first: {done:?}");
            assert_eq!(done[1], (word.max(desktop) + 1500, Do::End("unlocked")), "and it's never left there");
        }
    }

    /// Windows' word went missing: asked, it says so itself.
    #[test]
    fn signing_in_is_seen_without_a_word_of_it() {
        let mut f = flow();
        f.press(ms(1000));
        run(&mut f, 1500, 5000, PIN);
        assert_eq!(run(&mut f, 5000, 5400, LOCKED), []);
        assert!(f.waiting());
        assert_eq!(f.look(ms(5400), &Seen { locked: Some(false), here: true }), Do::Enter);
    }

    #[test]
    fn no_word_with_the_desktop_there_ends_it_at_once() {
        let mut f = flow();
        run(&mut f, 1000, 2000, PIN);
        assert_eq!(f.look(ms(2000), &Seen { locked: None, here: false }), Do::Nothing);
        assert!(matches!(f.look(ms(2050), &Seen { locked: None, here: true }), Do::End(_)));
    }

    /// Whatever Windows says and whenever, the picture is never on the user's
    /// desktop for longer than the way in and the moment before it.
    #[test]
    fn nothing_stays_over_the_desktop() {
        let mut seed = 11u32;
        let mut roll = move |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % n
        };
        for _ in 0..400 {
            let mut f = flow();
            f.press(ms(1000));
            let (mut t, mut over) = (1000u64, 0u64);
            let unlocks = 1000 + u64::from(roll(6000));
            let mut told = false;
            loop {
                let step = 1 + u64::from(roll(100));
                t += step;
                let free = t >= unlocks;
                let here = if free { true } else { roll(40) == 0 };
                // It says so late, or not at all.
                let locked = match roll(3) {
                    0 if free => None,
                    _ => Some(!(free && t >= unlocks + 300)),
                };
                if free && !told && roll(4) == 0 {
                    told = true;
                    if matches!(f.unlocked(ms(t)), Do::End(_)) {
                        break;
                    }
                }
                over = if free { over + step } else { 0 };
                assert!(over < 2700, "over the desktop for {over} ms");
                if matches!(f.look(ms(t), &Seen { locked, here }), Do::End(_)) {
                    break;
                }
            }
        }
    }

    #[test]
    fn a_desktop_that_never_comes_ends_it() {
        let mut f = flow();
        run(&mut f, 1000, 2000, PIN);
        f.unlocked(ms(2000));
        let done = run(&mut f, 2000, 30_000, Seen { locked: Some(false), here: false });
        assert_eq!(done[0], (17_000, Do::End("unlocked, and the desktop never came")));
    }

    #[test]
    fn locking_again_or_another_desktop_ends_the_way_in() {
        let entering = || {
            let mut f = flow();
            run(&mut f, 1000, 2000, PIN);
            f.unlocked(ms(2000));
            assert_eq!(f.look(ms(2000), &LOCKED), Do::Enter);
            f
        };
        assert_eq!(entering().locked(), Do::End("locked again"));
        assert!(matches!(entering().look(ms(2100), &PIN), Do::End(_)));
        let mut f = flow();
        assert_eq!(f.locked(), Do::Nothing, "the word of the lock it came for");
        assert_eq!(f.unlocked(ms(500)), Do::End("unlocked"), "with no PIN page there's no way in");
    }

    #[test]
    fn not_locked_or_no_word_of_it_ends_it_in_every_state() {
        for pressed in [false, true] {
            for (locked, by) in [(Some(false), 1500), (None, 5000)] {
                let mut f = flow();
                if pressed {
                    f.press(ms(1000));
                }
                let done = run(&mut f, 1000, 10_000, Seen { locked, ..LOCKED });
                assert!(done.iter().any(|(t, d)| *t == 1000 + by && matches!(d, Do::End(_))), "{done:?}");
            }
        }
        let mut f = flow();
        assert!(run(&mut f, 0, 1400, Seen { locked: Some(false), ..LOCKED }).is_empty(), "Windows may lag as it locks");
        assert_eq!(run(&mut f, 1400, 5000, LOCKED), []);
    }

    /// Any order of looks and presses: once it's been up for the grace, it's
    /// never there on the first look at the PIN page's desktop, nor after it.
    #[test]
    fn the_pin_page_always_clears_it() {
        let mut seed = 7u32;
        let mut roll = move |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % n
        };
        for _ in 0..400 {
            let mut f = flow();
            let (mut t, mut shown) = (0u64, 0u64);
            for _ in 0..400 {
                t += 1 + u64::from(roll(80));
                if roll(10) == 0 {
                    f.press(ms(t));
                }
                let seen = Seen { locked: Some(true), here: roll(4) > 0 };
                if f.look(ms(t), &seen) == Do::Show {
                    assert!(seen.here, "never shown over the PIN page");
                    shown = t;
                }
                assert!(seen.here || !f.showing() || t - shown < 900, "up on the PIN page, {} ms after it showed", t - shown);
            }
        }
    }
}
