//! Answers worked out in the line itself: sums and unit changes.

/// An answer to what was typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// What a press copies, e.g. "6.21".
    pub value: String,
    /// The answer as shown, e.g. "6.21 mi".
    pub shown: String,
    /// What was asked, tidied, e.g. "10 km =".
    pub asked: String,
}

/// The answer when the whole of the text is a sum ("2+2", "(3 + 4) * 2",
/// "15% of 80") or a unit change ("10 km in mi", "100°F", "5 kg"). A bare
/// number is not a sum.
pub fn answer(text: &str) -> Option<Answer> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    convert(text).or_else(|| sum(text))
}

// ---- Sums ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Number(f64),
    Plus,
    Minus,
    Times,
    Divide,
    Power,
    Percent,
    Of,
    Open,
    Close,
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let token = match c {
            ' ' | '\t' => {
                i += 1;
                continue;
            }
            '0'..='9' | '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                let n: String = chars[start..i].iter().collect();
                out.push(Token::Number(n.parse().ok()?));
                continue;
            }
            '+' => Token::Plus,
            '-' | '\u{2212}' | '\u{2013}' => Token::Minus,
            '*' | 'x' | 'X' | '×' | '·' => Token::Times,
            '/' | '÷' => Token::Divide,
            '^' => Token::Power,
            '%' => Token::Percent,
            '(' | '[' => Token::Open,
            ')' | ']' => Token::Close,
            'o' | 'O' if chars.get(i + 1).is_some_and(|n| n.eq_ignore_ascii_case(&'f')) => {
                i += 1;
                Token::Of
            }
            _ => return None,
        };
        out.push(token);
        i += 1;
    }
    Some(out)
}

/// Reads tokens into a value, by the usual rules: brackets, then powers,
/// then times and divide, then plus and minus. `%` is a hundredth, and
/// "N% of M" is that share of M.
struct Reader {
    tokens: Vec<Token>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.at).copied()
    }

    fn take(&mut self, t: Token) -> bool {
        let found = self.peek() == Some(t);
        self.at += usize::from(found);
        found
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.take(Token::Plus) {
                v += self.product()?;
            } else if self.take(Token::Minus) {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.signed()?;
        loop {
            if self.take(Token::Times) {
                v *= self.signed()?;
            } else if self.take(Token::Divide) {
                let d = self.signed()?;
                if d == 0.0 {
                    return None;
                }
                v /= d;
            } else {
                return Some(v);
            }
        }
    }

    fn signed(&mut self) -> Option<f64> {
        if self.take(Token::Minus) {
            return Some(-self.signed()?);
        }
        if self.take(Token::Plus) {
            return self.signed();
        }
        self.power()
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.percent()?;
        if self.take(Token::Power) {
            return Some(base.powf(self.signed()?));
        }
        Some(base)
    }

    fn percent(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        while self.take(Token::Percent) {
            v /= 100.0;
            if self.take(Token::Of) {
                v *= self.signed()?;
            }
        }
        Some(v)
    }

    fn atom(&mut self) -> Option<f64> {
        match self.peek()? {
            Token::Number(n) => {
                self.at += 1;
                Some(n)
            }
            Token::Open => {
                self.at += 1;
                let v = self.sum()?;
                // A bracket left open at the end is closed for you, as you type.
                if !self.take(Token::Close) && self.peek().is_some() {
                    return None;
                }
                Some(v)
            }
            _ => None,
        }
    }
}

fn sum(text: &str) -> Option<Answer> {
    let tokens = tokens(text)?;
    // A sum needs something to work out: "-5" and "(5)" are only numbers.
    let worked = tokens.iter().enumerate().any(|(i, t)| match t {
        Token::Plus | Token::Minus => i > 0 && matches!(tokens[i - 1], Token::Number(_) | Token::Close | Token::Percent),
        Token::Times | Token::Divide | Token::Power | Token::Percent => true,
        _ => false,
    });
    if !worked {
        return None;
    }
    let mut reader = Reader { tokens, at: 0 };
    let v = reader.sum()?;
    if reader.at != reader.tokens.len() || !v.is_finite() {
        return None;
    }
    let value = number(v, 10);
    Some(Answer { shown: value.clone(), value, asked: format!("{text} =") })
}

/// A number as people write it: at most `digits` significant digits, no
/// trailing zeros, no "-0".
fn number(v: f64, digits: i32) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let size = v.abs().log10().floor() as i32 + 1;
    if !(-3..=15).contains(&size) {
        let s = format!("{:.*e}", (digits - 1).max(0) as usize, v);
        let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
        return format!("{}e{exp}", trim(mantissa));
    }
    let decimals = (digits - size).clamp(0, 12) as usize;
    let s = trim(&format!("{v:.decimals$}")).to_string();
    if s == "-0" { "0".into() } else { s }
}

fn trim(s: &str) -> &str {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s }
}

// ---- Units ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Km,
    Mi,
    C,
    F,
    Kg,
    Lb,
    Cm,
    In,
}

impl Unit {
    fn of(word: &str) -> Option<Unit> {
        use Unit::*;
        Some(match word.trim_start_matches('°') {
            "km" | "kms" | "kilometre" | "kilometres" | "kilometer" | "kilometers" => Km,
            "mi" | "mile" | "miles" => Mi,
            "c" | "celsius" | "centigrade" => C,
            "f" | "fahrenheit" => F,
            "kg" | "kgs" | "kilo" | "kilos" | "kilogram" | "kilograms" => Kg,
            "lb" | "lbs" | "pound" | "pounds" => Lb,
            "cm" | "cms" | "centimetre" | "centimetres" | "centimeter" | "centimeters" => Cm,
            "in" | "inch" | "inches" | "\"" => In,
            _ => return None,
        })
    }

    /// The one unit each changes to.
    fn other(self) -> Unit {
        use Unit::*;
        match self {
            Km => Mi,
            Mi => Km,
            C => F,
            F => C,
            Kg => Lb,
            Lb => Kg,
            Cm => In,
            In => Cm,
        }
    }

    fn change(self, v: f64) -> f64 {
        use Unit::*;
        match self {
            Km => v / 1.609_344,
            Mi => v * 1.609_344,
            C => v * 9.0 / 5.0 + 32.0,
            F => (v - 32.0) * 5.0 / 9.0,
            Kg => v / 0.453_592_37,
            Lb => v * 0.453_592_37,
            Cm => v / 2.54,
            In => v * 2.54,
        }
    }

    fn name(self) -> &'static str {
        use Unit::*;
        match self {
            Km => "km",
            Mi => "mi",
            C => "°C",
            F => "°F",
            Kg => "kg",
            Lb => "lb",
            Cm => "cm",
            In => "in",
        }
    }
}

fn convert(text: &str) -> Option<Answer> {
    let lower = text.to_lowercase();
    let s = lower.trim();
    let (negative, s) = match s.strip_prefix(['-', '\u{2212}']) {
        Some(rest) => (true, rest.trim_start()),
        None => (false, s),
    };
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let n: f64 = s[..end].parse().ok()?;
    let n = if negative { -n } else { n };
    // "100°f" and "100 °f" are one unit word, "10km" and "10 km" too.
    let rest = s[end..].replace('°', " °");
    let words: Vec<&str> = rest.split_whitespace().collect();
    let (from, to) = match words.as_slice() {
        [from] => (Unit::of(from)?, None),
        [from, to] => (Unit::of(from)?, Some(Unit::of(to)?)),
        [from, "in" | "to" | "as" | "into" | "=", to] => (Unit::of(from)?, Some(Unit::of(to)?)),
        _ => return None,
    };
    if to.is_some_and(|to| to != from.other()) {
        return None;
    }
    let to = from.other();
    let v = from.change(n);
    if !v.is_finite() {
        return None;
    }
    let value = trim(&format!("{v:.2}")).to_string();
    let value = if value == "-0" { "0".to_string() } else { value };
    let space = |u: Unit| if matches!(u, Unit::C | Unit::F) { "" } else { " " };
    Some(Answer {
        shown: format!("{value}{}{}", space(to), to.name()),
        asked: format!("{}{}{} =", number(n, 10), space(from), from.name()),
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> Option<String> {
        answer(text).map(|a| a.shown)
    }

    #[test]
    fn sums() {
        let table = [
            ("2+2", "4"),
            ("2 + 2", "4"),
            ("10 - 4 - 3", "3"),
            ("2 + 3 * 4", "14"),
            ("(2 + 3) * 4", "20"),
            ("[2 + 3] x 4", "20"),
            ("2 × 3 ÷ 4", "1.5"),
            ("7 / 2", "3.5"),
            ("1/3", "0.3333333333"),
            ("2^10", "1024"),
            ("2^3^2", "512"),
            ("-2^2", "-4"),
            ("-3 + 5", "2"),
            ("3 * -2", "-6"),
            ("0.1 + 0.2", "0.3"),
            (".5 * 4", "2"),
            ("50%", "0.5"),
            ("15% of 80", "12"),
            ("15 % OF 80", "12"),
            ("20% of (100 + 50)", "30"),
            ("200 * 5%", "10"),
            ("(1 + 2", "3"),
            ("1e3", ""),
            ("12345678 * 9", "111111102"),
            ("1 - 1", "0"),
            ("-1 * 0", "0"),
            ("10 / 3 * 3", "10"),
        ];
        for (typed, want) in table {
            let got = shown(typed).unwrap_or_default();
            assert_eq!(got, want, "typed {typed:?}");
        }
        assert_eq!(answer("2+2").unwrap(), Answer { value: "4".into(), shown: "4".into(), asked: "2+2 =".into() });
    }

    #[test]
    fn not_sums() {
        for typed in ["", "  ", "2", "-5", "(5)", "+5", "1/0", "2 +", "* 3", "2 3", "1.2.3 + 1", "steam", "2+2 apples", "x", "of", "50% of", "() + 1", "(1+2))"] {
            assert_eq!(answer(typed), None, "typed {typed:?}");
        }
    }

    #[test]
    fn big_and_small_numbers() {
        assert_eq!(shown("10^20").unwrap(), "1e20");
        assert_eq!(shown("1 / 10^9").unwrap(), "1e-9");
        assert_eq!(shown("1 / 8").unwrap(), "0.125");
        assert_eq!(shown("123456789 * 1000").unwrap(), "123456789000");
        assert_eq!(shown("10^400"), None);
    }

    #[test]
    fn unit_changes() {
        let table = [
            ("10 km in mi", "6.21 mi"),
            ("10km to miles", "6.21 mi"),
            ("10 km", "6.21 mi"),
            ("26.2 miles in km", "42.16 km"),
            ("1 mi", "1.61 km"),
            ("100°F", "37.78°C"),
            ("100 f", "37.78°C"),
            ("37 °C in °F", "98.6°F"),
            ("37c", "98.6°F"),
            ("-40 c", "-40°F"),
            ("0 celsius to fahrenheit", "32°F"),
            ("5 kg", "11.02 lb"),
            ("150 lbs in kg", "68.04 kg"),
            ("2.54 cm", "1 in"),
            ("12 inches = cm", "30.48 cm"),
            ("6 in cm", "15.24 cm"),
            ("180 cm in in", "70.87 in"),
            ("32 F", "0°C"),
        ];
        for (typed, want) in table {
            assert_eq!(shown(typed).unwrap_or_default(), want, "typed {typed:?}");
        }
        let a = answer("10 km in mi").unwrap();
        assert_eq!((a.value.as_str(), a.asked.as_str()), ("6.21", "10 km ="));
        assert_eq!(answer("100°F").unwrap().asked, "100°F =");
    }

    #[test]
    fn not_unit_changes() {
        for typed in ["km", "10 km in kg", "10 km in km", "10 parsecs", "10 km please now", "5 in", "five km", "10 km to"] {
            let got = answer(typed);
            // "5 in" is 5 inches.
            if typed == "5 in" {
                assert_eq!(got.unwrap().shown, "12.7 cm");
            } else {
                assert_eq!(got, None, "typed {typed:?}");
            }
        }
    }
}
