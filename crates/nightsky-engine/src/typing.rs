//! Typing with the dial, for when there is no keyboard at hand (the settings
//! app's Typing lab is where this design was tried first).
//!
//! Held like a mouse: thumb on the two left keys, index and middle on the three
//! top keys, ring and little fingers on the two right keys, the knob under the
//! palm. The whole of it follows a few rules:
//! - The five finger keys put things in. Each holds a group: letters, digits or
//!   signs, depending on the layer.
//! - Turning the knob chooses and never destroys: it moves a highlight in the
//!   bar, moves the caret, or changes the character just put in.
//! - A knob click switches what you are doing and can always be undone; a
//!   double click opens the layer bar (abc, letters, 123, #+=, close).
//! - The thumbs are the strong actions: Space takes, Delete removes, holding
//!   Space is Enter (which also ends typing).
//! - Pushing the knob in and turning it cancels, as Escape does in any typing
//!   box: the word still being put together goes, and what already went in stays.
//! - Every layer but words lasts until Space, then typing is back to words.
//!
//! Words layer: one press a letter on the key that holds it. A word it knows
//! (common English, Marathi in English letters, or one you typed) comes out
//! whole; anything else is guessed letter by letter. The bar offers other
//! words, longer ones, and after a space the word you usually type next. Space
//! twice ends the sentence, and turning then makes it a comma, ? or !.
//! Exact layers (letters, 123, #+=): a caret sits between characters. A key
//! puts in its group's first (or likeliest) character at the caret and turning
//! changes it; a click lets go of it, and then turning moves the caret;
//! Delete removes the character before it. Holding a letter key makes it a
//! capital, sentences start with one, and names keep theirs once learned.
//! Letters are exact, case too: a word put in from letters is learned as written.
//!
//! The word is put together on the island and goes into the app with Space.
//! What changes after that (Delete, a word brought back, a full stop) is sent
//! as the difference: backspaces, then the new text.
//!
//! Unlike the rest of the dial, Space acts on release (held, it is Enter) and
//! a letter key held a moment becomes a capital.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::action::Action;

// The commonest English words, most common first: orgtre's
// google-books-ngram-frequency, from English books of 2010 to 2019 in the Google
// Books Ngram corpus v3. CC BY 3.0: credited in THIRD-PARTY-NOTICES.md, and
// made into this file by tools/wordlist.ps1.
const COMMON: &str = include_str!("../english-10k.txt");
const WORDS: &str = include_str!("../words.txt");
/// Names, places, brands, short forms, letters, and words that would take a
/// commoner word's place on the same keys (ebay and baby, mon and mom): known
/// whole words, ranked after the common ones.
const NAMES: &str = include_str!("../names.txt");
/// People's given names and surnames and places, most common first, after all
/// the words above: from the Social Security Administration's baby names and
/// the Census Bureau (public domain) and GeoNames (CC BY 4.0, credited in
/// THIRD-PARTY-NOTICES.md), made into this file by tools/namelist.ps1.
const PEOPLE_PLACES: &str = include_str!("../people-places.txt");
const MARATHI: &str = include_str!("../marathi.txt");
/// Where the words only Project Night Sky's own list has rank: as if about the
/// thousandth commonest. Books lack words people type often (lol, info, pdf);
/// ranked after all ten thousand, three book words on the same keys kept one
/// out of the bar. Words both lists have keep the book list's rank.
const OWN_RANK: usize = 1000;

const ENTER: u16 = 0x0D;
const BACKSPACE: u16 = 0x08;
const CONTROL: u16 = 0xA2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Layer {
    #[default]
    Words,
    Letters,
    Numbers,
    Symbols,
}

const LAYERS: [Layer; 4] = [Layer::Words, Layer::Letters, Layer::Numbers, Layer::Symbols];
/// The layer bar's last stop: put in what is typed and stop typing.
const CLOSE: usize = LAYERS.len();

const LETTERS: [&str; 5] = ["abcdef", "ghijkl", "mnopqr", "st", "uvwxyz'"];

impl Layer {
    pub fn name(self) -> &'static str {
        match self {
            Self::Words => "abc",
            Self::Letters => "letters",
            Self::Numbers => "123",
            Self::Symbols => "#+=",
        }
    }

    /// What each finger key holds (top left, top middle, top right, right upper, right lower).
    fn groups(self) -> [&'static str; 5] {
        match self {
            Self::Words | Self::Letters => LETTERS,
            // Phone keypad rows, then what goes with numbers.
            Self::Numbers => ["123", "456", "789", "0.,", ":-+/%₹"],
            // By meaning: sentences, quotes and brackets, the web, maths, money.
            Self::Symbols => [".,?!;:", "'\"()[]", "@#&_-/", "+=*%<>", "$₹€£|~"],
        }
    }
}

/// What Space twice puts in, then turning picks.
const PUNCTUATION: [char; 4] = ['.', ',', '?', '!'];
/// Delete held: characters go after this long, then faster, then whole words.
const REPEAT_AFTER_MS: u64 = 450;
const LETTER_REPEAT_MS: u64 = 110;
const WORDS_AFTER: u32 = 8;
const WORD_REPEAT_MS: u64 = 300;
/// Space twice within this long ends the sentence.
const FULL_STOP_MS: u64 = 600;
/// Space held this long is Enter.
const ENTER_HOLD_MS: u64 = 600;
/// A letter key held this long makes its letter a capital.
const CAPITAL_HOLD_MS: u64 = 450;
/// Two knob clicks within this long open the layer bar.
pub const DOUBLE_CLICK_MS: u64 = 400;
/// Typing ends when left alone this long (what is not put in yet is dropped).
pub const IDLE_MS: u64 = 60_000;
/// Words the bar shows at most.
const BAR: usize = 4;
/// The end of what was typed that the island shows.
const TYPED_SHOWN: usize = 40;

/// The dial's keys while typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// A finger key: 0 top left, 1 top middle, 2 top right, 3 right upper, 4 right lower.
    Group(usize),
    Space,
    Delete,
}

/// What typing learned: how often each word was typed, each word after
/// another, and how words with capitals (names) are written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    pub counts: HashMap<String, u32>,
    pub pairs: HashMap<String, u32>,
    pub forms: HashMap<String, String>,
}

/// What the bar under the word shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BarKind {
    #[default]
    Words,
    Layers,
    Punctuation,
    /// The group of the character before the caret.
    Group,
    /// The same, while turning changes that character.
    Picked,
    /// The layer's groups (nothing before the caret).
    Keys,
}

/// Typing as the island draws it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TypingView {
    pub layer: String,
    /// What the five finger keys hold now.
    pub keys: Vec<String>,
    /// The end of what went into the app.
    pub typed: String,
    /// The word being put together, as it would go in.
    pub word: String,
    /// Exact layers: the caret, in characters of `word`.
    pub caret: Option<usize>,
    pub picked: bool,
    /// Not a word it knows: guessed letter by letter, or spelled.
    pub guessed: bool,
    pub bar: Vec<String>,
    pub bar_at: Option<usize>,
    pub bar_kind: BarKind,
    pub hint: String,
    /// Which keys are down now: the five finger keys, then Space and Delete.
    pub down: [bool; 7],
    /// A password field: nothing typed here is learned.
    pub private: bool,
}

/// One press: which layer and key, the character it stands for, and whether
/// it is a capital. In the words layer `ch` is only kept once the word is spelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    layer: Layer,
    key: usize,
    ch: char,
    cap: bool,
}

/// Everything a knob click can change, so a double click can put it back.
#[derive(Clone, Debug)]
struct State {
    layer: Layer,
    token: Vec<Entry>,
    sel: Option<usize>,
    spelled: bool,
    cursor: usize,
    picked: bool,
    punct: Option<usize>,
    layer_bar: Option<usize>,
}

/// The word just put in with Space, so Delete straight after brings it back.
struct Undo {
    text: String,
    state: State,
    learned: String,
    previous: String,
    form: Option<String>,
}

/// How a learned word's capitals change.
enum Form {
    Keep,
    Set(String),
    Clear,
}

struct Lexicon {
    /// Common words, most common first: English, then Marathi.
    words: Vec<&'static str>,
    rank: HashMap<&'static str, usize>,
    /// Each word's keys, as `0,1,2`.
    codes: Vec<String>,
    by_code: HashMap<String, Vec<usize>>,
    /// Letter counts after the two letters before ('^' starts a word).
    model: HashMap<String, u32>,
}

fn key_of(c: char) -> Option<usize> {
    LETTERS.iter().position(|g| g.contains(c))
}

fn code_of(w: &str) -> Option<String> {
    w.chars().map(|c| key_of(c).map(|k| k.to_string())).collect::<Option<Vec<_>>>().map(|k| k.join(","))
}

fn lexicon() -> &'static Lexicon {
    static LEXICON: OnceLock<Lexicon> = OnceLock::new();
    LEXICON.get_or_init(|| {
        let mut seen = HashSet::new();
        let mut list = |text: &'static str| -> Vec<&'static str> {
            text.split_whitespace().filter(|w| code_of(w).is_some() && seen.insert(*w)).collect()
        };
        let mut words = list(COMMON);
        let own = list(WORDS);
        let at = OWN_RANK.min(words.len());
        words.splice(at..at, own);
        words.extend(list(NAMES));
        words.extend(list(PEOPLE_PLACES));
        words.extend(list(MARATHI));
        let rank = words.iter().enumerate().map(|(i, w)| (*w, i)).collect();
        let codes: Vec<String> = words.iter().map(|w| code_of(w).unwrap_or_default()).collect();
        let mut by_code: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, code) in codes.iter().enumerate() {
            by_code.entry(code.clone()).or_default().push(i);
        }
        let mut model = HashMap::new();
        for w in &words {
            let mut ctx = ['^', '^'];
            for c in w.chars() {
                *model.entry(format!("{}{}{c}", ctx[0], ctx[1])).or_insert(0) += 1;
                *model.entry(format!("{}{c}", ctx[1])).or_insert(0) += 1;
                ctx = [ctx[1], c];
            }
        }
        Lexicon { words, rank, codes, by_code, model }
    })
}

fn is_word(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '\'')
}

fn clean(w: &str) -> String {
    w.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || *c == '\'').collect()
}

/// `s` without its last `n` characters.
fn chop(s: &str, n: usize) -> &str {
    let keep = s.chars().count().saturating_sub(n);
    s.char_indices().nth(keep).map_or(s, |(i, _)| &s[..i])
}

fn capitalised(w: &str) -> String {
    let mut c = w.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

pub struct Typing {
    memory: Memory,
    learned_any: bool,
    /// A password field: nothing is learned.
    private: bool,
    /// The empty text starts a sentence (not after opening the address bar).
    capital_first: bool,
    layer: Layer,
    /// The word (or number, or signs) being typed, one entry per press.
    token: Vec<Entry>,
    /// Which suggestion is taken: 0 is the first guess while typing.
    sel: Option<usize>,
    /// The word's letters are fixed, not guessed as a word from its keys.
    spelled: bool,
    /// Exact layers: the caret, between characters (0 is before the first).
    cursor: usize,
    /// The character before the caret is picked: turning changes it.
    picked: bool,
    /// After Space twice: which punctuation mark ends the sentence.
    punct: Option<usize>,
    /// The layer bar is open on this stop.
    layer_bar: Option<usize>,
    /// What went into the app since typing opened.
    text: String,
    undo: Option<Undo>,
    last_space: Option<u64>,
    /// Space is down: Enter at this time unless let go first.
    space_hold: Option<u64>,
    /// A letter key is down: its letter (at this place) becomes a capital at this time.
    capital_hold: Option<(usize, usize, u64)>,
    /// Delete is held: the next repeat, and how many came.
    delete_hold: Option<(u64, u32)>,
    down: [bool; 7],
    last_click: u64,
    before_click: Option<State>,
    idle_until: u64,
    /// Keys and text for the app, since last taken.
    out: Vec<Action>,
    closed: bool,
}

impl Typing {
    pub fn new(memory: Memory, capital_first: bool, now: u64) -> Self {
        Self {
            memory,
            learned_any: false,
            private: false,
            capital_first,
            layer: Layer::Words,
            token: Vec::new(),
            sel: None,
            spelled: false,
            cursor: 0,
            picked: false,
            punct: None,
            layer_bar: None,
            text: String::new(),
            undo: None,
            last_space: None,
            space_hold: None,
            capital_hold: None,
            delete_hold: None,
            down: [false; 7],
            last_click: 0,
            before_click: None,
            idle_until: now + IDLE_MS,
            out: Vec::new(),
            closed: false,
        }
    }

    /// What it learned, and whether that changed.
    pub fn finish(self) -> (Memory, bool) {
        (self.memory, self.learned_any)
    }

    /// A password box: nothing is learned, and what goes in is exactly what was
    /// pressed (letters, no capitals of its own).
    pub fn set_private(&mut self, on: bool) {
        self.private = on;
        if on && self.layer == Layer::Words && self.token.is_empty() {
            self.layer = Layer::Letters;
            self.cursor = 0;
        }
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Keys and text to send to the app.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.out)
    }

    // ---- input ----

    pub fn key_down(&mut self, press: Press, now: u64) {
        self.idle_until = now + IDLE_MS;
        self.down[slot(press)] = true;
        match press {
            Press::Group(key) => {
                self.undo = None;
                self.letter_down(key, now);
            }
            Press::Space => self.space_hold = Some(now + ENTER_HOLD_MS),
            Press::Delete => {
                self.del();
                self.delete_hold = Some((now + REPEAT_AFTER_MS, 0));
            }
        }
    }

    pub fn key_up(&mut self, press: Press, now: u64) {
        // Only keys pressed while typing (the one that opened it is still going up).
        if !std::mem::replace(&mut self.down[slot(press)], false) {
            return;
        }
        self.idle_until = now + IDLE_MS;
        match press {
            Press::Group(key) => {
                if self.capital_hold.is_some_and(|(k, _, _)| k == key) {
                    self.capital_hold = None;
                }
            }
            // Let go before it became Enter: Space.
            Press::Space => {
                if self.space_hold.take().is_some() {
                    self.space(now);
                }
            }
            Press::Delete => self.delete_hold = None,
        }
    }

    /// The dial went away with keys down: nothing held acts (a Space never
    /// becomes Enter, Delete stops repeating).
    pub fn release_all(&mut self) {
        self.down = Default::default();
        self.space_hold = None;
        self.capital_hold = None;
        self.delete_hold = None;
    }

    pub fn turn(&mut self, right: bool, pressed: bool, now: u64) {
        self.idle_until = now + IDLE_MS;
        self.undo = None;
        if pressed {
            self.cancel();
            return;
        }
        let step = if right { 1 } else { -1 };
        if let Some(i) = self.layer_bar {
            self.layer_bar = Some(cycle(i, step, LAYERS.len() + 1));
        } else if self.punct.is_some() {
            self.step_punct(step);
        } else if self.exact() {
            if self.picked {
                self.step_char(step);
            } else {
                self.cursor = (self.cursor as isize + step).clamp(0, self.token.len() as isize) as usize;
            }
        } else {
            self.move_suggestion(step);
        }
    }

    pub fn click(&mut self, now: u64) {
        self.idle_until = now + IDLE_MS;
        self.undo = None;
        if self.before_click.is_some() && now.saturating_sub(self.last_click) < DOUBLE_CLICK_MS {
            // Double click: undo the first click, open the layer bar.
            if let Some(s) = self.before_click.take() {
                self.restore(s);
            }
            self.last_click = 0;
            self.layer_bar = Some(LAYERS.iter().position(|l| *l == self.layer).unwrap_or(0));
            return;
        }
        self.before_click = Some(self.save());
        self.last_click = now;
        if self.layer_bar.is_some() {
            self.choose_layer();
            return;
        }
        self.punct = None;
        if self.layer == Layer::Words {
            // The word as exact letters, the caret after its first.
            self.switch_layer(Layer::Letters);
            self.cursor = self.token.len().min(1);
        } else if self.at_char().is_some() {
            self.picked = !self.picked;
        }
    }

    /// Holds and repeats that came due; true when something changed.
    pub fn tick(&mut self, now: u64) -> bool {
        let mut changed = false;
        if self.space_hold.is_some_and(|at| now >= at) {
            // Held: Enter.
            self.space_hold = None;
            self.enter();
            changed = true;
        }
        if let Some((_, at, when)) = self.capital_hold {
            if now >= when {
                self.capital_hold = None;
                if let Some(e) = self.token.get_mut(at) {
                    e.cap = true;
                }
                changed = true;
            }
        }
        if let Some((when, n)) = self.delete_hold {
            if now >= when {
                let n = n + 1;
                if n <= WORDS_AFTER {
                    self.backspace();
                } else {
                    self.delete_word();
                }
                self.delete_hold = Some((now + if n < WORDS_AFTER { LETTER_REPEAT_MS } else { WORD_REPEAT_MS }, n));
                changed = true;
            }
        }
        if !self.closed && now >= self.idle_until {
            self.closed = true;
            changed = true;
        }
        changed
    }

    pub fn next_deadline(&self) -> u64 {
        [self.space_hold, self.capital_hold.map(|(_, _, at)| at), self.delete_hold.map(|(at, _)| at), Some(self.idle_until)]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(self.idle_until)
    }

    // ---- what a press does ----

    fn letter_down(&mut self, key: usize, now: u64) {
        self.layer_bar = None;
        self.punct = None;
        let at = if self.layer == Layer::Words { self.press_words(key) } else { self.press_exact(key) };
        if matches!(self.layer, Layer::Words | Layer::Letters) {
            // Held: a capital.
            self.capital_hold = Some((key, at, now + CAPITAL_HOLD_MS));
        }
    }

    /// Words layer: a key adds a letter; returns where it went.
    fn press_words(&mut self, key: usize) -> usize {
        // Spelled letters, or another suggestion picked, stay as they are.
        if self.spelled || self.sel.is_some_and(|s| s > 0) {
            let mut before = self.current();
            let letters: String = before.iter().map(|e| e.ch).collect();
            before.push(Entry { layer: Layer::Words, key, ch: self.ranked(key, &letters)[0], cap: false });
            self.token = before;
            self.spelled = true;
        } else {
            self.token.push(Entry { layer: Layer::Words, key, ch: ' ', cap: false });
        }
        self.sel = Some(0);
        self.token.len() - 1
    }

    /// Exact layers: a key puts in its likeliest letter (or its first digit or
    /// sign) at the caret, picked so that turning changes it.
    fn press_exact(&mut self, key: usize) -> usize {
        let at = self.cursor.min(self.token.len());
        let ch = if self.layer == Layer::Letters {
            let before: String = self.token[..at].iter().map(|e| e.ch).collect();
            self.ranked(key, &before)[0]
        } else {
            self.layer.groups()[key].chars().next().unwrap_or(' ')
        };
        self.token.insert(at, Entry { layer: self.layer, key, ch, cap: false });
        self.cursor = at + 1;
        self.picked = true;
        at
    }

    /// The picked character steps through its key's group, either way round.
    fn step_char(&mut self, step: isize) {
        let Some(c) = self.at_char() else { return };
        let group: Vec<char> = c.layer.groups()[c.key].chars().collect();
        let i = group.iter().position(|g| *g == c.ch).unwrap_or(0);
        let ch = group[cycle(i, step, group.len())];
        let at = self.cursor - 1;
        self.token[at].ch = ch;
    }

    /// Moves the highlight along the bar (after a space, also to none).
    fn move_suggestion(&mut self, step: isize) {
        let n = self.suggestions().len();
        if n == 0 {
            return;
        }
        self.sel = if self.token.is_empty() {
            // None is a stop of its own, before the first.
            let at = self.sel.map_or(0, |s| s + 1);
            let next = cycle(at, step, n + 1);
            next.checked_sub(1)
        } else {
            Some(cycle(self.sel.unwrap_or(0), step, n))
        };
    }

    /// Changes the punctuation mark Space twice put in.
    fn step_punct(&mut self, step: isize) {
        let Some(i) = self.punct else { return };
        let n = cycle(i, step, PUNCTUATION.len());
        let text = format!("{}{} ", chop(&self.text, 2), PUNCTUATION[n]);
        self.put(text);
        self.punct = Some(n);
    }

    /// Into another layer, keeping what is typed so far as it shows, capitals too.
    fn switch_layer(&mut self, layer: Layer) {
        let mut t = self.current();
        if !self.exact() && !t.iter().any(|e| e.cap) {
            let lower: String = t.iter().map(|e| e.ch).collect();
            if let Some(form) = self.memory.forms.get(&lower) {
                for (e, f) in t.iter_mut().zip(form.chars()) {
                    e.cap = f != e.ch;
                }
            }
        }
        self.spelled = self.spelled || !t.is_empty();
        self.cursor = t.len();
        self.token = t;
        self.layer = layer;
        self.sel = Some(0);
        self.picked = false;
    }

    fn choose_layer(&mut self) {
        let Some(i) = self.layer_bar.take() else { return };
        if i == CLOSE {
            self.commit();
            self.closed = true;
        } else if LAYERS[i] != self.layer {
            self.switch_layer(LAYERS[i]);
        }
    }

    fn space(&mut self, now: u64) {
        if self.layer_bar.is_some() {
            return self.choose_layer();
        }
        if self.punct.take().is_some() {
            // Space again: the punctuation mark stays as it is.
            self.last_space = None;
            return;
        }
        let ends_word = {
            let mut back = self.text.chars().rev();
            back.next() == Some(' ') && back.next().is_some_and(|c| !c.is_whitespace() && !".,?!".contains(c))
        };
        if self.token.is_empty() && self.sel.is_none() && self.last_space.is_some_and(|at| now.saturating_sub(at) < FULL_STOP_MS) && ends_word {
            // Space twice: end the sentence; turning picks another mark.
            let text = format!("{}. ", chop(&self.text, 1));
            self.put(text);
            self.punct = Some(0);
            self.undo = None;
            self.last_space = None;
            return;
        }
        let before = (self.text.clone(), self.save(), self.previous(), self.memory.forms.get(&self.shown_lower()).cloned());
        let learned = self.commit();
        let text = format!("{} ", self.text);
        self.put(text);
        let (text, state, previous, form) = before;
        self.undo = (text != chop(&self.text, 1) || !learned.is_empty()).then_some(Undo { text, state, learned, previous, form });
        self.last_space = Some(now);
    }

    /// Stops typing and lets go of the word being put together, which hasn't gone
    /// into the app yet. Nothing that already went in is taken back.
    fn cancel(&mut self) {
        self.layer_bar = None;
        self.punct = None;
        self.token.clear();
        self.sel = None;
        self.picked = false;
        self.release_all();
        self.closed = true;
    }

    /// Puts in what is typed, presses Enter and stops typing.
    fn enter(&mut self) {
        self.layer_bar = None;
        self.commit();
        self.out.push(Action::Keys(vec![ENTER]));
        self.closed = true;
    }

    fn del(&mut self) {
        if self.layer_bar.take().is_some() {
            return;
        }
        self.punct = None;
        if let Some(u) = self.undo.take() {
            // Straight after Space: bring the token back as it was being typed.
            if !u.learned.is_empty() {
                let form = u.form.map_or(Form::Clear, Form::Set);
                self.learn(&u.learned, &u.previous, -1, form);
            }
            self.put(u.text);
            self.restore(u.state);
            return;
        }
        self.backspace();
    }

    fn backspace(&mut self) {
        if self.exact() {
            // The character before the caret, or before the token.
            if self.cursor > 0 {
                self.cursor -= 1;
                self.token.remove(self.cursor);
                self.picked = false;
            } else {
                self.back_out();
            }
            return;
        }
        let w = self.current();
        if !w.is_empty() {
            self.sel = (w.len() > 1).then_some(0);
            if w.len() == 1 {
                self.spelled = false;
            }
            self.token = w[..w.len() - 1].to_vec();
        } else if self.sel.is_some() {
            self.sel = None;
        } else {
            let tail: String = self.text.chars().rev().take_while(|c| c.is_ascii_alphabetic() || *c == '\'').collect::<Vec<_>>().into_iter().rev().collect();
            if tail.is_empty() {
                return self.back_out();
            }
            // Back into a word: it is being typed again, with its suggestions.
            let before = chop(&self.text, tail.chars().count()).to_string();
            let starts = self.sentence_start(&before);
            let letters: Vec<char> = tail.chars().collect();
            let letters = &letters[..letters.len() - 1];
            self.put(before);
            self.token = letters
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let lower = c.to_ascii_lowercase();
                    Entry { layer: Layer::Words, key: key_of(lower).unwrap_or(0), ch: lower, cap: c.is_ascii_uppercase() && !(i == 0 && starts) }
                })
                .collect();
            self.spelled = !letters.is_empty();
            self.sel = (!letters.is_empty()).then_some(0);
        }
    }

    /// One character out of the app: of what was typed here, or what was there before.
    fn back_out(&mut self) {
        if self.text.is_empty() {
            self.out.push(Action::Keys(vec![BACKSPACE]));
        } else {
            let text = chop(&self.text, 1).to_string();
            self.put(text);
        }
    }

    /// Deletes the token, or the last word of the text.
    fn delete_word(&mut self) {
        if !self.token.is_empty() {
            self.token.clear();
            self.sel = None;
            self.spelled = false;
            self.cursor = 0;
            self.picked = false;
        } else if self.text.is_empty() {
            self.out.push(Action::Keys(vec![CONTROL, BACKSPACE]));
        } else {
            let trimmed = self.text.trim_end();
            let cut = trimmed.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
            let text = self.text[..cut].to_string();
            self.put(text);
        }
    }

    /// Puts the token in the app and goes back to words; returns the word learned, if any.
    fn commit(&mut self) -> String {
        let lower = self.shown_lower();
        let out = self.shown();
        let mut learned = String::new();
        if !out.is_empty() {
            if is_word(&lower) && matches!(self.layer, Layer::Words | Layer::Letters) {
                let form: String = lower.chars().zip(self.token.iter().map(|e| e.cap).chain(std::iter::repeat(false))).map(|(c, cap)| if cap { c.to_ascii_uppercase() } else { c }).collect();
                // Capitals held in words add a form; letters are exact, so they set it or clear it.
                let change = if form != lower {
                    Form::Set(form)
                } else if self.layer == Layer::Letters {
                    Form::Clear
                } else {
                    Form::Keep
                };
                let previous = self.previous();
                if self.learn(&lower, &previous, 1, change) {
                    learned = lower;
                }
            }
            let text = format!("{}{out}", self.text);
            self.put(text);
        }
        self.token.clear();
        self.sel = None;
        self.spelled = false;
        // Back to words; a password box keeps to letters.
        self.layer = if self.private { Layer::Letters } else { Layer::Words };
        self.cursor = 0;
        self.picked = false;
        learned
    }

    /// Counts a typed word, and the word before it (by -1 to take it back).
    fn learn(&mut self, word: &str, previous: &str, by: i64, form: Form) -> bool {
        if self.private || word.is_empty() {
            return false;
        }
        let bump = |map: &mut HashMap<String, u32>, key: String| {
            let n = map.get(&key).copied().unwrap_or(0) as i64 + by;
            if n > 0 {
                map.insert(key, n as u32);
            } else {
                map.remove(&key);
            }
        };
        bump(&mut self.memory.counts, word.to_string());
        if !previous.is_empty() {
            bump(&mut self.memory.pairs, format!("{previous} {word}"));
        }
        match form {
            Form::Set(f) => {
                self.memory.forms.insert(word.to_string(), f);
            }
            Form::Clear => {
                self.memory.forms.remove(word);
            }
            Form::Keep => {}
        }
        if !self.memory.counts.contains_key(word) {
            self.memory.forms.remove(word);
        }
        self.learned_any = true;
        true
    }

    /// Makes the app's text `text`: backspaces back to where they differ, then the rest.
    fn put(&mut self, text: String) {
        let same = self.text.chars().zip(text.chars()).take_while(|(a, b)| a == b).count();
        for _ in same..self.text.chars().count() {
            self.out.push(Action::Keys(vec![BACKSPACE]));
        }
        let rest: String = text.chars().skip(same).collect();
        if !rest.is_empty() {
            // One piece of text where it can (a word and its space).
            match self.out.last_mut() {
                Some(Action::Text(last)) => last.push_str(&rest),
                _ => self.out.push(Action::Text(rest)),
            }
        }
        self.text = text;
    }

    fn save(&self) -> State {
        State {
            layer: self.layer,
            token: self.token.clone(),
            sel: self.sel,
            spelled: self.spelled,
            cursor: self.cursor,
            picked: self.picked,
            punct: self.punct,
            layer_bar: self.layer_bar,
        }
    }

    fn restore(&mut self, s: State) {
        self.layer = s.layer;
        self.token = s.token;
        self.sel = s.sel;
        self.spelled = s.spelled;
        self.cursor = s.cursor;
        self.picked = s.picked;
        self.punct = s.punct;
        self.layer_bar = s.layer_bar;
    }

    // ---- guessing ----

    fn exact(&self) -> bool {
        self.layer != Layer::Words
    }

    /// The character before the caret in an exact layer.
    fn at_char(&self) -> Option<Entry> {
        (self.exact() && self.cursor > 0).then(|| self.token.get(self.cursor - 1).copied()).flatten()
    }

    /// The text so far ends a sentence (or is empty), so the next word starts with a capital.
    fn sentence_start(&self, text: &str) -> bool {
        if self.private {
            return false;
        }
        if text.is_empty() {
            return self.capital_first;
        }
        let trimmed = text.trim_end();
        trimmed.len() < text.len() && trimmed.ends_with(['.', '?', '!'])
    }

    /// The word before the caret, for guessing what comes next.
    fn previous(&self) -> String {
        clean(self.text.split_whitespace().last().unwrap_or(""))
    }

    fn known(&self, w: &str) -> bool {
        let c = clean(w);
        lexicon().rank.contains_key(c.as_str()) || self.memory.counts.contains_key(&c)
    }

    /// Likelier first: typed after the previous word, typed often, common.
    fn score(&self, w: &str, previous: &str) -> f64 {
        let m = &self.memory;
        let pair = m.pairs.get(&format!("{previous} {w}")).copied().unwrap_or(0) as f64;
        let count = m.counts.get(w).copied().unwrap_or(0) as f64;
        let common = lexicon().rank.get(w).map_or(0.0, |r| 4.0 - ((*r + 1) as f64).log10());
        pair * 50.0 + count * 10.0 + common
    }

    fn by_score(&self, mut words: Vec<String>) -> Vec<String> {
        let previous = self.previous();
        let mut scored: Vec<(f64, String)> = words.drain(..).map(|w| (self.score(&w, &previous), w)).collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.len().cmp(&b.1.len())));
        scored.into_iter().map(|(_, w)| w).collect()
    }

    /// Words it learned that are not among the common ones.
    fn own_words(&self) -> impl Iterator<Item = &String> {
        self.memory.counts.keys().filter(|w| !lexicon().rank.contains_key(w.as_str()))
    }

    /// The letters of a key, likeliest first after `before`: letters that go on
    /// to a word come first (common and often typed ones weigh more), then
    /// letters that usually follow the two before.
    fn ranked(&self, key: usize, before: &str) -> Vec<char> {
        let lex = lexicon();
        let counts = &self.memory.counts;
        let n = before.len();
        let mut goes_on: HashMap<char, f64> = HashMap::new();
        let mut add = |w: &str, weight: f64| {
            if w.len() > n && w.starts_with(before) {
                if let Some(c) = w[n..].chars().next() {
                    *goes_on.entry(c).or_insert(0.0) += weight;
                }
            }
        };
        for (i, w) in lex.words.iter().enumerate() {
            add(w, counts.get(*w).copied().unwrap_or(0) as f64 * 5.0 + 100.0 / (i as f64 + 10.0));
        }
        for w in self.own_words() {
            add(w, counts[w] as f64 * 5.0);
        }
        let mut ctx: Vec<char> = format!("^^{before}").chars().collect();
        ctx.drain(..ctx.len() - 2);
        let follows = |c: char| {
            let get = |k: String| lex.model.get(&k).copied().unwrap_or(0);
            get(format!("{}{}{c}", ctx[0], ctx[1])) * 4 + get(format!("{}{c}", ctx[1]))
        };
        let mut letters: Vec<char> = LETTERS[key].chars().collect();
        letters.sort_by(|a, b| {
            let (ga, gb) = (goes_on.get(a).copied().unwrap_or(0.0), goes_on.get(b).copied().unwrap_or(0.0));
            gb.total_cmp(&ga).then(follows(*b).cmp(&follows(*a)))
        });
        letters
    }

    /// The characters as guessed one by one from the keys (or as spelled).
    fn literal(&self) -> String {
        if self.spelled || self.exact() {
            return self.token.iter().map(|e| e.ch).collect();
        }
        let mut s = String::new();
        for e in &self.token {
            let c = self.ranked(e.key, &s)[0];
            s.push(c);
        }
        s
    }

    fn token_code(&self) -> String {
        self.token.iter().map(|e| e.key.to_string()).collect::<Vec<_>>().join(",")
    }

    /// Whole words these keys could be.
    fn whole_words(&self) -> Vec<String> {
        if self.token.is_empty() || self.spelled || self.exact() {
            return Vec::new();
        }
        let lex = lexicon();
        let code = self.token_code();
        let mut words: Vec<String> = lex.by_code.get(&code).into_iter().flatten().map(|i| lex.words[*i].to_string()).collect();
        words.extend(self.own_words().filter(|w| code_of(w).as_deref() == Some(code.as_str())).cloned());
        self.by_score(words)
    }

    /// What Space takes when no other suggestion is picked.
    fn first_guess(&self) -> String {
        self.whole_words().into_iter().next().unwrap_or_else(|| self.literal())
    }

    /// The suggestion bar of the words layer.
    fn suggestions(&self) -> Vec<String> {
        if self.exact() {
            return Vec::new();
        }
        if self.token.is_empty() {
            // After a space: the words you usually type next.
            let previous = self.previous();
            if previous.is_empty() {
                return Vec::new();
            }
            let prefix = format!("{previous} ");
            let next = self.memory.pairs.keys().filter_map(|p| p.strip_prefix(&prefix)).map(str::to_string).collect();
            return self.by_score(next).into_iter().take(BAR).collect();
        }
        // Longer words these keys (or the spelled letters) may start.
        let lit = self.literal();
        let whole = self.whole_words();
        let longer = if is_word(&lit) {
            let lex = lexicon();
            let n = self.token.len();
            let code = format!("{},", self.token_code());
            let mut words: Vec<String> = Vec::new();
            for (i, w) in lex.words.iter().enumerate() {
                if w.len() > n && if self.spelled { w.starts_with(&lit) } else { lex.codes[i].starts_with(&code) } {
                    words.push(w.to_string());
                }
            }
            for w in self.own_words() {
                if w.len() > n && if self.spelled { w.starts_with(&lit) } else { code_of(w).is_some_and(|c| c.starts_with(&code)) } {
                    words.push(w.clone());
                }
            }
            self.by_score(words)
        } else {
            Vec::new()
        };
        let mut out: Vec<String> = Vec::new();
        let first = whole.first().cloned().unwrap_or_else(|| lit.clone());
        for w in std::iter::once(first).chain(whole.into_iter().skip(1).take(2)).chain(std::iter::once(lit)).chain(longer) {
            if !out.contains(&w) {
                out.push(w);
            }
            if out.len() == BAR {
                break;
            }
        }
        out
    }

    /// The token in small letters, as it would go in now.
    fn shown_lower(&self) -> String {
        if self.exact() {
            return self.literal();
        }
        match self.sel.and_then(|s| self.suggestions().into_iter().nth(s)) {
            Some(w) => w,
            None if self.token.is_empty() => String::new(),
            None => self.first_guess(),
        }
    }

    /// Capitals: held keys, a name as learned, the start of a sentence.
    fn display(&self, w: &str, caps: &[bool]) -> String {
        let form = (!self.exact() && !caps.iter().any(|c| *c)).then(|| self.memory.forms.get(w)).flatten();
        let out = match form {
            Some(f) => f.clone(),
            None => w.chars().zip(caps.iter().copied().chain(std::iter::repeat(false))).map(|(c, cap)| if cap { c.to_uppercase().collect::<String>() } else { c.to_string() }).collect(),
        };
        if !out.is_empty() && self.sentence_start(&self.text) { capitalised(&out) } else { out }
    }

    fn shown(&self) -> String {
        let caps: Vec<bool> = self.token.iter().map(|e| e.cap).collect();
        self.display(&self.shown_lower(), &caps)
    }

    /// The token with every character filled in from what shows now.
    fn current(&self) -> Vec<Entry> {
        if self.exact() || self.spelled {
            return self.token.clone();
        }
        let shown: Vec<char> = self.shown_lower().chars().collect();
        let letters: Vec<char> = if shown.len() >= self.token.len() { shown } else { self.literal().chars().collect() };
        self.token.iter().zip(letters).map(|(e, ch)| Entry { ch, ..*e }).collect()
    }

    // ---- what the island shows ----

    pub fn view(&self) -> TypingView {
        let (bar, bar_at, bar_kind) = if let Some(i) = self.layer_bar {
            (LAYERS.iter().map(|l| l.name().to_string()).chain(std::iter::once("close".to_string())).collect(), Some(i), BarKind::Layers)
        } else if let Some(i) = self.punct {
            (PUNCTUATION.iter().map(char::to_string).collect(), Some(i), BarKind::Punctuation)
        } else if self.exact() {
            match self.at_char() {
                Some(c) => {
                    let group: Vec<String> = c.layer.groups()[c.key].chars().map(String::from).collect();
                    let at = group.iter().position(|g| g.starts_with(c.ch));
                    (group, at, if self.picked { BarKind::Picked } else { BarKind::Group })
                }
                None => (self.layer.groups().iter().map(|g| g.to_string()).collect(), None, BarKind::Keys),
            }
        } else {
            let words = self.suggestions().into_iter().map(|w| if self.known(&w) { self.display(&w, &[]) } else { format!("“{w}”") }).collect();
            (words, self.sel, BarKind::Words)
        };
        let hint = if self.layer_bar.is_some() {
            "turn: choose · click or Space: take it · Delete: never mind".to_string()
        } else if self.punct.is_some() {
            "turn: . , ? ! · Space or a key keeps it".to_string()
        } else if self.exact() {
            if self.picked {
                "turn: change it · click: let go · Space: put it in".to_string()
            } else if self.at_char().is_some() {
                "turn: move · click: change it · Delete: remove it".to_string()
            } else {
                format!("{} until Space · double click: other layers", self.layer.name())
            }
        } else if !self.token.is_empty() {
            "not the word? click: letters · hold a key: capital".to_string()
        } else {
            "Space twice: . , ? ! · double click: 123 #+= · hold Space: Enter".to_string()
        };
        let typed: Vec<char> = self.text.chars().collect();
        TypingView {
            layer: self.layer.name().to_string(),
            keys: self.layer.groups().iter().map(|g| g.to_uppercase()).collect(),
            typed: typed[typed.len().saturating_sub(TYPED_SHOWN)..].iter().collect(),
            word: self.shown(),
            caret: self.exact().then_some(self.cursor),
            picked: self.picked,
            guessed: self.exact() || (!self.token.is_empty() && !self.known(&self.shown_lower())),
            bar,
            bar_at,
            bar_kind,
            hint,
            down: self.down,
            private: self.private,
        }
    }
}

fn slot(press: Press) -> usize {
    match press {
        Press::Group(k) => k.min(4),
        Press::Space => 5,
        Press::Delete => 6,
    }
}

fn cycle(i: usize, step: isize, n: usize) -> usize {
    (i as isize + step).rem_euclid(n as isize) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Press = Press::Group(0);
    const G: Press = Press::Group(1);
    const M: Press = Press::Group(2);
    const S: Press = Press::Group(3);
    const U: Press = Press::Group(4);

    /// Presses and lets go, 100 ms each.
    fn tap(t: &mut Typing, press: Press, now: &mut u64) {
        *now += 100;
        t.key_down(press, *now);
        t.tick(*now);
        *now += 100;
        t.key_up(press, *now);
    }

    fn typed(t: &mut Typing, keys: &[Press], now: &mut u64) -> Vec<Action> {
        for k in keys {
            tap(t, *k, now);
        }
        t.take_actions()
    }

    fn text(s: &str) -> Action {
        Action::Text(s.into())
    }

    fn backspaces(n: usize) -> Vec<Action> {
        vec![Action::Keys(vec![BACKSPACE]); n]
    }

    /// The commonest words: one a line, lowercase, each once, most common first.
    #[test]
    fn the_common_words_are_one_clean_word_a_line() {
        let words: Vec<&str> = COMMON.lines().collect();
        assert!((5_000..=20_000).contains(&words.len()), "{} words", words.len());
        let mut seen = HashSet::new();
        for w in &words {
            assert!(w.starts_with(|c: char| c.is_ascii_lowercase()) && is_word(w), "{w:?}");
            assert!(seen.insert(*w), "{w} twice");
        }
        for (w, within) in [("the", 5), ("and", 10), ("you", 100), ("time", 200)] {
            assert!(words.iter().take(within).any(|x| *x == w), "{w} in the first {within}");
        }
    }

    /// Books print old English and footnote leftovers that nobody types; on
    /// shared keys they showed beside words people use ("ye" beside "we").
    /// tools/wordlist.ps1 leaves them out.
    #[test]
    fn the_common_words_leave_out_old_english() {
        let words: HashSet<&str> = COMMON.lines().collect();
        for w in ["thy", "thee", "thou", "thine", "ye", "hath", "unto", "whence", "ibid", "ofthe"] {
            assert!(!words.contains(w), "{w}");
        }
        for w in ["upon", "thus", "shall", "whom"] {
            assert!(words.contains(w), "{w} is still in use");
        }
    }

    /// Where a word comes in the bar when its keys are typed with nothing
    /// learned (1 is what Space takes), if it comes at all.
    fn place(word: &str) -> Option<usize> {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        let keys: Vec<Press> = word.chars().map(|c| Press::Group(key_of(c).expect("a letter"))).collect();
        typed(&mut t, &keys, &mut now);
        t.view().bar.iter().position(|w| w == word).map(|i| i + 1)
    }

    /// Everyday and chat words keep their places as word lists change: these
    /// are the places with the book list, Project Night Sky's own words and no names.
    #[test]
    fn chat_and_common_words_keep_their_places() {
        for (w, at) in [
            ("the", 1),
            ("and", 1),
            ("you", 1),
            ("thanks", 1),
            ("please", 1),
            ("gonna", 1),
            ("wanna", 1),
            ("lol", 1),
            ("sorry", 1),
            ("hello", 1),
            ("ok", 2),
            ("okay", 2),
            ("yeah", 2),
        ] {
            assert!(place(w).is_some_and(|p| p <= at), "{w} at {:?}, not within {at}", place(w));
        }
    }

    /// Words only Project Night Sky's own list has rank among the common ones, so book
    /// words on the same keys don't keep them out of the bar.
    #[test]
    fn own_words_rank_among_the_common_ones() {
        for w in ["lol", "idk", "info"] {
            assert_eq!(place(w), Some(1), "{w}");
        }
        for w in ["thx", "pdf", "dvd"] {
            assert!(place(w).is_some(), "{w} in the bar");
        }
        let rank = &lexicon().rank;
        assert!(rank["info"] < rank["loan"] && rank["the"] < rank["info"], "own words after the first thousand");
    }

    /// Names, brands and short forms are known whole words, but come after the
    /// common words on the same keys, never instead of them.
    #[test]
    fn names_come_after_the_common_words() {
        for (w, after) in [("ebay", "baby"), ("wed", "web"), ("sony", "snow"), ("etc", "ate"), ("intel", "hotel")] {
            assert_eq!(place(after), Some(1), "{after}");
            assert!(place(w).is_some_and(|p| p > 1), "{w} after {after}");
        }
        for w in ["facebook", "whatsapp", "microsoft", "linux", "united", "accessories"] {
            assert_eq!(place(w), Some(1), "{w}");
        }
        let common = COMMON.lines().count();
        assert!(NAMES.split_whitespace().all(|w| lexicon().rank.get(w).is_some_and(|r| *r >= common || COMMON.lines().any(|c| c == w))));
    }

    /// People's names and places are known, after every common word, brand and
    /// short form, so on shared keys the common word still comes first.
    #[test]
    fn people_and_places_come_after_every_common_word() {
        for w in ["london", "texas", "mumbai", "nagpur", "pune", "tokyo", "sarah", "smith", "chris"] {
            assert!(place(w).is_some(), "{w} in the bar");
        }
        // Known, but three commoner words share their keys (join grip grin).
        let rank = &lexicon().rank;
        for w in ["john", "paris", "emma", "garcia"] {
            assert!(rank.contains_key(w) && place(w).is_none(), "{w} known, not in the bar until typed");
        }
        let before = COMMON.split_whitespace().chain(WORDS.split_whitespace()).chain(NAMES.split_whitespace());
        let last = before.filter_map(|w| rank.get(w)).max().copied().unwrap_or_default();
        assert!(PEOPLE_PLACES.lines().all(|w| rank.get(w).is_some_and(|r| *r > last)), "a name ranks among the common words");
        let notices = include_str!("../../../THIRD-PARTY-NOTICES.md");
        let row = notices.lines().find(|l| l.starts_with("| people-places.txt")).expect("a row for the names");
        assert!(row.contains("GeoNames") && row.contains("CC BY 4.0") && row.contains("Census Bureau"), "{row}");
    }

    /// Project Night Sky is to be sold, so the word list it ships has to allow that, and
    /// the notices have to say where it's from.
    #[test]
    fn the_common_words_may_be_sold() {
        let notices = include_str!("../../../THIRD-PARTY-NOTICES.md");
        let row = notices.lines().find(|l| l.starts_with("| english-10k.txt")).expect("a row for the word list");
        assert!(row.contains("CC BY 3.0") && !row.contains("commercial"), "{row}");
    }

    #[test]
    fn words_come_out_whole_and_space_puts_them_in() {
        let mut t = Typing::new(Memory::default(), true, 0);
        let mut now = 0;
        // c-a-n on abcdef, abcdef, mnopqr.
        assert!(typed(&mut t, &[A, A, M], &mut now).is_empty(), "nothing goes in before Space");
        assert_eq!(t.view().word, "Can", "a sentence starts with a capital");
        assert_eq!(typed(&mut t, &[Press::Space], &mut now), vec![text("Can ")]);
        assert_eq!(t.memory.counts.get("can"), Some(&1));
    }

    #[test]
    fn delete_after_space_brings_the_word_back_and_unlearns_it() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        typed(&mut t, &[S, G, A, Press::Space], &mut now);
        assert_eq!(t.text, "the ");
        let fx = typed(&mut t, &[Press::Delete], &mut now);
        assert_eq!(fx, backspaces(4));
        assert_eq!(t.view().word, "the");
        assert!(t.memory.counts.is_empty());
    }

    #[test]
    fn space_twice_ends_the_sentence_and_turning_picks_the_mark() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        let fx = typed(&mut t, &[S, G, A, Press::Space, Press::Space], &mut now);
        assert_eq!(fx, [text("the "), Action::Keys(vec![BACKSPACE]), text(". ")]);
        t.turn(true, false, now);
        t.turn(true, false, now);
        assert_eq!(t.text, "the? ");
        let fx = t.take_actions();
        assert_eq!(fx, [Action::Keys(vec![BACKSPACE]), Action::Keys(vec![BACKSPACE]), text(", "), Action::Keys(vec![BACKSPACE]), Action::Keys(vec![BACKSPACE]), text("? ")]);
        // The next word starts a sentence.
        typed(&mut t, &[S, G, A], &mut now);
        assert_eq!(t.view().word, "The");
    }

    #[test]
    fn any_word_can_be_spelled_in_letters() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        // akash: a k a s h, keys abcdef ghijkl abcdef st ghijkl.
        typed(&mut t, &[A, G, A, S, G], &mut now);
        // Into letters: the caret after the first letter, which turning then changes.
        t.click(now);
        assert_eq!(t.view().caret, Some(1));
        for (i, wanted) in "akash".chars().enumerate() {
            t.cursor = i + 1;
            t.picked = true;
            while t.token[i].ch != wanted {
                t.step_char(1);
            }
        }
        assert_eq!(t.view().word, "akash");
        assert_eq!(typed(&mut t, &[Press::Space], &mut now), vec![text("akash ")]);
        // Now it comes out whole.
        typed(&mut t, &[A, G, A, S, G], &mut now);
        assert_eq!(t.view().word, "akash");
    }

    #[test]
    fn numbers_and_signs_last_until_space() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        // Double click: the layer bar; turn to 123; Space takes it.
        t.click(now);
        t.click(now + 100);
        assert_eq!(t.view().bar_kind, BarKind::Layers);
        t.turn(true, false, now);
        t.turn(true, false, now);
        now += 1000;
        typed(&mut t, &[Press::Space], &mut now);
        assert_eq!(t.view().layer, "123");
        // 5:30 — 456 turned once, the : key, 123 turned twice, the 0 key.
        tap(&mut t, G, &mut now);
        t.turn(true, false, now);
        tap(&mut t, U, &mut now);
        tap(&mut t, A, &mut now);
        t.turn(true, false, now);
        t.turn(true, false, now);
        tap(&mut t, S, &mut now);
        assert_eq!(t.view().word, "5:30");
        assert_eq!(typed(&mut t, &[Press::Space], &mut now), vec![text("5:30 ")]);
        assert_eq!(t.view().layer, "abc");
        assert!(t.memory.counts.is_empty(), "numbers are not learned");
    }

    #[test]
    fn the_caret_reaches_before_the_first_letter() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        typed(&mut t, &[A, G, A, S, G], &mut now);
        t.click(now);
        now += 1000;
        // Delete the first letter, put another there.
        typed(&mut t, &[Press::Delete], &mut now);
        assert_eq!(t.cursor, 0);
        tap(&mut t, M, &mut now);
        assert_eq!(t.cursor, 1);
        assert_eq!(t.token.len(), 5);
        assert_eq!(t.token[0].key, 2);
    }

    #[test]
    fn a_held_key_is_a_capital_and_letters_set_the_case_exactly() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        // Hold the m: Main.
        now += 100;
        t.key_down(M, now);
        now += CAPITAL_HOLD_MS + 10;
        assert!(t.tick(now));
        t.key_up(M, now);
        typed(&mut t, &[A, G, M, Press::Space], &mut now);
        assert_eq!(t.text, "Main ");
        assert_eq!(t.memory.forms.get("main").map(String::as_str), Some("Main"));
        // Learned: main comes out as Main; in letters, a small m clears that.
        typed(&mut t, &[M, A, G, M], &mut now);
        assert_eq!(t.view().word, "Main");
        t.click(now);
        assert!(t.token[0].cap, "letters keep the learned capital");
        t.token[0].cap = false;
        now += 1000;
        typed(&mut t, &[Press::Space], &mut now);
        assert!(!t.memory.forms.contains_key("main"));
    }

    #[test]
    fn holding_space_is_enter_and_ends_typing() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        typed(&mut t, &[A, A, M], &mut now);
        now += 100;
        t.key_down(Press::Space, now);
        now += ENTER_HOLD_MS;
        assert!(t.tick(now));
        t.key_up(Press::Space, now + 50);
        assert_eq!(t.take_actions(), vec![text("can"), Action::Keys(vec![ENTER])]);
        assert!(t.closed());
    }

    #[test]
    fn delete_before_anything_typed_deletes_in_the_app() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        assert_eq!(typed(&mut t, &[Press::Delete], &mut now), backspaces(1));
        // Held: characters, then words.
        now += 100;
        t.key_down(Press::Delete, now);
        for _ in 0..12 {
            now += 300;
            t.tick(now);
        }
        let fx = t.take_actions();
        assert_eq!(fx.iter().filter(|a| **a == Action::Keys(vec![BACKSPACE])).count(), 1 + WORDS_AFTER as usize);
        assert!(fx.contains(&Action::Keys(vec![CONTROL, BACKSPACE])));
    }

    #[test]
    fn pushing_the_knob_in_and_turning_cancels_and_drops_only_the_unfinished_word() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        typed(&mut t, &[A, A, M], &mut now);
        t.key_down(Press::Space, now);
        t.key_up(Press::Space, now + 50);
        let sent = t.take_actions();
        typed(&mut t, &[A, A, M], &mut now);
        t.turn(true, true, now + 100);
        assert!(t.closed());
        assert!(!sent.is_empty(), "the first word went in");
        assert!(t.take_actions().is_empty(), "the second, unfinished, never does");
    }

    #[test]
    fn the_layer_bar_closes_typing() {
        let mut t = Typing::new(Memory::default(), false, 0);
        let mut now = 0;
        typed(&mut t, &[A, A, M], &mut now);
        t.click(now);
        t.click(now + 100);
        t.turn(false, false, now);
        assert_eq!(t.view().bar_at, Some(CLOSE));
        now += 1000;
        t.click(now);
        assert!(t.closed());
        assert_eq!(t.take_actions(), vec![text("can")]);
    }

    #[test]
    fn a_password_field_takes_letters_as_pressed_and_learns_nothing() {
        let mut t = Typing::new(Memory::default(), true, 0);
        t.set_private(true);
        assert_eq!(t.view().layer, "letters");
        let mut now = 0;
        typed(&mut t, &[A, A, M], &mut now);
        assert!(t.view().word.chars().all(|c| c.is_lowercase()), "no capital of its own");
        typed(&mut t, &[Press::Space], &mut now);
        assert_eq!(t.view().layer, "letters", "and keeps to letters");
        let (memory, changed) = t.finish();
        assert!(memory.counts.is_empty() && !changed);
    }
}
