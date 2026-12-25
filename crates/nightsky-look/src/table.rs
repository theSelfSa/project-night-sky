//! Tables kept as text: CSV and its like, with commas, semicolons, tabs or
//! bars between. The first rows only: a preview, not a spreadsheet.

/// The rows of a table, at most `most`, and what stands between its cells.
pub fn rows(text: &str, most: usize) -> (Vec<Vec<String>>, char) {
    let between = between(text);
    let mut out = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            '\r' if !quoted && chars.peek() == Some(&'\n') => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                // A line with nothing on it isn't a row.
                if row.iter().any(|c| !c.is_empty()) {
                    out.push(std::mem::take(&mut row));
                }
                row.clear();
                if out.len() >= most {
                    return (out, between);
                }
            }
            // A cell is one line here.
            '\n' | '\r' => cell.push(' '),
            c if c == between && !quoted => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    row.push(cell);
    if row.iter().any(|c| !c.is_empty()) {
        out.push(row);
    }
    (out, between)
}

/// What stands between the cells: the one the first lines agree on most.
fn between(text: &str) -> char {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(8).collect();
    let score = |c: char| {
        let counts: Vec<usize> = lines.iter().map(|l| outside(l, c)).collect();
        let first = counts.first().copied().unwrap_or(0);
        if first == 0 { 0 } else { counts.iter().filter(|n| **n == first).count() * 100 + first.min(99) }
    };
    [',', ';', '\t', '|'].into_iter().rev().max_by_key(|c| score(*c)).unwrap_or(',')
}

/// How many of `c` a line has outside quotes.
fn outside(line: &str, c: char) -> usize {
    let mut quoted = false;
    line.chars().filter(|x| {
        quoted ^= *x == '"';
        *x == c && !quoted
    }).count()
}

/// Whether a cell reads as a number, and so stands to the right.
pub fn number(cell: &str) -> bool {
    let t = cell.trim().trim_start_matches(['-', '+', '$', '€', '£', '₹']).trim_end_matches('%');
    t.chars().any(|c| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || ".,' ".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_cells() {
        let (r, b) = rows("a,\"b, c\",d\r\n1,\"say \"\"hi\"\"\",\n\n2,3,4", 10);
        assert_eq!(b, ',');
        assert_eq!(r, [vec!["a", "b, c", "d"], vec!["1", "say \"hi\"", ""], vec!["2", "3", "4"]]);
        assert_eq!(rows("a;b;c\n1,5;2;3", 10).0[1], ["1,5", "2", "3"]);
        assert_eq!(rows("a\tb\n1\t2", 10).1, '\t');
        assert_eq!(rows("a,b\n1,2\n3,4", 2).0.len(), 2);
        assert!(rows("", 10).0.is_empty());
        assert_eq!(rows("a,\"two\nlines\"\n", 10).0, [vec!["a", "two lines"]]);
        assert_eq!(rows("a,\"never closed", 10).0, [vec!["a", "never closed"]]);
    }

    #[test]
    fn numbers_stand_right() {
        assert!(number("1,204.50") && number("-3") && number("$12") && number("45%"));
        assert!(!number("") && !number("12 May") && !number("v1") && !number("-"));
    }
}
