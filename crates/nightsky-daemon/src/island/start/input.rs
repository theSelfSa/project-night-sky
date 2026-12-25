//! Driving Start: what a key, the pointer or the dial does to the search line
//! and the highlight. There is no window and no drawing here, so every rule is
//! a plain table to test.
//!
//! The sheet has three groups, left to right: NOW, the centre (the line and
//! what it finds) and AROUND. The highlight is always in one of them; the
//! centre is where it starts, and typing brings it back there, onto the top hit.
//!
//! Keys come as Windows sends them: a character for what's typed (Backspace,
//! Ctrl+Backspace and Esc among them), and a key press for the rest. A press
//! of a key that also makes a character is left to the character, so nothing
//! happens twice.

use super::super::nav::Nav;
use super::super::windows::StartKey;
use super::place::Rect;

/// One of the sheet's three groups.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) enum Group {
    Now,
    #[default]
    Centre,
    Around,
}

impl Group {
    /// Left to right.
    const ALL: [Group; 3] = [Group::Now, Group::Centre, Group::Around];

    fn index(self) -> usize {
        self as usize
    }
}

/// A row: which group, and how far down it.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) struct Spot {
    pub group: Group,
    pub at: usize,
}

/// What the sheet holds, as far as the highlight needs to know.
pub(crate) trait Rows {
    /// How many rows `group` has.
    fn count(&self, group: Group) -> usize;
    /// How many of them show at once; the rest scroll.
    fn shown(&self, group: Group) -> usize {
        self.count(group)
    }
    /// The row holds a value that Left and Right, the wheel or a locked turn
    /// change (a volume, a timer).
    fn is_value(&self, _spot: Spot) -> bool {
        false
    }
    /// The row is drawn, so the highlight can stand on it: the keys and the
    /// dial pass over a row there's no room for.
    fn drawn(&self, spot: Spot) -> bool {
        spot.at < self.count(spot.group)
    }
    /// The drawn rows of `group` in the order the dial steps through
    /// them: top to bottom as listed, unless the style lays them out in
    /// an order of its own.
    fn order(&self, group: Group) -> Vec<usize> {
        (0..self.count(group)).filter(|&at| self.drawn(Spot { group, at })).collect()
    }
}

/// The sheet's rows as they're drawn: each group counts what it holds, but only
/// the spots a style draws can be reached, and some of them hold a value the
/// dial turns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reach {
    pub counts: [usize; 3],
    pub drawn: Vec<Spot>,
    pub values: Vec<Spot>,
}

impl Rows for Reach {
    fn count(&self, group: Group) -> usize {
        self.counts[group.index()]
    }
    fn is_value(&self, spot: Spot) -> bool {
        self.values.contains(&spot)
    }
    fn drawn(&self, spot: Spot) -> bool {
        spot.at < self.count(spot.group) && self.drawn.contains(&spot)
    }
    /// As the style lays its spots out: the dial goes where the eye does, each
    /// spot once.
    fn order(&self, group: Group) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for s in self.drawn.iter().filter(|s| s.group == group && s.at < self.count(group)) {
            if !out.contains(&s.at) {
                out.push(s.at);
            }
        }
        out
    }
}

impl From<Counts> for Reach {
    /// Every row counted is drawn, and none holds a value.
    fn from(c: Counts) -> Self {
        let drawn = Group::ALL.into_iter().flat_map(|group| (0..c.0[group.index()]).map(move |at| Spot { group, at })).collect();
        Reach { counts: c.0, drawn, values: Vec::new() }
    }
}

/// Plain counts per group (NOW, centre, AROUND), with no values among them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts(pub [usize; 3]);

impl Rows for Counts {
    fn count(&self, group: Group) -> usize {
        self.0[group.index()]
    }
}

/// What the pointer is over, in the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Point {
    Row(Spot),
    /// The search line.
    Line,
    /// Somewhere else on the sheet.
    Sheet,
    /// Off the sheet: the margin round it in its window.
    Outside,
}

/// What a key, a click or a turn came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Did {
    Nothing,
    /// The line changed, and the highlight is back on the top hit.
    Typed,
    /// The highlight moved, or the rows scrolled, or a value was locked or let go.
    Moved,
    /// Change the value in that row, up (right) or down.
    Adjust(Spot, bool),
    /// A press let go of the value in that row: what it was set to stands
    /// (a focus length starts).
    Let(Spot),
    /// Run that row, as administrator with `admin`.
    Run(Spot, bool),
    /// Open that row's menu (run as admin, open its folder, pin).
    Menu(Spot),
    Close,
}

/// How far PageUp and PageDown move when a group shows everything it has.
const PAGE: usize = 5;
/// Rows the wheel scrolls a notch.
const WHEEL_ROWS: usize = 3;
/// One notch of a mouse wheel.
const NOTCH: i32 = 120;

/// Virtual-key codes for the keys Start listens to.
pub(crate) mod vk {
    pub const TAB: u16 = 0x09;
    pub const RETURN: u16 = 0x0D;
    pub const PRIOR: u16 = 0x21;
    pub const NEXT: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const APPS: u16 = 0x5D;
    pub const F10: u16 = 0x79;
}

/// The search line and the highlight.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Input {
    pub line: String,
    pub spot: Spot,
    /// The dial pressed on a value: turning changes it until it's pressed again.
    pub locked: bool,
    /// The first row showing in each group.
    pub scroll: [usize; 3],
}

impl Input {
    /// A key that reached Start's window.
    pub(crate) fn key(&mut self, key: StartKey, rows: &dyn Rows) -> Did {
        match key {
            StartKey::Char('\u{1b}') => self.back(),
            StartKey::Char('\u{8}') => self.edit(|line| {
                line.pop();
            }),
            // Ctrl+Backspace: the word before, and the spaces after it.
            StartKey::Char('\u{7f}') => self.edit(|line| {
                let kept = line.trim_end().trim_end_matches(|c: char| !c.is_whitespace()).len();
                line.truncate(kept);
            }),
            StartKey::Char(c) if !c.is_control() => self.edit(|line| line.push(c)),
            StartKey::Char(_) => Did::Nothing,
            StartKey::Down { vk, ctrl, shift } => self.press(vk, ctrl, shift, rows),
            // Alt and a key (a pin) is Start's own, before the input model.
            StartKey::Alt(_) | StartKey::Pointer { .. } | StartKey::Press { .. } | StartKey::Wheel { .. } => Did::Nothing,
        }
    }

    fn press(&mut self, vk: u16, ctrl: bool, shift: bool, rows: &dyn Rows) -> Did {
        let page = rows.shown(self.spot.group).clamp(1, PAGE) as isize;
        match vk {
            vk::UP => self.step(-1, rows),
            vk::DOWN => self.step(1, rows),
            vk::PRIOR => self.step(-page, rows),
            vk::NEXT => self.step(page, rows),
            vk::HOME => self.step(isize::MIN / 2, rows),
            vk::END => self.step(isize::MAX / 2, rows),
            vk::LEFT | vk::RIGHT if ctrl => self.group(vk == vk::RIGHT, rows),
            vk::LEFT | vk::RIGHT if self.locked || rows.is_value(self.spot) => Did::Adjust(self.spot, vk == vk::RIGHT),
            vk::TAB => self.group(!shift, rows),
            vk::RETURN => self.run(ctrl && shift, rows),
            vk::APPS => self.menu(rows),
            vk::F10 if shift => self.menu(rows),
            _ => Did::Nothing,
        }
    }

    /// The dial, while it drives Start.
    pub(crate) fn nav(&mut self, nav: Nav, rows: &dyn Rows) -> Did {
        match nav {
            Nav::Turn(right) if self.locked => Did::Adjust(self.spot, right),
            Nav::Turn(right) => self.step(if right { 1 } else { -1 }, rows),
            // A press locks onto a value, and the next lets it go.
            Nav::Click if rows.is_value(self.spot) && rows.drawn(self.spot) => {
                self.locked = !self.locked;
                if self.locked { Did::Moved } else { Did::Let(self.spot) }
            }
            Nav::Click => self.run(false, rows),
            Nav::Menu => self.menu(rows),
            Nav::Back => self.back(),
            Nav::Panel(right) => self.group(right, rows),
            Nav::Enter(_) | Nav::Leave | Nav::MenuUp | Nav::Button(_) => Did::Nothing,
        }
    }

    /// The pointer moved over `point`: a row it's on is highlighted.
    pub(crate) fn hover(&mut self, point: Point, rows: &dyn Rows) -> Did {
        match point {
            Point::Row(spot) if spot != self.spot && rows.drawn(spot) => {
                self.spot = spot;
                self.locked = false;
                Did::Moved
            }
            _ => Did::Nothing,
        }
    }

    /// A click on `point`, with the right button or not.
    pub(crate) fn click(&mut self, point: Point, right: bool, rows: &dyn Rows) -> Did {
        match point {
            Point::Row(spot) if rows.drawn(spot) => {
                self.spot = spot;
                self.locked = false;
                match (right, rows.is_value(spot)) {
                    (true, _) => Did::Menu(spot),
                    // A value is changed with the wheel or the keys, not run.
                    (false, true) => Did::Moved,
                    (false, false) => Did::Run(spot, false),
                }
            }
            Point::Outside => Did::Close,
            _ => Did::Nothing,
        }
    }

    /// The wheel turned `delta` (120 a notch, away from you above 0) over
    /// `point`: a value under it changes, else the rows under it scroll.
    pub(crate) fn wheel(&mut self, point: Point, delta: i32, rows: &dyn Rows) -> Did {
        if delta == 0 {
            return Did::Nothing;
        }
        let group = match point {
            Point::Row(spot) if rows.is_value(spot) => return Did::Adjust(spot, delta > 0),
            Point::Row(spot) => spot.group,
            Point::Line | Point::Sheet => Group::Centre,
            Point::Outside => return Did::Nothing,
        };
        let notches = (delta.abs() / NOTCH).max(1) as usize;
        let i = group.index();
        let most = rows.count(group).saturating_sub(rows.shown(group));
        let was = self.scroll[i];
        self.scroll[i] = if delta > 0 { was.saturating_sub(notches * WHEEL_ROWS) } else { (was + notches * WHEEL_ROWS).min(most) };
        if self.scroll[i] == was { Did::Nothing } else { Did::Moved }
    }

    /// What's on the sheet changed (results came, a section went): the
    /// highlight stays on it, and in a group that still has rows.
    pub(crate) fn fit(&mut self, rows: &dyn Rows) {
        if self.spot.group != Group::Centre && first_drawn(rows, self.spot.group).is_none() {
            self.spot = Spot::default();
            self.locked = false;
        }
        let count = rows.count(self.spot.group);
        self.spot.at = self.spot.at.min(count.saturating_sub(1));
        // On a row that isn't drawn: the nearest one that is, before it first.
        if !rows.drawn(self.spot) {
            let group = self.spot.group;
            let back = (0..self.spot.at).rev().find(|&at| rows.drawn(Spot { group, at }));
            let on = (self.spot.at..count).find(|&at| rows.drawn(Spot { group, at }));
            if let Some(at) = back.or(on) {
                self.spot.at = at;
            }
        }
        self.locked &= rows.is_value(self.spot);
        for group in Group::ALL {
            let most = rows.count(group).saturating_sub(rows.shown(group));
            self.scroll[group.index()] = self.scroll[group.index()].min(most);
        }
        self.in_sight(rows);
    }

    /// Esc, or the dial's Back: a locked value is let go, then the line is
    /// cleared, then Start closes.
    fn back(&mut self) -> Did {
        if self.locked {
            self.locked = false;
            Did::Moved
        } else if self.line.is_empty() {
            Did::Close
        } else {
            self.edit(String::clear)
        }
    }

    /// The line becomes `line`.
    pub(crate) fn set(&mut self, line: String) -> Did {
        self.edit(|l| *l = line)
    }

    /// The line changes, and the highlight goes back to the top hit.
    fn edit(&mut self, change: impl FnOnce(&mut String)) -> Did {
        let was = self.line.clone();
        change(&mut self.line);
        if self.line == was {
            return Did::Nothing;
        }
        self.spot = Spot::default();
        self.locked = false;
        self.scroll[Group::Centre.index()] = 0;
        Did::Typed
    }

    /// Moves the highlight `by` rows in its group, stopping at the ends: going
    /// past the last row never jumps to another group, so it can't lose its place.
    fn step(&mut self, by: isize, rows: &dyn Rows) -> Did {
        let group = self.spot.group;
        // The drawn rows: a step goes to the next of those, in the order
        // they're laid out.
        let drawn = rows.order(group);
        if drawn.is_empty() {
            return Did::Nothing;
        }
        let cur = self.spot.at;
        // From where it stands; from between two drawn rows, as if on the one behind.
        let target = match drawn.iter().position(|&at| at == cur) {
            Some(i) => (i as isize).saturating_add(by),
            None if by > 0 => drawn.iter().rposition(|&at| at < cur).map_or(-1, |i| i as isize).saturating_add(by),
            None => drawn.iter().position(|&at| at > cur).map_or(drawn.len() as isize, |i| i as isize).saturating_add(by),
        };
        let to = drawn[target.clamp(0, drawn.len() as isize - 1) as usize];
        if to == self.spot.at {
            return Did::Nothing;
        }
        self.spot.at = to;
        self.locked = false;
        self.in_sight(rows);
        Did::Moved
    }

    /// The next group with rows to the right (or left), round the ends, onto
    /// its first row. The centre always counts: it has the line.
    fn group(&mut self, right: bool, rows: &dyn Rows) -> Did {
        let from = self.spot.group.index();
        let next = (1..3).map(|k| Group::ALL[if right { (from + k) % 3 } else { (from + 3 - k) % 3 }]).find(|&g| g == Group::Centre || first_drawn(rows, g).is_some());
        match next {
            Some(group) => {
                self.spot = Spot { group, at: first_drawn(rows, group).unwrap_or(0) };
                self.locked = false;
                self.scroll[group.index()] = 0;
                Did::Moved
            }
            None => Did::Nothing,
        }
    }

    fn run(&mut self, admin: bool, rows: &dyn Rows) -> Did {
        if rows.drawn(self.spot) { Did::Run(self.spot, admin) } else { Did::Nothing }
    }

    fn menu(&mut self, rows: &dyn Rows) -> Did {
        if rows.drawn(self.spot) { Did::Menu(self.spot) } else { Did::Nothing }
    }

    /// A value locked on is let go: a pause of the dial's, or what it was on
    /// going.
    pub(crate) fn let_go(&mut self) -> bool {
        std::mem::replace(&mut self.locked, false)
    }

    /// Scrolls the highlight's group so the highlight shows.
    fn in_sight(&mut self, rows: &dyn Rows) {
        let i = self.spot.group.index();
        let shown = rows.shown(self.spot.group).max(1);
        if self.spot.at < self.scroll[i] {
            self.scroll[i] = self.spot.at;
        } else if self.spot.at >= self.scroll[i] + shown {
            self.scroll[i] = self.spot.at + 1 - shown;
        }
    }
}

/// The first drawn row of `group`.
fn first_drawn(rows: &dyn Rows, group: Group) -> Option<usize> {
    rows.order(group).first().copied()
}

/// What's under (`x`, `y`), in the sheet's own DIPs: a row first, then the
/// line, then the sheet, else outside it.
pub(crate) fn hit(sheet: (f32, f32), line: Rect, rows: &[(Spot, Rect)], x: f32, y: f32) -> Point {
    let inside = |r: &Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
    if let Some((spot, _)) = rows.iter().find(|(_, r)| inside(r)) {
        return Point::Row(*spot);
    }
    if inside(&line) {
        return Point::Line;
    }
    if inside(&Rect::new(0.0, 0.0, sheet.0, sheet.1)) { Point::Sheet } else { Point::Outside }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn down(vk: u16) -> StartKey {
        StartKey::Down { vk, ctrl: false, shift: false }
    }
    const fn ctrl(vk: u16) -> StartKey {
        StartKey::Down { vk, ctrl: true, shift: false }
    }
    const fn shift(vk: u16) -> StartKey {
        StartKey::Down { vk, ctrl: false, shift: true }
    }

    const fn at(group: Group, at: usize) -> Spot {
        Spot { group, at }
    }

    /// Rows with values: the volume, second in AROUND.
    struct WithValue(Counts);

    impl Rows for WithValue {
        fn count(&self, group: Group) -> usize {
            self.0.count(group)
        }
        fn shown(&self, group: Group) -> usize {
            self.0.count(group).min(4)
        }
        fn is_value(&self, spot: Spot) -> bool {
            spot == at(Group::Around, 1)
        }
    }

    fn typed(text: &str) -> Input {
        Input { line: text.into(), ..Input::default() }
    }

    /// Each key from a known state, and what it comes to.
    #[test]
    fn every_key_does_what_the_table_says() {
        let rows = Counts([3, 12, 4]);
        let on = |spot: Spot| Input { line: "ter".into(), spot, ..Input::default() };
        let centre = |n| at(Group::Centre, n);
        #[rustfmt::skip]
        let table: Vec<(&str, Input, StartKey, Did, &str, Spot)> = vec![
            ("typing fills the line", typed("te"), StartKey::Char('r'), Did::Typed, "ter", centre(0)),
            ("typing brings the highlight back to the top hit", on(at(Group::Around, 2)), StartKey::Char('m'), Did::Typed, "term", centre(0)),
            ("an IME's text is characters too", typed(""), StartKey::Char('日'), Did::Typed, "日", centre(0)),
            ("Backspace takes a letter", typed("ter"), StartKey::Char('\u{8}'), Did::Typed, "te", centre(0)),
            ("Backspace on nothing is nothing", typed(""), StartKey::Char('\u{8}'), Did::Nothing, "", centre(0)),
            ("Ctrl+Backspace takes a word", typed("open term"), StartKey::Char('\u{7f}'), Did::Typed, "open ", centre(0)),
            ("Ctrl+Backspace takes the word before the spaces", typed("open term  "), StartKey::Char('\u{7f}'), Did::Typed, "open ", centre(0)),
            ("Down moves", on(centre(0)), down(vk::DOWN), Did::Moved, "ter", centre(1)),
            ("Up moves", on(centre(2)), down(vk::UP), Did::Moved, "ter", centre(1)),
            ("Up stops at the top", on(centre(0)), down(vk::UP), Did::Nothing, "ter", centre(0)),
            ("Down stops at the end, in its group", on(at(Group::Now, 2)), down(vk::DOWN), Did::Nothing, "ter", at(Group::Now, 2)),
            ("PageDown moves further", on(centre(0)), down(vk::NEXT), Did::Moved, "ter", centre(5)),
            ("PageUp moves further", on(centre(7)), down(vk::PRIOR), Did::Moved, "ter", centre(2)),
            ("PageDown stops at the end", on(centre(9)), down(vk::NEXT), Did::Moved, "ter", centre(11)),
            ("Home goes to the first", on(centre(7)), down(vk::HOME), Did::Moved, "ter", centre(0)),
            ("End goes to the last", on(centre(1)), down(vk::END), Did::Moved, "ter", centre(11)),
            ("Left and Right do nothing off a value", on(centre(1)), down(vk::RIGHT), Did::Nothing, "ter", centre(1)),
            ("Tab changes group", on(centre(4)), down(vk::TAB), Did::Moved, "ter", at(Group::Around, 0)),
            ("Tab goes round", on(at(Group::Around, 1)), down(vk::TAB), Did::Moved, "ter", at(Group::Now, 0)),
            ("Shift+Tab goes back", on(centre(4)), shift(vk::TAB), Did::Moved, "ter", at(Group::Now, 0)),
            ("Ctrl+Right changes group too", on(centre(0)), ctrl(vk::RIGHT), Did::Moved, "ter", at(Group::Around, 0)),
            ("Ctrl+Left changes group too", on(centre(0)), ctrl(vk::LEFT), Did::Moved, "ter", at(Group::Now, 0)),
            ("Enter runs", on(centre(3)), down(vk::RETURN), Did::Run(centre(3), false), "ter", centre(3)),
            ("Ctrl+Shift+Enter runs as admin", on(centre(3)), StartKey::Down { vk: vk::RETURN, ctrl: true, shift: true }, Did::Run(centre(3), true), "ter", centre(3)),
            ("Ctrl+Enter alone is a plain run", on(centre(3)), ctrl(vk::RETURN), Did::Run(centre(3), false), "ter", centre(3)),
            ("the Menu key opens the menu", on(at(Group::Now, 1)), down(vk::APPS), Did::Menu(at(Group::Now, 1)), "ter", at(Group::Now, 1)),
            ("Shift+F10 opens the menu", on(centre(2)), shift(vk::F10), Did::Menu(centre(2)), "ter", centre(2)),
            ("F10 alone is nothing", on(centre(2)), down(vk::F10), Did::Nothing, "ter", centre(2)),
            ("Esc clears what's typed", on(centre(2)), StartKey::Char('\u{1b}'), Did::Typed, "", centre(0)),
            ("Esc with nothing typed closes", typed(""), StartKey::Char('\u{1b}'), Did::Close, "", centre(0)),
            // The presses that also make a character are the character's.
            ("Enter's character is not typed", typed("a"), StartKey::Char('\r'), Did::Nothing, "a", centre(0)),
            ("Tab's character is not typed", typed("a"), StartKey::Char('\t'), Did::Nothing, "a", centre(0)),
            ("Ctrl+A's character is not typed", typed("a"), StartKey::Char('\u{1}'), Did::Nothing, "a", centre(0)),
            ("Backspace's press is left to its character", typed("ab"), down(0x08), Did::Nothing, "ab", centre(0)),
            ("Esc's press is left to its character", typed("ab"), down(0x1B), Did::Nothing, "ab", centre(0)),
            ("a letter's press is left to its character", typed("ab"), down(0x41), Did::Nothing, "ab", centre(0)),
        ];
        for (what, mut input, key, did, line, spot) in table {
            assert_eq!(input.key(key, &rows), did, "{what}");
            assert_eq!((input.line.as_str(), input.spot), (line, spot), "{what}");
        }
    }

    #[test]
    fn esc_twice_closes() {
        let rows = Counts([2, 5, 2]);
        let mut input = typed("steam");
        assert_eq!(input.key(StartKey::Char('\u{1b}'), &rows), Did::Typed);
        assert_eq!(input.key(StartKey::Char('\u{1b}'), &rows), Did::Close);
    }

    #[test]
    fn left_and_right_change_a_value_inside_one() {
        let rows = WithValue(Counts([1, 6, 3]));
        let mut input = Input { spot: at(Group::Around, 1), ..Input::default() };
        assert_eq!(input.key(down(vk::RIGHT), &rows), Did::Adjust(at(Group::Around, 1), true));
        assert_eq!(input.key(down(vk::LEFT), &rows), Did::Adjust(at(Group::Around, 1), false));
        // Ctrl still changes group.
        assert_eq!(input.key(ctrl(vk::RIGHT), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Now, 0));
    }

    #[test]
    fn empty_sides_are_passed_over_and_the_centre_always_counts() {
        // A narrow sheet shows only the centre.
        let mut input = Input::default();
        assert_eq!(input.key(down(vk::TAB), &Counts([0, 4, 0])), Did::Nothing);
        assert_eq!(input.spot, at(Group::Centre, 0));
        // Nothing found yet, but NOW has rows: Tab goes there, and back to the line.
        let rows = Counts([2, 0, 0]);
        assert_eq!(input.key(down(vk::TAB), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Now, 0));
        assert_eq!(input.key(down(vk::TAB), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Centre, 0));
        // With nothing to run, Enter and the menu do nothing.
        assert_eq!(input.key(down(vk::RETURN), &rows), Did::Nothing);
        assert_eq!(input.key(down(vk::APPS), &rows), Did::Nothing);
    }

    #[test]
    fn the_dial_moves_runs_changes_group_and_goes_back() {
        let rows = WithValue(Counts([2, 8, 3]));
        let mut input = typed("vs");
        assert_eq!(input.nav(Nav::Turn(true), &rows), Did::Moved);
        assert_eq!(input.nav(Nav::Turn(true), &rows), Did::Moved);
        assert_eq!(input.nav(Nav::Turn(false), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Centre, 1));
        assert_eq!(input.nav(Nav::Click, &rows), Did::Run(at(Group::Centre, 1), false));
        assert_eq!(input.nav(Nav::Menu, &rows), Did::Menu(at(Group::Centre, 1)));
        // TopRight and TopLeft.
        assert_eq!(input.nav(Nav::Panel(true), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Around, 0));
        assert_eq!(input.nav(Nav::Panel(false), &rows), Did::Moved);
        assert_eq!(input.nav(Nav::Panel(false), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Now, 0));
        // Turning past the end of a group stays in it.
        input.nav(Nav::Turn(true), &rows);
        assert_eq!(input.nav(Nav::Turn(true), &rows), Did::Nothing);
        assert_eq!(input.spot, at(Group::Now, 1));
        // Back clears the line, then closes.
        assert_eq!(input.nav(Nav::Back, &rows), Did::Typed);
        assert_eq!((input.line.as_str(), input.spot), ("", at(Group::Centre, 0)));
        assert_eq!(input.nav(Nav::Back, &rows), Did::Close);
    }

    #[test]
    fn a_press_on_a_value_locks_on_and_turning_then_changes_it() {
        let rows = WithValue(Counts([0, 2, 3]));
        let volume = at(Group::Around, 1);
        let mut input = Input { spot: volume, ..Input::default() };
        assert_eq!(input.nav(Nav::Click, &rows), Did::Moved);
        assert!(input.locked);
        assert_eq!(input.nav(Nav::Turn(true), &rows), Did::Adjust(volume, true));
        assert_eq!(input.nav(Nav::Turn(false), &rows), Did::Adjust(volume, false));
        assert_eq!(input.spot, volume, "a locked turn never moves");
        // Back lets go first, and only then clears or closes.
        assert_eq!(input.nav(Nav::Back, &rows), Did::Moved);
        assert!(!input.locked);
        assert_eq!(input.nav(Nav::Turn(true), &rows), Did::Moved);
        // Locked again, a second press lets go, and says so.
        input.spot = volume;
        input.nav(Nav::Click, &rows);
        assert_eq!(input.nav(Nav::Click, &rows), Did::Let(volume));
        assert!(!input.locked);
        // And a pause lets go (the sheet keeps the time).
        input.nav(Nav::Click, &rows);
        assert!(input.let_go() && !input.locked && !input.let_go());
    }

    // The dial only reaches what is drawn: a turn passes over a row with no
    // room, Tab skips a group with none drawn, and nothing undrawn runs or
    // opens a menu.
    #[test]
    fn the_dial_passes_over_rows_that_arent_drawn() {
        let at_ = |g, n| at(g, n);
        let rows = Reach { counts: [5, 3, 2], drawn: vec![at_(Group::Now, 0), at_(Group::Now, 3), at_(Group::Centre, 0), at_(Group::Centre, 1)], values: Vec::new() };
        let mut input = Input { spot: at(Group::Now, 0), ..Input::default() };
        assert_eq!(input.nav(Nav::Turn(true), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Now, 3), "over 1 and 2");
        assert_eq!(input.nav(Nav::Turn(true), &rows), Did::Nothing, "4 isn't drawn: the end");
        assert_eq!(input.nav(Nav::Turn(false), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Now, 0));
        // AROUND has two, none drawn: Tab passes it by.
        input.spot = at(Group::Centre, 1);
        assert_eq!(input.nav(Nav::Panel(true), &rows), Did::Moved);
        assert_eq!(input.spot, at(Group::Now, 0), "round past AROUND");
        // Centre's third isn't drawn: End stops on the second.
        input.spot = at(Group::Centre, 0);
        input.key(down(vk::END), &rows);
        assert_eq!(input.spot, at(Group::Centre, 1));
        // Left on an undrawn row (what was there went): onto the nearest drawn.
        let mut lost = Input { spot: at(Group::Now, 2), ..Input::default() };
        lost.fit(&rows);
        assert_eq!(lost.spot, at(Group::Now, 0));
        let mut on = Input { spot: at(Group::Now, 4), ..Input::default() };
        assert_eq!(on.nav(Nav::Click, &rows), Did::Nothing, "an undrawn row never runs");
        assert_eq!(on.nav(Nav::Menu, &rows), Did::Nothing);
        assert_eq!(on.hover(Point::Row(at(Group::Now, 2)), &rows), Did::Nothing);
    }

    #[test]
    fn the_pointer_hovers_clicks_and_scrolls() {
        let rows = WithValue(Counts([2, 20, 3]));
        let mut input = Input::default();
        let row = Point::Row(at(Group::Centre, 3));
        assert_eq!(input.hover(row, &rows), Did::Moved, "hover selects");
        assert_eq!(input.hover(row, &rows), Did::Nothing, "once");
        assert_eq!(input.spot, at(Group::Centre, 3));
        assert_eq!(input.hover(Point::Row(at(Group::Centre, 40)), &rows), Did::Nothing, "no such row");
        assert_eq!(input.click(row, false, &rows), Did::Run(at(Group::Centre, 3), false), "a click runs");
        assert_eq!(input.click(Point::Row(at(Group::Now, 1)), true, &rows), Did::Menu(at(Group::Now, 1)), "a right-click opens the menu");
        assert_eq!(input.spot, at(Group::Now, 1));
        assert_eq!(input.click(Point::Line, false, &rows), Did::Nothing);
        assert_eq!(input.click(Point::Sheet, false, &rows), Did::Nothing);
        assert_eq!(input.click(Point::Outside, false, &rows), Did::Close, "a click outside closes");
        // The wheel scrolls the results, shown 4 at a time, and stops at the ends.
        assert_eq!(input.wheel(Point::Sheet, -NOTCH, &rows), Did::Moved);
        assert_eq!(input.scroll[1], 3);
        assert_eq!(input.wheel(Point::Line, -3 * NOTCH, &rows), Did::Moved);
        assert_eq!(input.scroll[1], 12);
        assert_eq!(input.wheel(Point::Sheet, -NOTCH, &rows), Did::Moved);
        assert_eq!(input.scroll[1], 15);
        assert_eq!(input.wheel(Point::Sheet, -NOTCH, &rows), Did::Moved);
        assert_eq!(input.scroll[1], 16, "the last four show");
        assert_eq!(input.wheel(Point::Sheet, -NOTCH, &rows), Did::Nothing);
        assert_eq!(input.wheel(Point::Sheet, 10 * NOTCH, &rows), Did::Moved);
        assert_eq!(input.scroll[1], 0);
        assert_eq!(input.wheel(Point::Outside, -NOTCH, &rows), Did::Nothing);
        // Over a value, the wheel changes it; a plain click doesn't run it.
        let volume = Point::Row(at(Group::Around, 1));
        assert_eq!(input.wheel(volume, NOTCH, &rows), Did::Adjust(at(Group::Around, 1), true));
        assert_eq!(input.click(volume, false, &rows), Did::Moved);
    }

    #[test]
    fn moving_with_keys_keeps_the_highlight_in_sight() {
        let rows = WithValue(Counts([0, 20, 0]));
        let mut input = Input::default();
        for _ in 0..6 {
            input.key(down(vk::DOWN), &rows);
        }
        assert_eq!((input.spot.at, input.scroll[1]), (6, 3));
        input.key(down(vk::HOME), &rows);
        assert_eq!((input.spot.at, input.scroll[1]), (0, 0));
        input.key(down(vk::END), &rows);
        assert_eq!((input.spot.at, input.scroll[1]), (19, 16));
        // Typing starts the results again from the top.
        input.key(StartKey::Char('a'), &rows);
        assert_eq!((input.spot.at, input.scroll[1]), (0, 0));
    }

    #[test]
    fn when_the_rows_change_the_highlight_stays_on_them() {
        let mut input = Input { spot: at(Group::Centre, 9), scroll: [0, 6, 0], ..Input::default() };
        input.fit(&Counts([0, 4, 0]));
        assert_eq!((input.spot, input.scroll[1]), (at(Group::Centre, 3), 0));
        // Its side went: back to the centre.
        let mut input = Input { spot: at(Group::Now, 1), ..Input::default() };
        input.fit(&Counts([0, 4, 2]));
        assert_eq!(input.spot, at(Group::Centre, 0));
        // A lock only holds on a value.
        let mut input = Input { spot: at(Group::Around, 1), locked: true, ..Input::default() };
        input.fit(&WithValue(Counts([0, 1, 3])));
        assert!(input.locked);
        input.fit(&Counts([0, 1, 3]));
        assert!(!input.locked);
    }

    #[test]
    fn the_pointer_finds_rows_then_the_line_then_the_sheet() {
        let line = Rect::new(100.0, 50.0, 400.0, 44.0);
        let rows = [(at(Group::Centre, 0), Rect::new(100.0, 110.0, 400.0, 36.0)), (at(Group::Now, 2), Rect::new(10.0, 200.0, 80.0, 36.0))];
        let sheet = (600.0, 400.0);
        assert_eq!(hit(sheet, line, &rows, 120.0, 120.0), Point::Row(at(Group::Centre, 0)));
        assert_eq!(hit(sheet, line, &rows, 20.0, 230.0), Point::Row(at(Group::Now, 2)));
        assert_eq!(hit(sheet, line, &rows, 300.0, 60.0), Point::Line);
        assert_eq!(hit(sheet, line, &rows, 550.0, 380.0), Point::Sheet);
        assert_eq!(hit(sheet, line, &rows, -4.0, 100.0), Point::Outside);
        assert_eq!(hit(sheet, line, &rows, 300.0, -10.0), Point::Outside);
    }
}
