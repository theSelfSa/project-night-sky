//! Which design the lock screen shows next.

use nightsky_engine::lock_config::{LockChange, LockDesigns, LockSettings};
use nightsky_lockart::Design;
use serde_json::{Value, json};

/// What was chosen last, kept between runs: `state.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub design: Option<Design>,
    /// The day it was chosen, "2026-12-22".
    pub day: String,
    /// Still to come before any of them is shown again, the next one last.
    pub left: Vec<Design>,
    /// What the prepared scene was made from.
    pub made: String,
    /// The scene leaves the wallpaper to go on moving behind it.
    pub moves: bool,
}

impl State {
    pub fn read(v: &Value) -> State {
        let design = |v: &Value| v.as_str().and_then(Design::of_id);
        State {
            design: design(&v["design"]),
            day: v["day"].as_str().unwrap_or_default().into(),
            left: v["left"].as_array().map(|l| l.iter().filter_map(design).collect()).unwrap_or_default(),
            made: v["made"].as_str().unwrap_or_default().into(),
            moves: v["moves"] == true,
        }
    }

    pub fn json(&self) -> Value {
        json!({ "design": self.design.map(Design::id), "day": self.day, "left": self.left.iter().map(|d| d.id()).collect::<Vec<_>>(), "made": self.made, "moves": self.moves })
    }
}

/// The designs to choose from: never none.
pub fn pool(s: &LockSettings, theme: &str, cutout: bool) -> Vec<Design> {
    let picked: Vec<Design> = match s.designs {
        LockDesigns::Theme => Vec::new(),
        LockDesigns::Picks => Design::ALL.into_iter().filter(|d| s.picks.iter().any(|p| p == d.id())).collect(),
        LockDesigns::All => Design::ALL.to_vec(),
    };
    if picked.is_empty() { vec![Design::for_theme(theme, cutout)] } else { picked }
}

/// The design for the next lock, from what was chosen last: `turn` when it's
/// been unlocked since. Every one in the pool comes once before any again.
pub fn next(state: &State, pool: &[Design], change: LockChange, turn: bool, day: &str, seed: u64) -> State {
    let mut s = state.clone();
    let stays = s.design.is_some_and(|d| pool.contains(&d))
        && match change {
            LockChange::Lock => !turn,
            LockChange::Day => s.day == day,
        };
    if stays || pool.is_empty() {
        return s;
    }
    s.left.retain(|d| pool.contains(d));
    if s.left.is_empty() {
        s.left = pool.to_vec();
        shuffle(&mut s.left, seed);
        // Not the same one twice running, where there's a choice.
        if s.left.len() > 1 && s.left.last() == s.design.as_ref() {
            s.left.rotate_right(1);
        }
    }
    s.design = s.left.pop();
    s.day = day.into();
    s
}

/// `design` is next, and the one whose turn it was comes after it.
pub fn now(s: &mut State, design: Design, day: &str) {
    if s.design == Some(design) {
        return;
    }
    s.left.retain(|d| *d != design);
    s.left.extend(s.design.filter(|d| !s.left.contains(d)));
    (s.design, s.day) = (Some(design), day.into());
}

fn shuffle(v: &mut [Design], seed: u64) {
    let mut x = seed | 1;
    for i in (1..v.len()).rev() {
        // xorshift64: plenty for an order.
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> LockSettings {
        LockSettings { designs: LockDesigns::All, ..Default::default() }
    }

    #[test]
    fn the_pool_follows_the_settings_and_is_never_empty() {
        assert_eq!(pool(&LockSettings::default(), "washi", true), [Design::Paper]);
        assert_eq!(pool(&LockSettings::default(), "mine", true), [Design::Depth]);
        assert_eq!(pool(&all(), "washi", false).len(), 12);
        let picks = |p: &[&str]| LockSettings { designs: LockDesigns::Picks, picks: p.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        assert_eq!(pool(&picks(&["quiet", "depth", "gone"]), "washi", false), [Design::Depth, Design::Quiet]);
        assert_eq!(pool(&picks(&[]), "washi", false), [Design::Paper], "none picked: the theme's");
    }

    #[test]
    fn every_design_comes_once_before_any_again_and_never_twice_running() {
        let pool = pool(&all(), "", false);
        for seed in 0..50 {
            let mut s = State::default();
            let mut seen = Vec::new();
            for i in 0..36 {
                s = next(&s, &pool, LockChange::Lock, true, "d", seed * 1000 + i);
                seen.push(s.design.unwrap());
            }
            assert!(seen.windows(2).all(|w| w[0] != w[1]), "{seen:?}");
            for round in seen.chunks(12) {
                let mut r = round.to_vec();
                r.sort_by_key(|d| d.id());
                r.dedup();
                assert_eq!(r.len(), 12);
            }
        }
    }

    #[test]
    fn it_changes_only_when_it_should() {
        let pool = pool(&all(), "", false);
        let s = next(&State::default(), &pool, LockChange::Lock, false, "mon", 7);
        assert!(s.design.is_some(), "the first needs no turn");
        assert_eq!(next(&s, &pool, LockChange::Lock, false, "tue", 8), s, "not without an unlock");
        assert_ne!(next(&s, &pool, LockChange::Lock, true, "mon", 8).design, s.design);
        assert_eq!(next(&s, &pool, LockChange::Day, true, "mon", 8), s, "the same day");
        assert_ne!(next(&s, &pool, LockChange::Day, false, "tue", 8).design, s.design);
        let one = next(&s, &[Design::Paper], LockChange::Lock, false, "mon", 9);
        assert_eq!(one.design, Some(Design::Paper), "one that isn't among them any more goes");
        assert_eq!(next(&one, &[Design::Paper], LockChange::Lock, true, "mon", 9).design, one.design);
    }

    #[test]
    fn one_picked_just_now_goes_first_and_takes_nobodys_turn() {
        let pool = [Design::Launch, Design::Dial];
        let mut s = State { design: Some(Design::Launch), day: "mon".into(), ..Default::default() };
        now(&mut s, Design::Dial, "tue");
        assert_eq!((s.design, s.day.as_str()), (Some(Design::Dial), "tue"));
        assert_eq!(next(&s, &pool, LockChange::Lock, true, "tue", 3).design, Some(Design::Launch));
        let was = s.clone();
        now(&mut s, Design::Dial, "wed");
        assert_eq!(s, was, "already");
    }

    #[test]
    fn what_was_chosen_is_kept() {
        let s = State { design: Some(Design::Dive), day: "2026-12-22".into(), left: vec![Design::Quiet, Design::Dial], made: "x".into(), moves: true };
        assert_eq!(State::read(&s.json()), s);
        assert_eq!(State::read(&json!({ "design": "none such", "left": [3, "quiet"] })), State { left: vec![Design::Quiet], ..Default::default() });
    }
}
