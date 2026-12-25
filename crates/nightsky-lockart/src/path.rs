//! Reads the path strings the designs were drawn with (SVG's M L H V Q C A Z,
//! large and small), so a shape is written here the way its page wrote it.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    /// Radii, turn, the long way, clockwise, where to.
    Arc(f32, f32, f32, bool, bool, f32, f32),
    Close,
}

pub fn read(d: &str) -> Vec<Step> {
    let b = d.as_bytes();
    let (mut i, mut out) = (0, Vec::new());
    let (mut x, mut y, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut cmd = b'M';
    let number = |i: &mut usize| -> Option<f32> {
        while *i < b.len() && (b[*i] == b' ' || b[*i] == b',') {
            *i += 1;
        }
        let from = *i;
        let mut dot = false;
        while *i < b.len() {
            let c = b[*i];
            let ok = c.is_ascii_digit() || (c == b'-' && *i == from) || (c == b'.' && !dot);
            if !ok {
                break;
            }
            dot |= c == b'.';
            *i += 1;
        }
        d[from..*i].parse().ok()
    };
    loop {
        while i < b.len() && (b[i] == b' ' || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() {
            return out;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
        }
        let (ox, oy) = if cmd.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        let mut n = || number(&mut i);
        let step = (|| {
            Some(match cmd.to_ascii_uppercase() {
                b'M' => Step::Move(ox + n()?, oy + n()?),
                b'L' => Step::Line(ox + n()?, oy + n()?),
                b'H' => Step::Line(ox + n()?, y),
                b'V' => Step::Line(x, oy + n()?),
                b'Q' => Step::Quad(ox + n()?, oy + n()?, ox + n()?, oy + n()?),
                b'C' => Step::Cubic(ox + n()?, oy + n()?, ox + n()?, oy + n()?, ox + n()?, oy + n()?),
                b'A' => Step::Arc(n()?, n()?, n()?, n()? != 0.0, n()? != 0.0, ox + n()?, oy + n()?),
                b'Z' => Step::Close,
                _ => return None,
            })
        })();
        let Some(step) = step else { return out };
        match step {
            Step::Move(a, b) => {
                (x, y, sx, sy) = (a, b, a, b);
                // More pairs after a move are lines.
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            Step::Line(a, b) | Step::Quad(_, _, a, b) | Step::Cubic(_, _, _, _, a, b) | Step::Arc(_, _, _, _, _, a, b) => (x, y) = (a, b),
            Step::Close => {
                (x, y) = (sx, sy);
                // Nothing may follow a close but another letter.
                if !d[i..].trim_start().starts_with(|c: char| c.is_ascii_alphabetic()) {
                    out.push(step);
                    return out;
                }
            }
        }
        out.push(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_letters() {
        assert_eq!(read("M0 182H806L728 260V0z"), [Step::Move(0.0, 182.0), Step::Line(806.0, 182.0), Step::Line(728.0, 260.0), Step::Line(728.0, 0.0), Step::Close]);
    }

    #[test]
    fn small_letters_go_from_where_they_are() {
        assert_eq!(read("M10 10h5v-5l1 1q1 2 3 4z"), [Step::Move(10.0, 10.0), Step::Line(15.0, 10.0), Step::Line(15.0, 5.0), Step::Line(16.0, 6.0), Step::Quad(17.0, 8.0, 19.0, 10.0), Step::Close]);
    }

    #[test]
    fn arcs_and_joined_numbers() {
        assert_eq!(read("M24 160V84A60 60 0 0 1 84 24"), [Step::Move(24.0, 160.0), Step::Line(24.0, 84.0), Step::Arc(60.0, 60.0, 0.0, false, true, 84.0, 24.0)]);
        assert_eq!(read("M1-2L.5.25"), [Step::Move(1.0, -2.0), Step::Line(0.5, 0.25)]);
        assert_eq!(read("M0 0 5 5M1 1"), [Step::Move(0.0, 0.0), Step::Line(5.0, 5.0), Step::Move(1.0, 1.0)]);
    }

    #[test]
    fn nonsense_stops() {
        assert_eq!(read("M0 0L"), [Step::Move(0.0, 0.0)]);
        assert!(read("hello").is_empty());
        assert_eq!(read("M0 0z5"), [Step::Move(0.0, 0.0), Step::Close]);
    }
}
