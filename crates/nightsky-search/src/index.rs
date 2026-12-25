//! Normalising text and matching a query against each entry.

use crate::Entry;

/// How well a query matched an entry, worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Quality {
    /// Every word matched, one of them with a typo (in words of 5 letters or more).
    Typo,
    /// The query is inside the title, not at the start of a word.
    Substring,
    /// Every word starts a word of the title or of the extra words, and at
    /// least one only matched the extra words.
    Keywords,
    /// Every word starts a word of the title, or the query is the title's
    /// initials ("vsc" for Visual Studio Code).
    TitleWords,
    /// The title starts with the query.
    TitlePrefix,
    /// The query is the title.
    Exact,
}

/// Lead words that a title is also known without: "ter" starts Windows
/// Terminal as much as Terraria.
const MAKERS: [&str; 5] = ["microsoft", "windows", "google", "adobe", "mozilla"];

/// Punctuation outside ASCII that splits words.
const SPLITS: &str = "\u{2010}\u{2011}\u{2012}\u{2013}\u{2014}\u{2015}\u{2212}·•…“”„«»‹›™®©°¦§¶†‡‰′″、。，：；！？（）【】「」";

/// Apostrophes join: "Assassin's" is "assassins".
const JOINS: &str = "'\u{2018}\u{2019}\u{02BC}`´";

/// A letter with its accent taken off, lower case. `None` when it has none.
fn plain(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ğ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ř' => "r",
        'ś' | 'š' | 'ş' | 'ș' => "s",
        'ť' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        _ => return None,
    })
}

/// One word of a text: lower case, accents off, with where a capital started
/// a new part inside it ("PowerPoint" has parts "power" and "point").
struct Word {
    text: String,
    /// Byte offsets in `text` where a part starts, after the first.
    humps: Vec<usize>,
}

/// Splits text into words. Case, accents, `&` (as "and"), dashes and other
/// punctuation all fall away.
fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut word = Word { text: String::new(), humps: Vec::new() };
    // Case of the last two letters, for where a part starts.
    let (mut before, mut last) = (None::<bool>, None::<bool>);
    let mut chars = text.chars().peekable();
    let end = |word: &mut Word, out: &mut Vec<Word>| {
        if !word.text.is_empty() {
            out.push(std::mem::replace(word, Word { text: String::new(), humps: Vec::new() }));
        }
    };
    while let Some(c) = chars.next() {
        if ('\u{0300}'..='\u{036F}').contains(&c) || JOINS.contains(c) {
            continue;
        }
        if c == '&' {
            end(&mut word, &mut out);
            out.push(Word { text: "and".into(), humps: Vec::new() });
            (before, last) = (None, None);
            continue;
        }
        if c.is_whitespace() || (c.is_ascii() && !c.is_ascii_alphanumeric()) || SPLITS.contains(c) {
            end(&mut word, &mut out);
            (before, last) = (None, None);
            continue;
        }
        let upper = c.is_uppercase();
        let lower = c.is_lowercase();
        // A part starts at a capital after a small letter ("powerPoint"), or at
        // the last capital of a run when a small letter follows ("VSCode").
        let next_lower = chars.peek().is_some_and(|n| n.is_lowercase());
        let starts = !word.text.is_empty() && upper && (last == Some(false) || (last == Some(true) && before.is_some() && next_lower));
        if starts {
            word.humps.push(word.text.len());
        }
        for l in c.to_lowercase() {
            match plain(l) {
                Some(p) => word.text.push_str(p),
                None => word.text.push(l),
            }
        }
        before = last;
        last = if upper { Some(true) } else if lower { Some(false) } else { None };
    }
    end(&mut word, &mut out);
    out
}

/// Text as the search compares it: lower case, no accents, `&` as "and",
/// words split at dashes and punctuation and joined by single spaces.
/// "Café & Co-op" is "cafe and co op".
pub fn normalise(text: &str) -> String {
    words(text).into_iter().map(|w| w.text).collect::<Vec<_>>().join(" ")
}

/// The words of what's typed, as [`normalise`] has them: for a search that
/// compares them itself ([`crate::names`]).
pub(crate) fn term_words(text: &str) -> Vec<String> {
    words(text).into_iter().map(|w| w.text).collect()
}

/// Text with its case and accents off and its punctuation left, so words
/// can still be told apart in it.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !('\u{0300}'..='\u{036F}').contains(c)) {
        for l in c.to_lowercase().filter(|l| !('\u{0300}'..='\u{036F}').contains(l)) {
            match plain(l) {
                Some(p) => out.push_str(p),
                None => out.push(l),
            }
        }
    }
    out
}

/// A word ready to compare, with its letters for typo checks.
struct Term {
    text: String,
    chars: Box<[char]>,
}

impl Term {
    fn new(text: String) -> Term {
        let chars = text.chars().collect();
        Term { text, chars }
    }
}

/// Typos are only forgiven in words this long, typed and found.
const TYPO_LEN: usize = 5;

/// An entry with its text worked out once, when the index is built.
struct Prepared {
    /// The normalised title.
    title: String,
    /// The title without a maker's name in front ("terminal" for Windows Terminal).
    short: Option<String>,
    /// The title's words, and the parts of words with capitals inside.
    title_terms: Vec<Term>,
    /// The extra words.
    keywords: Vec<Term>,
    /// The first letters of the title's parts ("vsc", "wt", "mpp").
    initials: String,
    /// The same without the maker ("pp" for Microsoft PowerPoint).
    short_initials: Option<String>,
}

impl Prepared {
    fn new(entry: &Entry) -> Prepared {
        let title_words = words(&entry.title);
        let title = title_words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        let maker = title_words.len() > 1 && MAKERS.contains(&title_words[0].text.as_str());
        let short = maker.then(|| title_words[1..].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
        let mut initials = String::new();
        let mut title_terms = Vec::new();
        let mut first_initials = 0;
        for (i, w) in title_words.iter().enumerate() {
            let mut starts = vec![0];
            starts.extend(&w.humps);
            for (n, &s) in starts.iter().enumerate() {
                initials.extend(w.text[s..].chars().next());
                if starts.len() > 1 {
                    let e = starts.get(n + 1).copied().unwrap_or(w.text.len());
                    title_terms.push(Term::new(w.text[s..e].to_string()));
                }
            }
            title_terms.push(Term::new(w.text.clone()));
            if i == 0 {
                first_initials = initials.len();
            }
        }
        let short_initials = maker.then(|| initials[first_initials..].to_string());
        let keywords = words(&entry.words).into_iter().map(|w| Term::new(w.text)).collect();
        Prepared { title, short, title_terms, keywords, initials, short_initials }
    }

    /// How well this entry answers the query, or `None` when it doesn't.
    fn quality(&self, q: &Query) -> Option<Quality> {
        let short = self.short.as_deref();
        if self.title == q.text || short == Some(q.text.as_str()) {
            return Some(Quality::Exact);
        }
        if self.title.starts_with(&q.text) || short.is_some_and(|s| s.starts_with(&q.text)) {
            return Some(Quality::TitlePrefix);
        }
        if q.compact.len() >= 2 && (self.initials.starts_with(&q.compact) || self.short_initials.as_deref().is_some_and(|i| i.starts_with(&q.compact))) {
            return Some(Quality::TitleWords);
        }
        let mut worst = Quality::TitleWords;
        for t in &q.terms {
            worst = worst.min(self.term(t)?);
        }
        Some(worst)
    }

    /// How well one typed word matches.
    fn term(&self, t: &Term) -> Option<Quality> {
        if self.title_terms.iter().any(|w| w.text.starts_with(&t.text)) {
            return Some(Quality::TitleWords);
        }
        if self.keywords.iter().any(|w| w.text.starts_with(&t.text)) {
            return Some(Quality::Keywords);
        }
        if t.chars.len() >= 3 && self.title.contains(&t.text) {
            return Some(Quality::Substring);
        }
        if t.chars.len() >= TYPO_LEN && self.title_terms.iter().chain(&self.keywords).any(|w| near(&t.chars, &w.chars)) {
            return Some(Quality::Typo);
        }
        None
    }
}

/// Whether a typed word is one typo from a word, or from how that word
/// starts: a letter missing, added, changed, or two swapped.
fn near(typed: &[char], word: &[char]) -> bool {
    if word.len() < TYPO_LEN {
        return false;
    }
    let n = typed.len();
    one_edit(typed, word) || [n.saturating_sub(1), n, n + 1].into_iter().filter(|&l| l >= TYPO_LEN && l < word.len()).any(|l| one_edit(typed, &word[..l]))
}

/// Whether two words are at most one edit apart (a swap of two letters side
/// by side counts as one).
fn one_edit(a: &[char], b: &[char]) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let Some(i) = a.iter().zip(b).position(|(x, y)| x != y) else {
        return true;
    };
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Equal => a[i + 1..] == b[i + 1..] || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..]),
        std::cmp::Ordering::Less => a[i..] == b[i + 1..],
        std::cmp::Ordering::Greater => a[i + 1..] == b[i..],
    }
}

/// The typed text, worked out once per query.
pub(crate) struct Query {
    text: String,
    compact: String,
    terms: Vec<Term>,
}

impl Query {
    pub(crate) fn new(text: &str) -> Query {
        let words: Vec<String> = words(text).into_iter().map(|w| w.text).collect();
        Query { text: words.join(" "), compact: words.concat(), terms: words.into_iter().map(Term::new).collect() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
}

/// Everything Start can find, ready to query.
pub struct Index {
    pub(crate) entries: Vec<Entry>,
    prepared: Vec<Prepared>,
    /// Each entry's launches through Start, decayed to now.
    pub(crate) uses: Vec<f64>,
    /// Whether each entry is an app with a window open.
    pub(crate) running: Vec<bool>,
}

impl Index {
    pub fn build(entries: Vec<Entry>) -> Index {
        let prepared = entries.iter().map(Prepared::new).collect();
        let n = entries.len();
        Index { entries, prepared, uses: vec![0.0; n], running: vec![false; n] }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Each entry that matches the query, with how well, in no order.
    pub(crate) fn matches(&self, q: &Query) -> Vec<(usize, Quality)> {
        self.prepared.iter().enumerate().filter_map(|(i, p)| p.quality(q).map(|m| (i, m))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    fn quality(title: &str, words: &str, query: &str) -> Option<Quality> {
        Prepared::new(&Entry::new(Kind::App, title, "t").words(words)).quality(&Query::new(query))
    }

    #[test]
    fn normalising_folds_case_accents_and_punctuation() {
        assert_eq!(normalise("Café"), "cafe");
        assert_eq!(normalise("CAFÉ"), "cafe");
        // An accent written as its own mark after the letter.
        assert_eq!(normalise("Cafe\u{0301}"), "cafe");
        assert_eq!(normalise("Tom & Jerry"), "tom and jerry");
        assert_eq!(normalise("Tom&Jerry"), "tom and jerry");
        assert_eq!(normalise("co-op — two–part"), "co op two part");
        assert_eq!(normalise("terminal-notes.md"), "terminal notes md");
        assert_eq!(normalise("Assassin's Creed®"), "assassins creed");
        assert_eq!(normalise("Straße Øre Æsir"), "strasse ore aesir");
        assert_eq!(normalise("  lots   of\tspace  "), "lots of space");
        assert_eq!(normalise("Notepad++"), "notepad");
        assert_eq!(normalise(""), "");
        // Scripts without capitals pass through whole.
        assert_eq!(normalise("मराठी शब्द"), "मराठी शब्द");
    }

    #[test]
    fn the_quality_ladder() {
        assert_eq!(quality("Steam", "", "steam"), Some(Quality::Exact));
        assert_eq!(quality("Steam", "", "STEAM"), Some(Quality::Exact));
        assert_eq!(quality("Steam", "", "ste"), Some(Quality::TitlePrefix));
        assert_eq!(quality("Windows Terminal", "", "terminal"), Some(Quality::Exact));
        assert_eq!(quality("Windows Terminal", "", "ter"), Some(Quality::TitlePrefix));
        assert_eq!(quality("Windows Terminal", "", "windows t"), Some(Quality::TitlePrefix));
        assert_eq!(quality("Windows Terminal", "", "term win"), Some(Quality::TitleWords));
        assert_eq!(quality("Visual Studio Code", "", "studio"), Some(Quality::TitleWords));
        assert_eq!(quality("Visual Studio Code", "vscode editor", "editor"), Some(Quality::Keywords));
        assert_eq!(quality("Visual Studio Code", "vscode editor", "code editor"), Some(Quality::Keywords));
        assert_eq!(quality("Microsoft PowerPoint", "", "point"), Some(Quality::TitleWords));
        assert_eq!(quality("Notepad", "", "pad"), Some(Quality::Substring));
        assert_eq!(quality("Notepad", "", "pa"), None);
        assert_eq!(quality("Notepad", "", "calc"), None);
        // Every word typed must match.
        assert_eq!(quality("Windows Terminal", "", "term notes"), None);
    }

    #[test]
    fn initials() {
        assert_eq!(quality("Visual Studio Code", "", "vsc"), Some(Quality::TitleWords));
        assert_eq!(quality("Visual Studio Code", "", "vs"), Some(Quality::TitleWords));
        assert_eq!(quality("Windows Terminal", "", "wt"), Some(Quality::TitleWords));
        assert_eq!(quality("Microsoft PowerPoint", "", "mpp"), Some(Quality::TitleWords));
        assert_eq!(quality("Microsoft PowerPoint", "", "pp"), Some(Quality::TitleWords));
        assert_eq!(quality("VSCodium", "", "vsc"), Some(Quality::TitlePrefix));
        assert_eq!(quality("VSCode", "", "code"), Some(Quality::TitleWords));
        // One letter is too few to be initials.
        assert_eq!(quality("Windows Terminal", "", "w"), Some(Quality::TitlePrefix));
        assert_eq!(quality("Visual Studio Code", "", "x"), None);
    }

    #[test]
    fn one_typo_in_long_words() {
        // A letter missing, added, changed, or two swapped.
        assert_eq!(quality("Windows Terminal", "", "termnal"), Some(Quality::Typo));
        assert_eq!(quality("Windows Terminal", "", "terminnal"), Some(Quality::Typo));
        assert_eq!(quality("Windows Terminal", "", "terninal"), Some(Quality::Typo));
        assert_eq!(quality("Windows Terminal", "", "temrinal"), Some(Quality::Typo));
        // On the way to the word.
        assert_eq!(quality("Windows Terminal", "", "temrin"), Some(Quality::Typo));
        assert_eq!(quality("Spotify", "", "sptoify"), Some(Quality::Typo));
        assert_eq!(quality("Visual Studio Code", "", "studoi"), Some(Quality::Typo));
        // Two typos are too many.
        assert_eq!(quality("Windows Terminal", "", "tremnal"), None);
        // Five letters is long enough; four is not.
        assert_eq!(quality("Steam", "", "stema"), Some(Quality::Typo));
        assert_eq!(quality("Slack", "", "slcak"), Some(Quality::Typo));
        assert_eq!(quality("Zoom", "", "zoon"), None);
        assert_eq!(quality("Mail", "", "maill"), None);
        // A typo in one word and a clean match in another.
        assert_eq!(quality("Windows Terminal", "", "windows termnal"), Some(Quality::Typo));
    }

    #[test]
    fn one_edit_apart() {
        let w = |s: &str| s.chars().collect::<Vec<_>>();
        assert!(one_edit(&w("abcde"), &w("abcde")));
        assert!(one_edit(&w("abcde"), &w("abxde")));
        assert!(one_edit(&w("abcde"), &w("abde")));
        assert!(one_edit(&w("abde"), &w("abcde")));
        assert!(one_edit(&w("abcde"), &w("bacde")));
        assert!(one_edit(&w("abcde"), &w("abced")));
        assert!(!one_edit(&w("abcde"), &w("badce")));
        assert!(!one_edit(&w("abcde"), &w("abc")));
        assert!(!one_edit(&w("abcde"), &w("xbcdy")));
    }

    #[test]
    fn the_index_finds_every_match() {
        let index = Index::build(vec![
            Entry::new(Kind::Game, "Terraria", "game:105600"),
            Entry::new(Kind::File, "terminal-notes.md", "C:\notes\terminal-notes.md"),
            Entry::new(Kind::App, "Windows Terminal", "Microsoft.WindowsTerminal"),
            Entry::new(Kind::Setting, "Notepad", "x"),
        ]);
        let mut found = index.matches(&Query::new("ter"));
        found.sort();
        assert_eq!(found, [(0, Quality::TitlePrefix), (1, Quality::TitlePrefix), (2, Quality::TitlePrefix)]);
        assert_eq!(index.matches(&Query::new("term notes")), [(1, Quality::TitleWords)]);
        assert!(index.matches(&Query::new("qwzx")).is_empty());
        assert!(Query::new("  - ").is_empty());
    }
}
