//! What's on a board, what's typed to find in it, and the highlight, with no
//! window in it.

use std::ops::Range;

use nightsky_engine::sheet::Shortcut;

use super::Small;

/// A copy on the clipboard panel. No `Debug` of its words: they're yours.
#[derive(Clone, PartialEq)]
pub struct CopyRow {
    pub id: u64,
    /// Its words on one line, or "Picture".
    pub text: String,
    /// "Chrome · 5 min".
    pub about: String,
    /// What typing finds it by, in lower case.
    pub find: String,
    pub small: Option<Small>,
    /// Words, which can be pasted without their looks; or a picture.
    pub words: bool,
    pub pinned: bool,
}

impl std::fmt::Debug for CopyRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CopyRow({:x})", self.id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyGroup {
    pub title: String,
    pub rows: Vec<Shortcut>,
    /// Said in place of rows, when there are none.
    pub none: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Copies(Vec<CopyRow>),
    Keys(Vec<KeyGroup>),
}

/// What a row can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Paste { copy: u64, plain: bool },
    Pin(u64),
    Delete(u64),
    /// All but the pinned.
    DeleteAll,
}

/// What can be done with the copy that has the highlight, from the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Act {
    #[default]
    Paste,
    Plain,
    Pin,
    Delete,
}

impl Act {
    pub const ALL: [Act; 4] = [Act::Paste, Act::Plain, Act::Pin, Act::Delete];

    fn place(self) -> usize {
        Self::ALL.iter().position(|a| *a == self).unwrap_or(0)
    }
}

/// A line that passes the search, by where it is in the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Copy(usize),
    /// Under all the copies, when any of them can go.
    DeleteAll,
    /// Group and row.
    Key(usize, usize),
}

/// What a key or a click came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Did {
    Nothing,
    /// The highlight, or what it would do.
    Moved,
    /// The search, and with it the lines.
    Found,
    Do(Does),
    Leave,
}

/// The most that's typed to find something.
const MOST_TYPED: usize = 60;

#[derive(Debug)]
pub(crate) struct Model {
    body: Body,
    typed: String,
    entries: Vec<Entry>,
    /// The line with the highlight, by its place in `entries`.
    at: Option<usize>,
    act: Act,
    /// Delete all was asked for once: again does it.
    asked: bool,
}

/// Whether every word typed is in it: a short one starts a word there ("t"
/// finds Ctrl+T, not every t), a longer one may be anywhere.
fn has(find: &str, typed: &str) -> bool {
    typed.split_whitespace().all(|w| if w.chars().count() < 3 { find.split_whitespace().any(|f| f.starts_with(w)) } else { find.contains(w) })
}

/// What a shortcut is found by: what it does and its keys, as they're said
/// and as they're joined ("ctrl+t").
fn key_find(title: &str, s: &Shortcut) -> String {
    let keys: Vec<String> = s.keys.iter().map(|k| format!("{} {}", k.join("+"), k.join(" "))).collect();
    format!("{title} {} {}", s.label, keys.join(" ")).to_lowercase()
}

impl Model {
    pub(crate) fn new(body: Body) -> Self {
        let mut m = Self { body, typed: String::new(), entries: Vec::new(), at: None, act: Act::Paste, asked: false };
        m.find();
        m
    }

    pub(crate) fn body(&self) -> &Body {
        &self.body
    }

    pub(crate) fn typed(&self) -> &str {
        &self.typed
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn at(&self) -> Option<usize> {
        self.at
    }

    pub(crate) fn act(&self) -> Act {
        self.act
    }

    pub(crate) fn asked(&self) -> bool {
        self.asked
    }

    pub(crate) fn copy(&self, entry: Entry) -> Option<&CopyRow> {
        match (&self.body, entry) {
            (Body::Copies(rows), Entry::Copy(i)) => rows.get(i),
            _ => None,
        }
    }

    pub(crate) fn key(&self, entry: Entry) -> Option<&Shortcut> {
        match (&self.body, entry) {
            (Body::Keys(groups), Entry::Key(g, r)) => groups.get(g)?.rows.get(r),
            _ => None,
        }
    }

    /// The runs of `entries` that are in one group.
    pub(crate) fn groups(&self) -> Vec<(usize, Range<usize>)> {
        let mut out: Vec<(usize, Range<usize>)> = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            let Entry::Key(g, _) = e else { continue };
            match out.last_mut() {
                Some((last, run)) if last == g => run.end = i + 1,
                _ => out.push((*g, i..i + 1)),
            }
        }
        out
    }

    /// Works out the lines again, for what's typed now.
    fn find(&mut self) {
        let typed = self.typed.to_lowercase();
        self.entries = match &self.body {
            Body::Copies(rows) => {
                let mut found: Vec<Entry> = rows.iter().enumerate().filter(|(_, r)| has(&r.find, &typed)).map(|(i, _)| Entry::Copy(i)).collect();
                if typed.trim().is_empty() && rows.iter().any(|r| !r.pinned) {
                    found.push(Entry::DeleteAll);
                }
                found
            }
            Body::Keys(groups) => groups
                .iter()
                .enumerate()
                .flat_map(|(g, group)| group.rows.iter().enumerate().map(move |(r, row)| (g, r, group, row)))
                .filter(|(_, _, group, row)| typed.trim().is_empty() || has(&key_find(&group.title, row), &typed))
                .map(|(g, r, ..)| Entry::Key(g, r))
                .collect(),
        };
        self.asked = false;
        self.act = Act::Paste;
        // A copy to paste is ready at once; a sheet is only read, and has a
        // highlight once you look for something.
        let first = matches!(self.body, Body::Copies(_)) || !typed.trim().is_empty();
        self.at = first.then_some(0).filter(|_| !self.entries.is_empty() && self.entries[0] != Entry::DeleteAll);
    }

    /// New contents while it's open: the highlight stays on its copy, or by
    /// its place when that one went.
    pub(crate) fn fill(&mut self, body: Body) {
        let was = self.at;
        let id = was.and_then(|i| self.copy(self.entries[i])).map(|r| r.id);
        self.body = body;
        self.find();
        let last = self.entries.len().checked_sub(1);
        let same = id.and_then(|id| self.entries.iter().position(|e| self.copy(*e).is_some_and(|r| r.id == id)));
        self.at = same.or(was.zip(last).map(|(at, last)| at.min(last))).or(self.at);
        // Delete all is never what's left under your finger.
        if self.at.is_some_and(|i| self.entries[i] == Entry::DeleteAll) {
            self.at = self.at.and_then(|i| i.checked_sub(1));
        }
    }

    fn to(&mut self, at: Option<usize>) -> Did {
        if at == self.at && self.act == Act::Paste && !self.asked {
            return Did::Nothing;
        }
        self.at = at;
        self.act = Act::Paste;
        self.asked = false;
        Did::Moved
    }

    /// The next line or the one before; `round`: past an end is the other one.
    pub(crate) fn step(&mut self, on: bool, round: bool) -> Did {
        let n = self.entries.len();
        if n == 0 {
            return Did::Nothing;
        }
        let to = match self.at {
            None if on => 0,
            None => n - 1,
            Some(i) if on && i + 1 < n => i + 1,
            Some(_) if on && round => 0,
            Some(i) if !on && i > 0 => i - 1,
            Some(_) if !on && round => n - 1,
            Some(i) => i,
        };
        self.to(Some(to))
    }

    pub(crate) fn end(&mut self, last: bool) -> Did {
        let n = self.entries.len();
        if n == 0 { Did::Nothing } else { self.to(Some(if last { n - 1 } else { 0 })) }
    }

    /// The highlight to a line; `None` where there's none.
    pub(crate) fn point(&mut self, at: usize) -> Did {
        if at >= self.entries.len() || self.at == Some(at) { Did::Nothing } else { self.to(Some(at)) }
    }

    pub(crate) fn set_act(&mut self, act: Act) -> Did {
        let Some(copy) = self.at.and_then(|i| self.copy(self.entries[i])) else { return Did::Nothing };
        // A picture has no plain text to it.
        let act = if act == Act::Plain && !copy.words { Act::Paste } else { act };
        if act == self.act {
            return Did::Nothing;
        }
        self.act = act;
        Did::Moved
    }

    /// Along what can be done with the copy.
    pub(crate) fn side(&mut self, right: bool) -> Did {
        let i = self.act.place();
        let mut to = if right { (i + 1).min(Act::ALL.len() - 1) } else { i.saturating_sub(1) };
        let picture = self.at.and_then(|i| self.copy(self.entries[i])).is_some_and(|c| !c.words);
        if picture && right && Act::ALL[to] == Act::Plain {
            to += 1;
        }
        self.set_act(Act::ALL[to])
    }

    /// Does what the highlight is on, or `act` with it.
    pub(crate) fn choose(&mut self, act: Option<Act>) -> Did {
        let Some(entry) = self.at.map(|i| self.entries[i]) else { return Did::Nothing };
        match entry {
            Entry::Copy(_) => {
                let Some(id) = self.copy(entry).map(|r| r.id) else { return Did::Nothing };
                Did::Do(match act.unwrap_or(self.act) {
                    Act::Paste => Does::Paste { copy: id, plain: false },
                    Act::Plain => Does::Paste { copy: id, plain: true },
                    Act::Pin => Does::Pin(id),
                    Act::Delete => Does::Delete(id),
                })
            }
            Entry::DeleteAll if act.is_none() => self.delete_all(),
            Entry::DeleteAll => Did::Nothing,
            // There's nothing to do with a shortcut but read it.
            Entry::Key(..) => Did::Leave,
        }
    }

    /// The first asks, the second does it.
    pub(crate) fn delete_all(&mut self) -> Did {
        let Some(i) = self.entries.iter().position(|e| *e == Entry::DeleteAll) else { return Did::Nothing };
        if self.asked && self.at == Some(i) {
            self.asked = false;
            return Did::Do(Does::DeleteAll);
        }
        self.at = Some(i);
        self.act = Act::Paste;
        self.asked = true;
        Did::Moved
    }

    pub(crate) fn add(&mut self, c: char) -> Did {
        // Not at the start: a space alone looks for nothing.
        if c.is_control() || self.typed.chars().count() >= MOST_TYPED || (c == ' ' && self.typed.is_empty()) {
            return Did::Nothing;
        }
        self.typed.push(c);
        self.find();
        Did::Found
    }

    /// Takes back a letter, or the last word.
    pub(crate) fn rub(&mut self, word: bool) -> Did {
        if self.typed.is_empty() {
            return Did::Nothing;
        }
        if word {
            let kept = self.typed.trim_end().rfind(' ').map_or(0, |i| i + 1);
            self.typed.truncate(kept);
        } else {
            self.typed.pop();
        }
        self.find();
        Did::Found
    }

    /// Esc and the dial's Back: out of the row's buttons, then the search is
    /// cleared, then it closes.
    pub(crate) fn back(&mut self) -> Did {
        if self.act != Act::Paste || self.asked {
            self.act = Act::Paste;
            self.asked = false;
            return Did::Moved;
        }
        if !self.typed.is_empty() {
            self.typed.clear();
            self.find();
            return Did::Found;
        }
        Did::Leave
    }

    /// How many can go with Delete all.
    pub(crate) fn loose(&self) -> usize {
        match &self.body {
            Body::Copies(rows) => rows.iter().filter(|r| !r.pinned).count(),
            Body::Keys(_) => 0,
        }
    }

    /// Said where the lines would be, when there are none.
    pub(crate) fn nothing(&self) -> Option<String> {
        if !self.entries.is_empty() {
            return None;
        }
        Some(if self.typed.is_empty() { "Nothing copied yet".into() } else { format!("Nothing found for “{}”", self.typed) })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn copy(id: u64, text: &str, pinned: bool) -> CopyRow {
        CopyRow { id, text: text.into(), about: "Notes · 5 min".into(), find: format!("{} notes", text.to_lowercase()), small: None, words: true, pinned }
    }

    fn copies() -> Model {
        Model::new(Body::Copies(vec![copy(1, "A made-up address", true), copy(2, "Shopping list", false), copy(3, "The address again", false)]))
    }

    fn shortcut(label: &str, keys: &[&str]) -> Shortcut {
        Shortcut { label: label.into(), keys: keys.iter().map(|k| k.split('+').map(String::from).collect()).collect(), range: false }
    }

    fn keys() -> Model {
        Model::new(Body::Keys(vec![
            KeyGroup { title: "Editor".into(), rows: vec![shortcut("New tab", &["Ctrl+T"]), shortcut("Find", &["Ctrl+F"])], none: String::new() },
            KeyGroup { title: "Project Night Sky".into(), rows: vec![shortcut("System wheel", &["Ctrl+Alt+Shift+Space"])], none: String::new() },
        ]))
    }

    #[test]
    fn enter_pastes_the_newest_and_the_row_has_its_other_ways() {
        let mut m = copies();
        assert_eq!(m.choose(None), Did::Do(Does::Paste { copy: 1, plain: false }));
        assert_eq!(m.choose(Some(Act::Plain)), Did::Do(Does::Paste { copy: 1, plain: true }));
        assert_eq!(m.step(true, true), Did::Moved);
        assert_eq!(m.choose(Some(Act::Pin)), Did::Do(Does::Pin(2)));
        // Along its buttons, and no further than the last.
        assert_eq!((m.side(true), m.act()), (Did::Moved, Act::Plain));
        m.side(true);
        assert_eq!((m.side(true), m.act()), (Did::Moved, Act::Delete));
        assert_eq!(m.side(true), Did::Nothing);
        assert_eq!(m.choose(None), Did::Do(Does::Delete(2)));
        // Another row starts at its first again.
        m.step(true, true);
        assert_eq!((m.at(), m.act()), (Some(2), Act::Paste));
        assert_eq!(m.side(false), Did::Nothing);
    }

    #[test]
    fn typing_finds_by_every_word_and_esc_goes_back_a_step_at_a_time() {
        let mut m = copies();
        assert_eq!(m.add(' '), Did::Nothing);
        for c in "ADDR again".chars() {
            assert_eq!(m.add(c), Did::Found);
        }
        assert_eq!(m.entries(), [Entry::Copy(2)], "every word, in any order; no Delete all under a search");
        assert_eq!(m.choose(None), Did::Do(Does::Paste { copy: 3, plain: false }));
        assert_eq!(m.add('\u{10}'), Did::Nothing, "a shortcut's letter isn't typed");
        m.rub(true);
        assert_eq!(m.typed(), "ADDR ");
        assert_eq!(m.entries().len(), 2);
        m.add('x');
        assert_eq!((m.at(), m.nothing().as_deref()), (None, Some("Nothing found for “ADDR x”")));
        assert_eq!(m.choose(None), Did::Nothing);
        assert_eq!(m.step(true, true), Did::Nothing);
        assert_eq!((m.back(), m.typed()), (Did::Found, ""));
        m.side(true);
        assert_eq!((m.back(), m.act()), (Did::Moved, Act::Paste));
        assert_eq!(m.back(), Did::Leave);
    }

    #[test]
    fn delete_all_asks_first_and_any_move_takes_it_back() {
        let mut m = copies();
        assert_eq!(m.entries().last(), Some(&Entry::DeleteAll));
        assert_eq!((m.delete_all(), m.asked(), m.loose()), (Did::Moved, true, 2));
        m.step(false, true);
        assert!(!m.asked());
        m.step(true, true);
        assert_eq!(m.choose(None), Did::Moved);
        assert_eq!(m.choose(Some(Act::Delete)), Did::Nothing, "Del on it isn't a yes");
        assert_eq!(m.choose(None), Did::Do(Does::DeleteAll));
        // Only pinned ones, or none: there's nothing to delete all of.
        assert_eq!(Model::new(Body::Copies(vec![copy(1, "a", true)])).entries(), [Entry::Copy(0)]);
        let mut none = Model::new(Body::Copies(vec![]));
        assert_eq!((none.nothing().as_deref(), none.delete_all(), none.end(true)), (Some("Nothing copied yet"), Did::Nothing, Did::Nothing));
    }

    #[test]
    fn a_change_keeps_the_highlight_on_its_copy() {
        let mut m = copies();
        m.point(2);
        // A new copy came on top.
        m.fill(Body::Copies(vec![copy(1, "a", true), copy(9, "new", false), copy(2, "b", false), copy(3, "c", false)]));
        assert_eq!(m.at(), Some(3));
        // It was deleted: the one that took its place, and never Delete all.
        m.fill(Body::Copies(vec![copy(1, "a", true), copy(9, "new", false), copy(2, "b", false)]));
        assert_eq!(m.at(), Some(2));
        assert_eq!(m.entries()[2], Entry::Copy(2));
        m.fill(Body::Copies(vec![]));
        assert_eq!(m.at(), None);
    }

    #[test]
    fn a_sheet_is_found_by_what_it_does_its_keys_or_its_heading() {
        let mut m = keys();
        assert_eq!((m.at(), m.entries().len()), (None, 3), "read, not chosen from");
        assert_eq!(m.groups(), [(0, 0..2), (1, 2..3)]);
        let mut found = |typed: &str| {
            while m.rub(false) == Did::Found {}
            typed.chars().for_each(|c| _ = m.add(c));
            m.entries().iter().filter_map(|e| m.key(*e)).map(|s| s.label.clone()).collect::<Vec<_>>()
        };
        assert_eq!(found("new"), ["New tab"]);
        assert_eq!(found("ctrl+f"), ["Find"]);
        assert_eq!(found("ctrl t"), ["New tab"], "a letter is a key, or starts a word");
        assert_eq!(found("night sky"), ["System wheel"]);
        assert_eq!(found("alt space"), ["System wheel"]);
        assert_eq!(m.choose(None), Did::Leave);
        assert_eq!(m.side(true), Did::Nothing);
    }
}
