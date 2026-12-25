//! Colouring code, simply: comments, strings, numbers and the words a
//! language keeps for itself. One pass over the lines, made for a few
//! thousand of them, with the same small rules for languages that look alike.

use crate::kind::Lang;

/// What a piece of code is, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Word,
    Text,
    Number,
    Note,
    /// A key, a tag, a section's name.
    Name,
}

/// A piece of a line: where it starts and ends in letters (UTF-16, as
/// DirectWrite counts), and its tone. Plain pieces aren't listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub from: u32,
    pub to: u32,
    pub tone: Tone,
}

const WORDS: &[&str] = &[
    "abstract", "and", "as", "async", "await", "begin", "bool", "boolean", "break", "case", "catch", "char", "class", "const", "continue", "crate", "def", "default", "defer", "del", "do", "double", "elif", "else", "end", "enum", "except", "export", "extends", "extern", "false", "final", "finally", "float", "fn",
    "for", "foreach", "from", "func", "function", "go", "goto", "if", "impl", "implements", "import", "in", "include", "inline", "instanceof", "int", "interface", "is", "lambda", "let", "local", "long", "loop", "match", "mod", "move", "mut", "namespace", "new", "nil", "none", "not", "null", "operator", "or",
    "override", "package", "param", "pass", "private", "protected", "pub", "public", "raise", "ref", "return", "self", "short", "signed", "sizeof", "static", "string", "struct", "super", "switch", "template", "then", "this", "throw", "trait", "true", "try", "type", "typedef", "typeof", "undefined", "union",
    "unsafe", "unsigned", "until", "use", "using", "var", "virtual", "void", "volatile", "when", "where", "while", "with", "yield",
];
const SQL: &[&str] = &[
    "alter", "and", "as", "asc", "between", "by", "case", "create", "delete", "desc", "distinct", "drop", "else", "end", "exists", "foreign", "from", "full", "group", "having", "in", "index", "inner", "insert", "into", "is", "join", "key", "left", "like", "limit", "not", "null", "on", "or", "order", "outer",
    "primary", "references", "right", "select", "set", "table", "then", "union", "unique", "update", "values", "view", "when", "where", "with",
];

/// What a line leaves open for the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Open {
    #[default]
    Nothing,
    /// A block comment.
    Note,
    /// Text in this quote, over many lines (`` ` `` or three of a kind).
    Text(char, bool),
}

/// The pieces of one line, and what it leaves open. `open` is what the line
/// before left.
pub fn line(text: &str, lang: Lang, open: Open) -> (Vec<Piece>, Open) {
    if lang == Lang::Plain {
        return (Vec::new(), Open::Nothing);
    }
    let c: Vec<char> = text.chars().collect();
    let has = |i: usize, s: &str| s.chars().enumerate().all(|(k, x)| c.get(i + k) == Some(&x));
    let mut out: Vec<(usize, usize, Tone)> = Vec::new();
    let mut open = open;
    let mut i = 0;
    let (note_from, note_to) = if lang == Lang::Tags { ("<!--", "-->") } else { ("/*", "*/") };
    let blocks = matches!(lang, Lang::Braces | Lang::Tags | Lang::Json);
    let mut in_tag = false;
    while i < c.len() {
        match open {
            Open::Note => {
                let end = (i..c.len()).find(|&k| has(k, note_to)).map(|k| k + note_to.len());
                out.push((i, end.unwrap_or(c.len()), Tone::Note));
                if let Some(e) = end {
                    open = Open::Nothing;
                    i = e;
                    continue;
                }
                break;
            }
            Open::Text(q, three) => {
                let close: String = std::iter::repeat_n(q, if three { 3 } else { 1 }).collect();
                let mut k = i;
                while k < c.len() && !has(k, &close) {
                    k += if c[k] == '\\' { 2 } else { 1 };
                }
                let done = k < c.len();
                let end = if done { k + close.len() } else { c.len() };
                out.push((i, end, Tone::Text));
                if done {
                    open = Open::Nothing;
                }
                i = end;
                continue;
            }
            Open::Nothing => {}
        }
        let at = c[i];
        let first = c[..i].iter().all(|x| x.is_whitespace());
        if blocks && has(i, note_from) {
            open = Open::Note;
            continue;
        }
        let rest_is_note = match lang {
            Lang::Braces | Lang::Json => has(i, "//"),
            Lang::Hash => at == '#' && (i == 0 || c[i - 1].is_whitespace()),
            Lang::Dashes => has(i, "--"),
            Lang::Ini => first && (at == ';' || at == '#'),
            Lang::Tags | Lang::Plain => false,
        };
        if rest_is_note {
            out.push((i, c.len(), Tone::Note));
            break;
        }
        if lang == Lang::Tags && !in_tag {
            if at == '<' {
                in_tag = true;
                let end = (i + 1..c.len()).find(|&k| !(c[k].is_alphanumeric() || "/!?:-_.".contains(c[k]))).unwrap_or(c.len());
                out.push((i, end, Tone::Name));
                i = end;
            } else {
                i += 1;
            }
            continue;
        }
        if lang == Lang::Tags && at == '>' {
            in_tag = false;
            out.push((i, i + 1, Tone::Name));
            i += 1;
            continue;
        }
        if lang == Lang::Ini && first && at == '[' {
            out.push((i, c.len(), Tone::Name));
            break;
        }
        let quote = at == '"' || at == '`' && lang == Lang::Braces || at == '\'' && !(i > 0 && c[i - 1].is_alphanumeric()) && !lifetime(&c, i);
        if at == '\'' && !quote {
            // A lifetime's name isn't a word of the language.
            i += 1;
            while i < c.len() && c[i].is_alphanumeric() {
                i += 1;
            }
            continue;
        }
        if quote && lang != Lang::Ini {
            let three = at != '`' && lang == Lang::Hash && c.get(i + 1) == Some(&at) && c.get(i + 2) == Some(&at);
            let skip = if three { 3 } else { 1 };
            let mut k = i + skip;
            let close: String = std::iter::repeat_n(at, skip).collect();
            while k < c.len() && !has(k, &close) {
                k += if c[k] == '\\' { 2 } else { 1 };
            }
            let done = k < c.len();
            let end = if done { k + skip } else { c.len() };
            // A name before a colon is a key.
            let key = matches!(lang, Lang::Json) && c[end..].iter().find(|x| !x.is_whitespace()) == Some(&':');
            out.push((i, end, if key { Tone::Name } else { Tone::Text }));
            if !done && (three || at == '`') {
                open = Open::Text(at, three);
            }
            i = end;
            continue;
        }
        if at.is_ascii_digit() {
            let end = (i + 1..c.len()).find(|&k| !(c[k].is_ascii_alphanumeric() || c[k] == '_' || c[k] == '.' && c.get(k + 1).is_some_and(char::is_ascii_digit))).unwrap_or(c.len());
            out.push((i, end, Tone::Number));
            i = end;
            continue;
        }
        if at.is_alphabetic() || at == '_' {
            let end = (i + 1..c.len()).find(|&k| !(c[k].is_alphanumeric() || c[k] == '_' || c[k] == '-' && matches!(lang, Lang::Tags))).unwrap_or(c.len());
            let word: String = c[i..end].iter().collect();
            let mut after = c[end..].iter().skip_while(|x| x.is_whitespace());
            let next = after.next();
            // Compared, not set.
            let twice = after.next() == Some(&'=');
            let key = match lang {
                Lang::Hash => first && matches!(next, Some(':' | '=')) && !twice,
                Lang::Ini => first && next == Some(&'='),
                _ => false,
            };
            let kept = match lang {
                Lang::Dashes => SQL.contains(&word.to_lowercase().as_str()) || WORDS.contains(&word.as_str()),
                Lang::Tags | Lang::Ini => false,
                // Python's True, PowerShell's If.
                Lang::Hash => WORDS.contains(&word.to_lowercase().as_str()),
                _ => WORDS.contains(&word.as_str()),
            };
            if kept || key {
                out.push((i, end, if key { Tone::Name } else { Tone::Word }));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    // From letters to UTF-16 units.
    let mut units = Vec::with_capacity(c.len() + 1);
    let mut n = 0u32;
    for x in &c {
        units.push(n);
        n += x.len_utf16() as u32;
    }
    units.push(n);
    let end = c.len();
    (out.into_iter().map(|(a, b, tone)| Piece { from: units[a.min(end)], to: units[b.min(end)], tone }).collect(), open)
}

/// Whether the apostrophe at `i` starts a Rust lifetime, not a text.
fn lifetime(c: &[char], i: usize) -> bool {
    let end = (i + 1..c.len()).find(|&k| !(c[k].is_alphanumeric() || c[k] == '_')).unwrap_or(c.len());
    let name = end - i - 1;
    // By itself on its line it's one too, as a text would end.
    name > 0 && c.get(end) != Some(&'\'') && (i > 0 && "&<".contains(c[i - 1]) || (name == 1 || c[i + 1..end].iter().collect::<String>() == "static") && !c[end..].contains(&'\''))
}

/// JSON written on one line, as it reads best: a thing a line, two spaces
/// in, in its own order. None when it's laid out already or isn't whole
/// JSON, and it's shown as it is.
pub fn tidy_json(text: &str) -> Option<String> {
    if text.trim().lines().count() > 3 || serde_json::from_str::<serde_json::Value>(text).is_err() {
        return None;
    }
    let mut out = String::with_capacity(text.len() * 2);
    let (mut deep, mut in_text, mut escaped) = (0usize, false, false);
    let mut chars = text.chars().peekable();
    let line = |out: &mut String, deep: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", deep));
    };
    while let Some(c) = chars.next() {
        if in_text {
            out.push(c);
            in_text = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' => {
                in_text = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                while chars.next_if(|x| x.is_whitespace()).is_some() {}
                if let Some(end) = chars.next_if(|x| matches!(x, '}' | ']')) {
                    out.push(end);
                } else {
                    deep += 1;
                    line(&mut out, deep);
                }
            }
            '}' | ']' => {
                deep = deep.saturating_sub(1);
                line(&mut out, deep);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, deep);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Some(out)
}

/// Cuts `text` into rows of at most `most` letters, at a space where there's
/// one: where each row starts and ends, in bytes.
pub fn rows(text: &str, most: usize) -> Vec<(usize, usize)> {
    let most = most.max(8);
    let mut out = Vec::new();
    let (mut start, mut n, mut space) = (0, 0, None);
    for (at, c) in text.char_indices() {
        if n == most {
            let cut = space.filter(|s| *s > start).unwrap_or(at);
            out.push((start, cut));
            start = cut;
            n = text[start..at].chars().count();
            space = None;
        }
        n += 1;
        if c == ' ' {
            space = Some(at + 1);
        }
    }
    out.push((start, text.len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tones(text: &str, lang: Lang) -> Vec<(String, Tone)> {
        let units: Vec<u16> = text.encode_utf16().collect();
        line(text, lang, Open::Nothing).0.iter().map(|p| (String::from_utf16_lossy(&units[p.from as usize..p.to as usize]), p.tone)).collect()
    }

    fn t(s: &str, tone: Tone) -> (String, Tone) {
        (s.into(), tone)
    }

    #[test]
    fn code_is_coloured() {
        assert_eq!(tones("let x = \"a\\\"b\"; // why 1", Lang::Braces), [t("let", Tone::Word), t("\"a\\\"b\"", Tone::Text), t("// why 1", Tone::Note)]);
        assert_eq!(tones("fn f<'a>(s: &'a str) -> 0x1F", Lang::Braces), [t("fn", Tone::Word), t("0x1F", Tone::Number)]);
        assert_eq!(tones("c = 'x' + 'a long one'", Lang::Braces), [t("'x'", Tone::Text), t("'a long one'", Tone::Text)]);
        assert_eq!(tones("say('hello there', 'x')", Lang::Braces), [t("'hello there'", Tone::Text), t("'x'", Tone::Text)]);
        assert!(tones("f(a: &'static str, b: &'a T)", Lang::Braces).is_empty(), "lifetimes aren't texts");
        assert_eq!(tones("name = 3.5 # it's", Lang::Hash), [t("name", Tone::Name), t("3.5", Tone::Number), t("# it's", Tone::Note)]);
        assert_eq!(tones("SELECT a FROM b -- all", Lang::Dashes), [t("SELECT", Tone::Word), t("FROM", Tone::Word), t("-- all", Tone::Note)]);
        assert_eq!(tones("{ \"k\": \"v\", \"n\": 2 }", Lang::Json), [t("\"k\"", Tone::Name), t("\"v\"", Tone::Text), t("\"n\"", Tone::Name), t("2", Tone::Number)]);
        assert_eq!(tones("<a href=\"x\">if</a>", Lang::Tags), [t("<a", Tone::Name), t("\"x\"", Tone::Text), t(">", Tone::Name), t("</a", Tone::Name), t(">", Tone::Name)]);
        assert_eq!(tones("[part]", Lang::Ini), [t("[part]", Tone::Name)]);
        assert!(tones("let x = 1", Lang::Plain).is_empty());
    }

    #[test]
    fn comments_and_texts_go_on_over_lines() {
        let (p, open) = line("a /* b", Lang::Braces, Open::Nothing);
        assert_eq!((p.len(), open), (1, Open::Note));
        assert_eq!(line("still", Lang::Braces, open), (vec![Piece { from: 0, to: 5, tone: Tone::Note }], Open::Note));
        assert_eq!(line("end */ if", Lang::Braces, open), (vec![Piece { from: 0, to: 6, tone: Tone::Note }, Piece { from: 7, to: 9, tone: Tone::Word }], Open::Nothing));
        let (_, open) = line("x = \"\"\"one", Lang::Hash, Open::Nothing);
        assert_eq!(open, Open::Text('"', true));
        assert_eq!(line("two\"\"\"", Lang::Hash, open).1, Open::Nothing);
        // Letters outside the first plane count as two.
        assert_eq!(line("😀 1", Lang::Braces, Open::Nothing).0, [Piece { from: 3, to: 4, tone: Tone::Number }]);
    }

    #[test]
    fn nothing_breaks_it() {
        for l in [Lang::Braces, Lang::Hash, Lang::Dashes, Lang::Tags, Lang::Ini, Lang::Json] {
            for text in ["", "'", "\"", "\\", "\"\\", "'''", "`", "<", "<!--", "/*/", "é'", "1.", "'a"] {
                for open in [Open::Nothing, Open::Note, Open::Text('"', true), Open::Text('`', false)] {
                    let n = text.encode_utf16().count() as u32;
                    assert!(line(text, l, open).0.iter().all(|p| p.from <= p.to && p.to <= n), "{l:?} {text:?}");
                }
            }
        }
    }

    #[test]
    fn long_lines_go_on_below() {
        let r = |s: &str, n: usize| rows(s, n).iter().map(|(a, b)| s[*a..*b].to_string()).collect::<Vec<_>>();
        assert_eq!(r("one two three four", 10), ["one two ", "three four"]);
        assert_eq!(r("abcdefghijklmnop", 8), ["abcdefgh", "ijklmnop"]);
        assert_eq!(r("", 10), [""]);
        assert_eq!(r("ééééééééé", 8), ["éééééééé", "é"]);
    }

    #[test]
    fn json_is_tidied() {
        assert_eq!(tidy_json("{\"a\":[1,2]}").unwrap(), "{\n  \"a\": [\n    1,\n    2\n  ]\n}");
        assert_eq!(tidy_json(r#"{"z": "a, \\\"{b", "a": {}, "n": null}"#).unwrap(), "{\n  \"z\": \"a, \\\\\\\"{b\",\n  \"a\": {},\n  \"n\": null\n}", "in its own order");
        assert!(tidy_json("{\"a\":").is_none());
        assert!(tidy_json("{\n\"a\":\n1,\n\"b\":2}").is_none(), "laid out already");
    }
}
