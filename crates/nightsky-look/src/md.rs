//! Markdown, as much as reads well in a preview: headings, paragraphs,
//! lists with boxes, quotes, code, rules, tables, and bold, italic, code and
//! links within a line. No HTML, and no picture is fetched.

/// How a piece of text within a block is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Bold,
    Italic,
    Struck,
    Code,
    Link,
}

/// A block's text, and which parts of it are styled (from, to, in UTF-16).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub text: String,
    pub styles: Vec<(u32, u32, Style)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading(u8, Words),
    Text(Words),
    /// How far in, what stands before it ("•", "3.", "☐", "☑"), its words.
    Item(u8, String, Words),
    Quote(Words),
    Code(String, Vec<String>),
    Rule,
    Table(Vec<Vec<Words>>),
}

/// The blocks of a Markdown text, at most `most`.
pub fn blocks(text: &str, most: usize) -> Vec<Block> {
    let mut lines = text.lines().peekable();
    let mut out: Vec<Block> = Vec::new();
    // The front matter some files start with isn't for reading.
    if lines.peek().is_some_and(|l| l.trim_end() == "---") {
        let rest: Vec<&str> = text.lines().skip(1).collect();
        if let Some(end) = rest.iter().position(|l| l.trim_end() == "---") {
            lines = text.lines().peekable();
            for _ in 0..end + 2 {
                lines.next();
            }
        }
    }
    let mut para = String::new();
    let mut quote = String::new();
    while let Some(line) = lines.next() {
        if out.len() >= most {
            break;
        }
        let t = line.trim();
        let deep = line.len() - line.trim_start().len();
        let fence = ["```", "~~~"].into_iter().find(|f| t.starts_with(f));
        let quoted = t.strip_prefix('>').filter(|_| para.is_empty());
        if quoted.is_none() && !quote.is_empty() {
            out.push(Block::Quote(words(quote.trim())));
            quote.clear();
        }
        let starts = fence.is_some() || t.is_empty() || heading(t).is_some() || rule(t) || quoted.is_some() || item(t).is_some() || t.starts_with("<!--") || t.starts_with('|');
        if starts && !para.is_empty() {
            // A line of = or - under a paragraph makes it a heading.
            if rule(t) && t.starts_with('-') {
                out.push(Block::Heading(2, words(&std::mem::take(&mut para))));
                continue;
            }
            out.push(Block::Text(words(&std::mem::take(&mut para))));
        }
        if let Some(f) = fence {
            let lang = t[3..].trim_start_matches(['`', '~']).trim().to_lowercase();
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim().starts_with(f) {
                    break;
                }
                code.push(l.get(deep..).filter(|_| l.get(..deep).is_some_and(|s| s.trim().is_empty())).unwrap_or(l).to_string());
            }
            out.push(Block::Code(lang, code));
        } else if t.is_empty() {
        } else if let Some((n, rest)) = heading(t) {
            out.push(Block::Heading(n, words(rest)));
        } else if rule(t) {
            out.push(Block::Rule);
        } else if let Some(rest) = quoted {
            let rest = rest.trim();
            if rest.is_empty() {
                quote.push('\n');
            } else {
                // "[!NOTE]" is a name for the quote.
                let rest = rest.strip_prefix("[!").and_then(|r| r.strip_suffix(']')).map_or(rest.to_string(), |n| format!("**{}**\n", n.to_uppercase()));
                join(&mut quote, &rest);
            }
        } else if let Some((mark, rest)) = item(t) {
            let mut whole = rest.to_string();
            // Lines further in, right under it, are more of it.
            while let Some(next) = lines.peek() {
                let n = next.trim();
                if n.is_empty() || next.len() - next.trim_start().len() <= deep || item(n).is_some() || n.starts_with("```") || n.starts_with("~~~") {
                    break;
                }
                join(&mut whole, n);
                lines.next();
            }
            out.push(Block::Item((deep / 2).min(6) as u8, mark, words(&whole)));
        } else if t.starts_with("<!--") {
            if !t.contains("-->") {
                for l in lines.by_ref() {
                    if l.contains("-->") {
                        break;
                    }
                }
            }
        } else if t.starts_with('|') && t.len() > 1 {
            let mut rows = vec![cells(t)];
            while let Some(next) = lines.peek().map(|l| l.trim()).filter(|l| l.starts_with('|')) {
                if !next.chars().all(|c| "|-: ".contains(c)) {
                    rows.push(cells(next));
                }
                lines.next();
            }
            out.push(Block::Table(rows));
        } else if t.chars().all(|c| c == '=') && !para.is_empty() {
            out.push(Block::Heading(1, words(&std::mem::take(&mut para))));
        } else {
            join(&mut para, t);
            // Two spaces, or a backslash, at the end: the next is a line of its own.
            if line.ends_with("  ") || t.ends_with('\\') {
                para = para.trim_end_matches('\\').to_string() + "\n";
            }
        }
    }
    if !quote.is_empty() {
        out.push(Block::Quote(words(quote.trim())));
    }
    if !para.is_empty() {
        out.push(Block::Text(words(&para)));
    }
    out.truncate(most);
    out
}

fn join(to: &mut String, more: &str) {
    if !to.is_empty() && !to.ends_with('\n') {
        to.push(' ');
    }
    to.push_str(more);
}

fn heading(t: &str) -> Option<(u8, &str)> {
    let n = t.bytes().take_while(|b| *b == b'#').count();
    let rest = &t[n..];
    ((1..=6).contains(&n) && rest.starts_with(' ')).then(|| (n as u8, rest.trim().trim_end_matches('#').trim_end()))
}

fn rule(t: &str) -> bool {
    let kept: String = t.chars().filter(|c| *c != ' ').collect();
    kept.len() >= 3 && ["-", "*", "_"].iter().any(|r| kept.replace(r, "").is_empty())
}

fn item(t: &str) -> Option<(String, &str)> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| t.strip_prefix(m)) {
        let rest = rest.trim_start();
        return Some(match (rest.strip_prefix("[ ] "), rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] "))) {
            (Some(r), _) => ("☐".into(), r),
            (_, Some(r)) => ("☑".into(), r),
            _ => ("•".into(), rest),
        });
    }
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    let rest = t.get(n..)?;
    ((1..=4).contains(&n) && (rest.starts_with(". ") || rest.starts_with(") "))).then(|| (format!("{}.", &t[..n]), rest[2..].trim_start()))
}

fn cells(t: &str) -> Vec<Words> {
    t.trim_matches('|').replace("\\|", "\u{1}").split('|').map(|c| words(&c.trim().replace('\u{1}', "|"))).collect()
}

/// A line's own marks read: `**bold**`, `*italic*`, `` `code` ``,
/// `~~struck~~`, `[words](address)`, and pictures as their words.
pub fn words(text: &str) -> Words {
    let c: Vec<char> = text.chars().collect();
    let mut out = Words::default();
    let mut n = 0u32;
    read(&c, 0, c.len(), &mut out, &mut n, 0);
    out
}

fn read(c: &[char], from: usize, to: usize, out: &mut Words, n: &mut u32, deep: u8) {
    let find = |at: usize, what: &[char]| (at..(to + 1).saturating_sub(what.len())).find(|&k| c[k..k + what.len()] == *what);
    let mut i = from;
    let push = |out: &mut Words, n: &mut u32, x: char| {
        out.text.push(x);
        *n += x.len_utf16() as u32;
    };
    while i < to {
        let at = c[i];
        if at == '\\' && i + 1 < to && c[i + 1].is_ascii_punctuation() {
            push(out, n, c[i + 1]);
            i += 2;
            continue;
        }
        if at == '`' {
            let ticks = c[i..to].iter().take_while(|x| **x == '`').count();
            if let Some(end) = find(i + ticks, &vec!['`'; ticks]) {
                let start = *n;
                for x in &c[i + ticks..end] {
                    push(out, n, *x);
                }
                out.styles.push((start, *n, Style::Code));
                i = end + ticks;
                continue;
            }
        }
        // As deep as anyone writes.
        if deep < 6 {
            let alone = |k: usize| k == from || !c[k - 1].is_alphanumeric();
            let mark = if at == c.get(i + 1).copied().unwrap_or(' ') && i + 1 < to && matches!(at, '*' | '_' | '~') {
                Some((2, if at == '~' { Style::Struck } else { Style::Bold }))
            } else if matches!(at, '*' | '_') {
                Some((1, Style::Italic))
            } else {
                None
            };
            if let Some((len, style)) = mark
                && (at != '_' || alone(i))
                && c.get(i + len).is_some_and(|x| !x.is_whitespace())
                && let Some(end) = (i + len + 1..(to + 1).saturating_sub(len)).find(|&k| c[k..k + len].iter().all(|x| *x == at) && !c[k - 1].is_whitespace() && c.get(k + len).filter(|_| k + len < to).is_none_or(|x| *x != at && (at != '_' || !x.is_alphanumeric())))
            {
                let start = *n;
                read(c, i + len, end, out, n, deep + 1);
                out.styles.push((start, *n, style));
                i = end + len;
                continue;
            }
            let picture = at == '!' && c.get(i + 1) == Some(&'[');
            let open = if picture { i + 1 } else { i };
            if c[open] == '['
                && let Some(close) = closing(c, open, to)
                && c.get(close + 1) == Some(&'(')
                && let Some(end) = find(close + 2, &[')'])
            {
                let start = *n;
                read(c, open + 1, close, out, n, deep + 1);
                if !picture {
                    out.styles.push((start, *n, Style::Link));
                }
                i = end + 1;
                continue;
            }
        }
        push(out, n, at);
        i += 1;
    }
}

/// Where the bracket opened at `open` closes.
fn closing(c: &[char], open: usize, to: usize) -> Option<usize> {
    let mut deep = 0;
    for (k, x) in c.iter().enumerate().take(to).skip(open) {
        match x {
            '[' => deep += 1,
            ']' => {
                deep -= 1;
                if deep == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str) -> Words {
        Words { text: text.into(), styles: Vec::new() }
    }

    #[test]
    fn blocks_are_read() {
        let text = "---\ntitle: x\n---\n# One #\nsome\ntext  \nmore\n\n- a\n  still a\n  - [x] b\n1. c\n\n> said\n> so\n\n```rust\nlet a = 1;\n```\n---\n| h | i |\n|---|:-:|\n| 1 | 2 \\| 3 |\nUnder\n=====\n<!-- not\nshown -->\nend";
        assert_eq!(
            blocks(text, 100),
            [
                Block::Heading(1, w("One")),
                Block::Text(w("some text\nmore")),
                Block::Item(0, "•".into(), w("a still a")),
                Block::Item(1, "☑".into(), w("b")),
                Block::Item(0, "1.".into(), w("c")),
                Block::Quote(w("said so")),
                Block::Code("rust".into(), vec!["let a = 1;".into()]),
                Block::Rule,
                Block::Table(vec![vec![w("h"), w("i")], vec![w("1"), w("2 | 3")]]),
                Block::Heading(1, w("Under")),
                Block::Text(w("end")),
            ]
        );
        assert_eq!(blocks(text, 3).len(), 3);
        assert!(blocks("", 10).is_empty());
    }

    #[test]
    fn marks_within_a_line() {
        let is = |text: &str, plain: &str, styles: &[(u32, u32, Style)]| assert_eq!(words(text), Words { text: plain.into(), styles: styles.to_vec() }, "{text}");
        is("a **bold** b", "a bold b", &[(2, 6, Style::Bold)]);
        is("*it* and `a*b*`", "it and a*b*", &[(0, 2, Style::Italic), (7, 11, Style::Code)]);
        is("**a *b* c**", "a b c", &[(2, 3, Style::Italic), (0, 5, Style::Bold)]);
        is("[the docs](http://x) ![a cat](c.png)", "the docs a cat", &[(0, 8, Style::Link)]);
        is("snake_case_name 2 * 3 * 4", "snake_case_name 2 * 3 * 4", &[]);
        is("~~no~~ \\*as it is\\*", "no *as it is*", &[(0, 2, Style::Struck)]);
        is("[not a link] **open", "[not a link] **open", &[]);
        is("😀 **b**", "😀 b", &[(3, 4, Style::Bold)]);
    }

    #[test]
    fn nothing_breaks_it() {
        let bits = ["*", "**", "_", "`", "[", "](", ")", "!", "\\", "~~", "a", " ", "\n", "|", "#", "> ", "- ", "```", "é", "---"];
        let mut seed = 7u32;
        for _ in 0..4000 {
            let mut text = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                text.push_str(bits[(seed >> 16) as usize % bits.len()]);
            }
            for b in blocks(&text, 50) {
                if let Block::Text(w) | Block::Quote(w) | Block::Heading(_, w) | Block::Item(_, _, w) = b {
                    let n = w.text.encode_utf16().count() as u32;
                    assert!(w.styles.iter().all(|s| s.0 <= s.1 && s.1 <= n), "{text:?}");
                }
            }
        }
    }
}
