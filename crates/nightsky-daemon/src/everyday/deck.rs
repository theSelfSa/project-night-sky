//! A set's order: a shuffled deck where every member is shown once before
//! any repeats, kept on disk so a restart carries on where it was; or the
//! folders' own order.
//!
//! `next` deals the top card, `previous` puts the last one dealt back on top
//! and names the one before it, so Previous exactly undoes Next.

use serde::{Deserialize, Serialize};

use super::library::norm;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Deck {
    /// Still to show in this cycle; the next one first.
    pub left: Vec<String>,
    /// Shown in this cycle, in order; the one shown now last.
    pub shown: Vec<String>,
    /// The shuffle's state.
    pub seed: u64,
}

/// xorshift64*: small, seeded, and the same on every machine.
fn step(seed: &mut u64) -> u64 {
    if *seed == 0 {
        *seed = 0x9E37_79B9_7F4A_7C15;
    }
    let mut x = *seed;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *seed = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

fn below(seed: &mut u64, n: usize) -> usize {
    if n <= 1 { 0 } else { (step(seed) % n as u64) as usize }
}

fn shuffle(v: &mut [String], seed: &mut u64) {
    for i in (1..v.len()).rev() {
        let j = below(seed, i + 1);
        v.swap(i, j);
    }
}

impl Deck {
    pub fn new(seed: u64) -> Deck {
        Deck { seed, ..Default::default() }
    }

    /// Brings the deck up to the set's members now: those gone leave it;
    /// those new go into the part not shown yet, each at a random place.
    pub fn sync(&mut self, members: &[String]) {
        let now: std::collections::HashSet<String> = members.iter().map(|m| norm(m)).collect();
        self.left.retain(|k| now.contains(&norm(k)));
        self.shown.retain(|k| now.contains(&norm(k)));
        let known: std::collections::HashSet<String> = self.left.iter().chain(&self.shown).map(|k| norm(k)).collect();
        for m in members {
            if !known.contains(&norm(m)) && !self.left.iter().any(|k| norm(k) == norm(m)) {
                let at = below(&mut self.seed, self.left.len() + 1);
                self.left.insert(at, m.clone());
            }
        }
    }

    /// The next member, shuffled. `avoid` (the ones on screen now) are
    /// passed over while anything else is left in this cycle.
    pub fn next(&mut self, members: &[String], avoid: &[String]) -> Option<String> {
        self.sync(members);
        if members.is_empty() {
            return None;
        }
        if self.left.is_empty() {
            // A new cycle: never starting with what was just shown.
            let last = self.shown.last().cloned();
            let mut cards: Vec<String> = members.to_vec();
            shuffle(&mut cards, &mut self.seed);
            if cards.len() > 1
                && let Some(last) = last
                && norm(&cards[0]) == norm(&last)
            {
                let j = 1 + below(&mut self.seed, cards.len() - 1);
                cards.swap(0, j);
            }
            self.left = cards;
            self.shown.clear();
        }
        let avoid: Vec<String> = avoid.iter().map(|a| norm(a)).collect();
        let at = self.left.iter().position(|k| !avoid.contains(&norm(k))).unwrap_or(0);
        let card = self.left.remove(at);
        self.shown.push(card.clone());
        Some(card)
    }

    /// Undoes the last `next`: it goes back on top, and the one dealt before
    /// it is named (none at the start of a cycle).
    pub fn previous(&mut self) -> Option<String> {
        if self.shown.len() < 2 {
            return None;
        }
        let last = self.shown.pop()?;
        self.left.insert(0, last);
        self.shown.last().cloned()
    }
}

/// In the folders' order (members come sorted by path): the member `step`
/// places after `current`, wrapping round. A current one that isn't a member
/// (just hidden, or taken out) goes on from where it stood in that order;
/// none at all starts at the first (or the last, going back).
pub fn in_order(members: &[String], current: Option<&str>, step: i32) -> Option<String> {
    if members.is_empty() {
        return None;
    }
    let n = members.len() as i64;
    let at = current.and_then(|c| members.iter().position(|m| norm(m) == norm(c)));
    let i = match (at, current.map(norm)) {
        (Some(i), _) => (i as i64 + step as i64).rem_euclid(n),
        (None, Some(c)) if step >= 0 => members.iter().position(|m| norm(m) > c).unwrap_or(0) as i64,
        (None, Some(c)) => members.iter().rposition(|m| norm(m) < c).map_or(n - 1, |i| i as i64),
        (None, None) if step >= 0 => 0,
        (None, None) => n - 1,
    };
    Some(members[i as usize].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_goes_on_from_one_no_longer_there() {
        let m: Vec<String> = ["D:\\p\\a.png", "D:\\p\\b.png", "D:\\p\\d.mp4"].iter().map(|s| s.to_string()).collect();
        assert_eq!(in_order(&m, Some("D:\\p\\b.png"), 1).as_deref(), Some("D:\\p\\d.mp4"));
        // c was hidden while it showed: on to d, back to b.
        assert_eq!(in_order(&m, Some("d:\\P\\c.png"), 1).as_deref(), Some("D:\\p\\d.mp4"));
        assert_eq!(in_order(&m, Some("D:\\p\\c.png"), -1).as_deref(), Some("D:\\p\\b.png"));
        // Past the end, round to the start; before the start, round to the end.
        assert_eq!(in_order(&m, Some("D:\\p\\e.png"), 1).as_deref(), Some("D:\\p\\a.png"));
        assert_eq!(in_order(&m, Some("C:\\x.png"), -1).as_deref(), Some("D:\\p\\d.mp4"));
        assert_eq!(in_order(&m, None, 1).as_deref(), Some("D:\\p\\a.png"));
        assert_eq!(in_order(&m, None, -1).as_deref(), Some("D:\\p\\d.mp4"));
    }

    fn cards(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("D:\\p\\{i}.jpg")).collect()
    }

    #[test]
    fn every_card_before_any_repeat_across_many_cycles() {
        let m = cards(7);
        let mut d = Deck::new(42);
        let mut last: Option<String> = None;
        for _cycle in 0..20 {
            let mut seen = std::collections::HashSet::new();
            for _ in 0..7 {
                let c = d.next(&m, &[]).unwrap();
                assert!(seen.insert(c.clone()), "a repeat within a cycle");
                if let Some(l) = &last {
                    assert_ne!(l, &c, "the same twice in a row, across a cycle's end too");
                }
                last = Some(c);
            }
            assert_eq!(seen.len(), 7);
        }
    }

    #[test]
    fn a_saved_deck_carries_on_where_it_was() {
        let m = cards(5);
        let mut d = Deck::new(7);
        let first: Vec<String> = (0..2).map(|_| d.next(&m, &[]).unwrap()).collect();
        let text = serde_json::to_string(&d).unwrap();
        let mut back: Deck = serde_json::from_str(&text).unwrap();
        let rest: Vec<String> = (0..3).map(|_| back.next(&m, &[]).unwrap()).collect();
        let mut all: Vec<String> = first.into_iter().chain(rest).collect();
        all.sort();
        assert_eq!(all, m, "the cycle finished after the restart with no repeats");
    }

    #[test]
    fn members_that_come_and_go_mid_cycle() {
        let m = cards(4);
        let mut d = Deck::new(3);
        let a = d.next(&m, &[]).unwrap();
        let gone = d.left[0].clone();
        let mut now: Vec<String> = m.iter().filter(|c| **c != gone).cloned().collect();
        now.push("we:9".into());
        let mut rest: Vec<String> = (0..3).map(|_| d.next(&now, &[]).unwrap()).collect();
        assert!(d.left.is_empty(), "the cycle ends with them");
        rest.sort();
        let mut want: Vec<String> = now.iter().filter(|c| **c != a).cloned().collect();
        want.sort();
        assert_eq!(rest, want, "the new one was dealt in this cycle, the gone one never");
    }

    #[test]
    fn each_screen_gets_its_own() {
        let m = cards(3);
        let mut d = Deck::new(11);
        let one = d.next(&m, &[]).unwrap();
        let two = d.next(&m, std::slice::from_ref(&one)).unwrap();
        assert_ne!(one, two);
        let three = d.next(&m, &[one.clone(), two.clone()]).unwrap();
        assert!(three != one && three != two);
    }

    #[test]
    fn previous_undoes_next() {
        let m = cards(6);
        let mut d = Deck::new(5);
        let a = d.next(&m, &[]).unwrap();
        let b = d.next(&m, &[]).unwrap();
        assert_eq!(d.previous(), Some(a.clone()));
        assert_eq!(d.next(&m, &[]), Some(b), "next again deals the same one");
        assert_eq!(d.previous(), Some(a));
        assert_eq!(d.previous(), None, "the start of the cycle");
    }

    #[test]
    fn an_empty_set_has_nothing() {
        assert_eq!(Deck::new(1).next(&[], &[]), None);
        assert_eq!(in_order(&[], None, 1), None);
    }

    #[test]
    fn in_order_walks_and_wraps() {
        let m = cards(3);
        assert_eq!(in_order(&m, Some("d:/p/2.jpg"), 1).as_deref(), Some("D:\\p\\0.jpg"));
        assert_eq!(in_order(&m, Some("D:\\p\\0.jpg"), -1).as_deref(), Some("D:\\p\\2.jpg"));
        assert_eq!(in_order(&m, Some("elsewhere"), 1).as_deref(), Some("D:\\p\\0.jpg"));
        assert_eq!(in_order(&m, None, -1).as_deref(), Some("D:\\p\\2.jpg"));
    }
}
