//! The lines of a menu and the highlight in them, with no window in it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::Art;

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    /// One of Project Night Sky's own glyphs (`island/icons.rs`).
    Named(&'static str),
    Art(Arc<Art>),
}

/// What stands before a line that's on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    /// On or off by itself.
    Tick,
    /// The one of a few that's on.
    Dot,
}

/// One line of a menu.
#[derive(Clone, Default, PartialEq)]
pub struct Line {
    /// What it's known by; 0 is a separator.
    pub id: u32,
    pub label: String,
    /// The keys that do the same ("Alt+F4"), shown on the right.
    pub hint: String,
    pub icon: Option<Icon>,
    pub mark: Mark,
    /// It can't be chosen now.
    pub off: bool,
    /// Why not, said in its place.
    pub why: &'static str,
    /// How many there are behind it, when that says something.
    pub count: u32,
    /// It takes something away.
    pub care: bool,
    /// What happens if nothing else is chosen.
    pub main: bool,
    /// The lines behind it; none yet while they're still being read.
    pub sub: Option<Vec<Line>>,
}

/// What a menu says is the user's own (file names, apps): printed for a log,
/// a line is only its number.
impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Line({}{})", self.id, self.sub.as_ref().map_or(String::new(), |s| format!(", {} behind", s.len())))
    }
}

/// A menu text as Windows keeps it, split into its words and its hint: the
/// access key's `&` goes (`&&` is one), and what follows a tab is the hint.
pub(crate) fn split(text: &str) -> (String, String) {
    let (words, hint) = text.split_once('\t').unwrap_or((text, ""));
    let mut label = String::with_capacity(words.len());
    let mut chars = words.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            label.push(c);
        } else if chars.peek() == Some(&'&') {
            label.push('&');
            chars.next();
        }
    }
    (label.trim().to_string(), hint.trim().to_string())
}

impl Line {
    pub fn new(id: u32, text: &str) -> Self {
        let (label, hint) = split(text);
        Self { id, label, hint, ..Self::default() }
    }

    pub fn separator() -> Self {
        Self::default()
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(Icon::Named(name));
        self
    }

    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }

    /// It can't be chosen now, and why.
    pub fn not_now(mut self, why: &'static str) -> Self {
        (self.off, self.why) = (true, why);
        self
    }

    pub fn count(mut self, n: usize) -> Self {
        self.count = n as u32;
        self
    }

    pub fn careful(mut self) -> Self {
        self.care = true;
        self
    }

    pub fn main(mut self, main: bool) -> Self {
        self.main = main;
        self
    }

    pub fn tick(mut self, on: bool) -> Self {
        self.mark = if on { Mark::Tick } else { Mark::None };
        self
    }

    pub fn dot(mut self, on: bool) -> Self {
        self.mark = if on { Mark::Dot } else { Mark::None };
        self
    }

    pub fn behind(mut self, lines: Vec<Line>) -> Self {
        self.sub = Some(lines);
        self
    }

    pub fn is_separator(&self) -> bool {
        self.id == 0
    }
}

/// Takes away separators at either end and one after another, in the lines
/// and everything behind them.
pub fn tidy(lines: &mut Vec<Line>) {
    let mut kept: Vec<Line> = Vec::with_capacity(lines.len());
    for mut line in lines.drain(..) {
        if line.is_separator() && kept.last().is_none_or(Line::is_separator) {
            continue;
        }
        if let Some(sub) = line.sub.as_mut() {
            tidy(sub);
        }
        kept.push(line);
    }
    while kept.last().is_some_and(Line::is_separator) {
        kept.pop();
    }
    *lines = kept;
}

/// What a key, a click or a notch came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Did {
    Nothing,
    Moved,
    /// The lines behind one opened, or closed.
    Opened,
    Shut,
    /// This one was chosen.
    Chose(u32),
    /// Back from the first card: the menu goes.
    Leave,
}

/// A typed run of letters ends when none has come for this long.
const TYPING: Duration = Duration::from_millis(900);

/// The lines, which cards are open, and what's highlighted on each.
#[derive(Clone, Debug, Default)]
pub(crate) struct Model {
    root: Vec<Line>,
    /// The highlight on each open card, the first card first.
    at: Vec<Option<usize>>,
    typed: String,
    typed_at: Option<Instant>,
}

impl Model {
    pub(crate) fn new(mut root: Vec<Line>) -> Self {
        tidy(&mut root);
        Self { root, at: vec![None], typed: String::new(), typed_at: None }
    }

    /// How many cards are open.
    pub(crate) fn depth(&self) -> usize {
        self.at.len()
    }

    pub(crate) fn highlight(&self, card: usize) -> Option<usize> {
        self.at.get(card).copied().flatten()
    }

    /// The lines on a card.
    pub(crate) fn lines(&self, card: usize) -> &[Line] {
        let mut lines: &[Line] = &self.root;
        for at in self.at.iter().take(card) {
            match at.and_then(|i| lines.get(i)).and_then(|l| l.sub.as_deref()) {
                Some(sub) => lines = sub,
                None => return &[],
            }
        }
        lines
    }

    /// Where the highlight is: the line's place on each card down to it.
    pub(crate) fn path(&self) -> Vec<usize> {
        let mut path: Vec<usize> = Vec::new();
        for at in &self.at {
            match at {
                Some(i) => path.push(*i),
                None => break,
            }
        }
        path
    }

    fn last(&self) -> usize {
        self.at.len() - 1
    }

    /// The highlight goes to the next line down or up, round the ends.
    /// `all`: greyed lines too, as the arrow keys do so Narrator can say them;
    /// the dial passes them by.
    pub(crate) fn step(&mut self, down: bool, all: bool) -> Did {
        let card = self.last();
        let lines = self.lines(card);
        let n = lines.len();
        let from = match (self.at[card], down) {
            (Some(i), _) => i,
            (None, true) => n.wrapping_sub(1),
            (None, false) => 0,
        };
        let next = (1..=n).map(|k| if down { (from.wrapping_add(k)) % n } else { (from + n - k % n) % n }).find(|&i| !lines[i].is_separator() && (all || !lines[i].off));
        self.put(card, next)
    }

    /// The first or the last line.
    pub(crate) fn end(&mut self, last: bool) -> Did {
        let card = self.last();
        let lines = self.lines(card);
        let found = if last { lines.iter().rposition(|l| !l.is_separator()) } else { lines.iter().position(|l| !l.is_separator()) };
        self.put(card, found)
    }

    fn put(&mut self, card: usize, to: Option<usize>) -> Did {
        if to.is_none() || self.at[card] == to {
            return Did::Nothing;
        }
        self.at.truncate(card + 1);
        self.at[card] = to;
        Did::Moved
    }

    /// The pointer is on a line of a card: it takes the highlight. The lines
    /// behind it stay open, those behind another close.
    pub(crate) fn point(&mut self, card: usize, line: usize) -> Did {
        if card >= self.at.len() || self.lines(card).get(line).is_none_or(Line::is_separator) {
            return Did::Nothing;
        }
        if self.at[card] == Some(line) {
            // Back on the line whose card is open: the highlight there goes.
            if card + 1 < self.at.len() && self.at[card + 1].is_some() {
                self.at.truncate(card + 2);
                self.at[card + 1] = None;
                return Did::Moved;
            }
            return Did::Nothing;
        }
        let shut = card + 1 < self.at.len();
        self.put(card, Some(line));
        if shut { Did::Shut } else { Did::Moved }
    }

    /// The pointer is on nothing: the highlight on the last card goes.
    pub(crate) fn unpoint(&mut self) -> Did {
        let card = self.last();
        if self.at[card].take().is_some() { Did::Moved } else { Did::Nothing }
    }

    /// Opens what's behind the highlighted line; `first` puts the highlight on
    /// the first line there (the keys and the dial, not the pointer).
    pub(crate) fn open(&mut self, card: usize, first: bool) -> Did {
        let Some(line) = self.highlight(card).and_then(|i| self.lines(card).get(i)) else { return Did::Nothing };
        let Some(sub) = line.sub.as_ref().filter(|_| !line.off) else { return Did::Nothing };
        let at = if first { sub.iter().position(|l| !l.is_separator() && !l.off).or_else(|| sub.iter().position(|l| !l.is_separator())) } else { None };
        if card + 1 < self.at.len() {
            // Open already, by the pointer: the keys go in.
            if self.at[card + 1].is_some() || at.is_none() {
                return Did::Nothing;
            }
            self.at[card + 1] = at;
            return Did::Moved;
        }
        self.at.push(at);
        Did::Opened
    }

    /// Closes the last card open, or the menu from the first.
    pub(crate) fn back(&mut self) -> Did {
        if self.at.len() > 1 {
            self.at.pop();
            Did::Shut
        } else {
            Did::Leave
        }
    }

    /// Chooses the highlighted line: opens what's behind it, or runs it.
    pub(crate) fn choose(&mut self) -> Did {
        let card = self.last();
        match self.highlight(card).and_then(|i| self.lines(card).get(i)) {
            Some(l) if l.off || l.is_separator() => Did::Nothing,
            Some(l) if l.sub.is_some() => self.open(card, true),
            Some(l) => Did::Chose(l.id),
            None => Did::Nothing,
        }
    }

    /// A letter typed: the highlight jumps to the next line that starts with
    /// what's been typed. The same letter again goes on to the next one. It
    /// never runs anything: a stray letter mustn't.
    pub(crate) fn typed(&mut self, c: char, now: Instant) -> Did {
        if c.is_control() {
            return Did::Nothing;
        }
        if self.typed_at.is_none_or(|at| now.saturating_duration_since(at) > TYPING) {
            self.typed.clear();
        }
        self.typed_at = Some(now);
        let c: String = c.to_lowercase().collect();
        let again = !self.typed.is_empty() && self.typed.chars().all(|t| t.to_string() == c);
        if !again {
            self.typed.push_str(&c);
        }
        let want = self.typed.clone();
        let card = self.last();
        let lines = self.lines(card);
        let n = lines.len();
        let here = self.at[card];
        // A longer word keeps the line it's on if that still fits.
        let start = match here {
            Some(i) if want.chars().count() > 1 && !again => i,
            Some(i) => i + 1,
            None => 0,
        };
        let found = (0..n).map(|k| (start + k) % n).find(|&i| !lines[i].is_separator() && lines[i].label.to_lowercase().starts_with(&want));
        self.put(card, found)
    }

    /// Whether a space belongs to what's being typed ("open with").
    pub(crate) fn typing(&self, now: Instant) -> bool {
        !self.typed.is_empty() && self.typed_at.is_some_and(|at| now.saturating_duration_since(at) <= TYPING)
    }

    /// Lines changed under the highlight: one that's on nothing any more goes,
    /// and so does a list that turned out not to be there.
    fn settle(&mut self) {
        if let Some(card) = (1..self.at.len()).find(|&card| self.highlight(card - 1).and_then(|i| self.lines(card - 1).get(i)).is_none_or(|l| l.sub.is_none())) {
            self.at.truncate(card);
        }
        if let Some(card) = (1..self.at.len()).find(|&card| self.at[card].is_some_and(|i| i >= self.lines(card).len())) {
            self.at.truncate(card + 1);
            self.at[card] = None;
        }
    }

    /// More is known of a line: the new one takes its place, with the picture
    /// it had if it brings none.
    pub(crate) fn put_line(&mut self, mut line: Line) {
        if let Some(sub) = &mut line.sub {
            tidy(sub);
        }
        each(&mut self.root, line.id, &mut |l| {
            let icon = l.icon.take();
            *l = line.clone();
            l.icon = l.icon.take().or(icon);
        });
        self.settle();
    }

    pub(crate) fn set_icon(&mut self, line: u32, art: Arc<Art>) -> bool {
        each(&mut self.root, line, &mut |l| l.icon = Some(Icon::Art(art.clone())))
    }
}

/// Every line with this number: the same one may be on two lists. False if
/// there's none.
fn each(lines: &mut [Line], id: u32, f: &mut impl FnMut(&mut Line)) -> bool {
    let mut any = false;
    for l in lines.iter_mut().filter(|_| id != 0) {
        if l.id == id {
            f(l);
            any = true;
        } else if let Some(sub) = &mut l.sub {
            any |= each(sub, id, f);
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Model {
        Model::new(vec![
            Line::separator(),
            Line::new(1, "&Open\tEnter"),
            Line::new(2, "Open &with").behind(vec![Line::new(21, "Paint"), Line::new(22, "Notepad").off(true), Line::separator(), Line::new(23, "Pick an app")]),
            Line::separator(),
            Line::separator(),
            Line::new(3, "Cut").off(true),
            Line::new(4, "Copy"),
            Line::new(5, "Salt && Pepper"),
            Line::separator(),
        ])
    }

    #[test]
    fn a_text_is_split_into_words_and_keys() {
        assert_eq!(split("&Close\tAlt+F4"), ("Close".into(), "Alt+F4".into()));
        assert_eq!(split("Salt && &Pepper"), ("Salt & Pepper".into(), String::new()));
        assert_eq!(split("Open wit&h"), ("Open with".into(), String::new()));
        assert_eq!(split("trailing &"), ("trailing".into(), String::new()));
        assert_eq!(split(""), (String::new(), String::new()));
    }

    #[test]
    fn separators_at_the_ends_and_in_a_row_go() {
        let m = sample();
        let ids: Vec<u32> = m.lines(0).iter().map(|l| l.id).collect();
        assert_eq!(ids, [1, 2, 0, 3, 4, 5]);
        assert_eq!(Model::new(vec![Line::separator()]).lines(0).len(), 0);
    }

    #[test]
    fn arrows_pass_separators_and_go_round_and_the_dial_passes_greyed_lines_too() {
        let mut m = sample();
        assert_eq!(m.highlight(0), None, "nothing is chosen beforehand");
        assert_eq!(m.choose(), Did::Nothing);
        m.step(true, true);
        assert_eq!(m.highlight(0), Some(0));
        m.step(true, true);
        m.step(true, true);
        assert_eq!(m.highlight(0), Some(3), "past the separator, onto the greyed line");
        assert_eq!(m.choose(), Did::Nothing, "a greyed line can't be chosen");
        m.step(false, true);
        assert_eq!(m.highlight(0), Some(1));
        m.step(true, false);
        assert_eq!(m.highlight(0), Some(4), "the dial goes on past it");
        m.end(true);
        assert_eq!(m.highlight(0), Some(5));
        m.step(true, true);
        assert_eq!(m.highlight(0), Some(0));
        m.step(false, true);
        assert_eq!(m.highlight(0), Some(5));
        // Up first of all goes to the last line.
        let mut m = sample();
        m.step(false, true);
        assert_eq!(m.highlight(0), Some(5));
        // Nothing to go to.
        let mut none = Model::new(Vec::new());
        assert_eq!(none.step(true, true), Did::Nothing);
        assert_eq!(none.step(false, false), Did::Nothing);
        assert_eq!(none.typed('a', Instant::now()), Did::Nothing);
    }

    #[test]
    fn what_is_behind_a_line_opens_and_back_closes_it_first() {
        let mut m = sample();
        m.point(0, 1);
        assert_eq!(m.choose(), Did::Opened);
        assert_eq!((m.depth(), m.highlight(1)), (2, Some(0)));
        assert_eq!(m.path(), [1, 0]);
        assert_eq!(m.choose(), Did::Chose(21));
        m.step(true, false);
        assert_eq!(m.choose(), Did::Chose(23));
        assert_eq!(m.back(), Did::Shut);
        assert_eq!((m.depth(), m.highlight(0)), (1, Some(1)));
        assert_eq!(m.back(), Did::Leave);
    }

    #[test]
    fn the_pointer_opens_without_choosing_and_moving_off_closes() {
        let mut m = sample();
        assert_eq!(m.point(0, 1), Did::Moved);
        assert_eq!(m.open(0, false), Did::Opened);
        assert_eq!(m.highlight(1), None);
        assert_eq!(m.point(1, 3), Did::Moved);
        assert_eq!(m.point(1, 2), Did::Nothing, "a separator takes no highlight");
        assert_eq!(m.point(0, 1), Did::Moved, "back on its line: the card stays, its highlight goes");
        assert_eq!((m.depth(), m.highlight(1)), (2, None));
        assert_eq!(m.open(0, true), Did::Moved, "the right arrow goes in");
        assert_eq!(m.highlight(1), Some(0));
        assert_eq!(m.point(0, 4), Did::Shut);
        assert_eq!(m.depth(), 1);
        assert_eq!(m.open(0, true), Did::Nothing, "nothing behind it");
    }

    #[test]
    fn typing_jumps_and_never_chooses() {
        let mut m = sample();
        let t = Instant::now();
        assert_eq!(m.typed('o', t), Did::Moved);
        assert_eq!(m.highlight(0), Some(0));
        assert_eq!(m.typed('o', t + Duration::from_millis(50)), Did::Moved);
        assert_eq!(m.highlight(0), Some(1), "the same letter goes on");
        assert_eq!(m.typed('o', t + Duration::from_millis(90)), Did::Moved);
        assert_eq!(m.highlight(0), Some(0));
        let t = t + Duration::from_secs(5);
        m.typed('c', t);
        assert_eq!(m.highlight(0), Some(3));
        m.typed('o', t + Duration::from_millis(50));
        assert_eq!(m.highlight(0), Some(4), "cut no longer fits, copy does");
        assert!(m.typing(t + Duration::from_millis(100)) && !m.typing(t + Duration::from_secs(3)));
        assert_eq!(m.typed('z', t + Duration::from_secs(5)), Did::Nothing);
        assert_eq!(m.typed('\u{8}', t + Duration::from_secs(9)), Did::Nothing);
    }

    #[test]
    fn lines_and_icons_that_come_late_find_their_place() {
        let mut m = Model::new(vec![Line::new(1, "Send to").behind(Vec::new()), Line::new(2, "Last")]);
        m.point(0, 0);
        assert_eq!(m.open(0, true), Did::Opened);
        assert!(m.lines(1).is_empty() && m.highlight(1).is_none());
        let to = |lines| Line::new(1, "Send to").behind(lines);
        m.put_line(to(vec![Line::separator(), Line::new(11, "Desktop"), Line::new(12, "Mail")]));
        assert_eq!(m.lines(1).len(), 2);
        m.step(true, false);
        assert_eq!(m.choose(), Did::Chose(11));
        let art = Arc::new(Art { pixels: vec![0; 4], width: 1, height: 1 });
        assert!(m.set_icon(12, art.clone()));
        assert!(!m.set_icon(99, art.clone()) && !m.set_icon(0, art));
        // Filled again with fewer lines: the highlight doesn't hang past the end.
        m.step(true, false);
        m.put_line(to(vec![Line::new(13, "Only")]));
        assert_eq!((m.depth(), m.highlight(1)), (2, None));
        m.put_line(Line::new(77, "Nowhere"));
        // There was nothing to list after all: it closes.
        m.put_line(Line::new(1, "Send to").not_now("Nowhere to"));
        assert_eq!((m.depth(), m.highlight(0)), (1, Some(0)));
    }

    #[test]
    fn a_line_on_two_lists_gets_its_picture_on_both() {
        let zip = || Line::new(9, "Zip");
        let mut m = Model::new(vec![Line::new(1, "Apps").behind(vec![zip()]), Line::new(2, "More").behind(vec![zip()])]);
        assert!(m.set_icon(9, Arc::new(Art { pixels: vec![0; 4], width: 1, height: 1 })));
        assert!((0..2).all(|i| m.lines(0)[i].sub.as_ref().unwrap()[0].icon.is_some()));
        // And an option keeps its own through a change that brings none.
        m.set_icon(1, Arc::new(Art { pixels: vec![0; 4], width: 1, height: 1 }));
        m.put_line(Line::new(1, "Apps").count(3));
        assert!(m.lines(0)[0].icon.is_some() && m.lines(0)[0].count == 3);
    }

    #[test]
    fn a_line_printed_never_says_what_it_says() {
        let line = Line::new(7, "Holiday photos").behind(vec![Line::new(8, "Secret")]);
        assert_eq!(format!("{line:?}"), "Line(7, 1 behind)");
        assert!(!format!("{:?}", Model::new(vec![line])).contains("Holiday"));
    }
}
