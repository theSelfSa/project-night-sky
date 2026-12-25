//! What was shown: the last 50 wallpapers that landed, from any source, and
//! Back's walk through them.
//!
//! Back steps to the entry before the one it last went to; a change of any
//! other kind ends the walk and goes on top.

use serde::{Deserialize, Serialize};

use super::library::norm;

/// How many are kept.
pub const KEPT: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shown {
    /// The path, or `we:<id>` / `lively:<id>`.
    pub key: String,
    pub name: String,
    /// The set it came from, if any.
    pub set: String,
    /// Where it came from ("Folders", "Wallpaper Engine", …).
    pub source: String,
    /// The screens it went to (none: every screen).
    pub screens: Option<Vec<String>>,
    /// Seconds since 1970.
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// Newest first.
    pub list: Vec<Shown>,
    /// Where Back's walk is (0: not walking; the newest is on screen).
    pub cursor: usize,
}

impl History {
    /// A change landed. Back's own landings are already in the list and
    /// don't come here.
    pub fn push(&mut self, s: Shown) {
        self.cursor = 0;
        if let Some(top) = self.list.first_mut()
            && norm(&top.key) == norm(&s.key)
            && top.screens == s.screens
        {
            // The same again (a quick run that came back): only the time moves.
            top.at = s.at;
            if !s.set.is_empty() {
                top.set = s.set;
            }
            return;
        }
        self.list.insert(0, s);
        self.list.truncate(KEPT);
    }

    /// The one on screen as history knows it.
    pub fn now(&self) -> Option<&Shown> {
        self.list.get(self.cursor)
    }

    /// The one before the one on screen that `usable` accepts (it's still
    /// there, it isn't hidden, and it isn't what's on screen now); Back's
    /// walk moves to it.
    pub fn back(&mut self, usable: impl Fn(&Shown) -> bool) -> Option<Shown> {
        let now = self.list.get(self.cursor).map(|s| norm(&s.key));
        let at = (self.cursor + 1..self.list.len()).find(|i| {
            let s = &self.list[*i];
            Some(norm(&s.key)) != now && usable(s)
        })?;
        self.cursor = at;
        Some(self.list[at].clone())
    }

    /// Takes an item out (hidden for good).
    pub fn forget(&mut self, key: &str) {
        let k = norm(key);
        let before = self.list.len();
        let cursor_key = self.list.get(self.cursor).map(|s| norm(&s.key));
        self.list.retain(|s| norm(&s.key) != k);
        if self.list.len() != before {
            self.cursor = cursor_key.and_then(|c| self.list.iter().position(|s| norm(&s.key) == c)).unwrap_or(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(key: &str, at: i64) -> Shown {
        Shown { key: key.into(), name: key.into(), at, ..Default::default() }
    }

    #[test]
    fn keeps_fifty_newest_first() {
        let mut h = History::default();
        for i in 0..60 {
            h.push(s(&format!("D:\\{i}.jpg"), i));
        }
        assert_eq!(h.list.len(), KEPT);
        assert_eq!(h.list[0].key, "D:\\59.jpg");
        assert_eq!(h.list[49].key, "D:\\10.jpg");
    }

    #[test]
    fn the_same_twice_is_one_entry() {
        let mut h = History::default();
        h.push(s("D:\\a.jpg", 1));
        h.push(s("d:/A.jpg", 2));
        assert_eq!(h.list.len(), 1);
        assert_eq!(h.list[0].at, 2);
        let mut other_screen = s("D:\\a.jpg", 3);
        other_screen.screens = Some(vec!["B".into()]);
        h.push(other_screen);
        assert_eq!(h.list.len(), 2, "another screen is another change");
    }

    #[test]
    fn back_walks_and_a_new_change_ends_the_walk() {
        let mut h = History::default();
        for k in ["a", "b", "c", "d"] {
            h.push(s(k, 0));
        }
        assert_eq!(h.back(|_| true).unwrap().key, "c");
        assert_eq!(h.back(|_| true).unwrap().key, "b");
        assert_eq!(h.now().unwrap().key, "b");
        h.push(s("e", 0));
        assert_eq!(h.cursor, 0);
        assert_eq!(h.back(|_| true).unwrap().key, "d", "from the top again");
    }

    #[test]
    fn back_passes_over_what_cant_be_shown_and_the_same_one() {
        let mut h = History::default();
        for k in ["a", "gone", "b", "b2"] {
            h.push(s(k, 0));
        }
        h.list[0].key = "b".into();
        h.list[1].key = "b".into();
        // Newest first: b, b, gone, a.
        assert_eq!(h.back(|x| x.key != "gone").unwrap().key, "a");
        assert_eq!(h.back(|_| true), None, "nothing older");
        assert_eq!(h.now().unwrap().key, "a", "the walk stays where it was");
    }

    #[test]
    fn forgetting_keeps_the_walk_in_place() {
        let mut h = History::default();
        for k in ["a", "b", "c", "d"] {
            h.push(s(k, 0));
        }
        h.back(|_| true);
        h.back(|_| true);
        h.forget("c");
        assert_eq!(h.now().unwrap().key, "b");
        assert_eq!(h.list.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), ["d", "b", "a"]);
    }

    #[test]
    fn a_round_trip_through_text() {
        let mut h = History::default();
        h.push(Shown { key: "we:1".into(), name: "Rain".into(), set: "Calm".into(), source: "Wallpaper Engine".into(), screens: Some(vec!["A".into()]), at: 5 });
        let back: History = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(back, h);
        let old: History = serde_json::from_str(r#"{"list":[{"key":"x"}]}"#).unwrap();
        assert_eq!(old.list[0].key, "x");
    }
}
