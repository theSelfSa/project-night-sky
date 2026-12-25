//! What's selected, as Explorer has it: click, Ctrl, Shift, the arrows, and
//! the box you draw. Everything here goes by an entry's number in the
//! folder's list, or by its place among those shown.

use std::collections::HashSet;

/// The selection of one folder. `shown[place]` is the entry at that place.
#[derive(Clone, Debug, Default)]
pub struct Pick {
    on: Vec<bool>,
    count: usize,
    /// The entry the keyboard is on, selected or not.
    pub at: Option<u32>,
    /// The entry a Shift selection starts from.
    from: Option<u32>,
    /// As it was when a box began to be drawn.
    before: Option<Vec<bool>>,
}

/// Where a key goes, in places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// So many on, stopping at the ends.
    By(isize),
    /// So many on in a grid: where there's nothing it stays.
    Row(isize),
    First,
    Last,
}

impl Pick {
    pub fn new(len: usize) -> Pick {
        Pick { on: vec![false; len], ..Pick::default() }
    }

    pub fn has(&self, entry: u32) -> bool {
        self.on.get(entry as usize).copied().unwrap_or(false)
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// Those selected, in the order they're shown.
    pub fn list(&self, shown: &[u32]) -> Vec<u32> {
        if self.count == 0 {
            return Vec::new();
        }
        shown.iter().copied().filter(|e| self.has(*e)).collect()
    }

    fn set(&mut self, entry: u32, on: bool) {
        if let Some(was) = self.on.get_mut(entry as usize)
            && *was != on
        {
            *was = on;
            if on { self.count += 1 } else { self.count -= 1 }
        }
    }

    pub fn clear(&mut self) {
        if self.count > 0 {
            self.on.fill(false);
            self.count = 0;
        }
    }

    /// Only this one.
    pub fn only(&mut self, entry: u32) {
        self.clear();
        self.set(entry, true);
        self.at = Some(entry);
        self.from = Some(entry);
    }

    pub fn all(&mut self, shown: &[u32]) {
        shown.iter().for_each(|e| self.set(*e, true));
        self.at = self.at.or(shown.first().copied());
    }

    /// A press on an entry.
    pub fn press(&mut self, shown: &[u32], place: usize, ctrl: bool, shift: bool) {
        let Some(&entry) = shown.get(place) else { return };
        if shift {
            self.reach(shown, place, ctrl);
        } else if ctrl {
            self.set(entry, !self.has(entry));
            self.at = Some(entry);
            self.from = Some(entry);
        } else {
            self.only(entry);
        }
    }

    /// From where the last selection started to `place`; `more` keeps the rest.
    fn reach(&mut self, shown: &[u32], place: usize, more: bool) {
        let start = self.from.or(self.at).and_then(|e| shown.iter().position(|s| *s == e)).unwrap_or(0);
        if !more {
            self.clear();
        }
        for e in &shown[start.min(place)..=start.max(place)] {
            self.set(*e, true);
        }
        self.from = Some(shown[start]);
        self.at = Some(shown[place]);
    }

    /// The place the keyboard is on.
    pub fn place(&self, shown: &[u32]) -> Option<usize> {
        self.at.and_then(|e| shown.iter().position(|s| *s == e))
    }

    /// A key that moves. With Ctrl only the keyboard's place does. Gives the
    /// place it's on now.
    pub fn go(&mut self, shown: &[u32], go: Go, ctrl: bool, shift: bool) -> Option<usize> {
        let last = shown.len().checked_sub(1)?;
        let to = match (self.place(shown), go) {
            (_, Go::First) => 0,
            (_, Go::Last) => last,
            // Nothing is yet: the first key lands on the first.
            (None, _) => 0,
            (Some(at), Go::By(by)) => (at as isize).saturating_add(by).clamp(0, last as isize) as usize,
            (Some(at), Go::Row(by)) => at.checked_add_signed(by).filter(|to| *to <= last).unwrap_or(at),
        };
        if shift {
            self.reach(shown, to, ctrl);
        } else if ctrl {
            self.at = Some(shown[to]);
        } else {
            self.only(shown[to]);
        }
        Some(to)
    }

    /// Space with Ctrl: the one the keyboard is on, or not.
    pub fn toggle(&mut self) {
        if let Some(e) = self.at {
            self.set(e, !self.has(e));
            self.from = Some(e);
        }
    }

    /// A box begins to be drawn: with `more` it adds to what's selected.
    pub fn box_begins(&mut self, more: bool) {
        if !more {
            self.clear();
        }
        self.before = Some(self.on.clone());
    }

    /// The box now has these places in it. What was selected before turns
    /// round where the box is, as in Explorer.
    pub fn box_has(&mut self, shown: &[u32], places: impl Iterator<Item = usize>) {
        let Some(before) = self.before.take() else { return };
        self.on.clone_from(&before);
        self.count = self.on.iter().filter(|o| **o).count();
        for p in places {
            if let Some(&e) = shown.get(p) {
                self.set(e, !before.get(e as usize).copied().unwrap_or(false));
                self.at = Some(e);
            }
        }
        self.before = Some(before);
    }

    pub fn box_ends(&mut self) {
        self.before = None;
        self.from = self.at;
    }

    /// Others are shown now: what isn't any more isn't selected either, so
    /// nothing is ever done to a file you can't see.
    pub fn keep_shown(&mut self, shown: &[u32]) {
        let none = vec![false; self.on.len()];
        let was = std::mem::replace(&mut self.on, none);
        self.count = 0;
        let mut at = false;
        for e in shown {
            if was[*e as usize] {
                self.set(*e, true);
            }
            at |= self.at == Some(*e);
        }
        if !at {
            self.at = None;
        }
        self.from = self.at;
        self.before = None;
    }

    /// The same selection in a list that was read again: `names` gives the
    /// new list's names, `old` the old one's.
    pub fn moved<'a>(&self, old: impl Fn(u32) -> &'a str, names: impl ExactSizeIterator<Item = &'a str>) -> Pick {
        let mut out = Pick::new(names.len());
        let at = self.at.map(&old);
        let from = self.from.map(&old);
        let wanted: HashSet<&str> = if self.count == 0 { HashSet::new() } else { self.on.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| old(i as u32)).collect() };
        if wanted.is_empty() && at.is_none() {
            return out;
        }
        for (i, name) in names.enumerate() {
            let i = i as u32;
            if wanted.contains(name) {
                out.set(i, true);
            }
            if at == Some(name) {
                out.at = Some(i);
            }
            if from == Some(name) {
                out.from = Some(i);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten entries, shown the other way round.
    fn shown() -> Vec<u32> {
        (0..10).rev().collect()
    }

    fn places(p: &Pick, shown: &[u32]) -> Vec<usize> {
        (0..shown.len()).filter(|i| p.has(shown[*i])).collect()
    }

    #[test]
    fn clicks_with_ctrl_and_shift() {
        let s = shown();
        let mut p = Pick::new(10);
        p.press(&s, 2, false, false);
        p.press(&s, 5, false, true);
        assert_eq!(places(&p, &s), [2, 3, 4, 5]);
        // The start stays: Shift again goes the other way from it.
        p.press(&s, 0, false, true);
        assert_eq!(places(&p, &s), [0, 1, 2]);
        p.press(&s, 7, true, false);
        p.press(&s, 1, true, false);
        assert_eq!(places(&p, &s), [0, 2, 7]);
        p.press(&s, 3, true, true);
        assert_eq!(places(&p, &s), [0, 1, 2, 3, 7]);
        assert_eq!(p.count(), 5);
        p.press(&s, 9, false, false);
        assert_eq!((places(&p, &s), p.count()), (vec![9], 1));
        assert_eq!(p.list(&s), [0]);
    }

    #[test]
    fn keys_move_and_stretch() {
        let s = shown();
        let mut p = Pick::new(10);
        assert_eq!(p.go(&s, Go::By(1), false, false), Some(0));
        p.go(&s, Go::By(1), false, false);
        p.go(&s, Go::By(1), false, true);
        p.go(&s, Go::By(1), false, true);
        assert_eq!(places(&p, &s), [1, 2, 3]);
        p.go(&s, Go::By(-1), false, true);
        assert_eq!(places(&p, &s), [1, 2]);
        // Ctrl moves without selecting, and Ctrl+Space selects there.
        p.go(&s, Go::Last, true, false);
        assert_eq!(places(&p, &s), [1, 2]);
        p.toggle();
        assert_eq!(places(&p, &s), [1, 2, 9]);
        p.go(&s, Go::By(1), false, false);
        assert_eq!(places(&p, &s), [9], "the end is the end");
        // In a grid four wide.
        p.go(&s, Go::First, false, false);
        assert_eq!(p.go(&s, Go::Row(-4), false, false), Some(0));
        assert_eq!(p.go(&s, Go::Row(4), false, false), Some(4));
        assert_eq!(p.go(&s, Go::Row(8), false, false), Some(4));
        // A page stops at the end.
        assert_eq!(p.go(&s, Go::By(20), false, false), Some(9));
        assert_eq!(p.go(&[], Go::First, false, false), None);
    }

    #[test]
    fn a_box_adds_and_turns_round() {
        let s = shown();
        let mut p = Pick::new(10);
        p.press(&s, 1, false, false);
        p.box_begins(true);
        p.box_has(&s, 0..3);
        assert_eq!(places(&p, &s), [0, 2]);
        p.box_has(&s, 4..6);
        assert_eq!(places(&p, &s), [1, 4, 5]);
        p.box_ends();
        p.box_begins(false);
        p.box_has(&s, 7..8);
        assert_eq!((places(&p, &s), p.count()), (vec![7], 1));
    }

    #[test]
    fn whats_filtered_away_isnt_selected() {
        let s = shown();
        let mut p = Pick::new(10);
        p.all(&s);
        p.keep_shown(&[4, 6]);
        assert_eq!((p.count(), p.list(&[4, 6])), (2, vec![4, 6]));
        assert_eq!(p.at, None);
        p.keep_shown(&s);
        assert_eq!(p.count(), 2, "and doesn't come back by itself");
    }

    #[test]
    fn it_follows_names_when_the_folder_changes() {
        let old = ["a", "b", "c", "d"];
        let mut p = Pick::new(4);
        p.press(&[0, 1, 2, 3], 1, false, false);
        p.press(&[0, 1, 2, 3], 3, true, false);
        let new = ["0", "a", "b", "c2", "d"];
        let q = p.moved(|i| old[i as usize], new.iter().copied());
        assert_eq!(q.list(&[0, 1, 2, 3, 4]), [2, 4]);
        assert_eq!(q.at, Some(4));
        assert_eq!(p.moved(|i| old[i as usize], ["b"].iter().copied()).at, None);
    }
}
